//! Dungeon wild battles (docs/BATTLE_ENGINE.md "Dungeon wild battles"): an area file's `wild`
//! section (src/areas/*.json, pasted in by `build.rs`) may give its zone
//!
//! - `rarity`: percent per rarity for its wild Pokémon, instead of src/affixes.json's
//!   `wild_odds` (`Host::assign_affixes`);
//! - `rustling_rarity`: the same for a battle from its shaking grass / dust clouds (relay
//!   `levelCap` bit 14, docs/BATTLE_ENGINE.md "Shaking grass in the dungeons"); none = `rarity`;
//! - `rustling_sets`: hand sets for those battles' Pokémon, by species name (moves, held item,
//!   ability, nature, EVs; [`WildSet`]): the host gives them to the engine and has the emulator
//!   write them into the game's copies, so a caught one keeps its set (docs/BATTLE_ENGINE.md
//!   "Patch Pokémon with hand sets");
//! - `loot`: what a wild Pokémon defeated there drops: per rarity a number of `rolls`, each a
//!   `chance` in percent; each drop an item picked by `weight` among the `items` whose `min`
//!   rarity the Pokémon has. The translator says it ("The wild Bronzor dropped its Hard
//!   Stone!", our set message `loot_drop`) and the host has the relay put it in the bag.
//!
//! (`doubles` and `everywhere` are the game's side: src/code/field/dungeon.cpp and areagen.)
//! The relay tells the host the battle's zone (mailbox `levelCap` bits 16-27, bit 13 =
//! [`crate::mailbox::LEVEL_CAP_ZONE`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use duo_engine::affixes::Dice;
use serde_json::Value;

/// Every area file as one JSON array (written by build.rs).
const AREAS: &str = include_str!(concat!(env!("OUT_DIR"), "/areas.json"));

/// The rarity names in tier order (0 plain … 4 Legendary), as src/affixes.json names them.
pub const TIERS: [&str; 5] = ["plain", "trained", "gifted", "champion", "legendary"];

/// One dungeon's wild settings.
#[derive(Debug, Clone)]
pub struct Dungeon {
    pub zone: u16,
    pub name: String,
    /// Percent per rarity name (`None`: the usual `wild_odds`).
    pub rarity: Option<HashMap<String, f64>>,
    /// Percent per rarity for its shaking grass / dust clouds (`None`: `rarity`).
    pub rustling_rarity: Option<HashMap<String, f64>>,
    /// Hand sets for its shaking grass / dust cloud Pokémon, by species name (battler's
    /// spelling: any case, spaces and dashes ignored).
    pub rustling_sets: Vec<WildSet>,
    pub loot: Option<Loot>,
}

/// The game's nature names in its order (0 Hardy … 24 Quirky).
pub const NATURES: [&str; 25] = [
    "Hardy", "Lonely", "Brave", "Adamant", "Naughty", "Bold", "Docile", "Relaxed", "Impish", "Lax", "Timid",
    "Hasty", "Serious", "Jolly", "Naive", "Modest", "Mild", "Quiet", "Bashful", "Rash", "Calm", "Gentle",
    "Sassy", "Careful", "Quirky",
];

/// The EV names in the game's order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def).
pub const EV_NAMES: [&str; 6] = ["hp", "atk", "def", "spe", "spa", "spd"];

/// One hand set for a dungeon's shaking grass / dust cloud Pokémon (`wild.rustling_sets` in an
/// area file). Names as the lead writes them; the host turns them into numbers
/// (`Host::apply_dungeon_sets`). IVs are always 31 (src/patches/max_ivs.json gives every wild
/// Pokémon that anyway).
#[derive(Debug, Clone, PartialEq)]
pub struct WildSet {
    /// The species it is for (every form of it).
    pub species: String,
    /// Up to four moves, in order.
    pub moves: Vec<String>,
    /// Held item (`None`: keep what the game gave it).
    pub item: Option<String>,
    /// Ability (`None`: keep the game's).
    pub ability: Option<String>,
    /// The nature's number (0 Hardy … 24 Quirky; `None`: keep the game's).
    pub nature: Option<u8>,
    /// EVs in the game's order, HP always 0: the game's own copy keeps its maximum HP (the
    /// battle's HP bars and the engine must agree), so HP EVs are refused.
    pub evs: [u8; 6],
}

impl WildSet {
    fn from_json(species: &str, v: &Value) -> Result<WildSet> {
        let moves: Vec<String> = match v.get("moves") {
            None => Vec::new(),
            Some(m) => m
                .as_array()
                .context("moves isn't a list")?
                .iter()
                .map(|x| x.as_str().map(str::to_owned).context("a move isn't a name"))
                .collect::<Result<_>>()?,
        };
        if moves.len() > 4 {
            bail!("{} moves (at most 4)", moves.len());
        }
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        let nature = match text("nature") {
            None => None,
            Some(n) => Some(
                NATURES
                    .iter()
                    .position(|x| x.eq_ignore_ascii_case(&n))
                    .with_context(|| format!("no nature {n:?}"))? as u8,
            ),
        };
        let mut evs = [0u8; 6];
        if let Some(o) = v.get("evs").and_then(Value::as_object) {
            for (k, val) in o.iter().filter(|(k, _)| !k.starts_with('_')) {
                let at = EV_NAMES
                    .iter()
                    .position(|e| e.eq_ignore_ascii_case(k))
                    .with_context(|| format!("no stat {k:?} (one of {EV_NAMES:?})"))?;
                if at == 0 {
                    bail!("HP EVs can't be given: the game's copy keeps its own maximum HP");
                }
                let n = val.as_u64().with_context(|| format!("evs.{k} isn't a number"))?;
                if n > 252 {
                    bail!("evs.{k} = {n} (at most 252)");
                }
                evs[at] = n as u8;
            }
        }
        let total: u32 = evs.iter().map(|&e| u32::from(e)).sum();
        if total > 510 {
            bail!("{total} EVs in all (at most 510)");
        }
        Ok(WildSet {
            species: species.to_owned(),
            moves,
            item: text("item"),
            ability: text("ability"),
            nature,
            evs,
        })
    }

    /// Is this the set for a species of this name (battler's spelling rules)?
    pub fn is_for(&self, name: &str) -> bool {
        let id = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
        id(&self.species) == id(name)
    }
}

/// What its wild Pokémon drop.
#[derive(Debug, Clone)]
pub struct Loot {
    /// Per tier (0 plain … 4 Legendary): (chance per roll in percent, rolls).
    pub drops: [(f64, u32); 5],
    pub items: Vec<LootItem>,
}

/// One item a dungeon's Pokémon may drop.
#[derive(Debug, Clone, PartialEq)]
pub struct LootItem {
    /// The game's name ("Hard Stone").
    pub item: String,
    pub weight: u32,
    /// The lowest tier that may drop it.
    pub min: u8,
}

fn tier_of(name: &str) -> Result<u8> {
    // Rust note: `position` gives the index of the first match, as an `Option`.
    TIERS
        .iter()
        .position(|t| *t == name.to_lowercase())
        .map(|t| t as u8)
        .with_context(|| format!("no rarity {name:?} (one of {TIERS:?})"))
}

impl Dungeon {
    /// Reads one area file's dungeon settings (`None`: its `wild` has no `rarity`, `loot` or
    /// `rustling_sets`).
    pub fn from_area(area: &Value) -> Result<Option<Dungeon>> {
        let name = area.get("name").and_then(Value::as_str).unwrap_or("?").to_owned();
        let Some(wild) = area.get("wild") else { return Ok(None) };
        if wild.get("rarity").is_none() && wild.get("loot").is_none() && wild.get("rustling_sets").is_none() {
            return Ok(None);
        }
        let zone =
            area.get("zone").and_then(Value::as_u64).with_context(|| format!("area {name}: no zone"))? as u16;
        let rarity = odds(wild, "rarity", &name)?;
        let rustling_rarity = odds(wild, "rustling_rarity", &name)?;
        let mut rustling_sets = Vec::new();
        if let Some(o) = wild.get("rustling_sets").and_then(Value::as_object) {
            for (species, v) in o.iter().filter(|(k, _)| !k.starts_with('_')) {
                rustling_sets.push(
                    WildSet::from_json(species, v)
                        .with_context(|| format!("area {name}: wild.rustling_sets.{species}"))?,
                );
            }
        }
        let loot = match wild.get("loot") {
            None => None,
            Some(l) => Some(Loot::from_json(l).with_context(|| format!("area {name}: wild.loot"))?),
        };
        Ok(Some(Dungeon { zone, name, rarity, rustling_rarity, rustling_sets, loot }))
    }
}

/// An odds table (`wild.<key>`: percent per rarity name, the rest of a 100 plain), if there is one.
fn odds(wild: &Value, key: &str, name: &str) -> Result<Option<HashMap<String, f64>>> {
    let Some(o) = wild.get(key).and_then(Value::as_object) else { return Ok(None) };
    let mut odds = HashMap::new();
    for (k, v) in o.iter().filter(|(k, _)| !k.starts_with('_')) {
        tier_of(k).with_context(|| format!("area {name}: wild.{key}"))?;
        odds.insert(
            k.to_lowercase(),
            v.as_f64().with_context(|| format!("area {name}: wild.{key}.{k} isn't a number"))?,
        );
    }
    let total: f64 = odds.iter().filter(|(k, _)| *k != "plain").map(|(_, v)| v).sum();
    if total > 100.0 {
        bail!("area {name}: wild.{key} gives {total} % to rarities (at most 100)");
    }
    Ok(Some(odds))
}

impl Dungeon {
    /// The hand set for a shaking grass / dust cloud Pokémon of this species (battler's name).
    pub fn rustling_set(&self, species: &str) -> Option<&WildSet> {
        self.rustling_sets.iter().find(|s| s.is_for(species))
    }
}

impl Loot {
    fn from_json(l: &Value) -> Result<Loot> {
        let mut drops = [(0.0, 0); 5];
        if let Some(o) = l.get("drops").and_then(Value::as_object) {
            for (k, v) in o.iter().filter(|(k, _)| !k.starts_with('_')) {
                let chance = v.get("chance").and_then(Value::as_f64).unwrap_or(100.0);
                let rolls = v.get("rolls").and_then(Value::as_u64).unwrap_or(1) as u32;
                drops[tier_of(k)? as usize] = (chance, rolls.min(4));
            }
        }
        let mut items = Vec::new();
        for it in l.get("items").and_then(Value::as_array).context("no items list")? {
            let item = it.get("item").and_then(Value::as_str).context("an item without a name")?.to_owned();
            let weight = it.get("weight").and_then(Value::as_u64).unwrap_or(1) as u32;
            let min = match it.get("min").and_then(Value::as_str) {
                Some(m) => tier_of(m)?,
                None => 0,
            };
            items.push(LootItem { item, weight, min });
        }
        Ok(Loot { drops, items })
    }

    /// What one Pokémon of rarity `tier` drops (item names, maybe none), from `seed`.
    pub fn roll(&self, tier: u8, seed: u64) -> Vec<&str> {
        let mut dice = Dice::new(seed);
        let (chance, rolls) = self.drops[usize::from(tier.min(4))];
        // Rust note: `filter` keeps the items this tier may drop.
        let pool: Vec<&LootItem> = self.items.iter().filter(|i| i.min <= tier && i.weight > 0).collect();
        let total: u64 = pool.iter().map(|i| u64::from(i.weight)).sum();
        let mut out = Vec::new();
        for _ in 0..rolls {
            if total == 0 || dice.percent() >= chance {
                continue;
            }
            let mut x = dice.below(total);
            for i in &pool {
                if x < u64::from(i.weight) {
                    out.push(i.item.as_str());
                    break;
                }
                x -= u64::from(i.weight);
            }
        }
        out
    }
}

/// A battle's loot: the dungeon's table with its items as the game's numbers, and the battle's
/// seed (the same battle drops the same things: replays, Engine 11).
#[derive(Debug, Clone)]
pub struct LootRoller {
    pub loot: &'static Loot,
    pub ids: HashMap<String, u16>,
    pub seed: u64,
}

impl LootRoller {
    /// The battle's loot from a dungeon (`None` when it has no loot). Items the names don't know
    /// are left out (the build and a test check them).
    pub fn new(dungeon: &'static Dungeon, names: &duo_engine::names::Names, seed: u64) -> Option<LootRoller> {
        let loot = dungeon.loot.as_ref()?;
        let ids =
            loot.items.iter().filter_map(|i| Some((i.item.clone(), names.items.id(&i.item)?))).collect();
        Some(LootRoller { loot, ids, seed })
    }

    /// The game's item numbers one defeated Pokémon (its ID in the battle, its rarity) drops.
    pub fn drops(&self, ident: u32, tier: u8) -> Vec<u16> {
        let seed = self.seed ^ u64::from(ident + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        self.loot.roll(tier, seed).into_iter().filter_map(|n| self.ids.get(n).copied()).collect()
    }
}

/// Every dungeon of the area files (read once). A broken file is left out with its error in
/// [`errors`] (the build checks the same files: src/events/zz_areas.py).
pub fn all() -> &'static [Dungeon] {
    &loaded().0
}

/// What went wrong reading the area files (empty = nothing).
pub fn errors() -> &'static [String] {
    &loaded().1
}

fn loaded() -> &'static (Vec<Dungeon>, Vec<String>) {
    static LOADED: OnceLock<(Vec<Dungeon>, Vec<String>)> = OnceLock::new();
    LOADED.get_or_init(|| {
        let mut out = (Vec::new(), Vec::new());
        match serde_json::from_str::<Vec<Value>>(AREAS) {
            Ok(areas) => {
                for a in &areas {
                    match Dungeon::from_area(a) {
                        Ok(Some(d)) => out.0.push(d),
                        Ok(None) => {}
                        Err(e) => out.1.push(format!("{e:#}")),
                    }
                }
            }
            Err(e) => out.1.push(format!("the area files: {e}")),
        }
        out
    })
}

/// The dungeon at this zone, if any.
pub fn for_zone(zone: u16) -> Option<&'static Dungeon> {
    all().iter().find(|d| d.zone == zone)
}

/// What the route Pokédex shows of the dungeon at `zone` (melonDS `MenuRouteDex.cpp`), as JSON:
/// `{"name", "rarity": {"plain": 40, …}, "rustling_rarity": {…}, "habitat": "water_cave",
/// "doubles": true}` (each key only when the area file has it). `None`: no dungeon there.
/// The odds are the very tables the host rolls with, so the page can't disagree with the battles.
pub fn info_json(zone: u16) -> Option<String> {
    let d = for_zone(zone)?;
    let mut out = serde_json::Map::new();
    out.insert("name".into(), Value::from(d.name.clone()));
    let table = |m: &HashMap<String, f64>| {
        Value::Object(m.iter().map(|(k, v)| (k.clone(), Value::from(*v))).collect())
    };
    if let Some(r) = &d.rarity {
        out.insert("rarity".into(), table(r));
    }
    if let Some(r) = &d.rustling_rarity {
        out.insert("rustling_rarity".into(), table(r));
    }
    // the keys only the page reads (the kind of place, doubles) come straight from the area file
    let areas = serde_json::from_str::<Vec<Value>>(AREAS).unwrap_or_default();
    if let Some(wild) = areas
        .iter()
        .find(|a| a.get("zone").and_then(Value::as_u64) == Some(u64::from(zone)))
        .and_then(|a| a.get("wild"))
    {
        for k in ["habitat", "doubles"] {
            if let Some(v) = wild.get(k) {
                out.insert(k.into(), v.clone());
            }
        }
    }
    Some(Value::Object(out).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_route_pokedex_gets_a_dungeons_odds() {
        let v: Value = serde_json::from_str(&info_json(221).expect("the Rift Grotto")).unwrap();
        assert_eq!(v["name"], "Rift Grotto");
        assert_eq!(
            v["rarity"]["legendary"].as_f64(),
            for_zone(221).unwrap().rarity.as_ref().unwrap().get("legendary").copied()
        );
        assert!(v["rustling_rarity"]["gifted"].as_f64().unwrap() > 0.0);
        assert!(v["habitat"].as_str().unwrap().contains("cave"), "dust clouds, not shaking grass");
        assert!(info_json(128).is_none());
    }

    #[test]
    fn the_area_files_read() {
        assert!(errors().is_empty(), "{:?}", errors());
        let woods = for_zone(220).expect("Floccesy Woods");
        assert_eq!(woods.name, "Floccesy Woods");
        assert!(woods.rarity.as_ref().unwrap()["legendary"] > 0.1, "rarer things more often than the routes");
        assert!(for_zone(221).is_some(), "the Rift Grotto");
        // shaking grass / dust clouds: never plain or Trained, Champion and Legendary likelier
        for d in [woods, for_zone(221).unwrap()] {
            let (r, s) = (d.rarity.as_ref().unwrap(), d.rustling_rarity.as_ref().expect("rustling_rarity"));
            let at = |m: &HashMap<String, f64>, k: &str| m.get(k).copied().unwrap_or(0.0);
            assert_eq!(at(s, "trained"), 0.0, "{}", d.name);
            assert!(
                (at(s, "gifted") + at(s, "champion") + at(s, "legendary") - 100.0).abs() < 1e-9,
                "{}: at least Gifted",
                d.name
            );
            assert!(
                at(s, "champion") > at(r, "champion") && at(s, "legendary") > at(r, "legendary"),
                "{}",
                d.name
            );
        }
        assert!(for_zone(128).is_none(), "Route 19 isn't a dungeon");
    }

    #[test]
    fn every_loot_item_is_an_item_the_engine_knows() {
        let names = duo_engine::names::Names::builtin().unwrap();
        for d in all() {
            for i in d.loot.iter().flat_map(|l| &l.items) {
                assert!(names.items.id(&i.item).is_some(), "{}: {:?} isn't an item", d.name, i.item);
            }
        }
    }

    #[test]
    fn rarer_pokemon_drop_more_and_better() {
        let loot = Loot::from_json(&serde_json::json!({
            "drops": {"plain": {"chance": 30, "rolls": 1}, "legendary": {"chance": 100, "rolls": 3}},
            "items": [{"item": "Potion", "weight": 5}, {"item": "PP Up", "weight": 5, "min": "legendary"}]
        }))
        .unwrap();
        let (mut plain, mut legendary, mut plain_ppup) = (0, 0, 0);
        for seed in 0..1000u64 {
            let p = loot.roll(0, seed);
            plain += p.len();
            plain_ppup += p.iter().filter(|i| **i == "PP Up").count();
            legendary += loot.roll(4, seed).len();
        }
        assert!((200..400).contains(&plain), "about 30 %: {plain}");
        assert_eq!(legendary, 3000, "three sure drops each");
        assert_eq!(plain_ppup, 0, "PP Up only from Legendary ones");
        assert_eq!(loot.roll(4, 7), loot.roll(4, 7), "the same seed, the same drops");
    }

    #[test]
    fn bad_settings_are_refused() {
        let bad = serde_json::json!({"zone": 1, "name": "X", "wild": {"rarity": {"mythic": 5}}});
        assert!(Dungeon::from_area(&bad).is_err());
        let over =
            serde_json::json!({"zone": 1, "name": "X", "wild": {"rarity": {"trained": 80, "gifted": 30}}});
        assert!(Dungeon::from_area(&over).is_err());
        let plain = serde_json::json!({"zone": 1, "name": "X", "wild": {"grass": []}});
        assert!(Dungeon::from_area(&plain).unwrap().is_none());
        for set in [
            serde_json::json!({"Lucario": {"evs": {"hp": 4}}}),
            serde_json::json!({"Lucario": {"evs": {"atk": 253}}}),
            serde_json::json!({"Lucario": {"evs": {"atk": 252, "spe": 252, "def": 8}}}),
            serde_json::json!({"Lucario": {"nature": "Grumpy"}}),
            serde_json::json!({"Lucario": {"moves": ["a", "b", "c", "d", "e"]}}),
        ] {
            let area = serde_json::json!({"zone": 1, "name": "X", "wild": {"rustling_sets": set}});
            assert!(Dungeon::from_area(&area).is_err(), "{set}");
        }
    }

    #[test]
    fn every_rustling_set_names_things_the_engine_knows_and_a_patch_pokemon() {
        let names = duo_engine::names::Names::builtin().unwrap();
        let areas: Vec<Value> = serde_json::from_str(AREAS).unwrap();
        for d in all() {
            let area = areas
                .iter()
                .find(|a| a.get("zone").and_then(Value::as_u64) == Some(u64::from(d.zone)))
                .unwrap();
            let slots: Vec<&str> = area["wild"]["rustling_grass"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s[0].as_str())
                .collect();
            for set in &d.rustling_sets {
                assert!(names.species_id(&set.species).is_some(), "{}: no species {:?}", d.name, set.species);
                assert!(
                    slots.iter().any(|s| set.is_for(s)),
                    "{}: {} isn't in its rustling_grass",
                    d.name,
                    set.species
                );
                for m in &set.moves {
                    assert!(names.moves.id(m).is_some(), "{}: {}: no move {m:?}", d.name, set.species);
                }
                if let Some(i) = &set.item {
                    assert!(names.items.id(i).is_some(), "{}: {}: no item {i:?}", d.name, set.species);
                }
                if let Some(a) = &set.ability {
                    assert!(names.abilities.id(a).is_some(), "{}: {}: no ability {a:?}", d.name, set.species);
                }
            }
            // every species of the patches has a set (the lead's "a real fight")
            for s in &slots {
                assert!(
                    d.rustling_set(s).is_some(),
                    "{}: shaking-grass {s} has no rustling_sets entry",
                    d.name
                );
            }
        }
    }
}
