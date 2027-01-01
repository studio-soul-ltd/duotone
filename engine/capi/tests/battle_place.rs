//! A battle place's C API (`duo_battle_place_*`) used the way the app will use it, on the built ROM
//! when there is one, else `DUOTONE_BASE_ROM`, else the project's rom/base.nds (skipped without one).
//! Drawing needs an OpenGL context, which a test has none of.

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
    std::fs::read(path).ok()
}

fn shaders() -> CString {
    CString::new(root().join("shaders").to_str().unwrap()).unwrap()
}

const fn moment(season: i32, hour: i32, weather: i32) -> DuoBattlePlaceMoment {
    DuoBattlePlaceMoment { season, hour, weather, trainers: [127, -1, -1] }
}

static CAMERA: DuoBattlePlaceCamera =
    DuoBattlePlaceCamera { view: [1.0; 16], proj: [1.0; 16], eye: [5.7, 5.2, 17.3], near: 0.5, far: 4000.0 };

#[test]
fn the_structs_are_the_headers() {
    assert_eq!((size_of::<DuoBattlePlaceMoment>(), size_of::<DuoBattlePlaceCamera>()), (24, 148));
    assert_eq!((size_of::<DuoBattlePlaceFighters>(), size_of::<DuoBattlePlaceLight>()), (48, 48));
}

#[test]
fn the_overlook_is_where_battles_on_it_are_fought() {
    let name = duo_battle_place_at(427, 36, 712);
    assert!(!name.is_null());
    // SAFETY: a string of the library's, not freed yet.
    unsafe {
        assert_eq!(CStr::from_ptr(name), c"overlook");
        duo_string_free(name);
    }
    assert!(duo_battle_place_at(427, 47, 762).is_null());
    assert!(duo_battle_place_at(-1, 36, 712).is_null());
}

#[test]
fn the_overlook_loads_in_every_season_with_every_piece() {
    let Some(rom) = rom() else { return };
    // SAFETY: `rom` outlives the lease, which is ended before it goes; every pointer is a live handle
    // or a local's address, all on this thread.
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        for season in 0..4 {
            let at = moment(season, 12, 0);
            let p = duo_battle_place_load(lease, c"overlook".as_ptr(), &raw const at, shaders().as_ptr());
            assert!(!p.is_null());
            let status = loop {
                match duo_battle_place_status(p) {
                    0 => std::thread::yield_now(),
                    s => break s,
                }
            };
            let error = duo_battle_place_error(p);
            if !error.is_null() {
                panic!("season {season}: {}", CStr::from_ptr(error).to_string_lossy());
            }
            assert_eq!(status, 1);
            assert_eq!(duo_battle_place_draw(p, &raw const CAMERA, 0.0, 640, 360), -1, "no GPU side yet");
            assert_eq!(duo_battle_place_draw(p, ptr::null(), 0.0, 640, 360), -1);
            assert_eq!(duo_battle_place_fighters(p, &NOBODY), -1);
            let mut light =
                DuoBattlePlaceLight { tint: [0.0; 3], rim: [0.0; 3], beams: [0.0; 3], from: [0.0; 3] };
            assert_eq!(duo_battle_place_light(p, &raw mut light), 0);
            let long = light.from.iter().map(|n| n * n).sum::<f32>();
            assert!((long - 1.0).abs() < 1e-5 && light.tint.iter().all(|&n| n > 0.0), "{light:?}");
            assert_eq!(duo_battle_place_light(p, ptr::null_mut()), -1);
            duo_battle_place_free(p);
        }
        duo_rom_lease_end(lease);
    }
}

const NOBODY: DuoBattlePlaceFighters = DuoBattlePlaceFighters {
    cards: ptr::null(),
    card_count: 0,
    feet: ptr::null(),
    feet_count: 0,
    mask: ptr::null(),
    mask_width: 0,
    mask_height: 0,
};

#[test]
fn a_wrong_question_is_refused_at_once() {
    let bytes = [0u8; 512];
    let fine = moment(0, 12, 0);
    // SAFETY: as above.
    unsafe {
        let lease = duo_rom_lease_new(bytes.as_ptr(), bytes.len());
        let load = |name: &CStr, m: *const DuoBattlePlaceMoment| {
            duo_battle_place_load(lease, name.as_ptr(), m, shaders().as_ptr())
        };
        assert!(load(c"nowhere", &raw const fine).is_null());
        assert!(load(c"overlook", ptr::null()).is_null());
        for wrong in [moment(4, 12, 0), moment(-1, 12, 0), moment(0, 24, 0), moment(0, 12, 5)] {
            assert!(load(c"overlook", &raw const wrong).is_null(), "{wrong:?}");
        }
        duo_rom_lease_end(lease);
        assert_eq!(duo_battle_place_status(ptr::null_mut()), -1);
        assert_eq!(duo_battle_place_fighters(ptr::null_mut(), &NOBODY), -1);
        duo_battle_place_free(ptr::null_mut());
    }
}
