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
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

// The on-device files (duo_ondevice_*: the first-start screen; docs/ON_DEVICE_FILES.md).
pub mod ondevice;
pub use ondevice::*;
// The game data reader (duo_reader_* / duo_data_*: the screens' Pokémon and names;
// docs/GAME_DATA_READER.md).
pub mod reader;
pub use reader::*;
// What the scene handles (duo_opening_*, duo_island_*, duo_room_*) share: loading on a thread, the ROM's
// bytes, the app's GL functions.
mod wardrobe;
mod worker;
pub use worker::DuoGlLoader;
// The opening scene (duo_opening_*: a timeline drawn over the town read from the ROM's bytes;
// docs/OPENING_SCENE_PLAN.md, docs/MAP_STUDIO.md "The flyview crate").
pub mod opening;
pub use opening::*;
// The view out of a gate's open end (duo_outlook_*: the place its door leads to, one picture;
// docs/WORLD_EFFECTS.md "Light in rooms").
pub mod outlook;
pub use outlook::*;
// The EV ceiling for the app's stat training (duo_ev_*: the host's badge-paced number and the
// shared 252 / 510 rule; docs/POCKET_DIMENSION.md "Built: the EV ceiling").
pub mod evs;
pub use evs::*;
// The currency items' rules (duo_currency_*: may an item be used on a party Pokémon, and what it
// becomes; docs/CURRENCY_ITEMS.md).
pub mod currency;
pub use currency::*;
// The candies (duo_candy_*: how many EVs an item gives a party Pokémon, or why none;
// docs/ITEMS.md "The candies").
pub mod candies;
pub use candies::*;
// The EXP candies (duo_exp_candy*: the EXP an item gives a party Pokémon and the level it reaches,
// or why none; docs/ITEMS.md "The EXP candies").
pub mod exp_candies;
pub use exp_candies::*;
// The Pocket Dimension's island (duo_island_*: the island drawn from the game's own models and
// the Pokémon's battle pictures read from the ROM's bytes; docs/POCKET_DIMENSION.md).
pub mod island;
pub use island::*;
// The dressing room (duo_room_*: the room a Pokémon is dressed in, drawn from the game's own models
// read from the ROM's bytes; docs/DRESS_UP.md "The room").
pub mod room;
pub use room::*;
// A place of the game behind a page (duo_place_*: a zone with its people, seen by a camera the app
// moves; docs/EMULATOR_BATTLE_UI.md "The place behind the team preview").
pub mod place;
pub use place::*;
// A battle place (duo_battle_place_*: a piece of a town enlarged round a battle, drawn with the
// battle's camera; docs/BATTLE_PLACES.md).
pub mod battle_place;
pub use battle_place::*;
// The cart's ROM bytes lent to loaders on other threads (duo_rom_lease_*: ended before the cart
// goes, waiting for any reader; docs/POCKET_DIMENSION.md "Built: the island screen").
pub mod rom_lease;
pub use rom_lease::*;
// The Pocket Dimension's store file beside each save (duo_pocket_*: open, write at each game
// save, import, the save's files; docs/POCKET_DIMENSION.md "Built: the store's own file").
pub mod pocket;
// The Pocket link: the game's IRONPOCK mailbox answered once a frame (deposits into the store,
// the save handshake; duo_pocket_frame; docs/POCKET_DIMENSION.md "Built: the game side").
pub mod pocket_link;
// The player's limits for the island's rules (badges, the level cap: the game publishes them in
// IRONPOCK; docs/POCKET_DIMENSION.md "Plan: piece 5").
pub mod pocket_limits;
pub use pocket::*;
// The PC page's store (duo_pocket_view / duo_pocket_pc: what each Place holds, and the changes the
// page makes; docs/POCKET_DIMENSION.md "Built: the Store's page").
pub mod pocket_pc;

pub use pocket_pc::*;
// The island's land and clock for the app: duo_pocket_clock, duo_pocket_obstacle (Pocket piece
// 4c-1).
pub mod pocket_land;
pub use pocket_land::*;
// The island's factory for the app: duo_pocket_factory (Pocket piece 4c-2).
pub mod pocket_factory;
pub use pocket_factory::*;
// The island's stations for the app: duo_pocket_stations (the farm, the bench, the stat machines,
// the crops, recipes and upgrades, the keeper; docs/POCKET_DIMENSION.md "Built: the stations").
pub mod pocket_stations;
pub use pocket_stations::*;
// The "While you were away" card: duo_pocket_away, duo_pocket_away_seen (Pocket 4c-3b branch 3).
pub mod pocket_away;
pub use pocket_away::*;
// Things as the island's cards say them (4c-3b: materials, items, groups).
pub mod pocket_things;
// Who fits a task: the cards' best eight, Recommend, whether the heads-up is due
// (duo_pocket_recommend, duo_pocket_fit_tip; the fit piece).
pub mod pocket_fit;
pub use pocket_fit::*;
// A record of our save block in a .sav's bytes (duo_save_record: the save screen's new-game
// settings; the app's one reader of the block, pocket-keep's SaveBlock; docs/SAVE_BLOCK.md).
pub mod save_block;
pub use save_block::*;
// A battle on the engine as the app holds it (duo_link_*: one game's whole Battle link;
// docs/BATTLE_ENGINE.md "The Battle link (Refactor 5)").
pub mod link;
pub use link::*;
// A dungeon run's effects (duo_run_*: the draw, the card's words; docs/DUNGEON_REVAMP.md).
pub mod runs;
pub use runs::*;
// The gates' live lines (duo_boards_*: what the feed says is on now, as the game's mailbox keeps it; docs/GATE_BOARDS.md).
pub mod boards;
pub use boards::*;
// Gifts from the account service (duo_gifts_*: the next step, and the order the game carries out; docs/GIFTS_PLAN.md).
pub mod gifts;
pub use gifts::*;
// The daily Rifts (duo_rift_*: the day's Rift for the player the game asks for; docs/RIFTS_PLAN.md).
pub mod rift;
pub use rift::*;
// The follower Pokémon's finds (duo_follower_*: when it runs off and what it leads to; docs/FOLLOWERS_PLAN.md).
pub mod follower;
pub use follower::*;
// The outfit props of a dungeon's run (duo_run_props; docs/DRESS_UP_PLAN.md).
pub mod prop_finds;
pub use prop_finds::*;
// The game's screen parts and fonts for the app's own menus (duo_screen_art_*; docs/UI_LOOK_BUILD.md).
pub mod screen_art;
pub use screen_art::*;
// What kind each item is, for the Bag's and the Shop's filters (duo_item_kind; docs/ITEMS.md "The kinds").
pub mod item_kinds;
pub use item_kinds::*;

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

// --- the party tier (docs/PARTY_TIER.md) --------------------------------------------------------

/// `count` party records (0-6, 220 bytes each, one after another) at `records`; `None` for bad
/// arguments (null with a count above 0, a count below 0 or above 6).
///
/// # Safety
/// `records` points to `count * 220` bytes, readable for as long as the result is used (it may be
/// null when `count` is 0).
pub(crate) unsafe fn party_records<'a>(records: *const u8, count: c_int) -> Option<&'a [[u8; PARTY_SIZE]]> {
    let n = usize::try_from(count).ok()?;
    if n > 6 || (records.is_null() && n > 0) {
        return None;
    }
    if n == 0 {
        return Some(&[]);
    }
    // SAFETY: the caller promises `records` points to `count * 220` readable bytes, and it
    // isn't null here (checked above).
    let bytes = unsafe { std::slice::from_raw_parts(records, n * PARTY_SIZE) };
    // Rust note: `as_chunks` cuts the bytes into arrays of one record each (`.0`: the whole ones).
    Some(bytes.as_chunks::<PARTY_SIZE>().0)
}

/// The rule's view of `count` party records at `records` (see [`duo_party_tier`]); `None` for bad
/// arguments.
///
/// # Safety
/// As [`duo_party_tier`].
unsafe fn tier_members(records: *const u8, count: c_int) -> Option<Vec<duo_engine::party_tier::Member>> {
    // SAFETY: the caller's promises, passed on.
    let records = unsafe { party_records(records, count) }?;
    Some(
        records
            .iter()
            .map(|r| PartyBytes::decode(r).map_or_else(|_| Default::default(), |p| p.tier_member()))
            .collect(),
    )
}

/// The party tier of `count` party Pokémon records (each 220 bytes as in RAM, encrypted or in the
/// game's fast mode; one after another at `records`), with a co-op partner's tier `partner` (0
/// none … 4 Legendary; above 4 none) and the new-game setting `affixes_off` (not 0: always none):
/// 0 none … 4 Legendary (`duo_engine::party_tier::party_tier`, the rule the game's
/// src/code/include/party_tier.h also runs). A record that doesn't decode (an empty slot) counts
/// as plain. -1: `records` is null with a count above 0, or the count is below 0 or above 6.
///
/// # Safety
/// `records` points to `count * 220` readable bytes (it may be null when `count` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_party_tier(
    records: *const u8,
    count: c_int,
    partner: c_int,
    affixes_off: c_int,
) -> c_int {
    use duo_engine::party_tier::{self, Tier};
    // SAFETY: the caller's promises, passed on.
    let Some(members) = (unsafe { tier_members(records, count) }) else { return -1 };
    let partner = Tier::from_game(u32::try_from(partner).unwrap_or(0));
    party_tier::party_tier(&members, partner, affixes_off != 0) as c_int
}

/// The party tier with the count to the next (`duo_engine::party_tier::progress`), for the
/// screens: the same arguments as [`duo_party_tier`], JSON
/// `{"tier": "gifted", "tier_word": "Gifted", "tier_index": 2, "own": "gifted", "partner":
/// "none", "next": "champion", "next_word": "Champion", "own_index": 2, "partner_index": 0,
/// "next_index": 3, "reach": 1, "min_count": 6, "affixes_off": false}` (the `_index` keys are the
/// tiers' numbers, 0 none … 4 Legendary; `next` / `next_word` / `next_index` null at Legendary or
/// with affixes off; `reach` = how many of the party's own reach `next`). The screens only show it: they never count a party themselves. Null for bad
/// arguments. Free with [`duo_string_free`].
///
/// # Safety
/// As [`duo_party_tier`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_party_tier_json(
    records: *const u8,
    count: c_int,
    partner: c_int,
    affixes_off: c_int,
) -> *mut c_char {
    use duo_engine::party_tier::{self, Tier};
    // SAFETY: the caller's promises, passed on.
    let Some(members) = (unsafe { tier_members(records, count) }) else { return ptr::null_mut() };
    let partner = Tier::from_game(u32::try_from(partner).unwrap_or(0));
    to_c(party_tier::progress(&members, partner, affixes_off != 0).to_json().to_string())
}

/// The story variable the co-op partner's party tier is kept in (PartnerTier,
/// `duo_engine::party_tier::PARTNER_TIER_VAR`; src/events_vars.json): the screens read it from
/// the event work, as the game's `PartyTier` does, so they count the tier the game uses.
#[unsafe(no_mangle)]
pub extern "C" fn duo_partner_tier_var() -> c_int {
    c_int::from(duo_engine::party_tier::PARTNER_TIER_VAR)
}

/// The level a wild Pokémon written at `level` (an encounter file's slot) comes at in `zone` for a
/// party of tier `tier` (0 none … 4 Legendary; above 4 none): a dungeon's level rule at that tier,
/// anywhere else as written (`duo_engine_host::dungeons::level_at`). The route Pokédex asks it for
/// its cards' levels instead of adding the step itself. -1 for a zone or level out of range.
#[unsafe(no_mangle)]
pub extern "C" fn duo_wild_level(zone: c_int, tier: c_int, level: c_int) -> c_int {
    let (Ok(zone), Ok(level)) = (u16::try_from(zone), u8::try_from(level)) else { return -1 };
    let tier = duo_engine::party_tier::Tier::from_game(u32::try_from(tier).unwrap_or(0));
    c_int::from(duo_engine_host::dungeons::level_at(zone, tier, level))
}

/// The party's strongest as strong wild Pokémon measure it (`duo_engine_host::dungeons::
/// strongest_level`): the highest level of `party`'s `count` Pokémon (as [`duo_reader_party`] gives
/// them; Eggs and empty slots don't count), at most the level cap `cap` (1-100, 100 = none). 0:
/// nobody to measure, or bad arguments (a cap not known yet among them).
///
/// # Safety
/// `party` points at `count` DuoMons (it may be null when `count` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_party_strongest(
    party: *const reader::DuoMon,
    count: c_int,
    cap: c_int,
) -> c_int {
    let (Ok(count), Ok(cap @ 1..=100)) = (usize::try_from(count), u8::try_from(cap)) else { return 0 };
    if party.is_null() || count == 0 {
        return 0;
    }
    // SAFETY: the caller's promise; not null (checked above).
    let party = unsafe { std::slice::from_raw_parts(party, count) };
    let members = party.iter().filter(|m| m.species != 0).map(|m| (m.level, m.egg != 0));
    c_int::from(duo_engine_host::dungeons::strongest_level(members, cap))
}

/// The levels a dungeon's wild Pokémon come at for one party ([`duo_wild_levels`]): lowest and
/// highest of its ordinary ones and of its strong ones (`strong` 0, 0: no party to measure).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoWildLevels {
    pub ordinary: [u8; 2],
    pub strong: [u8; 2],
}

/// The levels the wild Pokémon of the dungeon at `zone` come at for a party of tier `tier` whose
/// strongest is `strongest` ([`duo_party_strongest`]), from the lowest and highest its encounter
/// file writes: `ground` its grass / cave floor, `patches` its shaking grass / dust clouds, `others`
/// its kinds that are never strong (surf, fishing), null = none for the last two
/// (`duo_engine_host::dungeons::wild_levels`, the reached tier-only species counted in). 1 = `out`
/// written, 0 = not a dungeon, or bad arguments.
///
/// # Safety
/// `ground` points at 2 bytes, `patches` and `others` at 2 bytes or null, `out` at a writable DuoWildLevels.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_wild_levels(
    zone: c_int,
    tier: c_int,
    strongest: c_int,
    ground: *const [u8; 2],
    patches: *const [u8; 2],
    others: *const [u8; 2],
    out: *mut DuoWildLevels,
) -> c_int {
    let (Ok(zone), Ok(strongest)) = (u16::try_from(zone), u8::try_from(strongest)) else { return 0 };
    // SAFETY: the caller's promises (null = None).
    let (ground, patches, others, out) =
        unsafe { (ground.as_ref(), patches.as_ref(), others.as_ref(), out.as_mut()) };
    let (Some(&ground), Some(out)) = (ground, out) else { return 0 };
    let tier = duo_engine::party_tier::Tier::from_game(u32::try_from(tier).unwrap_or(0));
    let written = duo_engine_host::dungeons::WrittenLevels {
        ground: ground.into(),
        patches: patches.map(|&p| p.into()),
        others: others.map(|&o| o.into()),
    };
    let Some(levels) = duo_engine_host::dungeons::wild_levels(zone, tier, strongest, written) else {
        return 0;
    };
    *out =
        DuoWildLevels { ordinary: levels.ordinary.into(), strong: levels.strong.map_or([0, 0], Into::into) };
    1
}

/// What the screens show of the wild Pokémon at `zone` for a party of tier `tier` (0 none … 4
/// Legendary; above 4 none), as JSON (`duo_engine_host::dungeons::wild_info_json`: the tier, the
/// odds row of a route or a dungeon, the tier finds and tier-only species with whether the tier
/// reaches each and their levels at the tier; a dungeon adds its strong odds and chance, its
/// strong step, name, habitat).
/// `file`: the place's encounter file (a route's tier lists are kept by it; -1 = not known; a
/// dungeon's come by its zone). Every zone answers. Null for a zone below 0 or above 0xFFFF.
/// Free with [`duo_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn duo_wild_info(zone: c_int, file: c_int, tier: c_int) -> *mut c_char {
    let Ok(zone) = u16::try_from(zone) else { return ptr::null_mut() };
    let file = u16::try_from(file).ok();
    let tier = duo_engine::party_tier::Tier::from_game(u32::try_from(tier).unwrap_or(0));
    to_c(duo_engine_host::dungeons::wild_info_json(zone, file, tier))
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
