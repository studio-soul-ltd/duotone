//! # One fast forward for the room
//!
//! Both games run fast together, at one speed: the players share a world, and a game that runs ahead leaves the
//! other behind. **Only the host switches it and picks the speed**; a guest's game does as the host's.
//!
//! - **On or off** is `fast_forward` in the room's settings, which only the host can change.
//! - **How fast** is a [`FastForward`] the host's game says when it changes and to whoever joins. A guest never says
//!   one, and one from anybody but the host counts for nothing.
//!
//! A game of 0.3.0 or older knows only the settings: it follows our switch at its own speed, and when it hosts we
//! follow its switch at ours.

use crate::news::{News, Shared};
use coop_protocol::FastForward;
use std::time::Duration;

/// The host's player number: the relay gives it to whoever creates the room.
const HOST: u8 = 0;

/// The speeds a host can ask a guest's game for: from the game's own to "as fast as it can".
const SPEEDS: std::ops::RangeInclusive<u16> = 60..=1000;

/// What the host's game runs at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostSpeed {
    pub on: bool,
    /// Frames a second while it is on. `None` = its game doesn't say (0.3.0 and older).
    pub fps: Option<u16>,
}

/// How fast the room's fast forward is, as one game knows it.
#[derive(Debug, Default)]
pub struct RoomSpeed {
    /// A guest's: what the host said last.
    hosts: Option<FastForward>,
    /// The host's: when ours is told, and to whom.
    news: Shared<FastForward>,
}

/// Four a second at most: a player's taps, and an older game keeps each for a while (`room_word.rs`).
impl News for FastForward {
    const EVERY: Duration = Duration::from_millis(250);

    fn checked(self) -> Self {
        FastForward { fps: self.fps.clamp(*SPEEDS.start(), *SPEEDS.end()) }
    }
}

impl RoomSpeed {
    /// Player `id` is here (again): they hear ours.
    pub fn joined(&mut self, id: u8) {
        self.news.reads(id, true);
    }

    /// Player `id` left or is away.
    pub fn left(&mut self, id: u8) {
        self.news.left(id);
    }

    /// Our own connection dropped. (What the host said stays: a guest goes on at it.)
    pub fn alone(&mut self) {
        self.news.alone();
    }

    /// Player `from` says how fast. The relay fills in who it is, so a guest can't pass for the host.
    pub fn heard(&mut self, from: u8, theirs: FastForward) {
        if from == HOST {
            self.hosts = Some(theirs.checked());
        }
    }

    /// The host's frame at `now` (ms, our own clock), its fast forward at `fps`: what to tell the others.
    pub fn say(&mut self, fps: u16, now: u64) -> Option<FastForward> {
        self.news.frame(&Some(FastForward { fps }.checked()), now)
    }

    /// A guest's: the speed the host said, if its game does.
    pub fn hosts(&self) -> Option<u16> {
        self.hosts.map(|h| h.fps)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUEST: u8 = 1;

    #[test]
    fn the_host_tells_whoever_joins_and_every_change() {
        let mut host = RoomSpeed::default();
        assert_eq!(host.say(240, 0), None, "nobody is there to hear it");
        host.joined(GUEST);
        assert_eq!(host.say(240, 300), Some(FastForward { fps: 240 }));
        assert_eq!(host.say(240, 600), None, "it is as it was");
        assert_eq!(host.say(180, 900), Some(FastForward { fps: 180 }));
        assert_eq!(host.say(120, 1000), None, "too soon after the last");
        assert_eq!(host.say(1000, 1150), Some(FastForward { fps: 1000 }), "only the newest");
        // a guest whose connection dropped hears it again
        host.left(GUEST);
        host.joined(GUEST);
        assert_eq!(host.say(1000, 1450), Some(FastForward { fps: 1000 }));
    }

    #[test]
    fn a_guest_keeps_what_the_host_said_also_while_the_connection_is_gone() {
        let mut guest = RoomSpeed::default();
        guest.joined(HOST);
        assert_eq!(guest.hosts(), None, "an older host never says one");
        guest.heard(HOST, FastForward { fps: 240 });
        guest.alone();
        assert_eq!(guest.hosts(), Some(240));
    }

    #[test]
    fn nobody_but_the_host_is_heard() {
        let mut game = RoomSpeed::default();
        game.heard(HOST, FastForward { fps: 240 });
        game.heard(GUEST, FastForward { fps: 120 });
        assert_eq!(game.hosts(), Some(240));
    }

    #[test]
    fn a_speed_that_cant_be_is_kept_within_the_games() {
        let mut guest = RoomSpeed::default();
        for (said, runs) in [(0, 60), (65535, 1000)] {
            guest.heard(HOST, FastForward { fps: said });
            assert_eq!(guest.hosts(), Some(runs));
        }
    }
}
