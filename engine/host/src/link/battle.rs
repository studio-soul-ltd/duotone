//! One frame of a battle on the engine: Game memory in, the battle's step, its request written back.
//!
//! The same for the Host and for a Guest (whose relay carries out the Host's requests exactly as
//! the Host's own does: the relay can't tell the difference). The order of everything here is the
//! app glue's as it was (`hostFrame` in the fork's `IronEngine.cpp`): the other game's pieces in,
//! the Pokémon when wanted, the team preview's picks, the step, notes and writes, then the request,
//! with `hostSeq` (the commit) last.

use duo_engine::affixes::Affixes;
use duo_reader::memory::{GameMemory, GameMemoryWrite, MAIN_RAM};
use duo_reader::mon::{BOX_SIZE, RecordSet, set_affixes_in_record, set_wild_set_in_record};
use duo_reader::save::read_record;

use super::game::{self, *};
use super::state::{PreviewMon, record_in_ram};
use super::{FrameInput, Link, Refuse, Role, Side, popups};
use crate::host::{ACMD_SERVER_COMMANDS, EndMon, EndReward, MonBytes, Request, Snapshot, TeamPreview};
use crate::mailbox::*;

/// What a step gave.
enum Stepped {
    Nothing,
    Request(Request),
    /// The mailbox couldn't be read (treated as a give-up).
    BadMailbox(String),
}

/// A record to change in Game memory: a wild Pokémon's rolled affixes, and / or a dungeon patch
/// Pokémon's hand set (moves, item, ability, nature, IVs, EVs).
struct RecordWrite {
    pid: u32,
    affixes: Option<Affixes>,
    set: Option<RecordSet>,
}

/// An end request's Pokémon as the relay's `EngineEndMon`, byte for byte.
fn end_mon_bytes(m: &EndMon) -> [u8; engine_end_mon::SIZE] {
    let mut b = [0u8; engine_end_mon::SIZE];
    b[engine_end_mon::OFF_ID] = m.id;
    b[engine_end_mon::OFF_FLAGS] = m.flags;
    b[engine_end_mon::OFF_HP..][..2].copy_from_slice(&m.hp.to_le_bytes());
    b[engine_end_mon::OFF_EXP..][..4].copy_from_slice(&m.exp.to_le_bytes());
    b[engine_end_mon::OFF_ITEM..][..2].copy_from_slice(&m.item.to_le_bytes());
    b[engine_end_mon::OFF_PP..][..4].copy_from_slice(&m.pp);
    b[engine_end_mon::OFF_PAD] = m.form; // (the form rides in the first pad byte)
    b
}

/// An end request's reward as the relay's `EngineEndReward`, byte for byte.
fn end_reward_bytes(r: &EndReward) -> [u8; engine_end_reward::SIZE] {
    let mut b = [0u8; engine_end_reward::SIZE];
    b[engine_end_reward::OFF_ID] = r.id;
    b[engine_end_reward::OFF_FLAGS] = r.flags;
    b[engine_end_reward::OFF_EVS..][..6].copy_from_slice(&r.evs);
    b[engine_end_reward::OFF_BANKED..][..4].copy_from_slice(&r.banked.to_le_bytes());
    b
}

impl<'e> Link<'e> {
    pub(super) fn battle_frame(&mut self, mem: &mut impl GameMemoryWrite, input: &FrameInput<'e>) {
        let mailbox = self.mailbox;
        self.feed();
        // the whole mailbox is copied for the step (a version 1 mailbox is shorter: the extra
        // bytes are whatever follows, and the step reads the version)
        let copy = game::bytes(mem, mailbox, SIZE);
        let round = match &self.battle {
            Some(Side::Host(h)) => h.mons_round(),
            Some(Side::Guest(g)) => g.mons_round(),
            None => return,
        };
        // 1 at the set-up, then 2, 3 … after a level-up's move screens: once per number
        if round > 0 && round != self.mons_round {
            self.read_mons(mem);
            self.mons_round = round;
        }
        self.hand_in_picks(input.frame); // Pick four: the screen's picks, before the step
        let stepped = self.step(&copy);
        self.host_notes(input.frame);
        if let Some(Side::Host(h)) = &mut self.battle {
            self.run_finds.extend(h.take_run_finds()); // (a run's loot: Link::take_run_finds)
        }
        let writes = self.take_record_writes();
        self.write_records(mem, writes, input.frame); // Engine 9: a wild roll into the game's copies
        if matches!(&self.battle, Some(Side::Host(h)) if h.wants_view()) {
            self.note_view(mem); // Engine 11: the game's view of the field, once a turn
        }
        self.refresh_preview(mem); // the screen's copy (shown while the battle waits for the picks)
        self.drain(); // Engine 5: the pieces for the other game

        let wait_seq = u32_at(mem, mailbox + OFF_WAIT_SEQ as u32);
        let shared = self.running_role != Role::None;
        // our relay waits for a request that doesn't come (the other player still choosing, or
        // their game still showing the turn): counted for the panel's "Waiting for …"
        let waiting = u32_at(mem, mailbox + OFF_STATE as u32) == STATE_WAIT_HOST
            && u32_at(mem, mailbox + OFF_HOST_SEQ as u32) != wait_seq
            && matches!(stepped, Stepped::Nothing);
        self.wait_frames = if waiting { self.wait_frames + 1 } else { 0 };

        let gave_up = match stepped {
            Stepped::Nothing => return,
            Stepped::Request(Request::Send { cmd, data, mask }) => {
                if !data.is_empty() {
                    game::write(mem, u32_at(mem, mailbox + OFF_DATA_ADDR as u32), &data);
                    if cmd == ACMD_SERVER_COMMANDS {
                        // (the server commands: the ability pop-ups for the battle panel)
                        self.popups.extend(popups::ability_popups(&data));
                        let extra = self.popups.len().saturating_sub(popups::KEPT);
                        self.popups.drain(..extra);
                    }
                }
                write_u32(mem, mailbox + OFF_REQUEST as u32, REQUEST_SEND);
                write_u32(mem, mailbox + OFF_CMD as u32, cmd);
                write_u32(mem, mailbox + OFF_SIZE as u32, data.len() as u32);
                write_u32(mem, mailbox + OFF_SEND_MASK as u32, mask);
                write_u32(mem, mailbox + OFF_HOST_SEQ as u32, wait_seq); // the commit: written last
                return;
            }
            // take a used item out of the bag (or put a dungeon's loot in): the game's own
            // function, through the relay
            Stepped::Request(Request::TakeItem { item, count }) => {
                write_item_request(mem, mailbox, item, count, wait_seq);
                return;
            }
            Stepped::Request(Request::GiveItem { item, count }) => {
                write_item_request(mem, mailbox, item, count.min(99) | TAKE_ITEM_GIVE, wait_seq);
                return;
            }
            Stepped::Request(Request::End { result, flags, caught_pos, mons, rewards }) => {
                let mons = &mons[..mons.len().min(MONS_COUNT)];
                write_u32(mem, mailbox + OFF_RESULT as u32, result);
                write_u32(mem, mailbox + OFF_END_FLAGS as u32, flags);
                write_u32(mem, mailbox + OFF_CAUGHT_POS as u32, caught_pos);
                write_u32(mem, mailbox + OFF_MON_COUNT as u32, mons.len() as u32);
                // Rust note: `flat_map` turns each Pokémon into its bytes and joins them all into
                // one list.
                let bytes: Vec<u8> = mons.iter().flat_map(end_mon_bytes).collect();
                game::write(mem, mailbox + OFF_MONS as u32, &bytes);
                if u32_at(mem, mailbox + OFF_VERSION as u32) >= 2 {
                    // the rewards (EXP bank, EVs) for the party data
                    let rewards = &rewards[..rewards.len().min(REWARDS_COUNT)];
                    write_u32(mem, mailbox + OFF_REWARD_COUNT as u32, rewards.len() as u32);
                    let bytes: Vec<u8> = rewards.iter().flat_map(end_reward_bytes).collect();
                    game::write(mem, mailbox + OFF_REWARDS as u32, &bytes);
                }
                write_u32(mem, mailbox + OFF_REQUEST as u32, REQUEST_END);
                write_u32(mem, mailbox + OFF_HOST_SEQ as u32, wait_seq);
                // a shared battle's Guest that hasn't caught up (its or our connection dropped
                // and we finished alone): keep the Host for its late resume, else let it go
                let behind = self.running_role == Role::Host
                    && matches!(&self.battle, Some(Side::Host(h)) if h.guest_behind());
                if behind {
                    self.host_over = true;
                    let battle = self.running;
                    self.note(
                        input.frame,
                        &format!("shared battle #{battle} ends here; the guest is behind: its host is kept"),
                    );
                } else {
                    self.drop_battle();
                }
                return;
            }
            Stepped::Request(Request::Detach { reason }) => reason,
            Stepped::BadMailbox(why) => why,
        };
        let who =
            if matches!(self.battle, Some(Side::Guest(_))) { "the shared battle ends" } else { "gave up" };
        self.notes.push(format!("[engine] {who}: {gave_up}"));
        let sent = u32_at(mem, mailbox + OFF_SENT as u32) != 0;
        if shared && sent {
            // after command 1 the relay ends it as "ran away" itself at its next wait (abandon:
            // the clients' Pokémon as they show them), whatever it's doing now (a detach that
            // came while the clients played a command was lost when written as a request,
            // 2026-11-30)
            write_u32(mem, mailbox + OFF_ATTACH as u32, ATTACH_NO);
        } else if shared || (!sent && !self.settings.fallback) {
            // a shared battle never goes to the game's own server (it would be a battle of its
            // own with an AI ally), and since Engine 12 neither does a player's: before command
            // 1 it ends as "ran away" here (a shared battle's other game ends too: the Host's
            // detach piece): the refused battle's frames send the set-up, then the end. (The
            // Host itself answers a give-up before command 1 that way; this is for a mailbox it
            // couldn't read.)
            self.refuse = Refuse::Ran;
        } else {
            // the relay ends it as ran (or, a developer's fallback, hands it back)
            write_u32(mem, mailbox + OFF_ATTACH as u32, ATTACH_NO);
        }
        self.drop_battle();
    }

    /// Every client's Pokémon in battle order, out of Game memory: the clients' PokeCon holds
    /// each client's party as six `BattleMon*` and a count; a `BattleMon`'s +0 points at its
    /// 220-byte party record.
    fn read_mons(&mut self, mem: &impl GameMemory) {
        let mailbox = self.mailbox;
        let poke_con = u32_at(mem, mailbox + OFF_MAIN_MODULE as u32) + MAIN_POKE_CON;
        let mask = u32_at(mem, mailbox + OFF_CLIENT_MASK as u32); // (multi battles: clients 2 and 3 too)
        for client in 0..4u32 {
            if mask & (1 << client) == 0 {
                continue;
            }
            let party = poke_con + POKE_CON_PARTIES + POKE_CON_PARTY_SIZE * client;
            let count = u32::from(u8_at(mem, party + PARTY_COUNT)).min(6);
            for i in 0..count {
                let battle_mon = u32_at(mem, party + 4 * i);
                if battle_mon == 0 {
                    continue;
                }
                let record = u32_at(mem, battle_mon + BATTLE_MON_PARTY);
                self.mons[client as usize].push(MonBytes {
                    battle_mon: game::bytes(mem, battle_mon, BATTLE_MON_SIZE),
                    party: if record == 0 {
                        Vec::new()
                    } else {
                        game::bytes(mem, record, duo_reader::mon::PARTY_SIZE)
                    },
                });
            }
        }
    }

    /// The battle's step on a copy of the mailbox. The Pokémon read for it go in with the
    /// snapshot; a step that asks for nothing leaves them for the step that takes them.
    fn step(&mut self, mailbox: &[u8]) -> Stepped {
        let mut snap = match Snapshot::from_mailbox(mailbox) {
            Ok(snap) => snap,
            Err(e) => return Stepped::BadMailbox(format!("{e:#}")),
        };
        snap.mons = std::mem::take(&mut self.mons);
        let request = match &mut self.battle {
            Some(Side::Host(h)) => h.step(&snap),
            Some(Side::Guest(g)) => g.step(&snap),
            None => None,
        };
        match request {
            Some(request) => Stepped::Request(request),
            None => {
                self.mons = snap.mons;
                Stepped::Nothing
            }
        }
    }

    /// Pick four: hands the screen's picks to the battle and keeps what it said about them.
    fn hand_in_picks(&mut self, frame: u32) {
        let Some(picks) = self.pending_picks.take() else { return };
        let places: Vec<usize> = picks.iter().map(|&p| usize::from(p)).collect();
        let taken = match &mut self.battle {
            Some(Side::Host(h)) => h.set_team_preview(&places),
            Some(Side::Guest(g)) => g.set_team_preview(&places),
            None => return,
        };
        // (the note's own quotes would break its JSON: the error's become ')
        let error = taken.as_ref().err().map_or_default(|e| format!("{e:#}").replace('"', "'"));
        let listed: Vec<String> = picks.iter().map(u8::to_string).collect();
        let said = if taken.is_ok() { " taken".to_owned() } else { format!(" refused: {error}") };
        // (a line shaped like the Host's notes, though not built as JSON: tools read these lines)
        self.notes
            .push(format!("[engine f={frame}] [\"team preview screen: picks {}{said}\"]", listed.join(" ")));
        self.preview.last_send = i32::from(taken.is_ok());
        self.preview.error = error;
    }

    /// Keeps the screen's copy of the team preview up to date. Our nicknames come from the
    /// clients' PokeCon party of our client, still in party order at the first wait (the arrange
    /// comes after the picks). The Guest of a VS battle has the same screen (its own team as ours).
    fn refresh_preview(&mut self, mem: &impl GameMemory) {
        let preview: Option<TeamPreview> = match &self.battle {
            Some(Side::Host(h)) => h.team_preview(),
            Some(Side::Guest(g)) => g.team_preview(),
            None => None,
        };
        let Some(tp) = preview else {
            self.preview.status = 0;
            return;
        };
        if !tp.waiting {
            // (a Host's preview stays, as "the picks are in", until the set-up's answers)
            self.preview.status = 2;
            return;
        }
        if self.preview.status != 1 {
            // the screen comes up: the teams, once
            let shown = |m: &crate::host::PreviewMon| PreviewMon {
                species: u32::from(m.species),
                form: u32::from(m.form),
                level: u32::from(m.level),
                gender: u32::from(m.gender),
                item: u32::from(m.item),
                hp: u32::from(m.hp),
                max_hp: u32::from(m.max_hp),
                nick: [0; 11],
            };
            // (a place past the team's end: all 0, as the C interface's zeroed struct was)
            let empty = PreviewMon { gender: 0, ..PreviewMon::default() };
            let p = &mut self.preview;
            p.pick = tp.pick as u32;
            p.our_count = tp.ours.len().min(6) as u32;
            p.their_count = tp.theirs.len().min(6) as u32;
            for i in 0..6 {
                p.ours[i] = tp.ours.get(i).map_or(empty, shown);
                p.theirs[i] = tp.theirs.get(i).map_or(empty, shown);
            }
            let main = u32_at(mem, self.mailbox + OFF_MAIN_MODULE as u32);
            let client = u32::from(u8_at(mem, main + MAIN_MY_CLIENT));
            let party = main + MAIN_POKE_CON + POKE_CON_PARTIES + POKE_CON_PARTY_SIZE * (client & 3);
            let count = u32::from(u8_at(mem, party + PARTY_COUNT));
            for i in 0..count.min(p.our_count) {
                let battle_mon = u32_at(mem, party + 4 * i);
                let record = if battle_mon == 0 { 0 } else { u32_at(mem, battle_mon + BATTLE_MON_PARTY) };
                if !record_in_ram(record) {
                    continue;
                }
                let ours = &mut p.ours[i as usize];
                if u32_at(mem, battle_mon + BATTLE_MON_SPECIES) & 0xFFFF != ours.species {
                    continue; // (not the same order: no names)
                }
                let Some(mon) = read_record(mem, record, true).filter(|m| m.is_some() && m.nicknamed) else {
                    continue;
                };
                // (up to 10 text units, 0-ended)
                for (slot, unit) in ours.nick.iter_mut().zip(mon.nickname.iter().take(10)) {
                    *slot = *unit;
                }
            }
        }
        self.preview.status = 1;
    }

    /// Engine 11: the game's view of the Pokémon on the field (species, HP as the game's battle
    /// has them) for the battle record, so a report shows where the game and the engine disagree.
    /// Each client's PokeCon party: its first members are the ones out (one place per client in a
    /// multi / together battle, else the rule's).
    fn note_view(&mut self, mem: &impl GameMemory) {
        let mailbox = self.mailbox;
        let main = u32_at(mem, mailbox + OFF_MAIN_MODULE as u32);
        let setup = u32_at(mem, mailbox + OFF_SETUP as u32);
        if !in_ram(main) || !in_ram(setup) {
            return;
        }
        let mask = u32_at(mem, mailbox + OFF_CLIENT_MASK as u32);
        let clients = (mask & 0xF).count_ones();
        let places = if clients > 2 { 1 } else { (u32_at(mem, setup + SETUP_RULE).wrapping_add(1)).min(3) };
        let mut entries: Vec<[u32; 5]> = Vec::new();
        for client in 0..4u32 {
            if mask & (1 << client) == 0 {
                continue;
            }
            let party = main + MAIN_POKE_CON + POKE_CON_PARTIES + POKE_CON_PARTY_SIZE * client;
            let count = u32::from(u8_at(mem, party + PARTY_COUNT));
            for i in 0..count.min(places) {
                let battle_mon = u32_at(mem, party + 4 * i);
                if !in_ram(battle_mon) {
                    continue;
                }
                let word = u32_at(mem, battle_mon + BATTLE_MON_SPECIES); // species, then max HP
                let hp = u32_at(mem, battle_mon + BATTLE_MON_HP) & 0xFFFF;
                entries.push([client, i, word & 0xFFFF, hp, word >> 16]);
            }
        }
        if let Some(Side::Host(h)) = &mut self.battle {
            // (the record keeps at most 64 of them)
            entries.truncate(64);
            h.note_view(&entries);
        }
    }

    /// The records the battle wants changed in Game memory, each handed out once.
    fn take_record_writes(&mut self) -> Vec<RecordWrite> {
        match &mut self.battle {
            Some(Side::Host(h)) => {
                let mut writes: Vec<RecordWrite> = h
                    .take_affix_writes()
                    .into_iter()
                    .map(|(pid, a)| RecordWrite { pid, affixes: Some(a), set: None })
                    .collect();
                // a dungeon's patch Pokémon's hand set (2026-12-02): beside the affixes, or alone
                for (pid, set) in h.take_set_writes() {
                    match writes.iter_mut().find(|w| w.pid == pid) {
                        Some(w) => w.set = Some(set),
                        None => writes.push(RecordWrite { pid, affixes: None, set: Some(set) }),
                    }
                }
                writes
            }
            // (coop protocol 17: the Host's rolls, so our game keeps them if it catches the Pokémon)
            Some(Side::Guest(g)) => g
                .take_affix_writes()
                .into_iter()
                .map(|(pid, a)| RecordWrite { pid, affixes: Some(a), set: None })
                .collect(),
            None => Vec::new(),
        }
    }

    /// Engine 9 (docs/BATTLE_ENGINE.md "Engine 9: affixes"): a wild Pokémon's rolled rarity and
    /// affixes go into every copy of its record in main RAM (the battle set-up's party, the
    /// server's and the clients' copies), found by its PID at every 4th byte and checked by the
    /// record's checksum. The game builds a caught Pokémon from those copies, so it keeps them.
    fn write_records(&mut self, mem: &mut impl GameMemoryWrite, writes: Vec<RecordWrite>, frame: u32) {
        if writes.is_empty() {
            return;
        }
        let mut ram = game::all(mem);
        for w in writes {
            let pid = w.pid.to_le_bytes();
            let mut written = 0;
            let mut off = 0;
            while off + BOX_SIZE <= ram.len() {
                if ram[off..off + 4] == pid {
                    // (on a copy: both changes or nothing)
                    let mut record = ram[off..off + BOX_SIZE].to_vec();
                    let affixes_ok = w
                        .affixes
                        .as_ref()
                        .is_none_or(|a| set_affixes_in_record(&mut record, w.pid, a).is_ok());
                    let patched = affixes_ok
                        && w.set
                            .as_ref()
                            .is_none_or(|s| set_wild_set_in_record(&mut record, w.pid, s).is_ok());
                    if patched {
                        ram[off..off + BOX_SIZE].copy_from_slice(&record);
                        game::write(mem, MAIN_RAM + off as u32, &record);
                        written += 1;
                    }
                }
                off += 4;
            }
            let mut entry = serde_json::json!({ "pid": w.pid });
            if let Some(a) = &w.affixes {
                entry["affixes"] = serde_json::json!(a);
            }
            if let Some(s) = &w.set {
                entry["set"] = serde_json::json!(s);
            }
            self.notes.push(format!(
                "[engine f={frame}] record write {entry} written into {written} copies of PID {:08x}",
                w.pid
            ));
        }
    }
}

/// Relay request 3: take `count` of `item` out of the bag (`count` with the give bit: put them in).
fn write_item_request(mem: &mut impl GameMemoryWrite, mailbox: u32, item: u16, count: u32, wait_seq: u32) {
    write_u32(mem, mailbox + OFF_REQUEST as u32, REQUEST_TAKE_ITEM);
    write_u32(mem, mailbox + OFF_CMD as u32, u32::from(item));
    write_u32(mem, mailbox + OFF_SIZE as u32, count);
    write_u32(mem, mailbox + OFF_SEND_MASK as u32, 0);
    write_u32(mem, mailbox + OFF_HOST_SEQ as u32, wait_seq);
}
