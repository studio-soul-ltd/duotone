//! The translator, round 4: the cases that still showed generically before the first Gym
//! (docs/BATTLE_ENGINE.md "Round 4"; engine/host/src/translate/round4.rs).
//!
//! The log lines are battler's own (from runs of its play example with these moves, abilities
//! and items); the expected commands are what the game's own server sent for the same thing,
//! captured with tools/engine/capture.py on 2026-11-29 (the dev save's lead made a Snorlax Lv.
//! 100 with tools/engine/party_ram.py, its ability / item set before the battle, the moves
//! written into the battle, against a wild Audino Lv. 100 using Tackle).

use std::sync::Arc;

use duo_engine_host::lookup::Lookup;
use duo_engine_host::scq::{self, Command, id::*};
use duo_engine_host::translate::*;

const ME: u32 = 0;
const FOE: u32 = 12;
const TACKLE: u32 = 33;

fn c(id: u16, args: &[u32]) -> Command {
    (id, args.to_vec())
}

fn lines(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

/// Our Snorlax against a wild Audino, both already out (ours at battle position 0, the foe at 1).
fn battle(moves: &[u16]) -> Translator {
    let mut l = Lookup::default();
    for (name, id, typ) in [
        ("Tackle", 33, None),
        ("Harden", 106, None),
        ("Growl", 45, None),
        ("Mist", 54, Some(14)),
        ("Imprison", 286, Some(13)),
        ("Struggle", 165, None),
        ("Ember", 52, Some(9)),
        ("Magnet Rise", 393, Some(12)),
        ("Feint", 364, None),
        ("Protect", 182, None),
        ("Ingrain", 275, Some(11)),
        ("Wrap", 35, None),
        ("Bind", 20, None),
        ("Fire Spin", 83, Some(9)),
        ("Sand Tomb", 328, Some(4)),
        ("Encore", 227, None),
        ("Charge", 268, Some(12)),
        ("Thunderbolt", 85, Some(12)),
        ("Haze", 114, Some(14)),
        ("Double Kick", 24, Some(1)),
        ("Bide", 117, None),
        ("Yawn", 281, None),
        ("Substitute", 164, None),
        ("Spite", 180, Some(7)),
        ("Psych Up", 244, None),
        ("Heart Swap", 391, Some(13)),
        ("Power Swap", 384, Some(13)),
        ("Guard Swap", 385, Some(13)),
        ("Trick Room", 433, Some(13)),
        ("Gravity", 356, Some(13)),
        ("Wonder Room", 472, Some(13)),
        ("Magic Room", 478, Some(13)),
        ("Baton Pass", 226, None),
        ("Wish", 273, None),
        ("Future Sight", 248, Some(13)),
        ("Doom Desire", 353, Some(8)),
        ("Thief", 168, Some(16)),
        ("Sunny Day", 241, Some(9)),
        ("Rain Dance", 240, Some(10)),
        ("Bug Bite", 450, Some(6)),
        ("Mean Look", 212, Some(7)),
        ("Destiny Bond", 194, Some(7)),
        ("Bite", 44, Some(16)),
        ("Leer", 43, None),
        ("Water Gun", 55, Some(10)),
        ("Arm Thrust", 292, Some(1)),
    ] {
        l.add_move(name, id, typ);
    }
    l.add_ability("Iron Barbs", 160);
    l.add_ability("Mummy", 152);
    l.add_ability("Healer", 131);
    l.add_ability("Flash Fire", 18);
    l.add_item("Black Sludge", 281);
    l.add_item("Quick Claw", 217);
    l.add_item("White Herb", 214);
    l.add_item("Oran Berry", 155);
    l.add_item("Sitrus Berry", 158);
    l.add_item("Shell Bell", 253);
    l.add_item("Air Balloon", 541);
    l.add_item("Absorb Bulb", 545);
    l.add_item("Toxic Orb", 272);
    l.add_item("Focus Sash", 275);
    l.add_ability("Big Pecks", 145);
    l.add_ability("Effect Spore", 27);
    l.add_ability("Trace", 36);
    l.add_ability("Drought", 70);
    l.add_species("Castform", 351, 0);
    l.add_species("Castform-Sunny", 351, 1);
    l.add_species("Castform-Rainy", 351, 2);
    let me = Player::new(
        "me",
        0,
        0,
        vec![Mon::new("Snorlax", ME, moves), Mon::new("Snorlax 2", ME + 1, &[106, 33])],
        vec![0],
        false,
    );
    let foe = Player::new("foe", 1, 1, vec![Mon::new("Audino", FOE, &[33])], vec![1], true);
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "appear|player:foe|position:1|name:Audino|health:347/347|species:Audino|level:100|gender:F",
            "switch|player:me|position:1|name:Snorlax|health:461/461|species:Snorlax|level:100|gender:M",
            "turn|turn:1",
        ]),
        false,
    );
    t
}

/// The foe's Tackle on our Snorlax, as the capture's every turn began (04 06 59 30 01 33 2D …).
fn foe_tackle(damage: u32) -> Vec<Command> {
    vec![
        c(SUBTRACT_PP, &[FOE, 0, 1]),
        c(MOVE_USED, &[FOE, 0]),
        c(MOVE_MESSAGE, &[FOE, TACKLE]),
        c(MOVE_ANIM, &[1, 0, TACKLE, 0]),
        c(SUBTRACT_HP, &[ME, damage]),
        c(MOVE_DAMAGE_PLURAL, &[1, 1, TACKLE, ME]),
        c(ADD_MOVE_DAMAGE, &[ME, FOE, 1, 0, TACKLE, damage]),
    ]
}

fn assert_clean(out: &Output) {
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
}

#[test]
fn iron_barbs_hurts_the_attacker_under_the_holders_banner() {
    // captured: … 2D · 57 (holder) · 01 (attacker, 43) · 41 · set 430 "was hurt!" · 58 · 18 · 19
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:428/461",
            "damage|mon:Snorlax,me,1|health:93/100",
            "split|side:1",
            "damage|mon:Audino,foe,1|from:ability:Iron Barbs|of:Snorlax,me,1|health:304/347",
            "damage|mon:Audino,foe,1|from:ability:Iron Barbs|of:Snorlax,me,1|health:88/100",
        ]),
        true,
    );
    let mut want = foe_tackle(33);
    want.extend([
        c(ABILITY_POPUP_IN, &[ME]),
        c(SUBTRACT_HP, &[FOE, 43]),
        c(SIMPLE_HP, &[FOE]),
        c(SET_MESSAGE, &[430, FOE]),
        c(ABILITY_POPUP_OUT, &[ME]),
        c(UPDATE_USED_MOVE, &[FOE, 0, 1, 0, TACKLE, TACKLE]),
        c(SET_CONTINUATION_FLAG, &[FOE, 0]),
    ]);
    assert_eq!(out.commands, want);
    assert_clean(&out);
}

#[test]
fn mummy_spreads_to_the_attacker() {
    // captured: 57 (holder) · 49 ChangeAbilityAct (attacker, Mummy) · set 463 (attacker, Mummy) ·
    // 1D (attacker, Mummy) · 58 (attacker) · 58 (holder)
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:428/461",
            "damage|mon:Snorlax,me,1|health:93/100",
            "abilityend|mon:Audino,foe,1|ability:Healer|from:ability:Mummy|of:Snorlax,me,1",
            "abilitystart|mon:Audino,foe,1|ability:Mummy|from:ability:Mummy|of:Snorlax,me,1",
        ]),
        true,
    );
    let mut want = foe_tackle(33);
    want.extend([
        c(ABILITY_POPUP_IN, &[ME]),
        c(0x49, &[FOE, 152]),
        c(SET_MESSAGE, &[463, FOE, 152]),
        c(CHANGE_ABILITY, &[FOE, 152]),
        c(ABILITY_POPUP_OUT, &[FOE]),
        c(ABILITY_POPUP_OUT, &[ME]),
        c(UPDATE_USED_MOVE, &[FOE, 0, 1, 0, TACKLE, TACKLE]),
        c(SET_CONTINUATION_FLAG, &[FOE, 0]),
    ]);
    assert_eq!(out.commands, want);
    assert_clean(&out);
}

#[test]
fn black_sludge_hurts_a_holder_that_isnt_poison() {
    // captured at the turn's end: 4D (0, 607) · 01 (ID, 57) · 41 · set 1038 (ID, item)
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "residual",
            "split|side:0",
            "damage|mon:Snorlax,me,1|from:item:Black Sludge|health:404/461",
            "damage|mon:Snorlax,me,1|from:item:Black Sludge|health:88/100",
            "turn|turn:2",
        ]),
        true,
    );
    assert_eq!(
        out.commands[1..5],
        [
            c(ANIM_BY_POS, &[0, 607]),
            c(SUBTRACT_HP, &[ME, 57]),
            c(SIMPLE_HP, &[ME]),
            c(SET_MESSAGE, &[1038, ME, 281])
        ]
    );
    assert_clean(&out);
}

#[test]
fn quick_claw_says_so_before_the_move() {
    // captured: 42 UseItem (ID) · set 1025 (ID, item) · then the move as usual
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "activate|mon:Snorlax,me,1|item:Quick Claw",
            "move|mon:Snorlax,me,1|name:Harden|target:Snorlax,me,1",
            "boost|mon:Snorlax,me,1|stat:def|by:1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[..3],
        [c(USE_ITEM, &[ME]), c(SET_MESSAGE, &[1025, ME, 217]), c(SUBTRACT_PP, &[ME, 0, 1])]
    );
    assert_clean(&out);
}

#[test]
fn mist_stops_a_stat_drop_without_but_it_failed() {
    // captured: 04 06 59 (Growl) · set 842 (the protected one) · 18 with 0 · 19: no 30, no std 71
    let mut t = battle(&[54, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Growl|noanim",
            "activate|mon:Snorlax,me,1|move:Mist",
            "fail|mon:Audino,foe,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[FOE, 0, 1]),
            c(MOVE_USED, &[FOE, 0]),
            c(MOVE_MESSAGE, &[FOE, 45]),
            c(SET_MESSAGE, &[842, ME]),
            c(UPDATE_USED_MOVE, &[FOE, 6, 0, 0, 45, 45]),
            c(SET_CONTINUATION_FLAG, &[FOE, 0]),
        ]
    );
    assert_clean(&out);
}

#[test]
fn imprison_seals_and_the_foe_struggles() {
    // captured: 59 · 30 · 21 AddFieldEffect (3, 3) · set 586 · 18; the foe then: set 836 "has no
    // moves left!" · 59 Struggle (no 04 / 06) · 30 · its damage · recoil
    let mut t = battle(&[286, 33, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Imprison|target:Snorlax,me,1",
            "start|mon:Snorlax,me,1|move:Imprison",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[ME, 0, 1]),
            c(MOVE_USED, &[ME, 0]),
            c(MOVE_MESSAGE, &[ME, 286]),
            c(MOVE_ANIM, &[0, 0, 286, 0]),
            c(0x21, &[3, 3]),
            c(SET_MESSAGE, &[586, ME]),
            c(UPDATE_USED_MOVE, &[ME, 0, 1, 13, 286, 286]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Struggle|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:439/461",
            "damage|mon:Snorlax,me,1|health:96/100",
            "split|side:1",
            "damage|mon:Audino,foe,1|from:Struggle Recoil|health:260/347",
            "damage|mon:Audino,foe,1|from:Struggle Recoil|health:75/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands[..3],
        [c(SET_MESSAGE, &[836, FOE]), c(MOVE_MESSAGE, &[FOE, 165]), c(MOVE_ANIM, &[1, 0, 165, 0])]
    );
    assert!(out.commands.contains(&c(SET_MESSAGE, &[378, FOE])));
    assert_clean(&out);
}

#[test]
fn flash_fire_takes_a_fire_move() {
    // captured, the first time: 04 06 59 · 57 · set 427 · 19 (ID, 13) · 58 · 18 with 0; the second:
    // 57 · set 210 · 58
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&["move|mon:Audino,foe,1|name:Ember|noanim", "start|mon:Snorlax,me,1|ability:Flash Fire"]),
        true,
    );
    assert_eq!(
        out.commands[3..],
        [
            c(ABILITY_POPUP_IN, &[ME]),
            c(SET_MESSAGE, &[427, ME]),
            c(SET_CONTINUATION_FLAG, &[ME, 13]),
            c(ABILITY_POPUP_OUT, &[ME]),
            c(UPDATE_USED_MOVE, &[FOE, 6, 0, 9, 52, 52]),
            c(SET_CONTINUATION_FLAG, &[FOE, 0]),
        ]
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Ember|noanim",
            "immune|mon:Snorlax,me,1|from:ability:Flash Fire",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(ABILITY_POPUP_IN, &[ME]), c(SET_MESSAGE, &[210, ME]), c(ABILITY_POPUP_OUT, &[ME])]
    );
    assert_eq!(out.commands[6], c(UPDATE_USED_MOVE, &[FOE, 6, 0, 9, 52, 52]));
    assert_clean(&out);
}

#[test]
fn magnet_rise_lifts_for_five_turns() {
    // captured: 0F (ID, 30, 42 = 5 turns) · set 658; worn off: set 661
    let mut t = battle(&[393, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Magnet Rise|target:Snorlax,me,1",
            "start|mon:Snorlax,me,1|move:Magnet Rise",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(MOVE_ANIM, &[0, 0, 393, 0]), c(SET_MOVE_CONDITION, &[ME, 30, 42]), c(SET_MESSAGE, &[658, ME])]
    );
    let out =
        t.translate(&lines(&["residual", "end|mon:Snorlax,me,1|move:Magnet Rise", "turn|turn:6"]), true);
    assert!(out.commands.contains(&c(SET_MESSAGE, &[661, ME])));
    assert_clean(&out);
}

#[test]
fn feint_breaks_a_protect() {
    // captured: 59 · 30 · set 526 "fell for the feint!" · 01 · 33 · 2D · 18
    let mut t = battle(&[364, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Feint|target:Audino,foe,1",
            "activate|mon:Audino,foe,1|condition:Break Protect|broken",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:302/347",
            "damage|mon:Audino,foe,1|health:88/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(MOVE_ANIM, &[0, 1, 364, 0]), c(SET_MESSAGE, &[526, FOE]), c(SUBTRACT_HP, &[FOE, 45])]
    );
    assert_clean(&out);
}

#[test]
fn ingrain_plants_and_heals_each_turn() {
    // captured: 0F (ID, 21, 1) · set 736; each turn's end 4D (0, 611) · 02 · 41 · set 739
    let mut t = battle(&[275, 106]);
    t.translate(
        &lines(&[
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:413/461",
            "damage|mon:Snorlax,me,1|health:90/100",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Ingrain|target:Snorlax,me,1",
            "start|mon:Snorlax,me,1|move:Ingrain",
        ]),
        true,
    );
    assert_eq!(out.commands[4..6], [c(SET_MOVE_CONDITION, &[ME, 21, 1]), c(SET_MESSAGE, &[736, ME])]);
    let out = t.translate(
        &lines(&[
            "residual",
            "split|side:0",
            "heal|mon:Snorlax,me,1|from:move:Ingrain|health:441/461",
            "heal|mon:Snorlax,me,1|from:move:Ingrain|health:96/100",
            "turn|turn:2",
        ]),
        true,
    );
    assert_eq!(
        out.commands[1..5],
        [c(ANIM_BY_POS, &[0, 611]), c(ADD_HP, &[ME, 28]), c(SIMPLE_HP, &[ME]), c(SET_MESSAGE, &[739, ME])]
    );
    assert_clean(&out);
}

#[test]
fn white_herb_restores_the_fallen_stats() {
    // captured: 42 · 0C StatStageRecover (ID) · set 1010 (ID, item) · 19 (ID, 15) · 1E (ID, 0) ·
    // 17 (ID, item) · 1B SetTurnFlag (ID, 8), after the stat drop
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Growl",
            "unboost|mon:Snorlax,me,1|stat:atk|by:1",
            "itemend|mon:Snorlax,me,1|item:White Herb",
            "clearnegativeboosts|mon:Snorlax,me,1|from:item:White Herb",
        ]),
        true,
    );
    assert_eq!(
        out.commands[7..14],
        [
            c(USE_ITEM, &[ME]),
            c(0x0C, &[ME]),
            c(SET_MESSAGE, &[1010, ME, 214]),
            c(SET_CONTINUATION_FLAG, &[ME, 15]),
            c(SET_ITEM, &[ME, 0]),
            c(CONSUME_ITEM, &[ME, 214]),
            c(0x1B, &[ME, 8]),
        ]
    );
    assert_eq!(out.items_used, vec![ME]);
    assert_clean(&out);
}

#[test]
fn wrap_holds_hurts_and_lets_go() {
    // captured: … 2D · 0F (target, 8, 4 | turns << 3 | user << 9 | Wrap << 15) · set 810 (target,
    // user) · 18 (the game rolled 6 turns for this Wrap, 5 for Sand Tomb / Fire Spin: we write 5); each turn's end 4D (target's position, 631) · 01 · 41 · set 372 (target, move);
    // freed: set 375 (target, move)
    let mut t = battle(&[35, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Wrap|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:326/347",
            "damage|mon:Audino,foe,1|health:94/100",
            "activate|mon:Audino,foe,1|move:Wrap|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[7..9],
        [c(SET_MOVE_CONDITION, &[FOE, 8, 1_146_932 - (1 << 3)]), c(SET_MESSAGE, &[810, FOE, ME])]
    );
    let out = t.translate(
        &lines(&[
            "residual",
            "split|side:1",
            "damage|mon:Audino,foe,1|from:move:Wrap|health:305/347",
            "damage|mon:Audino,foe,1|from:move:Wrap|health:88/100",
            "turn|turn:2",
        ]),
        true,
    );
    assert_eq!(
        out.commands[1..5],
        [
            c(ANIM_BY_POS, &[1, 631]),
            c(SUBTRACT_HP, &[FOE, 21]),
            c(SIMPLE_HP, &[FOE]),
            c(SET_MESSAGE, &[372, FOE, 35])
        ]
    );
    let out = t.translate(&lines(&["residual", "end|mon:Audino,foe,1|move:Wrap", "turn|turn:7"]), true);
    assert!(out.commands.contains(&c(SET_MESSAGE, &[375, FOE, 35])));
    assert!(out.commands.contains(&c(CURE_MOVE_CONDITION, &[FOE, 8])));
    assert_clean(&out);
}

#[test]
fn sand_tomb_and_the_others_have_their_own_texts_and_animations() {
    // captured: Sand Tomb 0F (12, 8, 10747948 = 4 | 5 << 3 | 0 << 9 | 328 << 15) · set 833, each
    // turn 4D (1, 636); Fire Spin set 827, 4D 632; Bind set 803, 4D 630
    for (name, id, text, anim) in
        [("Sand Tomb", 328u32, 833, 636), ("Fire Spin", 83, 827, 632), ("Bind", 20, 803, 630)]
    {
        let mut t = battle(&[id as u16, 106]);
        let out =
            t.translate(&lines(&[&format!("activate|mon:Audino,foe,1|move:{name}|of:Snorlax,me,1")]), true);
        assert_eq!(
            out.commands,
            vec![c(SET_MOVE_CONDITION, &[FOE, 8, 4 | 5 << 3 | id << 15]), c(SET_MESSAGE, &[text, FOE, ME])]
        );
        let out =
            t.translate(&lines(&[&format!("damage|mon:Audino,foe,1|from:move:{name}|health:300/347")]), true);
        assert_eq!(out.commands[0], c(ANIM_BY_POS, &[1, anim]));
        assert_eq!(out.commands[3], c(SET_MESSAGE, &[372, FOE, id]));
        assert_clean(&out);
    }
    assert_eq!(4 | 5 << 3 | 328 << 15, 10_747_948);
}

#[test]
fn encore_keeps_the_foe_to_its_last_move() {
    // captured: 30 (0, 1) · 0F (foe, 23, 2 | 4 turns << 3 | Tackle << 9 = 16930) · set 559; over:
    // set 562 (round 3)
    let mut t = battle(&[106, 227]);
    t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:428/461",
            "damage|mon:Snorlax,me,1|health:93/100",
        ]),
        true,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Encore|target:Audino,foe,1",
            "start|mon:Audino,foe,1|move:Encore",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [
            c(MOVE_ANIM, &[0, 1, 227, 0]),
            c(SET_MOVE_CONDITION, &[FOE, 23, 16930]),
            c(SET_MESSAGE, &[559, FOE])
        ]
    );
    let out = t.translate(&lines(&["residual", "end|mon:Audino,foe,1|move:Encore", "turn|turn:5"]), true);
    assert!(out.commands.contains(&c(SET_MESSAGE, &[562, FOE])));
    assert_clean(&out);
}

#[test]
fn charge_has_only_its_text() {
    // captured: 59 · 30 · set 664 (no turn flag) · 18; its end says nothing
    let mut t = battle(&[268, 85]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Charge|target:Snorlax,me,1",
            "start|mon:Snorlax,me,1|move:Charge",
        ]),
        true,
    );
    assert_eq!(out.commands[3..5], [c(MOVE_ANIM, &[0, 0, 268, 0]), c(SET_MESSAGE, &[664, ME])]);
    assert_eq!(out.commands[5].0, UPDATE_USED_MOVE);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Thunderbolt|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:247/347",
            "damage|mon:Audino,foe,1|health:72/100",
            "end|mon:Snorlax,me,1|move:Charge|silent",
        ]),
        true,
    );
    assert_clean(&out);
}

#[test]
fn haze_resets_everyone_at_no_position() {
    // captured: 59 · 30 (0, 6) · 0D (us) · 0D (the foe) · std 101 · 18
    let mut t = battle(&[106, 114]);
    let out = t.translate(&lines(&["move|mon:Snorlax,me,1|name:Haze", "clearallboosts"]), true);
    assert_eq!(
        out.commands[3..7],
        [c(MOVE_ANIM, &[0, 6, 114, 0]), c(0x0D, &[ME]), c(0x0D, &[FOE]), c(MESSAGE_STANDARD, &[101])]
    );
    assert_clean(&out);
}

#[test]
fn double_kick_hits_twice_and_says_so() {
    // captured: 59 · 4E (0, 1, 638) · 30 · 01 · 33 (strength 2) · 2D · 30 · 01 · 33 · 2D · std 78
    // once · std 32 (2) · 4D (0, 657) · 18
    let mut t = battle(&[24]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Double Kick|target:Audino,foe,1",
            "supereffective|mon:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:289/347",
            "damage|mon:Audino,foe,1|health:84/100",
            "animatemove|mon:Snorlax,me,1|name:Double Kick|target:Audino,foe,1",
            "supereffective|mon:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:229/347",
            "damage|mon:Audino,foe,1|health:66/100",
            "hitcount|hits:2",
        ]),
        true,
    );
    assert_eq!(
        out.commands[2..],
        [
            c(MOVE_MESSAGE, &[ME, 24]),
            c(ANIM_BY_VECTOR, &[0, 1, 638]),
            c(MOVE_ANIM, &[0, 1, 24, 0]),
            c(SUBTRACT_HP, &[FOE, 58]),
            c(MOVE_DAMAGE_PLURAL, &[1, 2, 24, FOE]),
            c(ADD_MOVE_DAMAGE, &[FOE, ME, 0, 1, 24, 58]),
            c(MOVE_ANIM, &[0, 1, 24, 0]),
            c(SUBTRACT_HP, &[FOE, 60]),
            c(MOVE_DAMAGE_PLURAL, &[1, 2, 24, FOE]),
            c(ADD_MOVE_DAMAGE, &[FOE, ME, 0, 1, 24, 60]),
            c(MESSAGE_STANDARD, &[78]),
            c(MESSAGE_STANDARD, &[32, 2]),
            c(ANIM_BY_POS, &[0, 657]),
            c(UPDATE_USED_MOVE, &[ME, 1, 1, 1, 24, 24]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
    assert_clean(&out);
}

#[test]
fn bide_stores_then_unleashes() {
    // captured: turn 1 04 06 59 30 (0, 0) · 0F (ID, 25, 1 | Bide << 9 = 59905) · 18; turn 2 set
    // 745 · 30 (0, 0) · 18, no 04 / 06 / 59; turn 3 set 748 · 11 (ID, 25) · 30 (0, 1, variant 1) ·
    // the damage · 18
    let mut t = battle(&[117, 106]);
    let out = t.translate(
        &lines(&["move|mon:Snorlax,me,1|name:Bide|target:Snorlax,me,1", "start|mon:Snorlax,me,1|move:Bide"]),
        true,
    );
    assert_eq!(out.commands[3..5], [c(MOVE_ANIM, &[0, 0, 117, 0]), c(SET_MOVE_CONDITION, &[ME, 25, 59905])]);
    assert_eq!(out.commands[5].0, UPDATE_USED_MOVE);
    let out = t.translate(
        &lines(&[
            "activate|mon:Snorlax,me,1|move:Bide",
            "move|mon:Snorlax,me,1|name:Bide|target:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(out.commands[..2], [c(SET_MESSAGE, &[745, ME]), c(MOVE_ANIM, &[0, 0, 117, 0])]);
    assert_eq!(out.commands[2].0, UPDATE_USED_MOVE);
    let out = t.translate(
        &lines(&[
            "end|mon:Snorlax,me,1|move:Bide",
            "move|mon:Snorlax,me,1|name:Bide|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:205/347",
            "damage|mon:Audino,foe,1|health:60/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands[..4],
        [
            c(SET_MESSAGE, &[748, ME]),
            c(CURE_MOVE_CONDITION, &[ME, 25]),
            c(MOVE_ANIM, &[0, 1, 117, 1]),
            c(SUBTRACT_HP, &[FOE, 142])
        ]
    );
    assert_clean(&out);
}

#[test]
fn yawn_makes_the_target_drowsy() {
    // captured: 30 (0, 1) · 0F (foe, 14, 18 = 2 turns) · set 667
    let mut t = battle(&[281, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Yawn|target:Audino,foe,1",
            "start|mon:Audino,foe,1|move:Yawn|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(MOVE_ANIM, &[0, 1, 281, 0]), c(SET_MOVE_CONDITION, &[FOE, 14, 18]), c(SET_MESSAGE, &[667, FOE])]
    );
    assert_clean(&out);
}

#[test]
fn a_substitute_takes_the_hit() {
    // captured (the foe's Tackle on our substitute): 04 06 59 30 · 54 SubstituteDamage (ID, 3,
    // Tackle) · set 791 · 18 · 19: no 01 / 33 / 2D
    let mut t = battle(&[164, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax,me,1",
            "activate|mon:Snorlax,me,1|move:Substitute|damage",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(MOVE_ANIM, &[1, 0, 33, 0]), c(0x54, &[ME, 3, 33]), c(SET_MESSAGE, &[791, ME])]
    );
    assert_eq!(out.commands.len(), 8);
    assert_clean(&out);
}

#[test]
fn spite_cuts_the_targets_pp() {
    // captured: 30 (0, 1) · 04 SubtractPP (foe, slot 0, 4) · set 641 (foe, Tackle, 4)
    let mut t = battle(&[106, 180]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Spite|target:Audino,foe,1",
            "deductpp|mon:Audino,foe,1|move:Tackle|by:4",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(MOVE_ANIM, &[0, 1, 180, 0]), c(SUBTRACT_PP, &[FOE, 0, 4]), c(SET_MESSAGE, &[641, FOE, 33, 4])]
    );
    assert_clean(&out);
}

#[test]
fn psych_up_copies_the_targets_stages() {
    // captured: the foe at Attack -2, Defense +2: 30 (0, 1) · 0B (us, 4 8 6 6 6 6 6) · set 1047 (us, foe)
    let mut t = battle(&[45, 244]);
    t.translate(
        &lines(&[
            "unboost|mon:Audino,foe,1|stat:atk|by:2",
            "boost|mon:Audino,foe,1|stat:def|by:1",
            "boost|mon:Audino,foe,1|stat:def|by:1",
        ]),
        true,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Psych Up|target:Audino,foe,1",
            "copyboosts|mon:Snorlax,me,1|source:Audino,foe,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [
            c(MOVE_ANIM, &[0, 1, 244, 0]),
            c(0x0B, &[ME, 4, 8, 6, 6, 6, 6, 6]),
            c(SET_MESSAGE, &[1047, ME, FOE])
        ]
    );
    assert_clean(&out);
}

#[test]
fn heart_swap_power_swap_and_guard_swap() {
    // captured: ours Attack -2 Defense +2 → Heart Swap: 0B (us, all 6) · 0B (foe, 4 8 …) · set 673;
    // then (ours Attack -1 again) Power Swap 0B (us, 4 6 …) · 0B (foe, 5 8 …) · set 676; Guard Swap
    // 0B (us, 3 8 …) · 0B (foe, 5 6 …) · set 679
    let mut t = battle(&[106, 391, 384, 385]);
    t.translate(
        &lines(&["unboost|mon:Snorlax,me,1|stat:atk|by:2", "boost|mon:Snorlax,me,1|stat:def|by:2"]),
        true,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Heart Swap|target:Audino,foe,1",
            "swapboosts|mon:Audino,foe,1|from:move:Heart Swap|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[4..7],
        [
            c(0x0B, &[ME, 6, 6, 6, 6, 6, 6, 6]),
            c(0x0B, &[FOE, 4, 8, 6, 6, 6, 6, 6]),
            c(SET_MESSAGE, &[673, ME])
        ]
    );
    t.translate(&lines(&["unboost|mon:Snorlax,me,1|stat:atk|by:1"]), true);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Power Swap|target:Audino,foe,1",
            "swapboosts|mon:Audino,foe,1|stats:atk,spa|from:move:Power Swap|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[4..7],
        [
            c(0x0B, &[ME, 4, 6, 6, 6, 6, 6, 6]),
            c(0x0B, &[FOE, 5, 8, 6, 6, 6, 6, 6]),
            c(SET_MESSAGE, &[676, ME])
        ]
    );
    t.translate(&lines(&["unboost|mon:Snorlax,me,1|stat:atk|by:1"]), true);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Guard Swap|target:Audino,foe,1",
            "swapboosts|mon:Audino,foe,1|stats:def,spd|from:move:Guard Swap|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[4..7],
        [
            c(0x0B, &[ME, 3, 8, 6, 6, 6, 6, 6]),
            c(0x0B, &[FOE, 5, 6, 6, 6, 6, 6, 6]),
            c(SET_MESSAGE, &[679, ME])
        ]
    );
    assert_clean(&out);
}

#[test]
fn field_effects_set_and_remove_their_state() {
    // captured: Trick Room 30 (0, 6) · 21 (1, 42) · set 857 (user); end std 116 · 24 (1).
    // Gravity 21 (2, 42) · std 117 / std 118 · 24 (2); Wonder Room 21 (6, 42) · std 178 / 179 ·
    // 24 (6); Magic Room 21 (7, 42) · std 180 / 181 · 24 (7)
    let mut t = battle(&[433, 356, 472, 478]);
    let out = t.translate(
        &lines(&["move|mon:Snorlax,me,1|name:Trick Room", "fieldstart|move:Trick Room|of:Snorlax,me,1"]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(MOVE_ANIM, &[0, 6, 433, 0]), c(0x21, &[1, 42]), c(SET_MESSAGE, &[857, ME])]
    );
    let out = t.translate(&lines(&["residual", "fieldend|move:Trick Room", "turn|turn:6"]), true);
    assert_eq!(out.commands[1..3], [c(MESSAGE_STANDARD, &[116]), c(0x24, &[1])]);
    for (name, n, start, end) in
        [("Gravity", 2, 117, 118), ("Wonder Room", 6, 178, 179), ("Magic Room", 7, 180, 181)]
    {
        let out = t.translate(
            &lines(&[
                &format!("move|mon:Snorlax,me,1|name:{name}"),
                &format!("fieldstart|move:{name}|of:Snorlax,me,1"),
            ]),
            true,
        );
        assert_eq!(out.commands[4..6], [c(0x21, &[n, 42]), c(MESSAGE_STANDARD, &[start])]);
        let out = t.translate(&lines(&[&format!("fieldend|move:{name}")]), true);
        assert_eq!(out.commands, vec![c(MESSAGE_STANDARD, &[end]), c(0x24, &[n])]);
        assert_clean(&out);
    }
}

#[test]
fn baton_pass_hands_the_stages_over() {
    // captured: 30 (0, 0) · 19 (ID, 14) · 3C (0, 620) · 2C (each out, the leaving one) · 23 · 20
    // (no "come back"); after the party screen 2A · 12 (0, 0, member 1, 1) · 3D · 26 BatonPass
    // (the new ID, the old ID)
    let mut t = battle(&[106, 226]);
    t.translate(&lines(&["boost|mon:Snorlax,me,1|stat:def|by:1"]), true);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Baton Pass|target:Snorlax,me,1",
            "switchout|mon:Snorlax,me,1|copyvolatile",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..],
        [
            c(MOVE_ANIM, &[0, 0, 226, 0]),
            c(SET_CONTINUATION_FLAG, &[ME, 14]),
            c(SWITCH_OUT, &[0, 620]),
            c(CURE_MOVE_CONDITION_DEPEND_POKE, &[ME, ME]),
            c(CURE_MOVE_CONDITION_DEPEND_POKE, &[FOE, ME]),
            c(REMOVE_FIELD_EFFECT_DEPEND, &[ME]),
            c(SWITCH_OUT_CLEAR, &[ME]),
            c(UPDATE_USED_MOVE, &[ME, 0, 1, 0, 226, 226]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
    assert_eq!(out.recalled, vec![("me".to_owned(), 1)]);
    let out = t.translate(
        &lines(&[
            "switch|player:me|position:1|name:Snorlax 2|health:461/461|species:Snorlax|level:100|gender:M",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SET_ILLUSION, &[0]),
            c(SWITCH_IN, &[0, 0, 1, 1]),
            c(SWITCH_IN_ACT, &[0, 0, 1, 1]),
            c(0x26, &[ME + 1, ME])
        ]
    );
    assert_clean(&out);
}

#[test]
fn wish_heals_the_turn_after() {
    // captured: the move's 30 (0, 0) and 18 only; the next turn's end 4D 611 · 02 · 41 · set 700
    let mut t = battle(&[273, 106]);
    t.translate(
        &lines(&[
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:231/461",
            "damage|mon:Snorlax,me,1|health:50/100",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Wish|target:Snorlax,me,1",
            "slotstart|side:0|slot:0|move:Wish|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..5],
        [c(MOVE_ANIM, &[0, 0, 273, 0]), c(UPDATE_USED_MOVE, &[ME, 0, 1, 0, 273, 273])]
    );
    assert_clean(&out);
    let out = t.translate(
        &lines(&[
            "residual",
            "activate|mon:Snorlax,me,1|move:Wish",
            "split|side:0",
            "heal|mon:Snorlax,me,1|from:move:Wish|health:461/461",
            "heal|mon:Snorlax,me,1|from:move:Wish|health:100/100",
            "slotend|side:0|slot:0|move:Wish",
            "turn|turn:3",
        ]),
        true,
    );
    assert_eq!(
        out.commands[1..5],
        [c(ANIM_BY_POS, &[0, 611]), c(ADD_HP, &[ME, 230]), c(SIMPLE_HP, &[ME]), c(SET_MESSAGE, &[700, ME])]
    );
    assert_clean(&out);
}

#[test]
fn future_sight_and_doom_desire_come_back_two_turns_later() {
    // captured: 59 · 30 (0, 6) · set 1074 (user) · 18; two turns later set 1080 (target, move) ·
    // 30 (0, 1, move, 1) · 01 · 33 · 2D, no 59. Doom Desire the same with set 1077
    for (name, id, text) in [("Future Sight", 248, 1074), ("Doom Desire", 353, 1077)] {
        let mut t = battle(&[id as u16, 106]);
        let out = t.translate(
            &lines(&[
                &format!("move|mon:Snorlax,me,1|name:{name}|noanim"),
                &format!("slotstart|side:1|slot:0|move:{name}|of:Snorlax,me,1"),
            ]),
            true,
        );
        assert_eq!(
            out.commands[2..5],
            [c(MOVE_MESSAGE, &[ME, id]), c(MOVE_ANIM, &[0, 6, id, 0]), c(SET_MESSAGE, &[text, ME])]
        );
        assert_clean(&out);
        let out = t.translate(
            &lines(&[
                &format!("activate|mon:Audino,foe,1|move:{name}"),
                &format!("slotend|side:1|slot:0|move:{name}"),
                &format!("animatemove|mon:Snorlax,me,1|name:{name}|target:Audino,foe,1"),
                "split|side:1",
                "damage|mon:Audino,foe,1|health:204/347",
                "damage|mon:Audino,foe,1|health:59/100",
            ]),
            true,
        );
        assert_eq!(
            out.commands[..3],
            [c(SET_MESSAGE, &[1080, FOE, id]), c(MOVE_ANIM, &[0, 1, id, 1]), c(SUBTRACT_HP, &[FOE, 143])]
        );
        assert!(!out.commands.iter().any(|c| c.0 == MOVE_MESSAGE));
        assert_clean(&out);
    }
}

#[test]
fn thief_steals_the_berry() {
    // captured: 30 (0, 1, Thief, variant 1) · 01 · 33 · 2D · set 1057 (user, target, item) · 1E
    // (user, item) · 19 (target, 15) · 1E (target, 0) · 18
    let mut t = battle(&[168, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Thief|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:249/347",
            "damage|mon:Audino,foe,1|health:72/100",
            "itemend|mon:Audino,foe,1|item:Oran Berry|from:move:Thief|of:Snorlax,me,1",
            "itemstart|mon:Snorlax,me,1|item:Oran Berry|source:Audino,foe,1|from:move:Thief",
        ]),
        true,
    );
    assert_eq!(out.commands[3], c(MOVE_ANIM, &[0, 1, 168, 1]));
    assert_eq!(
        out.commands[7..11],
        [
            c(SET_MESSAGE, &[1057, ME, FOE, 155]),
            c(SET_ITEM, &[ME, 155]),
            c(SET_CONTINUATION_FLAG, &[FOE, 15]),
            c(SET_ITEM, &[FOE, 0])
        ]
    );
    assert!(out.items_used.is_empty());
    assert_clean(&out);
}

#[test]
fn castform_changes_form_under_its_banner() {
    // captured: Sunny Day 30 (0, 6) · 3F (1, 5) · 57 · 4F (ID, 1) · set 222 · 58 · 18; Rain Dance
    // the same with 3F (2, 5) and form 2
    let me = Player::new("me", 0, 0, vec![Mon::new("Castform", ME, &[241, 240])], vec![0], false);
    let foe = Player::new("foe", 1, 1, vec![Mon::new("Audino", FOE, &[33])], vec![1], true);
    let mut t = Translator::new(battle(&[]).lookup.clone(), vec![me, foe]);
    t.translate(
        &lines(&[
            "appear|player:foe|position:1|name:Audino|health:347/347",
            "switch|player:me|position:1|name:Castform|health:281/281",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Castform,me,1|name:Sunny Day",
            "weather|weather:Harsh Sunlight",
            "formechange|mon:Castform,me,1|species:Castform-Sunny|from:ability:Forecast",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..9],
        [
            c(MOVE_ANIM, &[0, 6, 241, 0]),
            c(WEATHER_START, &[1, 5]),
            c(ABILITY_POPUP_IN, &[ME]),
            c(CHANGE_FORM, &[ME, 1]),
            c(SET_MESSAGE, &[222, ME]),
            c(ABILITY_POPUP_OUT, &[ME]),
        ]
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Castform,me,1|name:Rain Dance",
            "weather|weather:Rain",
            "formechange|mon:Castform,me,1|species:Castform-Rainy|from:ability:Forecast",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(CHANGE_FORM, &[ME, 2])));
    assert_clean(&out);
    // knocked out: battler turns the form back after the faint. The sprite is gone, so nothing is shown
    let hit = "move|mon:Audino,foe,1|name:Tackle|target:Castform,me,1";
    let faint = [hit, "split|side:0", "damage|mon:Castform,me,1|health:0", "x", "faint|mon:Castform,me,1"];
    let back = "formechange|mon:Castform,me,1|species:Castform|from:ability:Forecast";
    let out = t.translate(&lines(&[&faint[..], &[back]].concat()), true);
    assert_eq!(out.fainted, vec![ME]);
    let gone = out.commands.iter().position(|c| c.0 == FAINT).expect("it faints");
    for shown in [ABILITY_POPUP_IN, CHANGE_FORM, ABILITY_POPUP_OUT] {
        assert!(!out.commands[gone..].iter().any(|c| c.0 == shown), "{}", scq::show(&out.commands));
    }
    assert!(!out.commands.contains(&c(SET_MESSAGE, &[222, ME])), "{}", scq::show(&out.commands));
    assert_clean(&out);
    // revived and out again: now the sprite changes, still without a banner or a message
    let again = "switch|player:me|position:1|name:Castform|health:140/281";
    let out = t.translate(&lines(&[again]), true);
    assert!(out.commands.contains(&c(CHANGE_FORM, &[ME, 0])), "{}", scq::show(&out.commands));
    assert!(!out.commands.iter().any(|c| c.0 == ABILITY_POPUP_IN), "{}", scq::show(&out.commands));
}

#[test]
fn shell_bell_and_air_balloon() {
    // captured: Shell Bell after the hit 4D 611 · 02 · 41 · set 914 (ID, item), no 42; the Air
    // Balloon popped by a hit: set 411 · 19 (ID, 15) · 1E (ID, 0)
    let mut t = battle(&[33, 106]);
    t.translate(
        &lines(&[
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:400/461",
            "damage|mon:Snorlax,me,1|health:87/100",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Tackle|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:292/347",
            "damage|mon:Audino,foe,1|health:85/100",
            "split|side:0",
            "heal|mon:Snorlax,me,1|from:item:Shell Bell|health:406/461",
            "heal|mon:Snorlax,me,1|from:item:Shell Bell|health:89/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands[7..11],
        [
            c(ANIM_BY_POS, &[0, 611]),
            c(ADD_HP, &[ME, 6]),
            c(SIMPLE_HP, &[ME]),
            c(SET_MESSAGE, &[914, ME, 253])
        ]
    );
    let out = t.translate(
        &lines(&[
            "item|mon:Snorlax,me,1|item:Air Balloon|from:item:Air Balloon",
            "itemend|mon:Snorlax,me,1|item:Air Balloon",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SET_MESSAGE, &[408, ME]),
            c(SET_MESSAGE, &[411, ME]),
            c(SET_CONTINUATION_FLAG, &[ME, 15]),
            c(SET_ITEM, &[ME, 0])
        ]
    );
    assert_clean(&out);
}

#[test]
fn bug_bite_eats_the_targets_berry() {
    // captured: after the damage set 776 (user, item) · 19 (target, 15) · 1E (target, 0) · 42 (user)
    // · 4D 611 · 02 · 41 · set 908 (user, item) · 18
    let mut t = battle(&[450, 106]);
    t.translate(
        &lines(&[
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:346/461",
            "damage|mon:Snorlax,me,1|health:75/100",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Bug Bite|target:Audino,foe,1",
            "split|side:1",
            "damage|mon:Audino,foe,1|health:291/347",
            "damage|mon:Audino,foe,1|health:84/100",
            "itemend|mon:Audino,foe,1|item:Sitrus Berry|from:move:Bug Bite|of:Snorlax,me,1",
            "split|side:0",
            "heal|mon:Snorlax,me,1|from:item:Sitrus Berry|health:461/461",
            "heal|mon:Snorlax,me,1|from:item:Sitrus Berry|health:100/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands[7..15],
        [
            c(SET_MESSAGE, &[776, ME, 158]),
            c(SET_CONTINUATION_FLAG, &[FOE, 15]),
            c(SET_ITEM, &[FOE, 0]),
            c(USE_ITEM, &[ME]),
            c(ANIM_BY_POS, &[0, 611]),
            c(ADD_HP, &[ME, 115]),
            c(SIMPLE_HP, &[ME]),
            c(SET_MESSAGE, &[908, ME, 158]),
        ]
    );
    assert_clean(&out);
}

#[test]
fn mean_look_traps() {
    // captured: 30 (0, 1) · 0F (foe, 22, 3) · set 872 "can no longer escape!" · 18
    let mut t = battle(&[212, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Mean Look|target:Audino,foe,1",
            "activate|mon:Audino,foe,1|condition:Trapped|of:Snorlax,me,1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..6],
        [c(MOVE_ANIM, &[0, 1, 212, 0]), c(SET_MOVE_CONDITION, &[FOE, 22, 3]), c(SET_MESSAGE, &[872, FOE])]
    );
    assert_clean(&out);
}

#[test]
fn trace_copies_the_foes_ability_on_coming_in() {
    // captured (our Pokémon ID 3 tracing the Audino's Healer, 131): 57 (3) · 49 (3, 131) · set 381
    // (the Audino, 131) · 1D (3, 131) · 58 (3) · 58 (3)
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "abilityend|mon:Snorlax,me,1|ability:Trace|from:ability:Trace",
            "abilitystart|mon:Snorlax,me,1|ability:Healer|source:Audino,foe,1|from:ability:Trace",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(ABILITY_POPUP_IN, &[ME]),
            c(0x49, &[ME, 131]),
            c(SET_MESSAGE, &[381, FOE, 131]),
            c(CHANGE_ABILITY, &[ME, 131]),
            c(ABILITY_POPUP_OUT, &[ME]),
            c(ABILITY_POPUP_OUT, &[ME]),
        ]
    );
    assert_clean(&out);
}

#[test]
fn weather_from_an_ability_on_coming_in() {
    // captured (a Drought Pokémon switched in): 2A · 12 · 3D · 57 (ID) · 3F (1, 255) · 58
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "switch|player:me|position:1|name:Snorlax 2|health:461/461|species:Snorlax|level:100|gender:M",
            "weather|weather:Harsh Sunlight|from:ability:Drought|of:Snorlax 2,me,1",
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax 2,me,1",
        ]),
        true,
    );
    let k = out.commands.iter().position(|c| c.0 == SWITCH_IN_ACT).unwrap();
    assert_eq!(
        out.commands[k + 1..k + 4],
        [c(ABILITY_POPUP_IN, &[ME + 1]), c(WEATHER_START, &[1, 255]), c(ABILITY_POPUP_OUT, &[ME + 1])]
    );
    assert_clean(&out);
}

#[test]
fn destiny_bond_is_said_when_used_and_when_it_goes_off() {
    // captured: 30 (0, 0) · set 626 · 18; the user fainting: its faint, set 629, then the
    // attacker's faint
    let mut t = battle(&[194, 106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Destiny Bond|target:Snorlax,me,1",
            "singlemove|mon:Snorlax,me,1|move:Destiny Bond",
        ]),
        true,
    );
    assert_eq!(out.commands[3..5], [c(MOVE_ANIM, &[0, 0, 194, 0]), c(SET_MESSAGE, &[626, ME])]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Bite|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:0",
            "damage|mon:Snorlax,me,1|health:0",
            "faint|mon:Snorlax,me,1",
            "activate|mon:Snorlax,me,1|move:Destiny Bond",
            "faint|mon:Audino,foe,1",
        ]),
        true,
    );
    let k = out.commands.iter().position(|x| *x == c(SET_MESSAGE, &[629, ME])).unwrap();
    assert!(out.commands[..k].contains(&c(FAINT, &[ME])));
    assert!(out.commands[k..].contains(&c(FAINT, &[FOE])));
    assert_clean(&out);
}

#[test]
fn big_pecks_keeps_the_defense_up() {
    // captured (Leer): 04 06 59 · 57 · set 204 "Defense was not lowered!" · 58 · 18 with 0
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Leer|noanim",
            "fail|mon:Snorlax,me,1|what:unboost|boosts:def|from:ability:Big Pecks",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..],
        [
            c(ABILITY_POPUP_IN, &[ME]),
            c(SET_MESSAGE, &[204, ME]),
            c(ABILITY_POPUP_OUT, &[ME]),
            c(UPDATE_USED_MOVE, &[FOE, 6, 0, 0, 43, 43]),
            c(SET_CONTINUATION_FLAG, &[FOE, 0]),
        ]
    );
    assert_clean(&out);
}

#[test]
fn effect_spore_puts_the_attacker_to_sleep_under_the_banner() {
    // captured: 57 (holder) · 0F (attacker, 2, …) · 35 · 4D (1, 598) · set 306 · 58
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:428/461",
            "damage|mon:Snorlax,me,1|health:93/100",
            "status|mon:Audino,foe,1|status:Sleep|from:ability:Effect Spore|of:Snorlax,me,1",
        ]),
        true,
    );
    let k = out.commands.iter().position(|c| c.0 == ABILITY_POPUP_IN).unwrap();
    assert_eq!(out.commands[k - 1].0, ADD_MOVE_DAMAGE);
    assert_eq!(out.commands[k], c(ABILITY_POPUP_IN, &[ME]));
    assert_eq!(out.commands[k + 1].0, SET_MOVE_CONDITION);
    assert_eq!(out.commands[k + 4], c(SET_MESSAGE, &[306, FOE]));
    assert_eq!(out.commands[k + 5], c(ABILITY_POPUP_OUT, &[ME]));
    assert_clean(&out);
}

#[test]
fn absorb_bulb_raises_sp_atk_by_its_message() {
    // captured (Water Gun): after the hit 42 · set 938 (ID, item, stat 3, 1) · 19 (ID, 15) · 1E
    // (ID, 0) · 17 · 1B (ID, 8): no 09 / 37
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Water Gun|target:Snorlax,me,1",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:444/461",
            "damage|mon:Snorlax,me,1|health:97/100",
            "itemend|mon:Snorlax,me,1|item:Absorb Bulb",
            "boost|mon:Snorlax,me,1|stat:spa|by:1|from:item:Absorb Bulb",
        ]),
        true,
    );
    assert_eq!(
        out.commands[7..13],
        [
            c(USE_ITEM, &[ME]),
            c(SET_MESSAGE, &[938, ME, 545, 3, 1]),
            c(SET_CONTINUATION_FLAG, &[ME, 15]),
            c(SET_ITEM, &[ME, 0]),
            c(CONSUME_ITEM, &[ME, 545]),
            c(0x1B, &[ME, 8]),
        ]
    );
    assert_eq!(out.items_used, vec![ME]);
    assert_clean(&out);
}

#[test]
fn toxic_orb_says_whose_item_it_was() {
    // captured: 0F (ID, 5, …) · 35 (ID, 6) · 4D (0, 599) · set 240 (ID, item)
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&["residual", "status|mon:Snorlax,me,1|status:Bad Poison|from:item:Toxic Orb", "turn|turn:2"]),
        true,
    );
    assert_eq!(
        out.commands[2..5],
        [c(STATUS_ICON, &[ME, 6]), c(ANIM_BY_POS, &[0, 599]), c(SET_MESSAGE, &[240, ME, 272])]
    );
    assert_clean(&out);
}

#[test]
fn focus_sash_hangs_on_after_the_hit() {
    // captured (a Lv. 5 Snorlax holding a Focus Sash): 01 · 33 · 2D · 42 · set 1007 (ID, item) · 19
    // (ID, 15) · 1E (ID, 0) · 17 · 1B (ID, 8)
    let mut t = battle(&[106]);
    let out = t.translate(
        &lines(&[
            "move|mon:Audino,foe,1|name:Tackle|target:Snorlax,me,1",
            "itemend|mon:Snorlax,me,1|item:Focus Sash",
            "split|side:0",
            "damage|mon:Snorlax,me,1|health:1/461",
            "damage|mon:Snorlax,me,1|health:1/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands[4..13],
        [
            c(SUBTRACT_HP, &[ME, 460]),
            c(MOVE_DAMAGE_PLURAL, &[1, 1, TACKLE, ME]),
            c(ADD_MOVE_DAMAGE, &[ME, FOE, 1, 0, TACKLE, 460]),
            c(USE_ITEM, &[ME]),
            c(SET_MESSAGE, &[1007, ME, 275]),
            c(SET_CONTINUATION_FLAG, &[ME, 15]),
            c(SET_ITEM, &[ME, 0]),
            c(CONSUME_ITEM, &[ME, 275]),
            c(0x1B, &[ME, 8]),
        ]
    );
    assert_eq!(out.items_used, vec![ME]);
    assert_clean(&out);
}

#[test]
fn arm_thrust_three_hits() {
    // captured: 4E (0, 1, 638) · (30 · 01 · 33 (strength 2) · 2D) × 3 · std 78 · std 32 (3) · 4D (0, 657)
    let mut t = battle(&[292]);
    let mut raw = vec!["move|mon:Snorlax,me,1|name:Arm Thrust|target:Audino,foe,1".to_owned()];
    for (k, hp) in [319, 291, 261].iter().enumerate() {
        if k > 0 {
            raw.push("animatemove|mon:Snorlax,me,1|name:Arm Thrust|target:Audino,foe,1".to_owned());
        }
        raw.push("supereffective|mon:Audino,foe,1".to_owned());
        raw.push("split|side:1".to_owned());
        raw.push(format!("damage|mon:Audino,foe,1|health:{hp}/347"));
        raw.push("damage|mon:Audino,foe,1|health:90/100".to_owned());
    }
    raw.push("hitcount|hits:3".to_owned());
    let out = t.translate(&raw, true);
    let names: Vec<u16> = out.commands.iter().map(|c| c.0).collect();
    assert_eq!(names.iter().filter(|&&n| n == MOVE_ANIM).count(), 3);
    assert_eq!(out.commands.iter().filter(|x| **x == c(MESSAGE_STANDARD, &[78])).count(), 1);
    let n = out.commands.len();
    assert_eq!(
        out.commands[n - 5..n - 2],
        [c(MESSAGE_STANDARD, &[78]), c(MESSAGE_STANDARD, &[32, 3]), c(ANIM_BY_POS, &[0, 657])]
    );
    assert_eq!(out.commands[3], c(ANIM_BY_VECTOR, &[0, 1, 638]));
    assert_clean(&out);
}

#[test]
fn a_spread_move_one_foe_weak_and_one_resisting() {
    // captured (Electroweb on a Togekiss and a Venusaur, trainer 4): 30 (0, 6) · 01 · 01 · 33 (2,
    // **2**, move, ID, ID) · set 6 "super effective on X" · set 15 "not very effective on Y" · 2D · 2D
    let mut l = Lookup::default();
    l.add_move("Electroweb", 527, Some(12));
    let me = Player::new(
        "me",
        0,
        0,
        vec![Mon::new("Snorlax", 0, &[527]), Mon::new("Snorlax 2", 1, &[106])],
        vec![0, 2],
        false,
    );
    let foe = Player::new(
        "foe",
        1,
        1,
        vec![Mon::new("Togekiss", 12, &[182]), Mon::new("Venusaur", 13, &[182])],
        vec![1, 3],
        false,
    );
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "switch|player:foe|position:1|name:Togekiss|health:120/120",
            "switch|player:foe|position:2|name:Venusaur|health:120/120",
            "switch|player:me|position:1|name:Snorlax|health:461/461",
            "switch|player:me|position:2|name:Snorlax 2|health:461/461",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,me,1|name:Electroweb|spread:Togekiss,foe,1;Venusaur,foe,2",
            "supereffective|mon:Togekiss,foe,1",
            "resisted|mon:Venusaur,foe,2",
            "damage|mon:Togekiss,foe,1|health:38/120",
            "damage|mon:Venusaur,foe,2|health:96/120",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..10],
        [
            c(MOVE_ANIM, &[0, 6, 527, 0]),
            c(SUBTRACT_HP, &[12, 82]),
            c(SUBTRACT_HP, &[13, 24]),
            c(MOVE_DAMAGE_PLURAL, &[2, 2, 527, 12, 13]),
            c(SET_MESSAGE, &[6, 12]),
            c(SET_MESSAGE, &[15, 13]),
            c(ADD_MOVE_DAMAGE, &[12, 0, 0, 12, 527, 82]),
        ]
    );
    assert_clean(&out);
}

#[test]
fn the_t_rows_fall_back_cleanly() {
    // no text or animation in Black 2: the state where a command can say it, and (Engine 8) our
    // own texts from src/text/battle.json (set 1286 added type, 1268 inverted, 1295 Tera); Court
    // Change without its user is still reported
    let mut t = battle(&[106]);
    let out = t.translate(&lines(&["addedtype|mon:Audino,foe,1|type:Ghost|from:move:Trick-or-Treat"]), true);
    assert_eq!(out.commands, vec![c(SET_MESSAGE, &[1286, FOE, 7])]);
    assert_clean(&out);
    t.translate(&lines(&["unboost|mon:Audino,foe,1|stat:atk|by:2"]), true);
    let out = t.translate(&lines(&["invertboosts|mon:Audino,foe,1|from:move:Topsy-Turvy"]), true);
    assert_eq!(out.commands, vec![c(0x0B, &[FOE, 8, 6, 6, 6, 6, 6, 6]), c(SET_MESSAGE, &[1268, FOE])]);
    let out = t.translate(&lines(&["tera|mon:Audino,foe,1|type:Fire"]), true);
    assert_eq!(out.commands, vec![c(CHANGE_TYPE, &[FOE, 9 | 9 << 8]), c(SET_MESSAGE, &[1295, FOE, 9])]);
    let out = t.translate(&lines(&["swapsideconditions|from:move:Court Change"]), true);
    assert!(out.commands.is_empty());
    assert_eq!(out.unmapped.len(), 1);
}

#[test]
fn a_move_sealed_by_imprison_says_so() {
    // (m: from the texts) "Snorlax can't use the sealed Tackle!" (set 589: ID, move), as the
    // game's other "can't" lines end: 19 (ID, 0)
    let mut t = battle(&[33, 106]);
    let out = t.translate(&lines(&["cant|mon:Snorlax,me,1|move:Tackle|from:move:Imprison"]), true);
    assert_eq!(out.commands, vec![c(SET_MESSAGE, &[589, ME, TACKLE]), c(SET_CONTINUATION_FLAG, &[ME, 0])]);
    assert_clean(&out);
}
