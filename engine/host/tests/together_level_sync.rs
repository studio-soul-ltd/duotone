//! **Level sync** in a **Battle together** (docs/PARTY_TIER.md "Built: branch 4"; docs/COOP.md
//! "The partner's level cap"): each player's Pokémon above **their own** level cap battle at it.
//! The host knows the guest's cap before the battle from the guest's coop `engine` message
//! (protocol 22: `RemoteSetup::guest_cap`); an older guest says none and its Pokémon battle at
//! their own levels. Two pretend games (tests/pretend/shared.rs); the one-game rule is in
//! tests/level_sync.rs. Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine_host::Guest;
use duo_engine_host::host::*;
use duo_engine_host::level_sync::{self, PlayerCap};

mod pretend;
use pretend::pair::*;
use pretend::shared::*;

/// The host's game and the guest's for a wild battle together: the host's party (IDs 0-) and the
/// guest's (IDs 6- on the host's game, 0- on its own), against a Patrat and a Lillipup, each
/// player's level cap as its relay says it.
fn games(host_party: &[GameMon], guest_party: &[GameMon], host_cap: u32, guest_cap: u32) -> (Game, Game) {
    let with_ids = |p: &[GameMon], from: u8| -> Vec<GameMon> {
        p.iter().enumerate().map(|(k, m)| GameMon { id: from + k as u8, ..m.clone() }).collect()
    };
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let mut hg = Game::together(with_ids(host_party, 0), wild(), with_ids(guest_party, 6), vec![1, 0]);
    let mut gg = Game::together(with_ids(guest_party, 0), wild(), with_ids(host_party, 6), vec![1, 0]);
    hg.level_cap = host_cap;
    gg.level_cap = guest_cap;
    (hg, gg)
}

fn levels(g: &Game, client: usize) -> Vec<u8> {
    g.mons[client].iter().map(|m| m.level).collect()
}

#[test]
fn a_battle_together_syncs_each_player_to_their_own_cap() {
    // the host's cap 15, the guest's 18 (said in its `engine` message). The host's Tepig Lv 20
    // battles at 15, the guest's Snivy Lv 25 at 18 (not the host's 15); the ones below their cap
    // keep their levels. Both games show the same, each by its own numbers.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let guest_cap = PlayerCap { level_cap: 18, off: false };
    let mut host = shared_with_cap(&engine, &data, SETUP_WILD, RemoteKind::Together, guest_cap);
    host.set_guest_affixes(true); // (the guest's "Synced" marks travel in the affix piece)
    let mut guest = Guest::new();
    let (mut hg, mut gg) = games(&[tepig(0, 20), cottonee(1, 12)], &[snivy(0, 25), oshawott(1, 14)], 15, 18);
    let mut guest_marks = Vec::new();
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        if guest_marks.is_empty() {
            guest_marks = guest.level_sync_marked();
        }
        assert!(host.level_sync_marked().len() <= 2);
    });
    let log = host.take_log().join("\n");
    assert_eq!(levels(&hg, 0), [15, 12], "the host's own at the host's cap\n{log}");
    assert_eq!(levels(&hg, 2), [18, 14], "the guest's on the host's game at the guest's cap");
    assert_eq!(levels(&gg, 0), [18, 14], "the guest's own game: its own cap");
    assert_eq!(levels(&gg, 2), [15, 12], "the host's on the guest's game");
    assert!(
        log.contains("level sync: Snivy (ID 6) Lv 25 battles at Lv 18 (the partner's level cap)"),
        "{log}"
    );
    // the marks: the host's game names its IDs, the guest's its own (Tepig is 6 there)
    assert_eq!(host.level_sync_marked(), [0, 6]);
    assert_eq!(guest_marks, [0, 6], "{log}");
    // each game's end: its synced Pokémon's HP on its real scale
    let (_, _, hm) = end_of(&hg);
    let (_, _, gm) = end_of(&gg);
    for (end, game, real) in [(&hm, &hg, tepig(0, 20)), (&gm, &gg, snivy(0, 25))] {
        let e = end.iter().find(|e| e.id == 0).expect("the synced one's end");
        let shown = &game.mons[0][0];
        let start = level_sync::synced_hp(real.hp, real.max_hp, shown.max_hp);
        let want = if shown.hp == start {
            real.hp
        } else {
            level_sync::synced_hp(shown.hp, shown.max_hp, real.max_hp)
        };
        assert_eq!(e.hp, want, "HP {}/{} shown\n{log}", shown.hp, shown.max_hp);
    }
}

#[test]
fn an_older_guest_says_no_cap_and_only_the_host_syncs() {
    // the guest's app (or ROM) is from before protocol 22 / IRONCOOP v12: its `engine` message
    // has no cap. Nothing waits for it: the battle starts at once, the host's own Pokémon synced,
    // the guest's at their own levels (docs/PARTY_TIER.md decision 4), with a note.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let (mut hg, mut gg) = games(&[tepig(0, 20)], &[snivy(0, 25)], 15, 18);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");
    assert!(log.contains("level sync: the partner's game didn't say its level cap"), "{log}");
    assert_eq!(levels(&hg, 0), [15], "the host's own still synced\n{log}");
    assert_eq!(levels(&hg, 2), [25], "the guest's at its own level");
    assert_eq!(levels(&gg, 0), [25], "and so on the guest's own game");
    assert_eq!(levels(&gg, 2), [15], "the host's synced there too");
    assert_eq!(host.level_sync_marked(), [0]);
}

#[test]
fn a_guest_with_no_cap_or_the_cap_off_keeps_its_levels() {
    // a guest after its Champion (100) or with the new-game setting off: said, nothing to sync
    for (cap, why) in [
        (PlayerCap { level_cap: 100, off: false }, "after the Champion"),
        (PlayerCap { level_cap: 100, off: true }, "the cap off"),
    ] {
        let engine = Engine::load_default().unwrap();
        let data = HostData::new(&engine).unwrap();
        let mut host = shared_with_cap(&engine, &data, SETUP_WILD, RemoteKind::Together, cap);
        let mut guest = Guest::new();
        let (mut hg, mut gg) = games(&[tepig(0, 20)], &[snivy(0, 25)], 15, 100);
        run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
        let log = host.take_log().join("\n");
        assert_eq!(levels(&hg, 2), [25], "{why}\n{log}");
        assert!(!log.contains("the partner's game didn't say"), "{why}: it said");
        assert_eq!(host.level_sync_marked(), [0], "{why}");
    }
}

#[test]
fn the_guests_cap_travels_over_the_real_co_op_relay() {
    use std::time::{Duration, Instant};
    // what the app does: the guest's game says its cap in its `engine` message (protocol 22), the
    // host's app reads it from the peer and hands it to the shared battle (DuoShared)
    let relay = coop_relay::Server::start("127.0.0.1:0", 2).unwrap();
    let address = format!("127.0.0.1:{}", relay.port());
    let nate = coop_client::Client::connect(&address, "Nate").unwrap();
    let rosa = coop_client::Client::join(&address, "Rosa", nate.room()).unwrap();
    let start = Instant::now();
    while !rosa.peers().iter().any(|p| p.name == "Nate") {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
    }
    rosa.send_engine_on(true, 18, false).unwrap();
    let said = loop {
        if let Some(p) = nate.peers().into_iter().find(|p| p.name == "Rosa" && p.engine_said) {
            break PlayerCap { level_cap: u32::from(p.level_cap), off: p.level_cap_off };
        }
        assert!(start.elapsed() < Duration::from_secs(3), "Rosa's engine message never came");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(said, PlayerCap { level_cap: 18, off: false });
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared_with_cap(&engine, &data, SETUP_WILD, RemoteKind::Together, said);
    let mut guest = Guest::new();
    let (mut hg, mut gg) = games(&[tepig(0, 12)], &[snivy(0, 25)], 15, 18);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    assert_eq!(levels(&gg, 0), [18], "{}", host.take_log().join("\n"));
}
