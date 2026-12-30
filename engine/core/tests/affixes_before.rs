//! **Pokémon from before the affix update fight exactly as they did** (docs/BATTLE_ENGINE.md
//! "Affix grades"): an affix written without a grade (`affixswift`: every Pokémon caught in 0.2.x,
//! every trainer's hand-made set) is read as its `was` grade, and this file proves that the `was`
//! grade is the affix as it was, against four files **written by the code from before grades**:
//!
//! 1. **The rule itself** (`tests/data/affix_conditions_before.json`): the condition battler gets
//!    for `affix<key>` is the very one that code built, text for text. The five affixes whose rule
//!    now has grades in it (Dialga, Tornadus, Thundurus, Victini, the Scrapper) can't be
//!    the same text: they are named here, and proven by 2 and 3.
//!    Giratina and Virizion were made stronger since, for these Pokémon too ([`STRONGER`]): they
//!    are left out of 1, 2 and 3.
//! 2. **Whole double battles** (`affix_battles_before.json`): 12 seeded battles per affix, every
//!    choice random, give the very logs that code gave (a hash, the log's length and how often the
//!    affix acted, per battle).
//! 3. **Whole triple battles** (`affix_triples_before.json`): 6 per affix, the holder in the
//!    middle, where it has three foes next to it (a rule that counts foes shows only here).
//! 4. **The rolls** (`affix_rolls_before.json`): a seed gives the affixes it gave, for a wild
//!    Pokémon of each rarity and for every currency item (60 seeds each): the grades are rolled
//!    after everything else. Proven on **0.2.6's list** ([`old_list`]: today's list without what came
//!    after it), because which affixes a seed gives depends on what there is to pick from. The whole
//!    list picks from more, so the same seed may give another affix; what may not change with it
//!    (how many, no old affix's rarity or place) is
//!    `a_longer_list_changes_which_affixes_come_not_how_many`.
//!
//! One thing the engine writes today isn't compared, because it is no rule: `"%acts%"`, the line
//! `acts|…` that tells the battle screen an affix does something now (2026-12-27; docs/BATTLE_ENGINE.md
//! "Affix effects"). [`without_acts`] takes the statement out of 1 and [`battle`] the lines out of 2
//! and 3; all the rest must still be the same, to the byte.
//!
//! The bench's Pidgeot plays 2 and 3 with **the Whirlwind of the time** ([`OLD_WHIRLWIND`]): it never
//! pushed anyone out, and since 2026-12-28 it does (Playwright, 2026-12-29: the fixed one in the game, the
//! old one only here). This file is about affixes; the fixed move's tests are in names.rs and engine/host.
//!
//! **This test never writes those files, and nothing may write them from newer code**: they are
//! what "before" means. Each file's hash is pinned below ([`FIXTURES`]), so a changed file is a
//! changed test, in plain sight. How they were made (docs/BATTLE_ENGINE.md "Affix grades", "The
//! files from before"): commit 29696a07 holds main's engine as it was before grades (main at
//! f43cdec6) plus an early form of this file; in a scratch copy of that commit, this file's
//! `*_now` functions were run and their results written out.
//! Needs `make engine-setup`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::OnceLock;

use duo_engine::affixes::{self, Affixes, Dice, Holder, Table};
use duo_engine::currency::{self, Job, Target};
use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::{Value, json};

const CONDITIONS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/affix_conditions_before.json");
const BATTLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/affix_battles_before.json");
const TRIPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/affix_triples_before.json");
const ROLLS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/affix_rolls_before.json");

/// Each file from before with the hash of its bytes ([`fnv`]). **A hash changes only when
/// Playwright has agreed that "before" itself was wrong**; a red proof is never fixed here.
const FIXTURES: [(&str, u64); 4] = [
    (CONDITIONS, 0xc79e_dd63_d679_6bd8),
    (BATTLES, 0x3563_3def_8b73_66a0),
    (TRIPLES, 0x405a_b6f9_35a3_b634),
    (ROLLS, 0x0a30_5c21_4dff_cdbd),
];

/// A file from before, read as JSON, after checking that it is the file that was pinned.
fn before(path: &str) -> BTreeMap<String, Value> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let pinned = FIXTURES.iter().find(|(file, _)| *file == path).expect("a pinned file").1;
    assert_eq!(
        fnv(bytes.iter().copied()),
        pinned,
        "{path} is not the file the code from before grades wrote (it reads {:#018x})",
        fnv(bytes.iter().copied())
    );
    serde_json::from_slice(&bytes).unwrap()
}

/// The affixes whose rule's text changed with the grades (their `was` grade is proven by the
/// battles alone).
const REWRITTEN: [&str; 5] = ["dialga", "tornadus", "thundurus", "victini", "scrapper"];

/// The two that were **made stronger on purpose for Pokémon caught before, too** (Playwright,
/// 2026-12-26: caught Pokémon may get stronger, never weaker). Their battles can't be the same any
/// more. What they had is still held here, word for word ([`what_the_stronger_two_had_is_still_there`]);
/// what they gained is tested not to cost the holder anything (affix_grades.rs: `giratina*`,
/// `virizion*`). One exception, agreed with Playwright on 2026-12-26: a hit that goes through Protect is a
/// hit, so what a foe has for being hit (Weakness Policy, Justified) can act.
const STRONGER: [&str; 2] = ["giratina", "virizion"];

/// Today's 36: the affixes 0.2.6 had (later ones have no "before").
const LAST_OLD_ID: u8 = 36;

/// Whirlwind as battler's data still has it: `force_switch` one level too deep, where its reader skips
/// it. An id of its own keeps our fix (engine/core/data/moves.json) off it; the log only tells the name.
const OLD_WHIRLWIND: &str = r#"{"oldwhirlwind": {
    "name": "Whirlwind", "category": "Status", "primary_type": "Normal", "accuracy": "exempt", "pp": 20,
    "priority": -6, "target": "Normal",
    "flags": ["BypassSubstitute", "FailCopycat", "Mirror", "NoAssist", "Reflectable", "Wind"],
    "hit_effect": {"target": {"force_switch": true}},
    "z_move": {"boosts": {"spd": 1}}
}}"#;

/// The engine with one move more, [`OLD_WHIRLWIND`]: read from a copy of the data folder, which is gone
/// again once it's in memory.
fn engine() -> &'static Engine {
    static E: OnceLock<Engine> = OnceLock::new();
    E.get_or_init(|| {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../third_party/battler/battle-data/data");
        let copy = std::env::temp_dir().join(format!("duo-affixes-before-{}", std::process::id()));
        copy_folder(&data, &copy).expect("make engine-setup");
        std::fs::write(copy.join("moves/old_whirlwind.json"), OLD_WHIRLWIND).unwrap();
        let engine = Engine::load(&copy);
        std::fs::remove_dir_all(&copy).unwrap();
        engine.unwrap()
    })
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in from.read_dir()? {
        let entry = entry?;
        let to = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &to)?;
        } else {
            std::fs::copy(entry.path(), to)?;
        }
    }
    Ok(())
}

/// The old affixes' keys, in id order.
fn old_keys() -> Vec<String> {
    let mut all: Vec<_> = affixes::table().affixes.iter().filter(|a| a.id <= LAST_OLD_ID).collect();
    all.sort_by_key(|a| a.id);
    all.iter().map(|a| a.key.clone()).collect()
}

/// An affix as 0.2.6 wrote it for battler: no grade, the Veteran with a type.
fn old_id(key: &str) -> String {
    if key == "veteran" { "affixveteran:normal".to_owned() } else { format!("affix{key}") }
}

/// The condition battler gets for each old affix written without a grade.
fn conditions_now() -> BTreeMap<String, Value> {
    let conds = affixes::conditions().unwrap();
    old_keys()
        .iter()
        .map(|key| {
            let c = conds.get(&battler_data::Id::from(format!("affix{key}"))).expect("its condition");
            (key.clone(), without_acts(serde_json::to_value(c).unwrap()))
        })
        .collect()
}

/// A rule without what `"%acts%"` became in it: the `if` on the turn it last acted, and its block.
fn without_acts(rule: Value) -> Value {
    match rule {
        Value::Array(statements) => {
            let mut out = Vec::new();
            let mut statements = statements.into_iter();
            while let Some(statement) = statements.next() {
                if statement.as_str().is_some_and(|s| s.starts_with("if !$effect_state.acted.is_defined")) {
                    let block = statements.next().expect("its block");
                    assert_eq!(block.as_array().map(Vec::len), Some(2), "only the turn and the line");
                } else {
                    out.push(without_acts(statement));
                }
            }
            Value::Array(out)
        }
        Value::Object(fields) => fields.into_iter().map(|(k, v)| (k, without_acts(v))).collect(),
        other => other,
    }
}

#[test]
fn an_affix_without_a_grade_has_the_rule_it_had() {
    let now = conditions_now();
    let before = before(CONDITIONS);
    assert_eq!(before.len(), usize::from(LAST_OLD_ID), "0.2.6 had 36 affixes");
    for (key, was) in &before {
        if REWRITTEN.contains(&key.as_str()) || STRONGER.contains(&key.as_str()) {
            continue;
        }
        assert_eq!(now.get(key), Some(was), "the rule of {key} changed for Pokémon caught before");
    }
}

/// Every callback the stronger two had is still there as it was: Virizion's as the code from before
/// wrote it; Giratina's (rewritten for the grades) as it stood when its battles were still the same as
/// before (main at ff235d1c6).
#[test]
fn what_the_stronger_two_had_is_still_there() {
    let now = conditions_now();
    let callbacks = |c: &Value| c["condition"]["callbacks"].as_object().unwrap().clone();
    for (event, was) in callbacks(&before(CONDITIONS)["virizion"]) {
        assert_eq!(callbacks(&now["virizion"]).get(&event), Some(&was), "virizion's {event}");
    }
    let shown = json!("if !$effect_state.shown:");
    let show = json!(["$effect_state.shown = true", "log_activate: $effect_state.target with_target"]);
    let giratina = callbacks(&now["giratina"]);
    for (event, was) in [
        (
            "on_any_modify_boosts",
            json!([
                "require $effect.is_defined and $effect.is_move else return",
                "require $effect.source == $effect_state.target and $target != $effect_state.target else return",
                "$cut_def = $boosts.def > 0",
                "$cut_spd = 3 >= 2 and $boosts.spd > 0",
                "require $cut_def or $cut_spd else return",
                shown,
                show,
                "if $cut_def:",
                ["$boosts.def = 0"],
                "if $cut_spd:",
                ["$boosts.spd = 0"],
                "return $boosts"
            ]),
        ),
        ("on_use_move", json!(["if 3 >= 3 and $move.category != status:", ["$move.ignore_evasion = true"]])),
        (
            "on_source_modify_accuracy",
            json!(["if 3 >= 3 and func_call(get_boost: $target.boosts eva) > 0:", [shown, show]]),
        ),
    ] {
        assert_eq!(giratina.get(event), Some(&was), "giratina's {event}");
    }
}

/// One Pokémon in battler's team format.
fn mon(name: &str, species: &str, ability: &str, item: Option<&str>, moves: &[&str], level: u8) -> Value {
    json!({"name": name, "species": species, "ability": ability, "item": item, "moves": moves,
           "nature": "Hardy", "level": level, "gender": "M"})
}

/// The holder's two kits: an attacker (sound, contact, spread and status moves, a healing
/// Berry) and a wall (a Berry that softens a hit, moves that raise its own stats).
fn holder(kit: usize, affix: &str) -> Value {
    let mut m = if kit == 0 {
        mon(
            "Holder",
            "Exploud",
            "No Ability",
            Some("Sitrus Berry"),
            &["Hyper Voice", "Bite", "Earthquake", "Thunder Wave"],
            50,
        )
    } else {
        mon(
            "Holder",
            "Snorlax",
            "No Ability",
            Some("Chople Berry"),
            &["Body Slam", "Rock Slide", "Yawn", "Icy Wind"],
            50,
        )
    };
    m["affixes"] = json!([affix]);
    m
}

/// The teams round the holder: a weak partner and a bench (allies faint, the holder comes back
/// in), foes that lower stats, raise their own, flinch, poison, force out and set a sandstorm.
fn teams(kit: usize, affix: &str) -> (Vec<Value>, Vec<Value>) {
    let me = vec![
        holder(kit, affix),
        mon("Partner", "Audino", "No Ability", None, &["Growl", "Helping Hand", "Tackle", "Sing"], 30),
        mon(
            "Bench",
            "Furret",
            "No Ability",
            None,
            &["Quick Attack", "Tail Whip", "Hyper Voice", "U-turn"],
            40,
        ),
        mon(
            "Bench2",
            "Pidgeot",
            "No Ability",
            None,
            &["Air Slash", "Roost", "Old Whirlwind", "Quick Attack"],
            40,
        ),
    ];
    let foe = vec![
        mon("Top", "Hitmontop", "Intimidate", None, &["Fake Out", "Mach Punch", "Double Team", "Toxic"], 50),
        mon("Hippo", "Hippowdon", "Sand Stream", None, &["Earthquake", "Roar", "Amnesia", "Growl"], 50),
        mon(
            "Bulk",
            "Cloyster",
            "No Ability",
            None,
            &["Iron Defense", "Icy Wind", "Rock Blast", "Will-O-Wisp"],
            45,
        ),
        mon("Fast", "Jolteon", "No Ability", None, &["Thunderbolt", "Thunder Wave", "Charm", "Swift"], 45),
    ];
    (me, foe)
}

/// One battle's whole log (without the `acts|…` lines, which came later): every choice random, at most 25 turns. In a triple the holder leads
/// from the middle place, with three foes next to it.
fn battle(format: Format, kit: usize, affix: &str, seed: u64) -> Vec<String> {
    let (mut me, foe) = teams(kit, affix);
    if format == Format::Triples {
        me.swap(0, 1);
    }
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
    while !battle.ended() && battle.turn() < 25 {
        for p in battle.waiting_for() {
            battle.choose(&p, "randomall").unwrap();
        }
    }
    let mut log = battle.full_log();
    log.retain(|line| !line.starts_with("acts|"));
    log
}

/// FNV-1a: the same on every machine and in every Rust version (the standard library's hasher
/// promises neither).
fn fnv(bytes: impl Iterator<Item = u8>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A log's hash: its lines, each ended by a newline.
fn hash(log: &[String]) -> u64 {
    fnv(log.iter().flat_map(|l| l.bytes().chain(*b"\n")))
}

const SEEDS: u64 = 6;

/// Every old affix's battles in `format` with each of `kits` kits: per battle (affix/kit/seed) the
/// log's hash, its length and how often the affix acted.
fn battles_now(format: Format, kits: usize) -> BTreeMap<String, Value> {
    let keys = old_keys();
    // Rust note: `thread::scope` lets the threads borrow `keys`; it waits for all of them.
    std::thread::scope(|scope| {
        let handles: Vec<_> = keys
            .iter()
            .map(|key| {
                scope.spawn(move || {
                    let mut out = Vec::new();
                    for kit in 0..kits {
                        for seed in 0..SEEDS {
                            let log = battle(format, kit, &old_id(key), seed);
                            let acted = log.iter().filter(|l| l.contains(&format!("Affix {key}"))).count();
                            out.push((
                                format!("{key}/{kit}/{seed}"),
                                json!({"hash": format!("{:016x}", hash(&log)), "lines": log.len(), "acted": acted}),
                            ));
                        }
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().unwrap()).collect()
    })
}

/// `now` is `before`, battle for battle, and the battles made every rewritten rule act at least
/// `acted` times (a battle where one never does proves nothing).
fn same_battles(now: &BTreeMap<String, Value>, before: &BTreeMap<String, Value>, kits: usize, acted: u64) {
    assert_eq!(before.len(), usize::from(LAST_OLD_ID) * kits * SEEDS as usize);
    let stronger = |k: &str| STRONGER.iter().any(|s| k.starts_with(&format!("{s}/")));
    let differ: Vec<&String> =
        before.iter().filter(|(k, was)| !stronger(k) && now.get(*k) != Some(was)).map(|(k, _)| k).collect();
    assert!(differ.is_empty(), "these battles (affix/kit/seed) came out differently: {differ:?}");
    for key in REWRITTEN {
        let times: u64 = before
            .iter()
            .filter(|(k, _)| k.starts_with(&format!("{key}/")))
            .map(|(_, v)| v["acted"].as_u64().unwrap())
            .sum();
        assert!(times >= acted, "{key} acted only {times} times in its battles");
    }
}

#[test]
fn an_affix_without_a_grade_fights_the_battles_it_fought() {
    same_battles(&battles_now(Format::Doubles, 2), &before(BATTLES), 2, 6);
}

#[test]
fn an_affix_without_a_grade_fights_the_triple_battles_it_fought() {
    same_battles(&battles_now(Format::Triples, 1), &before(TRIPLES), 1, 3);
}

/// A set as 0.2.6 knew it: its rarity, its affixes and the Veteran's type (no grades).
fn without_grades(a: &Affixes) -> Value {
    json!({"rarity": a.rarity, "ids": a.ids, "veteran_type": a.veteran_type})
}

/// A Tepig (it can still evolve) with both of Emboar's types, so that no affix is barred to it.
const TEPIG: Holder = Holder {
    species: 498,
    form: 0,
    gender: 0,
    pid: 0x1234_5678,
    nature: 0,
    moves: [0; 4],
    own_set: false,
    own_types: &[9, 1],
};

/// The list as 0.2.6 had it: the affixes that came later taken out of today's (and nothing else: an
/// old affix with another weight, kind or rarity than it had shows in the rolls).
fn old_list() -> Table {
    let mut list = affixes::table().clone();
    list.affixes.retain(|a| a.id <= LAST_OLD_ID);
    assert_eq!(list.affixes.len(), usize::from(LAST_OLD_ID));
    list
}

/// What each seed rolls from `list`: a wild Pokémon of each rarity, and each currency item used on
/// it.
fn rolls_from(list: &Table) -> BTreeMap<String, Value> {
    // Fire and Fighting: the game's type numbers of the Pokémon rolled for
    let types = TEPIG;
    let mut now = BTreeMap::new();
    for tier in 1..=4u8 {
        for seed in 0..60u64 {
            let wild = list.roll_set(tier, &types, &mut Dice::new(seed));
            now.insert(format!("wild/{tier}/{seed}"), without_grades(&wild));
            // (the nine jobs 0.2.6 had; a later one has no "before")
            for job in &Job::ALL[..9] {
                let on = Target { affixes: &wild, egg: false, affixes_off: false, holder: types };
                if let Ok(after) = currency::apply_from(list, *job, on, &mut Dice::new(seed ^ 0x5EED)) {
                    now.insert(format!("{}/{tier}/{seed}", job.key()), without_grades(&after));
                }
            }
        }
    }
    now
}

#[test]
fn a_seed_gives_the_affixes_it_gave() {
    let (now, before) = (rolls_from(&old_list()), before(ROLLS));
    assert_eq!(before.len(), 1263);
    let differ: Vec<&String> =
        before.iter().filter(|(k, was)| now.get(*k) != Some(was)).map(|(k, _)| k).collect();
    assert!(differ.is_empty(), "these rolls (job/rarity/seed) came out differently: {differ:?}");
}

/// The affixes that came after 0.2.6 change **which** affixes a seed gives, and nothing else: the
/// free functions roll from the whole list, a wild Pokémon has as many affixes as from the old one,
/// and every new affix can come.
#[test]
fn a_longer_list_changes_which_affixes_come_not_how_many() {
    let (old, whole, types) = (old_list(), affixes::table(), TEPIG);
    let mut came = std::collections::BTreeSet::new();
    for tier in 1..=4u8 {
        for seed in 0..2_000u64 {
            let before = old.roll_set(tier, &types, &mut Dice::new(seed));
            let now = affixes::roll_set(tier, &types, &mut Dice::new(seed));
            assert_eq!(now, whole.roll_set(tier, &types, &mut Dice::new(seed)));
            assert_eq!(now.rarity, before.rarity, "rarity {tier}, seed {seed}");
            assert_eq!(now.ids.len(), before.ids.len(), "rarity {tier}, seed {seed}");
            came.extend(now.ids);
        }
    }
    let all: std::collections::BTreeSet<u8> = whole.affixes.iter().map(|a| a.id).collect();
    assert_eq!(came, all, "every affix can come");
}

/// "Room for one more" and "may lose one" ask the list that is rolled from, not the game's own.
#[test]
fn a_list_goes_by_its_own_counts() {
    let mut one_only = affixes::table().clone();
    one_only.rarities.values_mut().for_each(|r| r.count = [1, 1]);
    let mut dice = Dice::new(1);
    let one = one_only.roll_set(1, &TEPIG, &mut dice);
    assert_eq!(one.ids.len(), 1);
    assert!(affixes::has_room(&one) && !one_only.has_room(&one));
    assert_eq!(one_only.add_one(&one, &TEPIG, &mut dice), None);
    let two = affixes::table().add_one(&one, &TEPIG, &mut dice).unwrap();
    assert!(affixes::can_lose(&two));
    one_only.rarities.values_mut().for_each(|r| r.count = [2, 2]);
    assert_eq!(one_only.remove_one(&two, &mut dice), None);
}
