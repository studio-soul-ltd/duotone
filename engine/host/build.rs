//! Build script: the dungeons' wild settings come from the area files (src/areas/*.json), so a
//! new dungeon needs no code (docs/BATTLE_ENGINE.md "Dungeon wild battles").
//!
//! Rust note: a `build.rs` runs before the crate compiles. It writes `areas.json` into `OUT_DIR`
//! (one JSON array, one object per area file) and `src/dungeons.rs` pastes it in with
//! `include_str!`. `rerun-if-changed` on the folder makes cargo run it again whenever a file there
//! changes.
//!
//! Only the parts the host reads go in: each area's `zone`, `name`, `wild` and `dungeon`, with every key
//! starting with `_` (our notes, `_doc`) left out at any depth. The rest of an area file (the map,
//! the boss, its lines …) is for the ROM build, not the app. So the program carries no more than
//! it uses, and the public source (tools/release/export_public.py) can carry the same trimmed
//! areas and still build the very same library.

use std::path::Path;

use serde_json::{Map, Value};

/// The keys of an area file the host reads (engine/host/src/dungeons.rs; `dungeon`: the dungeon
/// whose room it is, for the run's effects, src/runs.rs).
const KEEP: [&str; 4] = ["zone", "name", "wild", "dungeon"];

/// `v` without any `_`-prefixed key, at every depth.
fn without_notes(v: &Value) -> Value {
    match v {
        Value::Object(m) => Value::Object(
            m.iter()
                .filter(|(k, _)| !k.starts_with('_'))
                .map(|(k, x)| (k.clone(), without_notes(x)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(without_notes).collect()),
        other => other.clone(),
    }
}

/// An area file's text → the trimmed object (`None` for a file that isn't a JSON object).
fn trim(text: &str) -> Option<Value> {
    let Value::Object(area) = serde_json::from_str::<Value>(text).ok()? else { return None };
    let mut out = Map::new();
    for k in KEEP {
        if let Some(v) = area.get(k) {
            out.insert(k.to_owned(), without_notes(v));
        }
    }
    Some(Value::Object(out))
}

fn main() {
    let dir = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../src/areas");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<_> = std::fs::read_dir(&dir).map_or_default(|d| {
        d.filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect()
    });
    files.sort();
    let areas: Vec<Value> = files
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .map(|t| trim(&t).unwrap_or_else(|| panic!("an area file in {} isn't a JSON object", dir.display())))
        .collect();
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("areas.json");
    std::fs::write(out, serde_json::to_string(&areas).unwrap()).unwrap();
}
