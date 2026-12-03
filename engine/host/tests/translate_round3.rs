//! The translator, round 3: volatile conditions, two-turn moves, recharging, Substitute, side
//! conditions, level-ups (docs/BATTLE_ENGINE.md "Round 3").
//!
//! The log lines are battler's own (from runs of its play example with these moves); the
//! expected commands are what the game's own server sent for the same moves, captured with
//! tools/engine/capture.py on 2026-11-29 (a Snorlax / Gyarados of the dev save, the moves
//! written into the battle, against a wild Audino Lv. 100 using Tackle).

use std::sync::Arc;

use duo_engine_host::lookup::Lookup;
use duo_engine_host::scq::{Command, id::*};
use duo_engine_host::translate::*;

const ME: u32 = 0;
const FOE: u32 = 12;
const TACKLE: u32 = 33;
const FLY: u32 = 19;
const SOLAR_BEAM: u32 = 76;
const HYPER_BEAM: u32 = 63;
const TAUNT: u32 = 269;
const SUBSTITUTE: u32 = 164;
const SPIKES: u32 = 191;

fn c(id: u16, args: &[u32]) -> Command {
    (id, args.to_vec())
}

fn lines(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

/// Our Snorlax (Normal) against a wild Audino, both already out.
fn battle(moves: &[u16]) -> Translator {
    let mut l = Lookup::default();
    for (name, id, typ) in [
        ("Tackle", 33, None),
        ("Fly", 19, Some(2)),
        ("Dig", 91, Some(4)),
        ("Solar Beam", 76, Some(11)),
        ("Hyper Beam", 63, None),
        ("Taunt", 269, Some(16)),
        ("Disable", 50, None),
        ("Substitute", 164, None),
        ("Spikes", 191, Some(4)),
        ("Trick", 271, Some(13)),
        ("Knock Off", 282, Some(16)),
        ("Transform", 144, None),
        ("Skill Swap", 285, Some(13)),
        ("Soak", 487, Some(10)),
        ("Entrainment", 494, None),
        ("Perish Song", 195, None),
        ("Rest", 156, Some(13)),
        ("Focus Energy", 116, None),
        ("Endure", 203, None),
        ("Fissure", 90, Some(4)),
    ] {
        l.add_move(name, id, typ);
    }
    l.add_ability("Thick Fat", 47);
    l.add_ability("Intimidate", 22);
    l.add_item("Oran Berry", 155);
    l.add_item("Leftovers", 234);
    let me = Player::new("me", 0, 0, vec![Mon::new("Snorlax", ME, moves)], vec![0], false);
    let foe = Player::new("foe", 1, 1, vec![Mon::new("Audino", FOE, &[33])], vec![1], true);
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "appear|player:foe|position:1|name:Audino|health:400/400|species:Audino|level:100|gender:M",
            "switch|player:me|position:1|name:Snorlax|health:460/460|species:Snorlax|level:100|gender:M",
            "turn|turn:1",
        ]),
        false,
    );
    t
}

#[test]
fn taunt_and_disable_set_their_conditions() {
    // captured: Taunt = 0F (ID, 11, 26) + set 568; Disable = 0F (ID, 13, 2 | 4 << 3 | Tackle << 9)
    // + set 592 (ID, move); worn off: set 574 (the cure 11 is ours: the engine decides when)
    let mut t = battle(&[269, 227, 50, 164]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Taunt|target:Audino,foe,1",
            "start|mon:Audino,foe,1|move:Taunt",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[ME, 0, 1]),
            c(MOVE_USED, &[ME, 0]),
            c(MOVE_MESSAGE, &[ME, TAUNT]),
            c(MOVE_ANIM, &[0, 1, TAUNT, 0]),
            c(SET_MOVE_CONDITION, &[FOE, 11, 26]),
            c(SET_MESSAGE, &[568, FOE]),
            c(UPDATE_USED_MOVE, &[ME, 1, 1, 16, TAUNT, TAUNT]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Disable|target:Audino,foe,1",
            "start|mon:Audino,foe,1|move:Disable|disabledmove:Tackle",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(SET_MOVE_CONDITION, &[FOE, 13, 16930])));
    assert!(out.commands.contains(&c(SET_MESSAGE, &[592, FOE, TACKLE])));
    let out = t.translate(&lines(&["residual", "end|mon:Audino,foe,1|move:Taunt", "turn|turn:3"]), true);
    assert!(out.commands.contains(&c(SET_MESSAGE, &[574, FOE])));
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
}

#[test]
fn substitute_costs_hp_and_shows_the_doll() {
    // captured: 04 06 59, 01 (ID, 115), 41, 27 CreateSubstitute (ID, 115), 51 SubstituteCreate,
    // set 785, 18, 19: no 30 (battler writes the start before the cost)
    let mut t = battle(&[164]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Substitute|target:Snorlax,me,1",
            "start|mon:Snorlax,me,1|move:Substitute",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:345/460",
            "damage|mon:Snorlax,me,1|health:75/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[ME, 0, 1]),
            c(MOVE_USED, &[ME, 0]),
            c(MOVE_MESSAGE, &[ME, SUBSTITUTE]),
            c(SUBTRACT_HP, &[ME, 115]),
            c(SIMPLE_HP, &[ME]),
            c(0x27, &[ME, 115]),
            c(0x51, &[ME]),
            c(SET_MESSAGE, &[785, ME]),
            c(UPDATE_USED_MOVE, &[ME, 0, 1, 0, SUBSTITUTE, SUBSTITUTE]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
}

#[test]
fn fly_hides_then_strikes_without_pp() {
    // captured turn 1: 04 06 59, 19 (ID, 3), set 529, 30 (0, 1, Fly, 0), 31 Hide (ID, 1),
    // 0F (ID, 26, 2 turns | Fly << 9 = 9746), 18, 19 (ID, 0)
    let mut t = battle(&[19, 91, 76, 63]);
    let out = t.translate(
        &lines(&["move|mon:Snorlax,me,1|name:Fly|noanim", "prepare|mon:Snorlax,me,1|move:Fly"]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[ME, 0, 1]),
            c(MOVE_USED, &[ME, 0]),
            c(MOVE_MESSAGE, &[ME, FLY]),
            c(SET_CONTINUATION_FLAG, &[ME, 3]),
            c(SET_MESSAGE, &[529, ME]),
            c(MOVE_ANIM, &[0, 1, FLY, 0]),
            c(0x31, &[ME, 1]),
            c(SET_MOVE_CONDITION, &[ME, 26, 9746]),
            c(UPDATE_USED_MOVE, &[ME, 6, 1, 2, FLY, FLY]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
    // turn 2 (captured with Dig hitting): 59, 11 (ID, 26), 1A (ID, flag), 30 (…, variant 1), the
    // damage, 31 (ID, 0), 19 (ID, 0); no PP, no 18
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Fly|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:329/400",
            "damage|mon:Audino,foe,1|health:83/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(MOVE_MESSAGE, &[ME, FLY]),
            c(CURE_MOVE_CONDITION, &[ME, 26]),
            c(0x1A, &[ME, 3]),
            c(MOVE_ANIM, &[0, 1, FLY, 1]),
            c(SUBTRACT_HP, &[FOE, 71]),
            c(MOVE_DAMAGE_PLURAL, &[1, 1, FLY, FOE]),
            c(ADD_MOVE_DAMAGE, &[FOE, ME, 0, 2, FLY, 71]),
            c(0x31, &[ME, 0]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
    // Solar Beam doesn't hide and has no turn flag (captured), its second turn still ends 31 (ID, 0)
    let out = t.translate(
        &lines(&["move|mon:Snorlax,me,1|name:Solar Beam|noanim", "prepare|mon:Snorlax,me,1|move:Solar Beam"]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [
            c(SET_MESSAGE, &[553, ME]),
            c(MOVE_ANIM, &[0, 1, SOLAR_BEAM, 0]),
            c(SET_MOVE_CONDITION, &[ME, 26, 38930])
        ]
    );
}

#[test]
fn hyper_beam_then_must_recharge() {
    // captured: after the damage 19 (ID, 12); the next turn 1A (ID, 12) and set 848
    let mut t = battle(&[19, 91, 76, 63]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Hyper Beam|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:267/400",
            "damage|mon:Audino,foe,1|health:67/100",
            "activate|mon:Snorlax,me,1|condition:Must Recharge",
        ]),
        true,
    );
    let n = out.commands.len();
    assert_eq!(
        out.commands[n - 3..],
        [
            c(SET_CONTINUATION_FLAG, &[ME, 12]),
            c(UPDATE_USED_MOVE, &[ME, 1, 1, 0, HYPER_BEAM, HYPER_BEAM]),
            c(SET_CONTINUATION_FLAG, &[ME, 0])
        ]
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let out = t.translate(&lines(&["cant|mon:Snorlax,me,1|from:Must Recharge"]), true);
    assert_eq!(out.commands, vec![c(0x1A, &[ME, 12]), c(SET_MESSAGE, &[848, ME])]);
}

#[test]
fn spikes_name_the_side_they_land_on() {
    // captured: the foe side's spikes = std 148 with side 1 (the client words it "the foe's team")
    let mut t = battle(&[191]);
    let out = t.translate(
        &lines(&["move|mon:Snorlax,me,1|name:Spikes", "sidestart|side:1|move:Spikes|count:1"]),
        true,
    );
    assert!(out.commands.contains(&c(MOVE_ANIM, &[0, 6, SPIKES, 0])));
    assert!(out.commands.contains(&c(MESSAGE_STANDARD, &[148, 1])));
}

#[test]
fn level_ups_are_the_clients_own() {
    // captured: Lv. 50 → 54 in one gain = 5A 42 · 3E · 45 and nothing else; battler's
    // `sethp` + `levelup` lines between write nothing
    let mut t = battle(&[33]);
    let out = t.translate(
        &lines(&[
            "exp|mon:Snorlax,me,1|exp:205",
            "split|side:0",
            "sethp|mon:Snorlax,me,1|health:464/464",
            "sethp|mon:Snorlax,me,1|health:100/100",
            "levelup|mon:Snorlax,me,1|level:51|hp:464|atk:1|def:1|spa:1|spd:1|spe:1",
            "split|side:0",
            "sethp|mon:Snorlax,me,1|health:468/468",
            "sethp|mon:Snorlax,me,1|health:100/100",
            "levelup|mon:Snorlax,me,1|level:52|hp:468|atk:1|def:1|spa:1|spd:1|spe:1",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(MESSAGE_STANDARD, &[STD_EXP, ME, 205]),
            c(ACT_3E, &[ME, 0, 0, 0, 0, 0, 0]),
            c(EXPERIENCE, &[ME, 205])
        ]
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
}

#[test]
fn a_hit_after_a_level_up_takes_the_hp_the_client_has() {
    // Gen 5: the client's own level-up raises the HP by what the maximum rose (4/24 -> 6/26),
    // battler keeps the share (4/26); here 4/460 -> 6/462. A knock-out must take all 6 the client has,
    // else the game shows "fainted" with 2 HP left (Engine 13, Hugh's second battle)
    let mut t = battle(&[33]);
    // (Snorlax comes in at 460/460: a hit leaves it 4)
    t.translate(
        &lines(&[
            "split|side:0",
            "sethp|mon:Snorlax,me,1|health:4/460",
            "sethp|mon:Snorlax,me,1|health:1/100",
        ]),
        true,
    );
    t.translate(
        &lines(&[
            "exp|mon:Snorlax,me,1|exp:97",
            "split|side:0",
            "sethp|mon:Snorlax,me,1|health:4/462",
            "sethp|mon:Snorlax,me,1|health:1/100",
            "levelup|mon:Snorlax,me,1|level:8|hp:462|atk:1|def:1|spa:1|spd:1|spe:1",
        ]),
        true,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:0",
            "damage|mon:Snorlax,me,1|health:0",
            "faint|mon:Snorlax,me,1",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(SUBTRACT_HP, &[ME, 6])), "{:?}", out.commands);
}

#[test]
fn trick_knock_off_and_transform() {
    let mut t = battle(&[271, 282, 168, 144]);
    // captured: Trick = 30, set 682 (user), set 685 (target, Oran), set 685 (user, Leftovers),
    // 1E (user, Leftovers), 1E (target, Oran)
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Trick|target:Audino,foe,1",
            "itemend|mon:Audino,foe,1|item:Leftovers|from:move:Trick|of:Snorlax,me,1",
            "itemend|mon:Snorlax,me,1|item:Oran Berry|from:move:Trick",
            "itemstart|mon:Snorlax,me,1|item:Leftovers|source:Audino,foe,1|from:move:Trick",
            "itemstart|mon:Audino,foe,1|item:Oran Berry|source:Snorlax,me,1|from:move:Trick|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..9],
        [
            c(MOVE_ANIM, &[0, 1, 271, 0]),
            c(SET_MESSAGE, &[682, ME]),
            c(SET_MESSAGE, &[685, FOE, 155]),
            c(SET_MESSAGE, &[685, ME, 234]),
            c(SET_ITEM, &[ME, 234]),
            c(SET_ITEM, &[FOE, 155]),
        ]
    );
    assert!(out.items_used.is_empty(), "taken by a move: Gen 5 gives it back");
    // captured: Knock Off = the damage, set 1050 (user, target, item), 19 (target, 15), 1E (target, 0)
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Knock Off|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:333/400",
            "damage|mon:Audino,foe,1|health:84/100",
            "itemend|mon:Audino,foe,1|item:Oran Berry|from:move:Knock Off|of:Snorlax,me,1",
        ]),
        true,
    );
    let n = out.commands.len();
    assert_eq!(
        out.commands[n - 5..n - 2],
        [c(SET_MESSAGE, &[1050, ME, FOE, 155]), c(SET_CONTINUATION_FLAG, &[FOE, 15]), c(SET_ITEM, &[FOE, 0])]
    );
    // captured: Transform = 30, 53 (ID, target), set 644 (ID, target); then its moves are the target's
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Transform|target:Audino,foe,1",
            "transform|mon:Snorlax,me,1|into:Audino,foe,1|species:Audino",
        ]),
        true,
    );
    assert_eq!(out.commands[4..6], [c(0x53, &[ME, FOE]), c(SET_MESSAGE, &[644, ME, FOE])]);
    let out = t.translate(&lines(&["move|mon:Snorlax,me,1|name:Tackle|target:Audino,foe,1"]), true);
    assert_eq!(out.commands[0], c(SUBTRACT_PP, &[ME, 0, 1]), "Tackle is the Audino's first move");
}

#[test]
fn skill_swap_entrainment_and_soak() {
    let mut t = battle(&[285, 494, 487]);
    // captured: 4A SwapAbility (user, target, the user's new, the target's new) · set 508 (user)
    // · 58 (user) · 58 (target); the new Intimidate's banner follows as its own lines
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Skill Swap|target:Audino,foe,1",
            "activate|mon:Audino,foe,1|move:Skill Swap|of:Snorlax,me,1",
            "abilityend|mon:Snorlax,me,1|ability:Thick Fat|from:move:Skill Swap",
            "abilitystart|mon:Snorlax,me,1|ability:Intimidate|source:Audino,foe,1|from:move:Skill Swap",
            "abilityend|mon:Audino,foe,1|ability:Intimidate|from:move:Skill Swap|of:Snorlax,me,1",
            "abilitystart|mon:Audino,foe,1|ability:Thick Fat|source:Snorlax,me,1|from:move:Skill Swap|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..8],
        [
            c(MOVE_ANIM, &[0, 1, 285, 0]),
            c(0x4A, &[ME, FOE, 22, 47]),
            c(SET_MESSAGE, &[508, ME]),
            c(ABILITY_POPUP_OUT, &[ME]),
            c(ABILITY_POPUP_OUT, &[FOE]),
        ]
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    // captured (the wild one's Entrainment on us): 49 (ID, ability) · set 405 (ID, ability) · 1D · 58
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Entrainment|target:Audino,foe,1",
            "abilityend|mon:Audino,foe,1|ability:Thick Fat|from:move:Entrainment|of:Snorlax,me,1",
            "abilitystart|mon:Audino,foe,1|ability:Intimidate|from:move:Entrainment|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[4..8],
        [
            c(0x49, &[FOE, 22]),
            c(SET_MESSAGE, &[405, FOE, 22]),
            c(CHANGE_ABILITY, &[FOE, 22]),
            c(ABILITY_POPUP_OUT, &[FOE])
        ]
    );
    // captured: Soak = 16 ChangeType (ID, Water | Water << 8 = 2570) · set 896 (ID, Water)
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Soak|target:Audino,foe,1",
            "typechange|mon:Audino,foe,1|types:Water|from:move:Soak|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(out.commands[4..6], [c(CHANGE_TYPE, &[FOE, 2570]), c(SET_MESSAGE, &[896, FOE, 10])]);
}

#[test]
fn rest_and_perish_song() {
    let mut t = battle(&[195, 156]);
    // captured: Perish Song = 30 (…, 6, …), 0F (ID, 20, …) for each, std 119; set 860 (ID, n)
    // at the turn's end
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Perish Song|spread:Snorlax,me,1;Audino,foe,1",
            "fieldactivate|move:Perish Song",
            "residual",
            "start|mon:Audino,foe,1|move:Perish Song|perish:3",
            "start|mon:Snorlax,me,1|move:Perish Song|perish:3",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(MESSAGE_STANDARD, &[119])));
    assert!(out.commands.contains(&c(SET_MOVE_CONDITION, &[FOE, 20, 26])));
    assert!(out.commands.contains(&c(SET_MESSAGE, &[860, FOE, 3])));
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    // captured: Rest = 30 at the user, 0F (ID, 2, 26), 35 (ID, 2), 4D 598, set 638, 4D 611,
    // 02, 41 (no "HP was restored")
    t.translate(
        &lines(&[
            "split|side:0",
            "damage|mon:Snorlax,me,1|from:Recoil|health:130/460",
            "damage|mon:Snorlax,me,1|health:28/100",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Rest|target:Snorlax,me,1",
            "status|mon:Snorlax,me,1|status:Sleep",
            "split|side:0",
            "heal|mon:Snorlax,me,1|health:460/460",
            "heal|mon:Snorlax,me,1|health:100/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..12],
        [
            c(MOVE_ANIM, &[0, 0, 156, 0]),
            c(SET_MOVE_CONDITION, &[ME, 2, 26]),
            c(STATUS_ICON, &[ME, 2]),
            c(ANIM_BY_POS, &[0, 598]),
            c(SET_MESSAGE, &[638, ME]),
            c(ANIM_BY_POS, &[0, 611]),
            c(ADD_HP, &[ME, 330]),
            c(SIMPLE_HP, &[ME]),
            c(UPDATE_USED_MOVE, &[ME, 0, 1, 13, 156, 156]),
        ]
    );
}

#[test]
fn focus_energy_and_endure() {
    let mut t = battle(&[116, 203]);
    // captured: Focus Energy = 30 at the user, 19 (ID, 9), set 1041
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Focus Energy|target:Snorlax,me,1",
            "start|mon:Snorlax,me,1|move:Focus Energy",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(MOVE_ANIM, &[0, 0, 116, 0]), c(SET_CONTINUATION_FLAG, &[ME, 9]), c(SET_MESSAGE, &[1041, ME])]
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    // captured: the hit's damage first, then "endured the hit!" (set 514)
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax,me,1",
            "activate|mon:Snorlax,me,1|move:Endure",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:1/460",
            "damage|mon:Snorlax,me,1|health:1/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands[4..8],
        [
            c(SUBTRACT_HP, &[ME, 459]),
            c(MOVE_DAMAGE_PLURAL, &[1, 1, TACKLE, ME]),
            c(ADD_MOVE_DAMAGE, &[ME, FOE, 1, 0, TACKLE, 459]),
            c(SET_MESSAGE, &[514, ME]),
        ]
    );
}

#[test]
fn a_one_hit_ko() {
    // captured (the Audino's Fissure): 30, 03 HPZero, 32 MoveDamage (ID, 1, move), 34 OHKOMove,
    // 2D (…, the HP it had), then the faint; no std 97 (the client says it)
    let mut t = battle(&[33]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Fissure|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:0",
            "damage|mon:Snorlax,me,1|health:0",
            "ohko|mon:Snorlax,me,1",
            "faint|mon:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..10],
        [
            c(MOVE_ANIM, &[1, 0, 90, 0]),
            c(0x03, &[ME]),
            c(0x32, &[ME, 1, 90]),
            c(OHKO_MOVE, &[ME]),
            c(ADD_MOVE_DAMAGE, &[ME, FOE, 1, 4, 90, 460]),
            c(SET_MESSAGE, &[0, ME]),
            c(FAINT, &[ME]),
        ]
    );
}
