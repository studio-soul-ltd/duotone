//! The Foe AI (Engine 6): matches, fairness and time. Needs `make engine-setup` for the data.
//!
//! The teams are Duotone's real trainer teams (src/data/trainers, the game's numbers), turned
//! into battler's teams through the name table. Matches are **mirrors** (both sides the same
//! team) so only the play differs; sides swap every other battle.
//!
//! `cargo test --release -p duo-engine --test ai -- --nocapture` prints the win rates and times.

use std::time::Duration;

use duo_engine::ai::{AiConfig, Archetype, FoeAi, Level};
use duo_engine::names::Names;
use duo_engine::{Battle, Engine, Format, Kind, Player, Setup};
use serde_json::{Value, json};

/// A trainer's team from src/data/trainers/NNNN.json as battler's team.
fn trainer_team(engine: &Engine, names: &Names, id: u32) -> battler::TeamData {
    let path = format!("{}/../../src/data/trainers/{id:04}.json", env!("CARGO_MANIFEST_DIR"));
    let t: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let dex = engine.dex().unwrap();
    let mut members = Vec::new();
    for (k, m) in t["party"].as_array().unwrap().iter().enumerate() {
        let species =
            names.species(m["species"].as_u64().unwrap() as u16, m["form"].as_u64().unwrap() as u8).unwrap();
        let slot = (m["gender_ability"].as_u64().unwrap() >> 4) as usize;
        let data = dex.species.get_by_id(&battler::Id::from(species)).unwrap();
        let abilities = &data.data.abilities;
        let ability = abilities
            .get(slot.saturating_sub(1))
            .or(abilities.first())
            .cloned()
            .unwrap_or("No Ability".into());
        let moves: Vec<&str> = m["moves"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(serde_json::Value::as_u64)
            .filter(|&x| x != 0)
            .filter_map(|x| names.moves.name(x as u16))
            .collect();
        let gender = match data.data.gender_ratio {
            254 => "F",
            255 => "U",
            0 => "M",
            r if r > 126 => "F",
            _ => "M",
        };
        let item = m["item"].as_u64().filter(|&i| i != 0).and_then(|i| names.items.name(i as u16));
        members.push(json!({
            "name": format!("{species} {k}"), "species": species, "ability": ability,
            "item": item, "moves": moves, "nature": "Hardy", "level": m["level"], "gender": gender,
            "ivs": {"hp": 31, "atk": 31, "def": 31, "spa": 31, "spd": 31, "spe": 31},
        }));
    }
    serde_json::from_value(json!({ "members": members })).unwrap()
}

fn setup(a: battler::TeamData, b: battler::TeamData, seed: u64, format: Format) -> Setup {
    Setup {
        run_effects: Default::default(),
        format,
        seed: Some(seed),
        mega: true,
        sides: [
            vec![Player { id: "me".into(), name: "Me".into(), kind: Kind::Player, team: a }],
            vec![Player { id: "foe".into(), name: "Foe".into(), kind: Kind::Trainer, team: b }],
        ],
    }
}

/// Plays one battle to the end. `ais[0]` plays "me", `ais[1]` "foe"; `None` = random.
/// Returns the winning side (0 / 1) or -1 for a draw / a battle that went on too long.
fn play(battle: &mut Battle, ais: &mut [Option<FoeAi>; 2]) -> i32 {
    let ids = ["me", "foe"];
    let first = battle.new_log();
    for ai in ais.iter_mut().flatten() {
        ai.observe(&first);
    }
    for _ in 0..400 {
        if battle.ended() {
            break;
        }
        let waiting = battle.waiting_for();
        // both decide first, then both choices go in (neither sees the other's)
        let mut choices = Vec::new();
        for p in &waiting {
            let s = ids.iter().position(|i| i == p).unwrap();
            let choice = match &mut ais[s] {
                Some(ai) => ai.choose(battle, p, ids[1 - s]).unwrap(),
                None => None,
            };
            choices.push((p.clone(), choice.unwrap_or_else(|| "randomall".into())));
        }
        for (p, c) in choices {
            if battle.choose(&p, &c).is_err() {
                battle.choose(&p, "randomall").unwrap();
            }
        }
        let lines = battle.new_log();
        for ai in ais.iter_mut().flatten() {
            ai.observe(&lines);
        }
    }
    let log = battle.full_log();
    for line in log.iter().rev() {
        if let Some(side) = line.strip_prefix("win|side:") {
            return side.parse().unwrap_or(-1);
        }
    }
    -1
}

fn ai(level: Level, archetype: Archetype, seed: u64) -> Option<FoeAi> {
    let mut config = AiConfig::new(level, archetype, seed);
    // (for experiments: DUO_AI_BUDGET_MS=2000 gives every decision 2 s)
    if let Some(ms) = std::env::var("DUO_AI_BUDGET_MS").ok().and_then(|v| v.parse().ok()) {
        config.budget = Duration::from_millis(ms);
    }
    Some(FoeAi::new(config))
}

/// Mirror matches of `a` against `b` (None = random) over `teams`, `rounds` battles each, sides
/// swapped every other battle. Returns (a's wins, battles, a's AI stats summed).
fn matches(
    engine: &Engine,
    names: &Names,
    teams: &[u32],
    rounds: u64,
    a: impl Fn(u64) -> Option<FoeAi> + Sync,
    b: impl Fn(u64) -> Option<FoeAi> + Sync,
) -> (u32, u32, Duration, Duration, u32) {
    // Rust note: `thread::scope` runs threads that may borrow from here (the engine, the
    // closures); they all finish before it returns. One thread per team.
    let results: Vec<(u32, u32, Duration, Duration, u32)> = std::thread::scope(|scope| {
        let handles: Vec<_> = teams
            .iter()
            .map(|&t| {
                let (a, b) = (&a, &b);
                scope.spawn(move || {
                    let team = trainer_team(engine, names, t);
                    let (mut wins, mut n, mut total, mut longest, mut decisions) =
                        (0, 0, Duration::ZERO, Duration::ZERO, 0);
                    for r in 0..rounds {
                        let seed = u64::from(t) * 1000 + r;
                        let mut battle =
                            engine.start(&setup(team.clone(), team.clone(), seed, Format::Doubles)).unwrap();
                        let a_side = (r % 2) as usize;
                        let mut ais: [Option<FoeAi>; 2] = [None, None];
                        ais[a_side] = a(seed);
                        ais[1 - a_side] = b(seed + 7);
                        let winner = play(&mut battle, &mut ais);
                        if winner == a_side as i32 {
                            wins += 1;
                        }
                        n += 1;
                        if let Some(ai) = &ais[a_side] {
                            total += ai.stats.total;
                            longest = longest.max(ai.stats.longest);
                            decisions += ai.stats.decisions;
                        }
                    }
                    (wins, n, total, longest, decisions)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    results.into_iter().fold((0, 0, Duration::ZERO, Duration::ZERO, 0), |acc, r| {
        (acc.0 + r.0, acc.1 + r.1, acc.2 + r.2, acc.3.max(r.3), acc.4 + r.4)
    })
}

/// Battles per team (DUO_AI_ROUNDS for experiments).
fn rounds(default: u64) -> u64 {
    std::env::var("DUO_AI_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Route trainers of the first Gyms' areas (src/vgc/teams.json) and Gym teams.
const ROUTE_TEAMS: [u32; 6] = [164, 165, 392, 180, 181, 173];
const GYM_TEAMS: [u32; 5] = [156, 171, 172, 157, 178];

#[test]
fn route_beats_random() {
    let engine = Engine::load_default().unwrap();
    let names = Names::builtin().unwrap();
    let (wins, n, total, longest, decisions) = matches(
        &engine,
        &names,
        &ROUTE_TEAMS,
        rounds(8),
        |s| ai(Level::Route, Archetype::Balance, s),
        |_| None,
    );
    println!(
        "Route vs random: {wins}/{n} won ({:.0}%), {:.2} ms a decision, longest {:.1} ms",
        100.0 * wins as f64 / n as f64,
        total.as_secs_f64() * 1000.0 / decisions.max(1) as f64,
        longest.as_secs_f64() * 1000.0
    );
    assert!(wins as f64 >= 0.7 * n as f64, "Route won only {wins} of {n}");
}

/// The slowest check (~80 s: 80 Gym battles at 200 ms a decision), so it's in the full run only:
/// `make engine-test-full` (before committing engine / AI changes) runs it alone, after the rest,
/// because its decisions are timed and other tests running beside it would starve them. Its
/// threshold is unchanged; it isn't made shorter because 48 / 80 (60 %) is close to the 55 % line,
/// and fewer battles would make it fail by chance.
#[test]
#[ignore = "full run only: make engine-test-full"]
fn gym_beats_route() {
    let engine = Engine::load_default().unwrap();
    let names = Names::builtin().unwrap();
    let (wins, n, total, longest, decisions) = matches(
        &engine,
        &names,
        &GYM_TEAMS,
        rounds(16),
        |s| ai(Level::Gym, Archetype::Balance, s),
        |s| ai(Level::Route, Archetype::Balance, s),
    );
    println!(
        "Gym vs Route: {wins}/{n} won ({:.0}%), {:.1} ms a decision, longest {:.1} ms",
        100.0 * wins as f64 / n as f64,
        total.as_secs_f64() * 1000.0 / decisions.max(1) as f64,
        longest.as_secs_f64() * 1000.0
    );
    assert!(wins as f64 > 0.55 * n as f64, "Gym won only {wins} of {n}");
    // the budget is 200 ms; a decision may go one play-ahead over it
    assert!(longest < Duration::from_millis(350), "a decision took {longest:?}");
}

/// One Gym battle with its notes (run with --ignored --nocapture trace_one).
#[test]
#[ignore]
fn trace_one() {
    let engine = Engine::load_default().unwrap();
    let names = Names::builtin().unwrap();
    let team = trainer_team(&engine, &names, 156);
    let mut battle = engine.start(&setup(team.clone(), team, 156_000, Format::Doubles)).unwrap();
    let mut ais = [ai(Level::Gym, Archetype::Balance, 1), ai(Level::Route, Archetype::Balance, 2)];
    ais[0].as_mut().unwrap().tracing = true;
    let w = play(&mut battle, &mut ais);
    let gym = ais[0].as_ref().unwrap();
    for t in &gym.trace {
        println!("{t}");
    }
    for l in battle.full_log() {
        if l.starts_with("move|")
            || l.starts_with("turn|")
            || l.starts_with("faint|")
            || l.starts_with("damage|")
        {
            println!("LOG {l}");
        }
    }
    println!(
        "winner {w}; {} decisions, {} simulated, {:?}",
        gym.stats.decisions, gym.stats.simulated, gym.stats.total
    );
}

/// Where a Gym decision's time goes (run with --ignored --nocapture costs).
#[test]
#[ignore]
fn costs() {
    use duo_engine::ai::{seen::Seen, view};
    use std::time::Instant;
    let engine = Engine::load_default().unwrap();
    let names = Names::builtin().unwrap();
    let team = trainer_team(&engine, &names, 156);
    let mut battle = engine.start(&setup(team.clone(), team, 5, Format::Doubles)).unwrap();
    let seen = Seen::new();
    let t = Instant::now();
    for _ in 0..20 {
        let _ = battle.try_clone().unwrap();
    }
    println!("try_clone {:.3} ms", t.elapsed().as_secs_f64() * 50.0);
    let t = Instant::now();
    for i in 0..20 {
        let _ = view::fair_copy(&battle, "me", &seen, i).unwrap();
    }
    println!("fair_copy {:.3} ms", t.elapsed().as_secs_f64() * 50.0);
    let mut base = view::fair_copy(&battle, "me", &seen, 1).unwrap();
    let t = Instant::now();
    for _ in 0..20 {
        let _ = view::read_state(&mut base, "foe", "me", &seen).unwrap();
    }
    println!("read_state {:.3} ms", t.elapsed().as_secs_f64() * 50.0);
    let t = Instant::now();
    for i in 0..20 {
        let mut c = base.try_clone().unwrap();
        view::reseed(&mut c, i);
        c.choose("me", "move 0,1;move 0,1").unwrap();
        c.choose("foe", "move 0,1;move 0,1").unwrap();
    }
    println!("a turn on a fair copy {:.3} ms", t.elapsed().as_secs_f64() * 50.0);
    let t = Instant::now();
    for i in 0..20 {
        let mut c = battle.try_clone().unwrap();
        view::reseed(&mut c, i);
        c.choose("me", "move 0,1;move 0,1").unwrap();
        c.choose("foe", "move 0,1;move 0,1").unwrap();
    }
    println!("a turn on a plain copy {:.3} ms", t.elapsed().as_secs_f64() * 50.0);
    let t = Instant::now();
    battle.choose("me", "move 0,1;move 0,1").unwrap();
    battle.choose("foe", "move 0,1;move 0,1").unwrap();
    println!("a turn on the battle {:.3} ms", t.elapsed().as_secs_f64() * 1000.0);
}

// --- fairness -----------------------------------------------------------------------------------

/// One Pokémon in battler's words: (species, ability, item, moves, EVs in every stat, nature).
type Spec<'a> = (&'a str, &'a str, Option<&'a str>, &'a [&'a str], u16, &'a str);

/// A team of [`Spec`]s.
fn custom(mons: &[Spec]) -> battler::TeamData {
    let members: Vec<Value> = mons
        .iter()
        .map(|(species, ability, item, moves, ev, nature)| {
            json!({"name": species, "species": species, "ability": ability, "item": item,
                "moves": moves, "nature": nature, "level": 20, "gender": "M",
                "evs": {"hp": ev, "atk": ev, "def": ev, "spa": ev, "spd": ev, "spe": ev}})
        })
        .collect();
    serde_json::from_value(json!({ "members": members })).unwrap()
}

/// The foe's team for the fairness tests (the AI's side).
fn foe_team() -> battler::TeamData {
    custom(&[
        (
            "Herdier",
            "Intimidate",
            Some("Sitrus Berry"),
            &["Take Down", "Bite", "Protect", "Work Up"],
            0,
            "Hardy",
        ),
        ("Pignite", "Blaze", None, &["Flame Charge", "Arm Thrust", "Protect", "Rollout"], 0, "Hardy"),
    ])
}

/// What the AI reads (its fair copy, as text) and what it chooses, at the battle's first turn
/// and after `turns` turns of the given choices.
fn ai_inputs(engine: &Engine, player: battler::TeamData, choices: &[(&str, &str)]) -> (String, String) {
    use duo_engine::ai::view;
    let mut battle = engine.start(&setup(player, foe_team(), 42, Format::Doubles)).unwrap();
    // a generous time budget: the search always finishes its full width, so the choice can't
    // depend on how busy the machine is (only on what the AI sees, which is what's tested)
    let mut config = AiConfig::new(Level::Gym, Archetype::Balance, 9);
    config.budget = std::time::Duration::from_secs(60);
    let mut gym = FoeAi::new(config);
    gym.observe(&battle.new_log());
    for (me, foe) in choices {
        battle.choose("me", me).unwrap();
        battle.choose("foe", foe).unwrap();
        gym.observe(&battle.new_log());
    }
    let mut copy = view::fair_copy(&battle, "me", gym.seen(), 1).unwrap();
    let state = view::read_state(&mut copy, "foe", "me", gym.seen()).unwrap();
    let theirs: Vec<String> = state.side(1).map(|m| format!("{m:?}")).collect();
    let choice = gym.choose(&battle, "foe", "me").unwrap().unwrap();
    (theirs.join("\n"), choice)
}

#[test]
fn the_ai_never_sees_the_players_hidden_set() {
    let engine = Engine::load_default().unwrap();
    // the same Pokémon with everything the player's screen doesn't show changed: three of the
    // four moves, the item, the ability (neither announces itself), EVs, nature
    let a = custom(&[
        ("Lillipup", "Vital Spirit", None, &["Tackle", "Bite", "Protect", "Leer"], 0, "Hardy"),
        ("Purrloin", "Limber", None, &["Scratch", "Fake Out", "Sand Attack", "Growl"], 0, "Hardy"),
    ]);
    let b = custom(&[
        (
            "Lillipup",
            "Pickup",
            Some("Silk Scarf"),
            &["Tackle", "Crunch", "Play Rough", "Swords Dance"],
            85,
            "Adamant",
        ),
        (
            "Purrloin",
            "Unburden",
            Some("Life Orb"),
            &["Scratch", "Night Slash", "U-turn", "Thunder Wave"],
            85,
            "Jolly",
        ),
    ]);
    let (view_a, choice_a) = ai_inputs(&engine, a.clone(), &[]);
    let (view_b, choice_b) = ai_inputs(&engine, b.clone(), &[]);
    assert_eq!(view_a, view_b, "the AI's view at the start differs");
    assert_eq!(choice_a, choice_b);
    // after a turn of Protect on both sides (nothing hits, the first moves stay unseen too)
    let turn = [("move 2;move 2", "move 2;move 2")];
    let a2 = custom(&[
        ("Lillipup", "Vital Spirit", None, &["Tackle", "Bite", "Protect", "Leer"], 0, "Hardy"),
        ("Purrloin", "Limber", None, &["Scratch", "Fake Out", "Protect", "Growl"], 0, "Hardy"),
    ]);
    let b2 = custom(&[
        ("Lillipup", "Pickup", None, &["Tackle", "Crunch", "Protect", "Swords Dance"], 85, "Adamant"),
        ("Purrloin", "Unburden", None, &["Scratch", "Night Slash", "Protect", "Thunder Wave"], 85, "Jolly"),
    ]);
    let (view_a, choice_a) = ai_inputs(&engine, a2, &turn);
    let (view_b, choice_b) = ai_inputs(&engine, b2, &turn);
    assert_eq!(view_a, view_b, "the AI's view after a turn differs");
    assert_eq!(choice_a, choice_b);
    // and what it has seen is there: Protect, on both
    assert!(view_a.matches("\"protect\"").count() >= 2, "{view_a}");
}

#[test]
fn a_fair_copy_has_new_dice() {
    use duo_engine::ai::view;
    let engine = Engine::load_default().unwrap();
    let team = || {
        custom(&[
            ("Herdier", "Intimidate", None, &["Take Down"], 0, "Hardy"),
            ("Pignite", "Blaze", None, &["Arm Thrust"], 0, "Hardy"),
        ])
    };
    let play = |battle: &mut Battle| -> Vec<String> {
        battle.choose("me", "move 0,1;move 0,1").unwrap();
        battle.choose("foe", "move 0,1;move 0,1").unwrap();
        battle.new_log().into_iter().filter(|l| l.starts_with("damage|")).collect()
    };
    let mut battle = engine.start(&setup(team(), team(), 3, Format::Doubles)).unwrap();
    battle.new_log();
    let mut exact = battle.try_clone().unwrap();
    let mut reseeded = battle.try_clone().unwrap();
    view::reseed(&mut reseeded, 777);
    let real = play(&mut battle);
    assert_eq!(play(&mut exact), real, "an exact copy knows the rolls");
    assert_ne!(play(&mut reseeded), real, "a reseeded copy must not");
}

#[test]
fn route_doesnt_waste_turns() {
    use duo_engine::ai::view;
    let engine = Engine::load_default().unwrap();
    // a paralysed foe: Route never uses Thunder Wave on it, and attacks instead
    let me = custom(&[("Lillipup", "Vital Spirit", None, &["Tackle"], 0, "Hardy")]);
    let foe = custom(&[("Pikachu", "Static", None, &["Thunder Wave", "Thunder Shock"], 0, "Hardy")]);
    let mut battle = engine.start(&setup(me, foe, 1, Format::Singles)).unwrap();
    let mut route = FoeAi::new(AiConfig::new(Level::Route, Archetype::Balance, 1));
    route.observe(&battle.new_log());
    // turn 1: a healthy foe is worth paralysing or hitting; make it paralysed first
    battle.choose("me", "move 0").unwrap();
    battle.choose("foe", "move 0").unwrap();
    route.observe(&battle.new_log());
    let mut copy = view::fair_copy(&battle, "me", route.seen(), 1).unwrap();
    let state = view::read_state(&mut copy, "foe", "me", route.seen()).unwrap();
    let lillipup = state.side(1).next().unwrap();
    assert_eq!(lillipup.status.as_deref(), Some("par"), "Thunder Wave missed: change the seed");
    for seed in 0..10 {
        let mut r = FoeAi::new(AiConfig::new(Level::Route, Archetype::Balance, seed));
        r.observe(&battle.full_log());
        assert_eq!(r.choose(&battle, "foe", "me").unwrap().as_deref(), Some("move 1"));
    }
}

/// The foe's choice at `level` playing Stall, after `turns` (the player's choice, the foe's).
fn stall_chooses(
    engine: &Engine,
    level: Level,
    format: Format,
    (me, foe): (&[Spec], &[Spec]),
    turns: &[(&str, &str)],
) -> String {
    let mut battle = engine.start(&setup(custom(me), custom(foe), 1, format)).unwrap();
    let mut config = AiConfig::new(level, Archetype::Stall, 3);
    config.max_choices = Some(16); // every choice looked at, however busy the computer is
    let mut ai = FoeAi::new(config);
    ai.observe(&battle.new_log());
    for (mine, theirs) in turns {
        battle.choose("me", mine).unwrap();
        battle.choose("foe", theirs).unwrap();
        ai.observe(&battle.new_log());
    }
    ai.choose(&battle, "foe", "me").unwrap().unwrap()
}

const THINKING_LEVELS: [Level; 3] = [Level::Route, Level::Gym, Level::Leader];
const YAWNER: Spec = ("Hippowdon", "Sand Force", None, &["Yawn", "Tackle"], 0, "Hardy");
const SNORLAX: Spec = ("Snorlax", "Thick Fat", None, &["Tackle"], 0, "Hardy");

#[test]
fn a_foe_yawns_at_who_is_awake_and_doesnt_repeat_it() {
    let engine = Engine::load_default().unwrap();
    for level in THINKING_LEVELS {
        let chooses = |me: Spec, turns: &[(&str, &str)]| {
            stall_chooses(&engine, level, Format::Singles, (&[me], &[YAWNER]), turns)
        };
        assert_eq!(chooses(SNORLAX, &[]), "move 0", "{level:?}: awake");
        assert_eq!(chooses(SNORLAX, &[("move 0", "move 0")]), "move 1", "{level:?}: drowsy already");
        let asleep = [("move 0", "move 0"), ("move 0", "move 1")];
        assert_eq!(chooses(SNORLAX, &asleep), "move 1", "{level:?}: asleep");
        // Drowzee's first ability, so what the AI takes it to have
        let drowzee = ("Drowzee", "Insomnia", None, &["Tackle"] as &[&str], 0, "Hardy");
        assert_eq!(chooses(drowzee, &[]), "move 1", "{level:?}: can't sleep");
    }
}

#[test]
fn in_doubles_a_foe_yawns_at_the_one_still_awake() {
    let engine = Engine::load_default().unwrap();
    let me: [Spec; 2] = [SNORLAX, ("Munchlax", "Thick Fat", None, &["Tackle"], 0, "Hardy")];
    let foe: [Spec; 2] = [YAWNER, ("Shuckle", "Sturdy", None, &["Splash"], 0, "Hardy")];
    for level in THINKING_LEVELS {
        for (first, other) in [(1, 2), (2, 1)] {
            let yawned = format!("move 0,{first};move 0");
            let turns = [("move 0,2;move 0,2", yawned.as_str())];
            let choice = stall_chooses(&engine, level, Format::Doubles, (&me, &foe), &turns);
            assert!(choice.starts_with(&format!("move 0,{other};")), "{level:?}, {first} drowsy: {choice}");
        }
    }
}

#[test]
fn a_stall_leader_finishes_off_a_sleeper() {
    let engine = Engine::load_default().unwrap();
    // Splash or a sure knock-out, against a worn-down Snorlax that is drowsy, then asleep
    let me: [Spec; 1] = [("Snorlax", "Thick Fat", None, &["Splash"], 0, "Hardy")];
    let foe: [Spec; 1] = [("Hippowdon", "Sand Force", None, &["Yawn", "Strength", "Splash"], 84, "Adamant")];
    let mut turns = Vec::new();
    let mut knocked_out = false;
    for _ in 0..6 {
        turns.push(("move 0", "move 1"));
        let mut battle = engine.start(&setup(custom(&me), custom(&foe), 1, Format::Singles)).unwrap();
        for (mine, theirs) in &turns {
            battle.choose("me", mine).unwrap();
            battle.choose("foe", theirs).unwrap();
        }
        if battle.ended() {
            knocked_out = true;
            break;
        }
    }
    assert!(knocked_out, "Strength never knocks it out: the test proves nothing");
    turns.pop(); // one hit from the end
    for sleepy in ["move 0", "move 2"] {
        turns.push(("move 0", sleepy)); // Yawn: drowsy; then Splash: asleep
        let choice = stall_chooses(&engine, Level::Leader, Format::Singles, (&me, &foe), &turns);
        assert_eq!(choice, "move 1", "after {turns:?}");
    }
}

/// Leader against Gym (prints only: run with --ignored --nocapture leader).
#[test]
#[ignore]
fn leader_against_gym() {
    let engine = Engine::load_default().unwrap();
    let names = Names::builtin().unwrap();
    let (wins, n, total, longest, decisions) = matches(
        &engine,
        &names,
        &GYM_TEAMS,
        rounds(16),
        |s| ai(Level::Leader, Archetype::Balance, s),
        |s| ai(Level::Gym, Archetype::Balance, s),
    );
    println!(
        "Leader vs Gym: {wins}/{n} won ({:.0}%), {:.1} ms a decision, longest {:.1} ms",
        100.0 * wins as f64 / n as f64,
        total.as_secs_f64() * 1000.0 / decisions.max(1) as f64,
        longest.as_secs_f64() * 1000.0
    );
}
