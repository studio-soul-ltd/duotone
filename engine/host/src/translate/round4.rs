//! Round 4: the cases that still showed generically up to the first Gym (docs/BATTLE_ENGINE.md
//! "Round 4"). Each sequence was captured from the game's own server with
//! tools/engine/capture.py (a Snorlax Lv. 100 of the dev save with the ability / item / moves
//! written in, against a wild Audino Lv. 100, 2026-11-29) unless its note says "m" (made from
//! the command list and the texts, not seen). `engine/host/examples/sweep.rs` found which lines
//! come up in the battles before Cheren; `tests/translate_round4.rs` checks every case here.
//!
//! Kept in its own file so it can change apart from the older cases: `Translator::line` asks
//! [`Translator::round4`] first, and a `false` hands the line on to round 3 and the rest.
//!
//! Rust note: this is a *child module* of `translate` (the file `translate/round4.rs` next to
//! `translate.rs`). A child can see its parent's private items, so `use super::*` brings in the
//! translator's fields, helpers and message numbers without making them public.

use duo_engine::affixes;

use super::*;

// --- set messages (the Pokémon first; the client picks "the wild" / "the foe's" wording) ------
const SET_WAS_HURT: u32 = 430; // "X was hurt!" (an ability that hurts attackers: Iron Barbs, Rough Skin)
const SET_ABILITY_BECAME: u32 = 463; // "X's Ability became ABILITY!" (Mummy)
const SET_HURT_BY_ITEM: u32 = 1038; // "X is hurt by its ITEM!" (Black Sludge, Sticky Barb)
const SET_MOVED_FIRST: u32 = 1025; // "X's ITEM let it move first!" (Quick Claw)
const SET_MIST_PROTECTS: u32 = 842; // "X is protected by the mist!"
const SET_SEALED: u32 = 586; // "X sealed the opponent's move(s)!" (Imprison)
const SET_NO_MOVES_LEFT: u32 = 836; // "X has no moves left!" (before Struggle)
const SET_FIRE_POWER_ROSE: u32 = 427; // "The power of X's Fire-type moves rose!" (Flash Fire)
const SET_LEVITATED: u32 = 658; // "X levitated with electromagnetism!" (Magnet Rise)
const SET_LEVITATION_OVER: u32 = 661; // "X's electromagnetism wore off!"
const SET_FELL_FOR_FEINT: u32 = 526; // "X fell for the feint!"
const SET_PLANTED_ROOTS: u32 = 736; // "X planted its roots!" (Ingrain)
const SET_NUTRIENTS: u32 = 739; // "X absorbed nutrients with its roots!"
const SET_STATUS_BY_ITEM: u32 = 1010; // "X restored its status using its ITEM!" (White Herb)

/// The "move condition" numbers round 4 sets (`0F` ID, number, how it continues).
const COND_INGRAIN: u32 = 21; // captured: 0F (ID, 21, 1)
const COND_MAGNET_RISE: u32 = 30; // captured: 0F (ID, 30, 42 = 5 turns)

/// A binding move's "move condition" (captured: `0F` (target, 8, …)).
const COND_BOUND: u32 = 8;

/// A binding move's animation each turn (`4D` at the bound Pokémon). Captured: Bind 630, Wrap
/// 631, Fire Spin 632, Sand Tomb 636; Clamp 633, Whirlpool 634, Magma Storm 635 by the run's
/// order (m).
fn bind_anim(key: &str) -> Option<u32> {
    Some(match key {
        "bind" => 630,
        "wrap" => 631,
        "firespin" => 632,
        "clamp" => 633,
        "whirlpool" => 634,
        "magmastorm" => 635,
        "sandtomb" => 636,
        _ => return None,
    })
}

/// The field effects (`21 AddFieldEffect` (effect, how it continues)). Captured: Imprison
/// `21 (3, 3)`.
const FIELD_IMPRISON: u32 = 3;

/// A field effect's number (`21` / `24`), its start text (standard message; 0 = Trick Room's set
/// 857 with the user) and its end text. Captured: Trick Room 1 (116), Gravity 2 (117 / 118),
/// Imprison 3, Wonder Room 6 (178 / 179), Magic Room 7 (180 / 181).
fn field_effect(key: &str) -> Option<(u32, u32, u32)> {
    Some(match key {
        "trickroom" => (1, 0, STD_TRICK_ROOM_OVER),
        "gravity" => (2, 117, 118),
        "wonderroom" => (6, 178, 179),
        "magicroom" => (7, 180, 181),
        _ => return None,
    })
}
const REMOVE_FIELD_EFFECT: u16 = 0x24;
const STAT_STAGE_SET_ALL: u16 = 0x0B;
const SET_COPIED_STAGES: u32 = 1047; // "X copied Y's stat changes!" (Psych Up)
const SET_SWAPPED_STAGES: u32 = 673; // "X switched stat changes with the target!" (Heart Swap)
const SET_SWAPPED_POWER: u32 = 676; // … Attack and Sp. Atk … (Power Swap)
const SET_SWAPPED_GUARD: u32 = 679; // … Defense and Sp. Def … (Guard Swap)

/// Turn flags (`19 SetContinuationFlag` (ID, flag)) and `1B SetTurnFlag` (ID, flag) seen here.
const FLAG_FLASH_FIRE: u32 = 13; // captured: 19 (ID, 13) with "Fire-type moves rose"
const FLAG_ITEM_USED: u32 = 15; // captured: 19 (ID, 15) after a White Herb (as after Knock Off)
const TURN_FLAG_ITEM_USED: u16 = 0x1B; // 1B SetTurnFlag (ID, 8) after it
const TURN_ITEM_USED: u32 = 8;

const STAT_STAGE_RECOVER: u16 = 0x0C; // 0C (ID): the stages that fell back to 0
const ADD_FIELD_EFFECT: u16 = 0x21;
const ANIM_ITEM_HURT: u32 = 607; // 4D (position, 607) before "is hurt by its Black Sludge!"
const STRUGGLE: u16 = 165;
const SET_SAFEGUARD_PROTECTS: u32 = 839; // "X is protected by Safeguard!"
const SET_KIND_OFFER: u32 = 1134; // "X took the kind offer!" (After You)
const SET_RED_CARD: u32 = 417; // "X held up its Red Card against Y!"
const SET_POISONED_BY_ITEM: u32 = 240; // "X was badly poisoned by the ITEM!" (X, item)
const SET_BURNED_BY_ITEM: u32 = 258; // "X was burned by ITEM!" (X, item)
const SET_DESTINY_BOND: u32 = 626; // "X is trying to take its foe down with it!"
const SET_TOOK_DOWN: u32 = 629; // "X took its attacker down with it!"
const SET_ITEM_RAISED: u32 = 938; // "The ITEM raised X's STAT!" (X, item, stat, stages)
const SET_TRACED: u32 = 381; // "It traced Y's ABILITY!" (Y, ability)
const COND_TRAPPED: u32 = 22; // captured: 0F (target, 22, 3) after Mean Look
const SET_NO_ESCAPE: u32 = 872; // "X can no longer escape!"
const SET_TRANSFORMED_FORM: u32 = 222; // "X transformed!" (Forecast, Flower Gift)
const SET_BALLOON: u32 = 408; // "X floats in the air with its Air Balloon!"
const SET_BALLOON_POPPED: u32 = 411; // "X's Air Balloon popped!"
const SET_ATE_TARGETS: u32 = 776; // "X stole and ate its target's ITEM!" (X, item)
const SET_WISH_CAME_TRUE: u32 = 700; // "X's wish came true!"
const SET_FORESAW: u32 = 1074; // "X foresaw an attack!"
const SET_TOOK_ATTACK: u32 = 1080; // "X took the MOVE attack!" (X, move)

/// Future Sight's and Doom Desire's text when they are used.
fn future_text(key: &str) -> Option<u32> {
    match key {
        "futuresight" => Some(SET_FORESAW),
        "doomdesire" => Some(1077), // "X chose Doom Desire as its destiny!"
        _ => None,
    }
}
const BATON_PASS: u16 = 0x26; // 26 (the new ID, the old ID)
const FLAG_BATON_PASS: u32 = 14; // captured: 19 (ID, 14) as it leaves
const COND_YAWN: u32 = 14; // captured: 0F (ID, 14, 18)
const SUBSTITUTE_DAMAGE: u16 = 0x54; // 54 (ID, 3, move): the doll takes the hit
const SET_PP_REDUCED: u32 = 641; // "It reduced the PP of X's MOVE by N!" (X, move, n)
const BIDE: u16 = 117;
const COND_BIDE: u32 = 25; // captured: 0F (ID, 25, 1 | Bide << 9)
const SET_BIDE_STORING: u32 = 745; // "X is storing energy!"
const SET_BIDE_UNLEASHED: u32 = 748; // "X unleashed energy!"
const ANIM_MULTI_START: u32 = 638; // 4E (user, target, 638) before a multi-hit move's hits
const ANIM_MULTI_END: u32 = 657; // 4D (user, 657) after "Hit N times!"
const COND_ENCORE: u32 = 23; // captured: 0F (ID, 23, …)
const SET_ENCORE: u32 = 559; // "X received an encore!"

/// How a move's start is written (`round4_move_start`): the usual `04` `06` `59`, or less.
#[derive(Debug, Default, Clone, Copy)]
pub struct MoveStart {
    /// No `04 SubtractPP` / `06 MoveUsed`.
    pub no_pp: bool,
    /// No `59 MoveMessage` ("X used Y!").
    pub no_message: bool,
    /// The animation's variant 1 (`30`'s last argument), as a two-turn move's second half.
    pub variant: bool,
}

/// What round 4 follows between lines.
#[derive(Debug, Default)]
pub struct Round4 {
    /// Mummy: the ability the touched Pokémon lost (its `abilityend` comes first and says nothing).
    mummy_lost: Option<u32>,
    /// A White Herb that went: (ID, item), said with its `clearnegativeboosts`.
    herb: Option<(u32, u32)>,
    /// Pokémon ID → the move it used last (Encore keeps it to that move).
    last_move: HashMap<u32, u16>,
    /// Bide: who is storing energy; who said "is storing energy!" this turn (its move line
    /// follows); who unleashes it now.
    biding: HashSet<u32>,
    bide_turn: HashSet<u32>,
    unleashing: HashSet<u32>,
    /// Pokémon ID → its stat stages (Attack, Defense, Sp. Atk, Sp. Def, Speed, accuracy,
    /// evasion; 0 = unchanged), followed from the log for the moves that copy or swap them.
    stages: HashMap<u32, [i32; 7]>,
    /// Baton Pass: (player index, the ID that passed, its stages) until the next one comes in.
    passed: Option<(usize, u32, [i32; 7])>,
    /// Future Sight / Doom Desire hits now: the next `animatemove` is the animation's variant 1.
    future_hit: bool,
    /// A berry being eaten (`itemend|…|eat`): (ID, item). Its effect's line comes next; the item
    /// leaves the clients' copy after it (`eaten_tail`).
    eaten: Option<(u32, u32)>,
    /// A Focus Sash / Band that keeps its holder at 1 HP: (ID, item, used up), said after the
    /// hit's damage (battler writes the item's line first).
    hung_on: Option<(u32, u32, bool)>,
}

impl Translator {
    /// Follows the stat stages (every line goes through here first; nothing is written).
    fn follow_stages(&mut self, line: &Line) {
        if line.title == "clearallboosts" {
            self.r4.stages.clear(); // Haze
            return;
        }
        let Ok(f) = self.find(line.get("mon")) else { return };
        let id = self.ident(f);
        match line.title.as_str() {
            "boost" | "unboost" => {
                if let Some(stat) = stat_number(line.get("stat")) {
                    let by: i32 = line.get("by").parse().unwrap_or(0);
                    let st = self.r4.stages.entry(id).or_default();
                    let k = (stat - 1) as usize;
                    st[k] = (st[k] + if line.title == "boost" { by } else { -by }).clamp(-6, 6);
                }
            }
            "clearnegativeboosts" => {
                let st = self.r4.stages.entry(id).or_default();
                for v in st.iter_mut() {
                    *v = (*v).max(0);
                }
            }
            "clearpositiveboosts" => {
                let st = self.r4.stages.entry(id).or_default();
                for v in st.iter_mut() {
                    *v = (*v).min(0);
                }
            }
            "clearboosts" | "faint" | "switchout" => {
                self.r4.stages.remove(&id);
            }
            _ => {}
        }
    }

    /// Baton Pass, the one leaving (`switchout|…|copyvolatile`). Captured: after the move's `30`,
    /// 19 (ID, 14) · 3C SwitchOut (position, 620) · 2C (each Pokémon out, the leaving one) · 23 ·
    /// 20, no "come back" (`3B`); then the game asks for the replacement (adapter command 6).
    fn baton_pass_out(&mut self, line: &Line) -> Result<bool> {
        let f = self.find(line.get("mon"))?;
        let id = self.ident(f);
        let pos = self.pos_of(f);
        self.put(SET_CONTINUATION_FLAG, &[id, FLAG_BATON_PASS]);
        self.put(SWITCH_OUT, &[pos, SWITCH_OUT_EFFECT]);
        for (p, m) in self.on_field() {
            let other = self.players[p].mons[m].ident;
            self.put(CURE_MOVE_CONDITION_DEPEND_POKE, &[other, id]);
        }
        self.put(REMOVE_FIELD_EFFECT_DEPEND, &[id]);
        self.put(SWITCH_OUT_CLEAR, &[id]);
        if let Some(p) = f.2 {
            self.players[f.0].active.remove(&p);
        }
        let stages = self.r4.stages.remove(&id).unwrap_or_default();
        self.r4.passed = Some((f.0, id, stages));
        let pid = self.players[f.0].ident.clone();
        self.out.recalled.push((pid, f.2.unwrap_or(1)));
        Ok(true)
    }

    /// Baton Pass, the one coming in: the usual switch-in into an empty place (2A · 12 (…, 1) ·
    /// 3D), then 26 BatonPass (the new ID, the old ID) (captured): the client copies the stages
    /// and conditions over.
    fn baton_pass_in(&mut self, line: &Line, mv: Option<&MoveInfo>) -> Result<bool> {
        let Some((_, old, stages)) = self.r4.passed.take() else { return Ok(false) };
        self.round3(line, mv)?; // a transformed Pokémon's moves (round 3 follows switches too)
        self.on_switch(line)?;
        let pi = self.player_index(line.get("player"))?;
        let epos: u32 = line.get("position").parse().unwrap_or(1);
        if let Some(&k) = self.players[pi].active.get(&epos) {
            let new = self.players[pi].mons[k].ident;
            self.put(BATON_PASS, &[new, old]);
            self.r4.stages.insert(new, stages);
        }
        Ok(true)
    }

    /// `0B StatStageSetAll` (ID, the seven stages as 0–12, 6 = unchanged), from what we followed.
    fn set_all_stages(&mut self, id: u32) {
        let st = self.r4.stages.get(&id).copied().unwrap_or_default();
        let mut args = vec![id];
        args.extend(st.iter().map(|&v| (v + 6) as u32));
        self.put(STAT_STAGE_SET_ALL, &args);
    }

    /// Round 4's lines: `Ok(true)` = handled here.
    pub(super) fn round4(&mut self, line: &Line, mv: Option<&MoveInfo>) -> Result<bool> {
        let what = key(if line.get("move").is_empty() { line.get("condition") } else { line.get("move") });
        let from = line.get("from");
        // a berry's effect, after it was eaten (captured: Lum Berry curing paralysis, an Oran
        // Berry restoring HP): 42 · the effect · its text · 19 (ID, 15) · 1E (ID, 0) · 17 (ID,
        // item) · 1B SetTurnFlag (ID, 8)
        if let Some((id, item)) = self.r4.eaten {
            let same = from.starts_with("item:")
                && self.find(line.get("mon")).is_ok_and(|f| self.ident(f) == id)
                && ["heal", "curestatus", "boost", "end", "restorepp", "sethp"]
                    .contains(&line.title.as_str());
            if same {
                match line.title.as_str() {
                    "heal" => self.on_heal(line, mv)?,
                    "curestatus" => self.on_curestatus(line)?,
                    "boost" => {
                        // captured (Absorb Bulb): 42 · set 938 "The ITEM raised X's STAT!" (ID,
                        // item, stat, stages), no 09 / 37: the message does it
                        self.follow_stages(line);
                        let stat = stat_number(line.get("stat")).unwrap_or(1);
                        let by: u32 = line.get("by").parse().unwrap_or(1);
                        self.put(USE_ITEM, &[id]);
                        self.put(SET_MESSAGE, &[SET_ITEM_RAISED, id, item, stat, by]);
                    }
                    _ => return Ok(false), // said by the older cases; the item stays (m)
                }
                self.eaten_tail(id, item);
                return Ok(true);
            }
            self.eaten_tail(id, item);
        }
        // an item used up by its own effect, said after it (captured: Absorb Bulb)
        let boosting = ["Absorb Bulb", "Cell Battery"].contains(&line.get("item"));
        if line.title == "itemend" && (line.has("eat") || boosting) {
            let id = self.ident(self.find(line.get("mon"))?);
            let item = u32::from(self.lookup.item(line.get("item")));
            self.r4.eaten = Some((id, item));
            if self.emit {
                self.out.items_used.push(id);
            }
            return Ok(true);
        }
        // Focus Sash / Band (captured: a Lv. 5 Snorlax's Focus Sash against a Lv. 100 Tackle):
        // the hit's 01 33 2D, then 42 · set 1007 (ID, item) and, a Sash being used up, 19 (ID,
        // 15) · 1E (ID, 0) · 17 · 1B (ID, 8)
        let sash = ["Focus Sash", "Focus Band"].contains(&line.get("item"));
        if sash && line.get("from").is_empty() && (line.title == "itemend" || line.title == "activate") {
            let id = self.ident(self.find(line.get("mon"))?);
            let item = u32::from(self.lookup.item(line.get("item")));
            let used_up = line.title == "itemend";
            if used_up && self.emit {
                self.out.items_used.push(id);
            }
            self.r4.hung_on = Some((id, item, used_up));
            return Ok(true);
        }
        if line.title == "damage"
            && from.is_empty()
            && let Some((id, item, used_up)) = self.r4.hung_on
            && self.find(line.get("mon")).is_ok_and(|f| self.ident(f) == id)
        {
            self.r4.hung_on = None;
            self.on_damage(line, mv)?;
            self.put(USE_ITEM, &[id]);
            self.put(SET_MESSAGE, &[SET_HUNG_ON, id, item]);
            if used_up {
                self.eaten_tail(id, item);
            }
            return Ok(true);
        }
        if line.title == "switchout" && line.has("copyvolatile") {
            return self.baton_pass_out(line);
        }
        if line.title == "switch"
            && let Some((pi, _, _)) = self.r4.passed
            && self.player_index(line.get("player")).ok() == Some(pi)
        {
            return self.baton_pass_in(line, mv);
        }
        self.follow_stages(line);
        if ["switch", "drag"].contains(&line.title.as_str())
            && let Ok(pi) = self.player_index(line.get("player"))
            && let Some(&k) =
                line.get("position").parse::<u32>().ok().and_then(|e| self.players[pi].active.get(&e))
        {
            // the one leaving the field loses its stages (Baton Pass's copy comes as its own line)
            let id = self.players[pi].mons[k].ident;
            self.r4.stages.remove(&id);
        }
        match line.title.as_str() {
            // an ability that hurts whoever touches its holder: the holder's banner, the HP, "X
            // was hurt!" (captured: Iron Barbs; Rough Skin works the same in the game)
            "damage" if from.starts_with("ability:") && !line.get("of").is_empty() => {
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                let holder = self.ident(self.find(line.get("of"))?);
                let lost = (-self.set_hp(f, line.get("health"))).max(0) as u32;
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[holder]);
                if lost > 0 {
                    self.put(SUBTRACT_HP, &[id, lost]);
                    self.put(SIMPLE_HP, &[id]);
                }
                self.put(SET_MESSAGE, &[SET_WAS_HURT, id]);
                self.put(ABILITY_POPUP_OUT, &[holder]);
                Ok(true)
            }
            // a held item that hurts its holder each turn (captured: Black Sludge on a Snorlax)
            "damage" if ["item:Black Sludge", "item:Sticky Barb"].contains(&from) => {
                let f = self.find(line.get("mon"))?;
                let (id, pos) = (self.ident(f), self.pos_of(f));
                let lost = (-self.set_hp(f, line.get("health"))).max(0) as u32;
                let item = u32::from(self.lookup.item(from.trim_start_matches("item:")));
                self.put(ANIM_BY_POS, &[pos, ANIM_ITEM_HURT]);
                if lost > 0 {
                    self.put(SUBTRACT_HP, &[id, lost]);
                    self.put(SIMPLE_HP, &[id]);
                }
                self.put(SET_MESSAGE, &[SET_HURT_BY_ITEM, id, item]);
                Ok(true)
            }
            // Mummy: battler writes the touched one's old ability going, then Mummy coming.
            // Captured: 57 (holder) · 49 ChangeAbilityAct (ID, Mummy) · set 463 (ID, Mummy) ·
            // 1D (ID, Mummy) · 58 (ID) · 58 (holder)
            "abilityend" if from == "ability:Mummy" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.r4.mummy_lost = Some(id);
                Ok(true)
            }
            "abilitystart" if from == "ability:Mummy" => {
                let id = self.ident(self.find(line.get("mon"))?);
                let holder =
                    if line.get("of").is_empty() { id } else { self.ident(self.find(line.get("of"))?) };
                let ability = u32::from(self.lookup.ability(line.get("ability")));
                self.r4.mummy_lost = None;
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[holder]);
                self.put(r3id::CHANGE_ABILITY_ACT, &[id, ability]);
                self.put(SET_MESSAGE, &[SET_ABILITY_BECAME, id, ability]);
                self.put(CHANGE_ABILITY, &[id, ability]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                self.put(ABILITY_POPUP_OUT, &[holder]);
                Ok(true)
            }
            // Mean Look / Block / Spider Web (captured: Mean Look): 0F (target, 22, 3 | the user's
            // ID << 3: "while the user is out", as Imprison's word) · set 872 "can no longer escape!"
            "activate" if what == "trapped" && !line.get("mon").is_empty() => {
                let id = self.ident(self.find(line.get("mon"))?);
                let user = if line.get("of").is_empty() { 0 } else { self.ident(self.find(line.get("of"))?) };
                self.put(SET_MOVE_CONDITION, &[id, COND_TRAPPED, 3 | user << 3]);
                self.put(SET_MESSAGE, &[SET_NO_ESCAPE, id]);
                Ok(true)
            }
            // Trace (captured, on switching in): 57 (ID) · 49 (ID, ability) · set 381 "It traced
            // Y's ABILITY!" (the one traced, ability) · 1D (ID, ability) · 58 (ID) · 58 (ID); its
            // `abilityend` (Trace going) comes first and says nothing
            "abilityend" if from == "ability:Trace" => Ok(true),
            "abilitystart" if from == "ability:Trace" => {
                let id = self.ident(self.find(line.get("mon"))?);
                let source = if line.get("source").is_empty() {
                    id
                } else {
                    self.ident(self.find(line.get("source"))?)
                };
                let ability = u32::from(self.lookup.ability(line.get("ability")));
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[id]);
                self.put(r3id::CHANGE_ABILITY_ACT, &[id, ability]);
                self.put(SET_MESSAGE, &[SET_TRACED, source, ability]);
                self.put(CHANGE_ABILITY, &[id, ability]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                Ok(true)
            }
            // a status from the holder's own item (captured: Toxic Orb at the turn's end): 0F · 35
            // · 4D · set 240 "was badly poisoned by the ITEM!" (ID, item); Flame Orb set 258 (m)
            "status" if ["item:Toxic Orb", "item:Flame Orb"].contains(&from) => {
                let f = self.find(line.get("mon"))?;
                let item = u32::from(self.lookup.item(from.trim_start_matches("item:")));
                // the older case writes the state (0F 35 4D) and its own text; the item's text
                // replaces that last command
                self.on_status(line)?;
                let id = self.ident(f);
                if self.emit && self.out.commands.last().is_some_and(|c| c.0 == SET_MESSAGE) {
                    self.out.commands.pop();
                    self.out.origin.pop();
                }
                let text = if from == "item:Toxic Orb" { SET_POISONED_BY_ITEM } else { SET_BURNED_BY_ITEM };
                self.put(SET_MESSAGE, &[text, id, item]);
                Ok(true)
            }
            // --- the T rows: things Black 2 has no text or animation for (Engine 8 will add them).
            // The clients' state is kept right where a command can say it, the closest text the
            // game has is shown, and the line is still reported (`unmapped`) so the list stays
            // visible in test logs.
            "invertboosts" => {
                // Topsy-Turvy (Gen 6): the stages, inverted, in 0B; no text of its own
                let id = self.ident(self.find(line.get("mon"))?);
                let st = self.r4.stages.entry(id).or_default();
                for v in st.iter_mut() {
                    *v = -*v;
                }
                self.set_all_stages(id);
                // Engine 8: "All of X's stat changes were inverted!" (PW2Code's line, fixed in src/text/battle.json)
                self.put(SET_MESSAGE, &[engine8::our_set("inverted"), id]);
                Ok(true)
            }
            "addedtype" => {
                // Trick-or-Treat / Forest's Curse (Gen 6): the game's Pokémon has two types, so
                // only the text: "X transformed into the TYPE type!" (set 896) is the closest
                let id = self.ident(self.find(line.get("mon"))?);
                // Engine 8: "TYPE type was added to X!" (ours: src/text/battle.json); the third type
                // itself lives in the engine only (the panel reads it from there)
                if let Some(t) = type_number(line.get("type")) {
                    self.put(SET_MESSAGE, &[engine8::our_set("added_type"), id, t]);
                }
                Ok(true)
            }
            "tera" => {
                // Terastallization: the type in 16 and set 896 (the closest text)
                let id = self.ident(self.find(line.get("mon"))?);
                if let Some(t) = type_number(line.get("type")) {
                    self.put(CHANGE_TYPE, &[id, t | t << 8]);
                    // Engine 8: "X terastallized into the TYPE type!" (ours)
                    self.put(SET_MESSAGE, &[engine8::our_set("terastallized"), id, t]);
                }
                Ok(true)
            }
            "primal" => {
                // Engine 8: Primal Reversion = the form (4F …) and "X reverted to its primal form!"
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                let (species, form) = self.lookup.form(line.get("species"));
                if species != 0 {
                    self.change_form(f, species, form);
                }
                self.put(SET_MESSAGE, &[engine8::our_set("primal"), id]);
                Ok(true)
            }
            "ultra" | "dynamax" | "gigantamax" => {
                // a form change of a later generation: the form (4F) where the species has it and
                // "X transformed!" (set 222)
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                let (species, form) = self.lookup.form(line.get("species"));
                if species != 0 {
                    self.change_form(f, species, form);
                }
                self.put(SET_MESSAGE, &[SET_TRANSFORMED_FORM, id]);
                self.miss(line, "T: no animation or text of its own; shown as \"transformed!\"");
                Ok(true)
            }
            "revertprimal" | "revertultra" | "revertdynamax" | "revertgigantamax" | "reverttera" => {
                let f = self.find(line.get("mon"))?;
                let (species, form) = self.lookup.form(line.get("species"));
                if species != 0 {
                    self.change_form(f, species, form);
                }
                Ok(true)
            }
            "swapsideconditions" | "swapsidecondition" => {
                // Court Change (Gen 8): side conditions have no client state (only texts); Engine
                // 8: "X swapped the effects on each side!" (ours) when the line names its user
                let user = if line.get("of").is_empty() { line.get("mon") } else { line.get("of") };
                match self.find(user) {
                    Ok(f) => {
                        let id = self.ident(f);
                        self.put(SET_MESSAGE, &[engine8::our_set("court_change"), id]);
                    }
                    Err(_) => self.miss(line, "Court Change without its user: nothing shown"),
                }
                Ok(true)
            }
            "protectweaken" => Ok(true), // a Gen 8 detail: nothing to show
            // After You (m: set 1134 "X took the kind offer!", the one moved up) and Red Card (m:
            // 42 · set 417 "X held up its Red Card against Y!"; the drag follows as its own line)
            "activate" if what == "afteryou" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_KIND_OFFER, id]);
                Ok(true)
            }
            "activate" if line.get("item") == "Red Card" => {
                let id = self.ident(self.find(line.get("mon"))?);
                let against =
                    if line.get("of").is_empty() { id } else { self.ident(self.find(line.get("of"))?) };
                self.put(USE_ITEM, &[id]);
                self.put(SET_MESSAGE, &[SET_RED_CARD, id, against]);
                Ok(true)
            }
            // Destiny Bond (captured): the move's 30, then set 626 "is trying to take its foe down
            // with it!"; when it goes off set 629 (the one that fainted) between the two faints
            "singlemove" if what == "destinybond" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_DESTINY_BOND, id]);
                Ok(true)
            }
            "activate" if what == "destinybond" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_TOOK_DOWN, id]);
                Ok(true)
            }
            // an ability keeps a stat from falling (captured: Big Pecks against Leer): 57 · set 204
            // "X's Defense was not lowered!" (Attack 201, accuracy 207, any other 198) · 58, the
            // move failed (`18` with 0)
            "fail" if line.get("what") == "unboost" && from.starts_with("ability:") => {
                let id = self.ident(self.find(line.get("mon"))?);
                let text = match line.get("boosts").split(',').next().unwrap_or("") {
                    "atk" => 201,
                    "def" => 204,
                    "acc" | "accuracy" => 207,
                    _ => 198,
                };
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[id]);
                self.put(SET_MESSAGE, &[text, id]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                Ok(true)
            }
            // a status or a stat change an ability causes with no `activate` before it (captured:
            // Effect Spore putting the attacker to sleep: 57 (holder) · 0F · 35 · 4D · the text ·
            // 58; Speed Boost / Moxie / Steadfast the same way, m): the banner opens here and the
            // older cases write the rest (it closes at the next line not from the ability)
            "status" | "boost" | "unboost" if from.starts_with("ability:") && self.banner.is_none() => {
                let holder = if line.get("of").is_empty() { line.get("mon") } else { line.get("of") };
                let id = self.ident(self.find(holder)?);
                self.put(ABILITY_POPUP_IN, &[id]);
                self.banner = Some(id);
                Ok(false)
            }
            // Quick Claw: 42 UseItem (ID) · set 1025 (ID, item), before the move (captured)
            "activate" if line.get("item") == "Quick Claw" => {
                let id = self.ident(self.find(line.get("mon"))?);
                let item = u32::from(self.lookup.item("Quick Claw"));
                self.put(USE_ITEM, &[id]);
                self.put(SET_MESSAGE, &[SET_MOVED_FIRST, id, item]);
                Ok(true)
            }
            // Mist stops a stat drop: set 842 (the protected one) and the move counts as failed
            // (`18` with 0, no "But it failed!": the `fail` after it is skipped, see `do_move`)
            // Safeguard stopping a status: set 839 "X is protected by Safeguard!" the same way (m)
            "activate" if what == "safeguard" && !line.get("mon").is_empty() => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_SAFEGUARD_PROTECTS, id]);
                Ok(true)
            }
            "activate" if what == "mist" && !line.get("mon").is_empty() => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_MIST_PROTECTS, id]);
                Ok(true)
            }
            // Feint through a Protect: set 526 (the protected one) before the damage (captured)
            "activate" if what == "breakprotect" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_FELL_FOR_FEINT, id]);
                Ok(true)
            }
            "start" => {
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                if line.get("ability") == "Flash Fire" {
                    // captured: 57 · set 427 · 19 (ID, 13) · 58 (the Fire move did nothing)
                    self.close_banner();
                    self.put(ABILITY_POPUP_IN, &[id]);
                    self.put(SET_MESSAGE, &[SET_FIRE_POWER_ROSE, id]);
                    self.put(SET_CONTINUATION_FLAG, &[id, FLAG_FLASH_FIRE]);
                    self.put(ABILITY_POPUP_OUT, &[id]);
                    return Ok(true);
                }
                match what.as_str() {
                    "bide" => {
                        // captured: the first turn only 0F (ID, 25, 1 | Bide << 9), no text
                        self.put(SET_MOVE_CONDITION, &[id, COND_BIDE, 1 | u32::from(BIDE) << 9]);
                        self.r4.biding.insert(id);
                        Ok(true)
                    }
                    "yawn" => {
                        // captured: 0F (ID, 14, 18 = 2 turns) · set 667 "grew drowsy!"
                        self.put(SET_MOVE_CONDITION, &[id, COND_YAWN, for_turns(2, 0)]);
                        self.put(SET_MESSAGE, &[SET_DROWSY, id]);
                        Ok(true)
                    }
                    "encore" => {
                        // captured: 0F (ID, 23, 2 | 4 turns << 3 | the encored move << 9) · set 559
                        let last = u32::from(self.r4.last_move.get(&id).copied().unwrap_or(0));
                        self.put(SET_MOVE_CONDITION, &[id, COND_ENCORE, for_turns(4, last)]);
                        self.put(SET_MESSAGE, &[SET_ENCORE, id]);
                        Ok(true)
                    }
                    "charge" => {
                        // captured: set 664 only (no turn flag: round 3's 19 (ID, 2) was a guess)
                        self.put(SET_MESSAGE, &[SET_CHARGING, id]);
                        Ok(true)
                    }
                    "imprison" => {
                        // captured (our Snorlax, ID 0): 21 AddFieldEffect (3, 3) · set 586. The
                        // second number is taken as "3 = while the Pokémon is out" | its ID << 3
                        // (the continuation word's layout; ID 0 gave 3): m for another ID
                        self.put(ADD_FIELD_EFFECT, &[FIELD_IMPRISON, 3 | id << 3]);
                        self.put(SET_MESSAGE, &[SET_SEALED, id]);
                        Ok(true)
                    }
                    "magnetrise" => {
                        self.put(SET_MOVE_CONDITION, &[id, COND_MAGNET_RISE, for_turns(5, 0)]);
                        self.put(SET_MESSAGE, &[SET_LEVITATED, id]);
                        Ok(true)
                    }
                    "ingrain" => {
                        self.put(SET_MOVE_CONDITION, &[id, COND_INGRAIN, 1]);
                        self.put(SET_MESSAGE, &[SET_PLANTED_ROOTS, id]);
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            }
            "end" if what == "magnetrise" => {
                // captured: set 661 only (the 11 is ours: the engine decides when it ends)
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(CURE_MOVE_CONDITION, &[id, COND_MAGNET_RISE]);
                self.put(SET_MESSAGE, &[SET_LEVITATION_OVER, id]);
                Ok(true)
            }
            // an ability that stops a move (Flash Fire again, Volt Absorb with no HP to gain …):
            // its banner around "It doesn't affect X…" (captured: Flash Fire's second time)
            "immune" if from.starts_with("ability:") => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[id]);
                self.put(SET_MESSAGE, &[SET_NO_AFFECT, id]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                Ok(true)
            }
            // Ingrain each turn: 4D 611 · 02 · 41 · set 739 (captured)
            "heal" if from == "move:Ingrain" => {
                let f = self.find(line.get("mon"))?;
                let (id, pos) = (self.ident(f), self.pos_of(f));
                let gained = self.set_hp(f, line.get("health")).max(0) as u32;
                if gained > 0 {
                    self.put(ANIM_BY_POS, &[pos, ANIM_HEAL]);
                    self.put(ADD_HP, &[id, gained]);
                    self.put(SIMPLE_HP, &[id]);
                    self.put(SET_MESSAGE, &[SET_NUTRIENTS, id]);
                }
                Ok(true)
            }
            // White Herb: battler writes `itemend` then `clearnegativeboosts|from:item:White Herb`.
            // Captured: 42 · 0C StatStageRecover (ID) · set 1010 (ID, item) · 19 (ID, 15) · 1E
            // (ID, 0) · 17 (ID, item) · 1B SetTurnFlag (ID, 8)
            "itemend" if line.get("item") == "White Herb" => {
                let id = self.ident(self.find(line.get("mon"))?);
                let item = u32::from(self.lookup.item("White Herb"));
                self.r4.herb = Some((id, item));
                if self.emit {
                    self.out.items_used.push(id);
                }
                Ok(true)
            }
            "clearnegativeboosts" => {
                let id = self.ident(self.find(line.get("mon"))?);
                // an affix (Rinsed by Manaphy) has said its name on the line before
                if affixes::key_in_log(from).is_some() {
                    self.put(STAT_STAGE_RECOVER, &[id]);
                    return Ok(true);
                }
                let item = match self.r4.herb.take() {
                    Some((who, item)) if who == id => item,
                    _ => u32::from(self.lookup.item(from.trim_start_matches("item:"))),
                };
                self.put(USE_ITEM, &[id]);
                self.put(STAT_STAGE_RECOVER, &[id]);
                if from.starts_with("item:") {
                    self.put(SET_MESSAGE, &[SET_STATUS_BY_ITEM, id, item]);
                    self.eaten_tail(id, item);
                } else {
                    self.miss(line, "the stages go back; no message for this cause yet");
                }
                Ok(true)
            }
            // a binding move takes hold (captured: Wrap, Bind, Fire Spin, Sand Tomb): 0F (target,
            // 8, kind 4 | turns << 3 | the user's ID << 9 | the move << 15) · its text (target,
            // user). The game rolled 5 or 6 turns; battler doesn't say how many, 5 is written
            "activate" if bind_anim(&what).is_some() && !line.get("of").is_empty() => {
                let id = self.ident(self.find(line.get("mon"))?);
                let user = self.ident(self.find(line.get("of"))?);
                let m = u32::from(self.lookup.move_id(if line.get("move").is_empty() {
                    line.get("condition")
                } else {
                    line.get("move")
                }));
                self.put(SET_MOVE_CONDITION, &[id, COND_BOUND, 4 | 5 << 3 | user << 9 | m << 15]);
                let (text, user_first) = trap_text(&what).unwrap_or((SET_WRAPPED, false));
                self.put(SET_MESSAGE, &if user_first { [text, user, id] } else { [text, id, user] });
                Ok(true)
            }
            // each turn's end: 4D (its position, the move's animation) · 01 · 41 · set 372 (ID, move)
            "damage" if from.starts_with("move:") && bind_anim(&what_from(line)).is_some() => {
                let f = self.find(line.get("mon"))?;
                let (id, pos) = (self.ident(f), self.pos_of(f));
                let lost = (-self.set_hp(f, line.get("health"))).max(0) as u32;
                let name = from.trim_start_matches("move:");
                let m = u32::from(self.lookup.move_id(name));
                self.put(ANIM_BY_POS, &[pos, bind_anim(&key(name)).unwrap_or(631)]);
                if lost > 0 {
                    self.put(SUBTRACT_HP, &[id, lost]);
                    self.put(SIMPLE_HP, &[id]);
                }
                self.put(SET_MESSAGE, &[SET_HURT_BY, id, m]);
                Ok(true)
            }
            // freed: set 375 (ID, move) (captured; the 11 is ours)
            "end" if bind_anim(&what).is_some() => {
                let id = self.ident(self.find(line.get("mon"))?);
                let m = u32::from(self.lookup.move_id(if line.get("move").is_empty() {
                    line.get("condition")
                } else {
                    line.get("move")
                }));
                self.put(CURE_MOVE_CONDITION, &[id, COND_BOUND]);
                self.put(SET_MESSAGE, &[SET_FREED, id, m]);
                Ok(true)
            }
            // Bide's second turn: "is storing energy!" before its move line (which then has no
            // 04 / 06 / 59); its third: "unleashed energy!" · 11 (ID, 25) (captured)
            "activate" if what == "bide" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_BIDE_STORING, id]);
                self.r4.biding.insert(id);
                self.r4.bide_turn.insert(id);
                Ok(true)
            }
            "end" if what == "bide" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_BIDE_UNLEASHED, id]);
                self.put(CURE_MOVE_CONDITION, &[id, COND_BIDE]);
                self.r4.unleashing.insert(id);
                Ok(true)
            }
            // the doll takes a hit (captured: Tackle on a Snorlax's substitute): 54 SubstituteDamage
            // (ID, 3, the move) · set 791; the 3 was the same every hit (not the damage)
            "activate" if what == "substitute" && line.has("damage") => {
                let Some(mv) = mv else { return Ok(false) };
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SUBSTITUTE_DAMAGE, &[id, 3, u32::from(mv.mv)]);
                self.put(SET_MESSAGE, &[SET_SUB_TOOK, id]);
                Ok(true)
            }
            // Spite (captured): 04 SubtractPP (target, slot, n) · set 641 (target, move, n)
            "deductpp" => {
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                let m = self.lookup.move_id(line.get("move"));
                let by: u32 = line.get("by").parse().unwrap_or(1);
                let slot = self.mon(f).moves.iter().position(|&x| x == m).unwrap_or(0) as u32;
                self.put(SUBTRACT_PP, &[id, slot, by]);
                if line.get("from").is_empty() || line.get("from").starts_with("move:") {
                    self.put(SET_MESSAGE, &[SET_PP_REDUCED, id, u32::from(m), by]);
                }
                Ok(true)
            }
            // Psych Up (captured): 0B (user, the target's stages) · set 1047 (user, target)
            "copyboosts" => {
                let id = self.ident(self.find(line.get("mon"))?);
                let source = self.ident(self.find(line.get("source"))?);
                let theirs = self.r4.stages.get(&source).copied().unwrap_or_default();
                self.r4.stages.insert(id, theirs);
                self.set_all_stages(id);
                self.put(SET_MESSAGE, &[SET_COPIED_STAGES, id, source]);
                Ok(true)
            }
            // Heart Swap / Power Swap / Guard Swap (captured): 0B (user) · 0B (target) · set 673 /
            // 676 / 679 (user). battler names the target as `mon`, the user as `of`, and the stats
            // swapped (`stats:atk,spa`; none = all)
            "swapboosts" => {
                let target = self.ident(self.find(line.get("mon"))?);
                let user =
                    if line.get("of").is_empty() { target } else { self.ident(self.find(line.get("of"))?) };
                let stats: Vec<usize> =
                    line.get("stats").split(',').filter_map(stat_number).map(|n| (n - 1) as usize).collect();
                let mut a = self.r4.stages.get(&user).copied().unwrap_or_default();
                let mut b = self.r4.stages.get(&target).copied().unwrap_or_default();
                for k in 0..7 {
                    if stats.is_empty() || stats.contains(&k) {
                        std::mem::swap(&mut a[k], &mut b[k]);
                    }
                }
                self.r4.stages.insert(user, a);
                self.r4.stages.insert(target, b);
                self.set_all_stages(user);
                self.set_all_stages(target);
                let text = match key(from).as_str() {
                    "movepowerswap" => SET_SWAPPED_POWER,
                    "moveguardswap" => SET_SWAPPED_GUARD,
                    _ => SET_SWAPPED_STAGES,
                };
                self.put(SET_MESSAGE, &[text, user]);
                Ok(true)
            }
            // a field effect for some turns (captured: Trick Room, Gravity, Wonder Room, Magic
            // Room): 30 at 6 · 21 AddFieldEffect (effect, 42 = 5 turns) · its text; its end: the
            // text · 24 RemoveFieldEffect (effect)
            "fieldstart" if field_effect(&what).is_some() => {
                let Some((effect, start, _)) = field_effect(&what) else { return Ok(false) };
                self.put(ADD_FIELD_EFFECT, &[effect, for_turns(5, 0)]);
                if start == 0 {
                    // Trick Room: set 857 "X twisted the dimensions!" (the user)
                    if !line.get("of").is_empty() {
                        let id = self.ident(self.find(line.get("of"))?);
                        self.put(SET_MESSAGE, &[SET_TWISTED, id]);
                    }
                } else {
                    self.put(MESSAGE_STANDARD, &[start]);
                }
                Ok(true)
            }
            "fieldend" if field_effect(&what).is_some() => {
                let Some((effect, _, end)) = field_effect(&what) else { return Ok(false) };
                self.put(MESSAGE_STANDARD, &[end]);
                self.put(REMOVE_FIELD_EFFECT, &[effect]);
                Ok(true)
            }
            // Wish: nothing when it's made (captured: only the move's 30 and 18); the turn after,
            // 4D 611 · 02 · 41 · set 700 "X's wish came true!" (the one healed)
            "slotstart" if what == "wish" => Ok(true),
            "slotend" | "activate" if what == "wish" => Ok(true),
            "heal" if from == "move:Wish" => {
                let f = self.find(line.get("mon"))?;
                let (id, pos) = (self.ident(f), self.pos_of(f));
                let gained = self.set_hp(f, line.get("health")).max(0) as u32;
                if gained > 0 {
                    self.put(ANIM_BY_POS, &[pos, ANIM_HEAL]);
                    self.put(ADD_HP, &[id, gained]);
                    self.put(SIMPLE_HP, &[id]);
                }
                self.put(SET_MESSAGE, &[SET_WISH_CAME_TRUE, id]);
                Ok(true)
            }
            // Future Sight / Doom Desire (captured): the move (battler: `noanim`) 59 · 30 (user, 6)
            // · set 1074 / 1077 (user) · 18; two turns later set 1080 (target, move) · 30 (user,
            // target, variant 1) · 01 · 33 · 2D, no 59
            "slotstart" if future_text(&what).is_some() => {
                let user = self.find(line.get("of"))?;
                let (id, pos) = (self.ident(user), self.pos_of(user));
                let m = u32::from(self.lookup.move_id(line.get("move")));
                self.put(MOVE_ANIM, &[pos, NO_TARGET, m, 0]);
                self.put(SET_MESSAGE, &[future_text(&what).unwrap_or(SET_FORESAW), id]);
                Ok(true)
            }
            "slotend" if future_text(&what).is_some() => Ok(true),
            "activate" if future_text(&what).is_some() => {
                let id = self.ident(self.find(line.get("mon"))?);
                let m = u32::from(self.lookup.move_id(line.get("move")));
                self.put(SET_MESSAGE, &[SET_TOOK_ATTACK, id, m]);
                self.r4.future_hit = true;
                Ok(true)
            }
            // Thief / Covet stealing (captured: Thief taking an Oran Berry): after the damage, set
            // 1057 (user, target, item) · 1E (user, item) · 19 (target, 15) · 1E (target, 0); the
            // move's animation was variant 1 (see `round4_variant`)
            "itemstart" if ["move:Thief", "move:Covet"].contains(&from) => {
                let id = self.ident(self.find(line.get("mon"))?);
                let item = u32::from(self.lookup.item(line.get("item")));
                let (victim, _) = self.r3.stolen.take().unwrap_or((NO_TARGET, item));
                let victim = if victim == NO_TARGET && !line.get("source").is_empty() {
                    self.ident(self.find(line.get("source"))?)
                } else {
                    victim
                };
                self.put(SET_MESSAGE, &[SET_STOLE, id, victim, item]);
                self.put(SET_ITEM, &[id, item]);
                if victim != NO_TARGET {
                    self.put(SET_CONTINUATION_FLAG, &[victim, FLAG_ITEM_USED]);
                    self.put(SET_ITEM, &[victim, 0]);
                }
                Ok(true)
            }
            // a form change by an ability (captured: Castform's Forecast after Sunny Day / Rain
            // Dance): 57 · 4F ChangeForm (ID, form) · set 222 "X transformed!" · 58, nothing else
            // (the client's 4F swaps the sprite and the form's numbers). Zen Mode / Stance Change
            // have standard messages of their own (185 / 186, 216 / 217: m). battler also turns the form
            // back when the Pokémon faints, after its faint: nothing to show then, only the form to keep
            "formechange" => {
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                let (_, form) = self.lookup.form(line.get("species"));
                if !self.is_out(f) {
                    self.show_form(f, form);
                    return Ok(true);
                }
                let by_ability = from.starts_with("ability:");
                if by_ability {
                    self.close_banner();
                    self.put(ABILITY_POPUP_IN, &[id]);
                }
                self.show_form(f, form);
                match (key(from).as_str(), form) {
                    ("abilityzenmode", 0) => self.put(MESSAGE_STANDARD, &[186]),
                    ("abilityzenmode", _) => self.put(MESSAGE_STANDARD, &[185]),
                    ("abilitystancechange", 0) => self.put(MESSAGE_STANDARD, &[217]),
                    ("abilitystancechange", _) => self.put(MESSAGE_STANDARD, &[216]),
                    _ => self.put(SET_MESSAGE, &[SET_TRANSFORMED_FORM, id]),
                }
                if by_ability {
                    self.put(ABILITY_POPUP_OUT, &[id]);
                }
                Ok(true)
            }
            // Shell Bell: 4D 611 · 02 · 41 · set 914 (ID, item), no 42 (captured; Leftovers has one)
            "heal" if from == "item:Shell Bell" => {
                let f = self.find(line.get("mon"))?;
                let (id, pos) = (self.ident(f), self.pos_of(f));
                let gained = self.set_hp(f, line.get("health")).max(0) as u32;
                let item = u32::from(self.lookup.item("Shell Bell"));
                if gained > 0 {
                    self.put(ANIM_BY_POS, &[pos, ANIM_HEAL]);
                    self.put(ADD_HP, &[id, gained]);
                    self.put(SIMPLE_HP, &[id]);
                    self.put(SET_MESSAGE, &[SET_ITEM_LITTLE_HP, id, item]);
                }
                Ok(true)
            }
            // Air Balloon: on coming in set 408 "floats in the air"; popped by a hit set 411 · 19
            // (ID, 15) · 1E (ID, 0) (captured), no 17
            "item" if line.get("item") == "Air Balloon" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_BALLOON, id]);
                Ok(true)
            }
            "itemend" if line.get("item") == "Air Balloon" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_BALLOON_POPPED, id]);
                self.put(SET_CONTINUATION_FLAG, &[id, FLAG_ITEM_USED]);
                self.put(SET_ITEM, &[id, 0]);
                if self.emit {
                    self.out.items_used.push(id);
                }
                Ok(true)
            }
            // Bug Bite / Pluck eating the target's berry (captured): after the damage set 776
            // (user, item) · 19 (target, 15) · 1E (target, 0); the berry's effect on the user follows
            // as its own line (42 · 4D 611 · 02 · 41 · set 908)
            "itemend" if ["move:Bug Bite", "move:Pluck"].contains(&from) => {
                let id = self.ident(self.find(line.get("mon"))?);
                let user =
                    if line.get("of").is_empty() { id } else { self.ident(self.find(line.get("of"))?) };
                let item = u32::from(self.lookup.item(line.get("item")));
                self.put(SET_MESSAGE, &[SET_ATE_TARGETS, user, item]);
                self.put(SET_CONTINUATION_FLAG, &[id, FLAG_ITEM_USED]);
                self.put(SET_ITEM, &[id, 0]);
                Ok(true)
            }
            // a move that hit more than once (captured: Double Kick twice): each hit 30 · 01 · 33 ·
            // 2D, then the effectiveness once · std 32 "Hit N times!" · 4D (user, 657)
            "hitcount" if line.get("hits").parse::<u32>().unwrap_or(1) > 1 => {
                let Some(mv) = mv else { return Ok(false) };
                let hits: u32 = line.get("hits").parse().unwrap_or(2);
                if !mv.supers.is_empty() {
                    self.put(MESSAGE_STANDARD, &[STD_SUPER]);
                } else if !mv.resisted.is_empty() {
                    self.put(MESSAGE_STANDARD, &[STD_RESISTED]);
                }
                self.put(MESSAGE_STANDARD, &[STD_HIT_TIMES, hits]);
                self.put(ANIM_BY_POS, &[mv.user_pos, ANIM_MULTI_END]);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// An `animatemove` block's start (no `04` / `59` there): Future Sight's hit is the
    /// animation's variant 1.
    pub(super) fn round4_anim_start(&mut self) -> MoveStart {
        MoveStart { variant: std::mem::take(&mut self.r4.future_hit), ..MoveStart::default() }
    }

    /// The start of a move that hits more than once: 4E AnimByVector (user, target, 638) before
    /// its first animation (captured: Double Kick).
    pub(super) fn round4_multi_start(&mut self, user_pos: u32, target_pos: u32) {
        self.put(ANIM_BY_VECTOR, &[user_pos, target_pos, ANIM_MULTI_START]);
    }

    /// An eaten berry leaves the clients' copy (after its effect): 19 (ID, 15) · 1E (ID, 0) · 17
    /// (ID, item) · 1B (ID, 8).
    fn eaten_tail(&mut self, id: u32, item: u32) {
        self.r4.eaten = None;
        self.put(SET_CONTINUATION_FLAG, &[id, FLAG_ITEM_USED]);
        self.put(SET_ITEM, &[id, 0]);
        self.put(CONSUME_ITEM, &[id, item]);
        self.put(TURN_FLAG_ITEM_USED, &[id, TURN_ITEM_USED]);
    }

    /// The end of a chunk: a berry eaten with nothing after it still leaves.
    pub(super) fn round4_flush(&mut self) {
        if let Some((id, item)) = self.r4.eaten {
            self.eaten_tail(id, item);
        }
    }

    /// A move round 4 writes differently at its start (inside `do_move`, before its `59`).
    /// Struggle: "X has no moves left!" first and no PP (captured: 5B 836 · 59, no `04` / `06`).
    /// Bide's second and third turns: no PP and no "X used Bide!" (captured: 745 · 30 · 18, then
    /// 748 · 11 · 30 with variant 1 · the damage · 18).
    pub(super) fn round4_move_start(&mut self, user: u32, mv: u16) -> MoveStart {
        // the move it used last (Encore's parameter)
        self.r4.last_move.insert(user, mv);
        if mv == STRUGGLE {
            self.put(SET_MESSAGE, &[SET_NO_MOVES_LEFT, user]);
            return MoveStart { no_pp: true, ..MoveStart::default() };
        }
        if mv == BIDE {
            if self.r4.unleashing.remove(&user) {
                self.r4.biding.remove(&user);
                return MoveStart { no_pp: true, no_message: true, variant: true };
            }
            if self.r4.biding.contains(&user) && self.r4.bide_turn.remove(&user) {
                return MoveStart { no_pp: true, no_message: true, variant: false };
            }
        }
        MoveStart::default()
    }

    /// A move whose animation is its variant 1 because of what it did (captured: Thief when it
    /// steals: 30 (…, 1)).
    pub(super) fn round4_variant(block: &[Line]) -> bool {
        block.iter().any(|b| b.title == "itemstart" && ["move:Thief", "move:Covet"].contains(&b.get("from")))
    }

    /// Lines in a move's block that make it count as not having worked (`18` with 0): Mist
    /// stopping a stat drop, an ability taking the move (Flash Fire). The plain `fail` battler
    /// writes after Mist is said by the Mist line already.
    pub(super) fn round4_blocked(block: &[Line]) -> bool {
        block.iter().any(|b| {
            (b.title == "activate" && ["mist", "safeguard"].contains(&key(b.get("move")).as_str()))
                || (b.title == "immune" && b.get("from").starts_with("ability:"))
                || (b.title == "start" && b.get("ability") == "Flash Fire")
                || (b.title == "fail" && b.get("what") == "unboost" && b.get("from").starts_with("ability:"))
        })
    }
}
