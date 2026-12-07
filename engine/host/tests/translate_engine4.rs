//! The translator in triple and multi battles (docs/BATTLE_ENGINE.md "Engine 4: battle types"),
//! checked against the game's own server in the Floccesy Woods boss's triple (captured with
//! `tools/engine/capture.py` on `triple_battle.py` (removed 2026-12-07)'s state, 2026-11-29).

use std::sync::Arc;

use duo_engine_host::lookup::Lookup;
use duo_engine_host::scq::{Command, id::*};
use duo_engine_host::translate::*;

const LEER: u32 = 43;
const RAPID_SPIN: u32 = 229;
const TACKLE: u32 = 33;

fn c(id: u16, args: &[u32]) -> Command {
    (id, args.to_vec())
}

fn lines(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

/// The capture's triple: ours Timburr (ID 0, left), Drilbur (1, centre), Timburr 2 (2, right);
/// the boss's Bronzor (12, its left = the screen's right), Dialga (13, centre), Bronzor 2 (14).
fn triple() -> Translator {
    let mut l = Lookup::default();
    l.add_move("Leer", 43, None);
    l.add_move("Rapid Spin", 229, None);
    l.add_move("Tackle", 33, None);
    let me = Player::new(
        "me",
        0,
        0,
        vec![Mon::new("Timburr", 0, &[43]), Mon::new("Drilbur", 1, &[229]), Mon::new("Timburr 2", 2, &[43])],
        vec![0, 2, 4],
        false,
    );
    let foe = Player::new(
        "foe",
        1,
        1,
        vec![Mon::new("Bronzor", 12, &[33]), Mon::new("Dialga", 13, &[33]), Mon::new("Bronzor 2", 14, &[33])],
        vec![1, 3, 5],
        false,
    );
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    let mut opening = Vec::new();
    for (who, names) in
        [("me", ["Timburr", "Drilbur", "Timburr 2"]), ("foe", ["Bronzor", "Dialga", "Bronzor 2"])]
    {
        for (k, name) in names.iter().enumerate() {
            opening.push(format!(
                "switch|player:{who}|position:{}|name:{name}|health:50/50|species:X|level:22",
                k + 1
            ));
        }
    }
    opening.push("turn|turn:1".to_owned());
    t.translate(&opening, false);
    t
}

#[test]
fn a_triples_places_are_side_plus_two_per_place() {
    // captured: the centre Drilbur's Rapid Spin at the boss's right-hand Bronzor (its place 2:
    // position 5): `30 MoveAnim (2, 5, 229, 0)`
    let out = triple().translate(
        &lines(&[
            "move|mon:Drilbur,me,2|name:Rapid Spin|target:Bronzor 2,foe,3",
            "split|side:1",
            "damage|mon:Bronzor 2,foe,3|health:43/50",
            "damage|mon:Bronzor 2,foe,3|health:86/100",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(MOVE_ANIM, &[2, 5, RAPID_SPIN, 0])), "{:?}", out.commands);
    assert!(out.commands.contains(&c(SUBTRACT_HP, &[14, 7])));
}

#[test]
fn a_triples_spread_move_hits_the_near_foes() {
    // captured: the left Timburr's Leer (`30 MoveAnim (0, 6, 43, 0)`) lowered Bronzor 2's and
    // Dialga's Defense: our left place faces the boss's right (places 1 and 2 are near it)
    let out = triple().translate(
        &lines(&[
            "move|mon:Timburr,me,1|name:Leer|spread:Bronzor 2,foe,3;Dialga,foe,2",
            "unboost|mon:Bronzor 2,foe,3|stat:def|by:1",
            "unboost|mon:Dialga,foe,2|stat:def|by:1",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(MOVE_ANIM, &[0, 6, LEER, 0])), "{:?}", out.commands);
    let lowered: Vec<u32> = out.commands.iter().filter(|c| c.0 == STAT_STAGE_DOWN).map(|c| c.1[0]).collect();
    assert_eq!(lowered, vec![14, 13]);
}

#[test]
fn a_shift_is_the_games_44_and_swaps_the_places() {
    // captured: our right Timburr shifting to the centre: `44 (0, 4, 2)`, `5B 231 2` ("Timburr
    // moved to the center!"); the Drilbur that was there is on the right now
    let mut t = triple();
    let out = t.translate(&lines(&["swap|mon:Timburr 2,me,3|position:2|from:Player Choice"]), true);
    assert_eq!(out.commands, vec![c(SHIFT, &[0, 4, 2]), c(SET_MESSAGE, &[SET_MOVED_TO_CENTER, 2])]);
    let me = t.player("me").unwrap();
    assert_eq!(me.active.get(&2), Some(&2), "Timburr 2 in the centre");
    assert_eq!(me.active.get(&3), Some(&1), "Drilbur on the right");
    assert_eq!(me.order, vec![0, 2, 1], "the game's party order swapped too");
    // and a move from the new centre comes from position 2
    let out = t.translate(
        &lines(&[
            "move|mon:Timburr 2,me,2|name:Tackle|target:Dialga,foe,2",
            "split|side:1",
            "damage|mon:Dialga,foe,2|health:45/50",
            "damage|mon:Dialga,foe,2|health:90/100",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(MOVE_ANIM, &[2, 3, TACKLE, 0])), "{:?}", out.commands);
}

#[test]
fn a_multi_battles_second_player_a_side_starts_at_place_one() {
    // us (client 0, position 0) and an ally (client 2, position 2); battler numbers the side's
    // places across both players (the ally's is 2): its switch is the game's place 0 of client 2
    let mut l = Lookup::default();
    l.add_move("Tackle", 33, None);
    let me = Player::new("me", 0, 0, vec![Mon::new("Tepig", 0, &[33])], vec![0], false);
    let foe = Player::new("foe", 1, 1, vec![Mon::new("Patrat", 12, &[33])], vec![1], false);
    let mut ally = Player::new("ally", 2, 0, vec![Mon::new("Snivy", 6, &[33])], vec![2], false);
    ally.base = 1;
    let mut foe2 = Player::new("foe2", 3, 1, vec![Mon::new("Lillipup", 18, &[33])], vec![3], false);
    foe2.base = 1;
    let mut t = Translator::new(Arc::new(l), vec![me, foe, ally, foe2]);
    let out = t.translate(
        &lines(&[
            "switch|player:me|position:1|name:Tepig|health:30/30|species:Tepig|level:7",
            "switch|player:ally|position:2|name:Snivy|health:30/30|species:Snivy|level:7",
            "switch|player:foe|position:1|name:Patrat|health:30/30|species:Patrat|level:7",
            "switch|player:foe2|position:2|name:Lillipup|health:30/30|species:Lillipup|level:7",
        ]),
        true,
    );
    let ins: Vec<&Vec<u32>> = out.commands.iter().filter(|c| c.0 == SWITCH_IN).map(|c| &c.1).collect();
    assert_eq!(ins, [&vec![0, 0, 0, 1], &vec![2, 0, 0, 1], &vec![1, 0, 0, 1], &vec![3, 0, 0, 1]]);
    // the ally's Tackle at the second foe: positions 2 → 3
    let out = t.translate(
        &lines(&[
            "move|mon:Snivy,ally,2|name:Tackle|target:Lillipup,foe2,2",
            "split|side:1",
            "damage|mon:Lillipup,foe2,2|health:25/30",
            "damage|mon:Lillipup,foe2,2|health:84/100",
        ]),
        true,
    );
    assert!(out.commands.contains(&c(MOVE_ANIM, &[2, 3, TACKLE, 0])), "{:?}", out.commands);
}
