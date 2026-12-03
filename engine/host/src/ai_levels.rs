//! Each trainer's Foe AI level and archetype (Engine 6), and the affixes of its Pokémon
//! (Engine 9), from `src/vgc/ai_levels.json`.
//!
//! That file is written by `tools/gen_ai_levels.py` (`make ai-levels`) from src/vgc/teams.json:
//! Gym trainers play at the Gym level, Gym Leaders / the Elite Four / the Champion at the Leader
//! level, everyone else at the Route level; a Gym or Leader entry also names its archetype. The
//! host can't read files on a phone, so the table is compiled in (like the name table): after
//! `make ai-levels`, rebuild the engine library.

use std::collections::HashMap;
use std::sync::OnceLock;

use duo_engine::ai::{Archetype, Level};
use serde::Deserialize;

/// The table as written (compiled in).
const TABLE: &str = include_str!("../../../src/vgc/ai_levels.json");

#[derive(Deserialize)]
struct Entry {
    level: String,
    #[serde(default)]
    archetype: Option<String>,
    /// Engine 9: affixes by party slot (src/vgc/teams.json `affixes`).
    #[serde(default)]
    affixes: Vec<Option<SlotAffixes>>,
}

/// One trainer Pokémon's hand-set rarity and affixes (keys; "veteran:Normal" names the type).
#[derive(Deserialize, Clone, Debug)]
pub struct SlotAffixes {
    /// The game's species number in that slot (a check: Pick four may reorder the team).
    pub species: u16,
    pub rarity: String,
    #[serde(default)]
    pub list: Vec<String>,
}

#[derive(Deserialize)]
struct File {
    default: String,
    trainers: HashMap<String, Entry>,
}

/// The parsed table: trainer id → (level, archetype), and the level of everyone not listed.
struct Table {
    default: Level,
    trainers: HashMap<u32, (Level, Archetype)>,
    affixes: HashMap<u32, Vec<Option<SlotAffixes>>>,
}

fn table() -> &'static Table {
    // Rust note: `OnceLock` holds a value made the first time it's asked for (here: the parsed
    // JSON), then hands out the same one; safe to share between threads.
    static TABLE_CELL: OnceLock<Table> = OnceLock::new();
    TABLE_CELL.get_or_init(|| {
        let file: File = serde_json::from_str(TABLE).expect("src/vgc/ai_levels.json is valid");
        let trainers = file
            .trainers
            .iter()
            .filter_map(|(id, e)| {
                let level = Level::parse(&e.level)?;
                let archetype = e.archetype.as_deref().map(Archetype::parse).unwrap_or_default();
                Some((id.parse().ok()?, (level, archetype)))
            })
            .collect();
        let affixes = file
            .trainers
            .iter()
            .filter(|(_, e)| !e.affixes.is_empty())
            .filter_map(|(id, e)| Some((id.parse().ok()?, e.affixes.clone())))
            .collect();
        Table { default: Level::parse(&file.default).unwrap_or(Level::Route), trainers, affixes }
    })
}

/// A trainer's AI level and archetype (a trainer not in the table: the Route level, Balance).
pub fn for_trainer(trainer: u32) -> (Level, Archetype) {
    let t = table();
    t.trainers.get(&trainer).copied().unwrap_or((t.default, Archetype::Balance))
}

/// A trainer's Pokémon's hand-set affixes (Engine 9): by its party slot when the species there
/// matches, else the first slot with that species. `None` = plain.
pub fn affixes_for(trainer: u32, slot: usize, species: u16) -> Option<&'static SlotAffixes> {
    let list = table().affixes.get(&trainer)?;
    let at = list.get(slot).and_then(|a| a.as_ref()).filter(|a| a.species == species);
    at.or_else(|| list.iter().flatten().find(|a| a.species == species))
}

/// A trainer's hand-set affixes by party slot alone (tools without the game's species numbers:
/// the difficulty check, whose teams are in the trainer's own order).
pub fn affixes_by_slot(trainer: u32, slot: usize) -> Option<&'static SlotAffixes> {
    table().affixes.get(&trainer)?.get(slot)?.as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cheren_is_a_leader_his_gym_trainers_gym_route_trainers_route() {
        assert_eq!(for_trainer(156), (Level::Leader, Archetype::Balance)); // Leader Cheren
        assert_eq!(for_trainer(171).0, Level::Gym); // Aspertia Gym
        assert_eq!(for_trainer(164).0, Level::Route); // Route 20
        assert_eq!(for_trainer(157), (Level::Leader, Archetype::Setup)); // Leader Roxie
    }
}
