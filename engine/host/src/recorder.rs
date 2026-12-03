//! Engine 11: the battle recorder: the last few battles' records, kept for debug reports.
//!
//! Every [`crate::Host`] hands its battle's record here as it changes (after each choice, at
//! the end), and every [`crate::Guest`] what it received from the host. When the host goes away
//! its record moves into a ring of the last [`KEEP`] battles. A debug report (F11, a crash, a
//! stall: melonDS's IronDebug.cpp) then saves them all with [`save`]: `battle-1.json` (oldest)
//! … `battle-N.json`, the live battle last. tools/debug/analyze.py shows them, and
//! `make replay R=<report>` plays them again (docs/BATTLE_ENGINE.md "Engine 11").
//!
//! The recorder is one for the whole program (two player windows in one melonDS share it; each
//! record says whose it is through its `meta`).

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde_json::Value;

/// How many finished battles are kept (besides the ones still running).
pub const KEEP: usize = 3;

struct Recorder {
    next_id: u64,
    /// Battles still running: (id, their record as last handed in).
    live: Vec<(u64, Value)>,
    /// Finished ones, oldest first.
    done: VecDeque<Value>,
}

// Rust note: a `static` lives for the whole program. `Mutex::new` and `Vec::new` are `const fn`s,
// so this needs no lazy set-up; the mutex makes it safe to touch from any thread (the emulator's,
// and a debug report's).
static RECORDER: Mutex<Recorder> =
    Mutex::new(Recorder { next_id: 1, live: Vec::new(), done: VecDeque::new() });

/// Runs `f` on the recorder. A thread that panicked while holding the lock leaves it
/// "poisoned"; the data is still fine for us, so we take it anyway.
fn with<T>(f: impl FnOnce(&mut Recorder) -> T) -> T {
    let mut guard = RECORDER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    f(&mut guard)
}

/// A number for a new battle (hosts and guests).
pub fn new_id() -> u64 {
    with(|r| {
        let id = r.next_id;
        r.next_id += 1;
        id
    })
}

/// The battle `id`'s record as it is now (replaces the one handed in before).
pub fn update(id: u64, record: Value) {
    with(|r| match r.live.iter_mut().find(|(i, _)| *i == id) {
        Some((_, v)) => *v = record,
        None => r.live.push((id, record)),
    });
}

/// Changes the battle `id`'s record in place (a guest adds each piece it receives: cheaper than
/// handing in the whole record every time). A battle not seen yet starts as `null`.
pub fn edit(id: u64, f: impl FnOnce(&mut Value)) {
    with(|r| {
        if !r.live.iter().any(|(i, _)| *i == id) {
            r.live.push((id, Value::Null));
        }
        if let Some((_, v)) = r.live.iter_mut().find(|(i, _)| *i == id) {
            f(v);
        }
    });
}

/// The battle `id` is over (its host / guest went away): its last record joins the ring.
pub fn finish(id: u64) {
    with(|r| {
        if let Some(n) = r.live.iter().position(|(i, _)| *i == id) {
            let (_, v) = r.live.remove(n);
            r.done.push_back(v);
            while r.done.len() > KEEP {
                r.done.pop_front();
            }
        }
    });
}

/// Every kept record: the finished ones (oldest first), then the running ones.
pub fn all() -> Vec<Value> {
    with(|r| r.done.iter().cloned().chain(r.live.iter().map(|(_, v)| v.clone())).collect())
}

/// Writes every kept record into `dir` as `battle-1.json` …; returns the files written.
pub fn save(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    for (n, v) in all().iter().enumerate() {
        let path = dir.join(format!("battle-{}.json", n + 1));
        let text = serde_json::to_string_pretty(v)?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}

/// Forgets everything (tests).
pub fn clear() {
    with(|r| {
        r.live.clear();
        r.done.clear();
    });
}
