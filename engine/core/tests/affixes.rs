//! Affixes (Engine 9, src/affixes.json + data/affix_effects.json): each affix's rule in a real
//! battle on battler. Needs `make engine-setup`.
//!
//! Each test sets up a small battle where the affix should act, plays it, and reads the log.

use std::sync::OnceLock;

use duo_engine::affixes::{self, Affixes};
use duo_engine::names::Names;
use duo_engine::party_tier::{self, Row, Tier};
use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::{Value, json};

/// The engine, loaded once for every test in this file.
fn engine() -> &'static Engine {
    // Rust note: a `static` lives for the whole program; `OnceLock` fills it the first time.
    static E: OnceLock<Engine> = OnceLock::new();
    E.get_or_init(|| Engine::load_default().expect("make engine-setup"))
}

/// One Pokémon (battler's team format), with affixes (`affixdialga`, `affixveteran:fire`).
fn mon(name: &str, species: &str, moves: &[&str], affixes: &[&str]) -> Value {
    json!({"name": name, "species": species, "ability": "No Ability", "moves": moves,
           "nature": "Hardy", "level": 50, "affixes": affixes})
}

fn with(mut m: Value, key: &str, v: Value) -> Value {
    m[key] = v;
    m
}

/// A battle of two teams; each turn's choices for "me" and "foe"; the whole log.
fn play(format: Format, me: Vec<Value>, foe: Vec<Value>, turns: &[(&str, &str)], seed: u64) -> Vec<String> {
    let team = |m: Vec<Value>| serde_json::from_value(json!({ "members": m })).unwrap();
    let setup = Setup {
        run_effects: Default::default(),
        format,
        seed: Some(seed),
        mega: false,
        sides: [
            vec![Player { id: "me".into(), name: "me".into(), kind: Kind::Trainer, team: team(me) }],
            vec![Player { id: "foe".into(), name: "foe".into(), kind: Kind::Trainer, team: team(foe) }],
        ],
    };
    let mut battle = engine().start(&setup).unwrap();
    let mut log = battle.new_log();
    for (a, b) in turns {
        if battle.ended() {
            break;
        }
        battle.choose("me", a).unwrap_or_else(|e| panic!("me {a}: {e:#}\n{}", log.join("\n")));
        battle.choose("foe", b).unwrap_or_else(|e| panic!("foe {b}: {e:#}\n{}", log.join("\n")));
        log.extend(battle.new_log());
    }
    log
}

fn has(log: &[String], part: &str) -> bool {
    log.iter().any(|l| l.contains(part))
}

/// Lines starting with `part` (battler's public copies after a private line not counted).
fn count(log: &[String], part: &str) -> usize {
    let mut n = 0;
    let mut skip_next = false;
    for (i, l) in log.iter().enumerate() {
        if skip_next {
            skip_next = false;
            continue;
        }
        if i > 0 && log[i - 1].starts_with("split|") {
            skip_next = true;
        }
        if l.starts_with(part) {
            n += 1;
        }
    }
    n
}

/// The damage each `damage|mon:<who>…|health:a/b` line did. battler writes a line with exact
/// HP right after `split|…` and then a public copy in percent: the copies are skipped.
fn damage_to(log: &[String], who: &str) -> Vec<u32> {
    let mut last: Option<u32> = None;
    let mut out = Vec::new();
    let mut skip_next = false;
    for (i, l) in log.iter().enumerate() {
        if skip_next {
            skip_next = false;
            continue;
        }
        if i > 0 && log[i - 1].starts_with("split|") {
            skip_next = true;
        }
        if !l.contains(&format!("mon:{who},")) && !l.contains(&format!("|name:{who}|")) {
            continue;
        }
        let Some(h) = l.split('|').find_map(|p| p.strip_prefix("health:")) else { continue };
        let (now, max): (u32, u32) = match h.split_once('/') {
            Some((n, m)) => (n.parse().unwrap(), m.parse().unwrap()),
            None => (h.parse().unwrap(), last.unwrap_or(0)),
        };
        let before = last.unwrap_or(max);
        if l.starts_with("damage|") {
            out.push(before.saturating_sub(now));
        }
        last = Some(now);
    }
    out
}

/// Damage the same attack does with and without an affix (same seed, so the same roll).
fn compare(affix: &str, attacker_has_it: bool, format: Format, moves: (&str, &str)) -> (u32, u32) {
    let run = |with_affix: bool| {
        let a: &[&str] = if with_affix && attacker_has_it { &[affix] } else { &[] };
        let d: &[&str] = if with_affix && !attacker_has_it { &[affix] } else { &[] };
        let me =
            vec![mon("Atk", "Machamp", &[moves.0, "Splash"], a), mon("Atk2", "Machamp", &["Splash"], &[])];
        let foe = vec![
            with_lvl(mon("Def", "Snorlax", &["Splash"], d)),
            with_lvl(mon("Def2", "Snorlax", &["Splash"], &[])),
        ];
        let me = if format == Format::Singles { me[..1].to_vec() } else { me };
        let foe = if format == Format::Singles { foe[..1].to_vec() } else { foe };
        let turn = if format == Format::Singles { (moves.1, "move 0") } else { (moves.1, "move 0;move 0") };
        let log = play(format, me, foe, &[turn], 5);
        damage_to(&log, "Def").first().copied().unwrap_or(0)
    };
    (run(false), run(true))
}

/// [`compare`]'s singles battle summed over 20 seeds: the dice can fall differently once an affix
/// is on, so a factor is checked on totals.
fn compare_sum(affix: &str, attacker_has_it: bool, mv: &str) -> (u32, u32) {
    let run = |with_affix: bool, seed: u64| {
        let a: &[&str] = if with_affix && attacker_has_it { &[affix] } else { &[] };
        let d: &[&str] = if with_affix && !attacker_has_it { &[affix] } else { &[] };
        let me = vec![mon("Atk", "Machamp", &[mv], a)];
        let foe = vec![with_lvl(mon("Def", "Snorlax", &["Splash"], d))];
        let log = play(Format::Singles, me, foe, &[("move 0", "move 0")], seed);
        damage_to(&log, "Def").first().copied().unwrap_or(0)
    };
    (0..20).map(|s| (run(false, s), run(true, s))).fold((0, 0), |(p, w), (a, b)| (p + a, w + b))
}

#[test]
fn every_affix_has_a_rule_and_valid_numbers() {
    let conds = affixes::conditions().unwrap();
    assert_eq!(conds.len(), affixes::table().affixes.len());
    let mut ids: Vec<u8> = affixes::table().affixes.iter().map(|a| a.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), affixes::table().affixes.len(), "affix ids must be unique");
}

#[test]
fn bytes_round_trip() {
    let names = Names::builtin().unwrap();
    let a = affixes::from_keys(
        "champion",
        &["dialga".into(), "victini".into(), "veteran:Fire".into(), "swift".into()],
        &names,
    )
    .unwrap();
    let (mut b, mut c) = ([0u8; 32], [0u8; 32]);
    a.write_blocks(&mut b, &mut c);
    assert_eq!(Affixes::from_blocks(&b, &c), a);
    assert_eq!(a.to_battler(&names), vec!["affixdialga", "affixvictini", "affixveteran:fire", "affixswift"]);
    assert_eq!(a.name_of(19, &names).unwrap(), "the Fire Veteran");
}

#[test]
fn rolls_follow_the_rules() {
    let t = affixes::table();
    // a wild Pokémon on a route, no party tier
    let route_none = party_tier::odds(Row::Route, Tier::None);
    let mut tiers = [0u32; 5];
    for seed in 0..20_000u64 {
        let a = affixes::roll_with(&[9, 2], seed, route_none);
        tiers[usize::from(a.rarity)] += 1;
        let r = t.rarity(a.rarity);
        if let Some(r) = r {
            let n = a.ids.len() as u8;
            assert!(n >= r.count[0] && n <= r.count[1], "{a:?}");
            for id in &a.ids {
                assert!(r.allows.contains(&t.get(*id).unwrap().weight), "{a:?}");
            }
            let pre = a.ids.iter().filter(|&&i| t.get(i).unwrap().kind == affixes::Kind::Prefix).count();
            assert!(pre <= 4 && a.ids.len() - pre <= 4);
            if a.ids.contains(&19) {
                assert!(matches!(a.veteran_type, Some(9) | Some(2)));
            }
        } else {
            assert!(a.ids.is_empty());
        }
    }
    // 85 / 10 / 4 / 0.9 / 0.1 %
    assert!((16_500..17_500).contains(&tiers[0]), "{tiers:?}");
    assert!((1_800..2_200).contains(&tiers[1]), "{tiers:?}");
    assert!((650..950).contains(&tiers[2]), "{tiers:?}");
    assert!((120..250).contains(&tiers[3]), "{tiers:?}");
    assert!(tiers[4] < 60, "{tiers:?}");
    // the same seed, the same roll
    assert_eq!(affixes::roll_with(&[1], 77, route_none), affixes::roll_with(&[1], 77, route_none));
}

#[test]
fn dialga_slows_both_foes_on_entry() {
    let me = vec![mon("A", "Machamp", &["Splash"], &["affixdialga"]), mon("B", "Machamp", &["Splash"], &[])];
    let foe = vec![mon("X", "Snorlax", &["Splash"], &[]), mon("Y", "Snorlax", &["Splash"], &[])];
    let log = play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0;move 0")], 1);
    assert!(has(&log, "activate|mon:A,me,1|condition:Affix dialga"), "{}", log.join("\n"));
    assert!(has(&log, "unboost|mon:X,foe,1|stat:spe|by:1"), "{}", log.join("\n"));
    assert!(has(&log, "unboost|mon:Y,foe,2|stat:spe|by:1"), "{}", log.join("\n"));
}

#[test]
fn palkia_spread_moves_not_weakened_and_sentinel_takes_less() {
    let (plain, with) = compare("affixpalkia", true, Format::Doubles, ("Rock Slide", "move 0;move 0"));
    assert!(with > plain, "palkia {plain} -> {with}");
    let (plain, with) = compare("affixsentinel", false, Format::Doubles, ("Rock Slide", "move 0;move 0"));
    assert!(with < plain, "sentinel {plain} -> {with}");
}

#[test]
fn giratina_ignores_raised_defences() {
    let run = |a: &[&str]| {
        let me = vec![mon("Atk", "Machamp", &["Close Combat", "Splash"], a)];
        let foe = vec![with_lvl(mon("Def", "Snorlax", &["Iron Defense", "Splash"], &[]))];
        let log = play(Format::Singles, me, foe, &[("move 1", "move 0"), ("move 0", "move 1")], 3);
        (damage_to(&log, "Def").first().copied().unwrap_or(0), log)
    };
    let (plain, _) = run(&[]);
    let (with, log) = run(&["affixgiratina"]);
    assert!(with > plain * 3 / 2, "{plain} -> {with}\n{}", log.join("\n"));
    assert!(has(&log, "condition:Affix giratina"));
}

#[test]
fn giratina_ignores_raised_evasion() {
    // the foe uses Double Team twice (+2 evasion: Tackle hits 60%); the affix always hits
    let hits = |a: &[&str]| {
        let mut n = 0;
        for seed in 0..20 {
            let me = vec![mon("Atk", "Machamp", &["Splash", "Tackle"], a)];
            let foe = vec![with_lvl(mon("Def", "Snorlax", &["Double Team", "Splash"], &[]))];
            let turns = [
                ("move 0", "move 0"),
                ("move 0", "move 0"),
                ("move 1", "move 1"),
                ("move 1", "move 1"),
                ("move 1", "move 1"),
            ];
            n += count(&play(Format::Singles, me, foe, &turns, seed), "damage|mon:Def,foe");
        }
        n
    };
    let (plain, with) = (hits(&[]), hits(&["affixgiratina"]));
    assert_eq!(with, 60, "every Tackle hits: {plain} -> {with}");
    assert!(plain < 50, "{plain} -> {with}");
}

#[test]
fn reshiram_zekrom_kyurem_darkrai_add_effects_to_attacks() {
    for (affix, sign) in
        [("affixreshiram", "status:Burn"), ("affixzekrom", "status:Paralysis"), ("affixdarkrai", "Yawn")]
    {
        let mut hits = 0;
        for seed in 0..40 {
            let me = vec![mon("Atk", "Snorlax", &["Tackle"], &[affix])];
            let foe = vec![with(mon("Def", "Snorlax", &["Splash"], &[]), "level", json!(100))];
            let log = play(Format::Singles, me, foe, &[("move 0", "move 0"); 3], seed);
            if log.iter().any(|l| l.contains(sign) && l.contains("Def,foe")) {
                hits += 1;
                assert!(
                    has(&log, &format!("Affix {}", &affix[5..])),
                    "{affix} isn't named:\n{}",
                    log.join("\n")
                );
            }
        }
        // 3 attacks × 10% in each of 40 battles: about 11 battles with at least one
        assert!((3..25).contains(&hits), "{affix}: {hits} of 40");
    }
}

#[test]
fn kyurem_lowers_speed_one_time_in_five() {
    // 1/5 a hit (2026-12-01; was 1/10): count the hits that lowered Speed over many attacks
    let (mut lowered, mut attacks) = (0, 0);
    for seed in 0..40 {
        let me = vec![mon("Atk", "Snorlax", &["Tackle"], &["affixkyurem"])];
        let foe = vec![with(mon("Def", "Snorlax", &["Splash"], &[]), "level", json!(100))];
        let log = play(Format::Singles, me, foe, &[("move 0", "move 0"); 5], seed);
        attacks += count(&log, "move|mon:Atk,me,1");
        let here =
            log.iter().filter(|l| l.starts_with("unboost|mon:Def,foe") && l.contains("stat:spe")).count();
        if here > 0 {
            assert!(has(&log, "Affix kyurem"), "isn't named:\n{}", log.join("\n"));
        }
        lowered += here;
    }
    // 200 attacks × 1/5 = 40 (± ~11 at 2 sigma); 1/10 would be 20
    let share = lowered as f64 / attacks as f64;
    assert!((0.13..0.28).contains(&share), "{lowered} of {attacks}");
}

#[test]
fn cresselia_and_medic_heal_each_turn() {
    let me = vec![
        mon("A", "Snorlax", &["Splash"], &["affixcresselia", "affixmedic"]),
        mon("B", "Snorlax", &["Splash"], &[]),
    ];
    let foe = vec![mon("X", "Machamp", &["Tackle"], &[]), mon("Y", "Machamp", &["Tackle"], &[])];
    let log = play(Format::Doubles, me, foe, &[("move 0;move 0", "move 0,1;move 0,2")], 1);
    assert!(
        log.iter().any(|l| l.starts_with("heal|mon:A,me,1") && l.contains("Affix cresselia")),
        "{}",
        log.join("\n")
    );
    assert!(
        log.iter().any(|l| l.starts_with("heal|mon:B,me,2") && l.contains("Affix medic")),
        "{}",
        log.join("\n")
    );
}

#[test]
fn cobalion_halves_the_first_super_effective_hit() {
    let run = |a: &[&str]| {
        let me = vec![mon("Atk", "Machamp", &["Close Combat"], &[])];
        let foe = vec![with(mon("Def", "Snorlax", &["Splash"], a), "level", json!(100))];
        let log = play(Format::Singles, me, foe, &[("move 0", "move 0"), ("move 0", "move 0")], 4);
        damage_to(&log, "Def")
    };
    let plain = run(&[]);
    let with = run(&["affixcobalion"]);
    assert!(with[0] * 3 < plain[0] * 2, "{plain:?} -> {with:?}");
    assert!(with[1] * 4 > plain[1] * 3, "only the first: {plain:?} -> {with:?}");
}

#[test]
fn terrakion_and_avenger_answer_an_ally_fainting() {
    let me = vec![
        mon("A", "Machamp", &["Tackle"], &["affixterrakion", "affixavenger"]),
        with(mon("B", "Magikarp", &["Splash"], &[]), "level", json!(1)),
    ];
    let foe = vec![mon("X", "Snorlax", &["Tackle"], &[]), mon("Y", "Snorlax", &["Tackle"], &[])];
    let log = play(
        Format::Doubles,
        me,
        foe,
        &[("move 0,1;move 0", "move 0,2;move 0,2"), ("move 0,1", "move 0,1;move 0,1")],
        2,
    );
    assert!(has(&log, "condition:Affix terrakion"), "{}", log.join("\n"));
    assert!(has(&log, "boost|mon:A,me,1|stat:atk|by:1"), "{}", log.join("\n"));
    assert!(has(&log, "condition:Affix avenger"), "{}", log.join("\n"));
}

#[test]
fn virizion_cures_its_status_sometimes() {
    let mut cured = 0;
    for seed in 0..20 {
        let me = vec![with(mon("A", "Snorlax", &["Splash"], &["affixvirizion"]), "level", json!(100))];
        let foe = vec![mon("X", "Machamp", &["Toxic", "Splash"], &[])];
        let log = play(
            Format::Singles,
            me,
            foe,
            &[("move 0", "move 0"), ("move 0", "move 1"), ("move 0", "move 1")],
            seed,
        );
        if has(&log, "curestatus|mon:A,me,1") {
            cured += 1;
            assert!(has(&log, "condition:Affix virizion"));
        }
    }
    // 2/5 at each of ~3 turn ends (2026-12-01; was 3/10): about 16 of 20
    assert!((11..=20).contains(&cured), "{cured} of 20");
}

#[test]
fn tornadus_speeds_up_once_when_hit() {
    let me = vec![with(mon("A", "Snorlax", &["Splash"], &["affixtornadus"]), "level", json!(100))];
    let foe = vec![mon("X", "Machamp", &["Tackle"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0"); 3], 1);
    assert_eq!(count(&log, "boost|mon:A,me,1|stat:spe|by:1"), 1, "{}", log.join("\n"));
}

#[test]
fn thundurus_first_attack_and_trickster_first_status_move_go_first() {
    // a slow Snorlax against a fast Jolteon: with the affix its first attack goes first, the
    // second doesn't
    let me = vec![mon("A", "Snorlax", &["Tackle", "Growl"], &["affixthundurus"])];
    let foe = vec![mon("X", "Jolteon", &["Splash"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0"), ("move 0", "move 0")], 1);
    let order: Vec<&String> = log.iter().filter(|l| l.starts_with("move|")).collect();
    assert!(order[0].contains("mon:A,me"), "{order:?}");
    assert!(order[2].contains("mon:X,foe"), "{order:?}");
    // the Trickster: its first two status moves go first, the third doesn't (2026-12-01; was one)
    let me = vec![mon("A", "Snorlax", &["Growl", "Tackle"], &["affixtrickster"])];
    let foe = vec![mon("X", "Jolteon", &["Splash"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0"); 3], 1);
    let order: Vec<&String> = log.iter().filter(|l| l.starts_with("move|")).collect();
    assert!(order[0].contains("mon:A,me"), "{order:?}");
    assert!(order[2].contains("mon:A,me"), "{order:?}");
    assert!(order[4].contains("mon:X,foe"), "{order:?}");
}

#[test]
fn landorus_and_unshaken_never_flinch_landorus_stays_in() {
    for affix in ["affixlandorus", "affixunshaken"] {
        let me = vec![mon("A", "Snorlax", &["Tackle"], &[affix]), mon("B", "Snorlax", &["Tackle"], &[])];
        let foe = vec![mon("X", "Ambipom", &["Fake Out", "Roar"], &[])];
        let log = play(Format::Singles, me, foe, &[("move 0", "move 0")], 1);
        assert!(!has(&log, "cant|mon:A,me,1|from:Flinch"), "{affix}:\n{}", log.join("\n"));
        assert!(has(&log, "move|mon:A,me,1"), "{affix}:\n{}", log.join("\n"));
    }
    let me =
        vec![mon("A", "Snorlax", &["Splash"], &["affixlandorus"]), mon("B", "Snorlax", &["Splash"], &[])];
    let foe = vec![mon("X", "Ambipom", &["Roar"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0")], 1);
    assert!(!has(&log, "drag|"), "{}", log.join("\n"));
    // Ground moves hurt it ×0.9 (2026-12-01), others as before
    let (plain, with) = compare_sum("affixlandorus", false, "Earthquake");
    assert!(ratio(plain, with, 0.86, 0.94), "ground {plain} -> {with}");
    let (plain, with) = compare_sum("affixlandorus", false, "Close Combat");
    assert!(ratio(plain, with, 0.97, 1.03), "not ground {plain} -> {with}");
}

/// `with` / `plain` lies between `lo` and `hi`.
fn ratio(plain: u32, with: u32, lo: f64, hi: f64) -> bool {
    let r = with as f64 / plain.max(1) as f64;
    (lo..=hi).contains(&r)
}

#[test]
fn unshaken_ignores_intimidate() {
    let me = vec![mon("A", "Snorlax", &["Splash"], &["affixunshaken"])];
    let foe = vec![with(mon("X", "Gyarados", &["Splash"], &[]), "ability", json!("Intimidate"))];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0")], 1);
    assert!(!has(&log, "unboost|mon:A,me,1"), "{}", log.join("\n"));
    assert!(has(&log, "condition:Affix unshaken"), "{}", log.join("\n"));
}

#[test]
fn jirachi_survives_one_hit_from_full() {
    let me = vec![with(mon("A", "Magikarp", &["Splash"], &["affixjirachi"]), "level", json!(5))];
    let foe = vec![mon("X", "Machamp", &["Close Combat"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0"), ("move 0", "move 0")], 1);
    assert!(has(&log, "condition:Affix jirachi"), "{}", log.join("\n"));
    assert_eq!(count(&log, "faint|mon:A,me,1"), 1, "fainted on the second hit:\n{}", log.join("\n"));
}

#[test]
fn hooh_heals_the_partner_when_it_faints() {
    let me = vec![
        with(mon("A", "Magikarp", &["Splash"], &["affixhooh"]), "level", json!(1)),
        mon("B", "Snorlax", &["Splash"], &[]),
    ];
    let foe = vec![mon("X", "Machamp", &["Tackle"], &[]), mon("Y", "Machamp", &["Tackle"], &[])];
    let log = play(
        Format::Doubles,
        me,
        foe,
        &[("move 0;move 0", "move 0,2;move 0,2"), ("move 0;move 0", "move 0,1;move 0,1")],
        1,
    );
    assert!(
        log.iter().any(|l| l.starts_with("heal|mon:B,me,2") && l.contains("Affix hooh")),
        "{}",
        log.join("\n")
    );
}

#[test]
fn power_affixes_raise_damage() {
    for (affix, mv) in [
        ("affixmeloetta", "Hyper Voice"),
        ("affixbrawler", "Tackle"),
        ("affixduelist", "Tackle"),
        ("affixopener", "Tackle"),
        ("affixveteran:normal", "Tackle"),
    ] {
        let (plain, with) = compare(affix, true, Format::Singles, (mv, "move 0"));
        assert!(with > plain, "{affix}: {plain} -> {with}");
    }
    // the numbers raised on 2026-12-01: Meloetta ×1.4 (was 1.3), the Duelist ×1.3 (was 1.2)
    let (plain, with) = compare_sum("affixmeloetta", true, "Hyper Voice");
    assert!(ratio(plain, with, 1.33, 1.47), "meloetta {plain} -> {with}");
    let (plain, with) = compare_sum("affixduelist", true, "Close Combat");
    assert!(ratio(plain, with, 1.24, 1.36), "duelist {plain} -> {with}");
    // Meloetta: a status sound move (Growl) is unchanged and doesn't show it
    let me = vec![mon("A", "Snorlax", &["Growl"], &["affixmeloetta"])];
    let foe = vec![mon("X", "Snorlax", &["Splash"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0")], 1);
    assert!(has(&log, "unboost|mon:X,foe,1|stat:atk|by:1"), "{}", log.join("\n"));
    assert!(!has(&log, "Affix meloetta"), "{}", log.join("\n"));
    // the Bodyguard is the partner's
    let run = |a: &[&str]| {
        let me = vec![mon("Atk", "Machamp", &["Tackle"], &[]), mon("Guard", "Machamp", &["Splash"], a)];
        let foe = vec![mon("Def", "Snorlax", &["Splash"], &[]), mon("Def2", "Snorlax", &["Splash"], &[])];
        damage_to(&play(Format::Doubles, me, foe, &[("move 0,1;move 0", "move 0;move 0")], 5), "Def")[0]
    };
    assert!(run(&["affixbodyguard"]) > run(&[]));
}

#[test]
fn defence_affixes_lower_damage() {
    let (plain, with) = compare("affixveteran:fighting", false, Format::Singles, ("Close Combat", "move 0"));
    assert!(with < plain, "veteran {plain} -> {with}");
    let (plain, with) = compare("affixstout", false, Format::Singles, ("Close Combat", "move 0"));
    assert!(with < plain, "stout {plain} -> {with}");
}

#[test]
fn finisher_and_survivor_act_below_their_hp() {
    // second hit on a damaged target: the Finisher's is bigger
    let run = |a: &[&str]| {
        let me = vec![mon("Atk", "Machamp", &["Close Combat"], a)];
        let foe = vec![with(mon("Def", "Snorlax", &["Splash"], &[]), "level", json!(100))];
        damage_to(&play(Format::Singles, me, foe, &[("move 0", "move 0"); 4], 6), "Def")
    };
    let plain = run(&[]);
    let with = run(&["affixfinisher"]);
    assert_eq!(plain[0], with[0]);
    assert!(with.iter().zip(&plain).any(|(w, p)| w > p), "{plain:?} -> {with:?}");
}

#[test]
fn swift_is_faster() {
    // ×1.15 (2026-12-01; was 1.1): a Lv 50 Snorlax (Speed 35) with it (40) outruns a Lv 58 one
    // (39), which ×1.1 (38) didn't
    for seed in 0..6 {
        let me = vec![mon("A", "Snorlax", &["Tackle"], &["affixswift"])];
        let foe = vec![with(mon("X", "Snorlax", &["Tackle"], &[]), "level", json!(58))];
        let log = play(Format::Singles, me, foe, &[("move 0", "move 0")], seed);
        let first = log.iter().find(|l| l.starts_with("move|")).unwrap();
        assert!(first.contains("mon:A,me"), "{first}");
    }
    // two equal Snorlax: the Swift one always moves first
    for seed in 0..6 {
        let me = vec![mon("A", "Snorlax", &["Tackle"], &["affixswift"])];
        let foe = vec![mon("X", "Snorlax", &["Tackle"], &[])];
        let log = play(Format::Singles, me, foe, &[("move 0", "move 0")], seed);
        let first = log.iter().find(|l| l.starts_with("move|")).unwrap();
        assert!(first.contains("mon:A,me"), "{first}");
    }
}

#[test]
fn the_screens_show_the_lasting_stat_changes() {
    let id = |key: &str| affixes::table().by_key(key).unwrap().id;
    let stats = [120, 50, 41, 35, 60, 43];
    // the Swift: Speed 35 -> 40, the number `swift_is_faster` proves in battle
    let swift = affixes::lasting_stats(&[id("swift")], stats);
    assert_eq!(swift.stats, [120, 50, 41, 40, 60, 43]);
    assert_eq!(swift.by, [0, 0, 0, id("swift"), 0, 0]);
    // the Stout: both defenses, rounded down (45.1 and 47.3)
    let stout = affixes::lasting_stats(&[id("stout")], stats);
    assert_eq!(stout.stats, [120, 50, 45, 35, 60, 47]);
    assert_eq!(stout.by, [0, 0, id("stout"), 0, 0, id("stout")]);
    // both at once, beside one that changes no stat
    let both = affixes::lasting_stats(&[id("dialga"), id("swift"), id("stout")], stats);
    assert_eq!(both.stats, [120, 50, 45, 40, 60, 47]);
    // every other affix leaves the page alone: what it does depends on the battle (the Survivor)
    for def in affixes::table().affixes.iter().filter(|d| d.key != "swift" && d.key != "stout") {
        let same = affixes::lasting_stats(&[def.id], stats);
        assert_eq!((same.stats, same.by), (stats, [0; 6]), "{}", def.key);
    }
    assert_eq!(affixes::lasting_stats(&[], stats).stats, stats);
    // a low stat that rounds back to what it was isn't named as changed (9.9 -> 9; 6.9 -> 6)
    let low = affixes::lasting_stats(&[id("stout"), id("swift")], [20, 9, 9, 6, 9, 10]);
    assert_eq!((low.stats, low.by), ([20, 9, 9, 6, 9, 11], [0, 0, 0, 0, 0, id("stout")]));
}

/// A new affix that works on a stat makes someone decide whether the screens show it: the ones there
/// are today (the Survivor's depends on its HP, so it isn't shown).
#[test]
fn the_affixes_that_work_on_a_stat_are_known() {
    let effects: serde_json::Value =
        serde_json::from_str(include_str!("../data/affix_effects.json")).unwrap();
    let on_a_stat = |key: &str| {
        let callbacks = effects[key]["callbacks"].as_object();
        let stats = ["on_modify_atk", "on_modify_def", "on_modify_spe", "on_modify_spa", "on_modify_spd"];
        callbacks.is_some_and(|c| stats.iter().any(|s| c.contains_key(*s)))
    };
    let mut keys: Vec<_> =
        affixes::table().affixes.iter().map(|d| d.key.as_str()).filter(|k| on_a_stat(k)).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["stout", "survivor", "swift"]);
}

#[test]
fn marksman_hits_more() {
    let mut plain = 0;
    let mut with = 0;
    for seed in 0..40 {
        for (a, n) in [(&[][..], &mut plain), (&["affixmarksman"][..], &mut with)] {
            let me = vec![with_lvl(mon("A", "Machamp", &["Focus Blast"], a))];
            let foe = vec![with_lvl(mon("X", "Snorlax", &["Splash"], &[]))];
            let log = play(Format::Singles, me, foe, &[("move 0", "move 0"); 2], seed);
            *n += count(&log, "damage|mon:X,foe");
        }
    }
    assert!(with > plain, "{plain} -> {with}");
}

#[test]
fn marksman_raises_critical_hits_without_contact() {
    // +1 critical-hit stage on moves that don't make contact (2026-12-01), none on contact moves
    let crits = |a: &[&str], mv: &str| {
        let mut n = 0;
        for seed in 0..60 {
            let me = vec![mon("A", "Machamp", &[mv], a)];
            let foe = vec![with_lvl(mon("X", "Snorlax", &["Splash"], &[]))];
            n += count(&play(Format::Singles, me, foe, &[("move 0", "move 0"); 2], seed), "crit|");
        }
        n
    };
    assert!(crits(&["affixmarksman"], "Swift") > crits(&[], "Swift") + 3);
    // contact: about the same (the dice can fall a little differently with an affix on)
    assert!(crits(&["affixmarksman"], "Tackle") <= crits(&[], "Tackle") + 3);
}

fn with_lvl(m: Value) -> Value {
    with(m, "level", json!(100))
}

#[test]
fn scrapper_answers_a_stat_drop_once() {
    let me = vec![mon("A", "Snorlax", &["Splash"], &["affixscrapper"])];
    let foe = vec![mon("X", "Machamp", &["Growl"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0"); 2], 1);
    assert_eq!(count(&log, "boost|mon:A,me,1|stat:atk|by:1"), 1, "{}", log.join("\n"));
}

#[test]
fn hoarder_eats_its_berry_twice() {
    let me = vec![with(
        with_lvl(mon("A", "Snorlax", &["Splash"], &["affixhoarder"])),
        "item",
        json!("Sitrus Berry"),
    )];
    let foe = vec![mon("X", "Machamp", &["Close Combat"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0"); 3], 1);
    assert!(has(&log, "condition:Affix hoarder"), "{}", log.join("\n"));
    assert_eq!(count(&log, "heal|mon:A,me,1"), 2, "{}", log.join("\n"));
    // each heal 25% bigger (2026-12-01): a quarter of its HP × 5/4
    let heals = heal_to(&log, "A");
    let max = max_hp(&log, "A");
    assert_eq!(heals.len(), 2, "{heals:?}");
    for h in heals {
        assert!((h as i64 - (max * 5 / 16) as i64).abs() <= 1, "heal {h} of {max}");
    }
}

#[test]
fn hoarder_resist_berry_softens_more() {
    // a Chilan Berry halves a Normal hit; the Hoarder's takes it down to 3/8 (2026-12-01)
    let run = |a: &[&str]| {
        let me = vec![with_lvl(mon("Atk", "Machamp", &["Body Slam"], &[]))];
        let foe = vec![with(with_lvl(mon("Def", "Snorlax", &["Splash"], a)), "item", json!("Chilan Berry"))];
        let log = play(Format::Singles, me, foe, &[("move 0", "move 0")], 5);
        (damage_to(&log, "Def")[0], log)
    };
    let (plain, _) = run(&[]);
    let (with, log) = run(&["affixhoarder"]);
    assert!(ratio(plain, with, 0.66, 0.84), "{plain} -> {with}\n{}", log.join("\n"));
}

/// The HP each `heal|mon:<who>…|health:a/b` line gave (battler's public copies skipped, as in
/// [`damage_to`]).
fn heal_to(log: &[String], who: &str) -> Vec<u32> {
    let mut last: Option<u32> = None;
    let mut out = Vec::new();
    let mut skip_next = false;
    for (i, l) in log.iter().enumerate() {
        if skip_next {
            skip_next = false;
            continue;
        }
        if i > 0 && log[i - 1].starts_with("split|") {
            skip_next = true;
        }
        if !l.contains(&format!("mon:{who},")) && !l.contains(&format!("|name:{who}|")) {
            continue;
        }
        let Some(h) = l.split('|').find_map(|p| p.strip_prefix("health:")) else { continue };
        let Some(Ok(now)) = h.split_once('/').map(|(n, _)| n.parse::<u32>()) else { continue };
        if l.starts_with("heal|")
            && let Some(before) = last
        {
            out.push(now.saturating_sub(before));
        }
        last = Some(now);
    }
    out
}

/// The Pokémon's max HP from its first exact `health:a/b`.
fn max_hp(log: &[String], who: &str) -> u32 {
    log.iter()
        .filter(|l| l.contains(&format!("mon:{who},")) || l.contains(&format!("|name:{who}|")))
        .find_map(|l| l.split('|').find_map(|p| p.strip_prefix("health:")).and_then(|h| h.split_once('/')))
        .and_then(|(_, m)| m.parse().ok())
        .unwrap_or(0)
}

#[test]
fn weathered_takes_no_sandstorm_damage() {
    let me = vec![mon("A", "Snorlax", &["Sandstorm", "Tackle"], &["affixweathered"])];
    let foe = vec![mon("X", "Snorlax", &["Splash"], &[])];
    let log = play(Format::Singles, me, foe, &[("move 0", "move 0"), ("move 1", "move 0")], 1);
    assert!(!has(&log, "damage|mon:A,me,1|from:weather"), "{}", log.join("\n"));
    assert!(has(&log, "damage|mon:X,foe,1"), "{}", log.join("\n"));
    assert!(has(&log, "condition:Affix weathered"), "{}", log.join("\n"));
    // ×1.2 in weather (2026-12-01; was 1.1)
    // (critical hits left out: they fall on different battles with and without it)
    let hit = |a: &[&str]| {
        let hits: Vec<u32> = (0..20)
            .filter_map(|seed| {
                let me = vec![with_lvl(mon("A", "Machamp", &["Sandstorm", "Body Slam"], a))];
                let foe = vec![with_lvl(mon("X", "Snorlax", &["Splash"], &[]))];
                let log = play(Format::Singles, me, foe, &[("move 0", "move 0"), ("move 1", "move 0")], seed);
                // the biggest hit is Body Slam (sand's chip is 1/16)
                (!has(&log, "crit|")).then(|| damage_to(&log, "X").into_iter().max().unwrap())
            })
            .collect();
        hits.iter().sum::<u32>() * 100 / hits.len() as u32
    };
    let (plain, with) = (hit(&[]), hit(&["affixweathered"]));
    assert!(ratio(plain, with, 1.15, 1.25), "{plain} -> {with}");
}

#[test]
fn victini_raises_critical_hits() {
    let crits = |a: &[&str]| {
        let mut n = 0;
        for seed in 0..60 {
            let me = vec![mon("A", "Machamp", &["Tackle"], a)];
            let foe = vec![with_lvl(mon("X", "Snorlax", &["Splash"], &[]))];
            n += count(&play(Format::Singles, me, foe, &[("move 0", "move 0"); 2], seed), "crit|");
        }
        n
    };
    assert!(crits(&["affixvictini"]) > crits(&[]) + 3);
}

#[test]
fn survivor_takes_less_once_low() {
    let run = |a: &[&str]| {
        let me = vec![mon("Atk", "Machamp", &["Body Slam"], &[])];
        let foe = vec![with(mon("Def", "Snorlax", &["Splash"], a), "level", json!(60))];
        damage_to(&play(Format::Singles, me, foe, &[("move 0", "move 0"); 10], 6), "Def")
    };
    let plain = run(&[]);
    let with = run(&["affixsurvivor"]);
    assert_eq!(plain[0], with[0], "the same while above half");
    assert!(with.iter().zip(&plain).any(|(w, p)| w < p), "{plain:?} -> {with:?}");
    // below half (2026-12-01; was a third): hits that land while it has between a third and half
    // of its HP are smaller than those above half (the dice differ between runs once an affix is
    // on, so compare averages over many battles, not hit by hit)
    let bands = |a: &[&str]| {
        let (mut above, mut band) = ((0u32, 0u32), (0u32, 0u32));
        for seed in 0..30 {
            let me = vec![mon("Atk", "Machamp", &["Body Slam"], &[])];
            let foe = vec![self::with(mon("Def", "Snorlax", &["Splash"], a), "level", json!(60))];
            let log = play(Format::Singles, me, foe, &[("move 0", "move 0"); 10], seed);
            let full = max_hp(&log, "Def");
            let mut hp = full;
            for d in damage_to(&log, "Def") {
                if hp * 2 > full {
                    above = (above.0 + d, above.1 + 1);
                } else if hp * 3 > full {
                    band = (band.0 + d, band.1 + 1);
                }
                hp = hp.saturating_sub(d);
            }
        }
        (above.0 as f64 / above.1 as f64, band.0 as f64 / band.1 as f64)
    };
    let (above, band) = bands(&[]);
    assert!(band > above * 0.92, "plain: {above:.1} above half, {band:.1} below");
    let (above, band) = bands(&["affixsurvivor"]);
    assert!(band < above * 0.88, "survivor: {above:.1} above half, {band:.1} below");
}
