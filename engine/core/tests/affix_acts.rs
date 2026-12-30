//! The line that tells the battle screen a legendary's affix does something **now**
//! (`acts|mon:…|condition:Affix palkia`; docs/BATTLE_ENGINE.md "Affix effects"). Beside the line that
//! names the affix, which most write only once a battle. Needs `make engine-setup`.

use std::collections::BTreeMap;

use duo_engine::Format;
use duo_engine::affixes::{self, BoostsMove, Kind};
use serde_json::{Value, json};

mod affix_support;
use affix_support::{SINGLE, attacker, count, defender, id, mon, play, start, strengths, with, with_lvl};

/// A line with which the affix `key` shows that it acts: `acts`, or what it did (`heal|…|from:…`).
fn is_act(line: &str, key: &str) -> bool {
    line.ends_with(&format!("condition:Affix {key}")) && line.starts_with("acts|")
        || line.contains(&format!("from:condition:Affix {key}"))
}

#[test]
fn an_affix_that_works_all_battle_says_so_each_turn_it_does() {
    // Named once, acting twice: Blessed by Palkia with a spread move in a double
    let me = || {
        vec![with_lvl(mon("Atk", "Snorlax", &["Rock Slide"], &["affixpalkia"])), defender(&["Splash"], &[])]
    };
    let foe = || vec![with_lvl(defender(&["Splash"], &[])), with_lvl(defender(&["Splash"], &[]))];
    let turn = ("move 0;move 0", "move 0;move 0");
    let log = play(Format::Doubles, me(), foe(), &[turn, turn], 3);
    assert_eq!(count(&log, "activate|mon:Atk"), 1, "{}", log.join("\n"));
    assert_eq!(count(&log, "acts|mon:Atk"), 2, "once a turn, though each turn hits two: {}", log.join("\n"));
    // the act is said before what it does
    let at = |part: &str| log.iter().position(|l| l.starts_with(part)).unwrap();
    assert!(at("acts|mon:Atk") < at("damage|"));
}

#[test]
fn an_affix_that_does_nothing_says_nothing() {
    let me = vec![attacker(&["Body Slam"], &["affixpalkia"])];
    let log = play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE], 3);
    assert_eq!(count(&log, "acts|"), 0, "no spread move: {}", log.join("\n"));
}

/// Victini's name is said with its first attack; what it does is the critical hit.
#[test]
fn victini_acts_when_it_makes_a_critical_hit() {
    let (mut hits, mut acts) = (0, 0);
    for seed in 0..40 {
        let me = vec![attacker(&["Tackle"], &["affixvictini"])];
        let foe = vec![with_lvl(defender(&["Splash"], &[]))];
        let log = play(Format::Singles, me, foe, &[SINGLE], seed);
        let (crit, act) = (count(&log, "crit|"), count(&log, "acts|"));
        assert_eq!(crit, act, "seed {seed}: {}", log.join("\n"));
        hits += 1;
        acts += act;
    }
    assert!(acts > 0 && acts < hits, "{acts} critical hits of {hits}");
}

/// Victini's line has a rule of its own on the hit, only to say so. battler orders the rules of one
/// moment, and throws its dice for those that tie; a throw more would change the rest of the battle.
/// `"sub_order": 1` keeps it out of any tie: it always comes after what the hit itself brings.
#[test]
fn victinis_line_never_costs_a_throw_of_the_dice() {
    let mut acts = 0;
    for seed in 0..200 {
        // (the same Pokémon on both sides: the same Speed)
        let me = vec![with_lvl(mon("Atk", "Snorlax", &["Tackle"], &["affixvictini"]))];
        let foe =
            vec![with(with_lvl(mon("Def", "Snorlax", &["Splash"], &[])), "item", json!("Rocky Helmet"))];
        let log = play(Format::Singles, me, foe, &[SINGLE], seed);
        let Some(act) = log.iter().position(|l| l.starts_with("acts|")) else { continue };
        let helmet =
            log.iter().position(|l| l.starts_with("damage|mon:Atk")).expect("the Rocky Helmet hurts");
        assert!(helmet < act, "seed {seed}: {}", log.join("\n"));
        acts += 1;
    }
    assert!(acts > 10, "{acts} critical hits");
}

/// Teams that give every rule its chance: spread, sound, contact, Ground and priority moves, lowered
/// stats, status, sleep, flinching, forcing out, a partner that faints.
fn teams(key: &str) -> (Vec<Value>, Vec<Value>) {
    let (grade, evs) = *strengths(key).last().unwrap();
    let hold = |name: &str, species: &str, moves: &[&str]| {
        with(mon(name, species, moves, &[&id(key, grade, evs)]), "item", json!("Chople Berry"))
    };
    let me = vec![
        hold("H1", "Exploud", &["Hyper Voice", "Bite", "Earthquake", "Sing"]),
        hold("H2", "Snorlax", &["Body Slam", "Rock Slide", "Yawn", "Will-O-Wisp"]),
        hold("H3", "Furret", &["Quick Attack", "U-turn", "Hyper Voice", "Charm"]),
        hold("H4", "Pidgeot", &["Air Slash", "Roost", "Whirlwind", "Quick Attack"]),
    ];
    let foe = vec![
        with(
            mon("F1", "Hitmontop", &["Fake Out", "Mach Punch", "Close Combat", "Toxic"], &[]),
            "gender",
            json!("M"),
        ),
        // (strong enough to knock out from full HP: Jirachi)
        with_lvl(mon("F2", "Hippowdon", &["Earthquake", "Roar", "Amnesia", "Yawn"], &[])),
        mon("F3", "Cloyster", &["Iron Defense", "Icy Wind", "Rock Blast", "Will-O-Wisp"], &[]),
        mon("F4", "Jolteon", &["Thunderbolt", "Thunder Wave", "Charm", "Double Team"], &[]),
    ];
    (me, foe)
}

/// Every legendary shows when it acts, at most once a turn for a Pokémon, and never says its name
/// (Victini apart) without acting in that turn. One without a `worth` does nothing in battle (Mew).
#[test]
fn every_legendary_says_when_it_acts() {
    let mut silent = Vec::new();
    for def in affixes::table().affixes.iter().filter(|a| a.kind == Kind::Prefix && !a.worth.is_empty()) {
        let mut acts = 0;
        for seed in 0..6 {
            let (me, foe) = teams(&def.key);
            let mut battle = start(Format::Doubles, me, foe, seed);
            while !battle.ended() && battle.turn() < 25 {
                for p in battle.waiting_for() {
                    battle.choose(&p, "randomall").unwrap();
                }
            }
            let log = battle.full_log();
            for turn in log.split(|l| l.starts_with("turn|")) {
                let mut said: BTreeMap<&str, usize> = BTreeMap::new();
                for line in turn.iter().filter(|l| l.starts_with("acts|")) {
                    *said.entry(line).or_default() += 1;
                }
                assert!(said.values().all(|&n| n == 1), "{}, seed {seed}: {}", def.key, turn.join("\n"));
                let acted = turn.iter().filter(|l| is_act(l, &def.key)).count();
                let named = turn
                    .iter()
                    .any(|l| l.starts_with("activate|") && l.ends_with(&format!("Affix {}", def.key)));
                assert!(
                    !named || acted > 0 || def.key == "victini",
                    "{}, seed {seed}: {}",
                    def.key,
                    turn.join("\n")
                );
                acts += acted;
            }
        }
        if acts == 0 {
            silent.push(def.key.as_str());
        }
    }
    assert!(silent.is_empty(), "never said to act: {silent:?}");
}

/// A `key:value` part of a log line.
fn part<'a>(line: &'a str, key: &str) -> &'a str {
    line.split('|').find_map(|p| p.strip_prefix(key)).unwrap_or_default()
}

/// What the battle screen counts on to show it before the move's animation (`boosts_move`): the log says
/// it in the move's own block, of its user (the Bodyguard: of the user's partner), and before the move has
/// hit anything. Victini's critical hit is the one act that is a result.
#[test]
fn an_affix_that_makes_a_move_better_is_said_before_the_hit() {
    let mut silent = Vec::new();
    for def in affixes::table().affixes.iter() {
        let Some(whose) = def.boosts_move else { continue };
        let mut said = 0;
        for seed in 0..6 {
            let (me, mut foe) = teams(&def.key);
            foe[1]["ability"] = json!("Sand Stream"); // (weather, for the Weathered)
            let mut battle = start(Format::Doubles, me, foe, seed);
            while !battle.ended() && battle.turn() < 25 {
                for p in battle.waiting_for() {
                    battle.choose(&p, "randomall").unwrap();
                }
            }
            let log = battle.full_log();
            for (n, line) in log.iter().enumerate() {
                let result = def.key == "victini" && line.starts_with("acts|");
                if !line.ends_with(&format!("|condition:Affix {}", def.key)) || result {
                    continue;
                }
                let start = log[..n].iter().rposition(|l| l.starts_with("move|")).expect("a move");
                let (user, holder) = (part(&log[start], "mon:"), part(line, "mon:"));
                let block = || format!("{}: {}", def.key, log[start..=n].join("\n"));
                // (the Veteran also says that a move of its type hurt it less)
                if def.key == "veteran" && holder != user {
                    continue;
                }
                assert_eq!(holder == user, whose == BoostsMove::Own, "{}", block());
                let hits = log[start..n].iter().filter(|l| l.starts_with("damage|") && !l.contains("|from:"));
                // (the Finisher may start at a later hit of the same move)
                assert!(hits.count() == 0 || def.key == "finisher", "{}", block());
                said += 1;
            }
        }
        if said == 0 {
            silent.push(def.key.as_str());
        }
    }
    assert!(silent.is_empty(), "never said: {silent:?}");
}

/// No damage, no boost: a sound move into Protect, a Soundproof foe, or one that misses.
#[test]
fn a_move_that_hurts_nobody_shows_no_boost() {
    let me = || vec![attacker(&["Hyper Voice"], &["affixmeloetta"])];
    let shown = |foe: Value| {
        let log = play(Format::Singles, me(), vec![with_lvl(foe)], &[SINGLE], 3);
        assert_eq!(count(&log, "move|mon:Atk"), 1, "{}", log.join("\n"));
        count(&log, "acts|") + count(&log, "activate|mon:Atk")
    };
    assert_eq!(shown(defender(&["Splash"], &[])), 2, "its act and its name");
    assert_eq!(shown(defender(&["Protect"], &[])), 0);
    assert_eq!(shown(with(defender(&["Splash"], &[]), "ability", json!("Soundproof"))), 0);
}

/// A spread move that one of its two targets is immune to: the other is hit harder, so it's said, once.
#[test]
fn a_spread_move_with_one_immune_target_shows_its_boost_once() {
    let me = vec![
        with_lvl(mon("Atk", "Snorlax", &["Hyper Voice"], &["affixmeloetta"])),
        defender(&["Splash"], &[]),
    ];
    let deaf = with(defender(&["Splash"], &[]), "ability", json!("Soundproof"));
    let foe = vec![with_lvl(deaf), with_lvl(defender(&["Splash"], &[]))];
    let log = play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0;move 0")], 3);
    assert_eq!((count(&log, "acts|mon:Atk"), count(&log, "activate|mon:Atk")), (1, 1), "{}", log.join("\n"));
}
