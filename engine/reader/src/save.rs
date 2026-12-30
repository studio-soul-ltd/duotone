//! Where the game keeps its Pokémon in memory: a party, the save's data (kept whole in RAM), the
//! PC's boxes.
//!
//! - **A party**: `u32 capacity` (6), `u32 count`, then six 220-byte records. The menu
//!   mailbox's party screen gives its address (IRONMENU PartyData +0x00); the game keeps it in
//!   its save data at save +0x18E00.
//! - **The save data in RAM** ([`SaveInRam`]): found from the party's address (save +0x18E00).
//!   The boxes at save +0x400 (24 boxes of 0x1000 bytes: 30 records of 136 bytes), the badges at
//!   save +0x21104 (one bit each), the Pokédex at save +0x21400 (caught bits at +8, 0x54 bytes).
//! - **GameData** (the game's `GAMEDATA`): the field's player state sits at +0x114 in it, and its
//!   +0x194 points at the party (how the app finds the save from the player state).

use crate::memory::{GameMemory, in_main_ram};
use crate::mon::{BOX_SIZE, Mon, PARTY_SIZE, read_mon};

/// The record at `addr` (`party` = the 220-byte form, else the 136-byte box form) as a [`Mon`]
/// ([`read_mon`]: an empty slot is species 0); None when it can't be read or doesn't decrypt.
pub fn read_record(mem: &impl GameMemory, addr: u32, party: bool) -> Option<Mon> {
    read_mon(&mem.bytes(addr, if party { PARTY_SIZE } else { BOX_SIZE })?)
}

/// A party as the game lays it out.
pub const PARTY_CAPACITY: u32 = 6;
pub const PARTY_HEADER: u32 = 8;

/// One Pokémon read from memory: where its record is, and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub addr: u32,
    pub mon: Mon,
}

/// The party at `addr`: None unless it looks like one (capacity 6, count 0–6). Slots that don't
/// decrypt (stale memory) read as empty [`Mon`]s, so slot numbers stay the game's.
pub fn read_party(mem: &impl GameMemory, addr: u32) -> Option<Vec<Found>> {
    if !in_main_ram(addr) || mem.u32_at(addr)? != PARTY_CAPACITY {
        return None;
    }
    let count = mem.u32_at(addr + 4)?;
    if count > PARTY_CAPACITY {
        return None;
    }
    Some(
        (0..count)
            .map(|k| {
                let at = addr + PARTY_HEADER + PARTY_SIZE as u32 * k;
                Found { addr: at, mon: read_record(mem, at, true).unwrap_or_default() }
            })
            .collect(),
    )
}

/// The save's data, kept whole in RAM by the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveInRam {
    pub base: u32,
}

impl SaveInRam {
    /// The main save's data, whole.
    pub const BYTES: usize = 0x2_6000;
    pub const PARTY: u32 = 0x18E00;
    pub const BOXES: u32 = 0x400;
    pub const BOX_BYTES: u32 = 0x1000;
    pub const BOX_COUNT: u32 = 24;
    pub const BOX_SLOTS: u32 = 30;
    pub const BADGES: u32 = 0x21104;
    pub const DEX: u32 = 0x21400;
    pub const DEX_CAUGHT: u32 = 8;
    pub const DEX_BYTES: u32 = 0x54;

    /// From the party's address in it.
    pub fn from_party(party: u32) -> Option<SaveInRam> {
        let base = party.checked_sub(Self::PARTY)?;
        (in_main_ram(base) && in_main_ram(base + Self::DEX + Self::DEX_CAUGHT + Self::DEX_BYTES))
            .then_some(SaveInRam { base })
    }

    pub fn party_addr(&self) -> u32 {
        self.base + Self::PARTY
    }

    /// The record of box `b` (0–23), slot `k` (0–29).
    pub fn box_record(&self, b: u32, k: u32) -> u32 {
        self.base + Self::BOXES + Self::BOX_BYTES * b + BOX_SIZE as u32 * k
    }

    /// The 30 Pokémon of box `b` (empty slots as empty [`Mon`]s); None for a box past 23.
    pub fn read_box(&self, mem: &impl GameMemory, b: u32) -> Option<Vec<Found>> {
        (b < Self::BOX_COUNT).then(|| {
            (0..Self::BOX_SLOTS)
                .map(|k| {
                    let at = self.box_record(b, k);
                    Found { addr: at, mon: read_record(mem, at, false).unwrap_or_default() }
                })
                .collect()
        })
    }

    /// How many of the eight Unova badges the player has.
    pub fn badge_count(&self, mem: &impl GameMemory) -> Option<u32> {
        mem.u8_at(self.base + Self::BADGES).map(u8::count_ones)
    }

    /// Has the Pokédex `species` as caught? (bit species − 1 of the caught bits)
    pub fn dex_caught(&self, mem: &impl GameMemory, species: u16) -> Option<bool> {
        let bit = u32::from(species.checked_sub(1)?);
        if bit / 8 >= Self::DEX_BYTES {
            return None;
        }
        let byte = mem.u8_at(self.base + Self::DEX + Self::DEX_CAUGHT + bit / 8)?;
        Some(byte >> (bit % 8) & 1 != 0)
    }
}

/// The game's GameData, found from the field's player state inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameData {
    pub base: u32,
}

impl GameData {
    pub const PLAYER_STATE: u32 = 0x114;
    pub const PARTY_POINTER: u32 = 0x194;

    pub fn from_player_state(player_state: u32) -> Option<GameData> {
        let base = player_state.checked_sub(Self::PLAYER_STATE)?;
        in_main_ram(base).then_some(GameData { base })
    }

    /// The party it points at (the save's copy: [`SaveInRam::from_party`]).
    pub fn party_addr(&self, mem: &impl GameMemory) -> Option<u32> {
        mem.pointer_at(self.base + Self::PARTY_POINTER)
    }

    pub fn save(&self, mem: &impl GameMemory) -> Option<SaveInRam> {
        SaveInRam::from_party(self.party_addr(mem)?)
    }
}
