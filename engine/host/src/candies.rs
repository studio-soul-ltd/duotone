//! The candies (docs/ITEMS.md "The candies"): an item that gives a Pokémon EVs in one stat. Pure
//! rules: EVs go in, how many more comes out; nothing here knows the Bag, the game or the screen.
//!
//! - [`candy_of`]: what an item gives ([`Candy`]), by its number.
//! - [`gain`]: how many EVs this candy gives this Pokémon, or why none ([`NotAble`]).
//!
//! **Where an item gets its rule:** `"evs": {"stat": "spa", "amount": 12}` on its entry in
//! `src/items.json`: a new candy, or another amount, is a change there and nothing here.
//!
//! **How many fit** is not decided here either: the EV ceiling is [`crate::ev_ceiling`]'s, and
//! what one stat may still take (252 a stat, 510 in all) is [`duo_pocket::growth::ev_room`], the
//! rule of battles, the island's machines and the stat training.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, ensure};
use duo_engine::own_items;
use duo_pocket::growth::{self, EV_STAT_MAX};
use serde_json::Value;

/// The words src/items.json uses for the stats, in the game's order (HP, Attack, Defense, Speed,
/// Sp. Atk, Sp. Def): a word's place is the stat's number everywhere here and in the app
/// (`DUO_EV_*`).
pub const STATS: [&str; 6] = ["hp", "atk", "def", "spe", "spa", "spd"];

/// What a candy gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candy {
    /// The stat, 0–5 ([`STATS`]).
    pub stat: usize,
    /// The EVs it gives when they all fit.
    pub amount: u16,
}

/// Why a candy gives a Pokémon nothing. The item isn't spent then.
// Rust note: `= 1` … fix the numbers the app gets (`reason as u8`; 0 is "ABLE" there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum NotAble {
    /// There is no Pokémon (an empty slot; only the C API meets this one).
    NoPokemon = 1,
    /// An Egg.
    Egg = 2,
    /// The stat has all the EVs it can ever hold (252).
    StatFull = 3,
    /// The stat is at the player's EV ceiling (or over it): another badge raises it.
    AtCeiling = 4,
    /// The six stats together have all the EVs they can (510).
    TotalFull = 5,
}

/// How many EVs `candy` gives a Pokémon with these (six stats, the game's order) under the
/// player's `ceiling`: all of them, or as many as fit; never 0 (that is a [`NotAble`]).
pub fn gain(candy: Candy, evs: &[u16; 6], egg: bool, ceiling: u16) -> Result<u16, NotAble> {
    if egg {
        return Err(NotAble::Egg);
    }
    let now = evs[candy.stat];
    let room = growth::ev_room(now, evs.iter().sum(), ceiling);
    match candy.amount.min(room) {
        // Rust note: the arms with `if` are tried from the top, so the first true reason is said.
        0 if now >= EV_STAT_MAX => Err(NotAble::StatFull),
        0 if now >= ceiling => Err(NotAble::AtCeiling),
        0 => Err(NotAble::TotalFull),
        fits => Ok(fits),
    }
}

/// Which items are candies, from src/items.json's text: item number → what it gives. An `evs` that
/// doesn't read is an error, not ignored.
pub fn parse(text: &str) -> Result<BTreeMap<u16, Candy>> {
    let mut out = BTreeMap::new();
    for (id, item) in own_items::rows(text)? {
        let Some(evs) = item.get("evs") else { continue };
        let candy = candy_from_json(evs).with_context(|| format!("item {id} ({}): evs", item["name"]))?;
        out.insert(id, candy);
    }
    Ok(out)
}

fn candy_from_json(evs: &Value) -> Result<Candy> {
    let word = evs["stat"].as_str().context("no stat")?;
    let stat = STATS.iter().position(|s| *s == word);
    let stat = stat.with_context(|| format!("{word:?} isn't a stat ({})", STATS.join(", ")))?;
    let amount = evs["amount"].as_u64().context("no amount")?;
    ensure!((1..=u64::from(EV_STAT_MAX)).contains(&amount), "the amount is 1-{EV_STAT_MAX}");
    Ok(Candy { stat, amount: amount as u16 })
}

/// What an item (the game's item number) gives; `None` for every item that is no candy. Read once;
/// a src/items.json that doesn't read (this file's tests and tools/items.py rule it out) has none.
pub fn candy_of(item: u16) -> Option<Candy> {
    static CANDIES: OnceLock<Option<BTreeMap<u16, Candy>>> = OnceLock::new();
    CANDIES.get_or_init(|| parse(own_items::DATA).ok()).as_ref()?.get(&item).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ev_ceiling;

    const SPA: Candy = Candy { stat: 4, amount: 12 };

    #[test]
    fn the_real_file_has_every_stat_in_three_sizes() {
        let candies = parse(own_items::DATA).unwrap();
        for (stat, word) in STATS.iter().enumerate() {
            let mut sizes: Vec<u16> = candies.values().filter(|c| c.stat == stat).map(|c| c.amount).collect();
            assert_eq!(sizes.len(), 3, "{word}");
            sizes.dedup();
            assert!(sizes.is_sorted() && sizes.len() == 3, "{word}: small, regular, large");
        }
        for (id, c) in &candies {
            assert_eq!(c.amount % 4, 0, "item {id}: the stat formula counts EVs in fours");
            assert_eq!(candy_of(*id), Some(*c));
        }
        assert_eq!(candy_of(50), None, "the game's Rare Candy is not ours");
    }

    #[test]
    fn a_broken_entry_is_an_error() {
        let file =
            |evs: &str| parse(&format!(r#"{{"first_id": 639, "items": [{{"name": "A", "evs": {evs}}}]}}"#));
        assert_eq!(file(r#"{"stat": "spa", "amount": 12}"#).unwrap()[&639], SPA);
        for bad in [
            r#"{"stat": "spatk", "amount": 12}"#,
            r#"{"stat": "spa", "amount": 0}"#,
            r#"{"stat": "spa", "amount": 253}"#,
            r#"{"stat": "spa"}"#,
            "12",
        ] {
            assert!(file(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn all_of_it_or_what_fits() {
        assert_eq!(gain(SPA, &[0; 6], false, 32), Ok(12));
        assert_eq!(gain(SPA, &[0, 0, 0, 0, 25, 0], false, 32), Ok(7), "up to the ceiling");
        assert_eq!(gain(SPA, &[0, 0, 0, 0, 245, 0], false, 252), Ok(7), "up to 252");
        assert_eq!(gain(SPA, &[252, 252, 0, 0, 0, 0], false, 252), Ok(6), "up to 510 in all");
        // the other stats' EVs don't count against this one but for the 510
        assert_eq!(gain(SPA, &[32, 32, 32, 32, 0, 32], false, 32), Ok(12));
    }

    #[test]
    fn nothing_fits_and_why() {
        assert_eq!(gain(SPA, &[0; 6], true, 252), Err(NotAble::Egg));
        assert_eq!(gain(SPA, &[0, 0, 0, 0, 32, 0], false, 32), Err(NotAble::AtCeiling));
        assert_eq!(
            gain(SPA, &[0, 0, 0, 0, 40, 0], false, 32),
            Err(NotAble::AtCeiling),
            "over it: kept, no more"
        );
        assert_eq!(gain(SPA, &[0, 0, 0, 0, 252, 0], false, 252), Err(NotAble::StatFull));
        assert_eq!(gain(SPA, &[0, 0, 0, 0, 255, 0], false, 32), Err(NotAble::StatFull), "an old save's 255");
        assert_eq!(gain(SPA, &[252, 252, 6, 0, 0, 0], false, 252), Err(NotAble::TotalFull));
    }

    #[test]
    fn the_ceiling_is_the_badges() {
        let large = Candy { stat: 4, amount: 32 };
        let with =
            |badges| gain(large, &[0, 0, 0, 0, 20, 0], false, ev_ceiling::for_player(false, Some(badges)));
        assert_eq!((with(0), with(1)), (Ok(12), Ok(32)));
        assert_eq!(gain(large, &[0; 6], false, ev_ceiling::for_player(true, Some(0))), Ok(32));
    }
}
