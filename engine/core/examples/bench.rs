//! Times random double battles: `cargo run --release --example bench -- 300`.
use std::time::Instant;

use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::json;

fn main() -> anyhow::Result<()> {
    let n: u64 = std::env::args().nth(1).map(|s| s.parse()).transpose()?.unwrap_or(100);
    let t = Instant::now();
    let engine = Engine::load_default()?;
    println!("data loaded in {:.2} s", t.elapsed().as_secs_f64());
    let mons = ["Gengar", "Garchomp", "Amoonguss", "Whimsicott", "Incineroar", "Rotom-Wash"];
    let team = || -> battler::TeamData {
        let members: Vec<_> = mons
            .iter()
            .map(|s| {
                json!({"name": s, "species": s, "ability": "No Ability",
                "moves": ["Protect", "Tackle", "Swift", "Rest"], "nature": "Hardy", "level": 50})
            })
            .collect();
        serde_json::from_value(json!({ "members": members })).unwrap()
    };
    let (start, mut turns) = (Instant::now(), 0);
    for seed in 0..n {
        let setup = Setup {
            run_effects: Default::default(),
            format: Format::Doubles,
            seed: Some(seed),
            mega: true,
            sides: [
                vec![Player { id: "a".into(), name: "A".into(), kind: Kind::Player, team: team() }],
                vec![Player { id: "b".into(), name: "B".into(), kind: Kind::Trainer, team: team() }],
            ],
        };
        let mut battle = engine.start(&setup)?;
        while !battle.ended() && battle.turn() < 300 {
            for p in battle.waiting_for() {
                battle.choose(&p, "randomall")?;
            }
        }
        turns += battle.turn();
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{n} battles, {turns} turns: {:.1} ms a battle, {:.2} ms a turn",
        ms / n as f64,
        ms / turns as f64
    );
    Ok(())
}
