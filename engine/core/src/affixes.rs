//! Affixes (Engine 9): extra traits a Pokémon carries into battle, named before it (a
//! **prefix**, "Touched by Dialga …") or after it (a **suffix**, "… the Fire Veteran"), and the
//! Pokémon's **rarity** (Trained / Gifted / Champion / Legendary), which sets how many it has.
//! Words: GLOSSARY.md "Affixes"; how it all fits: docs/BATTLE_ENGINE.md "Engine 9: affixes".
//!
//! Two files, both compiled in (a phone can't read the repository):
//!
//! - `src/affixes.json`: the tunable part (ids, names, weights, numbers, rarities, wild odds).
//!   **Ids are stored in each Pokémon's data, so the list is append-only.**
//! - `engine/core/data/affix_effects.json`: each affix's rule in battler's fxlang, by key.
//!
//! In battle an affix is a battler *condition* (`affix<key>`) that our fork of battler keeps on
//! its Pokémon for the whole battle (`MonData::affixes`: not suppressed by anything, not copied,
//! not swapped; its effect state lasts the whole battle). [`conditions`] builds those conditions
//! for the data store (`data.rs`), [`Affixes::to_battler`] the list a Pokémon goes in with,
//! [`roll`] a wild Pokémon's set.

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use battler_data::{ConditionData, Id};
use serde::{Deserialize, Serialize};

use crate::names::Names;

/// src/affixes.json, compiled in.
const TABLE: &str = include_str!("../../../src/affixes.json");
/// The rules (fxlang), compiled in.
const EFFECTS: &str = include_str!("../data/affix_effects.json");

/// Named before the Pokémon or after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Prefix,
    Suffix,
}

/// How often an affix is picked (the numbers are in the file's `weights`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weight {
    Common,
    Uncommon,
    Rare,
}

/// One affix as src/affixes.json describes it.
#[derive(Debug, Clone, Deserialize)]
pub struct Def {
    pub id: u8,
    pub key: String,
    pub kind: Kind,
    /// "Touched by Dialga"; the Veteran's has `%type%` for its type.
    pub name: String,
    pub weight: Weight,
    /// What it does (the summary's text).
    pub text: String,
    /// "own_type": a type rolled from the Pokémon's own (the Veteran).
    #[serde(default)]
    pub param: Option<String>,
    #[serde(default)]
    pub numbers: serde_json::Map<String, serde_json::Value>,
    /// Never rolled again (kept so stored ids still mean something).
    #[serde(default)]
    pub retired: bool,
}

/// One rarity tier.
#[derive(Debug, Clone, Deserialize)]
pub struct Rarity {
    /// 1 Trained … 4 Legendary (0 = plain, no entry).
    pub tier: u8,
    pub name: String,
    /// How many affixes in all (prefixes + suffixes), lowest and highest.
    pub count: [u8; 2],
    /// The weights it may roll (Trained: no rare ones).
    pub allows: Vec<Weight>,
}

/// The whole of src/affixes.json.
#[derive(Debug, Clone, Deserialize)]
pub struct Table {
    pub weights: HashMap<Weight, u32>,
    pub rarities: HashMap<String, Rarity>,
    pub max_per_kind: u8,
    /// Percent per tier ("plain", "trained", …).
    pub wild_odds: HashMap<String, f64>,
    pub affixes: Vec<Def>,
}

impl Table {
    /// The affix with this id.
    pub fn get(&self, id: u8) -> Option<&Def> {
        self.affixes.iter().find(|a| a.id == id)
    }

    /// The affix with this key ("dialga").
    pub fn by_key(&self, key: &str) -> Option<&Def> {
        self.affixes.iter().find(|a| a.key == key)
    }

    /// The tier's entry (1 Trained … 4 Legendary).
    pub fn rarity(&self, tier: u8) -> Option<&Rarity> {
        self.rarities.values().find(|r| r.tier == tier)
    }
}

/// The table, read once.
pub fn table() -> &'static Table {
    // Rust note: `OnceLock` builds the value the first time it's asked for and then hands out
    // the same one (safe across threads).
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(TABLE).expect("src/affixes.json is valid"))
}

/// battler's condition id for an affix key ("dialga" → "affixdialga").
pub fn condition_id(key: &str) -> String {
    format!("affix{key}")
}

/// The name battler logs for it (`condition:Affix dialga`): the translator finds the key in it.
pub fn condition_name(key: &str) -> String {
    format!("Affix {key}")
}

/// The affix key in a log value such as `condition:Affix dialga` or `Affix dialga`.
pub fn key_in_log(value: &str) -> Option<&str> {
    let v = value.strip_prefix("condition:").unwrap_or(value);
    v.strip_prefix("Affix ")
}

/// Puts the numbers into one fxlang statement (`%chance%` → `1/10`, `%chance_num%` → `1`).
fn fill(line: &str, numbers: &serde_json::Map<String, serde_json::Value>) -> Result<String> {
    let mut out = line.to_owned();
    for (name, value) in numbers {
        let text = match value {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        let (num, den) = text.split_once('/').unwrap_or((text.as_str(), "1"));
        out = out
            .replace(&format!("%{name}_num%"), num)
            .replace(&format!("%{name}_den%"), den)
            .replace(&format!("%{name}%"), &text);
    }
    if let Some(at) = out.find('%') {
        bail!("an unknown number in {:?} (at {at})", line);
    }
    Ok(out)
}

/// Walks one callback's program: numbers filled in, `"%reveal%"` expanded.
fn program(
    v: &serde_json::Value,
    numbers: &serde_json::Map<String, serde_json::Value>,
) -> Result<serde_json::Value> {
    use serde_json::Value;
    Ok(match v {
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                if item.as_str() == Some("%reveal%") {
                    out.push(Value::from("if !$effect_state.shown:"));
                    out.push(serde_json::json!([
                        "$effect_state.shown = true",
                        "log_activate: $effect_state.target with_target"
                    ]));
                } else {
                    out.push(program(item, numbers)?);
                }
            }
            Value::Array(out)
        }
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, item) in map {
                out.insert(k.clone(), program(item, numbers)?);
            }
            Value::Object(out)
        }
        Value::String(s) => Value::String(fill(s, numbers)?),
        other => other.clone(),
    })
}

/// Every affix as a battler condition (for the data store).
pub fn conditions() -> Result<HashMap<Id, ConditionData>> {
    let effects: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(EFFECTS).context("engine/core/data/affix_effects.json")?;
    let mut out = HashMap::new();
    for def in &table().affixes {
        let effect = effects
            .get(&def.key)
            .with_context(|| format!("affix {} ({}) has no rule in affix_effects.json", def.id, def.key))?;
        let condition = program(effect, &def.numbers).with_context(|| format!("affix {}", def.key))?;
        let data = serde_json::json!({
            "name": condition_name(&def.key),
            "condition_type": "Condition",
            "no_copy": true,
            "condition": condition,
        });
        let data: ConditionData =
            serde_json::from_value(data).with_context(|| format!("affix {}", def.key))?;
        out.insert(Id::from(condition_id(&def.key)), data);
    }
    Ok(out)
}

/// A Pokémon's affixes as the game keeps them (docs/SAVE_BLOCK.md "Affixes in the Pokémon's own
/// data"): its rarity, the ids (prefixes, then suffixes) and the Veteran's type.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Affixes {
    /// 0 plain, 1 Trained, 2 Gifted, 3 Champion, 4 Legendary.
    pub rarity: u8,
    /// Affix ids, prefixes first (at most 4 of each kind).
    pub ids: Vec<u8>,
    /// The game's type number for the Veteran (`None` = no Veteran).
    #[serde(default)]
    pub veteran_type: Option<u8>,
}

/// Where the affixes live in the game's Pokémon data (the 128 decrypted block bytes): block B
/// +0x1B (record 0x43) = rarity (bits 0–2) | (Veteran type + 1) << 3; block B +0x1C..0x1F
/// (record 0x44–0x47) = up to 4 prefix ids; block C +0x1C..0x1F (record 0x64–0x67) = up to 4
/// suffix ids. All of these are unused by Black 2 (0 in every Pokémon it makes).
pub const BYTE_RARITY: usize = 0x1B;
pub const BYTES_IDS: usize = 0x1C;

impl Affixes {
    /// Plain: no rarity, no affixes.
    pub fn is_plain(&self) -> bool {
        self.rarity == 0 && self.ids.is_empty()
    }

    /// From the game's bytes: `b` = block B, `c` = block C (32 bytes each, decrypted).
    pub fn from_blocks(b: &[u8; 32], c: &[u8; 32]) -> Self {
        let t = table();
        let mut ids = Vec::new();
        for &id in b[BYTES_IDS..BYTES_IDS + 4].iter().chain(&c[BYTES_IDS..BYTES_IDS + 4]) {
            // ids the table doesn't know (a newer save in an older game) are left out
            if id != 0 && t.get(id).is_some() {
                ids.push(id);
            }
        }
        let vet = b[BYTE_RARITY] >> 3;
        Affixes { rarity: b[BYTE_RARITY] & 7, ids, veteran_type: (vet != 0).then(|| vet - 1) }
    }

    /// Into the game's bytes (the other bytes of the blocks untouched).
    pub fn write_blocks(&self, b: &mut [u8; 32], c: &mut [u8; 32]) {
        let t = table();
        let vet = self.veteran_type.map(|v| v.min(30) + 1).unwrap_or(0);
        b[BYTE_RARITY] = (self.rarity & 7) | (vet << 3);
        b[BYTES_IDS..BYTES_IDS + 4].fill(0);
        c[BYTES_IDS..BYTES_IDS + 4].fill(0);
        let (mut p, mut s) = (0, 0);
        for &id in &self.ids {
            match t.get(id).map(|d| d.kind) {
                Some(Kind::Prefix) if p < 4 => {
                    b[BYTES_IDS + p] = id;
                    p += 1;
                }
                Some(Kind::Suffix) if s < 4 => {
                    c[BYTES_IDS + s] = id;
                    s += 1;
                }
                _ => {}
            }
        }
    }

    /// battler's list for `MonData::affixes` (`affixdialga`, `affixveteran:fire`).
    pub fn to_battler(&self, names: &Names) -> Vec<String> {
        let t = table();
        self.ids
            .iter()
            .filter_map(|&id| t.get(id))
            .map(|d| {
                let id = condition_id(&d.key);
                match (d.param.as_deref(), self.veteran_type.and_then(|v| names.type_of(v))) {
                    (Some("own_type"), Some(typ)) => format!("{id}:{}", type_word(typ).to_lowercase()),
                    _ => id,
                }
            })
            .collect()
    }

    /// An affix's shown name ("the Fire Veteran").
    pub fn name_of(&self, id: u8, names: &Names) -> Option<String> {
        let d = table().get(id)?;
        let typ = self.veteran_type.and_then(|v| names.type_of(v)).map(type_word).unwrap_or_default();
        Some(d.name.replace("%type%", &typ))
    }
}

/// battler's name of a type ("Fire").
pub fn type_word(typ: battler::Type) -> String {
    serde_json::to_value(typ).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// A small random number generator for rolling (SplitMix64): the same seed, the same roll.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Dice(seed)
    }

    pub fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 ≤ n < `below`.
    pub fn below(&mut self, below: u64) -> u64 {
        if below == 0 { 0 } else { self.roll() % below }
    }

    /// 0.0 ≤ x < 100.0.
    pub fn percent(&mut self) -> f64 {
        (self.roll() >> 11) as f64 / (1u64 << 53) as f64 * 100.0
    }
}

/// The tier a wild Pokémon rolls (0 plain … 4 Legendary), from `wild_odds`.
pub fn roll_tier(dice: &mut Dice) -> u8 {
    roll_tier_with(&table().wild_odds, dice)
}

/// The tier from other odds (percent per tier name, the rest plain): a dungeon's own table
/// (an area file's `wild.rarity`, engine/host/src/dungeons.rs).
pub fn roll_tier_with(odds: &HashMap<String, f64>, dice: &mut Dice) -> u8 {
    let mut x = dice.percent();
    for (name, tier) in [("legendary", 4), ("champion", 3), ("gifted", 2), ("trained", 1)] {
        let p = odds.get(name).copied().unwrap_or(0.0);
        if x < p {
            return tier;
        }
        x -= p;
    }
    0
}

/// A set of affixes for a Pokémon of this tier. `own_types` = the game's type numbers of the
/// Pokémon (one is picked for the Veteran).
pub fn roll_set(tier: u8, own_types: &[u8], dice: &mut Dice) -> Affixes {
    let t = table();
    let Some(rarity) = t.rarity(tier) else {
        return Affixes::default();
    };
    let [lo, hi] = rarity.count;
    let want = lo + dice.below(u64::from(hi.saturating_sub(lo)) + 1) as u8;
    let mut ids: Vec<u8> = Vec::new();
    let (mut p, mut s) = (0u8, 0u8);
    for _ in 0..want {
        // Rust note: `filter` keeps the entries a test passes; here every affix this Pokémon
        // may still get (allowed weight, not already taken, room left on its side).
        let pool: Vec<&Def> = t
            .affixes
            .iter()
            .filter(|d| !d.retired && rarity.allows.contains(&d.weight) && !ids.contains(&d.id))
            .filter(|d| match d.kind {
                Kind::Prefix => p < t.max_per_kind,
                Kind::Suffix => s < t.max_per_kind,
            })
            .filter(|d| d.param.as_deref() != Some("own_type") || !own_types.is_empty())
            .collect();
        let total: u64 = pool.iter().map(|d| u64::from(t.weights.get(&d.weight).copied().unwrap_or(1))).sum();
        if total == 0 {
            break;
        }
        let mut x = dice.below(total);
        for d in &pool {
            let w = u64::from(t.weights.get(&d.weight).copied().unwrap_or(1));
            if x < w {
                ids.push(d.id);
                match d.kind {
                    Kind::Prefix => p += 1,
                    Kind::Suffix => s += 1,
                }
                break;
            }
            x -= w;
        }
    }
    // prefixes first, each side in id order
    ids.sort_by_key(|&id| (t.get(id).map(|d| d.kind == Kind::Suffix), id));
    let has_veteran = ids.iter().any(|&id| t.get(id).and_then(|d| d.param.as_deref()) == Some("own_type"));
    let veteran_type = has_veteran.then(|| own_types[dice.below(own_types.len() as u64) as usize]);
    Affixes { rarity: tier, ids, veteran_type }
}

/// A whole wild roll: the tier from the odds, then the set.
pub fn roll(own_types: &[u8], seed: u64) -> Affixes {
    let mut dice = Dice::new(seed);
    let tier = roll_tier(&mut dice);
    roll_set(tier, own_types, &mut dice)
}

/// As [`roll`] with a dungeon's odds instead of `wild_odds` (`None` = `wild_odds`).
pub fn roll_with(own_types: &[u8], seed: u64, odds: Option<&HashMap<String, f64>>) -> Affixes {
    let mut dice = Dice::new(seed);
    let tier = match odds {
        Some(o) => roll_tier_with(o, &mut dice),
        None => roll_tier(&mut dice),
    };
    roll_set(tier, own_types, &mut dice)
}

/// battler's affix entry for a key as written by hand: "dialga" → "affixdialga",
/// "veteran:Normal" → "affixveteran:normal".
pub fn battler_id_of(key: &str) -> String {
    match key.split_once(':') {
        Some((k, p)) => format!("{}:{}", condition_id(k), p.to_lowercase()),
        None => condition_id(key),
    }
}

/// A set written by hand (src/vgc/teams.json `affixes`): rarity name or tier, and affix keys
/// ("veteran:Fire" names the type).
pub fn from_keys(rarity: &str, keys: &[String], names: &Names) -> Result<Affixes> {
    let t = table();
    let tier = match t.rarities.get(&rarity.to_lowercase()) {
        Some(r) => r.tier,
        None if rarity.is_empty() || rarity == "plain" => 0,
        None => bail!("no rarity {rarity:?}"),
    };
    let mut out = Affixes { rarity: tier, ..Default::default() };
    for k in keys {
        let (key, param) = k.split_once(':').map(|(a, b)| (a, Some(b))).unwrap_or((k.as_str(), None));
        let d = t.by_key(key).with_context(|| format!("no affix {key:?}"))?;
        out.ids.push(d.id);
        if let Some(p) = param {
            let typ = (0..=30u8)
                .find(|&n| names.type_of(n).map(type_word).is_some_and(|w| w.eq_ignore_ascii_case(p)))
                .with_context(|| format!("no type {p:?}"))?;
            out.veteran_type = Some(typ);
        }
    }
    out.ids.sort_by_key(|&id| (t.get(id).map(|d| d.kind == Kind::Suffix), id));
    Ok(out)
}
