//! The view out of a room's way out (`duo_outlook_*`): what it refuses, and a real door's view up to the drawing, which
//! needs an OpenGL context (a test has none: `tools/debug/world_effects.py`'s part `rooms` looks at it in the app). The
//! ROM is the user's own (`DUOTONE_ROM`, else `rom/base.nds`; without one those checks are skipped).

use std::ffi::{CStr, c_char, c_int};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use duo_engine_c::*;

/// Aspertia's gate, its way out to the north.
const GATE: DuoOutlookDoor = DuoOutlookDoor { zone: 438, season: 0, at: [88.0, 0.0, 16.0], out: [0.0, -1.0] };

fn last_error() -> String {
    // SAFETY: duo_last_error always returns a valid string (don't free it).
    unsafe { CStr::from_ptr(duo_last_error()) }.to_string_lossy().into_owned()
}

fn taken(s: *mut c_char) -> String {
    assert!(!s.is_null());
    // SAFETY: a string the API gave us, freed once right after.
    let text = unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned();
    // SAFETY: the same string.
    unsafe { duo_string_free(s) };
    text
}

fn draw(o: *mut DuoOutlook, rgba: *mut u8) -> c_int {
    let mut view = std::mem::MaybeUninit::<DuoOutlookView>::uninit();
    // SAFETY: `o` is null or live; `rgba` null or 4 x 4 x 8 bytes; without a loader nothing is drawn.
    unsafe { duo_outlook_draw(o, None, null_mut(), rgba, 4, 4, view.as_mut_ptr()) }
}

/// Reads `door`'s view to its end: its status, and why it failed.
fn read(lease: *const DuoRomLease, door: &DuoOutlookDoor) -> (c_int, String) {
    // SAFETY: the lease is live; `o` is used here alone and freed once.
    unsafe {
        let o = duo_outlook_load(lease, door);
        assert!(!o.is_null(), "{}", last_error());
        let start = Instant::now();
        while duo_outlook_status(o) == 0 {
            assert!(start.elapsed().as_secs() < 60, "still reading after a minute");
            std::thread::sleep(Duration::from_millis(5));
        }
        let status = duo_outlook_status(o);
        let why = if status < 0 { taken(duo_outlook_error(o)) } else { String::new() };
        duo_outlook_free(o);
        (status, why)
    }
}

#[test]
fn nothing_and_no_season_are_refused() {
    let bytes = [0u8; 64];
    // SAFETY: `bytes` outlives the lease; null where the API allows it.
    unsafe {
        let lease = duo_rom_lease_new(bytes.as_ptr(), bytes.len());
        assert!(duo_outlook_load(null(), &GATE).is_null() && last_error().contains("null"));
        assert!(duo_outlook_load(lease, null()).is_null() && last_error().contains("null"));
        for door in [DuoOutlookDoor { season: 4, ..GATE }, DuoOutlookDoor { season: -1, ..GATE }] {
            assert!(duo_outlook_load(lease, &door).is_null() && last_error().contains("season"));
        }
        assert!(duo_outlook_load(lease, &DuoOutlookDoor { zone: -1, ..GATE }).is_null());
        assert_eq!(duo_outlook_status(null_mut()), -1);
        assert!(duo_outlook_error(null_mut()).is_null());
        duo_outlook_free(null_mut());
        let mut rgba = [0u8; 4 * 4 * 8];
        assert_eq!(draw(null_mut(), rgba.as_mut_ptr()), -1);
        assert!(last_error().contains("ready"), "{}", last_error());
        assert_eq!(draw(null_mut(), null_mut()), -1);
        let (status, why) = read(lease, &GATE);
        assert!(status == -1 && !why.is_empty(), "64 zeros are no ROM");
        duo_rom_lease_end(lease);
    }
}

#[test]
fn a_gates_door_is_read_and_a_wall_is_not() {
    let path = std::env::var_os("DUOTONE_ROM")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rom/base.nds"), PathBuf::from);
    let Ok(rom) = std::fs::read(path) else {
        eprintln!("no ROM: skipped");
        return;
    };
    // SAFETY: `rom` outlives the lease, which ends once.
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        let o = duo_outlook_load(lease, &GATE);
        let mut rgba = [0u8; 4 * 4 * 8];
        while duo_outlook_status(o) == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(draw(o, rgba.as_mut_ptr()), -1, "read, but no OpenGL");
        assert!(last_error().contains("loader"), "{}", last_error());
        assert_eq!(rgba, [0; 4 * 4 * 8]);
        duo_outlook_free(o);
        assert_eq!(read(lease, &GATE), (1, String::new()));
        let (status, why) = read(lease, &DuoOutlookDoor { at: [88.0, 0.0, 400.0], ..GATE });
        assert!(status == -1 && !why.is_empty(), "a way out without a door");
        duo_rom_lease_end(lease);
    }
}
