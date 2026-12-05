//! # The C API: how melonDS (C++) calls this Rust code
//!
//! C and C++ can't use Rust types like `String` or `Vec` directly, but every language can call
//! plain C functions with plain C data (numbers, pointers, fixed-size structs). So we offer a
//! small set of those, declared for C/C++ in `include/coop.h`:
//!
//! ```c
//! CoopClient* c = coop_connect("192.168.1.20:7777", "Nate", err, sizeof err);
//! coop_send_state(c, &my_state);
//! for (int i = 0; i < coop_peer_count(c); i++) { CoopPeer p; if (coop_peer(c, i, &p)) ... }
//! coop_disconnect(c);
//! ```
//!
//! ## The rules at the border
//!
//! - **`#[no_mangle] pub unsafe extern "C" fn`**: `extern "C"` uses the C calling convention, and
//!   `#[no_mangle]` keeps the function's name exactly as written (Rust normally decorates names),
//!   so the C++ linker can find `coop_connect`.
//! - **`#[repr(C)]` structs** are laid out field by field like a C struct, so both sides agree
//!   where each field is. The header must list the same fields in the same order.
//! - **Ownership across the border**: `coop_connect` puts the `Client` in a `Box` (heap memory)
//!   and gives C a raw pointer to it with `Box::into_raw`; Rust stops tracking it. Only
//!   `coop_disconnect` turns that pointer back into a `Box` (`Box::from_raw`), which Rust then
//!   frees (running `Client`'s `Drop`, which hangs up). Every `coop_connect` must be matched by
//!   exactly one `coop_disconnect`.
//! - **`unsafe`**: dereferencing a raw pointer from C is `unsafe` because the compiler can't
//!   check it points to something valid. So every function here is an `unsafe fn`: whoever calls
//!   it (C++, or Rust in our tests) promises the pointers follow the rules in its `# Safety`
//!   section, and inside, each `unsafe` block says which of those promises it relies on
//!   (`SAFETY:`). (Clippy, Rust's linter, insists on this: a safe-looking public function that
//!   reads a raw pointer would let safe Rust code cause memory errors.)
//! - **No panics across the border**: a Rust panic unwinding into C++ is undefined behaviour.
//!   Our functions don't panic on bad input (null pointers return failure) and the lock
//!   `unwrap`s only fail after another panic.

use crate::lan::{self, Finder, Host};
use crate::{Client, Peer};
use coop_protocol::{
    BattleAsk, BattleChoice, BattleKind, BattleMon, BattleMove, Facing, Gait, PlayerState, Roller,
    RoomSettings, LAN_PORT, MAX_FIELD, MAX_MOVES, MAX_PARTY, PARTY_POKEMON_BYTES,
};
use std::ffi::{c_char, c_int, CStr};
use std::ptr;

/// A player's state as C sees it (see `PlayerState` for what each field means).
/// Same fields, same order, same types as `CoopState` in include/coop.h.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CoopState {
    pub zone: u16,
    pub x: u16,
    pub z: u16,
    /// the overworld model to draw (the player character's FieldActor ModelID)
    pub model: u16,
    pub height: i32,
    /// 0 up, 1 down, 2 left, 3 right (the game's numbers)
    pub facing: u8,
    /// 0 standing, 1 walking, 2 running
    pub gait: u8,
}

/// Another player, as C sees them (`CoopPeer` in include/coop.h).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CoopPeer {
    pub id: u8,
    /// 1 when `state` holds their latest state, 0 before their first one arrives
    pub has_state: u8,
    pub state: CoopState,
    /// UTF-8, NUL-terminated, cut to fit
    pub name: [c_char; 32],
}

// Rust note: `From` is the standard trait for converting one type into another. Implementing
// it lets us write `CoopState::from(&state)` or `state.into()`.
impl From<&PlayerState> for CoopState {
    fn from(s: &PlayerState) -> Self {
        CoopState {
            zone: s.zone,
            x: s.x,
            z: s.z,
            model: s.model,
            height: s.height,
            facing: s.facing as u8,
            gait: s.gait as u8,
        }
    }
}

impl CoopState {
    fn to_player_state(self) -> PlayerState {
        PlayerState {
            zone: self.zone,
            x: self.x,
            z: self.z,
            height: self.height,
            facing: Facing::from_game(self.facing).unwrap_or(Facing::Down),
            gait: Gait::from_game(self.gait),
            model: self.model,
        }
    }
}

/// A Pokemon on the battle field (`BattleMon`; `CoopBattleMon` in include/coop.h).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CoopBattleMon {
    pub species: u16,
    pub hp: u16,
    pub max_hp: u16,
    pub pos: u8,
    pub level: u8,
    pub status: u8,
    /// 1 on the other side
    pub foe: u8,
}

/// A move (`BattleMove`; `CoopBattleMove` in include/coop.h).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CoopBattleMove {
    pub id: u16,
    pub pp: u8,
    pub max_pp: u8,
    pub usable: u8,
}

/// A battle question (`BattleAsk`; `CoopBattleAsk` in include/coop.h). The lists are fixed
/// arrays with a count, since C has no `Vec`: only the first `move_count` / `field_count` are
/// used.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CoopBattleAsk {
    pub ask: u32,
    pub user: CoopBattleMon,
    pub move_count: u8,
    pub field_count: u8,
    pub moves: [CoopBattleMove; MAX_MOVES],
    pub field: [CoopBattleMon; MAX_FIELD],
}

/// A battle answer (`BattleChoice`; `CoopBattleChoice` in include/coop.h).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CoopBattleChoice {
    pub ask: u32,
    pub slot: u8,
    pub target: u8,
}

impl From<&BattleMon> for CoopBattleMon {
    fn from(m: &BattleMon) -> Self {
        CoopBattleMon {
            species: m.species,
            hp: m.hp,
            max_hp: m.max_hp,
            pos: m.pos,
            level: m.level,
            status: m.status,
            foe: m.foe as u8,
        }
    }
}

impl CoopBattleMon {
    fn to_battle_mon(self) -> BattleMon {
        BattleMon {
            pos: self.pos,
            species: self.species,
            level: self.level,
            hp: self.hp,
            max_hp: self.max_hp,
            status: self.status,
            foe: self.foe != 0,
        }
    }
}

impl From<&BattleAsk> for CoopBattleAsk {
    fn from(a: &BattleAsk) -> Self {
        let mut c = CoopBattleAsk { ask: a.ask, user: CoopBattleMon::from(&a.user), ..Default::default() };
        // Rust note: `zip` walks two lists side by side and stops at the shorter one, so at most
        // 4 moves are copied however many the message had.
        for (slot, m) in c.moves.iter_mut().zip(&a.moves) {
            *slot = CoopBattleMove { id: m.id, pp: m.pp, max_pp: m.max_pp, usable: m.usable as u8 };
        }
        for (slot, m) in c.field.iter_mut().zip(&a.field) {
            *slot = CoopBattleMon::from(m);
        }
        c.move_count = a.moves.len().min(MAX_MOVES) as u8;
        c.field_count = a.field.len().min(MAX_FIELD) as u8;
        c
    }
}

impl CoopBattleAsk {
    fn to_battle_ask(self) -> BattleAsk {
        // Rust note: `[..n]` is a slice of the first n elements; `iter().map(..).collect()`
        // turns them into a Vec.
        let moves = self.moves[..(self.move_count as usize).min(MAX_MOVES)]
            .iter()
            .map(|m| BattleMove { id: m.id, pp: m.pp, max_pp: m.max_pp, usable: m.usable != 0 })
            .collect();
        let field = self.field[..(self.field_count as usize).min(MAX_FIELD)]
            .iter()
            .map(|m| m.to_battle_mon())
            .collect();
        BattleAsk { ask: self.ask, user: self.user.to_battle_mon(), moves, field }
    }
}

/// Copies `text` into a C buffer of `cap` bytes, NUL-terminated, cutting it to fit.
///
/// SAFETY: `buf` must be null or point to `cap` writable bytes.
unsafe fn copy_c_string(text: &str, buf: *mut c_char, cap: usize) {
    if buf.is_null() || cap == 0 {
        return;
    }
    // cut at a character boundary so we never leave half a UTF-8 character
    let mut n = text.len().min(cap - 1);
    while !text.is_char_boundary(n) {
        n -= 1;
    }
    ptr::copy_nonoverlapping(text.as_ptr() as *const c_char, buf, n);
    *buf.add(n) = 0;
}

/// Reads a C string argument; `None` for a null pointer or text that isn't UTF-8.
///
/// SAFETY: `s` must be null or point to a NUL-terminated string.
unsafe fn read_c_string<'a>(s: *const c_char) -> Option<&'a str> {
    if s.is_null() {
        return None;
    }
    CStr::from_ptr(s).to_str().ok()
}

/// Connects to the relay: with `room` NULL or empty it creates a room (see `Client::connect`),
/// else it joins the room with that code (`Client::join`). Blocks up to 5 seconds, so call it
/// from a background thread, not the emulator's frame loop. Returns NULL on failure, with the
/// reason in `error` (if not NULL, `error_cap` bytes).
///
/// # Safety
/// `address`, `name` and `room` must each be NULL or a NUL-terminated string; `error` must be
/// NULL or point to `error_cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_connect(
    address: *const c_char,
    name: *const c_char,
    room: *const c_char,
    error: *mut c_char,
    error_cap: usize,
) -> *mut Client {
    // SAFETY: the header documents all three as NUL-terminated strings (or NULL).
    let (address, name, room) = unsafe { (read_c_string(address), read_c_string(name), read_c_string(room)) };
    let result = match (address, name, room) {
        (Some(a), Some(n), None | Some("")) => Client::connect(a, n),
        (Some(a), Some(n), Some(code)) => Client::join(a, n, code),
        _ => {
            Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "address and name must be UTF-8 text"))
        }
    };
    match result {
        Ok(client) => Box::into_raw(Box::new(client)),
        Err(e) => {
            // SAFETY: documented as NULL or `error_cap` writable bytes.
            unsafe { copy_c_string(&e.to_string(), error, error_cap) };
            ptr::null_mut()
        }
    }
}

/// Sends our state. Returns 1 if it was sent, 0 if not (no client, or the connection is gone).
///
/// # Safety
/// `client` must be NULL or a client from `coop_connect` not yet disconnected; `state` must be
/// NULL or point to a `CoopState`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_state(client: *const Client, state: *const CoopState) -> c_int {
    // SAFETY: `client` comes from coop_connect and hasn't been disconnected; `state` points to a
    // CoopState. `as_ref` turns a null pointer into None.
    let (Some(client), Some(state)) = (unsafe { client.as_ref() }, unsafe { state.as_ref() }) else {
        return 0;
    };
    client.send_state(&state.to_player_state()).is_ok() as c_int
}

/// 1 while connected, 0 once the connection has dropped (then coop_disconnect it).
///
/// # Safety
/// `client` must be NULL or a client from `coop_connect` not yet disconnected.
#[no_mangle]
pub unsafe extern "C" fn coop_is_connected(client: *const Client) -> c_int {
    // SAFETY: as for coop_send_state.
    unsafe { client.as_ref() }.is_some_and(|c| c.is_connected()) as c_int
}

/// Our player number (0 for no client).
///
/// # Safety
/// `client` must be NULL or a client from `coop_connect` not yet disconnected.
#[no_mangle]
pub unsafe extern "C" fn coop_player_id(client: *const Client) -> c_int {
    // SAFETY: as for coop_send_state.
    unsafe { client.as_ref() }.map_or(0, |c| c.player_id() as c_int)
}

/// How many other players are in the game.
///
/// # Safety
/// `client` must be NULL or a client from `coop_connect` not yet disconnected.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_count(client: *const Client) -> c_int {
    // SAFETY: as for coop_send_state.
    unsafe { client.as_ref() }.map_or(0, |c| c.peers().len() as c_int)
}

/// Copies other player number `index` (0 .. coop_peer_count - 1) into `out`. Returns 1, or 0 if
/// there's no such player (they may have just left).
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to a writable `CoopPeer`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer(client: *const Client, index: c_int, out: *mut CoopPeer) -> c_int {
    // SAFETY: as for coop_send_state; `out` points to a writable CoopPeer.
    let (Some(client), Some(out)) = (unsafe { client.as_ref() }, unsafe { out.as_mut() }) else {
        return 0;
    };
    let peers: Vec<Peer> = client.peers();
    let Some(peer) = usize::try_from(index).ok().and_then(|i| peers.get(i)) else {
        return 0;
    };
    let mut c = CoopPeer {
        id: peer.id,
        has_state: peer.state.is_some() as u8,
        state: peer.state.as_ref().map(CoopState::from).unwrap_or_default(),
        name: [0; 32],
    };
    // SAFETY: `c.name` is our own 32-byte array.
    unsafe { copy_c_string(&peer.name, c.name.as_mut_ptr(), c.name.len()) };
    *out = c;
    1
}

/// Sends a short text (UTF-8, NUL-terminated) to the other players. Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `text` must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn coop_send_chat(client: *const Client, text: *const c_char) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(text)) = (unsafe { client.as_ref() }, unsafe { read_c_string(text) }) else {
        return 0;
    };
    client.send_chat(text).is_ok() as c_int
}

/// Takes the oldest chat that hasn't been read yet: the sender's number into `from`, their
/// name into `name` and the text into `text` (each NUL-terminated, cut to fit). Returns 1, or 0
/// when there are none.
///
/// # Safety
/// `client` as for `coop_send_state`; `from` must be NULL or point to a writable byte; `name` /
/// `text` must be NULL or point to `name_cap` / `text_cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_next_chat(
    client: *const Client,
    from: *mut u8,
    name: *mut c_char,
    name_cap: usize,
    text: *mut c_char,
    text_cap: usize,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let mut waiting = client.shared.lock().unwrap();
    let Some(chat) = waiting.chats.pop_front() else {
        return 0;
    };
    drop(waiting); // let the network thread add more while we copy
                   // SAFETY: as documented above.
    unsafe {
        if let Some(f) = from.as_mut() {
            *f = chat.from;
        }
        copy_c_string(&chat.name, name, name_cap);
        copy_c_string(&chat.text, text, text_cap);
    }
    1
}

/// Sends our party: `count` Pokemon (at most 6), 220 bytes each, one after another in `data`.
/// Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `data` must be NULL or point to `count * 220` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_send_party(client: *const Client, data: *const u8, count: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let count = count.clamp(0, MAX_PARTY as c_int) as usize;
    if data.is_null() && count > 0 {
        return 0;
    }
    // SAFETY: `data` points to `count * 220` bytes (documented); with count 0 we read nothing.
    let bytes: &[u8] = if count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(data, count * PARTY_POKEMON_BYTES) }
    };
    // Rust note: `chunks(220)` splits the bytes into one slice per Pokemon; `to_vec` copies each.
    let pokemon: Vec<Vec<u8>> = bytes.chunks(PARTY_POKEMON_BYTES).map(|c| c.to_vec()).collect();
    client.send_party(&pokemon).is_ok() as c_int
}

/// Copies other player number `index`'s party into `out` (220 bytes per Pokemon, one after
/// another, at most `cap` bytes) and returns how many Pokemon it copied (0 if none yet).
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_party(
    client: *const Client,
    index: c_int,
    out: *mut u8,
    cap: usize,
) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), false) = (unsafe { client.as_ref() }, out.is_null()) else {
        return 0;
    };
    let peers = client.peers();
    let Some(peer) = usize::try_from(index).ok().and_then(|i| peers.get(i)) else {
        return 0;
    };
    let mut copied = 0;
    for p in peer.party.iter().take(cap / PARTY_POKEMON_BYTES) {
        // SAFETY: `copied * 220 + 220 <= cap` (we take at most cap / 220 Pokemon), within `out`.
        unsafe {
            ptr::copy_nonoverlapping(p.as_ptr(), out.add(copied * PARTY_POKEMON_BYTES), PARTY_POKEMON_BYTES)
        };
        copied += 1;
    }
    copied as c_int
}

/// The room's settings as C sees them (see `RoomSettings`): each 0 or 1, `wild_roller` 0 host,
/// 1 partner, 2 either. Same fields as `CoopSettings` in include/coop.h.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CoopSettings {
    pub wild_together: u8,
    pub wild_roller: u8,
    pub trainers_together: u8,
    pub fast_forward: u8,
}

/// Tells the other player we can't join their battle together number `battle`. 1 if sent.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_battle_decline(client: *const Client, battle: u32) -> c_int {
    // SAFETY: as documented above.
    unsafe { client.as_ref() }.is_some_and(|c| c.send_battle_decline(battle).is_ok()) as c_int
}

/// If the other player declined one of our battles together: its number into `battle`, 1.
/// Else 0 (each decline is returned once).
///
/// # Safety
/// `client` as for `coop_send_state`; `battle` must be NULL or point to a `uint32_t`.
#[no_mangle]
pub unsafe extern "C" fn coop_take_battle_decline(client: *const Client, battle: *mut u32) -> c_int {
    // SAFETY: as documented above.
    let Some(n) = (unsafe { client.as_ref() }).and_then(|c| c.take_battle_decline()) else {
        return 0;
    };
    // SAFETY: documented as NULL or a writable u32.
    if let Some(out) = unsafe { battle.as_mut() } {
        *out = n;
    }
    1
}

/// Copies the room's code into `out` (NUL-terminated, at most `cap` bytes). Returns 1, or 0 if
/// there's no client.
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_room_code(client: *const Client, out: *mut c_char, cap: usize) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    // SAFETY: documented as NULL or `cap` writable bytes.
    unsafe { copy_c_string(client.room(), out, cap) };
    1
}

/// 1 while our connection has dropped and we're getting our place back (protocol 14), else 0.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_is_reconnecting(client: *const Client) -> c_int {
    // SAFETY: as documented above.
    unsafe { client.as_ref() }.is_some_and(|c| c.is_reconnecting()) as c_int
}

/// How many other players are away (their connection dropped; they may come back). If `out` isn't
/// NULL, the first one's name is copied there (NUL-terminated, at most `cap` bytes).
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_away(client: *const Client, out: *mut c_char, cap: usize) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let away = client.away();
    if let Some(first) = away.first() {
        // SAFETY: documented as NULL or `cap` writable bytes.
        unsafe { copy_c_string(first, out, cap) };
    }
    away.len() as c_int
}

/// 1 if we created the room (we're its host), else 0.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_is_host(client: *const Client) -> c_int {
    // SAFETY: as documented above.
    unsafe { client.as_ref() }.is_some_and(|c| c.is_host()) as c_int
}

/// Copies the room's settings into `out`. Returns 1, or 0 if there's no client.
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to a `CoopSettings`.
#[no_mangle]
pub unsafe extern "C" fn coop_settings(client: *const Client, out: *mut CoopSettings) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(out)) = (unsafe { client.as_ref() }, unsafe { out.as_mut() }) else {
        return 0;
    };
    let s = client.settings();
    *out = CoopSettings {
        wild_together: s.wild_together as u8,
        wild_roller: s.wild_roller as u8,
        trainers_together: s.trainers_together as u8,
        fast_forward: s.fast_forward as u8,
    };
    1
}

/// Changes the room's settings (host only). Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `settings` must be NULL or point to a `CoopSettings`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_settings(client: *const Client, settings: *const CoopSettings) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(s)) = (unsafe { client.as_ref() }, unsafe { settings.as_ref() }) else {
        return 0;
    };
    let settings = RoomSettings {
        wild_together: s.wild_together != 0,
        wild_roller: Roller::from_game(s.wild_roller),
        trainers_together: s.trainers_together != 0,
        fast_forward: s.fast_forward != 0,
    };
    client.send_settings(settings).is_ok() as c_int
}

/// Copies why the room closed into `out` (NUL-terminated, at most `cap` bytes). Returns 1 if it
/// did close, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_closed_reason(client: *const Client, out: *mut c_char, cap: usize) -> c_int {
    // SAFETY: as documented above.
    let Some(reason) = (unsafe { client.as_ref() }).and_then(|c| c.closed_reason()) else {
        return 0;
    };
    // SAFETY: documented as NULL or `cap` writable bytes.
    unsafe { copy_c_string(&reason, out, cap) };
    1
}

/// Tells the others whether our game can join a battle together now (`busy` 1: it can't).
/// Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_busy(client: *const Client, busy: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    client.send_busy(busy != 0).is_ok() as c_int
}

/// 1 if other player number `index` said their game can't join a battle together now, else 0
/// (also when there's no such player).
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_busy(client: *const Client, index: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    // Rust note: `is_some_and` asks a question of the value inside an `Option` (false for None).
    let peers = client.peers();
    usize::try_from(index).ok().and_then(|i| peers.get(i)).is_some_and(|p| p.busy) as c_int
}

/// One player per dungeon (protocol 18; `Client::dungeon_frame`, docs/COOP.md "Dungeons: one
/// player at a time"), once a frame: `held` = the dungeon (zone) our game holds, 0 none; `inside`
/// 1 = we're in it; `ask_zone` / `ask_id` = what the game asks to go into now (0 = nothing).
/// Returns the answer: 0 wait, 1 go in, 2 refused (the other player is inside or got there
/// first), 3 no answer (try again). With no client: 1 for an ask, else 0.
///
/// # Safety
/// `client` as for `coop_send_state` (null is allowed).
#[no_mangle]
pub unsafe extern "C" fn coop_dungeon_frame(
    client: *const Client,
    held: u16,
    inside: c_int,
    ask_zone: u16,
    ask_id: u32,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return (ask_zone != 0) as c_int;
    };
    c_int::from(client.dungeon_frame(held, inside != 0, ask_zone, ask_id))
}

/// Moves the other players on to their next step if its turn has come (`Client::play_states`):
/// call it once per game frame, before reading them with `coop_peer`.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_play_states(client: *const Client) {
    // SAFETY: as documented above.
    if let Some(client) = unsafe { client.as_ref() } {
        client.play_states();
    }
}

/// The latest round trip to the relay and back in ms, or -1 if not known yet.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_rtt_ms(client: *const Client) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return -1;
    };
    // Rust note: `map_or(default, f)` gives `default` for None, else `f(value)`.
    client.rtt_ms().map_or(-1, |ms| ms.min(c_int::MAX as u32) as c_int)
}

/// How long (ms) other player number `index`'s steps are held back to smooth out the network,
/// or -1 if there's no such player or nothing has arrived from them yet.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_smoothing_ms(client: *const Client, index: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return -1;
    };
    let peers = client.peers();
    // Rust note: `and_then` chains steps that may each give None: the first None ends it.
    usize::try_from(index)
        .ok()
        .and_then(|i| peers.get(i))
        .and_then(|p| client.smoothing_ms(p.id))
        .map_or(-1, |ms| ms as c_int)
}

/// Sends a battle question to the other player. Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `ask` must be NULL or point to a `CoopBattleAsk`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_battle_ask(client: *const Client, ask: *const CoopBattleAsk) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(ask)) = (unsafe { client.as_ref() }, unsafe { ask.as_ref() }) else {
        return 0;
    };
    client.send_battle_ask(&ask.to_battle_ask()).is_ok() as c_int
}

/// Takes the battle question waiting for us into `out`. Returns 1, or 0 when there's none.
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to a writable `CoopBattleAsk`.
#[no_mangle]
pub unsafe extern "C" fn coop_take_battle_ask(client: *const Client, out: *mut CoopBattleAsk) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(out)) = (unsafe { client.as_ref() }, unsafe { out.as_mut() }) else {
        return 0;
    };
    match client.take_battle_ask() {
        Some(ask) => {
            *out = CoopBattleAsk::from(&ask);
            1
        }
        None => 0,
    }
}

/// Sends the answer to a battle question. Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `choice` must be NULL or point to a `CoopBattleChoice`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_battle_choice(
    client: *const Client,
    choice: *const CoopBattleChoice,
) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(c)) = (unsafe { client.as_ref() }, unsafe { choice.as_ref() }) else {
        return 0;
    };
    client.send_battle_choice(&BattleChoice { ask: c.ask, slot: c.slot, target: c.target }).is_ok() as c_int
}

/// Takes the battle answer waiting for us into `out`. Returns 1, or 0 when there's none.
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to a writable
/// `CoopBattleChoice`.
#[no_mangle]
pub unsafe extern "C" fn coop_take_battle_choice(client: *const Client, out: *mut CoopBattleChoice) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(out)) = (unsafe { client.as_ref() }, unsafe { out.as_mut() }) else {
        return 0;
    };
    // Rust note: `map_or(default, f)` gives `default` for None, else `f(value)`.
    client.take_battle_choice().map_or(0, |c| {
        *out = CoopBattleChoice { ask: c.ask, slot: c.slot, target: c.target };
        1
    })
}

/// Tells the other players a battle together started here: its number, its kind (0 = both
/// players vs wild Pokemon, 1 = vs a trainer) and `count` foe Pokemon, 220 bytes each, one after
/// another in `foes` (1-2 wild ones, or the trainers' teams, the first `split` the first
/// trainer's). For a trainer battle `trainer1` / `trainer2` are the trainer IDs (the same one
/// twice for a lone trainer); a wild battle ignores them. Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `foes` must be NULL or point to `count * 220` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_send_battle_start(
    client: *const Client,
    battle: u32,
    kind: u8,
    foes: *const u8,
    count: c_int,
    trainer1: u16,
    trainer2: u16,
    split: u8,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let (Some(kind), false) = (BattleKind::from_game(kind), foes.is_null()) else {
        return 0;
    };
    let count = count.clamp(0, kind.max_foes() as c_int) as usize;
    // SAFETY: `foes` points to `count * 220` bytes (documented).
    let bytes = unsafe { std::slice::from_raw_parts(foes, count * PARTY_POKEMON_BYTES) };
    let pokemon: Vec<Vec<u8>> = bytes.chunks(PARTY_POKEMON_BYTES).map(|c| c.to_vec()).collect();
    let trainers: Vec<u16> = if kind == BattleKind::TrainerTag { vec![trainer1, trainer2] } else { vec![] };
    client.send_battle_start(battle, kind, &pokemon, &trainers, split).is_ok() as c_int
}

/// A battle start's details besides the Pokemon, as C sees them (`coop_take_battle_start`).
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct CoopBattleStart {
    pub battle: u32,
    pub kind: u8,
    /// How many of the foes are the first trainer's (trainer battles).
    pub split: u8,
    pub trainer1: u16,
    pub trainer2: u16,
    /// Protocol 15: 1 = on the Host's battle engine (build a local battle, not a link battle).
    pub engine: u8,
    /// Protocol 15: 1 = a VS battle at level 50.
    pub level50: u8,
}

/// Takes the battle start waiting for us: its number, kind, trainers and split into `*out`, the
/// foe Pokemon into `foes` (220 bytes each, at most `cap` bytes). Returns how many Pokemon it
/// copied, or 0 when there's no start waiting.
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or writable; `foes` must be NULL or
/// point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_take_battle_start(
    client: *const Client,
    out: *mut CoopBattleStart,
    foes: *mut u8,
    cap: usize,
) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), false) = (unsafe { client.as_ref() }, foes.is_null()) else {
        return 0;
    };
    let Some(start) = client.take_battle_start() else {
        return 0;
    };
    // SAFETY: passed on as documented above.
    unsafe { copy_start(&start, out, foes, cap) }
}

/// Puts a battle start into C's hands (`coop_take_battle_start`, `coop_take_engine_start`):
/// the foes into `foes`, the rest into `*out`. Returns how many Pokemon it copied.
///
/// # Safety
/// `out` must be NULL or writable; `foes` must point to `cap` writable bytes.
unsafe fn copy_start(
    start: &crate::BattleStart,
    out: *mut CoopBattleStart,
    foes: *mut u8,
    cap: usize,
) -> c_int {
    let mut copied = 0;
    for p in start.foes.iter().take(cap / PARTY_POKEMON_BYTES) {
        // SAFETY: `copied * 220 + 220 <= cap`, within `foes`.
        unsafe {
            ptr::copy_nonoverlapping(p.as_ptr(), foes.add(copied * PARTY_POKEMON_BYTES), PARTY_POKEMON_BYTES)
        };
        copied += 1;
    }
    // SAFETY: documented as NULL or writable.
    if let Some(o) = unsafe { out.as_mut() } {
        *o = CoopBattleStart {
            battle: start.battle,
            kind: start.kind as u8,
            split: start.split,
            trainer1: start.trainers.first().copied().unwrap_or(0),
            trainer2: start.trainers.get(1).copied().unwrap_or(0),
            engine: start.engine as u8,
            level50: start.level50 as u8,
        };
    }
    copied as c_int
}

/// Protocol 15: tells the others a battle starts here, maybe on the battle engine: as
/// `coop_send_battle_start`, plus `engine` (1 = on the engine: a lone trainer keeps its whole
/// team, `split` 0 and both IDs the same; kind 2 = a VS battle with no foes) and `level50` (VS).
/// Returns 1 if sent, else 0.
///
/// # Safety
/// As for `coop_send_battle_start`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_engine_start(
    client: *const Client,
    battle: u32,
    kind: u8,
    foes: *const u8,
    count: c_int,
    trainer: u16,
    level50: c_int,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let Some(kind) = BattleKind::from_game(kind) else {
        return 0;
    };
    let count = if foes.is_null() { 0 } else { count.clamp(0, MAX_PARTY as c_int) as usize };
    let pokemon: Vec<Vec<u8>> = if count == 0 {
        Vec::new()
    } else {
        // SAFETY: `foes` points to `count * 220` bytes (documented).
        let bytes = unsafe { std::slice::from_raw_parts(foes, count * PARTY_POKEMON_BYTES) };
        bytes.chunks(PARTY_POKEMON_BYTES).map(|c| c.to_vec()).collect()
    };
    let trainers: Vec<u16> = if kind == BattleKind::TrainerTag { vec![trainer, trainer] } else { vec![] };
    client.send_battle_start_with(battle, kind, &pokemon, &trainers, 0, true, level50 != 0).is_ok() as c_int
}

/// Protocol 15: takes the battle start waiting for us like `coop_take_battle_start`, but returns
/// -1 when there's none (a VS start has no foes: 0 Pokemon copied is a start too).
///
/// # Safety
/// As for `coop_take_battle_start`.
#[no_mangle]
pub unsafe extern "C" fn coop_take_engine_start(
    client: *const Client,
    out: *mut CoopBattleStart,
    foes: *mut u8,
    cap: usize,
) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), false) = (unsafe { client.as_ref() }, foes.is_null()) else {
        return -1;
    };
    let Some(start) = client.take_battle_start() else {
        return -1;
    };
    // SAFETY: passed on as documented above.
    unsafe { copy_start(&start, out, foes, cap) }
}

/// Protocol 15: tells the others whether battles on the battle engine are on in our game.
/// Returns 1 if sent.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_engine_on(client: *const Client, on: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    client.send_engine_on(on != 0).is_ok() as c_int
}

/// Protocol 15: 1 when another player (by index, as `coop_peer`) has battles on the engine on.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_engine(client: *const Client, index: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let peers = client.peers();
    usize::try_from(index).ok().and_then(|i| peers.get(i)).is_some_and(|p| p.engine) as c_int
}

/// Engine 12: how a battle together / VS with the other player at `index` (as [`coop_peer`]) can
/// run now ([`crate::together_route`]): 0 no partner, 1 on the engine, 2 waiting (they haven't
/// said yet), 3 refused (our game has no engine), 4 refused (theirs hasn't), 5 the developer's
/// link battle. `ours` = 1 when our game has engine battles on and the engine is ready;
/// `allow_link` = 1 for the developer switch `IRON_COOP_LINK_BATTLES=1`. When refused, the
/// message for the player ("… update your game") goes into `msg` (`cap` bytes, NUL-ended; an
/// empty string otherwise; `msg` may be null).
///
/// # Safety
/// `client` as for `coop_send_state`; `msg` null or `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_together_route(
    client: *const Client,
    index: c_int,
    ours: c_int,
    allow_link: c_int,
    msg: *mut c_char,
    cap: usize,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        unsafe { copy_c_string("", msg, cap) };
        return 0;
    };
    let peers = client.peers();
    let partner = usize::try_from(index).ok().and_then(|i| peers.get(i));
    let route = crate::together_route(ours != 0, partner, allow_link != 0);
    let text = partner.and_then(|p| route.message(&p.name)).unwrap_or_default();
    // SAFETY: `msg` / `cap` as the caller promised.
    unsafe { copy_c_string(&text, msg, cap) };
    route as c_int
}

/// Protocol 16: 1 when the other player at `index` (as [`coop_peer`]) said its game takes battle
/// panel numbers from the Host's engine (`engine` `panel`), else 0 (a protocol 15 game, or not
/// said yet). The host then sends its game the numbers (docs/BATTLE_ENGINE.md "Engine 7").
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_engine_panel(client: *const Client, index: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let peers = client.peers();
    usize::try_from(index).ok().and_then(|i| peers.get(i)).is_some_and(|p| p.engine_panel) as c_int
}

/// Protocol 17: 1 when the other player at `index` (as [`coop_peer`]) said its game takes the
/// Host's affix view and wild rolls (`engine` `affixes`), else 0 (a protocol 15 / 16 game, or not
/// said yet). The host then sends its game the tier words, the affixes shown and the wild rolls
/// (docs/BATTLE_ENGINE.md "Engine 9").
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_engine_affixes(client: *const Client, index: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let peers = client.peers();
    usize::try_from(index).ok().and_then(|i| peers.get(i)).is_some_and(|p| p.engine_affixes) as c_int
}

/// Protocol 15: sends one piece of battle `battle` on the engine: `body` is the text the
/// engine's library gave (`duo_host_take_outgoing` / `duo_guest_take_outgoing`), NUL-ended,
/// at most 12 KB. Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `body` must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn coop_send_engine(client: *const Client, battle: u32, body: *const c_char) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), false) = (unsafe { client.as_ref() }, body.is_null()) else {
        return 0;
    };
    // SAFETY: `body` is a NUL-terminated string (documented).
    let Ok(text) = unsafe { CStr::from_ptr(body) }.to_str() else {
        return 0;
    };
    client.send_engine(battle, text).is_ok() as c_int
}

/// Protocol 15: the oldest piece of a battle on the engine from another player: its battle
/// number into `*battle`, its text (NUL-ended) into `out`. Returns the text's length, 0 if
/// there's none, or -1 if it doesn't fit in `cap` with its NUL (it then stays waiting).
///
/// # Safety
/// `client` as for `coop_send_state`; `battle` must be NULL or writable; `out` must be NULL or
/// point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_next_engine(
    client: *const Client,
    battle: *mut u32,
    out: *mut c_char,
    cap: usize,
) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), false) = (unsafe { client.as_ref() }, out.is_null()) else {
        return 0;
    };
    let mut waiting = client.shared.lock().unwrap();
    let Some(piece) = waiting.engine.front() else {
        return 0;
    };
    let len = piece.body.len();
    if len + 1 > cap {
        return -1;
    }
    // SAFETY: `len + 1 <= cap`, within `out`.
    unsafe {
        ptr::copy_nonoverlapping(piece.body.as_ptr(), out as *mut u8, len);
        *out.add(len) = 0;
    }
    // SAFETY: documented as NULL or writable.
    if let Some(b) = unsafe { battle.as_mut() } {
        *b = piece.battle;
    }
    waiting.engine.pop_front();
    len as c_int
}

/// Protocol 15: challenges the other player to VS battle number `battle` (`level50` 1 = every
/// Pokemon at level 50). Returns 1 if sent.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_vs_ask(client: *const Client, battle: u32, level50: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    client.send_vs_ask(battle, level50 != 0).is_ok() as c_int
}

/// Protocol 15: answers VS challenge number `battle` (1 = accepted). Returns 1 if sent.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_vs_answer(client: *const Client, battle: u32, accept: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    client.send_vs_answer(battle, accept != 0).is_ok() as c_int
}

/// Protocol 15: takes the VS challenge waiting for us (1: its number into `*battle`, level 50 or
/// not into `*level50`) or 0 when there's none.
///
/// # Safety
/// `client` as for `coop_send_state`; `battle` and `level50` must be NULL or writable.
#[no_mangle]
pub unsafe extern "C" fn coop_take_vs_ask(
    client: *const Client,
    battle: *mut u32,
    level50: *mut c_int,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let Some(ask) = client.take_vs_ask() else {
        return 0;
    };
    // SAFETY: documented as NULL or writable.
    unsafe {
        if let Some(b) = battle.as_mut() {
            *b = ask.battle;
        }
        if let Some(l) = level50.as_mut() {
            *l = ask.yes as c_int;
        }
    }
    1
}

/// Protocol 15: takes the answer to our VS challenge (1: its number into `*battle`, accepted or
/// not into `*accept`) or 0 when there's none.
///
/// # Safety
/// `client` as for `coop_send_state`; `battle` and `accept` must be NULL or writable.
#[no_mangle]
pub unsafe extern "C" fn coop_take_vs_answer(
    client: *const Client,
    battle: *mut u32,
    accept: *mut c_int,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let Some(answer) = client.take_vs_answer() else {
        return 0;
    };
    // SAFETY: documented as NULL or writable.
    unsafe {
        if let Some(b) = battle.as_mut() {
            *b = answer.battle;
        }
        if let Some(a) = accept.as_mut() {
            *a = answer.yes as c_int;
        }
    }
    1
}

/// Sends `len` bytes of battle link data to the other game. Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `data` must be NULL or point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_send_link(client: *const Client, data: *const u8, len: usize) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), false) = (unsafe { client.as_ref() }, data.is_null()) else {
        return 0;
    };
    // SAFETY: `data` points to `len` bytes (documented).
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    client.send_link(bytes).is_ok() as c_int
}

/// Copies the oldest piece of link data from the other game into `out` and returns its length,
/// 0 if there's none, or -1 if it's longer than `cap` (it then stays waiting).
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_next_link(client: *const Client, out: *mut u8, cap: usize) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), false) = (unsafe { client.as_ref() }, out.is_null()) else {
        return 0;
    };
    let mut waiting = client.shared.lock().unwrap();
    // Rust note: `front()` looks at the first item without taking it, so a piece too big for the
    // buffer can stay where it is.
    let Some(piece) = waiting.link.front() else {
        return 0;
    };
    if piece.len() > cap {
        return -1;
    }
    // SAFETY: `piece.len() <= cap`, within `out`.
    unsafe { ptr::copy_nonoverlapping(piece.as_ptr(), out, piece.len()) };
    let n = piece.len() as c_int;
    waiting.link.pop_front();
    n
}

/// Forgets link data not yet taken.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_clear_link(client: *const Client) {
    // SAFETY: as documented above.
    if let Some(client) = unsafe { client.as_ref() } {
        client.clear_link();
    }
}

/// Hangs up and frees the client. NULL is allowed (does nothing). Don't use the pointer after.
///
/// # Safety
/// `client` must be NULL or a client from `coop_connect` not yet disconnected; it is freed here,
/// so it must not be used again.
#[no_mangle]
pub unsafe extern "C" fn coop_disconnect(client: *mut Client) {
    if !client.is_null() {
        // SAFETY: `client` came from Box::into_raw in coop_connect and is freed only here.
        drop(unsafe { Box::from_raw(client) });
    }
}

// --- Local co-op (no server): hosting on this device, finding games nearby ---------------------
//
// Two more opaque objects, owned by C the same way as a client: `coop_host_start` /
// `coop_host_stop` and `coop_finder_start` / `coop_finder_stop`, each pair exactly once.

/// The discovery port: [`LAN_PORT`], or the `COOP_LAN_PORT` environment variable (tests on a
/// machine that also runs real games).
fn lan_port() -> u16 {
    std::env::var("COOP_LAN_PORT").ok().and_then(|v| v.parse().ok()).unwrap_or(LAN_PORT)
}

/// Starts hosting on this device (`lan::Host`): the relay on TCP `port` (any free port if that
/// one is taken: `coop_host_port` says which) for rooms of `max_players`, announced on the local
/// network. Then connect to it with `coop_connect("127.0.0.1:<port>", name, "")`: that creates
/// the room, and the announcements start. NULL on failure, with the reason in `error`.
///
/// # Safety
/// `error` must be NULL or point to `error_cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_host_start(
    port: u16,
    max_players: c_int,
    error: *mut c_char,
    error_cap: usize,
) -> *mut Host {
    match Host::start_on(port, max_players.max(1) as usize, lan_port()) {
        Ok(host) => Box::into_raw(Box::new(host)),
        Err(e) => {
            // SAFETY: documented as NULL or `error_cap` writable bytes.
            unsafe { copy_c_string(&e.to_string(), error, error_cap) };
            ptr::null_mut()
        }
    }
}

/// The hosted relay's TCP port (0 for NULL).
///
/// # Safety
/// `host` must be NULL or a host from `coop_host_start` not yet stopped.
#[no_mangle]
pub unsafe extern "C" fn coop_host_port(host: *const Host) -> c_int {
    // SAFETY: `host` is NULL or a live host from coop_host_start.
    unsafe { host.as_ref() }.map_or(0, |h| h.port() as c_int)
}

/// Stops hosting and frees the host (NULL does nothing): the room closes for everyone in it.
///
/// # Safety
/// `host` must be NULL or a host from `coop_host_start`, not used again afterwards.
#[no_mangle]
pub unsafe extern "C" fn coop_host_stop(host: *mut Host) {
    if !host.is_null() {
        // SAFETY: `host` came from Box::into_raw in coop_host_start and is freed only here.
        drop(unsafe { Box::from_raw(host) });
    }
}

/// This device's address on the local network ("192.168.1.20") into `out` (`cap` bytes). 1 if it
/// has one, 0 if not (no network).
///
/// # Safety
/// `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_lan_address(out: *mut c_char, cap: usize) -> c_int {
    match lan::lan_address() {
        Some(ip) => {
            // SAFETY: documented as NULL or `cap` writable bytes.
            unsafe { copy_c_string(&ip.to_string(), out, cap) };
            1
        }
        None => 0,
    }
}

/// This device's Tailscale address (a 100.x.y.z address) into `out` (`cap` bytes). 1 if Tailscale is
/// up, 0 if not.
///
/// # Safety
/// `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_tailscale_address(out: *mut c_char, cap: usize) -> c_int {
    match lan::tailscale_address() {
        Some(ip) => {
            // SAFETY: documented as NULL or `cap` writable bytes.
            unsafe { copy_c_string(&ip.to_string(), out, cap) };
            1
        }
        None => 0,
    }
}

/// A game found on the local network (`lan::LanGame`; `CoopLanGame` in include/coop.h).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CoopLanGame {
    /// where to connect, "192.168.1.20:7777" (NUL-terminated)
    pub address: [c_char; 64],
    /// the host player's name (UTF-8, NUL-terminated)
    pub name: [c_char; 32],
    /// the room code (NUL-terminated)
    pub room: [c_char; 8],
    /// the host's protocol version
    pub version: u32,
    /// ms since we last heard from it
    pub age_ms: u32,
    pub players: u8,
    pub max_players: u8,
    /// 1 if this game can join it (same protocol version)
    pub compatible: u8,
    pub _pad: u8,
}

/// Starts looking for games on the local network, on a background thread. NULL on failure,
/// with the reason in `error`.
///
/// # Safety
/// `error` must be NULL or point to `error_cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_finder_start(error: *mut c_char, error_cap: usize) -> *mut Finder {
    match Finder::start_on(lan_port()) {
        Ok(f) => Box::into_raw(Box::new(f)),
        Err(e) => {
            // SAFETY: documented as NULL or `error_cap` writable bytes.
            unsafe { copy_c_string(&e.to_string(), error, error_cap) };
            ptr::null_mut()
        }
    }
}

/// Also asks the device at `ip` ("192.168.1.20") directly, for networks that drop broadcasts.
/// 1 if it's an address, 0 if not.
///
/// # Safety
/// `finder` must be NULL or a live finder; `ip` NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn coop_finder_probe(finder: *const Finder, ip: *const c_char) -> c_int {
    // SAFETY: as documented above.
    let (finder, ip) = unsafe { (finder.as_ref(), read_c_string(ip)) };
    // Rust note: `str::parse` works for any type that implements `FromStr`; the type comes from
    // what we compare it with (`IpAddr` here, via `Ok(addr)` in the match below).
    match (finder, ip.map(|s| s.trim().parse())) {
        (Some(f), Some(Ok(addr))) => {
            f.probe(addr);
            1
        }
        _ => 0,
    }
}

/// How many games the finder knows now (copy them out with `coop_finder_game`).
///
/// # Safety
/// `finder` must be NULL or a live finder.
#[no_mangle]
pub unsafe extern "C" fn coop_finder_count(finder: *const Finder) -> c_int {
    // SAFETY: `finder` is NULL or a live finder.
    unsafe { finder.as_ref() }.map_or(0, |f| f.games().len() as c_int)
}

/// Copies game `index` (0-based, by host name) into `*out`. 1 if there is one.
///
/// # Safety
/// `finder` must be NULL or a live finder; `out` NULL or a writable `CoopLanGame`.
#[no_mangle]
pub unsafe extern "C" fn coop_finder_game(
    finder: *const Finder,
    index: c_int,
    out: *mut CoopLanGame,
) -> c_int {
    // SAFETY: as documented above.
    let (Some(finder), Some(out)) = (unsafe { finder.as_ref() }, unsafe { out.as_mut() }) else { return 0 };
    let games = finder.games();
    let Some(g) = usize::try_from(index).ok().and_then(|i| games.get(i)) else { return 0 };
    let mut c = CoopLanGame {
        address: [0; 64],
        name: [0; 32],
        room: [0; 8],
        version: g.version,
        age_ms: g.age.as_millis().min(u32::MAX as u128) as u32,
        players: g.players,
        max_players: g.max_players,
        compatible: g.compatible() as u8,
        _pad: 0,
    };
    // SAFETY: each buffer is the array it's named after, with its own length.
    unsafe {
        copy_c_string(&g.address.to_string(), c.address.as_mut_ptr(), c.address.len());
        copy_c_string(&g.name, c.name.as_mut_ptr(), c.name.len());
        copy_c_string(&g.room, c.room.as_mut_ptr(), c.room.len());
    }
    *out = c;
    1
}

/// Stops looking and frees the finder (NULL does nothing).
///
/// # Safety
/// `finder` must be NULL or a finder from `coop_finder_start`, not used again afterwards.
#[no_mangle]
pub unsafe extern "C" fn coop_finder_stop(finder: *mut Finder) {
    if !finder.is_null() {
        // SAFETY: `finder` came from Box::into_raw in coop_finder_start and is freed only here.
        drop(unsafe { Box::from_raw(finder) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_are_cut_safely() {
        // An 8-byte buffer holds 7 bytes of text plus the NUL. "é" takes 2 bytes in UTF-8, so
        // "Pokémo" is exactly 7.
        let mut buf = [1 as c_char; 8];
        unsafe { copy_c_string("Pokémon trainer", buf.as_mut_ptr(), buf.len()) };
        let s = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap();
        assert_eq!(s, "Pokémo");

        // With 5 bytes, 4 would end halfway through "é": the cut moves back to "Pok".
        let mut small = [1 as c_char; 5];
        unsafe { copy_c_string("Pokémon", small.as_mut_ptr(), small.len()) };
        let s = unsafe { CStr::from_ptr(small.as_ptr()) }.to_str().unwrap();
        assert_eq!(s, "Pok");
    }

    #[test]
    fn a_battle_ask_survives_the_c_struct() {
        let mon = |pos, foe| BattleMon { pos, species: 498, level: 7, hp: 20, max_hp: 24, status: 1, foe };
        let ask = BattleAsk {
            ask: 9,
            user: mon(2, false),
            moves: vec![BattleMove { id: 33, pp: 30, max_pp: 35, usable: true }],
            field: vec![mon(0, false), mon(2, false), mon(1, true)],
        };
        assert_eq!(CoopBattleAsk::from(&ask).to_battle_ask(), ask);
    }

    #[test]
    fn null_pointers_are_refused() {
        // SAFETY: NULL is allowed everywhere.
        unsafe {
            assert!(coop_connect(ptr::null(), ptr::null(), ptr::null(), ptr::null_mut(), 0).is_null());
            assert_eq!(coop_send_state(ptr::null(), ptr::null()), 0);
            assert_eq!(coop_peer_count(ptr::null()), 0);
            coop_disconnect(ptr::null_mut());
            assert_eq!(coop_host_port(ptr::null()), 0);
            coop_host_stop(ptr::null_mut());
            assert_eq!(coop_finder_count(ptr::null()), 0);
            assert_eq!(coop_finder_probe(ptr::null(), ptr::null()), 0);
            assert_eq!(coop_finder_game(ptr::null(), 0, ptr::null_mut()), 0);
            coop_finder_stop(ptr::null_mut());
        }
    }
}
