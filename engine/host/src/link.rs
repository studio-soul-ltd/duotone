//! A battle on the engine: the whole **Battle link** of one game, run from here.
//!
//! The Duotone app keeps one [`Link`] per running game and does four jobs for it: read Game
//! memory, write Game memory, pass co-op messages to and from the relay, and call
//! [`Link::frame`] once a frame with the time. Everything else is decided here:
//!
//! - finding the relay's mailbox (`IRONENGN`) while the battle code is loaded;
//! - answering the game's "is an engine attached?" at each battle's start: the engine plays it
//!   (as the **Host**, or as the **Guest** of the other player's game), or it is refused and ends
//!   as "ran away", or (a developer's switch) it goes to the game's own rules;
//! - reading the clients' Pokémon out of memory when the battle wants them;
//! - writing each request back into the mailbox, `hostSeq` last;
//! - what a give-up becomes; waiting for an engine that is still loading;
//! - sending a Guest the rest of a battle that is over here (the late Guest, `link/late.rs`);
//! - the team preview screen's contents, the ability pop-ups, a wild Pokémon's rolled affixes.
//!
//! The app never knows whether a battle is hosted here or by the other game: [`Side`] is private.
//! Settings are given once, at [`Link::new`].
//!
//! These rules were the app glue's (the fork's `IronEngine.cpp`) until Refactor 5 (2026-12): they
//! moved here as they behaved, each with a test that plays it against the Pretend game
//! (`tests/link.rs`, `tests/link_together.rs`). docs/BATTLE_ENGINE.md "The Battle link (Refactor 5)".
//!
//! Reading order: this file ([`Link::frame`] first), then `link/battle.rs` (one frame of a running
//! battle), `link/late.rs` (a shared battle its Guest hasn't ended yet), `link/state.rs` (what screens
//! may ask), `link/game.rs` (where things are in memory).

use std::collections::{HashMap, VecDeque};

use duo_engine::Engine;
use duo_reader::mailbox::{Area, copies};
use duo_reader::memory::{GameMemory, GameMemoryWrite};

use crate::host::{ACMD_CHOOSE, CLIENTS_ALLY, Host, HostData, HostSetup, MonBytes, RemoteKind, RemoteSetup};
use crate::mailbox::*;
use crate::runs::RunOn;
use crate::scq::AffixAct;
use crate::wire::Body;
use crate::{Guest, scq};

mod battle;
pub mod game;
mod late;
mod notes;
pub mod popups;
mod state;

pub use state::{BattleView, LinkState, OurMon, Preview, PreviewMon, SharedNow, SharedReport, WAITING_AFTER};

use game::{u32_at, write_u32};
use late::LateGuest;

/// Frames a new battle's mailbox is looked for after the battle code appears (2 s).
pub const SCAN_FRAMES: u32 = 120;
/// Frames a pending shared battle waits for this game's battle before it is forgotten (30 s).
pub const SHARED_WAIT_FRAMES: u32 = 1800;
/// Frames a refused battle waits for the engine to finish loading (10 s).
pub const REFUSE_WAIT_FRAMES: u32 = 600;
/// How long a Host waits for the Guest's Resume once the Guest's connection is new. A Guest that has
/// the battle asks in the same frame it is back, or once its game takes the start (2 s at most): it
/// never waits for its battle to load. Without one it never heard of the battle, or its "can't come"
/// was lost. Longer than the 8 s after which the co-op relay drops a silent player: a Resume later
/// than that comes over another new connection, and the count begins again.
pub const RESUME_MS: u64 = 10 * 1000;
/// How long the last shared battle is kept for a Guest that may not have ended it, once nothing more
/// is heard of it (the co-op relay keeps a dropped player's place 120 s).
pub const LINGER_MS: u64 = 130 * 1000;

/// What the app is set to do with battles (its Settings page, `IRON_ENGINE_BATTLES`, the control
/// port's `engine_relay`). It can change while the app runs, so it comes with every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Answer "no" at once: the game's own battle code runs (developers only).
    GameRules,
    /// Don't answer: a test script on the control port drives the relay itself.
    Script,
    /// Battles on the engine (players: always).
    Engine,
}

/// The app's one engine, which loads on a thread of its own (about 2.5 s).
///
/// Rust note: an enum's variants can carry values. `Ready` carries two borrowed references; `'e`
/// says how long they are borrowed for (as long as the engine lives).
#[derive(Clone, Copy)]
pub enum EngineState<'e> {
    Loading,
    /// It didn't load: no battle can be hosted here.
    Failed,
    Ready(&'e Engine, &'e HostData),
}

/// What the app hands [`Link::frame`] each frame.
#[derive(Clone, Copy)]
pub struct FrameInput<'e> {
    /// A clock that only goes forward, in milliseconds (tests set it).
    pub now_ms: u64,
    /// The emulated frame's number, for the notes.
    pub frame: u32,
    pub mode: Mode,
    pub engine: EngineState<'e>,
}

/// The settings of a [`Link`], given once.
///
/// Rust note: `fn(&mut Host<'e>)` is a *function pointer*: a plain function kept in a field, to
/// be called later.
#[derive(Clone, Copy)]
pub struct LinkSettings<'e> {
    /// The developer switch `IRON_ENGINE_FALLBACK=1`: a battle the engine can't take goes to the
    /// game's own code. Off (players): it ends as "ran away".
    pub fallback: bool,
    /// Test switch `IRON_ENGINE_TEST_REFUSE=1`: as if no battle's layout were one the Host takes.
    pub test_refuse: bool,
    /// Test switch `IRON_ENGINE_TEST_GIVEUP=1`: every Host gives up at its first wait.
    pub test_give_up: bool,
    /// The app shows Pick four's team preview screen, so a Host waits for the picks
    /// (`IRON_NO_TEAM_PREVIEW=1` = off: the first four, no screen).
    pub preview_screen: bool,
    /// The engine's dice (None = random: the app; tests fix it).
    pub seed: Option<u64>,
    /// Called on every new Host before its battle starts (the app: [`Host::think_on_threads`]).
    pub on_new_host: Option<fn(&mut Host<'e>)>,
}

impl Default for LinkSettings<'_> {
    fn default() -> Self {
        LinkSettings {
            fallback: false,
            test_refuse: false,
            test_give_up: false,
            preview_screen: true,
            seed: None,
            on_new_host: None,
        }
    }
}

/// The next battle this game asks about is one shared with the other player's game (the co-op
/// session decides: [`Link::set_shared`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Shared {
    /// The co-op session's number for it (not 0).
    pub battle: u32,
    /// We run the engine for it (else the other game does and we're its Guest).
    pub host: bool,
    /// 0 a Battle together, 1 a VS battle.
    pub kind: u32,
    pub level50: bool,
    /// The other player's name (the VS team preview's title).
    pub partner: String,
    /// The other game takes / sends battle panel numbers (coop protocol 16).
    pub partner_panel: bool,
    /// The other game takes the Host's affix view and wild rolls (coop protocol 17).
    pub partner_affixes: bool,
    /// The other player's level cap as their app said it (coop protocol 22's `engine`
    /// `level_cap`; default = not said): a battle together we host syncs their Pokémon above it
    /// (level sync, [`crate::host::RemoteSetup::guest_cap`]).
    pub partner_cap: crate::level_sync::PlayerCap,
}

/// What the co-op session tells the link about the other player's game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartnerEvent {
    /// Host: the Guest's connection dropped (it may come back).
    GuestAway,
    /// Host: the Guest's connection, or our own, is a new one. The Guest counts as away until it asks
    /// for what it missed (Resume); without that in [`RESUME_MS`] a battle it never set up ends.
    GuestBack,
    /// Host: the Guest left for good (its Pokémon idle).
    GuestGone,
    /// Our game left the room: the battle ends as "ran away" on both.
    Abandon,
    /// Guest: our connection, or the Host's, is a new one: ask for what we missed.
    Resume,
    /// Guest: the Host left: "ran away" here.
    HostGone,
}

/// Which side of a shared battle this game is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(crate) enum Role {
    /// An ordinary battle (or none).
    None = 0,
    Host = 1,
    Guest = 2,
}

/// The battle on the engine: run here, or by the other player's game.
///
/// Rust note: `Box<T>` keeps the value on the heap, so this enum itself stays small (a Host is
/// several kilobytes; without the boxes every `Side` would be as big as the bigger one).
enum Side<'e> {
    Host(Box<Host<'e>>),
    Guest(Box<Guest>),
}

/// Why a battle the engine doesn't play still has it attached (Engine 12: no Game rules for players).
///
/// Rust note: an enum variant can carry data, as `Loading` does here. Because `Shared` holds a
/// `String`, this enum can't be `Copy` (copied bit for bit) any more: it is moved, or `Clone`d.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Refuse {
    No,
    /// It ends as "ran away" at the relay's first wait.
    Ran,
    /// The engine was still loading: wait for it, then host the battle after all, or end it as
    /// ran. Carries the shared battle it was (None = our own), so it is hosted as that one.
    Loading(Option<Shared>),
}

/// How far a battle's first turn is on this game, by the requests its relay was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FirstTurn {
    ToCome,
    /// The players were asked what to do.
    Choosing,
    /// Something came after that: the turn, or a run-away's "Got away safely!".
    Played,
}

impl FirstTurn {
    fn after(self, cmd: u32) -> FirstTurn {
        match self {
            FirstTurn::ToCome if cmd == ACMD_CHOOSE => FirstTurn::Choosing,
            FirstTurn::Choosing if cmd != ACMD_CHOOSE => FirstTurn::Played,
            now => now,
        }
    }
}

/// One game's Battle link (see the module notes).
pub struct Link<'e> {
    settings: LinkSettings<'e>,
    battle: Option<Side<'e>>,
    /// The clients' Pokémon read for the battle, not taken by a step yet.
    mons: [Vec<MonBytes>; 4],
    /// The last "wants the Pokémon" round handed in (1 = the set-up, then after level-ups).
    mons_round: u32,
    /// The live mailbox (0 = not found).
    mailbox: u32,
    /// The battle stamp last answered (each battle is answered once).
    answered_battle: u32,
    /// Frames left to look for the mailbox in this battle.
    scan_budget: u32,
    in_battle: bool,
    /// This battle's Ask was seen (before it the mailbox still holds the last battle's state).
    asked: bool,
    key_stone: bool,
    preview: Preview,
    /// The team preview screen's picks, not handed to the battle yet.
    pending_picks: Option<Vec<u8>>,
    /// Ability pop-ups not taken by the battle panel yet (Pokémon IDs, in order).
    popups: Vec<u8>,
    /// The affixes acting in the server commands the game plays.
    affix_notes: notes::Notes,
    // --- a shared battle: `shared_*` = the pending one, `running*` = the one being played ---
    shared_battle: u32,
    shared_host: bool,
    shared_kind: u32,
    shared_level50: bool,
    shared_partner: String,
    shared_panel: bool,
    shared_affixes: bool,
    shared_partner_cap: crate::level_sync::PlayerCap,
    /// Frames the pending one has waited for a battle.
    shared_age: u32,
    /// What the Guest did before that battle asked ([`PartnerEvent::GuestAway`], `GuestBack` or
    /// `GuestGone`; None = it is there): the Host starts with it.
    shared_guest: Option<PartnerEvent>,
    /// Milliseconds the Host has waited for the Resume of a Guest that is back (None = it doesn't).
    resume_wait: Option<u64>,
    /// The clock at the last frame ([`FrameInput::now_ms`]).
    last_ms: u64,
    running: u32,
    running_role: Role,
    running_kind: u32,
    /// 1 we won, 0 lost, -1 a draw, -2 not known (kept after the battle).
    winner: i32,
    /// See [`LinkState::called_off`].
    called_off: bool,
    /// How far this battle's first turn is.
    first_turn: FirstTurn,
    /// Frames our relay has waited for a request (the other game's pace).
    wait_frames: u32,
    /// The last shared battle we hosted to its end, for a Guest that may not have ended it yet.
    late: Option<LateGuest>,
    refuse: Refuse,
    refuse_frames: u32,
    /// Pieces from the other game, not handed in yet.
    inbox: VecDeque<String>,
    /// Pieces for the other game, each with its battle's number.
    outbox: VecDeque<(u32, String)>,
    received: u32,
    sent: u32,
    /// Lines for the app's log (`[engine f=…] …`), not taken yet.
    notes: Vec<String>,
    /// The dungeon run that is on (`set_run`), handed to every battle hosted here.
    run: Option<RunOn>,
    /// Loot drops a run's battle held for the run ((item, count) a line), not taken by the app
    /// yet ([`Link::take_run_finds`]): kept here, so the battle's end doesn't lose them.
    run_finds: Vec<(u16, u32)>,
    /// The last battle's wild Pokémon that gave up a move for the one Mew taught them: PID → that
    /// move ([`Link::made_room`]). Kept after the battle, as the caught screen asks then.
    made_room: HashMap<u32, u16>,
}

/// A live mailbox: the magic, and its own address in `self` (the module file's stale image
/// elsewhere in memory has 0 there).
fn live(mem: &impl GameMemory, addr: u32) -> bool {
    addr != 0 && game::bytes(mem, addr, MAGIC.len()) == MAGIC && u32_at(mem, addr + OFF_SELF as u32) == addr
}

/// The engine's winner (0 the Host's side, 1 the other, -1 a tie) as the Host's player sees it.
fn our_view_of(winner: i32) -> i32 {
    match winner {
        0 => 1,
        1 => 0,
        _ => -1,
    }
}

/// A Guest's winner (`None` = a draw) as a number.
fn guest_winner(won: Option<bool>) -> i32 {
    match won {
        Some(true) => 1,
        Some(false) => 0,
        None => -1,
    }
}

fn kind_words(kind: u32) -> &'static str {
    if kind == 1 { "VS" } else { "together" }
}

impl<'e> Link<'e> {
    pub fn new(settings: LinkSettings<'e>) -> Self {
        Link {
            settings,
            battle: None,
            mons: Default::default(),
            mons_round: 0,
            mailbox: 0,
            answered_battle: 0,
            scan_budget: 0,
            in_battle: false,
            asked: false,
            key_stone: true,
            preview: Preview::default(),
            pending_picks: None,
            popups: Vec::new(),
            affix_notes: notes::Notes::default(),
            shared_battle: 0,
            shared_host: false,
            shared_kind: 0,
            shared_level50: true,
            shared_partner: String::new(),
            shared_panel: false,
            shared_affixes: false,
            shared_partner_cap: crate::level_sync::PlayerCap::default(),
            shared_age: 0,
            shared_guest: None,
            resume_wait: None,
            last_ms: 0,
            running: 0,
            running_role: Role::None,
            running_kind: 0,
            winner: -2,
            called_off: false,
            first_turn: FirstTurn::ToCome,
            wait_frames: 0,
            late: None,
            refuse: Refuse::No,
            refuse_frames: 0,
            inbox: VecDeque::new(),
            outbox: VecDeque::new(),
            received: 0,
            sent: 0,
            notes: Vec::new(),
            run: None,
            run_finds: Vec::new(),
            made_room: HashMap::new(),
        }
    }

    /// A note with the frame it was decided on, as a JSON array like the Host's own notes (test
    /// tools read these lines and line them up with a recording).
    fn note(&mut self, frame: u32, text: &str) {
        self.notes.push(format!("[engine f={frame}] {}", serde_json::json!([text])));
    }

    /// The lines for the app's log since the last call.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// One emulated frame. Returns the mailbox's address when this frame's search found it
    /// (0 otherwise), for the control port's report.
    ///
    /// Rust note: `&mut impl GameMemoryWrite` takes any type with that trait: the app's memory
    /// behind a C function, or the Pretend game's in tests.
    pub fn frame(&mut self, mem: &mut impl GameMemoryWrite, input: &FrameInput<'e>) -> u32 {
        self.count_resume_wait(input);
        self.forget_late_guest(input.now_ms);
        let in_battle = u32_at(mem, game::BATTLE_CODE_ADDR) == game::BATTLE_CODE_BYTES;
        if in_battle && !self.in_battle {
            // a new battle: look for its mailbox for a while
            self.scan_budget = SCAN_FRAMES;
            self.asked = false;
            self.made_room.clear();
        }
        self.in_battle = in_battle;
        if !in_battle {
            self.refuse = Refuse::No; // (a refused battle is over with its battle code)
            self.drop_battle();
            self.mailbox = 0;
            self.wait_frames = 0;
            self.running = 0;
            if self.shared_battle != 0 {
                self.shared_age += 1;
                if self.shared_age > SHARED_WAIT_FRAMES {
                    // its battle never started here
                    self.notes.push(format!(
                        "[engine] shared battle #{} never started here: forgotten",
                        self.shared_battle
                    ));
                    if self.shared_host {
                        self.refuse_shared(self.shared_battle);
                    }
                    self.shared_battle = 0; // (one we'd join: its Host isn't told)
                }
            }
            return 0;
        }
        let mut found = 0;
        if !live(mem, self.mailbox) {
            self.mailbox = 0;
            // the module (and its mailbox) is loaded with the battle code, so it can move between
            // battles: search main RAM, but only for a while after the battle code appears
            if self.scan_budget == 0 {
                return 0;
            }
            self.scan_budget -= 1;
            self.mailbox = find_mailbox(mem);
            if self.mailbox == 0 {
                return 0;
            }
            found = self.mailbox;
        }
        if input.mode == Mode::Script {
            return found; // a test script answers
        }
        let mailbox = self.mailbox;
        let battle = u32_at(mem, mailbox + OFF_BATTLE as u32);
        if u32_at(mem, mailbox + OFF_STATE as u32) == STATE_ASK
            && u32_at(mem, mailbox + OFF_ATTACH as u32) == 0
            && battle != self.answered_battle
        {
            self.drop_battle(); // (a battle left from an earlier one)
            self.winner = -2;
            self.called_off = false;
            self.first_turn = FirstTurn::ToCome;
            self.answered_battle = battle;
            self.asked = true;
            // relay v5: levelCap bit LEVEL_CAP_NO_KEY_STONE = no Key Stone in the bag (the Host
            // then refuses Mega Evolution; the panel hides its button)
            self.key_stone = !(u32_at(mem, mailbox + OFF_VERSION as u32) >= LEVEL_CAP_NO_KEY_STONE_SINCE
                && u32_at(mem, mailbox + OFF_LEVEL_CAP as u32) & LEVEL_CAP_NO_KEY_STONE != 0);
            self.refuse = Refuse::No;
            // the engine plays it if it can. Engine 12: a battle it can't take is refused (ends
            // as ran away), not handed to the game's code, unless the developer's fallback is on.
            // Any other mode: the game's own server, at once.
            let engine_mode = input.mode == Mode::Engine;
            // (any other mode leaves a pending shared battle pending, until it is forgotten)
            let shared = if engine_mode { self.take_shared() } else { None };
            let taken = engine_mode && self.ask(mem, input, shared.as_ref());
            if !taken && !(engine_mode && !self.settings.fallback && self.refuse_ask(mem, input, shared)) {
                write_u32(mem, mailbox + OFF_ATTACH as u32, ATTACH_NO);
            }
            return found;
        }
        if self.battle.is_some() {
            self.battle_frame(mem, input);
        } else if self.refuse != Refuse::No {
            self.refuse_frame(mem, input);
        }
        found
    }

    /// A Guest that is back but doesn't ask for what it missed doesn't have the battle. If ours still
    /// waits for its set-up, it is gone after [`RESUME_MS`] and the battle ends as ran away; the Host
    /// waited for ever before (card wzs3z3k4). A battle past its set-up goes on without it as after
    /// any drop, and a Resume brings it back whenever it comes.
    fn count_resume_wait(&mut self, input: &FrameInput<'e>) {
        // (a frame counts for 100 ms at most: a phone that slept hasn't given the Guest its time)
        let passed = input.now_ms.saturating_sub(self.last_ms).min(100);
        self.last_ms = input.now_ms;
        let (Some(waited), Some(Side::Host(h))) = (self.resume_wait, &mut self.battle) else { return };
        self.resume_wait = Some(waited + passed);
        if !h.waits_for_away_guest() {
            self.resume_wait = None; // (it asked, or it had set the battle up before)
        } else if waited + passed > RESUME_MS {
            self.resume_wait = None;
            h.set_guest_gone();
            self.note(input.frame, "the guest is back but doesn't have this battle: going on without it");
        }
    }

    /// The pending shared battle, used up: the battle asking now is that one.
    fn take_shared(&mut self) -> Option<Shared> {
        let shared = (self.shared_battle != 0).then(|| Shared {
            battle: self.shared_battle,
            host: self.shared_host,
            kind: self.shared_kind,
            level50: self.shared_level50,
            partner: self.shared_partner.clone(),
            partner_panel: self.shared_panel,
            partner_affixes: self.shared_affixes,
            partner_cap: self.shared_partner_cap,
        });
        self.shared_battle = 0;
        shared
    }

    /// The game asks: does the engine play this battle (`shared` = the one shared with the other
    /// player's game)? True = yes (attach written).
    fn ask(
        &mut self,
        mem: &mut impl GameMemoryWrite,
        input: &FrameInput<'e>,
        shared: Option<&Shared>,
    ) -> bool {
        let mailbox = self.mailbox;
        let setup = u32_at(mem, mailbox + OFF_SETUP as u32);
        let style = u32_at(mem, setup + game::SETUP_RULE);
        if let Some(s) = shared.filter(|s| !s.host) {
            // the Guest: no engine here, the Host's requests drive our relay (attach at once)
            let mut guest = Guest::new();
            guest.set_host_panels(s.partner_panel);
            self.battle = Some(Side::Guest(Box::new(guest)));
            self.mons_round = 0;
            self.preview = Preview { style, title: s.partner.clone(), ..Preview::default() };
            self.pending_picks = None;
            self.running = s.battle;
            self.running_role = Role::Guest;
            self.running_kind = s.kind;
            self.winner = -2;
            self.note(
                input.frame,
                &format!("shared battle #{}: we're the guest ({})", s.battle, kind_words(s.kind)),
            );
            write_u32(mem, mailbox + OFF_ATTACH as u32, ATTACH_YES);
            return true;
        }
        // not loaded yet: this battle isn't the engine's
        let EngineState::Ready(engine, data) = input.engine else { return false };
        let table = game::bytes(mem, game::FORMAT_TABLE, game::FORMAT_TABLE_SIZE);
        if !scq::check_table(&table).is_empty() {
            return false;
        }
        if self.settings.test_refuse && shared.is_none() {
            self.notes.push("[engine] not hostable: IRON_ENGINE_TEST_REFUSE".to_owned());
            return false;
        }
        // a trainer's id: the first word of the client's trainer set-up
        let trainer_at = |at: u32| {
            let trainer_setup = u32_at(mem, setup + at);
            if game::in_ram(trainer_setup) { u32_at(mem, trainer_setup) } else { u32::MAX }
        };
        let trainer = trainer_at(game::SETUP_FOE_TRAINER);
        let client_mask = u32_at(mem, mailbox + OFF_CLIENT_MASK as u32);
        // (a battle together's layout: elsewhere, a test's tag battle may have such a trainer as its ally)
        let together = client_mask == CLIENTS_ALLY;
        let ally = if together { trainer_at(game::SETUP_ALLY_TRAINER) } else { u32::MAX };
        if shared.is_none() && [trainer, ally].iter().any(|t| game::PARTNER_TRAINERS.contains(t)) {
            // called off after our game had built it: the other player isn't there to play it
            self.notes.push("[engine] not hostable: a shared battle that was called off".to_owned());
            self.called_off = true;
            return false;
        }
        let mut host_setup = HostSetup::new(u32_at(mem, setup + game::SETUP_TYPE), style, client_mask);
        host_setup.seed = self.settings.seed;
        let versus = shared.is_some_and(|s| s.kind == 1);
        let made = match shared {
            Some(s) => {
                let kind = if s.kind == 1 { RemoteKind::Versus } else { RemoteKind::Together };
                Host::new_remote(
                    engine,
                    data,
                    host_setup,
                    RemoteSetup { kind, level50: s.level50, guest_cap: s.partner_cap },
                )
            }
            None => Host::new(engine, data, host_setup),
        };
        let mut host = match made {
            Ok(host) => host,
            Err(e) => {
                let why = if shared.is_some() { " (a shared battle: the layouts don't match)" } else { "" };
                self.notes.push(format!("[engine] not hostable{why}: {e:#}"));
                return false;
            }
        };
        if let Some(prepare) = self.settings.on_new_host {
            prepare(&mut host);
        }
        host.set_take_items(true); // used bag items leave the bag (relay request 3)
        host.set_run(self.run.clone()); // a dungeon run's effects, when the battle is in it
        host.set_fallback(self.settings.fallback); // Engine 12: a give-up before command 1 ends as ran (players)
        if self.settings.test_give_up {
            host.give_up_at_next_wait("IRON_ENGINE_TEST_GIVEUP");
        }
        if let Some(s) = shared {
            host.set_guest_panel(s.partner_panel); // Engine 7: the Guest's panel numbers too
            host.set_guest_affixes(s.partner_affixes); // Engine 9: the Guest's tier words and wild rolls
            // the Guest left, or its connection dropped, since the battle was announced
            match self.shared_guest.take() {
                Some(PartnerEvent::GuestGone) => host.set_guest_gone(),
                Some(event) => {
                    host.set_guest_away(true);
                    self.resume_wait = (event == PartnerEvent::GuestBack).then_some(0);
                }
                None => {}
            }
        }
        // the Foe AI's level comes from the trainer (src/vgc/ai_levels.json)
        if !versus {
            // (VS: the foe is a player; Challenge Mode: not read yet)
            host.set_foe((trainer != u32::MAX).then_some(trainer), false);
        }
        // Pick four's team preview: the battle panel shows the screen and hands in the picks
        host.set_preview_wait(self.settings.preview_screen);
        self.preview = Preview {
            trainer: if versus { u32::MAX } else { trainer },
            style,
            title: shared.filter(|_| versus).map_or_default(|s| s.partner.clone()),
            ..Preview::default()
        };
        self.pending_picks = None;
        self.running = shared.map_or(0, |s| s.battle);
        self.running_role = if shared.is_some() { Role::Host } else { Role::None };
        self.running_kind = shared.map_or(0, |s| s.kind);
        self.winner = -2;
        if let Some(s) = shared {
            let level50 = if versus && s.level50 { ", level 50" } else { "" };
            self.note(
                input.frame,
                &format!("shared battle #{}: we host it ({}{level50})", s.battle, kind_words(s.kind)),
            );
        }
        self.battle = Some(Side::Host(Box::new(host)));
        self.mons_round = 0;
        write_u32(mem, mailbox + OFF_ATTACH as u32, ATTACH_YES);
        true
    }

    /// Engine 12: a battle the engine can't take (not hostable, the engine not loaded) is
    /// refused: attach anyway, then end it as ran away at the first wait ([`Link::refuse_frame`]).
    /// `shared` is kept for the second ask once the engine has loaded.
    fn refuse_ask(
        &mut self,
        mem: &mut impl GameMemoryWrite,
        input: &FrameInput<'e>,
        shared: Option<Shared>,
    ) -> bool {
        let loading = matches!(input.engine, EngineState::Loading);
        if loading {
            self.refuse = Refuse::Loading(shared);
        } else {
            self.refuse_for_good(shared);
        }
        self.refuse_frames = 0;
        self.note(
            input.frame,
            if loading {
                "the engine is still loading: the battle waits for it (Engine 12: no Game rules for players)"
            } else {
                "the engine can't take this battle: it ends as ran away (Engine 12: no Game rules for players)"
            },
        );
        write_u32(mem, self.mailbox + OFF_ATTACH as u32, ATTACH_YES);
        true
    }

    /// The engine won't play the battle that asked: it ends as ran away here, and on the Guest's game
    /// too when it was a shared one (`shared`), which waited for its first request for ever.
    fn refuse_for_good(&mut self, shared: Option<Shared>) {
        self.refuse = Refuse::Ran;
        self.called_off |= shared.is_some();
        if let Some(s) = shared.filter(|s| s.host) {
            self.refuse_shared(s.battle);
        }
    }

    /// The shared battle that waits for our engine ([`Refuse::Loading`]) won't be played: it ends as
    /// ran away.
    fn call_off_waiting(&mut self) {
        self.refuse = Refuse::Ran;
        self.called_off = true;
    }

    /// One frame of a refused battle (at the relay's first wait).
    fn refuse_frame(&mut self, mem: &mut impl GameMemoryWrite, input: &FrameInput<'e>) {
        let mailbox = self.mailbox;
        if !live(mem, mailbox) || u32_at(mem, mailbox + OFF_STATE as u32) != STATE_WAIT_HOST {
            return;
        }
        if matches!(self.refuse, Refuse::Loading(_)) {
            let loaded = !matches!(input.engine, EngineState::Loading);
            if !loaded {
                self.refuse_frames += 1;
                if self.refuse_frames < REFUSE_WAIT_FRAMES {
                    return;
                }
            }
            // Rust note: `mem::replace` puts `Ran` in and hands back what was there, so the
            // `Shared` inside can be moved out without cloning it.
            let shared = match std::mem::replace(&mut self.refuse, Refuse::Ran) {
                Refuse::Loading(shared) => shared,
                _ => None,
            };
            if loaded && self.ask(mem, input, shared.as_ref()) {
                // loaded now: the engine plays it after all
                self.refuse = Refuse::No;
                self.note(input.frame, "the engine has loaded: it plays this battle");
                return;
            }
            self.refuse_for_good(shared);
        }
        let wait_seq = u32_at(mem, mailbox + OFF_WAIT_SEQ as u32);
        if wait_seq == 0 || u32_at(mem, mailbox + OFF_HOST_SEQ as u32) == wait_seq {
            return;
        }
        if u32_at(mem, mailbox + OFF_SENT as u32) == 0 {
            // the set-up (command 1) first: the game's closing sequence hangs when the clients
            // never loaded the battle (seen 2026-12-01: the relay in Ending, the game stuck);
            // the end follows at the next wait
            write_u32(mem, mailbox + OFF_REQUEST as u32, REQUEST_SEND);
            write_u32(mem, mailbox + OFF_CMD as u32, crate::host::ACMD_SETUP);
            write_u32(mem, mailbox + OFF_SIZE as u32, 0);
            write_u32(mem, mailbox + OFF_SEND_MASK as u32, 0);
            write_u32(mem, mailbox + OFF_HOST_SEQ as u32, wait_seq);
            return;
        }
        self.note(input.frame, "refused: the battle ends as ran away");
        end_as_ran(mem, mailbox, wait_seq);
        self.refuse = Refuse::No;
    }

    /// Lets the battle go (it is over, or another begins): the last pieces out, the winner kept.
    fn drop_battle(&mut self) {
        self.drain(); // (the Guest's end and the winner may be the last pieces)
        let shared = self.battle.is_some() && self.running_role != Role::None;
        match self.battle.take() {
            Some(Side::Host(h)) if self.running_role == Role::Host => {
                if let Some(w) = h.winner() {
                    self.winner = our_view_of(w);
                }
                self.keep_for_late_guest(*h);
            }
            Some(Side::Guest(g)) => {
                if let Some(w) = g.winner() {
                    self.winner = guest_winner(w);
                }
            }
            Some(Side::Host(_)) | None => {}
        }
        // (whichever game ended it, and why: nobody won it and nobody had a turn)
        self.called_off |= shared && self.winner == -2 && self.first_turn != FirstTurn::Played;
        self.mons = Default::default();
        self.affix_notes = notes::Notes::default();
        self.preview.status = 0; // (no screen without a battle on the engine)
        self.pending_picks = None;
        self.resume_wait = None;
    }

    /// The other game's pieces, into the battle (before its step).
    fn feed(&mut self) {
        let pieces = std::mem::take(&mut self.inbox);
        for piece in pieces {
            let taken = match &mut self.battle {
                Some(Side::Host(h)) => h.receive(&piece),
                Some(Side::Guest(g)) => g.receive(&piece),
                None => Ok(()),
            };
            if let Err(e) = taken {
                self.notes.push(format!("[engine] a piece from the other game wasn't taken: {e:#}"));
            }
        }
    }

    /// The pieces the battle has for the other game, into the outbox (the co-op session sends them).
    fn drain(&mut self) {
        let pieces = match &mut self.battle {
            Some(Side::Host(h)) => h.take_outgoing(),
            Some(Side::Guest(g)) => g.take_outgoing(),
            None => return,
        };
        self.send(self.running, pieces);
    }

    fn send(&mut self, battle: u32, pieces: Vec<String>) {
        self.sent += pieces.len() as u32;
        self.outbox.extend(pieces.into_iter().map(|piece| (battle, piece)));
    }

    /// The Host's own notes go to the log with the frame they were decided on.
    fn host_notes(&mut self, frame: u32) {
        let log = match &mut self.battle {
            Some(Side::Host(h)) => h.take_log(),
            Some(Side::Guest(g)) => g.take_log(),
            None => return,
        };
        if !log.is_empty() {
            self.notes.push(format!("[engine f={frame}] {}", serde_json::json!(log)));
        }
    }

    /// The dungeon run that is on (the game's record 4: its dungeon and roll; `None` when no run
    /// is on), for every battle from the next one on: a battle in the dungeon's rooms plays with
    /// the roll (crate::runs). The app hands it in whenever it changes (docs/DUNGEON_REVAMP.md).
    /// Up to `max` of the loot drops held for the run, oldest first ((item, count) a line; the
    /// rest wait for the next call): the app carries them to the game's run loot (the IRONRUNS
    /// mailbox's finds; Duotone's docs/DUNGEON_REVAMP.md "Built: run-loot"). Empty outside a run.
    pub fn take_run_finds(&mut self, max: usize) -> Vec<(u16, u32)> {
        let n = max.min(self.run_finds.len());
        self.run_finds.drain(..n).collect()
    }

    pub fn set_run(&mut self, run: Option<RunOn>) {
        if run != self.run {
            let words = run
                .as_ref()
                .map_or("none".to_owned(), |r| format!("dungeon {}: {}", r.dungeon, r.roll.names()));
            self.notes.push(format!("[engine] the run: {words}"));
        }
        self.run = run;
    }

    // --- the co-op session's side ---------------------------------------------------------------

    /// The next battle this game asks about is `shared`. Forgotten after
    /// [`SHARED_WAIT_FRAMES`] without a battle (it never came).
    pub fn set_shared(&mut self, shared: Shared) {
        self.notes.push(format!(
            "[engine] shared battle #{} next: we {} it ({})",
            shared.battle,
            if shared.host { "host" } else { "join" },
            kind_words(shared.kind)
        ));
        self.shared_battle = shared.battle;
        self.shared_host = shared.host;
        self.shared_kind = shared.kind;
        self.shared_level50 = shared.level50;
        self.shared_panel = shared.partner_panel;
        self.shared_affixes = shared.partner_affixes;
        self.shared_partner_cap = shared.partner_cap;
        self.shared_partner = shared.partner;
        self.shared_age = 0;
        self.shared_guest = None;
        self.inbox.clear(); // (pieces of an older battle)
        self.forget_number(shared.battle);
    }

    /// One piece of battle `battle` from the other game. True = dealt with; false = that battle isn't
    /// known here (it may not have started yet): the caller keeps the piece and offers it again.
    ///
    /// The last shared battle we hosted goes on for its Guest after ours has ended ([`LateGuest`]). A
    /// Guest's Resume for a battle we don't have is answered at once with that battle's end: we gave
    /// its Guest up after [`RESUME_MS`] or [`LINGER_MS`], or never played it. Without an answer the
    /// Guest's game stayed on the opening screen for ever (card xh8jo0pz).
    ///
    /// This counts on rooms of two: a Guest's Host can only be us. In a bigger room a third game,
    /// which never had the battle, would end one that is still on.
    pub fn receive(&mut self, battle: u32, piece: &str) -> bool {
        if battle == 0 {
            return false;
        }
        if self.receive_late(battle, piece) {
            self.received += 1;
            return true;
        }
        // (the running battle's number stays until the map; the battle itself may be gone before)
        let ended = self.running == battle && self.battle.is_none();
        // on, or about to be: handed to it on its next frame
        if self.shared_now().battle == battle && !ended {
            self.inbox.push_back(piece.to_owned());
            self.received += 1;
            return true;
        }
        // not here: its Guest is told so
        if let Some(next) = Body::resume_next(piece) {
            self.tell_over(battle, next);
            return true;
        }
        // anything else for a battle that has just ended came too late; for another one it is early
        ended
    }

    /// Battle `battle`, which our game was to host, won't be played here (the co-op session gave its
    /// start up): its Guest's battle ends as ran away, and ours can't start any more if it was still
    /// to come. One that already runs is [`PartnerEvent::Abandon`]'s. 0 = no battle: nothing happens.
    pub fn refuse_shared(&mut self, battle: u32) {
        if battle == 0 {
            return;
        }
        self.forget_number(battle);
        if self.shared_battle == battle {
            self.shared_battle = 0;
        }
        if matches!(&self.refuse, Refuse::Loading(Some(s)) if s.battle == battle) {
            self.call_off_waiting();
        }
        self.tell_over(battle, 1);
    }

    /// Tells the Guest of `battle` that it is over here, as the request `next` it waits for (1 = it
    /// has had none).
    fn tell_over(&mut self, battle: u32, next: u32) {
        self.notes.push(format!("[engine] shared battle #{battle}: not on here: its guest is told so"));
        self.send(battle, vec![Body::battle_over(next).to_text()]);
    }

    /// The next piece for the other game, with its battle's number.
    pub fn next_outgoing(&mut self) -> Option<(u32, String)> {
        self.outbox.pop_front()
    }

    /// The next piece's length in bytes (None = none waiting).
    pub fn peek_outgoing(&self) -> Option<usize> {
        self.outbox.front().map(|(_, piece)| piece.len())
    }

    pub fn partner_event(&mut self, event: PartnerEvent) {
        // The battle we'd host hasn't asked yet (its game is still loading it, or our engine is):
        // kept for its start. Lost, the Host waited for ever for a Guest who had left
        // (2026-12-22, card wzs3z3k4).
        let to_host = self.shared_battle != 0 && self.shared_host
            || matches!(&self.refuse, Refuse::Loading(Some(s)) if s.host);
        if to_host {
            match event {
                PartnerEvent::GuestAway | PartnerEvent::GuestBack | PartnerEvent::GuestGone => {
                    self.shared_guest = Some(event);
                }
                _ => {}
            }
        }
        match (event, &mut self.battle) {
            (PartnerEvent::GuestAway | PartnerEvent::GuestBack, Some(Side::Host(h))) => {
                h.set_guest_away(true);
                self.resume_wait = (event == PartnerEvent::GuestBack).then_some(0);
            }
            (PartnerEvent::GuestGone, Some(Side::Host(h))) => h.set_guest_gone(),
            (PartnerEvent::Abandon, _) => {
                self.shared_battle = 0;
                if matches!(self.refuse, Refuse::Loading(Some(_))) {
                    self.call_off_waiting();
                }
                match &mut self.battle {
                    Some(Side::Host(h)) if self.running_role == Role::Host => h.abandon(),
                    Some(Side::Guest(g)) => g.host_gone(), // (we left: the same, ran away)
                    _ => {}
                }
            }
            (PartnerEvent::Resume, Some(Side::Guest(g))) => g.resume(),
            // (our game is still loading the battle: everything from its first request)
            (PartnerEvent::Resume, _) if self.shared_battle != 0 && !self.shared_host => {
                self.outbox.push_back((self.shared_battle, Guest::resume_from_the_start()));
            }
            (PartnerEvent::HostGone, battle) => {
                if !self.shared_host {
                    self.shared_battle = 0;
                }
                if let Some(Side::Guest(g)) = battle {
                    g.host_gone();
                }
            }
            _ => {}
        }
    }

    // --- the battle panel's side ----------------------------------------------------------------

    /// The Mega button: our place 0 / 1 Mega Evolves with its next move.
    pub fn set_mega(&mut self, place: usize, on: bool) {
        match &mut self.battle {
            Some(Side::Host(h)) => h.set_mega(place, on),
            Some(Side::Guest(g)) => g.set_mega(place, on),
            None => {}
        }
    }

    /// The Mega button as it is now, while the player picks: the panel's numbers are worked out
    /// again for the Mega form (a Guest tells its Host). The choice itself is [`Link::set_mega`].
    pub fn set_panel_mega(&mut self, place: usize, on: bool) {
        match &mut self.battle {
            Some(Side::Host(h)) => h.set_panel_mega(place, on),
            Some(Side::Guest(g)) => g.set_panel_mega(place, on),
            None => {}
        }
    }

    /// The battle panel's numbers (JSON), or None (no battle on the engine, or still being
    /// worked out). A Guest's come from its Host's engine.
    pub fn panel_json(&mut self) -> Option<String> {
        match &mut self.battle {
            Some(Side::Host(h)) => h.panel_json(),
            Some(Side::Guest(g)) => g.panel_json(),
            None => None,
        }
    }

    /// The move a wild Pokémon of this battle, or of the last one, gave up for the one Mew taught it
    /// (by its PID; `None`: a free slot took that one, or Mew taught it none).
    pub fn made_room(&self, pid: u32) -> Option<u16> {
        self.made_room.get(&pid).copied()
    }

    /// The battle's Pokémon rarity and affixes as the player may see them (JSON), or None.
    pub fn affix_json(&mut self) -> Option<String> {
        match &self.battle {
            Some(Side::Host(h)) => Some(serde_json::json!(h.affix_view()).to_string()),
            Some(Side::Guest(g)) => g.affix_json(),
            None => None,
        }
    }

    /// Level sync: the battle's Pokémon IDs (this game's) whose HP box shows the "Synced" mark,
    /// as a JSON array, or None outside a battle on the engine (docs/PARTY_TIER.md "Built: branch 4").
    pub fn synced_json(&mut self) -> Option<String> {
        let marked = match &self.battle {
            Some(Side::Host(h)) => h.level_sync_marked(),
            Some(Side::Guest(g)) => g.level_sync_marked(),
            None => return None,
        };
        Some(serde_json::json!(marked).to_string())
    }

    /// The team preview screen's picks: party places 0–5 in pick order, leads first. Handed to
    /// the battle on the next frame, before it steps.
    pub fn send_team_preview(&mut self, picks: &[u8]) {
        if self.battle.is_some() {
            self.pending_picks = Some(picks.to_vec());
        }
    }

    /// The Pokémon IDs of the ability pop-ups in the queues handed to the game since the last
    /// call, in order.
    pub fn take_popups(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.popups)
    }

    /// The affixes that acted on the screen since the last call, in order (link/notes.rs): for the
    /// battle screen's effects.
    pub fn take_affix_acts(&mut self) -> Vec<AffixAct> {
        self.affix_notes.take()
    }
}

/// The first live mailbox in main RAM (0 = none): duo-reader's finder (a piece at a time, every
/// 4th byte, as the game allocates), the same one the Pocket link uses.
fn find_mailbox(mem: &impl GameMemory) -> u32 {
    copies(mem, MAGIC, OFF_SELF, Area::All).first().copied().unwrap_or(0)
}

/// The relay's wait answered with an end request: the battle ends as "ran away" (the Pokémon as
/// they were, nothing earned).
fn end_as_ran(mem: &mut impl GameMemoryWrite, mailbox: u32, wait_seq: u32) {
    write_u32(mem, mailbox + OFF_RESULT as u32, RESULT_RAN);
    write_u32(mem, mailbox + OFF_END_FLAGS as u32, END_COPY_CLIENTS);
    write_u32(mem, mailbox + OFF_CAUGHT_POS as u32, 6);
    write_u32(mem, mailbox + OFF_MON_COUNT as u32, 0);
    if u32_at(mem, mailbox + OFF_VERSION as u32) >= 2 {
        write_u32(mem, mailbox + OFF_REWARD_COUNT as u32, 0);
    }
    write_u32(mem, mailbox + OFF_REQUEST as u32, REQUEST_END);
    write_u32(mem, mailbox + OFF_HOST_SEQ as u32, wait_seq);
}
