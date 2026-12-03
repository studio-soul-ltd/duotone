//! The translator, Engine 9: affixes showing themselves (docs/BATTLE_ENGINE.md "Engine 9:
//! affixes"; engine/host/src/translate/engine9.rs). The lines are what battler writes for the
//! affix rules (engine/core/tests/affixes.rs plays each).

use std::sync::Arc;

use duo_engine::affixes::Affixes;
use duo_engine_host::lookup::Lookup;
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

fn ours(key: &str) -> u32 {
    let v: serde_json::Value = serde_json::from_str(include_str!("../../../src/text/battle.json")).unwrap();
    v["set"][key]["line"].as_u64().unwrap() as u32
}

/// Our Lillipup (the Fire Veteran, Watched by Cresselia) against a wild Patrat touched by Dialga.
fn battle() -> Translator {
    let mut l = Lookup::default();
    l.add_move("Tackle", 33, None);
    let mut mine = Mon::new("Lillipup", ME, &[33]);
    mine.affixes = Affixes { rarity: 2, ids: vec![7, 19], veteran_type: Some(9) };
    let mut wild = Mon::new("Patrat", FOE, &[33]);
    wild.affixes = Affixes { rarity: 1, ids: vec![1], veteran_type: None };
    let me = Player::new("me", 0, 0, vec![mine], vec![0], false);
    let foe = Player::new("foe", 1, 1, vec![wild], vec![1], true);
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "appear|player:foe|position:1|name:Patrat|health:20/20|species:Patrat|level:5|gender:F",
            "switch|player:me|position:1|name:Lillipup|health:20/20|species:Lillipup|level:5|gender:F",
            "turn|turn:1",
        ]),
        false,
    );
    t
}

#[test]
fn an_affix_acting_says_its_name_and_counts_as_revealed() {
    let mut t = battle();
    let out = t.translate(
        &lines(&[
            "activate|mon:Patrat,foe,1|condition:Affix dialga",
            "unboost|mon:Lillipup,me,1|stat:spe|by:1",
            "activate|mon:Patrat,foe,1|condition:Affix dialga",
        ]),
        true,
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let says: Vec<&Command> = out.commands.iter().filter(|c| c.0 == SET_MESSAGE).collect();
    // Touched by Dialga is said every time it acts (each entry)
    assert_eq!(says.first(), Some(&&c(SET_MESSAGE, &[ours("affix_dialga"), FOE])));
    assert_eq!(says.iter().filter(|c| c.1[0] == ours("affix_dialga")).count(), 2);
    assert_eq!(t.revealed.get(&FOE), Some(&vec![1]));
}

#[test]
fn a_line_caused_by_an_affix_reveals_it_once_with_the_veterans_type() {
    let mut t = battle();
    let out = t.translate(
        &lines(&[
            "activate|mon:Lillipup,me,1|condition:Affix veteran",
            "activate|mon:Lillipup,me,1|condition:Affix veteran",
            "heal|mon:Lillipup,me,1|from:condition:Affix cresselia|health:20/20",
        ]),
        true,
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let says: Vec<&Command> = out.commands.iter().filter(|c| c.0 == SET_MESSAGE).collect();
    assert_eq!(says[0], &c(SET_MESSAGE, &[ours("affix_veteran"), ME, 9]));
    assert_eq!(says.iter().filter(|c| c.1[0] == ours("affix_veteran")).count(), 1, "the first time only");
    assert!(says.iter().any(|c| c.1[0] == ours("affix_cresselia")));
    let mut shown = t.revealed.get(&ME).cloned().unwrap();
    shown.sort();
    assert_eq!(shown, vec![7, 19]);
}
