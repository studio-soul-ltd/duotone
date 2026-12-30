//! Engine 9: affixes shown in the game's words (docs/BATTLE_ENGINE.md "Engine 9: affixes").
//!
//! An affix's rule (engine/core/data/affix_effects.json) logs
//! `activate|mon:<holder>|condition:Affix <key>` when it acts in a way the player should be told
//! about, and the lines it causes name it too (`heal|…|from:condition:Affix cresselia`). The
//! first time a Pokémon's affix shows itself this way the translator says so with our set message
//! `affix_<key>` (src/text/battle.json: "The foe's Lillipup is / Touched by Dialga!"), and remembers
//! it as **revealed** (the battle panel and the Foe AI's fair copy may then count it). An affix
//! whose rule logs on every use (Touched by Dialga on each entry, the Avenger) is said each time:
//! `says_each_time` in src/affixes.json.
//!
//! **An affix acting** is told to the battle screen's effects apart from the words: a note in the
//! queue ([`AffixAct`]) before what it does, each time it does something: at the rule's own
//! `acts|mon:<holder>|condition:Affix <key>` ("%acts%": once a turn) and at each line `from:` it.
//! Only a legendary's (a prefix): the others have no effect of their own on the screen.
//!
//! **An affix that makes a move better** (`boosts_move` in src/affixes.json) is shown between "X used
//! Y!" and the move's animation, words and note together, though the engine logs it where it works out
//! the damage ([`Translator::boosts_of_the_move`]). A move without an animation (it missed, it was
//! blocked) keeps the log's order.
//!
//! Rust note: like engine8.rs, a child module of `translate`: `use super::*` sees its private
//! items.

use duo_engine::affixes::{self, BoostsMove};

use super::*;
use crate::scq::AffixAct;

impl Translator {
    /// The affix a line names (an `activate` of one, or `from:` one), with its holder.
    fn affix_in(&self, line: &Line) -> Option<(String, Found)> {
        if ["activate", "acts"].contains(&line.title.as_str())
            && let Some(key) = affixes::key_in_log(line.get("condition"))
        {
            return Some((key.to_owned(), self.find(line.get("mon")).ok()?));
        }
        let key = affixes::key_in_log(line.get("from"))?;
        // `from:` an affix: the holder is `of:` when the line has one, else the Pokémon it's about
        // when that one carries the affix, else the partner whose affix it is (Ho-Oh, the Medic)
        let holder = [line.get("of"), line.get("mon")]
            .into_iter()
            .filter(|r| !r.is_empty())
            .filter_map(|r| self.find(r).ok())
            .find(|&f| {
                self.mon(f)
                    .affixes
                    .ids
                    .iter()
                    .any(|&id| affixes::table().get(id).is_some_and(|d| d.key == key))
            })
            .or_else(|| self.holder_of(key))?;
        Some((key.to_owned(), holder))
    }

    /// The only Pokémon out with this affix, if there is exactly one.
    fn holder_of(&self, key: &str) -> Option<Found> {
        let id = affixes::table().by_key(key)?.id;
        let mut found = None;
        for (p, player) in self.players.iter().enumerate() {
            for (&epos, &index) in &player.active {
                if player.mons[index].affixes.ids.contains(&id) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some((p, index, epos));
                }
            }
        }
        found.map(|(p, index, epos)| (p, index, Some(epos)))
    }

    /// The battle screen's note that this affix acts now: once for all a move (or a turn's end)
    /// makes of it.
    fn note_act(&mut self, holder: Found, def: &affixes::Def) {
        let who = (self.ident(holder), def.id);
        if def.kind != affixes::Kind::Prefix || self.acted.contains(&who) {
            return;
        }
        self.acted.push(who);
        let changed = self.changed_by(holder, def);
        let spent =
            self.mon(holder).affixes.grade(def.id).and_then(|g| def.times_at(g)).is_some_and(|times| {
                let so_far = self.act_counts.entry(who).or_default();
                *so_far = so_far.saturating_add(1);
                *so_far >= times
            });
        let (skip, bytes) = AffixAct { pokemon: who.0 as u8, affix: def.id, changed, spent }.command();
        self.put(skip, &bytes);
    }

    /// The Pokémon this affix changes from the current line on, a bit for each ID: those its `from:`
    /// lines are about, until something else happens.
    fn changed_by(&self, holder: Found, def: &affixes::Def) -> u32 {
        let mut changed = 0;
        for line in self.out.lines.iter().skip(self.current).map(|raw| Line::parse(raw)) {
            if BLOCK_END.contains(&line.title.as_str()) {
                break;
            }
            let its = affixes::key_in_log(line.get("from")) == Some(def.key.as_str())
                && line.get("by") != "0" // (a stat that can't go any lower)
                && self.affix_in(&line).is_some_and(|(_, by)| by == holder);
            if its && let Ok(it) = self.find(line.get("mon")) {
                changed |= 1u32.checked_shl(self.ident(it)).unwrap_or(0);
            }
        }
        changed
    }

    /// The lines of a move's block that belong **before its animation**: an affix that makes the move
    /// better (`boosts_move` in src/affixes.json), said while its damage is worked out. Only what
    /// comes before the first hit: an affix that starts to help at a later one (the Finisher, once the
    /// target is below half) stays there.
    pub(super) fn boosts_of_the_move(&self, user: Found, block: &[Line]) -> Vec<usize> {
        let first_hit = block.iter().position(|b| b.title == "damage").unwrap_or(block.len());
        (0..first_hit)
            .filter(|&n| {
                ["activate", "acts"].contains(&block[n].title.as_str())
                    && self.affix_in(&block[n]).is_some_and(|(key, holder)| {
                        match affixes::table().by_key(&key).and_then(|def| def.boosts_move) {
                            Some(BoostsMove::Own) => holder == user,
                            Some(BoostsMove::Partner) => holder != user,
                            None => false,
                        }
                    })
            })
            .collect()
    }

    /// Engine 9's lines: says a reveal when the line shows an affix; `Ok(true)` = the line is
    /// done (an `activate` or `acts` of an affix says nothing else).
    pub(super) fn engine9(&mut self, line: &Line) -> Result<bool> {
        let Some((key, holder)) = self.affix_in(line) else {
            return Ok(false);
        };
        let done = ["activate", "acts"].contains(&line.title.as_str());
        let Some(def) = affixes::table().by_key(&key) else {
            return Ok(done);
        };
        if line.title != "activate" {
            self.note_act(holder, def);
        }
        if line.title == "acts" {
            return Ok(true);
        }
        let ident = self.ident(holder);
        let first = !self.revealed.get(&ident).is_some_and(|v| v.contains(&def.id));
        let again = line.title == "activate" && def.says_each_time;
        if first {
            self.revealed.entry(ident).or_default().push(def.id);
        }
        if first || again {
            let text = engine8::our_set(&format!("affix_{key}"));
            match self.mon(holder).affixes.veteran_type.filter(|_| def.wants_own_type()) {
                Some(typ) => self.put(SET_MESSAGE, &[text, ident, u32::from(typ)]),
                None => self.put(SET_MESSAGE, &[text, ident]),
            }
        }
        Ok(done)
    }
}
