//! Local co-op tests: a game hosting on this machine (`lan::Host`), others finding it
//! (`lan::Finder`) and joining, all over real UDP and TCP on this machine.
//!
//! Every test uses a discovery port of its own (not the real 7778), so the tests never meet a
//! real game on this network, nor each other while `cargo test` runs them side by side.

use coop_client::lan::{Finder, Host, LanGame};
use coop_client::Client;
use coop_protocol::{
    read_message, write_message, Facing, Gait, LanPacket, Message, PlayerState, RoomRequest, LAN_GAME,
    LAN_VERSION, OLDEST_PROTOCOL_VERSION, PROTOCOL_VERSION,
};
use std::io::BufReader;
use std::net::{TcpStream, UdpSocket};
use std::thread;
use std::time::{Duration, Instant};

/// A free UDP port for one test's discovery.
fn free_udp_port() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// Waits until `check` gives a value, failing after `secs` seconds.
///
/// Rust note: `impl FnMut() -> Option<T>` with a type parameter `T`: the closure decides what
/// comes back (a game, a peer...), and `wait` hands it to the caller.
fn wait<T>(what: &str, secs: u64, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(v) = check() {
            return v;
        }
        assert!(start.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn state(x: u16) -> PlayerState {
    PlayerState { zone: 427, x, z: 716, height: 0, facing: Facing::Left, gait: Gait::Walking, model: 231 }
}

#[test]
fn a_hosting_game_is_its_own_relay_and_stopping_closes_the_room() {
    let host = Host::start_on(0, 2, free_udp_port()).unwrap();
    let nate = Client::connect(&format!("127.0.0.1:{}", host.port()), "Nate").unwrap();
    assert!(nate.is_host());
    let rosa = Client::join(&format!("127.0.0.1:{}", host.port()), "Rosa", nate.room()).unwrap();
    wait("Nate to see Rosa", 3, || nate.peers().iter().any(|p| p.name == "Rosa").then_some(()));

    host.stop();
    let reason = wait("Rosa to hear the room closed", 3, || rosa.closed_reason());
    assert_eq!(reason, "The host stopped hosting");
    wait("Rosa's connection to end", 3, || (!rosa.is_connected()).then_some(()));
}

#[test]
fn a_finder_hears_the_host_and_two_players_join_it() {
    let lan_port = free_udp_port();
    let host = Host::start_on(0, 3, lan_port).unwrap();
    let finder = Finder::start_on(lan_port).unwrap();
    // nothing to announce before the hosting game has made its room
    thread::sleep(Duration::from_millis(1300));
    assert!(finder.games().is_empty(), "a host without a room announced itself");

    let nate = Client::connect(&format!("127.0.0.1:{}", host.port()), "Nate").unwrap();
    let game: LanGame = wait("the finder to hear Nate's game", 4, || {
        finder.games().into_iter().find(|g| g.room == nate.room())
    });
    assert_eq!(game.name, "Nate");
    assert_eq!(game.address.port(), host.port());
    assert_eq!((game.players, game.max_players), (1, 3));
    assert!(game.compatible());

    // two players join through what the finder heard, and everyone sees everyone move
    let rosa = Client::join(&game.address.to_string(), "Rosa", &game.room).unwrap();
    let hugh = Client::join(&game.address.to_string(), "Hugh", &game.room).unwrap();
    nate.send_state(&state(40)).unwrap();
    for (who, c) in [("Rosa", &rosa), ("Hugh", &hugh)] {
        wait(&format!("{who} to see Nate at x 40"), 3, || {
            c.play_states();
            c.peers()
                .iter()
                .any(|p| p.name == "Nate" && p.state.as_ref().is_some_and(|s| s.x == 40))
                .then_some(())
        });
    }
    // the announcement counts them
    wait("the finder to see 3 players", 4, || finder.games().into_iter().find(|g| g.players == 3));
}

#[test]
fn a_game_stops_being_listed_after_its_host_stops() {
    let lan_port = free_udp_port();
    let host = Host::start_on(0, 2, lan_port).unwrap();
    let nate = Client::connect(&format!("127.0.0.1:{}", host.port()), "Nate").unwrap();
    let finder = Finder::start_on(lan_port).unwrap();
    wait("the finder to hear the game", 4, || (!finder.games().is_empty()).then_some(()));
    drop(nate);
    host.stop();
    wait("the game to drop off the list", 7, || finder.games().is_empty().then_some(()));
}

#[test]
fn another_protocol_version_is_listed_as_incompatible_and_refused() {
    // a pretend host from another version of the game, answering questions on the discovery port
    let lan_port = free_udp_port();
    let fake = UdpSocket::bind(("0.0.0.0", lan_port)).unwrap();
    let host = Host::start_on(0, 2, free_udp_port()).unwrap(); // a real relay, to try the hello
    let relay_port = host.port();
    thread::spawn(move || {
        let mut buf = [0u8; 1100];
        while let Ok((n, from)) = fake.recv_from(&mut buf) {
            if let Some(LanPacket::Query { .. }) = LanPacket::from_bytes(&buf[..n]) {
                let old = LanPacket::Game {
                    game: LAN_GAME.into(),
                    lan: LAN_VERSION,
                    version: PROTOCOL_VERSION - 1, // (its game would refuse ours at the hello)
                    id: 7,
                    name: "Old".into(),
                    room: "ABCD".into(),
                    port: relay_port,
                    players: 1,
                    max_players: 2,
                };
                let _ = fake.send_to(&old.to_bytes(), from);
            }
        }
    });
    let finder = Finder::start_on(lan_port).unwrap();
    let game =
        wait("the finder to hear the old game", 4, || finder.games().into_iter().find(|g| g.name == "Old"));
    assert!(!game.compatible());

    // and a game too old for our relay that says hello to it is turned away with the reason
    let stream = TcpStream::connect(("127.0.0.1", relay_port)).unwrap();
    let mut writer = stream.try_clone().unwrap();
    write_message(
        &mut writer,
        &Message::Hello {
            version: OLDEST_PROTOCOL_VERSION - 1,
            name: "Old".into(),
            room: RoomRequest::Create,
        },
    )
    .unwrap();
    match read_message(&mut BufReader::new(stream)).unwrap() {
        Some(Message::Rejected { reason }) => assert!(reason.starts_with("Update Duotone"), "{reason}"),
        other => panic!("expected a rejection, got {other:?}"),
    }
}

#[test]
fn a_busy_relay_port_falls_back_to_another() {
    let first = Host::start_on(0, 2, free_udp_port()).unwrap();
    let second = Host::start_on(first.port(), 2, free_udp_port()).unwrap();
    assert_ne!(first.port(), second.port());
}
