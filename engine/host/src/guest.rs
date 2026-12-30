//! The **Guest**'s side of a **Battle together** or a **VS battle** (GLOSSARY.md;
//! docs/BATTLE_ENGINE.md "Engine 5").
//!
//! The guest's game runs a battle of its own with the relay attached (Engine 2), but it has no
//! engine: its relay is driven by the requests the **Host**'s engine makes for it, which come over
//! the co-op relay as [`wire::Body::Request`]s. The guest's emulator glue does exactly what the
//! host's glue does with [`crate::host::Host::step`], with a [`Guest`] instead:
//!
//! ```text
//!  every frame:  copy the mailbox → Guest::step → a Request (or None) → write it, hostSeq last
//!                coop_next_engine → Guest::receive      Guest::take_outgoing → coop_send_engine
//! ```
//!
//! At each of its relay's waits the guest first answers the request it carried out last (its
//! client 0's answer: the guest's own choice after command 3, its party screen after 5 / 6, and
//! when asked its clients' Pokémon IDs or its moves), then carries out the next one. Requests are
//! numbered; a duplicate (sent again after a rejoin) is ignored, a skipped one (decided while the
//! guest was away) is acknowledged without being carried out.
//!
//! The host gone (it left, the room closed, our connection is lost for good): [`Guest::host_gone`]
//! → the next step is a detach, which relay.cpp ends as "ran away" with the Pokémon as the
//! guest's screens show them.

use std::collections::{BTreeMap, HashSet, VecDeque};

use anyhow::{Result, bail};

use crate::host::{Request, STATE_WAIT_HOST, SetWrite, Snapshot, TeamPreview};
use crate::wire::{Body, GuestAnswer, GuestRequest};
use duo_reader::battle::BattleMon;

/// The guest's relay, driven by the host's requests.
#[derive(Debug, Default)]
pub struct Guest {
    /// Requests that arrived ahead of their turn, by number.
    early: BTreeMap<u32, GuestRequest>,
    /// The ones whose turn has come, in order.
    queue: VecDeque<GuestRequest>,
    /// The number of the next request we expect (1 at the start).
    next: u32,
    /// The request carried out last, to answer at the relay's next wait.
    in_flight: Option<GuestRequest>,
    /// The relay wait whose request we wrote (so each wait gets one).
    answered_wait: u32,
    /// The last request we answered (told to the host after a rejoin).
    answered: u32,
    /// Pieces to send to the host, as text.
    outgoing: Vec<String>,
    /// The Mega button per place (the battle panel's), sent with the next answer.
    mega: u8,
    /// VS: the team preview screen's contents from the host, and our picks once made.
    preview: Option<TeamPreview>,
    picked: bool,
    /// Who won (from our side), once the host said.
    won: Option<Option<bool>>,
    host_gone: bool,
    finished: bool,
    log: Vec<String>,
    /// Our answer with the clients' Pokémon IDs (to the set-up), as sent: the host can't build the
    /// battle without it, so a rejoin sends it again (the host's own drop may have lost it).
    setup_answer: Option<String>,
    /// The host sends battle panel numbers (it said `panel`: coop protocol 16): our panel Mega
    /// buttons go to it as they change (Engine 7).
    host_panels: bool,
    /// The panel's Mega buttons as they are now (bit n = place n), as last told to the host.
    panel_mega: u8,
    /// The latest choice request's number, and the panel numbers the host sent for a request.
    choose_seq: u32,
    panel: Option<(u32, String)>,
    /// The host's player has the battle's one Mega Evolution (a battle together), as its last
    /// `panel` piece said. An older host never says so.
    mega_taken: bool,
    /// Engine 9 (coop protocol 17): the host's affix view from our side, as JSON (the same shape
    /// as `Host::affix_view`), and wild rolls still to write into our game's copies (each PID once).
    affixes: Option<String>,
    affix_writes: Vec<(u32, duo_engine::affixes::Affixes)>,
    /// The four moves of the ones Mew taught, for the same copies.
    set_writes: Vec<SetWrite>,
    affixes_written: HashSet<u32>,
    /// Level sync: our battle IDs whose HP box shows the "Synced" mark (the host's latest
    /// `affixes` piece).
    synced: Vec<u32>,
    /// Engine 11: what we received, kept in the battle recorder (the battle itself is the host's).
    rec: GuestRecord,
}

/// Pieces kept per battle (the oldest dropped first) and the longest piece kept whole.
const GUEST_KEEP: usize = 3000;
const GUEST_PIECE_MAX: usize = 4000;

/// The guest's entry in the battle recorder (crate::recorder): `{kind: "guest", received: [...]}`.
#[derive(Debug, Default)]
struct GuestRecord {
    /// 0 = none (a default `Guest` made only to fill in the other fields).
    id: u64,
}

impl GuestRecord {
    fn new() -> Self {
        let id = crate::recorder::new_id();
        let started =
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        crate::recorder::update(
            id,
            serde_json::json!({"meta": {"kind": "guest", "started": started}, "received": []}),
        );
        GuestRecord { id }
    }

    fn note(&self, text: &str) {
        if self.id == 0 {
            return;
        }
        let piece = if text.len() > GUEST_PIECE_MAX {
            // (cut on a character boundary: `get` gives `None` inside a multi-byte character)
            let mut end = GUEST_PIECE_MAX;
            while text.get(..end).is_none() {
                end -= 1;
            }
            format!("{}…", &text[..end])
        } else {
            text.to_owned()
        };
        crate::recorder::edit(self.id, |v| {
            if let Some(list) = v.get_mut("received").and_then(serde_json::Value::as_array_mut) {
                list.push(serde_json::Value::String(piece));
                if list.len() > GUEST_KEEP {
                    list.remove(0);
                }
            }
        });
    }
}

impl Drop for GuestRecord {
    fn drop(&mut self) {
        if self.id != 0 {
            crate::recorder::finish(self.id);
        }
    }
}

impl Guest {
    pub fn new() -> Self {
        Guest { next: 1, rec: GuestRecord::new(), ..Default::default() }
    }

    /// One piece from the host (the text of a coop `engine_battle` message).
    pub fn receive(&mut self, text: &str) -> Result<()> {
        self.rec.note(text); // Engine 11
        match Body::from_text(text)? {
            Body::Request(r) => {
                if matches!(r.request, Request::Send { cmd: crate::host::ACMD_CHOOSE, .. })
                    && r.seq > self.choose_seq
                {
                    self.choose_seq = r.seq; // (a new choice: its panel follows; Mega buttons start off)
                    self.panel_mega = 0;
                }
                if r.seq < self.next || self.queue.iter().any(|q| q.seq == r.seq) {
                    return Ok(()); // a duplicate (sent again after a rejoin)
                }
                self.early.insert(r.seq, r);
                // Rust note: `BTreeMap::remove` by key hands the value back if it was there, so
                // this moves every request that is next in line into the queue, in order.
                let mut want = self.next + self.queue.len() as u32;
                while let Some(r) = self.early.remove(&want) {
                    self.queue.push_back(r);
                    want += 1;
                }
            }
            Body::Preview(p) => {
                self.preview = Some(p);
                self.picked = false;
            }
            Body::Result { won } => self.won = Some(won),
            Body::Panel { seq, panel } => {
                self.mega_taken = panel[crate::wire::MEGA_TAKEN] == true;
                self.panel = Some((seq, panel.to_string()));
            }
            Body::Affixes { view, writes, synced } => {
                self.affixes = Some(serde_json::json!(view).to_string());
                self.synced = synced;
                for w in writes {
                    // Rust note: `HashSet::insert` returns false when the value was already in,
                    // so each PID's roll is handed to the glue once however often it's sent.
                    if self.affixes_written.insert(w.pid) {
                        self.log.push(format!(
                            "affixes: the host's roll for PID {:08x}: rarity {}",
                            w.pid, w.affixes.rarity
                        ));
                        self.affix_writes.push((w.pid, w.affixes));
                        if !w.moves.is_empty() {
                            let set = duo_reader::mon::RecordSet { moves: w.moves, ..Default::default() };
                            self.set_writes.push(SetWrite { pid: w.pid, set, made_room: w.made_room });
                        }
                    }
                }
            }
            other => bail!("a guest doesn't take {other:?}"),
        }
        Ok(())
    }

    /// Pieces for the host, oldest first (each handed out once).
    pub fn take_outgoing(&mut self) -> Vec<String> {
        std::mem::take(&mut self.outgoing)
    }

    /// After our connection came back (a rejoin): ask the host for everything from the next
    /// request we haven't got.
    pub fn resume(&mut self) {
        let next = self.next + self.queue.len() as u32;
        self.log.push(format!("rejoined: asking for request {next} on"));
        // Rust note: `if let Some(x) = &self.field` borrows what's inside the Option without taking
        // it out, so the answer stays kept for a later rejoin too.
        if let Some(text) = &self.setup_answer {
            self.outgoing.push(text.clone());
        }
        self.outgoing.push(Body::Resume { next, answered: self.answered }.to_text());
    }

    /// [`Guest::resume`] for a battle this game hasn't begun: nothing got, nothing answered.
    pub fn resume_from_the_start() -> String {
        Body::Resume { next: 1, answered: 0 }.to_text()
    }

    /// The host has gone for good (it left, the room closed, or we couldn't get back within the
    /// 120 s): the battle ends as "ran away" at once.
    pub fn host_gone(&mut self) {
        self.host_gone = true;
    }

    /// The battle panel's Mega button for our Pokémon at place `place`.
    pub fn set_mega(&mut self, place: usize, on: bool) {
        if place < 8 {
            if on {
                self.mega |= 1 << place;
            } else {
                self.mega &= !(1 << place);
            }
        }
    }

    /// The host sends battle panel numbers (coop protocol 16's `panel`): tell it our panel's Mega
    /// buttons as they change.
    pub fn set_host_panels(&mut self, on: bool) {
        self.host_panels = on;
    }

    /// The battle panel's Mega button for our place `place` as it is now (toggled while the
    /// player picks): sent to the host when it changes, so our numbers are the Mega form's.
    pub fn set_panel_mega(&mut self, place: usize, on: bool) {
        if place >= 8 {
            return;
        }
        let mask = if on { self.panel_mega | 1 << place } else { self.panel_mega & !(1 << place) };
        if mask != self.panel_mega {
            self.panel_mega = mask;
            if self.host_panels {
                self.outgoing.push(Body::Mega { mask }.to_text());
            }
        }
    }

    /// The battle's one Mega Evolution is the partner's (a battle together): our button is off.
    pub fn mega_taken(&self) -> bool {
        self.mega_taken
    }

    /// The battle panel's numbers for the choice we're asked now (the host's `panel` piece for
    /// the latest choice request; Engine 7), as `panel.rs` JSON. `None` = none (yet).
    pub fn panel_json(&self) -> Option<String> {
        self.panel.as_ref().filter(|(seq, _)| *seq == self.choose_seq).map(|(_, j)| j.clone())
    }

    /// Engine 9: the battle's rarities and affixes as our player may see them (the host's view
    /// from our side: the Host's view as JSON, with our game's battle IDs). `None` = none yet (an
    /// older host, or nothing to show).
    pub fn affix_json(&self) -> Option<String> {
        self.affixes.clone()
    }

    /// Level sync: our battle's Pokémon IDs whose HP box shows the "Synced" mark (as the host
    /// decided: each player's own level cap).
    pub fn level_sync_marked(&self) -> Vec<u32> {
        self.synced.clone()
    }

    /// Engine 9: wild Pokémon whose rolled affixes our glue must still write into our game's
    /// copies of them (PID, affixes), as the host's glue does with `Host::take_affix_writes`.
    pub fn take_affix_writes(&mut self) -> Vec<(u32, duo_engine::affixes::Affixes)> {
        std::mem::take(&mut self.affix_writes)
    }

    /// The moves that go with them, as `Host::take_set_writes`.
    pub fn take_set_writes(&mut self) -> Vec<SetWrite> {
        std::mem::take(&mut self.set_writes)
    }

    /// VS: the team preview screen's contents while we may still pick.
    pub fn team_preview(&self) -> Option<TeamPreview> {
        self.preview.clone().filter(|_| !self.picked).map(|p| {
            let mut p = p.for_the_guest();
            p.waiting = true;
            p
        })
    }

    /// VS: our picks (party places, leads first) go to the host. Refused when they don't fit
    /// the preview (count, range, twice).
    pub fn set_team_preview(&mut self, picks: &[usize]) -> Result<()> {
        let Some(p) = &self.preview else { bail!("no team preview") };
        let picks = p.clone().for_the_guest().guest_picks(picks, p.pick)?;
        self.picked = true;
        self.outgoing.push(Body::Picks { picks }.to_text());
        Ok(())
    }

    /// Who won, from our side, once the host said (`Some(None)` = a draw).
    pub fn winner(&self) -> Option<Option<bool>> {
        self.won
    }

    /// The clients' Pokémon are wanted in the next snapshot: a number for this round (the request
    /// it answers), 0 = not now. The glue copies them in when the number changes, as for the host.
    pub fn mons_round(&self) -> u32 {
        self.in_flight.as_ref().filter(|r| r.mons).map_or(0, |r| r.seq)
    }

    /// The end request was handed out, or the battle was given up.
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// The guest's notes since the last call (for the flight recorder).
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Call with every snapshot of the guest's own relay (every frame is fine). Returns the
    /// request to write when the relay waits for one and the host's has arrived.
    pub fn step(&mut self, snap: &Snapshot) -> Option<Request> {
        if self.finished {
            return None;
        }
        if self.host_gone {
            self.finished = true;
            self.log.push("the host is gone: ran away".to_owned());
            return Some(Request::Detach { reason: "the host left the battle".to_owned() });
        }
        if snap.state != STATE_WAIT_HOST || snap.wait_seq == 0 || snap.wait_seq == self.answered_wait {
            return None;
        }
        if let Some(done) = self.in_flight.take() {
            if snap.error != 0 {
                // our relay refused the host's request: we can't follow the host any more
                self.finished = true;
                let reason = format!("the relay refused request {} (error {})", done.seq, snap.error);
                self.log.push(reason.clone());
                return Some(Request::Detach { reason });
            }
            let answer = self.answer(&done, snap);
            self.answered = done.seq;
            let text = Body::Answer(answer.clone()).to_text();
            if answer.ids.is_some() && self.setup_answer.is_none() {
                self.setup_answer = Some(text.clone());
            }
            self.outgoing.push(text);
        }
        // requests decided without us (while we were away) are only acknowledged
        while self.queue.front().is_some_and(|r| r.skip) {
            let r = self.queue.pop_front().expect("checked");
            self.next = r.seq + 1;
            self.answered = r.seq;
            self.outgoing.push(
                Body::Answer(GuestAnswer { seq: r.seq, data: vec![0; 4], ..Default::default() }).to_text(),
            );
        }
        let r = self.queue.pop_front()?;
        self.next = r.seq + 1;
        self.answered_wait = snap.wait_seq;
        let request = r.request.clone();
        match request {
            Request::End { .. } | Request::Detach { .. } => self.finished = true,
            _ => self.in_flight = Some(r),
        }
        Some(request)
    }

    /// Our answer to a request our relay carried out: client 0's answer bytes, the Mega buttons,
    /// and when asked the IDs of every client's Pokémon and our own moves.
    fn answer(&mut self, done: &GuestRequest, snap: &Snapshot) -> GuestAnswer {
        let mut a = GuestAnswer {
            seq: done.seq,
            data: snap.answers[0].data.clone(),
            level_cap: snap.level_cap,
            badges: snap.badges,
            level_cap_off: snap.level_cap_off,
            ..Default::default()
        };
        if matches!(done.request, Request::Send { cmd: crate::host::ACMD_CHOOSE, .. }) {
            a.mega = std::mem::take(&mut self.mega);
        }
        if done.mons {
            let read = |mons: &[crate::host::MonBytes]| -> Vec<BattleMon> {
                mons.iter().filter_map(|m| BattleMon::parse(&m.battle_mon).ok()).collect()
            };
            a.ids = Some(snap.mons.iter().map(|c| read(c).iter().map(|b| b.id).collect()).collect());
            a.moves = Some(
                read(&snap.mons[0])
                    .iter()
                    .map(|b| (b.id, b.moves.iter().map(|&(id, _)| id).collect()))
                    .collect(),
            );
            if snap.mons.iter().all(Vec::is_empty) {
                self.log.push(format!("request {}: the clients' Pokémon weren't handed in", done.seq));
            }
        }
        a
    }
}
