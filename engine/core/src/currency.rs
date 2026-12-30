//! The currency items' rules (docs/CURRENCY_ITEMS.md; GLOSSARY.md "Currency item"): what each of
//! the affix items does to one Pokémon, and when it may be used. Pure rules: a Pokémon's rarity
//! and affixes go in, its new ones come out; nothing here knows the Bag, the game or the screen.
//!
//! - [`Job`]: what an item does. [`job_of`]: the job of an item, by its number.
//! - [`verdict`]: may this job be used on this Pokémon ("ABLE" / "NOT ABLE" and why).
//! - [`apply`]: use it. It asks [`verdict`] itself, so a job that isn't allowed never changes
//!   anything.
//! - [`apply`]'s answer has the affixes; what a move of Mew's that came or went does to the four moves
//!   is [`crate::affixes::Step`]'s.
//! - [`luck`]: the dice of a save's next use.
//!
//! **What happens to the affixes** (which may come, how many, how likely) is in
//! [`crate::affixes`], with every other affix rule. This file only says which of its functions a
//! job calls, and on which rarities.
//!
//! **Where an item gets its job:** `"currency": "<job>"` on its entry in `src/items.json`
//! ([`Job::key`] lists the words). So a new item needs its entry there and nothing here. The
//! numbers (the chance item's odds, the affix a Fragment puts on) are in `src/currency.json`. Both
//! files are compiled in (a phone can't read the repository).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::affixes::{self, Affixes, Dice, Holder, MakesWay, Param, Table};
use crate::party_tier::{Odds, Tier};

/// src/currency.json, compiled in (its `wild_drops` are read by engine/host/src/loot.rs).
pub const DATA: &str = include_str!("../../../src/currency.json");
/// src/items.json, compiled in (only the items' numbers and their `currency` are read here).
const ITEMS: &str = crate::own_items::DATA;

/// What a currency item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// One random affix becomes another random one.
    RerollOne,
    /// Every affix is rolled again, as many as the rarity may have.
    RerollAll,
    /// One more random affix.
    AddOne,
    /// One random affix off.
    RemoveOne,
    /// A Trained Pokémon to a random higher rarity, its affixes rolled again.
    Chance,
    /// Plain to Trained.
    StepTrained,
    /// Trained to Gifted.
    StepGifted,
    /// Gifted to Champion.
    StepChampion,
    /// Champion to Legendary.
    StepLegendary,
    /// One random affix that can rise ([`affixes::can_rise`]) goes up one grade.
    RaiseGrade,
    /// The Fragment of Time's affix is put on it ([`puts`]; docs/CURRENCY_ITEMS.md "The Fragments").
    PutTime,
    /// ... and the Fragment of Space's.
    PutSpace,
}

impl Job {
    /// Every job. A job's place + 1 is its number for the app ([`Job::number`],
    /// `DUO_CURRENCY_*` in duo_engine.h): add new ones at the end, here and in the enum.
    pub const ALL: [Job; 12] = [
        Job::RerollOne,
        Job::RerollAll,
        Job::AddOne,
        Job::RemoveOne,
        Job::Chance,
        Job::StepTrained,
        Job::StepGifted,
        Job::StepChampion,
        Job::StepLegendary,
        Job::RaiseGrade,
        Job::PutTime,
        Job::PutSpace,
    ];

    /// The word src/items.json uses for it.
    pub fn key(self) -> &'static str {
        match self {
            Job::RerollOne => "reroll_one",
            Job::RerollAll => "reroll_all",
            Job::AddOne => "add_one",
            Job::RemoveOne => "remove_one",
            Job::Chance => "chance",
            Job::StepTrained => "step_trained",
            Job::StepGifted => "step_gifted",
            Job::StepChampion => "step_champion",
            Job::StepLegendary => "step_legendary",
            Job::RaiseGrade => "raise_grade",
            Job::PutTime => "put_time",
            Job::PutSpace => "put_space",
        }
    }

    /// The job a word names.
    pub fn from_key(key: &str) -> Option<Job> {
        Job::ALL.into_iter().find(|j| j.key() == key)
    }

    /// Its number for the app (1 …; 0 means "no job" there).
    // Rust note: `as u8` on an enum without data gives a variant's place, counted from 0.
    pub fn number(self) -> u8 {
        self as u8 + 1
    }

    /// The job with this number.
    pub fn from_number(n: u8) -> Option<Job> {
        Job::ALL.get(usize::from(n).checked_sub(1)?).copied()
    }
}

/// Why a job can't be used on a Pokémon. The item isn't spent then.
// Rust note: `= 1` … fix the numbers the app gets (`reason as u8`; 0 is "ABLE" there).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum NotAble {
    /// There is no Pokémon (an empty slot; only the C API meets this one).
    NoPokemon = 1,
    /// An Egg.
    Egg = 2,
    /// The save plays without affixes (the new-game setting).
    AffixesOff = 3,
    /// It has no rarity, so no affixes to change.
    Plain = 4,
    /// Its rarity isn't the one this item works on.
    WrongRarity = 5,
    /// It has no affix to change.
    NoAffix = 6,
    /// It has as many affixes as its rarity may.
    Full = 7,
    /// It has only as many affixes as its rarity must.
    AtFewest = 8,
    /// Our own data doesn't allow it (odds that don't read, no affix left that fits). The build's
    /// checks and the tests keep this from players; it is an answer so that it is never a crash.
    Broken = 9,
    /// The only move it knows came with an affix this job could take away.
    OnlyMove = 10,
    /// No affix of it can rise ([`affixes::can_rise`]): each is at its top grade (one with a single grade
    /// always is) or does nothing on this Pokémon for good.
    AtTop = 11,
    /// It has the affix this job puts on ([`puts`]).
    HasIt = 12,
}

/// The Pokémon a job is used on, as the rules see it.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub affixes: &'a Affixes,
    pub egg: bool,
    /// The save's new-game setting "affixes off".
    pub affixes_off: bool,
    /// The Pokémon as a roll sees it: its moves, what it can become, its types. **Only [`apply`] asks for
    /// its types** (a Veteran's): [`verdict`] answers the same without them.
    pub holder: Holder<'a>,
}

/// May `job` be used on this Pokémon?
// Rust note: `Result<(), NotAble>` says "fine, nothing to add" (`Ok(())`) or why not (`Err`).
pub fn verdict(job: Job, on: Target) -> Result<(), NotAble> {
    judge(job, on, chance_odds())
}

/// Which affix of this Pokémon makes way when `job` is used on it, for the screen to say **before**
/// the use. `None`: none does (another job, or it has room). Ask it only when [`verdict`] is fine.
pub fn makes_way(job: Job, a: &Affixes) -> Option<MakesWay> {
    affixes::makes_way(a, puts(job)?)
}

/// Uses `job` on this Pokémon: its new rarity and affixes, or why it can't be ([`verdict`]).
/// The same dice seed gives the same result.
pub fn apply(job: Job, on: Target, dice: &mut Dice) -> Result<Affixes, NotAble> {
    apply_from(affixes::table(), job, on, dice)
}

/// [`apply`] with the new affixes from `list` instead of the game's own (the proof that a save's
/// items bring what they brought from 0.2.6's list: tests/affixes_before.rs).
pub fn apply_from(list: &Table, job: Job, on: Target, dice: &mut Dice) -> Result<Affixes, NotAble> {
    carry_out(list, job, on, dice, chance_odds())
}

/// The dice of a save's next use of `job`: fixed by the save alone, so loading it again gives the
/// same result (docs/CURRENCY_ITEMS.md "The luck of a use", with the ways round it this shuts out).
/// `trainer` = its trainer ID | secret ID << 16, `uses` = how often it has used this job.
/// **Never change the formula:** it would be new luck for every save.
pub fn luck(trainer: u32, job: Job, uses: u16) -> Dice {
    let place = u64::from(trainer) << 32 | u64::from(job.number()) << 16 | u64::from(uses);
    // (one roll first: neighbouring counts start far apart)
    Dice::new(Dice::new(place).roll())
}

/// The Pokémon's rarity (rarity bytes above 4 mean nothing: plain, as the party tier counts them).
fn rarity_of(a: &Affixes) -> Tier {
    Tier::from_game(u32::from(a.rarity))
}

/// [`verdict`] with these odds for the chance item (`None`: the file's can't be read).
fn judge(job: Job, on: Target, odds: Option<&Odds>) -> Result<(), NotAble> {
    let only_if = |fine: bool, why: NotAble| if fine { Ok(()) } else { Err(why) };
    only_if(!on.affixes_off, NotAble::AffixesOff)?;
    only_if(!on.egg, NotAble::Egg)?;
    let (a, rarity) = (on.affixes, rarity_of(on.affixes));
    // the jobs that raise the rarity work on one rarity only; the others need one, and then what
    // they change (how many affixes a rarity may have: affixes.rs)
    let raises = |from: Tier| only_if(rarity == from, NotAble::WrongRarity);
    let changes = |fine: bool, why: NotAble| {
        only_if(rarity != Tier::None, NotAble::Plain)?;
        only_if(fine, why)
    };
    // (a job that may take an affix away must leave a move: Mew's goes with its affix)
    let taught = a.taught_move();
    let only_mews = taught.is_some_and(|mews| on.holder.moves.into_iter().filter(|&id| id != 0).eq([mews]));
    let takes = match job {
        Job::RerollOne | Job::RerollAll | Job::RemoveOne | Job::Chance => true,
        // (only when Mew's is among those one of which makes way)
        Job::PutTime | Job::PutSpace => makes_way(job, a).is_some_and(|who| {
            a.graded().any(|(def, _)| def.param == Some(Param::TaughtMove) && who.may_be(def))
        }),
        _ => false,
    };
    let answer = match job {
        Job::RerollOne => changes(!a.ids.is_empty(), NotAble::NoAffix),
        Job::RerollAll => changes(true, NotAble::Plain),
        Job::AddOne => changes(affixes::has_room(a), NotAble::Full),
        Job::RemoveOne => changes(affixes::can_lose(a), NotAble::AtFewest),
        Job::Chance => raises(Tier::Trained).and(only_if(odds.is_some(), NotAble::Broken)),
        Job::StepTrained => raises(Tier::None),
        Job::StepGifted => raises(Tier::Trained),
        Job::StepChampion => raises(Tier::Gifted),
        Job::StepLegendary => raises(Tier::Champion),
        Job::RaiseGrade => {
            let rises = affixes::can_rise(a, &on.holder);
            changes(!a.ids.is_empty(), NotAble::NoAffix).and(only_if(rises, NotAble::AtTop))
        }
        // on any rarity, and on none: a plain one becomes Trained
        Job::PutTime | Job::PutSpace => match puts(job) {
            Some(id) => only_if(rarity == Tier::None || !a.ids.contains(&id), NotAble::HasIt),
            None => Err(NotAble::Broken),
        },
    };
    answer.and(only_if(!(takes && only_mews), NotAble::OnlyMove))
}

/// [`apply`] with these odds for the chance item. Nothing here can stop the program: what our own
/// data doesn't allow is [`NotAble::Broken`].
fn carry_out(
    list: &Table,
    job: Job,
    on: Target,
    dice: &mut Dice,
    odds: Option<&Odds>,
) -> Result<Affixes, NotAble> {
    judge(job, on, odds)?;
    let (a, holder) = (on.affixes, &on.holder);
    // Rust note: `ok_or` turns `None` into an error. After the verdict a `None` can only mean that
    // the affix list has nothing left that fits, which a test rules out (tests/currency.rs).
    match job {
        Job::RerollOne => list.reroll_one(a, holder, dice).ok_or(NotAble::Broken),
        Job::RerollAll => Ok(list.roll_set(a.rarity, holder, dice)),
        Job::AddOne => list.add_one(a, holder, dice).ok_or(NotAble::Broken),
        Job::RemoveOne => list.remove_one(a, dice).ok_or(NotAble::Broken),
        Job::Chance => {
            // (`max`: a row whose sum rounds just under 100 can't leave it plain)
            let to = odds.ok_or(NotAble::Broken)?.roll(dice).max(Tier::Gifted as u8);
            Ok(list.roll_set(to, holder, dice))
        }
        // the verdict let through only the rarity just below the step's own: one up from here
        Job::StepTrained | Job::StepGifted | Job::StepChampion | Job::StepLegendary => {
            Ok(list.raise(a, rarity_of(a) as u8 + 1, holder, dice))
        }
        Job::RaiseGrade => list.raise_grade(a, holder, dice).ok_or(NotAble::Broken),
        Job::PutTime | Job::PutSpace => {
            puts(job).and_then(|id| list.put(a, id, holder, dice)).ok_or(NotAble::Broken)
        }
    }
}

/// The chance item's odds from src/currency.json's text: a row as src/party_tier.json's, never
/// plain or Trained (it always raises a Trained Pokémon).
pub fn parse_chance(text: &str) -> Result<Odds> {
    let v: Value = serde_json::from_str(text)?;
    let odds = Odds::from_json(v.get("chance").context("no chance")?).context("chance")?;
    if odds.percent(Tier::None as u8) != 0.0 || odds.percent(Tier::Trained as u8) != 0.0 {
        bail!("chance: it always raises a Trained Pokémon (plain and trained must be 0)");
    }
    Ok(odds)
}

/// The compiled-in odds, read once. A broken src/currency.json never gets this far: codebuild
/// checks it by the same rules before every build (codebuild/src/currency.rs), and this crate's
/// tests read it. If one did, `None`: the chance item is then never able, and the app plays on.
pub fn chance_odds() -> Option<&'static Odds> {
    static ODDS: OnceLock<Option<Odds>> = OnceLock::new();
    ODDS.get_or_init(|| parse_chance(DATA).ok()).as_ref()
}

/// The affix each job of the Fragments puts on, from src/currency.json's text: `puts`, job → the
/// affix's id. One every Pokémon can have: in the list, not retired, and taking nothing from the Pokémon
/// (a Veteran's type, Mew's move).
pub fn parse_puts(text: &str) -> Result<BTreeMap<u8, u8>> {
    let v: Value = serde_json::from_str(text)?;
    let puts = v.get("puts").and_then(Value::as_object).context("no puts")?;
    let mut out = BTreeMap::new();
    for (word, id) in puts {
        let job = Job::from_key(word).filter(|job| matches!(job, Job::PutTime | Job::PutSpace));
        let job = job.with_context(|| format!("puts: {word} isn't a job that puts an affix on"))?;
        let def = id.as_u64().and_then(|id| affixes::table().get(u8::try_from(id).ok()?));
        let def = def.filter(|def| !def.retired && def.param.is_none());
        out.insert(job.number(), def.with_context(|| format!("puts: {word}: no affix {id} to put on"))?.id);
    }
    if out.len() != 2 {
        bail!("puts: each of put_time and put_space needs its affix");
    }
    Ok(out)
}

/// The affix (its id) this job puts on; `None` for every other job. Read once; a file that doesn't read
/// (codebuild and this crate's tests rule it out) leaves the Fragments never able.
pub fn puts(job: Job) -> Option<u8> {
    static PUTS: OnceLock<Option<BTreeMap<u8, u8>>> = OnceLock::new();
    PUTS.get_or_init(|| parse_puts(DATA).ok()).as_ref()?.get(&job.number()).copied()
}

/// Which items have a job, from src/items.json's text: item number → job. An item's number is
/// `first_id` + its place in `items`. A `currency` that names no job is an error, not ignored.
pub fn parse_items(text: &str) -> Result<BTreeMap<u16, Job>> {
    let mut out = BTreeMap::new();
    for (id, item) in crate::own_items::rows(text)? {
        let Some(word) = item.get("currency") else { continue };
        let job = word.as_str().and_then(Job::from_key).with_context(|| {
            let known = Job::ALL.map(Job::key).join(", ");
            format!("item {id} ({}): currency {word} isn't a job ({known})", item["name"])
        })?;
        out.insert(id, job);
    }
    Ok(out)
}

/// The items with a job, read once (`None`: src/items.json doesn't read, which this crate's tests
/// rule out; no item has a job then, and the app plays on).
pub fn jobs() -> Option<&'static BTreeMap<u16, Job>> {
    static JOBS: OnceLock<Option<BTreeMap<u16, Job>>> = OnceLock::new();
    JOBS.get_or_init(|| parse_items(ITEMS).ok()).as_ref()
}

/// The job of an item (the game's item number); `None` for every other item.
pub fn job_of(item: u16) -> Option<Job> {
    jobs()?.get(&item).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Odds that don't read (a build no check saw): the chance item says so and changes nothing;
    /// it never stops the program, and the other jobs work as before.
    #[test]
    fn broken_odds_only_put_the_chance_item_out_of_use() {
        let holder = Holder { own_types: &[9], ..Default::default() };
        let trained = affixes::roll_set(1, &holder, &mut Dice::new(3));
        let on = Target { affixes: &trained, egg: false, affixes_off: false, holder };
        let broken = parse_chance(r#"{"chance": [0, 0, 80, 17, 2]}"#).ok();
        assert_eq!(broken, None);
        assert_eq!(judge(Job::Chance, on, broken.as_ref()), Err(NotAble::Broken));
        let mut dice = Dice::new(1);
        assert_eq!(
            carry_out(affixes::table(), Job::Chance, on, &mut dice, broken.as_ref()),
            Err(NotAble::Broken)
        );
        assert!(carry_out(affixes::table(), Job::StepGifted, on, &mut dice, broken.as_ref()).is_ok());
    }
}
