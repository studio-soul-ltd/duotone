//! Each trainer's Foe AI level and archetype (Engine 6), the affixes of its Pokémon (Engine 9)
//! and the badges the player has when meeting it (its EV ceiling, Pocket piece 7), from
//! `src/vgc/ai_levels.json`.
//!
//! That file is written by `tools/gen_ai_levels.py` (`make ai-levels`) from src/vgc/teams.json:
//! Gym trainers play at the Gym level, Gym Leaders / the Elite Four / the Champion at the Leader
//! level, everyone else at the Route level, a facility's trainers (Battle Subway, World
//! Tournament: no entries of their own) at the file's `facility` level; a Gym or Leader entry also
//! names its archetype. The host can't read files on a phone, so the table is compiled in (like the
//! name table): after `make ai-levels`, rebuild the engine library.

use std::collections::HashMap;
use std::sync::OnceLock;

use duo_engine::ai::{Archetype, Level, PickRules};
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
    /// The party slot it always brings and leads with (teams.json `leads_with`).
    #[serde(default)]
    leads_with: Option<usize>,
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
    facility: String,
    trainers: HashMap<String, Entry>,
    /// Every trainer with a party → badges when met (tools/gen_ai_levels.py `trainer_badges`).
    #[serde(default)]
    badges: HashMap<String, u8>,
    #[serde(default)]
    at_the_cap: AtTheCap,
}

/// The dungeon trainers: their teams stand at the player's level cap (docs/TEAMS.md "Dungeon
/// trainers").
#[derive(Deserialize, Default)]
struct AtTheCap {
    /// The level cap by badges.
    caps: Vec<u8>,
    trainers: Vec<u32>,
}

/// The parsed table: trainer id → (level, archetype), and the level of everyone not listed.
struct Table {
    default: Level,
    facility: Level,
    trainers: HashMap<u32, (Level, Archetype)>,
    affixes: HashMap<u32, Vec<Option<SlotAffixes>>>,
    leads_with: HashMap<u32, usize>,
    badges: HashMap<u32, u8>,
    at_the_cap: AtTheCap,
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
                let archetype = e.archetype.as_deref().map_or_default(Archetype::parse);
                Some((id.parse().ok()?, (level, archetype)))
            })
            .collect();
        let affixes = file
            .trainers
            .iter()
            .filter(|(_, e)| !e.affixes.is_empty())
            .filter_map(|(id, e)| Some((id.parse().ok()?, e.affixes.clone())))
            .collect();
        let leads_with =
            file.trainers.iter().filter_map(|(id, e)| Some((id.parse().ok()?, e.leads_with?))).collect();
        let badges = file.badges.iter().filter_map(|(id, &b)| Some((id.parse().ok()?, b))).collect();
        Table {
            default: Level::parse(&file.default).unwrap_or(Level::Route),
            facility: Level::parse(&file.facility).unwrap_or(Level::Gym),
            trainers,
            affixes,
            leads_with,
            badges,
            at_the_cap: file.at_the_cap,
        }
    })
}

/// A trainer's AI level and archetype (a trainer not in the table: the Route level, Balance).
pub fn for_trainer(trainer: u32) -> (Level, Archetype) {
    let t = table();
    t.trainers.get(&trainer).copied().unwrap_or((t.default, Archetype::Balance))
}

/// What this trainer has to do at a Pick four: the party slot it always leads with, and a Leader
/// always brings its Mega. By the table's level, like who picks four at all (host/pick.rs).
pub fn pick_rules(trainer: u32) -> PickRules {
    PickRules {
        leads_with: table().leads_with.get(&trainer).copied(),
        brings_mega: for_trainer(trainer).0 == Level::Leader,
    }
}

/// The AI level of every trainer met in a facility (`host::BattleKind::Facility`).
pub fn facility() -> Level {
    table().facility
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

/// The badges the player has when meeting this trainer: its Pokémon's EV ceiling
/// (crate::ev_ceiling). `None` = not in the table (no EVs given).
///
/// `lowest`: the lowest level on its team now. A dungeon trainer's lowest stands at the player's
/// level cap, so it says how far the player is: the fewest badges whose cap reaches it. (One with its
/// old fixed team, in a build without dungeon levels, comes out as in the table.)
pub fn badges_for(trainer: u32, lowest: u8) -> Option<u8> {
    let AtTheCap { caps, trainers } = &table().at_the_cap;
    if trainers.contains(&trainer) && !caps.is_empty() {
        let badges = caps.iter().position(|&cap| lowest <= cap).unwrap_or(caps.len() - 1);
        return Some(badges as u8);
    }
    table().badges.get(&trainer).copied()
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

    #[test]
    fn only_the_listed_leaders_always_lead_with_the_same_pokemon() {
        let mut told: Vec<u32> = table().leads_with.keys().copied().collect();
        told.sort_unstable();
        assert_eq!(
            told,
            [153, 155, 158, 159, 160, 767, 768, 769, 770, 771],
            "Elesa, Skyla, Clay, Drayden, Marlon, their Challenge Mode teams; more only with Playwright's yes"
        );
        assert_eq!(pick_rules(153).leads_with, Some(0)); // Pachirisu
        assert_eq!(pick_rules(158).leads_with, Some(0)); // Hippowdon
        assert_eq!(pick_rules(155).leads_with, Some(0)); // Ambipom
        assert_eq!(pick_rules(159).leads_with, Some(0)); // Altaria
        assert_eq!(pick_rules(160).leads_with, Some(0)); // Politoed
        assert_eq!(pick_rules(157).leads_with, None, "Roxie's Foongus has Rage Powder; she chooses freely");
    }

    #[test]
    fn leaders_and_nobody_else_always_bring_their_mega() {
        for leader in [153, 155, 158, 159, 160, 341, 767, 768, 769, 770, 771] {
            assert!(
                pick_rules(leader).brings_mega,
                "Elesa, Skyla, Clay, Drayden, Marlon, Iris, the first five's Challenge teams: {leader}"
            );
        }
        assert!(!pick_rules(171).brings_mega, "a Gym trainer");
        assert!(!pick_rules(164).brings_mega, "Route 20");
    }

    #[test]
    fn trainers_are_met_with_their_gyms_badges() {
        assert_eq!(badges_for(156, 17), Some(0)); // Cheren
        assert_eq!(badges_for(164, 50), Some(0), "Route 20, Floccesy side, whatever its level");
        assert_eq!(badges_for(16, 16), Some(0), "the Woods boss: its area's party, not the old trainer's");
        assert_eq!(badges_for(157, 24), Some(1)); // Roxie
        assert_eq!(badges_for(341, 65), Some(8)); // Champion Iris
    }

    #[test]
    fn a_dungeon_trainers_level_says_the_badges() {
        let AtTheCap { caps, trainers } = &table().at_the_cap;
        assert_eq!(caps.len(), 9);
        assert!(
            trainers.ends_with(&[16, 622]),
            "the bosses Dialga and Palkia too: their guards stand at the cap"
        );
        for &trainer in trainers {
            assert_eq!(badges_for(trainer, 14), table().badges.get(&trainer).copied(), "its fixed team");
            assert_eq!(badges_for(trainer, caps[0]), Some(0));
            assert_eq!(badges_for(trainer, caps[4]), Some(4));
            assert_eq!(badges_for(trainer, 90), Some(8), "after the League");
        }
    }
}
