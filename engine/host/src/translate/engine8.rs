//! Engine 8: newer moves and effects in the game's own words (docs/BATTLE_ENGINE.md "Engine 8").
//!
//! The sweep (`engine/host/examples/sweep.rs`, over the pool of everything:
//! tools/engine/sweep_all_pool.py) listed the lines the translator still showed generically or
//! not at all. Each is said here with the game's own battle texts where Black 2 (or PW2Code's
//! text merge) has them, and with ours (src/text/battle.json, applied by
//! src/events/engine_texts.py) where it hasn't: Trick-or-Treat's added type, Infestation, Geomancy,
//! Terastallization, Primal Reversion, Court Change, Water / Mud Sport ending, an ability hurting
//! its holder, the grassy terrain healing. None of these were captured from the game's own server
//! (it never sends them): the commands follow the captured cases they're like (an ability's
//! banner 57 / 58 round its effect, an item's 42 before its text, a can't-move 19 (ID, 0)).
//!
//! `Translator::line` asks [`Translator::engine8`] after rounds 4 and 3 and before the older
//! cases; `false` hands the line on. Tests: `tests/translate_engine8.rs`.
//!
//! Rust note: like round4.rs, a child module of `translate`: `use super::*` sees its private items.

use std::sync::OnceLock;

use super::*;

/// src/text/battle.json, compiled in: our battle texts' numbers by key.
const BATTLE_TEXTS: &str = include_str!("../../../../src/text/battle.json");

/// (set messages, standard messages): key -> the message's number.
type TextNumbers = (HashMap<String, u32>, HashMap<String, u32>);

fn texts() -> &'static TextNumbers {
    static T: OnceLock<TextNumbers> = OnceLock::new();
    T.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_str(BATTLE_TEXTS).expect("src/text/battle.json");
        let read = |part: &str| -> HashMap<String, u32> {
            v[part].as_object().map_or_default(|m| {
                // a "retired" set keeps its lines but is never sent: our_set panics on it
                m.iter()
                    .filter(|(_, e)| !e["retired"].as_bool().unwrap_or(false))
                    .filter_map(|(k, e)| Some((k.clone(), e["line"].as_u64()? as u32)))
                    .collect()
            })
        };
        (read("set"), read("std"))
    })
}

/// One of our set messages (src/text/battle.json "set") by key.
pub(super) fn our_set(key: &str) -> u32 {
    *texts().0.get(key).unwrap_or_else(|| panic!("src/text/battle.json has no set message {key:?}"))
}

/// One of our standard messages (src/text/battle.json "std") by key.
pub(super) fn our_std(key: &str) -> u32 {
    *texts().1.get(key).unwrap_or_else(|| panic!("src/text/battle.json has no standard message {key:?}"))
}

// --- the game's own set messages (battle text 18; the Pokémon first) ---------------------------
const SET_INFATUATED: u32 = 327; // "X fell in love!"
const SET_IN_LOVE_WITH: u32 = 333; // "X is in love with Y!" (X, Y)
const SET_IMMOBILIZED_BY_LOVE: u32 = 336;
const SET_LOVE_OVER: u32 = 339; // "X got over its infatuation."
const SET_LOST_FOCUS: u32 = 366; // "X lost its focus and couldn't move!"
const SET_IDENTIFIED: u32 = 369; // "X was identified!" (Foresight, Odor Sleuth, Miracle Eye)
const SET_ALERTED: u32 = 433; // "It was alerted to X's MOVE!" (Forewarn: the foe, the move)
const SET_LOAFING: u32 = 445; // "X is loafing around!" (Truant)
const SET_STOLE_IT: u32 = 1057; // "X stole Y's ITEM!" (Pickpocket, Magician)
const SET_CANT_GET_GOING: u32 = 496; // "X can't get it going!" (Slow Start)
const SET_GOT_GOING: u32 = 499; // "X finally got its act together!"
const SET_TORMENTED: u32 = 577;
const SET_TORMENT_OVER: u32 = 583;
const SET_AQUA_RING: u32 = 601; // "X surrounded itself with a veil of water!"
const SET_AQUA_RING_HEAL: u32 = 604; // "Aqua Ring restored X's HP!"
const SET_TIGHTENING_FOCUS: u32 = 616; // Focus Punch
const SET_GRUDGE: u32 = 632; // "X wants its target to bear a grudge!"
const SET_TOOK_AIM: u32 = 651; // "X took aim at Y!" (Lock-On, Mind Reader)
const SET_SKETCHED: u32 = 691; // "X sketched MOVE!"
const SET_UPROAR: u32 = 703; // "X caused an uproar!"
const SET_MAKING_UPROAR: u32 = 715; // "X is making an uproar!"
const SET_CALMED_DOWN: u32 = 718;
const SET_STOCKPILED: u32 = 721; // "X stockpiled N!"
const SET_STOCKPILE_OVER: u32 = 724;
const SET_EMBARGO: u32 = 727; // "X can't use items anymore!"
const SET_EMBARGO_OVER: u32 = 730;
const SET_WAITS_TO_SNATCH: u32 = 751;
const SET_MAGIC_COAT: u32 = 761;
const SET_POWER_TRICK: u32 = 773; // "X switched its Attack and Defense!"
const SET_FLUNG: u32 = 779; // "X flung its ITEM!"
const SET_CRASHED: u32 = 902; // "X kept going and crashed!"
const SET_CANNOT_USE: u32 = 905; // "X cannot use MOVE!" (Damp)
const SET_WEAKENED_DAMAGE: u32 = 219; // "The ITEM weakened the damage to X!" (X, item)
const SET_HURT_BY_HOLDER_ITEM: u32 = 1031; // "X is hurt by Y's ITEM!" (Jaboca / Rowap Berry)
const SET_CURSE_LAID: u32 = 1064; // "X cut its own HP and laid a curse on Y!" (user, target)
const SET_CURSED: u32 = 1071; // "X is afflicted by the curse!"
const SET_GRAVITY_GROUNDED: u32 = 1083; // "X couldn't stay airborne because of gravity!"
const SET_POWER_SPLIT: u32 = 1096;
const SET_GUARD_SPLIT: u32 = 1099;
const SET_NIMBLE: u32 = 1102; // Autotomize
const SET_HURLED: u32 = 1140; // "X was hurled into the air!" (Telekinesis)
const SET_TELEKINESIS_OVER: u32 = 1143;
const SET_FELL_DOWN: u32 = 1128; // "X fell straight down!" (Smack Down)
const SET_FOUND: u32 = 1201; // "X found a ITEM!" (Pickup)
const SET_ILLUSION_OVER: u32 = 478; // "X's illusion wore off!"
const SET_STICKY_WEB: u32 = 1262; // "X was caught in a sticky web!" (ours, fixed)
const SET_SKY_DROP: u32 = 1118; // "X took Y into the sky!"
const SET_SKY_DROP_FREED: u32 = 1125; // "X was freed from the Sky Drop!"
const SET_MOVED_FIRST_ITEM: u32 = 1025; // "X's ITEM let it move first!" (Custap Berry)
const SET_LEARNED: u32 = 688; // "X learned MOVE!" (Mimic)
const SET_CHANGES_REMOVED: u32 = 195; // "X's stat changes were removed!" (Clear Smog)
// standard messages (battle text 19)
const STD_CRAFTY_SHIELD: u32 = 231; // "Crafty Shield protected your team!" (232: the foe's team)
const SET_CRAFTY_SHIELD_FROM: u32 = 1271; // "Crafty Shield protected X!"
const STD_ZEN_MODE: u32 = 185; // "Zen Mode triggered!" (186: "Zen Mode ended!")
const STD_NO_PP: u32 = 82; // "But there was no PP left for the move!"
const STD_BELL: u32 = 111; // "A bell chimed!" (Heal Bell)
const STD_AROMA: u32 = 112; // "A soothing aroma wafted through the area!" (Aromatherapy)
const STD_FIRE_WEAKENED: u32 = 114; // Water Sport
const STD_ELECTRIC_WEAKENED: u32 = 115; // Mud Sport
const STD_ELECTRIC_TERRAIN: u32 = 202;
const STD_GRASSY_TERRAIN: u32 = 203;
const STD_MISTY_TERRAIN: u32 = 204;
const STD_PSYCHIC_TERRAIN: u32 = 205;
const STD_TERRAIN_OVER: u32 = 206;
const STD_STICKY_WEB: u32 = 226; // + the side: "… around your team!" / "… your foe's team!"
const STD_STICKY_WEB_OVER: u32 = 228; // + the side
// server command 0x4B: the client shows the Pokémon behind an illusion
const ILLUSION_BREAK: u16 = 0x4B;

/// Later generations' Protect-like moves (King's Shield, Spiky Shield …): said and counted as
/// Protect ("X protected itself!", the clients' count of protecting moves in a row); what they
/// do besides (Spiky Shield's damage) follows as its own lines.
pub(super) fn protect_like(key: &str) -> bool {
    ["kingsshield", "spikyshield", "banefulbunker", "obstruct", "silktrap", "burningbulwark", "maxguard"]
        .contains(&key)
}

impl Translator {
    /// Engine 8's lines: `Ok(true)` = said here.
    pub(super) fn engine8(&mut self, line: &Line, _mv: Option<&MoveInfo>) -> Result<bool> {
        let what = key(if line.get("move").is_empty() { line.get("condition") } else { line.get("move") });
        let from = key(line.get("from"));
        let title = line.title.as_str();
        // the Pokémon the line is about, and its ID (an error when the line names none)
        let me = |t: &Self| -> Result<(Found, u32)> {
            let f = t.find(line.get("mon"))?;
            Ok((f, t.ident(f)))
        };
        let of = |t: &Self| -> Result<u32> { Ok(t.ident(t.find(line.get("of"))?)) };
        match (title, what.as_str()) {
            // --- volatile conditions starting and ending (texts only: the engine keeps the state)
            ("start", "foresight" | "odorsleuth" | "miracleeye") => self.say(me(self)?.1, SET_IDENTIFIED),
            ("start", "autotomize") => self.say(me(self)?.1, SET_NIMBLE),
            ("start", "torment") => self.say(me(self)?.1, SET_TORMENTED),
            ("end", "torment") => self.say(me(self)?.1, SET_TORMENT_OVER),
            ("start", "uproar") => {
                let id = me(self)?.1;
                self.say(id, if line.has("upkeep") { SET_MAKING_UPROAR } else { SET_UPROAR })
            }
            ("end", "uproar") => self.say(me(self)?.1, SET_CALMED_DOWN),
            ("start", "attract") => self.say(me(self)?.1, SET_INFATUATED),
            ("end", "attract") => self.say(me(self)?.1, SET_LOVE_OVER),
            ("activate", "attract") => {
                let id = me(self)?.1;
                let lover = of(self).unwrap_or(id);
                self.put(SET_MESSAGE, &[SET_IN_LOVE_WITH, id, lover]);
                Ok(true)
            }
            ("start", "telekinesis") => self.say(me(self)?.1, SET_HURLED),
            ("end", "telekinesis") => self.say(me(self)?.1, SET_TELEKINESIS_OVER),
            ("start", "embargo") => self.say(me(self)?.1, SET_EMBARGO),
            ("end", "embargo") => self.say(me(self)?.1, SET_EMBARGO_OVER),
            ("start", "powertrick") => self.say(me(self)?.1, SET_POWER_TRICK),
            ("end", "powertrick") => Ok(true), // switching back is said by the next start
            ("start", "aquaring") => self.say(me(self)?.1, SET_AQUA_RING),
            ("start", "stockpile") => {
                let id = me(self)?.1;
                let n: u32 = line.get("count").parse().unwrap_or(1);
                self.put(SET_MESSAGE, &[SET_STOCKPILED, id, n]);
                Ok(true)
            }
            ("end", "stockpile") => self.say(me(self)?.1, SET_STOCKPILE_OVER),
            ("start", "curse") => {
                // a Ghost's Curse: the user (of) pays its HP (its own damage line follows)
                let id = me(self)?.1;
                let user = of(self).unwrap_or(id);
                self.put(SET_MESSAGE, &[SET_CURSE_LAID, user, id]);
                Ok(true)
            }
            ("start" | "activate", "smackdown") => self.say(me(self)?.1, SET_FELL_DOWN),
            ("start", "skydrop") => Ok(true), // said by its `prepare` line
            ("end", "skydrop") => self.say(me(self)?.1, SET_SKY_DROP_FREED),
            ("prepare", "skydrop") => {
                let (f, id) = me(self)?;
                let target = self.ident(self.find(line.get("target"))?);
                let pos = self.pos_of(f);
                let to = self.pos_of(self.find(line.get("target"))?);
                self.put(SET_MESSAGE, &[SET_SKY_DROP, id, target]);
                self.put(MOVE_ANIM, &[pos, to, u32::from(self.lookup.move_id("Sky Drop")), 0]);
                Ok(true)
            }
            ("start", _) if line.get("ability") == "Slow Start" => {
                self.banner_say(me(self)?.1, SET_CANT_GET_GOING)
            }
            ("end", _) if line.get("ability") == "Slow Start" => self.banner_say(me(self)?.1, SET_GOT_GOING),
            // Illusion: battler writes `replace` (the real Pokémon, at its place) then this
            ("end", _) if line.get("ability") == "Illusion" => Ok(true),
            ("replace", _) => {
                self.illusion_over(line)?;
                Ok(true)
            }
            // --- one-turn effects
            ("singleturn", "roost") => Ok(true), // its heal says it all
            ("singleturn", "craftyshield") => {
                // "Crafty Shield protected your team!" (std 231; 232 the foe's: + the side, as
                // Quick Guard's 162)
                let f = self.find(line.get("mon"))?;
                let side = self.players[f.0].side;
                self.put(MESSAGE_STANDARD, &[STD_CRAFTY_SHIELD + side]);
                Ok(true)
            }
            ("activate", "craftyshield") => self.say(me(self)?.1, SET_CRAFTY_SHIELD_FROM),
            ("singleturn", "magiccoat") => self.say(me(self)?.1, SET_MAGIC_COAT),
            ("singleturn", "snatch") => self.say(me(self)?.1, SET_WAITS_TO_SNATCH),
            ("singleturn", "focuspunch") => self.say(me(self)?.1, SET_TIGHTENING_FOCUS),
            ("activate", "magiccoat" | "snatch") => Ok(true), // the move bounced / snatched follows as its own line
            ("singlemove", "grudge") => self.say(me(self)?.1, SET_GRUDGE),
            // --- effects of moves said with their own message
            ("activate", "sketch") => {
                let id = me(self)?.1;
                let m = u32::from(self.lookup.move_id(line.get("newmove")));
                self.put(SET_MESSAGE, &[SET_SKETCHED, id, m]);
                Ok(true)
            }
            ("activate", "healbell") => self.std(STD_BELL),
            ("activate", "aromatherapy") => self.std(STD_AROMA),
            ("activate", "guardsplit") => self.say(me(self)?.1, SET_GUARD_SPLIT),
            ("activate", "powersplit") => self.say(me(self)?.1, SET_POWER_SPLIT),
            ("activate", "gravity") => self.say(me(self)?.1, SET_GRAVITY_GROUNDED),
            ("activate", "lockon" | "mindreader") => {
                let id = me(self)?.1;
                let target = of(self).unwrap_or(id);
                self.put(SET_MESSAGE, &[SET_TOOK_AIM, id, target]);
                Ok(true)
            }
            ("activate", "fling") => {
                let id = me(self)?.1;
                let item = u32::from(self.lookup.item(line.get("item")));
                self.put(SET_MESSAGE, &[SET_FLUNG, id, item]);
                Ok(true)
            }
            ("itemend", _) if from == "movefling" => {
                let id = me(self)?.1;
                self.put(SET_ITEM, &[id, 0]);
                Ok(true)
            }
            ("activate", "stickyweb") => self.say(me(self)?.1, SET_STICKY_WEB),
            ("sidestart" | "sideend", "stickyweb") => {
                let side: u32 = line.get("side").parse().unwrap_or(0);
                self.put(
                    MESSAGE_STANDARD,
                    &[if title == "sidestart" { STD_STICKY_WEB } else { STD_STICKY_WEB_OVER }, side],
                );
                Ok(true)
            }
            ("activate", "infestation") => {
                // a binding move's hold (round 4's sequence with our text): 0F (target, 8, …)
                let id = me(self)?.1;
                let user = of(self).unwrap_or(id);
                let m = u32::from(self.lookup.move_id("Infestation"));
                self.put(SET_MOVE_CONDITION, &[id, 8, 4 | 5 << 3 | user << 9 | m << 15]);
                self.put(SET_MESSAGE, &[our_set("infestation_by"), id, user]);
                Ok(true)
            }
            ("end", "infestation") => {
                let id = me(self)?.1;
                let m = u32::from(self.lookup.move_id("Infestation"));
                self.put(CURE_MOVE_CONDITION, &[id, 8]);
                self.put(SET_MESSAGE, &[375, id, m]); // "X was freed from MOVE!"
                Ok(true)
            }
            ("slotstart", "healingwish" | "lunardance") => Ok(true), // said when it heals
            // --- field effects: the terrains and the sports (texts: the engine decides their effects)
            ("fieldstart", "electricterrain") => self.std(STD_ELECTRIC_TERRAIN),
            ("fieldstart", "grassyterrain") => self.std(STD_GRASSY_TERRAIN),
            ("fieldstart", "mistyterrain") => self.std(STD_MISTY_TERRAIN),
            ("fieldstart", "psychicterrain") => self.std(STD_PSYCHIC_TERRAIN),
            ("fieldend", "electricterrain" | "grassyterrain" | "mistyterrain" | "psychicterrain") => {
                self.std(STD_TERRAIN_OVER)
            }
            // a terrain stopping something aimed at a grounded Pokémon: battler writes
            // `activate|mon:X|move:Misty Terrain` (a status, confusion or Yawn stopped),
            // Electric Terrain (sleep or Yawn), Psychic Terrain (a priority move)
            ("activate", "mistyterrain") => self.say(me(self)?.1, our_set("misty_terrain_protected")),
            ("activate", "electricterrain") => self.say(me(self)?.1, our_set("electric_terrain_protected")),
            ("activate", "psychicterrain") => self.say(me(self)?.1, our_set("psychic_terrain_protected")),
            ("fieldstart", "watersport") => self.std(STD_FIRE_WEAKENED),
            ("fieldstart", "mudsport") => self.std(STD_ELECTRIC_WEAKENED),
            ("fieldend", "watersport") => self.std(our_std("water_sport_end")),
            ("fieldend", "mudsport") => self.std(our_std("mud_sport_end")),
            // --- can't move
            ("cant", _) if from == "moveattract" => {
                let (f, id) = me(self)?;
                let pos = self.pos_of(f);
                self.put(SET_MESSAGE, &[SET_IMMOBILIZED_BY_LOVE, id]);
                self.put(ANIM_BY_POS, &[pos, 604]); // m: the animation after confusion's 603
                self.put(SET_CONTINUATION_FLAG, &[id, 0]);
                Ok(true)
            }
            ("cant", _) if from == "movefocuspunch" => self.cant(me(self)?.1, SET_LOST_FOCUS),
            ("cant", _) if from == "nopp" => {
                let id = me(self)?.1;
                self.put(MESSAGE_STANDARD, &[STD_NO_PP]);
                self.put(SET_CONTINUATION_FLAG, &[id, 0]);
                Ok(true)
            }
            ("cant", _) if from == "abilitytruant" => {
                let id = me(self)?.1;
                self.banner_say(id, SET_LOAFING)?;
                self.put(SET_CONTINUATION_FLAG, &[id, 0]);
                Ok(true)
            }
            ("cant", _) if from.starts_with("ability") && !line.get("of").is_empty() => {
                // Damp (the holder is `of`): its banner and "X cannot use MOVE!"
                let id = me(self)?.1;
                let holder = of(self)?;
                let m = u32::from(self.lookup.move_id(line.get("move")));
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[holder]);
                self.put(SET_MESSAGE, &[SET_CANNOT_USE, id, m]);
                self.put(ABILITY_POPUP_OUT, &[holder]);
                self.put(SET_CONTINUATION_FLAG, &[id, 0]);
                Ok(true)
            }
            // --- damage and healing from causes the older cases don't name
            ("damage", _) if from.starts_with("ability") => {
                // Solar Power, Dry Skin (its holder hurt): the banner, the bar, our text
                let (f, id) = me(self)?;
                let lost = self.lost(f, line);
                let ability = u32::from(self.lookup.ability(line.get("from").trim_start_matches("ability:")));
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[id]);
                self.hp_down(id, lost);
                self.put(SET_MESSAGE, &[our_set("hurt_by_ability"), id, ability]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                Ok(true)
            }
            ("damage", _) if from == "movespikyshield" => {
                // "X was hurt!" (set 430, as Rough Skin's) after the bar
                let (f, id) = me(self)?;
                let lost = self.lost(f, line);
                self.hp_down(id, lost);
                self.say(id, 430)
            }
            ("damage", _) if from == "movehighjumpkick" || from == "movejumpkick" => {
                let (f, id) = me(self)?;
                let lost = self.lost(f, line);
                self.hp_down(id, lost);
                self.say(id, SET_CRASHED)
            }
            ("damage", _) if from == "movecurse" => {
                let (f, id) = me(self)?;
                let lost = self.lost(f, line);
                self.hp_down(id, lost);
                self.say(id, SET_CURSED)
            }
            ("damage", _) if from == "moveinfestation" => {
                let (f, id) = me(self)?;
                let pos = self.pos_of(f);
                let lost = self.lost(f, line);
                self.put(ANIM_BY_POS, &[pos, 630]); // Bind's squeeze (Infestation has none of its own)
                self.hp_down(id, lost);
                let m = u32::from(self.lookup.move_id("Infestation"));
                self.put(SET_MESSAGE, &[372, id, m]); // "X is hurt by MOVE!"
                Ok(true)
            }
            ("damage", _) if from == "itemjabocaberry" || from == "itemrowapberry" => {
                // the berry's holder (of) uses it on the attacker
                let (f, id) = me(self)?;
                let holder = of(self)?;
                let item = u32::from(self.lookup.item(line.get("from").trim_start_matches("item:")));
                let lost = self.lost(f, line);
                self.put(USE_ITEM, &[holder]);
                self.hp_down(id, lost);
                self.put(SET_MESSAGE, &[SET_HURT_BY_HOLDER_ITEM, id, holder, item]);
                Ok(true)
            }
            ("heal", _) if from == "moveaquaring" => {
                let (f, id) = me(self)?;
                self.heal_with(f, id, line, SET_AQUA_RING_HEAL)
            }
            ("heal", _) if from == "grassyterrain" || from == "movegrassyterrain" => {
                let (f, id) = me(self)?;
                self.heal_with(f, id, line, our_set("healed_by_terrain"))
            }
            // --- items and abilities going off
            ("activate", _) if line.has("weaken") && !line.get("item").is_empty() => {
                // a type-resist berry (Chilan, Wacan …): 42 · "The ITEM weakened the damage to X!"
                let id = me(self)?.1;
                let item = u32::from(self.lookup.item(line.get("item")));
                self.put(USE_ITEM, &[id]);
                self.put(SET_MESSAGE, &[SET_WEAKENED_DAMAGE, id, item]);
                Ok(true)
            }
            ("activate", _) if line.get("item") == "Custap Berry" => {
                let id = me(self)?.1;
                let item = u32::from(self.lookup.item("Custap Berry"));
                self.put(USE_ITEM, &[id]);
                self.put(SET_MESSAGE, &[SET_MOVED_FIRST_ITEM, id, item]);
                Ok(true)
            }
            ("activate", _) if line.get("ability") == "Forewarn" => {
                let id = me(self)?.1;
                let foe = of(self)?;
                let m = u32::from(self.lookup.move_id(line.get("move")));
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[id]);
                self.put(SET_MESSAGE, &[SET_ALERTED, foe, m]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                Ok(true)
            }
            ("itemstart", _) if from == "abilitypickup" => {
                let id = me(self)?.1;
                let item = u32::from(self.lookup.item(line.get("item")));
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[id]);
                self.put(SET_ITEM, &[id, item]);
                self.put(SET_MESSAGE, &[SET_FOUND, id, item]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                Ok(true)
            }
            ("itemstart", _)
                if (from == "abilitymagician" || from == "abilitypickpocket")
                    && !line.get("source").is_empty() =>
            {
                let id = me(self)?.1;
                let source = self.ident(self.find(line.get("source"))?);
                let item = u32::from(self.lookup.item(line.get("item")));
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[id]);
                self.put(SET_MESSAGE, &[SET_STOLE_IT, id, source, item]);
                self.put(SET_ITEM, &[id, item]);
                self.put(SET_ITEM, &[source, 0]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                Ok(true)
            }
            ("block", _) if from.starts_with("ability") => {
                // a veil ability protecting a Pokémon (Sweet Veil, Aroma Veil, Flower Veil …): the
                // holder's banner (of, else the Pokémon itself) and the veil's text
                let id = me(self)?.1;
                let holder = of(self).unwrap_or(id);
                let text = match from.as_str() {
                    "abilitysweetveil" => our_set("sweet_veil"),
                    "abilityaromaveil" => our_set("aroma_veil"),
                    "abilityflowerveil" => our_set("flower_veil"),
                    _ => SET_NO_AFFECT,
                };
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[holder]);
                self.put(SET_MESSAGE, &[text, id]);
                self.put(ABILITY_POPUP_OUT, &[holder]);
                Ok(true)
            }
            ("start", "mimic") => {
                let id = me(self)?.1;
                let learned =
                    if line.get("newmove").is_empty() { line.get("name") } else { line.get("newmove") };
                let m = u32::from(self.lookup.move_id(learned));
                self.put(SET_MESSAGE, &[SET_LEARNED, id, m]);
                Ok(true)
            }
            ("clearboosts", _) if from == "moveclearsmog" => {
                let id = me(self)?.1;
                self.put(r3id::STAT_STAGE_RESET, &[id]);
                self.say(id, SET_CHANGES_REMOVED)
            }
            ("activate", "beatup") => Ok(true), // each hit is its own animation and damage
            ("itemstart", _) if from == "itemstickybarb" => {
                // the barb moves over to the one that touched its holder
                let id = me(self)?.1;
                let item = u32::from(self.lookup.item("Sticky Barb"));
                self.put(SET_ITEM, &[id, item]);
                Ok(true)
            }
            ("fieldactivate", "fairylock") => self.std(our_std("fairy_lock")),
            ("start", _) if line.get("ability") == "Zen Mode" => {
                let id = me(self)?.1;
                self.close_banner();
                self.put(ABILITY_POPUP_IN, &[id]);
                self.put(MESSAGE_STANDARD, &[STD_ZEN_MODE]);
                self.put(ABILITY_POPUP_OUT, &[id]);
                Ok(true)
            }
            ("end", _) if line.get("ability") == "Zen Mode" => self.std(STD_ZEN_MODE + 1),
            ("prepare", "geomancy") => self.say(me(self)?.1, our_set("absorbing_power")),
            _ => Ok(false),
        }
    }

    /// A set message about one Pokémon.
    fn say(&mut self, id: u32, text: u32) -> Result<bool> {
        self.put(SET_MESSAGE, &[text, id]);
        Ok(true)
    }

    fn std(&mut self, text: u32) -> Result<bool> {
        self.put(MESSAGE_STANDARD, &[text]);
        Ok(true)
    }

    /// The Pokémon's ability banner round a set message about it.
    fn banner_say(&mut self, id: u32, text: u32) -> Result<bool> {
        self.close_banner();
        self.put(ABILITY_POPUP_IN, &[id]);
        self.put(SET_MESSAGE, &[text, id]);
        self.put(ABILITY_POPUP_OUT, &[id]);
        Ok(true)
    }

    /// Couldn't move: its text, then `19` (ID, 0) as every can't-move.
    fn cant(&mut self, id: u32, text: u32) -> Result<bool> {
        self.put(SET_MESSAGE, &[text, id]);
        self.put(SET_CONTINUATION_FLAG, &[id, 0]);
        Ok(true)
    }

    /// The HP a damage line took (followed: the translator's HP is the line's).
    fn lost(&mut self, f: Found, line: &Line) -> u32 {
        (-self.set_hp(f, line.get("health"))).max(0) as u32
    }

    fn hp_down(&mut self, id: u32, lost: u32) {
        if lost > 0 {
            self.put(SUBTRACT_HP, &[id, lost]);
            self.put(SIMPLE_HP, &[id]);
        }
    }

    /// A heal with its own text: the healing animation, the HP, the bar, the text.
    fn heal_with(&mut self, f: Found, id: u32, line: &Line, text: u32) -> Result<bool> {
        let gained = self.set_hp(f, line.get("health")).max(0) as u32;
        let pos = self.pos_of(f);
        if gained > 0 {
            self.put(ANIM_BY_POS, &[pos, ANIM_HEAL]);
            self.put(ADD_HP, &[id, gained]);
            self.put(SIMPLE_HP, &[id]);
        }
        self.put(SET_MESSAGE, &[text, id]);
        Ok(true)
    }

    /// `replace`: an Illusion breaks. The real Pokémon (the line's name) is at that place now:
    /// `4B IllusionBreak` (ID) shows it, then "X's illusion wore off!" (set 478). If the
    /// translator had taken the disguise for the real thing (its switch line named the
    /// disguise), the real one takes the place over.
    fn illusion_over(&mut self, line: &Line) -> Result<()> {
        let pi = self.player_index(line.get("player"))?;
        let epos: u32 = line.get("position").parse().unwrap_or(1);
        let index = self.players[pi]
            .mons
            .iter()
            .position(|m| m.name == line.get("name"))
            .with_context(|| format!("no Pokémon {:?}", line.get("name")))?;
        self.set_hp((pi, index, Some(epos)), line.get("health"));
        self.players[pi].mons[index].disguised_as.clear();
        self.players[pi].active.insert(epos, index);
        let id = self.players[pi].mons[index].ident;
        self.put(ILLUSION_BREAK, &[id]);
        self.put(SET_MESSAGE, &[SET_ILLUSION_OVER, id]);
        Ok(())
    }

    /// For a switch line whose health doesn't fit the Pokémon it names: an Illusion (Zorua,
    /// Zoroark) disguised as that one. Returns the real Pokémon's index when one of the player's
    /// benched, able Pokémon with Illusion has the line's maximum HP (battler's private line has
    /// the real Pokémon's HP under the disguise's name).
    pub(super) fn illusion_behind(&self, pi: usize, named: usize, health: &str) -> Option<usize> {
        let max: u32 = health
            .split('/')
            .nth(1)?
            .chars()
            .take_while(char::is_ascii_digit)
            .collect::<String>()
            .parse()
            .ok()?;
        let p = &self.players[pi];
        let shown = &p.mons[named];
        if shown.max_hp == 0 || shown.max_hp == max {
            return None;
        }
        let illusion = self.lookup.ability("Illusion");
        // Rust note: `(0..n).find(|&k| …)` walks the indexes and stops at the first that fits.
        (0..p.mons.len()).find(|&k| {
            let m = &p.mons[k];
            let has = self
                .lookup
                .form_data
                .get(&(m.species, m.form))
                .is_none_or(|d| d.abilities.is_empty() || d.abilities.contains(&illusion));
            k != named && m.max_hp == max && m.hp > 0 && has && !p.active.values().any(|&a| a == k)
        })
    }
}
