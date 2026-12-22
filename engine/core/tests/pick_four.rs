//! Pick four at Team preview (Engine 14, GLOSSARY.md): battler's preview through our wrapper,
//! and the Foe AI's pick. Needs `make engine-setup` for the battle data.

use duo_engine::ai::{AiConfig, Archetype, FoeAi, Level};
use duo_engine::names::Names;
use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::{Value, json};

/// A team of level 13 Pokémon: (species, ability, item, moves).
fn team(mons: &[(&str, &str, Option<&str>, &[&str])]) -> battler::TeamData {
    let members: Vec<Value> = mons
        .iter()
        .enumerate()
        .map(|(k, (species, ability, item, moves))| {
            json!({"name": format!("{species} {k}"), "species": species, "ability": ability, "item": item,
                "moves": moves, "nature": "Hardy", "level": 13, "gender": "M"})
        })
        .collect();
    serde_json::from_value(json!({ "members": members })).unwrap()
}

/// Cheren's six (src/vgc/teams.json, Engine 14).
fn cheren() -> battler::TeamData {
    team(&[
        ("Herdier", "Intimidate", None, &["Take Down", "Crunch", "Work Up", "Protect"]),
        ("Minccino", "Technician", None, &["Double Slap", "Swift", "Helping Hand", "Encore"]),
        ("Purrloin", "Limber", None, &["Fake Out", "Feint Attack", "U-turn", "Fake Tears"]),
        ("Audino", "Healer", None, &["Heal Pulse", "Take Down", "Thunder Wave", "Protect"]),
        ("Pidove", "Super Luck", None, &["Air Cutter", "Quick Attack", "Detect", "Tailwind"]),
        ("Dunsparce", "Serene Grace", None, &["Glare", "Headbutt", "Mud-Slap", "Protect"]),
    ])
}

/// A player's six: the starter, the gift and four from the routes.
fn player(moves_of_the_first: &[&str], item: Option<&str>) -> battler::TeamData {
    team(&[
        ("Tepig", "Blaze", item, moves_of_the_first),
        ("Timburr", "Guts", None, &["Low Kick", "Rock Throw", "Bide", "Leer"]),
        ("Riolu", "Inner Focus", None, &["Force Palm", "Quick Attack", "Endure", "Counter"]),
        ("Litwick", "Flash Fire", None, &["Ember", "Astonish", "Minimize", "Smog"]),
        ("Mareep", "Static", None, &["Thunder Shock", "Thunder Wave", "Growl", "Tackle"]),
        ("Patrat", "Keen Eye", None, &["Bite", "Detect", "Leer", "Tackle"]),
    ])
}

fn setup(a: battler::TeamData, b: battler::TeamData) -> Setup {
    Setup {
        run_effects: Default::default(),
        format: Format::Doubles,
        seed: Some(5),
        mega: false,
        sides: [
            vec![Player { id: "me".into(), name: "Me".into(), kind: Kind::Player, team: a }],
            vec![Player { id: "foe".into(), name: "Cheren".into(), kind: Kind::Trainer, team: b }],
        ],
    }
}

#[test]
fn both_sides_pick_four_and_only_those_battle() {
    let engine = Engine::load_default().unwrap();
    let mut battle = engine.start_picking(&setup(player(&["Tackle", "Ember"], None), cheren()), 4).unwrap();
    let log = battle.new_log().join("\n");
    assert!(log.contains("teampreviewstart") && log.contains("teampreview|pick:4"), "{log}");
    assert_eq!(log.matches("\nmon|player:foe|").count(), 6, "the preview shows all six: {log}");
    // both are asked for a team
    let request = battle.request("me").unwrap().unwrap();
    assert_eq!(request["type"], "team", "{request}");
    battle.choose("me", "team 5 2 0 3").unwrap();
    battle.choose("foe", "team 1 0 4 3").unwrap();
    let log = battle.new_log().join("\n");
    assert!(log.contains("teamsize|player:me|size:4"), "{log}");
    // the leads are the first two picked, in that order
    assert!(log.contains("switch|player:me|position:1|name:Patrat 5"), "{log}");
    assert!(log.contains("switch|player:me|position:2|name:Riolu 2"), "{log}");
    assert!(log.contains("switch|player:foe|position:1|name:Minccino 1"), "{log}");
    // the end: only the four picked, in pick order (slot = place in the picked team)
    let names = Names::builtin().unwrap();
    let after = battle.party_after("me", &names).unwrap();
    let species: Vec<u16> = after.iter().map(|m| m.species).collect();
    assert_eq!(species, vec![504, 447, 498, 607], "Patrat, Riolu, Tepig, Litwick: {after:?}");
}

#[test]
fn the_foe_ai_picks_four_fairly() {
    let engine = Engine::load_default().unwrap();
    let pick = |me: battler::TeamData| -> String {
        let mut battle = engine.start_picking(&setup(me, cheren()), 4).unwrap();
        let mut ai = FoeAi::new(AiConfig::new(Level::Leader, Archetype::Balance, 3));
        ai.observe(&battle.new_log());
        ai.choose(&battle, "foe", "me").unwrap().unwrap()
    };
    // the same six species; the moves and item the preview doesn't show differ
    let a = pick(player(&["Tackle", "Ember"], None));
    let b = pick(player(&["Flame Charge", "Heat Crash", "Smog", "Defense Curl"], Some("Charcoal")));
    assert_eq!(a, b, "the AI's pick depends on what the preview hides");
    let picked: Vec<usize> = a.trim_start_matches("team ").split(' ').map(|n| n.parse().unwrap()).collect();
    assert_eq!(picked.len(), 4, "{a}");
    let mut sorted = picked.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 4, "four different Pokémon: {a}");
    assert!(picked.iter().all(|&p| p < 6));
}

#[test]
fn with_four_or_fewer_you_bring_them_all() {
    let engine = Engine::load_default().unwrap();
    let three = team(&[
        ("Tepig", "Blaze", None, &["Tackle"]),
        ("Timburr", "Guts", None, &["Low Kick"]),
        ("Riolu", "Inner Focus", None, &["Force Palm"]),
    ]);
    let mut battle = engine.start_picking(&setup(three, cheren()), 4).unwrap();
    battle.new_log();
    battle.choose("me", "team").unwrap();
    battle.choose("foe", "team 0 1 2 3").unwrap();
    let log = battle.new_log().join("\n");
    assert!(log.contains("teamsize|player:me|size:3"), "{log}");
    assert!(log.contains("teamsize|player:foe|size:4"), "{log}");
}
