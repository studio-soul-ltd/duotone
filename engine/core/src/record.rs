//! Engine 11: a battle's **record** (everything needed to play it again) and its **replay**.
//!
//! battler is deterministic: the same options (teams, rules, seed) and the same choices in the
//! same order give the same battle, roll for roll (our fork fixes the hasher; the log has no
//! times). So a battle is kept as:
//!
//! - its [`Setup`] (both sides' teams with their affixes, the format, Mega on / off) with the
//!   seed it really used (a battle started without one gets one here, so it can be replayed);
//! - Pick four's size and whether `pass` was allowed (a shared battle);
//! - every choice sent, in order, with who sent it, the turn, and the log length before it
//!   (refused choices too: they are sent again on replay and must be refused again);
//! - the log battler wrote (to compare a replay against).
//!
//! Everything else that is random lives outside the real battle: the Foe AI and the battle
//! panel play on *copies* ([`Battle::try_clone`]) with dice of their own, and the AI's answer is
//! simply one of the recorded choices; a wild Pokémon's affixes are rolled before the battle and
//! are part of its team in the setup. Nothing they do touches the real battle's random numbers.
//!
//! [`Engine::replay`] rebuilds the battle and checks it step by step; the first line that comes
//! out differently is reported ([`Divergence`]). docs/BATTLE_ENGINE.md "Engine 11".

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{Battle, Engine, Setup};

/// The record format's version (`version` in the JSON); a reader refuses newer ones.
pub const RECORD_VERSION: u32 = 1;

/// One choice sent to the battle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// The engine's player id: "me", "ally", "foe", "foe2", "wild".
    pub player: String,
    /// battler's words (`move 0,2;move 1`, `switch 3`, `team 0 2 1 3`, `randomall`, …).
    pub choice: String,
    /// The turn when it was sent.
    pub turn: u64,
    /// How many log lines the battle had written before it.
    pub log_at: usize,
    /// The engine's error when it was refused (a refused choice changes nothing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// What a battle keeps while it runs (in [`Battle`]; a copy made for looking ahead has none).
#[derive(Debug, Clone)]
pub(crate) struct Recording {
    pub setup: Setup,
    pub pick: Option<usize>,
    pub allow_pass: bool,
    pub choices: Vec<Choice>,
}

/// A whole battle, as saved in a debug report (`battle-N.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub version: u32,
    /// The battle as started; `setup.seed` is always set.
    pub setup: Setup,
    /// Pick four: how many each player picks (`None` = no team preview).
    #[serde(default)]
    pub pick: Option<usize>,
    /// `pass` allowed for a Pokémon that could act (a battle together).
    #[serde(default)]
    pub allow_pass: bool,
    pub choices: Vec<Choice>,
    /// battler's log when the record was taken.
    pub log: Vec<String>,
    pub turn: u64,
    pub ended: bool,
    /// What the host adds (the game's battle type, the trainer, the AI levels, new-game
    /// settings, the game's view of HP each turn, the host's notes): free-form JSON.
    #[serde(default)]
    pub meta: serde_json::Value,
}

/// Where a replay first came out differently.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Divergence {
    /// The log line where it differs (0-based).
    pub line: usize,
    /// The recorded choice it happened before (its index; `None` = after the last one).
    pub before_choice: Option<usize>,
    pub expected: Option<String>,
    pub got: Option<String>,
    /// In plain words.
    pub what: String,
}

/// What a replay found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Replay {
    /// The replay matched the record line for line.
    pub same: bool,
    /// Choices sent before it stopped.
    pub choices: usize,
    pub divergence: Option<Divergence>,
    /// The replay's own log (up to where it stopped).
    pub log: Vec<String>,
}

/// A seed for a battle that came without one: the clock's nanoseconds, mixed (SplitMix64).
pub(crate) fn fresh_seed() -> u64 {
    // Rust note: `duration_since` fails only for a clock set before 1970; `unwrap_or_default`
    // then gives zero rather than stopping the battle.
    let nanos =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
            as u64;
    let mut z = nanos.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The first line where two logs differ, if any (one being shorter counts).
fn first_difference(expected: &[String], got: &[String]) -> Option<usize> {
    let n = expected.len().min(got.len());
    (0..n).find(|&i| expected[i] != got[i]).or(if expected.len() != got.len() { Some(n) } else { None })
}

impl Engine {
    /// Plays a recorded battle again from its setup, seed and choices, checking before each
    /// choice that the log so far is the recorded one, that each choice is taken (or refused)
    /// as it was, and that the whole log matches at the end.
    pub fn replay(&self, record: &Record) -> Result<Replay> {
        anyhow::ensure!(
            record.version <= RECORD_VERSION,
            "record version {} is newer than this replay ({RECORD_VERSION})",
            record.version
        );
        anyhow::ensure!(record.setup.seed.is_some(), "the record has no seed");
        let mut battle = self
            .start_options(&record.setup, record.pick, record.allow_pass)
            .context("starting the recorded battle")?;
        let stop = |battle: &Battle, done: usize, d: Divergence| Replay {
            same: false,
            choices: done,
            divergence: Some(d),
            log: battle.full_log(),
        };
        for (i, c) in record.choices.iter().enumerate() {
            let log = battle.full_log();
            let upto = c.log_at.min(record.log.len());
            if let Some(line) = first_difference(&record.log[..upto], &log) {
                let d = Divergence {
                    line,
                    before_choice: Some(i),
                    expected: record.log.get(line).cloned().filter(|_| line < upto),
                    got: log.get(line).cloned(),
                    what: format!("the log differs before choice {i} ({}: {})", c.player, c.choice),
                };
                return Ok(stop(&battle, i, d));
            }
            let result = battle.choose(&c.player, &c.choice);
            match (&result, &c.refused) {
                (Ok(()), None) | (Err(_), Some(_)) => {}
                (Ok(()), Some(why)) => {
                    let d = Divergence {
                        line: log.len(),
                        before_choice: Some(i),
                        expected: Some(format!("refused: {why}")),
                        got: Some("taken".to_owned()),
                        what: format!(
                            "choice {i} ({}: {}) was refused in the battle but taken now",
                            c.player, c.choice
                        ),
                    };
                    return Ok(stop(&battle, i, d));
                }
                (Err(e), None) => {
                    let d = Divergence {
                        line: log.len(),
                        before_choice: Some(i),
                        expected: Some("taken".to_owned()),
                        got: Some(format!("refused: {e:#}")),
                        what: format!(
                            "choice {i} ({}: {}) was taken in the battle but refused now",
                            c.player, c.choice
                        ),
                    };
                    return Ok(stop(&battle, i, d));
                }
            }
        }
        let log = battle.full_log();
        if let Some(line) = first_difference(&record.log, &log) {
            let d = Divergence {
                line,
                before_choice: None,
                expected: record.log.get(line).cloned(),
                got: log.get(line).cloned(),
                what: "the log differs after the last choice".to_owned(),
            };
            return Ok(stop(&battle, record.choices.len(), d));
        }
        Ok(Replay { same: true, choices: record.choices.len(), divergence: None, log })
    }
}

impl Battle<'_> {
    /// The battle's record as it is now (`None` for a copy made with [`Battle::try_clone`]).
    /// `meta` starts empty: the host fills it in.
    pub fn record(&self) -> Option<Record> {
        let r = self.rec.as_ref()?;
        Some(Record {
            version: RECORD_VERSION,
            setup: r.setup.clone(),
            pick: r.pick,
            allow_pass: r.allow_pass,
            choices: r.choices.clone(),
            log: self.full_log(),
            turn: self.turn(),
            ended: self.ended(),
            meta: serde_json::Value::Null,
        })
    }

    /// The seed the battle was started with, the one its record keeps (`None` as for
    /// [`Battle::record`]).
    pub fn seed(&self) -> Option<u64> {
        self.rec.as_ref()?.setup.seed
    }

    /// The choices sent so far (cheap: no log copy).
    pub fn recorded_choices(&self) -> usize {
        self.rec.as_ref().map_or(0, |r| r.choices.len())
    }
}
