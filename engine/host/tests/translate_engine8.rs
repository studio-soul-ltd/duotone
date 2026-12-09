//! The translator, Engine 8: newer moves and effects in the game's own words
//! (docs/BATTLE_ENGINE.md "Engine 8"; engine/host/src/translate/engine8.rs).
//!
//! The log lines are battler's own (the sweep's battles: engine/host/examples/sweep.rs over
//! tools/engine/sweep_all_pool.py's pool); the expected commands follow the captured cases they're
//! like (none of these can be captured: the game's own server never sends them). Message numbers
//! come from the game's battle texts (file 18 / 19) and ours (src/text/battle.json).

use std::sync::Arc;

use duo_engine_host::lookup::{Lookup, anim_move, stand_ins, state_move};
use duo_engine_host::scq::{Command, id::*};
use duo_engine_host::translate::*;

const ME: u32 = 0;
const FOE: u32 = 12;

fn c(id: u16, args: &[u32]) -> Command {
    (id, args.to_vec())
}

fn lines(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

/// A number from src/text/battle.json (what the build appends and the translator sends).
fn ours(part: &str, key: &str) -> u32 {
    let v: serde_json::Value = serde_json::from_str(include_str!("../../../src/text/battle.json")).unwrap();
    v[part][key]["line"].as_u64().unwrap() as u32
}

/// Our Sylveon against a wild Zigzagoon, both out (ours at position 0, the foe at 1).
fn battle(moves: &[u16]) -> Translator {
    let mut l = Lookup::default();
    for (name, id, typ) in [
        ("Tackle", 33, None),
        ("Fairy Wind", 584, Some(17)),
        ("Moonblast", 585, Some(17)),
        ("Phantom Force", 566, Some(7)),
        ("Infestation", 611, Some(6)),
        ("Foresight", 193, None),
        ("Thunder Fang", 422, Some(12)),
        ("Metronome", 118, None),
        ("Explosion", 153, None),
    ] {
        l.add_move(name, id, typ);
    }
    l.add_item("Chilan Berry", 200);
    l.add_item("Jaboca Berry", 211);
    l.add_item("Oran Berry", 155);
    l.add_ability("Solar Power", 94);
    l.add_ability("Forewarn", 108);
    l.add_ability("Damp", 6);
    l.add_ability("Pickup", 53);
    let me = Player::new(
        "me",
        0,
        0,
        vec![Mon::new("Sylveon", ME, moves), Mon::new("Sylveon 2", ME + 1, &[33])],
        vec![0],
        false,
    );
    let foe = Player::new("foe", 1, 1, vec![Mon::new("Zigzagoon", FOE, &[33])], vec![1], true);
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "appear|player:foe|position:1|name:Zigzagoon|health:120/120|species:Zigzagoon|level:30|gender:F",
            "switch|player:me|position:1|name:Sylveon|health:150/150|species:Sylveon|level:30|gender:F",
            "turn|turn:1",
        ]),
        false,
    );
    t
}

fn clean(out: &Output) {
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
}

#[test]
fn the_stand_in_table_covers_every_move_past_the_games_animations() {
    let t = stand_ins();
    assert_eq!(t.last_animated, 559);
    for n in 560..=621 {
        let s = t.by_number.get(&n).unwrap_or_else(|| panic!("move {n} has no stand-in"));
        assert!((1..=559).contains(&s.stand_in), "move {n}: stand-in {}", s.stand_in);
    }
    for (k, s) in &t.by_name {
        assert!((1..=559).contains(&s.stand_in), "{k}: stand-in {}", s.stand_in);
        assert!(s.number == 0 || s.number > 621, "{k}: number {}", s.number);
    }
    // our own animations stay ours; the stand-in only past 559
    assert_eq!(anim_move(33, "Tackle"), 33);
    assert_eq!(anim_move(584, "Fairy Wind"), 16); // Gust
    assert_eq!(anim_move(0, "Zing Zap"), 209); // Spark
    assert_eq!(state_move(584), 584);
    let zing = t.by_name["zingzap"];
    assert_eq!(state_move(zing.number), 209, "a 622+ move gets its stand-in's number in the state");
}

#[test]
fn a_gen_6_move_plays_its_stand_in_animation_and_keeps_its_own_name() {
    let mut t = battle(&[584]);
    let out = t.translate(
        &lines(&[
            "move|mon:Sylveon,me,1|name:Fairy Wind|target:Zigzagoon,foe,1",
            "split|side:1",
            "damage|mon:Zigzagoon,foe,1|health:90/120",
            "damage|mon:Zigzagoon,foe,1|health:75/100",
        ]),
        true,
    );
    clean(&out);
    assert_eq!(
        out.commands,
        vec![
            c(SUBTRACT_PP, &[ME, 0, 1]),
            c(MOVE_USED, &[ME, 0]),
            c(MOVE_MESSAGE, &[ME, 584]),  // "Sylveon used Fairy Wind!"
            c(MOVE_ANIM, &[0, 1, 16, 0]), // Gust's animation
            c(SUBTRACT_HP, &[FOE, 30]),
            c(MOVE_DAMAGE_PLURAL, &[1, 1, 584, FOE]),
            c(ADD_MOVE_DAMAGE, &[FOE, ME, 0, 17, 584, 30]),
            c(UPDATE_USED_MOVE, &[ME, 1, 1, 17, 584, 584]),
            c(SET_CONTINUATION_FLAG, &[ME, 0]),
        ]
    );
}

#[test]
fn a_move_only_metronome_calls_is_named_past_ours_and_animated_by_its_stand_in() {
    let zing = stand_ins().by_name["zingzap"];
    let mut t = battle(&[118]);
    let out = t.translate(
        &lines(&[
            "move|mon:Sylveon,me,1|name:Metronome|target:Sylveon,me,1",
            "move|mon:Sylveon,me,1|name:Zing Zap|target:Zigzagoon,foe,1|from:move:Metronome",
            "split|side:1",
            "damage|mon:Zigzagoon,foe,1|health:60/120",
            "damage|mon:Zigzagoon,foe,1|health:50/100",
        ]),
        true,
    );
    let said: Vec<&Command> =
        out.commands.iter().filter(|(cmd, _)| *cmd == MOVE_MESSAGE || *cmd == MOVE_ANIM).collect();
    assert!(said.contains(&&c(MOVE_MESSAGE, &[ME, u32::from(zing.number)])), "{said:?}");
    assert!(said.contains(&&c(MOVE_ANIM, &[0, 1, 209, 0])), "{said:?}");
    assert!(
        out.commands.contains(&c(MOVE_DAMAGE_PLURAL, &[1, 1, 209, FOE])),
        "the state gets the stand-in's number"
    );
}

#[test]
fn volatile_conditions_say_the_games_own_texts() {
    let mut t = battle(&[193]);
    let out = t.translate(
        &lines(&[
            "start|mon:Zigzagoon,foe,1|move:Foresight",
            "start|mon:Zigzagoon,foe,1|move:Torment",
            "start|mon:Sylveon,me,1|move:Uproar",
            "start|mon:Sylveon,me,1|move:Uproar|upkeep",
            "end|mon:Sylveon,me,1|move:Uproar",
            "start|mon:Sylveon,me,1|move:Autotomize",
            "start|mon:Sylveon,me,1|move:Stockpile|count:2",
            "start|mon:Zigzagoon,foe,1|move:Curse|of:Sylveon,me,1",
        ]),
        true,
    );
    clean(&out);
    assert_eq!(
        out.commands,
        vec![
            c(SET_MESSAGE, &[369, FOE]),
            c(SET_MESSAGE, &[577, FOE]),
            c(SET_MESSAGE, &[703, ME]),
            c(SET_MESSAGE, &[715, ME]),
            c(SET_MESSAGE, &[718, ME]),
            c(SET_MESSAGE, &[1102, ME]),
            c(SET_MESSAGE, &[721, ME, 2]),
            c(SET_MESSAGE, &[1064, ME, FOE]),
        ]
    );
}

#[test]
fn terrains_and_sports_and_crafty_shield() {
    let mut t = battle(&[33]);
    let out = t.translate(
        &lines(&[
            "fieldstart|move:Grassy Terrain",
            "fieldend|move:Grassy Terrain",
            "fieldstart|move:Water Sport|of:Zigzagoon,foe,1",
            "fieldend|move:Water Sport",
            "singleturn|mon:Zigzagoon,foe,1|move:Crafty Shield",
            "sidestart|side:1|move:Sticky Web",
        ]),
        true,
    );
    clean(&out);
    assert_eq!(
        out.commands,
        vec![
            c(MESSAGE_STANDARD, &[203]),
            c(MESSAGE_STANDARD, &[206]),
            c(MESSAGE_STANDARD, &[114]),
            c(MESSAGE_STANDARD, &[ours("std", "water_sport_end")]),
            c(MESSAGE_STANDARD, &[232]),
            c(MESSAGE_STANDARD, &[226, 1]),
        ]
    );
}

#[test]
fn a_terrain_shielding_a_pokemon_says_so() {
    // battler's lines when a terrain stops a status (Misty), sleep (Electric) or a priority
    // move (Psychic) aimed at a grounded Pokémon (battler's tests/terrain/*_terrain_test.rs)
    let mut t = battle(&[33]);
    let out = t.translate(
        &lines(&[
            "activate|mon:Zigzagoon,foe,1|move:Misty Terrain",
            "activate|mon:Sylveon,me,1|move:Electric Terrain",
            "activate|mon:Zigzagoon,foe,1|move:Psychic Terrain",
        ]),
        true,
    );
    clean(&out);
    assert_eq!(
        out.commands,
        vec![
            c(SET_MESSAGE, &[ours("set", "misty_terrain_protected"), FOE]),
            c(SET_MESSAGE, &[ours("set", "electric_terrain_protected"), ME]),
            c(SET_MESSAGE, &[ours("set", "psychic_terrain_protected"), FOE]),
        ]
    );
}

#[test]
fn abilities_and_items_open_their_banner_or_say_their_item() {
    let mut t = battle(&[33]);
    let out = t.translate(
        &lines(&[
            "split|side:0",
            "damage|mon:Sylveon,me,1|from:ability:Solar Power|health:130/150",
            "damage|mon:Sylveon,me,1|from:ability:Solar Power|health:87/100",
            "activate|mon:Sylveon,me,1|ability:Forewarn|move:Thunder Fang|of:Zigzagoon,foe,1",
            "activate|mon:Sylveon,me,1|item:Chilan Berry|weaken",
            "cant|mon:Zigzagoon,foe,1|move:Explosion|from:ability:Damp|of:Sylveon,me,1",
            "itemstart|mon:Zigzagoon,foe,1|item:Oran Berry|from:ability:Pickup",
        ]),
        true,
    );
    clean(&out);
    assert_eq!(
        out.commands,
        vec![
            c(ABILITY_POPUP_IN, &[ME]),
            c(SUBTRACT_HP, &[ME, 20]),
            c(SIMPLE_HP, &[ME]),
            c(SET_MESSAGE, &[ours("set", "hurt_by_ability"), ME, 94]),
            c(ABILITY_POPUP_OUT, &[ME]),
            c(ABILITY_POPUP_IN, &[ME]),
            c(SET_MESSAGE, &[433, FOE, 422]),
            c(ABILITY_POPUP_OUT, &[ME]),
            c(USE_ITEM, &[ME]),
            c(SET_MESSAGE, &[219, ME, 200]),
            c(ABILITY_POPUP_IN, &[ME]),
            c(SET_MESSAGE, &[905, FOE, 153]),
            c(ABILITY_POPUP_OUT, &[ME]),
            c(SET_CONTINUATION_FLAG, &[FOE, 0]),
            c(ABILITY_POPUP_IN, &[FOE]),
            c(0x1E, &[FOE, 155]),
            c(SET_MESSAGE, &[1201, FOE, 155]),
            c(ABILITY_POPUP_OUT, &[FOE]),
        ]
    );
}

#[test]
fn newer_types_and_forms_use_our_texts() {
    let mut t = battle(&[33]);
    let out = t.translate(
        &lines(&["addedtype|mon:Zigzagoon,foe,1|type:Ghost", "invertboosts|mon:Zigzagoon,foe,1"]),
        true,
    );
    clean(&out);
    assert_eq!(out.commands[0], c(SET_MESSAGE, &[ours("set", "added_type"), FOE, 7]));
    assert_eq!(out.commands.last(), Some(&c(SET_MESSAGE, &[ours("set", "inverted"), FOE])));
}

#[test]
fn infestation_holds_hurts_and_frees_in_our_words() {
    let mut t = battle(&[611]);
    let out = t.translate(
        &lines(&[
            "activate|mon:Zigzagoon,foe,1|move:Infestation|of:Sylveon,me,1",
            "split|side:1",
            "damage|mon:Zigzagoon,foe,1|from:move:Infestation|health:105/120",
            "damage|mon:Zigzagoon,foe,1|from:move:Infestation|health:88/100",
            "end|mon:Zigzagoon,foe,1|move:Infestation",
        ]),
        true,
    );
    clean(&out);
    assert_eq!(
        out.commands,
        vec![
            c(SET_MOVE_CONDITION, &[FOE, 8, 4 | 5 << 3 | ME << 9 | 611 << 15]),
            c(SET_MESSAGE, &[ours("set", "infestation"), FOE, ME]),
            c(ANIM_BY_POS, &[1, 630]),
            c(SUBTRACT_HP, &[FOE, 15]),
            c(SIMPLE_HP, &[FOE]),
            c(SET_MESSAGE, &[372, FOE, 611]),
            c(CURE_MOVE_CONDITION, &[FOE, 8]),
            c(SET_MESSAGE, &[375, FOE, 611]),
        ]
    );
}

#[test]
fn an_illusion_is_followed_under_its_disguise_and_broken_by_replace() {
    // the foe's Zorua comes in as its Gastly: battler's private line names the Gastly with the
    // Zorua's own HP (the translator takes the Zorua), then `replace` breaks it
    let mut l = Lookup::default();
    l.add_move("Tackle", 33, None);
    let mut zorua = Mon::new("Zorua", FOE, &[33]);
    zorua.max_hp = 18;
    zorua.hp = 18;
    let mut gastly = Mon::new("Gastly", FOE + 1, &[33]);
    gastly.max_hp = 17;
    gastly.hp = 17;
    let me = Player::new("me", 0, 0, vec![Mon::new("Snivy", ME, &[33])], vec![0], false);
    let foe = Player::new("foe", 1, 1, vec![zorua, gastly], vec![1], false);
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "switch|player:me|position:1|name:Snivy|health:20/20|species:Snivy|level:5|gender:M",
            "split|side:1",
            "switch|player:foe|position:1|name:Gastly|health:18/18|species:Gastly|level:5|gender:M",
            "switch|player:foe|position:1|name:Gastly|health:100/100|species:Gastly|level:5|gender:M",
            "turn|turn:1",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snivy,me,1|name:Tackle|target:Gastly,foe,1",
            "split|side:1",
            "damage|mon:Gastly,foe,1|health:10/18",
            "damage|mon:Gastly,foe,1|health:56/100",
            "split|side:1",
            "replace|player:foe|position:1|name:Zorua|health:10/18|species:Zorua|level:5|gender:M",
            "replace|player:foe|position:1|name:Zorua|health:56/100|species:Zorua|level:5|gender:M",
            "end|mon:Zorua,foe,1|ability:Illusion",
        ]),
        true,
    );
    clean(&out);
    // the Tackle's damage goes to the Zorua (FOE), not the Gastly (FOE + 1)
    assert!(out.commands.contains(&c(SUBTRACT_HP, &[FOE, 8])), "{:?}", out.commands);
    let n = out.commands.len();
    assert_eq!(out.commands[n - 2..], [c(0x4B, &[FOE]), c(SET_MESSAGE, &[478, FOE])]);
}
