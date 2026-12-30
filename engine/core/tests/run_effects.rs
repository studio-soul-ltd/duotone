//! Run effects (docs/DUNGEON_REVAMP.md, src/dungeon_effects.json + data/run_effects.json): each
//! engine effect acting in a real battle on battler, and the draw's odds, leave-outs and repeats.
//! Needs `make engine-setup`.
//!
//! The player is side 0 ("me"): buffs and debuffs must act on its Pokémon and never on the
//! foe's; neutral effects on both.

use std::collections::HashMap;
use std::sync::OnceLock;

use duo_engine::run_effects::{self, BuiltBy, DungeonRules, List, Roll, Slot};
use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::{Value, json};

fn engine() -> &'static Engine {
    // Rust note: a `static` lives for the whole program; `OnceLock` fills it the first time.
    static E: OnceLock<Engine> = OnceLock::new();
    E.get_or_init(|| Engine::load_default().expect("make engine-setup"))
}

/// One Pokémon (battler's team format) at level 50.
fn mon(name: &str, species: &str, moves: &[&str]) -> Value {
    json!({"name": name, "species": species, "ability": "No Ability", "moves": moves,
           "nature": "Hardy", "level": 50})
}

fn with(mut m: Value, key: &str, v: Value) -> Value {
    m[key] = v;
    m
}

/// A roll of these effect keys.
fn roll(keys: &[&str]) -> Roll {
    let t = run_effects::table();
    Roll { slots: keys.iter().map(|k| t.by_key(k).unwrap_or_else(|| panic!("no effect {k}")).0).collect() }
}

/// A battle with the roll; each turn's choices for "me" and "foe"; the whole log. A refused
/// choice panics (tests that expect a refusal use [`start`]).
fn play(
    format: Format,
    keys: &[&str],
    me: Vec<Value>,
    foe: Vec<Value>,
    turns: &[(&str, &str)],
    seed: u64,
) -> Vec<String> {
    let mut battle = engine().start(&setup(format, keys, me, foe, seed)).unwrap();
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

fn setup(format: Format, keys: &[&str], me: Vec<Value>, foe: Vec<Value>, seed: u64) -> Setup {
    let team = |m: Vec<Value>| serde_json::from_value(json!({ "members": m })).unwrap();
    Setup {
        format,
        seed: Some(seed),
        mega: false,
        sides: [
            vec![Player { id: "me".into(), name: "me".into(), kind: Kind::Trainer, team: team(me) }],
            vec![Player { id: "foe".into(), name: "foe".into(), kind: Kind::Trainer, team: team(foe) }],
        ],
        run_effects: roll(keys),
    }
}

fn has(log: &[String], part: &str) -> bool {
    log.iter().any(|l| l.contains(part))
}

/// The damage each `damage|mon:<who>…|health:a/b` line did (battler's exact line after `split|`;
/// the public copy in percent is skipped).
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

/// The order the named Pokémon moved in (`move|mon:<name>,…`).
fn movers(log: &[String]) -> Vec<String> {
    log.iter()
        .filter_map(|l| l.strip_prefix("move|mon:"))
        .map(|r| r.split(',').next().unwrap_or_default().to_owned())
        .collect()
}

/// The lines of one turn: after `turn|turn:<n>` up to `turn|turn:<n+1>` (turn 0 = the opening,
/// before the first choice).
fn turn(log: &[String], n: u32) -> Vec<String> {
    let from = if n == 0 {
        0
    } else {
        log.iter().position(|l| *l == format!("turn|turn:{n}")).map_or(log.len(), |i| i + 1)
    };
    let to = log.iter().position(|l| *l == format!("turn|turn:{}", n + 1)).unwrap_or(log.len());
    log[from..to.max(from)].to_vec()
}

/// A move of the request's first Pokémon: (id, disabled).
fn moves_offered(battle: &duo_engine::Battle<'_>, player: &str, place: usize) -> Vec<(String, bool)> {
    let r = battle.request(player).unwrap().unwrap();
    r["active"][place]["moves"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["id"].as_str().unwrap().to_owned(), m["disabled"].as_bool().unwrap_or(false)))
        .collect()
}

// --- the data and the draw ----------------------------------------------------------------------

#[test]
fn the_lists_are_whole_and_every_engine_effect_has_a_rule() {
    let t = run_effects::table();
    // D15: 8 buffs, 8 debuffs, 5 neutral effects; D16: T1-T5 and Dialga's own type effect
    assert_eq!(t.list(List::Buff).len(), 8);
    assert_eq!(t.list(List::Debuff).len(), 8);
    assert_eq!(t.list(List::Neutral).iter().filter(|d| !d.is_type()).count(), 5);
    assert_eq!(t.list(List::Neutral).iter().filter(|d| d.is_type()).count(), 6);
    let conds = run_effects::conditions().unwrap();
    let clauses = run_effects::clauses().unwrap();
    let engine_built =
        List::ALL.iter().flat_map(|&l| t.list(l)).filter(|d| d.built_by == BuiltBy::Engine).count();
    assert_eq!(conds.len(), engine_built);
    assert_eq!(clauses.len(), engine_built);
    // the host's: B1, B6, X2
    let host: Vec<&str> = List::ALL
        .iter()
        .flat_map(|&l| t.list(l))
        .filter(|d| d.built_by == BuiltBy::Host)
        .map(|d| d.key.as_str())
        .collect();
    assert_eq!(host, ["second_wind", "treasure_sense", "no_medicine"]);
    for list in List::ALL {
        for d in t.list(list) {
            assert!(!d.name.is_empty() && !d.text.is_empty(), "{}", d.key);
        }
    }
}

/// Every effect shipped, as saves keep it: (list, id, key). **Append-only**: record 4 stores a
/// rolled effect as `list << 12 | id`, and the key names its rule, its messages and the draw
/// rules, so a shipped entry never changes or goes (it may only gain `"retired": true`). A new
/// effect goes at the end of its list in src/dungeon_effects.json and at the end of its list here,
/// in the same commit.
const SHIPPED: &[(List, &[(u8, &str)])] = &[
    (
        List::Buff,
        &[
            (1, "second_wind"),
            (2, "head_start"),
            (3, "keen_eye"),
            (4, "clear_head"),
            (5, "thick_skin"),
            (6, "treasure_sense"),
            (7, "steady_nerves"),
            (8, "rally"),
        ],
    ),
    (
        List::Debuff,
        &[
            (1, "worn_out"),
            (2, "no_medicine"),
            (3, "heavy_feet"),
            (4, "no_reset"),
            (5, "hesitant"),
            (6, "sour_berries"),
            (7, "cursed_ground"),
            (8, "off_guard"),
        ],
    ),
    (
        List::Neutral,
        &[
            (1, "endless_rain"),
            (2, "blazing_sun"),
            (3, "twisted_space"),
            (4, "heavy_air"),
            (5, "still_air"),
            (6, "high_tide"),
            (7, "deep_current"),
            (8, "molten_ground"),
            (9, "heat_haze"),
            (10, "torn_space"),
            (11, "frozen_hour"),
        ],
    ),
];

#[test]
fn ids_are_append_only() {
    let t = run_effects::table();
    for &(list, shipped) in SHIPPED {
        let now: Vec<(u8, &str)> = t.list(list).iter().map(|d| (d.id, d.key.as_str())).collect();
        assert!(
            now.len() >= shipped.len() && now[..shipped.len()] == *shipped,
            "src/dungeon_effects.json {}: a shipped effect was renumbered, renamed, moved or removed \
             (saves keep these ids: retire one with \"retired\": true, add new ones at the end)\n\
             shipped {shipped:?}\nnow {now:?}",
            list.word()
        );
        // every effect has its pin: a new one is added here in the same commit
        assert_eq!(now.len(), shipped.len(), "{}: pin the new effects in SHIPPED", list.word());
    }
}

#[test]
fn the_draw_rules_name_known_dungeons_and_fit_a_roll() {
    let t = run_effects::table().clone();
    // a key that is neither in src/dungeons.json nor planned (a typo) is refused
    let mut typo = t.clone();
    typo.dungeons.insert("floccesy_wood".into(), DungeonRules::default());
    assert!(run_effects::check(&typo).is_err());
    let mut planned = typo;
    planned.planned.push("floccesy_wood".into());
    assert!(run_effects::check(&planned).is_ok());
    // more than a roll holds, or two weathers of their own
    let mut five = t.clone();
    five.dungeons.get_mut("rift_grotto").unwrap().fixed =
        ["buff:rally", "buff:keen_eye", "debuff:no_reset", "debuff:hesitant", "neutral:heavy_air"]
            .map(String::from)
            .to_vec();
    assert!(run_effects::check(&five).is_err());
    let mut rain_and_sun = t;
    rain_and_sun.dungeons.get_mut("rift_grotto").unwrap().fixed =
        vec!["neutral:endless_rain".into(), "neutral:blazing_sun".into()];
    assert!(run_effects::check(&rain_and_sun).is_err());
}

#[test]
fn roll_points_fit_their_dungeons_draw() {
    // the run-roll review, finding 7: way_in only for a fixed draw (else walking out and in is a
    // free reroll), which only the first Roll is; a Roll point needs a draw at all
    let fixed = DungeonRules { fixed: vec!["neutral:high_tide".into()], ..DungeonRules::default() };
    let rolled = DungeonRules { neutral_odds: Some("1/3".into()), ..DungeonRules::default() };
    assert!(run_effects::check_roll_points("a", &["way_in", "flag", "flag"], Some(&fixed)).is_ok());
    assert!(run_effects::check_roll_points("a", &["flag", "flag"], Some(&rolled)).is_ok());
    assert!(run_effects::check_roll_points("a", &[], None).is_ok(), "no Roll point, no draw needed");
    for (at, rules) in [(vec!["way_in"], &rolled), (vec!["flag", "way_in"], &fixed)] {
        let e = run_effects::check_roll_points("a", &at, Some(rules)).unwrap_err();
        assert!(e.to_string().contains("free"), "{e}");
    }
    assert!(run_effects::check_roll_points("a", &["flag"], None).is_err(), "nothing to draw");
    // and the data as it is passes (the table's own check runs it for every dungeon)
    assert!(run_effects::check(run_effects::table()).is_ok());
}

#[test]
fn a_runs_rolls_stack_in_a_battle() {
    // three Rolls as record 4 keeps them, four numbers each: with one, two and three of them drawn
    let codes = [
        roll(&["head_start"]).codes(),
        roll(&["rally", "cursed_ground"]).codes(),
        roll(&["thick_skin", "worn_out", "endless_rain"]).codes(),
    ]
    .concat();
    let play = |rolls: usize| {
        let me = vec![mon("Me", "Snorlax", &["Splash"])];
        let foe = vec![mon("Foe", "Pikachu", &["Splash"])];
        let mut setup = setup(Format::Singles, &[], me, foe, 2);
        setup.run_effects = Roll::from_codes(&codes[..4 * rolls]);
        assert_eq!(setup.run_effects.slots.len(), [1, 3, 6][rolls - 1]);
        let mut battle = engine().start(&setup).unwrap();
        battle.choose("me", "move 0").unwrap();
        battle.choose("foe", "move 0").unwrap();
        battle.new_log()
    };
    for rolls in 1..=3 {
        let log = play(rolls);
        let text = log.join("\n");
        assert!(has(&log, "activate|mon:Me,me,1|condition:Run head_start"), "{rolls}: {text}");
        assert_eq!(has(&log, "from:condition:Run cursed_ground"), rolls >= 2, "{rolls}: {text}");
        assert_eq!(has(&log, "from:condition:Run worn_out"), rolls == 3, "{rolls}: {text}");
        assert_eq!(log.iter().any(|l| l.starts_with("weather|")), rolls == 3, "{rolls}: {text}");
    }
}

#[test]
fn a_battle_takes_three_full_rolls() {
    // the most a run can hold: three Rolls of a buff, a debuff and a neutral effect each
    let names = [
        ["head_start", "cursed_ground", "endless_rain"],
        ["rally", "worn_out", "high_tide"],
        ["thick_skin", "no_medicine", "frozen_hour"],
    ];
    let codes: Vec<u16> = names.iter().flat_map(|n| roll(n).codes()).collect();
    let me = vec![mon("Me", "Snorlax", &["Splash"]), mon("Me two", "Lapras", &["Splash"])];
    let foe = vec![mon("Foe", "Pikachu", &["Splash"]), mon("Foe two", "Eevee", &["Splash"])];
    let mut setup = setup(Format::Doubles, &[], me, foe, 2);
    setup.run_effects = Roll::from_codes(&codes);
    assert_eq!(setup.run_effects.slots.len(), 9);
    let mut battle = engine().start(&setup).unwrap();
    let mut log = battle.new_log();
    for _ in 0..3 {
        battle.choose("me", "move 0; move 0").unwrap();
        battle.choose("foe", "move 0; move 0").unwrap();
        log.extend(battle.new_log());
    }
    let text = log.join("\n");
    for line in
        ["condition:Run head_start", "from:condition:Run cursed_ground", "from:condition:Run worn_out"]
    {
        assert!(has(&log, line), "{line}: {text}");
    }
    assert!(log.iter().any(|l| l.starts_with("weather|")), "{text}");
    assert!(log.iter().any(|l| l == "turn|turn:4"), "three turns under all nine: {text}");
}

#[test]
fn an_effect_two_rolls_hold_counts_once() {
    // (a developer's forced codes: the draw never gives one twice)
    let rally = roll(&["rally"]).codes();
    assert_eq!(Roll::from_codes(&[rally, rally, rally].concat()), roll(&["rally"]));
    let more_than_three = [[0; 4], [0; 4], [0; 4], rally].concat();
    assert!(Roll::from_codes(&more_than_three).is_empty());
}

#[test]
fn slots_keep_record_4s_numbers() {
    let r = roll(&["keen_eye", "no_reset", "high_tide"]);
    assert_eq!(r.codes(), [0x1003, 0x2004, 0x3006, 0]);
    assert_eq!(Roll::from_codes(&r.codes()), r);
    // empty and unknown slots are left out (an id from a newer game)
    assert_eq!(Roll::from_codes(&[0, 0x1003, 0x10FF, 0x7001]), roll(&["keen_eye"]));
    assert_eq!(Slot::from_code(0), None);
    assert!(r.has("no_reset") && !r.has("rally"));
    assert_eq!(r.names(), "Keen Eye, No Reset, High Tide");
    let card: Value = serde_json::from_str(&run_effects::card_json(&r)).unwrap();
    assert_eq!(card[1]["name"], "No Reset");
    assert_eq!(card[2]["list"], "neutral");
    let all: Value = serde_json::from_str(&run_effects::all_json()).unwrap();
    assert_eq!(all.as_array().unwrap().len(), 27);
}

#[test]
fn the_card_s_view_names_the_dungeon_and_its_words() {
    // the Rift Grotto (2): a fixed effect; its words from src/dungeons.json "lines"
    let v = run_effects::view(2, &roll(&["high_tide"]).codes());
    assert_eq!((v["dungeon"].as_str(), v["fixed"].as_bool()), (Some("Rift Grotto"), Some(true)));
    assert_eq!(v["effects"][0]["name"], "High Tide");
    assert_eq!(v["words"]["card_held"], "Held until you win:", "Q12's words");
    // a second Roll there: each effect says which Roll brought it, the first is still the dungeon's own
    let two = [roll(&["high_tide"]).codes(), roll(&["rally", "no_reset"]).codes()].concat();
    let v = run_effects::view(2, &two);
    let brought: Vec<_> =
        v["effects"].as_array().unwrap().iter().map(|e| (e["name"].as_str(), e["roll"].as_u64())).collect();
    assert_eq!(
        brought,
        [(Some("High Tide"), Some(0)), (Some("Rally"), Some(1)), (Some("No Reset"), Some(1))]
    );
    assert_eq!(v["fixed"].as_bool(), Some(true));
    // another roll there (a developer's forced one) isn't the dungeon's own: not fixed
    let v = run_effects::view(2, &roll(&["head_start", "no_medicine"]).codes());
    assert_eq!(v["fixed"].as_bool(), Some(false));
    // a dungeon that isn't one: no name, not fixed, the words still there
    let v = run_effects::view(0, &[]);
    assert_eq!((v["dungeon"].as_str(), v["fixed"].as_bool()), (Some(""), Some(false)));
    assert!(v["effects"].as_array().unwrap().is_empty() && v["words"]["badge"].is_string());
}

#[test]
fn the_dungeons_draw_by_their_id() {
    // src/dungeons.json: 1 Floccesy Woods (Dialga's), 2 the Rift Grotto (Palkia's): a fixed type
    // effect each, no draw (D16)
    assert_eq!(duo_engine::dungeons::by_id(1).map(|d| d.key.as_str()), Some("floccesy_woods"));
    let woods = run_effects::rules_for(1).unwrap();
    let grotto = run_effects::rules_for(2).unwrap();
    for seed in 0..50 {
        assert_eq!(run_effects::draw(woods, seed, 0), roll(&["frozen_hour"]));
        assert_eq!(run_effects::draw(grotto, seed, 0), roll(&["high_tide"]));
    }
    assert!(run_effects::rules_for(99).is_none());
}

/// Counts over 20,000 draws: (each slot's count, rolls with a neutral effect).
fn draws(rules: &DungeonRules) -> (HashMap<Slot, u32>, u32) {
    let mut counts = HashMap::new();
    let mut neutral = 0;
    for seed in 0..20_000u64 {
        let r = run_effects::draw(rules, seed, 0);
        let lists: Vec<List> = r.slots.iter().map(|s| s.list).collect();
        assert_eq!(&lists[..2], [List::Buff, List::Debuff], "{r:?}");
        assert!(r.slots.len() <= 3);
        if r.slots.len() == 3 {
            assert_eq!(lists[2], List::Neutral);
            neutral += 1;
        }
        for s in r.slots {
            *counts.entry(s).or_insert(0) += 1;
        }
    }
    (counts, neutral)
}

#[test]
fn kyogres_draw_odds_and_leave_outs() {
    let t = run_effects::table();
    let kyogre = t.dungeon("kyogre").unwrap();
    let (counts, neutral) = draws(kyogre);
    // about 1 roll in 3 has a neutral effect (D7): 6,667 ± 3 sigma (200)
    assert!((6_400..6_950).contains(&neutral), "{neutral}");
    // every buff and debuff evenly: 2,500 each ± 3 sigma (140)
    for list in [List::Buff, List::Debuff] {
        for d in t.list(list) {
            let n = counts.get(&Slot { list, id: d.id }).copied().unwrap_or(0);
            assert!((2_330..2_670).contains(&n), "{} {n}", d.key);
        }
    }
    // the neutral pool: N1, N3, N4, N5 and its two type effects, evenly (~1,111 each); never the sun
    // nor another dungeon's type effects
    let key = |s: &Slot| t.get(*s).unwrap().key.clone();
    let mut pool: Vec<(String, u32)> =
        counts.iter().filter(|(s, _)| s.list == List::Neutral).map(|(s, n)| (key(s), *n)).collect();
    pool.sort();
    let names: Vec<&str> = pool.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        names,
        ["deep_current", "endless_rain", "heavy_air", "high_tide", "still_air", "twisted_space"]
    );
    for (k, n) in &pool {
        assert!((990..1_235).contains(n), "{k} {n}");
    }
}

#[test]
fn groudons_draw_leaves_out_the_rain() {
    let t = run_effects::table();
    let (counts, _) = draws(t.dungeon("groudon").unwrap());
    let drawn: Vec<String> =
        counts.keys().filter(|s| s.list == List::Neutral).map(|s| t.get(*s).unwrap().key.clone()).collect();
    assert!(!drawn.iter().any(|k| k == "endless_rain"), "{drawn:?}");
    assert!(drawn.iter().any(|k| k == "molten_ground") && drawn.iter().any(|k| k == "heat_haze"));
    assert!(!drawn.iter().any(|k| k == "high_tide" || k == "torn_space"));
}

#[test]
fn a_dungeon_can_leave_out_buffs_and_set_the_type_share() {
    let rules = DungeonRules {
        neutral_odds: Some("1/1".into()),
        leaves_out: vec!["rally".into(), "worn_out".into(), "still_air".into()],
        type_effects: vec!["torn_space".into()],
        type_share: Some("1/2".into()),
        ..Default::default()
    };
    let (counts, neutral) = draws(&rules);
    assert_eq!(neutral, 20_000);
    let t = run_effects::table();
    let n = |k: &str| counts.get(&t.by_key(k).unwrap().0).copied().unwrap_or(0);
    assert_eq!(n("rally") + n("worn_out") + n("still_air"), 0);
    // half the neutral draws are the one type effect (10,000 ± 3 sigma)
    assert!((9_790..10_210).contains(&n("torn_space")), "{}", n("torn_space"));
    // the rest are the four plain neutral effects left (2,500 each)
    assert!((2_330..2_670).contains(&n("endless_rain")), "{}", n("endless_rain"));
}

#[test]
fn the_same_seed_draws_the_same_roll() {
    let kyogre = run_effects::table().dungeon("kyogre").unwrap();
    for seed in [0, 1, 77, u64::MAX] {
        assert_eq!(run_effects::draw(kyogre, seed, 0), run_effects::draw(kyogre, seed, 0));
    }
    // and different seeds don't all agree
    let first = run_effects::draw(kyogre, 1, 0);
    assert!((2..40).any(|s| run_effects::draw(kyogre, s, 0) != first));
}

/// A run's three Rolls in a dungeon, from its seed.
fn three(rules: &DungeonRules, seed: u64) -> [Roll; 3] {
    [0, 1, 2].map(|i| run_effects::draw(rules, seed, i))
}

#[test]
fn a_runs_rolls_differ_and_never_repeat_an_effect_or_bring_a_second_weather() {
    let t = run_effects::table();
    // a draw with a neutral effect every time, both weathers among them
    let every = DungeonRules { neutral_odds: Some("1/1".into()), ..DungeonRules::default() };
    let weather = |s: &Slot| ["endless_rain", "blazing_sun"].contains(&t.get(*s).unwrap().key.as_str());
    let mut weathers = 0;
    for seed in 0..5_000 {
        let rolls = three(&every, seed);
        let all: Vec<Slot> = rolls.iter().flat_map(|r| r.slots.clone()).collect();
        assert_eq!(all.len(), 9, "seed {seed}: {rolls:?}");
        for (i, s) in all.iter().enumerate() {
            assert!(!all[..i].contains(s), "seed {seed}: {rolls:?}");
        }
        let n = all.iter().filter(|s| weather(s)).count();
        assert!(n <= 1, "seed {seed}: {rolls:?}");
        weathers += n;
    }
    assert!(weathers > 2_000, "a weather still comes: {weathers}");
    // each later Roll picks as evenly as the first: 20,000 second Rolls, 2,500 of each buff
    let mut counts = HashMap::new();
    for seed in 0..20_000 {
        for s in run_effects::draw(&every, seed, 1).slots {
            *counts.entry(s).or_insert(0u32) += 1;
        }
    }
    for d in t.list(List::Buff) {
        let n = counts[&Slot { list: List::Buff, id: d.id }];
        assert!((2_330..2_670).contains(&n), "{} {n}", d.key);
    }
}

#[test]
fn a_fixed_dungeons_later_rolls_are_drawn_beside_its_own_effect() {
    let grotto = run_effects::rules_for(2).unwrap();
    let mut seconds = Vec::new();
    for seed in 0..50 {
        let [first, second, third] = three(grotto, seed);
        assert_eq!(first, roll(&["high_tide"]));
        for r in [&second, &third] {
            let lists: Vec<List> = r.slots.iter().map(|s| s.list).collect();
            assert_eq!(lists, [List::Buff, List::Debuff], "{r:?}");
        }
        seconds.push(second);
    }
    assert!(seconds.iter().any(|r| *r != seconds[0]));
}

// --- each engine effect in a real battle --------------------------------------------------------

#[test]
fn head_start_puts_each_first_move_first_once() {
    // our slow Snorlax against a fast Pikachu: first on turn 1 only, and only ours
    let me = vec![mon("Slow", "Snorlax", &["Tackle"])];
    let foe = vec![mon("Fast", "Pikachu", &["Tackle"])];
    let turns = [("move 0", "move 0"), ("move 0", "move 0")];
    let log = play(Format::Singles, &["head_start"], me.clone(), foe.clone(), &turns, 1);
    assert_eq!(movers(&turn(&log, 1)), ["Slow", "Fast"], "{}", log.join("\n"));
    assert_eq!(movers(&turn(&log, 2)), ["Fast", "Slow"], "{}", log.join("\n"));
    assert!(has(&log, "activate|mon:Slow,me,1|condition:Run head_start"));
    let plain = play(Format::Singles, &[], me, foe, &turns, 1);
    assert_eq!(movers(&turn(&plain, 1)), ["Fast", "Slow"]);
}

#[test]
fn head_start_is_first_within_its_bracket_so_quick_guard_lets_it_through() {
    // battler's sub-priority (Quick Claw's way), not +1 priority: a real priority move still goes
    // first, and Quick Guard (which stops moves whose priority went up) doesn't see it
    let me = vec![mon("Slow", "Snorlax", &["Tackle"])];
    let foe = vec![mon("Fast", "Pikachu", &["Quick Attack", "Quick Guard"])];
    let log = play(Format::Singles, &["head_start"], me.clone(), foe.clone(), &[("move 0", "move 0")], 1);
    assert_eq!(movers(&turn(&log, 1)), ["Fast", "Slow"], "{}", log.join("\n"));
    let log = play(Format::Singles, &["head_start"], me, foe, &[("move 0", "move 1")], 1);
    assert_eq!(movers(&turn(&log, 1)), ["Fast", "Slow"], "{}", log.join("\n"));
    assert_eq!(damage_to(&log, "Fast").len(), 1, "the Tackle hits through Quick Guard: {}", log.join("\n"));
}

#[test]
fn keen_eye_raises_our_crit_stage_only() {
    // both sides Slash (+1 stage) for 60 battles: ours land many more critical hits, the foe's don't
    let crits = |keys: &[&str]| {
        let (mut ours, mut theirs) = (0, 0);
        for seed in 0..60 {
            let me = vec![with(mon("A", "Snorlax", &["Slash"]), "level", json!(100))];
            let foe = vec![with(mon("D", "Snorlax", &["Slash"]), "level", json!(100))];
            let log = play(Format::Singles, keys, me, foe, &[("move 0", "move 0")], seed);
            ours += log.iter().filter(|l| l.starts_with("crit|mon:D")).count();
            theirs += log.iter().filter(|l| l.starts_with("crit|mon:A")).count();
        }
        (ours, theirs)
    };
    let (plain_ours, plain_theirs) = crits(&[]);
    let (with_ours, with_theirs) = crits(&["keen_eye"]);
    assert!(with_ours >= plain_ours * 2 + 5, "ours {plain_ours} -> {with_ours}");
    assert!(with_theirs < plain_theirs + 8, "theirs {plain_theirs} -> {with_theirs}");
}

#[test]
fn clear_head_ignores_the_foes_raised_defences() {
    let run = |keys: &[&str]| {
        let me = vec![mon("Atk", "Machamp", &["Close Combat", "Splash"])];
        let foe = vec![with(mon("Def", "Snorlax", &["Iron Defense", "Splash"]), "level", json!(70))];
        let log = play(Format::Singles, keys, me, foe, &[("move 1", "move 0"), ("move 0", "move 1")], 3);
        damage_to(&log, "Def").first().copied().unwrap_or(0)
    };
    let (plain, cleared) = (run(&[]), run(&["clear_head"]));
    assert!(cleared > plain * 3 / 2, "{plain} -> {cleared}");
    // the foe's own attacks still use its boosts: the rule only touches ours
    let me = vec![with(mon("Def", "Snorlax", &["Splash"]), "level", json!(70))];
    let foe = vec![mon("Atk", "Machamp", &["Swords Dance", "Close Combat"])];
    let run = |keys: &[&str]| {
        let log = play(
            Format::Singles,
            keys,
            me.clone(),
            foe.clone(),
            &[("move 0", "move 0"), ("move 0", "move 1")],
            3,
        );
        damage_to(&log, "Def").first().copied().unwrap_or(0)
    };
    assert_eq!(run(&[]), run(&["clear_head"]));
}

/// Total damage our Snorlax takes from the foe's Tackle over 20 seeds, and what the foe takes.
fn tackle_totals(keys: &[&str]) -> (u32, u32) {
    let mut taken = (0, 0);
    for seed in 0..20 {
        let me = vec![with(mon("Me", "Snorlax", &["Tackle"]), "level", json!(100))];
        let foe = vec![with(mon("Foe", "Snorlax", &["Tackle"]), "level", json!(100))];
        let log = play(Format::Singles, keys, me, foe, &[("move 0", "move 0")], seed);
        taken.0 += damage_to(&log, "Me").first().copied().unwrap_or(0);
        taken.1 += damage_to(&log, "Foe").first().copied().unwrap_or(0);
    }
    taken
}

#[test]
fn thick_skin_cuts_the_damage_we_take_by_a_tenth() {
    let (plain_me, plain_foe) = tackle_totals(&[]);
    let (with_me, with_foe) = tackle_totals(&["thick_skin"]);
    let ratio = f64::from(with_me) / f64::from(plain_me);
    assert!((0.86..0.94).contains(&ratio), "{plain_me} -> {with_me} ({ratio:.3})");
    assert_eq!(plain_foe, with_foe, "the foe takes the same");
}

#[test]
fn steady_nerves_no_flinching_no_confusion() {
    let me = vec![mon("Me", "Snorlax", &["Tackle"])];
    let foe = vec![mon("Foe", "Pikachu", &["Fake Out", "Confuse Ray"])];
    let turns = [("move 0", "move 0"), ("move 0", "move 1")];
    let log = play(Format::Singles, &["steady_nerves"], me.clone(), foe.clone(), &turns, 2);
    assert!(!has(&log, "cant|mon:Me"), "{}", log.join("\n"));
    assert!(!has(&log, "start|mon:Me,me,1|condition:Confusion"), "{}", log.join("\n"));
    let plain = play(Format::Singles, &[], me, foe, &turns, 2);
    assert!(has(&plain, "cant|mon:Me,me,1|from:Flinch"), "{}", plain.join("\n"));
    assert!(has(&plain, "start|mon:Me,me,1|condition:Confusion"), "{}", plain.join("\n"));
}

#[test]
fn rally_raises_the_partners_attacks_when_one_faints() {
    let me = vec![
        with(mon("Weak", "Magikarp", &["Splash"]), "level", json!(1)),
        mon("Partner", "Machamp", &["Splash"]),
    ];
    let foe = vec![mon("X", "Machamp", &["Close Combat"]), mon("Y", "Machamp", &["Splash"])];
    let log = play(Format::Doubles, &["rally"], me, foe.clone(), &[("move 0;move 0", "move 0,1;move 0")], 1);
    assert!(has(&log, "faint|mon:Weak"), "{}", log.join("\n"));
    assert!(has(&log, "activate|mon:Partner,me,2|condition:Run rally"), "{}", log.join("\n"));
    assert!(has(&log, "boost|mon:Partner,me,2|stat:atk|by:1"), "{}", log.join("\n"));
    assert!(has(&log, "boost|mon:Partner,me,2|stat:spa|by:1"), "{}", log.join("\n"));
    // the foe's side has no Rally
    let me = vec![mon("A", "Machamp", &["Close Combat"]), mon("B", "Machamp", &["Splash"])];
    let foe = vec![
        with(mon("Weak", "Magikarp", &["Splash"]), "level", json!(1)),
        mon("Partner", "Machamp", &["Splash"]),
    ];
    let log = play(Format::Doubles, &["rally"], me, foe, &[("move 0,1;move 0", "move 0;move 0")], 1);
    assert!(has(&log, "faint|mon:Weak"), "{}", log.join("\n"));
    assert!(!has(&log, "boost|mon:Partner"), "{}", log.join("\n"));
}

#[test]
fn worn_out_starts_our_whole_team_at_its_share_of_hp() {
    // the share from the data (Playwright's number: src/dungeon_effects.json `most`)
    let (num, den) = run_effects::table().by_key("worn_out").unwrap().1.fraction("most").unwrap();
    let me = vec![
        mon("A", "Machamp", &["Splash"]),
        mon("B", "Snorlax", &["Splash"]),
        mon("C", "Pikachu", &["Splash"]),
    ];
    let foe = vec![mon("X", "Machamp", &["Splash"])];
    let mut battle = engine().start(&setup(Format::Singles, &["worn_out"], me, foe, 1)).unwrap();
    let log = battle.new_log();
    // the exact lines (after `split|`): health now / max
    let exact: Vec<(u32, u32)> = log
        .windows(2)
        .filter(|w| w[0].starts_with("split|side:0") && w[1].contains("from:condition:Run worn_out"))
        .map(|w| {
            let h = w[1].rsplit("health:").next().unwrap();
            let (a, b) = h.split_once('/').unwrap();
            (a.parse().unwrap(), b.parse().unwrap())
        })
        .collect();
    assert_eq!(exact.len(), 3, "{}", log.join("\n"));
    for (now, max) in exact {
        // floor(max * num / den): at most the share, and less than one HP under it
        assert!(now * den <= max * num && (now + 1) * den > max * num, "{now}/{max} (share {num}/{den})");
    }
    assert!(!has(&log, "damage|mon:X"), "the foe's is untouched");
    // the bench too (a line without a place), before the first turn
    assert!(has(&log, "damage|mon:C,me|from:condition:Run worn_out"), "{}", log.join("\n"));
}

#[test]
fn heavy_feet_slows_us_a_tenth() {
    // two Pikachu of equal Speed: a tie broken at random; slowed, ours is always second
    for seed in 0..10 {
        let me = vec![mon("Me", "Pikachu", &["Tackle"])];
        let foe = vec![mon("Foe", "Pikachu", &["Tackle"])];
        let log = play(Format::Singles, &["heavy_feet"], me, foe, &[("move 0", "move 0")], seed);
        assert_eq!(movers(&log), ["Foe", "Me"], "seed {seed}");
    }
}

#[test]
fn no_reset_disables_the_reset_moves_for_us_only() {
    let me = vec![mon("Me", "Weezing", &["Haze", "Clear Smog", "Tackle"])];
    let foe = vec![mon("Foe", "Weezing", &["Haze", "Tackle"])];
    let mut battle = engine().start(&setup(Format::Singles, &["no_reset"], me, foe, 1)).unwrap();
    assert_eq!(
        moves_offered(&battle, "me", 0),
        [("haze".into(), true), ("clearsmog".into(), true), ("tackle".into(), false)]
    );
    assert_eq!(moves_offered(&battle, "foe", 0)[0], ("haze".into(), false));
    assert!(battle.choose("me", "move 0").is_err(), "a disabled move is refused");
    battle.choose("me", "move 2").unwrap();
    battle.choose("foe", "move 0").unwrap();
    assert!(battle.new_log().iter().any(|l| l.starts_with("clearallboosts")), "the foe's Haze works");
}

#[test]
fn hesitant_no_status_moves_on_the_first_turn_out() {
    let me =
        vec![mon("Me", "Machamp", &["Bulk Up", "Tackle"]), mon("Two", "Machamp", &["Bulk Up", "Tackle"])];
    let foe = vec![mon("Foe", "Machamp", &["Bulk Up", "Tackle"])];
    let mut battle = engine().start(&setup(Format::Singles, &["hesitant"], me, foe, 1)).unwrap();
    assert_eq!(moves_offered(&battle, "me", 0), [("bulkup".into(), true), ("tackle".into(), false)]);
    assert!(!moves_offered(&battle, "foe", 0)[0].1, "the foe's aren't");
    battle.choose("me", "move 1").unwrap();
    battle.choose("foe", "move 0").unwrap();
    assert_eq!(moves_offered(&battle, "me", 0)[0], ("bulkup".into(), false), "the second turn it may");
    // switched in: its first turn out again
    battle.choose("me", "switch 1").unwrap();
    battle.choose("foe", "move 0").unwrap();
    assert_eq!(moves_offered(&battle, "me", 0)[0], ("bulkup".into(), true));
}

#[test]
fn sour_berries_our_berries_dont_work() {
    let berry = |m: Value| with(m, "item", json!("Sitrus Berry"));
    let me = vec![berry(with(mon("Me", "Snorlax", &["Super Fang"]), "level", json!(100)))];
    let foe = vec![berry(with(mon("Foe", "Snorlax", &["Super Fang"]), "level", json!(100)))];
    let turns = [("move 0", "move 0"), ("move 0", "move 0")];
    let log = play(Format::Singles, &["sour_berries"], me, foe, &turns, 1);
    assert!(!has(&log, "mon:Me,me,1|item:Sitrus Berry"), "{}", log.join("\n"));
    assert!(has(&log, "mon:Foe,foe,1|item:Sitrus Berry"), "the foe's still works\n{}", log.join("\n"));
}

#[test]
fn cursed_ground_hurts_us_a_sixteenth_each_turn() {
    let me = vec![mon("Me", "Snorlax", &["Splash"])];
    let foe = vec![mon("Foe", "Snorlax", &["Splash"])];
    let log =
        play(Format::Singles, &["cursed_ground"], me, foe, &[("move 0", "move 0"), ("move 0", "move 0")], 1);
    let hurt: Vec<&String> = log.iter().filter(|l| l.contains("from:condition:Run cursed_ground")).collect();
    assert!(hurt.iter().all(|l| l.contains("mon:Me")), "{hurt:?}");
    // 220 HP: 13 a turn, two turns (each line twice: exact, then the public copy)
    assert_eq!(damage_to(&log, "Me"), [13, 13], "{}", log.join("\n"));
    assert!(damage_to(&log, "Foe").is_empty());
}

#[test]
fn off_guard_one_protect_a_battle() {
    let me = vec![mon("Me", "Machamp", &["Protect", "Detect", "Tackle"])];
    let foe = vec![mon("Foe", "Machamp", &["Protect", "Tackle"])];
    let mut battle = engine().start(&setup(Format::Singles, &["off_guard"], me, foe, 1)).unwrap();
    assert!(!moves_offered(&battle, "me", 0)[0].1);
    battle.choose("me", "move 0").unwrap();
    battle.choose("foe", "move 1").unwrap();
    battle.choose("me", "move 2").unwrap();
    battle.choose("foe", "move 0").unwrap();
    // used once: Protect and Detect both gone for good, the foe's Protect not
    let offered = moves_offered(&battle, "me", 0);
    assert_eq!(offered, [("protect".into(), true), ("detect".into(), true), ("tackle".into(), false)]);
    battle.choose("me", "move 2").unwrap();
    battle.choose("foe", "move 0").unwrap();
    assert!(!moves_offered(&battle, "foe", 0)[0].1);
}

#[test]
fn endless_rain_holds_against_other_weather() {
    let me = vec![mon("Me", "Snorlax", &["Sunny Day", "Splash"])];
    let foe = vec![mon("Foe", "Snorlax", &["Splash"])];
    let mut turns = vec![("move 0", "move 0")];
    turns.extend([("move 1", "move 0"); 7]);
    let log = play(Format::Singles, &["endless_rain"], me, foe, &turns, 1);
    assert!(has(&turn(&log, 0), "weather|weather:Rain"), "rain from the start\n{}", log.join("\n"));
    assert!(!has(&log, "weather|weather:Harsh Sunlight"), "Sunny Day fails\n{}", log.join("\n"));
    assert!(
        has(&turn(&log, 8), "weather|weather:Rain|residual"),
        "still raining on turn 8\n{}",
        log.join("\n")
    );
    assert!(!has(&log, "weather|weather:Rain|clear"));
}

#[test]
fn blazing_sun_holds_against_a_drizzle() {
    let me = vec![mon("Me", "Snorlax", &["Splash"])];
    let foe = vec![with(mon("Foe", "Politoed", &["Rain Dance", "Splash"]), "ability", json!("Drizzle"))];
    let log =
        play(Format::Singles, &["blazing_sun"], me, foe, &[("move 0", "move 0"), ("move 0", "move 1")], 1);
    assert!(has(&log, "weather|weather:Harsh Sunlight"), "{}", log.join("\n"));
    let rain_started = log.iter().any(|l| l.starts_with("weather|weather:Rain") && !l.contains("residual"));
    assert!(!rain_started, "{}", log.join("\n"));
    assert!(has(&turn(&log, 2), "weather|weather:Harsh Sunlight|residual"), "{}", log.join("\n"));
}

#[test]
fn twisted_space_starts_with_trick_room() {
    let me = vec![mon("Fast", "Pikachu", &["Tackle"])];
    let foe = vec![mon("Slow", "Snorlax", &["Tackle"])];
    let log = play(Format::Singles, &["twisted_space"], me, foe, &[("move 0", "move 0")], 1);
    assert!(has(&log, "fieldstart|move:Trick Room"), "{}", log.join("\n"));
    assert_eq!(movers(&log), ["Slow", "Fast"], "{}", log.join("\n"));
}

#[test]
fn heavy_air_starts_with_gravity() {
    let me = vec![mon("Me", "Pidgeot", &["Fly", "Tackle"])];
    let foe = vec![mon("Foe", "Snorlax", &["Splash"])];
    let mut battle = engine().start(&setup(Format::Singles, &["heavy_air"], me, foe, 1)).unwrap();
    assert!(battle.new_log().iter().any(|l| l.starts_with("fieldstart|move:Gravity")));
    assert_eq!(moves_offered(&battle, "me", 0)[0], ("fly".into(), true));
}

#[test]
fn still_air_resets_stat_changes_every_third_turn() {
    let me = vec![mon("Me", "Machamp", &["Bulk Up"])];
    let foe = vec![mon("Foe", "Machamp", &["Bulk Up"])];
    let log = play(Format::Singles, &["still_air"], me, foe, &[("move 0", "move 0"); 6], 1);
    let resets: Vec<u32> = (1..=6).filter(|&n| has(&turn(&log, n), "clearallboosts")).collect();
    // at the end of turns 2 and 5 (the start of turns 3 and 6)
    assert_eq!(resets, [2, 5], "{}", log.join("\n"));
}

#[test]
fn a_type_effect_changes_both_sides_moves() {
    // High Tide: Water ×1.3, Grass ×0.7, for us and the foe alike
    let run = |keys: &[&str], mv: &str| {
        let mut total = (0, 0);
        for seed in 0..10 {
            let me = vec![with(mon("Me", "Snorlax", &[mv]), "level", json!(100))];
            let foe = vec![with(mon("Foe", "Snorlax", &[mv]), "level", json!(100))];
            let log = play(Format::Singles, keys, me, foe, &[("move 0", "move 0")], seed);
            total.0 += damage_to(&log, "Foe").first().copied().unwrap_or(0);
            total.1 += damage_to(&log, "Me").first().copied().unwrap_or(0);
        }
        total
    };
    for (mv, lo, hi) in [("Water Pulse", 1.22, 1.38), ("Energy Ball", 0.64, 0.76), ("Tackle", 0.99, 1.01)] {
        let (plain, with) = (run(&[], mv), run(&["high_tide"], mv));
        for (p, w) in [(plain.0, with.0), (plain.1, with.1)] {
            let r = f64::from(w) / f64::from(p);
            assert!((lo..hi).contains(&r), "{mv}: {p} -> {w} ({r:.3})");
        }
    }
}

#[test]
fn a_battle_with_run_effects_copies_and_replays_exactly() {
    // the Foe AI plays ahead on copies (side conditions with their lists of Pokémon must copy)
    let me =
        vec![mon("A", "Machamp", &["Protect", "Tackle"]), mon("B", "Pikachu", &["Thunderbolt", "Protect"])];
    let foe = vec![mon("X", "Snorlax", &["Tackle"]), mon("Y", "Pikachu", &["Thunderbolt"])];
    let keys = ["head_start", "off_guard", "still_air"];
    let mut battle = engine().start(&setup(Format::Doubles, &keys, me, foe, 9)).unwrap();
    let mut copy = battle.try_clone().unwrap();
    let turns = ["move 1,1;move 0,1", "move 0;move 1", "move 1,1;move 0,1", "move 1,1;move 0,1"];
    for b in [&mut battle, &mut copy] {
        for choice in turns {
            if b.ended() {
                break;
            }
            if b.choose("me", choice).is_err() {
                b.choose("me", "randomall").unwrap();
            }
            b.choose("foe", "randomall").unwrap();
        }
    }
    assert_eq!(battle.full_log(), copy.full_log());
}
