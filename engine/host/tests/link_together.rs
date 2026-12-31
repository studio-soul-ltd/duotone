//! The Battle link's rules for **Battles together** and **VS battles**: two links, two Pretend games.
//!
//! As tests/link.rs, for the rules that need the other player's game (the app glue's Engine 5
//! part: `SetShared`, `hostAsk`'s guest half, `drain` / `feed`, `hostLinger`, `hostOverFrame`,
//! `Abandon` … in the fork's `IronEngine.cpp`, as they behaved before Refactor 5). Each [`Ds`] is
//! one DS with its own [`Link`]; the test carries the co-op messages between them (the app's
//! third job) and can cut the connection. Only the Host's game is given an engine: the Guest's
//! link never needs one. Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine::affixes::Affixes;
use duo_engine::run_effects::Roll;
use duo_engine_host::Guest;
use duo_engine_host::host::*;
use duo_engine_host::link::game::PARTNER_TRAINERS;
use duo_engine_host::link::{
    EngineState, LINGER_MS, Link, LinkSettings, Mode, PartnerEvent, RESUME_MS, SHARED_WAIT_FRAMES, Shared,
    WAITING_AFTER,
};
use duo_engine_host::mailbox::*;
use duo_engine_host::runs::RunOn;
use duo_engine_host::scq::{AffixAct, Command, id::*};
use duo_engine_host::wire::Body;

mod common;
mod pretend;
use common::ours;
use pretend::ds::*;
use pretend::pair::*;

/// The co-op session's number for the shared battle in these tests.
const BATTLE: u32 = 5;

/// "Haunted by Giratina": it works in every attack (src/affixes.json).
const GIRATINA: u8 = 3;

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

/// This game's closing says the battle was called off.
fn called_off(link: &Link<'_>) -> bool {
    link.state::<Ds<Game>>(None).called_off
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
        if kind == 0 {
            // (the partner's character is our ally's trainer: partner.cpp)
            pair.host_ds.ally = Some(PARTNER_TRAINERS[1]);
            pair.guest_ds.ally = Some(PARTNER_TRAINERS[0]);
        }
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
                self.guest.receive(battle, &piece);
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
                self.host.receive(battle, &piece);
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
    assert!(!called_off(&pair.host) && !called_off(&pair.guest));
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

/// The Host's rules make it act; each player's game is told of it by its own queue, with its own
/// number for the Pokémon (the other player's is 6 here).
#[test]
fn an_affix_acts_on_both_screens() {
    const BOTH_WILD: u32 = 1 << 12 | 1 << 13;
    let (engine, data) = loaded();
    let dialga = Affixes { rarity: 1, ids: vec![1], ..Default::default() };
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let mine = |mut m: GameMon, id: u8| {
        m.id = id;
        m
    };
    let mut tepig_ours = tepig(0, 14);
    tepig_ours.affixes = dialga;
    let theirs = mine(tepig_ours.clone(), 6);
    let mut pair = Pair::new(
        EngineState::Ready(&engine, &data),
        Game::together(vec![tepig_ours], wild(), vec![mine(snivy(0, 14), 6)], vec![1; 8]),
        Game::together(vec![snivy(0, 14)], wild(), vec![theirs], vec![1; 8]),
        SETUP_WILD,
        0,
    );
    let sent = |ds: &Ds<Game>| ds.clients.commands.contains(&ACMD_SERVER_COMMANDS);
    pair.frames_until(300, |p| sent(&p.host_ds) && sent(&p.guest_ds));
    pair.host_ds.client_queue(9999, 9999);
    pair.guest_ds.client_queue(9999, 9999);
    pair.frame();
    assert_eq!(
        pair.host.take_affix_acts(),
        [AffixAct { pokemon: 0, affix: 1, changed: BOTH_WILD, spent: false }]
    );
    assert_eq!(
        pair.guest.take_affix_acts(),
        [AffixAct { pokemon: 6, affix: 1, changed: BOTH_WILD, spent: false }]
    );
}

/// An affix that makes a move better comes before the move's animation, at the same place of the queue
/// on both games.
#[test]
fn both_screens_show_a_moves_affix_before_its_animation() {
    let (engine, data) = loaded();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let mine = |mut m: GameMon, id: u8| {
        m.id = id;
        m
    };
    let mut strong = tepig(0, 14);
    strong.affixes = Affixes { rarity: 1, ids: vec![GIRATINA], ..Default::default() };
    let theirs = mine(strong.clone(), 6);
    let mut pair = Pair::new(
        EngineState::Ready(&engine, &data),
        Game::together(vec![strong], wild(), vec![mine(snivy(0, 14), 6)], vec![0; 8]),
        Game::together(vec![snivy(0, 14)], wild(), vec![theirs], vec![0; 8]),
        SETUP_WILD,
        0,
    );
    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    // what each game was told around its name, with the Tepig's number there
    let around = |ds: &Ds<Game>, tepig: u32| -> Vec<Command> {
        let named = (SET_MESSAGE, vec![ours("set", "affix_giratina"), tepig]);
        let at = ds.clients.played.iter().position(|c| *c == named).expect("Giratina's name");
        ds.clients.played[at - 1..at + 3].to_vec()
    };
    let (host, guest) = (around(&pair.host_ds, 0), around(&pair.guest_ds, 6));
    let ids = |told: &[Command]| told.iter().map(|c| c.0).collect::<Vec<_>>();
    assert_eq!(ids(&host)[..3], [MOVE_MESSAGE, SET_MESSAGE, MOVE_ANIM]);
    assert_eq!(ids(&host), ids(&guest));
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
    let s = pair.host.state::<Ds<Game>>(None);
    assert!(!s.on_engine);
    assert_eq!((s.shared.battle, s.shared.role, s.shared.kind), (BATTLE, 1, 0), "the co-op session sees it");
    // (a Guest back from a drop meanwhile gets its battle, not an end)
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.frame();
    assert!(pair.host_sent.is_empty());
    let report = pair.host.state::<Ds<Game>>(None).report;
    assert_eq!((report.battle, report.role), (BATTLE, 1), "the control port sees it too");
    assert!(report.pending && !report.running);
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
    link.set_shared(Shared { battle: BATTLE - 1, ..shared(true, 1) });
    assert!(link.receive(BATTLE - 1, "a piece of an older battle"));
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
    assert_eq!(link.next_outgoing(), Some((BATTLE, Body::battle_over(1).to_text())), "its Guest is told");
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

#[test]
fn a_battle_called_off_while_the_hosts_engine_loads_ends() {
    // (card 0pl6wz1d: the partner declines it; the co-op session asks which battle is on first)
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Loading, 9, vec![1; 8]);
    pair.host_frame();
    assert_eq!(pair.host.state::<Ds<Game>>(None).shared.battle, BATTLE);
    pair.host.partner_event(PartnerEvent::Abandon);
    assert_eq!(pair.host.state::<Ds<Game>>(None).shared.battle, 0);
    pair.engine = EngineState::Ready(&engine, &data);
    while !over(&pair.host_ds) {
        pair.host_frame();
    }
    assert_eq!(result(&pair.host_ds), RESULT_RAN);
    // left while it still loads (the battle code gone): no battle of ours is left over
    let mut pair = Pair::together(EngineState::Loading, 9, vec![1; 8]);
    pair.host_frame();
    pair.host_ds.leave_battle();
    pair.host_frame();
    assert_eq!(pair.host.state::<Ds<Game>>(None).shared.battle, 0);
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
        assert!(called_off(&pair.host), "its closing says so");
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

/// How far the Guest's game is when its connection drops ([`guest_asks_too_late`]).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Heard {
    /// The start only: its game still loads the battle when it asks.
    Start,
    /// The start: its battle waits for its first request (the opening screen).
    Opening,
    /// The set-up too, but its answer was lost.
    SetUp,
}

/// A Battle together whose Host gave its Guest up: the Guest asks for the battle only once the
/// Host's has ended.
fn guest_asks_too_late<'e>(engine: EngineState<'e>, heard: Heard, host_on_map: bool) -> Pair<'e> {
    let mut pair = Pair::together(engine, 4, vec![1, 0]);
    if heard == Heard::SetUp {
        while pair.host_sent.is_empty() {
            pair.host_frame();
        }
    }
    pair.down = true;
    pair.host.partner_event(PartnerEvent::GuestBack);
    while !over(&pair.host_ds) {
        pair.host_frame();
        if heard != Heard::Start {
            pair.guest_frame();
        }
    }
    if host_on_map {
        pair.host_ds.leave_battle();
        pair.host_frame();
    }
    pair.down = false;
    pair.guest.partner_event(PartnerEvent::Resume);
    pair
}

#[test]
fn a_guest_who_asks_after_the_hosts_battle_has_ended_is_told_so() {
    // (card xh8jo0pz: nobody answered, and the Guest's game stayed on the opening screen for ever)
    let (engine, data) = loaded();
    for heard in [Heard::Start, Heard::Opening, Heard::SetUp] {
        for host_on_map in [false, true] {
            let mut pair = guest_asks_too_late(EngineState::Ready(&engine, &data), heard, host_on_map);
            assert_eq!(pair.turns(), 0, "the Host never played");
            pair.frames_until(600, |p| over(&p.guest_ds));
            if pair.guest_ds.phase == Phase::Ending {
                assert_eq!(result(&pair.guest_ds), RESULT_RAN, "{heard:?}, host on the map: {host_on_map}");
            } else {
                assert_eq!(pair.guest_ds.phase, Phase::Abandoned, "(the relay ends it as ran away itself)");
            }
            assert!(!pair.guest.state::<Ds<Game>>(None).on_engine);
            assert!(called_off(&pair.guest), "{heard:?}, host on the map: {host_on_map}");
        }
    }
}

/// Both games play `pair`'s battle to its end, but the Guest's connection dies as the Host sends that
/// end: the Host has it, the Guest still waits for it.
fn guest_loses_the_end(pair: &mut Pair<'_>) {
    let mut lost = false;
    for _ in 0..20_000 {
        if over(&pair.host_ds) {
            break;
        }
        pair.host_ds.frame(&mut pair.host, pair.engine, Mode::Engine);
        while let Some((battle, piece)) = pair.host.next_outgoing() {
            let sent = Body::from_text(&piece).unwrap();
            lost |= matches!(sent, Body::Request(q) if matches!(q.request, Request::End { .. }));
            if !lost {
                pair.guest.receive(battle, &piece);
            }
        }
        pair.guest_frame();
    }
    assert!(over(&pair.host_ds) && lost && !over(&pair.guest_ds), "the Guest waits for the end");
}

/// Where the Host's game is when the Guest is back.
#[derive(Debug, Clone, Copy, PartialEq)]
enum HostIsNow {
    Closing,
    OnTheMap,
    InItsNextBattle,
}

/// The Host's game goes there.
fn host_goes_on(pair: &mut Pair<'_>, to: HostIsNow) {
    if to != HostIsNow::Closing {
        pair.host_ds.leave_battle();
        pair.host_frame();
    }
    if to == HostIsNow::InItsNextBattle {
        let own = Game::versus(
            vec![tepig(0, 14), oshawott(1, 14)],
            vec![patrat(12, 9), lillipup(13, 9)],
            vec![1; 8],
        );
        let mut ds = Ds::new(own, SETUP_WILD, RULE_DOUBLE);
        ds.now_ms = pair.host_ds.now_ms;
        ds.start_battle(); // (twice: each battle has a stamp of its own, and the first one's is taken)
        ds.start_battle();
        pair.host_ds = ds;
        for _ in 0..5 {
            pair.host_frame();
        }
        let s = pair.host.state::<Ds<Game>>(None);
        assert!(s.hosting && s.shared.battle == 0, "its own battle, not a shared one");
    }
}

#[test]
fn a_guest_who_lost_only_the_hosts_end_gets_it_again() {
    // (card yi7kasmd: the Host had let its battle go, and the Guest's ended as ran away: not won, no
    // effort values, no catch)
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    // as it ends when nothing is lost
    let mut whole = Pair::together(ready, 4, vec![1, 0]);
    whole.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    let want = &whole.guest_ds.clients.end;
    assert!(
        matches!(want, Some(Request::End { result: RESULT_WON, mons, rewards, .. })
            if !mons.is_empty() && !rewards.is_empty()),
        "it won and earned something: {want:?}"
    );

    for host_now in [HostIsNow::Closing, HostIsNow::OnTheMap, HostIsNow::InItsNextBattle] {
        let mut pair = Pair::together(ready, 4, vec![1, 0]);
        guest_loses_the_end(&mut pair);
        host_goes_on(&mut pair, host_now);
        pair.guest.partner_event(PartnerEvent::Resume);
        pair.frames_until(600, |p| over(&p.guest_ds));
        assert_eq!(pair.guest_ds.phase, Phase::Ending, "{host_now:?}");
        assert_eq!(&pair.guest_ds.clients.end, want, "{host_now:?}");
        assert_eq!(pair.guest.state::<Ds<Game>>(None).winner, 1, "{host_now:?}");
        let hosting = pair.host.state::<Ds<Game>>(None).hosting;
        assert_eq!(hosting, host_now == HostIsNow::InItsNextBattle, "the Host's own battle goes on");
    }
}

#[test]
fn a_guest_who_lost_the_end_of_its_catch_gets_it_again() {
    const MASTER_BALL: u16 = 1;
    let (engine, data) = loaded();
    // the Guest throws at the second foe (battle position 3) in turn 1
    let battle = || {
        let mut pair = Pair::together(EngineState::Ready(&engine, &data), 3, vec![1, 0]);
        pair.guest_ds.clients.balls = vec![Some((MASTER_BALL, 3))];
        pair
    };
    let mut whole = battle();
    whole.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    let want = &whole.guest_ds.clients.end;
    assert!(
        matches!(want, Some(Request::End { result: RESULT_CAUGHT, caught_pos: 1, mons, .. })
            if mons.iter().any(|m| m.id == 13)),
        "it caught the Lillipup: {want:?}"
    );

    let mut pair = battle();
    guest_loses_the_end(&mut pair);
    host_goes_on(&mut pair, HostIsNow::OnTheMap);
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.frames_until(600, |p| over(&p.guest_ds));
    assert_eq!(&pair.guest_ds.clients.end, want);
}

#[test]
fn a_guest_who_lost_the_end_of_a_vs_battle_gets_it_again() {
    let (engine, data) = loaded();
    let mut pair = vs_pair(EngineState::Ready(&engine, &data));
    pair.frames_until(200, |p| p.host.team_preview().status == 1 && p.guest.team_preview().status == 1);
    pair.guest.send_team_preview(&[0, 1, 2, 3]);
    pair.host.send_team_preview(&[0, 1, 2, 3]);
    guest_loses_the_end(&mut pair);
    host_goes_on(&mut pair, HostIsNow::OnTheMap);
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.frames_until(600, |p| over(&p.guest_ds));
    assert_eq!(pair.guest_ds.phase, Phase::Ending);
    // (a VS battle ends as "ran" on both, with nothing to write back: the panel shows who won)
    let Some(Request::End { result, mons, rewards, .. }) = &pair.guest_ds.clients.end else { panic!() };
    assert!(*result == RESULT_RAN && mons.is_empty() && rewards.is_empty());
    let (hw, gw) = (pair.host.state::<Ds<Game>>(None).winner, pair.guest.state::<Ds<Game>>(None).winner);
    assert!(matches!((hw, gw), (1, 0) | (0, 1)), "one won and the other lost: {hw} {gw}");
}

#[test]
fn an_end_lost_twice_is_sent_twice() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 4, vec![1, 0]);
    guest_loses_the_end(&mut pair);
    host_goes_on(&mut pair, HostIsNow::OnTheMap);
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.guest_frame();
    assert!(pair.host.next_outgoing().is_some(), "sent, and lost with the new connection too");
    while pair.host.next_outgoing().is_some() {}
    // (the wait counts from when the Guest was last heard)
    pair.host_ds.now_ms += LINGER_MS - 1_000;
    pair.host_frame();
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.guest_frame();
    while pair.host.next_outgoing().is_some() {}
    pair.host_ds.now_ms += LINGER_MS - 1_000;
    pair.host_frame();
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.frames_until(600, |p| over(&p.guest_ds));
    assert_eq!(result(&pair.guest_ds), RESULT_WON);
}

#[test]
fn a_lost_end_is_not_sent_for_another_battle_of_the_same_number() {
    // (battle numbers begin again at 1 on every map)
    let (engine, data) = loaded();
    let resume = Guest::resume_from_the_start();
    let after = || {
        let mut pair = Pair::together(EngineState::Ready(&engine, &data), 4, vec![1, 0]);
        guest_loses_the_end(&mut pair);
        host_goes_on(&mut pair, HostIsNow::OnTheMap);
        pair
    };
    // a new one that we don't host after all: ran away, not the old one's end
    let mut pair = after();
    pair.host.set_shared(shared(true, 0));
    pair.host.refuse_shared(BATTLE);
    assert_eq!(pair.host.next_outgoing(), Some((BATTLE, Body::battle_over(1).to_text())));
    assert!(pair.host.receive(BATTLE, &resume));
    assert_eq!(pair.host.next_outgoing(), Some((BATTLE, Body::battle_over(1).to_text())));
    assert!(pair.host.next_outgoing().is_none());
    // one the partner hosts (each game counts its own): its pieces are left for it
    let mut pair = after();
    assert!(!pair.host.receive(BATTLE, &Body::Result { won: None }.to_text()), "not ours: offered again");
    pair.host.set_shared(shared(false, 0));
    assert!(pair.host.receive(BATTLE, &Body::Result { won: None }.to_text()));
    assert_eq!(pair.host.state::<Ds<Game>>(None).report.inbox, 1);
}

#[test]
fn a_lost_end_is_forgotten_130_s_after_the_guest_was_heard() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 4, vec![1, 0]);
    guest_loses_the_end(&mut pair);
    host_goes_on(&mut pair, HostIsNow::OnTheMap);
    pair.host_ds.now_ms += LINGER_MS;
    pair.host_frame();
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.frames_until(600, |p| over(&p.guest_ds));
    assert_eq!(pair.guest_ds.phase, Phase::Abandoned, "told that it is over (the relay ends it as ran away)");
}

#[test]
fn only_a_resume_is_answered_for_a_battle_that_is_not_ours() {
    let mut link: Link<'_> = Link::new(LinkSettings::default());
    // (it may start here yet: the co-op session keeps its pieces)
    assert!(!link.receive(BATTLE, &Body::Mega { mask: 1 }.to_text()));
    assert!(!link.receive(BATTLE, "not a piece"));
    assert_eq!(link.next_outgoing(), None);
    let resume = Body::Resume { next: 3, answered: 2 }.to_text();
    assert!(link.receive(BATTLE, &resume));
    let (battle, answer) = link.next_outgoing().expect("an answer");
    assert_eq!(battle, BATTLE);
    let Body::Request(end) = Body::from_text(&answer).unwrap() else { panic!("{answer}") };
    assert_eq!(end.seq, 3, "the request it asked for");
    assert!(matches!(end.request, Request::Detach { .. }) && !end.skip);
    // the battle that is on, or about to be, takes its own
    link.set_shared(shared(true, 0));
    assert!(link.receive(BATTLE, &resume));
    assert_eq!(link.next_outgoing(), None);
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

// --- the late Guest (link/late.rs) -----------------------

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
fn a_battle_the_host_ends_alone_goes_on_for_its_guest() {
    let (engine, data) = loaded();
    let mut pair = host_ends_alone(EngineState::Ready(&engine, &data));
    // the end request is written: the Host's own engine is free
    let s = pair.host.state::<Ds<Game>>(None);
    assert!(!s.hosting && !s.on_engine);
    let writes = pair.host_ds.writes.len();
    for _ in 0..30 {
        pair.frame();
    }
    assert_eq!(pair.host_ds.writes.len(), writes, "nothing more is written to the game");

    // on the map it is over for the co-op session
    pair.host_ds.leave_battle();
    pair.frame();
    let s = pair.host.state::<Ds<Game>>(None);
    assert_eq!((s.shared.battle, s.report.running), (0, false));

    // the Guest's connection is back: it asks for what it missed and plays to its end
    pair.down = false;
    pair.host.partner_event(PartnerEvent::GuestBack);
    pair.guest.partner_event(PartnerEvent::Resume);
    let sent_before = pair.host_sent.len();
    pair.frames_until(20_000, |p| over(&p.guest_ds));
    assert_eq!(pair.guest_ds.phase, Phase::Ending);
    assert_eq!(result(&pair.guest_ds), result(&pair.host_ds), "the same end on both");
    assert_eq!(pair.host_ds.clients.hp_of(2), pair.guest_ds.clients.own_hp());
    assert!(pair.host_sent.len() > sent_before, "the Guest was sent what it had missed");
    assert!(pair.host_sent.iter().all(|&b| b == BATTLE), "under the battle's number, on the map too");
    let notes = pair.host.take_notes();
    let rest = "[engine] shared battle #5: over here; its guest is back and gets the rest of it";
    assert!(notes.iter().any(|n| n == rest), "{notes:?}");
}

#[test]
fn a_guest_in_turn_1_catches_up_while_the_host_is_in_its_next_battle() {
    // (until 2026-12-24 the Host's next battle let the older one go: the Guest's ended as ran away)
    let (engine, data) = loaded();
    let mut pair = host_ends_alone(EngineState::Ready(&engine, &data));
    let host_result = result(&pair.host_ds);
    host_goes_on(&mut pair, HostIsNow::InItsNextBattle);
    pair.down = false;
    pair.guest.partner_event(PartnerEvent::Resume);
    pair.frames_until(20_000, |p| over(&p.guest_ds));
    assert_eq!(pair.guest_ds.phase, Phase::Ending);
    assert_eq!(result(&pair.guest_ds), host_result, "the same end on both");
}

#[test]
fn a_new_battle_is_not_taken_for_the_shared_one_over_here() {
    let (engine, data) = loaded();
    let mut pair = host_ends_alone(EngineState::Ready(&engine, &data));
    pair.host_ds.leave_battle();
    pair.frame();
    pair.host_ds.start_battle();
    pair.frame();
    let s = pair.host.state::<Ds<Game>>(None);
    assert_eq!((s.shared.battle, s.report.role), (0, 0), "the one over here isn't it");
    // the new battle was judged on its own, not as the shared one (and refused: the partner stands
    // in it as our ally, and nobody announced it)
    let notes = pair.host.take_notes();
    assert!(notes.iter().any(|n| *n == CALLED_OFF), "{notes:?}");
    assert!(!s.hosting);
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
    assert!(!called_off(&pair.host) && !called_off(&pair.guest), "a turn was played");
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
    assert!(called_off(&pair.guest));
    // our own game leaves: the same for the Host's
    pair.host.partner_event(PartnerEvent::Abandon);
    pair.frames_until(200, |p| over(&p.host_ds));
    assert!(called_off(&pair.host));
}

#[test]
fn a_shared_battle_left_at_its_first_choice_is_called_off() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 9, vec![1; 8]);
    pair.host_ds.clients.think = 10_000; // (both players are still choosing)
    pair.guest_ds.clients.think = 10_000;
    let asked = |ds: &Ds<Game>| ds.clients.commands.contains(&ACMD_CHOOSE);
    pair.frames_until(2_000, |p| asked(&p.host_ds) && asked(&p.guest_ds));
    pair.down = true;
    pair.guest.partner_event(PartnerEvent::HostGone);
    pair.host.partner_event(PartnerEvent::Abandon);
    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    assert!(called_off(&pair.host) && called_off(&pair.guest), "nobody had a turn");
}

#[test]
fn running_from_a_battle_together_in_its_first_turn_is_not_called_off() {
    let (engine, data) = loaded();
    let mut pair = Pair::together(EngineState::Ready(&engine, &data), 2, vec![RUN]);
    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    assert_eq!((pair.turns(), result(&pair.host_ds)), (1, RESULT_RAN), "they got away at once");
    assert!(!called_off(&pair.host) && !called_off(&pair.guest));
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

/// Why the Host's game can't play a shared battle.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cant {
    /// Its engine is still loading after 10 s.
    StillLoading,
    /// Its engine didn't load.
    Failed,
    /// The battle's layout isn't one the engine takes.
    Layout,
}

#[test]
fn a_guest_whose_host_refuses_the_battle_ends_too() {
    // (review of 2026-12-23, L1: nothing was sent, and the Guest's game stayed on the opening screen
    // for ever, without any drop)
    let (engine, data) = loaded();
    for cant in [Cant::StillLoading, Cant::Failed, Cant::Layout] {
        let state = match cant {
            Cant::StillLoading => EngineState::Loading,
            Cant::Failed => EngineState::Failed,
            Cant::Layout => EngineState::Ready(&engine, &data),
        };
        let mut pair = Pair::together(state, 9, vec![]);
        if cant == Cant::Layout {
            pair.host_ds.rule = RULE_SINGLE; // (not the double a Battle together is)
            pair.host_ds.start_battle();
        }
        pair.frames_until(2000, |p| over(&p.host_ds) && over(&p.guest_ds));
        assert_eq!(result(&pair.host_ds), RESULT_RAN, "{cant:?}");
        assert_eq!(result(&pair.guest_ds), RESULT_RAN, "{cant:?}");
        assert!(called_off(&pair.host) && called_off(&pair.guest), "{cant:?}");
        assert_eq!(pair.host_sent, [BATTLE], "{cant:?}: told once");
    }
}

#[test]
fn a_guest_whose_host_never_starts_the_battle_ends_too() {
    // (a VS battle the Host's own game doesn't take in time: the co-op session gives it up,
    // IronCoop.cpp `battleStarts`)
    let mut pair = Pair::together(EngineState::Failed, 9, vec![]);
    pair.host.partner_event(PartnerEvent::Abandon);
    pair.host.refuse_shared(BATTLE);
    let (battle, end) = pair.host.next_outgoing().expect("its Guest is told");
    assert!(pair.guest.receive(battle, &end));
    while !over(&pair.guest_ds) {
        pair.guest_frame();
    }
    assert_eq!(result(&pair.guest_ds), RESULT_RAN);
}

#[test]
fn a_refused_battle_doesnt_start_here_either() {
    // (re-review of 2026-12-23, N3: refused while it was still to come, the Guest's battle ended and
    // the Host's started and waited for it for ever)
    let (engine, data) = loaded();
    for asked in [false, true] {
        // (asked: our game's battle is there and waits for the engine)
        let mut pair = Pair::together(EngineState::Loading, 9, vec![1; 8]);
        if asked {
            pair.host_frame();
        }
        assert_eq!(pair.host.state::<Ds<Game>>(None).shared.battle, BATTLE, "asked: {asked}");
        pair.host.refuse_shared(BATTLE);
        assert_eq!(pair.host.state::<Ds<Game>>(None).shared.battle, 0, "asked: {asked}");
        assert!(pair.host.next_outgoing().is_some_and(|(battle, _)| battle == BATTLE), "asked: {asked}");
        assert!(pair.host.next_outgoing().is_none(), "asked: {asked}: told once");
        if asked {
            pair.engine = EngineState::Ready(&engine, &data);
            while !over(&pair.host_ds) {
                pair.host_frame();
            }
            assert_eq!(result(&pair.host_ds), RESULT_RAN);
            assert!(called_off(&pair.host), "its closing says so");
        }
    }
}

#[test]
fn only_the_refused_battle_is_called_off() {
    let mut link: Link<'_> = Link::new(LinkSettings::default());
    link.set_shared(shared(true, 0));
    link.refuse_shared(0); // (no battle)
    assert!(link.next_outgoing().is_none(), "nobody is told about battle 0");
    link.refuse_shared(BATTLE + 1); // (an older one)
    assert_eq!(link.next_outgoing().map(|(battle, _)| battle), Some(BATTLE + 1));
    assert_eq!(link.state::<Ds<Game>>(None).shared.battle, BATTLE, "ours is still to come");
}

// --- VS battles (IronEngine.cpp `hostAsk`, `hostPreview`, `SharedWinner`) ----------------------------

/// A run for two players (docs/DUNGEON_REVAMP.md "Built: run-coop"): the guest's own run, the same
/// as the host's, greys its Bag under No Medicine; without a run on, or in a VS battle, nothing.
#[test]
fn a_guest_s_bag_follows_the_run_both_players_are_in() {
    let (engine, data) = loaded();
    let no_medicine = || RunOn { dungeon: 2, roll: Roll::from_codes(&[0x2002, 0, 0, 0]), own: true };
    for (run, kind, refuses) in [(true, 0, true), (false, 0, false), (true, 1, false)] {
        let mut pair = Pair::together(EngineState::Ready(&engine, &data), 4, vec![1, 0]);
        pair.guest.set_shared(shared(false, kind));
        pair.guest.set_run(run.then(no_medicine));
        assert!(!pair.guest.state::<Ds<Game>>(None).run_refuses_items, "no battle yet");
        pair.guest_frame();
        let s = pair.guest.state::<Ds<Game>>(None);
        assert!(s.on_engine && !s.hosting && !s.called_off);
        assert_eq!(s.run_refuses_items, refuses, "run {run}, kind {kind}");
    }
}

/// The note of an unshared battle with the other player's character in it.
const CALLED_OFF: &str = "[engine] not hostable: a shared battle that was called off";

/// A shared battle (kind 0 together, 1 VS) called off after this game had built it and before it
/// asks: it ends as "ran away" with no turn played, whoever hosts it.
fn called_off_is_not_played(kind: u32, ds: impl Fn() -> Ds<Game>) {
    let (engine, data) = loaded();
    for (we_host, event) in [(true, PartnerEvent::Abandon), (false, PartnerEvent::HostGone)] {
        let mut ds = ds();
        let what = format!("type {}, we host: {we_host}", ds.battle_type);
        ds.start_battle();
        let mut link = Link::new(LinkSettings::default());
        link.set_shared(shared(we_host, kind));
        link.partner_event(event);
        for _ in 0..500 {
            ds.frame(&mut link, EngineState::Ready(&engine, &data), Mode::Engine);
            if over(&ds) {
                break;
            }
        }
        assert!(over(&ds), "{what}");
        assert_eq!(result(&ds), RESULT_RAN, "{what}");
        assert_eq!(ds.clients.turn, 0, "{what}: no turn of it was played");
        assert!(called_off(&link), "{what}: its closing says so");
        let notes = link.take_notes();
        assert!(notes.iter().any(|n| *n == CALLED_OFF), "{what}: {notes:?}");
    }
}

#[test]
fn a_battle_together_called_off_before_it_asks_is_not_played_beside_the_ai() {
    // (it would be an ordinary battle with an ally: the partner's team, played by the AI)
    for (battle_type, partner) in [(SETUP_WILD, PARTNER_TRAINERS[0]), (SETUP_TRAINER, PARTNER_TRAINERS[1])] {
        called_off_is_not_played(0, || {
            let foes = vec![patrat(12, 9), lillipup(13, 9)];
            let game = Game::together(vec![tepig(0, 30)], foes, vec![snivy(6, 30)], vec![]);
            let mut ds = Ds::new(game, battle_type, RULE_DOUBLE);
            ds.ally = Some(partner);
            ds
        });
    }
}

#[test]
fn a_vs_battle_called_off_before_it_asks_is_not_played_against_the_ai() {
    // (seen 2026-12-23, coop_join vs-busy: the partner declined it after our game had taken its start,
    // and our game played it as a battle against a trainer with the partner's team)
    called_off_is_not_played(1, || {
        let team = |from: u8| vec![tepig(from, 30), snivy(from + 1, 30)];
        let mut ds = Ds::new(Game::versus(team(0), team(12), vec![1; 8]), SETUP_TRAINER, RULE_DOUBLE);
        ds.trainer = Some(PARTNER_TRAINERS[0]);
        ds
    });
}

/// A VS battle about to start: six Pokémon each, all brought to level 50.
fn vs_pair<'e>(engine: EngineState<'e>) -> Pair<'e> {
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
        engine,
        Game::versus(six(0, 30), as_foe(six(0, 70)), vec![]),
        Game::versus(six(0, 70), as_foe(six(0, 30)), vec![]),
        SETUP_TRAINER,
        1,
    );
    pair.host_ds.trainer = Some(PARTNER_TRAINERS[1]); // (who stands for the other player: not the foe here)
    pair.host_ds.start_battle();
    pair
}

/// The Guest has an Egg, two fainted ones and three that can battle: it picks those three.
#[test]
fn a_vs_guest_picks_only_those_that_can_battle() {
    let (engine, data) = loaded();
    let mut pair = vs_pair(EngineState::Ready(&engine, &data));
    // (the same party in both games: the Guest's own, and the foe on the Host's)
    for party in [&mut pair.guest_ds.clients.mons[0], &mut pair.host_ds.clients.mons[1]] {
        party[0].egg = true;
        party[1].hp = 0;
        party[2].hp = 0;
    }
    pair.frames_until(200, |p| p.host.team_preview().status == 1 && p.guest.team_preview().status == 1);
    let (hp, gp) = (pair.host.team_preview(), pair.guest.team_preview());
    assert_eq!((hp.pick, gp.pick), (4, 3));
    assert!(gp.ours[0].egg && hp.theirs[0].egg, "an Egg on both screens");
    assert_eq!((gp.ours[0].species, gp.ours[0].level, hp.theirs[0].species), (0, 0, 0));
    pair.guest.send_team_preview(&[0, 4, 5]);
    pair.frame();
    assert_eq!(pair.guest.team_preview().last_send, 0, "not the Egg");
    pair.guest.send_team_preview(&[5, 3, 4]);
    pair.host.send_team_preview(&[1, 0, 2, 3]);
    pair.frames_until(20_000, |p| over(&p.host_ds) && over(&p.guest_ds));
    let ids: Vec<u16> = pair.host_ds.clients.mons[1].iter().take(3).map(|m| m.species).collect();
    assert_eq!(ids, [519, 504, 506], "the Guest's three, its leads first");
}

#[test]
fn a_vs_battle_shows_the_other_players_name_and_keeps_the_winner() {
    let (engine, data) = loaded();
    let mut pair = vs_pair(EngineState::Ready(&engine, &data));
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
    assert!(!h.called_off && !g.called_off);
    assert_eq!((h.report.winner, g.report.winner), (hw, gw));
    assert_eq!(pair.host.team_preview().title, "", "no screen without a battle");
}
