//! **Battles together** and **VS battles** (Engine 5): the host's engine, two pretend games.
//!
//! Each `Game` (tests/pretend/pair.rs) pretends one DS: its relay and its battle clients, with its own client numbers
//! and its own Pokémon IDs (the same Pokémon has different IDs on the two games: the host's lead
//! is ID 0 on the host's game and ID 6, the partner's client, on the guest's). The host's game is
//! driven by a [`Host`] (with the engine), the guest's by a [`Guest`]; the pieces between them
//! go through a pretend network (tests/pretend/shared.rs `Net`) that can drop out, or through the
//! real co-op relay. Level sync's battles together are in tests/together_level_sync.rs, each player's
//! own place in tests/together_places.rs. Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine::affixes::Affixes;
use duo_engine_host::Guest;
use duo_engine_host::host::*;

mod pretend;
use pretend::pair::*;
use pretend::shared::*;

/// The host's choices for our side's one engine player.
fn our_choices(h: &Host<'_>) -> Vec<String> {
    h.choices.iter().filter_map(|c| c.strip_prefix("me: ").map(str::to_owned)).collect()
}

// --- the tests ----------------------------------------------------------------------------------

#[test]
fn a_wild_battle_together_on_both_games() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    // the host's game: the host's party (IDs 0-), the wild pair (12-), the guest's party as the
    // partner (6-); the guest's game: its own party (0-), the same wild pair, the host's (6-)
    let host_party = || vec![tepig(0, 20), cottonee(1, 20)];
    let guest_party = || vec![snivy(0, 20), oshawott(1, 20)];
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let mut hg = Game::together(host_party(), wild(), with_ids(guest_party(), 6), vec![1, 0]);
    let mut gg = Game::together(guest_party(), wild(), with_ids(host_party(), 6), vec![1, 0]);
    gg.level_cap = 20; // the guest's own cap: its Pokémon earn no EXP (they're at it; above
    // it they'd battle synced: a_battle_together_syncs_each_player_to_their_own_cap)
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");

    // the first turn: the host's Growl and the guest's Leer, one engine choice for our side
    let ours = our_choices(&host);
    assert!(ours[0].contains(';'), "one choice for both places: {ours:?}\n{log}");
    assert_eq!(ours[0], "move 1;move 1", "Growl and Leer: no target to name\n{log}");
    // both games played the same: command 1, the opening, each turn
    let cmds = |g: &Game| g.commands.iter().filter(|&&c| c == ACMD_CHOOSE).count();
    assert_eq!(cmds(&hg), cmds(&gg), "both games were asked every turn\n{log}");
    // the end on both games: each its own Pokémon, by its own IDs, with the HP its game shows
    let (hr, hf, hm) = end_of(&hg);
    let (gr, gf, gm) = end_of(&gg);
    assert_eq!(hr, gr, "the same result");
    assert!(hr == RESULT_WON || hr == RESULT_LOST, "{log}");
    assert!(hf & END_COPY_CLIENTS != 0 && gf & END_COPY_CLIENTS != 0);
    let ids = |m: &[EndMon]| m.iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(ids(&hm), [0, 1], "the host's game writes back the host's Pokémon");
    assert_eq!(ids(&gm), [0, 1], "the guest's game writes back the guest's, by its own IDs");
    for (end, game) in [(&hm, &hg), (&gm, &gg)] {
        for e in end.iter() {
            assert_eq!(
                e.hp,
                game.mons[0].iter().find(|m| m.id == e.id).unwrap().hp,
                "HP as its game showed it"
            );
        }
    }
    // the two games showed the same battle: the partner's Pokémon's HP on each game is that
    // player's own
    assert_eq!(hg.hp_of(2), gg.own_hp(), "the guest's Pokémon on the host's game\n{log}");
    assert_eq!(gg.hp_of(2), hg.own_hp(), "the host's Pokémon on the guest's game\n{log}");
    assert_eq!(hg.hp_of(1), gg.hp_of(1), "the wild Pokémon on both");
    // EXP only on each game for its own Pokémon (the guest is at its cap: none on its game)
    if hr == RESULT_WON {
        assert!(hg.exp_shown.iter().all(|e| e.0 < 6), "{:?}", hg.exp_shown);
        assert!(gg.exp_shown.is_empty(), "the guest's level cap: nothing shown {:?}", gg.exp_shown);
    }
    assert!(host.finished() && guest.finished());
}

/// Currency items (690–698) held by both players' and the wild Pokémon: the battle runs on both
/// games and each game's own Pokémon still hold theirs.
#[test]
fn currency_items_held_in_a_battle_together_stay_held() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let hosts = |from: u8| vec![GameMon { item: 690, ..tepig(from, 20) }, cottonee(from + 1, 20)];
    let guests = |from: u8| vec![GameMon { item: 698, ..snivy(from, 20) }, oshawott(from + 1, 20)];
    let wild = || vec![GameMon { item: 694, ..patrat(12, 4) }, lillipup(13, 4)];
    let mut hg = Game::together(hosts(0), wild(), guests(6), vec![0]);
    let mut gg = Game::together(guests(0), wild(), hosts(6), vec![0]);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");
    let items = |mons: Vec<EndMon>| mons.iter().map(|m| (m.id, m.item)).collect::<Vec<_>>();
    let ((hr, _, hm), (gr, _, gm)) = (end_of(&hg), end_of(&gg));
    assert_eq!((hr, gr), (RESULT_WON, RESULT_WON), "{log}");
    assert_eq!(items(hm), [(0, 690), (1, 0)], "the host's\n{log}");
    assert_eq!(items(gm), [(0, 698), (1, 0)], "the partner's\n{log}");
}

#[test]
fn both_players_choose_at_once_whoever_is_slower() {
    // Reported 2026-12-06 (cards 0puck7wn, 4jh754cm): in a battle together the host's move menu
    // opened only once the guest had chosen. Both menus open in the same turn; neither waits for
    // the other's choice. Each way round: a slow guest, then a slow host.
    for (host_think, guest_think) in [(0, 400), (400, 0)] {
        let engine = Engine::load_default().unwrap();
        let data = HostData::new(&engine).unwrap();
        let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
        host.set_timeout(0);
        let mut guest = Guest::new();
        let mut hg = Game::together(
            vec![tepig(0, 20), cottonee(1, 20)],
            vec![patrat(12, 6), lillipup(13, 6)],
            vec![snivy(6, 20), oshawott(7, 20)],
            vec![1, 0],
        );
        let mut gg = Game::together(
            vec![snivy(0, 20), oshawott(1, 20)],
            vec![patrat(12, 6), lillipup(13, 6)],
            vec![tepig(6, 20), cottonee(7, 20)],
            vec![1, 0],
        );
        hg.think = host_think;
        gg.think = guest_think;
        run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
        let log = host.take_log().join("\n");
        assert!(
            !hg.menus.is_empty() && hg.menus.len() == gg.menus.len(),
            "{:?} {:?}\n{log}",
            hg.menus,
            gg.menus
        );
        let (slow, fast) = if guest_think > 0 { (&gg, &hg) } else { (&hg, &gg) };
        for (turn, (&menu, &slow_menu)) in fast.menus.iter().zip(&slow.menus).enumerate() {
            let chose = slow_menu + slow.think;
            assert!(
                menu < chose,
                "turn {}: the fast player's menu opened at frame {menu}, after the slow one chose \
                 (frame {chose}); host think {host_think}, guest {guest_think}\n{log}",
                turn + 1
            );
        }
        // still one engine choice for both places, each turn
        assert!(our_choices(&host).iter().all(|c| c.contains(';')), "{:?}\n{log}", our_choices(&host));
    }
}

#[test]
fn both_games_leave_the_white_opening_together() {
    // Found 2026-12-08 (card qh15p4et): in a VS battle the host's game sat on the white opening
    // while the guest's played its whole intro, then the guest's waited through the host's. The
    // host's command 1 (which ends the white) waited for the guest's answer to its own command 1,
    // which comes only after the guest's intro. Both games get command 1 within a few frames,
    // whatever goes first (VS level 50, VS with Pick four, a battle together with an arrange).
    const INTRO: usize = 300;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let as_foe = |mut p: Vec<GameMon>| {
        for m in p.iter_mut() {
            m.id += 12;
        }
        p
    };
    let six = |from: u8| {
        vec![
            tepig(from, 30),
            snivy(from + 1, 30),
            oshawott(from + 2, 30),
            patrat(from + 3, 30),
            lillipup(from + 4, 30),
            pidove(from + 5, 30),
        ]
    };
    let two = |from: u8| vec![tepig(from, 30), snivy(from + 1, 30)];
    let four =
        |from: u8| vec![tepig(from, 20), cottonee(from + 1, 20), snivy(from + 2, 20), oshawott(from + 3, 20)];
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let cases: Vec<(&str, RemoteKind, Game, Game)> = vec![
        (
            "VS: MonsCmd",
            RemoteKind::Versus,
            Game::versus(two(0), as_foe(two(0)), vec![]),
            Game::versus(two(0), as_foe(two(0)), vec![]),
        ),
        (
            "VS: MonsCmd + arrange",
            RemoteKind::Versus,
            Game::versus(six(0), as_foe(six(0)), vec![]),
            Game::versus(six(0), as_foe(six(0)), vec![]),
        ),
        (
            "together: arrange",
            RemoteKind::Together,
            Game::together(four(0), wild(), four(6), vec![]),
            Game::together(four(0), wild(), four(6), vec![]),
        ),
    ];
    // Collect the gaps of every case and assert once at the end, so every case reports.
    let mut failures = Vec::new();
    for (name, kind, mut hg, mut gg) in cases {
        let battle_type = if kind == RemoteKind::Versus { SETUP_TRAINER } else { SETUP_WILD };
        let mut host = shared(&engine, &data, battle_type, kind);
        host.set_timeout(0);
        let mut guest = Guest::new();
        hg.intro = INTRO;
        gg.intro = INTRO;
        run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, guest, _| {
            if let Some(p) = guest.team_preview() {
                guest.set_team_preview(&(0..p.pick).collect::<Vec<_>>()).unwrap();
            }
        });
        let log = host.take_log().join("\n");
        let (h, g) =
            (hg.setup_at.expect("the host's command 1"), gg.setup_at.expect("the guest's command 1"));
        // Rust note: `a.abs_diff(b)` is |a - b| for unsigned numbers; plain `a - b` would panic
        // (overflow) whenever `b` is the larger one.
        if h.abs_diff(g) >= 10 {
            failures.push(format!(
                "{name}: command 1 reached the host's game at frame {h}, the guest's at {g} \
                 (an intro is {INTRO} frames)\n{log}"
            ));
        }
        // and both menus still open together after the intros
        if hg.menus[0].abs_diff(gg.menus[0]) >= 10 {
            failures.push(format!("{name}: menus {:?} {:?}", hg.menus, gg.menus));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn the_host_ends_without_waiting_for_the_guests_end() {
    // the guest never answers its end request (its relay's battle is over); the host's own end
    // must not wait for that answer (in game it waited for the 2-minute time limit, 2026-11-30)
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    host.set_timeout(0); // (no time limit: a wait for the guest's end would never end)
    let mut guest = Guest::new();
    let mut hg =
        Game::together(vec![tepig(0, 20)], vec![patrat(12, 2), lillipup(13, 2)], vec![snivy(6, 20)], vec![0]);
    let mut gg =
        Game::together(vec![snivy(0, 20)], vec![patrat(12, 2), lillipup(13, 2)], vec![tepig(6, 20)], vec![0]);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    assert!(hg.end.is_some() && gg.end.is_some(), "both games got their end");
}

#[test]
fn a_trainer_battle_together_with_its_whole_team_and_a_guests_replacement() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_TRAINER, RemoteKind::Together);
    host.set_foe(Some(164), false);
    let mut guest = Guest::new();
    // the guest's lead is at 1 HP: it faints and the guest's own party screen picks Oshawott;
    // the host brings four (only the first three come)
    let host_party = || vec![tepig(0, 25), cottonee(1, 25), purrloin(2, 25), pidove(3, 25)];
    let guest_party = || {
        let mut weak = snivy(0, 25);
        weak.hp = 1;
        vec![weak, oshawott(1, 25)]
    };
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    // one trainer, three Pokémon, two out: its whole team (no dealing out)
    let trainer = || vec![patrat(12, 12), lillipup(13, 12), purrloin(14, 12)];
    let mut hg = Game::together(host_party(), trainer(), with_ids(guest_party(), 6), vec![2, 1]);
    let mut gg = Game::together(guest_party(), trainer(), with_ids(host_party(), 6), vec![0, 0]);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");

    // three each: the host's four became three on both games (the relay's arrange)
    assert_eq!(hg.arranged.len(), 1, "{log}");
    assert_eq!(hg.shown[0], Some(3), "the host's game shows its three");
    assert_eq!(gg.shown[2], Some(3), "the guest's game shows the host's three too");
    // the guest's lead fainted: its game asked for its own place (position 0), the host's for
    // the partner's (2); the engine got the guest's pick (Oshawott: team slot 3, the leads first)
    assert!(gg.replace_asked.iter().any(|p| p.contains(&0)), "{:?}\n{log}", gg.replace_asked);
    assert!(hg.replace_asked.iter().any(|p| p.contains(&2)), "{:?}\n{log}", hg.replace_asked);
    assert!(our_choices(&host).iter().any(|c| c == "switch 3"), "{:?}\n{log}", host.choices);
    let (hr, _, hm) = end_of(&hg);
    let (gr, _, gm) = end_of(&gg);
    assert_eq!(hr, gr);
    assert!(hr == RESULT_WON || hr == RESULT_LOST, "{log}");
    assert_eq!(hm.len(), 3, "the host's three (the fourth sat out: the relay writes it back unchanged)");
    assert_eq!(gm.len(), 2);
    assert_eq!(gm.iter().find(|m| m.id == 0).unwrap().hp, 0, "the guest's Snivy fainted, on its own game");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "{log}");
    assert_eq!(
        gg.hp_of(2).iter().take(3).cloned().collect::<Vec<_>>(),
        hg.own_hp().into_iter().take(3).collect::<Vec<_>>()
    );
}

#[test]
fn the_guest_drops_and_rejoins() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    // Growl for a while, so the battle lasts through the drop
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let plan = vec![1; 8];
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), with_ids(vec![snivy(0, 14)], 6), plan.clone());
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), with_ids(vec![tepig(0, 14)], 6), plan);
    let mut dropped_at = None;
    let mut back_at = None;
    run(&mut host, &mut hg, &mut guest, &mut gg, |f, host, guest, net| {
        let turns = host.choices.iter().filter(|c| c.starts_with("me: ")).count();
        if dropped_at.is_none() && turns == 2 {
            // the guest's Wi-Fi drops: everything either way is lost; the relay tells the host
            net.down = true;
            host.set_guest_away(true);
            dropped_at = Some(f);
        }
        if dropped_at.is_some() && back_at.is_none() && turns == 5 {
            // back within 120 s: the guest's client rejoins and asks for what it missed
            net.down = false;
            guest.resume();
            back_at = Some(f);
        }
    });
    let log = host.take_log().join("\n");
    assert!(dropped_at.is_some() && back_at.is_some(), "{log}");
    let ours = our_choices(&host);
    // while it was away its Pokémon passed; after the rejoin it chose again
    assert!(ours.iter().any(|c| c.ends_with("pass")), "the guest's Pokémon idled: {ours:?}\n{log}");
    let first_pass = ours.iter().position(|c| c.ends_with("pass")).unwrap();
    assert!(
        ours[first_pass..].iter().any(|c| c.split(';').count() == 2 && !c.ends_with("pass")),
        "the guest chose again: {ours:?}\n{log}"
    );
    // the guest's game caught up: it played what it missed, so it shows the same battle
    let (hr, _, _) = end_of(&hg);
    let (gr, _, gm) = end_of(&gg);
    assert_eq!(hr, gr, "{log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "{log}\n{}", guest.take_log().join("\n"));
    assert_eq!(hg.hp_of(1), gg.hp_of(1));
    assert_eq!(gm[0].hp, gg.mons[0][0].hp);
}

#[test]
fn the_host_drops_and_rejoins() {
    // The HOST's Wi-Fi drops (2026-11-30, Engine 5 "host rejoin"): its engine never stops. Its game
    // sees its own connection go and marks the guest away (the guest's answers can't reach it);
    // everything either way is lost meanwhile. When the host is back in the room the guest's game
    // hears it and asks for everything from its next request (`resume`), as after its own drop.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], vec![1; 8]);
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], vec![1; 8]);
    let (mut dropped, mut back) = (false, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, net| {
        let turns = host.choices.iter().filter(|c| c.starts_with("me: ")).count();
        if !dropped && turns == 1 {
            net.down = true;
            host.set_guest_away(true); // our own connection is gone
            dropped = true;
        }
        if dropped && !back && turns == 4 {
            net.down = false;
            guest.resume(); // the guest heard the host is back
            back = true;
        }
    });
    let log = host.take_log().join("\n");
    assert!(dropped && back, "{log}");
    let ours = our_choices(&host);
    let first_pass = ours.iter().position(|c| c.ends_with("pass")).expect("the guest's Pokemon idled");
    assert!(
        ours[first_pass..].iter().any(|c| c.split(';').count() == 2 && !c.ends_with("pass")),
        "the guest chose again: {ours:?}\n{log}"
    );
    let (hr, _, _) = end_of(&hg);
    let (gr, _, _) = end_of(&gg);
    assert_eq!(hr, gr, "both games end the same: {log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "the guest's game caught up: {log}");
    assert_eq!(hg.hp_of(1), gg.hp_of(1));
}

#[test]
fn the_host_finishes_alone_during_its_drop_and_the_guest_catches_up() {
    // The host's connection drops and its battle ends before it is back (2026-12-02, Kanban
    // ad9z5fr1: in fast test windows the host won in the 20 s cut). The guest's late resume still
    // gets everything up to its own end (in the app from what the link keeps: link/late.rs).
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], vec![1; 8]);
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], vec![1; 8]);
    let (mut dropped, mut behind_at_end, mut back) = (false, false, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, net| {
        let turns = host.choices.iter().filter(|c| c.starts_with("me: ")).count();
        if !dropped && turns == 1 {
            net.down = true;
            host.set_guest_away(true);
            dropped = true;
        }
        if dropped && !back && host.winner().is_some() {
            // the host's battle is over; its guest is still at turn 1
            behind_at_end = !guest.finished();
            net.down = false;
            guest.resume();
            back = true;
        }
    });
    let log = host.take_log().join("\n");
    assert!(dropped && back && behind_at_end, "the guest was behind at the host's end: {log}");
    let (hr, _, _) = end_of(&hg);
    let (gr, _, _) = end_of(&gg);
    assert_eq!(hr, gr, "both games end the same: {log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "the guest's game caught up: {log}");
}

#[test]
fn the_host_drops_before_the_set_up_answer() {
    // The host's connection drops right after it sent the set-up (2026-11-30, seen in game: the
    // battle's intro is slow): the guest's answer with its Pokémon's IDs is lost. The host waits for
    // it (the battle can't be built without it) instead of ending the battle, and the guest's
    // rejoin sends it again.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], vec![1; 8]);
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], vec![1; 8]);
    let (mut dropped, mut back) = (None, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |f, host, guest, net| {
        if dropped.is_none() && net.to_guest >= 1 && net.to_host == 0 {
            net.down = true;
            host.set_guest_away(true);
            dropped = Some(f);
        }
        if !back && dropped.is_some_and(|d| f > d + 300) {
            net.down = false;
            guest.resume();
            back = true;
        }
    });
    let log = host.take_log().join("\n");
    assert!(back, "{log}");
    assert!(!hg.detached && !gg.detached, "the battle went on: {log}");
    let (hr, _, _) = end_of(&hg);
    let (gr, _, _) = end_of(&gg);
    assert_eq!(hr, gr, "{log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "{log}");
}

#[test]
fn the_host_drops_and_both_end_as_ran() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    // the guest hears that the host has gone: its battle ends as ran away (a detach)
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], vec![1; 8]);
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], vec![1; 8]);
    let mut net = Net::default();
    for _ in 0..400 {
        if host.choices.len() >= 2 {
            break;
        }
        frame(&mut host, &mut hg, &mut guest, &mut gg, &mut net);
    }
    guest.host_gone();
    frame(&mut host, &mut hg, &mut guest, &mut gg, &mut net);
    assert!(gg.detached, "the guest's game ends as ran away");
    // the host's own game lost its connection: it ends as ran away too
    host.abandon();
    frame(&mut host, &mut hg, &mut guest, &mut gg, &mut net);
    assert!(hg.detached, "the host's game ends as ran away");
    assert!(host.finished() && guest.finished());
}

#[test]
fn a_vs_battle_with_pick_four_at_level_50() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_TRAINER, RemoteKind::Versus);
    host.set_preview_wait(true);
    let mut guest = Guest::new();
    let six = |from: u8, level: u8| {
        vec![
            tepig(from, level),
            snivy(from + 1, level),
            oshawott(from + 2, level),
            patrat(from + 3, level),
            lillipup(from + 4, level),
            pidove(from + 5, level),
        ]
    };
    let his = || six(0, 30);
    let hers = || six(0, 70);
    let as_foe = |mut p: Vec<GameMon>| {
        for m in p.iter_mut() {
            m.id += 12;
        }
        p
    };
    let mut hg = Game::versus(his(), as_foe(hers()), vec![]);
    let mut gg = Game::versus(hers(), as_foe(his()), vec![]);
    let (mut host_picked, mut guest_picked) = (false, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        if !host_picked && let Some(p) = host.team_preview().filter(|p| p.waiting) {
            assert_eq!((p.pick, p.ours.len(), p.theirs.len()), (4, 6, 6));
            host.set_team_preview(&[1, 0, 2, 3]).unwrap();
            host_picked = true;
        }
        if !guest_picked && let Some(p) = guest.team_preview() {
            // the guest's own screen: its team (with HP), the host's (species only), level 50
            assert_eq!((p.pick, p.ours.len(), p.theirs.len()), (4, 6, 6));
            assert!(p.ours.iter().all(|m| m.max_hp > 0) && p.theirs.iter().all(|m| m.hp == 0 && m.item == 0));
            assert!(p.ours.iter().chain(&p.theirs).all(|m| m.level == VS_LEVEL));
            assert!(guest.set_team_preview(&[0, 0, 1, 2]).is_err(), "a double pick is refused");
            guest.set_team_preview(&[4, 5, 0, 1]).unwrap();
            guest_picked = true;
        }
    });
    let log = host.take_log().join("\n");
    assert!(host_picked && guest_picked, "{log}");
    // level 50 on both games' screens, before the parties were arranged
    for g in [&hg, &gg] {
        assert!(g.levelled, "{log}");
        assert!(g.mons.iter().flatten().all(|m| m.level == VS_LEVEL), "every Pokémon at level 50");
    }
    // the picks, each game with its own client numbers: the host's game shows the host's four as
    // client 0 and the guest's as client 1; the guest's the other way round
    let species = |g: &Game, c: usize| g.mons[c].iter().take(4).map(|m| m.species).collect::<Vec<_>>();
    assert_eq!(species(&hg, 0), [495, 498, 501, 504], "the host's picks, leads first\n{log}");
    assert_eq!(species(&hg, 1), [506, 519, 498, 495], "the guest's picks on the host's game");
    assert_eq!(species(&gg, 0), species(&hg, 1), "the guest's own game: its picks as client 0");
    assert_eq!(species(&gg, 1), species(&hg, 0));
    assert_eq!(hg.shown, [Some(4), Some(4)]);
    // the guest's choices reached the engine as the foe's
    assert!(host.choices.iter().any(|c| c.starts_with("foe: move")), "{:?}\n{log}", host.choices);
    // no rewards, nothing used up: both end as "ran" with nothing written back
    for g in [&hg, &gg] {
        let (result, flags, mons) = end_of(g);
        assert_eq!((result, flags, mons.len()), (RESULT_RAN, 0, 0), "{log}");
        assert!(g.exp_shown.is_empty(), "no EXP in a VS battle");
    }
    // level 50 is VS's own rule, not a level sync: no "Synced" marks (Q5)
    assert!(host.level_sync_marked().is_empty() && guest.level_sync_marked().is_empty());
    let winner = host.winner().expect("someone won");
    assert!(winner == 0 || winner == 1 || winner == -1);
    // the guest heard who won, from its own side
    assert_eq!(guest.winner(), Some(if winner < 0 { None } else { Some(winner == 1) }));
    assert_eq!(hg.hp_of(1), gg.own_hp(), "both games showed the same battle\n{log}");
}

#[test]
fn a_battle_together_over_the_real_co_op_relay() {
    use std::time::{Duration, Instant};
    // the pieces travel as coop `engine_battle` messages through a relay on this machine
    let relay = coop_relay::Server::start("127.0.0.1:0", 2).unwrap();
    let address = format!("127.0.0.1:{}", relay.port());
    let nate = coop_client::Client::connect(&address, "Nate").unwrap();
    let rosa = coop_client::Client::join(&address, "Rosa", nate.room()).unwrap();
    let start = Instant::now();
    while !nate.peers().iter().any(|p| p.name == "Rosa") {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
    }
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let mut hg = Game::together(vec![tepig(0, 20)], wild(), vec![with6(snivy(0, 20))], vec![]);
    let mut gg = Game::together(vec![snivy(0, 20)], wild(), vec![with6(tepig(0, 20))], vec![]);
    let battle = 77;
    let start = Instant::now();
    while !(hg.done() && gg.done()) {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "the battle never ended\n{}",
            host.take_log().join("\n")
        );
        if !hg.done()
            && let Some(r) = host.step(&hg.snapshot())
        {
            hg.apply(r);
        }
        for b in host.take_outgoing() {
            nate.send_engine(battle, &b).unwrap();
        }
        while let Some(m) = rosa.next_engine() {
            assert_eq!(m.battle, battle);
            guest.receive(&m.body).unwrap();
        }
        if !gg.done()
            && let Some(r) = guest.step(&gg.snapshot())
        {
            gg.apply(r);
        }
        for b in guest.take_outgoing() {
            rosa.send_engine(battle, &b).unwrap();
        }
        while let Some(m) = nate.next_engine() {
            host.receive(&m.body).unwrap();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let (hr, _, _) = end_of(&hg);
    let (gr, _, _) = end_of(&gg);
    assert_eq!(hr, gr);
    assert_eq!(hg.hp_of(2), gg.own_hp());
    drop(nate);
    drop(rosa);
    relay.stop();
}

/// Engine 7: the guest's game gets its own battle panel numbers, worked out by the host from the
/// guest's side; its Mega button goes to the host as it changes.
#[test]
fn the_guest_gets_its_own_panel_numbers() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    host.set_guest_panel(true);
    let mut guest = Guest::new();
    guest.set_host_panels(true);
    let host_party = || vec![tepig(0, 20), cottonee(1, 20)];
    let guest_party = || vec![snivy(0, 20), oshawott(1, 20)];
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let mut hg = Game::together(host_party(), wild(), with_ids(guest_party(), 6), vec![1, 0]);
    let mut gg = Game::together(guest_party(), wild(), with_ids(host_party(), 6), vec![1, 0]);
    let (mut guest_panels, mut host_panels, mut toggled) = (0, 0, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        if let Some(j) = guest.panel_json() {
            let v: serde_json::Value = serde_json::from_str(&j).unwrap();
            let ch = v["choosers"].as_array().unwrap();
            assert!(ch.len() <= 1, "only the guest's own Pokémon: {j}");
            if ch.is_empty() {
                return; // (nothing left to choose against: the battle's last request)
            }
            assert_eq!((ch[0]["place"].as_u64(), ch[0]["pos"].as_u64()), (Some(0), Some(0)));
            assert_eq!(ch[0]["name"], "Snivy", "the guest's Pokémon at its own position 0");
            let at = |pos: u64| {
                v["mons"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|m| m["pos"].as_u64() == Some(pos))
                    .map(|m| m["species"].clone())
            };
            assert_eq!(at(0), Some("snivy".into()));
            assert_eq!(at(2), Some("tepig".into()), "the host's Pokémon is the partner");
            let leer = ch[0]["moves"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["damaging"] == true)
                .expect("a damaging move");
            assert!(
                leer["targets"].as_array().unwrap().iter().any(|t| t["min_pct"].is_number()),
                "ranges: {j}"
            );
            guest_panels += 1;
            if !toggled {
                guest.set_panel_mega(0, true); // (no stone: the numbers stay, the piece goes)
                toggled = true;
            }
        }
        if let Some(j) = host.panel_json() {
            let v: serde_json::Value = serde_json::from_str(&j).unwrap();
            let ch = v["choosers"].as_array().unwrap();
            assert!(ch.len() <= 1 && ch.iter().all(|c| c["place"] == 0 && c["name"] == "Tepig"), "{j}");
            host_panels += 1;
        }
    });
    let log = host.take_log().join("\n");
    assert!(guest_panels > 0 && host_panels > 0, "{log}");
    assert!(log.contains("panel numbers (the guest's)"), "{log}");
}

/// A VS battle: the guest's panel is from its own side, the host's Pokémon as its foes.
#[test]
fn the_vs_guest_gets_its_own_panel_numbers() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_TRAINER, RemoteKind::Versus);
    host.set_guest_panel(true);
    let mut guest = Guest::new();
    guest.set_host_panels(true);
    let his = || vec![tepig(0, 30), snivy(1, 30)];
    let hers = || vec![oshawott(0, 30), patrat(1, 30)];
    let as_foe = |mut p: Vec<GameMon>| {
        for m in p.iter_mut() {
            m.id += 12;
        }
        p
    };
    let mut hg = Game::versus(his(), as_foe(hers()), vec![]);
    let mut gg = Game::versus(hers(), as_foe(his()), vec![]);
    let mut seen = 0;
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, guest, _| {
        if let Some(j) = guest.panel_json() {
            let v: serde_json::Value = serde_json::from_str(&j).unwrap();
            for m in v["mons"].as_array().unwrap() {
                let ours = m["side"] == 0;
                let name = m["species"].as_str().unwrap();
                assert_eq!(ours, matches!(name, "oshawott" | "patrat"), "{j}");
                assert_eq!(m["hp"].is_number(), ours, "exact HP only for its own: {j}");
            }
            seen += 1;
        }
    });
    assert!(seen > 0, "{}", host.take_log().join("\n"));
}

/// Engine 9: the guest's game gets the affix view from its own side (its battle IDs: the host's
/// lead is ID 6 there) and the host's wild rolls to write into its own copies.
#[test]
fn the_guest_gets_the_affix_view_and_the_wild_rolls() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    // a battle seed whose roll for the plain-data Lillipup (Normal) isn't plain (85% of rolls are)
    let pid = 0x0102_0304u32 + 506;
    let seed = (1..)
        .find(|s: &u64| {
            // (a route, no party tier: what the relay without a partyTier gets)
            let route_none =
                duo_engine::party_tier::odds(duo_engine::party_tier::Row::Route, Default::default());
            !duo_engine::affixes::roll_with(
                &duo_engine::affixes::Holder { own_types: &[0], ..Default::default() },
                s ^ u64::from(pid).wrapping_mul(0x9E37_79B9_7F4A_7C15),
                route_none,
            )
            .is_plain()
        })
        .unwrap();
    let mut setup = HostSetup::new(SETUP_WILD, RULE_DOUBLE, CLIENTS_ALLY);
    setup.seed = Some(seed);
    let mut host = Host::new_remote(
        &engine,
        &data,
        setup,
        RemoteSetup { kind: RemoteKind::Together, level50: true, guest_cap: Default::default() },
    )
    .unwrap();
    host.set_take_items(true);
    host.set_guest_affixes(true);
    let mut guest = Guest::new();
    // the host's Tepig: Trained, the Swift (27: only a number, never revealed); the wild Patrat:
    // Gifted, Touched by Dialga (1: shows itself on entry) and the Stout (28: never shows)
    let host_party = || {
        let mut t = tepig(0, 20);
        t.affixes =
            Affixes { rarity: 1, ids: vec![27], grades: vec![], veteran_type: None, ..Default::default() };
        vec![t, cottonee(1, 20)]
    };
    let guest_party = || vec![snivy(0, 20), oshawott(1, 20)];
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    let wild = || {
        let mut p = patrat(12, 4);
        p.affixes =
            Affixes { rarity: 2, ids: vec![1, 28], grades: vec![], veteran_type: None, ..Default::default() };
        vec![p, lillipup(13, 4)]
    };
    let mut hg = Game::together(host_party(), wild(), with_ids(guest_party(), 6), vec![1, 0]);
    let mut gg = Game::together(guest_party(), wild(), with_ids(host_party(), 6), vec![1, 0]);
    let (mut host_writes, mut guest_writes) = (Vec::new(), Vec::new());
    let mut views = Vec::new();
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        host_writes.extend(host.take_affix_writes());
        guest_writes.extend(guest.take_affix_writes());
        if let Some(j) = guest.affix_json()
            && views.last() != Some(&j)
        {
            views.push(j);
        }
    });
    let log = host.take_log().join("\n");
    let last: serde_json::Value =
        serde_json::from_str(views.last().unwrap_or_else(|| panic!("no affix view: {log}"))).unwrap();
    let by_id = |id: u64| last.as_array().unwrap().iter().find(|m| m["id"].as_u64() == Some(id)).cloned();
    let tepig = by_id(6).unwrap_or_else(|| panic!("the host's Tepig at the guest's ID 6: {last}"));
    assert_eq!(tepig["rarity"], 1);
    assert_eq!(
        tepig["affixes"],
        serde_json::json!([duo_engine::affixes::table().get(27).unwrap().name]),
        "the partner's affixes in full"
    );
    assert!(by_id(0).is_none(), "the guest's own Snivy is plain");
    let patrat = by_id(12).unwrap_or_else(|| panic!("the wild Patrat: {last}"));
    assert_eq!(patrat["rarity"], 2);
    assert_eq!(
        patrat["affixes"],
        serde_json::json!([duo_engine::affixes::table().get(1).unwrap().name]),
        "only what showed itself: {last}"
    );
    // the wild rolls: whatever the host's game was told to write, the guest's was too (each once)
    // (the host's own glue may be handed a PID twice: at the first wait and at the set-up, the
    // same roll both times; writing it again changes nothing)
    host_writes.sort_by_key(|w| w.0);
    host_writes.dedup();
    guest_writes.sort_by_key(|w| w.0);
    assert_eq!(host_writes, guest_writes, "{log}");
    assert!(
        host_writes.len() == 1 && host_writes[0].0 == pid,
        "only the plain-data Lillipup rolls: {host_writes:?}"
    );
    assert!(last.as_array().unwrap().iter().any(|m| m["id"] == 13), "the rolled Lillipup has a tier: {last}");
}

/// Engine 9: a guest that never said `affixes` (an older game) gets no affix pieces.
#[test]
fn an_older_guest_gets_no_affix_pieces() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let mut t = tepig(0, 20);
    t.affixes =
        Affixes { rarity: 3, ids: vec![1, 27], grades: vec![], veteran_type: None, ..Default::default() };
    let with_id = |mut m: GameMon, id: u8| {
        m.id = id;
        m
    };
    let mut hg =
        Game::together(vec![t.clone()], vec![patrat(12, 4)], vec![with_id(snivy(0, 20), 6)], vec![1, 0]);
    let mut gg = Game::together(vec![snivy(0, 20)], vec![patrat(12, 4)], vec![with_id(t, 6)], vec![1, 0]);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, guest, _| {
        assert!(guest.affix_json().is_none(), "no affix piece for an older guest");
    });
}

// --- Balls in wild doubles together (docs/BATTLE_ENGINE.md "Plan: balls in wild doubles") ------

/// A wild battle together where the host throws `host_ball` and the guest `guest_ball` (each a
/// Master Ball at a battle position) in turn 1; both games' end requests.
fn catch_together(host_ball: Option<u32>, guest_ball: Option<u32>) -> (Request, Request, Game, Game, String) {
    catch_together_at(host_ball, guest_ball, 30, None, 3)
}

/// [`catch_together`] with our Pokémon at `level` and `hp` (None: all of it), the
/// wild ones at level `foes`.
fn catch_together_at(
    host_ball: Option<u32>,
    guest_ball: Option<u32>,
    level: u8,
    hp: Option<u16>,
    foes: u8,
) -> (Request, Request, Game, Game, String) {
    const MASTER_BALL: u16 = 1;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, foes), lillipup(13, foes)];
    let at = |m: GameMon| GameMon { hp: hp.unwrap_or(m.hp), ..m };
    let mut hg = Game::together(vec![at(tepig(0, level))], wild(), vec![at(snivy(6, level))], vec![1]);
    let mut gg = Game::together(vec![at(snivy(0, level))], wild(), vec![at(tepig(6, level))], vec![1]);
    hg.balls = vec![host_ball.map(|p| (MASTER_BALL, p))];
    gg.balls = vec![guest_ball.map(|p| (MASTER_BALL, p))];
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");
    (hg.end.clone().expect("the host's end"), gg.end.clone().expect("the guest's end"), hg, gg, log)
}

/// An end request's result, flags and caught place.
fn caught_of(end: &Request) -> (u32, u32, u32) {
    match end {
        Request::End { result, flags, caught_pos, .. } => (*result, *flags, *caught_pos),
        other => panic!("not an end: {other:?}"),
    }
}

#[test]
fn each_catch_goes_to_whoever_threw_it() {
    // both throw at the first foe: the host's ball catches it, the guest's goes to the other
    // (Playwright 2026-12-19); each game stores the one its player caught
    let (he, ge, hg, gg, log) = catch_together(Some(1), Some(1));
    assert_eq!(caught_of(&he).0, RESULT_CAUGHT, "{log}");
    assert_eq!(caught_of(&ge).0, RESULT_CAUGHT, "{log}");
    assert_eq!(caught_of(&he).1 & (END_CAUGHT | END_CAUGHT_MORE), END_CAUGHT);
    assert_eq!(caught_of(&ge).1 & (END_CAUGHT | END_CAUGHT_MORE), END_CAUGHT);
    assert_eq!(caught_of(&he).2, 0, "the host's: the Patrat (place 0)\n{log}");
    assert_eq!(caught_of(&ge).2, 1, "the guest's: the Lillipup (place 1)\n{log}");
    let (_, _, hm) = end_of(&hg);
    let (_, _, gm) = end_of(&gg);
    assert!(hm.iter().any(|m| m.id == 12) && !hm.iter().any(|m| m.id == 13), "{hm:?}");
    assert!(gm.iter().any(|m| m.id == 13) && !gm.iter().any(|m| m.id == 12), "{gm:?}");
    // each from their own bag
    assert_eq!(hg.taken, vec![(1, 1)], "{log}");
    assert_eq!(gg.taken, vec![(1, 1)], "{log}");
}

#[test]
fn a_catch_by_one_player_is_a_win_for_the_other() {
    let (he, ge, _, gg, log) = catch_together(None, Some(3));
    let (hr, _, _) = caught_of(&he);
    let (gr, gf, gpos) = caught_of(&ge);
    assert_eq!(gr, RESULT_CAUGHT, "{log}");
    assert_eq!((gf & END_CAUGHT, gpos), (END_CAUGHT, 1), "the guest's Lillipup\n{log}");
    assert_eq!(hr, RESULT_WON, "the host caught nothing: its game ends won\n{log}");
    assert!(gg.taken.contains(&(1, 1)));
}

#[test]
fn a_catch_together_is_kept_by_who_threw_it_when_both_lose() {
    let (he, ge, hg, gg, log) = catch_together_at(None, Some(3), 100, Some(1), 100);
    let (hr, hf, _) = caught_of(&he);
    let (gr, gf, gpos) = caught_of(&ge);
    assert_eq!((hr, gr), (RESULT_LOST, RESULT_LOST), "{log}");
    assert_eq!((gf & (END_CAUGHT | END_CAUGHT_KEPT), gpos), (END_CAUGHT_KEPT, 6 | 1 << 9), "{log}");
    assert_eq!(hf & (END_CAUGHT | END_CAUGHT_KEPT), 0, "the host caught nothing");
    assert!(end_of(&gg).2.iter().any(|m| m.id == 13) && !end_of(&hg).2.iter().any(|m| m.id == 13), "{log}");
}

/// Affix grades: in a battle between two players both sides' EVs count, in a battle together both
/// players' but not the wild Pokémon's (docs/BATTLE_ENGINE.md "Affix grades").
#[test]
fn both_players_evs_count_for_their_affixes() {
    use duo_engine::party::Stats;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let swift = |mut m: GameMon, speed_evs: u16| {
        m.affixes =
            Affixes { rarity: 1, ids: vec![27], grades: vec![3], veteran_type: None, ..Default::default() };
        m.evs = Stats { spe: speed_evs, ..Default::default() };
        m
    };
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    let his = || vec![swift(tepig(0, 30), 100), snivy(1, 30)];
    let hers = || vec![swift(oshawott(0, 30), 252), patrat(1, 30)];

    // VS: the host's Pokémon are "me", the guest's "foe"
    let mut host = shared(&engine, &data, SETUP_TRAINER, RemoteKind::Versus);
    host.set_guest_affixes(true);
    let mut guest = Guest::new();
    let mut hg = Game::versus(his(), with_ids(hers(), 12), vec![]);
    let mut gg = Game::versus(hers(), with_ids(his(), 12), vec![]);
    let mut seen = Vec::new();
    let mut guests_view = String::new();
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        if let Some(p) = guest.team_preview() {
            guest.set_team_preview(&(0..p.pick).collect::<Vec<_>>()).unwrap();
        }
        if seen.is_empty() && !host.affix_ids("me").is_empty() {
            seen = vec![host.affix_ids("me"), host.affix_ids("foe")];
        }
        guests_view = guest.affix_json().unwrap_or_default();
    });
    let said = |view: &[AffixShown]| -> Vec<u32> {
        view.iter().filter(|m| !m.numbers.is_empty()).map(|m| m.id).collect()
    };
    assert_eq!(said(&host.affix_view()), [0], "a VS opponent's grade and numbers are never said");
    let guests: Vec<AffixShown> = serde_json::from_str(&guests_view).unwrap();
    assert_eq!(said(&guests), [0], "nor the host's to the guest: {guests_view}");
    assert!(guests.iter().any(|m| m.id == 12), "(its view has the host's Swift Pokémon: {guests_view})");
    let none: Vec<String> = Vec::new();
    assert_eq!(seen[0], [vec!["affixswiftg3e100".to_owned()], none.clone()], "the host's own");
    assert_eq!(seen[1], [vec!["affixswiftg3e252".to_owned()], none.clone()], "the VS opponent's");

    // together: both players' Pokémon are our side's team; the wild Patrat's EVs count for nothing
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    host.set_guest_affixes(true);
    let mut guest = Guest::new();
    let wild = || vec![swift(patrat(12, 4), 252), lillipup(13, 4)];
    let mut hg = Game::together(his(), wild(), with_ids(hers(), 6), vec![1, 0]);
    let mut gg = Game::together(hers(), wild(), with_ids(his(), 6), vec![1, 0]);
    let mut seen = Vec::new();
    let mut guests_view = String::new();
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        if seen.is_empty() && !host.affix_ids("me").is_empty() {
            seen = vec![host.affix_ids("me"), host.affix_ids("foe")];
        }
        guests_view = guest.affix_json().unwrap_or_default();
    });
    // both players see both players' numbers, never the wild Pokémon's
    assert_eq!(said(&host.affix_view()), [0, 6]);
    let guests: Vec<AffixShown> = serde_json::from_str(&guests_view).unwrap();
    assert_eq!(said(&guests), [0, 6], "{guests_view}");
    let full = guests.iter().find(|m| m.id == 0).unwrap();
    assert_eq!(full.numbers[0].split, "20% + 5% from Speed EVs", "the guest's own, at the most");
    let ours: Vec<&String> = seen[0].iter().flatten().collect();
    assert_eq!(ours, ["affixswiftg3e100", "affixswiftg3e252"], "the host's and the partner's: {seen:?}");
    assert_eq!(seen[1][0], ["affixswiftg3"], "the wild Pokémon's EVs don't count");
}

/// Two teams of Legendary Pokémon, eight affixes each, the ones that say the most, EVs in every stat:
/// it all fits in one message, so the guest gets both players' numbers. (Were it too much, the
/// partner's would stay out: src/host/remote.rs `affix_text`.)
#[test]
fn two_teams_full_of_affixes_reach_the_guest_with_their_numbers() {
    use duo_engine::affixes::{self, Kind};
    use duo_engine::party::Stats;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    // the four prefixes and the four suffixes with the most words
    let longest = |kind: Kind| {
        let says = |def: &affixes::Def| {
            let strength = def.strength(3, Some(&Stats::all(84)));
            strength.name.len() + strength.detail.len() + strength.split.len()
        };
        let mut of: Vec<_> = affixes::table().affixes.iter().filter(|def| def.kind == kind).collect();
        of.sort_by_key(|def| std::cmp::Reverse(says(def)));
        of.iter().take(4).map(|def| def.id).collect::<Vec<u8>>()
    };
    let ids = [longest(Kind::Prefix), longest(Kind::Suffix)].concat();
    let full = |mut mon: GameMon| {
        mon.affixes = Affixes {
            rarity: 4,
            ids: ids.clone(),
            grades: vec![3; ids.len()],
            veteran_type: Some(9),
            ..Default::default()
        };
        mon.evs = Stats::all(84);
        mon
    };
    // (three each: the most a player brings to a battle together)
    let team = |from: u8, make: fn(u8, u8) -> GameMon| -> Vec<GameMon> {
        (from..from + 3).map(|id| full(make(id, 30))).collect()
    };
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    host.set_guest_affixes(true);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let mut hg = Game::together(team(0, tepig), wild(), team(6, oshawott), vec![1, 0]);
    let mut gg = Game::together(team(0, oshawott), wild(), team(6, tepig), vec![1, 0]);
    let mut guests_view = String::new();
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, guest, _| {
        guests_view = guest.affix_json().unwrap_or_default();
    });
    let view: Vec<AffixShown> = serde_json::from_str(&guests_view).unwrap();
    let numbered: Vec<u32> =
        view.iter().filter(|m| m.affixes.len() == 8 && m.numbers.len() == 8).map(|m| m.id).collect();
    assert_eq!(numbered, [0, 1, 2, 6, 7, 8], "{} bytes: {guests_view}", guests_view.len());
    let log = host.take_log().join("\n");
    assert!(!log.contains("too big"), "{} bytes\n{log}", guests_view.len());
}

/// A wild battle together with these plans, against Pokémon too fast to run from at the first try:
/// our side's choices and the lines of the log.
fn run_together(host_plan: Vec<usize>, guest_plan: Vec<usize>) -> (Vec<String>, String) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, 100), lillipup(13, 100)];
    let mut hg = Game::together(vec![tepig(0, 20)], wild(), vec![snivy(6, 20)], host_plan);
    let mut gg = Game::together(vec![snivy(0, 20)], wild(), vec![tepig(6, 20)], guest_plan);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    (our_choices(&host), host.take_log().join("\n"))
}

#[test]
fn one_players_run_leaves_the_others_choice() {
    // each game clears only its own places after a Run: the other player's move stays
    let (choices, log) = run_together(vec![RUN; 9], vec![0; 9]);
    assert_eq!(choices[0], "escape;move 0,1", "the host runs, the guest attacks: {log}");
    let (choices, log) = run_together(vec![0; 9], vec![RUN; 9]);
    assert_eq!(choices[0], "move 0,1;escape", "the guest runs, the host attacks: {log}");
    let (choices, log) = run_together(vec![RUN; 9], vec![RUN; 9]);
    assert_eq!(choices[0], "escape;escape", "{log}");
}
