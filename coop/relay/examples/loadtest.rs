//! Relay load test: many pretend players in rooms of two, talking like real games do.
//!
//!   cargo run --release -p coop-relay --example loadtest -- ROOMS [SECONDS] [STATE_HZ] [ADDRESS] [RELAY_PID]
//!
//!   ROOMS      how many rooms of 2 players to open (default 10)
//!   SECONDS    how long to measure, after everybody has joined (default 20)
//!   STATE_HZ   `state` messages per second per player (default 15; a game sends one per field
//!              frame while its character moves, up to 60)
//!   ADDRESS    the relay (default 127.0.0.1:17777; start one with
//!              `cargo run --release -p coop-relay -- 127.0.0.1:17777`)
//!   RELAY_PID  the relay's process number: the test then also reports the relay's CPU and memory
//!
//! Each player sends what a game sends: `state` at STATE_HZ, a `ping` every 2 s, a `chat` about
//! every 30 s, a full 6-Pokemon `party` about every 60 s. Every `state` carries the moment it was
//! sent (in microseconds since the test began, in its `time` field, which the relay passes on
//! unchanged), so the partner that receives it can tell how long it took: that is the latency
//! the test reports (sender -> relay -> partner, over local TCP; add your network's own delay).
//!
//! Rust note: an *example* is a small program that lives beside a library and is built with
//! `cargo run --example NAME`. It can use the library's dependencies (here `coop-protocol`).
//! The test is deliberately simple: plain threads and blocking sockets, like the relay itself.

use coop_protocol::{
    read_message, to_hex, write_message, Facing, Gait, Message, PlayerState, RoomRequest, HEARTBEAT,
    PROTOCOL_VERSION,
};
use std::io::{self, BufReader, Read};
use std::net::TcpStream;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Counts the bytes that pass through a reader (the relay's traffic towards one player).
///
/// Rust note: a *wrapper type* that implements `Read` by calling the inner reader's `read` lets
/// `BufReader` (and so `read_message`) use it like any other reader.
struct CountingReader {
    inner: TcpStream,
    bytes: Arc<AtomicU64>,
}

impl Read for CountingReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.bytes.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

/// What the whole test counts, shared by every thread. Rust note: `AtomicU64` is a number several
/// threads may add to at once without a lock.
#[derive(Default)]
struct Counters {
    states_sent: AtomicU64,
    states_received: AtomicU64,
    other_sent: AtomicU64,
    bytes_received: AtomicU64,
    bytes_sent: AtomicU64,
    errors: AtomicU64, // hang-ups, rejections, room closed, write failures
}

struct Player {
    stream: TcpStream,
    id: u8,
    /// when the next state / ping / chat / party is due
    next_state: Instant,
    next_ping: Instant,
    next_chat: Instant,
    next_party: Instant,
    seq: u16,
}

fn fake_state(seq: u16) -> PlayerState {
    PlayerState {
        zone: 427,
        x: 10 + (seq % 20),
        z: 12,
        height: 0,
        facing: Facing::Right,
        gait: Gait::Walking,
        model: 231,
    }
}

/// Connects one player: sends the hello and waits for the welcome. Returns the stream, the player
/// number and the room's code.
fn join(address: &str, name: &str, room: RoomRequest) -> io::Result<(TcpStream, u8, String)> {
    let stream = TcpStream::connect(address)?;
    stream.set_nodelay(true)?; // like the real client: small messages go out at once
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut writer = stream.try_clone()?;
    write_message(&mut writer, &Message::Hello { version: PROTOCOL_VERSION, name: name.to_string(), room })?;
    let mut reader = BufReader::new(stream.try_clone()?);
    loop {
        match read_message(&mut reader)? {
            Some(Message::Welcome { player_id, room, .. }) => return Ok((stream, player_id, room)),
            Some(Message::Rejected { reason }) => return Err(io::Error::other(reason)),
            Some(_) => {} // a peer_joined etc. before the welcome: ignore
            None => return Err(io::Error::other("closed before welcome")),
        }
    }
}

/// Sorted microsecond values -> the value at a fraction (0.99 = p99), in milliseconds.
fn percentile(sorted: &[u32], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[i] as f64 / 1000.0
}

/// The relay's cumulative CPU seconds, resident memory in MB and thread count, read with `ps`.
fn relay_usage(pid: &str) -> Option<(f64, f64, u32)> {
    let out = Command::new("ps").args(["-o", "cputime=,rss=", "-p", pid]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut parts = text.split_whitespace();
    let cpu = parts.next()?; // like "0:12.34" or "1:02:03.45"
    let rss: f64 = parts.next()?.parse().ok()?;
    let mut secs = 0.0;
    for piece in cpu.split(':') {
        secs = secs * 60.0 + piece.parse::<f64>().ok()?;
    }
    // `ps -M` (macOS) lists one line per thread
    let threads = Command::new("ps")
        .args(["-M", "-p", pid])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().count().saturating_sub(1) as u32)
        .unwrap_or(0);
    Some((secs, rss / 1024.0, threads))
}

/// How many bytes a message takes on the wire (JSON plus the newline).
fn wire_len(m: &Message) -> usize {
    let mut v = Vec::new();
    let _ = write_message(&mut v, m);
    v.len()
}

fn main() {
    let mut args = std::env::args().skip(1);
    let rooms: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let seconds: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(20);
    let state_hz: f64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(15.0);
    let address = args.next().unwrap_or_else(|| "127.0.0.1:17777".to_string());
    let relay_pid = args.next();

    let counters = Arc::new(Counters::default());
    let epoch = Instant::now(); // every `time` field counts microseconds from here
    let latencies: Arc<Mutex<Vec<u32>>> = Arc::new(Mutex::new(Vec::new()));
    let measuring = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));

    // ---- connect everybody (a few threads at a time so the relay's accept queue isn't flooded)
    let t0 = Instant::now();
    let join_threads = 8;
    let per_thread = rooms.div_ceil(join_threads);
    let mut handles = Vec::new();
    for t in 0..join_threads {
        let address = address.clone();
        handles.push(thread::spawn(move || {
            let mut made = Vec::new();
            for r in (t * per_thread)..((t + 1) * per_thread).min(rooms) {
                let (sa, ida, code) = match join(&address, &format!("A{r}"), RoomRequest::Create) {
                    Ok(v) => v,
                    Err(e) => return (made, Some(format!("room {r} create: {e}"))),
                };
                match join(&address, &format!("B{r}"), RoomRequest::Join { code }) {
                    Ok((sb, idb, _)) => {
                        made.push((sa, ida));
                        made.push((sb, idb));
                    }
                    Err(e) => return (made, Some(format!("room {r} join: {e}"))),
                }
            }
            (made, None)
        }));
    }
    let mut players: Vec<Player> = Vec::new();
    let mut join_errors = Vec::new();
    for h in handles {
        let (made, err) = h.join().unwrap();
        if let Some(e) = err {
            join_errors.push(e);
        }
        for (stream, id) in made {
            let now = Instant::now();
            players.push(Player {
                stream,
                id,
                next_state: now,
                next_ping: now,
                next_chat: now,
                next_party: now,
                seq: 0,
            });
        }
    }
    println!(
        "connected {} players ({} rooms asked) in {:.1} s",
        players.len(),
        rooms,
        t0.elapsed().as_secs_f64()
    );
    for e in join_errors.iter().take(3) {
        println!("  join problem: {e}");
    }
    counters.errors.fetch_add(join_errors.len() as u64, Ordering::Relaxed);

    // ---- one reader thread per player: counts what arrives and times the states
    let mut readers = Vec::new();
    for p in &players {
        let counters = counters.clone();
        let latencies = latencies.clone();
        let measuring = measuring.clone();
        let stop = stop.clone();
        let bytes = Arc::new(AtomicU64::new(0));
        let counting = CountingReader { inner: p.stream.try_clone().unwrap(), bytes: bytes.clone() };
        let handle = thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn(move || {
                let mut reader = BufReader::new(counting);
                let mut local: Vec<u32> = Vec::new();
                let mut counted = 0u64;
                loop {
                    let message = read_message(&mut reader);
                    let now = epoch.elapsed().as_micros() as u32;
                    // (bytes are counted per read call, which can run ahead of the message a
                    // little; over a whole test the total is right)
                    let delta = bytes.load(Ordering::Relaxed) - counted;
                    counted += delta;
                    let on = measuring.load(Ordering::Relaxed);
                    if on {
                        counters.bytes_received.fetch_add(delta, Ordering::Relaxed);
                    }
                    match message {
                        Ok(Some(Message::State { time, .. })) => {
                            if on {
                                counters.states_received.fetch_add(1, Ordering::Relaxed);
                                local.push(now.saturating_sub(time));
                            }
                        }
                        Ok(Some(
                            Message::Chat { .. }
                            | Message::Party { .. }
                            | Message::Ping
                            | Message::PeerJoined { .. },
                        )) => {}
                        Ok(Some(_)) => {
                            // peer_left, room_closed, rejected...: something went wrong
                            if on && !stop.load(Ordering::Relaxed) {
                                counters.errors.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        Ok(None) | Err(_) => {
                            if !stop.load(Ordering::Relaxed) {
                                counters.errors.fetch_add(1, Ordering::Relaxed);
                            }
                            break;
                        }
                    }
                }
                latencies.lock().unwrap().extend(local);
            })
            .unwrap();
        readers.push(handle);
    }

    // ---- sender workers: each owns a share of the players and sends whatever is due
    let workers = 4.min(players.len().max(1));
    let mut shares: Vec<Vec<Player>> = (0..workers).map(|_| Vec::new()).collect();
    for (i, p) in players.into_iter().enumerate() {
        shares[i % workers].push(p);
    }
    let state_gap = Duration::from_secs_f64(1.0 / state_hz);
    let mut sender_handles = Vec::new();
    for mut share in shares {
        let counters = counters.clone();
        let measuring = measuring.clone();
        let stop = stop.clone();
        sender_handles.push(thread::spawn(move || {
            // Spread the players' first sends over one period so they don't all fire together
            // (real games aren't in step).
            let now = Instant::now();
            let n = share.len().max(1) as u32;
            for (i, p) in share.iter_mut().enumerate() {
                let i = i as u32;
                p.next_state = now + state_gap * i / n;
                p.next_ping = now + HEARTBEAT * i / n;
                p.next_chat = now + Duration::from_secs(30) * i / n;
                p.next_party = now + Duration::from_secs(60) * i / n;
            }
            let party: Vec<String> = (0..6).map(|i| to_hex(&[i as u8; 220])).collect();
            while !stop.load(Ordering::Relaxed) {
                let now = Instant::now();
                for p in share.iter_mut() {
                    let mut out: Vec<Message> = Vec::new();
                    if now >= p.next_state {
                        p.seq = p.seq.wrapping_add(1);
                        let time = (epoch.elapsed().as_micros() as u32).max(1);
                        out.push(Message::State { player_id: p.id, state: fake_state(p.seq), time });
                        p.next_state += state_gap;
                    }
                    if now >= p.next_ping {
                        out.push(Message::Ping);
                        p.next_ping += HEARTBEAT;
                    }
                    if now >= p.next_chat {
                        out.push(Message::Chat { player_id: p.id, text: "Nate waves at you!".to_string() });
                        p.next_chat += Duration::from_secs(30);
                    }
                    if now >= p.next_party {
                        out.push(Message::Party { player_id: p.id, pokemon: party.clone() });
                        p.next_party += Duration::from_secs(60);
                    }
                    for m in out {
                        let result = write_message(&mut p.stream, &m);
                        if measuring.load(Ordering::Relaxed) {
                            match m {
                                Message::State { .. } => {
                                    counters.states_sent.fetch_add(1, Ordering::Relaxed);
                                }
                                Message::Ping => {}
                                _ => {
                                    counters.other_sent.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                            counters.bytes_sent.fetch_add(wire_len(&m) as u64, Ordering::Relaxed);
                        }
                        if result.is_err() && !stop.load(Ordering::Relaxed) {
                            counters.errors.fetch_add(1, Ordering::Relaxed);
                            p.next_state += Duration::from_secs(3600); // give up on this one
                        }
                    }
                }
                thread::sleep(Duration::from_millis(1));
            }
            // dropping `share` closes our ends, which wakes the readers
        }));
    }

    // ---- measure
    thread::sleep(Duration::from_secs(2)); // settle
    let usage_start = relay_pid.as_deref().and_then(relay_usage);
    let mut peak_rss = 0.0f64;
    let mut peak_threads = 0u32;
    measuring.store(true, Ordering::Relaxed);
    let m0 = Instant::now();
    while m0.elapsed() < Duration::from_secs(seconds) {
        thread::sleep(Duration::from_secs(1));
        if let Some((_, rss, th)) = relay_pid.as_deref().and_then(relay_usage) {
            peak_rss = peak_rss.max(rss);
            peak_threads = peak_threads.max(th);
        }
    }
    measuring.store(false, Ordering::Relaxed);
    let elapsed = m0.elapsed().as_secs_f64();
    let usage_end = relay_pid.as_deref().and_then(relay_usage);
    stop.store(true, Ordering::Relaxed);
    for h in sender_handles {
        h.join().unwrap();
    }
    for h in readers {
        let _ = h.join();
    }

    let mut lat = latencies.lock().unwrap().clone();
    lat.sort_unstable();
    let sent = counters.states_sent.load(Ordering::Relaxed);
    let got = counters.states_received.load(Ordering::Relaxed);
    println!("--- {rooms} rooms, {state_hz} states/s per player, {elapsed:.0} s ---");
    println!(
        "states sent {sent}  received {got}  lost {} ({:.3}%)",
        sent as i64 - got as i64,
        100.0 * (sent as f64 - got as f64) / sent.max(1) as f64
    );
    println!(
        "latency ms: p50 {:.2}  p90 {:.2}  p99 {:.2}  p99.9 {:.2}  max {:.2}",
        percentile(&lat, 0.5),
        percentile(&lat, 0.9),
        percentile(&lat, 0.99),
        percentile(&lat, 0.999),
        percentile(&lat, 1.0)
    );
    println!("errors (hang-ups, write failures, room closed): {}", counters.errors.load(Ordering::Relaxed));
    println!(
        "traffic: players send {:.0} msg/s ({:.2} MB/s), relay sends back {:.2} MB/s",
        (sent + counters.other_sent.load(Ordering::Relaxed)) as f64 / elapsed,
        counters.bytes_sent.load(Ordering::Relaxed) as f64 / elapsed / 1e6,
        counters.bytes_received.load(Ordering::Relaxed) as f64 / elapsed / 1e6
    );
    if let (Some((c0, _, _)), Some((c1, rss, th))) = (usage_start, usage_end) {
        println!(
            "relay: CPU {:.1}% of one core, memory {:.1} MB (peak {:.1}), {} threads (peak {})",
            100.0 * (c1 - c0) / elapsed,
            rss,
            peak_rss.max(rss),
            th,
            peak_threads.max(th)
        );
    }
}
