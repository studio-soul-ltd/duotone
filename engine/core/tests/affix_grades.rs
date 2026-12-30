//! Affix grades and EVs in real battles (docs/BATTLE_ENGINE.md "Affix grades"): **every affix at
//! each of its grades, and with 0, 126 and 252 EVs counted where EVs count**, does what its numbers
//! in src/affixes.json say. Needs `make engine-setup`.
//!
//! How a number is checked depends on what it is:
//!
//! - a **factor** on damage: the same seeded hit at each strength, against the same hit at the
//!   affix's `was` grade without EVs (the strength tests/affixes_before.rs holds to 0.2.6). The dice
//!   fall the same at every strength of one affix (its rule asks for the same rolls), so the two
//!   hits differ by the factor alone, up to rounding;
//! - a **share** healed: the HP healed is the share of the maximum, exactly;
//! - a **chance**: how often it comes up in thousands of seeded battles;
//! - a **count** (the first 2 hits, both foes): read from the log, exactly;
//! - Speed: the affix's holder outruns a foe one point slower than its Speed should be, and not one
//!   a point faster.
//!
//! And for every affix at once: full EVs at a grade are the next grade, to the log line
//! ([`full_evs_are_the_next_grade`]), and what is not a strength isn't a condition.

use duo_engine::Format;
use duo_engine::affixes::{self, FULL_EVS};
use serde_json::{Value, json};

mod affix_support;
use affix_support::{
    DOUBLE, SINGLE, attacker, bystander, check_chance, check_factor, count, damage_to, def, defender, has,
    heal_to, id, max_hp, mon, number, play, share_of, start, strengths, with, with_lvl,
};

#[test]
fn factors_on_damage_dealt_follow_the_grade_and_the_evs() {
    // Blessed by Palkia: a spread move in a double battle
    check_factor("palkia", "factor", false, |a, seed| {
        let me = vec![attacker(&["Earthquake"], &[a]), bystander("Atk2")];
        let foe = vec![defender(&["Splash"], &[]), bystander("Def2")];
        damage_to(&play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0;move 0")], seed), "Def")[0]
    });
    // one hit of a move the affix works on, one foe
    for (key, name, mv) in [
        // (power 80: some of these numbers are on the move's power, which is rounded down, and 80
        // times each of them is whole)
        ("veteran", "power", "Strength"),
        ("duelist", "factor", "Strength"),
        ("brawler", "factor", "Strength"),
        ("opener", "factor", "Strength"),
    ] {
        check_factor(key, name, false, |a, seed| {
            let log = play(
                Format::Singles,
                vec![attacker(&[mv], &[a])],
                vec![defender(&["Splash"], &[])],
                &[SINGLE],
                seed,
            );
            damage_to(&log, "Def")[0]
        });
    }
    // Sung to by Meloetta: a sound move
    check_factor("meloetta", "factor", false, |a, seed| {
        let me = vec![with_lvl(mon("Atk", "Alakazam", &["Hyper Voice"], &[a]))];
        let log = play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE], seed);
        damage_to(&log, "Def")[0]
    });
    // the Bodyguard: its partner's hit
    check_factor("bodyguard", "factor", false, |a, seed| {
        let me = vec![attacker(&["Strength"], &[]), with_lvl(mon("Guard", "Machamp", &["Splash"], &[a]))];
        let foe = vec![defender(&["Splash"], &[]), bystander("Def2")];
        damage_to(&play(Format::Doubles, me, foe, &[DOUBLE], seed), "Def")[0]
    });
    // the Avenger: its hit in the turn after its partner fainted
    check_factor("avenger", "factor", false, |a, seed| {
        let me = vec![
            attacker(&["Body Slam", "Splash"], &[a]),
            with(mon("Weak", "Magikarp", &["Splash"], &[]), "level", json!(1)),
        ];
        let foe = vec![
            with_lvl(mon("Def", "Snorlax", &["Tackle"], &[])),
            with_lvl(mon("Def2", "Snorlax", &["Tackle"], &[])),
        ];
        let turns = [("move 1;move 0", "move 0,2;move 0,2"), ("move 0,1", "move 0,1;move 0,1")];
        let log = play(Format::Doubles, me, foe, &turns, seed);
        assert!(has(&log, "condition:Affix avenger"), "{}", log.join("\n"));
        damage_to(&log, "Def")[0]
    });
    // the Finisher: the second hit on a target that drummed its belly down to half (a weak move:
    // the target must outlive both)
    check_factor("finisher", "factor", false, |a, seed| {
        let me = vec![attacker(&["Splash", "Tackle"], &[a])];
        let foe = vec![defender(&["Belly Drum", "Splash"], &[])];
        let turns = [("move 0", "move 0"), ("move 1", "move 1"), ("move 1", "move 1")];
        *damage_to(&play(Format::Singles, me, foe, &turns, seed), "Def").last().unwrap()
    });
    // the Weathered: a hit in a sandstorm (the biggest loss of HP: the sand's is small)
    check_factor("weathered", "factor", false, |a, seed| {
        let me = vec![attacker(&["Sandstorm", "Body Slam"], &[a])];
        let turns = [("move 0", "move 0"), ("move 1", "move 0")];
        let log = play(Format::Singles, me, vec![defender(&["Splash"], &[])], &turns, seed);
        damage_to(&log, "Def").into_iter().max().unwrap()
    });
}

#[test]
fn factors_on_damage_taken_follow_the_grade_and_the_evs() {
    // one hit on the holder of a move the affix works against
    for (key, name, mv) in [
        ("cobalion", "factor", "Brick Break"),
        ("landorus", "taken", "Earthquake"),
        ("veteran", "taken", "Body Slam"),
    ] {
        check_factor(key, name, false, |a, seed| {
            let log = play(
                Format::Singles,
                vec![attacker(&[mv], &[])],
                vec![defender(&["Splash"], &[a])],
                &[SINGLE],
                seed,
            );
            damage_to(&log, "Def")[0]
        });
    }
    // the Sentinel: a spread move in a double battle
    check_factor("sentinel", "factor", false, |a, seed| {
        let me = vec![attacker(&["Earthquake"], &[]), bystander("Atk2")];
        let foe = vec![defender(&["Splash"], &[a]), bystander("Def2")];
        damage_to(&play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0;move 0")], seed), "Def")[0]
    });
    // the Hoarder: a hit its Chilan Berry softens
    check_factor("hoarder", "weaken", false, |a, seed| {
        let foe = vec![with(defender(&["Splash"], &[a]), "item", json!("Chilan Berry"))];
        damage_to(&play(Format::Singles, vec![attacker(&["Body Slam"], &[])], foe, &[SINGLE], seed), "Def")[0]
    });
    // the Stout: its Defense (a physical hit) and its Sp. Def (a special one)
    for (species, mv) in [("Machamp", "Body Slam"), ("Alakazam", "Hyper Voice")] {
        check_factor("stout", "factor", true, |a, seed| {
            let me = vec![with_lvl(mon("Atk", species, &[mv], &[]))];
            let log = play(Format::Singles, me, vec![defender(&["Splash"], &[a])], &[SINGLE], seed);
            damage_to(&log, "Def")[0]
        });
    }
    // the Survivor: the same two, once it has drummed its belly down to half its HP
    for (species, mv) in [("Machamp", "Body Slam"), ("Alakazam", "Hyper Voice")] {
        check_factor("survivor", "factor", true, |a, seed| {
            let me = vec![with_lvl(mon("Atk", species, &["Splash", mv], &[]))];
            let foe = vec![defender(&["Belly Drum", "Splash"], &[a])];
            let turns = [("move 0", "move 0"), ("move 1", "move 1")];
            *damage_to(&play(Format::Singles, me, foe, &turns, seed), "Def").last().unwrap()
        });
    }
}

#[test]
fn shares_healed_follow_the_grade_and_the_evs() {
    // (Seismic Toss takes exactly the user's level in HP: 100, more than any share healed here)
    let tosser = |name: &str| with_lvl(mon(name, "Machamp", &["Seismic Toss"], &[]));
    for at in strengths("cresselia") {
        // Watched by Cresselia: its own HP at the end of the turn
        let me = vec![with_lvl(mon("A", "Snorlax", &["Splash"], &[&id("cresselia", at.0, at.1)]))];
        let log = play(Format::Singles, me, vec![tosser("X")], &[SINGLE], 1);
        let share = def("cresselia").number("heal", at.0, at.1).unwrap();
        assert_eq!(heal_to(&log, "A"), [share_of(max_hp(&log, "A"), share)], "cresselia at {at:?}");
    }
    for at in strengths("medic") {
        // the Medic: its partner's
        let me = vec![
            with_lvl(mon("A", "Snorlax", &["Splash"], &[&id("medic", at.0, at.1)])),
            with_lvl(mon("B", "Snorlax", &["Splash"], &[])),
        ];
        let foe = vec![tosser("X"), tosser("Y")];
        let log = play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0,2;move 0,2")], 1);
        let share = def("medic").number("heal", at.0, at.1).unwrap();
        assert_eq!(heal_to(&log, "B"), [share_of(max_hp(&log, "B"), share)], "medic at {at:?}");
    }
    for at in strengths("hooh") {
        // Fed by Ho-Oh: its partner's, when it faints (the partner took 300 first)
        let me = vec![
            with(mon("A", "Magikarp", &["Splash"], &[&id("hooh", at.0, at.1)]), "level", json!(1)),
            with_lvl(mon("B", "Snorlax", &["Splash"], &[])),
        ];
        let foe = vec![tosser("X"), tosser("Y")];
        let turns = [("move 0;move 0", "move 0,2;move 0,2"), ("move 0;move 0", "move 0,2;move 0,1")];
        let log = play(Format::Doubles, me, foe, &turns, 1);
        let share = def("hooh").number("heal", at.0, at.1).unwrap();
        assert_eq!(
            heal_to(&log, "B"),
            [share_of(max_hp(&log, "B"), share)],
            "hooh at {at:?}\n{}",
            log.join("\n")
        );
    }
    for at in strengths("hoarder") {
        // the Hoarder: its Sitrus Berry's quarter, times the affix's number, eaten twice (430 HP:
        // the third toss takes it below half)
        let me = vec![with(
            with_lvl(mon("A", "Snorlax", &["Splash"], &[&id("hoarder", at.0, at.1)])),
            "item",
            json!("Sitrus Berry"),
        )];
        let log = play(Format::Singles, me, vec![tosser("X")], &[SINGLE; 3], 1);
        let factor = def("hoarder").number("heal", at.0, at.1).unwrap();
        let quarter = affixes::Ratio { num: factor.num, den: factor.den * 4 };
        let each = share_of(max_hp(&log, "A"), quarter);
        let heals = heal_to(&log, "A");
        assert_eq!(heals.len(), 2, "hoarder at {at:?}: {heals:?}");
        // (the second helping may fill it up: only the first is the whole number)
        assert!(heals[0].abs_diff(each) <= 1, "hoarder at {at:?}: healed {}, expected {each}", heals[0]);
    }
}

#[test]
fn chances_follow_the_grade_and_the_evs() {
    // one Tackle on a Snorlax far too big to mind: did the affix's extra come?
    for (key, sign) in [("reshiram", "status:Burn"), ("zekrom", "status:Paralysis"), ("darkrai", "Yawn")] {
        check_chance(
            key,
            1_500,
            |at| number(key, "chance", at),
            |a, seed| {
                let me = vec![mon("Atk", "Snorlax", &["Tackle"], &[a])];
                let log = play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE], seed);
                log.iter().any(|l| l.contains(sign) && l.contains("Def,foe"))
            },
        );
    }
    check_chance(
        "kyurem",
        1_500,
        |at| number("kyurem", "chance", at),
        |a, seed| {
            let me = vec![mon("Atk", "Snorlax", &["Tackle"], &[a])];
            let log = play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE], seed);
            log.iter().any(|l| l.starts_with("unboost|mon:Def,foe") && l.contains("stat:spe"))
        },
    );
    // Graced by Virizion: poisoned in the first turn, cured at its end?
    check_chance(
        "virizion",
        1_500,
        |at| number("virizion", "chance", at),
        |a, seed| {
            let me = vec![with_lvl(mon("A", "Snorlax", &["Splash"], &[a]))];
            // (a Poison type's Toxic never misses)
            let foe = vec![mon("X", "Muk", &["Toxic"], &[])];
            let log = play(Format::Singles, me, foe, &[SINGLE], seed);
            assert!(has(&log, "status|mon:A,me,1"), "Toxic missed (seed {seed})");
            has(&log, "curestatus|mon:A,me,1")
        },
    );
}

#[test]
fn the_marksman_hits_more_often_by_grade_and_evs_and_crits_from_grade_2() {
    // Focus Blast hits 70 times in 100, times the affix's number
    let shot = |a: &str, seed: u64| {
        let me = vec![attacker(&["Focus Blast"], &[a])];
        play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE], seed)
    };
    let hit_chance = |at| (0.7 * number("marksman", "factor", at)).min(1.0);
    check_chance("marksman", 1_500, hit_chance, |a, seed| has(&shot(a, seed), "damage|mon:Def,foe"));
    // a critical hit: 1 in 24 of the shots that hit, and 1 in 8 from grade 2, whatever the EVs
    let crits =
        |grade: u8| (0..1_500).filter(|&seed| has(&shot(&id("marksman", grade, 0), seed), "crit|")).count();
    let expected = |grade: u8, one_in: f64| 1_500.0 * hit_chance((grade, 0)) / one_in;
    let near = |got: usize, expected: f64| (got as f64 - expected).abs() <= expected / 4.0;
    assert!(near(crits(1), expected(1, 24.0)), "grade 1: {}", crits(1));
    assert!(near(crits(2), expected(2, 8.0)), "grade 2: {}", crits(2));
    assert!(near(crits(3), expected(3, 8.0)), "grade 3: {}", crits(3));
    let with_full_evs =
        (0..1_500).filter(|&seed| has(&shot(&id("marksman", 1, FULL_EVS), seed), "crit|")).count();
    assert!(
        near(with_full_evs, 1_500.0 * hit_chance((1, FULL_EVS)) / 24.0),
        "grade 1, full EVs: {with_full_evs}"
    );
}

#[test]
fn the_swift_is_as_fast_as_its_grade_and_evs_say() {
    // a Snorlax at level 100 has Speed 65 (no IVs, no EVs); a foe Snorlax with Speed IVs 65 + IVs
    let holder_speed = 65.0;
    let moves_first = |affix: &str, foe_speed: u32, seed: u64| {
        let me = vec![with_lvl(mon("A", "Snorlax", &["Tackle"], &[affix]))];
        let foe = vec![with(
            with_lvl(mon("X", "Snorlax", &["Tackle"], &[])),
            "ivs",
            json!({"spe": foe_speed - 65}),
        )];
        let log = play(Format::Singles, me, foe, &[SINGLE], seed);
        log.iter().find(|l| l.starts_with("move|")).unwrap().contains("mon:A,me")
    };
    let mut speeds = Vec::new();
    for at in strengths("swift") {
        let speed = (holder_speed * number("swift", "factor", at)).floor() as u32;
        let affix = id("swift", at.0, at.1);
        for seed in 0..4 {
            assert!(moves_first(&affix, speed - 1, seed), "swift at {at:?}: slower than {}", speed - 1);
            assert!(!moves_first(&affix, speed + 1, seed), "swift at {at:?}: faster than {}", speed + 1);
        }
        speeds.push(speed);
    }
    // 65 x 1.1, 1.125, 1.15 | 1.15, 1.175, 1.2 | 1.2, 1.225, 1.25
    assert_eq!(speeds, [71, 73, 74, 74, 76, 78, 78, 79, 81]);
}

/// A double battle with the holder (`A`, with a partner and a bench) against two Snorlax.
fn doubles(holder: Value, turns: &[(&str, &str)], foe_moves: &[&str]) -> Vec<String> {
    let me = vec![holder, bystander("B"), bystander("C")];
    let foe =
        vec![with_lvl(mon("X", "Snorlax", foe_moves, &[])), with_lvl(mon("Y", "Snorlax", foe_moves, &[]))];
    play(Format::Doubles, me, foe, turns, 1)
}

#[test]
fn dialga_slows_one_foe_once_one_foe_each_time_or_both() {
    // it comes out, goes to the bench, and comes out again
    let turns = [("switch 2;move 0", "move 0;move 0"), ("switch 0;move 0", "move 0;move 0")];
    let slowed = |grade: u8| {
        let holder = with_lvl(mon("A", "Snorlax", &["Splash"], &[&id("dialga", grade, 0)]));
        let log = doubles(holder, &turns, &["Splash"]);
        let fell = |who: &str| count(&log, &format!("unboost|mon:{who}|stat:spe|by:1"));
        (fell("X,foe,1"), fell("Y,foe,2"), count(&log, "activate|mon:A,me,1|condition:Affix dialga"))
    };
    assert_eq!(slowed(1), (1, 0, 1), "grade 1: one foe, on its first entry");
    assert_eq!(slowed(2), (2, 0, 2), "grade 2: one foe, each entry");
    assert_eq!(slowed(3), (2, 2, 2), "grade 3: both foes, each entry");
}

/// In a triple battle the Pokémon in the middle has three foes next to it: grade 3, and a Pokémon
/// from before grades, slow **all three** (as before grades), grades 1 and 2 one.
#[test]
fn dialga_in_the_middle_of_a_triple_slows_every_foe_next_to_it() {
    let slowed = |affix: &str| {
        let me = vec![bystander("B"), with_lvl(mon("A", "Snorlax", &["Splash"], &[affix])), bystander("C")];
        let foe = vec![bystander("X"), bystander("Y"), bystander("Z")];
        let log = start(Format::Triples, me, foe, 1).new_log();
        ["X,foe,1", "Y,foe,2", "Z,foe,3"].map(|who| count(&log, &format!("unboost|mon:{who}|stat:spe|by:1")))
    };
    assert_eq!(slowed("affixdialga"), [1, 1, 1], "a Pokémon from before grades");
    assert_eq!(slowed(&id("dialga", 3, 0)), [1, 1, 1], "grade 3");
    for grade in [1, 2] {
        assert_eq!(slowed(&id("dialga", grade, 0)).iter().sum::<usize>(), 1, "grade {grade}: one foe");
    }
}

/// Grade 1 acts on its first entry only, and **an entry with no foe next to it doesn't use that
/// up**: in a triple, the left place has no foe next to it when the foe's only Pokémon stands at
/// the far end.
#[test]
fn dialgas_one_entry_waits_for_a_foe() {
    let me = vec![
        with_lvl(mon("A", "Snorlax", &["Splash"], &[&id("dialga", 1, 0)])),
        bystander("B"),
        bystander("C"),
        bystander("D"),
    ];
    let mut battle = start(Format::Triples, me, vec![bystander("X")], 1);
    let opening = battle.new_log();
    assert!(!has(&opening, "condition:Affix dialga"), "no foe next to it:\n{}", opening.join("\n"));
    // it goes to the bench, then comes back in the middle, next to the foe
    for ours in ["switch 3;move 0;move 0", "move 0;switch 0;move 0"] {
        battle.choose("me", ours).unwrap();
        battle.choose("foe", "move 0").unwrap();
    }
    let log = battle.new_log();
    assert_eq!(count(&log, "unboost|mon:X,foe,1|stat:spe|by:1"), 1, "{}", log.join("\n"));
    assert_eq!(count(&log, "activate|mon:A,me,2|condition:Affix dialga"), 1);
}

#[test]
fn giratina_ignores_defense_then_sp_def_then_evasion() {
    // the foe raises a stat twice, then is hit: the damage with the raise ignored or not
    let hit = |affix: &[&str], raise: &str, mv: &str| {
        let me = vec![with_lvl(mon("Atk", "Alakazam", &["Splash", mv], affix))];
        let foe = vec![defender(&[raise, "Splash"], &[])];
        let turns = [("move 0", "move 0"), ("move 1", "move 1")];
        *damage_to(&play(Format::Singles, me, foe, &turns, 3), "Def").last().unwrap()
    };
    let plain_physical = hit(&[], "Iron Defense", "Body Slam");
    let plain_special = hit(&[], "Amnesia", "Hyper Voice");
    for grade in 1..=3u8 {
        let a = id("giratina", grade, 0);
        let physical = hit(&[&a], "Iron Defense", "Body Slam");
        assert!(physical > plain_physical * 3 / 2, "grade {grade}: Defense {plain_physical} -> {physical}");
        let special = hit(&[&a], "Amnesia", "Hyper Voice");
        if grade == 1 {
            // (not the same roll: the affix's rule moved the dice)
            assert!(
                special.abs_diff(plain_special) <= plain_special / 8,
                "grade 1 leaves raised Sp. Def alone"
            );
        } else {
            assert!(special > plain_special * 3 / 2, "grade {grade}: Sp. Def {plain_special} -> {special}");
        }
    }
    // evasion: two Double Teams, then three Tackles in each of 20 battles
    let tackles_that_hit = |affix: &[&str]| -> usize {
        (0..20)
            .map(|seed| {
                let me = vec![mon("Atk", "Machamp", &["Splash", "Tackle"], affix)];
                let foe = vec![defender(&["Double Team", "Splash"], &[])];
                let turns = [
                    ("move 0", "move 0"),
                    ("move 0", "move 0"),
                    ("move 1", "move 1"),
                    ("move 1", "move 1"),
                    ("move 1", "move 1"),
                ];
                count(&play(Format::Singles, me, foe, &turns, seed), "damage|mon:Def,foe")
            })
            .sum()
    };
    assert_eq!(tackles_that_hit(&[&id("giratina", 3, 0)]), 60, "grade 3 never misses for evasion");
    for grade in [1, 2] {
        assert!(tackles_that_hit(&[&id("giratina", grade, 0)]) < 50, "grade {grade} still misses");
    }
}

#[test]
fn terrakion_rises_by_its_grade_when_an_ally_faints() {
    for grade in 1..=3u8 {
        let me = vec![
            mon("A", "Machamp", &["Splash"], &[&id("terrakion", grade, 0)]),
            with(mon("B", "Magikarp", &["Splash"], &[]), "level", json!(1)),
        ];
        let foe = vec![mon("X", "Snorlax", &["Tackle"], &[]), mon("Y", "Snorlax", &["Tackle"], &[])];
        let log = play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0,2;move 0,2")], 2);
        assert!(
            has(&log, &format!("boost|mon:A,me,1|stat:atk|by:{grade}")),
            "grade {grade}\n{}",
            log.join("\n")
        );
    }
}

/// The holder's moves that went before the foe's, turn by turn (`true` = it moved first).
fn moved_first(log: &[String]) -> Vec<bool> {
    let moves: Vec<&String> = log.iter().filter(|l| l.starts_with("move|")).collect();
    moves.chunks(2).map(|turn| turn[0].contains("mon:A,me")).collect()
}

#[test]
fn the_first_one_two_or_three_times() {
    for grade in 1..=3u8 {
        let n = usize::from(grade);
        // Carried by Tornadus: Speed rises at each of its first hits taken
        let me = vec![with_lvl(mon("A", "Snorlax", &["Splash"], &[&id("tornadus", grade, 0)]))];
        let log = play(Format::Singles, me, vec![mon("X", "Machamp", &["Tackle"], &[])], &[SINGLE; 5], 1);
        assert_eq!(count(&log, "boost|mon:A,me,1|stat:spe|by:1"), n, "tornadus {grade}");
        // the Trickster: its first status moves go before a much faster foe's move
        let me = vec![mon("A", "Snorlax", &["Growl"], &[&id("trickster", grade, 0)])];
        let log = play(Format::Singles, me, vec![mon("X", "Jolteon", &["Splash"], &[])], &[SINGLE; 5], 1);
        assert_eq!(moved_first(&log).iter().filter(|&&first| first).count(), n, "trickster {grade}");
        // the Scrapper: Attack rises at each of the first times a foe lowers its stats
        let me = vec![mon("A", "Snorlax", &["Splash"], &[&id("scrapper", grade, 0)])];
        let log = play(Format::Singles, me, vec![mon("X", "Machamp", &["Growl"], &[])], &[SINGLE; 5], 1);
        assert_eq!(count(&log, "boost|mon:A,me,1|stat:atk|by:1"), n, "scrapper {grade}");
    }
}

/// Struck by Thundurus: one attack before a much faster foe's move, that one 15% stronger, or two.
#[test]
fn thundurus_moves_first_once_once_and_stronger_or_twice() {
    // (a Growl first: status moves neither go first nor use it up)
    let turns = [SINGLE, ("move 1", "move 0"), ("move 1", "move 0"), ("move 1", "move 0")];
    let battle = |grade: u8, seed: u64| {
        let me = vec![with_lvl(mon("A", "Snorlax", &["Growl", "Tackle"], &[&id("thundurus", grade, 0)]))];
        play(Format::Singles, me, vec![with_lvl(mon("Def", "Suicune", &["Splash"], &[]))], &turns, seed)
    };
    for (grade, first) in
        [(1, [false, true, false, false]), (2, [false, true, false, false]), (3, [false, true, true, false])]
    {
        assert_eq!(moved_first(&battle(grade, 1)), first, "grade {grade}");
    }
    for seed in 1..=20 {
        let [plain, harder, twice] = [1, 2, 3].map(|grade| damage_to(&battle(grade, seed), "Def"));
        assert_eq!(plain.len(), 3, "seed {seed}: three attacks that hit");
        let ratio = f64::from(harder[0]) / f64::from(plain[0]);
        assert!(
            (ratio - 1.15).abs() < 0.03,
            "seed {seed}: the first attack, {} after {}",
            harder[0],
            plain[0]
        );
        assert_eq!(harder[1..], plain[1..], "seed {seed}: the later ones are as strong as ever");
        assert_eq!(twice, plain, "seed {seed}: grade 3 only moves first");
    }
}

/// An attack that hits on a later turn is one attack: it counts once, goes first only on the turn it is
/// chosen, and at grade 2 the hit is the stronger one, however late it lands.
#[test]
fn thundurus_counts_an_attack_that_hits_later_once() {
    const TACKLE: (&str, &str) = ("move 1", "move 0");
    let battle = |mv: &str, grade: u8, turns: &[(&str, &str)], seed: u64| {
        let me = vec![with_lvl(mon("A", "Snorlax", &[mv, "Tackle"], &[&id("thundurus", grade, 0)]))];
        play(Format::Singles, me, vec![with_lvl(mon("Def", "Suicune", &["Splash"], &[]))], turns, seed)
    };
    // whether it went first on each turn, and which of its hits is the late one
    let solar_beam = ("Solar Beam", vec![SINGLE, SINGLE, TACKLE, TACKLE], 0);
    // (turn 3 ends with Future Sight's hit, after that turn's Tackle)
    let future_sight = ("Future Sight", vec![SINGLE, TACKLE, TACKLE, TACKLE], 2);
    let first = |mv: &str, grade: u8| match (mv, grade) {
        (_, 1 | 2) => [true, false, false, false],
        ("Solar Beam", _) => [true, false, true, false],
        _ => [true, true, false, false],
    };
    for (mv, turns, late) in [solar_beam, future_sight] {
        for grade in 1..=3 {
            let log = battle(mv, grade, &turns, 1);
            let went: Vec<bool> = log
                .split(|l| l.starts_with("turn|"))
                .filter_map(|turn| turn.iter().find(|l| l.starts_with("move|")))
                .map(|l| l.contains("mon:A,me"))
                .collect();
            assert_eq!(went, first(mv, grade), "{mv} at grade {grade}:\n{}", log.join("\n"));
        }
        for seed in 1..=20 {
            let [plain, harder, twice] =
                [1, 2, 3].map(|grade| damage_to(&battle(mv, grade, &turns, seed), "Def"));
            assert!(plain.len() > late, "{mv}, seed {seed}: it hits");
            for (at, (&with, &without)) in harder.iter().zip(&plain).enumerate() {
                let ratio = f64::from(with) / f64::from(without);
                let expected = if at == late { 1.15 } else { 1.0 };
                assert!(
                    (ratio - expected).abs() < 0.03,
                    "{mv}, seed {seed}, hit {at}: {with} after {without}"
                );
            }
            assert_eq!(twice, plain, "{mv}, seed {seed}: grade 3 only moves first");
        }
    }
    // in the sun Solar Beam hits at once; the next one, charged out of it, has nothing left of the first
    let turns = [("move 1", "move 0"), ("move 0", "move 1"), ("move 0", "move 2"), ("move 0", "move 2")];
    let [plain, harder] = [1, 2].map(|grade| {
        let me =
            vec![with_lvl(mon("A", "Shuckle", &["Solar Beam", "Splash"], &[&id("thundurus", grade, 0)]))];
        let foe = vec![with_lvl(mon("Def", "Suicune", &["Sunny Day", "Rain Dance", "Splash"], &[]))];
        damage_to(&play(Format::Singles, me, foe, &turns, 1), "Def")
    });
    assert!(harder.len() == 2 && harder[0] > plain[0] && harder[1] == plain[1], "{harder:?} after {plain:?}");
    // Bide lets go by a move of its own: still the one attack, so the Tackle after it is the second
    let turns = [SINGLE, SINGLE, SINGLE, TACKLE, TACKLE];
    let me = vec![with_lvl(mon("A", "Snorlax", &["Bide", "Tackle"], &[&id("thundurus", 3, 0)]))];
    let foe = vec![with_lvl(mon("Def", "Suicune", &["Quick Attack"], &[]))];
    let log = play(Format::Singles, me, foe, &turns, 1);
    assert_eq!(count(&log, "activate|mon:A,me,1|condition:Affix thundurus"), 2, "{}", log.join("\n"));
    let tackles = log.iter().filter(|l| l.starts_with("move|mon:A,me") && l.contains("Tackle")).count();
    assert_eq!(tackles, 2, "{}", log.join("\n"));
}

#[test]
fn victini_crits_more_on_two_attacks_on_all_or_much_more() {
    // four Tackles a battle: critical hits among the first two and among the last two
    let crits = |grade: u8| -> (u32, u32) {
        let affix = id("victini", grade, 0);
        let (mut early, mut late) = (0, 0);
        for seed in 0..800 {
            let me = vec![mon("A", "Machamp", &["Tackle"], &[&affix])];
            let log = play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE; 4], seed);
            let mut attack = 0;
            for line in &log {
                if line.starts_with("move|mon:A,me") {
                    attack += 1;
                } else if line.starts_with("crit|") {
                    if attack <= 2 { early += 1 } else { late += 1 }
                }
            }
        }
        (early, late)
    };
    // 1,600 attacks in each half: 1 in 24 = 67, one stage up 1 in 8 = 200, two up 1 in 2 = 800
    let near = |got: u32, expected: u32| got.abs_diff(expected) <= expected / 4;
    let (early, late) = crits(1);
    assert!(near(early, 200) && near(late, 67), "grade 1: its first two attacks only: {early} / {late}");
    let (early, late) = crits(2);
    assert!(near(early, 200) && near(late, 200), "grade 2: every attack: {early} / {late}");
    let (early, late) = crits(3);
    assert!(near(early, 800) && near(late, 800), "grade 3: two stages: {early} / {late}");
}

#[test]
fn an_affix_with_one_grade_has_that_one() {
    for key in ["jirachi", "unshaken"] {
        assert_eq!(def(key).grades, 1);
        assert_eq!(strengths(key), [(1, 0)]);
    }
    // Wished by Jirachi, named with its grade: survives one hit from full HP
    let me = vec![with(mon("A", "Magikarp", &["Splash"], &["affixjirachig1"]), "level", json!(5))];
    let log = play(Format::Singles, me, vec![mon("X", "Machamp", &["Close Combat"], &[])], &[SINGLE; 2], 1);
    assert!(has(&log, "condition:Affix jirachi"), "{}", log.join("\n"));
    assert_eq!(count(&log, "faint|mon:A,me,1"), 1, "fainted on the second hit:\n{}", log.join("\n"));
    // the Unshaken: Intimidate doesn't lower its Attack
    let me = vec![mon("A", "Snorlax", &["Splash"], &["affixunshakeng1"])];
    let foe = vec![with(mon("X", "Gyarados", &["Splash"], &[]), "ability", json!("Intimidate"))];
    let log = play(Format::Singles, me, foe, &[SINGLE], 1);
    assert!(!has(&log, "unboost|mon:A,me,1") && has(&log, "condition:Affix unshaken"), "{}", log.join("\n"));
}

/// Marked by Giratina: it ignores a share of every foe's defenses, so a hit is one over what is left
/// of them as strong (never weaker than without the affix), physical or special; its partner is hit no harder.
#[test]
fn giratina_ignores_a_share_of_a_foes_defenses() {
    let sum = |affix: &[&str], mv: &str| -> f64 {
        (0..200)
            .map(|seed| {
                let me = vec![attacker(&[mv], affix)];
                let log = play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE], seed);
                f64::from(damage_to(&log, "Def")[0])
            })
            .sum()
    };
    let pal = |affix: &str, seed: u64| {
        let me = vec![attacker(&["Earthquake"], &[affix]), bystander("Pal")];
        let foe = vec![defender(&["Splash"], &[]), bystander("Def2")];
        damage_to(&play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0;move 0")], seed), "Pal")[0]
    };
    for mv in ["Strength", "Hyper Voice"] {
        let plain = sum(&[], mv);
        for at in strengths("giratina") {
            let got = sum(&[&id("giratina", at.0, at.1)], mv) / plain;
            let expected = 1.0 / (1.0 - number("giratina", "ignored", at));
            assert!((got / expected - 1.0).abs() < 0.02, "{at:?} {mv}: x{got:.3}, expected x{expected:.3}");
        }
    }
    for seed in 0..10 {
        assert_eq!(pal(&id("giratina", 1, 0), seed), pal(&id("giratina", 3, 0), seed), "its partner");
    }
}

/// Marked by Giratina: a foe's Protect lets a share of its attack through, by grade; without the
/// affix nothing. Its partner's Protect still keeps its own Earthquake out, its status moves are
/// still blocked, and Wide Guard still stops a move that hits both.
#[test]
fn giratina_hits_through_a_foes_protect() {
    let hit = |affix: &[&str], theirs: &str, seed: u64| -> u32 {
        let me = vec![attacker(&["Strength"], affix)];
        damage_to(&play(Format::Singles, me, vec![defender(&[theirs], &[])], &[SINGLE], seed), "Def")
            .iter()
            .sum()
    };
    for at in strengths("giratina") {
        let affix = id("giratina", at.0, at.1);
        let total =
            |theirs: &str| -> f64 { (0..60).map(|seed| f64::from(hit(&[&affix], theirs, seed))).sum() };
        let (whole, through) = (total("Splash"), number("giratina", "through", at));
        for shield in ["Protect", "Detect", "King's Shield", "Spiky Shield"] {
            let got = total(shield) / whole;
            assert!((got / through - 1.0).abs() < 0.04, "{at:?} {shield}: x{got:.3}, expected x{through:.3}");
        }
    }
    assert_eq!((0..20).map(|seed| hit(&[], "Protect", seed)).sum::<u32>(), 0, "without the affix");
    let affix = id("giratina", 3, 0);
    for seed in 0..10 {
        let me = vec![
            attacker(&["Earthquake", "Growl"], &[&affix]),
            with_lvl(mon("Pal", "Snorlax", &["Protect"], &[])),
        ];
        let foe = vec![defender(&["Protect"], &[]), bystander("Def2")];
        let log = play(Format::Doubles, me.clone(), foe, &[("move 0;move 0", "move 0;move 0")], seed);
        assert_eq!(damage_to(&log, "Def").len(), 1, "{}", log.join("\n"));
        assert!(damage_to(&log, "Pal").is_empty(), "its partner's Protect holds: {}", log.join("\n"));
        let foe = vec![defender(&["Protect"], &[]), bystander("Def2")];
        let log = play(Format::Doubles, me.clone(), foe, &[("move 1;move 0", "move 0;move 0")], seed);
        assert!(!has(&log, "unboost|mon:Def,"), "a status move is blocked: {}", log.join("\n"));
        let foe = vec![defender(&["Wide Guard"], &[]), bystander("Def2")];
        let log = play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0;move 0")], seed);
        assert!(damage_to(&log, "Def").is_empty() && damage_to(&log, "Def2").is_empty(), "Wide Guard holds");
    }
}

/// Marked by Giratina: a hit through Protect isn't contact, as a blocked attack wasn't: no Rocky
/// Helmet, Rough Skin or Spiky Shield. Without Protect they work.
#[test]
fn giratinas_hit_through_protect_is_no_contact() {
    let hurt = |theirs: &str, item: Value, ability: &str| {
        let me = vec![attacker(&["Strength"], &[&id("giratina", 3, 0)])];
        let foe = with(with(defender(&[theirs], &[]), "item", item), "ability", json!(ability));
        let log = play(Format::Singles, me, vec![foe], &[SINGLE], 1);
        assert_eq!(damage_to(&log, "Def").len(), 1, "{theirs}: it hits: {}", log.join("\n"));
        !damage_to(&log, "Atk").is_empty()
    };
    for (item, ability) in [(json!("Rocky Helmet"), "No Ability"), (Value::Null, "Rough Skin")] {
        assert!(hurt("Splash", item.clone(), ability), "{item} {ability}: a hit without Protect");
        assert!(!hurt("Protect", item.clone(), ability), "{item} {ability}: a hit through Protect");
    }
    assert!(!hurt("Spiky Shield", Value::Null, "No Ability"), "Spiky Shield");
}

/// Marked by Giratina: a move that would cost its holder something, has no damage to take a share of,
/// or feeds the foe's ability stays blocked: the very battle it is without the affix.
#[test]
fn giratinas_other_moves_stay_blocked() {
    let battle = |affix: &[&str], mv: &str, ability: &str| {
        let me = vec![attacker(&[mv], affix)];
        let foe = with(defender(&["Protect"], &[]), "ability", json!(ability));
        play(Format::Singles, me, vec![foe], &[SINGLE], 1)
    };
    let affix = id("giratina", 3, 0);
    for mv in [
        "Seismic Toss",
        "Night Shade",
        "Super Fang",
        "Dragon Rage",
        "Sonic Boom",
        "Psywave",
        "Endeavor",
        "Final Gambit",
        "Fissure",
        "Sheer Cold",
        "Draco Meteor",
        "Overheat",
        "Close Combat",
        "Superpower",
        "Hammer Arm",
        "V-create",
        "Hyper Beam",
        "Giga Impact",
        "Outrage",
        "Thrash",
        "Petal Dance",
        "Double-Edge",
        "Brave Bird",
        "Flare Blitz",
        "Rollout",
        "Ice Ball",
        "Present",
    ] {
        let log = battle(&[&affix], mv, "No Ability");
        assert!(damage_to(&log, "Def").is_empty(), "{mv}: {}", log.join("\n"));
        assert_eq!(log, battle(&[], mv, "No Ability"), "{mv}");
    }
    // Sky Drop would hit a turn later, after the Protect (Pikachu: light enough to be lifted)
    let sky_drop = |affix: &[&str]| {
        let foe = with_lvl(mon("Def", "Pikachu", &["Protect", "Splash"], &[]));
        let turns = [("move 0", "move 0"), ("move 0", "move 1")];
        play(Format::Singles, vec![attacker(&["Sky Drop"], affix)], vec![foe], &turns, 1)
    };
    let log = sky_drop(&[&affix]);
    assert!(damage_to(&log, "Def").is_empty(), "Sky Drop: {}", log.join("\n"));
    assert_eq!(log, sky_drop(&[]), "Sky Drop");
    for (mv, abilities) in [
        ("Thunderbolt", &["Volt Absorb", "Lightning Rod", "Motor Drive"][..]),
        ("Surf", &["Water Absorb", "Storm Drain", "Dry Skin"]),
        ("Flamethrower", &["Flash Fire"]),
        ("Energy Ball", &["Sap Sipper"]),
    ] {
        for ability in abilities {
            assert_eq!(battle(&[&affix], mv, ability), battle(&[], mv, ability), "{mv} into {ability}");
        }
        assert!(!damage_to(&battle(&[&affix], mv, "No Ability"), "Def").is_empty(), "{mv} goes through");
    }
}

/// Marked by Giratina: each foe a move hits is looked at by itself; Mat Block holds; and a move Protect
/// never stopped (Future Sight as it lands) isn't made weaker.
#[test]
fn giratinas_hit_through_protect_leaves_the_rest_alone() {
    let affix = id("giratina", 3, 0);
    let foes = |second: &str, ability: &str, mv: &str| {
        let second = with(with_lvl(mon("Def2", second, &[mv], &[])), "ability", json!(ability));
        [vec![defender(&["Protect"], &[]), second.clone()], vec![second, defender(&["Protect"], &[])]]
    };
    let turn = [("move 0;move 0", "move 0;move 0")];
    for foe in foes("Snorlax", "Volt Absorb", "Protect") {
        let me =
            vec![attacker(&["Discharge"], &[&affix]), with_lvl(mon("Pal", "Snorlax", &["Protect"], &[]))];
        let log = play(Format::Doubles, me, foe, &turn, 1);
        assert!(!damage_to(&log, "Def").is_empty(), "the first is hit: {}", log.join("\n"));
        assert_eq!(count(&log, "singleturn|"), 3, "all three protect");
        assert!(!has(&log, "Volt Absorb") && damage_to(&log, "Def2").is_empty(), "{}", log.join("\n"));
    }
    for foe in foes("Greninja", "No Ability", "Mat Block") {
        let me =
            vec![attacker(&["Earthquake"], &[&affix]), with_lvl(mon("Pal", "Snorlax", &["Protect"], &[]))];
        let log = play(Format::Doubles, me, foe, &turn, 1);
        assert!(
            damage_to(&log, "Def").is_empty() && damage_to(&log, "Def2").is_empty(),
            "{}",
            log.join("\n")
        );
    }
    let landed = |affix: &[&str]| -> u32 {
        let turns = [("move 0", "move 0"), ("move 1", "move 0"), ("move 1", "move 1")];
        let me = vec![attacker(&["Future Sight", "Splash"], affix)];
        let log = play(Format::Singles, me, vec![defender(&["Splash", "Protect"], &[])], &turns, 1);
        assert!(!damage_to(&log, "Def").is_empty(), "it lands: {}", log.join("\n"));
        damage_to(&log, "Def").iter().sum()
    };
    assert!(landed(&[&affix]) >= landed(&[]), "{} {}", landed(&[&affix]), landed(&[]));
}

/// Graced by Virizion: a share of its HP back when a move of its own works, the bigger one for a
/// status move; none for a move that fails, none at full HP.
#[test]
fn virizion_heals_when_its_moves_work() {
    let battle = |affix: &str, turns: &[(&str, &str)], seed: u64| {
        let me =
            vec![with_lvl(mon("A", "Snorlax", &["Growl", "Tackle", "Protect"], &[affix])), bystander("B")];
        let foe = vec![with_lvl(mon("X", "Snorlax", &["Seismic Toss", "Splash"], &[]))];
        play(Format::Singles, me, foe, turns, seed)
    };
    for at in strengths("virizion") {
        let affix = id("virizion", at.0, at.1);
        // (hurt by 100 as it comes in: more than it heals)
        let hurt = [("switch 1", "move 1"), ("switch 0", "move 0")];
        for (mv, name) in [("move 0", "heal"), ("move 1", "attack")] {
            let turns: Vec<_> = hurt.iter().copied().chain([(mv, "move 1")]).collect();
            let log = battle(&affix, &turns, 1);
            let share = (f64::from(max_hp(&log, "A")) * number("virizion", name, at)).floor() as u32;
            assert_eq!(heal_to(&log, "A"), [share], "{at:?} {name}: {}", log.join("\n"));
        }
    }
    let affix = id("virizion", 3, 0);
    let log = battle(&affix, &[("move 0", "move 1")], 1);
    assert!(heal_to(&log, "A").is_empty() && !has(&log, "Affix virizion"), "at full HP: {}", log.join("\n"));
    // Protect again and again: one heal for each that worked, none for one that failed
    let (mut worked, mut failed) = (0, 0);
    for seed in 0..30 {
        let log = battle(
            &affix,
            &[("switch 1", "move 1"), ("switch 0", "move 0"), ("move 2", "move 1"), ("move 2", "move 1")],
            seed,
        );
        let up = count(&log, "singleturn|mon:A,me,1");
        assert_eq!(heal_to(&log, "A").len(), up, "seed {seed}: {}", log.join("\n"));
        worked += usize::from(up == 2);
        failed += usize::from(up == 1);
    }
    assert!(worked > 0 && failed > 0, "{worked} worked twice, {failed} failed once");
}

/// Graced by Virizion: nothing for a hit that lands when it is no longer out (Future Sight), one heal
/// for a move that calls another, and nothing shown when Heal Block lets it heal nothing.
#[test]
fn virizion_heals_once_and_only_while_it_is_out() {
    let affix = id("virizion", 3, 0);
    let battle = |mine: &str, theirs: &[&str], turns: &[(&str, &str)]| {
        let me = vec![with_lvl(mon("A", "Snorlax", &[mine], &[&affix])), bystander("B")];
        play(Format::Singles, me, vec![with_lvl(mon("X", "Snorlax", theirs, &[]))], turns, 1)
    };
    // hurt after choosing it, then on the bench as it lands
    let turns = [("move 0", "move 0"), ("switch 1", "move 1"), ("move 0", "move 1")];
    let log = battle("Future Sight", &["Seismic Toss", "Splash"], &turns);
    assert!(!damage_to(&log, "X").is_empty(), "it landed: {}", log.join("\n"));
    assert!(heal_to(&log, "A").is_empty(), "from the bench: {}", log.join("\n"));
    // still out as it lands: healed then
    let turns = [("move 0", "move 0"), ("move 0", "move 1"), ("move 0", "move 1")];
    let log = battle("Future Sight", &["Seismic Toss", "Splash"], &turns);
    assert!(!damage_to(&log, "X").is_empty() && heal_to(&log, "A").len() == 1, "{}", log.join("\n"));
    // chosen while hurt: still one heal, as it lands
    let hurt_first = [
        ("switch 1", "move 1"),
        ("switch 0", "move 0"),
        ("move 0", "move 1"),
        ("move 0", "move 1"),
        ("move 0", "move 1"),
    ];
    let log = battle("Future Sight", &["Seismic Toss", "Splash"], &hurt_first);
    assert!(damage_to(&log, "X").len() == 1 && heal_to(&log, "A").len() == 1, "{}", log.join("\n"));
    // Nature Power calls an attack: that one heals, once, the attack's share
    let log = battle(
        "Nature Power",
        &["Seismic Toss", "Splash"],
        &[("switch 1", "move 1"), ("switch 0", "move 0"), ("move 0", "move 1")],
    );
    let share = (f64::from(max_hp(&log, "A")) * number("virizion", "attack", (3, 0))).floor() as u32;
    assert!(!damage_to(&log, "X").is_empty() && heal_to(&log, "A") == [share], "{}", log.join("\n"));
    // Copycat calls the foe's Seismic Toss: the first one may fail (nothing to copy yet)
    let log = battle("Copycat", &["Seismic Toss"], &[("move 0", "move 0"), ("move 0", "move 0")]);
    let called = damage_to(&log, "X").len();
    assert!(called > 0, "it called a move: {}", log.join("\n"));
    assert_eq!(heal_to(&log, "A").len(), called, "{}", log.join("\n"));
    let turns = [("move 0", "move 0"), ("move 0", "move 1"), ("move 0", "move 1")];
    let log = battle("Tackle", &["Heal Block", "Seismic Toss"], &turns);
    assert!(damage_to(&log, "X").len() > 1 && !has(&log, "Affix virizion"), "{}", log.join("\n"));
}

/// A whole random double battle with the affix on one Pokémon: its log.
fn random_battle(affix: &str, seed: u64) -> Vec<String> {
    let m = |name: &str, species: &str, item: Option<&str>, moves: &[&str], affixes: &[&str]| {
        json!({"name": name, "species": species, "ability": "No Ability", "item": item, "moves": moves,
               "nature": "Hardy", "level": 50, "gender": "M", "affixes": affixes})
    };
    let me = vec![
        m(
            "Holder",
            "Exploud",
            Some("Sitrus Berry"),
            &["Hyper Voice", "Bite", "Earthquake", "Thunder Wave"],
            &[affix],
        ),
        m("Partner", "Audino", None, &["Growl", "Helping Hand", "Tackle", "Sing"], &[]),
        m("Bench", "Furret", None, &["Quick Attack", "Tail Whip", "Hyper Voice", "U-turn"], &[]),
    ];
    let foe = vec![
        m("Top", "Hitmontop", None, &["Fake Out", "Mach Punch", "Double Team", "Toxic"], &[]),
        m("Hippo", "Hippowdon", None, &["Earthquake", "Roar", "Amnesia", "Sandstorm"], &[]),
        m("Fast", "Jolteon", None, &["Thunderbolt", "Thunder Wave", "Charm", "Swift"], &[]),
    ];
    let mut battle = start(Format::Doubles, me, foe, seed);
    while !battle.ended() && battle.turn() < 20 {
        for p in battle.waiting_for() {
            battle.choose(&p, "randomall").unwrap();
        }
    }
    battle.full_log()
}

/// "252 EVs = one grade's worth more", for every affix EVs count for, as whole battles: with full
/// EVs an affix at grade 1 fights the very battle it fights at grade 2 without, line for line, and
/// grade 2 with full EVs grade 3's. And EVs do change the battle.
#[test]
fn full_evs_are_the_next_grade() {
    // (not the Marksman: its critical hits come with grade 2 itself, a step EVs don't take; its
    // accuracy with full EVs is the next grade's, which the test above counts; nor Virizion and
    // Suicune: EVs move only their chance to cure, not what they heal)
    for d in affixes::table()
        .affixes
        .iter()
        .filter(|d| !d.evs.is_empty() && !["marksman", "virizion", "suicune"].contains(&d.key.as_str()))
    {
        let mut evs_changed_a_battle = false;
        for seed in 0..2 {
            for grade in 1..d.grades {
                let with_full_evs = random_battle(&id(&d.key, grade, FULL_EVS), seed);
                let next_grade = random_battle(&id(&d.key, grade + 1, 0), seed);
                assert_eq!(with_full_evs, next_grade, "{} at grade {grade}, seed {seed}", d.key);
                evs_changed_a_battle |= with_full_evs != random_battle(&id(&d.key, grade, 0), seed);
            }
            // above grade 3 there is no grade: full EVs still add
            let top = random_battle(&id(&d.key, d.grades, 0), seed);
            evs_changed_a_battle |= top != random_battle(&id(&d.key, d.grades, FULL_EVS), seed);
        }
        // (these change every hit, so something differs; a chance may not come up in two
        // battles, and the tests above count those)
        if ["stout", "veteran", "meloetta"].contains(&d.key.as_str()) {
            assert!(evs_changed_a_battle, "{}: EVs changed nothing", d.key);
        }
    }
}

#[test]
fn only_a_strength_an_affix_can_have_is_a_condition() {
    let is = |name: &str| affixes::condition(name).unwrap().is_some();
    assert!(is("affixswift") && is("affixswiftg1") && is("affixswiftg3") && is("affixswiftg3e252"));
    assert!(is("affixswiftg2e1") && is("affixveterang1e126"));
    // no such grade, more than full EVs, EVs on an affix they don't count for, no such affix
    assert!(!is("affixswiftg4") && !is("affixswiftg0") && !is("affixjirachig2"));
    assert!(!is("affixswiftg2e253") && !is("affixdialgag3e126") && !is("affixnobodyg1"));
    // and other conditions' names are no affix's
    assert!(!is("burn") && !is("affix") && !is("affixswiftg") && !is("affixswifte100"));
    // battler finds one with EVs through the data store, though it isn't laid in beforehand
    assert!(!affixes::conditions().unwrap().contains_key(&battler_data::Id::from("affixswiftg2e126")));
    let me = vec![mon("A", "Snorlax", &["Tackle"], &["affixswiftg2e126"])];
    let log = play(Format::Singles, me, vec![mon("X", "Snorlax", &["Tackle"], &[])], &[SINGLE], 1);
    assert!(log.iter().find(|l| l.starts_with("move|")).unwrap().contains("mon:A,me"));
}

/// The Foe AI plays ahead on a fair copy of the battle (ai/view.rs): of the player's affixes it
/// keeps only those that showed themselves, at their grade, **without what the Pokémon's EVs
/// add** (it doesn't know the EVs: it guesses none, as for the stats).
#[test]
fn the_foe_ai_sees_a_shown_affix_at_its_grade_and_never_the_evs() {
    use duo_engine::ai::{seen::Seen, view};
    // the Swift never shows itself; Touched by Dialga does on entry, the Brawler when it hits
    let holder =
        mon("A", "Machamp", &["Tackle"], &["affixswiftg3e126", &id("dialga", 1, 0), &id("brawler", 3, 200)]);
    let mut battle = start(Format::Singles, vec![holder], vec![defender(&["Splash"], &[])], 1);
    let mut seen = Seen::new();
    seen.observe(&battle.new_log());
    let before = view::affix_ids(&mut view::fair_copy(&battle, "me", &seen, 1).unwrap(), "me").unwrap();
    assert_eq!(before, [[id("dialga", 1, 0)]], "before the Brawler hit");
    battle.choose("me", "move 0").unwrap();
    battle.choose("foe", "move 0").unwrap();
    let turn = battle.new_log();
    assert!(has(&turn, "condition:Affix brawler"), "{}", turn.join("\n"));
    seen.observe(&turn);
    let mut copy = view::fair_copy(&battle, "me", &seen, 1).unwrap();
    assert_eq!(view::affix_ids(&mut copy, "me").unwrap(), [[id("dialga", 1, 0), id("brawler", 3, 0)]]);
    // the real battle still has them all
    let mut real = battle.try_clone().unwrap();
    assert_eq!(
        view::affix_ids(&mut real, "me").unwrap(),
        [["affixswiftg3e126".to_owned(), id("dialga", 1, 0), id("brawler", 3, 200)]]
    );
    // and the copy plays on: the Brawler without EVs hits, a turn like any other
    copy.choose("me", "move 0").unwrap();
    copy.choose("foe", "move 0").unwrap();
    assert!(has(&copy.new_log(), "damage|mon:Def,foe"));
}
