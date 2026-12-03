//! Engine 9: affixes shown in the game's words (docs/BATTLE_ENGINE.md "Engine 9: affixes").
//!
//! An affix's rule (engine/core/data/affix_effects.json) logs
//! `activate|mon:<holder>|condition:Affix <key>` when it acts in a way the player should be told
//! about, and the lines it causes name it too (`heal|…|from:condition:Affix cresselia`). The
//! first time a Pokémon's affix shows itself this way the translator says so with our set message
//! `affix_<key>` (src/text/battle.json: "The foe's Lillipup is / Touched by Dialga!"), and remembers
//! it as **revealed** (the battle panel and the Foe AI's fair copy may then count it). An affix
//! whose rule logs on every use (Touched by Dialga on each entry, the Avenger) is said each time.
//!
//! Rust note: like engine8.rs, a child module of `translate`: `use super::*` sees its private
//! items.

use duo_engine::affixes;

use super::*;

/// Affixes whose `activate` line is said every time (the others only the first time).
const SAID_EVERY_TIME: &[&str] = &["dialga", "terrakion", "avenger", "tornadus", "scrapper"];

impl Translator {
    /// The affix a line names (an `activate` of one, or `from:` one), with its holder.
    fn affix_in(&self, line: &Line) -> Option<(String, Found)> {
        if line.title == "activate"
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

    /// Engine 9's lines: says a reveal when the line shows an affix; `Ok(true)` = the line is
    /// done (an `activate` of an affix says nothing else).
    pub(super) fn engine9(&mut self, line: &Line) -> Result<bool> {
        let Some((key, holder)) = self.affix_in(line) else {
            return Ok(false);
        };
        let Some(def) = affixes::table().by_key(&key) else {
            return Ok(line.title == "activate");
        };
        let ident = self.ident(holder);
        let first = !self.revealed.get(&ident).is_some_and(|v| v.contains(&def.id));
        let again = line.title == "activate" && SAID_EVERY_TIME.contains(&key.as_str());
        if first {
            self.revealed.entry(ident).or_default().push(def.id);
        }
        if first || again {
            let text = engine8::our_set(&format!("affix_{key}"));
            match self.mon(holder).affixes.veteran_type.filter(|_| def.param.is_some()) {
                Some(typ) => self.put(SET_MESSAGE, &[text, ident, u32::from(typ)]),
                None => self.put(SET_MESSAGE, &[text, ident]),
            }
        }
        Ok(line.title == "activate")
    }
}
