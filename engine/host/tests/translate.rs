//! The translator: the engine's log lines → the game's server commands.
//!
//! Every test of the old Python spec (`tests/test_engine_translate.py`, removed in Refactor 7 with
//! the Python translator), line for line: the log lines are battler's own (from real runs), the
//! expected commands are what the game's own server sent for the same thing (captured with
//! tools/engine/capture.py; docs/BATTLE_ENGINE.md "Engine 2").

mod common;
use common::ours;

use std::sync::Arc;

use duo_engine_host::lookup::{FormData, Lookup};
use duo_engine_host::scq::{self, Command, id::*};
use duo_engine_host::translate::*;

const TACKLE: u32 = 33;
const TAIL_WHIP: u32 = 39;
const LEER: u32 = 43;
const EMBER: u32 = 52;
const HAIL: u32 = 258;
const ME: u32 = 0; // the game's Pokémon IDs: client 0's first, client 1's first
const FOE: u32 = 12;

/// The Python tests' `NAMES`: a few moves, items and their types.
fn names() -> Lookup {
    let mut l = Lookup::default();
    for (name, id, typ) in [
        ("Tackle", 33, None),
        ("Growl", 45, None),
        ("Leer", 43, None),
        ("Tail Whip", 39, None),
        ("Thunder Wave", 86, Some(12)),
        ("Toxic", 92, Some(3)),
        ("Ember", 52, Some(9)),
        ("Water Gun", 55, Some(10)),
        ("Hail", 258, Some(14)),
        ("Swords Dance", 14, None),
        ("Absorb", 71, Some(11)),
        ("Flamethrower", 53, Some(9)),
        ("Leech Seed", 73, None),
        ("Protect", 182, None),
    ] {
        l.add_move(name, id, typ);
    }
    l.add_ability("Intimidate", 22);
    l.add_item("Leftovers", 234);
    l.add_item("Lum Berry", 157);
    l.add_item("Oran Berry", 155);
    l.add_species("Charizard", 6, 0);
    l
}

/// Commands written the tests' way.
fn c(id: u16, args: &[u32]) -> Command {
    (id, args.to_vec())
}

fn lines(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

fn ids(out: &Output) -> Vec<u16> {
    out.commands.iter().map(|c| c.0).collect()
}

/// A wild single: our Tepig (and Cottonee on the bench) against a Patrat, already sent out.
fn battle(hp: (u32, u32)) -> Translator {
    let me = Player::new(
        "me",
        0,
        0,
        vec![Mon::new("Tepig", 0, &[33, 39, 52, 86]), Mon::new("Cottonee", 1, &[71])],
        vec![0],
        false,
    );
    let foe = Player::new("foe", 1, 1, vec![Mon::new("Patrat", 12, &[33, 43])], vec![1], true);
    let mut t = Translator::new(Arc::new(names()), vec![me, foe]);
    let opening = t.translate(
        &lines(&[
            "battlestart",
            "split|side:1",
            &format!(
                "appear|player:foe|position:1|name:Patrat|health:{}/21|species:Patrat|level:5|gender:M",
                hp.1
            ),
            "appear|player:foe|position:1|name:Patrat|health:100/100|species:Patrat|level:5|gender:M",
            "split|side:0",
            &format!(
                "switch|player:me|position:1|name:Tepig|health:{}/26|species:Tepig|level:7|gender:M",
                hp.0
            ),
            "switch|player:me|position:1|name:Tepig|health:100/100|species:Tepig|level:7|gender:M",
            "turn|turn:1",
        ]),
        false,
    );
    assert!(opening.commands.is_empty());
    t
}

fn wild() -> Translator {
    battle((26, 21))
}

#[test]
fn a_hit_is_the_games_own_stream() {
    // captured: Tepig's Tackle on the wild Patrat, 5 HP
    let out = wild().translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Tackle|target:Patrat,foe,1",
            "split|side:1",
            "damage|mon:Patrat,foe,1|health:16/21",
            "damage|mon:Patrat,foe,1|health:77/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[ME, 0, 1]),
            c(MOVE_USED, &[ME, 0]),
            c(MOVE_MESSAGE, &[ME, TACKLE]),
            c(MOVE_ANIM, &[0, 1, TACKLE, 0]),
            c(SUBTRACT_HP, &[FOE, 5]),
            c(MOVE_DAMAGE_PLURAL, &[1, 1, TACKLE, FOE]),
            c(ADD_MOVE_DAMAGE, &[FOE, ME, 0, 0, TACKLE, 5]),
            c(UPDATE_USED_MOVE, &[ME, 1, 1, 0, TACKLE, TACKLE]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
    assert!(out.unmapped.is_empty());
}

#[test]
fn a_stat_drop_and_the_end_of_the_turn() {
    // captured: the wild Patrat's Leer, then the turn's end
    let out = wild().translate(
        &lines(&[
            "move|mon:Patrat,foe,1|name:Leer",
            "unboost|mon:Tepig,me,1|stat:def|by:1",
            "residual",
            "turn|turn:2",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[FOE, 1, 1]),
            c(MOVE_USED, &[FOE, 1]),
            c(MOVE_MESSAGE, &[FOE, LEER]),
            c(MOVE_ANIM, &[1, 0, LEER, 0]),
            c(STAT_STAGE_DOWN, &[ME, 2, 1]),
            c(LOWER_STAT, &[ME, 2, 1]),
            c(SET_MESSAGE, &[SET_STAT_DOWN, ME, 2, 1]),
            c(UPDATE_USED_MOVE, &[FOE, NO_TARGET, 1, 0, LEER, LEER]),
            c(SET_CONTINUATION_FLAG, &[FOE, 0]),
            c(HIDE_MESSAGE_WINDOW, &[0]),
            c(MOVE_CONDITION_TURN_CHECK, &[2, 36, 3_146_112]),
            c(TURN_CHECK_FIELD, &[0]),
            c(TURN_CHECK, &[ME]),
            c(TURN_CHECK, &[FOE]),
        ]
    );
    assert_eq!(out.turn, Some(2));
}

#[test]
fn miss_fail_and_immune_play_no_animation() {
    let mut t = wild();
    for (raw, message) in [
        (
            ["move|mon:Tepig,me,1|name:Tail Whip|noanim", "miss|mon:Patrat,foe,1"],
            c(SET_MESSAGE, &[SET_AVOIDED, FOE]),
        ),
        (
            ["move|mon:Tepig,me,1|name:Tail Whip|noanim", "fail|mon:Tepig,me,1"],
            c(MESSAGE_STANDARD, &[STD_FAILED]),
        ),
        (
            ["move|mon:Tepig,me,1|name:Thunder Wave|noanim", "immune|mon:Patrat,foe,1"],
            c(SET_MESSAGE, &[SET_NO_AFFECT, FOE]),
        ),
    ] {
        let out = t.translate(&lines(&raw), true);
        assert!(!ids(&out).contains(&MOVE_ANIM));
        assert!(out.commands.contains(&message));
        // the move is recorded as failed (third argument)
        let worked: Vec<u32> =
            out.commands.iter().filter(|c| c.0 == UPDATE_USED_MOVE).map(|c| c.1[2]).collect();
        assert_eq!(worked, vec![0]);
    }
}

#[test]
fn effectiveness_crit_faint_exp_and_win() {
    let out = battle((26, 4)).translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Ember|target:Patrat,foe,1",
            "supereffective|mon:Patrat,foe,1",
            "crit|mon:Patrat,foe,1",
            "split|side:1",
            "damage|mon:Patrat,foe,1|health:0",
            "damage|mon:Patrat,foe,1|health:0",
            "faint|mon:Patrat,foe,1",
            "exp|mon:Tepig,me,1|exp:36",
            "win|side:0",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..],
        [
            c(MOVE_ANIM, &[0, 1, EMBER, 0]),
            c(SUBTRACT_HP, &[FOE, 4]),
            c(MOVE_DAMAGE_PLURAL, &[1, 2, EMBER, FOE]),
            c(MESSAGE_STANDARD, &[STD_SUPER]),
            c(MESSAGE_STANDARD, &[STD_CRIT]),
            c(ADD_MOVE_DAMAGE, &[FOE, ME, 0, 9, EMBER, 4]),
            c(SET_MESSAGE, &[SET_FAINTED, FOE]),
            c(FAINT, &[FOE]),
            c(CURE_MOVE_CONDITION_DEPEND_POKE, &[ME, FOE]),
            c(REMOVE_FIELD_EFFECT_DEPEND, &[FOE]),
            c(UPDATE_USED_MOVE, &[ME, 1, 1, 9, EMBER, EMBER]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
            c(PLAY_WIN_BGM, &[WIN_BGM]),
            c(MESSAGE_STANDARD, &[STD_EXP, ME, 36]),
            c(ACT_3E, &[ME, 0, 0, 0, 0, 0, 0]),
            c(EXPERIENCE, &[ME, 36]),
        ]
    );
    assert_eq!(out.fainted, vec![FOE]);
    assert_eq!(out.exp, vec![(ME, 36)]);
    assert_eq!(out.winner, Some(0));
}

#[test]
fn not_very_effective() {
    let out = wild().translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Ember|target:Patrat,foe,1",
            "resisted|mon:Patrat,foe,1",
            "split|side:1",
            "damage|mon:Patrat,foe,1|health:20/21",
            "damage|mon:Patrat,foe,1|health:96/100",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(MOVE_DAMAGE_PLURAL, &[1, 3, EMBER, FOE])));
    assert!(out.commands.contains(&c(MESSAGE_STANDARD, &[STD_RESISTED])));
}

#[test]
fn status_and_what_it_does_later() {
    let mut t = wild();
    let out = t.translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Thunder Wave|target:Patrat,foe,1",
            "status|mon:Patrat,foe,1|status:Paralysis",
        ]),
        true,
    );
    assert_eq!(
        out.commands[4..8],
        [
            c(SET_MOVE_CONDITION, &[FOE, 1, 1]),
            c(STATUS_ICON, &[FOE, 1]),
            c(ANIM_BY_POS, &[1, 602]),
            c(SET_MESSAGE, &[273, FOE]),
        ]
    );
    let out = t.translate(&lines(&["cant|mon:Patrat,foe,1|from:status:Paralysis"]), true);
    assert_eq!(
        out.commands,
        vec![c(SET_MESSAGE, &[276, FOE]), c(ANIM_BY_POS, &[1, 602]), c(SET_CONTINUATION_FLAG, &[FOE, 0])]
    );
    // badly poisoned: its own "continues" word and icon (captured from Toxic)
    let out = t.translate(&lines(&["status|mon:Tepig,me,1|status:Bad Poison"]), true);
    assert_eq!(
        out.commands,
        vec![
            c(SET_MOVE_CONDITION, &[ME, 5, 7801]),
            c(STATUS_ICON, &[ME, 6]),
            c(ANIM_BY_POS, &[0, 599]),
            c(SET_MESSAGE, &[237, ME]),
        ]
    );
    let out = t.translate(
        &lines(&[
            "residual",
            "split|side:0",
            "damage|mon:Tepig,me,1|from:status:Bad Poison|health:23/26",
            "x",
        ]),
        true,
    );
    assert_eq!(
        out.commands[1..5],
        [
            c(ANIM_BY_POS, &[0, 599]),
            c(SUBTRACT_HP, &[ME, 3]),
            c(SIMPLE_HP, &[ME]),
            c(SET_MESSAGE, &[243, ME])
        ]
    );
    // cured by a Lum Berry: the cure, then the item goes (captured again in round 4 on today's ROM:
    // 42 · 10 · 35 · the text · 19 (ID, 15) · 1E (ID, 0) · 17 · 1B (ID, 8))
    let out = t.translate(
        &lines(&[
            "itemend|mon:Tepig,me,1|item:Lum Berry|eat",
            "curestatus|mon:Tepig,me,1|status:Bad Poison|from:item:Lum Berry",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(USE_ITEM, &[ME]),
            c(CURE_STATUS_CONDITION, &[ME]),
            c(STATUS_ICON, &[ME, 0]),
            c(SET_MESSAGE, &[917, ME, 157]),
            c(SET_CONTINUATION_FLAG, &[ME, 15]),
            c(SET_ITEM, &[ME, 0]),
            c(CONSUME_ITEM, &[ME, 157]),
            c(0x1B, &[ME, 8]),
        ]
    );
    assert_eq!(out.items_used, vec![ME], "an eaten berry is used up");
}

#[test]
fn confusion() {
    let mut t = wild();
    let out = t.translate(&lines(&["start|mon:Tepig,me,1|condition:Confusion"]), true);
    assert_eq!(
        out.commands,
        vec![c(SET_MOVE_CONDITION, &[ME, 6, 196]), c(ANIM_BY_POS, &[0, 603]), c(SET_MESSAGE, &[345, ME])]
    );
    let out = t.translate(
        &lines(&[
            "activate|mon:Tepig,me,1|condition:Confusion",
            "split|side:0",
            "damage|mon:Tepig,me,1|from:Confusion|health:21/26",
            "damage|mon:Tepig,me,1|from:Confusion|health:80/100",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            // captured
            c(ANIM_BY_POS, &[0, 603]),
            c(SET_MESSAGE, &[348, ME]),
            c(CONFUSION_DAMAGE, &[ME]),
            c(SUBTRACT_HP, &[ME, 5]),
            c(SIMPLE_HP, &[ME]),
            c(MESSAGE_STANDARD, &[STD_CONFUSION_HIT, ME]),
        ]
    );
}

#[test]
fn a_switch_uses_the_games_party_order() {
    let mut t = wild();
    let switch = [
        "split|side:0",
        "switch|player:me|position:1|name:Cottonee|health:24/24|species:Cottonee|level:7|gender:M",
        "switch|player:me|position:1|name:Cottonee|health:100/100|species:Cottonee|level:7|gender:M",
    ];
    let out = t.translate(&lines(&switch), true);
    assert_eq!(
        out.commands,
        vec![
            // captured: our member 1 comes in
            c(SWITCH_OUT_MESSAGE, &[0, 0]),
            c(SWITCH_OUT, &[0, 620]),
            c(CURE_MOVE_CONDITION_DEPEND_POKE, &[0, 0]),
            c(CURE_MOVE_CONDITION_DEPEND_POKE, &[12, 0]),
            c(REMOVE_FIELD_EFFECT_DEPEND, &[0]),
            c(SWITCH_OUT_CLEAR, &[0]),
            c(SET_ILLUSION, &[0]),
            c(SWITCH_IN, &[0, 0, 1, 0]),
            c(SWITCH_IN_ACT, &[0, 0, 1, 1]),
        ]
    );
    // the game swapped the two in its party: Tepig is now its member 1
    let back: Vec<String> =
        switch.iter().map(|s| s.replace("Cottonee", "Tepig").replace("24/24", "26/26")).collect();
    let out = t.translate(&back, true);
    assert!(out.commands.contains(&c(SWITCH_IN, &[0, 0, 1, 0])));
    assert!(out.commands.contains(&c(SWITCH_OUT_CLEAR, &[1])));
    // and the Pokémon on the field is found by its place again
    let out = t.translate(&lines(&["move|mon:Tepig,me,1|name:Tackle|target:Patrat,foe,1"]), true);
    assert_eq!(out.commands[0], c(SUBTRACT_PP, &[ME, 0, 1]));
}

#[test]
fn weather_starts_hurts_and_ends() {
    let mut t = wild();
    let out = t.translate(&lines(&["move|mon:Tepig,me,1|name:Hail", "weather|weather:Hail"]), true);
    assert_eq!(out.commands[3..5], [c(MOVE_ANIM, &[0, NO_TARGET, HAIL, 0]), c(WEATHER_START, &[3, 5])]); // captured
    let out = t.translate(
        &lines(&[
            "residual",
            "weather|weather:Hail|residual",
            "split|side:0",
            "damage|mon:Tepig,me,1|from:weather:Hail|health:25/26",
            "damage|mon:Tepig,me,1|from:weather:Hail|health:96/100",
            "split|side:1",
            "damage|mon:Patrat,foe,1|from:weather:Hail|health:20/21",
            "damage|mon:Patrat,foe,1|from:weather:Hail|health:95/100",
            "turn|turn:2",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            // captured
            c(HIDE_MESSAGE_WINDOW, &[0]),
            c(SET_MESSAGE, &[399, ME]),
            c(ANIM_BY_POS, &[0, 656]),
            c(SUBTRACT_HP, &[ME, 1]),
            c(SIMPLE_HP, &[ME]),
            c(SET_MESSAGE, &[399, FOE]),
            c(ANIM_BY_POS, &[1, 656]),
            c(SUBTRACT_HP, &[FOE, 1]),
            c(SIMPLE_HP, &[FOE]),
            c(SIMPLE_ANIM, &[597]),
            c(MOVE_CONDITION_TURN_CHECK, &[2, 36, 3_146_112]),
            c(TURN_CHECK_FIELD, &[0]),
            c(TURN_CHECK, &[ME]),
            c(TURN_CHECK, &[FOE]),
        ]
    );
    let out = t.translate(&lines(&["residual", "clearweather|weather:Hail", "turn|turn:3"]), true);
    assert!(out.commands.contains(&c(WEATHER_END, &[3])));
}

#[test]
fn heals_drain_leftovers_and_a_berry() {
    let mut t = battle((10, 21));
    let out = t.translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Absorb|target:Patrat,foe,1",
            "split|side:1",
            "damage|mon:Patrat,foe,1|health:20/21",
            "x",
            "split|side:0",
            "heal|mon:Tepig,me,1|from:Drain|of:Patrat,foe,1|health:11/26",
            "x",
        ]),
        true,
    );
    assert_eq!(
        out.commands[7..11],
        [c(ANIM_BY_POS, &[0, 611]), c(ADD_HP, &[ME, 1]), c(SIMPLE_HP, &[ME]), c(SET_MESSAGE, &[899, FOE])]
    ); // captured
    let out = t.translate(
        &lines(&["split|side:0", "heal|mon:Tepig,me,1|from:item:Leftovers|health:12/26", "x"]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(USE_ITEM, &[ME]),
            c(ANIM_BY_POS, &[0, 611]),
            c(ADD_HP, &[ME, 1]),
            c(SIMPLE_HP, &[ME]),
            c(SET_MESSAGE, &[SET_ITEM_LITTLE_HP, ME, 234]),
        ]
    );
    let out = t.translate(
        &lines(&[
            "itemend|mon:Tepig,me,1|item:Oran Berry|eat",
            "split|side:0",
            "heal|mon:Tepig,me,1|from:item:Oran Berry|health:22/26",
            "x",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            // captured (an Oran Berry; round 4 on today's ROM: the item leaves after its effect)
            c(USE_ITEM, &[ME]),
            c(ANIM_BY_POS, &[0, 611]),
            c(ADD_HP, &[ME, 10]),
            c(SIMPLE_HP, &[ME]),
            c(SET_MESSAGE, &[908, ME, 155]),
            c(SET_CONTINUATION_FLAG, &[ME, 15]),
            c(SET_ITEM, &[ME, 0]),
            c(CONSUME_ITEM, &[ME, 155]),
            c(0x1B, &[ME, 8]),
        ]
    );
}

#[test]
fn an_ability_shows_its_banner() {
    let out = wild().translate(
        &lines(&[
            "activate|mon:Patrat,foe,1|ability:Intimidate",
            "unboost|mon:Tepig,me,1|stat:atk|by:1|from:ability:Intimidate|of:Patrat,foe,1",
        ]),
        true,
    );
    // captured (Intimidate coming in): the banner stays up while its effect plays
    assert_eq!(
        out.commands,
        vec![
            c(ABILITY_POPUP_IN, &[FOE]),
            c(STAT_STAGE_DOWN, &[ME, 1, 1]),
            c(LOWER_STAT, &[ME, 1, 1]),
            c(SET_MESSAGE, &[SET_STAT_DOWN, ME, 1, 1]),
            c(ABILITY_POPUP_OUT, &[FOE]),
        ]
    );
}

#[test]
fn a_stat_that_cannot_go_higher() {
    let out = wild().translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Swords Dance|noanim",
            "boost|mon:Tepig,me,1|stat:atk|by:0",
            "fail|mon:Tepig,me,1",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(SET_MESSAGE, &[SET_STAT_MAX, ME, 1])));
    assert!(!out.commands.contains(&c(MESSAGE_STANDARD, &[STD_FAILED])));
}

/// Our Charizard with its stone against a wild Patrat, both out, a Tepig on the bench.
fn charizard() -> Translator {
    let mut l = Lookup::default();
    l.add_move("Flamethrower", 53, None);
    l.add_item("Charizardite X", 641);
    l.add_species("Charizard-Mega-X", 6, 1);
    l.add_species("Charizard", 6, 0);
    let base = duo_engine::party::Stats { hp: 78, atk: 130, def: 111, spe: 100, spa: 130, spd: 85 };
    l.form_data
        .insert((6, 1), FormData { types: [9, 15], base, abilities: vec![181, 0, 0], ..Default::default() });
    let zard = Mon { hp: 138, max_hp: 138, species: 6, level: 50, ..Mon::new("Charizard", 0, &[53]) };
    let tepig = Mon { hp: 21, max_hp: 21, ..Mon::new("Tepig", 1, &[33]) };
    let me = Player::new("me", 0, 0, vec![zard, tepig], vec![0], false);
    let foe = Player::new(
        "foe",
        1,
        1,
        vec![Mon { hp: 21, max_hp: 21, ..Mon::new("Patrat", 12, &[33]) }],
        vec![1],
        false,
    );
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "split|side:0",
            "switch|player:me|position:1|name:Charizard|health:138/138|species:Charizard|level:50|gender:M",
            "x",
            "split|side:1",
            "switch|player:foe|position:1|name:Patrat|health:21/21|species:Patrat|level:5|gender:M",
            "x",
        ]),
        false,
    );
    t
}

fn mega_evolves(t: &mut Translator) -> Output {
    t.translate(
        &lines(&[
            "split|side:0",
            "specieschange|player:me|position:1|name:Charizard|health:138/138|species:Charizard-Mega-X|level:50|gender:M",
            "specieschange|player:me|position:1|name:Charizard|health:100/100|species:Charizard-Mega-X|level:50|gender:M",
            "mega|mon:Charizard,me,1|species:Charizard-Mega-X|from:item:Charizardite X",
        ]),
        true,
    )
}

#[test]
fn mega_evolution_sends_the_new_forms_numbers() {
    // in game (2026-11-29): the stone's message, the sprite changes (4F), then the clients' copy
    // gets the Mega's stats (13: captured from Power Trick), types (16: Soak), ability (1D)
    let out = mega_evolves(&mut charizard());
    assert_eq!(
        out.commands,
        vec![
            c(SET_MESSAGE, &[ours("set", "mega_reacting"), 0, 641]),
            c(CHANGE_FORM, &[0, 1]),
            // level 50, IVs 31, no EVs, neutral nature: Attack 150, Defense 131, Sp. Atk 150, Sp. Def 105, Speed 120
            c(SET_REAL_STAT, &[0, 8, 150]),
            c(SET_REAL_STAT, &[0, 9, 131]),
            c(SET_REAL_STAT, &[0, 10, 150]),
            c(SET_REAL_STAT, &[0, 11, 105]),
            c(SET_REAL_STAT, &[0, 12, 120]),
            c(CHANGE_TYPE, &[0, 9 | 15 << 8]),
            c(CHANGE_ABILITY, &[0, 181]),
            c(SET_MESSAGE, &[ours("set", "mega_evolved_into"), 0, 0]), // both blanks are the Pokémon
        ]
    );
    assert!(out.unmapped.is_empty());
    assert_eq!(out.megas, vec![0]);
    assert_eq!(scq::decode(&scq::encode(&out.commands).unwrap()).unwrap(), out.commands);
}

#[test]
fn a_fainted_mega_turns_back_when_it_next_comes_out() {
    // in game (2026-12-24, Elesa's Ampharos): 4F after the faint read the fallen Mega's freed sprite
    // and crashed the game
    let mut t = charizard();
    mega_evolves(&mut t);
    let out = t.translate(
        &lines(&[
            "split|side:0",
            "damage|mon:Charizard,me,1|health:0",
            "x",
            "faint|mon:Charizard,me,1",
            "revertmega|mon:Charizard,me,1|species:Charizard|from:Faint",
        ]),
        true,
    );
    assert_eq!(out.fainted, vec![0]);
    assert!(!out.commands.iter().any(|c| c.0 == CHANGE_FORM), "{}", scq::show(&out.commands));
    let out = t.translate(
        &lines(&[
            "split|side:0",
            "switch|player:me|position:1|name:Tepig|health:21/21|species:Tepig|level:5|gender:M",
            "x",
        ]),
        true,
    );
    assert!(!out.commands.iter().any(|c| c.0 == CHANGE_FORM), "{}", scq::show(&out.commands));
    // revived and sent out again: now it has a sprite to change
    let again =
        "switch|player:me|position:1|name:Charizard|health:69/138|species:Charizard|level:50|gender:M";
    let out = t.translate(&lines(&["split|side:0", again, "x"]), true);
    let at = |id| out.commands.iter().position(|c| c.0 == id);
    assert!(out.commands.contains(&c(CHANGE_FORM, &[0, 0])), "{}", scq::show(&out.commands));
    assert!(at(SWITCH_IN_ACT) < at(CHANGE_FORM), "{}", scq::show(&out.commands));
}

#[test]
fn a_nature_changes_the_mega_stats() {
    let mon = Mon { level: 36, nature: 1, ..Mon::new("X", 0, &[]) }; // Lonely: Attack up, Defense down
    let base = duo_engine::party::Stats { hp: 78, atk: 130, def: 111, spe: 100, spa: 130, spd: 85 };
    assert_eq!(mon.stats_as(&base), [119, 86, 109, 77, 88]); // Attack, Defense, Sp. Atk, Sp. Def, Speed
}

#[test]
fn the_fainted_pokemons_replacement_comes_into_an_empty_place() {
    // captured: our Tepig fainted, "Use next Pokémon", Cottonee picked: 2A · 12 (0, 0, 1, 1) · 3D
    let mut t = battle((1, 21));
    let out = t.translate(
        &lines(&[
            "move|mon:Patrat,foe,1|name:Tackle|target:Tepig,me,1",
            "split|side:0",
            "damage|mon:Tepig,me,1|health:0",
            "x",
            "faint|mon:Tepig,me,1",
            "residual",
        ]),
        true,
    );
    assert_eq!(out.fainted, vec![ME]);
    let out = t.translate(
        &lines(&[
            "split|side:0",
            "switch|player:me|position:1|name:Cottonee|health:19/19|species:Cottonee|level:5|gender:M",
            "x",
            "turn|turn:2",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![c(SET_ILLUSION, &[0]), c(SWITCH_IN, &[0, 0, 1, 1]), c(SWITCH_IN_ACT, &[0, 0, 1, 1])]
    );
}

#[test]
fn running_away_calls_nobody_back() {
    // the engine writes `switchout` before `escaped`; the game's server sends the message alone
    let out =
        wild().translate(&lines(&["switchout|mon:Tepig,me,1", "escaped|player:me", "win|side:1"]), true);
    assert_eq!(out.commands, vec![c(MESSAGE_STANDARD_SE, &[STD_GOT_AWAY, SE_RUN])]);
    assert!(out.escaped);
}

#[test]
fn running_away_from_a_double_calls_nobody_back() {
    // battler calls back every Pokémon of the player who ran: two in a double (or a battle
    // together, where both people's places are one engine player). Found 2026-12-01: the first one
    // was still called back on the screen.
    let out = doubles().translate(
        &lines(&[
            "switchout|mon:Tepig,me,1",
            "switchout|mon:Cottonee,me,2",
            "escaped|player:me",
            "win|side:1",
        ]),
        true,
    );
    assert_eq!(out.commands, vec![c(MESSAGE_STANDARD_SE, &[STD_GOT_AWAY, SE_RUN])]);
    assert!(out.escaped);
}

#[test]
fn flinch_and_leech_seed() {
    let mut t = wild();
    // captured: Fake Out, then the flinch is its message alone
    let out = t.translate(&lines(&["cant|mon:Patrat,foe,1|from:Flinch"]), true);
    assert_eq!(out.commands, vec![c(SET_MESSAGE, &[363, FOE]), c(SET_CONTINUATION_FLAG, &[FOE, 0])]);
    // captured: Leech Seed = condition 18, "was seeded!"; each turn the seed's animation, the HP, the message
    let out = t.translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Leech Seed|target:Patrat,foe,1",
            "start|mon:Patrat,foe,1|move:Leech Seed",
            "residual",
            "split|side:1",
            "damage|mon:Patrat,foe,1|from:move:Leech Seed|health:16/21",
            "x",
            "turn|turn:2",
        ]),
        true,
    );
    assert_eq!(out.commands[4..6], [c(SET_MOVE_CONDITION, &[FOE, 18, 1]), c(SET_MESSAGE, &[607, FOE])]);
    let k = ids(&out).iter().position(|&i| i == ANIM_BY_VECTOR).unwrap();
    assert_eq!(
        out.commands[k..k + 4],
        [
            c(ANIM_BY_VECTOR, &[0, 1, 629]),
            c(SUBTRACT_HP, &[FOE, 5]),
            c(SIMPLE_HP, &[FOE]),
            c(SET_MESSAGE, &[610, FOE])
        ]
    );
    assert!(out.unmapped.is_empty());
    // the seeder's HP, when it gains any: the bar only (the message was said)
    t.players[0].mons[0].hp = 20;
    let out = t.translate(
        &lines(&[
            "split|side:0",
            "heal|mon:Tepig,me,1|from:move:Leech Seed|of:Patrat,foe,1|health:25/26",
            "x",
        ]),
        true,
    );
    assert_eq!(out.commands, vec![c(ADD_HP, &[ME, 5]), c(SIMPLE_HP, &[ME])]);
}

#[test]
fn held_items_that_hurt() {
    let mut t = wild();
    // captured: Rocky Helmet after a Tackle, Life Orb after the holder's move
    let out = t.translate(
        &lines(&[
            "split|side:1",
            "damage|mon:Patrat,foe,1|from:item:Rocky Helmet|of:Tepig,me,1|health:15/21",
            "x",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![c(SUBTRACT_HP, &[FOE, 6]), c(SIMPLE_HP, &[FOE]), c(SET_MESSAGE, &[424, FOE])]
    );
    let out = t.translate(
        &lines(&["split|side:0", "damage|mon:Tepig,me,1|from:item:Life Orb|health:23/26", "x"]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![c(SUBTRACT_HP, &[ME, 3]), c(SIMPLE_HP, &[ME]), c(SET_MESSAGE, &[1013, ME])]
    );
}

#[test]
fn protect_counts_its_uses() {
    let mut t = wild();
    // captured (a foe's Protect): 25 (ID, 3, 0) · the move · 25 (ID, 3, 1) · "protected itself!"
    let protect = lines(&[
        "move|mon:Patrat,foe,1|name:Protect|target:Patrat,foe,1",
        "singleturn|mon:Patrat,foe,1|move:Protect",
    ]);
    let out = t.translate(&protect, true);
    assert_eq!(out.commands[0], c(SET_POKE_COUNTER, &[FOE, 3, 0]));
    assert_eq!(
        out.commands[4..7],
        [c(MOVE_ANIM, &[1, 1, 182, 0]), c(SET_POKE_COUNTER, &[FOE, 3, 1]), c(SET_MESSAGE, &[517, FOE])]
    );
    let out = t.translate(&protect, true);
    assert!(out.commands.contains(&c(SET_POKE_COUNTER, &[FOE, 3, 2])));
    assert!(!out.commands.contains(&c(SET_POKE_COUNTER, &[FOE, 3, 0])));
}

#[test]
fn one_hit_of_a_multi_hit_move_says_no_count() {
    assert!(wild().translate(&lines(&["hitcount|hits:1"]), true).commands.is_empty()); // captured
    assert_eq!(
        wild().translate(&lines(&["hitcount|hits:3"]), true).commands,
        vec![c(MESSAGE_STANDARD, &[STD_HIT_TIMES, 3])]
    );
}

#[test]
fn a_multi_hit_moves_later_hits_are_animated_too() {
    let out = wild().translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Tackle|target:Patrat,foe,1",
            "split|side:1",
            "damage|mon:Patrat,foe,1|health:19/21",
            "x",
            "animatemove|mon:Tepig,me,1|name:Tackle|target:Patrat,foe,1",
            "split|side:1",
            "damage|mon:Patrat,foe,1|health:17/21",
            "x",
            "hitcount|hits:2",
        ]),
        true,
    );
    let names = ids(&out);
    assert_eq!(names.iter().filter(|&&i| i == MOVE_ANIM).count(), 2);
    assert_eq!(names.iter().filter(|&&i| i == MOVE_DAMAGE_PLURAL).count(), 2);
    // round 4 (captured: Double Kick): "Hit 2 times!", then 4D (the user's position, 657)
    assert_eq!(out.commands[out.commands.len() - 4], c(MESSAGE_STANDARD, &[STD_HIT_TIMES, 2]));
    assert_eq!(out.commands[out.commands.len() - 3], c(ANIM_BY_POS, &[0, 657]));
    assert!(out.unmapped.is_empty());
}

#[test]
fn tailwind_is_its_message_with_the_side() {
    // captured: our Cottonee's Tailwind = `5A 140 0`, no state command
    assert_eq!(
        wild().translate(&lines(&["sidestart|side:0|move:Tailwind"]), true).commands,
        vec![c(MESSAGE_STANDARD, &[140, 0])]
    );
}

/// A double trainer battle: Tepig (ID 0, position 0) and Cottonee (1, position 2) against
/// Croagunk (12, position 1) and Yamask (13, position 3), as the game numbers them (captured).
fn doubles() -> Translator {
    let mut l = Lookup::default();
    l.add_move("Razor Leaf", 75, Some(11));
    l.add_move("Tail Whip", 39, None);
    l.add_move("Poison Jab", 398, Some(3));
    l.add_move("Tackle", 33, None);
    let me = Player::new(
        "me",
        0,
        0,
        vec![Mon::new("Tepig", 0, &[33, 39]), Mon::new("Cottonee", 1, &[75])],
        vec![0, 2],
        false,
    );
    let foe = Player::new(
        "foe",
        1,
        1,
        vec![Mon::new("Croagunk", 12, &[398]), Mon::new("Yamask", 13, &[])],
        vec![1, 3],
        false,
    );
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "switch|player:me|position:1|name:Tepig|health:26/26|species:Tepig|level:7|gender:M",
            "switch|player:me|position:2|name:Cottonee|health:19/19|species:Cottonee|level:5|gender:M",
            "switch|player:foe|position:1|name:Croagunk|health:19/19|species:Croagunk|level:4|gender:M",
            "switch|player:foe|position:2|name:Yamask|health:18/18|species:Yamask|level:4|gender:M",
            "turn|turn:1",
        ]),
        false,
    );
    t
}

/// Card azngzijr (2026-12-05, seen in game): `3B SwitchOutMessage` names the Pokémon by its ID.
/// Sending the place made a double's recall after a switch say "Serperior, come back!" for the
/// Samurott that had replaced it (Serperior = ID 1 = the right place's number), and a foe's
/// place 0 would name our ID 0.
#[test]
fn a_recall_message_names_the_leaving_pokemon_by_its_id() {
    let me = Player::new(
        "me",
        0,
        0,
        vec![Mon::new("Tepig", 0, &[33]), Mon::new("Cottonee", 1, &[33]), Mon::new("Charizard", 2, &[33])],
        vec![0, 2],
        false,
    );
    let foe = Player::new(
        "foe",
        1,
        1,
        vec![Mon::new("Croagunk", 12, &[33]), Mon::new("Yamask", 13, &[33]), Mon::new("Patrat", 14, &[33])],
        vec![1, 3],
        false,
    );
    let mut t = Translator::new(Arc::new(names()), vec![me, foe]);
    t.translate(
        &lines(&[
            "switch|player:me|position:1|name:Tepig|health:26/26|species:Tepig|level:7|gender:M",
            "switch|player:me|position:2|name:Cottonee|health:19/19|species:Cottonee|level:5|gender:M",
            "switch|player:foe|position:1|name:Croagunk|health:19/19|species:Croagunk|level:4|gender:M",
            "switch|player:foe|position:2|name:Yamask|health:18/18|species:Yamask|level:4|gender:M",
            "turn|turn:1",
        ]),
        false,
    );
    let out_msgs = |out: &Output| -> Vec<Command> {
        out.commands.iter().filter(|c| c.0 == SWITCH_OUT_MESSAGE).cloned().collect()
    };
    // Cottonee (ID 1, our right place) out, Charizard (ID 2) in
    let out = t.translate(
        &lines(&[
            "switch|player:me|position:2|name:Charizard|health:40/40|species:Charizard|level:9|gender:M",
        ]),
        true,
    );
    assert_eq!(out_msgs(&out), vec![c(SWITCH_OUT_MESSAGE, &[0, 1])]);
    // Charizard dragged out from the same place: its own ID, not the place's (1 = Cottonee)
    let out = t.translate(
        &lines(&["drag|player:me|position:2|name:Cottonee|health:19/19|species:Cottonee|level:5|gender:M"]),
        true,
    );
    assert_eq!(out_msgs(&out), vec![c(SWITCH_OUT_MESSAGE, &[0, 2])]);
    // the foe's left Croagunk (ID 12) out: "withdrew Croagunk", never our ID 0
    let out = t.translate(
        &lines(&["switch|player:foe|position:1|name:Patrat|health:21/21|species:Patrat|level:5|gender:M"]),
        true,
    );
    assert_eq!(out_msgs(&out), vec![c(SWITCH_OUT_MESSAGE, &[1, 12])]);
}

#[test]
fn doubles_a_spread_move_is_one_bar_command() {
    // captured: Cottonee's Razor Leaf on both foes (1 and 4 HP; the Croagunk resists)
    let out = doubles().translate(
        &lines(&[
            "move|mon:Cottonee,me,2|name:Razor Leaf|spread:Croagunk,foe,1;Yamask,foe,2",
            "resisted|mon:Croagunk,foe,1",
            "split|side:1",
            "damage|mon:Croagunk,foe,1|health:18/19",
            "x",
            "split|side:1",
            "damage|mon:Yamask,foe,2|health:14/18",
            "x",
        ]),
        true,
    );
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[1, 0, 1]),
            c(MOVE_USED, &[1, 0]),
            c(MOVE_MESSAGE, &[1, 75]),
            c(MOVE_ANIM, &[2, 6, 75, 0]),
            c(SUBTRACT_HP, &[12, 1]),
            c(SUBTRACT_HP, &[13, 4]),
            c(MOVE_DAMAGE_PLURAL, &[2, 3, 75, 12, 13]),
            c(SET_MESSAGE, &[15, 12]), // "It's not very effective on the foe's Croagunk."
            c(ADD_MOVE_DAMAGE, &[12, 1, 2, 11, 75, 1]),
            c(ADD_MOVE_DAMAGE, &[13, 1, 2, 11, 75, 4]),
            c(UPDATE_USED_MOVE, &[1, 6, 1, 11, 75, 75]),
            c(SET_CONTINUATION_FLAG, &[1, 0]),
        ]
    );
    assert_eq!(scq::decode(&scq::encode(&out.commands).unwrap()).unwrap(), out.commands);
}

#[test]
fn doubles_a_spread_stat_drop_and_a_target_across() {
    let mut t = doubles();
    // captured: Tepig's Tail Whip on both foes
    let out = t.translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Tail Whip|spread:Croagunk,foe,1;Yamask,foe,2",
            "unboost|mon:Croagunk,foe,1|stat:def|by:1",
            "unboost|mon:Yamask,foe,2|stat:def|by:1",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..],
        [
            c(MOVE_ANIM, &[0, 6, TAIL_WHIP, 0]),
            c(STAT_STAGE_DOWN, &[12, 2, 1]),
            c(LOWER_STAT, &[12, 2, 1]),
            c(SET_MESSAGE, &[90, 12, 2, 1]),
            c(STAT_STAGE_DOWN, &[13, 2, 1]),
            c(LOWER_STAT, &[13, 2, 1]),
            c(SET_MESSAGE, &[90, 13, 2, 1]),
            c(UPDATE_USED_MOVE, &[0, 6, 1, 0, TAIL_WHIP, TAIL_WHIP]),
            c(SET_CONTINUATION_FLAG, &[0, 0]),
        ]
    );
    // captured: the Croagunk's Poison Jab (position 1) on our Cottonee (position 2), super effective, a faint
    let out = t.translate(
        &lines(&[
            "move|mon:Croagunk,foe,1|name:Poison Jab|target:Cottonee,me,2",
            "supereffective|mon:Cottonee,me,2",
            "split|side:0",
            "damage|mon:Cottonee,me,2|health:0",
            "x",
            "faint|mon:Cottonee,me,2",
        ]),
        true,
    );
    assert_eq!(
        out.commands[3..],
        [
            c(MOVE_ANIM, &[1, 2, 398, 0]),
            c(SUBTRACT_HP, &[1, 19]),
            c(MOVE_DAMAGE_PLURAL, &[1, 2, 398, 1]),
            c(MESSAGE_STANDARD, &[78]),
            c(ADD_MOVE_DAMAGE, &[1, 12, 1, 3, 398, 19]),
            c(SET_MESSAGE, &[0, 1]),
            c(FAINT, &[1]),
            c(CURE_MOVE_CONDITION_DEPEND_POKE, &[0, 1]),
            c(CURE_MOVE_CONDITION_DEPEND_POKE, &[12, 1]),
            c(CURE_MOVE_CONDITION_DEPEND_POKE, &[13, 1]),
            c(REMOVE_FIELD_EFFECT_DEPEND, &[1]),
            c(UPDATE_USED_MOVE, &[12, 2, 1, 3, 398, 398]),
            c(SET_CONTINUATION_FLAG, &[12, 0]),
        ]
    );
}

#[test]
fn each_command_knows_its_line() {
    let out = wild().translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Tackle|target:Patrat,foe,1",
            "crit|mon:Patrat,foe,1",
            "split|side:1",
            "damage|mon:Patrat,foe,1|health:16/21",
            "x",
        ]),
        true,
    );
    let rows = out.by_line();
    let kinds: Vec<&str> = rows.iter().map(|r| r.0.split('|').next().unwrap()).collect();
    assert_eq!(kinds, ["move", "crit", "damage"]);
    assert_eq!(rows[0].1, 0);
    assert_eq!(
        rows[0].2.iter().take(4).map(|c| c.0).collect::<Vec<_>>(),
        [SUBTRACT_PP, MOVE_USED, MOVE_MESSAGE, MOVE_ANIM]
    );
    assert_eq!((rows[1].1, rows[1].2.len()), (4, 0)); // said with the damage, shown when the damage is
    assert_eq!(rows[2].1, 4);
    assert_eq!(
        rows[2].2.iter().map(|c| c.0).collect::<Vec<_>>(),
        [SUBTRACT_HP, MOVE_DAMAGE_PLURAL, MESSAGE_STANDARD, ADD_MOVE_DAMAGE]
    );
}

#[test]
fn lines_without_a_mapping_are_reported_not_dropped() {
    // (Gravity was the example here until round 4 mapped it, Mud Sport until Engine 8)
    let out = wild()
        .translate(&lines(&["fieldstart|move:Magnet Bomb", "info|battletype:Singles", "continue"]), true);
    assert!(out.commands.is_empty());
    assert_eq!(
        out.unmapped.iter().map(|u| u.0.as_str()).collect::<Vec<_>>(),
        ["fieldstart|move:Magnet Bomb"]
    );
}

#[test]
fn everything_it_writes_packs_with_the_games_formats() {
    let mut t = battle((20, 21));
    let out = t.translate(
        &lines(&[
            "move|mon:Tepig,me,1|name:Ember|target:Patrat,foe,1",
            "supereffective|mon:Patrat,foe,1",
            "crit|mon:Patrat,foe,1",
            "split|side:1",
            "damage|mon:Patrat,foe,1|health:9/21",
            "x",
            "status|mon:Patrat,foe,1|status:Burn",
            "move|mon:Patrat,foe,1|name:Leer",
            "unboost|mon:Tepig,me,1|stat:def|by:1",
            "residual",
            "weather|weather:Hail|residual",
            "split|side:1",
            "damage|mon:Patrat,foe,1|from:status:Burn|health:7/21",
            "x",
            "split|side:0",
            "heal|mon:Tepig,me,1|from:item:Leftovers|health:21/26",
            "x",
            "split|side:0",
            "switch|player:me|position:1|name:Cottonee|health:24/24|species:Cottonee|level:7|gender:M",
            "x",
            "activate|mon:Cottonee,me,1|ability:Intimidate",
            "split|side:1",
            "damage|mon:Patrat,foe,1|from:status:Burn|health:0",
            "x",
            "faint|mon:Patrat,foe,1",
            "exp|mon:Cottonee,me,1|exp:300",
            "win|side:0",
        ]),
        true,
    );
    let data = scq::encode(&out.commands).unwrap();
    assert_eq!(scq::decode(&data).unwrap(), out.commands);
    assert!(data.len() < 3000); // one adapter command's room
}

#[test]
fn a_knocked_off_item_is_not_used_up() {
    // ours (not in the Python version): Gen 5 gives an item taken by a move back after the battle
    let out = wild().translate(
        &lines(&["itemend|mon:Tepig,me,1|item:Oran Berry|from:move:Knock Off|of:Patrat,foe,1"]),
        true,
    );
    assert!(out.items_used.is_empty());
}
