//! The dressing room's C API (`duo_room_*`) used the way the app will use it, on the built ROM when
//! there is one, else `DUOTONE_BASE_ROM`, else the project's rom/base.nds (skipped without one).
//! Drawing needs an OpenGL context, which a test has none of: `islandview room` draws the same room.

use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::ptr;

use duo_engine_c::*;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rom() -> Option<Vec<u8>> {
    let built = root().join("build/Duotone.nds");
    let path = if built.is_file() {
        built
    } else {
        std::env::var_os("DUOTONE_BASE_ROM").map_or_else(|| root().join("rom/base.nds"), PathBuf::from)
    };
    eprintln!("ROM: {}", path.display());
    std::fs::read(path).ok()
}

fn shaders() -> CString {
    CString::new(root().join("shaders").to_str().unwrap()).unwrap()
}

/// Waits until it has loaded: 1, or -1.
fn settled(r: *mut DuoRoom) -> i32 {
    loop {
        // SAFETY: a live handle, used by this thread alone.
        match unsafe { duo_room_status(r) } {
            0 => std::thread::yield_now(),
            s => return s,
        }
    }
}

#[test]
fn the_structs_are_the_headers() {
    assert_eq!((size_of::<DuoRoomCamera>(), size_of::<DuoRoomView>()), (16, 56));
}

#[test]
fn a_room_says_where_the_pokemon_stands() {
    let Some(rom) = rom() else { return };
    // SAFETY: `rom` outlives the lease, which is ended before it goes; every pointer is a live handle
    // or a local's address, all on this thread.
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        let r = duo_room_load(lease, shaders().as_ptr());
        assert!(!r.is_null());
        assert_eq!(settled(r), 1);
        let mut v = DuoRoomView::default();
        let front = DuoRoomCamera { turned: 0.0, feet_x: 0.33, feet_y: 0.65, zoom: 1.0 };
        assert_eq!(duo_room_view(r, &raw const front, 1920, 1080, &raw mut v), 0);
        assert!((v.feet[0] - 633.6).abs() < 0.5 && (v.feet[1] - 702.0).abs() < 0.5, "{:?}", v.feet);
        let bad = DuoRoomCamera { zoom: f32::NAN, ..front };
        assert_eq!(duo_room_view(r, &raw const bad, 1920, 1080, &raw mut v), -1);
        assert_eq!(duo_room_view(r, ptr::null(), 1920, 1080, &raw mut v), -1);
        assert_eq!(duo_room_draw(r, &raw const front, 1920, 1080), -1, "no GPU side yet");
        duo_room_free(r);
        duo_rom_lease_end(lease);
    }
}

#[test]
fn a_room_closed_while_it_loads_is_gone_at_once() {
    let Some(rom) = rom() else { return };
    // SAFETY: as above.
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        duo_room_free(duo_room_load(lease, shaders().as_ptr()));
        duo_rom_lease_end(lease);
    }
}

#[test]
fn a_rom_without_the_parts_fails_and_says_why() {
    let not_a_rom = vec![0u8; 0x400];
    // SAFETY: as above.
    unsafe {
        let lease = duo_rom_lease_new(not_a_rom.as_ptr(), not_a_rom.len());
        let r = duo_room_load(lease, shaders().as_ptr());
        assert_eq!(settled(r), -1);
        let why = duo_room_error(r);
        assert!(!CStr::from_ptr(why).to_bytes().is_empty());
        duo_string_free(why);
        duo_room_free(r);
        duo_rom_lease_end(lease);
        assert!(duo_room_load(ptr::null(), shaders().as_ptr()).is_null());
    }
}
