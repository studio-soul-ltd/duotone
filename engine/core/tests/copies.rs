//! Exact copies of a battle in progress (`Battle::try_clone`, from our battler fork): a copy
//! given the same choices must write exactly the same log as the original, to the end.

use duo_engine::{Battle, Engine, Format, Kind, Player, Setup};
use serde_json::json;

fn team() -> battler::TeamData {
    let mons = ["Gengar", "Garchomp", "Amoonguss", "Whimsicott", "Incineroar", "Rotom-Wash"];
    let members: Vec<_> = mons
        .iter()
        .map(|s| {
            json!({"name": s, "species": s, "ability": "No Ability",
                "moves": ["Protect", "Tackle", "Swift", "Rest"], "nature": "Hardy", "level": 50})
        })
        .collect();
    serde_json::from_value(json!({ "members": members })).unwrap()
}

fn setup(seed: u64) -> Setup {
    Setup {
        run_effects: Default::default(),
        format: Format::Doubles,
        seed: Some(seed),
        mega: true,
        sides: [
            vec![Player { id: "a".into(), name: "A".into(), kind: Kind::Player, team: team() }],
            vec![Player { id: "b".into(), name: "B".into(), kind: Kind::Trainer, team: team() }],
        ],
    }
}

/// Plays one turn with random choices. `randomall` draws from the battle's own random number
/// generator, so an exact copy makes the same choices too.
fn play_turn(battle: &mut Battle) {
    for p in battle.waiting_for() {
        battle.choose(&p, "randomall").unwrap();
    }
}

fn play_out(mut battle: Battle) -> Vec<String> {
    while !battle.ended() && battle.turn() < 300 {
        play_turn(&mut battle);
    }
    battle.full_log()
}

#[test]
fn a_copy_plays_out_identically() {
    let engine = Engine::load_default().unwrap();
    // Rust note: `thread::scope` runs one thread per seed (they may borrow `engine`) and waits
    // for all of them; a failed assert in a thread fails the test when it's joined. The seeds
    // are independent, so this checks exactly what a plain loop would, in a sixth of the time.
    std::thread::scope(|scope| {
        let engine = &engine;
        let handles: Vec<_> = (0..6u64)
            .map(|seed| {
                scope.spawn(move || {
                    let mut battle = engine.start(&setup(seed)).unwrap();
                    // Copy at the start and after a few turns (seed-dependent), and once more from a copy.
                    let at_start = battle.try_clone().unwrap();
                    for _ in 0..(2 + seed) {
                        if battle.ended() {
                            break;
                        }
                        play_turn(&mut battle);
                    }
                    let later = battle.try_clone().unwrap();
                    let copy_of_copy = later.try_clone().unwrap();
                    // The original and its three copies play out side by side (each is its own
                    // battle), then every log is compared with the original's.
                    let [original, at_start, later, copy_of_copy] = std::thread::scope(|inner| {
                        [battle, at_start, later, copy_of_copy]
                            .map(|b| inner.spawn(move || play_out(b)))
                            .map(|h| h.join().unwrap())
                    });
                    assert!(
                        original.iter().any(|l| l.starts_with("win") || l.starts_with("tie")),
                        "seed {seed} didn't finish"
                    );
                    assert_eq!(at_start, original, "seed {seed}: copy at the start");
                    assert_eq!(later, original, "seed {seed}: copy after some turns");
                    assert_eq!(copy_of_copy, original, "seed {seed}: copy of a copy");
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    });
}
