//! The island clock (docs/POCKET_DIMENSION.md Q9, Q9.2, Q9.5–Q9.7, Q20, Q21).
//!
//! The island counts its own time in **island seconds** from the moment it opened. Three things
//! move it:
//!
//! - **Real time while the app is closed:** at load ([`Clock::resume`]) the time since the device
//!   clock was last seen counts, up to [`AWAY_CAP`]. A device clock that went backwards gives
//!   nothing: the island waits until the clock passes the last time it saw (no punishment).
//! - **Real time while the app runs** ([`Clock::tick`], every frame or so): the app passes the
//!   device clock *and* its own running timer. A change of the device clock shows up as a jump
//!   the timer didn't see; a jump bigger than [`JUMP_LIMIT`] (5 minutes) is ignored and the
//!   island keeps counting by the timer. Smaller differences (network corrections) count.
//! - **Play** ([`Clock::play`]): a battle won, a dungeon room, a Gym won.
//!
//! No clock is read here: the app passes the times in, so tests can jump days or set the clock
//! back.
//!
//! **Which timer (for the app, 7.2 pieces 2–4):** the running timer must keep counting while the
//! device sleeps: Android's `elapsedRealtime` / `CLOCK_BOOTTIME`, macOS's
//! `mach_continuous_time`, Windows' `QueryInterruptTimePrecise` or `GetTickCount64`. **Not Rust's
//! `std::time::Instant`**: it is `CLOCK_UPTIME_RAW` on macOS and `CLOCK_MONOTONIC` on Android,
//! which stop in sleep, so every sleep would read as an ignored jump. And the app calls
//! [`Clock::resume`] on every return to the foreground and every wake, so a sleep counts as time
//! away (capped) whatever the timer does. Forward steps under 5 minutes, repeated while running,
//! all count (Q21 accepts it; the bins cap what they give).

/// A difference between the device clock and the running timer bigger than this (seconds) is a
/// clock change, and ignored (Q21: 5 minutes).
pub const JUMP_LIMIT: u64 = 5 * 60;
/// Time away between sessions counts up to this (seconds). Q9 proposed 24 h; Q9.4b made the bins
/// the real cap, so this only bounds the work a load does. **Open for Playwright.**
pub const AWAY_CAP: u64 = 24 * 60 * 60;

/// Something the player did that moves the island clock on (Q9.5, Q20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Play {
    /// A battle won: 2 minutes.
    BattleWon,
    /// A dungeon room: 15 minutes.
    DungeonRoom,
    /// A Gym won: 30 minutes (the longest timer, so the player comes home to full bins).
    GymWon,
}

impl Play {
    /// The island seconds it is worth.
    pub fn seconds(self) -> u64 {
        match self {
            Play::BattleWon => 2 * 60,
            Play::DungeonRoom => 15 * 60,
            Play::GymWon => 30 * 60,
        }
    }
}

/// A running app's last readings (not saved: a new session starts with [`Clock::resume`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Running {
    wall: i64,
    timer: u64,
    /// How far the device clock has been moved this session (device time − true time): the
    /// jumps ignored so far. True time = device time − offset.
    offset: i64,
}

/// The island clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    /// Island seconds since the island opened.
    now: u64,
    /// The latest device-clock time counted (Unix seconds). Saved: the next load counts from it.
    seen_wall: i64,
    running: Option<Running>,
}

impl Clock {
    /// A new island's clock, opened at device time `wall` with the app's timer at `timer`.
    pub fn start(wall: i64, timer: u64) -> Clock {
        Clock { now: 0, seen_wall: wall, running: Some(Running { wall, timer, offset: 0 }) }
    }

    /// A clock as the store's file kept it (the app isn't running it yet: call [`Clock::resume`]).
    pub fn from_saved(now: u64, seen_wall: i64) -> Clock {
        Clock { now, seen_wall, running: None }
    }

    /// Island seconds since the island opened.
    pub fn now(&self) -> u64 {
        self.now
    }

    /// The latest true time counted, as device time (what the file keeps). It never goes back.
    pub fn seen_wall(&self) -> i64 {
        self.seen_wall
    }

    /// The app started, came back to the foreground or woke, at device time `wall`, its timer at
    /// `timer`: time away counts, capped; a clock that went backwards counts nothing until it
    /// passes the last time seen.
    pub fn resume(&mut self, wall: i64, timer: u64) {
        if wall > self.seen_wall {
            // Rust note: `abs_diff` gives the distance between two numbers as an unsigned
            // number, so there's no negative to worry about.
            self.now = self.now.saturating_add(wall.abs_diff(self.seen_wall).min(AWAY_CAP));
            self.seen_wall = wall;
        }
        self.running = Some(Running { wall, timer, offset: 0 });
    }

    /// The running app's regular reading: device time `wall`, its own timer `timer` (seconds).
    ///
    /// A jump the timer didn't see is added to the session's offset instead of being counted, so
    /// [`Clock::seen_wall`] stays on the true timeline: a clock set back (or on) while running and
    /// put right before the next start gives nothing extra and costs nothing (Q9.7).
    pub fn tick(&mut self, wall: i64, timer: u64) {
        // Rust note: `let … else` takes the value out of the `Some`, or runs the `else` part
        // (which must leave the function) when there's none.
        let Some(prev) = self.running else {
            self.resume(wall, timer);
            return;
        };
        let timer_moved = i64::try_from(timer.saturating_sub(prev.timer)).unwrap_or(i64::MAX);
        let unseen = wall.saturating_sub(prev.wall).saturating_sub(timer_moved);
        let mut offset = prev.offset;
        if unseen.unsigned_abs() > JUMP_LIMIT {
            // the device clock was changed: the jump is ignored, the timer's time counts
            offset = offset.saturating_add(unseen);
        }
        let true_wall = wall.saturating_sub(offset);
        if true_wall > self.seen_wall {
            self.now = self.now.saturating_add(true_wall.abs_diff(self.seen_wall));
            self.seen_wall = true_wall;
        }
        self.running = Some(Running { wall, timer, offset });
    }

    /// The player did something that moves the island on.
    pub fn play(&mut self, play: Play) {
        self.now = self.now.saturating_add(play.seconds());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_800_000_000;
    const HOUR: u64 = 3600;

    #[test]
    fn live_time_counts() {
        let mut c = Clock::start(T0, 0);
        for s in 1..=600 {
            c.tick(T0 + s, s as u64);
        }
        assert_eq!(c.now(), 600);
    }

    #[test]
    fn a_small_correction_counts() {
        let mut c = Clock::start(T0, 0);
        c.tick(T0 + 100 + 30, 100); // the network clock moved 30 s on
        assert_eq!(c.now(), 130);
    }

    #[test]
    fn a_jump_forward_while_running_is_ignored() {
        let mut c = Clock::start(T0, 0);
        c.tick(T0 + 60, 60);
        c.tick(T0 + 120 + 3 * HOUR as i64, 120); // set three hours on
        assert_eq!(c.now(), 120);
        c.tick(T0 + 180 + 3 * HOUR as i64, 180); // and it keeps counting from there
        assert_eq!(c.now(), 180);
    }

    #[test]
    fn daylight_saving_hour_is_ignored_both_ways() {
        let mut c = Clock::start(T0, 0);
        c.tick(T0 + 10 + HOUR as i64, 10);
        c.tick(T0 + 20, 20);
        assert_eq!(c.now(), 20);
    }

    #[test]
    fn a_jump_back_while_running_is_ignored_and_time_still_counts() {
        let mut c = Clock::start(T0, 0);
        c.tick(T0 + 60, 60);
        c.tick(T0 - 86_400, 120); // a day back
        assert_eq!(c.now(), 120);
        c.tick(T0 - 86_400 + 60, 180);
        assert_eq!(c.now(), 180);
    }

    #[test]
    fn a_small_step_back_waits_for_the_clock() {
        let mut c = Clock::start(T0, 0);
        c.tick(T0 + 100, 100);
        c.tick(T0 + 40, 101); // 60 s back: under the limit, so not a jump
        assert_eq!(c.now(), 100);
        c.tick(T0 + 90, 151);
        assert_eq!(c.now(), 100, "waits until the clock passes what it saw");
        c.tick(T0 + 130, 191);
        assert_eq!(c.now(), 130);
    }

    #[test]
    fn time_away_counts() {
        let mut c = Clock::from_saved(500, T0);
        c.resume(T0 + 2 * HOUR as i64, 0);
        assert_eq!(c.now(), 500 + 2 * HOUR);
    }

    #[test]
    fn a_long_absence_is_capped() {
        let mut c = Clock::from_saved(0, T0);
        c.resume(T0 + 90 * 86_400, 0); // three months
        assert_eq!(c.now(), AWAY_CAP);
    }

    #[test]
    fn a_clock_set_back_between_sessions_waits() {
        let mut c = Clock::from_saved(1000, T0);
        c.resume(T0 - 5 * HOUR as i64, 0);
        assert_eq!(c.now(), 1000);
        assert_eq!(c.seen_wall(), T0, "the last time seen is kept");
        // the same session runs on by its timer: under the last time seen, nothing counts
        c.tick(T0 - 5 * HOUR as i64 + 60, 60);
        assert_eq!(c.now(), 1000);
        // a later session after the clock passed it counts only the time past it
        let mut d = Clock::from_saved(c.now(), c.seen_wall());
        d.resume(T0 + 600, 0);
        assert_eq!(d.now(), 1600);
    }

    #[test]
    fn set_back_while_running_then_put_right_gives_nothing_extra() {
        let mut c = Clock::start(T0, 0);
        c.tick(T0 + 60, 60);
        c.tick(T0 + 120 - 23 * HOUR as i64, 120); // 23 hours back
        assert_eq!(c.now(), 120);
        assert_eq!(c.seen_wall(), T0 + 120, "the last time seen stays true");
        // quit, put the clock right, start a minute later
        let mut d = Clock::from_saved(c.now(), c.seen_wall());
        d.resume(T0 + 180, 0);
        assert_eq!(d.now(), 180);
    }

    #[test]
    fn set_on_while_running_then_put_right_costs_nothing() {
        let mut c = Clock::start(T0, 0);
        c.tick(T0 + 60 + 6 * HOUR as i64, 60); // six hours on: ignored
        assert_eq!(c.now(), 60);
        let mut d = Clock::from_saved(c.now(), c.seen_wall());
        d.resume(T0 + 600, 0); // the clock put right, 9 minutes later
        assert_eq!(d.now(), 600, "no waiting for the wrong time");
    }

    #[test]
    fn extreme_times_never_overflow() {
        let mut c = Clock::from_saved(u64::MAX - 10, i64::MIN);
        c.resume(i64::MAX, 0);
        c.tick(i64::MIN, u64::MAX);
        c.tick(i64::MAX, 0);
        c.play(Play::GymWon);
        assert_eq!(c.now(), u64::MAX);
    }

    #[test]
    fn play_moves_the_clock() {
        let mut c = Clock::start(T0, 0);
        c.play(Play::BattleWon);
        c.play(Play::DungeonRoom);
        c.play(Play::GymWon);
        assert_eq!(c.now(), (2 + 15 + 30) * 60);
    }

    #[test]
    fn a_tick_without_a_session_starts_one() {
        let mut c = Clock::from_saved(0, T0);
        c.tick(T0 + 60, 5);
        assert_eq!(c.now(), 60);
        c.tick(T0 + 70, 15);
        assert_eq!(c.now(), 70);
    }
}
