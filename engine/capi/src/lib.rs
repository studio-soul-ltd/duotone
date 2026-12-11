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
//! A game battle is the other half: the Battle link (`duo_link_*`, src/link.rs), which the app
//! hands Game memory, the time and the co-op messages once a frame (docs/BATTLE_ENGINE.md "The
//! Battle link (Refactor 5)"). Until Refactor 5 this file had 57 functions for it (`duo_host_*`,
//! `duo_guest_*`: the C++ copied bytes in and carried a request struct out).
//!
//! Errors: a function that fails returns null (or -1) and keeps a message that
//! `duo_last_error()` returns until the next call fails.

use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int};
use std::ptr;

use duo_engine::{Battle, Engine, Setup};
use duo_engine_host::HostData;

// The on-device files (duo_ondevice_*: the first-start screen; docs/ON_DEVICE_FILES.md).
pub mod ondevice;
pub use ondevice::*;
// The game data reader (duo_reader_* / duo_data_*: the screens' Pokémon and names;
// docs/GAME_DATA_READER.md).
pub mod reader;
pub use reader::*;
// What the scene handles (duo_opening_*, duo_island_*) share: loading on a thread, the ROM's
// bytes, the app's GL functions.
mod worker;
pub use worker::DuoGlLoader;
// The opening scene (duo_opening_*: a timeline drawn over the town read from the ROM's bytes;
// docs/OPENING_SCENE_PLAN.md, docs/MAP_STUDIO.md "The flyview crate").
pub mod opening;
pub use opening::*;
// The EV ceiling for the app's stat training (duo_ev_*: the host's badge-paced number and the
// shared 252 / 510 rule; docs/POCKET_DIMENSION.md "Built: the EV ceiling").
pub mod evs;
pub use evs::*;
// The Pocket Dimension's island (duo_island_*: the island drawn from the game's own models and
// the Pokémon's battle pictures read from the ROM's bytes; docs/POCKET_DIMENSION.md).
pub mod island;
pub use island::*;
// A battle on the engine as the app holds it (duo_link_*: one game's whole Battle link;
// docs/BATTLE_ENGINE.md "The Battle link (Refactor 5)").
pub mod link;
pub use link::*;

// Rust note: `extern crate` names a dependency we never call from Rust. It makes sure the co-op
// client's `#[no_mangle]` C functions end up in this library for melonDS (see Cargo.toml).
extern crate coop_client;

/// The engine as C sees it: an opaque pointer (C never looks inside). It also keeps the
/// host's look-up tables (made once, at load), which every hosted battle shares.
pub struct DuoEngine {
    pub(crate) engine: Engine,
    pub(crate) host_data: HostData,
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
pub(crate) unsafe fn arg<'a>(s: *const c_char, what: &str) -> Option<&'a str> {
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
pub(crate) fn to_c(text: String) -> *mut c_char {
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

// --- facts that need no battle ----------------------------------------------------------------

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

// --- Engine 11: battle logs and replays (docs/BATTLE_ENGINE.md "Engine 11") ----------------------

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
