//! # coop-relay: the meeting point
//!
//! Two games on the internet usually can't connect to each other directly: home routers block
//! connections coming in from outside (NAT). But both can connect *out* to a server. So one
//! machine with a reachable address runs this relay, both games connect to it, and the relay
//! passes each game's messages to the other(s).
//!
//! ```text
//!   game A ──┐                ┌── game B
//!            └──► relay ◄─────┘
//!   A's state ──► relay ──► B      B's state ──► relay ──► A
//! ```
//!
//! ## How it's built: two threads per player, an outbox between them
//!
//! Each connection gets a **reader** thread, which reads that player's messages in a loop, and a
//! **writer** thread, which writes whatever lands in that player's **outbox** (a queue) to their
//! connection. To pass a message on, a reader puts it in the outboxes of the others in the room;
//! that never waits, so one player on a slow or stalled connection (a phone on bad Wi-Fi) can't
//! hold anyone else up. An outbox has room for [`OUTBOX_LINES`] messages: a player who falls that
//! far behind isn't keeping up, and the relay hangs up on them (they can come back, see below).
//!
//! Every room has its own lock (a `Mutex`: one thread at a time), so rooms don't wait for each
//! other either; one more lock guards the list of rooms, taken only to create, find or remove a
//! room. **Lock order:** whoever needs both takes the list's first, then the room's, never the
//! other way round; two threads taking them in opposite orders could each wait for the other
//! forever (a "deadlock").
//!
//! ## Rooms
//!
//! Players meet in rooms. The first player creates one and gets its code (four letters, like
//! `KQ4M`) and becomes its **host**; a friend joins with the code. Messages only go to the others
//! in the same room, so one relay can serve many pairs. The host also decides the room's settings
//! (shared battles, fast forward), which the relay keeps and hands to whoever joins. When the host
//! leaves, the room closes.
//!
//! ## Coming back
//!
//! A game leaving on purpose says `bye`. A connection that just stops (a phone put to sleep, Wi-Fi
//! gone) keeps its place for [`RESUME_GRACE`]: the others hear `peer_left` with `away`, the room
//! stays open even if it was the host, and the game can rejoin with the secret token from its
//! welcome and get its number (and host role) back. After the grace time they count as gone.
//!
//! Threads are easy to follow and fine for a few thousand players. A much bigger server would
//! use async I/O (e.g. the `tokio` crate) instead of two threads per connection.

use coop_protocol::{
    protocol_compatible, read_message, write_message, Learning, Message, RoomRequest, RoomSettings, MAX_CHAT,
    MAX_ENGINE_BODY, MAX_LEARNING_NAME, MAX_PARTY, OLDEST_PROTOCOL_VERSION, PARTY_POKEMON_BYTES,
    PROTOCOL_VERSION, RESUME_GRACE, ROOM_CODE_LENGTH, ROOM_CODE_LETTERS, SILENCE_TIMEOUT,
};
use std::collections::HashMap;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::io::{self, BufReader, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many messages may wait in one player's outbox. Games send at most a few dozen a second,
/// so this is several seconds of traffic: a player that far behind isn't keeping up.
pub const OUTBOX_LINES: usize = 256;

/// How long one write to a player may take before their connection counts as stalled.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(5);

/// One message, already turned into its line of JSON. The same line goes to every player in the
/// room, so it's written out once and shared.
///
/// Rust note: `Arc<Vec<u8>>` lets several outboxes hold the same bytes; cloning the `Arc` copies a
/// pointer, not the bytes.
type Line = Arc<Vec<u8>>;

/// What goes into an outbox.
enum Out {
    /// Write this line.
    Line(Line),
    /// Write nothing more and hang up (after the lines before it, e.g. "the room closed").
    HangUp,
}

/// Writes a message as a line of JSON.
fn line(message: &Message) -> Line {
    let mut bytes = Vec::new();
    // Rust note: a `Vec<u8>` is a `Write`r too (it appends), so `write_message` can write into
    // memory as well as into a connection. Writing into memory can't fail.
    write_message(&mut bytes, message).expect("writing into memory");
    Arc::new(bytes)
}

/// One connected player, as the relay sees them.
struct Player {
    id: u8,
    name: String,
    /// Their secret for rejoining (see [`RoomRequest::Rejoin`]).
    token: String,
    /// Which connection this is (every connection gets a new number), so the reader thread of
    /// an old connection that a rejoin replaced can't remove the new one.
    conn: u64,
    /// Their outbox: the writer thread writes what's put here to their connection.
    outbox: SyncSender<Out>,
    /// A handle to their connection, only to hang up on them from another thread.
    socket: TcpStream,
    /// Their game said (in its `engine`) that it reads `run_sync`. An older one would drop its
    /// connection over it, so it never gets one, whatever its partner sends.
    reads_runs: bool,
}

impl Player {
    /// Puts a line in this player's outbox. Never waits: if the outbox is full they aren't keeping
    /// up, and we hang up on them (their reader thread then takes them out of the room, keeping
    /// their place for a while, so a game that was only briefly stuck can come back).
    fn send(&self, line: &Line) {
        // Rust note: `try_send` on a bounded channel fails at once instead of waiting when it's
        // full; `match` on the error tells "full" from "nobody's reading any more".
        match self.outbox.try_send(Out::Line(Arc::clone(line))) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                println!("player {} ({}) isn't keeping up: hanging up", self.id, self.name);
                let _ = self.socket.shutdown(Shutdown::Both);
            }
            Err(TrySendError::Disconnected(_)) => {} // their writer has stopped already
        }
    }

    /// Writes what's already in the outbox, then hangs up.
    fn hang_up(&self) {
        if self.outbox.try_send(Out::HangUp).is_err() {
            let _ = self.socket.shutdown(Shutdown::Both);
        }
    }
}

/// A player whose connection dropped, whose place is kept for a while.
struct Away {
    id: u8,
    name: String,
    token: String,
    since: Instant,
}

/// One room: its players (the host is number 0), the places kept for those who dropped, and the
/// host's latest settings.
///
/// Rust note: `#[derive(Default)]` gives `Room::default()`: empty lists, no settings, not closed.
#[derive(Default)]
struct Room {
    players: Vec<Player>,
    away: Vec<Away>,
    settings: Option<RoomSettings>,
    /// Set when the room is over: reader threads still holding it stop passing messages on.
    closed: bool,
}

impl Room {
    /// Sends a message to every player in the room except `except` (`None`: to everyone) and those
    /// whose game doesn't know it.
    fn broadcast(&self, message: &Message, except: Option<u8>) {
        let line = line(message);
        let for_runs = matches!(message, Message::RunSync { .. });
        for p in self.players.iter().filter(|p| Some(p.id) != except && (p.reads_runs || !for_runs)) {
            p.send(&line);
        }
    }

    /// Ends the room: tells everyone why and hangs up on them.
    fn close(&mut self, reason: &str) {
        self.broadcast(&Message::RoomClosed { reason: reason.into() }, None);
        for p in &self.players {
            p.hang_up();
        }
        self.away.clear();
        self.closed = true;
    }
}

/// One room, shared by the threads of everyone in it.
type SharedRoom = Arc<Mutex<Room>>;

/// Every open room, by its code.
///
/// Rust note: `Arc<Mutex<T>>` is the standard recipe for data shared between threads:
/// - `Mutex<T>` makes access exclusive: `.lock()` waits for the lock and gives a guard; the
///   data is reachable only through the guard, and the lock is released when the guard goes
///   out of scope (at the closing `}`), so you can't forget to unlock.
/// - `Arc<T>` ("atomically reference counted") lets several threads own the same value; it's
///   freed when the last owner is gone. `Arc::clone` copies the pointer, not the data.
///
/// Rust note: a `HashMap<K, V>` finds a value by its key quickly (here a room by its code).
/// The rooms themselves are `Arc`s too, so a player's thread can keep its room and lock just
/// that one, without the list.
type Rooms = Arc<Mutex<HashMap<String, SharedRoom>>>;

/// The message log, when the `COOP_RELAY_LOG` environment variable names a file: one line per
/// message the relay receives (time, room, player, type, size), for lining the network up with
/// the games' own debug reports (docs/DEBUGGING.md).
///
/// Rust note: a `static` lives for the whole program; `OnceLock` lets it be set once, at run
/// time (here: when `serve` starts), and read from every thread afterwards.
static LOG: OnceLock<Mutex<File>> = OnceLock::new();

/// A message's type as it's written on the wire ("state", "party"...), and its payload size.
fn describe(message: &Message) -> (&'static str, usize) {
    match message {
        Message::Hello { .. } => ("hello", 0),
        Message::State { .. } => ("state", 0),
        Message::Chat { text, .. } => ("chat", text.len()),
        Message::Party { pokemon, .. } => ("party", pokemon.len()),
        Message::BattleStart { foes, .. } => ("battle_start", foes.len()),
        Message::Busy { busy, .. } => (if *busy { "busy(on)" } else { "busy(off)" }, 0),
        Message::Ping => ("ping", 0),
        Message::Settings { .. } => ("settings", 0),
        Message::BattleDecline { .. } => ("battle_decline", 0),
        Message::Bye => ("bye", 0),
        Message::Engine { on, .. } => (if *on { "engine(on)" } else { "engine(off)" }, 0),
        Message::RunSync { .. } => ("run_sync", 0),
        Message::EngineBattle { body, .. } => ("engine_battle", body.len()),
        Message::VsAsk { .. } => ("vs_ask", 0),
        Message::VsAnswer { .. } => ("vs_answer", 0),
        // Rust note: `_` catches the variants a game never sends (welcome, peer_joined...)
        _ => ("other", 0),
    }
}

/// Writes one line to the message log, if there is one.
fn log(code: &str, id: u8, what: &str, size: usize) {
    if let Some(file) = LOG.get() {
        // Rust note: `SystemTime::now().duration_since(UNIX_EPOCH)` is the time since 1970; it can
        // only fail if the clock is set before 1970, so `unwrap_or_default` gives 0 then.
        let t = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let _ = writeln!(
            file.lock().unwrap(),
            "{}.{:03} room {code} player {id} {what} {size}",
            t.as_secs(),
            t.subsec_millis()
        );
    }
}

/// 64 random-enough bits.
///
/// Rust note: the standard library has no random-number generator, but `RandomState` (what
/// `HashMap` uses to make its hashing unpredictable) is seeded from the operating system's
/// randomness, and its hash (SipHash, keyed with those secret seeds) can't be predicted from
/// earlier outputs, so hashing a counter with a fresh one gives us unguessable bits without an
/// extra crate.
fn random_bits(salt: u64) -> u64 {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(salt);
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos());
    hasher.finish()
}

/// A new room code nobody uses yet.
fn new_room_code(rooms: &HashMap<String, SharedRoom>) -> String {
    let letters: Vec<char> = ROOM_CODE_LETTERS.chars().collect();
    loop {
        let mut bits = random_bits(rooms.len() as u64);
        let code: String = (0..ROOM_CODE_LENGTH)
            .map(|_| {
                let c = letters[(bits % letters.len() as u64) as usize];
                bits /= letters.len() as u64;
                c
            })
            .collect();
        if !rooms.contains_key(&code) {
            return code;
        }
    }
}

/// A player's secret for rejoining: 128 random bits as 32 hex digits.
fn new_token(conn: u64) -> String {
    format!("{:016x}{:016x}", random_bits(conn), random_bits(!conn))
}

/// Accepts players on `listener` forever, admitting at most `max_players` to each room.
///
/// This function never returns unless accepting fails; run it on its own thread if you need to
/// do something else (the tests do).
pub fn serve(listener: TcpListener, max_players: usize) -> io::Result<()> {
    serve_with_options(listener, max_players, SILENCE_TIMEOUT, RESUME_GRACE)
}

/// [`serve`], counting a player as gone after `silence` without a message from them (games send
/// a ping every couple of seconds). Tests use a short one.
pub fn serve_with_timeout(listener: TcpListener, max_players: usize, silence: Duration) -> io::Result<()> {
    serve_with_options(listener, max_players, silence, RESUME_GRACE)
}

/// [`serve`] with its timings: `silence` as in [`serve_with_timeout`], and how long the place of a
/// player whose connection dropped is kept (`grace`). Tests use short ones.
pub fn serve_with_options(
    listener: TcpListener,
    max_players: usize,
    silence: Duration,
    grace: Duration,
) -> io::Result<()> {
    open_log();
    let rooms: Rooms = Arc::new(Mutex::new(HashMap::new()));
    accept_loop(listener, &rooms, max_players, silence, grace, &Arc::new(AtomicBool::new(false)));
    Ok(())
}

/// Opens the message log named by `COOP_RELAY_LOG`, once per program.
fn open_log() {
    if LOG.get().is_some() {
        return;
    }
    if let Ok(path) = std::env::var("COOP_RELAY_LOG") {
        match File::create(&path) {
            Ok(f) => {
                let _ = LOG.set(Mutex::new(f));
                println!("logging every message to {path}");
            }
            Err(e) => eprintln!("can't write the message log {path}: {e}"),
        }
    }
}

/// Accepts players until `stop` is set (checked after every connection: [`Server::stop`] sets
/// it and then connects once to wake this loop up).
fn accept_loop(
    listener: TcpListener,
    rooms: &Rooms,
    max_players: usize,
    silence: Duration,
    grace: Duration,
    stop: &Arc<AtomicBool>,
) {
    // Four times a second: forget the places of players who stayed away too long.
    let sweep_rooms = Arc::clone(rooms);
    let sweep_stop = Arc::clone(stop);
    thread::spawn(move || {
        while !sweep_stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(250).min(grace));
            sweep_away(&sweep_rooms, grace);
        }
    });

    // Rust note: an `AtomicU64` is a number several threads can change safely without a lock;
    // `fetch_add` adds one and returns the old value, so every connection gets its own number.
    let next_conn = AtomicU64::new(1);
    // `incoming()` yields each new connection; a `for` loop over it runs until we `break`.
    for connection in listener.incoming() {
        if stop.load(Ordering::Relaxed) {
            break; // the wake-up connection from `Server::stop` (or anyone after it): we're done
        }
        let stream = match connection {
            Ok(s) => s,
            Err(e) => {
                eprintln!("accept failed: {e}");
                continue;
            }
        };
        let rooms = Arc::clone(rooms);
        let conn = next_conn.fetch_add(1, Ordering::Relaxed);
        // Rust note: `move` makes the closure take ownership of `stream` and `rooms`, so the
        // new thread owns them and nothing is left dangling when this loop moves on.
        thread::spawn(move || {
            let who = stream.peer_addr().map_or_else(|_| "?".into(), |a| a.to_string());
            if let Err(e) = handle_player(stream, &rooms, max_players, silence, conn) {
                eprintln!("{who}: {e}");
            }
        });
    }
}

/// One open room, as [`Server::rooms`] describes it (what a LAN host announces).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomInfo {
    pub code: String,
    /// the host's name ("" while the host is away)
    pub host_name: String,
    /// players connected now, plus those away who may come back
    pub players: usize,
    pub max_players: usize,
}

/// A relay running on background threads inside this program, that can be stopped: how a game
/// hosts co-op itself on the local network (no separate server; docs/COOP.md "Local co-op").
///
/// ```no_run
/// let server = coop_relay::Server::start("0.0.0.0:7777", 2)?;
/// println!("relay on port {}", server.port());
/// // ... games connect to it ...
/// server.stop(); // (dropping it stops it too)
/// # Ok::<(), std::io::Error>(())
/// ```
pub struct Server {
    rooms: Rooms,
    stop: Arc<AtomicBool>,
    port: u16,
    /// where to connect to wake the accept loop (the listening address; 127.0.0.1 for 0.0.0.0)
    wake: SocketAddr,
    max_players: usize,
    /// the accept thread, to wait for it in `stop`
    ///
    /// Rust note: `Option` so `stop` can `take()` the handle out (joining a thread uses its
    /// handle up) while `Drop` still has a `Server` to look at.
    accept: Option<thread::JoinHandle<()>>,
}

impl Server {
    /// Listens on `address` ("0.0.0.0:7777"; port 0 = any free one, see [`Server::port`]) and
    /// serves rooms of up to `max_players` on background threads until stopped.
    pub fn start(address: &str, max_players: usize) -> io::Result<Server> {
        Server::start_with_options(address, max_players, SILENCE_TIMEOUT, RESUME_GRACE)
    }

    /// [`Server::start`] with the timings of [`serve_with_options`].
    pub fn start_with_options(
        address: &str,
        max_players: usize,
        silence: Duration,
        grace: Duration,
    ) -> io::Result<Server> {
        open_log();
        let listener = TcpListener::bind(address)?;
        let mut wake = listener.local_addr()?;
        let port = wake.port();
        if wake.ip().is_unspecified() {
            wake.set_ip(Ipv4Addr::LOCALHOST.into());
        }
        let rooms: Rooms = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (r, s) = (Arc::clone(&rooms), Arc::clone(&stop));
        let accept = thread::spawn(move || accept_loop(listener, &r, max_players, silence, grace, &s));
        Ok(Server { rooms, stop, port, wake, max_players, accept: Some(accept) })
    }

    /// The port it listens on.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// The open rooms, in no particular order (a game hosting has one).
    pub fn rooms(&self) -> Vec<RoomInfo> {
        // lock order: the list, then each room
        let all = self.rooms.lock().unwrap();
        all.iter()
            .filter_map(|(code, shared)| {
                let room = shared.lock().unwrap();
                if room.closed {
                    return None;
                }
                let host_name = room.players.iter().find(|p| p.id == 0).map_or_default(|p| p.name.clone());
                Some(RoomInfo {
                    code: code.clone(),
                    host_name,
                    players: room.players.len() + room.away.len(),
                    max_players: self.max_players,
                })
            })
            .collect()
    }

    /// Closes every room (its players hear `room_closed`), stops accepting and waits for the
    /// accept thread to end. The players' own threads end as their connections close.
    pub fn stop(mut self) {
        self.shut_down();
    }

    fn shut_down(&mut self) {
        // Rust note: `swap` sets the flag and returns the old value in one step, so only the
        // first call does the work (`stop` and then `Drop` both come here).
        if self.stop.swap(true, Ordering::Relaxed) {
            return;
        }
        {
            let mut all = self.rooms.lock().unwrap();
            for room in all.values() {
                let mut room = room.lock().unwrap();
                if !room.closed {
                    room.close("The host stopped hosting");
                }
            }
            all.clear();
        }
        // wake the accept loop: it sees the flag after this connection and ends
        let _ = TcpStream::connect_timeout(&self.wake, Duration::from_secs(1));
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
    }
}

/// Rust note: `Drop` runs when a value is freed, so a `Server` that goes out of scope (or a game
/// that forgets to call `stop`) still closes its rooms and frees the port.
impl Drop for Server {
    fn drop(&mut self) {
        self.shut_down();
    }
}

/// Forgets the places of players who have been away longer than `grace`; a host who didn't come
/// back closes their room. Rooms with nobody left are removed.
fn sweep_away(rooms: &Rooms, grace: Duration) {
    let mut all = rooms.lock().unwrap();
    // Rust note: `retain` keeps the entries for which the closure returns true and drops the rest.
    all.retain(|code, shared| {
        let mut room = shared.lock().unwrap();
        // Rust note: `std::mem::take` moves the list out and leaves an empty one in its place;
        // `partition` splits it in two by a test.
        let (gone, kept): (Vec<Away>, Vec<Away>) =
            std::mem::take(&mut room.away).into_iter().partition(|a| a.since.elapsed() >= grace);
        room.away = kept;
        for a in gone {
            println!("player {} ({}) didn't come back to room {code}", a.id, a.name);
            log(code, a.id, "gone", 0);
            room.broadcast(&Message::PeerLeft { player_id: a.id, away: false }, None);
            if a.id == 0 && !room.closed {
                room.close("The host left the room");
            }
        }
        if room.players.is_empty() && room.away.is_empty() {
            room.closed = true;
        }
        !room.closed
    });
}

/// Where a player ended up: the room's code, the room and their number.
struct Joined {
    code: String,
    room: SharedRoom,
    id: u8,
}

/// Talks to one player from hello to goodbye.
fn handle_player(
    stream: TcpStream,
    rooms: &Rooms,
    max_players: usize,
    silence: Duration,
    conn: u64,
) -> io::Result<()> {
    // Small messages should go out at once, not wait to be batched with others (Nagle's
    // algorithm), or movement looks jerky.
    stream.set_nodelay(true)?;
    // A connection that never says hello doesn't get to hold a thread forever either.
    stream.set_read_timeout(Some(silence))?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut direct = stream.try_clone()?; // for answering before there's an outbox

    // 1. The first message must be a hello with our protocol version.
    let (name, request) = match read_message(&mut reader)? {
        Some(Message::Hello { version, name, room }) if protocol_compatible(version) => (name, room),
        Some(Message::Hello { version, .. }) => {
            let reason = format!("this relay speaks protocol {OLDEST_PROTOCOL_VERSION}-{PROTOCOL_VERSION}, your game speaks {version}");
            write_message(&mut direct, &Message::Rejected { reason })?;
            return Ok(());
        }
        _ => return Ok(()), // not a game, or it hung up: just drop it
    };

    // 2. The outbox and the writer thread that empties it.
    //
    // Rust note: `mpsc::sync_channel(n)` makes a queue that holds at most n items: a sender to
    // put items in (it can be cloned: the room keeps one, this thread another) and a receiver to
    // take them out. When every sender is gone, the receiver's loop ends.
    let (outbox, inbox) = mpsc::sync_channel::<Out>(OUTBOX_LINES);
    let write_half = stream.try_clone()?;
    write_half.set_write_timeout(Some(WRITE_TIMEOUT))?;
    thread::spawn(move || write_loop(write_half, inbox));

    // 3. Create the room or find it, and join it.
    let joined = match join_room(rooms, request, &name, max_players, conn, &outbox, &stream) {
        Ok(j) => j,
        Err(reason) => {
            write_message(&mut direct, &Message::Rejected { reason })?;
            return Ok(());
        }
    };
    let Joined { code, room, id } = joined;
    println!("player {id} ({name}) joined room {code}");
    log(&code, id, "joined", 0);

    // 4. Pass their messages on until they leave. A read error counts as leaving, and so does
    //    silence (the read timing out: `WouldBlock` on macOS / Linux, `TimedOut` on Windows).
    let mut result = relay_messages(&mut reader, &room, &code, id, &outbox);
    if let Err(e) = &result {
        if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) {
            println!("player {id} ({name}) went quiet for {} s", silence.as_secs());
            result = Ok(false);
        }
    }
    // Rust note: `matches!(value, pattern)` is true if the value fits the pattern.
    let said_bye = matches!(result, Ok(true));

    // 5. Leave the room: for good after a bye, else keeping their place for a while.
    leave_room(rooms, &code, &room, id, conn, said_bye);
    let _ = stream.shutdown(Shutdown::Both);
    println!("player {id} ({name}) {} room {code}", if said_bye { "left" } else { "dropped out of" });
    log(&code, id, if said_bye { "left" } else { "away" }, 0);
    result.map(|_| ())
}

/// Takes lines out of a player's outbox and writes them to their connection, until the outbox's
/// senders are all gone, it says hang up, or a write fails (the connection is dead or stalled for
/// longer than [`WRITE_TIMEOUT`]).
fn write_loop(mut socket: TcpStream, inbox: Receiver<Out>) {
    // Rust note: a `for` loop over a receiver waits for each item and ends when the channel is
    // closed (every sender dropped).
    for out in inbox {
        match out {
            Out::Line(line) => {
                if socket.write_all(&line).is_err() {
                    break;
                }
            }
            Out::HangUp => break,
        }
    }
    // Hanging up wakes this player's reader thread too, which then takes them out of the room.
    let _ = socket.shutdown(Shutdown::Both);
}

/// Puts a player into a room (creating it, joining it, or rejoining their old place), tells them
/// who's there and everyone else about them. `Err` = the reason they're turned away.
fn join_room(
    rooms: &Rooms,
    request: RoomRequest,
    name: &str,
    max_players: usize,
    conn: u64,
    outbox: &SyncSender<Out>,
    socket: &TcpStream,
) -> Result<Joined, String> {
    // The list's lock first, then the room's (see "lock order" at the top), held for the whole
    // step so two players joining at the same moment can't get the same number.
    let mut all = rooms.lock().unwrap();
    // Rust note: `.lock()` returns a Result because a thread that panicked while holding the lock
    // "poisons" it; `unwrap()` turns that (a bug) into a panic here too.
    let (code, rejoin) = match request {
        RoomRequest::Create => {
            let code = new_room_code(&all);
            all.insert(code.clone(), Arc::new(Mutex::new(Room::default())));
            (code, None)
        }
        RoomRequest::Join { code } => (code.trim().to_uppercase(), None),
        RoomRequest::Rejoin { code, token } => (code.trim().to_uppercase(), Some(token)),
    };
    // Rust note: `.cloned()` turns `Option<&Arc<..>>` into `Option<Arc<..>>` (a new pointer to the
    // same room), so we can keep it after the list's lock is released.
    let Some(shared) = all.get(&code).cloned() else {
        return Err(format!("there's no room {code}"));
    };
    let mut room = shared.lock().unwrap();
    if room.closed {
        return Err(format!("there's no room {code}"));
    }

    let (id, token) = match rejoin {
        Some(token) => {
            if let Some(i) = room.away.iter().position(|a| a.token == token) {
                // back within the grace time
                let a = room.away.remove(i);
                (a.id, a.token)
            } else if let Some(i) = room.players.iter().position(|p| p.token == token) {
                // Their game noticed the connection was dead before we did: this new connection
                // takes over the old one's place, and the old one is hung up on.
                let old = room.players.remove(i);
                let _ = old.socket.shutdown(Shutdown::Both);
                room.broadcast(&Message::PeerLeft { player_id: old.id, away: true }, None);
                (old.id, old.token)
            } else {
                return Err("can't rejoin: the room closed, or you were away too long".into());
            }
        }
        None => {
            if room.players.len() + room.away.len() >= max_players {
                return Err(format!("room {code} is full ({max_players} players)"));
            }
            // the lowest number nobody here (or away) has
            let taken = |n: u8| room.players.iter().any(|p| p.id == n) || room.away.iter().any(|a| a.id == n);
            let id = (0..=u8::MAX).find(|n| !taken(*n)).expect("fewer than 256 players");
            (id, new_token(conn))
        }
    };

    let socket = socket.try_clone().map_err(|e| e.to_string())?;
    let me = Player {
        id,
        name: name.to_string(),
        token: token.clone(),
        conn,
        outbox: outbox.clone(),
        socket,
        reads_runs: false,
    };
    // The welcome first, then who's already here, then the host's settings: all through the
    // outbox, so they arrive in this order and before anything passed on later.
    me.send(&line(&Message::Welcome {
        player_id: id,
        room: code.clone(),
        host: id == 0,
        token: token.clone(),
    }));
    for p in &room.players {
        me.send(&line(&Message::PeerJoined { player_id: p.id, name: p.name.clone() }));
    }
    room.broadcast(&Message::PeerJoined { player_id: id, name: name.to_string() }, None);
    if let Some(settings) = room.settings {
        me.send(&line(&Message::Settings { player_id: 0, settings }));
    }
    room.players.push(me);
    drop(room); // Rust note: `drop` releases the room's lock here, before the function ends
    Ok(Joined { code, room: shared, id })
}

/// Takes a player out of their room. After a bye they're gone for good (a host's room closes);
/// otherwise their place is kept for the grace time.
fn leave_room(rooms: &Rooms, code: &str, shared: &SharedRoom, id: u8, conn: u64, said_bye: bool) {
    let mut all = rooms.lock().unwrap();
    let mut room = shared.lock().unwrap();
    // Find this very connection: if a rejoin already replaced it, or the room closed, there's
    // nothing to do.
    let Some(i) = room.players.iter().position(|p| p.conn == conn) else { return };
    let me = room.players.remove(i);
    if room.closed {
        return;
    }
    room.broadcast(&Message::PeerLeft { player_id: id, away: !said_bye }, None);
    if said_bye {
        if id == 0 {
            room.close("The host left the room");
        }
    } else {
        room.away.push(Away { id, name: me.name, token: me.token, since: Instant::now() });
    }
    if room.players.is_empty() && room.away.is_empty() {
        room.closed = true;
    }
    if room.closed {
        all.remove(code); // the code is free again
    }
}

/// Reads a player's messages and passes their states, chats, parties and battle messages on to
/// everyone else. `Ok(true)` = they said bye, `Ok(false)` = they hung up without one.
fn relay_messages(
    reader: &mut BufReader<TcpStream>,
    shared: &SharedRoom,
    code: &str,
    id: u8,
    me: &SyncSender<Out>,
) -> io::Result<bool> {
    // Rust note: `while let Some(x) = ...` loops as long as the pattern matches, here until
    // `read_message` returns `None` (the player hung up). `?` ends the loop on an error.
    while let Some(message) = read_message(reader)? {
        let (what, size) = describe(&message);
        if what != "ping" {
            log(code, id, what, size);
        }
        // Stamp the sender's real number on it, whatever the game wrote there. Anything else a
        // game sends (a second hello...) is ignored: `continue` skips to the next message.
        let out = match message {
            Message::Bye => return Ok(true),
            Message::Ping => {
                // answer this player only, through their own outbox (if it's full, the next
                // message to them hangs up anyway)
                let _ = me.try_send(Out::Line(line(&Message::Ping)));
                continue;
            }
            Message::Settings { settings, .. } => {
                // only the host decides; the relay keeps the latest for anyone joining later
                if id != 0 {
                    continue;
                }
                shared.lock().unwrap().settings = Some(settings);
                Message::Settings { player_id: id, settings }
            }
            Message::State { state, time, .. } => Message::State { player_id: id, state, time },
            Message::Chat { text, .. } => {
                // Rust note: `chars().take(n).collect()` cuts by characters, not bytes, so a
                // multi-byte letter like "é" is never split in half.
                let text: String = text.chars().take(MAX_CHAT).collect();
                Message::Chat { player_id: id, text }
            }
            Message::Party { pokemon, .. } => {
                // pass on only a sane party: at most 6, each exactly 220 bytes of hex
                if pokemon.len() > MAX_PARTY || pokemon.iter().any(|p| p.len() != PARTY_POKEMON_BYTES * 2) {
                    continue;
                }
                Message::Party { player_id: id, pokemon }
            }
            Message::BattleStart { battle, kind, foes, trainer, level50, guest_party, .. } => {
                // what this kind may carry (1-2 wild Pokemon, a lone trainer's team and its ID, or
                // nothing for a VS battle), each Pokemon exactly 220 bytes of hex
                if !kind.start_ok(foes.len(), trainer)
                    || foes.iter().any(|p| p.len() != PARTY_POKEMON_BYTES * 2)
                {
                    continue;
                }
                Message::BattleStart { player_id: id, battle, kind, foes, trainer, level50, guest_party }
            }
            // v18: the dungeon claim goes on as it is (docs/COOP.md "Dungeons: one player at a time");
            // v20: a move offer's Pokemon name, cut to MAX_LEARNING_NAME characters (as chats are);
            // v21: the lesson goes on as it is (a name, nothing to cut)
            Message::Busy { busy, dungeon, learning, lesson, .. } => {
                let learning = learning.map(|l| Learning {
                    species: l.species,
                    name: l.name.chars().take(MAX_LEARNING_NAME).collect(),
                });
                Message::Busy { player_id: id, busy, dungeon, learning, lesson }
            }
            Message::BattleDecline { battle, .. } => Message::BattleDecline { player_id: id, battle },
            Message::Engine { on, panel, affixes, level_cap, level_cap_off, runs, .. } => {
                // remembered before the others hear it: what they then send reaches this player
                if let Some(p) = shared.lock().unwrap().players.iter_mut().find(|p| p.id == id) {
                    p.reads_runs = runs;
                }
                Message::Engine { player_id: id, on, panel, affixes, level_cap, level_cap_off, runs }
            }
            Message::RunSync { run, .. } => Message::RunSync { player_id: id, run },
            Message::EngineBattle { battle, body, .. } => {
                // the engine's own text, passed on as it is; only its size is checked
                if body.len() > MAX_ENGINE_BODY {
                    continue;
                }
                Message::EngineBattle { player_id: id, battle, body }
            }
            Message::VsAsk { battle, level50, .. } => Message::VsAsk { player_id: id, battle, level50 },
            Message::VsAnswer { battle, accept, .. } => Message::VsAnswer { player_id: id, battle, accept },
            _ => continue,
        };
        // Only this room's lock: other rooms carry on meanwhile, and putting lines in outboxes
        // never waits.
        let room = shared.lock().unwrap();
        if room.closed {
            break;
        }
        room.broadcast(&out, Some(id));
    }
    Ok(false)
}
