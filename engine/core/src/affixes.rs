//! Affixes (Engine 9): extra traits a Pokémon carries into battle, named before it (a
//! **prefix**, "Touched by Dialga …") or after it (a **suffix**, "… the Fire Veteran"), and the
//! Pokémon's **rarity** (Trained / Gifted / Champion / Legendary), which sets how many it has.
//! Words: GLOSSARY.md "Affixes"; how it all fits: docs/BATTLE_ENGINE.md "Engine 9: affixes".
//!
//! Two files, both compiled in (a phone can't read the repository):
//!
//! - `src/affixes.json`: the tunable part (ids, names, weights, numbers, rarities). How often a
//!   wild Pokémon has each rarity is src/party_tier.json's ([`crate::party_tier`]).
//!   **Ids are stored in each Pokémon's data, so the list is append-only.**
//! - `engine/core/data/affix_effects.json`: each affix's rule in battler's fxlang, by key.
//!
//! In battle an affix is a battler *condition* (`affix<key>`) that our fork of battler keeps on
//! its Pokémon for the whole battle (`MonData::affixes`: not suppressed by anything, not copied,
//! not swapped; its effect state lasts the whole battle). [`conditions`] builds those conditions
//! for the data store (`data.rs`), [`Affixes::to_battler`] the list a Pokémon goes in with,
//! [`roll_with`] a wild Pokémon's set; [`reroll_one`], [`add_one`], [`remove_one`] and [`raise`]
//! change a set it has (the currency items, [`crate::currency`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use battler_data::{ConditionData, Id};
use serde::{Deserialize, Serialize};

use crate::names::Names;
use crate::party_tier::Odds;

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

impl Def {
    /// It carries one of the Pokémon's own types (the Veteran).
    pub fn wants_own_type(&self) -> bool {
        self.param.as_deref() == Some("own_type")
    }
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

/// Walks one callback's program: numbers filled in, `"%reveal%"` expanded (also the run effects'
/// rules: crate::run_effects).
pub(crate) fn program(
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

/// The callbacks that change a stat, with that stat's place in the game's order (HP, Attack,
/// Defense, Speed, Sp. Atk, Sp. Def).
const STAT_CALLBACKS: [(&str, &str, usize); 5] = [
    ("on_modify_atk", "atk", 1),
    ("on_modify_def", "def", 2),
    ("on_modify_spe", "spe", 3),
    ("on_modify_spa", "spa", 4),
    ("on_modify_spd", "spd", 5),
];

/// One affix's lasting change of one stat: times `num` / `den`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StatBoost {
    affix: u8,
    stat: usize,
    num: u32,
    den: u32,
}

/// Every lasting stat change of the affixes, read from their rules: a stat callback that is the
/// one line `return $spe * a/b` (or a whole number), with no condition. One that depends on the battle (the
/// Survivor's, below half its HP) isn't lasting. So a new affix written that way counts by itself.
fn lasting_boosts() -> &'static [StatBoost] {
    static B: OnceLock<Vec<StatBoost>> = OnceLock::new();
    B.get_or_init(|| {
        let effects: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(EFFECTS).expect("engine/core/data/affix_effects.json is valid");
        let mut out = Vec::new();
        for def in &table().affixes {
            let Some(callbacks) = effects.get(&def.key).and_then(|e| e.get("callbacks")) else { continue };
            for (callback, stat_name, stat) in STAT_CALLBACKS {
                let Some([line]) = callbacks.get(callback).and_then(|c| c.as_array()).map(Vec::as_slice)
                else {
                    continue;
                };
                // Rust note: `and_then` goes on only while there is a value: any step that finds
                // something else ends in `None`, and the callback is passed over.
                let boost = line
                    .as_str()
                    .and_then(|l| fill(l, &def.numbers).ok())
                    .and_then(|l| l.strip_prefix(&format!("return ${stat_name} * ")).map(str::to_owned))
                    .and_then(|f| {
                        let (num, den) = f.split_once('/').unwrap_or((&f, "1"));
                        Some((num.trim().parse().ok()?, den.trim().parse().ok().filter(|&d: &u32| d > 0)?))
                    });
                if let Some((num, den)) = boost {
                    out.push(StatBoost { affix: def.id, stat, num, den });
                }
            }
        }
        out
    })
}

/// A Pokémon's stats with its affixes' lasting changes in, for the screens outside battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AffixStats {
    /// Max HP, Attack, Defense, Speed, Sp. Atk, Sp. Def, as the battle uses them.
    pub stats: [u16; 6],
    /// The affix that changes each (0 = none, also when a low stat rounds back to what it was; the
    /// first when several do).
    pub by: [u8; 6],
}

/// The game's stored `stats` (they don't know about affixes) with the lasting changes of the
/// affixes `ids`, rounded down as battler does.
pub fn lasting_stats(ids: &[u8], stats: [u16; 6]) -> AffixStats {
    let mut out = AffixStats { stats, by: [0; 6] };
    for (stat, stored) in stats.into_iter().enumerate() {
        let boosts = || lasting_boosts().iter().filter(|b| b.stat == stat && ids.contains(&b.affix));
        let Some(first) = boosts().next() else { continue };
        // every factor first, then rounded down once
        let (num, den) =
            boosts().fold((u64::from(stored), 1), |(n, d), b| (n * u64::from(b.num), d * u64::from(b.den)));
        let now = u16::try_from(num / den).unwrap_or(u16::MAX);
        if now != stored {
            out.stats[stat] = now;
            out.by[stat] = first.affix;
        }
    }
    out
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
/// How many of a record's bytes hold them ([`Affixes::to_bytes`]).
pub const RECORD_BYTES: usize = 9;

/// A Veteran is among these ids.
fn has_veteran(ids: &[u8]) -> bool {
    ids.iter().any(|&id| table().get(id).is_some_and(Def::wants_own_type))
}

impl Affixes {
    /// The Veteran's type, when there is a Veteran (a record may still hold the type of one that is
    /// gone: that says nothing about a new one).
    fn kept_type(&self) -> Option<u8> {
        self.veteran_type.filter(|_| has_veteran(&self.ids))
    }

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
        let vet = self.veteran_type.map_or(0, |v| v.min(30) + 1);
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

    /// The nine bytes a record keeps them in, in its order: the rarity byte (record 0x43), the 4
    /// prefix ids (0x44–0x47), the 4 suffix ids (0x64–0x67). What [`Affixes::write_blocks`] writes,
    /// for a caller that sends them to the game instead of holding the record.
    pub fn to_bytes(&self) -> [u8; RECORD_BYTES] {
        let (mut b, mut c) = ([0u8; 32], [0u8; 32]);
        self.write_blocks(&mut b, &mut c);
        let mut out = [0u8; RECORD_BYTES];
        out[0] = b[BYTE_RARITY];
        out[1..5].copy_from_slice(&b[BYTES_IDS..BYTES_IDS + 4]);
        out[5..].copy_from_slice(&c[BYTES_IDS..BYTES_IDS + 4]);
        out
    }

    /// battler's list for `MonData::affixes` (`affixdialga`, `affixveteran:fire`).
    pub fn to_battler(&self, names: &Names) -> Vec<String> {
        let t = table();
        self.ids
            .iter()
            .filter_map(|&id| t.get(id))
            .map(|d| {
                let id = condition_id(&d.key);
                match (d.wants_own_type(), self.veteran_type.and_then(|v| names.type_of(v))) {
                    (true, Some(typ)) => format!("{id}:{}", type_word(typ).to_lowercase()),
                    _ => id,
                }
            })
            .collect()
    }

    /// An affix's shown name ("the Fire Veteran").
    pub fn name_of(&self, id: u8, names: &Names) -> Option<String> {
        let d = table().get(id)?;
        let typ = self.veteran_type.and_then(|v| names.type_of(v)).map_or_default(type_word);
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

/// One affix at random for a Pokémon of this rarity that has `ids` already: one the rarity may
/// roll, not retired, not `barred`, not taken, with room left on its side; the Veteran only when
/// the Pokémon has a type to give it. By weight (the file's `weights`). `None`: nothing fits.
/// **Every affix a Pokémon gets at random is picked here.**
fn pick(rarity: &Rarity, ids: &[u8], barred: Option<u8>, own_types: &[u8], dice: &mut Dice) -> Option<u8> {
    let t = table();
    let taken = |kind: Kind| ids.iter().filter(|&&id| t.get(id).is_some_and(|d| d.kind == kind)).count();
    let full = |kind: Kind| taken(kind) >= usize::from(t.max_per_kind);
    let (no_prefix, no_suffix) = (full(Kind::Prefix), full(Kind::Suffix));
    // Rust note: `filter` keeps the entries a test passes; here every affix this Pokémon
    // may still get (allowed weight, not already taken, room left on its side).
    let pool: Vec<&Def> = t
        .affixes
        .iter()
        .filter(|d| !d.retired && rarity.allows.contains(&d.weight))
        .filter(|d| !ids.contains(&d.id) && barred != Some(d.id))
        .filter(|d| match d.kind {
            Kind::Prefix => !no_prefix,
            Kind::Suffix => !no_suffix,
        })
        .filter(|d| !d.wants_own_type() || !own_types.is_empty())
        .collect();
    let weight = |d: &Def| u64::from(t.weights.get(&d.weight).copied().unwrap_or(1));
    let total: u64 = pool.iter().map(|d| weight(d)).sum();
    if total == 0 {
        return None;
    }
    let mut x = dice.below(total);
    for d in &pool {
        let w = weight(d);
        if x < w {
            return Some(d.id);
        }
        x -= w;
    }
    None
}

/// The finished set: prefixes first, each side in id order, and the Veteran's type. A Veteran
/// that was there before keeps its type (`veteran_type`: [`Affixes::kept_type`]); a new one gets one
/// of `own_types`.
fn settle(
    rarity: u8,
    mut ids: Vec<u8>,
    veteran_type: Option<u8>,
    own_types: &[u8],
    dice: &mut Dice,
) -> Affixes {
    let t = table();
    ids.sort_by_key(|&id| (t.get(id).map(|d| d.kind == Kind::Suffix), id));
    // Rust note: `or_else` runs its closure only when there is no value yet, so a type that was
    // there before costs no roll; `get` gives `None` for an empty list instead of stopping.
    let veteran_type = if has_veteran(&ids) {
        veteran_type.or_else(|| own_types.get(dice.below(own_types.len() as u64) as usize).copied())
    } else {
        None
    };
    Affixes { rarity, ids, veteran_type }
}

/// A set of affixes for a Pokémon of this tier: as many as its rarity's `count` says, at random
/// between the two. `own_types` = the game's type numbers of the Pokémon (one is picked for the
/// Veteran).
pub fn roll_set(tier: u8, own_types: &[u8], dice: &mut Dice) -> Affixes {
    let Some(rarity) = table().rarity(tier) else {
        return Affixes::default();
    };
    let [lo, hi] = rarity.count;
    let want = lo + dice.below(u64::from(hi.saturating_sub(lo)) + 1) as u8;
    let mut ids: Vec<u8> = Vec::new();
    fill_up(rarity, &mut ids, want, own_types, dice);
    settle(tier, ids, None, own_types, dice)
}

/// Picks affixes until there are `want` (or nothing more fits).
fn fill_up(rarity: &Rarity, ids: &mut Vec<u8>, want: u8, own_types: &[u8], dice: &mut Dice) {
    while ids.len() < usize::from(want) {
        let Some(id) = pick(rarity, ids, None, own_types, dice) else { break };
        ids.push(id);
    }
}

// --- changing a set a Pokémon already has (the currency items: crate::currency says when each may
// be used; what each does to the affixes is here, with the other affix rules) -------------------

/// It may get one more: fewer than its rarity's most (never when it is plain).
pub fn has_room(a: &Affixes) -> bool {
    table().rarity(a.rarity).is_some_and(|r| a.ids.len() < usize::from(r.count[1]))
}

/// It may lose one: more than its rarity's fewest (never when it is plain).
pub fn can_lose(a: &Affixes) -> bool {
    table().rarity(a.rarity).is_some_and(|r| a.ids.len() > usize::from(r.count[0]))
}

/// One random affix becomes another: any affix the Pokémon may have but the one it was (it may
/// move from a prefix to a suffix, when that side has room). `None`: no affix, or nothing else fits.
pub fn reroll_one(a: &Affixes, own_types: &[u8], dice: &mut Dice) -> Option<Affixes> {
    let rarity = table().rarity(a.rarity)?;
    let (mut ids, old) = without_one(a, dice)?;
    ids.push(pick(rarity, &ids, Some(old), own_types, dice)?);
    Some(settle(a.rarity, ids, a.kept_type(), own_types, dice))
}

/// One more random affix. `None`: it has no room ([`has_room`]), or nothing else fits.
pub fn add_one(a: &Affixes, own_types: &[u8], dice: &mut Dice) -> Option<Affixes> {
    let rarity = table().rarity(a.rarity)?;
    if !has_room(a) {
        return None;
    }
    let mut ids = a.ids.clone();
    ids.push(pick(rarity, &ids, None, own_types, dice)?);
    Some(settle(a.rarity, ids, a.kept_type(), own_types, dice))
}

/// One random affix off. `None`: it can't lose one ([`can_lose`]).
pub fn remove_one(a: &Affixes, dice: &mut Dice) -> Option<Affixes> {
    if !can_lose(a) {
        return None;
    }
    let (ids, _) = without_one(a, dice)?;
    // (no types needed: nothing new comes, and a Veteran that stays keeps its type)
    Some(settle(a.rarity, ids, a.kept_type(), &[], dice))
}

/// The set at the higher rarity `to`: **it keeps its affixes** and gets random ones up to `to`'s
/// fewest. A plain Pokémon has none to keep: it is rolled as a wild one's is ([`roll_set`]), also
/// when its record holds ids without a rarity (they are no set anybody rolled).
///
/// This is the one place that says what a step item does to the affixes. Not confirmed by
/// Playwright yet (docs/CURRENCY_ITEMS.md "Not confirmed yet"): to roll everything again instead,
/// the body becomes `roll_set(to, own_types, dice)`.
pub fn raise(a: &Affixes, to: u8, own_types: &[u8], dice: &mut Dice) -> Affixes {
    let t = table();
    let keeps = t.rarity(a.rarity).is_some() && !a.ids.is_empty();
    let Some(rarity) = t.rarity(to).filter(|_| keeps) else {
        return roll_set(to, own_types, dice);
    };
    let mut ids = a.ids.clone();
    fill_up(rarity, &mut ids, rarity.count[0], own_types, dice);
    settle(to, ids, a.kept_type(), own_types, dice)
}

/// The ids without a random one, and the one taken out (`None`: there are none).
fn without_one(a: &Affixes, dice: &mut Dice) -> Option<(Vec<u8>, u8)> {
    if a.ids.is_empty() {
        return None;
    }
    let mut ids = a.ids.clone();
    let old = ids.remove(dice.below(ids.len() as u64) as usize);
    Some((ids, old))
}

/// A whole wild roll at these odds: the rarity, then the set. The host chooses a wild
/// Pokémon's odds in one place (`engine/host/src/dungeons.rs` `wild_odds`); a test or the balance
/// sim names its row ([`crate::party_tier::odds`]).
pub fn roll_with(own_types: &[u8], seed: u64, odds: &Odds) -> Affixes {
    let mut dice = Dice::new(seed);
    let tier = odds.roll(&mut dice);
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
        let (key, param) = k.split_once(':').map_or((k.as_str(), None), |(a, b)| (a, Some(b)));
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
