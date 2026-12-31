//! # Local co-op: hosting a game on this device, and finding games on the same Wi-Fi
//!
//! Over the internet both games connect to a relay running on some computer (`coop-relay`). On
//! one Wi-Fi network that isn't needed: one game **hosts**, which means it runs the relay itself
//! on background threads ([`Host`]) and connects to it like any other player (at 127.0.0.1); the
//! others **find** it ([`Finder`]) and connect to its address.
//!
//! ```text
//!   phone A (hosting)                         phone B
//!   ┌───────────────────────┐   "anyone hosting?" (UDP broadcast, port 7778)
//!   │ relay (Host)  ◄───────┼───────────────────── Finder
//!   │   ▲  announcer ───────┼──► "Nate, room KQ4M, port 7777" (every second + in answer)
//!   │   │ 127.0.0.1         │                      │
//!   │ game A's Client       │   TCP 7777            ▼
//!   └───────────────────────┘ ◄──────────────── game B's Client (joins room KQ4M)
//! ```
//!
//! ## How finding works (docs/COOP.md "Local co-op")
//!
//! Discovery packets are UDP datagrams holding one JSON object ([`LanPacket`]). UDP needs no
//! connection: a datagram sent to the **broadcast** address 255.255.255.255 reaches every device
//! on the local network that listens on that port, and one sent to a **multicast** group reaches
//! those that joined the group. Routers never pass either on to the internet, which is what we
//! want here.
//!
//! - The host listens on [`LAN_PORT`] (7778) and answers every [`LanPacket::Query`] with a
//!   [`LanPacket::Game`] sent straight back to the asker. It also announces itself to everyone
//!   once a second, so a finder that can only listen still hears it.
//! - A finder asks once a second (broadcast, multicast, this machine, and any address it was
//!   told to try with [`Finder::probe`]) and lists every game it hears from in the last few
//!   seconds. The host's address is where its packet came from; the packet gives the relay port
//!   and the room code.
//!
//! Each finder asks from a port of its own and hears answers there, so several games on one
//! machine can look at once; it also listens on 7778 when that's free, for the announcements.
//!
//! Rust note: this module uses only the standard library (`std::net::UdpSocket`): no extra
//! crates.

use coop_protocol::{
    LanPacket, LAN_GAME, LAN_GROUP, LAN_PORT, LAN_VERSION, MAX_LAN_PACKET, PROTOCOL_VERSION,
};
use coop_relay::Server;
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// How often a host announces itself and a finder asks.
pub const ANNOUNCE_EVERY: Duration = Duration::from_secs(1);

/// A game not heard from for this long drops off the list (it stopped hosting, or left the Wi-Fi).
pub const FORGET_AFTER: Duration = Duration::from_secs(4);

/// How long a background thread waits for a datagram before checking whether it should stop or
/// send something (so stopping takes at most this long).
const TICK: Duration = Duration::from_millis(100);

/// This device's address on the local network (what other devices connect to), if it has one.
///
/// Rust note: "connecting" a UDP socket sends nothing; it only asks the operating system which
/// of this device's addresses it would send from to reach that address. Any address outside
/// the LAN gives the Wi-Fi's one (the route out); the private ones work without internet access.
pub fn lan_address() -> Option<Ipv4Addr> {
    for target in ["8.8.8.8:53", "10.255.255.254:9", "192.168.255.254:9", "172.31.255.254:9"] {
        let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else { return None };
        if socket.connect(target).is_err() {
            continue;
        }
        if let Ok(SocketAddr::V4(local)) = socket.local_addr() {
            let ip = *local.ip();
            if !ip.is_unspecified() && !ip.is_loopback() {
                return Some(ip);
            }
        }
    }
    None
}

/// True for an address in Tailscale's range, the 100.64/10 block (the carrier-grade NAT block it uses).
pub fn is_tailscale(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

/// True for an address of a home network. Not this machine (127.x), Tailscale's or the internet's.
pub fn is_home_network(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

/// Tailscale's own service address, the same on every Tailscale network (written as numbers).
const TAILSCALE_SERVICE: Ipv4Addr = Ipv4Addr::new(100, 100, 100, 100);

/// This device's Tailscale address (100.x.y.z), if Tailscale is up.
///
/// Rust note: the same trick as [`lan_address`]: ask the operating system which address it would
/// send from to reach Tailscale's own service address ("Quad100", `TAILSCALE_SERVICE`, which only a running Tailscale
/// routes). With Tailscale off the route goes out of the Wi-Fi, and its address isn't in
/// Tailscale's range, so the answer is None. Nothing is sent.
pub fn tailscale_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect(SocketAddr::from((TAILSCALE_SERVICE, 53))).ok()?;
    match socket.local_addr() {
        Ok(SocketAddr::V4(local)) if is_tailscale(*local.ip()) => Some(*local.ip()),
        _ => None,
    }
}

/// Where discovery packets go: plain broadcast, our own network's broadcast address (guessing
/// the usual /24 home network: some systems send 255.255.255.255 out of only one network card),
/// the multicast group, and this machine (another game here).
fn everyone(port: u16) -> Vec<SocketAddr> {
    let mut targets = vec![
        SocketAddr::from((Ipv4Addr::BROADCAST, port)),
        SocketAddr::from((LAN_GROUP, port)),
        SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
    ];
    if let Some(ip) = lan_address() {
        let [a, b, c, _] = ip.octets();
        targets.push(SocketAddr::from((Ipv4Addr::new(a, b, c, 255), port)));
    }
    targets
}

/// A UDP socket for discovery: on `port` if it's free (else any port, when `fallback`), with
/// broadcast allowed, in the multicast group, and waking up every [`TICK`].
fn discovery_socket(port: u16, fallback: bool) -> io::Result<(UdpSocket, bool)> {
    let (socket, on_port) = match UdpSocket::bind(("0.0.0.0", port)) {
        Ok(s) => (s, true),
        Err(_) if fallback => (UdpSocket::bind("0.0.0.0:0")?, false),
        Err(e) => return Err(e),
    };
    socket.set_broadcast(true)?;
    socket.set_read_timeout(Some(TICK))?;
    // Joining the group can fail on a network card without multicast; broadcast still works.
    let _ = socket.join_multicast_v4(&LAN_GROUP, &Ipv4Addr::UNSPECIFIED);
    Ok((socket, on_port))
}

/// Sends a packet to each target, ignoring failures (one unreachable target, e.g. no multicast
/// route, shouldn't stop the others).
fn send_all(socket: &UdpSocket, packet: &LanPacket, targets: &[SocketAddr]) {
    let bytes = packet.to_bytes();
    for t in targets {
        let _ = socket.send_to(&bytes, t);
    }
}

/// 64 random-enough bits (the relay's trick: the standard library's hash seeds are random).
fn random_id() -> u64 {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(Instant::now().elapsed().as_nanos() ^ std::process::id() as u128);
    h.finish()
}

/// A background thread with a stop flag, stopped and waited for when dropped.
struct Worker {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Runs `body` on a new thread, handing it the stop flag to check.
    ///
    /// Rust note: `F: FnOnce(...) + Send + 'static` says what a thread's closure must be: called
    /// once, safe to move to another thread (`Send`), and owning everything it uses (`'static`:
    /// no borrowed references that could outlive their owner).
    fn spawn<F>(body: F) -> Worker
    where
        F: FnOnce(Arc<AtomicBool>) + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        Worker { stop, thread: Some(thread::spawn(move || body(flag))) }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A game hosted on this device: the relay, running inside the program, and its announcer.
///
/// The hosting game then connects to it like everyone else:
/// `Client::connect(&format!("127.0.0.1:{}", host.port()), "Nate")` creates the room, and the
/// announcer starts telling the network about it (the first open room, with its host's name).
/// Dropping the `Host` (or [`Host::stop`]) closes the room and stops both.
pub struct Host {
    // Rust note: fields are dropped in the order they're written, so the announcer stops before
    // the relay does.
    _announcer: Worker,
    server: Arc<Server>,
    lan_port: u16,
    on_lan_port: bool,
}

impl Host {
    /// Starts hosting: the relay on TCP `port` of every network card (or any free port if that
    /// one is taken: the announcements say which), rooms of up to `max_players`, announced on
    /// [`LAN_PORT`].
    pub fn start(port: u16, max_players: usize) -> io::Result<Host> {
        Host::start_on(port, max_players, LAN_PORT)
    }

    /// [`Host::start`] announcing on another discovery port (tests use their own, so they never
    /// meet a real game on this network, nor each other).
    pub fn start_on(port: u16, max_players: usize, lan_port: u16) -> io::Result<Host> {
        let server = match Server::start(&format!("0.0.0.0:{port}"), max_players) {
            Ok(s) => s,
            Err(_) if port != 0 => Server::start("0.0.0.0:0", max_players)?,
            Err(e) => return Err(e),
        };
        let server = Arc::new(server);
        // Another game hosting on this machine may have the discovery port: then we can't hear
        // questions, but our announcements still reach everyone.
        let (socket, on_lan_port) = discovery_socket(lan_port, true)?;
        let id = random_id();
        let relay = Arc::clone(&server);
        let announcer = Worker::spawn(move |stop| announce(socket, &relay, id, lan_port, &stop));
        Ok(Host { _announcer: announcer, server, lan_port, on_lan_port })
    }

    /// The relay's TCP port (what the others connect to, at this device's [`lan_address`]).
    pub fn port(&self) -> u16 {
        self.server.port()
    }

    /// The discovery port, and whether we listen on it (false: another game here has it, so we
    /// only announce).
    pub fn lan_port(&self) -> (u16, bool) {
        (self.lan_port, self.on_lan_port)
    }

    /// Stops hosting: everyone in the room hears it closed.
    pub fn stop(self) {
        // Rust note: taking `self` by value and doing nothing drops it, which runs the fields'
        // `Drop`s: the announcer's thread stops, then the relay (once its last `Arc` is gone).
    }
}

/// The announcer's loop: answer questions, and tell everyone once a second.
fn announce(socket: UdpSocket, server: &Server, id: u64, lan_port: u16, stop: &AtomicBool) {
    let mut buf = [0u8; MAX_LAN_PACKET + 1];
    let mut targets = everyone(lan_port);
    let mut last: Option<Instant> = None;
    let mut ticks = 0u32;
    while !stop.load(Ordering::Relaxed) {
        // The packet describing us now: the first open room (none before the hosting game has
        // created it, and then there's nothing to announce yet).
        let packet = server.rooms().into_iter().next().map(|room| LanPacket::Game {
            game: LAN_GAME.into(),
            lan: LAN_VERSION,
            version: PROTOCOL_VERSION,
            id,
            name: room.host_name,
            room: room.code,
            port: server.port(),
            players: room.players.min(255) as u8,
            max_players: room.max_players.min(255) as u8,
        });
        if let Some(p) = &packet {
            if last.is_none_or(|t| t.elapsed() >= ANNOUNCE_EVERY) {
                // the network may change (Wi-Fi joined later): look again every 10 announcements
                ticks += 1;
                if ticks.is_multiple_of(10) {
                    targets = everyone(lan_port);
                }
                send_all(&socket, p, &targets);
                last = Some(Instant::now());
            }
        }
        // Rust note: `recv_from` waits up to the read timeout (TICK) and then fails with
        // `WouldBlock` / `TimedOut`; we just go round again.
        if let Ok((n, from)) = socket.recv_from(&mut buf) {
            if let (Some(LanPacket::Query { .. }), Some(p)) = (LanPacket::from_bytes(&buf[..n]), &packet) {
                let _ = socket.send_to(&p.to_bytes(), from);
            }
        }
    }
}

/// A game found on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanGame {
    /// where to connect: the host's address and relay port, "192.168.1.20:7777"
    pub address: SocketAddr,
    /// the host player's name
    pub name: String,
    pub room: String,
    pub players: u8,
    pub max_players: u8,
    /// the host's protocol version ([`LanGame::compatible`])
    pub version: u32,
    /// how long ago we last heard from it
    pub age: Duration,
}

impl LanGame {
    /// Whether this game can join it: the host's game is the relay, one of an earlier version refuses
    /// ours at the hello, and what a later one takes we can't know.
    pub fn compatible(&self) -> bool {
        self.version == PROTOCOL_VERSION
    }
}

/// What the finder's thread knows: every game heard, by its id, and when.
#[derive(Default)]
struct Heard {
    games: HashMap<u64, (LanGame, Instant)>,
    /// extra addresses to ask directly ([`Finder::probe`])
    probes: Vec<IpAddr>,
}

/// Looks for games hosted on the local network, on a background thread, until dropped.
pub struct Finder {
    heard: Arc<Mutex<Heard>>,
    _worker: Worker,
}

impl Finder {
    /// Starts looking (asking on [`LAN_PORT`]).
    pub fn start() -> io::Result<Finder> {
        Finder::start_on(LAN_PORT)
    }

    /// [`Finder::start`] on another discovery port (tests).
    pub fn start_on(lan_port: u16) -> io::Result<Finder> {
        // Asking from a port of our own: the answers come back there, whoever else is on this
        // machine. Also listening on the discovery port, if it's free, for the announcements
        // (only one program on a machine can have it; a host here keeps answering us either way).
        let (asker, _) = discovery_socket(0, false)?;
        let mut sockets = vec![asker];
        if let Ok((listener, _)) = discovery_socket(lan_port, false) {
            sockets.push(listener);
        }
        for s in &sockets {
            s.set_read_timeout(Some(TICK / 2))?;
        }
        let heard = Arc::new(Mutex::new(Heard::default()));
        let shared = Arc::clone(&heard);
        let worker = Worker::spawn(move |stop| find(&sockets, &shared, lan_port, &stop));
        Ok(Finder { heard, _worker: worker })
    }

    /// Also asks this address directly every second: for networks that drop broadcasts, when
    /// the player typed the host's address.
    pub fn probe(&self, ip: IpAddr) {
        let mut h = self.heard.lock().unwrap();
        if !h.probes.contains(&ip) {
            h.probes.push(ip);
        }
    }

    /// The games heard from in the last [`FORGET_AFTER`], by host name.
    pub fn games(&self) -> Vec<LanGame> {
        let h = self.heard.lock().unwrap();
        let mut games: Vec<LanGame> = h
            .games
            .values()
            .filter(|(_, when)| when.elapsed() < FORGET_AFTER)
            .map(|(g, when)| LanGame { age: when.elapsed(), ..g.clone() })
            .collect();
        // Rust note: `sort_by` with a closure comparing two items; `then_with` breaks ties.
        games.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.room.cmp(&b.room)));
        games
    }
}

/// The finder's loop: ask everyone once a second, write down every answer.
fn find(sockets: &[UdpSocket], heard: &Mutex<Heard>, lan_port: u16, stop: &AtomicBool) {
    let mut buf = [0u8; MAX_LAN_PACKET + 1];
    let query = LanPacket::query();
    let mut targets = everyone(lan_port);
    let mut last: Option<Instant> = None;
    let mut asked = 0u32;
    while !stop.load(Ordering::Relaxed) {
        if last.is_none_or(|t| t.elapsed() >= ANNOUNCE_EVERY) {
            asked += 1;
            if asked.is_multiple_of(10) {
                targets = everyone(lan_port);
            }
            let probes: Vec<SocketAddr> =
                heard.lock().unwrap().probes.iter().map(|ip| SocketAddr::new(*ip, lan_port)).collect();
            send_all(&sockets[0], &query, &targets);
            send_all(&sockets[0], &query, &probes);
            last = Some(Instant::now());
        }
        for socket in sockets {
            if let Ok((n, from)) = socket.recv_from(&mut buf) {
                note(heard, &buf[..n], from);
            }
        }
    }
}

/// Writes down a game from a datagram that came from `from` (anything else is ignored).
fn note(heard: &Mutex<Heard>, datagram: &[u8], from: SocketAddr) {
    // Rust note: `let ... else` with a pattern for one enum variant: anything else (a query
    // from another finder, junk) is ignored.
    let Some(LanPacket::Game { version, id, name, room, port, players, max_players, .. }) =
        LanPacket::from_bytes(datagram)
    else {
        return;
    };
    let mut h = heard.lock().unwrap();
    let mut address = SocketAddr::new(from.ip(), port);
    // The same game heard through 127.0.0.1 and through the Wi-Fi (it runs on this machine): once
    // the Wi-Fi address was heard it stays, as the one to show. Until then it's 127.0.0.1, so which
    // one a quick player joins depends on which packet came first. Both work, except on a Mac that
    // hasn't allowed us on the local network: there only 127.0.0.1 does (docs/COOP.md "The Mac's
    // Local Network setting").
    if let Some((old, _)) = h.games.get(&id) {
        if from.ip().is_loopback() && !old.address.ip().is_loopback() {
            address.set_ip(old.address.ip());
        }
    }
    let game = LanGame {
        address,
        name: name.chars().take(31).collect(),
        room,
        players,
        max_players,
        version,
        age: Duration::ZERO,
    };
    h.games.insert(id, (game, Instant::now()));
}

#[cfg(test)]
mod tests {
    #[test]
    fn tailscale_range() {
        use super::is_tailscale;
        use std::net::Ipv4Addr;
        assert!(is_tailscale(Ipv4Addr::new(100, 101, 102, 103)));
        assert!(is_tailscale(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(is_tailscale(Ipv4Addr::new(100, 127, 255, 254)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 63, 0, 1)));
        assert!(!is_tailscale(Ipv4Addr::new(192, 168, 1, 20)));
    }

    #[test]
    fn home_network_range() {
        for home in [[192, 168, 1, 20], [10, 0, 0, 9], [172, 16, 0, 2], [172, 31, 255, 254], [169, 254, 7, 7]]
        {
            assert!(is_home_network(Ipv4Addr::from(home)), "{home:?}");
        }
        for other in [[127, 0, 0, 1], [100, 101, 102, 103], [172, 32, 0, 1], [1, 2, 3, 4]] {
            assert!(!is_home_network(Ipv4Addr::from(other)), "{other:?}");
        }
    }

    use super::*;

    #[test]
    fn everyone_includes_broadcast_multicast_and_this_machine() {
        let t = everyone(LAN_PORT);
        assert!(t.contains(&SocketAddr::from((Ipv4Addr::BROADCAST, LAN_PORT))));
        assert!(t.contains(&SocketAddr::from((LAN_GROUP, LAN_PORT))));
        assert!(t.contains(&SocketAddr::from((Ipv4Addr::LOCALHOST, LAN_PORT))));
    }

    #[test]
    fn hosts_get_different_ids() {
        assert_ne!(random_id(), random_id());
    }
}
