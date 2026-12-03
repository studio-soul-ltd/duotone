//! # The battle engine's C API: how melonDS (C++) calls it
//!
//! The same rules at the border as the co-op client's C API (read coop/client/src/ffi.rs
//! first: `extern "C"`, `#[no_mangle]`, `Box::into_raw` / `Box::from_raw`, `# Safety`). Declared
//! for C/C++ in `include/duo_engine.h`:
//!
//! ```c
//! DuoEngine* e = duo_engine_load("…/battle-data/data");     // about 2.5 s: call it on a thread
//! DuoBattle* b = duo_battle_start(e, setup_json);            // a Setup as JSON (see core/src/lib.rs)
//! duo_battle_choose(b, "me", "move 0,mega");
//! char* log = duo_battle_new_log(b);                         // JSON array of log lines
//! duo_string_free(log);
//! duo_battle_free(b);                                        // every battle before its engine
//! duo_engine_free(e);
//! ```
//!
//! Everything richer than a number crosses as JSON text: setups go in, requests and logs come
//! out. That keeps the border small (a handful of functions) and lets the C++ side use the JSON
//! library melonDS already has.
//!
//! The host (`duo_host_*`, at the end of this file) is the other half: one game battle through
//! the relay's mailbox, where the C++ copies bytes in (the mailbox, the clients' Pokémon) and a
//! plain `#[repr(C)]` request struct out (docs/BATTLE_ENGINE.md "Engine 2: the host (Rust)").
//!
//! Errors: a function that fails returns null (or -1) and keeps a message that
//! `duo_last_error()` returns until the next call fails.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_int};
use std::ptr;

use duo_engine::{Battle, Engine, Setup};
use duo_engine_host::{
    Guest, Host, HostData, HostSetup, MonBytes, RemoteKind, RemoteSetup, Request, Snapshot,
};

// The on-device files (duo_ondevice_*: the first-start screen; docs/ON_DEVICE_FILES.md).
pub mod ondevice;
pub use ondevice::*;

// Rust note: `extern crate` names a dependency we never call from Rust. It makes sure the co-op
// client's `#[no_mangle]` C functions end up in this library for melonDS (see Cargo.toml).
extern crate coop_client;

/// The engine as C sees it: an opaque pointer (C never looks inside). It also keeps the
/// host's look-up tables (made once, at load), which every hosted battle shares.
pub struct DuoEngine {
    engine: Engine,
    host_data: HostData,
}

/// One battle as C sees it.
///
/// Rust note: a [`Battle`] borrows its engine's data, written `Battle<'a>` where `'a` is how
/// long the engine lives. The C side can't follow Rust's lifetimes, so we store it as
/// `Battle<'static>` ("lives for ever") and make the C side promise instead: free every battle
/// before its engine (`# Safety` of [`duo_battle_start`]).
pub struct DuoBattle(Battle<'static>);

// Rust note: `thread_local!` gives each thread its own copy of a variable. The last error is
// kept per thread, so a battle on one thread can't overwrite another thread's message.
// `RefCell` lets us change it through a shared reference (checked while the program runs).
thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::default());
}

fn set_error(message: impl std::fmt::Display) {
    // A message with a NUL byte inside can't be a C string; replace those.
    let text = message.to_string().replace('\0', " ");
    LAST_ERROR.with(|e| *e.borrow_mut() = CString::new(text).unwrap_or_default());
}

/// Reads a C string argument as UTF-8, or records an error.
///
/// # Safety
/// `s` is null or points to a NUL-terminated string that stays valid during the call.
unsafe fn arg<'a>(s: *const c_char, what: &str) -> Option<&'a str> {
    if s.is_null() {
        set_error(format!("{what} is null"));
        return None;
    }
    // SAFETY: not null, and the caller promises a NUL-terminated string.
    match unsafe { CStr::from_ptr(s) }.to_str() {
        Ok(text) => Some(text),
        Err(_) => {
            set_error(format!("{what} isn't UTF-8"));
            None
        }
    }
}

/// Hands a Rust string to C (free it with [`duo_string_free`]).
fn to_c(text: String) -> *mut c_char {
    CString::new(text.replace('\0', " ")).map_or(ptr::null_mut(), CString::into_raw)
}

/// The last error on this thread ("" if none). Valid until the next failing call on this
/// thread; don't free it.
#[unsafe(no_mangle)]
pub extern "C" fn duo_last_error() -> *const c_char {
    LAST_ERROR.with(|e| e.borrow().as_ptr())
}

/// Loads the battle data from a folder (battler's `battle-data/data`). Null on failure.
///
/// # Safety
/// `data_dir` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_engine_load(data_dir: *const c_char) -> *mut DuoEngine {
    // SAFETY: passed on from our caller's promise.
    let Some(dir) = (unsafe { arg(data_dir, "data_dir") }) else {
        return ptr::null_mut();
    };
    // Rust note: `and_then` runs the next step only when the first one worked; the `?` inside
    // hands its error on. Either error ends up in the same `Err(e)` arm below.
    let loaded = Engine::load(dir).and_then(|engine| {
        let host_data = HostData::new(&engine)?;
        Ok(DuoEngine { engine, host_data })
    });
    match loaded {
        Ok(engine) => Box::into_raw(Box::new(engine)),
        Err(e) => {
            set_error(format!("{e:#}"));
            ptr::null_mut()
        }
    }
}

/// Frees an engine (null is ignored).
///
/// # Safety
/// `engine` is null or came from [`duo_engine_load`] and wasn't freed; all its battles have
/// been freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_engine_free(engine: *mut DuoEngine) {
    if !engine.is_null() {
        // SAFETY: it came from Box::into_raw in duo_engine_load and is freed only once.
        drop(unsafe { Box::from_raw(engine) });
    }
}

/// Starts a battle from a setup as JSON (`Setup` in core/src/lib.rs). Null on failure (a
/// malformed setup, an invalid team, …).
///
/// # Safety
/// `engine` came from [`duo_engine_load`] and stays alive (not freed) until this battle is
/// freed with [`duo_battle_free`]; `setup_json` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_start(
    engine: *const DuoEngine,
    setup_json: *const c_char,
) -> *mut DuoBattle {
    if engine.is_null() {
        set_error("engine is null");
        return ptr::null_mut();
    }
    // SAFETY: the caller promises the engine is alive for as long as the battle (see above),
    // which is what makes treating the borrow as 'static sound.
    let engine: &'static DuoEngine = unsafe { &*engine };
    // SAFETY: passed on from our caller's promise.
    let Some(json) = (unsafe { arg(setup_json, "setup_json") }) else {
        return ptr::null_mut();
    };
    let setup: Setup = match serde_json::from_str(json) {
        Ok(s) => s,
        Err(e) => {
            set_error(format!("setup: {e}"));
            return ptr::null_mut();
        }
    };
    match engine.engine.start(&setup) {
        Ok(battle) => Box::into_raw(Box::new(DuoBattle(battle))),
        Err(e) => {
            set_error(format!("{e:#}"));
            ptr::null_mut()
        }
    }
}

/// Frees a battle (null is ignored).
///
/// # Safety
/// `battle` is null or came from [`duo_battle_start`] and wasn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_free(battle: *mut DuoBattle) {
    if !battle.is_null() {
        // SAFETY: it came from Box::into_raw in duo_battle_start and is freed only once.
        drop(unsafe { Box::from_raw(battle) });
    }
}

/// Sends a player's choice (`move 0,mega`, `switch 2`, …). 0 = taken, -1 = refused (see
/// [`duo_last_error`]; the battle is unchanged).
///
/// # Safety
/// `battle` came from [`duo_battle_start`] and isn't freed; `player` and `choice` are null or
/// NUL-terminated strings. Not from two threads at once for the same battle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_choose(
    battle: *mut DuoBattle,
    player: *const c_char,
    choice: *const c_char,
) -> c_int {
    // SAFETY: the caller's promises above.
    let (Some(battle), Some(player), Some(choice)) =
        (unsafe { battle.as_mut() }, unsafe { arg(player, "player") }, unsafe { arg(choice, "choice") })
    else {
        if battle.is_null() {
            set_error("battle is null");
        }
        return -1;
    };
    match battle.0.choose(player, choice) {
        Ok(()) => 0,
        Err(e) => {
            set_error(format!("{e:#}"));
            -1
        }
    }
}

/// What a player may choose now, as JSON (battler's request), or the text `null` when nothing
/// is asked of them. Null on failure. Free the result with [`duo_string_free`].
///
/// # Safety
/// As [`duo_battle_choose`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_request(battle: *const DuoBattle, player: *const c_char) -> *mut c_char {
    // SAFETY: the caller's promises.
    let (Some(battle), Some(player)) = (unsafe { battle.as_ref() }, unsafe { arg(player, "player") }) else {
        return ptr::null_mut();
    };
    match battle.0.request(player) {
        Ok(request) => to_c(serde_json::Value::from(request).to_string()),
        Err(e) => {
            set_error(format!("{e:#}"));
            ptr::null_mut()
        }
    }
}

/// The players the battle waits on, as a JSON array of ids. Free with [`duo_string_free`].
///
/// # Safety
/// As [`duo_battle_choose`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_waiting(battle: *const DuoBattle) -> *mut c_char {
    // SAFETY: the caller's promises.
    match unsafe { battle.as_ref() } {
        Some(b) => to_c(serde_json::json!(b.0.waiting_for()).to_string()),
        None => ptr::null_mut(),
    }
}

/// The log lines since the last call, as a JSON array of strings. Free with
/// [`duo_string_free`].
///
/// # Safety
/// As [`duo_battle_choose`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_new_log(battle: *mut DuoBattle) -> *mut c_char {
    // SAFETY: the caller's promises.
    match unsafe { battle.as_mut() } {
        Some(b) => to_c(serde_json::json!(b.0.new_log()).to_string()),
        None => ptr::null_mut(),
    }
}

/// 1 when the battle is over, 0 while it goes on, -1 for a null battle.
///
/// # Safety
/// As [`duo_battle_choose`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_ended(battle: *const DuoBattle) -> c_int {
    // SAFETY: the caller's promises.
    match unsafe { battle.as_ref() } {
        Some(b) => c_int::from(b.0.ended()),
        None => -1,
    }
}

/// Frees a string this API returned (null is ignored).
///
/// # Safety
/// `s` is null or came from this API and wasn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_string_free(s: *mut c_char) {
    if !s.is_null() {
        // SAFETY: it came from CString::into_raw in to_c and is freed only once.
        drop(unsafe { CString::from_raw(s) });
    }
}

// --- the host: one game battle through the relay's mailbox (docs/BATTLE_ENGINE.md "Engine 2: the host") ---

/// One hosted battle as C sees it: the host, the clients' Pokémon the glue handed in for the
/// next step, and the data of the last request (kept alive until the next step).
///
/// Rust note: like [`DuoBattle`], [`Host`] borrows its engine (and the engine's look-up
/// tables), stored as `'static` on the C side's promise to free the host first.
pub struct DuoHost {
    host: Host<'static>,
    mons: [Vec<MonBytes>; 4],
    data: Vec<u8>,
    /// A shared battle (Engine 5): pieces for the guest's game not yet handed out.
    outgoing: VecDeque<String>,
}

/// One Pokémon of an end request: the relay's `EngineEndMon`, byte for byte (16 bytes), so the
/// glue copies `mons[0..mon_count]` to mailbox +0x12C as they are.
///
/// Rust note: `#[repr(C)]` lays the fields out in order with C's alignment rules (Rust may
/// otherwise reorder them), so C sees the same struct as declared in duo_engine.h.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DuoHostMon {
    /// BattleMon ID (ours 0–5).
    pub id: u8,
    /// Which values to set: 1 HP, 2 EXP, 4 held item, 8 PP, 16 form (relay v1 ignores 16).
    pub flags: u8,
    pub hp: u16,
    pub exp: u32,
    pub item: u16,
    pub pp: [u8; 4],
    /// `pad[0]` in relay v1: the form to give back (undoes a Mega Evolution), with flag 16.
    pub form: u8,
    pub pad: u8,
}

/// One Pokémon's rewards of an end request: the relay's `EngineEndReward` (v2), byte for byte
/// (12 bytes): the glue copies `rewards[0..reward_count]` to mailbox +0x1F4 as they are.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DuoHostReward {
    pub id: u8,
    /// 1 EVs, 2 banked EXP.
    pub flags: u8,
    /// EVs after the battle (HP, Atk, Def, Spe, SpA, SpD).
    pub evs: [u8; 6],
    /// EXP banked past the level cap, exact (the relay stores it in units of 32 EXP).
    pub banked: u32,
}

/// What [`duo_host_step`] asks the glue to write (`kind` 0 = nothing this frame).
#[repr(C)]
#[derive(Debug)]
pub struct DuoHostRequest {
    /// 0 nothing, 1 send (mailbox request 1), 2 end (request 2), 3 detach (write `attach` = 2),
    /// 4 take an item out of the bag (request 3: `cmd` = the item, `size` = how many).
    pub kind: u32,
    /// Send: the adapter command, the number of bytes at `data` (≤ the mailbox's `dataMax`) to
    /// copy to the mailbox's `dataAddr`, and the clients (`send_mask`, 0 = all).
    pub cmd: u32,
    pub size: u32,
    pub send_mask: u32,
    /// Valid until the next `duo_host_step` / `duo_host_free`; null when `size` is 0.
    pub data: *const u8,
    /// End: result (0 lost, 1 won, 2 draw, 3 ran, 5 caught), end flags (1 copy the clients, 2
    /// caught), the caught place (6 = none; else its place in the foe's party).
    pub result: u32,
    pub end_flags: u32,
    pub caught_pos: u32,
    pub mon_count: u32,
    pub mons: [DuoHostMon; 12],
    /// End (relay v2): to mailbox +0x1F0 / +0x1F4 (a v1 mailbox has no room: leave them out).
    pub reward_count: u32,
    pub rewards: [DuoHostReward; 12],
}

impl DuoHostRequest {
    fn nothing() -> Self {
        DuoHostRequest {
            kind: 0,
            cmd: 0,
            size: 0,
            send_mask: 0,
            data: ptr::null(),
            result: 0,
            end_flags: 0,
            caught_pos: 0,
            mon_count: 0,
            mons: [DuoHostMon::default(); 12],
            reward_count: 0,
            rewards: [DuoHostReward::default(); 12],
        }
    }
}

/// A host for a battle the game is starting (mailbox state Ask). `battle_type` = BtlSetup +0
/// (0 wild, 1 trainer), `rule` = BtlSetup +4 (0 single, 1 double, 2 triple), `client_mask` = the
/// mailbox's (0b11, or 0b1111 for a multi double: every client's Pokémon go in then); `seed` 0 =
/// a new random one; `mega` 1 = Mega Evolution allowed. Null when this
/// battle can't be hosted (then answer Ask with 2: the game's own server runs it).
///
/// # Safety
/// `engine` came from [`duo_engine_load`] and stays alive until this host is freed with
/// [`duo_host_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_new(
    engine: *const DuoEngine,
    battle_type: u32,
    rule: u32,
    client_mask: u32,
    seed: u64,
    mega: c_int,
) -> *mut DuoHost {
    if engine.is_null() {
        set_error("engine is null");
        return ptr::null_mut();
    }
    // SAFETY: the caller promises the engine outlives the host (as for duo_battle_start).
    let engine: &'static DuoEngine = unsafe { &*engine };
    let mut setup = HostSetup::new(battle_type, rule, client_mask);
    // Rust note: `bool::then_some(x)` is `Some(x)` when true, else `None`.
    setup.seed = (seed != 0).then_some(seed);
    setup.mega = mega != 0;
    match Host::new(&engine.engine, &engine.host_data, setup) {
        Ok(mut host) => {
            // the Foe AI decides on a thread of its own while the player chooses, so a Gym /
            // Leader decision never holds up the emulator's frame (host/think.rs)
            host.think_on_threads();
            Box::into_raw(Box::new(DuoHost {
                host,
                mons: Default::default(),
                data: Vec::new(),
                outgoing: VecDeque::new(),
            }))
        }
        Err(e) => {
            set_error(format!("{e:#}"));
            ptr::null_mut()
        }
    }
}

/// Frees a host (null is ignored).
///
/// # Safety
/// `host` is null or came from [`duo_host_new`] and wasn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_free(host: *mut DuoHost) {
    if !host.is_null() {
        // SAFETY: it came from Box::into_raw in duo_host_new and is freed only once.
        drop(unsafe { Box::from_raw(host) });
    }
}

/// Non-zero when the next step needs the clients' Pokémon (call [`duo_host_add_mon`] for each
/// first), 0 when not, -1 for a null host. The number is the *round*: 1 at the set-up, 2, 3 …
/// after a level-up's move screens (the game's choice is read from them). Hand them in once per
/// new number (a glue that hands them in only once still works: the move counts as not learned).
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_wants_mons(host: *const DuoHost) -> c_int {
    // SAFETY: the caller's promise.
    match unsafe { host.as_ref() } {
        Some(h) => c_int::try_from(h.host.mons_round()).unwrap_or(c_int::MAX),
        None => -1,
    }
}

/// Hands in one of client `client`'s Pokémon, in its battle party's order (the clients' PokeCon,
/// main +0xC8, `party[client]`): its `BattleMon` (0x224 bytes; at least 0x148) and the 220
/// bytes of the party Pokémon its +0 points at (`party` may be null / 0 when there's none).
/// Kept until a step takes them. 0 = kept, -1 = refused.
///
/// # Safety
/// `host` came from [`duo_host_new`]; `battle_mon` points to `battle_mon_len` readable bytes;
/// `party` is null or points to `party_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_add_mon(
    host: *mut DuoHost,
    client: u32,
    battle_mon: *const u8,
    battle_mon_len: usize,
    party: *const u8,
    party_len: usize,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(h) = (unsafe { host.as_mut() }) else {
        set_error("host is null");
        return -1;
    };
    if battle_mon.is_null() || client >= 4 {
        set_error("battle_mon is null or client > 3");
        return -1;
    }
    // Rust note: `slice::from_raw_parts` makes a Rust slice from a C pointer + length; Rust
    // can't check either, which is why it's `unsafe`.
    // SAFETY: the caller promises `battle_mon_len` readable bytes at `battle_mon`.
    let battle_mon = unsafe { std::slice::from_raw_parts(battle_mon, battle_mon_len) }.to_vec();
    let party = if party.is_null() || party_len == 0 {
        Vec::new()
    } else {
        // SAFETY: as above, for `party`.
        unsafe { std::slice::from_raw_parts(party, party_len) }.to_vec()
    };
    h.mons[client as usize].push(MonBytes { battle_mon, party });
    0
}

/// One frame: the whole mailbox as copied from RAM (`len` ≥ 0x1EC; 0x284 for relay v2) in, what to write back in
/// `out`. Returns `out->kind` (0 nothing, 1 send, 2 end, 3 detach, 4 take item), or -1 when the mailbox
/// can't be read (treat it as a detach). Call it every frame from the first WaitHost on: it
/// also counts the frames the clients take (clients that never finish make it give up).
///
/// # Safety
/// `host` came from [`duo_host_new`]; `mailbox` points to `len` readable bytes; `out` points to
/// a writable `DuoHostRequest`. Its `data` is valid until the next step or [`duo_host_free`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_step(
    host: *mut DuoHost,
    mailbox: *const u8,
    len: usize,
    out: *mut DuoHostRequest,
) -> c_int {
    // SAFETY: the caller's promises (host alive, `out` writable).
    let (Some(h), Some(out)) = (unsafe { host.as_mut() }, unsafe { out.as_mut() }) else {
        set_error("host or out is null");
        return -1;
    };
    *out = DuoHostRequest::nothing();
    if mailbox.is_null() {
        set_error("mailbox is null");
        return -1;
    }
    // SAFETY: the caller promises `len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(mailbox, len) };
    let mut snap = match Snapshot::from_mailbox(bytes) {
        Ok(s) => s,
        Err(e) => {
            set_error(format!("{e:#}"));
            return -1;
        }
    };
    snap.mons = std::mem::take(&mut h.mons);
    let request = h.host.step(&snap);
    if request.is_none() {
        // Pokémon handed in while the clients were still busy wait for the step that takes them
        h.mons = std::mem::take(&mut snap.mons);
    }
    h.outgoing.extend(h.host.take_outgoing());
    write_request(request, &mut h.data, out)
}

/// A request as the glue writes it (`out`; its data kept alive in `data` until the next step).
/// Returns `out->kind`.
fn write_request(request: Option<Request>, data: &mut Vec<u8>, out: &mut DuoHostRequest) -> c_int {
    *out = DuoHostRequest::nothing();
    match request {
        None => {}
        Some(Request::Send { cmd, data: bytes, mask }) => {
            *data = bytes;
            out.kind = 1;
            out.cmd = cmd;
            out.size = data.len() as u32;
            out.send_mask = mask;
            out.data = if data.is_empty() { ptr::null() } else { data.as_ptr() };
        }
        Some(Request::End { result, flags, caught_pos, mons, rewards }) => {
            out.reward_count = rewards.len().min(12) as u32;
            for (slot, r) in out.rewards.iter_mut().zip(&rewards) {
                *slot = DuoHostReward { id: r.id, flags: r.flags, evs: r.evs, banked: r.banked };
            }
            out.kind = 2;
            out.result = result;
            out.end_flags = flags;
            out.caught_pos = caught_pos;
            out.mon_count = mons.len().min(12) as u32;
            // Rust note: `zip` walks two sequences side by side and stops at the shorter one.
            for (slot, m) in out.mons.iter_mut().zip(&mons) {
                *slot = DuoHostMon {
                    id: m.id,
                    flags: m.flags,
                    hp: m.hp,
                    exp: m.exp,
                    item: m.item,
                    pp: m.pp,
                    form: m.form,
                    pad: 0,
                };
            }
        }
        Some(Request::Detach { reason }) => {
            set_error(&reason);
            out.kind = 3;
        }
        Some(Request::TakeItem { item, count }) => {
            // the glue writes request 3, cmd = item, size = count, sendMask 0, then hostSeq
            out.kind = 4;
            out.cmd = u32::from(item);
            out.size = count;
        }
        Some(Request::GiveItem { item, count }) => {
            // a dungeon's loot (docs/BATTLE_ENGINE.md "Dungeon wild battles"): the same request 3
            // the glue already writes, with `size` bit 31 = put them in the bag instead
            out.kind = 4;
            out.cmd = u32::from(item);
            out.size = count.min(99) | duo_engine_host::mailbox::TAKE_ITEM_GIVE;
        }
    }
    out.kind as c_int
}

// --- battles together and VS battles (docs/BATTLE_ENGINE.md "Engine 5") ---------------------

/// A host for a battle shared with the other player's game: `kind` 0 = a **Battle together**
/// (`client_mask` 0b111: us, the foe with two places, our partner; wild or trainer, a double),
/// 1 = a **VS battle** (a trainer double, 0b11; Pick four; `level50` 1 = every Pokémon at level
/// 50). Otherwise as [`duo_host_new`]; the pieces for the guest's game come out of
/// [`duo_host_next_outgoing`], the guest's go into [`duo_host_receive`]. Null = can't be hosted.
///
/// # Safety
/// As for [`duo_host_new`].
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn duo_host_new_remote(
    engine: *const DuoEngine,
    battle_type: u32,
    rule: u32,
    client_mask: u32,
    seed: u64,
    mega: c_int,
    kind: u32,
    level50: c_int,
) -> *mut DuoHost {
    if engine.is_null() {
        set_error("engine is null");
        return ptr::null_mut();
    }
    // SAFETY: the caller promises the engine outlives the host (as for duo_host_new).
    let engine: &'static DuoEngine = unsafe { &*engine };
    let mut setup = HostSetup::new(battle_type, rule, client_mask);
    setup.seed = (seed != 0).then_some(seed);
    setup.mega = mega != 0;
    let kind = if kind == 1 { RemoteKind::Versus } else { RemoteKind::Together };
    match Host::new_remote(
        &engine.engine,
        &engine.host_data,
        setup,
        RemoteSetup { kind, level50: level50 != 0 },
    ) {
        Ok(mut host) => {
            host.think_on_threads(); // (as duo_host_new)
            Box::into_raw(Box::new(DuoHost {
                host,
                mons: Default::default(),
                data: Vec::new(),
                outgoing: VecDeque::new(),
            }))
        }
        Err(e) => {
            set_error(format!("{e:#}"));
            ptr::null_mut()
        }
    }
}

/// One piece from the guest's game (the text `coop_next_engine` gave). 1 = taken, 0 = not one
/// (duo_last_error), -1 = null.
///
/// # Safety
/// `host` came from [`duo_host_new_remote`]; `body` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_receive(host: *mut DuoHost, body: *const c_char) -> c_int {
    // SAFETY: the caller's promises.
    let (Some(h), Some(text)) = (unsafe { host.as_mut() }, unsafe { arg(body, "body") }) else { return -1 };
    match h.host.receive(text) {
        Ok(()) => 1,
        Err(e) => {
            set_error(format!("{e:#}"));
            0
        }
    }
}

/// Copies the next piece for the guest's game (for `coop_send_engine`) into `out`, NUL-ended:
/// its length, 0 = none, -1 = it doesn't fit in `cap` (it stays waiting; 12 KB always do).
///
/// # Safety
/// `host` came from [`duo_host_new_remote`]; `out` points to `cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_next_outgoing(host: *mut DuoHost, out: *mut c_char, cap: usize) -> c_int {
    // SAFETY: the caller's promise.
    let Some(h) = (unsafe { host.as_mut() }) else { return -1 };
    h.outgoing.extend(h.host.take_outgoing());
    // SAFETY: passed on as documented above.
    unsafe { next_text(&mut h.outgoing, out, cap) }
}

/// The guest's connection dropped (`away` 1: the relay keeps its place for 120 s) or came back
/// (0). While away the host goes on with the guest's Pokémon idle.
///
/// # Safety
/// `host` came from [`duo_host_new_remote`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_guest_away(host: *mut DuoHost, away: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_guest_away(away != 0);
    }
}

/// The guest has gone for good (it left, or 120 s passed): the battle goes on, its Pokémon idle.
///
/// # Safety
/// `host` came from [`duo_host_new_remote`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_guest_gone(host: *mut DuoHost) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_guest_gone();
    }
}

/// Our own game left the room / lost its connection: the next step detaches (ran away), and
/// the guest's game is told to as well.
///
/// # Safety
/// `host` came from [`duo_host_new_remote`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_abandon(host: *mut DuoHost) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.abandon();
    }
}

/// Who won a shared battle: 0 the host's side, 1 the other, -1 a tie, -2 not decided (or null).
///
/// # Safety
/// `host` came from [`duo_host_new_remote`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_winner(host: *const DuoHost) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { host.as_ref() }.and_then(|h| h.host.winner()).map_or(-2, |w| w as c_int)
}

/// 1 = a shared battle whose guest hasn't caught up (away, or requests before its end not
/// answered yet): keep the host after the battle so a late resume is answered; 0 otherwise.
///
/// # Safety
/// `host` is null or came from [`duo_host_new_remote`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_guest_behind(host: *const DuoHost) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { host.as_ref() }.is_some_and(|h| h.host.guest_behind()) as c_int
}

/// Pops the oldest text of `queue` into `out` (NUL-ended): its length, 0 none, -1 too long.
///
/// # Safety
/// `out` is null or points to `cap` writable bytes.
unsafe fn next_text(queue: &mut VecDeque<String>, out: *mut c_char, cap: usize) -> c_int {
    let Some(text) = queue.front() else { return 0 };
    if out.is_null() || text.len() + 1 > cap {
        return -1;
    }
    // SAFETY: `text.len() + 1 <= cap` bytes at `out` are writable (the caller's promise).
    unsafe {
        ptr::copy_nonoverlapping(text.as_ptr(), out.cast::<u8>(), text.len());
        *out.add(text.len()) = 0;
    }
    let n = text.len() as c_int;
    queue.pop_front();
    n
}

/// The guest's side of a shared battle: its relay driven by the host's requests.
pub struct DuoGuest {
    guest: Guest,
    mons: [Vec<MonBytes>; 4],
    data: Vec<u8>,
    outgoing: VecDeque<String>,
}

/// A guest for a battle together / VS battle the host's game runs (no engine needed). Answer the
/// guest's relay's Ask with `attach` = 1 when the co-op session says this battle is shared.
#[unsafe(no_mangle)]
pub extern "C" fn duo_guest_new() -> *mut DuoGuest {
    Box::into_raw(Box::new(DuoGuest {
        guest: Guest::new(),
        mons: Default::default(),
        data: Vec::new(),
        outgoing: VecDeque::new(),
    }))
}

/// Frees a guest (null is ignored).
///
/// # Safety
/// `guest` is null or came from [`duo_guest_new`] and wasn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_free(guest: *mut DuoGuest) {
    if !guest.is_null() {
        // SAFETY: it came from Box::into_raw in duo_guest_new and is freed only once.
        drop(unsafe { Box::from_raw(guest) });
    }
}

/// One piece from the host's game. 1 = taken, 0 = not one (duo_last_error), -1 = null.
///
/// # Safety
/// `guest` came from [`duo_guest_new`]; `body` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_receive(guest: *mut DuoGuest, body: *const c_char) -> c_int {
    // SAFETY: the caller's promises.
    let (Some(g), Some(text)) = (unsafe { guest.as_mut() }, unsafe { arg(body, "body") }) else { return -1 };
    match g.guest.receive(text) {
        Ok(()) => 1,
        Err(e) => {
            set_error(format!("{e:#}"));
            0
        }
    }
}

/// Non-zero (a round number) when the next step needs the clients' Pokémon: hand them in with
/// [`duo_guest_add_mon`] once per new number, as for the host. 0 = not now, -1 = null.
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_wants_mons(guest: *const DuoGuest) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { guest.as_ref() }.map_or(-1, |g| c_int::try_from(g.guest.mons_round()).unwrap_or(c_int::MAX))
}

/// As [`duo_host_add_mon`], for the guest's game.
///
/// # Safety
/// As for [`duo_host_add_mon`], with a guest.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_add_mon(
    guest: *mut DuoGuest,
    client: u32,
    battle_mon: *const u8,
    battle_mon_len: usize,
    party: *const u8,
    party_len: usize,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(g) = (unsafe { guest.as_mut() }) else { return -1 };
    if battle_mon.is_null() || client >= 4 {
        set_error("battle_mon is null or client > 3");
        return -1;
    }
    // SAFETY: the caller promises the lengths.
    let battle_mon = unsafe { std::slice::from_raw_parts(battle_mon, battle_mon_len) }.to_vec();
    let party = if party.is_null() || party_len == 0 {
        Vec::new()
    } else {
        // SAFETY: as above.
        unsafe { std::slice::from_raw_parts(party, party_len) }.to_vec()
    };
    g.mons[client as usize].push(MonBytes { battle_mon, party });
    0
}

/// One frame of the guest's relay, as [`duo_host_step`] (the same request kinds; write them the
/// same way). Returns `out->kind`, or -1 when the mailbox can't be read.
///
/// # Safety
/// As for [`duo_host_step`], with a guest.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_step(
    guest: *mut DuoGuest,
    mailbox: *const u8,
    len: usize,
    out: *mut DuoHostRequest,
) -> c_int {
    // SAFETY: the caller's promises.
    let (Some(g), Some(out)) = (unsafe { guest.as_mut() }, unsafe { out.as_mut() }) else {
        set_error("guest or out is null");
        return -1;
    };
    *out = DuoHostRequest::nothing();
    if mailbox.is_null() {
        set_error("mailbox is null");
        return -1;
    }
    // SAFETY: the caller promises `len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(mailbox, len) };
    let mut snap = match Snapshot::from_mailbox(bytes) {
        Ok(s) => s,
        Err(e) => {
            set_error(format!("{e:#}"));
            return -1;
        }
    };
    snap.mons = std::mem::take(&mut g.mons);
    let request = g.guest.step(&snap);
    if request.is_none() {
        g.mons = std::mem::take(&mut snap.mons);
    }
    g.outgoing.extend(g.guest.take_outgoing());
    write_request(request, &mut g.data, out)
}

/// Copies the next piece for the host's game into `out` (as [`duo_host_next_outgoing`]).
///
/// # Safety
/// `guest` came from [`duo_guest_new`]; `out` points to `cap` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_next_outgoing(
    guest: *mut DuoGuest,
    out: *mut c_char,
    cap: usize,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(g) = (unsafe { guest.as_mut() }) else { return -1 };
    g.outgoing.extend(g.guest.take_outgoing());
    // SAFETY: passed on as documented above.
    unsafe { next_text(&mut g.outgoing, out, cap) }
}

/// Our connection came back (the co-op client rejoined): ask the host for what we missed.
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_resume(guest: *mut DuoGuest) {
    // SAFETY: the caller's promise.
    if let Some(g) = unsafe { guest.as_mut() } {
        g.guest.resume();
    }
}

/// The host has gone (it left, the room closed, or we couldn't get back within 120 s): the next
/// step detaches (the battle ends as ran away).
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_host_gone(guest: *mut DuoGuest) {
    // SAFETY: the caller's promise.
    if let Some(g) = unsafe { guest.as_mut() } {
        g.guest.host_gone();
    }
}

/// The battle panel's Mega button for our Pokémon at `place`, sent with our next choice.
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_set_mega(guest: *mut DuoGuest, place: u32, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(g) = unsafe { guest.as_mut() } {
        g.guest.set_mega(place as usize, on != 0);
    }
}

/// VS: the team preview screen for the guest (as [`duo_host_team_preview`]: 1 = show it now,
/// 0 = none).
///
/// # Safety
/// `guest` came from [`duo_guest_new`]; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_team_preview(guest: *const DuoGuest, out: *mut DuoTeamPreview) -> c_int {
    // SAFETY: the caller's promises.
    let Some(g) = (unsafe { guest.as_ref() }) else { return -1 };
    let Some(p) = g.guest.team_preview() else { return 0 };
    // SAFETY: the caller's promise (null or writable).
    if let Some(out) = unsafe { out.as_mut() } {
        *out = preview_to_c(&p);
    }
    1
}

/// VS: the guest's picks (as [`duo_host_set_team_preview`]): 1 = sent to the host, 0 = refused.
///
/// # Safety
/// `guest` came from [`duo_guest_new`]; `picks` points to `count` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_set_team_preview(
    guest: *mut DuoGuest,
    picks: *const u8,
    count: usize,
) -> c_int {
    // SAFETY: the caller's promises.
    let (Some(g), false) = (unsafe { guest.as_mut() }, picks.is_null()) else { return -1 };
    // SAFETY: the caller promises `count` readable bytes.
    let picks: Vec<usize> =
        unsafe { std::slice::from_raw_parts(picks, count) }.iter().map(|&k| usize::from(k)).collect();
    match g.guest.set_team_preview(&picks) {
        Ok(()) => 1,
        Err(e) => {
            set_error(format!("{e:#}"));
            0
        }
    }
}

/// Who won, from the guest's side: 1 we won, 0 we lost, -1 a tie, -2 not known yet (or null).
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_winner(guest: *const DuoGuest) -> c_int {
    // SAFETY: the caller's promise.
    match unsafe { guest.as_ref() }.and_then(|g| g.guest.winner()) {
        Some(Some(true)) => 1,
        Some(Some(false)) => 0,
        Some(None) => -1,
        None => -2,
    }
}

/// 1 once the end (or a detach) was handed out.
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_finished(guest: *const DuoGuest) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { guest.as_ref() }.map_or(-1, |g| c_int::from(g.guest.finished()))
}

/// The guest's notes since the last call, as a JSON array of strings (free with
/// [`duo_string_free`]).
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_take_log(guest: *mut DuoGuest) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { guest.as_mut() } {
        Some(g) => to_c(serde_json::json!(g.guest.take_log()).to_string()),
        None => ptr::null_mut(),
    }
}

/// Mega Evolve our Pokémon at place `place` (0 = left / the only one) with its next move (the
/// battle panel's Mega button), `on` 0 / 1. Taken with the next answers to command 3.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_mega(host: *mut DuoHost, place: u32, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_mega(place as usize, on != 0);
    }
}

/// How many frames the clients may take to play a command no player answers (1, 8) before the
/// host gives up (detach); 0 = never. The default is 7200 (two minutes).
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_timeout(host: *mut DuoHost, frames: u32) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_timeout(frames);
    }
}

/// The trainer the player battles, for its Foe AI level and archetype (Engine 6,
/// src/vgc/ai_levels.json compiled in): BtlSetup (mailbox +0x2C) `trainerSetups[1]` (+0x4C)
/// → its +0 `trainerID`. `trainer` = 0xFFFFFFFF when there's none (a wild battle: the Wild
/// level anyway). `challenge` non-zero = the game's Challenge Mode: every trainer one level up.
/// Call it right after [`duo_host_new`], before the first step.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_foe(host: *mut DuoHost, trainer: u32, challenge: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_foe((trainer != u32::MAX).then_some(trainer), challenge != 0);
    }
}

/// Plays the foe at this Foe AI level whatever the table says: 0 Wild (random), 1 Route,
/// 2 Gym, 3 Leader; -1 = the table's again. (Tests and a debug switch.)
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_ai_level(host: *mut DuoHost, level: c_int) {
    use duo_engine::ai::Level;
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        let level = match level {
            0 => Some(Level::Wild),
            1 => Some(Level::Route),
            2 => Some(Level::Gym),
            3 => Some(Level::Leader),
            _ => None,
        };
        h.host.set_ai_level(level);
    }
}

/// The glue writes `duo_host_step`'s kind 4 (take an item out of the bag: relay request 3).
/// Off by default (an older glue would leave the relay waiting); off, a used item stays in the bag.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_take_items(host: *mut DuoHost, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_take_items(on != 0);
    }
}

/// Engine 12: what a give-up before command 1 does. 0 (the default, players): command 1 (the
/// set-up, kind 1), then the battle ends as "ran away" at the next wait (kind 2, an end request). 1 (a developer switch, e.g.
/// `IRON_ENGINE_FALLBACK=1`): kind 3, a detach, and the game's own battle code takes the battle.
/// After command 1 a give-up is always kind 3 (the relay ends it as ran away).
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_fallback(host: *mut DuoHost, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_fallback(on != 0);
    }
}

/// A test switch (Engine 12): the host gives up at the relay's next wait, as if it had refused
/// the teams (the emulator's `IRON_ENGINE_TEST_GIVEUP=1`). Called before the first wait, the
/// battle ends as ran away (or goes to the game's code with `duo_host_set_fallback`).
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_test_give_up(host: *mut DuoHost) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.give_up_at_next_wait("IRON_ENGINE_TEST_GIVEUP");
    }
}

// --- Engine 14: Pick four (docs/BATTLE_ENGINE.md "Engine 14: Pick four") ------------------------

/// One Pokémon on the team preview screen (C layout, 12 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DuoPreviewMon {
    pub species: u16,
    pub form: u8,
    pub level: u8,
    /// 0 male, 1 female, 2 none.
    pub gender: u8,
    pub pad: u8,
    /// Ours only (0 for the foe's: a team preview doesn't show it).
    pub item: u16,
    /// Ours only (0 / 0 for the foe's).
    pub hp: u16,
    pub max_hp: u16,
}

/// What the team preview screen shows (C layout).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DuoTeamPreview {
    /// How many the player picks (4, or all when they have fewer).
    pub pick: u32,
    pub our_count: u32,
    pub their_count: u32,
    pub ours: [DuoPreviewMon; 6],
    pub theirs: [DuoPreviewMon; 6],
}

/// Pick four on (1), off (0) or from the AI table (-1, the default: Gym Leaders, the Elite
/// Four, the Champion). Before the first step.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_pick_four(host: *mut DuoHost, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_pick_four(if on < 0 { None } else { Some(on != 0) });
    }
}

/// 1 = the glue shows a team preview screen: in a Pick four battle the host then waits at the
/// battle's first wait until [`duo_host_set_team_preview`] (for ever: the player takes their
/// time, as at a move choice). 0 (the default) = the player brings their first four.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_preview_wait(host: *mut DuoHost, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_preview_wait(on != 0);
    }
}

/// The team preview screen's contents: 1 = show it now (the host waits for the picks), 2 = a
/// preview is on but the picks are in (or nobody waits for them), 0 = no team preview (not a
/// Pick four battle, nobody has more than four, or it's over), -1 = null. `out` may be NULL.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_team_preview(host: *const DuoHost, out: *mut DuoTeamPreview) -> c_int {
    // SAFETY: the caller's promises.
    let Some(h) = (unsafe { host.as_ref() }) else { return -1 };
    let Some(p) = h.host.team_preview() else { return 0 };
    // SAFETY: the caller's promise (null or writable).
    if let Some(out) = unsafe { out.as_mut() } {
        *out = preview_to_c(&p);
    }
    if p.waiting { 1 } else { 2 }
}

/// A team preview in C's layout.
fn preview_to_c(p: &duo_engine_host::host::TeamPreview) -> DuoTeamPreview {
    let c = |m: &duo_engine_host::host::PreviewMon| DuoPreviewMon {
        species: m.species,
        form: m.form,
        level: m.level,
        gender: m.gender,
        pad: 0,
        item: m.item,
        hp: m.hp,
        max_hp: m.max_hp,
    };
    let mut out = DuoTeamPreview {
        pick: p.pick as u32,
        our_count: p.ours.len().min(6) as u32,
        their_count: p.theirs.len().min(6) as u32,
        ..Default::default()
    };
    for (slot, m) in out.ours.iter_mut().zip(&p.ours) {
        *slot = c(m);
    }
    for (slot, m) in out.theirs.iter_mut().zip(&p.theirs) {
        *slot = c(m);
    }
    out
}

/// The player's picks from the team preview screen: `count` party places (0-5, the game's
/// party order as `duo_host_team_preview` lists them), leads first, as many as its `pick`.
/// 1 = taken, 0 = refused (a place out of range or twice, the wrong count: duo_last_error), -1 null.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed; `picks` points to `count` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_team_preview(
    host: *mut DuoHost,
    picks: *const u8,
    count: usize,
) -> c_int {
    // SAFETY: the caller's promises.
    let (Some(h), false) = (unsafe { host.as_mut() }, picks.is_null()) else {
        set_error("host or picks is null");
        return -1;
    };
    // SAFETY: the caller promises `count` readable bytes.
    let picks: Vec<usize> =
        unsafe { std::slice::from_raw_parts(picks, count) }.iter().map(|&k| usize::from(k)).collect();
    match h.host.set_team_preview(&picks) {
        Ok(()) => 1,
        Err(e) => {
            set_error(format!("{e:#}"));
            0
        }
    }
}

/// 1 once the end (or a detach) was handed out, 0 before, -1 for a null host.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_finished(host: *const DuoHost) -> c_int {
    // SAFETY: the caller's promise.
    match unsafe { host.as_ref() } {
        Some(h) => c_int::from(h.host.finished()),
        None => -1,
    }
}

/// The host's notes since the last call (choices, the engine's lines, lines not translated, why
/// it gave up), as a JSON array of strings, for the flight recorder. Free with
/// [`duo_string_free`].
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_take_log(host: *mut DuoHost) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { host.as_mut() } {
        Some(h) => to_c(serde_json::json!(h.host.take_log()).to_string()),
        None => ptr::null_mut(),
    }
}

/// The battle panel's numbers for the battle as it is now (Engine 7, docs/BATTLE_ENGINE.md
/// "Engine 7: the panel reads the engine"), as JSON: `mons` (each Pokémon on the field as the
/// player sees it: types now, ability / item once shown, HP %, status, stat stages), `choosers`
/// (our Pokémon choosing: each move's type now and, per Pokémon on the field, whether it
/// reaches it, the effectiveness and the damage range), `field` (weather, terrain, Trick Room,
/// each side's effects with turns left). Worked out when the player is asked to choose and
/// kept until the battle changes, so calling it every frame is cheap. Null = nothing yet (before
/// the battle's first choice, or a guest's game). Free with [`duo_string_free`].
///
/// # Safety
/// `host` came from [`duo_host_new`] (or `_new_remote`) and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_panel(host: *mut DuoHost) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { host.as_mut() }.and_then(|h| h.host.panel_json()) {
        Some(json) => to_c(json),
        None => ptr::null_mut(),
    }
}

/// The route Pokédex's facts about the dungeon at `zone` (its rarity odds, the shaking grass /
/// dust clouds' own odds, the kind of place), as JSON (`duo_engine_host::dungeons::info_json`).
/// Null = no dungeon at that zone. Needs no battle. Free with [`duo_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn duo_dungeon_info(zone: c_int) -> *mut c_char {
    match u16::try_from(zone).ok().and_then(duo_engine_host::dungeons::info_json) {
        Some(json) => to_c(json),
        None => ptr::null_mut(),
    }
}

/// Engine 9: the rarity and affixes of the battle's Pokémon as the player may see them, as JSON:
/// `[{"id": <its ID in the game's battle>, "rarity": 1-4, "species": n, "nickname": "…",
/// "affixes": ["Touched by Dialga", …]}]`
/// (plain Pokémon left out; ours with every affix, a foe's only once it showed itself). The
/// battle panel's tier words and the "A wild Gifted X appeared!" line read it. Null = no battle
/// yet. Free with [`duo_string_free`].
///
/// # Safety
/// `host` came from [`duo_host_new`] (or `_new_remote`) and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_affixes(host: *mut DuoHost) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(h) = (unsafe { host.as_mut() }) else { return ptr::null_mut() };
    to_c(serde_json::json!(h.host.affix_view()).to_string())
}

/// Engine 9: wild Pokémon whose rolled affixes must be written into the game's copies of them
/// (so a caught one keeps them), as JSON `[{"pid": n, "affixes": {...}}]`, each handed out once
/// (empty array when none). For each, find the game's records of that PID in RAM (the party
/// form, 220 bytes, and the box form, 136) and call [`duo_affix_patch`] on each. Free with
/// [`duo_string_free`].
///
/// # Safety
/// `host` came from [`duo_host_new`] (or `_new_remote`) and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_take_affix_writes(host: *mut DuoHost) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(h) = (unsafe { host.as_mut() }) else { return ptr::null_mut() };
    let mut writes: Vec<serde_json::Value> = h
        .host
        .take_affix_writes()
        .into_iter()
        .map(|(pid, a)| serde_json::json!({"pid": pid, "affixes": a}))
        .collect();
    // a dungeon's patch Pokémon's hand set (2026-12-02): `set` beside the affixes, or alone
    for (pid, set) in h.host.take_set_writes() {
        let set = serde_json::json!(set);
        match writes.iter_mut().find(|w| w["pid"] == pid) {
            Some(w) => w["set"] = set,
            None => writes.push(serde_json::json!({"pid": pid, "set": set})),
        }
    }
    to_c(serde_json::Value::Array(writes).to_string())
}

/// Writes one entry of [`duo_host_take_affix_writes`] (`{"pid", "affixes"?, "set"?}`, JSON)
/// into one of the game's Pokémon records in place, as [`duo_affix_patch`]: its affixes and its
/// hand set (a dungeon's patch Pokémon, 2026-12-02: moves, item, ability, nature, IVs, EVs;
/// `duo_engine_host::gamemon::RecordSet`), whichever it has. 1 = written; 0 = not a Pokémon
/// with that PID (nothing changed); -1 = bad arguments.
///
/// # Safety
/// `record` points to `len` writable bytes; `entry` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_record_patch(
    record: *mut u8,
    len: usize,
    pid: u32,
    entry: *const c_char,
) -> c_int {
    if record.is_null() || entry.is_null() || len < 136 {
        return -1;
    }
    // SAFETY: the caller's promise (a NUL-terminated string).
    let Ok(text) = unsafe { CStr::from_ptr(entry) }.to_str() else { return -1 };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return -1 };
    let affixes = match v.get("affixes") {
        None | Some(serde_json::Value::Null) => None,
        Some(a) => match serde_json::from_value::<duo_engine::affixes::Affixes>(a.clone()) {
            Ok(a) => Some(a),
            Err(_) => return -1,
        },
    };
    let set = match v.get("set") {
        None | Some(serde_json::Value::Null) => None,
        Some(s) => match serde_json::from_value::<duo_engine_host::gamemon::RecordSet>(s.clone()) {
            Ok(s) => Some(s),
            Err(_) => return -1,
        },
    };
    // SAFETY: the caller's promise: `len` writable bytes at `record`.
    let bytes = unsafe { std::slice::from_raw_parts_mut(record, len) };
    // (on a copy: both or nothing)
    let mut work = bytes.to_vec();
    if let Some(a) = &affixes
        && duo_engine_host::gamemon::set_affixes_in_record(&mut work, pid, a).is_err()
    {
        return 0;
    }
    if let Some(s) = &set
        && duo_engine_host::gamemon::set_wild_set_in_record(&mut work, pid, s).is_err()
    {
        return 0;
    }
    if affixes.is_none() && set.is_none() {
        return 0;
    }
    bytes.copy_from_slice(&work);
    1
}

/// Engine 9: writes `affixes` (JSON as [`duo_host_take_affix_writes`] gives it) into one of the
/// game's Pokémon records in place (`len` ≥ 136: the box form, or the party form's first 136
/// bytes; new checksum, encrypted again). 1 = written; 0 = not a Pokémon with that PID (nothing
/// changed); -1 = bad arguments.
///
/// # Safety
/// `record` points to `len` writable bytes; `affixes` is a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_affix_patch(
    record: *mut u8,
    len: usize,
    pid: u32,
    affixes: *const c_char,
) -> c_int {
    if record.is_null() || affixes.is_null() || len < 136 {
        return -1;
    }
    // SAFETY: the caller's promise (a NUL-terminated string).
    let Ok(text) = unsafe { CStr::from_ptr(affixes) }.to_str() else { return -1 };
    let Ok(set) = serde_json::from_str::<duo_engine::affixes::Affixes>(text) else { return -1 };
    // SAFETY: the caller's promise: `len` writable bytes at `record`.
    let bytes = unsafe { std::slice::from_raw_parts_mut(record, len) };
    match duo_engine_host::gamemon::set_affixes_in_record(bytes, pid, &set) {
        Ok(()) => 1,
        Err(_) => 0,
    }
}

/// The battle panel's Mega button for our place `place` as it is now (`on` 0 / 1, while the
/// player picks; Engine 7): the panel's numbers are worked out again for the Mega form. The
/// choice itself still goes with [`duo_host_set_mega`]. Cheap to call every frame.
///
/// # Safety
/// `host` came from [`duo_host_new`] (or `_new_remote`) and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_panel_mega(host: *mut DuoHost, place: u32, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_panel_mega(place as usize, on != 0);
    }
}

/// A shared battle (Engine 5): the guest's game takes battle panel numbers (its coop `engine`
/// message said `panel`, protocol 16): the host works them out for the guest's side and sends
/// them with its choices (Engine 7). 0 = don't (an older game: its panel keeps reading RAM).
///
/// # Safety
/// `host` came from [`duo_host_new_remote`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_guest_panel(host: *mut DuoHost, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_guest_panel(on != 0);
    }
}

/// The guest's side: the host sends battle panel numbers (it said `panel`, protocol 16), so our
/// panel's Mega buttons go to it as they change ([`duo_guest_set_panel_mega`]).
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_set_host_panel(guest: *mut DuoGuest, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(g) = unsafe { guest.as_mut() } {
        g.guest.set_host_panels(on != 0);
    }
}

/// The guest's panel Mega button for its place `place` as it is now (as
/// [`duo_host_set_panel_mega`]; sent to the host when it changes). Cheap to call every frame.
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_set_panel_mega(guest: *mut DuoGuest, place: u32, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(g) = unsafe { guest.as_mut() } {
        g.guest.set_panel_mega(place as usize, on != 0);
    }
}

/// The guest's battle panel numbers for the choice it is asked now (as [`duo_host_panel`], worked
/// out by the host from the guest's side), or null (none yet / an older host). Free with
/// [`duo_string_free`].
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_panel(guest: *mut DuoGuest) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { guest.as_ref() }.and_then(|g| g.guest.panel_json()) {
        Some(json) => to_c(json),
        None => ptr::null_mut(),
    }
}

/// A shared battle (Engine 5 / 9): the guest's game takes the affix view and wild rolls (its coop
/// `engine` message said `affixes`, protocol 17): the host sends them as they change. 0 = don't
/// (an older game: no tier words there).
///
/// # Safety
/// `host` came from [`duo_host_new_remote`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_set_guest_affixes(host: *mut DuoHost, on: c_int) {
    // SAFETY: the caller's promise.
    if let Some(h) = unsafe { host.as_mut() } {
        h.host.set_guest_affixes(on != 0);
    }
}

/// The guest's side of [`duo_host_affixes`]: the battle's rarities and affixes as the guest's
/// player may see them (the host's view from the guest's side, with the guest's own battle IDs),
/// or null (none yet / an older host). Free with [`duo_string_free`].
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_affixes(guest: *mut DuoGuest) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { guest.as_ref() }.and_then(|g| g.guest.affix_json()) {
        Some(json) => to_c(json),
        None => ptr::null_mut(),
    }
}

/// The guest's side of [`duo_host_take_affix_writes`]: the host's wild rolls to write into the
/// guest game's own copies of those Pokémon (same JSON, each PID handed out once).
///
/// # Safety
/// `guest` came from [`duo_guest_new`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_guest_take_affix_writes(guest: *mut DuoGuest) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(g) = (unsafe { guest.as_mut() }) else { return ptr::null_mut() };
    let writes: Vec<serde_json::Value> = g
        .guest
        .take_affix_writes()
        .into_iter()
        .map(|(pid, a)| serde_json::json!({"pid": pid, "affixes": a}))
        .collect();
    to_c(serde_json::Value::Array(writes).to_string())
}

/// Compares the game's server command format table (the `len` bytes at overlay 167
/// `0x21D6E50`, 0x60 of them) with the host's own: 1 = the same (the host's encoder fits this
/// ROM), 0 = different (don't attach the engine; duo_last_error lists the ids), -1 = null.
///
/// # Safety
/// `table` is null or points to `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_check_formats(table: *const u8, len: usize) -> c_int {
    if table.is_null() {
        set_error("table is null");
        return -1;
    }
    // SAFETY: the caller promises `len` readable bytes.
    let game = unsafe { std::slice::from_raw_parts(table, len) };
    let differ = duo_engine_host::scq::check_table(game);
    if differ.is_empty() {
        1
    } else {
        set_error(format!("server command formats differ at ids {differ:x?}"));
        0
    }
}

// ---- Engine 11: battle logs and replays (docs/BATTLE_ENGINE.md "Engine 11") ----------------------

/// 1 when the host wants the game's view of the field now ([`duo_host_note_view`]): the engine
/// waits for this turn's choices and hasn't had a view for it.
///
/// # Safety
/// `host` came from [`duo_host_new`] (or `_new_remote`) and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_wants_view(host: *const DuoHost) -> c_int {
    // SAFETY: the caller's promise.
    match unsafe { host.as_ref() } {
        Some(h) => c_int::from(h.host.wants_view()),
        None => 0,
    }
}

/// The game's view of the field for the battle record: `count` entries of 5 numbers each
/// (client, place, species, HP, max HP), read from the clients' PokeCon parties.
///
/// # Safety
/// `host` came from [`duo_host_new`] and isn't freed; `entries` points at `5 × count` numbers
/// (or is null when `count` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_host_note_view(host: *mut DuoHost, entries: *const u32, count: usize) {
    // SAFETY: the caller's promise.
    let Some(h) = (unsafe { host.as_mut() }) else { return };
    let list: Vec<[u32; 5]> = if entries.is_null() || count == 0 {
        Vec::new()
    } else {
        // SAFETY: the caller promises 5 × count readable numbers.
        let flat = unsafe { std::slice::from_raw_parts(entries, count.min(64) * 5) };
        // Rust note: `as_chunks::<5>()` views the slice as `[u32; 5]` arrays (plus a leftover
        // tail, `.1`, empty here); `to_vec` copies them into our own list.
        flat.as_chunks::<5>().0.to_vec()
    };
    h.host.note_view(&list);
}

/// Every battle the recorder keeps (the last few finished ones, then the running ones) as a JSON
/// array (each a record: setup, seed, choices, log, meta; or a guest's received pieces). Free
/// with [`duo_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn duo_records_json() -> *mut c_char {
    to_c(serde_json::Value::Array(duo_engine_host::recorder::all()).to_string())
}

/// Writes every kept battle into the folder `dir` as `battle-1.json` … (oldest first). Returns
/// how many were written, or -1 ([`duo_last_error`]).
///
/// # Safety
/// `dir` is a NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_records_save(dir: *const c_char) -> c_int {
    // SAFETY: the caller's promise.
    let Some(dir) = (unsafe { arg(dir, "dir") }) else { return -1 };
    match duo_engine_host::recorder::save(std::path::Path::new(dir)) {
        Ok(files) => c_int::try_from(files.len()).unwrap_or(c_int::MAX),
        Err(e) => {
            set_error(format!("{e:#}"));
            -1
        }
    }
}
