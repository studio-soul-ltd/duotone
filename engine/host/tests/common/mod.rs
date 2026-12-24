//! Helpers shared by the translator's test files (Rust note: a folder `tests/common/` with a
//! `mod.rs` isn't a test binary of its own; each test file takes it with `mod common;`).

/// One of our battle texts' numbers by key (src/text/battle.json `part` "set" or "std"): what the
/// build writes and the translator sends.
pub fn ours(part: &str, key: &str) -> u32 {
    let v: serde_json::Value =
        serde_json::from_str(include_str!("../../../../src/text/battle.json")).unwrap();
    v[part][key]["line"].as_u64().unwrap() as u32
}
