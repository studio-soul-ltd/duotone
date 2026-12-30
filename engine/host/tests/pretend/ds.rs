//! The DS round a Pretend game: **Game memory** with the Battle link's things in it, and the
//! relay's own steps.
//!
//! [`Ds`] holds 4 MB of main RAM laid out as the game's (the battle code's marker, the server
//! command format table, the relay's mailbox `IRONENGN`, the battle's main module with the
//! clients' PokeCon, the set-up, each `BattleMon` and its party record) and plays the relay
//! (`src/code/engine/relay.cpp`) round a set of [`Clients`]: it asks "is an engine attached?" and
//! waits 16 frames, then at each wait acts on the request once `hostSeq` equals `waitSeq`.
//! A test drives it one frame at a time with [`Ds::frame`], which is all the app does for a
//! [`Link`]: memory to read and write, and one call a frame with the time ([`Ds::now_ms`], which
//! the test may move as it likes).

use duo_engine_host::host::{EndMon, EndReward, Request, Snapshot};
use duo_engine_host::link::game::*;
use duo_engine_host::link::{EngineState, FrameInput, Link, Mode};
use duo_engine_host::mailbox::*;
use duo_engine_host::scq;
use duo_reader::memory::{GameMemory, GameMemoryWrite, MAIN_RAM, MAIN_RAM_SIZE, Ram, RamMut};

/// The relay and the battle clients inside a [`Ds`].
pub trait Clients {
    /// What the relay publishes now (state, wait number, answers, the clients' Pokémon).
    fn snapshot(&self) -> Snapshot;
    /// The relay carries out a request (never a detach: see [`Ds::phase`]).
    fn carry_out(&mut self, request: Request);
    /// One frame passes.
    fn tick(&mut self) {}
}

impl Clients for super::solo::Game {
    fn snapshot(&self) -> Snapshot {
        super::solo::Game::snapshot(self)
    }

    fn carry_out(&mut self, request: Request) {
        self.relay_error = 0; // (each request is answered on its own)
        match request {
            Request::Send { cmd, data, .. } => self.play(cmd, &data),
            Request::End { result, flags, caught_pos, mons, rewards } => {
                self.rewards = rewards;
                self.end = Some((flags, caught_pos));
                self.ended = Some((result, mons));
            }
            // the relay takes it out of the bag (or puts it in) and waits again: the same answers
            Request::TakeItem { item, count } => {
                self.taken.push((item, count));
                self.wait_seq += 1;
            }
            Request::GiveItem { item, count } => {
                self.give(item, count);
            }
            Request::Detach { .. } => unreachable!("a detach isn't a request the relay carries out"),
        }
    }
}

impl Clients for super::pair::Game {
    fn snapshot(&self) -> Snapshot {
        super::pair::Game::snapshot(self)
    }

    fn carry_out(&mut self, request: Request) {
        self.apply(request);
    }

    fn tick(&mut self) {
        super::pair::Game::tick(self);
    }
}

/// Where the battle is, as the relay sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// No battle: the battle code isn't loaded.
    Map,
    /// The relay asks whether an engine is attached (up to 16 frames).
    Ask,
    /// An engine is attached: the relay waits for requests.
    Relayed,
    /// The end request was carried out: the game's closing (the last message waits for A).
    Ending,
    /// The game's own battle code runs this battle (answered "no", nobody answered, or the
    /// engine left before anything reached the clients).
    GameRules,
    /// The engine left in the middle: the relay ended the battle as "ran away" itself.
    Abandoned,
}

/// The frames the relay waits for an answer to its Ask (relay.cpp `AskFrames`).
pub const ASK_FRAMES: u32 = 16;

// where this DS keeps things (any free places in main RAM)
pub const MAILBOX: u32 = 0x0225_0000;
pub const MAIN_MODULE: u32 = 0x0226_0000;
pub const SETUP: u32 = 0x0227_0000;
pub const TRAINER_SETUP: u32 = 0x0227_1000;
pub const ALLY_TRAINER_SETUP: u32 = 0x0227_1800;
pub const BAG: u32 = 0x0227_2000;
pub const DATA: u32 = 0x0228_0000;
/// The player's battle client: only its copy of the server command queue is used.
pub const CLIENT: u32 = 0x022F_0000;
/// ... and its copy of the server command queue (the client points at it).
pub const CLIENT_QUEUE_COPY: u32 = 0x022F_8000;
pub const BATTLE_MONS: u32 = 0x0230_0000;
pub const RECORDS: u32 = 0x0231_0000;
/// A second copy of every party record (the game keeps several: the set-up's party, the
/// server's and the clients'), so "into every copy" has more than one to find.
pub const RECORD_COPIES: u32 = 0x0232_0000;

/// One DS: its memory, its relay and its battle clients.
pub struct Ds<C: Clients> {
    pub ram: Vec<u8>,
    pub clients: C,
    pub phase: Phase,
    /// The test's clock: [`Ds::frame`] hands it to the link and then adds [`Ds::frame_ms`].
    pub now_ms: u64,
    pub frame_ms: u64,
    pub frame_no: u32,
    /// The mailbox's address (a test may move it between battles).
    pub mailbox: u32,
    /// The relay's version (6 = today's).
    pub version: u32,
    /// The battle's set-up: its type (0 wild, 1 trainer), rule (0 single, 1 double, 2 triple) the
    /// foe's trainer id and our ally's.
    pub battle_type: u32,
    pub rule: u32,
    pub trainer: Option<u32>,
    pub ally: Option<u32>,
    /// The player's client number.
    pub my_client: u8,
    /// Every write the link made, in order: (address, bytes).
    pub writes: Vec<(u32, Vec<u8>)>,
    /// Every request the relay carried out, in order.
    pub requests: Vec<Request>,
    /// Commands that reached the clients (the mailbox's `sent`).
    sent: u32,
    last_cmd: u32,
    asked_frames: u32,
    stamp: u32,
    /// The Pokémon bytes last put in memory per place (rewritten only when the clients' change,
    /// so what the link wrote into a record stays).
    shown: Vec<Vec<u8>>,
}

impl<C: Clients> GameMemory for Ds<C> {
    fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        Ram(&self.ram).read(addr, out)
    }
}

impl<C: Clients> GameMemoryWrite for Ds<C> {
    fn write(&mut self, addr: u32, bytes: &[u8]) -> bool {
        let done = RamMut(&mut self.ram).write(addr, bytes);
        if done {
            self.writes.push((addr, bytes.to_vec()));
        }
        done
    }
}

impl<C: Clients> Ds<C> {
    /// A DS on the map (no battle yet), with the game's own format table in memory.
    pub fn new(clients: C, battle_type: u32, rule: u32) -> Self {
        let mut ds = Ds {
            ram: vec![0u8; MAIN_RAM_SIZE as usize],
            clients,
            phase: Phase::Map,
            now_ms: 1_000,
            frame_ms: 16,
            frame_no: 0,
            mailbox: MAILBOX,
            version: VERSION,
            battle_type,
            rule,
            trainer: None,
            ally: None,
            my_client: 0,
            writes: Vec::new(),
            requests: Vec::new(),
            sent: 0,
            last_cmd: 0,
            asked_frames: 0,
            stamp: 0x100,
            shown: Vec::new(),
        };
        ds.poke(FORMAT_TABLE, &scq::FORMAT_OF);
        ds
    }

    // --- the game's own writes (not logged: `writes` is the link's) -------------------------

    pub fn poke(&mut self, addr: u32, bytes: &[u8]) {
        assert!(RamMut(&mut self.ram).write(addr, bytes), "{addr:#x} is in main RAM");
    }

    pub fn poke32(&mut self, addr: u32, value: u32) {
        self.poke(addr, &value.to_le_bytes());
    }

    pub fn peek32(&self, addr: u32) -> u32 {
        Ram(&self.ram).u32_at(addr).expect("in main RAM")
    }

    /// A field of the mailbox.
    pub fn box32(&self, off: usize) -> u32 {
        self.peek32(self.mailbox + off as u32)
    }

    fn set_box32(&mut self, off: usize, value: u32) {
        self.poke32(self.mailbox + off as u32, value);
    }

    /// The link's writes into the mailbox since `from` (an index into [`Ds::writes`]), as
    /// (offset, value) for the 4-byte ones.
    pub fn box_writes(&self, from: usize) -> Vec<(usize, u32)> {
        self.writes[from..]
            .iter()
            .filter(|(addr, bytes)| {
                bytes.len() == 4 && (self.mailbox..self.mailbox + SIZE as u32).contains(addr)
            })
            .map(|(addr, bytes)| {
                ((addr - self.mailbox) as usize, u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            })
            .collect()
    }

    // --- the game's side ----------------------------------------------------------------------

    /// A battle begins: the battle code loads and the relay asks (relay.cpp `ask`).
    pub fn start_battle(&mut self) {
        self.stamp += 2;
        self.sent = 0;
        self.last_cmd = 0;
        self.asked_frames = 0;
        self.shown.clear();
        self.poke32(BATTLE_CODE_ADDR, BATTLE_CODE_BYTES);
        // the set-up and the main module
        self.poke32(SETUP + SETUP_TYPE, self.battle_type);
        self.poke32(SETUP + SETUP_RULE, self.rule);
        for (at, own, id) in [
            (SETUP_FOE_TRAINER, TRAINER_SETUP, self.trainer),
            (SETUP_ALLY_TRAINER, ALLY_TRAINER_SETUP, self.ally),
        ] {
            self.poke32(SETUP + at, if id.is_some() { own } else { 0 });
            self.poke32(own, id.unwrap_or(0));
        }
        self.poke32(SETUP + SETUP_BAG, BAG);
        self.poke32(MAIN_MODULE + MAIN_SETUP, SETUP);
        self.poke(MAIN_MODULE + MAIN_MY_CLIENT, &[self.my_client]);
        self.poke32(MAIN_MODULE + MAIN_CLIENTS + 4 * u32::from(self.my_client), CLIENT);
        self.client_queue(0, 0);
        // the mailbox: everything is there before the state says Ask
        let mailbox = self.mailbox;
        self.poke(mailbox, &vec![0u8; SIZE]);
        self.poke(mailbox, MAGIC);
        self.set_box32(OFF_VERSION, self.version);
        self.set_box32(OFF_SELF, mailbox);
        self.set_box32(OFF_MAIN_MODULE, MAIN_MODULE);
        self.set_box32(OFF_SETUP, SETUP);
        self.set_box32(OFF_DATA_ADDR, DATA);
        self.set_box32(OFF_BATTLE, self.stamp | 1);
        self.publish();
        self.set_box32(OFF_STATE, STATE_ASK);
        self.phase = Phase::Ask;
    }

    /// The client has read `read` of a queue of `size` bytes.
    pub fn client_queue(&mut self, size: u32, read: u32) {
        self.poke32(CLIENT + CLIENT_QUEUE, CLIENT_QUEUE_COPY);
        self.poke32(CLIENT_QUEUE_COPY, size);
        self.poke32(CLIENT_QUEUE_COPY + 4, read);
    }

    /// The battle's closing is over: back on the map (the battle code unloads; the mailbox's
    /// bytes stay where they were, as the game leaves them).
    pub fn leave_battle(&mut self) {
        self.poke32(BATTLE_CODE_ADDR, 0);
        self.phase = Phase::Map;
    }

    /// What the relay publishes: the clients' answers and numbers into the mailbox, their
    /// Pokémon into the PokeCon.
    fn publish(&mut self) {
        let snap = self.clients.snapshot();
        self.set_box32(OFF_WAIT_SEQ, if self.phase == Phase::Relayed { snap.wait_seq } else { 0 });
        self.set_box32(OFF_LAST_CMD, self.last_cmd);
        self.set_box32(OFF_ERROR, snap.error);
        self.set_box32(OFF_CLIENT_MASK, snap.client_mask);
        self.set_box32(OFF_DATA_MAX, snap.data_max);
        self.set_box32(OFF_SENT, self.sent);
        if self.phase == Phase::Relayed {
            self.set_box32(OFF_STATE, snap.state);
        }
        let mut cap = snap.level_cap & 0xFF;
        for (on, bit) in [
            (snap.no_key_stone, LEVEL_CAP_NO_KEY_STONE),
            (snap.affixes_off, LEVEL_CAP_NO_AFFIXES),
            (snap.pick_four_off, LEVEL_CAP_NO_PICK_FOUR),
            (snap.level_cap_off, LEVEL_CAP_NO_CAP),
            (snap.strong_wild, LEVEL_CAP_STRONG_WILD),
        ] {
            if on {
                cap |= bit;
            }
        }
        if let Some(zone) = snap.zone {
            cap |= LEVEL_CAP_ZONE | u32::from(zone) << LEVEL_CAP_ZONE_SHIFT;
        }
        if let Some(badges) = snap.badges {
            cap |= LEVEL_CAP_BADGES | u32::from(badges.min(8)) << LEVEL_CAP_BADGES_SHIFT;
        }
        self.set_box32(OFF_LEVEL_CAP, cap);
        // version 6: the party tier (bit 7 = written)
        if self.version >= 6 {
            let tier = snap.party_tier.map_or(0, |t| PARTY_TIER_KNOWN as u8 | t as u8);
            self.poke(self.mailbox + OFF_PARTY_TIER as u32, &[tier]);
        }
        for (client, answer) in snap.answers.iter().enumerate() {
            let at = self.mailbox + (OFF_ANSWERS + client * engine_answer::SIZE) as u32;
            let mut raw = [0u8; engine_answer::RAW_COUNT];
            raw[..answer.data.len()].copy_from_slice(&answer.data);
            self.poke(at + engine_answer::OFF_SIZE as u32, &(answer.data.len() as u16).to_le_bytes());
            self.poke(at + engine_answer::OFF_ANSWERED as u32, &[u8::from(answer.answered)]);
            self.poke(at + engine_answer::OFF_RAW as u32, &raw);
        }
        // each client's party in the PokeCon: six BattleMon*, then the count
        self.shown.resize(24, Vec::new());
        for (client, mons) in snap.mons.iter().enumerate() {
            let party = MAIN_MODULE + MAIN_POKE_CON + POKE_CON_PARTIES + POKE_CON_PARTY_SIZE * client as u32;
            for (i, mon) in mons.iter().enumerate().take(6) {
                let place = client * 6 + i;
                let battle_mon = BATTLE_MONS + 0x400 * place as u32;
                let record = RECORDS + 0x100 * place as u32;
                let mut both = mon.battle_mon.clone();
                both.extend(&mon.party);
                if self.shown[place] != both {
                    self.poke(battle_mon, &mon.battle_mon);
                    self.poke32(battle_mon + BATTLE_MON_PARTY, if mon.party.is_empty() { 0 } else { record });
                    self.poke(record, &mon.party);
                    self.poke(RECORD_COPIES + 0x100 * place as u32, &mon.party);
                    self.shown[place] = both;
                }
                self.poke32(party + 4 * i as u32, battle_mon);
            }
            self.poke(party + PARTY_COUNT, &[mons.len().min(6) as u8]);
        }
    }

    /// The request in the mailbox, as the relay reads it once `hostSeq` equals `waitSeq`.
    fn read_request(&self) -> Request {
        let u = |off: usize| self.box32(off);
        match u(OFF_REQUEST) {
            REQUEST_END => {
                let mons = (0..u(OFF_MON_COUNT) as usize)
                    .map(|k| {
                        let at =
                            self.mailbox as usize - MAIN_RAM as usize + OFF_MONS + k * engine_end_mon::SIZE;
                        let b = &self.ram[at..at + engine_end_mon::SIZE];
                        EndMon {
                            id: b[0],
                            flags: b[1],
                            hp: u16::from_le_bytes([b[2], b[3]]),
                            exp: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
                            item: u16::from_le_bytes([b[8], b[9]]),
                            pp: [b[10], b[11], b[12], b[13]],
                            form: b[14],
                        }
                    })
                    .collect();
                let rewards = (0..u(OFF_REWARD_COUNT) as usize)
                    .map(|k| {
                        let at = self.mailbox as usize - MAIN_RAM as usize
                            + OFF_REWARDS
                            + k * engine_end_reward::SIZE;
                        let b = &self.ram[at..at + engine_end_reward::SIZE];
                        EndReward {
                            id: b[0],
                            flags: b[1],
                            evs: [b[2], b[3], b[4], b[5], b[6], b[7]],
                            banked: u32::from_le_bytes([b[8], b[9], b[10], b[11]]),
                        }
                    })
                    .collect();
                Request::End {
                    result: u(OFF_RESULT),
                    flags: u(OFF_END_FLAGS),
                    caught_pos: u(OFF_CAUGHT_POS),
                    mons,
                    rewards,
                }
            }
            REQUEST_TAKE_ITEM => {
                let (item, size) = (u(OFF_CMD) as u16, u(OFF_SIZE));
                if size & TAKE_ITEM_GIVE != 0 {
                    assert!(size & TAKE_ITEM_CHECK != 0, "the Link asks to be told when the bag is full");
                    Request::GiveItem { item, count: size & 0xFF }
                } else {
                    Request::TakeItem { item, count: size }
                }
            }
            REQUEST_SEND => {
                let at = (u(OFF_DATA_ADDR) - MAIN_RAM) as usize;
                let size = u(OFF_SIZE) as usize;
                assert!(size <= u(OFF_DATA_MAX) as usize, "the data fits the relay's queue");
                Request::Send {
                    cmd: u(OFF_CMD),
                    data: self.ram[at..at + size].to_vec(),
                    mask: u(OFF_SEND_MASK),
                }
            }
            other => panic!("request {other} isn't one the relay knows"),
        }
    }

    /// The relay's own step, after the app's frame: it acts on what the link wrote.
    fn relay(&mut self) {
        match self.phase {
            Phase::Ask => {
                self.asked_frames += 1;
                match self.box32(OFF_ATTACH) {
                    ATTACH_YES => {
                        // an engine is attached: the first wait
                        self.phase = Phase::Relayed;
                        self.publish();
                    }
                    0 if self.asked_frames < ASK_FRAMES => {}
                    _ => self.games_own(),
                }
            }
            Phase::Relayed => {
                let snap = self.clients.snapshot();
                if snap.state != STATE_WAIT_HOST {
                    return; // (the clients are still busy with the last command)
                }
                if self.box32(OFF_ATTACH) != ATTACH_YES {
                    // nothing has reached the clients yet: the game's own server can still run
                    // this battle; otherwise nobody lost, so it ends as "ran away"
                    if self.sent == 0 {
                        self.games_own();
                    } else {
                        self.set_box32(OFF_STATE, STATE_ENDING);
                        self.phase = Phase::Abandoned;
                    }
                    return;
                }
                if self.box32(OFF_HOST_SEQ) != snap.wait_seq {
                    return;
                }
                let request = self.read_request();
                self.requests.push(request.clone());
                match &request {
                    Request::End { .. } => {
                        self.set_box32(OFF_STATE, STATE_ENDING);
                        self.phase = Phase::Ending;
                    }
                    // (the arrange and the level-50 numbers never reach the clients)
                    Request::Send { cmd, .. } if *cmd != ARRANGE_CMD && *cmd != MONS_CMD => {
                        self.sent += 1;
                        self.last_cmd = *cmd;
                    }
                    _ => {}
                }
                self.clients.carry_out(request);
            }
            _ => {}
        }
    }

    fn games_own(&mut self) {
        self.set_box32(OFF_STATE, STATE_IDLE);
        self.phase = Phase::GameRules;
    }

    /// One frame: the game's (the relay publishes), the app's ([`Link::frame`] with this DS as
    /// its Game memory), then the relay acts. Returns what the link's frame returned.
    pub fn frame<'e>(&mut self, link: &mut Link<'e>, engine: EngineState<'e>, mode: Mode) -> u32 {
        self.before_link();
        let input = FrameInput { now_ms: self.now_ms, frame: self.frame_no, mode, engine };
        let found = link.frame(self, &input);
        self.after_link();
        found
    }

    /// The first half of a frame, before the app's turn (for a test that calls the link some
    /// other way: the C interface's tests).
    pub fn before_link(&mut self) {
        self.clients.tick();
        if self.phase == Phase::Relayed {
            self.publish();
        }
    }

    /// The second half of a frame, after the app's turn: the relay acts and the clock moves on.
    pub fn after_link(&mut self) {
        self.relay();
        self.now_ms += self.frame_ms;
        self.frame_no += 1;
    }

    /// Frames until `done` says so (at most `limit`): how many it took.
    pub fn frames_until<'e>(
        &mut self,
        link: &mut Link<'e>,
        engine: EngineState<'e>,
        limit: usize,
        mut done: impl FnMut(&Self, &Link<'e>) -> bool,
    ) -> usize {
        for n in 0..limit {
            if done(self, link) {
                return n;
            }
            self.frame(link, engine, Mode::Engine);
        }
        panic!("not within {limit} frames (phase {:?})\n{}", self.phase, link.take_notes().join("\n"));
    }
}
