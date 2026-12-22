//! Whole battles through our wrapper (needs `make engine-setup` for the battle data).

use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::json;

/// One Pokémon as a team, in battler's team format.
fn team(species: &str, item: Option<&str>, moves: &[&str]) -> battler::TeamData {
    serde_json::from_value(json!({
        "members": [{
            "name": species, "species": species, "ability": "No Ability",
            "item": item, "moves": moves, "nature": "Hardy", "level": 50
        }]
    }))
    .unwrap()
}

fn player(id: &str, kind: Kind, team: battler::TeamData) -> Player {
    Player { id: id.to_owned(), name: id.to_owned(), kind, team }
}

#[test]
fn charizard_mega_evolves_with_its_stone() {
    let engine = Engine::load_default().unwrap();
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(1),
        mega: true,
        sides: [
            vec![player("me", Kind::Player, team("Charizard", Some("Charizardite X"), &["Splash"]))],
            vec![player("foe", Kind::Trainer, team("Charizard", Some("Charizardite Y"), &["Splash"]))],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    // The request says a Mega Evolution is possible.
    let request = battle.request("me").unwrap().unwrap().to_string();
    assert!(request.contains("can_mega_evolve"), "{request}");
    battle.choose("me", "move 0,mega").unwrap();
    battle.choose("foe", "move 0,mega").unwrap();
    let log = battle.new_log().join("\n");
    assert!(log.contains("mega|mon:Charizard,me,1|species:Charizard-Mega-X"), "{log}");
    assert!(log.contains("species:Charizard-Mega-Y"), "{log}");
    assert!(log.contains("weather:Harsh Sunlight|from:ability:Drought"), "{log}");
}

#[test]
fn no_mega_when_the_rule_is_off() {
    let engine = Engine::load_default().unwrap();
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(1),
        mega: false,
        sides: [
            vec![player("me", Kind::Player, team("Charizard", Some("Charizardite X"), &["Splash"]))],
            vec![player("foe", Kind::Trainer, team("Charizard", None, &["Splash"]))],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    assert!(battle.choose("me", "move 0,mega").is_err());
}

#[test]
fn a_wild_battle_runs_to_the_end() {
    let engine = Engine::load_default().unwrap();
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(7),
        mega: false,
        sides: [
            vec![player("me", Kind::Player, team("Tepig", None, &["Tackle", "Ember"]))],
            vec![player("wild", Kind::Wild, team("Patrat", None, &["Tackle"]))],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    for _ in 0..100 {
        if battle.ended() {
            break;
        }
        for p in battle.waiting_for() {
            battle.choose(&p, "move 0").unwrap();
        }
    }
    assert!(battle.ended(), "{}", battle.full_log().join("\n"));
}

#[test]
fn random_doubles_with_mega_stones_finish() {
    let engine = Engine::load_default().unwrap();
    let mons = [
        ("Venusaur", "Venusaurite", ["Giga Drain", "Sludge Bomb", "Protect", "Sleep Powder"]),
        ("Gengar", "Gengarite", ["Shadow Ball", "Sludge Bomb", "Protect", "Will-O-Wisp"]),
        ("Garchomp", "Garchompite", ["Earthquake", "Dragon Claw", "Protect", "Rock Slide"]),
        ("Kangaskhan", "Kangaskhanite", ["Fake Out", "Double-Edge", "Sucker Punch", "Protect"]),
        ("Amoonguss", "Sitrus Berry", ["Spore", "Rage Powder", "Giga Drain", "Protect"]),
        ("Whimsicott", "Focus Sash", ["Tailwind", "Moonblast", "Encore", "Protect"]),
    ];
    let six = || -> battler::TeamData {
        let members: Vec<_> = mons
            .iter()
            .map(|(s, i, m)| {
                json!({"name": s, "species": s, "ability": "No Ability",
                "item": i, "moves": m, "nature": "Hardy", "level": 50,
                "gender": if *s == "Kangaskhan" { "F" } else { "M" }})
            })
            .collect();
        serde_json::from_value(json!({ "members": members })).unwrap()
    };
    // The 30 seeds are independent: one thread each (8 at a time would do as well; the OS
    // shares them out), each returns its count of Mega Evolutions.
    let megas: usize = std::thread::scope(|scope| {
        let (engine, six) = (&engine, &six);
        let handles: Vec<_> = (0..30u64)
            .map(|seed| {
                scope.spawn(move || {
                    let setup = Setup {
                        run_effects: Default::default(),
                        format: Format::Doubles,
                        seed: Some(seed),
                        mega: true,
                        sides: [
                            vec![player("a", Kind::Player, six())],
                            vec![player("b", Kind::Trainer, six())],
                        ],
                    };
                    let mut battle = engine.start(&setup).unwrap();
                    // Turn 1: the left Pokémon (Venusaur, holding Venusaurite) Mega Evolves and uses Protect
                    // (move 2); after that every choice is random.
                    for p in battle.waiting_for() {
                        battle.choose(&p, "move 2,mega;move 2").unwrap();
                    }
                    while !battle.ended() && battle.turn() < 200 {
                        for p in battle.waiting_for() {
                            battle.choose(&p, "randomall").unwrap();
                        }
                    }
                    assert!(battle.ended(), "seed {seed} didn't finish");
                    battle.full_log().iter().filter(|l| l.starts_with("mega|")).count()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).sum()
    });
    assert_eq!(megas, 60, "both players Mega Evolve once in each of 30 battles");
}
