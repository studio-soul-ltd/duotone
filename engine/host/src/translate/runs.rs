//! A dungeon run's effects in the game's words (docs/DUNGEON_REVAMP.md "Built: run-effects").
//!
//! A run effect (engine/core/src/run_effects.rs) is a battler condition named `Run <key>`. Its
//! rule (engine/core/data/run_effects.json) logs `activate|mon:<who>|condition:Run <key>` when it
//! acts on one Pokémon, and the HP it takes names it (`damage|…|from:condition:Run worn_out`). The
//! translator says the ones the player should be told about with our set message `run_<key>`
//! (src/text/battle.json) and lets the other `activate` lines pass silently: the dungeon card
//! (branch 4) already showed every effect before the battle.
//!
//! Rust note: like engine9.rs, a child module of `translate`: `use super::*` sees its private
//! items.

use duo_engine::run_effects;

use super::*;

/// The effects with a set message of their own (`run_<key>` in src/text/battle.json).
const SAID: &[&str] = &["worn_out", "cursed_ground", "head_start", "rally"];

impl Translator {
    /// A run effect's lines; `Ok(true)` = the line is done, `Ok(false)` = not one of them (a
    /// Rally's boosts, Still Air's `clearallboosts` and the weathers are ordinary lines).
    pub(super) fn runs(&mut self, line: &Line) -> Result<bool> {
        if line.title == "activate"
            && let Some(key) = run_effects::key_in_log(line.get("condition"))
        {
            if SAID.contains(&key) {
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                self.put(SET_MESSAGE, &[engine8::our_set(&format!("run_{key}")), id]);
            }
            return Ok(true);
        }
        if line.title != "damage" {
            return Ok(false);
        }
        let Some(key) = run_effects::key_in_log(line.get("from")) else {
            return Ok(false);
        };
        let f = self.find(line.get("mon"))?;
        let delta = -self.set_hp(f, line.get("health"));
        if delta <= 0 {
            return Ok(true);
        }
        let id = self.ident(f);
        self.put(SUBTRACT_HP, &[id, delta as u32]);
        // a Pokémon in the party (Worn Out at the start: `mon:C,me`, no position) loses the HP
        // with no bar and no message, as the game's own Potion on one does (02 alone, no 41)
        if self.on_field_at(f) {
            self.put(SIMPLE_HP, &[id]);
            if SAID.contains(&key) {
                self.put(SET_MESSAGE, &[engine8::our_set(&format!("run_{key}")), id]);
            }
        }
        Ok(true)
    }
}
