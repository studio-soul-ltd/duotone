//! Play one battle from another program: JSON lines in, JSON lines out.
//!
//! The translator's in-game proof (tools/engine/play_battler.py) runs this next to a test
//! window: it sends what each player chose in the game, and turns the log lines that come
//! back into the game's server commands (docs/BATTLE_ENGINE.md "Engine 2").
//!
//! ```text
//! cargo run --release --example play
//! > {"format":"singles","seed":1,"mega":false,"sides":[[{"id":"me",…}],[{"id":"wild",…}]]}
//! < {"log":["info|battletype:Singles",…],"waiting":["me","wild"],"requests":{…},"ended":false}
//! > {"choices":{"me":"move 0","wild":"move 0"}}
//! < {"log":["move|mon:Tepig,me,1|name:Tackle|target:Patrat,wild,1",…],…}
//! ```
//!
//! The first line is a [`Setup`]; every later line is `{"choices": {player: choice}}`. A wrong
//! choice answers `{"error": "…"}` and changes nothing: send that player's choice again.

use std::io::{BufRead, Write};

use anyhow::{Context, Result};
use duo_engine::{Battle, Engine, Setup};
use serde::Deserialize;
use serde_json::{Map, Value, json};

/// One line after the first: what each player chose.
#[derive(Deserialize)]
struct Turn {
    // Rust note: a `BTreeMap` is a map kept in key order, so the choices are always applied in
    // the same order (a `HashMap`'s order changes from run to run).
    choices: std::collections::BTreeMap<String, String>,
}

/// What we tell the other program after the start and after every line.
fn status(battle: &mut Battle<'_>) -> Result<Value> {
    let waiting = battle.waiting_for();
    let mut requests = Map::new();
    for player in &waiting {
        if let Some(request) = battle.request(player)? {
            requests.insert(player.clone(), request);
        }
    }
    Ok(json!({
        "log": battle.new_log(),
        "waiting": waiting,
        "requests": requests,
        "turn": battle.turn(),
        "ended": battle.ended(),
    }))
}

fn main() -> Result<()> {
    let engine = Engine::load_default()?;
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut out = std::io::stdout().lock();
    let first = lines.next().context("the first line must be the battle's setup")??;
    let setup: Setup = serde_json::from_str(&first).context("reading the setup")?;
    let mut battle = engine.start(&setup)?;
    writeln!(out, "{}", status(&mut battle)?)?;
    out.flush()?;
    for line in lines {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let turn: Turn = serde_json::from_str(&line).context("reading the choices")?;
        // Rust note: `find_map` runs the closure on each item and stops at the first `Some`:
        // here, the first choice the engine refuses.
        let refused = turn.choices.iter().find_map(|(player, choice)| {
            battle.choose(player, choice).err().map(|e| format!("{player}: {e:#}"))
        });
        let answer = match refused {
            Some(error) => json!({ "error": error }),
            None => status(&mut battle)?,
        };
        writeln!(out, "{answer}")?;
        out.flush()?;
    }
    Ok(())
}
