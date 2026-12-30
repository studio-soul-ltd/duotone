//! The twelve affixes that came after 0.2.x (ids 37 to 48; docs/BATTLE_ENGINE.md "The list and its
//! texts") in real battles: each at every grade, with 0, 126 and 252 EVs where they count, where its
//! rule must do nothing, and in triples where the number of partners or foes matters. How a number is
//! checked: affix_grades.rs. Needs `make engine-setup`.

use duo_engine::Format;
use duo_engine::affixes::FULL_EVS;
use serde_json::{Value, json};

mod affix_support;
use affix_support::{
    DOUBLE, SINGLE, attacker, bystander, check_chance, check_factor, count, damage_to, def, defender, has,
    heal_to, id, max_hp, mon, number, play, share_of, start, strengths, with, with_lvl,
};

/// A foe too weak for any hit, which a hit always knocks out.
fn weakling(name: &str) -> Value {
    with(mon(name, "Magikarp", &["Splash"], &[]), "level", json!(1))
}

/// The same Pokémon with a status problem from before the battle.
fn ailing(m: Value, status: &str) -> Value {
    with(m, "persistent_battle_data", json!({"status": status}))
}

#[test]
fn the_new_affixes_factors_follow_the_grade_and_the_evs() {
    // each: the holder attacks (or is hit) when its rule applies
    let last = |log: &[String]| *damage_to(log, "Def").last().unwrap();
    // Bound by Regigigas: the foe is faster and has moved
    check_factor("regigigas", "factor", false, |a, seed| {
        let foe = vec![with(defender(&["Splash"], &[]), "ivs", json!({"spe": 31}))];
        let me = vec![with_lvl(mon("Atk", "Snorlax", &["Body Slam"], &[a]))];
        last(&play(Format::Singles, me, foe, &[SINGLE], seed))
    });
    // Veiled by Latias: a special hit taken
    check_factor("latias", "factor", false, |a, seed| {
        let me = vec![with_lvl(mon("Atk", "Alakazam", &["Hyper Voice"], &[]))];
        last(&play(Format::Singles, me, vec![defender(&["Splash"], &[a])], &[SINGLE], seed))
    });
    // Kindled by Entei: the holder is poisoned (no other change to its hit)
    check_factor("entei", "factor", false, |a, seed| {
        let me = vec![ailing(attacker(&["Body Slam"], &[a]), "psn")];
        last(&play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE], seed))
    });
    // the Shieldbearer: a hit on its partner
    check_factor("shieldbearer", "factor", false, |a, seed| {
        let foe = vec![defender(&["Splash"], &[]), with_lvl(mon("Guard", "Snorlax", &["Splash"], &[a]))];
        let me = vec![attacker(&["Body Slam"], &[]), bystander("Atk2")];
        last(&play(Format::Doubles, me, foe, &[DOUBLE], seed))
    });
    // the Herald: its partner's first attack after both came out
    check_factor("herald", "factor", false, |a, seed| {
        let me = vec![attacker(&["Body Slam"], &[]), with_lvl(mon("Herald", "Snorlax", &["Splash"], &[a]))];
        let foe = vec![defender(&["Splash"], &[]), bystander("Def2")];
        last(&play(Format::Doubles, me, foe, &[DOUBLE], seed))
    });
    // the Stubborn: a resisted hit (Fighting on Psychic: Slowbro takes half)
    check_factor("stubborn", "factor", false, |a, seed| {
        let me = vec![attacker(&["Close Combat"], &[a])];
        let foe = vec![with_lvl(mon("Def", "Slowbro", &["Splash"], &[]))];
        last(&play(Format::Singles, me, foe, &[SINGLE], seed))
    });
    // the Leveller: the foe has raised a stat (its Speed, which the damage doesn't ask for)
    check_factor("leveller", "factor", false, |a, seed| {
        let me = vec![attacker(&["Splash", "Body Slam"], &[a])];
        let turns = [("move 0", "move 0"), ("move 1", "move 1")];
        last(&play(Format::Singles, me, vec![defender(&["Agility", "Splash"], &[])], &turns, seed))
    });
    // the Unburdened: it holds nothing
    check_factor("unburdened", "factor", false, |a, seed| {
        let me = vec![attacker(&["Body Slam"], &[a])];
        last(&play(Format::Singles, me, vec![defender(&["Splash"], &[])], &[SINGLE], seed))
    });
}

/// The other side of each new factor: where its condition isn't met, the hit is the same at every
/// strength, to the HP, and nothing shows the affix.
#[test]
fn the_new_affixes_do_nothing_where_their_condition_is_not_met() {
    // (the affix; both teams with it on its holder; the turns)
    type Case =
        (&'static str, fn(&[&str]) -> (Vec<Value>, Vec<Value>), &'static [(&'static str, &'static str)]);
    let cases: [Case; 9] = [
        // Regigigas: the holder moves first
        ("regigigas", |a| (vec![attacker(&["Body Slam"], a)], vec![defender(&["Splash"], &[])]), &[SINGLE]),
        // and a foe that has just come in isn't one that has moved
        (
            "regigigas",
            |a| (vec![attacker(&["Body Slam"], a)], vec![bystander("Def1"), defender(&["Splash"], &[])]),
            &[("move 0", "switch 1")],
        ),
        // Latias: a physical hit
        ("latias", |a| (vec![attacker(&["Body Slam"], &[])], vec![defender(&["Splash"], a)]), &[SINGLE]),
        // Entei: no status problem
        ("entei", |a| (vec![attacker(&["Body Slam"], a)], vec![defender(&["Splash"], &[])]), &[SINGLE]),
        // the Shieldbearer: a hit on itself
        (
            "shieldbearer",
            |a| {
                let foe = vec![defender(&["Splash"], a), bystander("Def2")];
                (vec![attacker(&["Body Slam"], &[]), bystander("Atk2")], foe)
            },
            &[DOUBLE],
        ),
        // the Stubborn: a hit at its normal strength
        ("stubborn", |a| (vec![attacker(&["Body Slam"], a)], vec![defender(&["Splash"], &[])]), &[SINGLE]),
        // the Leveller: no stat raised, and one lowered
        ("leveller", |a| (vec![attacker(&["Body Slam"], a)], vec![defender(&["Splash"], &[])]), &[SINGLE]),
        (
            "leveller",
            |a| (vec![attacker(&["Screech", "Body Slam"], a)], vec![defender(&["Splash"], &[])]),
            &[("move 0", "move 0"), ("move 1", "move 0")],
        ),
        // the Unburdened: it holds an item
        (
            "unburdened",
            |a| {
                let me = with(attacker(&["Body Slam"], a), "item", json!("Oran Berry"));
                (vec![me], vec![defender(&["Splash"], &[])])
            },
            &[SINGLE],
        ),
    ];
    for (key, teams, turns) in cases {
        let format = if turns == [DOUBLE] { Format::Doubles } else { Format::Singles };
        for seed in 0..5 {
            let run = |(grade, evs)| {
                let (me, foe) = teams(&[&id(key, grade, evs)]);
                play(format, me, foe, turns, seed)
            };
            // (the dice fall the same at every strength: a hit it changed would differ between them)
            let least = run((1, 0));
            assert!(!damage_to(&least, "Def").is_empty(), "{key}: no hit (seed {seed})");
            for at in strengths(key) {
                let log = run(at);
                assert_eq!(log.join("\n"), least.join("\n"), "{key} at {at:?}, seed {seed}");
                assert!(!has(&log, &format!("Affix {key}")), "{key} at {at:?} shows itself");
            }
        }
    }
}

/// Three allies side by side against three foes: the Shieldbearer in the middle softens the hits on
/// **both** its partners, once each, at every grade.
#[test]
fn the_shieldbearer_in_a_triple_covers_both_partners() {
    let factor = |at| number("shieldbearer", "factor", at);
    let hits = |affix: &[&str], seed: u64| {
        let foe = vec![
            with_lvl(mon("Left", "Snorlax", &["Splash"], &[])),
            with_lvl(mon("Guard", "Snorlax", &["Splash"], affix)),
            with_lvl(mon("Right", "Snorlax", &["Splash"], &[])),
        ];
        let me = vec![bystander("A"), attacker(&["Earthquake"], &[]), bystander("C")];
        let log = play(Format::Triples, me, foe, &[("move 0;move 0;move 0", "move 0;move 0;move 0")], seed);
        ["Left", "Guard", "Right"].map(|who| damage_to(&log, who)[0])
    };
    let total = |affix: &[&str]| {
        (0..20)
            .map(|seed| hits(affix, seed))
            .fold([0; 3], |sum, h| [sum[0] + h[0], sum[1] + h[1], sum[2] + h[2]])
    };
    let plain = total(&[]);
    for at in strengths("shieldbearer") {
        let got = total(&[&id("shieldbearer", at.0, at.1)]);
        assert_eq!(got[1], plain[1], "it takes its own hits whole ({at:?})");
        for side in [0, 2] {
            let share = f64::from(got[side]) / f64::from(plain[side]);
            assert!((share / factor(at) - 1.0).abs() < 0.012, "{at:?}: x{share:.4}, expected {}", factor(at));
        }
    }
}

/// The Herald helps every partner next to it once: in a triple both, each one's next attack only;
/// a status move doesn't use it up; a partner two places away gets nothing.
#[test]
fn the_herald_helps_each_partner_next_to_it_once() {
    let battle = |place: usize, affix: &[&str], turns: &[(&str, &str)], seed: u64| {
        let mut me = vec![attacker(&["Body Slam", "Growl"], &[]), attacker(&["Body Slam", "Growl"], &[])];
        me[1]["name"] = json!("Atk2");
        me.insert(place, with_lvl(mon("Herald", "Snorlax", &["Splash"], affix)));
        let foe = vec![
            with_lvl(mon("Def", "Steelix", &["Splash"], &[])),
            with_lvl(mon("Mid", "Steelix", &["Splash"], &[])),
            with_lvl(mon("Def3", "Steelix", &["Splash"], &[])),
        ];
        play(Format::Triples, me, foe, turns, seed)
    };
    let foes = "move 0;move 0;move 0";
    // in the middle: the left partner hits Def3, the right one Def (a side's places run the other
    // way seen from the other side), twice each
    let twice = [("move 0,3;move 0;move 0,1", foes), ("move 0,3;move 0;move 0,1", foes)];
    // a status move first
    let growl = [("move 1;move 0;move 1", foes), ("move 0,3;move 0;move 0,1", foes)];
    // at the left end: Atk, in the middle, hits Def3; the far one, Atk2, hits Def
    let ends = [("move 0;move 0,3;move 0,1", foes)];
    let sum = |place: usize, affix: &str, turns: &[(&str, &str)], who: &str, nth: usize| -> f64 {
        (0..8).map(|seed| f64::from(damage_to(&battle(place, &[affix], turns, seed), who)[nth])).sum()
    };
    // (the dice fall the same at every strength, so a hit it helps grows as the factor does and one
    // it doesn't help is the same to the HP)
    let was = (def("herald").was, 0);
    let old = id("herald", was.0, was.1);
    for at in strengths("herald") {
        let affix = id("herald", at.0, at.1);
        let factors = number("herald", "factor", at) / number("herald", "factor", was);
        for (place, turns, who, nth, helped) in [
            (1, &twice[..], "Def", 0, true),
            (1, &twice, "Def3", 0, true),
            (1, &twice, "Def", 1, false),
            (1, &twice, "Def3", 1, false),
            (1, &growl, "Def", 0, true),
            (0, &ends, "Def3", 0, true),
            (0, &ends, "Def", 0, false),
        ] {
            let got = sum(place, &affix, turns, who, nth) / sum(place, &old, turns, who, nth);
            let expected = if helped { factors } else { 1.0 };
            let close = if helped { 0.02 } else { f64::EPSILON };
            assert!((got / expected - 1.0).abs() <= close, "{at:?} from {place}: {who} hit {nth}: x{got:.4}");
        }
    }
    // said when it comes out, and not when nobody stands next to it
    let log = battle(1, &["affixherald"], &[], 1);
    assert_eq!(count(&log, "activate|mon:Herald,me,2|condition:Affix herald"), 1);
    let alone = play(
        Format::Singles,
        vec![with_lvl(mon("A", "Snorlax", &["Splash"], &["affixherald"]))],
        vec![bystander("X")],
        &[SINGLE],
        1,
    );
    assert!(!has(&alone, "Affix herald"), "{}", alone.join("\n"));
}

/// A two-turn move's first turn only charges: the help waits for the hit, and the attack after that
/// has none.
#[test]
fn the_heralds_help_waits_for_a_two_turn_moves_hit() {
    // (targets that outlive both hits, or the second would be cut short)
    for (mv, target) in [("Solar Beam", "Snorlax"), ("Fly", "Steelix")] {
        let hits = |at: (u8, u8)| -> [f64; 2] {
            (0..20).fold([0.0; 2], |sum, seed| {
                let me = vec![
                    attacker(&[mv], &[]),
                    with_lvl(mon("Herald", "Snorlax", &["Splash"], &[&id("herald", at.0, at.1)])),
                ];
                // (No Guard: Fly would miss now and then)
                let def = with_lvl(mon("Def", target, &["Splash"], &[]));
                let foe = vec![with(def, "ability", json!("No Guard")), bystander("Def2")];
                // (the charging turn binds it: the turn of the hit asks for the same move again)
                let log = play(Format::Doubles, me, foe, &[DOUBLE; 4], seed);
                let d = damage_to(&log, "Def");
                [sum[0] + f64::from(d[0]), sum[1] + f64::from(d[1])]
            })
        };
        let least = hits((1, 0));
        for at in strengths("herald") {
            let got = hits(at);
            let factors = number("herald", "factor", at) / number("herald", "factor", (1, 0));
            let first = got[0] / least[0];
            assert!(
                (first / factors - 1.0).abs() < 0.03,
                "{mv} at {at:?}: x{first:.4}, expected x{factors:.4}"
            );
            assert!((got[1] - least[1]).abs() < f64::EPSILON, "{mv} at {at:?}: the second one is helped too");
        }
    }
}

/// A partner's attack that misses was its next attack: the one after it is no stronger.
#[test]
fn the_heralds_help_is_used_up_by_a_miss() {
    let hits = |at: (u8, u8), seed: u64| {
        let me = vec![
            attacker(&["Focus Blast"], &[]),
            with_lvl(mon("Herald", "Snorlax", &["Splash"], &[&id("herald", at.0, at.1)])),
        ];
        let log = play(
            Format::Doubles,
            me,
            vec![defender(&["Splash"], &[]), bystander("Def2")],
            &[DOUBLE; 2],
            seed,
        );
        (has(&log, "miss|mon:Def,foe,1"), damage_to(&log, "Def"))
    };
    let (mut missed_first, mut hit_first) = (0, 0);
    for seed in 0..60 {
        let ((missed, least), (_, most)) = (hits((1, 0), seed), hits((3, FULL_EVS), seed));
        match (missed, least.len()) {
            // it missed once: the hit is the first attack (stronger) or the second one (not)
            (true, 1) if most == least => missed_first += 1,
            (true, 1) | (false, 2) => {
                assert!(most[0] > least[0], "seed {seed}: {least:?} {most:?}");
                hit_first += 1;
            }
            _ => {}
        }
    }
    assert!(missed_first >= 5 && hit_first >= 20, "{missed_first} missed first, {hit_first} hit first");
}

/// The Herald's help goes with it: a partner that hadn't attacked yet gets nothing once the Herald
/// has left, and its coming back out helps again.
#[test]
fn the_heralds_help_leaves_with_it_and_comes_again() {
    let turns = [
        ("switch 2;move 1", "move 0;move 0"),
        ("move 0;move 0,1", "move 0;move 0"),
        ("switch 0;move 1", "move 0;move 0"),
        ("move 0;move 0,1", "move 0;move 0"),
    ];
    let hits = |affix: &[&str]| -> [u32; 2] {
        (0..20).fold([0; 2], |sum, seed| {
            let me = vec![
                with_lvl(mon("Herald", "Snorlax", &["Splash"], affix)),
                attacker(&["Body Slam", "Splash"], &[]),
                bystander("C"),
            ];
            let foe = vec![with_lvl(mon("Def", "Steelix", &["Splash"], &[])), bystander("Def2")];
            let log = play(Format::Doubles, me, foe, &turns, seed);
            let d = damage_to(&log, "Def");
            [sum[0] + d[0], sum[1] + d[1]]
        })
    };
    let (least, most) = (hits(&[&id("herald", 1, 0)]), hits(&[&id("herald", 3, FULL_EVS)]));
    assert_eq!(most[0], least[0], "the Herald had left before the first attack");
    let factors = number("herald", "factor", (3, FULL_EVS)) / number("herald", "factor", (1, 0));
    let got = f64::from(most[1]) / f64::from(least[1]);
    assert!((got / factors - 1.0).abs() < 0.02, "x{got:.4}, expected x{factors:.4}");
}

#[test]
fn the_relay_heals_the_one_that_comes_in_for_it() {
    let hurt = |hp: u32| with(bystander("C"), "persistent_battle_data", json!({"hp": hp}));
    let holder = |affix: &str| with_lvl(mon("A", "Snorlax", &["Splash", "U-turn"], &[affix]));
    for at in strengths("relay") {
        let affix = id("relay", at.0, at.1);
        // it is switched out by hand, and leaves by U-turn: the one that comes in gets its share
        for (turns, how) in [
            (&[("switch 1", "move 0")][..], "switched"),
            (&[("move 1", "move 0"), ("switch 1", "")], "U-turn"),
        ] {
            let log = play(Format::Singles, vec![holder(&affix), hurt(100)], vec![bystander("X")], turns, 1);
            let share = def("relay").number("heal", at.0, at.1).unwrap();
            let expected = [share_of(max_hp(&log, "C"), share)];
            assert_eq!(heal_to(&log, "C"), expected, "{how} at {at:?}\n{}", log.join("\n"));
            assert!(has(&log, "from:condition:Affix relay|of:A,me"), "no holder named:\n{}", log.join("\n"));
        }
    }
    // forced out (Roar), too
    let foe = vec![with_lvl(mon("X", "Snorlax", &["Roar"], &[]))];
    let log = play(Format::Singles, vec![holder("affixrelay"), hurt(100)], foe, &[SINGLE], 1);
    assert_eq!(heal_to(&log, "C").len(), 1, "{}", log.join("\n"));
    // once: the next one to come in there gets nothing, and neither does one at full HP
    let turns = [("switch 1", "move 0"), ("switch 2", "move 0")];
    let me = vec![holder("affixrelay"), bystander("B"), hurt(100)];
    let log = play(Format::Singles, me, vec![bystander("X")], &turns, 1);
    assert!(!has(&log, "Affix relay"), "B was at full HP, C came in for B:\n{}", log.join("\n"));
    // and the holder that faints leaves nothing
    let me = vec![
        with(mon("A", "Magikarp", &["Splash"], &["affixrelay"]), "level", json!(1)),
        with(hurt(100), "name", json!("C")),
    ];
    let foe = vec![attacker(&["Tackle"], &[])];
    let log = play(Format::Singles, me, foe, &[SINGLE, ("switch 1", "")], 1);
    assert!(has(&log, "faint|mon:A,me,1") && !has(&log, "Affix relay"), "{}", log.join("\n"));
}

#[test]
fn manaphy_clears_lowered_stats_by_chance_and_only_those() {
    check_chance(
        "manaphy",
        1_500,
        |at| number("manaphy", "chance", at),
        |a, seed| {
            let me = vec![with_lvl(mon("A", "Snorlax", &["Splash"], &[a]))];
            let log = play(Format::Singles, me, vec![mon("X", "Snorlax", &["Growl"], &[])], &[SINGLE], seed);
            has(&log, "clearnegativeboosts|mon:A,me,1|from:condition:Affix manaphy")
        },
    );
    // Curse: Attack and Defense up, Speed down. Whenever it acts, only the Speed goes back; with
    // nothing lowered it never does
    let affix = id("manaphy", 3, FULL_EVS);
    let run = |mv: &str| {
        let me = vec![with_lvl(mon("A", "Snorlax", &[mv, "Body Slam"], &[&affix]))];
        play(Format::Singles, me, vec![bystander("X")], &[SINGLE; 4], 2)
    };
    assert!(has(&run("Curse"), "Affix manaphy") && !has(&run("Curse"), "clearboosts|"));
    assert!(!has(&run("Harden"), "Affix manaphy"), "nothing was lowered");
}

#[test]
fn raikou_speeds_up_after_its_first_knock_outs() {
    let turns = [
        ("move 0", "move 0"),
        ("", "switch 1"),
        ("move 0", "move 0"),
        ("", "switch 2"),
        ("move 0", "move 0"),
        ("", "switch 3"),
        ("move 0", "move 0"),
    ];
    for grade in 1..=3u8 {
        let foes = ["X", "Y", "Z", "V", "W"].map(weakling).to_vec();
        let me = vec![attacker(&["Tackle"], &[&id("raikou", grade, 0)])];
        let log = play(Format::Singles, me, foes, &turns, 1);
        assert_eq!(count(&log, "faint|"), 4, "{}", log.join("\n"));
        assert_eq!(count(&log, "boost|mon:Atk,me,1|stat:spe|by:1"), usize::from(grade));
    }
    // a partner's knock-out doesn't count, nor does its own partner fainting to its Earthquake
    let me = vec![
        with_lvl(mon("A", "Machamp", &["Splash", "Earthquake"], &["affixraikoug3"])),
        attacker(&["Tackle"], &[]),
        bystander("C"),
    ];
    let foe = vec![weakling("X"), bystander("Y")];
    let log = play(Format::Doubles, me, foe, &[("move 0;move 0,1", "move 0;move 0")], 1);
    assert!(has(&log, "faint|mon:X") && !has(&log, "Affix raikou"), "{}", log.join("\n"));
    let me = vec![
        with_lvl(mon("A", "Machamp", &["Earthquake"], &["affixraikoug3"])),
        weakling("B"),
        bystander("C"),
    ];
    let log = play(
        Format::Doubles,
        me,
        vec![bystander("X"), bystander("Y")],
        &[("move 0;move 0", "move 0;move 0")],
        1,
    );
    assert!(has(&log, "faint|mon:B") && !has(&log, "Affix raikou"), "{}", log.join("\n"));
}

/// The knock-out that wins the battle says nothing: no foe is left to be faster than.
#[test]
fn raikou_is_silent_when_the_last_foe_faints() {
    let me = vec![attacker(&["Tackle"], &["affixraikoug3"])];
    let log = play(Format::Singles, me, vec![weakling("X")], &[SINGLE], 1);
    assert!(has(&log, "win|side:0") && !has(&log, "Affix raikou"), "{}", log.join("\n"));
}

/// In a triple, one Earthquake that knocks out three foes counts as three: as many Speed stages as
/// the grade has times.
#[test]
fn raikou_counts_every_foe_of_one_spread_move() {
    for grade in 1..=3u8 {
        let me = vec![
            bystander("B"),
            with_lvl(mon("A", "Machamp", &["Earthquake"], &[&id("raikou", grade, 0)])),
            bystander("C"),
        ];
        let foe = vec![weakling("X"), weakling("Y"), weakling("Z"), bystander("W")];
        let turn = [("move 0;move 0;move 0", "move 0;move 0;move 0")];
        let log = play(Format::Triples, me, foe, &turn, 1);
        assert_eq!(count(&log, "faint|"), 3, "{}", log.join("\n"));
        assert_eq!(count(&log, "boost|mon:A,me,2|stat:spe|by:1"), usize::from(grade), "{}", log.join("\n"));
    }
}

#[test]
fn suicune_cures_the_partners_next_to_it_as_it_comes_out() {
    let sick = |name: &str| ailing(bystander(name), "brn");
    check_chance(
        "suicune",
        1_500,
        |at| number("suicune", "chance", at),
        |a, seed| {
            let me = vec![with_lvl(mon("A", "Snorlax", &["Splash"], &[a])), sick("B")];
            let log = start(Format::Doubles, me, vec![bystander("X"), bystander("Y")], seed).new_log();
            has(&log, "curestatus|mon:B,me,2|status:Burn|from:condition:Affix suicune")
        },
    );
    // in a triple: each of the two partners next to it by its own roll, and the message once
    let foe = || vec![bystander("X"), bystander("Y"), bystander("Z")];
    for at in strengths("suicune") {
        let affix = id("suicune", at.0, at.1);
        let (mut cured, mut said, mut any) = (0, 0, 0);
        for seed in 0..200 {
            let me = vec![sick("B"), with_lvl(mon("A", "Snorlax", &["Splash"], &[&affix])), sick("C")];
            let log = start(Format::Triples, me, foe(), seed).new_log();
            let n = count(&log, "curestatus|");
            cured += n;
            any += usize::from(n > 0);
            said += count(&log, "activate|mon:A,me,2|condition:Affix suicune");
        }
        let p = number("suicune", "chance", at);
        let deviation = (400.0 * p * (1.0 - p)).sqrt();
        assert!((cured as f64 - 400.0 * p).abs() <= 4.0 * deviation, "{at:?}: {cured} of 400");
        assert_eq!(said, any, "{at:?}: said once when it cured anybody");
    }
    // at the end of the row, the far partner isn't next to it
    let affix = id("suicune", 3, FULL_EVS);
    for seed in 0..20 {
        let me = vec![with_lvl(mon("A", "Snorlax", &["Splash"], &[&affix])), bystander("B"), sick("C")];
        assert!(!has(&start(Format::Triples, me, foe(), seed).new_log(), "Affix suicune"));
    }
}

/// Kindled by Entei: a foe's status counts as its own does, a partner's doesn't, and a burn doesn't
/// halve its physical hits.
#[test]
fn entei_burns_brighter_with_either_status_and_a_burn_costs_nothing() {
    let total = |affix: &[&str], mine: Option<&str>, theirs: Option<&str>| -> f64 {
        let ill = |m: Value, s: Option<&str>| s.map_or(m.clone(), |s| ailing(m, s));
        (0..20)
            .map(|seed| {
                let me = vec![ill(attacker(&["Strength"], affix), mine)];
                let foe = vec![ill(defender(&["Splash"], &[]), theirs)];
                f64::from(damage_to(&play(Format::Singles, me, foe, &[SINGLE], seed), "Def")[0])
            })
            .sum()
    };
    let plain = total(&[], None, None);
    for at in strengths("entei") {
        let (affix, factor) = (id("entei", at.0, at.1), number("entei", "factor", at));
        for (mine, theirs) in
            [(None, Some("psn")), (None, Some("brn")), (Some("psn"), Some("psn")), (Some("brn"), None)]
        {
            let got = total(&[&affix], mine, theirs) / plain;
            assert!(
                (got / factor - 1.0).abs() < 0.012,
                "{at:?} {mine:?} {theirs:?}: x{got:.4}, expected x{factor}"
            );
        }
    }
    // at half its HP or below (Super Fang takes half), and not above it. The affix moves the
    // battle's random numbers, so the average hit is compared, without misses and critical hits
    let average = |affix: &[&str], theirs: &str| -> f64 {
        let turns = [("move 0", "move 0"), ("move 1", "move 1")];
        let hits: Vec<f64> = (0..200)
            .filter_map(|seed| {
                let me = vec![attacker(&["Splash", "Strength"], affix)];
                let log = play(Format::Singles, me, vec![defender(&[theirs, "Splash"], &[])], &turns, seed);
                let counts = !damage_to(&log, "Atk").is_empty() && !has(&log, "crit|mon:Def");
                counts.then(|| f64::from(*damage_to(&log, "Def").last().unwrap()))
            })
            .collect();
        assert!(hits.len() > 100, "{theirs}: only {} battles count", hits.len());
        hits.iter().sum::<f64>() / hits.len() as f64
    };
    let (plain_low, plain_high) = (average(&[], "Super Fang"), average(&[], "Tackle"));
    for at in strengths("entei") {
        let (affix, factor) = (id("entei", at.0, at.1), number("entei", "factor", at));
        let low = average(&[&affix], "Super Fang") / plain_low;
        assert!((low / factor - 1.0).abs() < 0.02, "{at:?} at half HP: x{low:.4}, expected x{factor}");
        let high = average(&[&affix], "Tackle") / plain_high;
        assert!((high - 1.0).abs() < 0.02, "{at:?} above half HP: x{high:.4}");
    }
    let partner = |affix: &[&str]| {
        let me = vec![attacker(&["Earthquake"], affix), ailing(bystander("Pal"), "psn")];
        let foe = vec![defender(&["Splash"], &[]), bystander("Def2")];
        damage_to(&play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0;move 0")], 3), "Pal")[0]
    };
    assert_eq!(partner(&[&id("entei", 3, 0)]), partner(&[]), "its partner is hit no harder");
}

/// Cleansed by Suicune: its partner gets the share of its HP as it comes out, and the message is
/// said once; a partner at full HP and without a status gets nothing.
#[test]
fn suicune_heals_its_partner_as_it_comes_out() {
    let battle = |affix: &str, theirs: &str| {
        let me = vec![bystander("B"), bystander("C"), with_lvl(mon("A", "Snorlax", &["Splash"], &[affix]))];
        let foe = vec![with_lvl(mon("X", "Snorlax", &[theirs, "Splash"], &[])), bystander("Y")];
        // (Growl hits both foes: no target to name)
        let first = if theirs == "Growl" { "move 0;move 0" } else { "move 0,1;move 0" };
        let turns = [("move 0;move 0", first), ("move 0;switch 2", "move 1;move 0")];
        play(Format::Doubles, me, foe, &turns, 1)
    };
    for at in strengths("suicune") {
        let log = battle(&id("suicune", at.0, at.1), "Super Fang");
        let expected = (f64::from(max_hp(&log, "B")) * number("suicune", "heal", at)).floor() as u32;
        assert_eq!(heal_to(&log, "B"), [expected], "{at:?}: {}", log.join("\n"));
        assert_eq!(count(&log, "activate|mon:A,me,2|condition:Affix suicune"), 1);
    }
    assert!(!has(&battle(&id("suicune", 3, 0), "Growl"), "Affix suicune"));
}
