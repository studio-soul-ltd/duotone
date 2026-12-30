//! # A follower Pokemon, as its owner's game says it
//!
//! The first Pokemon of a player's party walks behind them (docs/FOLLOWERS_PLAN.md). The friend's game
//! shows it too, and lets its player talk to it ("Built: co-op"). A [`Follower`] says what that Pokemon
//! *is* and *does now*, not what happened: a message lost or heard twice does no harm, because the next
//! one says all of it again.
//!
//! While it only walks behind its player nothing needs saying: whoever sees the player walk knows where it
//! goes. What it does by itself comes as a list of **acts**: a step, a turn, a hop, a bubble. They have
//! numbers of our own ([`ACTS`] of them; the game's `FollowerAct` in src/mailboxes/IRONFOLW.json), so no
//! message can make another player's game run a command it wasn't meant to.

use serde::{Deserialize, Serialize};

/// How many different acts there are. **A new one goes at the end**, with a new protocol version: a relay
/// passes on only those it knows. (tests/test_follower_lines.py compares this with the game's `ActCount`.)
pub const ACTS: u8 = 15;
/// The most acts in one list.
pub const MAX_ACTS: usize = 32;
/// The longest name (characters; the game's own are at most 10). The relay cuts longer ones.
pub const MAX_FOLLOWER_NAME: usize = 12;

// The numbers a Pokemon can have: its species (11 bits in the game), forms, sexes (0 male, 1 female,
// 2 neither), and the five personalities of src/text/follower_lines.json (the same test compares them).
const SPECIES: std::ops::RangeInclusive<u16> = 1..=0x7FF;
const FORMS: u8 = 32;
const SEXES: u8 = 3;
const PERSONALITIES: u8 = 5;
/// Tiles a map can have each way, more than any has.
const MAP_TILES: u16 = 4096;

/// A follower Pokemon that is out ([`crate::Message::Follower`]).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Follower {
    pub species: u16,
    pub form: u8,
    pub sex: u8,
    /// As its owner's game shows it: its nickname, or its species' name.
    pub name: String,
    /// By its nature: a place in src/text/follower_lines.json `personalities`.
    pub personality: u8,
    /// All that is true for it now: one bit for each of the `moments` there.
    pub moments: u16,
    /// The map it is on.
    pub zone: u16,
    /// It isn't behind its player: it ran off, comes back, or goes round them.
    pub away: bool,
    /// The number of its latest list of acts: a list already done isn't done again.
    pub list: u8,
    /// The acts it is at; none = it is done with them.
    pub acts: Vec<u8>,
    /// The tile it began them from, or stands on, and the height there (as in [`crate::PlayerState`]).
    pub x: u16,
    pub z: u16,
    pub height: i32,
}

impl Follower {
    /// This follower as another game may have it: the name cut and without control codes. `None` when a
    /// number is out of range (a broken or hostile sender).
    ///
    /// Rust note: `mut self` takes the follower over (moves it in), so it can be changed and handed back
    /// without a copy.
    pub fn checked(mut self) -> Option<Follower> {
        let known = SPECIES.contains(&self.species)
            && self.form < FORMS
            && self.sex < SEXES
            && self.personality < PERSONALITIES
            && self.x < MAP_TILES
            && self.z < MAP_TILES
            && self.acts.len() <= MAX_ACTS
            && self.acts.iter().all(|&act| act < ACTS);
        self.name = self.name.chars().filter(|&c| in_a_name(c)).take(MAX_FOLLOWER_NAME).collect();
        known.then_some(self)
    }
}

/// Whether the game can show this letter in a name: its text is 16 bits a letter, with codes of its own
/// from 0xE000 (Unicode's private letters) and at the very end.
fn in_a_name(c: char) -> bool {
    !c.is_control() && !matches!(u32::from(c), 0xE000..=0xF8FF | 0xFFF0..)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pikachu() -> Follower {
        Follower {
            species: 25,
            name: "Sparky".into(),
            acts: vec![0, ACTS - 1],
            x: 36,
            z: 716,
            ..Default::default()
        }
    }

    #[test]
    fn a_sound_follower_passes_unchanged() {
        assert_eq!(pikachu().checked(), Some(pikachu()));
    }

    #[test]
    fn numbers_out_of_range_are_refused() {
        // Rust note: a slice of closures, each breaking one thing.
        let broken: [fn(&mut Follower); 9] = [
            |f| f.species = 0,
            |f| f.species = 0x800,
            |f| f.form = FORMS,
            |f| f.sex = SEXES,
            |f| f.personality = PERSONALITIES,
            |f| f.x = MAP_TILES,
            |f| f.z = u16::MAX,
            |f| f.acts = vec![0; MAX_ACTS + 1],
            |f| f.acts = vec![ACTS],
        ];
        for (i, breaks) in broken.iter().enumerate() {
            let mut f = pikachu();
            breaks(&mut f);
            assert_eq!(f.checked(), None, "case {i}");
        }
    }

    #[test]
    fn a_name_is_cut_and_loses_the_games_control_codes() {
        let named = |name: &str| Follower { name: name.into(), ..pikachu() }.checked().unwrap().name;
        assert_eq!(named("Nidoran♀"), "Nidoran♀");
        assert_eq!(named("a\u{F000}b\nc\u{FFFE}d\u{1F600}"), "abcd");
        assert_eq!(named("éééééééééééééééé").chars().count(), MAX_FOLLOWER_NAME);
    }
}
