//! `duo_pocket_*` used the way the app uses it: open a slot's store, write it at a save, read
//! what was found, import a save with its store, rename a save with its store. The JSON keys
//! are pinned here (the app and the tests in tools/debug read them).

use std::ffi::{CStr, CString, c_char};
use std::fs;

use duo_engine_c::*;

fn take(s: *mut c_char) -> String {
    assert!(!s.is_null());
    // SAFETY: a non-null string from the API, freed once right after.
    let text = unsafe { CStr::from_ptr(s) }.to_str().unwrap().to_owned();
    // SAFETY: the same string, freed once; `text` is our own copy.
    unsafe { duo_string_free(s) };
    text
}

fn c(p: &std::path::Path) -> CString {
    CString::new(p.to_str().unwrap()).unwrap()
}

fn info(p: *const DuoPocket) -> serde_json::Value {
    // SAFETY: a live handle from duo_pocket_open.
    serde_json::from_str(&take(unsafe { duo_pocket_info(p) })).unwrap()
}

#[test]
fn a_slot_writes_and_reopens_its_store() {
    let dir = tempfile::tempdir().unwrap();
    let sav = dir.path().join("Duotone.slot4.sav");
    // SAFETY: (whole test) strings are CStrings kept alive; handles from the API, freed once.
    unsafe {
        let p = duo_pocket_open(c(&sav).as_ptr(), std::ptr::null(), 0);
        assert!(!p.is_null());
        let i = info(p);
        let keys: Vec<&String> = i.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "decorations",
                "files",
                "from",
                "generation",
                "island",
                "kept",
                "land",
                "limits",
                "materials",
                "notices",
                "places",
                "pokemon",
                "problems",
                "refused",
                "save",
                "trainer",
                "written_out"
            ]
        );
        assert_eq!((i["from"].as_str(), i["save"].as_str()), (Some("new"), Some("no_game")));
        assert!(i["land"].is_null(), "no island yet: no land");
        assert_eq!(
            i["limits"],
            serde_json::json!({"level_cap": 100, "badges": 0, "ev_ceiling": 32, "from": "none"}),
            "no game has said anything: 0 badges, no cap (piece 5)"
        );
        assert_eq!(
            i["files"]["pocket"].as_str(),
            Some(dir.path().join("Duotone.slot4.pocket").to_str().unwrap())
        );
        let mut tie = DuoPocketTie::default();
        assert_eq!(duo_pocket_commit(p, 0xBEEF, &mut tie, None, std::ptr::null_mut()), 0);
        assert_eq!((tie.generation, tie.pokemon), (1, 0));
        assert_ne!(tie.hash, [0; 16]);
        assert_eq!(
            duo_pocket_commit(p, 0xBEEF, std::ptr::null_mut(), None, std::ptr::null_mut()),
            0,
            "the tie may be left out"
        );
        let i = info(p);
        assert_eq!((i["generation"].as_u64(), i["trainer"].as_u64()), (Some(2), Some(0xBEEF)));
        assert_eq!(i["written_out"].as_str(), Some("not written: the app can't write it"));
        duo_pocket_free(p);
        assert!(dir.path().join("Duotone.slot4.pocket").exists());
        assert!(dir.path().join("Duotone.slot4.pocket.bak").exists());
        // no game in the (missing) save: a new store, the old files kept aside
        let p = duo_pocket_open(c(&sav).as_ptr(), std::ptr::null(), 0);
        let i = info(p);
        assert_eq!(i["from"].as_str(), Some("new"));
        assert_eq!(i["kept"].as_array().unwrap().len(), 2);
        assert!(i["kept"][0]["copy"].as_str().unwrap().contains(".kept-"));
        assert_eq!(i["notices"], serde_json::json!(["set_aside"]));
        duo_pocket_free(p);
    }
}

#[test]
fn a_copied_save_brings_its_store() {
    let dir = tempfile::tempdir().unwrap();
    let (first, second) = (dir.path().join("Duotone.sav"), dir.path().join("Duotone.sav.2"));
    // SAFETY: (whole test) strings are CStrings kept alive; handles from the API, freed once.
    unsafe {
        let p = duo_pocket_open(c(&first).as_ptr(), std::ptr::null(), 0);
        assert_eq!(duo_pocket_commit(p, 7, std::ptr::null_mut(), None, std::ptr::null_mut()), 0);
        duo_pocket_free(p);
        assert!(
            duo_pocket_open_copy(c(&second).as_ptr(), c(&first).as_ptr(), std::ptr::null(), 0).is_null(),
            "the copied save's bytes are needed"
        );
        let blank = [0xFFu8; 16];
        let q = duo_pocket_open_copy(c(&second).as_ptr(), c(&first).as_ptr(), blank.as_ptr(), blank.len());
        assert!(!q.is_null());
        assert!(dir.path().join("Duotone.pocket.2").exists(), "the first window's store came along");
        duo_pocket_free(q);
        assert!(duo_pocket_open_copy(c(&second).as_ptr(), std::ptr::null(), std::ptr::null(), 0).is_null());
    }
}

#[test]
fn a_rename_takes_the_store_along() {
    let dir = tempfile::tempdir().unwrap();
    let sav = dir.path().join("Duotone.sav");
    fs::write(&sav, b"save").unwrap();
    // SAFETY: (whole test) strings are CStrings kept alive; handles from the API, freed once.
    unsafe {
        let p = duo_pocket_open(c(&sav).as_ptr(), std::ptr::null(), 0);
        assert_eq!(duo_pocket_commit(p, 1, std::ptr::null_mut(), None, std::ptr::null_mut()), 0);
        duo_pocket_free(p);
        let gone = dir.path().join("Duotone.sav.deleted-20261211-120000");
        assert_eq!(duo_pocket_rename_save(c(&sav).as_ptr(), c(&gone).as_ptr()), 0);
        assert!(!sav.exists() && !dir.path().join("Duotone.pocket").exists());
        assert!(dir.path().join("Duotone.pocket.deleted-20261211-120000").exists());
    }
}

#[test]
fn a_saves_store_names_are_asked_for() {
    let sav = std::path::Path::new("somewhere/Duotone.slot2.sav");
    // SAFETY: a CString kept alive for the call.
    let names = take(unsafe { duo_pocket_store_names(c(sav).as_ptr()) });
    assert_eq!(names, "Duotone.slot2.pocket\nDuotone.slot2.pocket.bak");
}

#[test]
fn an_import_reopens_with_the_imported_store() {
    let dir = tempfile::tempdir().unwrap();
    let (theirs, mine) = (dir.path().join("phone.sav"), dir.path().join("Duotone.slot2.sav"));
    fs::write(&theirs, b"their save").unwrap();
    // SAFETY: (whole test) strings are CStrings kept alive; handles from the API, freed once.
    unsafe {
        let p = duo_pocket_open(c(&theirs).as_ptr(), std::ptr::null(), 0);
        for _ in 0..3 {
            assert_eq!(duo_pocket_commit(p, 7, std::ptr::null_mut(), None, std::ptr::null_mut()), 0);
        }
        duo_pocket_free(p);
        let p = duo_pocket_open(c(&mine).as_ptr(), std::ptr::null(), 0);
        let bytes = fs::read(&theirs).unwrap();
        assert_eq!(duo_pocket_import(p, c(&theirs).as_ptr(), bytes.as_ptr(), bytes.len()), 0);
        // their save holds no game, so the imported store is kept aside and a new one starts:
        // what matters here is that it came across under this slot's names
        assert!(dir.path().join("Duotone.slot2.pocket").exists());
        assert_eq!(info(p)["kept"].as_array().unwrap().len(), 2);
        duo_pocket_free(p);
    }
}

#[test]
fn bad_arguments_are_refused() {
    // SAFETY: null pointers are what's being tested.
    unsafe {
        assert!(duo_pocket_open(std::ptr::null(), std::ptr::null(), 0).is_null());
        assert_eq!(
            duo_pocket_commit(std::ptr::null_mut(), 0, std::ptr::null_mut(), None, std::ptr::null_mut()),
            -1
        );
        assert!(CStr::from_ptr(duo_last_error()).to_str().unwrap().contains("null"));
        assert!(duo_pocket_info(std::ptr::null()).is_null());
        assert_eq!(duo_pocket_rename_save(std::ptr::null(), std::ptr::null()), -1);
        assert!(duo_pocket_store_names(std::ptr::null()).is_null());
        assert_eq!(duo_pocket_frame(std::ptr::null_mut(), std::ptr::null(), std::ptr::null()), 0);
        duo_pocket_forget_game(std::ptr::null_mut());
        duo_pocket_link_test(std::ptr::null_mut(), 0, 0);
        assert_eq!(duo_pocket_where_now(std::ptr::null(), std::ptr::null()), 0);
        assert!(duo_pocket_take_log(std::ptr::null_mut()).is_null());
        assert!(duo_pocket_save_problem(std::ptr::null()).is_null());
        duo_pocket_free(std::ptr::null_mut());
    }
}

/// A save holding a game (trainer 0x1234, counter 5) whose block copy in area 0 holds record 2
/// with `bits` (docs/SAVE_BLOCK.md; pocket-keep's own tests cover every rule of the reader).
fn save_with_settings(bits: u32) -> Vec<u8> {
    let mut d = vec![0xFFu8; 0x4DA00 + 0x1A00];
    d[0x19404..0x19406].copy_from_slice(&0x0150u16.to_le_bytes());
    d[0x1941F] = 0x15;
    d[0x19414..0x19418].copy_from_slice(&0x1234u32.to_le_bytes());
    d[0x25F94..0x25F98].copy_from_slice(&5u32.to_le_bytes());
    // the 40-byte header: magic "DUOT", version 1, flags 2 (sealed), generation, counter,
    // trainer, length (header + one 16-byte record), checksum (below), seal (not checked)
    let mut block = 0x544F_5544u32.to_le_bytes().to_vec();
    block.extend_from_slice(&1u16.to_le_bytes());
    block.extend_from_slice(&2u16.to_le_bytes());
    for v in [1u32, 5, 0x1234, 40 + 16, 0] {
        block.extend_from_slice(&v.to_le_bytes());
    }
    block.extend_from_slice(&[0; 12]);
    block.extend_from_slice(&2u16.to_le_bytes());
    block.extend_from_slice(&1u16.to_le_bytes());
    block.extend_from_slice(&8u32.to_le_bytes());
    block.extend_from_slice(&bits.to_le_bytes());
    block.extend_from_slice(&0u32.to_le_bytes());
    let sum = block.iter().enumerate().fold(0x811C_9DC5u32, |h, (i, &b)| {
        (h ^ u32::from(if (24..28).contains(&i) { 0 } else { b })).wrapping_mul(0x0100_0193)
    });
    block[24..28].copy_from_slice(&sum.to_le_bytes());
    d[0x4C000..0x4C000 + block.len()].copy_from_slice(&block);
    d
}

#[test]
fn a_save_record_is_read_for_the_app() {
    let d = save_with_settings(0x800A);
    let (mut out, mut version) = ([0u8; 8], 0u16);
    // SAFETY: (whole test) every pointer is to a live buffer of the given size.
    unsafe {
        assert_eq!(duo_save_record(d.as_ptr(), d.len(), 2, out.as_mut_ptr(), out.len(), &mut version), 8);
        assert_eq!((u32::from_le_bytes(out[..4].try_into().unwrap()), version), (0x800A, 1));
        let mut two = [0u8; 2];
        assert_eq!(duo_save_record(d.as_ptr(), d.len(), 2, two.as_mut_ptr(), 2, std::ptr::null_mut()), 8);
        assert_eq!(two, [0x0A, 0x80], "only cap bytes copied");
        assert_eq!(
            duo_save_record(d.as_ptr(), d.len(), 3, std::ptr::null_mut(), 0, std::ptr::null_mut()),
            -1
        );
        let blank = vec![0xFFu8; 512 << 10];
        assert_eq!(
            duo_save_record(blank.as_ptr(), blank.len(), 2, std::ptr::null_mut(), 0, std::ptr::null_mut()),
            -1
        );
        assert_eq!(
            duo_save_record(std::ptr::null(), 0, 2, std::ptr::null_mut(), 0, std::ptr::null_mut()),
            -1
        );
    }
}

#[test]
fn the_tie_is_the_records_24_bytes() {
    assert_eq!(std::mem::size_of::<DuoPocketTie>(), 24);
    assert_eq!(std::mem::offset_of!(DuoPocketTie, hash), 8);
}

/// The app's `write_sav` runs inside the commit, before the store file is written (the
/// save-safety review's L2): here it writes a save naming no store and records what the slot's
/// store file was at that moment.
#[test]
fn a_commit_calls_the_apps_write_out_first() {
    struct App {
        sav: std::path::PathBuf,
        store_then: Option<bool>,
    }
    unsafe extern "C" fn write_sav(user: *mut std::ffi::c_void) -> std::ffi::c_int {
        // SAFETY: `user` is the test's App, alive and not otherwise borrowed during the commit.
        let app = unsafe { &mut *user.cast::<App>() };
        app.store_then = Some(app.sav.with_extension("pocket").exists());
        fs::write(&app.sav, b"the save memory").is_ok() as std::ffi::c_int
    }
    let dir = tempfile::tempdir().unwrap();
    let sav = dir.path().join("Duotone.slot4.sav");
    let mut app = App { sav: sav.clone(), store_then: None };
    // SAFETY: (whole test) strings are CStrings kept alive; the handle from the API, freed once;
    // `app` outlives both commits and is touched only through `write_sav` meanwhile.
    unsafe {
        let p = duo_pocket_open(c(&sav).as_ptr(), std::ptr::null(), 0);
        let user = (&raw mut app).cast();
        assert_eq!(duo_pocket_commit(p, 7, std::ptr::null_mut(), Some(write_sav), user), 0);
        assert_eq!(info(p)["written_out"].as_str(), Some("written"));
        duo_pocket_free(p);
    }
    assert_eq!(app.store_then, Some(false), "called before the store file was written");
    assert_eq!(fs::read(&sav).unwrap(), b"the save memory");
}
