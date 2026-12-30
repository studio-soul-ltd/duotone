//! The translator, Engine 9: affixes showing themselves (docs/BATTLE_ENGINE.md "Engine 9:
//! affixes"; engine/host/src/translate/engine9.rs). The lines are what battler writes for the
//! affix rules (engine/core/tests/affixes.rs plays each).

mod common;
use common::ours;

use std::sync::Arc;

use duo_engine::affixes::Affixes;
use duo_engine_host::lookup::Lookup;
use duo_engine_host::scq::{AffixAct, Command, SKIP, id::*};
use duo_engine_host::translate::*;

const ME: u32 = 0;
const FOE: u32 = 12;

fn c(id: u16, args: &[u32]) -> Command {
    (id, args.to_vec())
}

fn lines(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

/// Our Lillipup (the Fire Veteran, Watched by Cresselia) against a wild Patrat touched by Dialga.
fn battle() -> Translator {
    battle_with(vec![1])
}

/// The same, the wild Patrat with these affixes.
fn battle_with(wild_ids: Vec<u8>) -> Translator {
    battle_with_graded(wild_ids, vec![])
}

fn battle_with_graded(wild_ids: Vec<u8>, grades: Vec<u8>) -> Translator {
    let mut l = Lookup::default();
    l.add_move("Tackle", 33, None);
    let mut mine = Mon::new("Lillipup", ME, &[33]);
    mine.affixes =
        Affixes { rarity: 2, ids: vec![7, 19], grades: vec![], veteran_type: Some(9), ..Default::default() };
    let mut wild = Mon::new("Patrat", FOE, &[33]);
    wild.affixes = Affixes { rarity: 1, ids: wild_ids, grades, veteran_type: None, ..Default::default() };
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
    assert_eq!(says.first(), Some(&&c(SET_MESSAGE, &[ours("set", "affix_dialga"), FOE])));
    assert_eq!(says.iter().filter(|c| c.1[0] == ours("set", "affix_dialga")).count(), 2);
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
    assert_eq!(says[0], &c(SET_MESSAGE, &[ours("set", "affix_veteran"), ME, 9]));
    assert_eq!(
        says.iter().filter(|c| c.1[0] == ours("set", "affix_veteran")).count(),
        1,
        "the first time only"
    );
    assert!(says.iter().any(|c| c.1[0] == ours("set", "affix_cresselia")));
    let mut shown = t.revealed.get(&ME).cloned().unwrap();
    shown.sort();
    assert_eq!(shown, vec![7, 19]);
}

/// The notes in `out`, each with the commands before it.
fn acts(out: &Output) -> Vec<(usize, AffixAct)> {
    let note = |(at, c): (usize, &Command)| {
        let bytes: Vec<u8> = c.1.iter().map(|&b| b as u8).collect();
        (c.0 == SKIP).then_some((at, AffixAct::read(&bytes)?))
    };
    out.commands.iter().enumerate().filter_map(note).collect()
}

/// An affix that works all battle is named once; the note for the battle screen comes each time.
#[test]
fn each_act_is_noted_before_what_it_does_and_says_nothing() {
    let mut t = battle_with(vec![2]);
    let turn = lines(&[
        "move|mon:Patrat,foe,1|name:Tackle|target:Lillipup,me,1",
        "acts|mon:Patrat,foe,1|condition:Affix palkia",
        "activate|mon:Patrat,foe,1|condition:Affix palkia",
        "damage|mon:Lillipup,me,1|health:15/20",
    ]);
    let out = t.translate(&turn, true);
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let palkia = AffixAct { pokemon: FOE as u8, affix: 2, changed: 0, spent: false };
    let first = acts(&out);
    assert_eq!(first.iter().map(|a| a.1).collect::<Vec<_>>(), [palkia]);
    let says = |out: &Output| out.commands.iter().position(|c| c.0 == SET_MESSAGE);
    assert!(first[0].0 < says(&out).expect("its name, the first time"));
    // the next turn: only the act
    let quiet: Vec<String> = turn.iter().filter(|l| !l.starts_with("activate")).cloned().collect();
    let out = t.translate(&quiet, true);
    assert_eq!((acts(&out).len(), says(&out)), (1, None));
    // a line that says it acts, before it was ever named, tells the player nothing yet
    let mut t = battle_with(vec![2]);
    t.translate(&quiet, true);
    assert_eq!(t.revealed.get(&FOE), None);
}

/// What an affix did (`from:`) is an act too: one for all of a move's lines, none for the Veteran
/// (no legendary).
#[test]
fn what_an_affix_did_is_its_act() {
    let mut t = battle();
    let heal = "heal|mon:Lillipup,me,1|from:condition:Affix cresselia|health:20/20";
    let veteran = "activate|mon:Lillipup,me,1|condition:Affix veteran";
    let out = t.translate(&lines(&[veteran, heal, heal]), true);
    let cresselia = AffixAct { pokemon: ME as u8, affix: 7, changed: 1 << ME, spent: false };
    assert_eq!(acts(&out).iter().map(|a| a.1).collect::<Vec<_>>(), [cresselia]);
}

/// The affixes whose message comes each time they act, written out: the tests below read the same
/// field as the translator, so one that lost it in src/affixes.json would pass there.
#[test]
fn these_nine_are_said_each_time() {
    let each_time: Vec<&str> = duo_engine::affixes::table()
        .affixes
        .iter()
        .filter(|a| a.says_each_time)
        .map(|a| a.key.as_str())
        .collect();
    let nine =
        ["dialga", "terrakion", "tornadus", "avenger", "scrapper", "manaphy", "raikou", "suicune", "herald"];
    assert_eq!(each_time, nine);
}

/// Every affix after the Swift has its own message, sent by the line its rule writes.
#[test]
fn the_new_affixes_say_their_names() {
    for def in duo_engine::affixes::table().affixes.iter().filter(|a| a.id > 36) {
        let mut t = battle_with(vec![def.id]);
        let line = format!("activate|mon:Patrat,foe,1|condition:Affix {}", def.key);
        let out = t.translate(&lines(&[&line, &line]), true);
        assert!(out.unmapped.is_empty(), "{}: {:?}", def.key, out.unmapped);
        let says = out.commands.iter().filter(|c| c.0 == SET_MESSAGE).count();
        assert_eq!(says, if def.says_each_time { 2 } else { 1 }, "{}", def.key);
        assert_eq!(
            out.commands.iter().find(|c| c.0 == SET_MESSAGE),
            Some(&c(SET_MESSAGE, &[ours("set", &format!("affix_{}", def.key)), FOE]))
        );
        assert_eq!(t.revealed.get(&FOE), Some(&vec![def.id]));
    }
}

/// Rinsed by Manaphy: the stages go back without an item's animation or message.
#[test]
fn manaphy_clears_stages_without_a_white_herb() {
    let mut t = battle_with(vec![39]);
    let out = t.translate(
        &lines(&[
            "unboost|mon:Patrat,foe,1|stat:atk|by:1",
            "activate|mon:Patrat,foe,1|condition:Affix manaphy",
            "clearnegativeboosts|mon:Patrat,foe,1|from:condition:Affix manaphy",
        ]),
        true,
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    // (0C StatStageRecover: the stages that fell go back to 0)
    assert!(out.commands.contains(&c(0x0C, &[FOE])));
    assert!(!out.commands.iter().any(|c| c.0 == USE_ITEM));
}

/// The Relay: its holder has gone to the bench when the one that came in for it is healed, during
/// a move too (U-turn): the holder's name is said, then the HP regained, never "had its energy
/// drained".
#[test]
fn the_relay_is_said_of_its_holder_on_the_bench() {
    let mut l = Lookup::default();
    l.add_move("U-turn", 369, None);
    let mut holder = Mon::new("Lillipup", ME, &[369]);
    holder.affixes =
        Affixes { rarity: 1, ids: vec![45], grades: vec![1], veteran_type: None, ..Default::default() };
    let me = Player::new("me", 0, 0, vec![holder, Mon::new("Pidove", ME + 1, &[369])], vec![0], false);
    let foe = Player::new("foe", 1, 1, vec![Mon::new("Patrat", FOE, &[369])], vec![1], true);
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "appear|player:foe|position:1|name:Patrat|health:20/20|species:Patrat|level:5|gender:F",
            "switch|player:me|position:1|name:Lillipup|health:20/20|species:Lillipup|level:5|gender:F",
            "turn|turn:1",
        ]),
        false,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Lillipup,me,1|name:U-turn|target:Patrat,foe,1",
            "damage|mon:Patrat,foe,1|health:15/20",
            "switchout|mon:Lillipup,me,1",
            "switch|player:me|position:1|name:Pidove|health:10/20|species:Pidove|level:5|gender:F",
            "heal|mon:Pidove,me,1|from:condition:Affix relay|of:Lillipup,me|health:12/20",
        ]),
        true,
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let says: Vec<u32> = out.commands.iter().filter(|c| c.0 == SET_MESSAGE).map(|c| c.1[0]).collect();
    assert_eq!(says, [ours("set", "affix_relay"), SET_HP_RESTORED], "{:?}", out.commands);
    assert_eq!(t.revealed.get(&ME), Some(&vec![45]));
}

// --- when an affix shows, and how many it changed ---

/// A wild double: our Lillipup (Watched by Cresselia, the Fire Veteran) and Tepig against a Patrat with
/// these affixes and a Pidove.
fn double_with(wild_ids: Vec<u8>) -> Translator {
    let mut l = Lookup::default();
    for (name, id) in [("Tackle", 33), ("Hyper Voice", 304), ("Double Slap", 3)] {
        l.add_move(name, id, None);
    }
    let mon = |name: &str, id: u32| Mon::new(name, id, &[33, 304, 3]);
    let mut lillipup = mon("Lillipup", ME);
    lillipup.affixes =
        Affixes { rarity: 2, ids: vec![7, 19], grades: vec![], veteran_type: Some(9), ..Default::default() };
    let mut patrat = mon("Patrat", FOE);
    patrat.affixes = Affixes { rarity: 1, ids: wild_ids, grades: vec![], ..Default::default() };
    let me = Player::new("me", 0, 0, vec![lillipup, mon("Tepig", ME + 1)], vec![2, 4], false);
    let foe = Player::new("foe", 1, 1, vec![patrat, mon("Pidove", FOE + 1)], vec![3, 5], true);
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    let out = |player: &str, place: u32, name: &str| {
        format!(
            "switch|player:{player}|position:{place}|name:{name}|health:20/20|species:{name}|level:5|gender:F"
        )
    };
    let all =
        [out("me", 1, "Lillipup"), out("me", 2, "Tepig"), out("foe", 1, "Patrat"), out("foe", 2, "Pidove")];
    t.translate(&all, false);
    t
}

/// The kinds of command that matter for an effect's place, in the queue's order.
fn order(out: &Output) -> Vec<u16> {
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
    let kinds = [MOVE_MESSAGE, MOVE_ANIM, SKIP, SET_MESSAGE, SUBTRACT_HP];
    out.commands.iter().map(|c| c.0).filter(|c| kinds.contains(c)).collect()
}

const PALKIA: u8 = 2;
const MELOETTA: u8 = 16;
const VICTINI: u8 = 17;
const BODYGUARD: u8 = 22;
const FINISHER: u8 = 35;
const LATIAS: u8 = 38;

#[test]
fn an_affix_that_makes_the_move_better_shows_before_its_animation() {
    let out = double_with(vec![MELOETTA]).translate(
        &lines(&[
            "move|mon:Patrat,foe,1|name:Hyper Voice|spread:Lillipup,me,1;Tepig,me,2",
            "acts|mon:Patrat,foe,1|condition:Affix meloetta",
            "activate|mon:Patrat,foe,1|condition:Affix meloetta",
            "damage|mon:Lillipup,me,1|health:15/20",
            "damage|mon:Tepig,me,2|health:15/20",
        ]),
        true,
    );
    assert_eq!(order(&out), [MOVE_MESSAGE, SKIP, SET_MESSAGE, MOVE_ANIM, SUBTRACT_HP, SUBTRACT_HP]);
}

#[test]
fn a_partners_bodyguard_shows_before_the_animation_too() {
    let out = double_with(vec![BODYGUARD]).translate(
        &lines(&[
            "move|mon:Pidove,foe,2|name:Tackle|target:Tepig,me,2",
            "activate|mon:Patrat,foe,1|condition:Affix bodyguard",
            "damage|mon:Tepig,me,2|health:15/20",
        ]),
        true,
    );
    assert_eq!(order(&out), [MOVE_MESSAGE, SET_MESSAGE, MOVE_ANIM, SUBTRACT_HP]);
}

/// Being hit is answered where the hit lands, the Veteran's half of that too.
#[test]
fn an_affix_that_answers_a_hit_shows_after_the_animation() {
    let hit = |name: &str, holder: &str, attacker: &str| {
        lines(&[
            &format!("move|mon:{attacker}|name:Tackle|target:{holder}"),
            &format!("activate|mon:{holder}|condition:Affix {name}"),
            &format!("damage|mon:{holder}|health:15/20"),
        ])
    };
    let after = [MOVE_MESSAGE, MOVE_ANIM, SET_MESSAGE, SUBTRACT_HP];
    let mut t = double_with(vec![LATIAS]);
    assert_eq!(order(&t.translate(&hit("latias", "Patrat,foe,1", "Lillipup,me,1"), true)), after);
    assert_eq!(order(&t.translate(&hit("veteran", "Lillipup,me,1", "Patrat,foe,1"), true)), after);
}

/// What comes of a hit stays behind it: Victini's name is said before the move, its critical hit isn't
/// given away.
#[test]
fn victinis_critical_hit_is_shown_after_the_hit() {
    let out = double_with(vec![VICTINI]).translate(
        &lines(&[
            "move|mon:Patrat,foe,1|name:Tackle|target:Lillipup,me,1",
            "activate|mon:Patrat,foe,1|condition:Affix victini",
            "damage|mon:Lillipup,me,1|health:15/20",
            "acts|mon:Patrat,foe,1|condition:Affix victini",
        ]),
        true,
    );
    assert_eq!(order(&out), [MOVE_MESSAGE, SET_MESSAGE, MOVE_ANIM, SUBTRACT_HP, SKIP]);
}

/// The target drops below half between two hits: only the second one is stronger.
#[test]
fn an_affix_that_starts_at_a_later_hit_stays_there() {
    let out = double_with(vec![FINISHER]).translate(
        &lines(&[
            "move|mon:Patrat,foe,1|name:Double Slap|target:Lillipup,me,1",
            "damage|mon:Lillipup,me,1|health:8/20",
            "activate|mon:Patrat,foe,1|condition:Affix finisher",
            "damage|mon:Lillipup,me,1|health:2/20",
            "hitcount|hits:2",
        ]),
        true,
    );
    let order = order(&out);
    let named = order.iter().position(|&c| c == SET_MESSAGE).unwrap();
    assert_eq!(order[..named], [MOVE_MESSAGE, MOVE_ANIM, SUBTRACT_HP], "{order:?}");
}

/// A move with no animation: what an affix says of its accuracy stays before "missed".
#[test]
fn a_move_that_misses_keeps_the_logs_order() {
    let out = double_with(vec![PALKIA]).translate(
        &lines(&[
            "move|mon:Patrat,foe,1|name:Tackle|target:Lillipup,me,1|noanim",
            "acts|mon:Patrat,foe,1|condition:Affix palkia",
            "activate|mon:Patrat,foe,1|condition:Affix palkia",
            "miss|mon:Lillipup,me,1",
        ]),
        true,
    );
    assert_eq!(order(&out)[..3], [MOVE_MESSAGE, SKIP, SET_MESSAGE]);
    assert!(!order(&out).contains(&MOVE_ANIM));
}

/// Jirachi's is used up at once, Thundurus's after its grade's attacks, the others' never.
#[test]
fn an_act_says_when_it_was_the_last() {
    let spent = |id: u8, key: &str, grade: u8, turns: usize| -> Vec<bool> {
        let mut t = battle_with_graded(vec![id], vec![grade]);
        let act = lines(&[&format!("acts|mon:Patrat,foe,1|condition:Affix {key}"), "turn|turn:2"]);
        (0..turns).flat_map(|_| acts(&t.translate(&act, true))).map(|a| a.1.spent).collect()
    };
    assert_eq!(spent(14, "jirachi", 1, 1), [true]);
    assert_eq!(spent(12, "thundurus", 1, 1), [true]);
    assert_eq!(spent(12, "thundurus", 2, 1), [true]);
    assert_eq!(spent(12, "thundurus", 3, 2), [false, true]);
    assert_eq!(spent(2, "palkia", 3, 3), [false; 3]);
}

/// "Both foes slow down!" only when both did: one kept its Speed (an ability, the grade), one couldn't go
/// lower.
#[test]
fn an_act_says_how_many_it_changed() {
    let slowed = |lines_after: &[&str]| {
        let mut all = vec![
            "acts|mon:Patrat,foe,1|condition:Affix dialga",
            "activate|mon:Patrat,foe,1|condition:Affix dialga",
        ];
        all.extend(lines_after);
        acts(&double_with(vec![1]).translate(&lines(&all), true))[0].1.changed.count_ones()
    };
    let first = "unboost|mon:Lillipup,me,1|stat:spe|by:1|from:condition:Affix dialga|of:Patrat,foe,1";
    let second = "unboost|mon:Tepig,me,2|stat:spe|by:1|from:condition:Affix dialga|of:Patrat,foe,1";
    assert_eq!(slowed(&[first, second]), 2);
    assert_eq!(slowed(&[first]), 1);
    assert_eq!(slowed(&[first, &second.replace("by:1", "by:0")]), 1);
    assert_eq!(slowed(&[first, "turn|turn:1", second]), 1, "the next turn's is another act");
    assert_eq!(slowed(&[]), 0);
}
