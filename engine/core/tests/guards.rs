//! Quick Guard / Wide Guard used in a row (data/moves.json): in a triple battle they share
//! Protect's count and can fail, as in Black 2; in a double they always work (battler's newer
//! rule, kept there by the user's choice, 2026-11-30). Needs `make engine-setup`.

use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::json;

/// `n` Pokémon as a team: the first knows the guard, the rest only Splash.
fn team(n: usize, guard: &str) -> battler::TeamData {
    let members: Vec<_> = (0..n)
        .map(|i| {
            let moves = if i == 0 { vec![guard, "Splash"] } else { vec!["Splash"] };
            json!({"name": format!("Bronzor {i}"), "species": "Bronzor", "ability": "No Ability",
                   "moves": moves, "nature": "Hardy", "level": 50})
        })
        .collect();
    serde_json::from_value(json!({ "members": members })).unwrap()
}

/// Plays `turns` turns with our first Pokémon using the guard every turn (everyone else uses
/// Splash) and returns how many of them worked (battler logs a `singleturn` for each).
fn guards_that_worked(format: Format, n: usize, guard: &str, turns: usize, seed: u64) -> usize {
    let engine = Engine::load_default().unwrap();
    let setup = Setup {
        run_effects: Default::default(),
        format,
        seed: Some(seed),
        mega: false,
        sides: [
            vec![Player { id: "me".into(), name: "me".into(), kind: Kind::Player, team: team(n, guard) }],
            vec![Player { id: "foe".into(), name: "foe".into(), kind: Kind::Trainer, team: team(n, guard) }],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    // Rust note: `vec![x; n]` makes a list of n copies of x; `join(";")` glues them into one
    // choice per Pokémon on the field ("move 0;move 0;move 0"): our first one's move 0 is the guard.
    let ours = vec!["move 0"; n].join(";");
    // the foe's first Pokémon also knows the guard: it uses Splash (its second move)
    let theirs = vec!["move 0"; n].join(";").replacen("move 0", "move 1", 1);
    let mut log = Vec::new();
    for _ in 0..turns {
        battle.choose("me", &ours).unwrap();
        battle.choose("foe", &theirs).unwrap();
        log.extend(battle.new_log());
    }
    let tag = format!("singleturn|mon:Bronzor 0,me,1|move:{guard}");
    log.iter().filter(|l| l.starts_with(&tag)).count()
}

#[test]
fn guards_in_a_row_can_fail_in_triples() {
    for guard in ["Wide Guard", "Quick Guard"] {
        // 6 in a row: the chance that all work is 1/3 · 1/9 · … (battler's Protect chance)
        let worked = guards_that_worked(Format::Triples, 3, guard, 6, 11);
        assert!((1..6).contains(&worked), "{guard}: {worked} of 6 worked in a triple");
    }
}

#[test]
fn guards_in_a_row_always_work_in_doubles() {
    for guard in ["Wide Guard", "Quick Guard"] {
        assert_eq!(guards_that_worked(Format::Doubles, 2, guard, 6, 11), 6, "{guard} in a double");
    }
}

#[test]
fn guards_in_a_row_always_work_in_singles() {
    assert_eq!(guards_that_worked(Format::Singles, 1, "Wide Guard", 6, 11), 6);
}
