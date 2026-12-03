//! Smooth playback of another player's steps.
//!
//! The other game sends its position every time it changes, which while walking is one message
//! per tile, a steady rhythm. The network doesn't always keep that rhythm: a phone's Wi-Fi naps
//! between bursts of traffic to save power, holds the messages meanwhile and then delivers
//! several at once (measured 2026-11-23: one in six of the phone's messages arrived less than
//! 15 ms after the one before, while it sent them over 100 ms apart). Showing each one the moment
//! it arrives made the partner stand still, then skip tiles and dash to catch up.
//!
//! So each message carries the time the sender made it (on the sender's own clock), and a
//! [`Playout`] holds the steps in a queue and lets each one out at the same pace they were taken,
//! a short, fixed time after they were sent. That delay is chosen from how late messages have
//! been arriving lately: long enough that most steps are here before their turn. On a steady
//! network it is tiny (the minimum); on jittery Wi-Fi longer, but never more than
//! [`MAX_DELAY_MS`]: the player wants the partner near instant (2026-11-23: a 400 ms limit still
//! felt delayed), so a step later than that is shown as soon as it arrives, still in order and
//! never skipped (the game hurries the partner along when steps queue up).
//!
//! The two clocks can't be compared directly (each counts from its own start), but they don't
//! need to be: for each arrival, `arrival time - sent time` is the difference between the clocks
//! plus how long this one took. The smallest of these over the last few seconds is the clock
//! difference plus the fastest trip; anything above it is how much later than the fastest a
//! message was. That excess is the "jitter" the delay has to cover.
//!
//! The sender's times are not trusted (on a public server anyone can send anything): a step is
//! due at `sent + base + delay`, and `base` is at most this step's own `arrival - sent`, so every
//! step is due no later than `arrival + delay` (at most [`MAX_DELAY_MS`]) whatever time it
//! claims; the queue is bounded too ([`MAX_QUEUE`]). A lying sender can only make their own
//! character move oddly, never hold it back or use up memory.
//!
//! Everything here takes the time as a number (milliseconds on our clock) instead of reading the
//! clock itself, so the tests can play with time.

use std::collections::VecDeque;

use coop_protocol::PlayerState;

/// How many recent arrivals the delay is worked out from (at one step every ~130 ms while
/// walking and one a second standing still: from about 15 s to two minutes).
const SAMPLES: usize = 120;
/// The delay never goes below this (ms), however steady the network is...
pub const MIN_DELAY_MS: i64 = 10;
/// ...nor above this (ms): beyond it the partner trails behind noticeably, and a step that late is
/// better shown late than everything delayed for it.
pub const MAX_DELAY_MS: i64 = 100;
/// Added on top of the measured jitter, so a step a little later than the usual late ones still
/// makes it in time.
const MARGIN_MS: i64 = 10;
/// The share of recent messages the delay must cover: the slowest quarter may arrive after their
/// turn (they're then shown at once, a little late). Lower = less delay, more uneven.
const COVER: f64 = 0.75;
/// When the next step is this far (ms) past its turn (our game was paused, or the network stalled
/// for a long time), stepping through the backlog one by one would only lag further: skip to the
/// newest step that is due.
const CATCH_UP_MS: i64 = 600;
/// At most this many steps wait; more and the oldest are dropped (nobody is playing them out).
const MAX_QUEUE: usize = 32;

/// One other player's steps, waiting for their turn.
///
/// Rust note: `#[derive(Default)]` gives `Playout::default()`, everything empty, which is how a
/// new one starts.
#[derive(Debug, Clone, Default)]
pub struct Playout {
    /// Steps not yet shown, oldest first, each with the sender's time.
    queue: VecDeque<(u32, PlayerState)>,
    /// For recent arrivals: our time when it arrived minus the sender's time.
    lateness: VecDeque<i64>,
    /// What the game should show now.
    current: Option<PlayerState>,
    /// The sender's time of the latest arrival.
    last_sent: Option<u32>,
}

impl Playout {
    /// A step arrived at `now` (our ms) that the sender made at `sent` (their ms).
    pub fn arrive(&mut self, state: PlayerState, sent: u32, now: u64) {
        // A sender time of 0 means "no time" (nothing to pace by), and a time older than the last
        // one means their clock started again (they reconnected): forget the old timing and
        // show this one at once.
        //
        // Rust note: `Option::is_some_and` asks a question of the value inside (false for None).
        if sent == 0 || self.last_sent.is_some_and(|last| sent < last) {
            self.queue.clear();
            self.lateness.clear();
            self.last_sent = if sent == 0 { None } else { Some(sent) };
            self.current = Some(state);
            return;
        }
        self.last_sent = Some(sent);
        if self.lateness.len() == SAMPLES {
            self.lateness.pop_front();
        }
        // Rust note: `as` converts between number types. u64 -> i64 and u32 -> i64 can't lose
        // anything here (our clock would need 290 million years to overflow).
        self.lateness.push_back(now as i64 - sent as i64);
        if self.current.is_none() {
            // the very first step: nothing to keep in rhythm with yet, show it now
            self.current = Some(state);
            return;
        }
        self.queue.push_back((sent, state));
        while self.queue.len() > MAX_QUEUE {
            self.queue.pop_front();
        }
    }

    /// The smallest lateness seen recently: the clock difference plus the fastest trip.
    fn base(&self) -> i64 {
        // Rust note: `min()` on an iterator gives `Option` (None for an empty one);
        // `unwrap_or(0)` picks 0 then.
        self.lateness.iter().copied().min().unwrap_or(0)
    }

    /// How long (ms) after the fastest possible arrival each step is shown: enough to cover
    /// `COVER` of the recent arrivals, plus a margin, kept between the limits.
    pub fn delay_ms(&self) -> i64 {
        if self.lateness.is_empty() {
            return MIN_DELAY_MS;
        }
        let base = self.base();
        let mut jitter: Vec<i64> = self.lateness.iter().map(|l| l - base).collect();
        // Rust note: `sort_unstable` is the faster sort; "unstable" only means equal items may
        // swap places, which doesn't matter for numbers.
        jitter.sort_unstable();
        let index = ((jitter.len() as f64 * COVER) as usize).min(jitter.len() - 1);
        (jitter[index] + MARGIN_MS).clamp(MIN_DELAY_MS, MAX_DELAY_MS)
    }

    /// Our time (ms) at which the step the sender made at `sent` is due.
    fn due(&self, sent: u32, base: i64, delay: i64) -> i64 {
        sent as i64 + base + delay
    }

    /// Moves on to the next step if its turn has come. At most one step per call, so the game
    /// sees every tile (call it about once per game frame). True if the current step changed.
    pub fn advance(&mut self, now: u64) -> bool {
        // Rust note: `let ... else` takes the value out of the pattern, or runs the `else`
        // block (which must leave the function) when it doesn't match.
        let Some(&(sent, _)) = self.queue.front() else { return false };
        let (base, delay, now) = (self.base(), self.delay_ms(), now as i64);
        let due = self.due(sent, base, delay);
        if now < due {
            return false;
        }
        if now - due > CATCH_UP_MS {
            // Far behind: drop the steps that are due, except the newest of them.
            // Rust note: `queue.get(1)` is `Option<&T>`: None when there's no second item.
            while self.queue.get(1).is_some_and(|&(next, _)| self.due(next, base, delay) <= now) {
                self.queue.pop_front();
            }
        }
        // Rust note: `.map(|(_, s)| s)` keeps the second half of the pair; `_` ignores the first.
        self.current = self.queue.pop_front().map(|(_, s)| s);
        true
    }

    /// The step the game should show now (`None` until the first one arrives).
    pub fn current(&self) -> Option<&PlayerState> {
        self.current.as_ref()
    }

    /// Steps waiting for their turn.
    pub fn waiting(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use coop_protocol::{Facing, Gait};

    fn at(x: u16) -> PlayerState {
        PlayerState { zone: 427, x, z: 716, height: 0, facing: Facing::Left, gait: Gait::Walking, model: 231 }
    }

    /// Calls `advance` every `step` ms from `from` to `to` and notes the time each new x appears.
    fn play(p: &mut Playout, from: u64, to: u64, step: u64) -> Vec<(u64, u16)> {
        let mut shown = Vec::new();
        let mut now = from;
        while now <= to {
            if p.advance(now) {
                shown.push((now, p.current().unwrap().x));
            }
            now += step;
        }
        shown
    }

    #[test]
    fn the_first_step_shows_at_once() {
        let mut p = Playout::default();
        p.arrive(at(10), 5_000, 100);
        assert_eq!(p.current().map(|s| s.x), Some(10));
    }

    #[test]
    fn steps_arriving_together_are_shown_at_the_pace_they_were_taken() {
        let mut p = Playout::default();
        // The trip takes 10 ms and their clock is 5,000 ms ahead of ours; every other step comes
        // 80 ms late, so the delay learns the network is jittery.
        for k in 0..40u16 {
            let sent = 6_000 + 130 * k as u32;
            let late = if k % 2 == 0 { 80 } else { 10 };
            p.arrive(at(k), sent, (sent - 5_000 + late) as u64);
            p.advance((sent - 5_000 + 200) as u64);
        }
        let delay = p.delay_ms();
        assert!((80..=MAX_DELAY_MS).contains(&delay), "delay {delay}");

        // Two running steps taken 60 ms apart arrive together, just after the second was sent.
        let t0 = 6_000 + 130 * 50;
        let arrive_at = (t0 + 60 - 5_000 + 10) as u64;
        p.arrive(at(100), t0, arrive_at);
        p.arrive(at(101), t0 + 60, arrive_at);
        let shown = play(&mut p, arrive_at, arrive_at + 1_000, 1);
        let xs: Vec<u16> = shown.iter().map(|&(_, x)| x).collect();
        assert_eq!(xs, vec![100, 101]);
        // ...60 ms apart, as they were taken
        assert_eq!(shown[1].0 - shown[0].0, 60);
    }

    #[test]
    fn a_step_later_than_the_limit_is_shown_as_soon_as_it_arrives() {
        let mut p = Playout::default();
        for k in 0..20u16 {
            let sent = 1_000 + 130 * k as u32;
            p.arrive(at(k), sent, sent as u64 + 5);
            p.advance(sent as u64 + 200);
        }
        // this one took 300 ms more than usual (Wi-Fi napping)
        p.arrive(at(50), 5_000, 5_305);
        assert!(p.advance(5_305));
        assert_eq!(p.current().unwrap().x, 50);
    }

    #[test]
    fn a_steady_network_gets_the_smallest_delay() {
        let mut p = Playout::default();
        for k in 0..50u16 {
            let sent = 1_000 + 130 * k as u32;
            p.arrive(at(k), sent, sent as u64 + 7);
        }
        assert_eq!(p.delay_ms(), MIN_DELAY_MS);
    }

    #[test]
    fn far_behind_it_skips_to_the_newest_due_step() {
        let mut p = Playout::default();
        p.arrive(at(0), 1_000, 1_000);
        for k in 1..10u16 {
            p.arrive(at(k), 1_000 + 130 * k as u32, 1_000 + 130 * k as u64);
        }
        // nobody called advance for two seconds (the game was paused)
        assert!(p.advance(4_000));
        assert_eq!(p.current().unwrap().x, 9);
        assert_eq!(p.waiting(), 0);
    }

    #[test]
    fn made_up_times_cannot_hold_a_step_back() {
        let mut p = Playout::default();
        p.arrive(at(0), 1_000, 1_000);
        // a sender claiming its steps are hours apart (or a broken clock)
        for k in 1..6u16 {
            let arrived = 1_000 + 100 * k as u64;
            p.arrive(at(k), 1_000 + 3_600_000 * k as u32, arrived);
        }
        // every step is out within MAX_DELAY_MS of arriving (one per call)
        let shown = play(&mut p, 1_000, 1_500 + MAX_DELAY_MS as u64, 1);
        assert_eq!(shown.last().map(|&(_, x)| x), Some(5));
        assert_eq!(p.waiting(), 0);
    }

    #[test]
    fn a_clock_that_starts_again_resets_the_timing() {
        let mut p = Playout::default();
        p.arrive(at(1), 50_000, 100);
        p.arrive(at(2), 50_130, 230);
        // they reconnected: their clock counts from 0 again
        p.arrive(at(7), 40, 5_000);
        assert_eq!(p.current().unwrap().x, 7);
        assert_eq!(p.waiting(), 0);
    }
}
