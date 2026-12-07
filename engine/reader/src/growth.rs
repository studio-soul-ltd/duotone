//! Levels and stats a box Pokémon doesn't store (Gen 5's formulas).
//!
//! A box record has no battle stats part ([`crate::mon::Mon::party`] is false), so its level
//! comes from its EXP and its species' growth rate (battle_data.tsv W lines), and its stats from
//! its base stats (B lines), IVs, EVs and nature, as the game works them out when it takes the
//! Pokémon out of the box. [`fill_box_mon`] does both with the loaded tables.

use crate::mon::Mon;
use crate::tables::Tables;

/// EXP needed for `level` at growth rate `rate` (0 medium fast, 1 erratic, 2 fluctuating,
/// 3 medium slow, 4 fast, 5 slow: the personal data's byte 21). Unknown rates count as 0.
pub fn exp_for_level(rate: u8, level: u8) -> u32 {
    let n = i64::from(level);
    let cube = n * n * n;
    let exp = match rate {
        1 if n <= 50 => cube * (100 - n) / 50,
        1 if n <= 68 => cube * (150 - n) / 100,
        1 if n <= 98 => cube * ((1911 - 10 * n) / 3) / 500,
        1 => cube * (160 - n) / 100,
        2 if n <= 15 => cube * ((n + 1) / 3 + 24) / 50,
        2 if n <= 36 => cube * (n + 14) / 50,
        2 => cube * (n / 2 + 32) / 50,
        3 => (6 * cube / 5 - 15 * n * n + 100 * n - 140).max(0),
        4 => 4 * cube / 5,
        5 => 5 * cube / 4,
        _ => cube,
    };
    // Rust note: `try_from` refuses a number that doesn't fit (a negative one here); none does,
    // but `unwrap_or` keeps the function from ever stopping the program.
    u32::try_from(exp).unwrap_or(0)
}

/// The level `exp` EXP reaches at growth rate `rate` (1–100), as the game counts it.
pub fn level_for_exp(rate: u8, exp: u32) -> u8 {
    let mut level = 1;
    while level < 100 && exp_for_level(rate, level + 1) <= exp {
        level += 1;
    }
    level
}

/// Stats in the game's order (HP, Atk, Def, Spe, SpA, SpD) from base stats in the same order,
/// IVs, EVs, nature and level. Shedinja (292) always has 1 HP.
pub fn stats_for(species: u16, base: [u8; 6], ivs: [u8; 6], evs: [u8; 6], nature: u8, level: u8) -> [u16; 6] {
    let mut out = [0u16; 6];
    let level = u32::from(level);
    // a nature raises one of Atk, Def, Spe, SpA, SpD by 10 % and lowers one (nature / 5 up,
    // nature % 5 down; the same one = no change)
    let (up, down) = (usize::from(nature % 25 / 5), usize::from(nature % 25 % 5));
    for k in 0..6 {
        let core = (2 * u32::from(base[k]) + u32::from(ivs[k]) + u32::from(evs[k]) / 4) * level / 100;
        if k == 0 {
            out[0] = if species == 292 { 1 } else { (core + level + 10) as u16 };
            continue;
        }
        let mut s = core + 5;
        // the game's stat order puts Speed third; a nature counts Atk, Def, Spe, SpA, SpD
        let n = k - 1;
        if up != down {
            if n == up {
                s = s * 11 / 10;
            } else if n == down {
                s = s * 9 / 10;
            }
        }
        out[k] = s as u16;
    }
    out
}

/// Fills a box Pokémon's level and stats (HP full, no status) from the tables; a party Pokémon
/// or a species the tables don't know is left as it is.
pub fn fill_box_mon(mon: &mut Mon, tables: &Tables) {
    if mon.party || !mon.is_some() {
        return;
    }
    let Some(sp) = tables.species.get(&mon.species) else { return };
    mon.level = level_for_exp(sp.growth, mon.experience);
    mon.stats = stats_for(mon.species, sp.base, mon.ivs, mon.evs, mon.nature, mon.level);
    mon.hp = mon.stats[0];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curves_meet_their_known_values() {
        // level 100 on each curve (Bulbapedia's table): 1,000,000 / 600,000 / 1,640,000 /
        // 1,059,860 / 800,000 / 1,250,000
        let at_100: Vec<u32> = (0..6).map(|r| exp_for_level(r, 100)).collect();
        assert_eq!(at_100, vec![1_000_000, 600_000, 1_640_000, 1_059_860, 800_000, 1_250_000]);
        assert_eq!(exp_for_level(3, 1), 0, "medium slow never goes below 0");
    }

    #[test]
    fn a_level_is_where_its_exp_starts() {
        for rate in 0..6 {
            for level in 2..=100u8 {
                let exp = exp_for_level(rate, level);
                assert_eq!(level_for_exp(rate, exp), level, "rate {rate} level {level}");
                assert_eq!(level_for_exp(rate, exp - 1), level - 1, "rate {rate} just under {level}");
            }
        }
    }

    #[test]
    fn stats_follow_the_games_formula() {
        // Garchomp, level 78, Adamant (+Atk -SpA): Bulbapedia's worked example
        let base = [108, 130, 95, 102, 80, 85]; // HP Atk Def Spe SpA SpD
        let ivs = [24, 12, 30, 5, 16, 23];
        let evs = [74, 190, 91, 23, 48, 84];
        let s = stats_for(445, base, ivs, evs, 3, 78);
        assert_eq!(s, [289, 278, 193, 171, 135, 171]);
        assert_eq!(stats_for(292, base, ivs, evs, 3, 78)[0], 1, "Shedinja");
    }
}
