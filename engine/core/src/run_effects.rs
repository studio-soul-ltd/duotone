//! Run effects (docs/DUNGEON_REVAMP.md, the dungeon revamp's branch 3): what a dungeon's **Roll**
//! puts on a **Run** (GLOSSARY.md), and the draw that picks them.
//!
//! - **The lists** (`src/dungeon_effects.json`, compiled in; **append-only per list**: a save keeps
//!   a rolled effect as its list and id): buffs and debuffs touch the player's side only, neutral
//!   effects the whole field (D8). A neutral effect of the group `type` is a **type effect** (one
//!   type's moves stronger, another's weaker): only a dungeon that names it draws it (D16).
//! - **The draw** ([`draw`]): per dungeon (the file's `dungeons`, by the dungeon's key), either its
//!   **fixed** effects (Dialga's and Palkia's: D16) or one buff, one debuff and, about one roll in
//!   three, one neutral effect (D6, D7), never one the dungeon leaves out (D12). Pure and seeded.
//!   A run may have up to [`MAX_ROLLS`] Rolls ("Built: roll-milestones"): each is drawn from the
//!   run's seed and its own number, and never brings an effect an earlier one brought.
//! - **In battle**: a [`Roll`] goes in with the battle ([`crate::Setup::run_effects`]). Each effect
//!   built by the engine is a battler condition `run<key>` (its rule in fxlang,
//!   `engine/core/data/run_effects.json`): a buff or debuff a **side condition** on side 0 (the
//!   player's side, a partner's and an ally's Pokémon included), a neutral one a **field
//!   condition** (pseudo-weather). A format rule of ours per effect, `Run Effect <key>` (a battler
//!   *clause*), puts it on at the battle's start (the StartBattle event: after the leads are out,
//!   before the first choice). Nothing in our fork of battler was needed.
//! - **Between battles** the host does the rest (built_by `host`: B1 Second Wind's heal after a
//!   won battle, B6 Treasure Sense's loot, X2 No Medicine's refused Bag items; engine/host).
//!
//! A roll's slot as record 4 keeps it (docs/SAVE_BLOCK.md "Record 4"): `list << 12 | id`
//! ([`Slot::code`]), up to four slots a Roll. A run's Rolls **stack**: what a battle plays with is
//! one [`Roll`] value holding the effects of them all ([`Roll::from_codes`] of all their numbers).

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use battler_data::{ClauseData, ConditionData, Id};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::affixes::Dice;

/// src/dungeon_effects.json, compiled in.
const TABLE: &str = include_str!("../../../src/dungeon_effects.json");
/// The rules (fxlang), compiled in.
const RULES: &str = include_str!("../data/run_effects.json");

/// Which list an effect is on (its number is record 4's: `list << 12 | id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum List {
    /// Good for the player's side only.
    Buff = 1,
    /// Bad for the player's side only.
    Debuff = 2,
    /// The whole field, both sides.
    Neutral = 3,
}

impl List {
    pub const ALL: [List; 3] = [List::Buff, List::Debuff, List::Neutral];

    /// "buff", "debuff", "neutral" (the file's names).
    pub fn word(self) -> &'static str {
        match self {
            List::Buff => "buff",
            List::Debuff => "debuff",
            List::Neutral => "neutral",
        }
    }

    fn from_number(n: u16) -> Option<List> {
        List::ALL.into_iter().find(|l| *l as u16 == n)
    }

    fn from_word(w: &str) -> Option<List> {
        List::ALL.into_iter().find(|l| l.word() == w)
    }
}

/// Who builds an effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuiltBy {
    /// A rule in every battle of the run (engine/core/data/run_effects.json).
    Engine,
    /// The engine's host, between battles or round them (engine/host).
    Host,
}

/// One effect as src/dungeon_effects.json describes it.
#[derive(Debug, Clone, Deserialize)]
pub struct Def {
    pub id: u8,
    pub key: String,
    /// The card's title ("Second Wind").
    pub name: String,
    /// The card's line.
    pub text: String,
    pub built_by: BuiltBy,
    /// `Some("type")` for a type effect.
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub numbers: serde_json::Map<String, Value>,
    /// Never drawn again (kept so stored ids still mean something).
    #[serde(default)]
    pub retired: bool,
}

impl Def {
    /// A type effect (one type's moves stronger, another's weaker).
    pub fn is_type(&self) -> bool {
        self.group.as_deref() == Some("type")
    }

    /// A number from the data as a fraction ("3/2" → (3, 2), 16 → (16, 1)).
    pub fn fraction(&self, name: &str) -> Option<(u32, u32)> {
        match self.numbers.get(name)? {
            Value::String(s) => fraction(s),
            other => fraction(&other.to_string()),
        }
    }
}

/// One dungeon's draw (the file's `dungeons.<key>`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct DungeonRules {
    /// Always these effects, no draw ("neutral:high_tide").
    #[serde(default)]
    pub fixed: Vec<String>,
    /// The chance of a neutral effect with the buff and debuff ("1/3"; absent: never).
    #[serde(default)]
    pub neutral_odds: Option<String>,
    /// Keys never drawn here.
    #[serde(default)]
    pub leaves_out: Vec<String>,
    /// The type effects it may draw (keys of the neutral list's group `type`).
    #[serde(default)]
    pub type_effects: Vec<String>,
    /// The share of neutral draws that are type effects ("1/2"; absent: every effect in the pool
    /// equally likely).
    #[serde(default)]
    pub type_share: Option<String>,
}

/// The whole of src/dungeon_effects.json.
#[derive(Debug, Clone, Deserialize)]
pub struct Table {
    pub lists: HashMap<List, Vec<Def>>,
    /// Each dungeon's draw, by its key in src/dungeons.json (or in `planned`).
    pub dungeons: HashMap<String, DungeonRules>,
    /// Keys of dungeons not in src/dungeons.json yet whose draw is already written (Kyogre's,
    /// Groudon's): a working key is a decision made here, never a typo [`check`] lets through.
    #[serde(default)]
    pub planned: Vec<String>,
}

impl Table {
    /// The effects on one list, in id order.
    pub fn list(&self, list: List) -> &[Def] {
        self.lists.get(&list).map_or(&[], Vec::as_slice)
    }

    /// The effect in this slot.
    pub fn get(&self, slot: Slot) -> Option<&Def> {
        self.list(slot.list).iter().find(|d| d.id == slot.id)
    }

    /// The effect with this key, and its slot.
    pub fn by_key(&self, key: &str) -> Option<(Slot, &Def)> {
        List::ALL.into_iter().find_map(|list| {
            self.list(list).iter().find(|d| d.key == key).map(|d| (Slot { list, id: d.id }, d))
        })
    }

    /// A dungeon's draw by its key (src/dungeons.json's `key`).
    pub fn dungeon(&self, key: &str) -> Option<&DungeonRules> {
        self.dungeons.get(key)
    }
}

/// The table, read once (and checked: [`check`]).
pub fn table() -> &'static Table {
    // Rust note: `OnceLock` builds the value the first time it's asked for and then hands out
    // the same one (safe across threads).
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        let t: Table = serde_json::from_str(TABLE).expect("src/dungeon_effects.json is valid");
        if let Err(e) = check(&t) {
            panic!("src/dungeon_effects.json: {e:#}");
        }
        t
    })
}

/// The file's rules: ids 1.. unique per list, keys unique across the lists, a known `built_by`
/// with a rule for every engine effect; each dungeon a dungeon of src/dungeons.json (or
/// `planned`), its keys known, its numbers fractions, its `fixed` at most [`MAX_SLOTS`] effects
/// with at most one weather of their own (so [`draw`] and the battle can trust it).
pub fn check(t: &Table) -> Result<()> {
    let rules: serde_json::Map<String, Value> = serde_json::from_str(RULES).context("run_effects.json")?;
    let mut keys = Vec::new();
    for list in List::ALL {
        let mut ids = Vec::new();
        for d in t.list(list) {
            if d.id == 0 || ids.contains(&d.id) {
                bail!("{} {}: id {} is 0 or taken", list.word(), d.key, d.id);
            }
            ids.push(d.id);
            if keys.contains(&d.key) {
                bail!("key {} is on two lists", d.key);
            }
            keys.push(d.key.clone());
            if d.is_type() && list != List::Neutral {
                bail!("{}: a type effect must be neutral", d.key);
            }
            if d.built_by == BuiltBy::Engine && !rules.contains_key(&d.key) {
                bail!("{} is built by the engine but has no rule in run_effects.json", d.key);
            }
        }
    }
    for (key, r) in &t.dungeons {
        if crate::dungeons::by_key(key).is_none() && !t.planned.contains(key) {
            bail!(
                "dungeons.{key}: no dungeon {key:?} in src/dungeons.json (a dungeon still to come: list it in `planned`)"
            );
        }
        if r.fixed.len() > MAX_SLOTS {
            bail!("dungeons.{key}.fixed: {} effects (a roll holds at most {MAX_SLOTS})", r.fixed.len());
        }
        let mut weathers = 0;
        for f in &r.fixed {
            let slot = parse_slot_key(t, f).with_context(|| format!("dungeons.{key}.fixed"))?;
            if t.get(slot).is_some_and(|d| weather_of(d).is_some()) {
                weathers += 1;
            }
        }
        if weathers > 1 {
            bail!("dungeons.{key}.fixed: two effects with a weather of their own (only one can hold)");
        }
        for k in r.leaves_out.iter().chain(&r.type_effects) {
            t.by_key(k).with_context(|| format!("dungeons.{key}: no effect {k:?}"))?;
        }
        for k in &r.type_effects {
            if !t.by_key(k).is_some_and(|(_, d)| d.is_type()) {
                bail!("dungeons.{key}.type_effects: {k} isn't a type effect");
            }
        }
        for odds in [&r.neutral_odds, &r.type_share].into_iter().flatten() {
            let (n, d) = fraction(odds).with_context(|| format!("dungeons.{key}: {odds:?}"))?;
            if n > d {
                bail!("dungeons.{key}: {odds} is more than 1");
            }
        }
    }
    for d in crate::dungeons::all() {
        let at: Vec<&str> = d.roll_points.iter().map(|p| p.at.as_str()).collect();
        check_roll_points(&d.key, &at, t.dungeons.get(&d.key))?;
    }
    Ok(())
}

/// A dungeon's Roll points (src/dungeons.json `roll_points`: where each is, `at`) fit its draw
/// (`rules`, its entry in src/dungeon_effects.json "dungeons"; the run-roll review, finding 7):
/// - a Roll point needs rules, or the Roll would draw nothing and the card show "No effects yet";
/// - `way_in` (drawn as the run starts) only for fixed effects (Dialga's, Palkia's: D16), which are
///   the first Roll's: a rolled draw there would be a free reroll by walking out and in, before any
///   of the run's cost.
pub fn check_roll_points(key: &str, at: &[&str], rules: Option<&DungeonRules>) -> Result<()> {
    if at.is_empty() {
        return Ok(());
    }
    let Some(rules) = rules else {
        bail!("{key}: roll points ({at:?}) but no draw in src/dungeon_effects.json \"dungeons\"");
    };
    // Rust note: `rposition` finds the last one's place.
    let Some(last) = at.iter().rposition(|at| *at == "way_in") else { return Ok(()) };
    if last > 0 || rules.fixed.is_empty() {
        bail!(
            "{key}: roll point way_in on a rolled draw (walking out and in would reroll it for free): \
             way_in is for the first Roll's fixed effects only; use a flag a run reaches"
        );
    }
    Ok(())
}

/// "1/3" → (1, 3), "16" → (16, 1); `None` when it isn't one (or divides by 0).
fn fraction(text: &str) -> Option<(u32, u32)> {
    let (n, d) = text.split_once('/').unwrap_or((text, "1"));
    Some((n.trim().parse().ok()?, d.trim().parse().ok()?)).filter(|&(_, d)| d != 0)
}

/// "neutral:high_tide" → its slot.
fn parse_slot_key(t: &Table, text: &str) -> Result<Slot> {
    let (list, key) = text.split_once(':').context("write it list:key")?;
    let list = List::from_word(list).with_context(|| format!("no list {list:?}"))?;
    let (slot, _) = t.by_key(key).filter(|(s, _)| s.list == list).with_context(|| format!("no {text}"))?;
    Ok(slot)
}

/// One rolled effect: its list and its id on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Slot {
    pub list: List,
    pub id: u8,
}

impl Slot {
    /// As record 4 keeps it: `list << 12 | id` (0 = an empty slot).
    pub fn code(self) -> u16 {
        (self.list as u16) << 12 | u16::from(self.id)
    }

    /// From record 4's number (`None` for 0 or a list we don't know).
    pub fn from_code(code: u16) -> Option<Slot> {
        let list = List::from_number(code >> 12)?;
        let id = u8::try_from(code & 0xFFF).ok().filter(|&id| id != 0)?;
        Some(Slot { list, id })
    }
}

/// One Roll's effects (up to [`MAX_SLOTS`]), or those of all a run's Rolls together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roll {
    pub slots: Vec<Slot>,
}

/// How many effects one Roll may hold (record 4's slots).
pub const MAX_SLOTS: usize = 4;
/// How many Rolls a run may have (record 4 keeps three).
pub const MAX_ROLLS: usize = 3;
/// The numbers of all a run's Rolls, [`MAX_SLOTS`] each.
pub const MAX_CODES: usize = MAX_SLOTS * MAX_ROLLS;

impl Roll {
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// From record 4's numbers, one Roll's or all the run's (empty and unknown slots left out: an id
    /// a newer game wrote that this one doesn't know does nothing here; an effect counts once).
    pub fn from_codes(codes: &[u16]) -> Roll {
        let mut slots: Vec<Slot> = Vec::new();
        for slot in codes.iter().take(MAX_CODES).filter_map(|&c| Slot::from_code(c)) {
            if table().get(slot).is_some() && !slots.contains(&slot) {
                slots.push(slot);
            }
        }
        Roll { slots }
    }

    /// One Roll's record 4 numbers, four of them (0 = empty).
    pub fn codes(&self) -> [u16; MAX_SLOTS] {
        let mut out = [0; MAX_SLOTS];
        for (o, s) in out.iter_mut().zip(&self.slots) {
            *o = s.code();
        }
        out
    }

    /// The effects it holds (unknown ids left out).
    pub fn effects(&self) -> impl Iterator<Item = (Slot, &'static Def)> + '_ {
        self.slots.iter().filter_map(|&s| table().get(s).map(|d| (s, d)))
    }

    /// Does it hold the effect with this key?
    pub fn has(&self, key: &str) -> bool {
        self.effects().any(|(_, d)| d.key == key)
    }

    /// The effect with this key, if the roll holds it.
    pub fn get(&self, key: &str) -> Option<&'static Def> {
        self.effects().map(|(_, d)| d).find(|d| d.key == key)
    }

    /// For logs: "Keen Eye, No Reset, High Tide".
    pub fn names(&self) -> String {
        self.effects().map(|(_, d)| d.name.as_str()).collect::<Vec<_>>().join(", ")
    }

    /// The format rules that put its engine effects on a battle (`Run Effect <key>`), and the
    /// field's default weather when one asks for it.
    pub(crate) fn battle_rules(&self) -> (Vec<String>, Option<String>) {
        let mut out = Vec::new();
        let mut weather = None;
        for (_, d) in self.effects().filter(|(_, d)| d.built_by == BuiltBy::Engine) {
            out.push(rule_name(&d.key));
            if let Some(w) = weather_of(d) {
                weather = Some(w.to_owned());
            }
        }
        (out, weather)
    }
}

/// The card's words for a roll (and every effect for [`all_json`]): `[{"list": "buff", "id": 3,
/// "code": 4099, "key": "keen_eye", "name": "Keen Eye", "text": "…"}]`.
pub fn card_json(roll: &Roll) -> String {
    Value::Array(roll.effects().map(|(s, d)| entry_json(s, d)).collect()).to_string()
}

/// Every effect of every list (retired ones too: a save may hold one), as [`card_json`].
pub fn all_json() -> String {
    let t = table();
    let all = List::ALL
        .into_iter()
        .flat_map(|list| t.list(list).iter().map(move |d| entry_json(Slot { list, id: d.id }, d)));
    Value::Array(all.collect()).to_string()
}

fn entry_json(s: Slot, d: &Def) -> Value {
    serde_json::json!({
        "list": s.list.word(), "id": d.id, "code": s.code(), "key": d.key, "name": d.name,
        "text": d.text, "built_by": match d.built_by { BuiltBy::Engine => "engine", BuiltBy::Host => "host" },
    })
}

/// What the app's run card and badge show for a run (docs/DUNGEON_REVAMP.md "Built: run-roll"):
/// `{"dungeon": its name, "fixed": the first Roll is the dungeon's own fixed effects (no draw:
/// Dialga's and Palkia's, D16; a developer's forced roll there isn't), "effects": [the effects, as
/// card_json, each with "roll": which Roll brought it, from 0], "words": {the run's words:
/// src/dungeons.json "lines"}}`. `dungeon` = its id (0 or unknown: no name, not fixed); `codes` =
/// the run's Rolls, [`MAX_SLOTS`] numbers each.
pub fn view(dungeon: u16, codes: &[u16]) -> Value {
    let name = crate::dungeons::by_id(dungeon).map_or("", |d| d.name.as_str());
    // Rust note: `chunks` cuts the numbers into groups of four, a Roll each.
    let rolls: Vec<Roll> = codes.chunks(MAX_SLOTS).take(MAX_ROLLS).map(Roll::from_codes).collect();
    // (a fixed dungeon's first Roll ignores the seed)
    let fixed = rules_for(dungeon)
        .is_some_and(|r| !r.fixed.is_empty() && rolls.first().is_some_and(|roll| draw(r, 0, 0) == *roll));
    let mut effects = Vec::new();
    for (i, roll) in rolls.iter().enumerate() {
        for (s, d) in roll.effects() {
            let mut entry = entry_json(s, d);
            entry["roll"] = i.into();
            effects.push(entry);
        }
    }
    serde_json::json!({"dungeon": name, "fixed": fixed, "effects": effects, "words": crate::dungeons::lines()})
}

// --- the dungeons -------------------------------------------------------------------------------

/// What a dungeon's roll draws, by the dungeon's id (record 4 keeps the id; `crate::dungeons`
/// knows its key). `None`: no such dungeon, or it has no run effects.
pub fn rules_for(dungeon: u16) -> Option<&'static DungeonRules> {
    table().dungeon(&crate::dungeons::by_id(dungeon)?.key)
}

/// **The draw**: Roll number `index` (from 0) of a run in a dungeon, from the run's seed: the same
/// seed and number, the same Roll, whichever Roll points were reached before it. The first Roll of a
/// dungeon with `fixed` effects is those. Any other: one buff and one debuff, and with
/// `neutral_odds` one neutral effect (the neutral list's plain effects and the dungeon's
/// `type_effects`; with `type_share`, that share of neutral draws are type effects), each picked
/// evenly among the effects not retired, not left out, and that fit beside those of the Rolls with
/// lower numbers ([`fits`]). A list with nothing left to draw gives nothing.
pub fn draw(rules: &DungeonRules, seed: u64, index: usize) -> Roll {
    // (the Rolls before it are drawn again: a point reached out of order can't change what they are)
    let mut before = Roll::default();
    for i in 0..index {
        before.slots.extend(draw_beside(rules, seed_of(seed, i), i, &before).slots);
    }
    draw_beside(rules, seed_of(seed, index), index, &before)
}

/// Each Roll's own seed: the run's, and the Roll's number spread over all its bits (0: the run's).
fn seed_of(seed: u64, index: usize) -> u64 {
    seed ^ (index as u64).wrapping_mul(0xA24B_AED4_963E_E407)
}

/// Whether an effect may come beside those a run has: not one of them, and no second weather (a
/// battle starts in one only).
fn fits(d: &Def, beside: &Roll) -> bool {
    !beside.has(&d.key)
        && !(weather_of(d).is_some() && beside.effects().any(|(_, b)| weather_of(b).is_some()))
}

/// One Roll (see [`draw`]) with a seed of its own, `before` = the effects of those before it.
fn draw_beside(rules: &DungeonRules, seed: u64, index: usize, before: &Roll) -> Roll {
    let t = table();
    if index == 0 && !rules.fixed.is_empty() {
        // (`check` proved each one names an effect, and that they fit a roll)
        let slots = rules.fixed.iter().filter_map(|f| parse_slot_key(t, f).ok()).collect();
        return Roll { slots };
    }
    let mut dice = Dice::new(seed);
    let kept = |d: &&Def| !d.retired && !rules.leaves_out.contains(&d.key) && fits(d, before);
    let mut slots = Vec::new();
    for list in [List::Buff, List::Debuff] {
        let pool: Vec<&Def> = t.list(list).iter().filter(kept).collect();
        if let Some(d) = pick(&pool, &mut dice) {
            slots.push(Slot { list, id: d.id });
        }
    }
    let (num, den) = rules.neutral_odds.as_deref().and_then(fraction).unwrap_or((0, 1));
    if dice.below(u64::from(den)) < u64::from(num) {
        let neutral = t.list(List::Neutral);
        let plain: Vec<&Def> = neutral.iter().filter(kept).filter(|d| !d.is_type()).collect();
        let types: Vec<&Def> = neutral
            .iter()
            .filter(kept)
            .filter(|d| d.is_type() && rules.type_effects.contains(&d.key))
            .collect();
        let pool = match rules.type_share.as_deref().and_then(fraction) {
            Some((n, d)) if !plain.is_empty() && !types.is_empty() => {
                if dice.below(u64::from(d)) < u64::from(n) { types } else { plain }
            }
            _ => plain.into_iter().chain(types).collect(),
        };
        if let Some(d) = pick(&pool, &mut dice) {
            slots.push(Slot { list: List::Neutral, id: d.id });
        }
    }
    Roll { slots }
}

/// One of the pool, evenly (`None` when it's empty).
fn pick<'a>(pool: &[&'a Def], dice: &mut Dice) -> Option<&'a Def> {
    (!pool.is_empty()).then(|| pool[dice.below(pool.len() as u64) as usize])
}

// --- in battle ----------------------------------------------------------------------------------

/// battler's condition id of an effect ("keen_eye" → "runkeeneye").
pub fn condition_id(key: &str) -> String {
    format!("run{}", key.replace('_', ""))
}

/// Whether battler's condition id `id` is a run effect's ("runkeeneye"): the panel's field strip
/// leaves those out (the app's run badge shows the run's effects, by their names).
pub fn is_condition(id: &str) -> bool {
    // (every effect's id, made once: the panel asks for each condition it shows)
    static IDS: OnceLock<std::collections::HashSet<String>> = OnceLock::new();
    IDS.get_or_init(|| {
        let t = table();
        List::ALL.into_iter().flat_map(|list| t.list(list).iter().map(|d| condition_id(&d.key))).collect()
    })
    .contains(id)
}

/// The name battler logs for it (`condition:Run keen_eye`): the translator finds the key in it.
pub fn condition_name(key: &str) -> String {
    format!("Run {key}")
}

/// The run effect key in a log value such as `condition:Run keen_eye` or `Run keen_eye`.
pub fn key_in_log(value: &str) -> Option<&str> {
    let v = value.strip_prefix("condition:").unwrap_or(value);
    v.strip_prefix("Run ")
}

/// The format rule that puts an effect on a battle ("Run Effect keen_eye"; battler's clause id
/// `runeffectkeeneye`).
fn rule_name(key: &str) -> String {
    format!("Run Effect {key}")
}

/// The rules file, read once.
fn rules() -> &'static serde_json::Map<String, Value> {
    static R: OnceLock<serde_json::Map<String, Value>> = OnceLock::new();
    R.get_or_init(|| serde_json::from_str(RULES).expect("engine/core/data/run_effects.json is valid"))
}

/// The weather an effect starts a battle in, if it has one of its own.
fn weather_of(d: &Def) -> Option<&'static str> {
    rules().get(&d.key)?.get("default_weather")?.as_str()
}

/// An effect's rule with its numbers filled in (a type effect: the shared `type` rule).
fn rule_of(d: &Def) -> Result<Value> {
    let rules = rules();
    let mut rule = rules.get(&d.key).with_context(|| format!("{} has no rule", d.key))?;
    if let Some(shared) = rule.as_str() {
        rule = rules.get(shared).with_context(|| format!("{}: no shared rule {shared:?}", d.key))?;
    }
    crate::affixes::program(rule, &d.numbers)
}

/// Every engine effect as a battler condition (for the data store): side conditions for buffs and
/// debuffs, field conditions for neutral effects (the same data; where it's put decides).
pub fn conditions() -> Result<HashMap<Id, ConditionData>> {
    let mut out = HashMap::new();
    for list in List::ALL {
        for d in table().list(list).iter().filter(|d| d.built_by == BuiltBy::Engine) {
            let rule = rule_of(d)?;
            let data = serde_json::json!({
                "name": condition_name(&d.key),
                "condition_type": "Condition",
                "no_copy": true,
                "condition": {"callbacks": rule.get("callbacks").cloned().unwrap_or_default()},
            });
            let data: ConditionData =
                serde_json::from_value(data).with_context(|| format!("run effect {}", d.key))?;
            out.insert(Id::from(condition_id(&d.key)), data);
        }
    }
    Ok(out)
}

/// Every engine effect's format rule (a battler clause): at the battle's start it puts the effect
/// on (a buff or debuff on side 0, a neutral one on the field).
pub fn clauses() -> Result<HashMap<Id, ClauseData>> {
    let mut out = HashMap::new();
    for list in List::ALL {
        for d in table().list(list).iter().filter(|d| d.built_by == BuiltBy::Engine) {
            let id = condition_id(&d.key);
            let start = match list {
                List::Buff | List::Debuff => serde_json::json!([
                    "foreach $side in $field.sides:",
                    ["if $side.index == 0:", [format!("add_side_condition: $side {id}")]]
                ]),
                List::Neutral => serde_json::json!([format!("add_pseudo_weather: {id}")]),
            };
            let data = serde_json::json!({
                "name": rule_name(&d.key),
                "description": format!("Duotone's run effect {} (docs/DUNGEON_REVAMP.md)", d.name),
                "effect": {"callbacks": {"on_start_battle": start}},
            });
            let data: ClauseData =
                serde_json::from_value(data).with_context(|| format!("run effect {}", d.key))?;
            out.insert(Id::from(rule_name(&d.key)), data);
        }
    }
    Ok(out)
}
