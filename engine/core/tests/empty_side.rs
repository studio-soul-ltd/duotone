//! Moves aimed at a side (or the whole field) after everybody on that side fainted earlier in the
//! turn. In the games such a move never looks for a target Pokémon, so it simply works; battler
//! used to take the first Pokémon standing there and stopped the program when there was none
//! (docs/BATTLE_ENGINE.md "A side where nobody stands"). Needs `make engine-setup`.

use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::{Value, json};

fn mon(species: &str, level: u32, moves: &[&str]) -> Value {
    json!({"name": species, "species": species, "ability": "No Ability", "moves": moves,
           "nature": "Hardy", "level": level})
}

fn player(id: &str, kind: Kind, members: &[Value]) -> Vec<Player> {
    let team = serde_json::from_value(json!({ "members": members })).unwrap();
    vec![Player { id: id.into(), name: id.into(), kind, team }]
}

/// Plays one turn, sends in `replacements` (the foe's choice, if it must replace anyone) and
/// returns the battle's log.
fn one_turn(
    format: Format,
    sides: [&[Value]; 2],
    turn: [&str; 2],
    replacements: Option<&str>,
) -> Vec<String> {
    let engine = Engine::load_default().unwrap();
    let setup = Setup {
        run_effects: Default::default(),
        format,
        seed: Some(3),
        mega: false,
        sides: [player("me", Kind::Player, sides[0]), player("foe", Kind::Trainer, sides[1])],
    };
    let mut battle = engine.start(&setup).unwrap();
    battle.choose("me", turn[0]).unwrap();
    battle.choose("foe", turn[1]).unwrap();
    if let Some(choice) = replacements {
        battle.choose("foe", choice).unwrap();
    }
    battle.new_log()
}

/// Where the first line starting with `prefix` is, from line `from` on.
///
/// Rust note: `#[track_caller]` makes a failed check name the line of the test that called this
/// function, not the line in here.
#[track_caller]
fn find(log: &[String], from: usize, prefix: &str) -> usize {
    (from..log.len())
        .find(|&n| log[n].starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} after line {from}:\n{}", log.join("\n")))
}

/// Black 2's three hazards (Sticky Web is a later move: battler's own singles test has it).
const HAZARDS: [(&str, &str); 3] = [
    ("Stealth Rock", "damage|mon:Snorlax,foe,1|from:move:Stealth Rock"),
    ("Spikes", "damage|mon:Snorlax,foe,1|from:move:Spikes"),
    ("Toxic Spikes", "status|mon:Snorlax,foe,1"),
];

#[test]
fn hazards_after_the_partner_took_out_both_foes() {
    let snorlax = mon("Snorlax", 50, &["Splash"]);
    let joltik = mon("Joltik", 5, &["Splash"]);
    for (hazard, hurt) in HAZARDS {
        let ours = [mon("Garchomp", 100, &["Swift"]), mon("Roggenrola", 20, &[hazard])];
        let foes = [joltik.clone(), joltik.clone(), snorlax.clone(), snorlax.clone()];
        let log = one_turn(
            Format::Doubles,
            [&ours, &foes],
            ["move 0;move 0", "move 0;move 0"],
            Some("switch 2;switch 3"),
        );
        let first = find(&log, 0, "faint|mon:Joltik");
        let second = find(&log, first + 1, "faint|mon:Joltik");
        let set = find(&log, second, &format!("sidestart|side:1|move:{hazard}"));
        find(&log, set, hurt); // the Pokémon sent in next meets it
    }
}

#[test]
fn hazards_after_the_only_foe_took_itself_out() {
    // a single battle: the foe faints from its own move, then the slower one of ours moves
    for (hazard, hurt) in HAZARDS {
        let log = one_turn(
            Format::Singles,
            [
                &[mon("Roggenrola", 20, &[hazard])],
                &[mon("Gengar", 50, &["Memento"]), mon("Snorlax", 50, &["Splash"])],
            ],
            ["move 0", "move 0"],
            Some("switch 1"),
        );
        let fainted = find(&log, 0, "faint|mon:Gengar");
        let set = find(&log, fainted, &format!("sidestart|side:1|move:{hazard}"));
        find(&log, set, hurt);
    }
}

#[test]
fn own_side_moves_after_the_partner_and_both_foes_fainted() {
    let joltik = mon("Joltik", 5, &["Splash"]);
    for side_move in ["Tailwind", "Reflect"] {
        let ours = [
            mon("Gengar", 50, &["Explosion"]),
            mon("Gastly", 20, &[side_move]),
            mon("Snorlax", 50, &["Splash"]),
        ];
        let foes = [joltik.clone(), joltik.clone(), mon("Snorlax", 50, &["Splash"])];
        let log = one_turn(Format::Doubles, [&ours, &foes], ["move 0;move 0", "move 0;move 0"], None);
        let used = find(&log, 0, "move|mon:Gastly");
        let fainted = log[..used].iter().filter(|l| l.starts_with("faint|")).count();
        assert_eq!(fainted, 3, "{}", log.join("\n"));
        find(&log, used, &format!("sidestart|side:0|move:{side_move}"));
    }
}
