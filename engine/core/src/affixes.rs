//! Affixes (Engine 9): extra traits a Pokémon carries into battle, named before it (a
//! **prefix**, "Touched by Dialga …") or after it (a **suffix**, "… the Fire Veteran"), and the
//! Pokémon's **rarity** (Trained / Gifted / Champion / Legendary), which sets how many it has.
//! Each affix has a **grade** (1–3: how strong it is), and a player's EVs in the affix's stat add
//! up to one grade's worth more. Words: GLOSSARY.md "Affixes"; how it all fits:
//! docs/BATTLE_ENGINE.md "Engine 9: affixes" and "Affix grades".
//!
//! Two files, both compiled in (a phone can't read the repository):
//!
//! - `src/affixes.json`: the tunable part (ids, names, weights, numbers per grade, rarities). How
//!   often a wild Pokémon has each rarity is src/party_tier.json's ([`crate::party_tier`]).
//!   **Ids are stored in each Pokémon's data, so the list is append-only.**
//! - `engine/core/data/affix_effects.json`: each affix's rule in battler's fxlang, by key.
//!
//! In battle an affix is a battler *condition* that our fork of battler keeps on its Pokémon for
//! the whole battle (`MonData::affixes`: not suppressed by anything, not copied, not swapped; its
//! effect state lasts the whole battle). The parts:
//!
//! - this file: the table ([`table`]), a Pokémon's set ([`Affixes`]), battler's name for one affix
//!   at one strength ([`BattlerId`]), sets written by hand ([`from_keys`]);
//! - [`bytes`]: the set in a Pokémon's record, **the one place that knows how a grade is packed**;
//! - [`holder`]: what an affix asks about its Pokémon ([`Holder`]), and the base stats one gives;
//! - [`taught`]: the move "Taught by Mew" gives, and what that does to the four moves ([`Step`]);
//! - [`strength`]: each affix's numbers at a grade and with EVs ([`Strength`]);
//! - [`words`]: what a screen says about an affix in those numbers;
//! - [`rules`]: the conditions battler gets ([`conditions`], [`condition`]) and the stats a screen
//!   shows ([`lasting_stats`]);
//! - `aura`: which legendary's aura the battle screen shows ([`Affixes::auras`]);
//! - [`roll`]: a wild Pokémon's set ([`roll_with`]) and what the currency items do to a set
//!   ([`Table::reroll_one`], [`Table::add_one`], [`Table::remove_one`], [`Table::raise`],
//!   [`Table::raise_grade`]; [`crate::currency`] says when).

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::names::Names;
use crate::party::Stats;

mod aura;
pub mod bytes;
pub mod holder;
pub mod roll;
pub mod rules;
pub mod strength;
pub mod taught;
pub mod words;

pub use aura::Needs;
pub use bytes::{BYTE_RARITY, BYTES_IDS, RECORD_BYTES};
pub use holder::{Holder, LastForm};
pub use roll::{Dice, MakesWay, can_lose, can_rise, has_room, makes_way, roll_set, roll_with};
pub(crate) use rules::program;
pub use rules::{AffixStats, Body, condition, conditions, lasting_stats};
pub use strength::{FULL_EVS, Part, Ratio, Strength};
pub use taught::{Step, TaughtMove, Whose};
pub use words::Detail;

/// src/affixes.json, compiled in.
const TABLE: &str = include_str!("../../../src/affixes.json");

/// The highest id there can ever be: an id has 6 bits of its byte in a Pokémon's record (the other
/// 2 hold its grade: [`bytes`]).
pub const MAX_ID: u8 = 63;
/// The highest grade there can ever be (2 bits; 0 means "no grade written").
pub const MAX_GRADE: u8 = 3;

/// Named before the Pokémon or after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Prefix,
    Suffix,
}

/// How often an affix is picked (the numbers are in the file's `weights`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weight {
    Common,
    Uncommon,
    Rare,
}

/// A stat whose EVs make an affix stronger (the file's `evs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EvStat {
    Hp,
    Atk,
    Def,
    Spe,
    Spa,
    Spd,
}

impl EvStat {
    /// This stat's value among a Pokémon's six.
    pub fn of(self, stats: &Stats) -> u16 {
        match self {
            EvStat::Hp => stats.hp,
            EvStat::Atk => stats.atk,
            EvStat::Def => stats.def,
            EvStat::Spe => stats.spe,
            EvStat::Spa => stats.spa,
            EvStat::Spd => stats.spd,
        }
    }
}

/// Whose move an affix makes better ([`Def::boosts_move`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoostsMove {
    /// Its holder's.
    Own,
    /// Its holder's partner's (the Bodyguard).
    Partner,
}

/// How often an affix acts in a battle before nothing is left of it ([`Def::times_at`]).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Times {
    Count(u8),
    /// The one of its `numbers` that says it, for each grade.
    Number(String),
}

/// What an affix takes from the Pokémon it is on, so who can have it ([`Holder::can_have`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Param {
    /// One of its own types, rolled with the affix and kept in its record (the Veteran).
    OwnType,
    /// The last form it can still reach, which its base stats move towards (the Prodigy): its number
    /// `part` says how far. Never kept: [`Holder::last_form`].
    LastForm,
    /// A move its species can't learn, rolled with the affix and kept in its record (Taught by Mew:
    /// [`taught`]). In `detail`, `%move%` is its name.
    TaughtMove,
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
    /// What it does, in plain words true at every grade (the summary's text).
    pub text: String,
    /// The same with this Pokémon's numbers, shown while Shift is held ([`words`]). `None`: `text`
    /// says it all.
    #[serde(default)]
    pub detail: Option<Detail>,
    /// The battle says its name each time it acts, not the first time only
    /// (engine/host/src/translate/engine9.rs).
    #[serde(default)]
    pub says_each_time: bool,
    /// It makes a move better: the battle shows it before that move's animation, not where the damage
    /// is worked out (engine/host/src/translate/engine9.rs). `None`: it does something else.
    #[serde(default)]
    pub boosts_move: Option<BoostsMove>,
    /// It is used up after so many times. `None`: it goes on, or what it did lasts.
    #[serde(default)]
    pub times: Option<Times>,
    /// What it takes from its Pokémon (`None`: nothing, anybody can have it).
    #[serde(default)]
    pub param: Option<Param>,
    /// The words in place of `text` and `detail` while its Pokémon hasn't got what `param` takes any
    /// more (a Prodigy at its last form). In `detail`, `%last%` is the last form's name.
    #[serde(default)]
    pub idle: Option<String>,
    /// How many grades it has: 3, or 1 for an affix that is on or off (Wished by Jirachi).
    #[serde(default = "three_grades")]
    pub grades: u8,
    /// The grade a record or a hand-made set without one means. For the 36 affixes of 0.2.x it is
    /// the grade that equals their strength then, so **a Pokémon caught before grades existed is
    /// exactly as strong as it was. Never change one that has shipped.** A later affix has none in
    /// the file: no record without a grade holds it, and a hand-made set that names none means
    /// grade 1.
    #[serde(default = "first_grade")]
    pub was: u8,
    /// The stats whose EVs make it stronger (the higher one counts); empty = EVs change nothing.
    #[serde(default)]
    pub evs: Vec<EvStat>,
    /// What its rule uses, by name: one value (the same at every grade), one per grade, or one per
    /// grade and then the most EVs can make of grade 3 ([`strength`]).
    #[serde(default)]
    pub numbers: serde_json::Map<String, serde_json::Value>,
    /// A legendary's: what it is worth to a team, per grade, and the attack it does nothing without
    /// (`aura`). None for one that does nothing in battle.
    #[serde(default)]
    pub worth: Vec<f64>,
    #[serde(default)]
    pub needs: Option<Needs>,
    /// Never rolled again (kept so stored ids still mean something).
    #[serde(default)]
    pub retired: bool,
}

fn three_grades() -> u8 {
    MAX_GRADE
}

fn first_grade() -> u8 {
    1
}

impl Def {
    /// It carries one of the Pokémon's own types (the Veteran).
    pub fn wants_own_type(&self) -> bool {
        self.param == Some(Param::OwnType)
    }

    /// The grade a stored one means: none written (0) is [`Def::was`], and one above the affix's
    /// highest (a damaged record) is its highest. Always 1 ..= `grades`.
    pub fn grade_read(&self, stored: u8) -> u8 {
        if stored == 0 { self.was } else { stored.min(self.grades) }
    }

    /// How often it acts in a battle at `grade`, then never again. `None`: no such end.
    pub fn times_at(&self, grade: u8) -> Option<u8> {
        match self.times.as_ref()? {
            Times::Count(n) => Some(*n),
            Times::Number(name) => {
                let of = self.numbers.get(name)?.as_array()?.get(usize::from(grade).checked_sub(1)?)?;
                u8::try_from(of.as_u64()?).ok()
            }
        }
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
    /// How often a new affix gets grade 1, 2 and 3, in percent.
    pub grades: [f64; 3],
    /// The weights it may roll (Trained: no rare ones). A Fragment puts its own on whatever this says
    /// ([`Table::put`]), so a Pokémon may have one its rarity never rolls.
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
    /// The table from the file's text, checked ([`Table::check`]).
    pub fn parse(text: &str) -> Result<Table> {
        let table: Table = serde_json::from_str(text)?;
        table.check()?;
        Ok(table)
    }

    /// What the rest of the engine takes for granted about the file. An id fits its 6 bits and
    /// comes once; a key is small letters only (battler's name for an affix puts its grade and EVs
    /// after the key as `g2e126`: [`BattlerId`]); grades and numbers are what [`strength`] reads.
    fn check(&self) -> Result<()> {
        for (n, def) in self.affixes.iter().enumerate() {
            let what = format!("affix {} ({})", def.id, def.key);
            ensure!((1..=MAX_ID).contains(&def.id), "{what}: an id is 1 to {MAX_ID}");
            ensure!(
                self.affixes[..n].iter().all(|d| d.id != def.id && d.key != def.key),
                "{what}: its id or key comes twice"
            );
            ensure!(
                !def.key.is_empty() && def.key.bytes().all(|b| b.is_ascii_lowercase()),
                "{what}: a key is small letters only"
            );
            ensure!((1..=MAX_GRADE).contains(&def.grades), "{what}: 1 to {MAX_GRADE} grades");
            ensure!((1..=def.grades).contains(&def.was), "{what}: `was` is one of its grades");
            ensure!(
                def.times.is_none() || (1..=def.grades).all(|g| def.times_at(g).is_some_and(|n| n > 0)),
                "{what}: `times` is a count or one of its numbers, for every grade"
            );
            def.check_numbers().with_context(|| what.clone())?;
            def.check_words().with_context(|| what.clone())?;
            let grows = def.param == Some(Param::LastForm);
            let named = grows || def.param == Some(Param::TaughtMove);
            ensure!(def.idle.is_some() == named, "{what}: `idle` goes with `param` last_form or taught_move");
            ensure!(!grows || def.number("part", 1, 0).is_some(), "{what}: no number `part`");
        }
        for rarity in self.rarities.values() {
            let sum: f64 = rarity.grades.iter().sum();
            ensure!(
                rarity.grades.iter().all(|&p| p >= 0.0) && (sum - 100.0).abs() < 1e-6,
                "rarity {}: its grades' odds must add up to 100",
                rarity.name
            );
        }
        Ok(())
    }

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
    T.get_or_init(|| Table::parse(TABLE).expect("src/affixes.json is valid"))
}

/// battler's condition id for an affix key with no grade said ("dialga" → "affixdialga": its `was`
/// grade, [`BattlerId`]).
pub fn condition_id(key: &str) -> String {
    BattlerId { key, grade: None, evs: 0 }.to_string()
}

/// The name battler logs for an affix (`condition:Affix dialga`), **the same at every grade and
/// with any EVs**: the translator and the Foe AI's memory find the key in it.
pub fn condition_name(key: &str) -> String {
    format!("Affix {key}")
}

/// The affix key in a log value such as `condition:Affix dialga` or `Affix dialga`.
pub fn key_in_log(value: &str) -> Option<&str> {
    let v = value.strip_prefix("condition:").unwrap_or(value);
    v.strip_prefix("Affix ")
}

/// battler's name for one affix at one strength: the condition a Pokémon goes into battle with.
///
/// - `affixswift`: no grade said. What 0.2.x wrote, and what this build writes for the affix's
///   [`Def::was`] grade without EVs, so every trainer's set, every old battle record and every
///   Pokémon caught before is named (and so fights) exactly as it was.
/// - `affixswiftg1`: grade 1.
/// - `affixswiftg3e126`: grade 3, and 126 EVs in the affix's stat (a player's Pokémon).
///
/// The Veteran's type follows a colon as before (`affixveterang3:fire`): battler cuts it off and
/// hands it to the rule, so it is no part of this name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BattlerId<'a> {
    pub key: &'a str,
    /// `None`: no grade said (the affix's `was` grade).
    pub grade: Option<u8>,
    /// The EVs that count, 0 to [`FULL_EVS`].
    pub evs: u8,
}

impl<'a> BattlerId<'a> {
    /// Reads a name battler was given (a type after a colon is passed over). `None`: not an
    /// affix's name. A key has no digits ([`Table::check`]), so the first digit ends it.
    pub fn parse(id: &'a str) -> Option<Self> {
        let name = id.split_once(':').map_or(id, |(name, _type)| name).strip_prefix("affix")?;
        let Some(digit) = name.find(|c: char| c.is_ascii_digit()) else {
            return Some(BattlerId { key: name, grade: None, evs: 0 });
        };
        // (the letter before the first digit is the `g`)
        let key = name[..digit].strip_suffix('g')?;
        let (grade, evs) = match name[digit..].split_once('e') {
            Some((grade, evs)) => (grade, evs.parse().ok().filter(|&e: &u8| e <= FULL_EVS)?),
            None => (&name[digit..], 0),
        };
        let grade = grade.parse().ok().filter(|g| (1..=MAX_GRADE).contains(g))?;
        Some(BattlerId { key, grade: Some(grade), evs })
    }

    /// The name of `def` at `grade` (one of its own: [`Def::grade_read`]) with `evs` counted.
    pub fn of(def: &'a Def, grade: u8, evs: u8) -> Self {
        let plain = grade == def.was && evs == 0;
        BattlerId { key: &def.key, grade: (!plain).then_some(grade), evs }
    }
}

// Rust note: `impl Display` is what `format!("{id}")` and `.to_string()` use.
impl std::fmt::Display for BattlerId<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "affix{}", self.key)?;
        match (self.grade, self.evs) {
            (None, _) => Ok(()),
            (Some(grade), 0) => write!(f, "g{grade}"),
            (Some(grade), evs) => write!(f, "g{grade}e{evs}"),
        }
    }
}

/// A Pokémon's affixes as the game keeps them (docs/SAVE_BLOCK.md "Affixes in the Pokémon's own
/// data"): its rarity, the ids (prefixes, then suffixes), each one's grade and the Veteran's type.
// Rust note: `skip_serializing_if` leaves `grades` out of the JSON when no grade is written, so a
// set from before grades reads and writes as it always did. `from = "AffixesRead"` reads the JSON
// into that struct first (its `default` takes a JSON without `grades`) and makes this one of it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(from = "AffixesRead")]
pub struct Affixes {
    /// 0 plain, 1 Trained, 2 Gifted, 3 Champion, 4 Legendary.
    pub rarity: u8,
    /// Affix ids, prefixes first (at most 4 of each kind).
    pub ids: Vec<u8>,
    /// Each id's grade **as the record has it**, beside `ids`: 1–3, or **0 = none written** (a
    /// Pokémon from before grades, a hand-made set that names none), which means the affix's
    /// [`Def::was`]. **As long as `ids`**: everything here that makes a set gives every id its
    /// entry (the record's bytes, a roll, a hand-made set, JSON, also JSON from before grades,
    /// which has no `grades`). A set written out by hand with a shorter list (`grades: vec![]`
    /// in a test) means 0 for the rest: [`Affixes::grade_written`] and `==` read it so.
    /// Ask [`Affixes::grade`] for the grade an affix has; this is only what [`bytes`] reads and
    /// writes.
    #[serde(default, skip_serializing_if = "no_grade_written")]
    pub grades: Vec<u8>,
    /// The game's type number for the Veteran (`None` = no Veteran).
    #[serde(default)]
    pub veteran_type: Option<u8>,
    /// The game's number of the move Mew taught it, **as the record has it**: a record without the
    /// affix may hold anything there. Ask [`Affixes::taught_move`]. `None` = 0; left out of the JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taught: Option<u16>,
}

/// [`Affixes`] as its JSON has it: `grades` may be missing (a build from before grades wrote it).
#[derive(Deserialize)]
struct AffixesRead {
    rarity: u8,
    ids: Vec<u8>,
    #[serde(default)]
    grades: Vec<u8>,
    #[serde(default)]
    veteran_type: Option<u8>,
    #[serde(default)]
    taught: Option<u16>,
}

impl From<AffixesRead> for Affixes {
    fn from(read: AffixesRead) -> Affixes {
        let AffixesRead { rarity, ids, mut grades, veteran_type, taught } = read;
        // one entry per id: none written is 0, and a longer list than `ids` means nothing
        grades.resize(ids.len(), 0);
        Affixes { rarity, ids, grades, veteran_type, taught }
    }
}

fn no_grade_written(grades: &[u8]) -> bool {
    grades.iter().all(|&g| g == 0)
}

// Rust note: `PartialEq` is written by hand because `grades` may be left short: `[2]` and `[2, 0]`
// beside two ids say the same thing, and the derived comparison would call them different.
impl PartialEq for Affixes {
    fn eq(&self, other: &Self) -> bool {
        self.rarity == other.rarity
            && self.ids == other.ids
            && self.veteran_type == other.veteran_type
            && self.taught == other.taught
            && (0..self.ids.len()).all(|n| self.grade_written(n) == other.grade_written(n))
    }
}

impl Eq for Affixes {}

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

    /// A set from its affixes as (id, written grade) in any order: prefixes go first, each side in
    /// id order (the order every set is kept in).
    pub fn in_order(rarity: u8, mut graded: Vec<(u8, u8)>, veteran_type: Option<u8>) -> Affixes {
        let t = table();
        graded.sort_by_key(|&(id, _)| (t.get(id).map(|d| d.kind == Kind::Suffix), id));
        // Rust note: `unzip` splits a list of pairs into two lists.
        let (ids, grades) = graded.into_iter().unzip();
        Affixes { rarity, ids, grades, veteran_type, taught: None }
    }

    /// Plain: no rarity, no affixes.
    pub fn is_plain(&self) -> bool {
        self.rarity == 0 && self.ids.is_empty()
    }

    /// The grade written for the affix at place `n` of `ids` (0 = none).
    pub fn grade_written(&self, n: usize) -> u8 {
        self.grades.get(n).copied().unwrap_or(0)
    }

    /// The grade the affix `id` has ([`Def::grade_read`]). `None`: the Pokémon hasn't got it, or
    /// the table doesn't know it.
    pub fn grade(&self, id: u8) -> Option<u8> {
        let n = self.ids.iter().position(|&i| i == id)?;
        Some(table().get(id)?.grade_read(self.grade_written(n)))
    }

    /// Its affixes the table knows, each with its grade, in `ids`' order.
    pub fn graded(&self) -> impl Iterator<Item = (&'static Def, u8)> + '_ {
        let t = table();
        self.ids.iter().enumerate().filter_map(move |(n, &id)| {
            let def = t.get(id)?;
            Some((def, def.grade_read(self.grade_written(n))))
        })
    }

    /// battler's list for `MonData::affixes` (`affixdialga`, `affixswiftg3e126`,
    /// `affixveteran:fire`: [`BattlerId`]). `evs`: the Pokémon's EVs **when it is a player's**
    /// (their own, a co-op partner's, a VS opponent's): they make its affixes stronger
    /// ([`strength`]). `None` for everybody else: a trainer's and a wild Pokémon's EVs never count.
    pub fn to_battler(&self, names: &Names, evs: Option<&Stats>) -> Vec<String> {
        self.graded()
            .map(|(def, grade)| {
                let counted = evs.map_or(0, |evs| def.evs_counted(evs));
                let id = BattlerId::of(def, grade, counted);
                match (def.wants_own_type(), self.veteran_type.and_then(|v| names.type_of(v))) {
                    (true, Some(typ)) => format!("{id}:{}", type_word(typ).to_lowercase()),
                    _ => id.to_string(),
                }
            })
            .collect()
    }

    /// What each of its affixes does on this Pokémon at its grade and with these EVs (`None` as for
    /// [`Affixes::to_battler`]), for the screens.
    pub fn strengths(&self, holder: &Holder, evs: Option<&Stats>) -> Vec<Strength> {
        self.graded().map(|(def, grade)| holder.fill_in(def, self, def.strength(grade, evs))).collect()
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

/// One affix as written by hand: `swift`, `swift@3` (a grade), `veteran:Fire` (the Veteran's type),
/// `veteran:Fire@3`, `mew:Moonblast@2` (the move Mew taught). The grade comes last, after what it is of.
pub struct HandKey<'a> {
    pub def: &'static Def,
    /// `None`: no grade written (the affix's `was`).
    pub grade: Option<u8>,
    pub of: Option<&'a str>,
}

impl<'a> HandKey<'a> {
    pub fn parse(text: &'a str) -> Result<Self> {
        let (rest, grade) = match text.rsplit_once('@') {
            Some((rest, grade)) => (rest, Some(grade)),
            None => (text, None),
        };
        let (key, of) = rest.split_once(':').map_or((rest, None), |(key, of)| (key, Some(of)));
        let def = table().by_key(key).with_context(|| format!("no affix {key:?}"))?;
        // Rust note: `map(..).transpose()` turns an `Option<Result<..>>` into a
        // `Result<Option<..>>`, so `?` can stop at a grade that doesn't read.
        let grade = grade
            .map(|g| {
                g.parse().ok().filter(|g| (1..=def.grades).contains(g)).with_context(|| {
                    format!("{text:?}: {key} has no grade {g:?} (it has 1 to {})", def.grades)
                })
            })
            .transpose()?;
        Ok(HandKey { def, grade, of })
    }
}

/// battler's affix entry for a key as written by hand: "dialga" → "affixdialga", "swift@3" →
/// "affixswiftg3", "veteran:Normal" → "affixveteran:normal". EVs never count for a hand-made set.
pub fn battler_id_of(key: &str) -> Result<String> {
    let hand = HandKey::parse(key)?;
    let id = BattlerId::of(hand.def, hand.grade.unwrap_or(hand.def.was), 0);
    Ok(match hand.of {
        Some(typ) if hand.def.wants_own_type() => format!("{id}:{}", typ.to_lowercase()),
        _ => id.to_string(),
    })
}

/// A set written by hand (src/vgc/teams.json `affixes`, src/rifts.json): rarity name or tier, and
/// affix keys ("veteran:Fire" names the type, "mew:Moonblast" the move, "swift@3" the grade). A key without a grade has none
/// written, which means the affix's `was`: every set from before grades fights as it did.
pub fn from_keys(rarity: &str, keys: &[String], names: &Names) -> Result<Affixes> {
    let t = table();
    let tier = match t.rarities.get(&rarity.to_lowercase()) {
        Some(r) => r.tier,
        None if rarity.is_empty() || rarity == "plain" => 0,
        None => bail!("no rarity {rarity:?}"),
    };
    let (mut veteran_type, mut taught) = (None, None);
    let mut graded = Vec::new();
    for k in keys {
        let hand = HandKey::parse(k)?;
        graded.push((hand.def.id, hand.grade.unwrap_or(0)));
        if hand.def.param == Some(Param::TaughtMove) {
            let name = hand.of.with_context(|| format!("{k:?}: name its move ({k}:Moonblast)"))?;
            taught = Some(names.moves.id(name).with_context(|| format!("no move {name:?}"))?);
        } else if let Some(p) = hand.of {
            let typ = (0..=30u8)
                .find(|&n| names.type_of(n).map(type_word).is_some_and(|w| w.eq_ignore_ascii_case(p)))
                .with_context(|| format!("no type {p:?}"))?;
            veteran_type = Some(typ);
        }
    }
    Ok(Affixes { taught, ..Affixes::in_order(tier, graded, veteran_type) })
}
