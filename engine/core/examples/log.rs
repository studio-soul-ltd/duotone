//! Prints a whole battle's log: `cargo run --release --example log`.
//! Mega Charizard X (us) against Hugh's Venusaur and Garchomp, singles.
use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::json;

fn main() -> anyhow::Result<()> {
    let engine = Engine::load_default()?;
    let mon = |s: &str, item: Option<&str>, ability: &str, moves: &[&str]| {
        json!({"name": s, "species": s, "ability": ability, "item": item, "moves": moves,
               "nature": "Adamant", "level": 50})
    };
    let me: battler::TeamData = serde_json::from_value(json!({"members": [
        mon("Charizard", Some("Charizardite X"), "Blaze", &["Flare Blitz", "Dragon Claw"])]}))?;
    let foe: battler::TeamData = serde_json::from_value(json!({"members": [
        mon("Venusaur", None, "Overgrow", &["Sludge Bomb"]),
        mon("Garchomp", None, "Rough Skin", &["Earthquake"])]}))?;
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(4),
        mega: true,
        sides: [
            vec![Player { id: "me".into(), name: "Nate".into(), kind: Kind::Player, team: me }],
            vec![Player { id: "hugh".into(), name: "Hugh".into(), kind: Kind::Trainer, team: foe }],
        ],
    };
    let mut battle = engine.start(&setup)?;
    let mut first = true;
    while !battle.ended() && battle.turn() < 30 {
        for p in battle.waiting_for() {
            let choice = match (p.as_str(), first) {
                ("me", true) => "move 0,mega",
                ("me", false) => "move 1",
                _ => "randomall",
            };
            battle.choose(&p, choice)?;
        }
        first = false;
    }
    for line in battle.full_log() {
        println!("{line}");
    }
    Ok(())
}
