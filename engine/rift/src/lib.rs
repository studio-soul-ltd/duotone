//! The daily Rifts' draw (docs/RIFTS.md; the plan: docs/RIFTS_PLAN.md): what a day's Rift is.
//!
//! Two steps, because only the first depends on the player:
//!
//! 1. [`Rules::open`]: the day and the [`Player`] give a [`Ticket`]: where today's Rift is, its
//!    level cap, its Rolls and its boss. Drawn once a day and kept, so a badge won at noon
//!    doesn't move the Rift. At the door [`Rules::refresh`] brings it up to the player; once they
//!    are in, it changes no more.
//! 2. [`Rules::describe`]: a ticket gives the whole [`Rift`]: rooms, trainers, finds, wild
//!    Pokémon. The same ticket gives the same one on every machine with the same lists.
//!
//! The app does both in one call, [`Rules::offer`], from the bytes the game keeps.
//!
//! No game, app, files or clock in here: the caller says which day it is. A [`Rift`] lists
//! its rooms in the order they are walked and says on which block of a grid each stands ([`way`]);
//! what a room looks like is in its look's drawings
//! (`src/rift_rooms.json`, `src/rift_rooms_forest.json`: mapstudio's areagen).
//!
//! ```
//! use duo_rift::{Caught, Player, Rules};
//!
//! let rules = Rules::built_in();
//! let player = Player { badges: 0b11, cap: 24, rolls: 1, flags: &[], caught: Caught::default() };
//! let ticket = rules.open(20_810, &player).unwrap();
//! let rift = rules.describe(&ticket).unwrap();
//! assert!((4..=5).contains(&rift.rooms.len())); // and the rest room beside them
//! ```

mod dice;
mod draw;
mod kept;
pub mod rules;
pub mod way;

use serde::Serialize;

pub use kept::{PLAYER_SIZE, RECORD_SIZE, SIZE as KEPT_SIZE};
pub use rules::Rules;

/// How far the player is: all that the draw asks about a save.
#[derive(Debug, Clone, Copy)]
pub struct Player<'a> {
    /// The badges, one bit each (bit 0 = the first Gym), as the game keeps them.
    pub badges: u8,
    /// The level the Rift stands at: the level cap. After the Champion there is no cap and the caller
    /// gives a level instead (PROVISIONAL: the party's highest, never under the last cap;
    /// docs/RIFTS_PLAN.md question 10). This one number is all the draw knows of that rule.
    pub cap: u8,
    /// How many Rolls a dungeon has for this player (1 to 3: the Roll milestones, one rule for all
    /// dungeons, not this crate's).
    pub rolls: u8,
    /// Which of the story flags the spots ask about ([`Rules::flags_asked`]) are set.
    pub flags: &'a [u16],
    pub caught: Caught,
}

/// The bosses the player has caught in a Rift: one bit an id (bit 0 = id 1), as the save keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Caught {
    pub legendaries: u64,
    pub stars: u64,
}

/// Who waits at the end. The numbers are ids of `src/rifts.json`'s `boss` lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BossId {
    /// A Gym leader the player has beaten (id 1 = the first Gym's).
    Leader(u8),
    /// A legendary species; caught once.
    Legendary(u8),
    /// A Star Pokémon; caught once.
    Star(u8),
}

/// Today's Rift as the save keeps it from the moment it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ticket {
    /// The day, counted from 1970-01-01 on the device's own calendar.
    pub day: u32,
    pub cap: u8,
    pub rolls: u8,
    /// Where it opens (`spots`' id).
    pub spot: u8,
    pub boss: BossId,
}

/// A day's Rift, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rift {
    pub ticket: Ticket,
    /// What it looks like, whole (`looks`' id): a cave, a forest.
    pub look: u8,
    /// The team style all its trainers share (`archetypes`' id).
    pub archetype: u8,
    /// The rooms on the way in the order they are walked; the boss room comes after the last.
    pub rooms: Vec<Room>,
    /// Where they stand: the entrance's block, one a room, the boss's.
    pub way: Vec<Block>,
    /// The room with the house, a dead end beside the way.
    pub rest: RestRoom,
    /// A Roll comes as the player leaves each of these rooms (1 = the first) for the first time by a way onward: to
    /// the next room, or into the rest room. Once each: not again on coming back.
    pub rolls_after: Vec<u8>,
    /// The wild Pokémon in the rooms with grass.
    pub wild: Vec<Wild>,
    /// The levels of the boss's Pokémon: one, or a leader's team with the best last.
    pub boss_levels: Vec<u8>,
}

/// A block of the Rift's grid ([`way::GRID`] a side), from the north-west corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Block {
    pub x: u8,
    pub y: u8,
}

/// One room of a Rift.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Room {
    /// `rooms`' id.
    pub id: u8,
    pub trainers: Vec<Trainer>,
    pub finds: Vec<Find>,
}

/// The rest room: a house with a bed, nobody and nothing else (docs/RIFTS_PLAN.md "The rest room").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct RestRoom {
    /// `rooms`' id.
    pub id: u8,
    /// The room it opens off (1 = the first on the way): the one at the middle, where a single Roll comes.
    pub beside: u8,
    pub at: Block,
}

/// A trainer at one of a room's places (0 = its first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trainer {
    pub place: u8,
    /// One level a Pokémon, the last the highest.
    pub levels: Vec<u8>,
}

/// Something lying at one of a room's places (0 = its first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Find {
    pub place: u8,
    pub item: u16,
    pub count: u8,
}

/// A wild species: how often it comes against the others, and its levels (`[from, to]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Wild {
    pub species: u16,
    pub weight: u32,
    pub levels: [u8; 2],
}

/// Why there is no Rift today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoRift {
    /// The player can't reach any spot yet.
    NoSpot,
    /// No leader beaten yet, and nothing left to catch.
    NoBoss,
    /// What the draw was given can't be: a level or a number of Rolls out of range, or a damaged
    /// ticket from a save.
    Impossible,
}

// Rust note: `Display` is how a type is written as text for people; with `Error` it can be passed
// on with `?` like any other error.
impl std::fmt::Display for NoRift {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            NoRift::NoSpot => "no spot the player can reach",
            NoRift::NoBoss => "no boss left for this player",
            NoRift::Impossible => "a player or a ticket that can't be",
        })
    }
}
impl std::error::Error for NoRift {}

impl Caught {
    /// `id`: one of the file's (1 to 64: `Rules::check_ticket` has seen to it).
    fn has(bits: u64, id: u8) -> bool {
        bits >> (id - 1) & 1 == 1
    }
}
