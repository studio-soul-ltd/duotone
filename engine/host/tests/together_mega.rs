//! **Mega Evolution in a Battle together** (docs/BATTLE_ENGINE.md "Engine 5"): both players' teams
//! are one engine player, which gets one Mega Evolution a battle. The first of the two to pick it
//! has it, the other's move goes on without it, and their Mega button is off (`mega_taken`). Two
//! pretend games (tests/pretend/shared.rs). Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine_host::Guest;
use duo_engine_host::host::*;
use duo_engine_host::wire::{Body, MEGA_TAKEN};

mod pretend;
use pretend::pair::*;
use pretend::shared::*;

/// A slow player's frames before their choice.
const SLOW: usize = 100;

/// The host's choices for our side's one engine player.
fn our_choices(h: &Host<'_>) -> Vec<String> {
    h.choices.iter().filter_map(|c| c.strip_prefix("me: ").map(str::to_owned)).collect()
}

/// Charizard holding Charizardite X; the plans below open with Growl, so nothing faints on turn 1.
fn charizard(id: u8) -> GameMon {
    GameMon { item: 641, ..mon(id, 6, 78, 36, 66, &[EMBER, GROWL, 10, 337]) }
}

/// Both games of a wild battle together, a Charizard each: (the host's, the guest's).
fn both_games() -> (Game, Game) {
    let foes = || vec![mon(12, 505, 60, 40, 51, &[GROWL]), mon(13, 505, 60, 40, 51, &[GROWL])];
    let game = || Game::together(vec![charizard(0)], foes(), vec![charizard(6)], vec![1, 1, 0]);
    (game(), game())
}

/// Plays the battle with each player `think`ing that many frames; `each` before every frame.
/// Returns the choices of our side.
fn play(
    host_think: usize,
    guest_think: usize,
    each: impl FnMut(usize, &mut Host<'_>, &mut Guest, &mut Net),
) -> Vec<String> {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    host.set_guest_panel(true);
    let mut guest = Guest::new();
    guest.set_host_panels(true);
    let (mut hg, mut gg) = both_games();
    (hg.think, gg.think) = (host_think, guest_think);
    run(&mut host, &mut hg, &mut guest, &mut gg, each);
    let log = host.take_log().join("\n");
    assert!(!log.contains("refused"), "{log}");
    let choices = our_choices(&host);
    assert!(choices.len() > 2, "a battle of some turns: {choices:?}");
    choices
}

#[test]
fn the_host_picked_first_and_the_guest_plays_on_without_it() {
    let (mut picked, mut off_same_turn) = (false, false);
    let choices = play(0, SLOW, |_, host, guest, _| {
        assert!(!host.mega_taken(), "it is the host's own");
        if guest.panel_json().is_none() {
            return; // (the first choice hasn't been asked yet)
        }
        if !picked {
            assert!(!guest.mega_taken(), "nobody has it yet");
            host.set_mega(0, true);
            picked = true;
        } else if host.choices.is_empty() {
            off_same_turn |= guest.mega_taken();
        } else {
            assert!(guest.mega_taken(), "off to the battle's end");
        }
    });
    assert!(off_same_turn, "the guest's button is off while it still chooses");
    assert_eq!(choices[0], "move 1,mega;move 1");
    assert!(choices[1..].iter().all(|c| !c.contains("mega")), "{choices:?}");
}

#[test]
fn the_guest_picked_first_and_the_host_plays_on_without_it() {
    let (mut picked, mut both) = (false, false);
    let choices = play(SLOW, 0, |_, host, guest, _| {
        assert!(!guest.mega_taken(), "it is the guest's own");
        if !picked {
            guest.set_mega(0, true); // (goes with its first choice)
            picked = true;
        }
        if host.mega_taken() && !both {
            host.set_mega(0, true); // (pressed in the very frame the button went off)
            both = true;
        }
        assert!(!both || host.mega_taken(), "off to the battle's end");
    });
    assert!(both, "the host's button went off");
    assert_eq!(choices[0], "move 1;move 1,mega");
    assert!(choices[1..].iter().all(|c| !c.contains("mega")), "{choices:?}");
}

/// The guest's Mega was on its way when the host picked: `mega_taken` came too late for it.
#[test]
fn a_guests_pick_that_crossed_the_hosts_goes_on_without_it() {
    let mut picked = false;
    let choices = play(SLOW, SLOW / 2, |_, host, guest, _| {
        if !picked && guest.panel_json().is_some() {
            host.set_mega(0, true);
            guest.set_mega(0, true);
            picked = true;
        }
    });
    assert_eq!(choices[0], "move 1,mega;move 1");
}

/// A host who takes their pick back frees it: for the guest's button, or for the guest's pick
/// that had come second.
#[test]
fn a_pick_taken_back_is_the_partners_again() {
    // the guest is still choosing: its button goes off, then on again
    let (mut step, mut off, mut on_again) = (0, false, false);
    let choices = play(SLOW, SLOW, |_, host, guest, _| {
        if guest.panel_json().is_none() || !host.choices.is_empty() {
            return;
        }
        match step {
            0 => host.set_mega(0, true),
            10 => {
                off = guest.mega_taken();
                host.set_mega(0, false);
            }
            20 => on_again = !guest.mega_taken(),
            _ => {}
        }
        step += 1;
    });
    assert!(off && on_again, "off {off}, on again {on_again}");
    assert!(choices.iter().all(|c| !c.contains("mega")), "{choices:?}");

    // the guest had picked it too, second: now it has it
    let mut step = 0;
    let choices = play(SLOW, SLOW / 2, |_, host, guest, _| {
        if guest.panel_json().is_none() || !host.choices.is_empty() {
            return;
        }
        match step {
            0 => {
                host.set_mega(0, true);
                guest.set_mega(0, true);
            }
            80 => {
                assert!(!host.mega_taken());
                host.set_mega(0, false);
                assert!(host.mega_taken(), "the guest's answer had asked for it");
            }
            _ => {}
        }
        step += 1;
    });
    assert_eq!(choices[0], "move 1;move 1,mega");
}

/// A pick that didn't become a Mega Evolution (the Pokémon can't) isn't held against the partner.
#[test]
fn a_pick_that_came_to_nothing_is_free_the_next_turn() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let (mut hg, mut gg) = both_games();
    hg.mons[0][0].item = 0;
    gg.mons[1][0].item = 0;
    host.set_mega(0, true);
    let mut asked = false;
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        if host.choices.iter().any(|c| c.starts_with("me: ")) && !asked {
            guest.set_mega(0, true);
            asked = true;
        }
    });
    let choices = our_choices(&host);
    assert_eq!(choices[0], "move 1;move 1");
    assert!(choices[1..].iter().any(|c| c.ends_with(",mega")), "{choices:?}");
}

/// The guest's connection is gone when the host picks: back in the same choice, its button is off.
#[test]
fn a_guest_who_was_away_hears_on_its_return_that_the_mega_is_taken() {
    let (mut step, mut before, mut after) = (0, true, false);
    let choices = play(SLOW, SLOW, |_, host, guest, net| {
        if guest.panel_json().is_none() || !host.choices.is_empty() {
            return;
        }
        match step {
            0 => {
                net.down = true;
                host.set_guest_away(true);
                host.set_mega(0, true);
            }
            10 => {
                before = guest.mega_taken();
                net.down = false;
                guest.resume();
            }
            20 => after = guest.mega_taken(),
            _ => {}
        }
        step += 1;
    });
    assert!(!before && after, "before {before}, after {after}");
    assert_eq!(choices[0], "move 1,mega;move 1");
}

/// The guest's connection is gone as its first panel goes out, before the host knows: back in the
/// same choice, it gets the panel again.
#[test]
fn a_panel_lost_on_the_way_is_sent_again() {
    // when it goes out: the frame before the guest first has it
    let mut had = None;
    play(SLOW, SLOW, |f, _, guest, _| {
        if had.is_none() && guest.panel_json().is_some() {
            had = Some(f);
        }
    });
    let sent = had.unwrap() - 1;
    let (mut lost, mut got) = (false, false);
    play(SLOW, SLOW, |f, host, guest, net| {
        if f == sent {
            net.down = true;
        } else if f == sent + 10 {
            lost = guest.panel_json().is_none();
            net.down = false;
            guest.resume();
        }
        got |= lost && our_choices(host).is_empty() && guest.panel_json().is_some();
    });
    assert!(lost && got, "lost {lost}, got {got}");
}

/// The host went on without a guest who was away, and the guest's answer to that turn, a Mega,
/// comes in late: it doesn't take the Mega from the host.
#[test]
fn a_late_answers_mega_does_not_count() {
    let (mut dropped, mut back) = (false, false);
    let choices = play(SLOW / 2, SLOW, |_, host, guest, net| {
        assert!(!host.mega_taken());
        let turns = our_choices(host).len();
        if !dropped && guest.panel_json().is_some() {
            net.down = true;
            host.set_guest_away(true);
            guest.set_mega(0, true);
            dropped = true;
        } else if dropped && !back && turns == 1 {
            net.down = false;
            guest.resume();
            back = true;
        }
        if turns == 2 {
            host.set_mega(0, true);
        }
    });
    assert!(back);
    assert_eq!(choices[0], "move 1;pass");
    let megas: Vec<_> = choices.iter().filter(|c| c.contains("mega")).collect();
    assert!(megas.len() == 1 && choices[2] == *megas[0] && megas[0].contains(",mega;"), "{choices:?}");
}

/// Each side of a VS battle has its own Mega Evolution.
#[test]
fn both_players_of_a_vs_battle_mega_evolve() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_TRAINER, RemoteKind::Versus);
    let mut guest = Guest::new();
    let team = |from: u8| vec![charizard(from), patrat(from + 1, 50)];
    let game = || Game::versus(team(0), team(12), vec![1, 0]);
    let (mut hg, mut gg) = (game(), game());
    host.set_mega(0, true);
    guest.set_mega(0, true);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        assert!(!host.mega_taken() && !guest.mega_taken());
    });
    let megas = host.choices.iter().filter(|c| c.contains(",mega")).count();
    assert_eq!(megas, 2, "{:?}", host.choices);
}

/// The word travels inside the panel's numbers: an older guest gets the same numbers as ever with
/// one field more (its panel looks its own up by name), and an older host never says it.
#[test]
fn an_older_game_on_either_side_goes_on_as_before() {
    let (mut words, mut plain) = (0, None);
    play(0, SLOW, |_, host, guest, _| {
        if host.choices.is_empty() && guest.panel_json().is_some() {
            host.set_mega(0, true);
        }
        let Some(json) = guest.panel_json() else { return };
        let mut panel: serde_json::Value = serde_json::from_str(&json).unwrap();
        let word = panel.as_object_mut().unwrap().remove(MEGA_TAKEN);
        if host.choices.is_empty() {
            assert_eq!(*plain.get_or_insert(panel.clone()), panel, "nothing else changed");
        }
        words += usize::from(word == Some(true.into()));
        // (`panel` is now what an older host would have sent)
        let mut other = Guest::new();
        other.receive(&Body::Panel { seq: 1, panel }.to_text()).unwrap();
        assert!(!other.mega_taken());
    });
    assert!(words > 0);
}
