//! A battle on the engine, for C: `duo_link_*` (duo_engine_host::link, docs/BATTLE_ENGINE.md
//! "The Battle link (Refactor 5)").
//!
//! The app keeps one `DuoLink` per running game and does four jobs for it: read Game memory and
//! write it (a [`DuoGameMemory`] with both functions), pass co-op messages (`duo_link_receive`,
//! `duo_link_next_outgoing`), and call `duo_link_frame` once a frame with the time. It never
//! learns whether a battle is hosted here or by the other player's game.
//!
//! A link isn't used from two threads at once: the app holds one lock round every call.

use std::ffi::{c_char, c_int};
use std::ptr;

use duo_engine_host::host::Host;
use duo_engine_host::link::{
    EngineState, FrameInput, Link, LinkSettings, LinkState, Mode, PartnerEvent, Preview, PreviewMon, Shared,
};
use duo_engine_host::runs::RunOn;
use duo_reader::memory::GameMemoryWrite;

use crate::reader::DuoGameMemory;
use crate::{DuoEngine, arg, to_c};

/// One game's Battle link as C sees it (an opaque pointer).
pub struct DuoLink {
    link: Link<'static>,
}

/// The link's settings, given once (each 1 = on, 0 = off).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoLinkSettings {
    /// The developer switch IRON_ENGINE_FALLBACK=1: a battle the engine can't take goes to the
    /// game's own code (off: it ends as "ran away").
    pub fallback: c_int,
    /// Test switches IRON_ENGINE_TEST_REFUSE=1 / IRON_ENGINE_TEST_GIVEUP=1.
    pub test_refuse: c_int,
    pub test_give_up: c_int,
    /// The app shows Pick four's team preview screen (IRON_NO_TEAM_PREVIEW=1 = 0).
    pub preview_screen: c_int,
}

/// What the app hands `duo_link_frame` each frame.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoLinkFrame {
    /// A clock that only goes forward, in milliseconds.
    pub now_ms: u64,
    /// The emulated frame's number (for the log's lines).
    pub frame: u32,
    /// 0 the game's own battle code, 1 a test script drives the relay, 2 battles on the engine.
    pub mode: c_int,
    /// The app's engine once it has loaded, else null.
    pub engine: *const DuoEngine,
    /// 1 = the engine is still loading (null and 0 = it failed to load).
    pub loading: c_int,
}

/// The next battle is shared with the other player's game (`duo_link_set_shared`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoShared {
    /// The co-op session's number for it (not 0).
    pub battle: u32,
    /// 1 = we run the engine for it; 0 = the other game does.
    pub host: c_int,
    /// 0 a Battle together, 1 a VS battle.
    pub kind: u32,
    pub level50: c_int,
    /// The other game takes / sends battle panel numbers (coop protocol 16) / the affix view and
    /// wild rolls (coop protocol 17).
    pub partner_panel: c_int,
    pub partner_affixes: c_int,
    /// The other player's name (UTF-8; may be null).
    pub partner: *const c_char,
    /// The other player's level cap as their app said it (coop protocol 22: 1-100, 100 = none;
    /// 0 = not said) and their "level cap off" setting: a battle together we host syncs their
    /// Pokémon above it (level sync).
    pub partner_level_cap: u32,
    pub partner_level_cap_off: c_int,
}

/// One of our Pokémon in the battle's own party list (battle order: the first ones are out).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DuoOurMon {
    pub species: u16,
    /// The list has a Pokémon here / its party record could be found.
    pub present: u8,
    pub valid: u8,
    /// Its held item (-1 = its record doesn't read).
    pub item: i32,
}

/// Everything about a link a screen may ask (`duo_link_state`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DuoLinkState {
    /// The live mailbox (0 = not found).
    pub mailbox: u32,
    pub in_battle: u8,
    pub asked: u8,
    /// Our own engine plays this game's battle / a battle on the engine (here or the other game's).
    pub hosting: u8,
    pub on_engine: u8,
    pub key_stone: u8,
    pub waiting_for_partner: u8,
    /// From Game memory (0 without it): the game is in its closing / the engine plays this
    /// battle (poke_con, my_client, style, bag are good).
    pub ending: u8,
    pub attached: u8,
    /// A VS battle's winner from our side: 1 we won, 0 lost, -1 a draw, -2 not known.
    pub winner: i32,
    /// The shared battle running or pending here: its number (0 none), role (1 host, 2 guest),
    /// kind (0 together, 1 VS).
    pub shared_battle: u32,
    pub shared_role: u32,
    pub shared_kind: u32,
    /// The control port's report of a shared battle.
    pub report_role: u32,
    pub report_battle: u32,
    pub report_pending: u8,
    pub report_running: u8,
    pub report_versus: u8,
    pub report_waiting: u8,
    pub inbox: u32,
    pub outbox: u32,
    pub received: u32,
    pub sent: u32,
    pub report_winner: i32,
    /// From Game memory: the clients' PokeCon, the player's client, the battle style, the bag.
    pub poke_con: u32,
    pub my_client: u32,
    pub style: u32,
    pub bag: u32,
    pub our_count: u32,
    pub ours: [DuoOurMon; 6],
    /// This battle is a dungeon run's whose roll refuses every Bag item but a Poké Ball (No
    /// Medicine, Q8): the battle panel greys them (hosted here only), and the whole Bag button
    /// when the game says no ball can be thrown now (its own `canBall`).
    pub run_refuses_items: u8,
    /// A battle together's one Mega Evolution is the partner's (picked this turn, or used): our
    /// Mega button is off.
    pub mega_taken: u8,
    /// The last battle that asked was a shared one that ended before its first turn was played
    /// here: it ends as ran away.
    pub called_off: u8,
}

impl From<&LinkState> for DuoLinkState {
    fn from(s: &LinkState) -> Self {
        let mut ours = [DuoOurMon::default(); 6];
        for (slot, m) in ours.iter_mut().zip(&s.view.ours) {
            *slot = DuoOurMon {
                species: m.species,
                present: u8::from(m.present),
                valid: u8::from(m.valid),
                item: m.item,
            };
        }
        DuoLinkState {
            mailbox: s.mailbox,
            in_battle: u8::from(s.in_battle),
            asked: u8::from(s.asked),
            hosting: u8::from(s.hosting),
            on_engine: u8::from(s.on_engine),
            key_stone: u8::from(s.key_stone),
            waiting_for_partner: u8::from(s.waiting_for_partner),
            ending: u8::from(s.view.ending),
            attached: u8::from(s.view.attached),
            winner: s.winner,
            shared_battle: s.shared.battle,
            shared_role: s.shared.role,
            shared_kind: s.shared.kind,
            report_role: s.report.role,
            report_battle: s.report.battle,
            report_pending: u8::from(s.report.pending),
            report_running: u8::from(s.report.running),
            report_versus: u8::from(s.report.versus),
            report_waiting: u8::from(s.report.waiting),
            inbox: s.report.inbox,
            outbox: s.report.outbox,
            received: s.report.received,
            sent: s.report.sent,
            report_winner: s.report.winner,
            poke_con: s.view.poke_con,
            my_client: s.view.my_client,
            style: s.view.style,
            bag: s.view.bag,
            our_count: s.view.our_count,
            ours,
            run_refuses_items: u8::from(s.run_refuses_items),
            mega_taken: u8::from(s.mega_taken),
            called_off: u8::from(s.called_off),
        }
    }
}

/// One Pokémon on the team preview screen.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoLinkPreviewMon {
    pub species: u32,
    pub form: u32,
    pub level: u32,
    /// 0 male, 1 female, 2 none.
    pub gender: u32,
    /// Ours only (0 for the foe's).
    pub item: u32,
    pub hp: u32,
    pub max_hp: u32,
    /// Ours: the nickname in the game's text units (0 = none).
    pub nick: [u16; 11],
    /// 1 = an Egg: it can't be picked, and every other field is 0.
    pub egg: u16,
}

impl From<&PreviewMon> for DuoLinkPreviewMon {
    fn from(m: &PreviewMon) -> Self {
        DuoLinkPreviewMon {
            species: m.species,
            form: m.form,
            level: m.level,
            gender: m.gender,
            item: m.item,
            hp: m.hp,
            max_hp: m.max_hp,
            nick: m.nick,
            egg: u16::from(m.egg),
        }
    }
}

/// How much text the preview's two strings hold (UTF-8, 0-ended, cut to fit).
pub const DUO_PREVIEW_ERROR: usize = 192;
pub const DUO_PREVIEW_TITLE: usize = 96;

/// Pick four's team preview screen (`duo_link_team_preview`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoLinkPreview {
    /// 1 = show the screen (the battle waits for the picks), 2 = the picks are in, 0 = none.
    pub status: i32,
    /// The foe's trainer id (0xFFFFFFFF = none).
    pub trainer: u32,
    /// 0 single (one lead), 1 double (two).
    pub style: u32,
    pub pick: u32,
    pub our_count: u32,
    pub their_count: u32,
    pub ours: [DuoLinkPreviewMon; 6],
    pub theirs: [DuoLinkPreviewMon; 6],
    /// The last picks' answer: 1 taken, 0 refused, -1 none yet.
    pub last_send: i32,
    /// Why they were refused.
    pub error: [c_char; DUO_PREVIEW_ERROR],
    /// A VS battle: the other player's name, in place of the trainer's.
    pub title: [c_char; DUO_PREVIEW_TITLE],
}

/// `text` as a 0-ended C string in a fixed array, cut (between characters) to fit.
fn fixed<const N: usize>(text: &str) -> [c_char; N] {
    let mut out = [0 as c_char; N];
    let mut end = text.len().min(N - 1);
    // Rust note: a `&str` can only be cut where a character starts; `is_char_boundary` says
    // whether a byte position is such a place.
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    for (slot, byte) in out.iter_mut().zip(&text.as_bytes()[..end]) {
        *slot = *byte as c_char;
    }
    out
}

impl From<&Preview> for DuoLinkPreview {
    fn from(p: &Preview) -> Self {
        // Rust note: `each_ref().map(..)` turns an array into another of the same length.
        DuoLinkPreview {
            status: p.status,
            trainer: p.trainer,
            style: p.style,
            pick: p.pick,
            our_count: p.our_count,
            their_count: p.their_count,
            ours: p.ours.each_ref().map(DuoLinkPreviewMon::from),
            theirs: p.theirs.each_ref().map(DuoLinkPreviewMon::from),
            last_send: p.last_send,
            error: fixed(&p.error),
            title: fixed(&p.title),
        }
    }
}

impl GameMemoryWrite for DuoGameMemory {
    fn write(&mut self, addr: u32, bytes: &[u8]) -> bool {
        let (Some(write), Ok(len)) = (self.write, u32::try_from(bytes.len())) else { return false };
        // SAFETY: `bytes` is a live buffer of `len` readable bytes, and the C caller promised
        // (the `# Safety` of duo_link_frame) that `write` is safe to call with its own `user`.
        unsafe { write(self.user, addr, bytes.as_ptr(), len) == 1 }
    }
}

/// A link for one game. `settings` null = every switch off, the team preview screen on.
///
/// # Safety
/// `settings` is null or points at a DuoLinkSettings. Free the link with [`duo_link_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_new(settings: *const DuoLinkSettings) -> *mut DuoLink {
    let mut s = LinkSettings {
        // the Foe AI decides on a thread of its own while the player chooses, so a Gym / Leader
        // decision never holds up the emulator's frame (host/think.rs)
        on_new_host: Some(Host::<'static>::think_on_threads),
        ..LinkSettings::default()
    };
    // SAFETY: the caller's promise.
    if let Some(c) = unsafe { settings.as_ref() } {
        s.fallback = c.fallback != 0;
        s.test_refuse = c.test_refuse != 0;
        s.test_give_up = c.test_give_up != 0;
        s.preview_screen = c.preview_screen != 0;
    }
    s.seed = test_seed();
    Box::into_raw(Box::new(DuoLink { link: Link::new(s) }))
}

/// Tests only: `IRON_ENGINE_TEST_SEED=<number>` gives every battle this link hosts that seed, so
/// the engine's dice play the same each run. `None` (players): a new seed from the clock per
/// battle. Read here so melonDS needs no change (test windows pass `IRON_*` as environment).
fn test_seed() -> Option<u64> {
    // no test switches in the player build (tools/release/check.py checks the name is absent)
    if cfg!(feature = "release") {
        return None;
    }
    parse_seed(std::env::var("IRON_ENGINE_TEST_SEED").ok().as_deref())
}

/// The seed a switch's text names: a decimal number, or hexadecimal after `0x`. `None` when it's
/// missing, empty or not a number (a typo then plays like a player's game, not a fixed seed).
fn parse_seed(text: Option<&str>) -> Option<u64> {
    let t = text?.trim();
    // Rust note: `strip_prefix` gives `Some(rest)` when `t` starts with "0x"; the `match` then
    // reads the digits in base 16 or base 10. Both give a `Result` (`Err` for anything that
    // isn't a number), which `.ok()` turns into an `Option`.
    match t.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

/// Frees a link (null is ignored), and its battle with it.
///
/// # Safety
/// `link` is null or came from [`duo_link_new`] and wasn't freed; its engine is still alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_free(link: *mut DuoLink) {
    if !link.is_null() {
        // SAFETY: it came from Box::into_raw in duo_link_new and is freed only once.
        drop(unsafe { Box::from_raw(link) });
    }
}

/// One emulated frame of this game: everything the Battle link does happens in here. Returns the
/// mailbox's address when this frame's search found it (0 otherwise).
///
/// # Safety
/// `link` is null or alive; `mem` points at a DuoGameMemory whose `read` and `write` may be
/// called now with its `user`; `input` at a DuoLinkFrame whose `engine` is null or an engine
/// that outlives the link.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_frame(
    link: *mut DuoLink,
    mem: *const DuoGameMemory,
    input: *const DuoLinkFrame,
) -> u32 {
    // SAFETY: the caller's promises.
    let (Some(l), Some(mem), Some(input)) =
        (unsafe { link.as_mut() }, unsafe { mem.as_ref() }, unsafe { input.as_ref() })
    else {
        return 0;
    };
    // SAFETY: the caller promises the engine outlives the link (as for duo_battle_start).
    let engine: Option<&'static DuoEngine> = unsafe { input.engine.as_ref() };
    let engine = match engine {
        Some(e) => EngineState::Ready(&e.engine, &e.host_data),
        None if input.loading != 0 => EngineState::Loading,
        None => EngineState::Failed,
    };
    let mode = match input.mode {
        2 => Mode::Engine,
        1 => Mode::Script,
        _ => Mode::GameRules,
    };
    // (our own copy of the two function pointers: the link writes through it)
    let mut mem = DuoGameMemory { user: mem.user, read: mem.read, write: mem.write };
    l.link.frame(&mut mem, &FrameInput { now_ms: input.now_ms, frame: input.frame, mode, engine })
}

/// What the screens ask: `mem` null = without the parts read from Game memory.
///
/// # Safety
/// `link` is null or alive; `mem` is null or as for [`duo_link_frame`] (only `read` is called);
/// `out` points at a writable DuoLinkState.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_state(
    link: *const DuoLink,
    mem: *const DuoGameMemory,
    out: *mut DuoLinkState,
) {
    // SAFETY: the caller's promises.
    let (Some(l), Some(out)) = (unsafe { link.as_ref() }, unsafe { out.as_mut() }) else { return };
    // SAFETY: the caller's promise.
    *out = DuoLinkState::from(&l.link.state(unsafe { mem.as_ref() }));
}

/// The lines for the app's log since the last call ("[engine f=…] …", one a line), or null when
/// there are none. Free with duo_string_free.
///
/// # Safety
/// `link` is null or alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_take_log(link: *mut DuoLink) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(l) = (unsafe { link.as_mut() }) else { return ptr::null_mut() };
    let notes = l.link.take_notes();
    if notes.is_empty() { ptr::null_mut() } else { to_c(notes.join("\n")) }
}

/// The co-op session: the next battle this game asks about is shared with the other player's.
///
/// # Safety
/// `link` is null or alive; `shared` points at a DuoShared whose `partner` is null or a
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_set_shared(link: *mut DuoLink, shared: *const DuoShared) {
    // SAFETY: the caller's promises.
    let (Some(l), Some(s)) = (unsafe { link.as_mut() }, unsafe { shared.as_ref() }) else { return };
    let partner = if s.partner.is_null() {
        String::new()
    } else {
        // SAFETY: not null, and the caller promises a NUL-terminated string.
        unsafe { std::ffi::CStr::from_ptr(s.partner) }.to_string_lossy().into_owned()
    };
    l.link.set_shared(Shared {
        battle: s.battle,
        host: s.host != 0,
        kind: s.kind,
        level50: s.level50 != 0,
        partner,
        partner_panel: s.partner_panel != 0,
        partner_affixes: s.partner_affixes != 0,
        partner_cap: duo_engine_host::level_sync::PlayerCap {
            level_cap: s.partner_level_cap,
            off: s.partner_level_cap_off != 0,
        },
    });
}

/// One co-op message of battle `battle` from the other game (handed to it on the next frame; a
/// partner who asks for a battle that isn't on here is answered: rooms of two only). 0 = that battle isn't known here
/// (it may not have started yet): the caller keeps the message and offers it again.
///
/// # Safety
/// `link` is null or alive; `body` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_receive(link: *mut DuoLink, battle: u32, body: *const c_char) -> c_int {
    // SAFETY: the caller's promises.
    match (unsafe { link.as_mut() }, unsafe { arg(body, "body") }) {
        (Some(l), Some(text)) => c_int::from(l.link.receive(battle, text)),
        _ => 0,
    }
}

/// Shared battle `battle`, which our game was to host, won't start here (the co-op session gave its
/// start up): the partner's battle ends as ran away, and ours can't start any more. 0 = nothing
/// happens.
///
/// # Safety
/// `link` is null or alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_refuse_shared(link: *mut DuoLink, battle: u32) {
    // SAFETY: the caller's promise.
    if let Some(l) = unsafe { link.as_mut() } {
        l.link.refuse_shared(battle);
    }
}

/// The next co-op message for the other game into `out` (0-ended) and its battle's number into
/// `battle`: its length, 0 = none. Negative = it doesn't fit `cap`: minus the room it needs (its
/// length + 1); it stays queued, so the caller grows `out` to that and asks again.
///
/// # Safety
/// `link` is null or alive; `battle` is null or writable; `out` has room for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_next_outgoing(
    link: *mut DuoLink,
    battle: *mut u32,
    out: *mut c_char,
    cap: usize,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(l) = (unsafe { link.as_mut() }) else { return 0 };
    let Some(len) = l.link.peek_outgoing() else { return 0 };
    if out.is_null() || len + 1 > cap {
        // (a piece is at most the co-op relay's 12 KB: never near c_int's limit)
        return -c_int::try_from(len + 1).unwrap_or(c_int::MAX);
    }
    let Some((number, text)) = l.link.next_outgoing() else { return 0 };
    // SAFETY: `out` has room for `cap` >= len + 1 bytes (checked above); `battle` is null or
    // writable (the caller's promise).
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), text.len());
        *out.add(text.len()) = 0;
        if let Some(b) = battle.as_mut() {
            *b = number;
        }
    }
    text.len() as c_int
}

/// The co-op session tells the link about the other player's game: 1 the Guest's connection
/// dropped, 2 its connection or our own is a new one, 3 the Guest left for good, 4 our own game left the room (ran away on
/// both), 5 (a Guest's game) our connection is back, 6 the Host left (ran away here).
///
/// # Safety
/// `link` is null or alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_partner_event(link: *mut DuoLink, event: c_int) {
    let event = match event {
        1 => PartnerEvent::GuestAway,
        2 => PartnerEvent::GuestBack,
        3 => PartnerEvent::GuestGone,
        4 => PartnerEvent::Abandon,
        5 => PartnerEvent::Resume,
        6 => PartnerEvent::HostGone,
        _ => return,
    };
    // SAFETY: the caller's promise.
    if let Some(l) = unsafe { link.as_mut() } {
        l.link.partner_event(event);
    }
}

/// The battle panel's Mega button for our place 0 / 1. `panel_only` 0: it Mega Evolves with its
/// next move. 1: the button as it is now, while the player picks (the panel's numbers are worked
/// out again for the Mega form; cheap every frame).
///
/// # Safety
/// `link` is null or alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_set_mega(link: *mut DuoLink, place: u32, on: c_int, panel_only: c_int) {
    // SAFETY: the caller's promise.
    let Some(l) = (unsafe { link.as_mut() }) else { return };
    if panel_only != 0 {
        l.link.set_panel_mega(place as usize, on != 0);
    } else {
        l.link.set_mega(place as usize, on != 0);
    }
}

/// The battle panel's numbers (JSON: the Pokémon on the field, each of our moves against each
/// target, the field), or null (no battle on the engine, or still being worked out). Free with
/// duo_string_free.
///
/// # Safety
/// `link` is null or alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_panel(link: *mut DuoLink) -> *mut c_char {
    // SAFETY: the caller's promise.
    unsafe { link.as_mut() }.and_then(|l| l.link.panel_json()).map_or(ptr::null_mut(), to_c)
}

/// One loot drop of a run's battle ([`duo_link_take_run_finds`]).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoRunFind {
    pub item: u16,
    pub count: u16,
    /// 1 = the player's at once, 0 = held until the boss is beaten.
    pub kept: u32,
}

/// Up to `max` loot drops of a run's battles since the last call, into `out`; returns how many
/// (the rest wait for the next call). The app carries each to the game (the IRONRUNS mailbox's finds: Duotone's docs/DUNGEON_REVAMP.md "Built: run-loot"); none
/// outside a run (the relay puts a dungeon's drops in the Bag then).
///
/// # Safety
/// `link` is null or alive; `out` is null or points at `max` writable `DuoRunFind`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_take_run_finds(
    link: *mut DuoLink,
    out: *mut DuoRunFind,
    max: usize,
) -> usize {
    // SAFETY: the caller's promises.
    let (Some(l), false) = (unsafe { link.as_mut() }, out.is_null()) else { return 0 };
    let finds = l.link.take_run_finds(max);
    for (i, find) in finds.iter().enumerate() {
        let find = DuoRunFind {
            item: find.item,
            count: u16::try_from(find.count).unwrap_or(u16::MAX),
            kept: u32::from(find.kept),
        };
        // SAFETY: i < max, and `out` holds `max` (the caller's promise).
        unsafe { out.add(i).write(find) };
    }
    finds.len()
}

/// The dungeon run that is on, for the link's battles from the next one on: `dungeon` = record 4's
/// dungeon id (0 = no run is on), `codes` / `count` its Rolls (record 4's numbers, four a Roll). A battle
/// in the dungeon's rooms then plays with them all (not a VS battle). `own` = 0: the co-op partner's run,
/// which the player is beside without one of their own; its battles hold no loot for it (the drops go into
/// the Bag). Hand it in whenever it changes.
///
/// # Safety
/// `link` is null or alive; `codes` is null or points at `count` readable `u16`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_set_run(
    link: *mut DuoLink,
    dungeon: u16,
    codes: *const u16,
    count: usize,
    own: c_int,
) {
    // SAFETY: the caller's promises.
    let Some(l) = (unsafe { link.as_mut() }) else { return };
    // SAFETY: the caller's promise.
    let roll = unsafe { crate::runs::roll_at(codes, count) };
    l.link.set_run((dungeon != 0).then_some(RunOn { dungeon, roll, own: own != 0 }));
}

/// The battle's Pokémon rarity and affixes as the player may see them (JSON array of {id, rarity
/// 0-4, affixes: [names], numbers: [{name, detail, split}]}), or null. `numbers` stands beside
/// `affixes`, only for a player's Pokémon on our side (left out for all others, `split` when empty).
/// Free with duo_string_free.
///
/// # Safety
/// `link` is null or alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_affixes(link: *mut DuoLink) -> *mut c_char {
    // SAFETY: the caller's promise.
    unsafe { link.as_mut() }.and_then(|l| l.link.affix_json()).map_or(ptr::null_mut(), to_c)
}

/// Level sync: the battle's Pokémon IDs (BattleMon +0x19, this game's) whose HP box shows the
/// "Synced" mark (above their player's level cap: battling at the cap), as a JSON array, or null
/// outside a battle on the engine. Free with duo_string_free.
///
/// # Safety
/// `link` is null or alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_synced(link: *mut DuoLink) -> *mut c_char {
    // SAFETY: the caller's promise.
    unsafe { link.as_mut() }.and_then(|l| l.link.synced_json()).map_or(ptr::null_mut(), to_c)
}

/// The move the wild Pokémon with this PID gave up for the one "Taught by Mew" gave it, in this battle
/// or the last one (0: a free slot took that one, or it was taught none).
///
/// # Safety
/// `link` is null or alive.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_made_room(link: *const DuoLink, pid: u32) -> u16 {
    // SAFETY: the caller's promise.
    unsafe { link.as_ref() }.and_then(|l| l.link.made_room(pid)).unwrap_or(0)
}

/// Pick four's team preview screen as it is now, into `out`: 1 = show it (the battle waits for
/// the picks), 0 = don't.
///
/// # Safety
/// `link` is null or alive; `out` points at a writable DuoLinkPreview.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_team_preview(link: *const DuoLink, out: *mut DuoLinkPreview) -> c_int {
    // SAFETY: the caller's promises.
    let (Some(l), Some(out)) = (unsafe { link.as_ref() }, unsafe { out.as_mut() }) else { return 0 };
    let preview = l.link.team_preview();
    *out = DuoLinkPreview::from(&preview);
    c_int::from(preview.status == 1)
}

/// The team preview screen's picks: party places 0-5 in pick order, leads first (handed to the
/// battle on the next frame; `duo_link_team_preview`'s last_send says how it went).
///
/// # Safety
/// `link` is null or alive; `picks` is null or points at `count` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_send_team_preview(link: *mut DuoLink, picks: *const u8, count: usize) {
    // SAFETY: the caller's promise.
    let Some(l) = (unsafe { link.as_mut() }) else { return };
    let picks = if picks.is_null() {
        &[][..]
    } else {
        // SAFETY: the caller promises `count` readable bytes at `picks`.
        unsafe { std::slice::from_raw_parts(picks, count) }
    };
    l.link.send_team_preview(picks);
}

/// The Pokémon IDs of the ability pop-ups in the server commands handed to the game since the
/// last call, in order, into `out[0..cap]`: how many were written (at most 32 are kept).
///
/// # Safety
/// `link` is null or alive; `out` has room for `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_take_popups(link: *mut DuoLink, out: *mut u8, cap: usize) -> usize {
    // SAFETY: the caller's promise.
    let Some(l) = (unsafe { link.as_mut() }) else { return 0 };
    if out.is_null() {
        return 0;
    }
    let ids = l.link.take_popups();
    let n = ids.len().min(cap);
    // SAFETY: `out` has room for `cap` >= n bytes.
    unsafe { ptr::copy_nonoverlapping(ids.as_ptr(), out, n) };
    n
}

/// An affix of a Pokémon that acted ([`duo_link_take_affix_acts`]).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoAffixAct {
    /// Its ID in this game's battle (BattleMon +0x19).
    pub pokemon: u8,
    /// The affix's id (src/affixes.json).
    pub affix: u8,
    /// The Pokémon it changed, a bit for each ID; 0: the battle's log names none.
    pub changed: u32,
    /// 1: it won't act again in this battle.
    pub spent: u8,
}

/// The legendaries' affixes that acted **on the screen** since the last call, in order, into
/// `out[0..cap]`: how many were written (at most 32 are kept). Each comes in the frame the game
/// starts to show what it did.
///
/// # Safety
/// `link` is null or alive; `out` has room for `cap` of them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_link_take_affix_acts(
    link: *mut DuoLink,
    out: *mut DuoAffixAct,
    cap: usize,
) -> usize {
    // SAFETY: the caller's promise.
    let Some(l) = (unsafe { link.as_mut() }) else { return 0 };
    if out.is_null() {
        return 0;
    }
    let acts = l.link.take_affix_acts();
    let n = acts.len().min(cap);
    for (k, act) in acts.iter().take(n).enumerate() {
        let act = DuoAffixAct {
            pokemon: act.pokemon,
            affix: act.affix,
            changed: act.changed,
            spent: u8::from(act.spent),
        };
        // SAFETY: `out` has room for `cap` >= n of them.
        unsafe { out.add(k).write(act) };
    }
    n
}

// Rust note: `#[cfg(test)]` compiles this module only for `cargo test`; `use super::*` brings in
// the file's own functions, private ones too.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_seed_reads_decimal_and_hex_and_nothing_else() {
        assert_eq!(parse_seed(Some("42")), Some(42));
        assert_eq!(parse_seed(Some(" 0x5EED ")), Some(0x5EED));
        assert_eq!(parse_seed(None), None, "unset: the clock (players)");
        for bad in ["", "seven", "-1", "0x", "0xZZ"] {
            assert_eq!(parse_seed(Some(bad)), None, "{bad:?}");
        }
    }
}
