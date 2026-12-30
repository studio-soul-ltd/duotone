//! The opening's C API (`duo_opening_*`) used the way the app will use it, on the project's two
//! timelines over Aspertia read from a ROM: the built one when present (as the app holds it),
//! else the user's base ROM (skipped without one: set `DUOTONE_ROM`).
//! Drawing needs an OpenGL context, which a test has none of: the app's tests do that
//! (docs/OPENING_SCENE_PLAN.md branch 4); everything else is checked here.

use std::ffi::{CStr, CString, c_char};
use std::path::PathBuf;

use duo_engine_c::*;
use serde_json::Value;

/// The project's folder (engine/capi → ../..).
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The ROM the app would hold: the built `build/Duotone.nds` when there is one (it carries the
/// project's own map edits, which the opening must show), else `DUOTONE_ROM`, else the project's
/// rom/base.nds (`None`: the test is skipped). Which one is printed.
fn rom() -> Option<Vec<u8>> {
    let built = root().join("build/Duotone.nds");
    let path = if built.is_file() {
        built
    } else {
        std::env::var_os("DUOTONE_ROM").map_or_else(|| root().join("rom/base.nds"), PathBuf::from)
    };
    eprintln!("ROM: {}", path.display());
    std::fs::read(path).ok()
}

fn timeline(name: &str) -> CString {
    CString::new(std::fs::read_to_string(root().join("src/opening").join(name)).unwrap()).unwrap()
}

fn shaders() -> CString {
    CString::new(root().join("shaders").to_str().unwrap()).unwrap()
}

/// Takes a string the API returned as JSON, and frees it.
fn take(s: *mut c_char) -> Value {
    assert!(!s.is_null(), "{}", last_error());
    // SAFETY: a non-null string from the API, freed once right after.
    let text = unsafe { CStr::from_ptr(s) }.to_str().unwrap().to_owned();
    // SAFETY: the same string, freed once; `text` is our own copy.
    unsafe { duo_string_free(s) };
    serde_json::from_str(&text).unwrap()
}

fn last_error() -> String {
    // SAFETY: duo_last_error always returns a valid string (don't free it).
    unsafe { CStr::from_ptr(duo_last_error()) }.to_string_lossy().into_owned()
}

/// Loads `name` over `rom`, waits until it's ready and returns it.
///
/// # Safety
/// `rom` outlives the opening (the test frees it first).
unsafe fn load(rom: &[u8], name: &str, who: Option<&DuoOpeningWho>) -> *mut DuoOpening {
    let who = who.map_or(std::ptr::null(), |w| w as *const DuoOpeningWho);
    // SAFETY: `rom` stays alive and unchanged (the caller's promise); the strings live for the call.
    let o = unsafe {
        duo_opening_load(rom.as_ptr(), rom.len(), timeline(name).as_ptr(), shaders().as_ptr(), who)
    };
    assert!(!o.is_null(), "{name}: {}", last_error());
    let start = std::time::Instant::now();
    // SAFETY: (the loop) `o` is live.
    while unsafe { duo_opening_status(o) } == 0 {
        assert!(start.elapsed().as_secs() < 60, "{name}: still loading after a minute");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // SAFETY: `o` is live; the error string is ours to free (`take`).
    unsafe {
        if duo_opening_status(o) != 1 {
            panic!("{name}: {}", take(duo_opening_error(o)));
        }
        assert_eq!(duo_opening_progress(o), 100);
    }
    o
}

#[test]
fn the_opener_over_aspertia_with_you_and_your_partner() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    // you are Rosa (the girl actor), your partner wears Nate's look
    let who = DuoOpeningWho { you: 2, you_model: 240, partner_model: 231 };
    // SAFETY: (whole test) `rom` outlives the opening, strings come from the API and are freed
    // once by `take`, the opening is freed once.
    unsafe {
        let o = load(&rom, "opener.json", Some(&who));
        let info = take(duo_opening_info(o));
        assert_eq!(info["kind"], "opener");
        assert_eq!(info["zones"], serde_json::json!([427, 437]));
        // Aspertia is two blocks, Route 19 the rest; the buildings are drawn into the blocks'
        // models (many more materials than the bare ground has)
        let blocks = info["blocks"].as_u64().unwrap();
        assert!(blocks >= 3, "{info}");
        assert!(info["materials"].as_u64().unwrap() > 20 * blocks, "{info}");
        assert!(info["triangles"].as_u64().unwrap() > 5_000, "{info}");
        assert!(info["people"].as_u64().unwrap() > 0, "{info}");
        // the app has no still pictures: everyone in the town must have frames to be drawn
        assert_eq!(info["people_without_frames"], 0, "{info}");
        let actors = info["actors"].as_array().unwrap();
        let you = actors.iter().find(|a| a["who"] == "you").unwrap();
        let partner = actors.iter().find(|a| a["who"] == "partner").unwrap();
        assert_eq!(
            (&you["role"], &you["model"], &you["frames"]),
            (&"girl".into(), &240.into(), &true.into())
        );
        assert_eq!(
            (&partner["role"], &partner["model"], &partner["frames"]),
            (&"boy".into(), &231.into(), &true.into())
        );

        // the start: flying, no card yet, no music in this file
        let s = take(duo_opening_state(o, 0.0, 1280, 720));
        assert_eq!((&s["phase"], &s["end"], &s["skip"]), (&"playing".into(), &6.0.into(), &6.0.into()));
        assert!(s["cards"].as_array().unwrap().is_empty());
        assert!(s["music"].as_array().unwrap().is_empty());
        // the logo card shows from 2.5 s; at its full strength by 4 s
        let s = take(duo_opening_state(o, 4.0, 1280, 720));
        assert_eq!(s["cards"][0]["kind"], "logo");
        assert_eq!(s["cards"][0]["line"], "Duotone");
        assert_eq!(s["cards"][0]["opacity"], 1.0);
        // at rest (the last key, 5 s), both stand on screen: you (the girl actor, x 35) on the
        // left, your partner (the boy actor, x 37) on the right
        let s = take(duo_opening_state(o, 5.0, 1280, 720));
        let on = s["actors"].as_array().unwrap();
        assert_eq!(on.len(), 2);
        let rect = |who: &str| -> Vec<f64> {
            let a = on.iter().find(|a| a["who"] == who).unwrap();
            a["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap()).collect()
        };
        for r in [rect("you"), rect("partner")] {
            assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[0] + r[2] <= 1280.0 && r[1] + r[3] <= 720.0, "{r:?}");
            assert!(r[2] > 8.0 && r[3] > 8.0, "{r:?}");
        }
        assert!(rect("partner")[0] > rect("you")[0]);
        // the fade-out cue (1 s before the end) came with this call, since 4 s
        assert_eq!(s["music"], serde_json::json!([{"cue": "fade_out", "t": 5.0, "secs": 1.0}]));
        // its end: no more cues, and no choice to make
        let s = take(duo_opening_state(o, 6.0, 1280, 720));
        assert_eq!(s["phase"], "done");
        assert!(s["music"].as_array().unwrap().is_empty());
        assert_eq!(duo_opening_pick(o, 1, 6.0), -1);
        // drawing needs duo_opening_gl_init first
        assert_eq!(duo_opening_draw(o, 1.0, 64, 64), -1);
        assert!(last_error().contains("gl_init"), "{}", last_error());
        duo_opening_gl_free(o);
        duo_opening_free(o);
    }
}

#[test]
fn the_prologue_waits_for_the_pick_then_plays_its_tail() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    let file: Value = serde_json::from_str(timeline("prologue.json").to_str().unwrap()).unwrap();
    let choice = file["choice"]["t"].as_f64().unwrap() as f32;
    let tail = file["choice"]["for"].as_f64().unwrap() as f32;
    let based_on = file["cards"].as_array().unwrap().iter().find(|c| c["kind"] == "based_on").unwrap();
    let card_at = based_on["t"].as_f64().unwrap() as f32 + based_on["for"].as_f64().unwrap() as f32 / 2.0;
    // SAFETY: as in the test above.
    unsafe {
        let o = load(&rom, "prologue.json", None);
        let info = take(duo_opening_info(o));
        assert_eq!(info["kind"], "prologue");
        assert!(info["actors"].as_array().unwrap().iter().all(|a| a["who"].is_null() && a["frames"] == true));

        // the Game Freak card always carries its small line
        let s = take(duo_opening_state(o, card_at, 1920, 1080));
        assert_eq!(s["cards"][0]["kind"], "based_on");
        assert!(s["cards"][0]["small"].as_str().unwrap().starts_with("Not affiliated"));
        // the music cues from 0 came with the first call; asked again at the same moment, none
        let first: Vec<Value> = file["music"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["t"].as_f64().unwrap() <= card_at as f64)
            .cloned()
            .collect();
        assert_eq!(s["music"].as_array().unwrap().len(), first.len());
        assert_eq!((&s["music"][0]["cue"], &s["music"][0]["seq"]), (&"play".into(), &first[0]["seq"]));
        assert!(take(duo_opening_state(o, card_at, 1920, 1080))["music"].as_array().unwrap().is_empty());
        // going back in time gives them again
        assert_eq!(take(duo_opening_state(o, 0.0, 1920, 1080))["music"].as_array().unwrap().len(), 1);

        // the choice: it waits with no end; the boy and the girl are on screen
        let s = take(duo_opening_state(o, choice + 5.0, 1920, 1080));
        assert_eq!(
            (&s["phase"], &s["end"], &s["skip"]),
            (&"choosing".into(), &Value::Null, &(choice as f64).into())
        );
        let roles: Vec<&Value> = s["actors"].as_array().unwrap().iter().map(|a| &a["role"]).collect();
        assert!(roles.contains(&&"boy".into()) && roles.contains(&&"girl".into()), "{roles:?}");
        // the ring round either of them, or nobody; it changes nothing the state says
        for who in [1, 2, 0] {
            assert_eq!(duo_opening_ring(o, who), 0, "{who}");
        }
        assert_eq!(duo_opening_ring(o, 3), -1);
        assert!(last_error().contains("who = 3"), "{}", last_error());
        assert_eq!(take(duo_opening_state(o, choice + 5.0, 1920, 1080))["actors"], s["actors"]);
        // picking the girl plays her tail, then the end; a second pick or a bad one is refused
        assert_eq!(duo_opening_pick(o, 3, choice + 5.0), -1);
        assert_eq!(duo_opening_pick(o, 2, choice + 5.0), 0);
        assert_eq!(duo_opening_pick(o, 1, choice + 5.0), -1);
        let s = take(duo_opening_state(o, choice + 5.1, 1920, 1080));
        assert_eq!((&s["phase"], &s["pick"]), (&"after_girl".into(), &"girl".into()));
        assert_eq!(s["end"].as_f64().unwrap() as f32, choice + 5.0 + tail);
        let s = take(duo_opening_state(o, choice + 5.0 + tail, 1920, 1080));
        assert_eq!(s["phase"], "done");
        duo_opening_free(o);
    }
}

#[test]
fn bad_arguments_and_a_bad_rom_are_refused() {
    let opener = timeline("opener.json");
    let rom = vec![0u8; 4096];
    // SAFETY: (whole test) the arguments are live for each call, `rom` outlives the opening, and
    // every opening made is freed once.
    unsafe {
        // a timeline that doesn't read: refused at once
        let bad = CString::new(r#"{"format": 1}"#).unwrap();
        assert!(
            duo_opening_load(rom.as_ptr(), rom.len(), bad.as_ptr(), shaders().as_ptr(), std::ptr::null())
                .is_null()
        );
        assert!(last_error().contains("missing field"), "{}", last_error());
        // a `who` with no such part
        let who = DuoOpeningWho { you: 5, you_model: 0, partner_model: 0 };
        assert!(
            duo_opening_load(rom.as_ptr(), rom.len(), opener.as_ptr(), shaders().as_ptr(), &who).is_null()
        );
        assert!(last_error().contains("who.you = 5"), "{}", last_error());
        // no ROM
        assert!(
            duo_opening_load(std::ptr::null(), 0, opener.as_ptr(), shaders().as_ptr(), std::ptr::null())
                .is_null()
        );
        // bytes that aren't a ROM: loading fails on the thread, with words
        let o =
            duo_opening_load(rom.as_ptr(), rom.len(), opener.as_ptr(), shaders().as_ptr(), std::ptr::null());
        assert!(!o.is_null());
        while duo_opening_status(o) == 0 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(duo_opening_status(o), -1);
        let e = duo_opening_error(o);
        assert!(!e.is_null());
        assert!(CStr::from_ptr(e).to_str().unwrap().contains("the ROM"));
        duo_string_free(e);
        assert!(duo_opening_info(o).is_null());
        assert!(duo_opening_state(o, 0.0, 64, 64).is_null());
        assert_eq!(duo_opening_gl_init(o, None, std::ptr::null_mut()), -1);
        assert_eq!(duo_opening_ring(o, 1), -1);
        duo_opening_free(o);
        // null handles
        assert_eq!(duo_opening_ring(std::ptr::null_mut(), 1), -1);
        assert_eq!(duo_opening_status(std::ptr::null_mut()), -1);
        assert!(duo_opening_error(std::ptr::null_mut()).is_null());
        duo_opening_gl_lost(std::ptr::null_mut());
        assert_eq!(duo_opening_progress(std::ptr::null()), -1);
        duo_opening_free(std::ptr::null_mut());
    }
}

/// The keys of a JSON object, sorted.
fn keys(v: &Value) -> Vec<&str> {
    let mut k: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    k.sort_unstable();
    k
}

/// The JSON the app reads (the header's notes on `duo_opening_info` / `_state`): exactly these
/// keys, so a rename on this side shows here before it breaks the app.
#[test]
fn the_json_keys_are_the_ones_the_header_names() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    let file: Value = serde_json::from_str(timeline("prologue.json").to_str().unwrap()).unwrap();
    let based_on = file["cards"].as_array().unwrap().iter().find(|c| c["kind"] == "based_on").unwrap();
    let card_at = based_on["t"].as_f64().unwrap() as f32 + based_on["for"].as_f64().unwrap() as f32 / 2.0;
    let choice = file["choice"]["t"].as_f64().unwrap() as f32;
    let who = DuoOpeningWho { you: 1, you_model: 0, partner_model: 0 };
    // SAFETY: (whole test) `rom` outlives the openings, each string is freed once by `take`, and
    // each opening is freed once.
    unsafe {
        let o = load(&rom, "prologue.json", Some(&who));
        let info = take(duo_opening_info(o));
        assert_eq!(
            keys(&info),
            [
                "actors",
                "blocks",
                "choice",
                "duration",
                "extras",
                "kind",
                "materials",
                "meshes",
                "people",
                "people_without_frames",
                "skip",
                "triangles",
                "zones"
            ]
        );
        assert_eq!(keys(&info["actors"][0]), ["frames", "id", "model", "role", "who"]);

        let s = take(duo_opening_state(o, card_at, 1280, 720));
        assert_eq!(keys(&s), ["actors", "cards", "duration", "end", "music", "phase", "pick", "skip", "t"]);
        assert_eq!(keys(&s["cards"][0]), ["kind", "line", "opacity", "small"]);
        assert_eq!(keys(&s["music"][0]), ["cue", "fade_in", "seq", "t"]);
        let s = take(duo_opening_state(o, choice + 1.0, 1280, 720));
        assert_eq!(keys(&s["actors"][0]), ["id", "rect", "role", "who"]);
        duo_opening_free(o);

        // the fade-out cue: the opener's, 1 s before its end
        let o = load(&rom, "opener.json", None);
        let s = take(duo_opening_state(o, 6.0, 1280, 720));
        let fade = s["music"].as_array().unwrap().iter().find(|m| m["cue"] == "fade_out").unwrap();
        assert_eq!(keys(fade), ["cue", "secs", "t"]);
        duo_opening_free(o);
    }
}

/// A state asked for while loading is null and hands out no cue: the first ready state still
/// carries the cue at 0, once.
#[test]
fn asking_before_it_is_ready_keeps_the_first_cue() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    // SAFETY: (whole test) `rom` outlives the opening, strings are freed once by `take`, the
    // opening is freed once.
    unsafe {
        let o = duo_opening_load(
            rom.as_ptr(),
            rom.len(),
            timeline("prologue.json").as_ptr(),
            shaders().as_ptr(),
            std::ptr::null(),
        );
        assert!(!o.is_null(), "{}", last_error());
        // the app's loop: it asks every frame, from 0.5 s on, before the town is read
        let mut cues = 0;
        let start = std::time::Instant::now();
        while duo_opening_status(o) == 0 {
            assert!(start.elapsed().as_secs() < 60, "still loading after a minute");
            let s = duo_opening_state(o, 0.5, 64, 64);
            if !s.is_null() {
                cues += take(s)["music"].as_array().unwrap().len();
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(duo_opening_status(o), 1, "{}", take(duo_opening_error(o)));
        cues += take(duo_opening_state(o, 0.5, 64, 64))["music"].as_array().unwrap().len();
        cues += take(duo_opening_state(o, 0.6, 64, 64))["music"].as_array().unwrap().len();
        assert_eq!(cues, 1);
        duo_opening_free(o);
    }
}

/// Freeing while the town is being read stops the worker and waits for it: the ROM may go right
/// after the free.
#[test]
fn freeing_while_loading_stops_the_worker() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    // SAFETY: `rom` lives until after the free, which waits for the worker (the point of the
    // test); the opening is freed once.
    unsafe {
        let o = duo_opening_load(
            rom.as_ptr(),
            rom.len(),
            timeline("opener.json").as_ptr(),
            shaders().as_ptr(),
            std::ptr::null(),
        );
        assert!(!o.is_null(), "{}", last_error());
        assert_eq!(duo_opening_status(o), 0, "loaded before the free: the test proves nothing");
        let start = std::time::Instant::now();
        duo_opening_free(o);
        assert!(start.elapsed().as_secs() < 10, "the free waited {:?}", start.elapsed());
    }
    // the worker is gone: overwriting and dropping the bytes it read is now safe
    let mut rom = rom;
    rom.fill(0xff);
    drop(rom);
}

#[test]
fn a_bad_size_or_shader_folder_is_refused() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    let opener = timeline("opener.json");
    // SAFETY: (whole test) the arguments are live for each call, `rom` outlives the opening, and
    // it is freed once.
    unsafe {
        // a shader_dir that isn't a folder (a file, then nothing)
        for dir in ["shaders/README.md", "no/such/folder"] {
            let dir = CString::new(root().join(dir).to_str().unwrap()).unwrap();
            assert!(
                duo_opening_load(rom.as_ptr(), rom.len(), opener.as_ptr(), dir.as_ptr(), std::ptr::null())
                    .is_null()
            );
            assert!(last_error().contains("isn't a folder"), "{}", last_error());
        }
        let o = load(&rom, "opener.json", None);
        for (w, h) in [(0, 720), (1280, 0), (-1, 720)] {
            assert!(duo_opening_state(o, 1.0, w, h).is_null(), "{w} x {h}");
            assert!(last_error().contains("above 0"), "{}", last_error());
            assert_eq!(duo_opening_draw(o, 1.0, w, h), -1);
        }
        // without a GPU side: nothing to forget, and a null loader is refused
        duo_opening_gl_lost(o);
        assert_eq!(duo_opening_gl_init(o, None, std::ptr::null_mut()), -1);
        assert!(last_error().contains("loader"), "{}", last_error());
        duo_opening_free(o);
    }
}

#[test]
fn who_is_laid_out_as_the_header_says() {
    assert_eq!(std::mem::size_of::<DuoOpeningWho>(), 8);
    assert_eq!(std::mem::offset_of!(DuoOpeningWho, partner_model), 6);
}

#[test]
fn the_app_loads_through_load_at_with_the_clock_and_one_hero() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    // the opener as a solo flight in the clock's light (the flight to Mom's shape): its partner
    // left out, "you" cast as Rosa, December at 21:00
    let mut file: Value =
        serde_json::from_str(&std::fs::read_to_string(root().join("src/opening/opener.json")).unwrap())
            .unwrap();
    file["light"] = "clock".into();
    let actors = file["actors"].as_array_mut().unwrap();
    actors.retain(|a| a["role"] != "boy");
    let json = CString::new(file.to_string()).unwrap();
    let who = DuoOpeningWho { you: 2, you_model: 240, partner_model: 0 };
    // SAFETY: `rom` outlives the opening; the strings live for the calls; freed once.
    unsafe {
        let o = duo_opening_load_at(rom.as_ptr(), rom.len(), json.as_ptr(), shaders().as_ptr(), &who, 12, 21);
        assert!(!o.is_null(), "{}", last_error());
        let start = std::time::Instant::now();
        while duo_opening_status(o) == 0 {
            assert!(start.elapsed().as_secs() < 60, "still loading after a minute");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(duo_opening_status(o), 1, "{}", take(duo_opening_error(o)));
        let info = take(duo_opening_info(o));
        let actors = info["actors"].as_array().unwrap();
        assert_eq!(actors.len(), 1, "{info}");
        assert_eq!((&actors[0]["who"], &actors[0]["model"]), (&"you".into(), &240.into()));
        duo_opening_free(o);
        // a partner's look for a flight without one is refused
        let both = DuoOpeningWho { you: 2, you_model: 240, partner_model: 231 };
        let o =
            duo_opening_load_at(rom.as_ptr(), rom.len(), json.as_ptr(), shaders().as_ptr(), &both, 12, 21);
        assert!(o.is_null() && last_error().contains("no partner"), "{}", last_error());
    }
}
