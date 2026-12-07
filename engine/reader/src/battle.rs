//! The battle's own copy of a Pokémon: the clients' `BattleMon` (0x224 bytes in the game; the
//! emulator copies at least [`BATTLE_MON_MIN`]). What the battle panel and the engine's host read
//! ([`BattleMon::parse`]). Moved here from engine/host's gamemon.rs with the party Pokémon
//! ([`crate::mon`]) in Refactor 3.

use anyhow::{Result, bail};

use crate::bytes::{u16_at, u32_at};

/// The least of a `BattleMon` the emulator must copy (up to and including the form byte).
pub const BATTLE_MON_MIN: usize = 0x148;

/// The fields of a `BattleMon` the host reads (offsets: docs/BATTLE_ENGINE.md "The pieces").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BattleMon {
    /// +0x19: its ID in this battle (client 0: 0–5, client 1: 12–17 …).
    pub id: u8,
    pub species: u16,
    pub max_hp: u16,
    pub hp: u16,
    /// +0x12: held item as the battle has it (a Mega Stone shows 0 here: take the party's).
    pub item: u16,
    pub ability: u16,
    pub level: u8,
    /// 0 none, 1 PAR, 2 SLP, 3 FRZ, 4 BRN, 5 PSN: the first of the condition slots +0x1C + 4k
    /// (k = 1–5, the cont word: bits 0–2 its kind, 0 = unused) in use, as the game reads it.
    pub status: u8,
    /// +0x104: (move, PP), 14 bytes each, empty slots left out.
    pub moves: Vec<(u16, u8)>,
    /// +0x141: its form.
    pub form: u8,
}

impl BattleMon {
    pub fn parse(raw: &[u8]) -> Result<Self> {
        if raw.len() < BATTLE_MON_MIN {
            bail!("a BattleMon needs at least {BATTLE_MON_MIN:#x} bytes, got {:#x}", raw.len());
        }
        let moves = (0..4)
            .map(|k| (u16_at(raw, 0x104 + 14 * k), raw[0x104 + 14 * k + 2]))
            .filter(|m| m.0 != 0)
            .collect();
        Ok(BattleMon {
            id: raw[0x19],
            species: u16_at(raw, 0xC),
            max_hp: u16_at(raw, 0xE),
            hp: u16_at(raw, 0x10),
            item: u16_at(raw, 0x12),
            ability: u16_at(raw, 0x16),
            level: raw[0x18],
            // the index of the first condition slot in use, as the game's own
            // `BattleMon_GetPokeSick` (ov167 0x21BBAA8) finds it
            status: (1..=5u8).find(|&k| u32_at(raw, 0x1C + 4 * usize::from(k)) & 7 != 0).unwrap_or(0),
            moves,
            form: raw[0x141],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_battle_mon_reads_its_fields() {
        let mut raw = vec![0u8; BATTLE_MON_MIN];
        raw[0x19] = 13;
        raw[0xC..0xE].copy_from_slice(&498u16.to_le_bytes());
        raw[0xE..0x10].copy_from_slice(&20u16.to_le_bytes());
        raw[0x10..0x12].copy_from_slice(&18u16.to_le_bytes());
        raw[0x16..0x18].copy_from_slice(&66u16.to_le_bytes());
        raw[0x18] = 5;
        raw[0x1C + 4 * 4] = 1; // the fourth condition slot in use: burned
        raw[0x104..0x106].copy_from_slice(&52u16.to_le_bytes());
        raw[0x106] = 25;
        raw[0x141] = 1;
        let m = BattleMon::parse(&raw).unwrap();
        assert_eq!((m.id, m.species, m.max_hp, m.hp, m.ability, m.level), (13, 498, 20, 18, 66, 5));
        assert_eq!((m.status, m.form), (4, 1));
        assert_eq!(m.moves, vec![(52, 25)]);
        assert!(BattleMon::parse(&raw[..0x100]).is_err(), "too short");
    }
}
