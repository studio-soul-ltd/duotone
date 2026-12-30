//! Outfit props as finds: which one, and how often (docs/DRESS_UP_PLAN.md "Finding props while
//! playing"; the numbers: `src/prop_finds.json`).
//!
//! - **Which:** one the player doesn't own, each as likely. Only when every prop is owned does another
//!   of one come. What is already waiting for the player (in this run, as the day's find) counts as
//!   owned, so two finds are never the same prop while another is missing.
//! - **A run's** ([`RunProps`]): one for the boss, always, and in some runs one among the loot. Both are
//!   drawn once, at the run's start, from the save's owner and the run's number, so the same save
//!   loaded again has the same ones. The game keeps them (record 4) and gives them.
//! - **The follower's** are one more kind of what it finds: [`crate::follower`].
//!
//! A prop is found under the number [`item_of`]: past the Bag's items, so nothing takes it for one.

use std::sync::OnceLock;

use anyhow::{Context, Result, ensure};
use duo_engine::affixes::Dice;
use duo_reader::wardrobe::{self, Wardrobe};
use serde::Deserialize;
use serde_json::Value;

/// How many props the collection has a count for.
pub const PROPS: usize = wardrobe::PROPS;

/// A find's number for the prop with this id (src/dressup/props.json).
pub fn item_of(prop: u8) -> u16 {
    wardrobe::PROP_ITEM + u16::from(prop)
}

/// The prop a find's number stands for; `None`: it is an item of the Bag's.
pub fn prop_of(item: u16) -> Option<u8> {
    let prop = u8::try_from(item.checked_sub(wardrobe::PROP_ITEM)?).ok()?;
    (usize::from(prop) < PROPS).then_some(prop)
}

/// How many of each prop the player has, those on their way to them too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Collection([u8; PROPS]);

impl Collection {
    /// What the save has: the wardrobe's, and what the run on has for the player.
    pub fn of(wardrobe: &Wardrobe, run: Option<&RunRecord>) -> Collection {
        // Rust note: `from_fn` makes an array by asking for each place's value.
        let mut all = Collection(std::array::from_fn(|prop| wardrobe::owned(wardrobe, prop as u8)));
        if let Some(run) = run {
            run.props().for_each(|item| all.expect(item));
        }
        all
    }

    pub fn empty() -> Collection {
        Collection([0; PROPS])
    }

    /// This find waits for the player, if it is a prop.
    pub fn expect(&mut self, item: u16) {
        if let Some(prop) = prop_of(item) {
            let count = &mut self.0[usize::from(prop)];
            *count = count.saturating_add(1);
        }
    }

    /// The next prop to find, and it is waiting from now on. `None`: the player has all there can be.
    pub fn draw(&mut self, dice: &mut Dice) -> Option<u16> {
        let fewer_than = |most: u8| -> Vec<u8> {
            known().iter().copied().filter(|&prop| self.0[usize::from(prop)] < most).collect()
        };
        let missing = fewer_than(1);
        let from = if missing.is_empty() { fewer_than(wardrobe::MOST_OWNED) } else { missing };
        if from.is_empty() {
            return None;
        }
        let item = item_of(from[dice.below(from.len() as u64) as usize]);
        self.expect(item);
        Some(item)
    }
}

/// The ids of src/dressup/props.json, read once. (A test reads the file, so it is never empty.)
fn known() -> &'static [u8] {
    static KNOWN: OnceLock<Vec<u8>> = OnceLock::new();
    KNOWN.get_or_init(|| ids(include_str!("../../../src/dressup/props.json")).unwrap_or_default())
}

fn ids(text: &str) -> Result<Vec<u8>> {
    let file: Value = serde_json::from_str(text)?;
    let props = file["props"].as_array().context("no props")?;
    let id = |prop: &Value| {
        let id = prop["id"].as_u64().and_then(|id| u8::try_from(id).ok()).context("a prop without an id")?;
        ensure!(usize::from(id) < PROPS, "prop {id}: the collection has {PROPS} counts");
        Ok(id)
    };
    props.iter().map(id).collect()
}

/// What a run has in props besides the follower's finds, as finds' numbers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunProps {
    pub boss: Option<u16>,
    pub loot: Option<u16>,
}

// Rust note: `include!` puts the generated file's text here; it lists every field, and we use some.
#[allow(dead_code)]
mod runs {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONRUNS.rs"));
}
use runs::{loot_line as line, run_record as record};

/// Record 4 of the save block, the run (src/code/dungeon/run.cpp), as the game's memory has it.
#[derive(Debug, Clone, Copy)]
pub struct RunRecord(pub [u8; record::SIZE]);

/// How many bytes it has.
pub const RUN_RECORD_SIZE: usize = record::SIZE;

impl RunRecord {
    fn number(&self, at: usize) -> u32 {
        u32::from_le_bytes([self.0[at], self.0[at + 1], self.0[at + 2], self.0[at + 3]])
    }

    /// The run on whose props aren't drawn yet: its owner and number. `None`: nothing to draw.
    pub fn props_wanted(&self) -> Option<(u32, u32)> {
        let wanted = self.0[record::OFF_STATE] == runs::STATE_RUNNING
            && self.0[record::OFF_BOSS_PROP] == runs::RUN_PROP_UNDRAWN;
        wanted.then(|| (self.number(record::OFF_OWNER), self.number(record::OFF_RUN_NUMBER)))
    }

    /// The props on their way to the player, as finds' numbers: the boss's, the loot's, those held.
    fn props(&self) -> impl Iterator<Item = u16> + '_ {
        let drawn = [record::OFF_BOSS_PROP, record::OFF_LOOT_PROP].map(|at| self.0[at]);
        let drawn = drawn.into_iter().filter_map(from_byte);
        // Rust note: `as_chunks` gives whole lines of that many bytes, and what is left over apart.
        let (lines, _) = self.0[record::OFF_LOOT..].as_chunks::<{ line::SIZE }>();
        let held = lines
            .iter()
            .take(usize::from(self.0[record::OFF_LOOT_COUNT]).min(record::LOOT_COUNT))
            .filter(|line| line[line::OFF_KIND] & runs::LOOT_WHAT == runs::LOOT_PROP)
            .map(|line| u16::from_le_bytes([line[line::OFF_ID], line[line::OFF_ID + 1]]));
        drawn.chain(held)
    }
}

/// The record's byte for a prop of the run's (`RunProp`), and back.
fn to_byte(item: Option<u16>) -> u8 {
    item.and_then(prop_of).map_or(runs::RUN_PROP_NONE, |prop| prop + 1)
}

fn from_byte(byte: u8) -> Option<u16> {
    let is_prop = byte != runs::RUN_PROP_UNDRAWN && byte != runs::RUN_PROP_NONE;
    is_prop.then(|| item_of(byte - 1))
}

/// The answer to a run whose props aren't drawn: the boss's byte, the loot's. `None`: nothing is asked.
/// `day_find`: the follower's find of the day if it waits (0: none).
pub fn answer(wardrobe: &Wardrobe, run: &RunRecord, day_find: u16) -> Option<[u8; 2]> {
    let (owner, number) = run.props_wanted()?;
    let mut collection = Collection::of(wardrobe, Some(run));
    collection.expect(day_find);
    let props = Rules::built_in().map_or_default(|rules| rules.draw_run(owner, number, collection));
    Some([to_byte(props.boss), to_byte(props.loot)])
}

/// The numbers of src/prop_finds.json.
#[derive(Debug, Clone, Deserialize)]
pub struct Rules {
    run_percent: u8,
    /// The chance that the run's own prop turns up after a battle won, in percent.
    pub battle_percent: u8,
}

/// Mixed into the luck, so that a run's props don't go together with its other finds.
const LUCK: u64 = 0x91C7_3D5A_E20F_684B;

impl Rules {
    /// The file compiled into the app, read once. `None`: it doesn't read (a test here reads it); a
    /// run has no props then.
    pub fn built_in() -> Option<&'static Rules> {
        static RULES: OnceLock<Option<Rules>> = OnceLock::new();
        RULES.get_or_init(|| Rules::from_json(include_str!("../../../src/prop_finds.json")).ok()).as_ref()
    }

    fn from_json(text: &str) -> Result<Rules> {
        let rules: Rules = serde_json::from_str(text)?;
        ensure!(rules.run_percent <= 100, "run_percent is at most 100");
        ensure!((1..=100).contains(&rules.battle_percent), "battle_percent is 1 to 100");
        Ok(rules)
    }

    /// The props of run `number` in the save of `owner`.
    pub fn draw_run(&self, owner: u32, number: u32, mut collection: Collection) -> RunProps {
        let mut dice = Dice::new((u64::from(owner) << 32 | u64::from(number)) ^ LUCK);
        let boss = collection.draw(&mut dice);
        let has_one = dice.percent() < f64::from(self.run_percent);
        RunProps { boss, loot: if has_one { collection.draw(&mut dice) } else { None } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owning(count: u8) -> Collection {
        Collection([count; PROPS])
    }

    fn rules() -> &'static Rules {
        Rules::built_in().expect("src/prop_finds.json reads")
    }

    #[test]
    fn a_find_is_a_prop_or_an_item() {
        assert_eq!(prop_of(item_of(59)), Some(59));
        assert_eq!([prop_of(0), prop_of(0xFFF), prop_of(item_of(127) + 1), prop_of(u16::MAX)], [None; 4]);
        assert_eq!(known().len(), 100);
    }

    #[test]
    fn a_hundred_finds_are_a_hundred_props() {
        let (mut collection, mut dice) = (owning(0), Dice::new(5));
        let mut found: Vec<u16> = (0..100).map(|_| collection.draw(&mut dice).unwrap()).collect();
        found.sort_unstable();
        found.dedup();
        assert_eq!(found.len(), 100, "none twice while one is missing");
        assert!(collection.draw(&mut dice).is_some(), "then a second one of some");
    }

    #[test]
    fn at_the_limit_there_is_none() {
        let mut dice = Dice::new(5);
        assert_eq!(owning(wardrobe::MOST_OWNED).draw(&mut dice), None);
        let mut one_left = owning(wardrobe::MOST_OWNED);
        one_left.0[7] -= 1;
        assert_eq!(one_left.draw(&mut dice), Some(item_of(7)));
        assert_eq!(one_left.draw(&mut dice), None);
        assert_eq!(rules().draw_run(1, 1, owning(wardrobe::MOST_OWNED)), RunProps::default());
    }

    #[test]
    fn a_run_has_the_same_props_after_loading() {
        for number in 1..200 {
            let props = rules().draw_run(77, number, owning(0));
            assert_eq!(props, rules().draw_run(77, number, owning(0)));
            assert!(props.boss.is_some() && props.boss != props.loot);
        }
        assert_ne!(rules().draw_run(77, 1, owning(0)), rules().draw_run(78, 1, owning(0)), "a partner's own");
    }

    #[test]
    fn a_run_asks_once_and_what_it_holds_counts() {
        let mut run = RunRecord([0; RUN_RECORD_SIZE]);
        // Everything owned but props 3, 4 and 5.
        let mut wardrobe: Wardrobe = [0; wardrobe::BYTES];
        (0..100).filter(|prop| !(3..=5).contains(prop)).for_each(|prop| {
            wardrobe::give(&mut wardrobe, prop, 1);
        });
        assert_eq!(answer(&wardrobe, &run, 0), None, "no run");
        run.0[record::OFF_STATE] = runs::STATE_RUNNING;
        run.0[record::OFF_OWNER] = 9;
        // The day's find is prop 3, and prop 4 is held already.
        run.0[record::OFF_LOOT_COUNT] = 1;
        run.0[record::OFF_LOOT..][..2].copy_from_slice(&item_of(4).to_le_bytes());
        run.0[record::OFF_LOOT + line::OFF_KIND] = runs::LOOT_PROP;
        for number in 1..100 {
            run.0[record::OFF_RUN_NUMBER] = number;
            let [boss, _] = answer(&wardrobe, &run, item_of(3)).unwrap();
            assert_eq!(from_byte(boss), Some(item_of(5)));
        }
        run.0[record::OFF_BOSS_PROP] = 6;
        assert_eq!(answer(&wardrobe, &run, 0), None, "drawn once");
        assert_eq!(Collection::of(&wardrobe, Some(&run)).0[..6], [1, 1, 1, 0, 1, 1]);
        assert_eq!([to_byte(Some(item_of(5))), to_byte(None)], [6, runs::RUN_PROP_NONE]);
    }

    #[test]
    fn some_runs_have_one_in_their_loot() {
        let with = (0..4000).filter(|&n| rules().draw_run(9, n, owning(0)).loot.is_some()).count();
        let expected = 4000 * usize::from(rules().run_percent) / 100;
        assert!(with.abs_diff(expected) < 150, "{with} of 4000, about {expected}");
    }

    #[test]
    fn what_waits_already_isnt_drawn_again() {
        let mut dice = Dice::new(3);
        let mut collection = owning(1);
        (collection.0[4], collection.0[5]) = (0, 0);
        collection.expect(item_of(4));
        collection.expect(300); // (a Bag item is nothing to it)
        assert_eq!(collection.draw(&mut dice), Some(item_of(5)));
    }
}
