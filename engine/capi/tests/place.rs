//! A place's C API (`duo_place_*`) used the way the app will use it, on the built ROM when there is
//! one, else `DUOTONE_BASE_ROM`, else the project's rom/base.nds (skipped without one). Drawing
//! needs an OpenGL context, which a test has none of: `mapstudio --flythrough` draws the same way.

use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::ptr;

use duo_engine_c::*;
use flyview::daytime::Daytime;
use flyview::season::Season;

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
fn settled(p: *mut DuoPlace) -> i32 {
    loop {
        // SAFETY: a live handle, used by this thread alone.
        match unsafe { duo_place_status(p) } {
            0 => std::thread::yield_now(),
            s => return s,
        }
    }
}

/// Roxie's Gym before her battle.
const BEFORE: [u16; 1] = [0x2d1];
fn roxie() -> DuoPlaceAsk {
    DuoPlaceAsk {
        zone: 502,
        season: 0,
        hour: 12,
        flag_count: 1,
        flags: BEFORE.as_ptr(),
        meeting: ptr::null(),
    }
}

#[test]
fn the_structs_are_the_headers() {
    assert_eq!((size_of::<DuoPlaceAsk>(), size_of::<DuoPlaceCamera>()), (32, 28));
    assert_eq!((size_of::<DuoPlaceMeeting>(), size_of::<DuoPlaceSubject>()), (20, 24));
    assert_eq!(size_of::<DuoPlaceView>(), 152);
}

#[test]
fn a_gym_loads_and_wants_a_context_and_a_camera_to_be_drawn() {
    let Some(rom) = rom() else { return };
    let ask = roxie();
    // SAFETY: `rom` outlives the lease, which is ended before it goes; every pointer is a live handle
    // or a local's address, all on this thread.
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        let p = duo_place_load(lease, &raw const ask, shaders().as_ptr());
        assert!(!p.is_null());
        assert_eq!(settled(p), 1);
        let camera = DuoPlaceCamera { eye: [8.4, 4.6, 16.4], look: [8.4, 0.0, 4.0], fov: 45.0 };
        assert_eq!(duo_place_draw(p, &raw const camera, 0.0, 640, 360), -1, "no GPU side yet");
        assert_eq!(duo_place_draw(p, ptr::null(), 0.0, 640, 360), -1);
        let mut view = DuoPlaceView::default();
        assert_eq!(duo_place_view(p, &raw mut view), -1, "nothing drawn yet");
        assert_eq!(duo_place_view(p, ptr::null_mut()), -1);
        duo_place_free(p);
        duo_rom_lease_end(lease);
    }
}

#[test]
fn a_place_that_isnt_there_fails_and_says_why() {
    let Some(rom) = rom() else { return };
    let ask = roxie();
    // SAFETY: as above.
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        let nowhere = DuoPlaceAsk { zone: 60_000, ..roxie() };
        let p = duo_place_load(lease, &raw const nowhere, shaders().as_ptr());
        assert_eq!(settled(p), -1);
        let why = duo_place_error(p);
        assert!(!CStr::from_ptr(why).to_bytes().is_empty());
        duo_string_free(why);
        duo_place_free(p);
        let never = DuoPlaceAsk { season: 4, ..roxie() };
        assert!(duo_place_load(lease, &raw const never, shaders().as_ptr()).is_null());
        let late = DuoPlaceAsk { hour: 24, ..roxie() };
        assert!(duo_place_load(lease, &raw const late, shaders().as_ptr()).is_null());
        assert!(duo_place_load(lease, ptr::null(), shaders().as_ptr()).is_null());
        assert!(duo_place_load(ptr::null(), &raw const ask, shaders().as_ptr()).is_null());
        duo_rom_lease_end(lease);
    }
}

/// Loads the place round a player and says whom they face there (`None`: it failed).
///
/// # Safety
/// `lease` is a live lease's handle.
unsafe fn faces(lease: *const DuoRomLease, zone: i32, meeting: DuoPlaceMeeting) -> Option<DuoPlaceSubject> {
    let ask = DuoPlaceAsk { zone, meeting: &raw const meeting, ..roxie() };
    let mut out = DuoPlaceSubject::default();
    // SAFETY: a live lease (our caller's promise), locals' addresses, a handle freed once.
    unsafe {
        let p = duo_place_load(lease, &raw const ask, shaders().as_ptr());
        assert!(!p.is_null());
        let found = settled(p) == 1 && duo_place_subject(p, &raw mut out) == 0;
        duo_place_free(p);
        found.then_some(out)
    }
}

#[test]
fn a_meeting_says_whom_the_player_faces() {
    let Some(rom) = rom() else { return };
    let ask = roxie();
    // Aspertia's street; somebody of the town stands two tiles north
    let here = DuoPlaceMeeting { x: 757, z: 749, facing: 0, trainer: 9999, visitor: -1 };
    // SAFETY: as above.
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        let visited = faces(lease, 317, DuoPlaceMeeting { visitor: 240, ..here }).unwrap();
        assert_eq!((visited.x, visited.z, visited.somebody), (757.0, 748.0, 1));
        assert!(visited.away > 5.0 && visited.up > 4.0, "{visited:?}");
        assert!(faces(lease, 317, DuoPlaceMeeting { x: 5000, ..here }).is_none(), "no map there");
        let wrong = DuoPlaceMeeting { facing: 4, ..here };
        let sideways = DuoPlaceAsk { zone: 317, meeting: &raw const wrong, ..roxie() };
        assert!(duo_place_load(lease, &raw const sideways, shaders().as_ptr()).is_null());
        // a place asked for without a meeting has nobody to say
        let p = duo_place_load(lease, &raw const ask, shaders().as_ptr());
        assert_eq!(settled(p), 1);
        let mut out = DuoPlaceSubject::default();
        assert_eq!(duo_place_subject(p, &raw mut out), -1);
        duo_place_free(p);
        duo_rom_lease_end(lease);
    }
}

#[test]
fn the_hour_lights_what_is_under_the_open_sky() {
    let Some(rom) = rom() else { return };
    let rom = ndsfs::Rom::from_bytes(&rom[..]).unwrap();
    let part = |zone, hour| flyview::meeting::hour_outside(&rom, zone, Season::Spring, hour).unwrap();
    // Cheren's Gym has its battle in the yard; Roxie's is a cellar
    assert_eq!([12, 23].map(|hour| part(489, hour)), [Some(Daytime::Day), Some(Daytime::Night)]);
    assert_eq!(part(502, 23), None);
}
