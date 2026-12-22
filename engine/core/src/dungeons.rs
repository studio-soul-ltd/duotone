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
    /// Where in a run its roll fires (`{"at": "way_in"}`, `{"at": "flag", ...}`), or `None` for
    /// no roll: codebuild checks its shape, `crate::run_effects::check_roll_point` that it fits
    /// the dungeon's draw.
    #[serde(default)]
    pub roll_point: Option<RollPoint>,
}

/// A dungeon's roll point as far as the engine checks it: where (`way_in`, `flag`).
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
