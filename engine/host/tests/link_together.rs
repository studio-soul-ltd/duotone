//! The Battle link's rules for **Battles together** and **VS battles**: two links, two Pretend games.
//!
//! As tests/link.rs, for the rules that need the other player's game (the app glue's Engine 5
//! part: `SetShared`, `hostAsk`'s guest half, `drain` / `feed`, `hostLinger`, `hostOverFrame`,
//! `Abandon` … in the fork's `IronEngine.cpp`, as they behaved before Refactor 5). Each [`Ds`] is
//! one DS with its own [`Link`]; the test carries the co-op messages between them (the app's
//! third job) and can cut the connection. Only the Host's game is given an engine: the Guest's
//! link never needs one. Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine_host::host::*;
use duo_engine_host::link::{
    EngineState, LINGER_MS, Link, LinkSettings, Mode, PartnerEvent, RESUME_MS, SHARED_WAIT_FRAMES, Shared,
    WAITING_AFTER,
};
use duo_engine_host::mailbox::*;

mod pretend;
use pretend::ds::*;
use pretend::pair::*;

/// The co-op session's number for the shared battle in these tests.
const BATTLE: u32 = 5;

fn loaded() -> (Engine, HostData) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    (engine, data)
}

fn shared(host: bool, kind: u32) -> Shared {
    Shared {
        battle: BATTLE,
        host,
        kind,
        level50: true,
        partner: if host { "Rosa".to_owned() } else { "Nate".to_owned() },
        partner_panel: true,
        partner_affixes: true,
        partner_cap: Default::default(),
    }
}

/// Two DSes in one co-op room, each with its link, and the connection between them.
struct Pair<'e> {
    engine: EngineState<'e>,
    host: Link<'e>,
    host_ds: Ds<Game>,
    guest: Link<'e>,
    guest_ds: Ds<Game>,
    /// The connection is down: everything sent either way is lost.
    down: bool,
    /// The battle number of every piece each link handed out.
    host_sent: Vec<u32>,
    guest_sent: Vec<u32>,
}

impl<'e> Pair<'e> {
    /// Both games about to start the shared battle (kind 0 together, 1 VS).
    fn new(engine: EngineState<'e>, host_game: Game, guest_game: Game, battle_type: u32, kind: u32) -> Self {
        let settings = LinkSettings { seed: Some(11), ..LinkSettings::default() };
        let mut pair = Pair {
            engine,
            host: Link::new(settings),
            host_ds: Ds::new(host_game, battle_type, RULE_DOUBLE),
            guest: Link::new(settings),
            guest_ds: Ds::new(guest_game, battle_type, RULE_DOUBLE),
            down: false,
            host_sent: Vec::new(),
            guest_sent: Vec::new(),
        };
        pair.host.set_shared(shared(true, kind));
        pair.guest.set_shared(shared(false, kind));
        pair.host_ds.start_battle();
        pair.guest_ds.start_battle();
        pair
    }

    /// A wild Battle together: a Tepig and a Snivy against a Patrat and a Lillipup. Each game
    /// has the other player's Pokémon as client 2, with its own ID (6).
    fn together(engine: EngineState<'e>, wild_level: u8, plan: Vec<usize>) -> Self {
        let wild = || vec![patrat(12, wild_level), lillipup(13, wild_level)];
        let with6 = |mut m: GameMon| {
            m.id = 6;
            m
        };
        Pair::new(
            engine,
            Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], plan.clone()),
            Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], plan),
            SETUP_WILD,
            0,
        )
    }

    /// One frame of both games, then the co-op messages across (the app's third job).
    fn frame(&mut self) {
        self.host_frame();
        self.guest_frame();
    }

    fn host_frame(&mut self) {
        self.host_ds.frame(&mut self.host, self.engine, Mode::Engine);
        while let Some((battle, piece)) = self.host.next_outgoing() {
            self.host_sent.push(battle);
            if !self.down {
                self.guest.receive(&piece);
            }
        }
    }

    fn guest_frame(&mut self) {
        // (the Guest's game has no engine of its own to give)
        self.guest_ds.frame(&mut self.guest, EngineState::Failed, Mode::Engine);
        self.carry_to_host();
    }

    fn carry_to_host(&mut self) {
        while let Some((battle, piece)) = self.guest.next_outgoing() {
            self.guest_sent.push(battle);
            if !self.down {
                self.host.receive(&piece);
            }
        }
    }

    fn frames_until(&mut self, limit: usize, mut done: impl FnMut(&Self) -> bool) {
        for _ in 0..limit {
            if done(self) {
                return;
            }
            self.frame();
        }
        panic!(
            "not within {limit} frames (host {:?}, guest {:?})\nhost: {}\nguest: {}",
            self.host_ds.phase,
            self.guest_ds.phase,
            self.host.take_notes().join("\n"),
            self.guest.take_notes().join("\n")
        );
    }

    /// Turns the Host's game has been asked to choose in.
    fn turns(&self) -> usize {
        self.host_ds.clients.commands.iter().filter(|&&c| c == ACMD_CHOOSE).count()
    }
}

fn over(ds: &Ds<Game>) -> bool {
    !matches!(ds.phase, Phase::Ask | Phase::Relayed)
}

fn result(ds: &Ds<Game>) -> u32 {
    match &ds.clients.end {
        Some(Request::End { result, .. }) => *result,
        other => panic!("no end request: {other:?} (phase {:?})", ds.phase),
    }
}

// --- IronEngine.cpp `SetShared`, `hostAsk`, `drain`, `feed` ------------------------------------------

#[test]
fn a_battle_together_runs_on_both_links() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 4, vec![1, 0]);
    // pending until each game's battle asks: the co-op session sees it already
    let s = pair.host.state::<Ds<Game>>(None);
    assert_eq!((s.shared.battle, s.shared.role, s.shared.kind), (BATTLE, 1, 0));
    assert!(s.report.pending && !s.report.running && !s.report.versus && s.report.role == 1);
    assert_eq!(pair.guest.state::<Ds<Game>>(None).shared.role, 2);

    pair.frame();
    // both attached at once: the Host with its engine, the Guest with none
    assert_eq!(pair.host_ds.box32(OFF_ATTACH), ATTACH_YES);
    assert_eq!(pair.guest_ds.box32(OFF_ATTACH), ATTACH_YES);
    let (h, g) = (pair.host.state::<Ds<Game>>(None), pair.guest.state::<Ds<Game>>(None));
    assert!(h.hosting && h.on_engine, "the Host's game runs the engine");
    assert!(!g.hosting && g.on_engine, "the Guest's game is on the Host's engine");
    assert_eq!((h.shared.battle, h.shared.role), (BATTLE, 1));
    assert_eq!((g.shared.battle, g.shared.role), (BATTLE, 2));
    assert!(h.report.running && !h.report.pending && g.report.role == 2);
    let host_notes = pair.host.take_notes();
    assert_eq!(host_notes[0], "[engine] shared battle #5 next: we host it (together)");
    assert!(host_notes[1].ends_with("[\"shared battle #5: we host it (together)\"]"), "{host_notes:?}");
    let guest_notes = pair.guest.take_notes();
    assert_eq!(guest_notes[0], "[engine] shared battle #5 next: we join it (together)");
    assert!(
        guest_notes[1].ends_with("[\"shared battle #5: we're the guest (together)\"]"),
        "{guest_notes:?}"
    );

    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    assert_eq!((pair.host_ds.phase, pair.guest_ds.phase), (Phase::Ending, Phase::Ending));
    assert_eq!(result(&pair.host_ds), result(&pair.guest_ds), "the same result on both games");
    // the two games showed the same battle
    assert_eq!(pair.host_ds.clients.hp_of(2), pair.guest_ds.clients.own_hp());
    assert_eq!(pair.guest_ds.clients.hp_of(2), pair.host_ds.clients.own_hp());
    assert_eq!(pair.host_ds.clients.hp_of(1), pair.guest_ds.clients.hp_of(1));
    // every piece either link handed out carried the battle's number
    assert!(!pair.host_sent.is_empty() && pair.host_sent.iter().all(|&b| b == BATTLE));
    assert!(!pair.guest_sent.is_empty() && pair.guest_sent.iter().all(|&b| b == BATTLE));
    let (h, g) = (pair.host.state::<Ds<Game>>(None), pair.guest.state::<Ds<Game>>(None));
    assert_eq!(h.report.sent as usize, pair.host_sent.len());
    assert_eq!(h.report.received as usize, pair.guest_sent.len());
    assert_eq!((h.report.inbox, h.report.outbox, g.report.inbox, g.report.outbox), (0, 0, 0, 0));
    assert!(!h.on_engine && !g.on_engine, "both let go at their end requests");
    assert_eq!(h.shared.battle, BATTLE, "still the running battle through the closing");

    // on the map it is over
    pair.host_ds.leave_battle();
    pair.guest_ds.leave_battle();
    pair.frame();
    assert_eq!(pair.host.state::<Ds<Game>>(None).shared.battle, 0);
    assert_eq!(pair.guest.state::<Ds<Game>>(None).shared.battle, 0);
}

#[test]
fn a_shared_battle_that_starts_while_the_hosts_engine_loads_is_still_shared() {
    // (link.rs `refuse_ask` / `refuse_frame`: the pending battle is kept through the wait)
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Loading, 4, vec![1, 0]);
    for _ in 0..50 {
        pair.frame();
    }
    assert_eq!(pair.host_ds.box32(OFF_ATTACH), ATTACH_YES, "attached, waiting for the engine");
    assert!(!pair.host.state::<Ds<Game>>(None).on_engine);
    pair.engine = EngineState::Ready(&engine, &data);
    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    let notes = pair.host.take_notes();
    assert!(notes.iter().any(|n| n.ends_with("[\"shared battle #5: we host it (together)\"]")), "{notes:?}");
    assert_eq!((pair.host_ds.phase, pair.guest_ds.phase), (Phase::Ending, Phase::Ending));
    assert_eq!(result(&pair.host_ds), result(&pair.guest_ds), "the same result on both games");
    assert!(!pair.host_sent.is_empty() && pair.host_sent.iter().all(|&b| b == BATTLE));
}

#[test]
fn a_pending_shared_battle_is_forgotten_after_30_s_without_a_battle() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds =
        Ds::new(Game::versus(vec![tepig(0, 20)], vec![patrat(12, 2)], vec![]), SETUP_WILD, RULE_SINGLE);
    let mut link = Link::new(LinkSettings { seed: Some(11), ..LinkSettings::default() });
    link.receive("a piece of an older battle");
    link.set_shared(shared(true, 1));
    let s = link.state::<Ds<Game>>(None);
    assert_eq!((s.shared.battle, s.shared.role, s.shared.kind), (BATTLE, 1, 1));
    assert_eq!(s.report.inbox, 0, "an older battle's pieces are thrown away");
    assert!(s.report.versus);
    for _ in 0..SHARED_WAIT_FRAMES {
        ds.frame(&mut link, ready, Mode::Engine);
    }
    assert_eq!(link.state::<Ds<Game>>(None).shared.battle, BATTLE, "still pending after 1800 frames");
    ds.frame(&mut link, ready, Mode::Engine);
    let s = link.state::<Ds<Game>>(None);
    assert_eq!((s.shared.battle, s.shared.role), (0, 0), "its battle never started here");
    assert!(
        link.take_notes().contains(&"[engine] shared battle #5 never started here: forgotten".to_owned())
    );
    // the next battle is an ordinary one
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::Engine);
    let s = link.state::<Ds<Game>>(None);
    assert!(s.hosting && s.shared.battle == 0);
}

#[test]
fn the_co_op_session_can_call_a_pending_battle_off() {
    // (IronEngine.cpp `Abandon`, `HostGone`)
    let mut link: Link<'_> = Link::new(LinkSettings::default());
    link.set_shared(shared(false, 0));
    link.partner_event(PartnerEvent::HostGone);
    assert_eq!(link.state::<Ds<Game>>(None).shared.battle, 0, "the Host left before the battle");
    // a pending battle we would host isn't called off by "the Host left" (that's us) ...
    link.set_shared(shared(true, 0));
    link.partner_event(PartnerEvent::HostGone);
    assert_eq!(link.state::<Ds<Game>>(None).shared.battle, BATTLE);
    // ... but by our own game leaving the room
    link.partner_event(PartnerEvent::Abandon);
    assert_eq!(link.state::<Ds<Game>>(None).shared.battle, 0);
}

#[test]
fn a_guest_who_left_before_the_battle_asked_is_not_waited_for() {
    // (2026-12-22, card wzs3z3k4: they left the room while the Host's game still loaded the battle;
    // the Host waited for them for ever)
    let (engine, data) = loaded();
    for loading in [false, true] {
        let first = if loading { EngineState::Loading } else { EngineState::Ready(&engine, &data) };
        let mut pair = Pair::together(first, 9, vec![1; 8]);
        if loading {
            pair.frame(); // (its battle asked, our engine isn't there yet)
        }
        pair.host.partner_event(PartnerEvent::GuestGone);
        pair.down = true;
        pair.engine = EngineState::Ready(&engine, &data);
        pair.frames_until(20_000, |p| over(&p.host_ds));
    }
}

/// A Battle together whose start or first pieces the Guest's dropped connection lost: the Host's
/// battle has run `frames` without it.
fn guest_missed_the_start<'e>(engine: EngineState<'e>, frames: usize) -> Pair<'e> {
    let mut pair = Pair::together(engine, 4, vec![1, 0]);
    pair.down = true;
    for _ in 0..frames {
        pair.frame();
    }
    pair
}

#[test]
fn a_guest_who_comes_back_without_the_battle_is_not_waited_for() {
    // (card wzs3z3k4, review M2: the start, or the Guest's "can't come", was lost with its old
    // connection. The Host waited for its set-up for ever)
    let (engine, data) = loaded();
    for (frames, dropped_seen) in [(0, true), (400, true), (400, false)] {
        let mut pair = guest_missed_the_start(EngineState::Ready(&engine, &data), frames);
        if dropped_seen {
            pair.host.partner_event(PartnerEvent::GuestAway);
        }
        pair.host.partner_event(PartnerEvent::GuestBack);
        let back = pair.host_ds.now_ms;
        pair.frames_until(20_000, |p| over(&p.host_ds));
        let waited = pair.host_ds.now_ms - back;
        assert!((RESUME_MS..2 * RESUME_MS).contains(&waited), "ended {waited} ms after it was back");
    }
}

#[test]
fn a_guest_whose_resume_is_slow_plays_the_battle() {
    let (engine, data) = loaded();
    let mut pair = guest_missed_the_start(EngineState::Ready(&engine, &data), 400);
    pair.host.partner_event(PartnerEvent::GuestBack);
    let back = pair.host_ds.now_ms;
    pair.frames_until(20_000, |p| p.host_ds.now_ms - back > RESUME_MS - 500);
    pair.down = false;
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    assert_eq!(result(&pair.host_ds), result(&pair.guest_ds), "the same result on both games");
    assert!(pair.turns() > 0, "it was played");
}

#[test]
fn a_guest_still_loading_the_battle_asks_for_it_when_it_is_back() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 4, vec![1, 0]);
    pair.host.partner_event(PartnerEvent::GuestBack);
    pair.guest.partner_event(PartnerEvent::Resume);
    // (the Guest's game takes longer to load than the Host waits for a Resume)
    let back = pair.host_ds.now_ms;
    while pair.host_ds.now_ms - back < 2 * RESUME_MS {
        pair.host_frame();
        pair.carry_to_host();
    }
    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    assert_eq!(result(&pair.host_ds), result(&pair.guest_ds), "the same result on both games");
    assert!(pair.turns() > 0, "it was played");
}

#[test]
fn the_panel_says_waiting_while_the_other_player_chooses() {
    // (IronEngine.cpp `WaitingForPartner`: our relay has waited more than 20 frames for a request)
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 9, vec![1; 8]);
    pair.guest_ds.clients.think = 200; // the Guest's player takes 200 frames over each choice
    let mut waited = 0;
    let mut said = 0;
    pair.frames_until(20_000, |p| p.turns() >= 2);
    pair.frames_until(20_000, |p| {
        let s = p.host.state::<Ds<Game>>(None);
        // (the Host's player has chosen and its relay waits for the next request)
        if p.host_ds.box32(OFF_STATE) == STATE_WAIT_HOST
            && p.host_ds.box32(OFF_HOST_SEQ) != p.host_ds.box32(OFF_WAIT_SEQ)
        {
            waited += 1;
        } else {
            waited = 0;
        }
        said += usize::from(s.waiting_for_partner);
        assert_eq!(s.waiting_for_partner, s.report.waiting);
        assert!(!s.waiting_for_partner || waited > WAITING_AFTER as usize, "only after more than 20 frames");
        p.turns() >= 3
    });
    assert!(said > 100, "the Host's panel said so while the Guest chose ({said} frames)");
}

// --- the late Guest (IronEngine.cpp `hostLinger`, `hostOverFrame`, `LingerMs`) -----------------------

/// A Battle together whose Guest drops in turn 1, played until the Host's game has ended alone.
fn host_ends_alone<'e>(engine: EngineState<'e>) -> Pair<'e> {
    let mut pair = Pair::together(engine, 9, vec![1; 8]);
    pair.frames_until(20_000, |p| p.turns() >= 1);
    pair.down = true;
    pair.host.partner_event(PartnerEvent::GuestAway);
    pair.frames_until(20_000, |p| over(&p.host_ds));
    assert_eq!(pair.host_ds.phase, Phase::Ending);
    assert!(!over(&pair.guest_ds), "the Guest's game is still in turn 1");
    pair
}

#[test]
fn a_host_that_ends_alone_is_kept_until_its_guest_has_caught_up() {
    let (engine, data) = loaded();
    let mut pair = host_ends_alone(EngineState::Ready(&engine, &data));
    // the end request is written, but the Host stays through the game's closing
    let s = pair.host.state::<Ds<Game>>(None);
    assert!(s.hosting && s.on_engine, "kept: its Guest is behind");
    let notes = pair.host.take_notes();
    assert!(
        notes
            .iter()
            .any(|n| n.ends_with("[\"shared battle #5 ends here; the guest is behind: its host is kept\"]")),
        "{notes:?}"
    );
    let writes = pair.host_ds.writes.len();
    for _ in 0..30 {
        pair.frame();
    }
    assert_eq!(pair.host_ds.writes.len(), writes, "never stepped: nothing more is written to the game");

    // on the map it stays for the Guest: the co-op session still sees the battle, as its host
    pair.host_ds.leave_battle();
    pair.frame();
    let s = pair.host.state::<Ds<Game>>(None);
    assert!(s.hosting);
    assert_eq!((s.shared.battle, s.shared.role, s.shared.kind), (BATTLE, 1, 0));
    assert!(!s.report.running, "not a running battle any more");
    let notes = pair.host.take_notes();
    assert!(
        notes.iter().any(|n| n.ends_with(
            "[\"shared battle #5 is over here; the guest hasn't caught up: its host stays for it\"]"
        )),
        "{notes:?}"
    );

    // the Guest's connection is back: it asks for what it missed and plays to its end
    pair.down = false;
    pair.host.partner_event(PartnerEvent::GuestBack);
    pair.guest.partner_event(PartnerEvent::Resume);
    let sent_before = pair.host_sent.len();
    pair.frames_until(20_000, |p| over(&p.guest_ds));
    assert_eq!(pair.guest_ds.phase, Phase::Ending);
    assert_eq!(result(&pair.guest_ds), result(&pair.host_ds), "the same end on both");
    assert_eq!(pair.host_ds.clients.hp_of(2), pair.guest_ds.clients.own_hp());
    assert!(pair.host_sent.len() > sent_before, "the kept Host sent what the Guest had missed");
    assert!(pair.host_sent.iter().all(|&b| b == BATTLE), "under the battle's number, on the map too");
    // caught up: the Host is let go
    pair.frames_until(100, |p| !p.host.state::<Ds<Game>>(None).hosting);
    let notes = pair.host.take_notes();
    assert!(
        notes
            .iter()
            .any(|n| n.ends_with("[\"shared battle #5: the guest has caught up: its host is let go\"]")),
        "{notes:?}"
    );
    assert_eq!(pair.host.state::<Ds<Game>>(None).shared.battle, 0);
}

#[test]
fn a_guest_that_never_comes_back_is_waited_for_130_s() {
    let (engine, data) = loaded();
    let mut pair = host_ends_alone(EngineState::Ready(&engine, &data));
    pair.host_ds.leave_battle();
    pair.frame(); // (the wait starts on the map)
    // the test's clock: just short of 130 s later it is still kept
    pair.host_ds.now_ms += LINGER_MS - 1_000;
    pair.frame();
    assert!(pair.host.state::<Ds<Game>>(None).hosting);
    pair.host_ds.now_ms += 1_000;
    pair.frame();
    let s = pair.host.state::<Ds<Game>>(None);
    assert!(!s.hosting && s.shared.battle == 0);
    let notes = pair.host.take_notes();
    assert!(
        notes
            .iter()
            .any(|n| n.ends_with("[\"shared battle #5: the guest never caught up: its host is let go\"]")),
        "{notes:?}"
    );
}

#[test]
fn a_new_battle_lets_a_kept_host_go() {
    let (engine, data) = loaded();
    let mut pair = host_ends_alone(EngineState::Ready(&engine, &data));
    pair.host_ds.leave_battle();
    pair.frame();
    assert!(pair.host.state::<Ds<Game>>(None).hosting);
    pair.host_ds.start_battle();
    pair.frame();
    let s = pair.host.state::<Ds<Game>>(None);
    assert_eq!((s.shared.battle, s.report.role), (0, 0), "the old shared battle is gone");
    // the new battle was judged on its own, as an ordinary one (this Pretend game's three
    // clients aren't a layout the engine hosts outside a shared battle, so it is refused)
    let notes = pair.host.take_notes();
    assert!(
        notes.iter().any(|n| n.starts_with("[engine] not hostable: clients 0b111 with rule 1")),
        "{notes:?}"
    );
    assert!(!s.hosting, "the kept Host was let go");
}

// --- leaving (IronEngine.cpp `Abandon`, `HostGone`, `hostFrame`'s kind 3) -----------------------------

#[test]
fn leaving_the_room_in_the_middle_ends_the_battle_as_ran_away_on_both() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 9, vec![1; 8]);
    pair.frames_until(20_000, |p| p.turns() >= 2);
    // the Guest hears the Host has gone: after command 1 a shared battle is never handed to the
    // game's own server: attach = no, and the relay ends it as "ran away" itself
    pair.guest.partner_event(PartnerEvent::HostGone);
    let from = pair.guest_ds.writes.len();
    pair.frames_until(200, |p| over(&p.guest_ds));
    assert_eq!(pair.guest_ds.phase, Phase::Abandoned);
    assert_eq!(pair.guest_ds.box_writes(from).last(), Some(&(OFF_ATTACH, ATTACH_NO)));
    let notes = pair.guest.take_notes();
    assert!(notes.iter().any(|n| n.starts_with("[engine] the shared battle ends: ")), "{notes:?}");
    assert!(!pair.guest.state::<Ds<Game>>(None).on_engine);
    // the Host's own game leaves the room: the same there
    pair.host.partner_event(PartnerEvent::Abandon);
    pair.frames_until(200, |p| over(&p.host_ds));
    assert_eq!(pair.host_ds.phase, Phase::Abandoned);
    assert!(pair.host.take_notes().iter().any(|n| n.starts_with("[engine] gave up: ")));
    assert!(!pair.host.state::<Ds<Game>>(None).on_engine);
}

#[test]
fn a_shared_battle_given_up_before_command_1_ends_as_ran_away_not_by_the_game_rules() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 9, vec![1; 8]);
    pair.frame(); // (both attached)
    // the Guest hears at once that the Host has gone, before anything reached its clients
    pair.guest.partner_event(PartnerEvent::HostGone);
    pair.down = true;
    pair.frames_until(200, |p| over(&p.guest_ds));
    assert_eq!(pair.guest_ds.phase, Phase::Ending, "through the set-up and an end request");
    assert_eq!(result(&pair.guest_ds), RESULT_RAN);
    assert_eq!(pair.guest_ds.clients.commands, [ACMD_SETUP]);
    assert_eq!(pair.guest_ds.box32(OFF_ATTACH), ATTACH_YES, "never handed to the game's own server");
}

#[test]
fn a_shared_battle_whose_layout_the_host_cant_take_is_refused() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 9, vec![]);
    pair.host_ds.rule = RULE_SINGLE; // (not the double a Battle together is)
    pair.host_ds.start_battle();
    pair.down = true;
    pair.frames_until(200, |p| over(&p.host_ds));
    assert_eq!(pair.host_ds.phase, Phase::Ending);
    assert_eq!(result(&pair.host_ds), RESULT_RAN);
    let notes = pair.host.take_notes();
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("[engine] not hostable (a shared battle: the layouts don't match): ")),
        "{notes:?}"
    );
    assert_eq!(pair.host.state::<Ds<Game>>(None).shared.battle, 0, "the pending battle was used up");
}

// --- VS battles (IronEngine.cpp `hostAsk`, `hostPreview`, `SharedWinner`) ----------------------------

#[test]
fn a_vs_battle_shows_the_other_players_name_and_keeps_the_winner() {
    let (engine, data) = loaded();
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
    let as_foe = |mut p: Vec<GameMon>| {
        for m in p.iter_mut() {
            m.id += 12;
        }
        p
    };
    let mut pair = Pair::new(
        EngineState::Ready(&engine, &data),
        Game::versus(six(0, 30), as_foe(six(0, 70)), vec![]),
        Game::versus(six(0, 70), as_foe(six(0, 30)), vec![]),
        SETUP_TRAINER,
        1,
    );
    pair.host_ds.trainer = Some(7); // (the game's own trainer for a link battle: not the foe here)
    pair.host_ds.start_battle();
    // each game's own team preview screen comes up, titled with the other player's name
    pair.frames_until(200, |p| p.host.team_preview().status == 1 && p.guest.team_preview().status == 1);
    let (hp, gp) = (pair.host.team_preview(), pair.guest.team_preview());
    assert_eq!((hp.title.as_str(), gp.title.as_str()), ("Rosa", "Nate"));
    assert_eq!((hp.trainer, gp.trainer), (u32::MAX, u32::MAX), "the foe is a player, not a trainer");
    assert_eq!((hp.pick, hp.our_count, hp.their_count), (4, 6, 6));
    assert_eq!((gp.pick, gp.our_count, gp.their_count), (4, 6, 6));
    assert!(gp.ours.iter().all(|m| m.max_hp > 0 && m.level == u32::from(VS_LEVEL)), "level 50");
    assert!(pair.host.state::<Ds<Game>>(None).report.versus);
    assert_eq!(pair.host.state::<Ds<Game>>(None).winner, -2, "not known yet");

    // the Guest's picks go to the Host as a co-op message; a bad pick is refused on its own game
    pair.guest.send_team_preview(&[0, 0, 1, 2]);
    pair.frame();
    assert_eq!(pair.guest.team_preview().last_send, 0);
    pair.guest.send_team_preview(&[4, 5, 0, 1]);
    pair.host.send_team_preview(&[1, 0, 2, 3]);
    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    assert_eq!((pair.host_ds.phase, pair.guest_ds.phase), (Phase::Ending, Phase::Ending));
    let species =
        |ds: &Ds<Game>, c: usize| ds.clients.mons[c].iter().take(4).map(|m| m.species).collect::<Vec<_>>();
    assert_eq!(species(&pair.host_ds, 0), [495, 498, 501, 504], "the Host's picks, leads first");
    assert_eq!(species(&pair.host_ds, 1), [506, 519, 498, 495], "the Guest's picks on the Host's game");
    assert_eq!(species(&pair.guest_ds, 0), species(&pair.host_ds, 1));
    // no rewards: both end as "ran" with nothing written back; the panel shows who won
    assert_eq!((result(&pair.host_ds), result(&pair.guest_ds)), (RESULT_RAN, RESULT_RAN));
    let (hw, gw) = (pair.host.state::<Ds<Game>>(None).winner, pair.guest.state::<Ds<Game>>(None).winner);
    assert!(matches!((hw, gw), (1, 0) | (0, 1) | (-1, -1)), "one won and the other lost: {hw} {gw}");
    // kept after the battle, on the map
    pair.host_ds.leave_battle();
    pair.guest_ds.leave_battle();
    pair.frame();
    let (h, g) = (pair.host.state::<Ds<Game>>(None), pair.guest.state::<Ds<Game>>(None));
    assert_eq!((h.winner, g.winner), (hw, gw));
    assert_eq!((h.report.winner, g.report.winner), (hw, gw));
    assert_eq!(pair.host.team_preview().title, "", "no screen without a battle");
}
