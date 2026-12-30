//! What the affix tests share (tests/affixes.rs, affix_grades.rs, affix_new.rs): a small battle of two
//! teams on battler, played by hand, and what its log says. Needs `make engine-setup`.

// Rust note: each file in tests/ is its own program, and each uses only some of these helpers; the
// compiler would warn about the others in every one of them.
#![allow(dead_code)]

use std::sync::OnceLock;

use duo_engine::affixes::{self, BattlerId, Def, FULL_EVS};
use duo_engine::{Battle, Engine, Format, Kind, Player, Setup};
use serde_json::{Value, json};

/// The engine, loaded once for every test in a file.
pub fn engine() -> &'static Engine {
    // Rust note: a `static` lives for the whole program; `OnceLock` fills it the first time.
    static E: OnceLock<Engine> = OnceLock::new();
    E.get_or_init(|| Engine::load_default().expect("make engine-setup"))
}

/// One Pokémon (battler's team format), with affixes (`affixdialga`, `affixveteran:fire`).
pub fn mon(name: &str, species: &str, moves: &[&str], affixes: &[&str]) -> Value {
    json!({"name": name, "species": species, "ability": "No Ability", "moves": moves,
           "nature": "Hardy", "level": 50, "affixes": affixes})
}

pub fn with(mut m: Value, key: &str, v: Value) -> Value {
    m[key] = v;
    m
}

/// A battle of two teams, at its first turn.
pub fn start(format: Format, me: Vec<Value>, foe: Vec<Value>, seed: u64) -> Battle<'static> {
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
    engine().start(&setup).unwrap()
}

/// A battle of two teams; each turn's choices for "me" and "foe" (empty: that side isn't asked, as
/// when only the other one has a fainted Pokémon to replace); the whole log.
pub fn play(
    format: Format,
    me: Vec<Value>,
    foe: Vec<Value>,
    turns: &[(&str, &str)],
    seed: u64,
) -> Vec<String> {
    let mut battle = start(format, me, foe, seed);
    let mut log = battle.new_log();
    for (a, b) in turns {
        if battle.ended() {
            break;
        }
        for (who, choice) in [("me", a), ("foe", b)] {
            if !choice.is_empty() {
                battle
                    .choose(who, choice)
                    .unwrap_or_else(|e| panic!("{who} {choice}: {e:#}\n{}", log.join("\n")));
            }
        }
        log.extend(battle.new_log());
    }
    log
}

pub fn has(log: &[String], part: &str) -> bool {
    log.iter().any(|l| l.contains(part))
}

/// Lines starting with `part` (battler's public copies after a private line not counted).
pub fn count(log: &[String], part: &str) -> usize {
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
pub fn damage_to(log: &[String], who: &str) -> Vec<u32> {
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

/// The same Pokémon at level 100.
pub fn with_lvl(m: Value) -> Value {
    with(m, "level", json!(100))
}

/// The HP each `heal|mon:<who>…|health:a/b` line gave (battler's public copies skipped, as in
/// [`damage_to`]).
pub fn heal_to(log: &[String], who: &str) -> Vec<u32> {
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
pub fn max_hp(log: &[String], who: &str) -> u32 {
    log.iter()
        .filter(|l| l.contains(&format!("mon:{who},")) || l.contains(&format!("|name:{who}|")))
        .find_map(|l| l.split('|').find_map(|p| p.strip_prefix("health:")).and_then(|h| h.split_once('/')))
        .and_then(|(_, m)| m.parse().ok())
        .unwrap_or(0)
}

pub fn def(key: &str) -> &'static Def {
    affixes::table().by_key(key).unwrap_or_else(|| panic!("no affix {key}"))
}

/// battler's name for `key` at a strength, the Veteran with a type.
pub fn id(key: &str, grade: u8, evs: u8) -> String {
    let name = BattlerId::of(def(key), grade, evs).to_string();
    if def(key).wants_own_type() { format!("{name}:normal") } else { name }
}

/// The strengths an affix is tested at: each grade, and with 0, 126 and 252 EVs counted where EVs
/// count.
pub fn strengths(key: &str) -> Vec<(u8, u8)> {
    let d = def(key);
    let evs: &[u8] = if d.evs.is_empty() { &[0] } else { &[0, 126, FULL_EVS] };
    (1..=d.grades).flat_map(|grade| evs.iter().map(move |&e| (grade, e))).collect()
}

/// One of an affix's numbers at a strength, as the file says it.
pub fn number(key: &str, name: &str, (grade, evs): (u8, u8)) -> f64 {
    def(key).number(name, grade, evs).unwrap_or_else(|| panic!("{key} has no {name}")).as_f64()
}

/// A Machamp at level 100 that attacks, and a Snorlax at level 100 that takes it.
pub fn attacker(moves: &[&str], affixes: &[&str]) -> Value {
    with_lvl(mon("Atk", "Machamp", moves, affixes))
}

pub fn defender(moves: &[&str], affixes: &[&str]) -> Value {
    with_lvl(mon("Def", "Snorlax", moves, affixes))
}

pub fn bystander(name: &str) -> Value {
    with_lvl(mon(name, "Snorlax", &["Splash"], &[]))
}

pub const SINGLE: (&str, &str) = ("move 0", "move 0");
pub const DOUBLE: (&str, &str) = ("move 0,1;move 0", "move 0;move 0");

/// A factor on damage (`name` of `key`): `hit(affix, seed)` is the damage of one seeded hit with the
/// affix at that strength. Summed over 20 seeds, each strength against the `was` grade without
/// EVs, the hits differ by the two factors' ratio. `on_a_stat`: the factor is on the holder's
/// Defense, so the damage goes the other way round.
pub fn check_factor(key: &str, name: &str, on_a_stat: bool, hit: impl Fn(&str, u64) -> u32) {
    let total = |at: (u8, u8)| -> u32 { (0..20).map(|seed| hit(&id(key, at.0, at.1), seed)).sum() };
    let was = (def(key).was, 0);
    let base = total(was);
    assert!(base >= 1_000, "{key}: hits too small to tell factors apart ({base} in 20)");
    for at in strengths(key) {
        let factors = number(key, name, at) / number(key, name, was);
        let expected = if on_a_stat { 1.0 / factors } else { factors };
        let got = f64::from(total(at)) / f64::from(base);
        assert!(
            (got / expected - 1.0).abs() < 0.012,
            "{key} {name} at grade {} with {} EVs: the hit is x{got:.4} of the old one, expected x{expected:.4}",
            at.0,
            at.1
        );
    }
}

/// The HP a share of `max` is, rounded down as battler does.
pub fn share_of(max: u32, share: affixes::Ratio) -> u32 {
    u32::try_from(u64::from(max) * share.num / share.den).unwrap()
}

/// How often something comes up over seeded battles: `happened(affix, seed)` at each strength of
/// `key`, against the chance `expected` says for that strength. Within 4 standard deviations (the
/// seeds are fixed: this passes or fails the same way every time).
pub fn check_chance(
    key: &str,
    battles: u64,
    expected: impl Fn((u8, u8)) -> f64,
    happened: impl Fn(&str, u64) -> bool + Sync,
) {
    let all = strengths(key);
    // Rust note: `thread::scope` lets the threads borrow from here; it waits for all of them.
    let counts: Vec<u64> = std::thread::scope(|scope| {
        let handles: Vec<_> = all
            .iter()
            .map(|&(grade, evs)| {
                let happened = &happened;
                scope.spawn(move || {
                    let affix = id(key, grade, evs);
                    (0..battles).filter(|&seed| happened(&affix, seed)).count() as u64
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (&at, &got) in all.iter().zip(&counts) {
        let p = expected(at);
        let mean = p * battles as f64;
        let deviation = (battles as f64 * p * (1.0 - p)).sqrt();
        assert!(
            (got as f64 - mean).abs() <= 4.0 * deviation,
            "{key} at grade {} with {} EVs: {got} of {battles}, expected {mean:.0} (within {:.0})",
            at.0,
            at.1,
            4.0 * deviation
        );
    }
    // and more EVs, more often (0 < 126 < 252), where EVs count
    for (pair, got) in all.windows(2).zip(counts.windows(2)) {
        if pair[0].0 == pair[1].0 {
            assert!(got[0] < got[1], "{key}: {:?} gave {}, {:?} gave {}", pair[0], got[0], pair[1], got[1]);
        }
    }
}
