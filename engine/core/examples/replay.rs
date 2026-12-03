//! Engine 11: plays recorded battles again and checks they come out the same.
//!
//!     cargo run --release --example replay -- <report folder | battle-N.json> [--steps]
//!     make replay R=<report folder> [STEPS=1]
//!
//! Each record (a debug report's `battle-N.json`) is rebuilt from its setup and seed, its
//! choices sent again in order; the replay must write the recorded log line for line. The first
//! difference is shown with the lines before it. `--steps` prints the whole battle as it replays:
//! the engine's lines, each choice where it was made. Exit code 1 when a battle came out
//! differently (docs/BATTLE_ENGINE.md "Engine 11").

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use duo_engine::Engine;
use duo_engine::record::Record;

/// The records named on the command line (a folder: its battle-*.json in number order).
fn files(path: &Path) -> Result<Vec<PathBuf>> {
    if path.is_file() {
        return Ok(vec![path.to_owned()]);
    }
    let mut found: Vec<(u32, PathBuf)> = std::fs::read_dir(path)
        .with_context(|| format!("reading {}", path.display()))?
        // Rust note: `flatten` on an iterator of `Result`s keeps the `Ok` values and skips errors.
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let n = name.strip_prefix("battle-")?.strip_suffix(".json")?.parse().ok()?;
            Some((n, e.path()))
        })
        .collect();
    found.sort();
    Ok(found.into_iter().map(|(_, p)| p).collect())
}

/// One record: replayed, the result printed; `Ok(true)` = the same battle.
fn replay_one(engine: &Engine, path: &Path, steps: bool) -> Result<bool> {
    let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    if value["meta"]["kind"] == "guest" {
        let n = value["received"].as_array().map_or(0, Vec::len);
        println!(
            "{name}: a guest's record ({n} pieces from the host): nothing to replay here (the host's report has the battle)"
        );
        return Ok(true);
    }
    let record: Record = serde_json::from_value(value).context("not a battle record")?;
    let meta = &record.meta;
    println!(
        "{name}: {:?}, seed {}, {} choices, {} log lines, turn {}{}{}",
        record.setup.format,
        record.setup.seed.unwrap_or(0),
        record.choices.len(),
        record.log.len(),
        record.turn,
        if record.ended { ", ended" } else { ", still running when saved" },
        meta["foe_trainer"].as_u64().map_or(String::new(), |t| format!(", trainer {t}")),
    );
    let replay = engine.replay(&record)?;
    if steps {
        // the replay's own log with each choice where it was sent
        let mut next = 0;
        for (i, line) in replay.log.iter().enumerate() {
            while next < record.choices.len() && record.choices[next].log_at == i {
                print_choice(&record, next);
                next += 1;
            }
            println!("    {line}");
        }
        while next < record.choices.len().min(replay.choices.max(1)) {
            print_choice(&record, next);
            next += 1;
        }
    }
    match &replay.divergence {
        None => {
            println!("  same: {} choices replayed, {} lines match", replay.choices, replay.log.len());
            Ok(true)
        }
        Some(d) => {
            println!("  DIFFERENT: {}", d.what);
            let from = d.line.saturating_sub(4);
            for (i, line) in record.log.iter().enumerate().take(d.line).skip(from) {
                println!("    {i:5}  {line}");
            }
            println!("    {:5}  recorded: {}", d.line, d.expected.as_deref().unwrap_or("(nothing)"));
            println!("    {:5}  replay:   {}", d.line, d.got.as_deref().unwrap_or("(nothing)"));
            if let Some(c) = d.before_choice.and_then(|n| record.choices.get(n)) {
                println!("  next choice: {}: {} (turn {})", c.player, c.choice, c.turn);
            }
            Ok(false)
        }
    }
}

fn print_choice(record: &Record, n: usize) {
    let c = &record.choices[n];
    let refused = c.refused.as_deref().map_or(String::new(), |r| format!("  (refused: {r})"));
    println!("  → turn {} {}: {}{refused}", c.turn, c.player, c.choice);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let steps = args.iter().any(|a| a == "--steps");
    let Some(target) = args.iter().find(|a| !a.starts_with("--")) else {
        eprintln!("usage: replay <report folder | battle-N.json> [--steps]");
        return ExitCode::from(2);
    };
    let run = || -> Result<bool> {
        let list = files(Path::new(target))?;
        anyhow::ensure!(!list.is_empty(), "no battle-*.json in {target}");
        let engine = Engine::load_default()?;
        let mut all_same = true;
        for f in &list {
            all_same &= replay_one(&engine, f, steps)?;
        }
        Ok(all_same)
    };
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("replay: {e:#}");
            ExitCode::from(2)
        }
    }
}
