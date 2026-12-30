//! The battle data in memory: every Pokémon, move, ability, item and condition, read once from
//! a folder of JSON files (battler's `battle-data/data` layout).
//!
//! Based on `battler-local-data`'s `LocalDataStore` (MIT, © Jackson Nestelroad), without its
//! descriptions part: that part pulls in battler's whole networking stack (tokio, TLS, a WAMP
//! server), which made our library 52 MB and wouldn't build for Android. It's also our one place
//! to lay Duotone's own data over battler's later (our moves, abilities, changed numbers).

use std::collections::HashMap;
use std::path::Path;
use std::sync::{PoisonError, RwLock};

use anyhow::{Context, Result};
use battler_data::{
    AbilityData, ClauseData, ConditionData, DataStore, Id, ItemData, ItemFlag, ItemTarget, MoveData,
    MoveSource, PartitionedAliases, ResourceType, SpeciesData, TypeChart, deserialize_aliases,
};
use serde::de::DeserializeOwned;

/// All the battle data, in memory.
pub struct Data {
    type_chart: TypeChart,
    aliases: PartitionedAliases,
    clauses: HashMap<Id, ClauseData>,
    conditions: HashMap<Id, ConditionData>,
    /// The conditions of affixes made stronger by a player's EVs (`affixswiftg3e126`), each built
    /// the first time a battle asks for it ([`Data::affix_with_evs`]) and kept.
    // Rust note: an `RwLock` lets many threads read at once and one write (the Foe AI plays its
    // look-ahead on other threads, and `get_condition` takes `&self`).
    affixes_with_evs: RwLock<HashMap<Id, ConditionData>>,
    abilities: HashMap<Id, AbilityData>,
    items: HashMap<Id, ItemData>,
    moves: HashMap<Id, MoveData>,
    species: HashMap<Id, SpeciesData>,
}

/// Reads one JSON file into any type that serde can build.
///
/// Rust note: `<T: DeserializeOwned>` makes this function *generic*: it works for any type `T`
/// that can be read from JSON, and the compiler makes a copy of it for each type we use.
fn read<T: DeserializeOwned>(root: &Path, file: &str) -> Result<T> {
    let path = root.join(file);
    // Read the whole file first, then parse it: `from_reader` on a bare `File` asks the system
    // for one byte at a time (several million calls for the whole folder: ~2.3 s; now ~0.25 s).
    let bytes = std::fs::read(&path).with_context(|| format!("can't open {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("can't read {}", path.display()))
}

/// Reads every file in a folder (each a JSON object of id → entry) into one table.
fn read_dir<T: DeserializeOwned>(root: &Path, dir: &str) -> Result<HashMap<Id, T>> {
    let mut table = HashMap::new();
    let entries = root.join(dir).read_dir().with_context(|| format!("can't list {dir}/"))?;
    for entry in entries {
        let path = entry?.path();
        if path.is_file() {
            let part: HashMap<String, T> =
                read(root, &format!("{dir}/{}", path.file_name().unwrap_or_default().to_string_lossy()))?;
            // Rust note: `extend` adds every (key, value) pair an iterator gives; `map` turns
            // each String key into battler's `Id` on the way.
            table.extend(part.into_iter().map(|(k, v)| (Id::from(k), v)));
        }
    }
    Ok(table)
}

/// Duotone's own items (`data/items.json`, compiled in): Bag items battler names but can't use.
const OUR_ITEMS: &str = include_str!("../data/items.json");
/// Duotone's own move rules (`data/moves.json`, compiled in): Quick Guard / Wide Guard failing
/// when used in a row in triple battles, and the moves battler's data has a mistake in.
const OUR_MOVES: &str = include_str!("../data/moves.json");

/// One of battler's folders (items, moves) with ours laid over it: each of our entries is merged
/// into battler's entry of the same id (or added when battler has none).
///
/// Rust note: `T: DeserializeOwned` again makes this work for items and moves alike; the folder
/// is read as plain JSON values first so ours can be merged in before the real types are built.
fn overlaid<T: DeserializeOwned>(root: &Path, dir: &str, ours: &str, name: &str) -> Result<HashMap<Id, T>> {
    let mut raw: HashMap<Id, serde_json::Value> = read_dir(root, dir)?;
    let ours: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(ours).with_context(|| format!("data/{name}"))?;
    for (key, value) in ours {
        if key.starts_with('_') {
            continue; // "_doc"
        }
        // Rust note: `entry(…).or_insert(…)` gives the value for a key, adding one when it's missing
        merge(raw.entry(Id::from(key)).or_insert(serde_json::Value::Null), value);
    }
    raw.into_iter()
        .map(|(id, v)| {
            let entry = serde_json::from_value(v).with_context(|| format!("{dir} {id}"))?;
            Ok((id, entry))
        })
        .collect()
}

/// Duotone's ball rule (docs/BATTLE_ENGINE.md "Plan: balls in wild doubles"): a Poké Ball aims at
/// the foe the player picks (battler's `Foe`: the host sends its position), not battler's (and Gen
/// 5's) lone foe (`IsolatedFoe`, which refuses a ball at two wild Pokémon). A ball whose foe has
/// left the field by the time it is thrown goes to the other foe (our fork's `get_item_target`).
/// battler's Premier Ball (and Safari Ball) names no target at all, so it could never be used.
fn balls_aim_at_a_foe(mut items: HashMap<Id, ItemData>) -> HashMap<Id, ItemData> {
    for item in items.values_mut() {
        if item.flags.contains(&ItemFlag::Ball) {
            item.target = Some(ItemTarget::Foe);
        }
    }
    items
}

/// The moves each Pokémon learns by level in Duotone (`data/level_moves.json`, compiled in; made by
/// tools/engine/level_moves.py): battler's id of the species → of the move → the levels.
const LEVEL_MOVES: &str = include_str!("../data/level_moves.json");

/// Duotone's level-up moves in the place of battler's (the newest games'): the game teaches its own
/// moves in a battle, and one the engine doesn't learn with it can't be used until the next battle.
/// A species the table doesn't have (none the game has) keeps battler's.
fn learn_as_the_game_does(mut species: HashMap<Id, SpeciesData>) -> Result<HashMap<Id, SpeciesData>> {
    let mut table: HashMap<String, serde_json::Value> =
        serde_json::from_str(LEVEL_MOVES).context("data/level_moves.json")?;
    table.remove("_doc");
    for (name, learned) in table {
        let learned: HashMap<String, Vec<u8>> =
            serde_json::from_value(learned).with_context(|| format!("data/level_moves.json {name}"))?;
        // (a form that only looks different, as Burmy's, is its species to battler)
        let Some(mon) = species.get_mut(&Id::from(name)) else { continue };
        // Rust note: `retain` keeps only the entries its test says yes to: here the ways to learn a
        // move that aren't a level, and then the moves that still have a way
        mon.learnset.retain(|_, ways| {
            ways.retain(|way| !matches!(way, MoveSource::Level(_)));
            !ways.is_empty()
        });
        for (mv, levels) in learned {
            mon.learnset.entry(mv).or_default().extend(levels.into_iter().map(MoveSource::Level));
        }
    }
    Ok(species)
}

/// Lays `ours` over `base`: objects key by key (recursively; a `null` takes the key away), anything
/// else replaced.
fn merge(base: &mut serde_json::Value, ours: serde_json::Value) {
    match (base, ours) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                if v.is_null() {
                    b.remove(&k);
                    continue;
                }
                merge(b.entry(k).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, o) => *b = o,
    }
}

impl Data {
    /// Reads the data folder (about 0.25 s on the Mac).
    pub fn load(root: &Path) -> Result<Self> {
        anyhow::ensure!(root.is_dir(), "battle data folder {} doesn't exist", root.display());
        let mut conditions: HashMap<Id, ConditionData> = read(root, "conditions.json")?;
        // The "bases" are shared effects moves / abilities / items build on; battler looks them
        // up as conditions.
        for bases in ["move-bases.json", "ability-bases.json", "item-bases.json"] {
            conditions.extend(read::<HashMap<Id, ConditionData>>(root, bases)?);
        }
        // Duotone's affixes (Engine 9): a condition for each at each grade, kept on its Pokémon
        // by our fork (one with a player's EVs in is built when asked for: `affix_with_evs`).
        conditions.extend(crate::affixes::conditions()?);
        // The run effects (docs/DUNGEON_REVAMP.md): one condition each, and one format rule each
        // that puts it on at the battle's start (crate::run_effects).
        conditions.extend(crate::run_effects::conditions()?);
        let mut clauses: HashMap<Id, ClauseData> = read(root, "clauses.json")?;
        clauses.extend(crate::run_effects::clauses()?);
        Ok(Self {
            type_chart: read(root, "type-chart.json")?,
            aliases: deserialize_aliases(read(root, "aliases.json")?),
            clauses,
            conditions,
            affixes_with_evs: RwLock::default(),
            abilities: read_dir(root, "abilities")?,
            items: balls_aim_at_a_foe(overlaid(root, "items", OUR_ITEMS, "items.json")?),
            moves: overlaid(root, "moves", OUR_MOVES, "moves.json")?,
            species: learn_as_the_game_does(read_dir(root, "mons")?)?,
        })
    }
}

impl Data {
    /// The condition of an affix at a strength that isn't laid in the table: one with a player's
    /// EVs counted (crate::affixes::rules says why the strength is in the name). `None`: `id`
    /// isn't such a name.
    fn affix_with_evs(&self, id: &Id) -> Result<Option<ConditionData>> {
        if !id.as_ref().starts_with("affix") {
            return Ok(None);
        }
        // Rust note: a lock is "poisoned" when a thread stopped while holding it; the map is
        // only ever added to, so what is in it is still good: `into_inner` takes it anyway.
        if let Some(built) = self.affixes_with_evs.read().unwrap_or_else(PoisonError::into_inner).get(id) {
            return Ok(Some(built.clone()));
        }
        // (two threads that miss at the same moment both build it: the same condition twice,
        // and the second insert changes nothing)
        let Some(built) = crate::affixes::condition(id.as_ref())? else { return Ok(None) };
        self.affixes_with_evs
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone(), built.clone());
        Ok(Some(built))
    }
}

/// The ids in a table whose entry passes `filter`.
fn ids<T>(table: &HashMap<Id, T>, filter: &dyn Fn(&T) -> bool) -> Vec<Id> {
    table.iter().filter(|(_, v)| filter(v)).map(|(id, _)| id.clone()).collect()
}

// Rust note: `impl DataStore for Data` fills in battler's `DataStore` *trait* (a list of
// functions a type promises to have) for our type, so battler can read its data from it.
impl DataStore for Data {
    fn all_ability_ids(&self, filter: &dyn Fn(&AbilityData) -> bool) -> Result<Vec<Id>> {
        Ok(ids(&self.abilities, filter))
    }
    fn all_item_ids(&self, filter: &dyn Fn(&ItemData) -> bool) -> Result<Vec<Id>> {
        Ok(ids(&self.items, filter))
    }
    fn all_move_ids(&self, filter: &dyn Fn(&MoveData) -> bool) -> Result<Vec<Id>> {
        Ok(ids(&self.moves, filter))
    }
    fn all_species_ids(&self, filter: &dyn Fn(&SpeciesData) -> bool) -> Result<Vec<Id>> {
        Ok(ids(&self.species, filter))
    }
    fn get_type_chart(&self) -> Result<TypeChart> {
        Ok(self.type_chart.clone())
    }
    fn translate_alias(&self, kind: ResourceType, id: &Id) -> Result<Option<Id>> {
        Ok(self.aliases.get(kind, id).cloned())
    }
    fn get_ability(&self, id: &Id) -> Result<Option<AbilityData>> {
        Ok(self.abilities.get(id).cloned())
    }
    fn get_clause(&self, id: &Id) -> Result<Option<ClauseData>> {
        Ok(self.clauses.get(id).cloned())
    }
    fn get_condition(&self, id: &Id) -> Result<Option<ConditionData>> {
        match self.conditions.get(id) {
            Some(condition) => Ok(Some(condition.clone())),
            None => self.affix_with_evs(id),
        }
    }
    fn get_item(&self, id: &Id) -> Result<Option<ItemData>> {
        Ok(self.items.get(id).cloned())
    }
    fn get_move(&self, id: &Id) -> Result<Option<MoveData>> {
        Ok(self.moves.get(id).cloned())
    }
    fn get_species(&self, id: &Id) -> Result<Option<SpeciesData>> {
        Ok(self.species.get(id).cloned())
    }
}
