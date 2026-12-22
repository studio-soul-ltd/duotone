//! The translator, a dungeon run's effects (docs/DUNGEON_REVAMP.md "Built: run-effects";
//! engine/host/src/translate/runs.rs). The lines are what battler writes for the run effects'
//! rules (engine/core/tests/run_effects.rs plays each).

use std::sync::Arc;

use duo_engine_host::lookup::Lookup;
use duo_engine_host::scq::{Command, id::*};
use duo_engine_host::translate::*;

const ME: u32 = 0;
const BENCH: u32 = 1;
const FOE: u32 = 12;

fn c(id: u16, args: &[u32]) -> Command {
    (id, args.to_vec())
}

fn lines(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

fn ours(key: &str) -> u32 {
    let v: serde_json::Value = serde_json::from_str(include_str!("../../../src/text/battle.json")).unwrap();
    v["set"][key]["line"].as_u64().unwrap() as u32
}

/// Our Lillipup out and a Purrloin in the party, against a wild Patrat.
fn battle() -> Translator {
    let mut l = Lookup::default();
    l.add_move("Tackle", 33, None);
    let mut bench = Mon::new("Purrloin", BENCH, &[33]);
    (bench.hp, bench.max_hp) = (20, 20);
    let mine = vec![Mon::new("Lillipup", ME, &[33]), bench];
    let wild = Mon::new("Patrat", FOE, &[33]);
    let me = Player::new("me", 0, 0, mine, vec![0], false);
    let foe = Player::new("foe", 1, 1, vec![wild], vec![1], true);
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "appear|player:foe|position:1|name:Patrat|health:20/20|species:Patrat|level:5|gender:F",
            "switch|player:me|position:1|name:Lillipup|health:20/20|species:Lillipup|level:5|gender:F",
        ]),
        false,
    );
    t
}

#[test]
fn worn_out_says_it_for_the_one_out_and_quietly_takes_the_party_s_hp() {
    let mut t = battle();
    let out = t.translate(
        &lines(&[
            "damage|mon:Lillipup,me,1|from:condition:Run worn_out|health:15/20",
            "damage|mon:Purrloin,me|from:condition:Run worn_out|health:15/20",
            "turn|turn:1",
        ]),
        true,
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let at = out.commands.iter().position(|c| *c == (SUBTRACT_HP, vec![ME, 5])).unwrap();
    assert_eq!(out.commands[at + 1], c(SIMPLE_HP, &[ME]));
    assert_eq!(out.commands[at + 2], c(SET_MESSAGE, &[ours("run_worn_out"), ME]));
    // the one in the party: its HP only, no bar, no message
    assert!(out.commands.contains(&c(SUBTRACT_HP, &[BENCH, 5])));
    assert!(!out.commands.contains(&c(SIMPLE_HP, &[BENCH])));
    assert!(!out.commands.iter().any(|c| c.0 == SET_MESSAGE && c.1.get(1) == Some(&BENCH)));
}

#[test]
fn an_effect_s_activate_line_is_said_only_when_it_has_a_message() {
    let mut t = battle();
    let out = t.translate(
        &lines(&[
            "turn|turn:1",
            "activate|mon:Lillipup,me,1|condition:Run head_start|with_target",
            "activate|mon:Patrat,foe,1|condition:Run steady_nerves",
            "damage|mon:Patrat,foe,1|from:condition:Run cursed_ground|health:19/20",
        ]),
        true,
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let says: Vec<&Command> = out.commands.iter().filter(|c| c.0 == SET_MESSAGE).collect();
    assert_eq!(
        says,
        vec![
            &c(SET_MESSAGE, &[ours("run_head_start"), ME]),
            &c(SET_MESSAGE, &[ours("run_cursed_ground"), FOE])
        ]
    );
}
