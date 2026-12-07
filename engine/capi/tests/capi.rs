//! The C API used the way melonDS will use it (from Rust, through the same functions).

use std::ffi::{CStr, CString};

use duo_engine_c::*;

fn data_dir() -> CString {
    CString::new(format!("{}/../../third_party/battler/battle-data/data", env!("CARGO_MANIFEST_DIR")))
        .unwrap()
}

/// Takes a string the API returned, copies it and frees the original.
fn take(s: *mut std::ffi::c_char) -> String {
    assert!(!s.is_null());
    // SAFETY: a non-null string from the API, freed once right after.
    let text = unsafe { CStr::from_ptr(s) }.to_str().unwrap().to_owned();
    // SAFETY: the same string, freed once; `text` is our own copy.
    unsafe { duo_string_free(s) };
    text
}

#[test]
fn a_mega_battle_through_the_c_api() {
    let setup = CString::new(
        r#"{"format":"singles","seed":3,"mega":true,"sides":[
            [{"id":"me","name":"Nate","kind":"player","team":{"members":[{"name":"Charizard","species":"Charizard",
              "ability":"Blaze","item":"Charizardite X","moves":["Flare Blitz"],"nature":"Adamant","level":50}]}}],
            [{"id":"foe","name":"Hugh","kind":"trainer","team":{"members":[{"name":"Venusaur","species":"Venusaur",
              "ability":"Overgrow","moves":["Tackle"],"nature":"Bold","level":50}]}}]]}"#,
    )
    .unwrap();
    // SAFETY: (whole test) pointers come from the API, strings are CStrings kept alive, the
    // battle is freed before the engine.
    unsafe {
        let engine = duo_engine_load(data_dir().as_ptr());
        assert!(!engine.is_null());
        let battle = duo_battle_start(engine, setup.as_ptr());
        assert!(!battle.is_null(), "{:?}", CStr::from_ptr(duo_last_error()));
        assert!(take(duo_battle_waiting(battle)).contains("\"me\""));
        assert!(take(duo_battle_request(battle, c"me".as_ptr())).contains("can_mega_evolve"));
        assert_eq!(duo_battle_choose(battle, c"me".as_ptr(), c"switch 5".as_ptr()), -1);
        assert!(!CStr::from_ptr(duo_last_error()).to_bytes().is_empty());
        assert_eq!(duo_battle_choose(battle, c"me".as_ptr(), c"move 0,mega".as_ptr()), 0);
        assert_eq!(duo_battle_choose(battle, c"foe".as_ptr(), c"move 0".as_ptr()), 0);
        let log = take(duo_battle_new_log(battle));
        assert!(log.contains("Charizard-Mega-X"), "{log}");
        let mut turns = 0;
        while duo_battle_ended(battle) == 0 && turns < 50 {
            turns += 1;
            duo_battle_choose(battle, c"me".as_ptr(), c"move 0".as_ptr());
            duo_battle_choose(battle, c"foe".as_ptr(), c"move 0".as_ptr());
        }
        assert_eq!(duo_battle_ended(battle), 1);
        duo_battle_free(battle);
        duo_engine_free(engine);
    }
}

#[test]
fn bad_input_is_an_error_not_a_crash() {
    // SAFETY: nulls and a bad setup are what's being tested; the API must refuse them.
    unsafe {
        assert!(duo_engine_load(std::ptr::null()).is_null());
        assert!(duo_engine_load(c"/no/such/folder".as_ptr()).is_null());
        assert!(duo_battle_start(std::ptr::null(), c"{}".as_ptr()).is_null());
        let engine = duo_engine_load(data_dir().as_ptr());
        assert!(duo_battle_start(engine, c"not json".as_ptr()).is_null());
        assert!(CStr::from_ptr(duo_last_error()).to_str().unwrap().starts_with("setup:"));
        assert_eq!(duo_battle_ended(std::ptr::null()), -1);
        duo_engine_free(engine);
    }
}

// (A game battle through the C API: tests/link.rs, the Battle link.)

/// The on-device files through the C API: a missing ROM fails cleanly with words, and on a
/// developer's Mac (build/Duotone.nds present) a whole run finishes at 100 % into a scratch
/// folder (build/ondevice-capi-test: ROM-made, never committed).
#[test]
#[allow(clippy::undocumented_unsafe_blocks)] // (one SAFETY comment at the top covers the whole test)
fn on_device_files_through_the_c_api() {
    // SAFETY: (whole test) the paths are CStrings kept alive; each job comes from
    // duo_ondevice_start and is freed once (freeing null is allowed and tested); every string
    // the API returns goes through `take`, which frees it once.
    let missing = CString::new("/nonexistent/Duotone.nds").unwrap();
    let out = CString::new(format!("{}/../../build/ondevice-capi-test", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let verdict = take(unsafe { duo_ondevice_check_rom(missing.as_ptr()) });
    assert!(verdict.contains("\"ok\":false"), "{verdict}");
    assert_eq!(unsafe { duo_ondevice_needed(missing.as_ptr(), out.as_ptr()) }, 1);
    let job = unsafe { duo_ondevice_start(missing.as_ptr(), out.as_ptr()) };
    unsafe { duo_ondevice_free(std::ptr::null_mut()) };
    while unsafe { duo_ondevice_state(job) } == 0 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(unsafe { duo_ondevice_state(job) }, -1);
    assert!(take(unsafe { duo_ondevice_error(job) }).contains("can't open"));
    unsafe { duo_ondevice_free(job) };

    let rom = format!("{}/../../build/Duotone.nds", env!("CARGO_MANIFEST_DIR"));
    if !std::path::Path::new(&rom).exists() {
        return;
    }
    let rom = CString::new(rom).unwrap();
    std::fs::create_dir_all(out.to_str().unwrap()).unwrap();
    let job = unsafe { duo_ondevice_start(rom.as_ptr(), out.as_ptr()) };
    let mut seen = vec![];
    while unsafe { duo_ondevice_state(job) } == 0 {
        seen.push(unsafe { duo_ondevice_progress(job) });
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(unsafe { duo_ondevice_state(job) }, 1, "{}", take(unsafe { duo_ondevice_error(job) }));
    assert_eq!(unsafe { duo_ondevice_progress(job) }, 100);
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "progress went backwards: {seen:?}");
    assert!(take(unsafe { duo_ondevice_summary(job) }).contains("\"kyurem\":true"));
    unsafe { duo_ondevice_free(job) };
    assert_eq!(unsafe { duo_ondevice_needed(rom.as_ptr(), out.as_ptr()) }, 0);
}
