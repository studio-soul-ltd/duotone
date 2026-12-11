//! What the tests share: a pretend [`Dex`] and quick ways to make Pokémon and islands.
//!
//! The real records are encrypted (the game data reader decodes them); the pretend one keeps the
//! facts in plain bytes (the bank rounded to 32-EXP units, as the record does), so a test can make a Pokémon in one line and read back what work did.

// Rust note: each file in tests/ is its own program and uses only some of these helpers; this
// stops the compiler warning about the ones a program doesn't use.
#![allow(dead_code)]

use duo_pocket::catalog::Catalog;
use duo_pocket::{Context, Dex, Limits, MonBytes, MonFacts, Pocket, Stat, Type};

/// The bank's unit, as in the real record (docs/SAVE_BLOCK.md "Banked EXP").
pub const BANK_UNIT: u32 = 32;

/// Byte 135 marks a record the pretend dex can read.
const READABLE: u8 = 0xA5;

/// A day's start, in Unix seconds.
pub const T0: i64 = 1_800_000_000;
pub const MIN: u64 = 60;
pub const HOUR: u64 = 3600;

/// The pretend dex: facts in plain bytes, every species on the cube curve (level³).
pub struct PretendDex;

impl Dex for PretendDex {
    fn read(&self, mon: &MonBytes) -> Option<MonFacts> {
        if mon[135] != READABLE {
            return None;
        }
        let u16_at = |k: usize| u16::from_le_bytes([mon[k], mon[k + 1]]);
        let u32_at = |k: usize| u32::from_le_bytes([mon[k], mon[k + 1], mon[k + 2], mon[k + 3]]);
        let mut evs = [0u8; 6];
        evs.copy_from_slice(&mon[16..22]);
        Some(MonFacts {
            species: u16_at(0),
            form: mon[2],
            types: [Type(mon[3]), Type(mon[4])],
            base_exp: u16_at(5),
            level: mon[7],
            exp: u32_at(8),
            banked: u32_at(12),
            evs,
        })
    }

    fn write(&self, mon: &mut MonBytes, f: &MonFacts) {
        mon[7] = f.level;
        mon[8..12].copy_from_slice(&f.exp.to_le_bytes());
        // as the real record: the bank in whole units of 32 (what's under a unit is lost)
        let banked = f.banked / BANK_UNIT * BANK_UNIT;
        mon[12..16].copy_from_slice(&banked.to_le_bytes());
        mon[16..22].copy_from_slice(&f.evs);
    }

    fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
        u32::from(level).pow(3)
    }

    fn bank_unit(&self) -> u32 {
        BANK_UNIT
    }
}

/// A Pokémon of `types` at `level` (its EXP the level's least), base EXP 60.
pub fn mon(species: u16, types: [Type; 2], level: u8) -> MonBytes {
    let mut m = [0u8; 136];
    m[0..2].copy_from_slice(&species.to_le_bytes());
    m[3] = types[0].0;
    m[4] = types[1].0;
    m[5..7].copy_from_slice(&60u16.to_le_bytes());
    m[7] = level;
    m[8..12].copy_from_slice(&u32::from(level).pow(3).to_le_bytes());
    m[135] = READABLE;
    m
}

pub fn grass(level: u8) -> MonBytes {
    mon(540, [Type::GRASS, Type::BUG], level)
}

pub fn fire(level: u8) -> MonBytes {
    mon(498, [Type::FIRE, Type::FIRE], level)
}

pub fn electric(level: u8) -> MonBytes {
    mon(522, [Type::ELECTRIC, Type::ELECTRIC], level)
}

/// The facts of a stored or handed-back record.
pub fn facts(mon: &MonBytes) -> MonFacts {
    PretendDex.read(mon).expect("readable")
}

pub static CATALOG: std::sync::LazyLock<Catalog> = std::sync::LazyLock::new(Catalog::stand_in);
pub static DEX: PretendDex = PretendDex;

/// A context with these limits (badges 0 unless said).
pub fn ctx(level_cap: u8, ev_ceiling: u16, badges: u8) -> Context<'static> {
    Context { catalog: &CATALOG, dex: &DEX, limits: Limits { level_cap, ev_ceiling, badges } }
}

/// The usual: cap 100, ceiling 252, no badges.
pub fn open() -> Context<'static> {
    ctx(100, 252, 0)
}

/// A pocket whose island opened at T0 with a Speed machine.
pub fn island() -> Pocket {
    let mut p = Pocket::new();
    p.open_island(T0, 0, Stat::Speed).unwrap();
    p
}

/// Station numbers on a new island.
pub const FARM: u8 = 0;
pub const MINE: u8 = 1;
pub const BENCH: u8 = 2;
pub const MACHINE: u8 = 3;

/// Run the clock on by `seconds` of live time (the app open), one tick a minute, then settle.
pub fn live(p: &mut Pocket, from: u64, seconds: u64, c: &Context) {
    let mut t = 0;
    while t < seconds {
        t = (t + MIN).min(seconds);
        let now = from + t;
        p.tick(T0 + now as i64, now);
        p.settle(c);
    }
}
