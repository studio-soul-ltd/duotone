//! What the tests share: a pretend [`Dex`] and quick ways to make Pokémon and islands.
//!
//! The real records are encrypted (the game data reader decodes them); the pretend one keeps the
//! facts in plain bytes (the bank rounded to 32-EXP units, as the record does), so a test can make a Pokémon in one line and read back what work did.

// Rust note: each file in tests/ is its own program and uses only some of these helpers; this
// stops the compiler warning about the ones a program doesn't use.
#![allow(dead_code)]

use duo_pocket::catalog::Catalog;
use duo_pocket::{
    Cleared, Context, Dex, LandPlan, Limits, MonBytes, MonFacts, Pocket, Reach, Stat, Tile, Type,
};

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
            // (bytes 22–29 the moves, 30 fully evolved, 31 the rarity: crate::stars)
            moves: [u16_at(22), u16_at(24), u16_at(26), u16_at(28)],
            fully_evolved: mon[30] != 0,
            rarity: mon[31],
            // (bytes 32–33 the ability: crate::picking's Grow helpers)
            ability: u16_at(32),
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
pub static LAND: std::sync::LazyLock<LandPlan> = std::sync::LazyLock::new(LandPlan::stand_in);

/// The covered tiles of `land` a new island can clear (next to reached ground: D3), row by row.
pub fn reachable(plan: &LandPlan) -> Vec<Tile> {
    let land = plan.fresh_land();
    let reach = Reach::of(&land, &Cleared::default());
    let (w, h) = land.size();
    (0..h)
        .flat_map(|z| (0..w).map(move |x| (x, z)))
        .filter(|&t| land.obstacle_at(t).is_some() && reach.touches(t))
        .collect()
}

/// A context with these limits (badges 0 unless said).
pub fn ctx(level_cap: u8, ev_ceiling: u16, badges: u8) -> Context<'static> {
    Context {
        catalog: &CATALOG,
        dex: &DEX,
        limits: Limits { level_cap, ev_ceiling, badges, known: true },
        plan: &LAND,
    }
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

/// Station numbers on a new island (the station mine retired: the ore piece, F12).
pub const FARM: u8 = 0;
pub const BENCH: u8 = 1;
pub const MACHINE: u8 = 2;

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

/// The app's dex before the engine's data has loaded: it reads nobody.
pub struct Loading;

impl Dex for Loading {
    fn read(&self, _: &MonBytes) -> Option<MonFacts> {
        None
    }
    fn write(&self, _: &mut MonBytes, _: &MonFacts) {}
    fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
        u32::from(level).pow(3)
    }
    fn bank_unit(&self) -> u32 {
        32
    }
    fn ready(&self) -> bool {
        false
    }
}

/// Where section `tag`'s body starts in a store file's `bytes` (after the 14-byte head, each
/// section a u16 tag and a u32 length: duo_pocket::file). Panics when there's none.
pub fn section_body(bytes: &[u8], tag: u16) -> usize {
    let mut at = 14;
    while at < bytes.len() {
        let t = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let len = u32::from_le_bytes([bytes[at + 2], bytes[at + 3], bytes[at + 4], bytes[at + 5]]) as usize;
        if t == tag {
            return at + 6;
        }
        at += 6 + len;
    }
    panic!("no section {tag:#x}");
}

/// What the pouch was before 4c-3b: a material in the Crates and in the player's Materials
/// together (building pays from both; deliveries go into the Crates).
pub fn held(p: &Pocket, material: u16) -> u16 {
    let crates = p.island().map_or(0, |i| i.crates().count(duo_pocket::Thing::Material(material)));
    (crates + u32::from(p.materials().count(material))).min(u32::from(u16::MAX)) as u16
}

/// `n` of `material` into the Crates (through the Materials: the Crate Terminal's Put in).
pub fn stock(p: &mut Pocket, material: u16, n: u16, ctx: &Context) {
    p.add_material(material, n);
    assert_eq!(p.put_in(duo_pocket::Thing::Material(material), n, ctx), Ok(0), "all stocked");
}

/// A Pokémon with `ability` (the pretend dex reads it from bytes 32–33).
pub fn with_ability(mut m: MonBytes, ability: u16) -> MonBytes {
    m[32..34].copy_from_slice(&ability.to_le_bytes());
    m
}

/// Where section `tag`'s body starts in a store file, and its length (`None`: no such section).
/// Sections follow the 14-byte file head, each a u16 tag, a u32 length and its body.
pub fn section_at(bytes: &[u8], tag: u16) -> Option<(usize, usize)> {
    let mut at = 14;
    while at + 6 <= bytes.len() {
        let t = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let len = u32::from_le_bytes(bytes[at + 2..at + 6].try_into().ok()?) as usize;
        if t == tag {
            return Some((at + 6, len));
        }
        at += 6 + len;
    }
    None
}
