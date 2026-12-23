//! **Each player's own place** in a **Battle together** (docs/BATTLE_ENGINE.md "Engine 5"): both
//! teams are one engine player, and each Pokémon only ever stands in its own player's place
//! (battler's `MonData::field_position`, set by the host). Neither game can show the partner's
//! Pokémon in its own place. Two pretend games (tests/pretend/shared.rs); the engine's own tests
//! are battler's bound_field_position_test.rs. Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine_host::Guest;
use duo_engine_host::host::*;

mod pretend;
use pretend::pair::*;
use pretend::shared::*;

/// The host's choices for our side's one engine player.
fn our_choices(h: &Host<'_>) -> Vec<String> {
    h.choices.iter().filter_map(|c| c.strip_prefix("me: ").map(str::to_owned)).collect()
}

/// Every Pokémon our side sent out, from the host's log: (place on the field, the engine's name).
fn sent_out(log: &str) -> Vec<(u32, String)> {
    let mut out: Vec<(u32, String)> = log
        .lines()
        .filter_map(|l| l.trim().strip_prefix("switch|player:me|position:"))
        .filter_map(|l| {
            let (place, rest) = l.split_once("|name:")?;
            Some((place.parse().ok()?, rest.split('|').next()?.to_owned()))
        })
        .collect();
    out.dedup(); // (the log has each line twice: our side's view and the other's)
    out
}

/// A player with no Pokémon left: their place stays empty, whoever still has a bench. The engine
/// once filled it from the partner's team, which neither game can show: both went on with a
/// fainted Pokémon there, and the game's own trainer AI, with nobody left to aim at, stopped the
/// console (2026-12-23, engine_together.py trainer).
#[test]
fn a_player_without_pokemon_left_gets_none_of_the_partners() {
    let weak = |mut m: GameMon| {
        m.hp = 1;
        m
    };
    let strong = |from: u8| vec![tepig(from, 30), cottonee(from + 1, 30)];
    let last_one = |from: u8| vec![weak(snivy(from, 5))];
    // (who runs out, the battle, the guest's connection is down from the first turn)
    for (guest_out, setup, away) in [
        (true, SETUP_TRAINER, false),
        (false, SETUP_TRAINER, false),
        (true, SETUP_WILD, false),
        (false, SETUP_WILD, false),
        (true, SETUP_TRAINER, true),
    ] {
        let case = format!("the guest runs out: {guest_out}, battle type {setup}, away: {away}");
        let engine = Engine::load_default().unwrap();
        let data = HostData::new(&engine).unwrap();
        let mut host = shared(&engine, &data, setup, RemoteKind::Together);
        let mut guest = Guest::new();
        let hosts = |from: u8| if guest_out { strong(from) } else { last_one(from) };
        let guests = |from: u8| if guest_out { last_one(from) } else { strong(from) };
        let foes = || vec![patrat(12, 25), lillipup(13, 25)];
        let mut hg = Game::together(hosts(0), foes(), guests(6), vec![0]);
        let mut gg = Game::together(guests(0), foes(), hosts(6), vec![0]);
        run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, net| {
            let turns = our_choices(host).len();
            if away && turns == 1 && !net.down {
                net.down = true;
                host.set_guest_away(true);
            } else if net.down && turns >= 4 {
                net.down = false;
                guest.resume();
            }
        });
        let log = host.take_log().join("\n");

        let (out_place, out_hp) = if guest_out { (2, hg.hp_of(2)) } else { (1, hg.own_hp()) };
        assert!(out_hp.iter().all(|m| m.1 == 0), "{case}: they ran out {out_hp:?}\n{log}");
        let there: Vec<_> = sent_out(&log).into_iter().filter(|s| s.0 == out_place).collect();
        assert_eq!(there, [(out_place, "Snivy".to_owned())], "{case}\n{log}");
        assert!(!log.contains("the engine refused"), "{case}: every answer was taken\n{log}");
        // the partner fought on, and both games showed the same battle to the same end
        assert_eq!(end_of(&hg).0, end_of(&gg).0, "{case}\n{log}");
        assert_eq!(hg.hp_of(2), gg.own_hp(), "{case}\n{log}");
        assert_eq!(gg.hp_of(2), hg.own_hp(), "{case}\n{log}");
        assert_eq!(hg.hp_of(1), gg.hp_of(1), "{case}\n{log}");
    }
}

/// Ally Switch would put each player's Pokémon in the other's place: it fails, as in the official
/// games' multi battles. It once worked in the engine, and the user's own bench then never came in
/// for it: the engine looked for the partner's.
#[test]
fn ally_switch_fails_and_the_users_bench_still_comes_in() {
    const ALLY_SWITCH: u16 = 502;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    // an Abra (Synchronize) that uses it and faints at the foes' first hit, a Tepig behind it
    let hosts =
        |from: u8| vec![GameMon { hp: 1, ..mon(from, 63, 25, 30, 28, &[ALLY_SWITCH]) }, tepig(from + 1, 30)];
    let guests = |from: u8| vec![snivy(from, 30)];
    let foes = || vec![patrat(12, 25), lillipup(13, 25)];
    let mut hg = Game::together(hosts(0), foes(), guests(6), vec![0]);
    let mut gg = Game::together(guests(0), foes(), hosts(6), vec![0]);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");

    assert!(log.contains("name:Ally Switch"), "it was used\n{log}");
    assert!(log.contains("fail|mon:Abra,me,1"), "it failed\n{log}");
    assert!(!log.contains("swap|mon:"), "nobody changed places\n{log}");
    assert_eq!(hg.hp_of(0)[0].1, 0, "the Abra fainted\n{log}");
    assert!(sent_out(&log).contains(&(1, "Tepig".to_owned())), "its own bench came in\n{log}");
    assert!(!log.contains("the engine refused"), "every answer was taken\n{log}");
    assert_eq!(end_of(&hg).0, end_of(&gg).0, "{log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "{log}");
    assert_eq!(gg.hp_of(2), hg.own_hp(), "{log}");
}
