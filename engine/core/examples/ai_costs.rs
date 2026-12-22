//! Times turns played on copies of a battle (for profiling the Foe AI's look-ahead):
//! `cargo run --release --example ai_costs -- 500`.
use std::time::Instant;

use duo_engine::ai::view;
use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::json;

fn main() -> anyhow::Result<()> {
    let n: u64 = std::env::args().nth(1).map(|s| s.parse()).transpose()?.unwrap_or(200);
    let engine = Engine::load_default()?;
    let team = || -> battler::TeamData {
        let members: Vec<_> = [("Herdier", "Take Down"), ("Minccino", "Tackle")]
            .iter()
            .map(|(s, m)| {
                json!({"name": s, "species": s, "ability": "No Ability",
                "moves": [m, "Protect"], "nature": "Hardy", "level": 13})
            })
            .collect();
        serde_json::from_value(json!({ "members": members })).unwrap()
    };
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Doubles,
        seed: Some(5),
        mega: true,
        sides: [
            vec![Player { id: "me".into(), name: "Me".into(), kind: Kind::Player, team: team() }],
            vec![Player { id: "foe".into(), name: "Foe".into(), kind: Kind::Trainer, team: team() }],
        ],
    };
    let battle = engine.start(&setup)?;
    let t = Instant::now();
    for i in 0..n {
        let mut c = battle.try_clone()?;
        view::reseed(&mut c, i);
        c.choose("me", "move 0,1;move 0,1")?;
        c.choose("foe", "move 0,1;move 0,1")?;
    }
    println!("{:.3} ms a turn on a copy", t.elapsed().as_secs_f64() * 1000.0 / n as f64);
    Ok(())
}
