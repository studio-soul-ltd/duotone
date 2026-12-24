//! The name table: the game's numbers ↔ battler's names.
//!
//! The game keeps numbers in its RAM (species 6 form 1, move 52, item 660, nature 3); battler
//! takes names ("Charizard-Mega-X", "Ember", "Charizardite X", "Adamant"). This module turns one
//! into the other, both ways.
//!
//! The table is `engine/core/data/names.json`, written by `tools/engine/names.py` from our own
//! data files (src/species, src/moves, src/abilities, src/types.json, PokeAPI's item list): never
//! edit it by hand, rerun the tool. It is compiled into the crate, so [`Names::builtin`] needs no
//! files at run time. Special cases (Nidoran⑮ = "Nidoran-F", Unown's letters, Arceus's types,
//! Vivillon's patterns, …) are handled by the tool; docs/BATTLE_ENGINE.md "Engine 2" lists them.
//!
//! Lookups from a name ignore case, spaces and punctuation the way battler does ("Charizard Mega X"
//! finds "Charizard-Mega-X"), so a name read back from battler's log or results always matches.

use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use battler::{Gender, Nature, Type};
use serde::Deserialize;

/// The table as the tool writes it.
///
/// Rust note: `include_str!` pastes a file's text into the program when it's compiled. The path
/// is relative to this source file. Change the JSON and the next build picks it up.
const BUILTIN: &str = include_str!("../data/names.json");

/// battler's id rule (battler-data `normalize_id`): keep ASCII letters and digits, lowercase.
/// "Charizard-Mega-X" and "charizard mega x" both become "charizardmegax".
pub fn battler_id(name: &str) -> String {
    // Rust note: `chars()` walks a string one character at a time; `filter` keeps the ones the
    // test says yes to and `map` changes each one. `collect` builds a new `String` from them.
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// One row of the JSON file: a game number, battler's name, and our own name when it differs.
///
/// Rust note: `#[serde(default)]` lets a field be missing from the JSON (it then gets its
/// `Default`, here `None`).
#[derive(Debug, Clone, Deserialize)]
struct Row {
    id: u16,
    battler: Option<String>,
    /// battler's own spelling, when it can't be asked for by it ("Poké Radar": battler's id
    /// rule drops the "é", so the table asks for "Poke Radar"; results still say "Poké Radar").
    #[serde(default)]
    shown: Option<String>,
    #[serde(default)]
    game: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct SpeciesRow {
    species: u16,
    form: u8,
    battler: String,
    #[serde(default)]
    shown: Option<String>,
    #[serde(default)]
    game: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct File {
    species: Vec<SpeciesRow>,
    moves: Vec<Row>,
    abilities: Vec<Row>,
    items: Vec<Row>,
    natures: Vec<String>,
    types: Vec<String>,
    genders: Vec<String>,
}

/// Numbers to names and back for one kind of thing (moves, abilities or items).
#[derive(Debug, Clone, Default)]
pub struct Table {
    names: HashMap<u16, String>,
    ids: HashMap<String, u16>,
    /// Our own name, when it differs from battler's ("King’s Rock" with a curly apostrophe).
    game_names: HashMap<u16, String>,
}

impl Table {
    /// Adds (or replaces) one entry. For a name already taken by another number, the first
    /// number keeps the way back (names → numbers).
    pub fn add(&mut self, id: u16, battler: &str) {
        self.names.insert(id, battler.to_owned());
        // Rust note: `entry(..).or_insert(..)` inserts only when the key isn't there yet.
        self.ids.entry(battler_id(battler)).or_insert(id);
    }

    /// battler's name for a game number (`None`: unknown number, or battler has no such thing).
    pub fn name(&self, id: u16) -> Option<&str> {
        // Rust note: `map(String::as_str)` turns `Option<&String>` into `Option<&str>`.
        self.names.get(&id).map(String::as_str)
    }

    /// The game number for one of battler's names (any spelling battler would accept).
    pub fn id(&self, name: &str) -> Option<u16> {
        self.ids.get(&battler_id(name)).copied()
    }

    /// Our own name for a number (the game's spelling), falling back to battler's.
    pub fn game_name(&self, id: u16) -> Option<&str> {
        self.game_names.get(&id).map(String::as_str).or_else(|| self.name(id))
    }

    /// Every game number in the table, in order.
    pub fn ids(&self) -> Vec<u16> {
        let mut ids: Vec<u16> = self.names.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

/// The whole name table.
#[derive(Debug, Clone)]
pub struct Names {
    species: HashMap<(u16, u8), String>,
    species_ids: HashMap<String, (u16, u8)>,
    species_game: HashMap<(u16, u8), String>,
    pub moves: Table,
    pub abilities: Table,
    pub items: Table,
    /// Items the game has but battler doesn't (key items like the Seal Bag, the currency items):
    /// known, and nothing in a battle ([`Names::held_item`]).
    pub items_not_in_battler: Vec<u16>,
    natures: Vec<Nature>,
    types: Vec<Type>,
    genders: Vec<Gender>,
}

impl Names {
    /// The table compiled into the crate (data/names.json).
    pub fn builtin() -> Result<Self> {
        Self::from_json(BUILTIN).context("data/names.json")
    }

    /// battler's name for what a Pokémon holds: `None` for nothing (0) and for an item battler
    /// doesn't have, which does nothing in a battle (the game keeps it on the Pokémon). Fails on a
    /// number the table doesn't know.
    pub fn held_item(&self, item: u16) -> Result<Option<&str>> {
        if item == 0 || self.items_not_in_battler.contains(&item) {
            return Ok(None);
        }
        self.items.name(item).map(Some).with_context(|| format!("item {item}"))
    }

    /// A table from JSON in the tool's format.
    pub fn from_json(text: &str) -> Result<Self> {
        let file: File = serde_json::from_str(text)?;
        let mut names = Names {
            species: HashMap::new(),
            species_ids: HashMap::new(),
            species_game: HashMap::new(),
            moves: Table::default(),
            abilities: Table::default(),
            items: Table::default(),
            items_not_in_battler: Vec::new(),
            natures: Vec::new(),
            types: Vec::new(),
            genders: Vec::new(),
        };
        for row in file.species {
            names.add_species(row.species, row.form, &row.battler);
            if let Some(shown) = &row.shown {
                names.species_ids.entry(battler_id(shown)).or_insert((row.species, row.form));
            }
            if let Some(game) = row.game {
                names.species_game.insert((row.species, row.form), game);
            }
        }
        // Rust note: a `for` over a tuple array: each element is (the rows, the table to fill).
        for (rows, table, are_items) in [
            (file.moves, &mut names.moves, false),
            (file.abilities, &mut names.abilities, false),
            (file.items, &mut names.items, true),
        ] {
            for row in rows {
                match &row.battler {
                    Some(battler) => table.add(row.id, battler),
                    None if are_items => names.items_not_in_battler.push(row.id),
                    None => bail!("{} has no battler name", row.id),
                }
                if let Some(shown) = &row.shown {
                    table.ids.entry(battler_id(shown)).or_insert(row.id);
                }
                if let Some(game) = row.game {
                    if row.battler.is_none() {
                        // battler has no name for it: ours is the only one to find it by
                        table.ids.entry(battler_id(&game)).or_insert(row.id);
                    }
                    table.game_names.insert(row.id, game);
                }
            }
        }
        // battler's own enums, read from their names: an unknown name is an error here, at
        // load time, rather than in the middle of a battle.
        names.natures = parse_all(&file.natures, "nature")?;
        names.types = parse_all(&file.types, "type")?;
        names.genders = parse_all(&file.genders, "gender")?;
        if names.natures.len() != 25 {
            bail!("{} natures, the game has 25", names.natures.len());
        }
        Ok(names)
    }

    /// Adds (or replaces) a species / form. The first (species, form) with a name keeps the way
    /// back: Vivillon's Meadow pattern is both form 0 and form 6, and "Vivillon" gives form 0.
    pub fn add_species(&mut self, species: u16, form: u8, battler: &str) {
        self.species.insert((species, form), battler.to_owned());
        self.species_ids.entry(battler_id(battler)).or_insert((species, form));
    }

    /// battler's name for a species and form ("Charizard-Mega-X" for 6 / 1).
    pub fn species(&self, species: u16, form: u8) -> Option<&str> {
        self.species.get(&(species, form)).map(String::as_str)
    }

    /// The game's species and form for one of battler's names.
    pub fn species_id(&self, name: &str) -> Option<(u16, u8)> {
        self.species_ids.get(&battler_id(name)).copied()
    }

    /// Our own name for a species / form ("Mega Charizard X", "Nidoran⑮"), else battler's.
    pub fn species_game_name(&self, species: u16, form: u8) -> Option<&str> {
        self.species_game.get(&(species, form)).map(String::as_str).or_else(|| self.species(species, form))
    }

    /// Every (species, form) in the table, in order.
    pub fn species_forms(&self) -> Vec<(u16, u8)> {
        let mut all: Vec<(u16, u8)> = self.species.keys().copied().collect();
        all.sort_unstable();
        all
    }

    /// The game's nature number (0 Hardy … 24 Quirky) as battler's nature.
    pub fn nature(&self, id: u8) -> Option<Nature> {
        // Rust note: `usize::from` widens a `u8` to the type used for indexes; it can't fail.
        self.natures.get(usize::from(id)).copied()
    }

    /// battler's nature as the game's number.
    pub fn nature_id(&self, nature: Nature) -> Option<u8> {
        // Rust note: `position` gives the index of the first match; `?`-free conversions to a
        // smaller number use `try_from`, which fails rather than cutting the number short.
        self.natures.iter().position(|n| *n == nature).and_then(|i| u8::try_from(i).ok())
    }

    /// The game's type number (src/types.json: 0 Normal … 17 Fairy) as battler's type.
    pub fn type_of(&self, id: u8) -> Option<Type> {
        self.types.get(usize::from(id)).copied()
    }

    /// battler's type as the game's number. battler's "None" (typeless: Struggle) has no game
    /// type; the game shows Struggle as Normal, so it becomes 0.
    pub fn type_id(&self, typ: Type) -> Option<u8> {
        if typ == Type::None {
            return Some(0);
        }
        self.types.iter().position(|t| *t == typ).and_then(|i| u8::try_from(i).ok())
    }

    /// The game's gender (0 male, 1 female, 2 none) as battler's.
    pub fn gender(&self, id: u8) -> Option<Gender> {
        self.genders.get(usize::from(id)).copied()
    }

    /// battler's gender as the game's number.
    pub fn gender_id(&self, gender: Gender) -> Option<u8> {
        self.genders.iter().position(|g| *g == gender).and_then(|i| u8::try_from(i).ok())
    }
}

/// Reads battler enums (natures, types, genders) from their names.
///
/// Rust note: `T: serde::de::DeserializeOwned` = "any type serde can read from JSON". battler's
/// enums can, so one function serves all three. `serde_json::Value::from(name)` makes a JSON
/// string to read from.
fn parse_all<T: serde::de::DeserializeOwned>(names: &[String], what: &str) -> Result<Vec<T>> {
    names
        .iter()
        .map(|n| {
            serde_json::from_value(serde_json::Value::from(n.as_str()))
                .with_context(|| format!("unknown {what} {n:?}"))
        })
        // Rust note: collecting an iterator of `Result`s into `Result<Vec<_>>` stops at the first
        // error and returns it; otherwise it gives the whole list.
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_follow_battlers_rule() {
        assert_eq!(battler_id("Charizard-Mega-X"), "charizardmegax");
        assert_eq!(battler_id("Flabébé"), "flabb"); // battler drops accented letters too
        assert_eq!(battler_id("Farfetch’d"), "farfetchd");
    }

    #[test]
    fn the_builtin_table_loads() {
        let names = Names::builtin().unwrap();
        assert_eq!(names.species(6, 1), Some("Charizard-Mega-X"));
        assert_eq!(names.species(29, 0), Some("Nidoran-F"));
        assert_eq!(names.species_game_name(29, 0), Some("Nidoran⑮"));
        assert_eq!(names.species_id("charizard mega x"), Some((6, 1)));
        assert_eq!(names.species_id("Vivillon"), Some((666, 0)));
        assert_eq!(names.moves.name(52), Some("Ember"));
        assert_eq!(names.moves.id("ember"), Some(52));
        assert_eq!(names.abilities.name(66), Some("Blaze"));
        assert_eq!(names.items.name(1), Some("Master Ball"));
        // an item battler doesn't have is found by our own name
        assert_eq!((names.items.id("Ragged Tooth"), names.items.name(690)), (Some(690), None));
        assert_eq!(names.nature(3), Some(Nature::Adamant));
        assert_eq!(names.nature_id(Nature::Quirky), Some(24));
        assert_eq!(names.type_of(17), Some(Type::Fairy));
        assert_eq!(names.type_id(Type::None), Some(0));
        assert_eq!(names.gender(1), Some(Gender::Female));
    }

    #[test]
    fn extra_items_can_be_added() {
        let mut names = Names::builtin().unwrap();
        // our Mega Stones are built in (src/items.json); a later item can still be added
        assert_eq!(names.items.id("Charizardite X"), Some(641));
        names.items.add(900, "Sachet");
        assert_eq!(names.items.id("Sachet"), Some(900));
    }
}
