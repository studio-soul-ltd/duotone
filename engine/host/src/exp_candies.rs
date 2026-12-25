//! The EXP candies (docs/ITEMS.md "The EXP candies"): an item that gives a Pokémon a flat amount of
//! EXP. Pure rules, as [`crate::candies`]: EXP goes in, how much it gets and the level it reaches
//! come out.
//!
//! - [`exp_of`]: what an item gives, by its number (`"exp": 4000` on its entry in `src/items.json`).
//! - [`gain`]: how much of it this Pokémon gets, or why none ([`NotAble`]).
//!
//! The game has the same rule for when it carries the candy out (src/code/field/exp_candies.cpp);
//! this one is for the screen that shows what will happen, and for whoever asks without the game.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use anyhow::{Context, Result};
use duo_engine::own_items;

/// Why a candy gives a Pokémon nothing. The item isn't spent then.
// Rust note: `= 1` … fix the numbers the app gets (`reason as u8`; 0 is "ABLE" there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum NotAble {
    /// There is no Pokémon (an empty slot; only the C API meets this one).
    NoPokemon = 1,
    /// An Egg.
    Egg = 2,
    /// The Pokémon is at the level cap (or over it), or at Lv. 100.
    AtCap = 3,
}

/// What a candy does for a Pokémon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gain {
    /// The EXP it gets: the candy's, or what is left up to the level cap.
    pub exp: u32,
    /// The level it has then.
    pub level: u8,
}

/// What `amount` Exp. Points do for a Pokémon with `exp` at `level`, under the level cap (100 =
/// none): never past the cap's first EXP. `exp_at` = the first EXP of a level, for its species.
// Rust note: `impl Fn(u8) -> u32` takes any function or closure of that shape.
pub fn gain(
    amount: u32,
    exp: u32,
    level: u8,
    egg: bool,
    cap: u8,
    exp_at: impl Fn(u8) -> u32,
) -> Result<Gain, NotAble> {
    if egg {
        return Err(NotAble::Egg);
    }
    let cap = cap.min(100);
    let most = exp_at(cap);
    if level >= cap || exp >= most {
        return Err(NotAble::AtCap);
    }
    let now = exp.saturating_add(amount).min(most);
    let mut reached = level;
    while reached < cap && exp_at(reached + 1) <= now {
        reached += 1;
    }
    Ok(Gain { exp: now - exp, level: reached })
}

/// Which items are EXP candies, from src/items.json's text: item number → its EXP. An `exp` that
/// doesn't read is an error, not ignored.
pub fn parse(text: &str) -> Result<BTreeMap<u16, u32>> {
    let mut out = BTreeMap::new();
    for (id, item) in own_items::rows(text)? {
        let Some(exp) = item.get("exp") else { continue };
        // (16 bits: the game's table, items_data.h kExpCandies)
        let exp = exp.as_u64().and_then(|e| u16::try_from(e).ok()).filter(|e| *e > 0);
        let exp = exp.with_context(|| format!("item {id} ({}): exp is 1-{}", item["name"], u16::MAX))?;
        out.insert(id, u32::from(exp));
    }
    Ok(out)
}

/// The EXP an item (the game's item number) gives; `None` for every other item. Read once; a
/// src/items.json that doesn't read (this file's tests and tools/items.py rule it out) has none.
pub fn exp_of(item: u16) -> Option<u32> {
    static CANDIES: OnceLock<Option<BTreeMap<u16, u32>>> = OnceLock::new();
    CANDIES.get_or_init(|| parse(own_items::DATA).ok()).as_ref()?.get(&item).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The medium fast curve: a level's first EXP is its cube.
    fn cube(level: u8) -> u32 {
        u32::from(level).pow(3)
    }

    #[test]
    fn the_real_file_has_five_sizes_that_grow() {
        let candies = parse(own_items::DATA).unwrap();
        assert_eq!(candies.keys().copied().collect::<Vec<_>>(), [717, 718, 719, 720, 721], "saves keep ids");
        assert!(candies.values().copied().collect::<Vec<_>>().is_sorted_by(|a, b| a < b), "{candies:?}");
        for (id, exp) in &candies {
            assert_eq!(exp_of(*id), Some(*exp));
        }
        assert_eq!((exp_of(50), exp_of(699)), (None, None), "a Rare Candy, an EV candy");
    }

    #[test]
    fn a_broken_entry_is_an_error() {
        let file =
            |exp: &str| parse(&format!(r#"{{"first_id": 639, "items": [{{"name": "A", "exp": {exp}}}]}}"#));
        assert_eq!(file("250").unwrap()[&639], 250);
        for bad in ["0", "-1", "65536", "\"250\"", "null"] {
            assert!(file(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn no_level_one_level_and_several() {
        // Lv. 10 has 1000, Lv. 11 1331, Lv. 12 1728
        assert_eq!(gain(250, 1000, 10, false, 100, cube), Ok(Gain { exp: 250, level: 10 }));
        assert_eq!(gain(331, 1000, 10, false, 100, cube), Ok(Gain { exp: 331, level: 11 }), "just enough");
        assert_eq!(gain(4000, 1000, 10, false, 100, cube), Ok(Gain { exp: 4000, level: 17 }));
    }

    #[test]
    fn it_stops_at_the_level_cap() {
        assert_eq!(gain(4000, 1000, 10, false, 12, cube), Ok(Gain { exp: 728, level: 12 }));
        assert_eq!(gain(40_000, 990_000, 99, false, 100, cube), Ok(Gain { exp: 10_000, level: 100 }));
        for (exp, level, cap) in [(1728, 12, 12), (2000, 12, 12), (3375, 15, 12), (1_000_000, 100, 100)] {
            assert_eq!(gain(250, exp, level, false, cap, cube), Err(NotAble::AtCap), "Lv. {level} of {cap}");
        }
    }

    #[test]
    fn an_egg_takes_none() {
        assert_eq!(gain(250, 1, 1, true, 100, cube), Err(NotAble::Egg));
    }
}
