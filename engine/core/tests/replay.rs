//! Engine 11: a battle's record plays again exactly (record.rs; needs `make engine-setup`).

use duo_engine::record::Record;
use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::json;

fn team(mons: &[(&str, Option<&str>, &[&str])]) -> battler::TeamData {
    let members: Vec<_> = mons
        .iter()
        .map(|(species, item, moves)| {
            json!({"name": species, "species": species, "ability": "No Ability", "item": item,
                   "moves": moves, "nature": "Hardy", "level": 50})
        })
        .collect();
    serde_json::from_value(json!({ "members": members })).unwrap()
}

fn player(id: &str, kind: Kind, team: battler::TeamData) -> Player {
    Player { id: id.to_owned(), name: id.to_owned(), kind, team }
}

/// A double battle with moves that roll (accuracy, crits, secondary effects, multi-hit), played
/// with `randomall` (battler picks with the battle's own dice) and a few refused choices.
fn play(engine: &Engine, seed: Option<u64>) -> Record {
    let ours = team(&[
        ("Charizard", Some("Charizardite X"), &["Flamethrower", "Air Slash", "Dragon Claw", "Protect"]),
        ("Pikachu", None, &["Thunderbolt", "Nuzzle", "Fake Out", "Volt Switch"]),
        ("Gyarados", None, &["Waterfall", "Ice Fang", "Dragon Dance", "Bounce"]),
    ]);
    let theirs = team(&[
        ("Garchomp", None, &["Earthquake", "Rock Slide", "Dragon Claw", "Swords Dance"]),
        ("Amoonguss", None, &["Spore", "Rage Powder", "Giga Drain", "Sludge Bomb"]),
        ("Cinccino", None, &["Tail Slap", "Bullet Seed", "Rock Blast", "U-turn"]),
    ]);
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Doubles,
        seed,
        mega: true,
        sides: [vec![player("me", Kind::Player, ours)], vec![player("foe", Kind::Trainer, theirs)]],
    };
    let mut battle = engine.start(&setup).unwrap();
    for round in 0..200 {
        if battle.ended() {
            break;
        }
        for p in battle.waiting_for() {
            if round % 5 == 0 {
                // refused (no such move): changes nothing, but is recorded and replayed
                assert!(battle.choose(&p, "move 9").is_err());
            }
            battle.choose(&p, "randomall").unwrap();
        }
    }
    battle.record().expect("a started battle has a record")
}

#[test]
fn a_recorded_battle_replays_line_for_line() {
    let engine = Engine::load_default().unwrap();
    let record = play(&engine, Some(42));
    assert!(record.choices.iter().any(|c| c.refused.is_some()));
    // through JSON, as a debug report keeps it
    let text = serde_json::to_string(&record).unwrap();
    let back: Record = serde_json::from_str(&text).unwrap();
    let replay = engine.replay(&back).unwrap();
    assert!(replay.same, "{:?}", replay.divergence);
    assert_eq!(replay.log, record.log);
}

#[test]
fn a_battle_without_a_seed_gets_one_and_replays() {
    let engine = Engine::load_default().unwrap();
    let record = play(&engine, None);
    assert!(record.setup.seed.is_some());
    assert!(engine.replay(&record).unwrap().same);
}

#[test]
fn a_changed_choice_is_found() {
    let engine = Engine::load_default().unwrap();
    let mut record = play(&engine, Some(7));
    // swap one taken choice for another: the replay must point at the first difference
    let n = record.choices.iter().position(|c| c.refused.is_none() && c.turn >= 2).unwrap();
    record.choices[n].choice = "move 3,1;move 3,1".to_owned();
    let replay = engine.replay(&record).unwrap();
    assert!(!replay.same);
    let d = replay.divergence.unwrap();
    assert!(d.before_choice.is_none_or(|c| c >= n), "{d:?}");
    assert!(d.line >= record.choices[n].log_at, "{d:?}");
}

#[test]
fn a_copy_has_no_record() {
    let engine = Engine::load_default().unwrap();
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(1),
        mega: false,
        sides: [
            vec![player("me", Kind::Player, team(&[("Tepig", None, &["Tackle"])]))],
            vec![player("wild", Kind::Wild, team(&[("Patrat", None, &["Tackle"])]))],
        ],
    };
    let battle = engine.start(&setup).unwrap();
    assert!(battle.record().is_some());
    assert!(battle.try_clone().unwrap().record().is_none());
}
