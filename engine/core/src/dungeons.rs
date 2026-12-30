//! The dungeons by id and key (`src/dungeons.json`, compiled in): the one reader of that file on
//! the engine's side. codebuild reads the same file for the game (`codebuild/src/dungeons.rs`:
//! its run flags and variables); here only what the engine needs to know a dungeon by: its **id**
//! (what record 4 and the emulator hand in) and its **key** (what the other data names it by:
//! the area files' `"dungeon"`, src/dungeon_effects.json's draw rules).
//!
//! The host adds each dungeon's rooms (its zones, from the area files: engine/host/src/dungeons.rs
//! `registry`).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// src/dungeons.json, compiled in.
const DUNGEONS: &str = include_str!("../../../src/dungeons.json");

/// One dungeon as the engine knows it. (The file holds more: its rooms by area name, run flags
/// and lines; serde leaves out what isn't named here.)
#[derive(Debug, Clone, Deserialize)]
pub struct Entry {
    /// Its number (append-only: saves keep it).
    pub id: u16,
    /// Its name in the data (`floccesy_woods`).
    pub key: String,
    /// The player's name for it.
    pub name: String,
    /// The name inside a sentence, where that isn't `name` itself (`the Rift Grotto`).
    #[serde(default)]
    place: Option<String>,
    /// Where in a run its Rolls fire (`{"at": "way_in"}`, `{"at": "flag", ...}`; empty: no Roll):
    /// codebuild checks the list's shape, `crate::run_effects::check_roll_points` that it fits the
    /// dungeon's draw.
    #[serde(default)]
    pub roll_points: Vec<RollPoint>,
}

/// One of a dungeon's Roll points as far as the engine checks it: where (`way_in`, `flag`).
#[derive(Debug, Clone, Deserialize)]
pub struct RollPoint {
    pub at: String,
}

#[derive(Deserialize)]
struct File {
    dungeons: Vec<Entry>,
    /// The run's words (`"lines"`: the scripts' and the app's card and badge).
    #[serde(default)]
    lines: BTreeMap<String, String>,
}

/// The whole file, read once.
fn file() -> &'static File {
    // Rust note: `OnceLock` builds the value the first time it's asked for, then hands out the
    // same one (safe across threads).
    static FILE: OnceLock<File> = OnceLock::new();
    FILE.get_or_init(|| {
        serde_json::from_str::<File>(DUNGEONS).expect("src/dungeons.json is valid (codebuild checks it)")
    })
}

/// Every dungeon, in the file's order.
pub fn all() -> &'static [Entry] {
    &file().dungeons
}

/// The run's words by name (src/dungeons.json `"lines"`: the app's card and badge read theirs
/// here, `crate::run_effects::view`).
pub fn lines() -> &'static BTreeMap<String, String> {
    &file().lines
}

/// The dungeon with this id.
pub fn by_id(id: u16) -> Option<&'static Entry> {
    all().iter().find(|d| d.id == id)
}

/// The dungeon with this key.
pub fn by_key(key: &str) -> Option<&'static Entry> {
    all().iter().find(|d| d.key == key)
}

/// The notice that a new badge opened dungeons again (src/dungeons.json's `again_one`, `again_many`;
/// "Floccesy Woods and the Rift Grotto are open again!"): bit `id - 1` of `reopened` for each, as the
/// game's IRONRUNS mailbox has them. None when none of the bits is a dungeon.
pub fn open_again(reopened: u32) -> Option<String> {
    let places: Vec<&str> = all()
        .iter()
        .filter(|d| (1..=32).contains(&d.id) && reopened >> (d.id - 1) & 1 != 0)
        .map(|d| d.place.as_deref().unwrap_or(&d.name))
        .collect();
    // Rust note: a slice pattern takes a list apart by its shape: `[most @ .., last]` is "all but
    // the last" and "the last".
    let (line, places) = match places.as_slice() {
        [] => return None,
        [one] => ("again_one", (*one).to_owned()),
        [most @ .., last] => ("again_many", format!("{} and {last}", most.join(", "))),
    };
    let text = lines()[line].replace("{places}", &places);
    let first = text.chars().next()?;
    Some(format!("{}{}", first.to_uppercase(), &text[first.len_utf8()..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_which_dungeons_are_open_again() {
        assert_eq!(open_again(0b11).unwrap(), "Floccesy Woods and the Rift Grotto are open again!");
        assert_eq!(open_again(0b01).unwrap(), "Floccesy Woods is open again!");
        assert_eq!(open_again(0b10).unwrap(), "The Rift Grotto is open again!");
        assert_eq!(open_again(0), None);
        assert_eq!(open_again(1 << 31), None, "no such dungeon");
    }
}
