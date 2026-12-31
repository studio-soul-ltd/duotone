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
use crate::{follower, run, Client, Peer};
use coop_protocol::{
    BattleKind, Facing, Follower, Gait, Outfit, PlayerState, Roll, Roller, RoomSettings, RunId, RunOn,
    RunSync, LAN_PORT, MAX_ACTS, MAX_FOLLOWER_NAME, MAX_OUTFITS, MAX_PARTY, MAX_ROLLS, OUTFIT_BYTES,
    PARTY_POKEMON_BYTES,
};
use std::cell::RefCell;
use std::ffi::{c_char, c_int, CStr};
use std::net::SocketAddrV4;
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
    let asked = address.unwrap_or_default();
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
            let said = why_not_joined(asked, &e);
            let system = left_out(&said, &e);
            SYSTEM_ERROR.with(|kept| *kept.borrow_mut() = system);
            // SAFETY: documented as NULL or `error_cap` writable bytes.
            unsafe { copy_c_string(&said, error, error_cap) };
            ptr::null_mut()
        }
    }
}

thread_local! {
    /// The system's error behind this thread's last failed `coop_connect`, for the event log.
    ///
    /// Rust note: `thread_local!` gives every thread a value of its own (like C's `errno`), so two
    /// games joining at once can't read each other's. `RefCell` lets us change it in place.
    static SYSTEM_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The system's own words for `error` ("Network is unreachable (os error 51)"), or empty when the
/// player's text `said` is already all there is (the relay's own reason).
fn left_out(said: &str, error: &std::io::Error) -> String {
    let own = error.to_string();
    if own == said {
        String::new()
    } else {
        own
    }
}

/// The system's error behind the last `coop_connect` that failed **on this thread**, copied into
/// `out`: for the log, as the player's text leaves it out. Empty when that text was all there is.
///
/// # Safety
/// `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_connect_system_error(out: *mut c_char, cap: usize) {
    // SAFETY: documented as NULL or `cap` writable bytes.
    SYSTEM_ERROR.with(|kept| unsafe { copy_c_string(&kept.borrow(), out, cap) });
}

/// Why we couldn't join, for the player. What the relay (or our own check) said is already a
/// sentence; the system's own errors ("Connection refused (os error 111)") are not, so they say
/// where nobody answered, with the kind of error behind it.
fn why_not_joined(address: &str, error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    if may_be_local_network_setting(cfg!(target_os = "macos"), address, error.kind()) {
        return CHECK_LOCAL_NETWORK.to_string();
    }
    // only the system's errors carry a number; a connection that took too long is the standard
    // library's own error, without one
    if error.raw_os_error().is_some() || error.kind() == ErrorKind::TimedOut {
        return format!("no game or relay answers at {address} ({})", error.kind());
    }
    error.to_string()
}

/// Said after the emulator's "Couldn't join: ". A thing to check, not the cause: macOS doesn't say
/// why it refused.
const CHECK_LOCAL_NETWORK: &str = "can't reach that game. Check that Duotone is allowed in \
    System Settings > Privacy & Security > Local Network.";

/// Whether a failed join looks like a Mac that hasn't allowed Duotone on the local network (macOS 15
/// and later ask the player; docs/COOP.md "The Mac's Local Network setting"): no way to an address
/// on the same network. `mac` is a parameter so that the tests cover both answers on any system.
fn may_be_local_network_setting(mac: bool, address: &str, kind: std::io::ErrorKind) -> bool {
    use std::io::ErrorKind;
    // Rust note: `matches!` is true when the value fits one of the patterns.
    let no_way = matches!(kind, ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable);
    // "ip:port" of a home network; a relay's name doesn't parse, and the setting isn't about it.
    // Rust note: `is_ok_and` = it parsed, and the check on the value holds.
    mac && no_way && address.parse::<SocketAddrV4>().is_ok_and(|a| lan::is_home_network(*a.ip()))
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
    unsafe { client.as_ref() }.is_some_and(super::Client::is_connected) as c_int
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
        state: peer.state.as_ref().map_or_default(CoopState::from),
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
    let bytes: &[u8] = if count == 0 {
        &[]
    } else {
        // SAFETY: `data` points to `count * 220` bytes (documented); with count 0 we read nothing.
        unsafe { std::slice::from_raw_parts(data, count * PARTY_POKEMON_BYTES) }
    };
    // Rust note: `chunks(220)` splits the bytes into one slice per Pokemon; `to_vec` copies each.
    let pokemon: Vec<Vec<u8>> = bytes.chunks(PARTY_POKEMON_BYTES).map(<[u8]>::to_vec).collect();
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
            ptr::copy_nonoverlapping(p.as_ptr(), out.add(copied * PARTY_POKEMON_BYTES), PARTY_POKEMON_BYTES);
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

/// A game's fast forward (see `speed.rs`). Same fields as `CoopSpeed` in include/coop.h.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CoopSpeed {
    /// Frames a second while it is on; from the host, 0 = its game doesn't say.
    pub fps: u16,
    /// 0 or 1.
    pub on: u8,
}

/// The room's fast forward (`Client::speed_frame`), once a frame, also in battles and menus. Returns 1 with
/// the host's in `hosts` for a guest; 0, `hosts` left alone, for the host and without a client.
///
/// # Safety
/// `client` as for `coop_send_state` (null is allowed); `own` and `hosts` must be NULL or point to theirs.
#[no_mangle]
pub unsafe extern "C" fn coop_speed_frame(
    client: *const Client,
    own: *const CoopSpeed,
    hosts: *mut CoopSpeed,
) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(own), Some(hosts)) =
        (unsafe { client.as_ref() }, unsafe { own.as_ref() }, unsafe { hosts.as_mut() })
    else {
        return 0;
    };
    let Some(speed) = client.speed_frame(own.on != 0, own.fps) else { return 0 };
    *hosts = CoopSpeed { fps: speed.fps.unwrap_or(0), on: speed.on as u8 };
    1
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
    let Some(n) = (unsafe { client.as_ref() }).and_then(super::Client::take_battle_decline) else {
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
    unsafe { client.as_ref() }.is_some_and(super::Client::is_reconnecting) as c_int
}

/// Counts up each time another player is (again) here (see [`Client::arrivals`]).
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_arrivals(client: *const Client) -> u32 {
    // SAFETY: as documented above.
    unsafe { client.as_ref() }.map_or(0, super::Client::arrivals)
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
    unsafe { client.as_ref() }.is_some_and(super::Client::is_host) as c_int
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
    let Some(reason) = (unsafe { client.as_ref() }).and_then(super::Client::closed_reason) else {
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

/// 1 if other player number `index` can't join a battle together now: their game said so, or their
/// dungeon run isn't ours (`Client::runs_apart`). Else 0 (also when there's no such player).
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
    usize::try_from(index).ok().and_then(|i| peers.get(i)).is_some_and(|p| p.busy || client.runs_apart(p.id))
        as c_int
}

/// Protocol 20 (docs/MOVES_SCREEN.md "Co-op"): our own Pokemon's move offer in a battle together,
/// every frame: `species` its national dex number and `name` its name as our game shows it, or
/// `species` 0 (any `name`, NULL too) = not choosing. A change goes to the others at once (on a
/// `busy`). Returns 1 if sent or nothing changed, 0 with no client or a failed write.
///
/// # Safety
/// `client` as for `coop_send_state`; `name` must be NULL or a NUL-terminated string.
#[no_mangle]
pub unsafe extern "C" fn coop_set_learning(
    client: *const Client,
    species: u16,
    name: *const c_char,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let learning = if species == 0 {
        None
    } else {
        // SAFETY: documented as NULL or a NUL-terminated string (NULL or not UTF-8: no name).
        let name = unsafe { read_c_string(name) }.unwrap_or_default();
        Some(coop_protocol::Learning { species, name: name.to_owned() })
    };
    client.set_learning(learning).is_ok() as c_int
}

/// Protocol 20: whether the other player at `index` (as [`coop_peer`]) is choosing a move for
/// their own Pokemon in a battle together. Returns its species (0 = not choosing, no such player,
/// or a v19 game) and copies its name into `out` (NUL-terminated, cut to fit).
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or point to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_learning(
    client: *const Client,
    index: c_int,
    out: *mut c_char,
    cap: usize,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let peers = client.peers();
    let Some(learning) =
        usize::try_from(index).ok().and_then(|i| peers.get(i)).and_then(|p| p.learning.as_ref())
    else {
        return 0;
    };
    // SAFETY: documented as NULL or `cap` writable bytes.
    unsafe { copy_c_string(&learning.name, out, cap) };
    c_int::from(learning.species)
}

/// Protocol 21: the tutorial our player is in, every frame: 0 none, 1 Pick four's question and
/// tutorial ([`coop_protocol::Lesson`]; other numbers = none). A change goes to the others at once
/// (on a `busy`). Returns 1 if sent or nothing changed, 0 with no client or a failed write.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_set_lesson(client: *const Client, lesson: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let lesson = (lesson == LESSON_PICK_FOUR).then_some(coop_protocol::Lesson::PickFour);
    client.set_lesson(lesson).is_ok() as c_int
}

/// [`coop_set_lesson`] / [`coop_peer_lesson`]'s numbers for [`coop_protocol::Lesson`].
const LESSON_NONE: c_int = 0;
const LESSON_PICK_FOUR: c_int = 1;
/// A newer game's tutorial this build doesn't know ([`coop_protocol::Lesson::Other`]).
const LESSON_OTHER: c_int = 255;

/// Protocol 21: the tutorial the other player at `index` (as [`coop_peer`]) is in: 0 none (or no
/// such player, or a v19 / v20 game), 1 Pick four's question and tutorial, 255 one this build
/// doesn't know.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_lesson(client: *const Client, index: c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return LESSON_NONE;
    };
    let peers = client.peers();
    match usize::try_from(index).ok().and_then(|i| peers.get(i)).and_then(|p| p.lesson) {
        None => LESSON_NONE,
        Some(coop_protocol::Lesson::PickFour) => LESSON_PICK_FOUR,
        Some(coop_protocol::Lesson::Other) => LESSON_OTHER,
    }
}

/// One player per dungeon (protocol 18; `Client::dungeon_frame`, docs/COOP.md "Dungeons: one
/// player at a time"), once a frame: `held` = the dungeon (zone) our game holds, 0 none; `inside`
/// 1 = we're in it; `ask_zone` / `ask_id` = what the game asks to go into now (0 = nothing).
/// Returns the answer: 0 wait, 1 go in, 2 refused (the other player is inside or got there
/// first), 3 no answer (try again), 4 ask the player whether to join the partner's run (a yes asks
/// again with 0x8000 added to `ask_zone`). With no client: 1 for an ask, else 0.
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

/// Our dungeon run as the game's IRONRUNS mailbox and record 4 say it (src/mailboxes/IRONRUNS.json).
/// Same fields as `CoopRunHere` in include/coop.h.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CoopRunHere {
    /// The run that is on: its name (a joined run's first player's owner and number, else our own).
    pub owner: u32,
    pub number: u32,
    /// Its Rolls, four slots each; those `rolled` says (bit i: Roll i is drawn).
    pub rolls: [Roll; MAX_ROLLS],
    /// Its dungeon's id; 0 = no run is on.
    pub dungeon: u16,
    /// 1 = we joined it.
    pub joined: u8,
    /// How many Rolls it has in all, drawn or still ahead.
    pub roll_count: u8,
    pub rolled: u8,
    pub pad: [u8; 3],
}

/// What to do about the partner's run ([`run::Orders`]). Same fields as `CoopRunOrders` in
/// include/coop.h; all 0 = nothing.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CoopRunOrders {
    /// The next run started in dungeon `join_dungeon` (0 = none) joins this one.
    pub join_owner: u32,
    pub join_number: u32,
    pub join_dungeon: u16,
    /// We have no run, but fight beside a partner who has one in this dungeon (0 = no).
    pub help_dungeon: u16,
    /// ... and its Rolls so far (0 = not drawn).
    pub help_rolls: [Roll; MAX_ROLLS],
    /// The shared run's Rolls for our game to take: those `rolled` says (bit i: Roll i).
    pub rolls: [Roll; MAX_ROLLS],
    pub rolled: u8,
    /// How many Rolls the run to join was started with (0: its game doesn't say).
    pub join_rolls: u8,
    pub pad: [u8; 2],
}

impl CoopRunHere {
    fn to_sync(self) -> RunSync {
        let on = (self.dungeon != 0).then_some(RunOn {
            dungeon: self.dungeon,
            run: RunId { owner: self.owner, number: self.number },
            joined: self.joined != 0,
            roll_count: self.roll_count,
            // Rust note: `std::array::from_fn` makes an array by asking for each item by its place.
            rolls: std::array::from_fn(|i| (self.rolled >> i & 1 != 0).then_some(self.rolls[i])),
        });
        RunSync { on }
    }
}

impl From<run::Orders> for CoopRunOrders {
    fn from(o: run::Orders) -> Self {
        let join = o.join.unwrap_or_default();
        let (help_dungeon, help_rolls) = o.helping.unwrap_or_default();
        let rolled = (0..MAX_ROLLS).filter(|&i| o.rolls[i].is_some()).fold(0, |mask, i| mask | 1 << i);
        CoopRunOrders {
            join_owner: join.run.owner,
            join_number: join.run.number,
            join_dungeon: join.dungeon,
            help_dungeon,
            help_rolls: help_rolls.map(Option::unwrap_or_default),
            rolls: o.rolls.map(Option::unwrap_or_default),
            rolled,
            join_rolls: join.roll_count,
            pad: [0; 2],
        }
    }
}

/// One dungeon run for two players (`Client::run_frame`, docs/DUNGEON_REVAMP.md "Built: run-coop"),
/// once a frame, also in battles and menus: `here` = our game's run, NULL = our game has no dungeon
/// runs (then nobody can join ours). Fills `out` and returns 1; with no client 0, and `out` all 0.
///
/// # Safety
/// `client` as for `coop_send_state` (null is allowed); `here` must be NULL or point to a
/// `CoopRunHere`, `out` NULL or to a writable `CoopRunOrders`.
#[no_mangle]
pub unsafe extern "C" fn coop_run_frame(
    client: *const Client,
    here: *const CoopRunHere,
    out: *mut CoopRunOrders,
) -> c_int {
    // SAFETY: as documented above.
    let (client, here, out) = unsafe { (client.as_ref(), here.as_ref(), out.as_mut()) };
    let orders = client.map(|c| c.run_frame(here.map(|h| h.to_sync())));
    if let Some(out) = out {
        *out = orders.unwrap_or_default().into();
    }
    orders.is_some() as c_int
}

/// A follower Pokemon as the game's IRONFOLW mailbox has it (src/mailboxes/IRONFOLW.json `FollowerNow`:
/// the very same bytes, so the app copies it as it is). Same fields as `CoopFollower` in include/coop.h.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CoopFollower {
    pub species: u16,
    pub form: u8,
    pub sex: u8,
    pub personality: u8,
    /// 1 = on the map, 0 = in its ball.
    pub out: u8,
    pub away: u8,
    pub list: u8,
    pub moments: u16,
    pub zone: u16,
    pub x: u16,
    pub z: u16,
    pub height: i32,
    /// How many of `acts` count.
    pub count: u8,
    pub pad: [u8; 3],
    pub acts: [u8; MAX_ACTS],
    /// The game's own text: 16 bits a letter, 0xFFFF ends it (or the end of the field).
    pub name: [u16; MAX_FOLLOWER_NAME],
}

impl CoopFollower {
    fn to_follower(self) -> Option<Follower> {
        let letters = self.name.iter().copied().take_while(|&c| c != 0xFFFF);
        // Rust note: `then` makes the value only when the test holds; `then_some` would make it always.
        (self.out != 0).then(|| Follower {
            species: self.species,
            form: self.form,
            sex: self.sex,
            // Rust note: `decode_utf16` gives a `Result` for each letter (half a pair is an error);
            // `filter_map(Result::ok)` keeps the good ones.
            name: char::decode_utf16(letters).filter_map(Result::ok).collect(),
            personality: self.personality,
            moments: self.moments,
            zone: self.zone,
            away: self.away != 0,
            list: self.list,
            acts: self.acts[..usize::from(self.count).min(MAX_ACTS)].to_vec(),
            x: self.x,
            z: self.z,
            height: self.height,
        })
    }
}

impl From<&Follower> for CoopFollower {
    fn from(f: &Follower) -> Self {
        let mut acts = [0; MAX_ACTS];
        let count = f.acts.len().min(MAX_ACTS);
        acts[..count].copy_from_slice(&f.acts[..count]);
        let mut name = [0xFFFF; MAX_FOLLOWER_NAME];
        for (to, letter) in name.iter_mut().zip(f.name.encode_utf16()) {
            *to = letter;
        }
        CoopFollower {
            species: f.species,
            form: f.form,
            sex: f.sex,
            personality: f.personality,
            out: 1,
            away: f.away.into(),
            list: f.list,
            moments: f.moments,
            zone: f.zone,
            x: f.x,
            z: f.z,
            height: f.height,
            count: count as u8,
            pad: [0; 3],
            acts,
            name,
        }
    }
}

/// The players' follower Pokemon (`Client::follower_frame`, docs/FOLLOWERS_PLAN.md "Built: co-op"), once
/// a frame, also in battles and menus: `mine` = our game's, NULL = our game has no followers (then nobody
/// tells us theirs).
///
/// # Safety
/// `client` as for `coop_send_state` (null is allowed); `mine` must be NULL or point to a `CoopFollower`.
#[no_mangle]
pub unsafe extern "C" fn coop_follower_frame(client: *const Client, mine: *const CoopFollower) {
    // SAFETY: as documented above.
    let (client, mine) = unsafe { (client.as_ref(), mine.as_ref()) };
    if let Some(client) = client {
        let said: follower::Said = mine.map(|m| m.to_follower());
        client.follower_frame(&said);
    }
}

/// Other player number `index`'s follower Pokemon into `out` (all 0 and `out` 0: in its ball, or none).
/// 1 if it is out.
///
/// # Safety
/// `client` as for `coop_send_state` (null is allowed); `out` must be NULL or point to a writable
/// `CoopFollower`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_follower(
    client: *const Client,
    index: c_int,
    out: *mut CoopFollower,
) -> c_int {
    // SAFETY: as documented above.
    let (client, out) = unsafe { (client.as_ref(), out.as_mut()) };
    let theirs = client
        .and_then(|c| c.follower_of(c.peers().get(usize::try_from(index).ok()?)?.id))
        .map(|f| CoopFollower::from(&f));
    if let Some(out) = out {
        *out = theirs.unwrap_or_default();
    }
    theirs.is_some() as c_int
}

/// What the Pokemon in the players' parties wear (`Client::outfits_frame`, docs/DRESS_UP.md "In co-op"), a few
/// times a second or more, also in battles and menus: our game's, `count` entries of the save's wardrobe one
/// after another; a negative `count` = our game has no outfits (then nobody tells us theirs).
///
/// # Safety
/// `client` as for `coop_send_state` (null is allowed); `entries` must point to `count` times `OUTFIT_BYTES`
/// readable bytes (it may be NULL when `count` is 0 or less).
#[no_mangle]
pub unsafe extern "C" fn coop_outfits_frame(client: *const Client, entries: *const u8, count: c_int) {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else { return };
    let mine = usize::try_from(count).ok().map(|count| {
        if entries.is_null() || count == 0 {
            return vec![];
        }
        // SAFETY: `count` entries, as documented above. (Rust note: an array of bytes needs no alignment, so
        // the pointer to the first byte may be read as one to the first entry.)
        unsafe { std::slice::from_raw_parts(entries.cast::<Outfit>(), count.min(MAX_OUTFITS)) }.to_vec()
    });
    client.outfits_frame(&mine);
}

/// What other player number `index`'s Pokemon wear, into `entries` as `coop_outfits_frame` has them; how many
/// (at most `COOP_OUTFITS`; 0: nobody is dressed, or there is nobody).
///
/// # Safety
/// `client` as for `coop_send_state` (null is allowed); `entries` must point to `COOP_OUTFITS` times
/// `OUTFIT_BYTES` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_outfits(client: *const Client, index: c_int, entries: *mut u8) -> c_int {
    // SAFETY: as documented above.
    let client = unsafe { client.as_ref() };
    let theirs = client.and_then(|c| Some(c.outfits_of(c.peers().get(usize::try_from(index).ok()?)?.id)));
    // (never more than MAX_OUTFITS: `News::checked`)
    let theirs = theirs.unwrap_or_default();
    // SAFETY: `theirs` is whole entries, no more of them than there is room for; two buffers of their own.
    unsafe { ptr::copy_nonoverlapping(theirs.as_ptr().cast::<u8>(), entries, theirs.len() * OUTFIT_BYTES) };
    theirs.len() as c_int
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

/// A battle start's details besides the Pokemon, as C sees them (`coop_send_engine_start`,
/// `coop_take_engine_start`).
#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct CoopBattleStart {
    pub battle: u32,
    /// 0 wild, 1 a lone trainer, 2 VS (`BattleKind`)
    pub kind: u8,
    /// 1 = a VS battle at level 50
    pub level50: u8,
    /// a trainer battle's trainer ID (0 otherwise)
    pub trainer: u16,
    /// which version of the guest's party the host's game built it with (the engine library's
    /// `duo_party_print`; 0 = not said)
    pub guest_party: u32,
}

/// Tells the others a battle together or a VS battle starts here, on our battle engine: `start`,
/// and its `count` foe Pokemon, 220 bytes each, one after another in `foes` (1-2 wild ones, or the
/// trainer's whole team; none for VS). `trainer` only counts for a trainer battle, `level50` and
/// `guest_party` (0 there) for VS. Returns 1 if sent, else 0.
///
/// # Safety
/// `client` as for `coop_send_state`; `start` must be NULL or readable; `foes` must be NULL or point
/// to `count * 220` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn coop_send_engine_start(
    client: *const Client,
    start: *const CoopBattleStart,
    foes: *const u8,
    count: c_int,
) -> c_int {
    // SAFETY: as documented above.
    let (Some(client), Some(start)) = (unsafe { (client.as_ref(), start.as_ref()) }) else {
        return 0;
    };
    let Some(kind) = BattleKind::from_game(start.kind) else {
        return 0;
    };
    let count = if foes.is_null() { 0 } else { count.clamp(0, MAX_PARTY as c_int) as usize };
    let pokemon: Vec<Vec<u8>> = if count == 0 {
        Vec::new()
    } else {
        // SAFETY: `foes` points to `count * 220` bytes (documented).
        let bytes = unsafe { std::slice::from_raw_parts(foes, count * PARTY_POKEMON_BYTES) };
        bytes.chunks(PARTY_POKEMON_BYTES).map(<[u8]>::to_vec).collect()
    };
    let trainer = if kind == BattleKind::TrainerTag { start.trainer } else { 0 };
    let level50 = start.level50 != 0;
    client.send_battle_start(start.battle, kind, &pokemon, trainer, level50, start.guest_party).is_ok()
        as c_int
}

/// Takes the battle start waiting for us: its number, kind, trainer and level 50 into `*out`, the
/// foe Pokemon into `foes` (220 bytes each, at most `cap` bytes). Returns how many Pokemon it
/// copied, or -1 when there's no start waiting (a VS start has no foes: 0 copied is a start too).
///
/// # Safety
/// `client` as for `coop_send_state`; `out` must be NULL or writable; `foes` must not be NULL and
/// must point to `cap` writable bytes (NULL returns -1 without taking the start, even a VS one).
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
    let mut copied = 0;
    for p in start.foes.iter().take(cap / PARTY_POKEMON_BYTES) {
        // SAFETY: `copied * 220 + 220 <= cap`, within `foes` (documented above).
        unsafe {
            ptr::copy_nonoverlapping(p.as_ptr(), foes.add(copied * PARTY_POKEMON_BYTES), PARTY_POKEMON_BYTES);
        };
        copied += 1;
    }
    // SAFETY: documented as NULL or writable.
    if let Some(o) = unsafe { out.as_mut() } {
        *o = CoopBattleStart {
            battle: start.battle,
            kind: start.kind as u8,
            level50: start.level50 as u8,
            trainer: start.trainer,
            guest_party: start.guest_party,
        };
    }
    copied as c_int
}

/// Protocol 15: tells the others whether battles on the battle engine are on in our game; 22:
/// with our level cap now (`level_cap` 1-100, 0 = not known; `level_cap_off` 1 = the new-game
/// setting is on). Send again when any changes. Returns 1 if sent.
///
/// # Safety
/// `client` as for `coop_send_state`.
#[no_mangle]
pub unsafe extern "C" fn coop_send_engine_on(
    client: *const Client,
    on: c_int,
    level_cap: c_int,
    level_cap_off: c_int,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    // (a cap outside 1-100 isn't one: "not known")
    let cap = u8::try_from(level_cap).ok().filter(|c| (1..=100).contains(c)).unwrap_or(0);
    client.send_engine_on(on != 0, cap, level_cap_off != 0).is_ok() as c_int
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
/// said yet), 3 refused (our game has no engine), 4 refused (theirs hasn't). `ours` = 1 when our
/// game has engine battles on and the engine is ready. When refused, the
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
    msg: *mut c_char,
    cap: usize,
) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        // SAFETY: `msg` is NULL or `cap` writable bytes, as documented above.
        unsafe { copy_c_string("", msg, cap) };
        return 0;
    };
    let peers = client.peers();
    let partner = usize::try_from(index).ok().and_then(|i| peers.get(i));
    let route = crate::together_route(ours != 0, partner);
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

/// Protocol 22: the level cap the other player at `index` (as [`coop_peer`]) last said (1-100,
/// 100 = none), or 0 when not said (an older ROM, not known yet, no such
/// player). `off` (may be NULL) gets 1 when their new-game setting "level cap off" is on.
///
/// # Safety
/// `client` as for `coop_send_state`; `off` must be NULL or point to a writable `int`.
#[no_mangle]
pub unsafe extern "C" fn coop_peer_level_cap(client: *const Client, index: c_int, off: *mut c_int) -> c_int {
    // SAFETY: as documented above.
    let Some(client) = (unsafe { client.as_ref() }) else {
        return 0;
    };
    let peers = client.peers();
    let peer = usize::try_from(index).ok().and_then(|i| peers.get(i));
    // SAFETY: `off` is NULL or writable (the caller's promise).
    if let Some(off) = unsafe { off.as_mut() } {
        *off = peer.is_some_and(|p| p.level_cap_off) as c_int;
    }
    peer.map_or(0, |p| c_int::from(p.level_cap))
}

/// Protocol 15: sends one piece of battle `battle` on the engine: `body` is the text the
/// engine's library gave (`duo_link_next_outgoing`), NUL-ended,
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
        // SAFETY: a local buffer of exactly `buf.len()` bytes; the copy NUL-terminates it.
        unsafe { copy_c_string("Pokémon trainer", buf.as_mut_ptr(), buf.len()) };
        // SAFETY: the buffer was just NUL-terminated.
        let s = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap();
        assert_eq!(s, "Pokémo");

        // With 5 bytes, 4 would end halfway through "é": the cut moves back to "Pok".
        let mut small = [1 as c_char; 5];
        // SAFETY: as above, a local buffer of `small.len()` bytes.
        unsafe { copy_c_string("Pokémon", small.as_mut_ptr(), small.len()) };
        // SAFETY: the buffer was just NUL-terminated.
        let s = unsafe { CStr::from_ptr(small.as_ptr()) }.to_str().unwrap();
        assert_eq!(s, "Pok");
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

    #[test]
    fn a_network_error_names_the_address_without_the_systems_number() {
        // a real refusal: a port that was just free again has nobody listening
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let refused = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap_err();
        let said = why_not_joined("127.0.0.1:7777", &refused);
        assert_eq!(said, "no game or relay answers at 127.0.0.1:7777 (connection refused)");
        // a firewall's "permission denied" (13: EACCES) has the relay's kind, but is the system's
        let blocked = std::io::Error::from_raw_os_error(if cfg!(windows) { 10013 } else { 13 });
        assert_eq!(blocked.kind(), std::io::ErrorKind::PermissionDenied);
        let said = why_not_joined("1.2.3.4:7777", &blocked);
        assert_eq!(said, "no game or relay answers at 1.2.3.4:7777 (permission denied)");
    }

    #[test]
    fn a_connection_that_took_too_long_names_the_address() {
        let late = std::io::Error::new(std::io::ErrorKind::TimedOut, "connection timed out");
        assert_eq!(
            why_not_joined("1.2.3.4:7777", &late),
            "no game or relay answers at 1.2.3.4:7777 (timed out)"
        );
    }

    #[test]
    fn a_mac_that_finds_no_way_to_a_lan_address_names_the_setting_to_check() {
        use std::io::ErrorKind::{ConnectionRefused, HostUnreachable, NetworkUnreachable, TimedOut};
        for kind in [NetworkUnreachable, HostUnreachable] {
            for lan in ["192.168.1.20:7777", "10.0.0.9:7777", "172.16.0.2:7777", "169.254.7.7:7777"] {
                assert!(may_be_local_network_setting(true, lan, kind), "{lan} {kind}");
                assert!(!may_be_local_network_setting(false, lan, kind), "not a Mac: {lan} {kind}");
            }
            // (a Tailscale address, made from its numbers: the public export refuses one in writing)
            let tailscale = std::net::SocketAddr::from(([100, 101, 102, 103], 7777)).to_string();
            for other in ["127.0.0.1:7777", &tailscale, "1.2.3.4:7777", "relay.example:7777"] {
                assert!(!may_be_local_network_setting(true, other, kind), "{other} {kind}");
            }
        }
        for kind in [ConnectionRefused, TimedOut] {
            assert!(!may_be_local_network_setting(true, "192.168.1.20:7777", kind), "{kind}");
        }
    }

    #[test]
    fn no_way_to_a_lan_address_says_what_this_system_can_do_about_it() {
        let system = std::io::Error::from_raw_os_error(if cfg!(windows) {
            10051
        } else if cfg!(target_os = "macos") {
            51
        } else {
            101
        });
        assert_eq!(system.kind(), std::io::ErrorKind::NetworkUnreachable);
        let said = why_not_joined("192.168.1.20:7777", &system);
        if cfg!(target_os = "macos") {
            assert_eq!(said, CHECK_LOCAL_NETWORK);
        } else {
            assert_eq!(said, "no game or relay answers at 192.168.1.20:7777 (network unreachable)");
        }
        // the emulator's buffer for it (IronCoop.cpp: 160 bytes with the closing zero)
        assert!(CHECK_LOCAL_NETWORK.len() < 160);
    }

    #[test]
    fn the_log_gets_the_system_error_the_player_does_not_read() {
        let system = std::io::Error::from_raw_os_error(if cfg!(windows) { 10065 } else { 65 });
        let logged = left_out(CHECK_LOCAL_NETWORK, &system);
        assert!(logged.contains("os error"), "{logged}");
        let full = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "that room is full");
        assert_eq!(left_out(&why_not_joined("127.0.0.1:7777", &full), &full), "");
    }

    #[test]
    fn a_failed_join_keeps_the_system_error_for_its_own_thread() {
        let read = || {
            let mut out = [0 as c_char; 160];
            // SAFETY: `out` is 160 writable bytes, and NUL-terminated after the call.
            unsafe {
                coop_connect_system_error(out.as_mut_ptr(), out.len());
                CStr::from_ptr(out.as_ptr()).to_str().unwrap().to_string()
            }
        };
        // nobody listens on port 1
        // SAFETY: NUL-terminated strings, no room, no buffer for the player's text.
        let client = unsafe {
            coop_connect(c"127.0.0.1:1".as_ptr(), c"Nate".as_ptr(), ptr::null(), ptr::null_mut(), 0)
        };
        assert!(client.is_null());
        assert!(!read().is_empty());
        assert_eq!(std::thread::spawn(read).join().unwrap(), "", "another thread has its own");
    }

    #[test]
    fn the_relays_own_reason_stays_as_it_is() {
        let full = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "that room is full");
        assert_eq!(why_not_joined("127.0.0.1:7777", &full), "that room is full");
    }
}
