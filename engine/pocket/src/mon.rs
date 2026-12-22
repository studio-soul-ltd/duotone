//! A stored Pokémon as the rules see it, and the [`Dex`]: what the rules ask the outside world.
//!
//! The store keeps each Pokémon as the game's own 136-byte boxed record (Q25: moving one to or
//! from the party is a copy). Those bytes are encrypted and checksummed; decoding them, and the
//! species data (types, base EXP, growth curves), belong to the game data reader
//! (`engine/reader`) and the engine's data, not to these rules. So the rules ask through the
//! [`Dex`] trait: the app's side implements it with the reader, the tests with a pretend one.

use crate::types::Type;

/// The size of the game's boxed Pokémon record.
pub const MON_BYTES: usize = 136;

/// One stored Pokémon's record, exactly as the game keeps it in a box.
pub type MonBytes = [u8; MON_BYTES];

/// What the rules need to know about one Pokémon, read from its record (and its species' data).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonFacts {
    pub species: u16,
    pub form: u8,
    /// Its two types (the same twice for a one-type Pokémon).
    pub types: [Type; 2],
    /// Its species' base EXP yield (what beating a wild one gives: Q19a).
    pub base_exp: u16,
    pub level: u8,
    pub exp: u32,
    /// EXP banked past the level cap (docs/BATTLE_ENGINE.md "EXP: battler's amounts, Duotone's
    /// cap and bank"; as the record keeps it).
    pub banked: u32,
    /// EVs in the game's order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def).
    pub evs: [u8; 6],
    /// Its four move slots (the game's move numbers, 0 = empty): a task's move is a star
    /// (crate::stars).
    pub moves: [u16; 4],
    /// Its species doesn't evolve any further (a star, crate::stars).
    pub fully_evolved: bool,
    /// Its rarity (0 plain, 1 Trained, 2 Gifted, 3 Champion, 4 Legendary: Gifted and up is a
    /// star, crate::stars).
    pub rarity: u8,
    /// Its ability (the game's number, 0 = none read): a Grow helper's (crate::picking).
    pub ability: u16,
}

/// What the rules ask the outside world about Pokémon.
///
/// Rust note: a *trait* is a list of abilities a type promises to have. The rules take a
/// `&dyn Dex` ("any type that has these abilities"), so the app can give them the real reader
/// and a test a small pretend one, and the rules can't tell the difference.
pub trait Dex {
    /// The facts of one stored Pokémon (`None`: the bytes don't read as a Pokémon; the rules
    /// then leave it alone: it doesn't work, and nothing is written to it).
    fn read(&self, mon: &MonBytes) -> Option<MonFacts>;
    /// Write work's results back into the record: `level`, `exp`, `banked` and `evs` from
    /// `facts` (the rest of `facts` is as `read` gave it). The bank is stored as the record
    /// keeps it, rounded down to whole [`Dex::bank_unit`]s (never up, unlike a battle's write:
    /// the reader's `whole_bank_units`); the store keeps the rest.
    fn write(&self, mon: &mut MonBytes, facts: &MonFacts);
    /// The EXP a Pokémon of this species and form needs for `level` (the engine's growth curves,
    /// `Lookup::exp_at`).
    fn exp_at(&self, species: u16, form: u8, level: u8) -> u32;
    /// The facts can be read now. The app's is not until the engine's species data has loaded
    /// (in the background at start): while not, the island isn't run ([`crate::Pocket::settle`]
    /// waits, so time away isn't lost to a dex that can read nobody) and island changes are
    /// refused (`NotReady`).
    fn ready(&self) -> bool {
        true
    }
    /// The bank's unit in the record: 32 EXP (docs/SAVE_BLOCK.md "Banked EXP": 16 bits of
    /// 32-EXP units; the reader's `bank_units`). What work banks under a unit is kept by the
    /// store beside the record (crate::store::Member::bank_rest), so writing never loses it.
    fn bank_unit(&self) -> u32;
}

/// The level `exp` EXP reaches on this species' curve (1–100).
pub fn level_for(dex: &dyn Dex, species: u16, form: u8, exp: u32) -> u8 {
    let mut level = 1;
    while level < 100 && dex.exp_at(species, form, level + 1) <= exp {
        level += 1;
    }
    level
}
