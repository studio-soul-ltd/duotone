//! # coop-client: a game's connection to the relay
//!
//! ```no_run
//! use coop_client::Client;
//! use coop_protocol::{Facing, Gait, PlayerState};
//!
//! let client = Client::connect("127.0.0.1:7777", "Nate")?;
//! client.send_state(&PlayerState { zone: 427, x: 36, z: 716, height: 0,
//!                                  facing: Facing::Down, gait: Gait::Standing, model: 231 })?;
//! for peer in client.peers() {
//!     println!("{} is at {:?}", peer.name, peer.state);
//! }
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! ## Two threads
//!
//! The emulator runs one frame every 1/60 s and must never wait for the network. So:
//! - **sending** happens on the caller's thread: a small write into the socket's buffer, which
//!   returns at once;
//! - **receiving** happens on a background thread started by [`Client::connect`], which waits
//!   for messages and stores the latest state of every other player in shared memory.
//!   [`Client::peers`] just copies that out, without waiting for the network.
//!
//! ## Smooth steps
//!
//! Other players' positions don't go straight to [`Client::peers`]: they wait in a [`Playout`]
//! (see `playout.rs`) and come out at the pace they were taken, a little later. Call
//! [`Client::play_states`] about once per game frame to move them along.
//!
//! The emulator (C++) uses this through the C functions in [`ffi`].

pub mod dungeon;
pub mod ffi;
pub mod follower;
pub mod lan;
pub mod news;
pub mod outfits;
mod playout;
pub mod run;
pub mod speed;
pub mod together;

pub use playout::Playout;
pub use together::{together_route, TogetherRoute};

use coop_protocol::{
    from_hex, outfits_from_text, outfits_to_text, read_message, to_hex, why_refused, write_message,
    BattleKind, Follower, Learning, Lesson, Message, PlayerState, RoomRequest, RoomSettings, RoomWord,
    RunSync, HEARTBEAT, MAX_PARTY, PARTY_POKEMON_BYTES, PROTOCOL_VERSION, RESUME_GRACE, SILENCE_TIMEOUT,
};
use std::collections::{HashMap, VecDeque};
use std::io::{self, BufReader};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How long to wait for the relay to answer before giving up.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long one write to the relay may take: a stalled network makes a send fail instead of
/// freezing the game that called it.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(2);

/// Another player in the game.
#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub id: u8,
    pub name: String,
    /// Where the game should show them now (their steps come out of a [`Playout`] at the pace
    /// they were taken), or `None` until their first state arrives.
    pub state: Option<PlayerState>,
    /// Their party (each Pokemon's 220 bytes), empty until it arrives.
    pub party: Vec<Vec<u8>>,
    /// True while their game can't join a battle together (in a battle, a menu...); false until
    /// they say otherwise.
    pub busy: bool,
    /// True when their game has battles on the battle engine turned on (protocol 15's `engine`);
    /// false until they say so.
    pub engine: bool,
    /// True once their game has said whether it has the engine (any `engine` message), so
    /// "not said yet" (they've just joined) isn't mistaken for "no engine" (see `together.rs`).
    pub engine_said: bool,
    /// True when their game takes battle panel numbers from the Host's engine (protocol 16's
    /// `engine` `panel`); a protocol 15 game never says so.
    pub engine_panel: bool,
    /// True when their game takes the Host's affix view and wild rolls (protocol 17's `engine`
    /// `affixes`); a protocol 15 / 16 game never says so.
    pub engine_affixes: bool,
    /// Protocol 22: their level cap now (1-100, 100 = none) and their "level cap off" setting,
    /// from their latest `engine`; 0 = not said (a v19-21 game, an older ROM, or not known yet).
    /// A battle together's host syncs the guest's Pokemon above it (docs/COOP.md "The partner's
    /// level cap").
    pub level_cap: u8,
    pub level_cap_off: bool,
    /// Protocol 20: their own Pokemon has a move offer up in a battle together (they're choosing
    /// which move to forget), from their latest `busy`; `None` = not choosing (or a v19 game).
    pub learning: Option<Learning>,
    /// Protocol 21: the tutorial they are in (Pick four's question and tutorial), from their
    /// latest `busy`; `None` = none (or a v19 / v20 game).
    pub lesson: Option<Lesson>,
}

/// One piece of a battle on the Host's battle engine, from another player (protocol 15's
/// `engine_battle`): `body` is the engine's own JSON text, for `duo_link_receive`
/// (engine/host/src/wire.rs).
#[derive(Debug, Clone, PartialEq)]
pub struct EngineMessage {
    pub from: u8,
    pub battle: u32,
    pub body: String,
}

/// A VS battle question or answer from another player (protocol 15's `vs_ask` / `vs_answer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VsMessage {
    pub from: u8,
    pub battle: u32,
    /// `vs_ask`: every Pokemon at level 50. `vs_answer`: accepted.
    pub yes: bool,
}

/// A chat message from another player.
#[derive(Debug, Clone, PartialEq)]
pub struct Chat {
    pub from: u8,
    /// Their name when it arrived (empty if we didn't know them yet).
    pub name: String,
    pub text: String,
}

/// What the background thread knows, shared with the caller.
#[derive(Debug, Default)]
struct Shared {
    peers: Vec<Peer>,
    /// Chats not yet picked up with `take_chats`, oldest first.
    ///
    /// Rust note: a `VecDeque` is a queue: cheap to add at the back and remove at the front.
    chats: VecDeque<Chat>,
    /// The latest battle start from another player, not yet taken.
    battle_start: Option<BattleStart>,
    /// The number of our battle together the other player just declined, not yet taken.
    battle_decline: Option<u32>,
    /// Pieces of battles on the engine, oldest first. Unlike chats they stay in order and nothing
    /// is dropped (the battle on both games depends on every piece) unless nobody takes them for a
    /// very long time: see `MAX_WAITING_ENGINE`.
    engine: VecDeque<EngineMessage>,
    /// The latest VS question / answer not yet taken.
    vs_ask: Option<VsMessage>,
    vs_answer: Option<VsMessage>,
    /// False once the connection is gone (the relay stopped, the network dropped...).
    connected: bool,
    /// The room's settings, once the host has sent them (the host's own game keeps what it sent).
    settings: Option<RoomSettings>,
    /// Why the room closed, if the relay told us.
    closed: Option<String>,
    /// True while our connection has dropped and we're trying to get our place back.
    reconnecting: bool,
    /// Other players whose connection dropped and whose place the relay keeps for a while
    /// (number, name): they may come back.
    away: Vec<(u8, String)>,
    /// How many times the relay said someone is here ([`Client::arrivals`]).
    arrivals: u32,
    /// Each other player's steps waiting for their turn, by player number.
    ///
    /// Rust note: a `HashMap` finds a value by its key; `entry(k).or_default()` gives the value
    /// for `k`, making an empty one first if there's none.
    playouts: HashMap<u8, Playout>,
    /// When the heartbeat sent the ping not yet answered (the relay answers each one).
    ping_sent: Option<Instant>,
    /// The latest round trip to the relay and back, in ms (`None` until the first answer).
    rtt_ms: Option<u32>,
    /// One player per dungeon (protocol 18, `dungeon.rs`): our claim and everyone else's.
    gate: dungeon::Gate,
    /// One dungeon run for two players (`run.rs`): our run and the partner's.
    run: run::SharedRun,
    /// The follower Pokemon of the players (`follower.rs`): ours and the others'.
    follower: follower::SharedFollower,
    /// What the players' Pokemon wear (`outfits.rs`): ours and the others'.
    outfits: outfits::SharedOutfits,
    /// The room's fast forward (`speed.rs`).
    speed: speed::RoomSpeed,
    /// What our last `engine` message said (on, level cap, level cap off), once one was sent: it is
    /// said again when our game turns out to have dungeon runs, followers or outfits.
    engine_sent: Option<(bool, u8, bool)>,
    /// Protocol 20: our own Pokemon's move offer in a battle together, carried by every `busy` we
    /// send (`None` = not choosing).
    learning: Option<Learning>,
    /// Protocol 21: the tutorial our player is in, carried by every `busy` we send (`None` = none).
    lesson: Option<Lesson>,
}

/// A battle together (or a VS battle) that started on another player's game, on its battle
/// engine: our game joins it as the guest.
#[derive(Debug, Clone, PartialEq)]
pub struct BattleStart {
    pub from: u8,
    pub battle: u32,
    pub kind: BattleKind,
    /// The Pokemon we fight, 220 bytes each: the wild ones, or the trainer's whole team.
    pub foes: Vec<Vec<u8>>,
    /// For a trainer battle: the trainer's ID (0 otherwise).
    pub trainer: u16,
    /// A VS battle at level 50.
    pub level50: bool,
    /// Which version of our party their game built it with (0 = not said).
    pub guest_party: u32,
}

/// At most this many chats wait to be picked up; older ones are dropped.
const MAX_WAITING_CHATS: usize = 16;

/// At most this many engine pieces wait to be picked up (a game in a battle takes them every
/// frame; a battle has a few hundred at most). Past it the oldest is dropped: whoever stopped
/// reading has left the battle anyway.
const MAX_WAITING_ENGINE: usize = 4096;

/// A live connection to the relay. Dropping it hangs up.
pub struct Client {
    player_id: u8,
    /// The room's code, and whether we created it (the host decides its settings).
    room: String,
    host: bool,
    /// Our handle for writing. A `Mutex` because `send_state` takes `&self` and could be called
    /// from more than one thread (the heartbeat thread writes too), and in an `Arc` because the
    /// heartbeat thread owns it as well.
    writer: Arc<Mutex<TcpStream>>,
    shared: Arc<Mutex<Shared>>,
    /// The background reader, so `Drop` can wait for it to finish.
    ///
    /// Rust note: `JoinHandle` is the handle to a running thread; `join()` waits for it.
    /// It's in an `Option` so `Drop` can take it out (`join` consumes the handle).
    reader: Option<JoinHandle<()>>,
    /// The heartbeat thread, and our end of its "stop" channel: dropping the sender wakes it up
    /// and ends it.
    heartbeat: Option<JoinHandle<()>>,
    stop_heartbeat: Option<Sender<()>>,
    /// Set when we're leaving (`Drop`), so the reader thread doesn't try to reconnect.
    ///
    /// Rust note: an `AtomicBool` is a true/false several threads can read and set without a lock.
    stop: Arc<AtomicBool>,
    /// When we connected: our clock for stamping states and timing arrivals.
    ///
    /// Rust note: `Instant` is a moment on a clock that never jumps (unlike the time of day);
    /// `elapsed()` says how long ago it was.
    started: Instant,
    /// The last `busy` we sent: every `busy` carries our dungeon claim too (protocol 18), so a
    /// claim sent on its own repeats it.
    last_busy: AtomicBool,
}

impl Client {
    /// Connects to the relay at `address` ("host:port") as `name` and creates a room (we're its
    /// host; [`Client::room`] is the code to give a friend), waiting up to [`CONNECT_TIMEOUT`].
    ///
    /// Fails with the relay's reason if it turns us away (different version).
    pub fn connect(address: &str, name: &str) -> io::Result<Client> {
        Client::connect_to(address, name, RoomRequest::Create)
    }

    /// Like [`Client::connect`], but joins the room with this code.
    ///
    /// Fails with the relay's reason if there's no such room or it's full.
    pub fn join(address: &str, name: &str, code: &str) -> io::Result<Client> {
        Client::connect_to(address, name, RoomRequest::Join { code: code.to_string() })
    }

    fn connect_to(address: &str, name: &str, room: RoomRequest) -> io::Result<Client> {
        let opened =
            open(address, Message::Hello { version: PROTOCOL_VERSION, name: name.to_string(), room })?;
        let shared = Arc::new(Mutex::new(Shared { connected: true, ..Shared::default() }));
        let started = Instant::now();
        let writer = Arc::new(Mutex::new(opened.writer));
        let stop = Arc::new(AtomicBool::new(false));

        // The reader keeps the same BufReader: it may already hold bytes that arrived right
        // after the welcome (e.g. "peer_joined"), which a fresh reader would lose.
        let comeback = Comeback {
            address: address.to_string(),
            name: name.to_string(),
            room: opened.room.clone(),
            token: opened.token,
            host: opened.host,
            writer: Arc::clone(&writer),
            stop: Arc::clone(&stop),
        };
        let thread_shared = Arc::clone(&shared);
        let reader = opened.reader;
        let handle = thread::Builder::new()
            .name("coop-reader".into())
            .spawn(move || reader_thread(reader, thread_shared, started, comeback))?;

        // The heartbeat: a ping every HEARTBEAT, from a thread of its own so it keeps going while
        // the emulator is paused or busy.
        //
        // Rust note: `mpsc::channel()` makes a sender and a receiver for passing values between
        // threads. We never send anything: `recv_timeout` simply waits HEARTBEAT and reports
        // `Timeout`, unless the sender is dropped (in `Drop` below), which it reports at once as
        // `Disconnected`: a neat way to sleep that can be interrupted.
        let (stop_beat, stopped) = mpsc::channel::<()>();
        let beat_writer = Arc::clone(&writer);
        let beat_shared = Arc::clone(&shared);
        let heartbeat = thread::Builder::new().name("coop-heartbeat".into()).spawn(move || {
            while let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(HEARTBEAT) {
                // noted before sending, so the answer can't come back before it's noted
                beat_shared.lock().unwrap().ping_sent = Some(Instant::now());
                // A failed ping means the connection is gone: the reader notices and reconnects
                // (the new connection replaces the one in `beat_writer`), so we just carry on.
                let _ = write_message(&mut *beat_writer.lock().unwrap(), &Message::Ping);
            }
        })?;

        Ok(Client {
            player_id: opened.player_id,
            room: opened.room,
            host: opened.host,
            writer,
            shared,
            reader: Some(handle),
            heartbeat: Some(heartbeat),
            stop_heartbeat: Some(stop_beat),
            stop,
            started,
            last_busy: AtomicBool::new(false),
        })
    }

    /// The number the relay gave us (the host is 0).
    pub fn player_id(&self) -> u8 {
        self.player_id
    }

    /// The room's code.
    pub fn room(&self) -> &str {
        &self.room
    }

    /// Whether we created the room (and so decide its settings).
    pub fn is_host(&self) -> bool {
        self.host
    }

    /// The room's settings: the host's latest (ours if we're the host), or the defaults until
    /// the host has sent any.
    pub fn settings(&self) -> RoomSettings {
        self.shared.lock().unwrap().settings.unwrap_or_default()
    }

    /// Changes the room's settings (host only: the relay ignores a partner's) and tells the others.
    pub fn send_settings(&self, settings: RoomSettings) -> io::Result<()> {
        if !self.host {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "only the host changes the room's settings",
            ));
        }
        self.shared.lock().unwrap().settings = Some(settings);
        let message = Message::Settings { player_id: self.player_id, settings };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// The room's fast forward (`speed.rs`), once a frame, also in battles and menus: `on` and `fps` = what our
    /// window has or wants. A guest gets the host's, to run at. The host gets `None` (its own counts), and the
    /// others are told when it changed.
    pub fn speed_frame(&self, on: bool, fps: u16) -> Option<speed::HostSpeed> {
        let settings = self.settings();
        if !self.host {
            let fps = self.shared.lock().unwrap().speed.hosts();
            return Some(speed::HostSpeed { on: settings.fast_forward, fps });
        }
        let now = self.started.elapsed().as_millis() as u64;
        let said = self.shared.lock().unwrap().speed.say(fps, now);
        if let Some(speed) = said {
            let mut writer = self.writer.lock().unwrap();
            // a failed write is the connection going: once back, everyone hears it afresh
            let _ = write_message(&mut *writer, &RoomWord::FastForward(speed).message(self.player_id));
        }
        if settings.fast_forward != on {
            let _ = self.send_settings(RoomSettings { fast_forward: on, ..settings });
        }
        None
    }

    /// Why the room closed, if it did (the host left).
    pub fn closed_reason(&self) -> Option<String> {
        self.shared.lock().unwrap().closed.clone()
    }

    /// Sends our player's state to everyone else (through the relay), stamped with our clock.
    pub fn send_state(&self, state: &PlayerState) -> io::Result<()> {
        // At least 1: a time of 0 means "no time" to the other side. (u32 milliseconds last 49
        // days; nobody plays one session that long.)
        let time = (self.started.elapsed().as_millis() as u32).max(1);
        let message = Message::State { player_id: self.player_id, state: state.clone(), time };
        let mut writer = self.writer.lock().unwrap();
        // Rust note: `&mut *writer` turns the lock guard into a plain `&mut TcpStream`.
        write_message(&mut *writer, &message)
    }

    /// Sends a short text to everyone else (cut to `MAX_CHAT` characters by the relay).
    pub fn send_chat(&self, text: &str) -> io::Result<()> {
        let message = Message::Chat { player_id: self.player_id, text: text.to_string() };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// Sends our party: each Pokemon's 220 bytes, at most 6 (more are left out, and anything that
    /// isn't 220 bytes long is an error).
    pub fn send_party(&self, pokemon: &[Vec<u8>]) -> io::Result<()> {
        if pokemon.iter().any(|p| p.len() != PARTY_POKEMON_BYTES) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "a party Pokemon is 220 bytes"));
        }
        let pokemon = pokemon.iter().take(MAX_PARTY).map(|p| to_hex(p)).collect();
        let message = Message::Party { player_id: self.player_id, pokemon };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// Tells the other players a battle together (or a VS battle) has started here on our battle
    /// engine: the Pokemon we fight (220 bytes each: 1-2 wild ones, or a lone trainer's whole
    /// team), the trainer's ID for a trainer battle (else 0), and for a VS battle (kind `Versus`,
    /// no foes) whether it's at level 50. `guest_party`: which version of the other player's party
    /// our game built it with (0 = not said; a VS battle). Anything the kind doesn't allow is an error.
    pub fn send_battle_start(
        &self,
        battle: u32,
        kind: BattleKind,
        foes: &[Vec<u8>],
        trainer: u16,
        level50: bool,
        guest_party: u32,
    ) -> io::Result<()> {
        if !kind.start_ok(foes.len(), trainer) || foes.iter().any(|p| p.len() != PARTY_POKEMON_BYTES) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a battle start this kind allows"));
        }
        let foes = foes.iter().map(|p| to_hex(p)).collect();
        let player_id = self.player_id;
        let message = Message::BattleStart { player_id, battle, kind, foes, trainer, level50, guest_party };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// Tells the others whether battles on the battle engine are on in our game (protocol 15),
    /// and our level cap now (protocol 22: `level_cap` 1-100, 0 = not known; `level_cap_off` the
    /// new-game setting). Send it again when any of them changes.
    pub fn send_engine_on(&self, on: bool, level_cap: u8, level_cap_off: bool) -> io::Result<()> {
        let (runs, followers, outfits) = {
            let mut s = self.shared.lock().unwrap();
            s.engine_sent = Some((on, level_cap, level_cap_off));
            (s.run.active(), s.follower.active(), s.outfits.active())
        };
        // (protocol 16: our game always takes panel numbers in a shared battle; 17: and affixes)
        let message = Message::Engine {
            player_id: self.player_id,
            on,
            panel: true,
            affixes: true,
            level_cap,
            level_cap_off,
            runs,
            followers,
            outfits,
        };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// Sends one piece of battle `battle` on the engine (the engine's JSON text, at most
    /// [`coop_protocol::MAX_ENGINE_BODY`] bytes).
    pub fn send_engine(&self, battle: u32, body: &str) -> io::Result<()> {
        if body.len() > coop_protocol::MAX_ENGINE_BODY {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "engine piece too big"));
        }
        let message = Message::EngineBattle { player_id: self.player_id, battle, body: body.to_string() };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// The oldest piece of a battle on the engine not yet taken.
    pub fn next_engine(&self) -> Option<EngineMessage> {
        self.shared.lock().unwrap().engine.pop_front()
    }

    /// Challenges the other player to VS battle number `battle`.
    pub fn send_vs_ask(&self, battle: u32, level50: bool) -> io::Result<()> {
        let message = Message::VsAsk { player_id: self.player_id, battle, level50 };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// Answers the other player's VS challenge number `battle`.
    pub fn send_vs_answer(&self, battle: u32, accept: bool) -> io::Result<()> {
        let message = Message::VsAnswer { player_id: self.player_id, battle, accept };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// The VS challenge waiting for us, if any (each one is returned once; `yes` = level 50).
    pub fn take_vs_ask(&self) -> Option<VsMessage> {
        self.shared.lock().unwrap().vs_ask.take()
    }

    /// The answer to our VS challenge, if any (each one is returned once; `yes` = accepted).
    pub fn take_vs_answer(&self) -> Option<VsMessage> {
        self.shared.lock().unwrap().vs_answer.take()
    }

    /// Tells the others whether our game can join a battle together right now (see
    /// `Message::Busy`).
    pub fn send_busy(&self, busy: bool) -> io::Result<()> {
        self.last_busy.store(busy, Ordering::Relaxed);
        let (dungeon, learning, lesson) = {
            let s = self.shared.lock().unwrap();
            (Some(s.gate.claim()), s.learning.clone(), s.lesson)
        }; // (the lock ends before the network write)
        let message = Message::Busy { player_id: self.player_id, busy, dungeon, learning, lesson };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// Protocol 20 (docs/MOVES_SCREEN.md "Co-op"): our own Pokemon's move offer in a battle
    /// together, `None` once it's answered or gone. Call it every frame: when it changes a `busy`
    /// goes out at once (with our last busy and dungeon claim), and every later `busy` repeats it,
    /// so a partner who joins later hears it too.
    ///
    /// Rust note: `Option<Learning>` is passed by value: the caller hands it over (moves it), and
    /// we keep it without copying the name.
    pub fn set_learning(&self, learning: Option<Learning>) -> io::Result<()> {
        {
            let mut s = self.shared.lock().unwrap();
            if s.learning == learning {
                return Ok(());
            }
            s.learning = learning;
        }
        self.send_busy(self.last_busy.load(Ordering::Relaxed))
    }

    /// Protocol 21: the tutorial our player is in (Pick four's question and tutorial at the team
    /// preview), `None` once it's over. Call it every frame, as [`Client::set_learning`]: a change
    /// goes out at once on a `busy`, and every later `busy` repeats it.
    pub fn set_lesson(&self, lesson: Option<Lesson>) -> io::Result<()> {
        {
            let mut s = self.shared.lock().unwrap();
            if s.lesson == lesson {
                return Ok(());
            }
            s.lesson = lesson;
        }
        self.send_busy(self.last_busy.load(Ordering::Relaxed))
    }

    /// One player per dungeon (protocol 18; `dungeon.rs`, docs/COOP.md "Dungeons: one player at a
    /// time"), once a frame: `held` = the dungeon (zone) our game holds (0 none), `inside` = we're
    /// in it, `ask_zone` / `ask_id` = what the game asks to go into now (0 = nothing). Returns the
    /// answer (`dungeon::Answer` as a number: 0 wait, 1 go, 2 refused, 3 no answer, 4 join?) and
    /// sends our claim when it changed or someone needs to hear it. An `ask_zone` with
    /// [`dungeon::JOIN_ASK`] added asks to join the partner's run there.
    pub fn dungeon_frame(&self, held: u16, inside: bool, ask_zone: u16, ask_id: u32) -> u16 {
        let now = self.started.elapsed().as_millis() as u64;
        let (answer, send) = {
            let mut s = self.shared.lock().unwrap();
            // the others in the room now (not the away ones: a player who's gone leaves it open)
            let others: Vec<dungeon::OtherNow> = s
                .peers
                .iter()
                .map(|p| dungeon::OtherNow {
                    id: p.id,
                    zone: p.state.as_ref().map_or(0, |st| st.zone),
                    shares: s.run.both_know(p.id),
                    has_run: s.run.has_run(p.id),
                })
                .collect();
            let here = dungeon::Here { held, inside, ask_zone, ask_id };
            s.gate.frame(here, self.player_id, &others, now)
        }; // the lock ends here: writing to the network never happens while holding it
        if let Some(claim) = send {
            let (learning, lesson) = {
                let s = self.shared.lock().unwrap();
                (s.learning.clone(), s.lesson)
            };
            let message = Message::Busy {
                player_id: self.player_id,
                busy: self.last_busy.load(Ordering::Relaxed),
                dungeon: Some(claim),
                learning,
                lesson,
            };
            let mut writer = self.writer.lock().unwrap();
            // a failed write is the connection going: the reader notices and reconnects
            let _ = write_message(&mut *writer, &message);
        }
        answer as u16
    }

    /// One dungeon run for two players (`run.rs`), once a frame, also in battles and menus: `mine` =
    /// our game's run as it is now, `None` = our game has no dungeon runs. Returns what our game and
    /// engine should do about the partner's, and tells them ours when it changed or they need it.
    pub fn run_frame(&self, mine: Option<RunSync>) -> run::Orders {
        let (orders, send, again) = {
            let mut s = self.shared.lock().unwrap();
            let s = &mut *s; // split borrows, as in `play_states`
            let had = s.run.active();
            let (orders, send) = s.run.frame(mine, self.player_id, s.gate.place());
            (orders, send, s.engine_sent.filter(|_| had != s.run.active()))
        };
        // (our partner sends us theirs only once we said that we read it)
        if let Some((on, level_cap, level_cap_off)) = again {
            let _ = self.send_engine_on(on, level_cap, level_cap_off);
        }
        if let Some(run) = send {
            let mut writer = self.writer.lock().unwrap();
            // a failed write is the connection going: once back, everyone hears it afresh
            let _ = write_message(&mut *writer, &Message::RunSync { player_id: self.player_id, run });
        }
        orders
    }

    /// The players' follower Pokemon (`follower.rs`), once a frame, also in battles and menus: `mine` =
    /// what our game says of its own. Tells the others when that changed or they need it.
    pub fn follower_frame(&self, mine: &follower::Said) {
        self.share(
            |s| &mut s.follower,
            mine,
            |player_id, follower| Message::Follower { player_id, follower },
        );
    }

    /// One frame of what `kind` picks (`news.rs`): keeps `mine`, and sends it as `message` makes it when
    /// the others need it.
    ///
    /// Rust note: `impl Fn(...)` takes any closure of that shape. `kind` borrows its part out of the whole
    /// it is given, so the reference it returns lives as long as that one.
    fn share<T: news::News>(
        &self,
        kind: impl Fn(&mut Shared) -> &mut news::Shared<T>,
        mine: &Option<T>,
        message: impl Fn(u8, T) -> Message,
    ) {
        let now = self.started.elapsed().as_millis() as u64;
        let (send, again) = {
            let mut s = self.shared.lock().unwrap();
            let kind = kind(&mut s);
            let had = kind.active();
            let send = kind.frame(mine, now);
            let new = had != kind.active();
            (send, s.engine_sent.filter(|_| new))
        };
        // (the others send us theirs only once we said that we read it)
        if let Some((on, level_cap, level_cap_off)) = again {
            let _ = self.send_engine_on(on, level_cap, level_cap_off);
        }
        if let Some(ours) = send {
            let mut writer = self.writer.lock().unwrap();
            // a failed write is the connection going: once back, everyone hears it afresh
            let _ = write_message(&mut *writer, &message(self.player_id, ours));
        }
    }

    /// Player `id`'s follower Pokemon as they last said it; `None` = in its ball, or their game or ours
    /// has none.
    pub fn follower_of(&self, id: u8) -> Option<Follower> {
        self.shared.lock().unwrap().follower.of(id).cloned().flatten()
    }

    /// What the Pokemon in the players' parties wear (`outfits.rs`), as often as the game's own is looked
    /// at: `mine` = ours, `None` = our game has no outfits. Tells the others when that changed or they
    /// need it.
    pub fn outfits_frame(&self, mine: &Option<outfits::Outfits>) {
        self.share(
            |s| &mut s.outfits,
            mine,
            |player_id, ours| Message::Outfits { player_id, outfits: outfits_to_text(&ours) },
        );
    }

    /// What player `id`'s Pokemon wear, as they last said it; none = nothing, or their game or ours has no
    /// outfits.
    pub fn outfits_of(&self, id: u8) -> outfits::Outfits {
        self.shared.lock().unwrap().outfits.of(id).cloned().unwrap_or_default()
    }

    /// Whether player `id` is in the dungeon we are in, on another run than ours: two Rolls, so no
    /// battle is one for both ([`run::SharedRun::apart`]).
    pub fn runs_apart(&self, id: u8) -> bool {
        self.shared.lock().unwrap().run.apart(id)
    }

    /// Our dungeon claim as the others hear it (tests, the debug report).
    pub fn dungeon_claim(&self) -> coop_protocol::DungeonClaim {
        self.shared.lock().unwrap().gate.claim()
    }

    /// Tells the other player we can't join their battle together number `battle`.
    pub fn send_battle_decline(&self, battle: u32) -> io::Result<()> {
        let message = Message::BattleDecline { player_id: self.player_id, battle };
        let mut writer = self.writer.lock().unwrap();
        write_message(&mut *writer, &message)
    }

    /// The number of our battle together the other player declined, if any (each one is
    /// returned once).
    pub fn take_battle_decline(&self) -> Option<u32> {
        self.shared.lock().unwrap().battle_decline.take()
    }

    /// The battle start waiting for us, if any (each one is returned once).
    ///
    /// Rust note: `Option::take` moves the value out and leaves `None` in its place, so the
    /// same start isn't handed out twice.
    pub fn take_battle_start(&self) -> Option<BattleStart> {
        self.shared.lock().unwrap().battle_start.take()
    }

    /// The chats that arrived since the last call, oldest first (each one is returned once).
    pub fn take_chats(&self) -> Vec<Chat> {
        // Rust note: `drain(..)` empties the queue and hands out its items; `collect` builds a
        // Vec from them.
        self.shared.lock().unwrap().chats.drain(..).collect()
    }

    /// Moves each other player on to their next step if its turn has come (see [`Playout`]).
    /// Call it about once per game frame: each call shows at most one new step per player, so
    /// the game sees every tile they walked.
    pub fn play_states(&self) {
        let now = self.started.elapsed().as_millis() as u64;
        let mut s = self.shared.lock().unwrap();
        // Rust note: we can't borrow `s.playouts` and `s.peers` mutably through the same lock
        // guard at once, so `&mut *s` first turns the guard into a plain `&mut Shared`, whose
        // fields can then be borrowed separately ("split borrows").
        let s = &mut *s;
        for peer in s.peers.iter_mut() {
            if let Some(playout) = s.playouts.get_mut(&peer.id) {
                if playout.advance(now) {
                    peer.state = playout.current().cloned();
                }
            }
        }
    }

    /// The latest round trip to the relay and back, in ms (`None` before the first answer,
    /// a couple of seconds after connecting).
    pub fn rtt_ms(&self) -> Option<u32> {
        self.shared.lock().unwrap().rtt_ms
    }

    /// How long (ms) the steps of the other player with this number are held back to smooth
    /// out the network (`None` for nobody with that number).
    pub fn smoothing_ms(&self, player_id: u8) -> Option<u32> {
        self.shared.lock().unwrap().playouts.get(&player_id).map(|p| p.delay_ms() as u32)
    }

    /// A copy of the other players as we last heard from them.
    pub fn peers(&self) -> Vec<Peer> {
        self.shared.lock().unwrap().peers.clone()
    }

    /// False once the connection is gone for good: the room closed, the relay turned our rejoin
    /// away, or we couldn't get back within [`RESUME_GRACE`]. While it reconnects
    /// ([`Client::is_reconnecting`]) it's still true.
    pub fn is_connected(&self) -> bool {
        self.shared.lock().unwrap().connected
    }

    /// True while our connection has dropped and we're getting our place back (the others are
    /// out of [`Client::peers`] meanwhile; they come back with us).
    pub fn is_reconnecting(&self) -> bool {
        self.shared.lock().unwrap().reconnecting
    }

    /// The names of other players whose connection dropped and who may come back.
    pub fn away(&self) -> Vec<String> {
        self.shared.lock().unwrap().away.iter().map(|(_, name)| name.clone()).collect()
    }

    /// Counts up each time the relay says another player is here: they joined, they are back after a
    /// drop, or we are and they were here. A player whose game reconnects before the relay has missed
    /// them is only seen here: [`Client::peers`] and [`Client::away`] can look the same before and
    /// after.
    pub fn arrivals(&self) -> u32 {
        self.shared.lock().unwrap().arrivals
    }

    /// Tests only: drops the connection the way a network failure would (no bye), so the client
    /// reconnects.
    #[doc(hidden)]
    pub fn break_connection_for_test(&self) {
        let _ = self.writer.lock().unwrap().shutdown(Shutdown::Both);
    }
}

/// Rust note: `Drop` is Rust's destructor. It runs automatically when a value goes out of scope
/// (or, for the C API, when `coop_disconnect` frees it), so the connection can't be leaked.
impl Drop for Client {
    fn drop(&mut self) {
        // Rust note: `store(true, SeqCst)` sets the flag; `SeqCst` (the strictest ordering) means
        // every thread sees it in the same order as everything else we do here.
        self.stop.store(true, Ordering::SeqCst);
        // Dropping the sender ends the heartbeat thread's wait at once.
        drop(self.stop_heartbeat.take());
        if let Some(handle) = self.heartbeat.take() {
            let _ = handle.join();
        }
        // Say we're leaving on purpose (so the relay doesn't keep our place), then close the
        // socket, which makes the reader thread's blocked read return, so it can finish.
        if let Ok(mut w) = self.writer.lock() {
            let _ = write_message(&mut *w, &Message::Bye);
            let _ = w.shutdown(Shutdown::Both);
        }
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
    }
}

/// A connection to the relay that has said hello and got its welcome.
struct Opened {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
    player_id: u8,
    room: String,
    host: bool,
    token: String,
}

/// Connects to the relay, says `hello` and waits for the welcome (up to [`CONNECT_TIMEOUT`]).
/// If the relay turns us away, the error's kind is `PermissionDenied` and its text the relay's
/// reason (a network failure has another kind).
fn open(address: &str, hello: Message) -> io::Result<Opened> {
    // "host:port" may name several addresses (IPv4 and IPv6); try each in turn.
    let mut last_error = io::Error::new(io::ErrorKind::NotFound, format!("no address for {address}"));
    let mut stream = None;
    for addr in address.to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e) => last_error = e,
        }
    }
    // Rust note: `ok_or(e)` turns `Option<T>` into `Result<T, E>`: `Some(v)` -> `Ok(v)`,
    // `None` -> `Err(e)`; then `?` returns the error if there is one.
    let stream = stream.ok_or(last_error)?;
    stream.set_nodelay(true)?;
    stream.set_write_timeout(Some(WRITE_TIMEOUT))?;

    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream.try_clone()?);
    write_message(&mut writer, &hello)?;

    // Wait for the answer, but not forever.
    stream.set_read_timeout(Some(CONNECT_TIMEOUT))?;
    let (player_id, room, host, token) = match read_message(&mut reader)? {
        Some(Message::Welcome { player_id, room, host, token }) => (player_id, room, host, token),
        Some(Message::Rejected { reason }) => {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, why_refused(reason)))
        }
        other => {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("unexpected answer: {other:?}")))
        }
    };
    // From now on the reader thread waits up to SILENCE_TIMEOUT: the relay answers our pings,
    // so a longer silence means the connection is gone even if it never closed.
    stream.set_read_timeout(Some(SILENCE_TIMEOUT))?;
    Ok(Opened { writer, reader, player_id, room, host, token })
}

/// What the reader thread needs to get our place back after the connection drops.
struct Comeback {
    address: String,
    name: String,
    room: String,
    /// The secret from our welcome.
    token: String,
    /// We created the room: its settings are ours, and the relay is told them again when we're back.
    host: bool,
    /// Where the new connection goes, so every send uses it.
    writer: Arc<Mutex<TcpStream>>,
    stop: Arc<AtomicBool>,
}

/// The background thread: reads the relay's messages until the connection ends, then (unless
/// we're leaving or the room closed) reconnects and carries on, for as long as the relay keeps
/// our place.
fn reader_thread(
    mut reader: BufReader<TcpStream>,
    shared: Arc<Mutex<Shared>>,
    started: Instant,
    comeback: Comeback,
) {
    loop {
        read_loop(&mut reader, &shared, started, comeback.host);
        if comeback.stop.load(Ordering::SeqCst) || shared.lock().unwrap().closed.is_some() {
            break;
        }
        {
            // Nobody to see until we're back (the relay tells us who's there again).
            let mut s = shared.lock().unwrap();
            s.reconnecting = true;
            s.peers.clear();
            s.playouts.clear();
            s.away.clear();
            s.run.alone();
            s.follower.alone();
            s.outfits.alone();
            s.speed.alone();
        }
        match rejoin(&comeback, &shared) {
            Some(new_reader) => {
                reader = new_reader;
                shared.lock().unwrap().reconnecting = false;
            }
            None => break,
        }
    }
    let mut s = shared.lock().unwrap();
    s.connected = false;
    s.reconnecting = false;
    s.peers.clear();
    s.away.clear();
}

/// Tries to rejoin our room with our token: at once, then waiting a little longer between tries
/// (up to 2 s), until [`RESUME_GRACE`] is over, the relay says no, or we're leaving. The new
/// connection's reader, or `None`.
fn rejoin(c: &Comeback, shared: &Mutex<Shared>) -> Option<BufReader<TcpStream>> {
    let give_up = Instant::now() + RESUME_GRACE;
    let mut wait = Duration::from_millis(200);
    while Instant::now() < give_up {
        let room = RoomRequest::Rejoin { code: c.room.clone(), token: c.token.clone() };
        match open(&c.address, Message::Hello { version: PROTOCOL_VERSION, name: c.name.clone(), room }) {
            Ok(opened) => {
                // Checked under the writer's lock, which `Drop` also takes: either we swap the
                // new connection in first (and `Drop` then closes it), or we see the stop.
                let mut writer = c.writer.lock().unwrap();
                if c.stop.load(Ordering::SeqCst) {
                    let _ = opened.writer.shutdown(Shutdown::Both);
                    return None;
                }
                *writer = opened.writer;
                // A change made while we were away never reached the relay (`send_settings` keeps it
                // before it waits for the writer, so none falls between the two). A failed write
                // means this connection is gone too: the reader notices and we come back again.
                let settings = shared.lock().unwrap().settings.filter(|_| c.host);
                if let Some(settings) = settings {
                    let message = Message::Settings { player_id: opened.player_id, settings };
                    let _ = write_message(&mut *writer, &message);
                }
                return Some(opened.reader);
            }
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                // the room is gone, or our place was given up
                shared.lock().unwrap().closed = Some(e.to_string());
                return None;
            }
            Err(_) => {} // the network (or the relay) isn't back yet
        }
        // wait before the next try, checking every 50 ms whether we're leaving
        let next = Instant::now() + wait;
        while Instant::now() < next {
            if c.stop.load(Ordering::SeqCst) {
                return None;
            }
            thread::sleep(Duration::from_millis(50));
        }
        wait = (wait * 2).min(Duration::from_secs(2));
    }
    None
}

/// Applies every message from the relay to `shared`, until the connection ends.
fn read_loop(reader: &mut BufReader<TcpStream>, shared: &Mutex<Shared>, started: Instant, host: bool) {
    // Rust note: `Ok(Some(m))` is a pattern inside a pattern: the loop runs while reading
    // succeeded *and* returned a message; an error or the end of the stream stops it.
    while let Ok(Some(message)) = read_message(reader) {
        let mut s = shared.lock().unwrap();
        match message {
            Message::PeerJoined { player_id, name } => {
                s.arrivals = s.arrivals.wrapping_add(1);
                s.peers.retain(|p| p.id != player_id);
                s.away.retain(|(id, _)| *id != player_id); // back, if they were away
                s.peers.push(Peer {
                    id: player_id,
                    name,
                    state: None,
                    party: Vec::new(),
                    busy: false,
                    engine: false,
                    engine_said: false,
                    engine_panel: false,
                    engine_affixes: false,
                    level_cap: 0,
                    level_cap_off: false,
                    learning: None,
                    lesson: None,
                });
                s.playouts.remove(&player_id);
                s.gate.joined(player_id); // they hear our dungeon claim afresh
                s.run.left(player_id); // (until their `engine` says they read our run)
                s.follower.left(player_id); // (the same)
                s.outfits.left(player_id);
                s.speed.joined(player_id);
            }
            Message::PeerLeft { player_id, away } => {
                // Rust note: `position` finds the index of the first item that passes the test.
                if let Some(i) = s.peers.iter().position(|p| p.id == player_id) {
                    let peer = s.peers.remove(i);
                    if away {
                        s.away.push((player_id, peer.name));
                    }
                }
                if !away {
                    s.away.retain(|(id, _)| *id != player_id);
                }
                s.playouts.remove(&player_id);
                s.gate.left(player_id); // gone or away: their dungeon is open again
                s.run.left(player_id);
                s.follower.left(player_id);
                s.outfits.left(player_id);
                s.speed.left(player_id);
            }
            Message::State { player_id, state, time } => {
                let now = started.elapsed().as_millis() as u64;
                let s = &mut *s; // split borrows, as in `play_states`
                                 // `iter_mut().find(...)` gives `Option<&mut Peer>`: a reference we can change
                if let Some(peer) = s.peers.iter_mut().find(|p| p.id == player_id) {
                    let playout = s.playouts.entry(player_id).or_default();
                    playout.arrive(state, time, now);
                    // the first step (or one after their clock restarted) shows at once; the
                    // rest wait for `play_states`
                    if playout.waiting() == 0 {
                        peer.state = playout.current().cloned();
                    }
                }
            }
            Message::Ping => {
                if let Some(sent) = s.ping_sent.take() {
                    s.rtt_ms = Some(sent.elapsed().as_millis() as u32);
                }
            }
            Message::Party { player_id, pokemon } => {
                // Rust note: `filter_map` keeps the `Some`s and drops the `None`s, so a Pokemon
                // that isn't valid hex is simply left out.
                let party: Vec<Vec<u8>> = pokemon
                    .iter()
                    .filter_map(|p| from_hex(p))
                    .filter(|b| b.len() == PARTY_POKEMON_BYTES)
                    .collect();
                if let Some(peer) = s.peers.iter_mut().find(|p| p.id == player_id) {
                    peer.party = party;
                }
            }
            Message::Chat { player_id, text } => {
                let name = s.peers.iter().find(|p| p.id == player_id).map_or_default(|p| p.name.clone());
                if s.chats.len() == MAX_WAITING_CHATS {
                    s.chats.pop_front(); // nobody's reading them: forget the oldest
                }
                s.chats.push_back(Chat { from: player_id, name, text });
            }
            // (the host's own are the room's: after a drop the relay sends back the ones it had,
            // older than a change made meanwhile)
            Message::Settings { settings, .. } if !host => s.settings = Some(settings),
            Message::Settings { .. } => {}
            Message::BattleDecline { battle, .. } => s.battle_decline = Some(battle),
            Message::RoomClosed { reason } => s.closed = Some(reason),
            Message::Busy { player_id, busy, dungeon, learning, lesson } => {
                if let Some(peer) = s.peers.iter_mut().find(|p| p.id == player_id) {
                    peer.busy = busy;
                    // v20 / v21: every busy says them afresh (left out = not choosing, no lesson)
                    peer.learning = learning;
                    peer.lesson = lesson;
                }
                // v18: their dungeon claim (a busy without one: no news)
                if let Some(claim) = dungeon {
                    if s.peers.iter().any(|p| p.id == player_id) {
                        s.gate.heard(player_id, claim);
                    }
                }
            }
            Message::BattleStart { player_id, battle, kind, foes, trainer, level50, guest_party } => {
                let foes: Vec<Vec<u8>> = foes
                    .iter()
                    .filter_map(|p| from_hex(p))
                    .filter(|b| b.len() == PARTY_POKEMON_BYTES)
                    .collect();
                if kind.start_ok(foes.len(), trainer) {
                    let from = player_id;
                    s.battle_start =
                        Some(BattleStart { from, battle, kind, foes, trainer, level50, guest_party });
                }
            }
            Message::Engine {
                player_id,
                on,
                panel,
                affixes,
                level_cap,
                level_cap_off,
                runs,
                followers,
                outfits,
            } => {
                if let Some(peer) = s.peers.iter_mut().find(|p| p.id == player_id) {
                    peer.engine = on;
                    peer.engine_said = true;
                    peer.engine_panel = panel;
                    peer.engine_affixes = affixes;
                    peer.level_cap = level_cap;
                    peer.level_cap_off = level_cap_off;
                    s.run.reads(player_id, runs);
                    s.follower.reads(player_id, followers);
                    s.outfits.reads(player_id, outfits);
                }
            }
            Message::RunSync { player_id, run } => {
                if s.peers.iter().any(|p| p.id == player_id) {
                    s.run.heard(player_id, run);
                }
            }
            Message::Follower { player_id, follower } => {
                if s.peers.iter().any(|p| p.id == player_id) {
                    s.follower.heard(player_id, follower);
                }
            }
            Message::Outfits { player_id, outfits } => {
                if s.peers.iter().any(|p| p.id == player_id) {
                    // (what is no wardrobe: nobody is dressed)
                    s.outfits.heard(player_id, outfits_from_text(&outfits).unwrap_or_default());
                }
            }
            Message::EngineBattle { player_id, battle, body } if RoomWord::is_for(battle) => {
                // Rust note: `if let` with a pattern inside: one of a later version is `None`, and ignored.
                if let Some(RoomWord::FastForward(theirs)) = RoomWord::read(&body) {
                    s.speed.heard(player_id, theirs);
                }
            }
            Message::EngineBattle { player_id, battle, body } => {
                if s.engine.len() == MAX_WAITING_ENGINE {
                    s.engine.pop_front();
                }
                s.engine.push_back(EngineMessage { from: player_id, battle, body });
            }
            Message::VsAsk { player_id, battle, level50 } => {
                s.vs_ask = Some(VsMessage { from: player_id, battle, yes: level50 });
            }
            Message::VsAnswer { player_id, battle, accept } => {
                s.vs_answer = Some(VsMessage { from: player_id, battle, yes: accept });
            }
            // hello / welcome / rejected don't come after the start; ignore them
            _ => {}
        }
    }
}
