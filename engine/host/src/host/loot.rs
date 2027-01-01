//! **A battle's drops** (crate::loot; docs/CURRENCY_ITEMS.md "Drops"): the tables this battle rolls,
//! and how what dropped reaches the player: held for the dungeon run, or put in the Bag through the
//! relay, which says when it has no room.
//!
//! Rust note: a child module of `host` (`mod loot;` in host.rs), as host/pick.rs: it may use the
//! host's private fields and functions.

use anyhow::Result;
use duo_engine::Battle;

use super::{ACMD_SERVER_COMMANDS, Host, Purpose, Request};
use crate::loot::{ExpCandies, LootRoller, MegaStones, RunFind, Table, Valuables, WildDrops};
use crate::translate::{self, Output};
use crate::{runs, scq};

// Rust note: a module of its own, so that only the number used here is named: `include!` pastes the
// whole reader of the runs' mailbox (made by codebuild from src/mailboxes/IRONRUNS.json).
#[allow(dead_code)]
mod runs_mailbox {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONRUNS.rs"));
}
use runs_mailbox::{FIND_LINES, KEEP_PERCENT};

impl Host<'_> {
    /// What this battle's wild Pokémon drop at the player's `level_cap`; `None` = nothing at all.
    /// The dice come from the battle's own recorded seed ([`Battle::seed`]), so a debug report's
    /// drops can be worked out again. (Reloading a save gives another battle, and so other drops:
    /// intended.)
    pub(super) fn loot_roller(&mut self, battle: &Battle<'_>, level_cap: u32) -> Option<LootRoller> {
        let tables = self.loot_tables();
        let seed = battle.seed().filter(|_| !tables.is_empty())?;
        Some(LootRoller::new(tables, level_cap, &self.data.names, seed))
    }

    /// The dungeon's own loot, its EXP candies, the affix items, the Mega Stones and, with two Pokémon a side, the
    /// valuables. Nothing in a battle with
    /// another player (Q2 of docs/handover/2026-12-19-affix-items-plan.md, provisional), in a save
    /// without affixes no affix items, and nothing when the relay can't add it to the Bag. The log
    /// says what multiplies the chances, and why.
    fn loot_tables(&mut self) -> Vec<Table> {
        let mut tables = Vec::new();
        if !self.wild() || self.remote.is_some() || !(self.give_items || self.run_holds) {
            return tables;
        }
        // (a run's Treasure Sense: more of everything drops)
        let sense = runs::loot_boost(&self.run_roll).map(|(n, d)| f64::from(n) / f64::from(d));
        let (times, sensed) = (sense.unwrap_or(1.0), if sense.is_some() { ", Treasure Sense" } else { "" });
        if let Some(place) = self.dungeon.and_then(|d| d.loot.as_ref()) {
            self.log.push(format!("the place's loot: chance x{times:.2}{sensed}"));
            tables.push(Table::of_the_place(place, times));
        }
        if self.dungeon.is_some()
            && let Some(candies) = ExpCandies::builtin()
        {
            self.log.push(format!("EXP candies: chance x{times:.2}{sensed}"));
            tables.push(candies.table(times, forced_chance("IRON_EXP_CANDY_TEST")));
        }
        if !self.affixes_off
            && let Some(drops) = WildDrops::builtin()
        {
            let boost = times * drops.boost(self.party_tier, self.strong_wild);
            let (tier, strong) = (self.party_tier.word(), if self.strong_wild { ", strong" } else { "" });
            self.log.push(format!("affix items: chance x{boost:.2} (party tier {tier}{strong}{sensed})"));
            tables.push(drops.table(boost, forced_chance("IRON_CURRENCY_TEST")));
        }
        if let Some(stones) = MegaStones::builtin() {
            tables.push(stones.table(forced_chance("IRON_MEGA_STONE_TEST")));
        }
        if self.doubles()
            && let Some(valuables) = Valuables::builtin()
        {
            self.log.push(format!("valuables: chance x{times:.2}{sensed}"));
            tables.push(valuables.table(times, forced_chance("IRON_VALUABLE_TEST")));
        }
        tables
    }

    /// The drops of the turn about to be shown. A run's battle hands them to the run
    /// ([`Host::take_run_finds`]), a line per item and turn, the player's at once or held
    /// ([`crate::loot::LootRoller::kept`]), at most the [`FIND_LINES`] of one batch of the runs'
    /// mailbox: a later batch may reach the game after the run has ended. A held item's drop message is followed by one that says it's held ([`translate::say_held`]: without it the
    /// player looks for it in the Bag). Everything else goes into the Bag, as a find does that the
    /// run's loot has no line for. A relay that can't add (no zone in its mailbox) never gets here
    /// ([`Host::loot_tables`]).
    pub(super) fn give_items(&mut self, turn: &mut Output) {
        let mut sorted = std::mem::take(&mut turn.drops);
        sorted.sort_unstable();
        for same in sorted.chunk_by(|a, b| a == b) {
            let (item, count) = (same[0], same.len());
            if self.run_holds && self.run_lines < FIND_LINES as usize {
                let loot = self.tr.as_ref().and_then(|tr| tr.loot.as_ref());
                let kept = loot.is_some_and(|l| l.kept(item, self.run_lines, KEEP_PERCENT));
                let whose = if kept { "the player's at once" } else { "held for the run" };
                self.log.push(format!("loot: item {item} x{count} {whose}"));
                self.run_finds.push(RunFind { item, count: count as u32, kept });
                self.run_lines += 1;
                if !kept {
                    translate::say_held(&mut turn.commands, item);
                }
                continue;
            }
            self.log.push(format!("loot: item {item} x{count} into the bag"));
            // one by one, so that the Bag takes as many as it has room for (relay request 3 with
            // `size` bit 31, before the turn is shown, as `take_items`)
            for _ in same {
                self.outbox.push_back((Request::GiveItem { item, count: 1 }, Purpose::Take));
            }
        }
    }

    /// The Bag had no room for the drop just handed over (relay error
    /// [`crate::mailbox::ERR_NO_ROOM`]): the turn that shows it is still in the outbox, after that
    /// turn's other items, so one message there says that ([`translate::say_no_room`]). The last one:
    /// of two of an item the Bag took the first. A drop of several gets a message more; where that is
    /// too long for the relay's buffer, the turn stays as it was (only the words are wrong then).
    pub(super) fn drop_had_no_room(&mut self) -> Result<()> {
        let Some(&Request::GiveItem { item, .. }) = self.sent.last() else { return Ok(()) };
        self.log.push(format!("loot: no room in the bag for item {item}"));
        // Rust note: a closure (a function with no name), used for both counts below.
        let hands_over = |r: &Request| matches!(r, Request::GiveItem { .. } | Request::TakeItem { .. });
        let start = self.outbox.iter().take_while(|(r, _)| hands_over(r)).count();
        let turn = self.outbox.iter().skip(start).take_while(|(r, _)| !hands_over(r)).count();
        let loot = self.tr.as_ref().and_then(|tr| tr.loot.as_ref());
        let may_be_several = loot.is_some_and(|l| l.may_be_several(item));
        for (request, _) in self.outbox.range_mut(start..start + turn).rev() {
            if let Request::Send { cmd: ACMD_SERVER_COMMANDS, data, .. } = request {
                let mut commands = scq::decode(data)?;
                if translate::say_no_room(&mut commands, item, may_be_several) {
                    let said = scq::encode(&commands)?;
                    if said.len() <= self.data_max.max(data.len()) {
                        *data = said;
                    } else {
                        self.log.push("loot: no space in the turn to say so".to_owned());
                    }
                    break;
                }
            }
        }
        Ok(())
    }
}

/// Tests only: `IRON_CURRENCY_TEST=100` makes every wild Pokémon that may drop an affix item drop
/// one at this many percent (tools/debug/currency_drop.py), `IRON_MEGA_STONE_TEST` a Mega Stone,
/// `IRON_EXP_CANDY_TEST` (in a dungeon) EXP candies, `IRON_VALUABLE_TEST` (two a side) a valuable.
fn forced_chance(variable: &str) -> Option<f64> {
    if cfg!(feature = "release") {
        return None; // (a cheat in the player build, as `forced_test_set`)
    }
    std::env::var(variable).ok()?.trim().parse().ok()
}
