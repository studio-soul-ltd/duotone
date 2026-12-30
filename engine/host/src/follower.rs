//! The follower Pokémon's finds: when it runs off, and what it leads to (docs/FOLLOWERS_PLAN.md
//! decisions 5 to 9; every number: `src/follower_finds.json`).
//!
//! One question, asked every frame: [`Rules::next`]. It gets where the player is ([`Now`]) and what
//! the save keeps ([`Kept`]), and says what to do ([`Next`]): finds to put in the save, and whether
//! it runs off now. It changes nothing itself and remembers nothing, so the same save and the
//! same day always give the same answer: loading a save again changes nothing.
//!
//! - **In a run** (a dungeon whose boss stands) there are three finds, drawn at its start from
//!   that dungeon's own loot, the affix items and the EXP candies. Most outings lead to one that is
//!   still waiting. The save's owner and the run's number are the luck, so a run started again
//!   from the same save has the same finds.
//! - **In a cleared dungeon** it runs off only for fun.
//! - **Outside** there is one find a day. As with the Rifts (src/code/rift/day.cpp rule 3), only
//!   the day it was drawn for is over: any other day, a date set back too, has a new one.
//! - **When:** the time walked since it last ran off, in dungeons and outside, counts together, each
//!   against its own length. The small gestures have a time of their own.
//!
//! The game keeps the save and carries the finds to the player (src/code/follower/finds.cpp); a find
//! collected is marked there. The bytes between the two: [`kept`].

use std::sync::OnceLock;

use anyhow::{Context, Result, ensure};
use duo_engine::affixes::Dice;
use serde::Deserialize;
use serde_json::Value;

use crate::loot::{ExpCandies, Loot, Table, WildDrops, rarity_of};
use crate::prop_finds::Collection;
use crate::{dungeons, tier_lists};

pub mod kept;
use kept::RUN_FINDS;

/// One thing it has found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Find {
    pub item: u16,
    pub count: u8,
    pub state: State,
}

/// Where a find stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum State {
    /// There is none.
    #[default]
    Nothing,
    /// Not collected: the follower leads there again.
    Waiting,
    Collected,
}

/// Which find an outing leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The run's, by its place (0 to 2).
    Run(usize),
    Day,
}

/// One running off: to a find, or (`None`) only for fun.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outing {
    pub find: Option<Slot>,
}

/// Where the player is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Outside,
    /// In a dungeon (its id in src/dungeons.json), run `number` on.
    Run {
        dungeon: u16,
        number: u32,
    },
    /// In a cleared dungeon.
    Cleared,
}

/// The game as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Now {
    pub place: Place,
    /// The player's level cap (100 = none).
    pub cap: u8,
    /// The game has affixes, and so affix items.
    pub affixes: bool,
    /// Days since 1970-01-01 on the device's own calendar; `None`: not known, so no new daily find.
    pub today: Option<u32>,
    /// What it has run off to and isn't back from.
    pub out: Option<Outing>,
}

/// What the save keeps (`FollowerRecord`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Kept {
    /// The trainer + secret ID: whose luck it is.
    pub owner: u32,
    /// Seconds walked freely since it last ran off, outside and in dungeons.
    pub walked_outside: u32,
    pub walked_dungeon: u32,
    /// How often it has run off.
    pub outings: u32,
    /// Seconds walked freely, anywhere, since its last small gesture.
    pub since_gesture: u32,
    /// The day `day_find` is of (0: none yet).
    pub day: u32,
    pub day_find: Find,
    /// The run `run_finds` are of (0: none yet).
    pub finds_run: u32,
    pub run_finds: [Find; RUN_FINDS],
}

/// What to do now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Next {
    /// The run's finds, to be kept for this run's number.
    pub run_finds: Option<(u32, [Find; RUN_FINDS])>,
    /// The day's, to be kept for this day.
    pub day_find: Option<(u32, Find)>,
    /// It runs off now.
    pub outing: Option<Outing>,
    /// A small gesture is due.
    pub gesture: bool,
    /// Minutes the next wait for one may be shorter than the longest.
    pub gesture_varies: u8,
}

/// The numbers of src/follower_finds.json.
// Rust note: `Deserialize` lets serde fill the struct from JSON by the fields' names.
#[derive(Debug, Clone, Deserialize)]
pub struct Rules {
    minutes: Minutes,
    leads_percent: LeadsPercent,
    run_finds: usize,
    day_from_dungeons_percent: u8,
    day_props_percent: u8,
    dungeon_kinds: DungeonKinds,
    #[serde(deserialize_with = "simple_finds")]
    simple: Loot,
}

#[derive(Debug, Clone, Deserialize)]
struct Minutes {
    outside: u32,
    dungeon: u32,
    gesture: u32,
    vary_percent: u8,
}

#[derive(Debug, Clone, Deserialize)]
struct LeadsPercent {
    run: u8,
    day: u8,
}

/// Where a dungeon find comes from, by weight.
#[derive(Debug, Clone, Deserialize)]
struct DungeonKinds {
    place: u32,
    affix_items: u32,
    exp_candies: u32,
    props: u32,
    rarity: String,
    /// Affix items it never finds.
    never: Vec<String>,
}

fn simple_finds<'de, D: serde::Deserializer<'de>>(from: D) -> std::result::Result<Loot, D::Error> {
    let list = Value::deserialize(from)?;
    Loot::from_json(&list).map_err(serde::de::Error::custom)
}

/// What each draw is for: mixed into its luck, so that no two go together.
// Rust note: `repr(u64)` keeps the numbers as wide as they are written on a 32-bit phone too.
#[derive(Debug, Clone, Copy)]
#[repr(u64)]
enum Luck {
    RunFinds = 0x5D1E_7F2A_0B63_94C1,
    DayFind = 0x2A94_C3E7_61F8_0D3B,
    When = 0x7713_58BD_9CE4_A26F,
    Leads = 0x4E6B_01D9_F732_8A55,
}

/// The dice for one draw: the save's owner, and which run, day or outing it is.
fn dice(luck: Luck, owner: u32, which: u32) -> Dice {
    Dice::new((u64::from(owner) << 32 | u64::from(which)) ^ luck as u64)
}

impl Rules {
    /// The file compiled into the app, read once. `None`: it doesn't read (a test here reads it, so
    /// a player never meets this); the follower never runs off then.
    pub fn built_in() -> Option<&'static Rules> {
        static RULES: OnceLock<Option<Rules>> = OnceLock::new();
        let text = include_str!("../../../src/follower_finds.json");
        RULES.get_or_init(|| Rules::from_json(text).ok()).as_ref()
    }

    pub fn from_json(text: &str) -> Result<Rules> {
        let rules: Rules = serde_json::from_str(text)?;
        let Minutes { outside, dungeon, gesture, .. } = rules.minutes;
        ensure!(outside > 0 && dungeon > 0 && gesture > 0, "the minutes are 1 or more");
        ensure!(rules.minutes.vary_percent < 100, "vary_percent is under 100");
        ensure!(
            u8::try_from(rules.gesture_varies()).is_ok(),
            "the gestures' time varies by 255 minutes at most"
        );
        ensure!(rules.run_finds <= RUN_FINDS, "the save keeps {RUN_FINDS} finds a run");
        rarity_of(&rules.dungeon_kinds.rarity).context("dungeon_kinds")?;
        Ok(rules)
    }

    /// What the follower does now. `at_once` (a developer's tool): it runs off now, to a find if there
    /// is one to collect. `props`: what the player has of each outfit prop, this follower's own finds not
    /// among them; `None`: a game without outfits, where it finds none.
    pub fn next(&self, now: &Now, kept: &Kept, props: Option<&Collection>, at_once: bool) -> Next {
        let mut next = Next {
            gesture: self.is_gesture_time(kept),
            gesture_varies: self.gesture_varies() as u8,
            ..Next::default()
        };
        if let Place::Run { dungeon, number } = now.place
            && kept.finds_run != number
        {
            let props = props.map(|props| with_waiting(props, &[kept.day_find]));
            next.run_finds = Some((number, self.draw_run(now, kept.owner, dungeon, number, props)));
        }
        // (who is on the way to the day's find gets the one they were promised, midnight or not)
        let promised = now.out == Some(Outing { find: Some(Slot::Day) });
        if let Some(today) = now.today.filter(|&today| kept.day != today && !promised) {
            // (a run that is over took its finds with it)
            let of_the_run = match (next.run_finds, now.place) {
                (Some((_, finds)), _) => finds,
                (None, Place::Run { .. }) => kept.run_finds,
                _ => Default::default(),
            };
            let props = props.map(|props| with_waiting(props, &of_the_run));
            next.day_find = Some((today, self.draw_day(now, kept.owner, today, props)));
        }
        // The finds go into the save first: an outing leads only to one that is there.
        let drawn = next.run_finds.is_some() || next.day_find.is_some();
        if !drawn && now.out.is_none() && (at_once || self.is_time(kept)) {
            next.outing = Some(self.outing(now.place, kept, at_once));
        }
        next
    }

    /// Has the player walked long enough since the last outing? An hour outside counts as much as a
    /// quarter of an hour in a dungeon.
    fn is_time(&self, kept: &Kept) -> bool {
        let (outside, dungeon) = (u64::from(self.minutes.outside), u64::from(self.minutes.dungeon));
        let walked = u64::from(kept.walked_outside) * dungeon + u64::from(kept.walked_dungeon) * outside;
        walked * 100 >= outside * dungeon * 60 * self.varied(Luck::When, kept)
    }

    /// The gestures' own time, wherever it was walked: always the longest wait. The game makes it vary:
    /// after a gesture the seconds begin somewhere in the first `gesture_varies` minutes.
    fn is_gesture_time(&self, kept: &Kept) -> bool {
        let longest = 100 + u64::from(self.minutes.vary_percent);
        u64::from(kept.since_gesture) * 100 >= u64::from(self.minutes.gesture) * 60 * longest
    }

    /// Minutes from the shortest wait for a gesture to the longest.
    fn gesture_varies(&self) -> u32 {
        2 * self.minutes.gesture * u32::from(self.minutes.vary_percent) / 100
    }

    /// How long this time is, in percent: a little more or less than 100.
    fn varied(&self, luck: Luck, kept: &Kept) -> u64 {
        let vary = u64::from(self.minutes.vary_percent);
        100 - vary + dice(luck, kept.owner, kept.outings).below(2 * vary + 1)
    }

    /// Where this outing leads: to the first find still waiting, or nowhere.
    fn outing(&self, place: Place, kept: &Kept, sure: bool) -> Outing {
        let waiting = |find: &Find| find.state == State::Waiting;
        let (find, percent) = match place {
            Place::Run { .. } => {
                (kept.run_finds.iter().position(waiting).map(Slot::Run), self.leads_percent.run)
            }
            Place::Outside => (waiting(&kept.day_find).then_some(Slot::Day), self.leads_percent.day),
            Place::Cleared => (None, 0),
        };
        let leads = sure || dice(Luck::Leads, kept.owner, kept.outings).percent() < f64::from(percent);
        Outing { find: find.filter(|_| leads) }
    }

    fn draw_run(
        &self,
        now: &Now,
        owner: u32,
        dungeon: u16,
        number: u32,
        mut props: Option<Collection>,
    ) -> [Find; RUN_FINDS] {
        let mut dice = dice(Luck::RunFinds, owner, number);
        let mut finds = [Find::default(); RUN_FINDS];
        for find in finds.iter_mut().take(self.run_finds) {
            let prop = props.as_mut().and_then(|props| self.prop_among_the_kinds(props, &mut dice));
            *find = prop.or_else(|| self.dungeon_thing(now, Some(dungeon), &mut dice)).unwrap_or_default();
        }
        finds
    }

    fn draw_day(&self, now: &Now, owner: u32, today: u32, props: Option<Collection>) -> Find {
        let mut dice = dice(Luck::DayFind, owner, today);
        if let Some(mut props) = props
            && dice.percent() < f64::from(self.day_props_percent)
            && let Some(prop) = new_prop(&mut props, &mut dice)
        {
            return prop;
        }
        let treasure = dice.percent() < f64::from(self.day_from_dungeons_percent);
        let found = if treasure { self.dungeon_thing(now, None, &mut dice) } else { None };
        found.or_else(|| self.simple_thing(now, &mut dice)).unwrap_or_default()
    }

    /// An outfit prop, as often as its weight says beside the other kinds'.
    fn prop_among_the_kinds(&self, props: &mut Collection, dice: &mut Dice) -> Option<Find> {
        let DungeonKinds { place, affix_items, exp_candies, props: weight, .. } = self.dungeon_kinds;
        let all = place + affix_items + exp_candies + weight;
        if dice.below(u64::from(all)) < u64::from(weight) { new_prop(props, dice) } else { None }
    }

    fn simple_thing(&self, now: &Now, dice: &mut Dice) -> Option<Find> {
        new_find(self.simple.at_cap(u32::from(now.cap)).pick(0, dice)?, 1)
    }

    /// One thing of the dungeons' loot: `dungeon`'s own list among it, if one is named.
    fn dungeon_thing(&self, now: &Now, dungeon: Option<u16>, dice: &mut Dice) -> Option<Find> {
        let kinds = &self.dungeon_kinds;
        let place = dungeon.and_then(loot_of).map(|loot| Table::of_the_place(loot, 1.0));
        let affix_items = WildDrops::builtin()
            .filter(|_| now.affixes)
            .map(|drops| drops.table(1.0, None).without(&kinds.never));
        let candies = ExpCandies::builtin().map(|candies| candies.table(1.0, None));
        let tables: Vec<(u32, Table)> =
            [(kinds.place, place), (kinds.affix_items, affix_items), (kinds.exp_candies, candies)]
                .into_iter()
                .filter_map(|(weight, table)| Some((weight, table?)))
                .collect();
        let rarity = rarity_of(&kinds.rarity).ok()?;
        let mut at = dice.below(tables.iter().map(|(weight, _)| u64::from(*weight)).sum());
        for (weight, table) in &tables {
            if at < u64::from(*weight) {
                let (item, count) = table.one(rarity, u32::from(now.cap), dice)?;
                return new_find(&item, count);
            }
            at -= u64::from(*weight);
        }
        None
    }
}

/// The loot list of a dungeon: of the first of its rooms that has one.
fn loot_of(dungeon: u16) -> Option<&'static Loot> {
    let rooms = &dungeons::by_id(dungeon)?.rooms;
    rooms.iter().find_map(|&zone| dungeons::for_zone(zone)?.loot.as_ref())
}

/// A find not collected yet, by the item's name in the game (`None`: no such item).
fn new_find(item: &str, count: u8) -> Option<Find> {
    let item = tier_lists::names()?.items.id(item)?;
    Some(Find { item, count, state: State::Waiting })
}

/// `props` with those among these finds that aren't collected yet.
fn with_waiting(props: &Collection, finds: &[Find]) -> Collection {
    let mut props = *props;
    finds.iter().filter(|find| find.state == State::Waiting).for_each(|find| props.expect(find.item));
    props
}

/// A prop the player lacks, not collected yet (`None`: they have all there can be).
fn new_prop(props: &mut Collection, dice: &mut Dice) -> Option<Find> {
    Some(Find { item: props.draw(dice)?, count: 1, state: State::Waiting })
}

#[cfg(test)]
mod tests;
