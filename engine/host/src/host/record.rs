//! Engine 11: the host's part of the battle recorder (crate::recorder): the engine's record
//! (core's record.rs: setup, seed, every choice, the log) plus what only the host knows: the
//! game's battle type and trainer, the new-game settings, who sits where, the host's notes and
//! **the game's view** of the Pokémon on the field at each turn's choice (species and HP as the
//! game's own battle shows them), so a report can show where the game and the engine disagree.

use std::collections::VecDeque;

use serde_json::{Value, json};

use super::{Host, Purpose, STATE_WAIT_HOST, Snapshot};
use crate::recorder;

/// Notes kept per battle (the oldest dropped first).
const MAX_NOTES: usize = 4000;
/// Turns of the game's view kept per battle.
const MAX_VIEWS: usize = 300;

/// The host's recording state (one per [`Host`]).
pub(super) struct HostRecord {
    /// This battle's number in the recorder (0 = not given one yet).
    id: u64,
    /// What was handed to the recorder last time (choices, views, finished): unchanged = skip.
    stamp: Option<(usize, usize, bool)>,
    /// The new-game settings and the level cap from the relay, once read.
    game: Option<Value>,
    /// The game's view per turn (`{turn, mons: [...]}`).
    views: Vec<Value>,
    /// The turn the last view was taken at.
    view_turn: Option<u64>,
    /// The host's notes (its `log`, as the glue takes it), the newest last.
    notes: VecDeque<String>,
    /// Seconds since 1970 when the host was made.
    started: u64,
}

impl HostRecord {
    pub(super) fn new() -> Self {
        let started =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        // (every field spelled out: a type with `Drop` can't be filled in from `..Default::default()`)
        HostRecord {
            id: recorder::new_id(),
            stamp: None,
            game: None,
            views: Vec::new(),
            view_turn: None,
            notes: VecDeque::new(),
            started,
        }
    }

    pub(super) fn keep_notes(&mut self, lines: &[String]) {
        // (the engine's own lines come indented in the host's notes: the record has the log)
        self.notes.extend(lines.iter().filter(|l| !l.starts_with("  ")).cloned());
        while self.notes.len() > MAX_NOTES {
            self.notes.pop_front();
        }
    }
}

impl Drop for HostRecord {
    fn drop(&mut self) {
        recorder::finish(self.id);
    }
}

impl Host<'_> {
    /// After each step: the snapshot's settings once, and the record handed to the recorder when
    /// something changed (a choice, a view, the end).
    pub(super) fn record_step(&mut self, snap: &Snapshot) {
        if self.rec.game.is_none() && snap.state == STATE_WAIT_HOST {
            self.rec.game = Some(json!({
                "level_cap": snap.level_cap & 0xFF,
                "level_cap_raw": snap.level_cap,
                "no_key_stone": snap.no_key_stone,
                "affixes_off": snap.affixes_off,
                "pick_four_off": snap.pick_four_off,
                "relay_version": snap.version,
            }));
        }
        let Some(battle) = self.battle.as_ref() else { return };
        let stamp = (battle.recorded_choices(), self.rec.views.len(), self.finished);
        if self.rec.stamp == Some(stamp) {
            return;
        }
        self.rec.stamp = Some(stamp);
        if let Some(record) = self.record() {
            recorder::update(self.rec.id, record);
        }
    }

    /// The whole record as JSON (`None` before the engine's battle starts).
    pub fn record(&self) -> Option<Value> {
        let battle = self.battle.as_ref()?;
        let mut record = battle.record()?;
        let seats: Vec<Value> = self
            .seats
            .iter()
            .map(|s| json!({"ident": s.ident, "client": s.client, "side": s.side, "positions": s.positions}))
            .collect();
        let remote =
            self.remote.as_ref().map(|r| json!({"kind": format!("{:?}", r.kind), "level50": r.level50}));
        let mut notes: Vec<&String> = self.rec.notes.iter().collect();
        notes.extend(self.log.iter().filter(|l| !l.starts_with("  "))); // (not taken by the glue yet)
        record.meta = json!({
            "kind": "host",
            "started": self.rec.started,
            "battle_type": self.setup.battle_type,
            "rule": self.setup.rule,
            "client_mask": self.setup.client_mask,
            "foe_trainer": self.setup.foe_trainer,
            "challenge": self.setup.challenge,
            "ai_level": self.setup.ai_level.map(|l| format!("{l:?}")),
            "pick_four": self.setup.pick_four,
            "mega": self.setup.mega,
            "remote": remote,
            "seats": seats,
            "game": self.rec.game,
            "views": self.rec.views,
            "finished": self.finished,
            "notes": notes,
        });
        serde_json::to_value(record).ok()
    }

    /// The glue should hand in the game's view now ([`Host::note_view`]): the engine waits for
    /// this turn's choices and the game shows its menu (the turn's events all played).
    pub fn wants_view(&self) -> bool {
        let Some(battle) = self.battle.as_ref() else { return false };
        self.waiting == Purpose::Choose && !self.finished && self.rec.view_turn != Some(battle.turn())
    }

    /// The game's view of the field: per entry (client, place, species, HP, max HP), the first
    /// members of each client's PokeCon party (the ones out). Kept for the turn being chosen.
    pub fn note_view(&mut self, entries: &[[u32; 5]]) {
        let Some(turn) = self.battle.as_ref().map(duo_engine::Battle::turn) else { return };
        if self.rec.view_turn == Some(turn) || self.rec.views.len() >= MAX_VIEWS {
            return;
        }
        self.rec.view_turn = Some(turn);
        let mons: Vec<Value> = entries
            .iter()
            .filter_map(|&[client, place, species, hp, max]| {
                if species == 0 || species > 0xFFFF || place > 2 {
                    return None;
                }
                // (a battle together's partner is a client of the game but not a seat of ours)
                let player = self.seats.iter().find(|s| s.client == client).map_or(format!("client{client}"), |s| s.ident.to_owned());
                let name = self.data.names.species(species as u16, 0).unwrap_or("?");
                Some(json!({"player": player, "client": client, "place": place, "species": species, "name": name, "hp": hp, "max_hp": max}))
            })
            .collect();
        self.rec.views.push(json!({"turn": turn, "log_at": self.battle.as_ref().map_or(0, |b| b.full_log().len()), "mons": mons}));
    }
}
