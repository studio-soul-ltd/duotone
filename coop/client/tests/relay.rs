//! End-to-end tests: a real relay on this machine, real clients connecting to it over TCP.
//!
//! Rust note: files in `tests/` are *integration tests*. Each one is compiled as its own small
//! program that uses our crates from the outside, exactly like the emulator would.

use coop_client::Client;
use coop_protocol::{Facing, Gait, PlayerState};
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

/// Starts a relay on a free port and returns its address.
fn start_relay(max_players: usize) -> String {
    // Port 0 asks the operating system for any free port, so tests never clash with each other
    // or with a relay you have running.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    thread::spawn(move || coop_relay::serve(listener, max_players));
    address
}

/// Waits until `check` is true, failing the test after 3 seconds. Network messages take a
/// moment to arrive, so tests poll instead of checking once.
///
/// Rust note: `impl FnMut() -> bool` accepts any closure that takes nothing and returns a bool,
/// and may change the variables it captured (the chat test collects messages into a Vec).
/// There are three closure traits: `Fn` (only reads what it captured), `FnMut` (may change it)
/// and `FnOnce` (may use it up, so it can be called only once). Asking for the least strict one
/// that's enough (`FnMut` here) lets callers pass the most kinds of closure; the parameter must
/// then be `mut` to call it.
fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(3), "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn state(x: u16) -> PlayerState {
    PlayerState { zone: 427, x, z: 716, height: 0, facing: Facing::Left, gait: Gait::Walking, model: 231 }
}

#[test]
fn two_players_see_each_other_move() {
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    assert_ne!(nate.player_id(), rosa.player_id());

    // each learns about the other
    wait_for("Nate to see Rosa", || nate.peers().iter().any(|p| p.name == "Rosa"));
    wait_for("Rosa to see Nate", || rosa.peers().iter().any(|p| p.name == "Nate"));

    // Nate walks; Rosa sees his latest position
    nate.send_state(&state(36)).unwrap();
    nate.send_state(&state(37)).unwrap();
    // steps come out of Rosa's playout queue as she plays them (`play_states`, once a frame in the game)
    wait_for("Rosa to see Nate at x 37", || {
        rosa.play_states();
        rosa.peers().iter().any(|p| p.state.as_ref().is_some_and(|s| s.x == 37))
    });

    // the sender's number comes from the relay, so it's Nate's
    let seen = rosa.peers();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].id, nate.player_id());

    // Rosa leaves; Nate is told and stays (the room closes only when its host leaves)
    drop(rosa);
    wait_for("Nate to see Rosa leave", || nate.peers().is_empty());
    assert!(nate.is_connected());
}

#[test]
fn chats_reach_the_others_with_the_real_sender() {
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("Rosa to see Nate", || rosa.peers().iter().any(|p| p.name == "Nate"));
    nate.send_chat("Nate waves at you!").unwrap();
    // a long text is cut by the relay
    nate.send_chat(&"x".repeat(500)).unwrap();
    let mut got = Vec::new();
    wait_for("Rosa to get both chats", || {
        got.extend(rosa.take_chats());
        got.len() == 2
    });
    assert_eq!(got[0].text, "Nate waves at you!");
    assert_eq!(got[0].name, "Nate");
    assert_eq!(got[0].from, nate.player_id());
    assert_eq!(got[1].text.chars().count(), coop_protocol::MAX_CHAT);
    assert!(nate.take_chats().is_empty(), "the sender doesn't get its own chat back");
}

#[test]
fn parties_reach_the_others_and_bad_ones_are_refused() {
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("Rosa to see Nate", || rosa.peers().iter().any(|p| p.name == "Nate"));
    // a 220-byte "Pokemon" can't be anything but 220 bytes
    assert!(nate.send_party(&[vec![1u8; 10]]).is_err());
    let party = vec![vec![7u8; 220], vec![9u8; 220]];
    nate.send_party(&party).unwrap();
    wait_for("Rosa to get Nate's party", || rosa.peers().iter().any(|p| p.party == party));
}

#[test]
fn a_battle_start_reaches_the_partner() {
    use coop_protocol::BattleKind;
    let address = start_relay(2);
    let host = Client::connect(&address, "Nate").unwrap();
    let partner = Client::join(&address, "Rosa", host.room()).unwrap();
    wait_for("the partner to see the host", || partner.peers().iter().any(|p| p.name == "Nate"));
    // three wild Pokemon, or a short one, are refused before they're sent
    // (Rust note: `vec![x; 3]` clones x three times; an array `[x; 3]` would need `Copy`, which a
    // Vec isn't: it owns heap memory, so copying it must be an explicit `clone`)
    assert!(host.send_battle_start(1, BattleKind::WildTag, &vec![vec![0u8; 220]; 3], 0, false, 0).is_err());
    assert!(host.send_battle_start(1, BattleKind::WildTag, &[vec![0u8; 10]], 0, false, 0).is_err());
    let wild = vec![vec![1u8; 220], vec![2u8; 220]];
    host.send_battle_start(4, BattleKind::WildTag, &wild, 0, false, 0xBEEF).unwrap();
    let mut got = None;
    wait_for("the partner to get the start", || {
        got = partner.take_battle_start();
        got.is_some()
    });
    let got = got.unwrap();
    assert_eq!((got.from, got.battle, got.kind), (host.player_id(), 4, BattleKind::WildTag));
    assert_eq!(got.foes, wild);
    assert_eq!(got.guest_party, 0xBEEF, "the version of the partner's party it was built with");
    assert!(partner.take_battle_start().is_none(), "each start is handed out once");

    // a trainer battle: a lone trainer's whole team (four) and its ID (never 0)
    assert!(host
        .send_battle_start(5, BattleKind::TrainerTag, &vec![vec![0u8; 220]; 4], 0, false, 0)
        .is_err());
    let team: Vec<Vec<u8>> = (1..=4u8).map(|k| vec![k; 220]).collect();
    host.send_battle_start(5, BattleKind::TrainerTag, &team, 171, false, 0).unwrap();
    let mut got = None;
    wait_for("the partner to get the trainer battle", || {
        got = partner.take_battle_start();
        got.is_some()
    });
    let got = got.unwrap();
    assert_eq!((got.battle, got.kind, got.trainer), (5, BattleKind::TrainerTag, 171));
    assert_eq!(got.foes, team);
}

#[test]
fn each_game_hears_whether_the_other_is_busy() {
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("Rosa to see Nate", || rosa.peers().iter().any(|p| p.name == "Nate"));
    assert!(!rosa.peers()[0].busy, "free until they say otherwise");
    nate.send_busy(true).unwrap();
    wait_for("Nate busy", || rosa.peers().iter().any(|p| p.name == "Nate" && p.busy));
    nate.send_busy(false).unwrap();
    wait_for("Nate free again", || rosa.peers().iter().any(|p| p.name == "Nate" && !p.busy));
}

/// Protocol 20 (docs/MOVES_SCREEN.md "Co-op"): our Pokemon's move offer reaches the partner on a
/// busy, a name too long is cut by the relay, every later busy repeats it, and `None` clears it.
#[test]
fn the_partner_hears_who_is_choosing_a_move() {
    use coop_protocol::{Learning, MAX_LEARNING_NAME};
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("Rosa to see Nate", || rosa.peers().iter().any(|p| p.name == "Nate"));
    assert_eq!(rosa.peers()[0].learning, None, "not choosing until they say so");
    let pignite = Learning { species: 499, name: "Pignite".into() };
    nate.set_learning(Some(pignite.clone())).unwrap();
    wait_for("Rosa to hear Pignite", || rosa.peers()[0].learning.as_ref() == Some(&pignite));
    nate.send_busy(true).unwrap(); // a plain busy carries it on
    wait_for("Nate busy", || rosa.peers()[0].busy);
    assert_eq!(rosa.peers()[0].learning.as_ref(), Some(&pignite));
    nate.set_learning(Some(Learning { species: 1, name: "A".repeat(40) })).unwrap();
    wait_for("the long name, cut", || {
        rosa.peers()[0].learning.as_ref().is_some_and(|l| l.name.chars().count() == MAX_LEARNING_NAME)
    });
    nate.set_learning(None).unwrap();
    wait_for("the offer over", || rosa.peers()[0].learning.is_none());
}

/// Protocol 21: the tutorial our player is in reaches the partner on a busy (through the relay),
/// every later busy repeats it, and `None` clears it.
#[test]
fn the_partner_hears_who_is_in_a_tutorial() {
    use coop_protocol::Lesson;
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("Rosa to see Nate", || rosa.peers().iter().any(|p| p.name == "Nate"));
    assert_eq!(rosa.peers()[0].lesson, None, "no lesson until they say so");
    nate.set_lesson(Some(Lesson::PickFour)).unwrap();
    wait_for("Rosa to hear Pick four's lesson", || rosa.peers()[0].lesson == Some(Lesson::PickFour));
    nate.send_busy(true).unwrap(); // a plain busy carries it on
    wait_for("Nate busy", || rosa.peers()[0].busy);
    assert_eq!(rosa.peers()[0].lesson, Some(Lesson::PickFour));
    nate.set_lesson(None).unwrap();
    wait_for("the lesson over", || rosa.peers()[0].lesson.is_none());
}

/// A relay that counts a player as gone after `secs` seconds of silence.
fn start_relay_with_timeout(max_players: usize, secs: u64) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    thread::spawn(move || coop_relay::serve_with_timeout(listener, max_players, Duration::from_secs(secs)));
    address
}

#[test]
fn a_player_who_goes_silent_counts_as_gone() {
    use std::io::Write;
    let address = start_relay_with_timeout(2, 3);
    let nate = Client::connect(&address, "Nate").unwrap();
    // a "game" that says hello and then nothing ever again (like a laptop that went to sleep)
    let mut quiet = std::net::TcpStream::connect(&address).unwrap();
    let hello = format!(
        "{{\"type\":\"hello\",\"version\":{},\"name\":\"Rosa\",\"room\":{{\"kind\":\"join\",\"code\":\"{}\"}}}}\n",
        coop_protocol::PROTOCOL_VERSION,
        nate.room()
    );
    quiet.write_all(hello.as_bytes()).unwrap();
    wait_for("Nate to see Rosa", || nate.peers().iter().any(|p| p.name == "Rosa"));
    thread::sleep(Duration::from_secs(4)); // longer than the relay's 3 s
    assert!(nate.peers().is_empty(), "Rosa went quiet: dropped");
    assert!(nate.is_connected(), "Nate's pings keep Nate in");
}

#[test]
fn the_heartbeat_keeps_a_quiet_game_connected() {
    // 3 s of silence allowed, pings every 2 s: two games that send nothing else stay in
    let address = start_relay_with_timeout(2, 3);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    thread::sleep(Duration::from_secs(5));
    assert!(nate.is_connected() && rosa.is_connected());
    assert!(nate.peers().iter().any(|p| p.name == "Rosa"));
}

#[test]
fn a_declined_battle_reaches_the_host() {
    let address = start_relay(2);
    let host = Client::connect(&address, "Nate").unwrap();
    let partner = Client::join(&address, "Rosa", host.room()).unwrap();
    wait_for("the partner to see the host", || partner.peers().iter().any(|p| p.name == "Nate"));
    partner.send_battle_decline(7).unwrap();
    wait_for("the decline", || host.take_battle_decline() == Some(7));
    assert!(host.take_battle_decline().is_none(), "each decline is handed out once");
}

#[test]
fn a_full_game_turns_newcomers_away() {
    let address = start_relay(1);
    let first = Client::connect(&address, "Nate").unwrap();
    // Rust note: `match` on a Result to check the error; `Client` isn't printable with `{:?}`,
    // so we can't use `unwrap_err()` here.
    match Client::join(&address, "Rosa", first.room()) {
        Ok(_) => panic!("a second player got into a one-player game"),
        Err(e) => assert!(e.to_string().contains("full"), "unexpected error: {e}"),
    }
}

#[test]
fn a_wrong_room_code_is_turned_away() {
    let address = start_relay(2);
    let _host = Client::connect(&address, "Nate").unwrap();
    match Client::join(&address, "Rosa", "ZZZZ") {
        Ok(_) => panic!("joined a room that doesn't exist"),
        Err(e) => assert!(e.to_string().contains("no room"), "unexpected error: {e}"),
    }
}

#[test]
fn rooms_keep_their_players_apart() {
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let hilda = Client::connect(&address, "Hilda").unwrap();
    assert_ne!(nate.room(), hilda.room());
    assert!(nate.is_host() && hilda.is_host());
    let rosa = Client::join(&address, "Rosa", &nate.room().to_lowercase()).unwrap(); // any case works
    assert!(!rosa.is_host());
    wait_for("Nate to see Rosa", || nate.peers().iter().any(|p| p.name == "Rosa"));
    thread::sleep(Duration::from_millis(200));
    assert!(hilda.peers().is_empty(), "Hilda's room is a different one");
}

#[test]
fn the_hosts_settings_reach_a_late_joiner_and_closing_ends_the_room() {
    use coop_protocol::{Roller, RoomSettings};
    let address = start_relay(2);
    let host = Client::connect(&address, "Nate").unwrap();
    let mine = RoomSettings { wild_together: false, wild_roller: Roller::Either, ..RoomSettings::default() };
    host.send_settings(mine).unwrap();
    thread::sleep(Duration::from_millis(200)); // the relay has stored them before anyone joins
    let partner = Client::join(&address, "Rosa", host.room()).unwrap();
    wait_for("the partner to get the settings", || partner.settings() == mine);
    assert!(partner.send_settings(RoomSettings::default()).is_err(), "only the host decides");
    drop(host);
    wait_for("the room to close", || !partner.is_connected());
    assert_eq!(partner.closed_reason().as_deref(), Some("The host left the room"));
}

#[test]
fn nobody_can_connect_without_a_relay() {
    // bind and drop a listener to get a port that (almost certainly) nobody listens on
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    assert!(Client::connect(&format!("127.0.0.1:{port}"), "Nate").is_err());
}

#[test]
#[allow(clippy::undocumented_unsafe_blocks)] // (one SAFETY comment at the top covers the whole test)
fn the_c_api_works_end_to_end() {
    use coop_client::ffi::*;
    use std::ffi::{CStr, CString};
    use std::ptr;

    // SAFETY: (for the whole test) every pointer we pass is a live CString, a local buffer or
    // struct, or a client from coop_connect that we haven't disconnected yet.
    let address = CString::new(start_relay(2)).unwrap();
    let mut error = [0 as std::ffi::c_char; 128];
    let a = unsafe {
        coop_connect(address.as_ptr(), c"Nate".as_ptr(), ptr::null(), error.as_mut_ptr(), error.len())
    };
    assert!(!a.is_null());
    let mut code = [0 as std::ffi::c_char; 8];
    assert_eq!(unsafe { coop_room_code(a, code.as_mut_ptr(), code.len()) }, 1);
    assert_eq!(unsafe { coop_is_host(a) }, 1);
    let b = unsafe {
        coop_connect(address.as_ptr(), c"Rosa".as_ptr(), code.as_ptr(), error.as_mut_ptr(), error.len())
    };
    assert!(!b.is_null());
    assert_eq!(unsafe { coop_is_host(b) }, 0);
    // the host's settings reach the partner
    let set = CoopSettings { wild_together: 1, wild_roller: 2, trainers_together: 0, fast_forward: 1 };
    assert_eq!(unsafe { coop_send_settings(a, &set) }, 1);
    assert_eq!(unsafe { coop_send_settings(b, &set) }, 0, "the partner can't");
    wait_for("B to get A's settings", || {
        let mut got = CoopSettings::default();
        (unsafe { coop_settings(b, &mut got) }) == 1
            && got.wild_roller == 2
            && got.trainers_together == 0
            && got.fast_forward == 1
    });

    let mine = CoopState { zone: 427, x: 12, z: 34, model: 232, height: 4096, facing: 3, gait: 2 };
    assert_eq!(unsafe { coop_send_state(a, &mine) }, 1);
    wait_for("B to see A's state", || {
        let mut p = std::mem::MaybeUninit::<CoopPeer>::uninit();
        unsafe {
            coop_peer_count(b) == 1 && coop_peer(b, 0, p.as_mut_ptr()) == 1 && p.assume_init().has_state == 1
        }
    });
    let mut peer = std::mem::MaybeUninit::<CoopPeer>::uninit();
    assert_eq!(unsafe { coop_peer(b, 0, peer.as_mut_ptr()) }, 1);
    let peer = unsafe { peer.assume_init() };
    assert_eq!(
        (peer.state.x, peer.state.z, peer.state.facing, peer.state.model, peer.state.gait),
        (12, 34, 3, 232, 2)
    );
    assert_eq!(unsafe { CStr::from_ptr(peer.name.as_ptr()) }.to_str().unwrap(), "Nate");

    unsafe { coop_disconnect(a) };
    wait_for("B to see A leave", || unsafe { coop_peer_count(b) } == 0);
    unsafe { coop_disconnect(b) };
}

#[test]
fn the_c_structs_have_the_layout_the_header_says() {
    use coop_client::ffi::{CoopBattleStart, CoopPeer, CoopState};
    use std::mem::{offset_of, size_of};
    // These numbers are what a C compiler gives for the structs in include/coop.h (C rules: each
    // field starts at a multiple of its own size, and the struct's size is a multiple of its
    // largest field's). If they change, the header and src/ffi.rs no longer agree.
    //   CoopState: zone 0, x 2, z 4, model 6, height 8, facing 12, gait 13, (2 bytes padding) = 16
    //   CoopPeer:  id 0, has_state 1, (2 padding), state 4..20, name 20..52 = 52
    //   CoopBattleStart: battle 0, kind 4, level50 5, trainer 6, guest_party 8 = 12
    assert_eq!(size_of::<CoopState>(), 16);
    assert_eq!(offset_of!(CoopState, model), 6);
    assert_eq!(offset_of!(CoopState, height), 8);
    assert_eq!(offset_of!(CoopState, gait), 13);
    assert_eq!(size_of::<CoopPeer>(), 52);
    assert_eq!(offset_of!(CoopPeer, state), 4);
    assert_eq!(offset_of!(CoopPeer, name), 20);
    assert_eq!(size_of::<CoopBattleStart>(), 12);
    assert_eq!(offset_of!(CoopBattleStart, level50), 5);
    assert_eq!(offset_of!(CoopBattleStart, trainer), 6);
    assert_eq!(offset_of!(CoopBattleStart, guest_party), 8);
    //   CoopLanGame: address 0..64, name 64..96, room 96..104, version 104, age_ms 108, players 112,
    //                max_players 113, compatible 114, pad 115 = 116
    use coop_client::ffi::CoopLanGame;
    assert_eq!(size_of::<CoopLanGame>(), 116);
    assert_eq!(offset_of!(CoopLanGame, room), 96);
    assert_eq!(offset_of!(CoopLanGame, version), 104);
    assert_eq!(offset_of!(CoopLanGame, compatible), 114);
    //   CoopRunHere: owner 0, number 4, roll 8..16, dungeon 16, joined 18, rolled 19 = 20
    //   CoopRunOrders: join_owner 0, join_number 4, join_dungeon 8, help_dungeon 10,
    //                  help_roll 12..20, roll 20..28, rolled 28, pad 29..32 = 32
    use coop_client::ffi::{CoopRunHere, CoopRunOrders};
    assert_eq!(size_of::<CoopRunHere>(), 20);
    assert_eq!(offset_of!(CoopRunHere, dungeon), 16);
    assert_eq!(size_of::<CoopRunOrders>(), 32);
    assert_eq!(offset_of!(CoopRunOrders, help_dungeon), 10);
    assert_eq!(offset_of!(CoopRunOrders, help_roll), 12);
    assert_eq!(offset_of!(CoopRunOrders, roll), 20);
    assert_eq!(offset_of!(CoopRunOrders, rolled), 28);
}

// --- one dungeon run for two players (client/src/run.rs) --------------------------------------

/// A run that is on in dungeon 1, as the game would say it.
fn run_on(owner: u32, number: u32, joined: bool) -> Option<coop_protocol::RunSync> {
    use coop_protocol::{RunId, RunOn, RunSync};
    let on = Some(RunOn { dungeon: 1, run: RunId { owner, number }, joined, roll: None });
    Some(RunSync { on })
}

#[test]
fn a_run_is_joined_and_shared_across_a_real_relay() {
    use coop_protocol::{RunId, RunSync};
    const WOODS: u16 = 220;
    const JOIN: u16 = coop_client::dungeon::JOIN_ASK;
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    // one says it before its game shows its runs, the other after: both are heard
    nate.send_engine_on(true, 20, false).unwrap();
    nate.run_frame(run_on(100, 5, false));
    rosa.run_frame(Some(RunSync::default()));
    rosa.send_engine_on(true, 20, false).unwrap();

    nate.dungeon_frame(WOODS, true, 0, 0);
    wait_for("Rosa to be asked whether she joins", || {
        nate.dungeon_frame(WOODS, true, 0, 0);
        nate.run_frame(run_on(100, 5, false));
        rosa.run_frame(Some(RunSync::default()));
        // (a new number each time: a new ask)
        static ASK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let ask = ASK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        rosa.dungeon_frame(0, false, WOODS, ask) == 4
    });
    assert_eq!(rosa.dungeon_frame(0, false, WOODS | JOIN, 9999), 1);
    let orders = rosa.run_frame(Some(RunSync::default()));
    assert_eq!(orders.join, Some((1, RunId { owner: 100, number: 5 })));

    // both in it. Rosa's connection drops; Nate blacks out and goes in again meanwhile, on a new
    // run. Once she is back they are two runs: hers stands, and they fight apart
    let hers = run_on(100, 5, true);
    rosa.dungeon_frame(WOODS, true, 0, 0);
    rosa.run_frame(hers);
    assert!(!rosa.runs_apart(nate.player_id()));
    rosa.break_connection_for_test();
    let new = run_on(100, 6, false);
    wait_for("Rosa to hear of Nate's new run", || {
        // (as the emulator does for every arrival)
        let _ = nate.send_engine_on(true, 20, false);
        let _ = rosa.send_engine_on(true, 20, false); // (fails until she is back)
        nate.run_frame(new);
        rosa.run_frame(hers);
        rosa.runs_apart(nate.player_id())
    });
}

#[test]
fn a_game_from_before_the_runs_never_gets_one_and_stays_connected() {
    use coop_protocol::{read_message, write_message, Message, RoomRequest, RunSync};
    use std::io::{BufReader, Write};
    use std::net::TcpStream;
    // both ends by hand, so that the sender breaks the rule and sends a run to a game that never
    // said it reads them: the relay keeps it back
    let address = start_relay(2);
    let open = |version: u32, name: &str, room: RoomRequest| {
        let mut stream = TcpStream::connect(&address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        write_message(&mut stream, &Message::Hello { version, name: name.into(), room }).unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let welcome = read_message(&mut reader).unwrap().unwrap();
        let Message::Welcome { room, .. } = welcome else { panic!("not let in: {welcome:?}") };
        (stream, reader, room)
    };
    let (mut nate, mut to_nate, code) = open(coop_protocol::PROTOCOL_VERSION, "Nate", RoomRequest::Create);
    // 0.2.0's own words: protocol 22, and no `runs` in its engine message
    let (mut old, mut to_old, _) = open(22, "Old", RoomRequest::Join { code });
    old.write_all(b"{\"type\":\"engine\",\"player_id\":1,\"on\":true,\"panel\":true,\"level_cap\":20}\n")
        .unwrap();
    while !matches!(read_message(&mut to_nate).unwrap().unwrap(), Message::Engine { runs: false, .. }) {}
    write_message(&mut nate, &Message::RunSync { player_id: 0, run: RunSync::default() }).unwrap();
    write_message(&mut nate, &Message::Chat { player_id: 0, text: "after".into() }).unwrap();
    loop {
        match read_message(&mut to_old).unwrap().expect("still connected") {
            Message::RunSync { .. } => panic!("a message 0.2.0 doesn't know"),
            Message::Chat { .. } => break,
            _ => {}
        }
    }
}

// --- coming back, and slow players (protocol 14) ---------------------------------------------

/// Like `wait_for`, with a longer limit (for tests that wait out a grace time or fill buffers).
fn wait_long(what: &str, secs: u64, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn every_new_connection_in_the_room_is_an_arrival_for_the_others() {
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("both to see each other", || nate.arrivals() == 1 && rosa.arrivals() == 1);

    // (a drop too short to show in `peers` and `away`: the arrival still tells Nate that what he
    // sent meanwhile may be lost, and Rosa that Nate is here)
    rosa.break_connection_for_test();
    wait_for("Rosa's return, told to both", || nate.arrivals() == 2 && rosa.arrivals() == 2);
    assert!(nate.peers().iter().any(|p| p.name == "Rosa"));
}

#[test]
fn settings_changed_during_the_hosts_drop_reach_the_partner() {
    // (card 0pl6wz1d: the relay never heard of the change, and gave the host its old ones back)
    use coop_protocol::{Roller, RoomSettings};
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    let before = RoomSettings { wild_roller: Roller::Partner, ..RoomSettings::default() };
    nate.send_settings(before).unwrap();
    wait_for("Rosa to get the settings", || rosa.settings() == before);

    nate.break_connection_for_test();
    let after = RoomSettings { wild_together: false, wild_roller: Roller::Either, ..RoomSettings::default() };
    let _ = nate.send_settings(after); // (its connection is gone: the message is lost)
    wait_for("Rosa to get the change", || rosa.settings() == after);
    wait_for("Nate to be back", || !nate.is_reconnecting() && nate.arrivals() == 2);
    // (what the relay sent him on his return comes before this chat's answer)
    rosa.send_chat("changed").unwrap();
    wait_for("Nate to hear Rosa", || !nate.take_chats().is_empty());
    assert_eq!(nate.settings(), after, "his own change stands");
}

/// A "game" speaking the protocol by hand: sends a hello with this room request (JSON) and
/// returns the connection and the relay's first answer line.
fn raw_hello(address: &str, name: &str, room: &str) -> (std::net::TcpStream, String) {
    use std::io::{BufRead, Write};
    let mut stream = std::net::TcpStream::connect(address).unwrap();
    let hello = format!(
        "{{\"type\":\"hello\",\"version\":{},\"name\":\"{name}\",\"room\":{room}}}\n",
        coop_protocol::PROTOCOL_VERSION
    );
    stream.write_all(hello.as_bytes()).unwrap();
    let mut answer = String::new();
    std::io::BufReader::new(stream.try_clone().unwrap()).read_line(&mut answer).unwrap();
    (stream, answer)
}

#[test]
fn a_dropped_connection_comes_back_with_its_place() {
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("Nate to see Rosa", || nate.peers().iter().any(|p| p.name == "Rosa"));

    // the host's connection dies (no bye), like a phone put to sleep
    nate.break_connection_for_test();
    // Right after the break the client may not have noticed yet (still "connected", Rosa still
    // listed), and sends fail until the new connection is in place: so "back" = a send gets
    // through, with Rosa listed again.
    wait_for("Nate to be back", || {
        !nate.is_reconnecting()
            && nate.peers().iter().any(|p| p.name == "Rosa")
            && nate.send_chat("back!").is_ok()
    });
    wait_for("Rosa to see Nate again", || rosa.peers().iter().any(|p| p.name == "Nate"));
    assert!(rosa.is_connected(), "the host's room stayed open");
    assert!(nate.is_host() && nate.player_id() == 0, "same number, still the host");

    // and messages flow both ways again
    let mut heard = Vec::new();
    wait_for("Rosa to hear Nate", || {
        heard.extend(rosa.take_chats());
        heard.iter().any(|c| c.text == "back!" && c.from == 0)
    });
    rosa.send_chat("welcome back").unwrap();
    let mut heard = Vec::new();
    wait_for("Nate to hear Rosa", || {
        heard.extend(nate.take_chats());
        heard.iter().any(|c| c.text == "welcome back")
    });
}

#[test]
fn a_host_who_stays_away_closes_the_room() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        coop_relay::serve_with_options(listener, 2, Duration::from_secs(8), Duration::from_millis(800))
    });

    // a host that will vanish without a bye (and never rejoin)
    let (host, welcome) = raw_hello(&address, "Nate", r#"{"kind":"create"}"#);
    let code = welcome.split("\"room\":\"").nth(1).unwrap()[..4].to_string();
    let rosa = Client::join(&address, "Rosa", &code).unwrap();
    wait_for("Rosa to see Nate", || rosa.peers().iter().any(|p| p.name == "Nate"));
    drop(host);
    wait_for("Rosa to see Nate away", || rosa.away() == vec!["Nate".to_string()]);
    assert!(rosa.is_connected(), "the room waits for its host a while");
    wait_long("the room to close", 5, || !rosa.is_connected());
    assert_eq!(rosa.closed_reason().as_deref(), Some("The host left the room"));
}

#[test]
fn a_wrong_token_cannot_take_a_place() {
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let room = format!(r#"{{"kind":"rejoin","code":"{}","token":"not-the-token"}}"#, nate.room());
    let (_stream, answer) = raw_hello(&address, "Mallory", &room);
    assert!(answer.contains("rejected") && answer.contains("can't rejoin"), "unexpected answer: {answer}");
    thread::sleep(Duration::from_millis(100));
    assert!(nate.peers().is_empty());
}

#[test]
fn a_slow_player_does_not_hold_up_other_rooms() {
    let address = start_relay(2);
    // room 1: Nate and a player who never reads anything (their connection fills up)
    let nate = Client::connect(&address, "Nate").unwrap();
    let room = format!(r#"{{"kind":"join","code":"{}"}}"#, nate.room());
    let (_slowpoke, _) = raw_hello(&address, "Slowpoke", &room);
    wait_for("Nate to see Slowpoke", || nate.peers().iter().any(|p| p.name == "Slowpoke"));
    // room 2: two ordinary players
    let hilda = Client::connect(&address, "Hilda").unwrap();
    let ash = Client::join(&address, "Ash", hilda.room()).unwrap();
    wait_for("Ash to see Hilda", || ash.peers().iter().any(|p| p.name == "Hilda"));

    // Nate floods room 1 with parties (~2.7 KB each), far more than Slowpoke's connection holds
    // Rust note: `vec![x; n]` makes n copies of x (here six 220-byte Pokemon).
    let party = vec![vec![0u8; 220]; 6];
    let flood = thread::spawn(move || {
        for _ in 0..20_000 {
            if nate.send_party(&party).is_err() {
                break;
            }
        }
        nate
    });
    // meanwhile room 2 talks as quickly as ever
    for k in 0..5 {
        let sent = Instant::now();
        hilda.send_chat(&format!("hi {k}")).unwrap();
        let mut heard = Vec::new();
        wait_for("Ash to hear Hilda", || {
            heard.extend(ash.take_chats());
            !heard.is_empty()
        });
        assert!(sent.elapsed() < Duration::from_millis(500), "a chat took {:?}", sent.elapsed());
    }
    let nate = flood.join().unwrap();
    // and the relay hung up on Slowpoke (keeping their place in case they come back)
    wait_long("the relay to hang up on Slowpoke", 20, || nate.away() == vec!["Slowpoke".to_string()]);
}

#[test]
fn engine_battle_pieces_arrive_in_order_and_whole() {
    // protocol 15: a battle on the Host's battle engine (docs/BATTLE_ENGINE.md "Engine 5")
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("Rosa to see Nate", || rosa.peers().iter().any(|p| p.name == "Nate"));
    wait_for("Nate to see Rosa", || nate.peers().iter().any(|p| p.name == "Rosa"));

    // "battles on the engine are on here", and Rosa's level cap (protocol 22)
    rosa.send_engine_on(true, 17, false).unwrap();
    wait_for("Nate to hear Rosa can", || nate.peers().iter().any(|p| p.name == "Rosa" && p.engine));
    assert!(nate.peers().iter().any(|p| p.name == "Rosa" && p.level_cap == 17 && !p.level_cap_off));
    // a new cap (a badge won) is said again
    rosa.send_engine_on(true, 23, false).unwrap();
    wait_for("Nate to hear Rosa's new cap", || {
        nate.peers().iter().any(|p| p.name == "Rosa" && p.level_cap == 23)
    });

    // the host's requests: many pieces, each must arrive, in order, as sent
    for n in 0..200 {
        nate.send_engine(9, &format!("{{\"type\":\"request\",\"seq\":{n}}}")).unwrap();
    }
    let mut got = Vec::new();
    wait_for("every piece", || {
        while let Some(m) = rosa.next_engine() {
            got.push(m);
        }
        got.len() == 200
    });
    for (n, m) in got.iter().enumerate() {
        assert_eq!(m.battle, 9);
        assert_eq!(m.from, nate.player_id());
        assert_eq!(m.body, format!("{{\"type\":\"request\",\"seq\":{n}}}"));
    }
    // a piece over the limit isn't sent at all
    assert!(nate.send_engine(9, &"x".repeat(coop_protocol::MAX_ENGINE_BODY + 1)).is_err());

    // a VS challenge and its answer
    rosa.send_vs_ask(4, true).unwrap();
    let mut ask = None;
    wait_for("the challenge", || {
        ask = nate.take_vs_ask();
        ask.is_some()
    });
    assert_eq!(ask.map(|a| (a.battle, a.yes)), Some((4, true)));
    nate.send_vs_answer(4, true).unwrap();
    let mut answer = None;
    wait_for("the answer", || {
        answer = rosa.take_vs_answer();
        answer.is_some()
    });
    assert_eq!(answer.map(|a| (a.battle, a.yes)), Some((4, true)));

    // a VS start carries no foes and travels only on the engine
    nate.send_battle_start(4, coop_protocol::BattleKind::Versus, &[], 0, true, 0).unwrap();
    let mut start = None;
    wait_for("the VS start", || {
        start = rosa.take_battle_start();
        start.is_some()
    });
    let start = start.unwrap();
    assert!(start.level50 && start.foes.is_empty());
    assert!(nate
        .send_battle_start(5, coop_protocol::BattleKind::Versus, &[vec![0u8; 220]], 0, true, 0)
        .is_err());
}

/// Protocol 19 removed the link battle's messages and reshaped `battle_start`: a game speaking an
/// older version is refused at its hello, with the versions in the reason (the game shows it).
/// `engine`'s `panel` (16) and `affixes` (17) are still said by every game.
#[test]
fn a_game_older_than_19_is_refused_and_a_19_game_says_panel_and_affixes() {
    use std::io::{BufRead, Write};
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let mut old = std::net::TcpStream::connect(&address).unwrap();
    let hello = format!(
        "{{\"type\":\"hello\",\"version\":18,\"name\":\"Rosa\",\"room\":{{\"kind\":\"join\",\"code\":\"{}\"}}}}\n",
        nate.room()
    );
    old.write_all(hello.as_bytes()).unwrap();
    let mut answer = String::new();
    std::io::BufReader::new(old).read_line(&mut answer).unwrap();
    assert!(answer.contains("rejected") && answer.contains("speaks 18"), "{answer}");

    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    rosa.send_engine_on(true, 0, false).unwrap();
    wait_for("Nate to hear Rosa's engine", || {
        nate.peers().iter().any(|p| p.name == "Rosa" && p.engine && p.engine_panel && p.engine_affixes)
    });
}

/// Protocol 18, one player per dungeon (docs/COOP.md "Dungeons: one player at a time"): through a
/// real relay, two games asking for the same dungeon at the same moment get exactly one "go"; the
/// other is refused while the first holds it, and gets in once it's let go.
#[test]
fn only_one_game_gets_into_a_dungeon() {
    const WOODS: u16 = 220;
    let address = start_relay(2);
    let nate = Client::connect(&address, "Nate").unwrap();
    let rosa = Client::join(&address, "Rosa", nate.room()).unwrap();
    wait_for("both to see each other", || !nate.peers().is_empty() && !rosa.peers().is_empty());
    // a few quiet frames, so each has heard the other's (empty) claim
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(200) {
        nate.dungeon_frame(0, false, 0, 0);
        rosa.dungeon_frame(0, false, 0, 0);
        thread::sleep(Duration::from_millis(5));
    }
    // both ask at once (as fast as the emulator's frames would)
    let (mut a, mut b) = (0, 0);
    let start = Instant::now();
    while (a == 0 || b == 0) && start.elapsed() < Duration::from_secs(3) {
        if a == 0 {
            a = nate.dungeon_frame(0, false, WOODS, 1);
        }
        if b == 0 {
            b = rosa.dungeon_frame(0, false, WOODS, 1);
        }
        thread::sleep(Duration::from_millis(5));
    }
    let mut answers = [a, b];
    answers.sort();
    assert_eq!(answers, [1, 2], "one goes in (1), the other is refused (2): Nate {a}, Rosa {b}");
    let (inside, outside) = if a == 1 { (&nate, &rosa) } else { (&rosa, &nate) };

    // the one inside holds it; the other asks again and is refused
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(200) {
        inside.dungeon_frame(WOODS, true, 0, 0);
        outside.dungeon_frame(0, false, 0, 0);
        thread::sleep(Duration::from_millis(5));
    }
    let mut again = 0;
    let start = Instant::now();
    while again == 0 && start.elapsed() < Duration::from_secs(3) {
        inside.dungeon_frame(WOODS, true, 0, 0);
        again = outside.dungeon_frame(0, false, WOODS, 2);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(again, 2, "refused while the other is inside");

    // they come out and walk away: open
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(200) {
        inside.dungeon_frame(0, false, 0, 0);
        outside.dungeon_frame(0, false, 0, 0);
        thread::sleep(Duration::from_millis(5));
    }
    let mut last = 0;
    let start = Instant::now();
    while last == 0 && start.elapsed() < Duration::from_secs(3) {
        inside.dungeon_frame(0, false, 0, 0);
        last = outside.dungeon_frame(0, false, WOODS, 3);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(last, 1, "in once the other has left");
}
