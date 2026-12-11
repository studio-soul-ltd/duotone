//! The island's C API (`duo_island_*`) used the way the app will use it: with the stand-ins (no
//! ROM: always), and from a ROM's own models and battle pictures (the built one when present,
//! else `DUOTONE_ROM`, else the project's rom/base.nds; skipped without one).
//! Drawing needs an OpenGL context, which a test has none of: islandview draws the same island
//! (mapstudio/crates/islandview); everything else is checked here.

use std::ffi::{CStr, CString, c_char};
use std::path::PathBuf;

use duo_engine_c::*;
use serde_json::{Value, json};

/// The project's folder (engine/capi → ../..).
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A ROM to read (`None`: the test is skipped). Which one is printed.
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

fn shaders() -> CString {
    CString::new(root().join("shaders").to_str().unwrap()).unwrap()
}

/// One meadow of 16 (species the base ROM has), the four stations, a lamp and a path tile.
fn layout() -> CString {
    let members: Vec<Value> = [25u16, 133, 1, 4, 7, 10, 16, 19, 39, 52, 54, 60, 63, 66, 74, 92]
        .iter()
        .enumerate()
        .map(|(i, s)| json!({ "id": i + 1, "species": s }))
        .collect();
    let layout = json!({
        "places": [ { "kind": "meadow", "capacity": 16, "members": members,
                      "decorations": [ { "kind": "lamp", "tile": [10, 20] },
                                       { "kind": "path", "tile": [11, 20], "turn": 1 } ] } ],
        "stations": [ { "kind": "farm", "crop": 0 }, { "kind": "mine" }, { "kind": "bench" },
                      { "kind": "machine", "stat": "speed" } ]
    });
    CString::new(layout.to_string()).unwrap()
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

/// Loads `layout` (over `rom`, or the stand-ins) and waits until loading has ended: its status.
///
/// # Safety
/// `rom` outlives the island (the test frees it first).
unsafe fn load(rom: Option<&[u8]>, layout: &CString, kit: Option<&CString>) -> (*mut DuoIsland, i32) {
    let (at, len) = rom.map_or((std::ptr::null(), 0), |r| (r.as_ptr(), r.len()));
    let kit = kit.map_or(std::ptr::null(), |k| k.as_ptr());
    // SAFETY: `rom` stays alive and unchanged (the caller's promise); the strings live for the call.
    let i = unsafe { duo_island_load(at, len, layout.as_ptr(), kit, shaders().as_ptr()) };
    assert!(!i.is_null(), "{}", last_error());
    let start = std::time::Instant::now();
    // SAFETY: (the loop) `i` is live.
    while unsafe { duo_island_status(i) } == 0 {
        assert!(start.elapsed().as_secs() < 60, "still loading after a minute");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // SAFETY: `i` is live.
    (i, unsafe { duo_island_status(i) })
}

/// The keys of a JSON object, sorted.
fn keys(v: &Value) -> Vec<&str> {
    let mut k: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    k.sort_unstable();
    k
}

/// A box's middle.
fn middle(rect: &Value) -> (f32, f32) {
    let r: Vec<f32> = rect.as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
    (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0)
}

#[test]
fn the_stand_in_island_with_its_camera_and_taps() {
    let (w, h) = (1920, 1080);
    // SAFETY: (whole test) no ROM; strings come from the API and are freed once by `take`; the
    // island is freed once.
    unsafe {
        let (i, status) = load(None, &layout(), None);
        assert_eq!(status, 1, "{}", take(duo_island_error(i)));
        assert_eq!(duo_island_progress(i), 100);

        // the contract's keys (src/island.rs IslandInfo / IslandState / IslandPick)
        let info = take(duo_island_info(i));
        assert_eq!(
            keys(&info),
            [
                "decorations",
                "kit",
                "kit_problems",
                "members",
                "places",
                "stand_in_parts",
                "stations",
                "triangles",
                "without_picture"
            ]
        );
        assert_eq!(
            (&info["places"], &info["members"], &info["stations"]),
            (&1.into(), &16.into(), &4.into())
        );
        assert_eq!((&info["decorations"], &info["kit"]), (&2.into(), &"stand_ins".into()));
        // no ROM: every Pokémon is the grey stand-in
        assert_eq!(info["without_picture"], 16);

        // it starts with the whole island on screen: everyone and every station
        let s = take(duo_island_state(i, 0.0, w, h));
        assert_eq!(keys(&s), ["camera", "members", "stations", "t"]);
        assert_eq!(keys(&s["camera"]), ["target", "zoom", "zoom_max", "zoom_min"]);
        assert_eq!(s["camera"]["zoom"], s["camera"]["zoom_max"]);
        assert_eq!(s["members"].as_array().unwrap().len(), 16, "{s}");
        assert_eq!(keys(&s["members"][0]), ["id", "place", "rect"]);
        let stations = s["stations"].as_array().unwrap();
        assert_eq!(stations.len(), 4, "{s}");
        assert_eq!(keys(&stations[0]), ["kind", "label", "rect", "station"]);
        let labels: Vec<&str> = stations.iter().map(|st| st["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"SPEED MACHINE"), "{labels:?}");

        // a tap on a Pokémon's middle names it and the tile under it
        let one = &s["members"][0];
        let (x, y) = middle(&one["rect"]);
        let p = take(duo_island_pick(i, 0.0, w, h, x, y));
        assert_eq!(keys(&p), ["member", "tile"]);
        assert_eq!(p["member"], one["id"]);
        assert_eq!(keys(&p["tile"]), ["place", "taken", "tile"]);
        // a tap on a station's box hits it, or its sign above (the box's lowest quarter is it)
        let farm = stations.iter().find(|st| st["kind"] == "farm").unwrap();
        let r: Vec<f32> =
            farm["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
        let p = take(duo_island_pick(i, 0.0, w, h, r[0] + r[2] / 2.0, r[1] + r[3] * 0.85));
        assert_eq!(p["tile"]["taken"], json!({ "what": "station", "station": 0, "kind": "farm" }), "{p}");
        // the sky round the island: nothing
        assert_eq!(take(duo_island_pick(i, 0.0, w, h, 2.0, 2.0)), json!({ "member": null, "tile": null }));

        // a pinch comes nearer, and the point between the fingers stays put
        assert_eq!(duo_island_zoom(i, w, h, 2.0, 960.0, 540.0), 0);
        let near = take(duo_island_state(i, 0.0, w, h));
        let (z0, z1) = (s["camera"]["zoom"].as_f64().unwrap(), near["camera"]["zoom"].as_f64().unwrap());
        assert!((z1 - z0 / 2.0).abs() < 1e-3 * z0, "{z0} → {z1}");
        // a drag moves the view (zoomed in there is room to)
        assert_eq!(duo_island_pan(i, w, h, 200.0, 0.0), 0);
        let moved = take(duo_island_state(i, 0.0, w, h));
        assert_ne!(moved["camera"]["target"], near["camera"]["target"]);
        // the whole island again
        assert_eq!(duo_island_whole(i, w, h), 0);
        assert_eq!(take(duo_island_state(i, 0.0, w, h))["camera"], s["camera"]);

        // bad numbers are refused
        assert_eq!(duo_island_zoom(i, w, h, 0.0, 0.0, 0.0), -1);
        assert_eq!(duo_island_pan(i, 0, h, 1.0, 1.0), -1);
        assert!(duo_island_state(i, 0.0, w, -1).is_null());
        // drawing needs duo_island_gl_init first
        assert_eq!(duo_island_draw(i, 0.0, w, h), -1);
        assert!(last_error().contains("gl_init"), "{}", last_error());
        duo_island_gl_free(i);
        duo_island_free(i);
    }
}

#[test]
fn bad_layouts_and_arguments_are_refused() {
    // SAFETY: (whole test) the strings live for each call; what comes back is freed once.
    unsafe {
        let bad = CString::new(r#"{ "places": [] }"#).unwrap();
        assert!(
            duo_island_load(std::ptr::null(), 0, bad.as_ptr(), std::ptr::null(), shaders().as_ptr())
                .is_null()
        );
        assert!(last_error().contains("no places"), "{}", last_error());
        // a place far bigger than the view lays out (it would take the worker hours)
        let huge = CString::new(r#"{ "places": [ { "kind": "meadow", "capacity": 65535 } ] }"#).unwrap();
        assert!(
            duo_island_load(std::ptr::null(), 0, huge.as_ptr(), std::ptr::null(), shaders().as_ptr())
                .is_null()
        );
        assert!(last_error().contains("capacity"), "{}", last_error());
        // a kit is read from a ROM
        let kit = CString::new(flyview::island::kit::KIT_JSON).unwrap();
        let l = layout();
        assert!(duo_island_load(std::ptr::null(), 0, l.as_ptr(), kit.as_ptr(), shaders().as_ptr()).is_null());
        assert!(last_error().contains("no ROM"), "{}", last_error());
        // a shader folder that isn't one
        let nowhere = CString::new("/no/such/folder").unwrap();
        assert!(
            duo_island_load(std::ptr::null(), 0, l.as_ptr(), std::ptr::null(), nowhere.as_ptr()).is_null()
        );
        // a decoration on a kind the kit doesn't have fails the load, with the reason
        let odd = CString::new(
            r#"{ "places": [ { "kind": "meadow", "capacity": 16,
                               "decorations": [ { "kind": "statue", "tile": [3, 18] } ] } ] }"#,
        )
        .unwrap();
        let (i, status) = load(None, &odd, None);
        assert_eq!(status, -1);
        let e = take_text(duo_island_error(i));
        assert!(e.contains("statue"), "{e}");
        assert!(duo_island_info(i).is_null());
        duo_island_free(i);
        // null is ignored or refused everywhere
        let null = std::ptr::null_mut();
        assert_eq!((duo_island_status(null), duo_island_progress(null)), (-1, -1));
        assert!(
            duo_island_state(null, 0.0, 8, 8).is_null()
                && duo_island_pick(null, 0.0, 8, 8, 0.0, 0.0).is_null()
        );
        duo_island_gl_lost(null);
        duo_island_gl_free(null);
        duo_island_free(null);
    }
}

/// Takes a plain string the API returned, and frees it.
fn take_text(s: *mut c_char) -> String {
    assert!(!s.is_null());
    // SAFETY: a non-null string from the API, freed once right after.
    let text = unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned();
    // SAFETY: the same string, freed once.
    unsafe { duo_string_free(s) };
    text
}

#[test]
fn the_island_from_the_roms_own_models_and_pictures() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    // SAFETY: (whole test) `rom` outlives the island; strings come from the API and are freed
    // once; the island is freed once.
    unsafe {
        let (i, status) = load(Some(&rom), &layout(), None);
        assert_eq!(status, 1, "{}", take(duo_island_error(i)));
        let info = take(duo_island_info(i));
        assert_eq!(info["kit"], "rom");
        // every Pokémon has its own battle picture
        assert_eq!(info["without_picture"], 0, "{info}");
        // the game's models are much richer than the stand-in boxes
        assert!(info["triangles"].as_u64().unwrap() > 500, "{info}");
        // the kit's own shapes, where the game has nothing (docs/POCKET_DIMENSION.md lists them)
        let parts: Vec<&str> =
            info["stand_in_parts"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert_eq!(parts, ["mine", "fence", "flowers", "path"]);
        assert_eq!(info["kit_problems"], json!([]));
        let s = take(duo_island_state(i, 0.0, 2400, 1080));
        assert_eq!(s["members"].as_array().unwrap().len(), 16);
        duo_island_free(i);
    }
}

#[test]
fn freeing_while_loading_stops_the_worker() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    // SAFETY: `rom` outlives the island: the free waits for the worker.
    unsafe {
        let l = layout();
        let i = duo_island_load(rom.as_ptr(), rom.len(), l.as_ptr(), std::ptr::null(), shaders().as_ptr());
        assert!(!i.is_null(), "{}", last_error());
        duo_island_free(i);
    }
}
