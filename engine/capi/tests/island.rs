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

/// One meadow of 16 (species the base ROM has), the three stations, a lamp and a path tile.
/// Where the layout's first member stands (1/16 tiles: x, z).
const SPOT: [u16; 2] = [184, 272];

fn layout() -> CString {
    let members: Vec<Value> = [25u16, 133, 1, 4, 7, 10, 16, 19, 39, 52, 54, 60, 63, 66, 74, 92]
        .iter()
        .enumerate()
        .map(|(i, s)| json!({ "id": i + 1, "species": s }))
        .collect();
    // the first remembers where it stands (tile 11.5, 17: the front of the first place)
    let mut members = members;
    members[0]["spot"] = json!(SPOT);
    let layout = json!({
        "places": [ { "kind": "meadow", "capacity": 16, "members": members,
                      "decorations": [ { "kind": "lamp", "tile": [10, 20] },
                                       { "kind": "path", "tile": [11, 20], "turn": 1 } ] } ],
        "stations": [ { "kind": "farm", "crop": 0 }, { "kind": "bench" },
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
    let lease = rom.map_or(std::ptr::null_mut(), |r| {
        // SAFETY: `rom` stays alive and unchanged until the lease is ended below (the caller's promise).
        unsafe { duo_rom_lease_new(r.as_ptr(), r.len()) }
    });
    let kit = kit.map_or(std::ptr::null(), |k| k.as_ptr());
    // SAFETY: the lease is null or live; the strings live for the call.
    let i = unsafe { duo_island_load(lease, layout.as_ptr(), kit, shaders().as_ptr()) };
    assert!(!i.is_null(), "{}", last_error());
    let start = std::time::Instant::now();
    // SAFETY: (the loop) `i` is live.
    while unsafe { duo_island_status(i) } == 0 {
        assert!(start.elapsed().as_secs() < 60, "still loading after a minute");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // SAFETY: the lease is null or live, ended once.
    unsafe { duo_rom_lease_end(lease) };
    // SAFETY: `i` is live.
    (i, unsafe { duo_island_status(i) })
}

/// The keys of a JSON object, sorted.
fn keys(v: &Value) -> Vec<&str> {
    let mut k: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    k.sort_unstable();
    k
}

/// A rect's four numbers.
fn rect(r: &Value) -> Vec<f32> {
    r.as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect()
}

/// A box's middle.
fn middle(v: &Value) -> (f32, f32) {
    let r = rect(v);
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
                "set_aside",
                "stand_in_parts",
                "stations",
                "triangles",
                "without_picture"
            ]
        );
        assert_eq!(
            (&info["places"], &info["members"], &info["stations"]),
            (&1.into(), &16.into(), &3.into())
        );
        assert_eq!((&info["decorations"], &info["kit"]), (&2.into(), &"stand_ins".into()));
        // no ROM: every Pokémon is the grey stand-in
        assert_eq!(info["without_picture"], 16);

        // it starts over the first Place: everyone and every station on screen
        let s = take(duo_island_state(i, 0.0, w, h));
        assert_eq!(
            keys(&s),
            [
                "auto", "camera", "machines", "marker", "members", "places", "poofs", "selected", "stations",
                "swap", "t"
            ]
        );
        assert_eq!(s["machines"], json!([]), "no machines on the stand-in island");
        assert_eq!((&s["selected"], &s["swap"], &s["poofs"]), (&json!([]), &json!([]), &json!([])));
        assert_eq!(s["marker"], Value::Null);
        // everyone but the first stands on an automatic spot, for the app to remember
        let auto = s["auto"].as_array().unwrap();
        assert_eq!(auto.len(), 15, "{s}");
        assert_eq!(keys(&auto[0]), ["id", "place", "spot"]);
        assert!(auto.iter().all(|a| a["id"] != 1));
        assert_eq!(keys(&s["places"][0]), ["house", "place", "rect"]);
        // (the house's box, inside its Place's: the Crate Terminal's tap, 4c-3b)
        let (place, house) = (&s["places"][0]["rect"], &s["places"][0]["house"]);
        let f = |v: &Value, k: usize| v[k].as_f64().unwrap();
        assert!(
            f(house, 0) >= f(place, 0) && f(house, 0) + f(house, 2) <= f(place, 0) + f(place, 2) + 1.0,
            "{house} in {place}"
        );
        assert_eq!(keys(&s["camera"]), ["target", "zoom", "zoom_max", "zoom_min"]);
        // (it opens over the first Place, closer than the whole land: Island::opening)
        assert!(s["camera"]["zoom"].as_f64() < s["camera"]["zoom_max"].as_f64(), "{}", s["camera"]);
        assert_eq!(s["members"].as_array().unwrap().len(), 16, "{s}");
        assert_eq!(keys(&s["members"][0]), ["foot", "id", "place", "rect", "spot"]);
        let first = s["members"].as_array().unwrap().iter().find(|m| m["id"] == 1).unwrap();
        assert_eq!(first["spot"], json!(SPOT), "stands where it was remembered");
        let stations = s["stations"].as_array().unwrap();
        assert_eq!(stations.len(), 3, "{s}");
        assert_eq!(keys(&stations[0]), ["kind", "label", "rect", "sign", "station"]);
        // each sign drawn is inside its station's box
        for st in stations.iter().filter(|st| !st["sign"].is_null()) {
            let (r, g) = (rect(&st["rect"]), rect(&st["sign"]));
            assert!(
                r[0] <= g[0] && r[1] <= g[1] && r[0] + r[2] >= g[0] + g[2] && r[1] + r[3] >= g[1] + g[3],
                "{st}"
            );
        }
        let labels: Vec<&str> = stations.iter().map(|st| st["label"].as_str().unwrap()).collect();
        assert!(labels.contains(&"SPEED MACHINE"), "{labels:?}");

        // a tap on a Pokémon's middle names it and the tile under it
        let one = &s["members"][0];
        let (x, y) = middle(&one["rect"]);
        let p = take(duo_island_pick(i, 0.0, w, h, x, y, -1));
        assert_eq!(keys(&p), ["ground", "land_tile", "machine", "member", "node", "obstacle", "own", "tile"]);
        assert_eq!(p["member"], one["id"]);
        assert_eq!(p["own"], false);
        // carried, it is looked past: its own picture under the point says so (let go on itself)
        let own = take(duo_island_pick(i, 0.0, w, h, x, y, one["id"].as_i64().unwrap()));
        assert_eq!(own["own"], true, "{own}");
        assert_ne!(own["member"], one["id"]);
        assert_eq!(keys(&p["tile"]), ["place", "taken", "tile"]);
        assert_eq!(keys(&p["ground"]), ["at", "place"]);
        // a tap on a station's box hits it, or its sign above (the box's lowest quarter is it)
        let farm = stations.iter().find(|st| st["kind"] == "farm").unwrap();
        let r: Vec<f32> =
            farm["rect"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
        let p = take(duo_island_pick(i, 0.0, w, h, r[0] + r[2] / 2.0, r[1] + r[3] * 0.85, -1));
        assert_eq!(p["tile"]["taken"], json!({ "what": "station", "station": 0, "kind": "farm" }), "{p}");
        // round the first Place: the land's forest (an obstacle, no Place's tile)
        let corner = take(duo_island_pick(i, 0.0, w, h, 2.0, 2.0, -1));
        assert_eq!(
            (&corner["tile"], &corner["obstacle"]["kind"]),
            (&Value::Null, &json!("tree")),
            "{corner}"
        );

        // free ground: a drop on the first member's spot goes beside it, unless it is the one
        // moving; no place 3; a null out refused
        let mut out = [0_u16; 2];
        assert_eq!(duo_island_free_spot(i, 0, SPOT[0].into(), SPOT[1].into(), -1, out.as_mut_ptr()), 0);
        let (dx, dz) = (f32::from(out[0]) - f32::from(SPOT[0]), f32::from(out[1]) - f32::from(SPOT[1]));
        assert!((dx * dx + dz * dz).sqrt() >= 1.25 * 16.0 - 0.5, "{out:?}");
        assert_eq!(duo_island_free_spot(i, 0, SPOT[0].into(), SPOT[1].into(), 1, out.as_mut_ptr()), 0);
        assert_eq!(out, SPOT);
        assert_eq!(duo_island_free_spot(i, 3, 0, 0, -1, out.as_mut_ptr()), -1);
        assert_eq!(duo_island_free_spot(i, 0, 0, 0, -1, std::ptr::null_mut()), -1);
        // the swap's blue set and the marker, as given (drawn: flyview's island tests)
        let pair = [5_u32, 1];
        assert_eq!(duo_island_swap(i, pair.as_ptr(), pair.len()), 0);
        assert_eq!(duo_island_marker(i, 0, 200, 300), 0);
        let marked = take(duo_island_state(i, 0.0, w, h));
        assert_eq!(marked["swap"], json!([1, 5]));
        assert_eq!(marked["marker"], json!({ "place": 0, "at": [200, 300] }));
        assert_eq!(duo_island_marker(i, -1, 0, 0), 0);
        assert_eq!(duo_island_marker(i, 0, 70000, 0), -1);
        assert_eq!(duo_island_swap(i, std::ptr::null(), 0), 0);
        let cleared = take(duo_island_state(i, 0.0, w, h));
        assert_eq!((&cleared["swap"], &cleared["marker"]), (&json!([]), &Value::Null));

        // a pinch comes nearer, and the point between the fingers stays put
        assert_eq!(duo_island_zoom(i, w, h, 2.0, 960.0, 540.0), 0);
        let near = take(duo_island_state(i, 0.0, w, h));
        let (z0, z1) = (s["camera"]["zoom"].as_f64().unwrap(), near["camera"]["zoom"].as_f64().unwrap());
        assert!((z1 - z0 / 2.0).abs() < 1e-3 * z0, "{z0} → {z1}");
        // a drag moves the view (zoomed in there is room to)
        assert_eq!(duo_island_pan(i, w, h, 200.0, 0.0), 0);
        let moved = take(duo_island_state(i, 0.0, w, h));
        assert_ne!(moved["camera"]["target"], near["camera"]["target"]);
        // the whole island: the widest zoom, the sky round it
        assert_eq!(duo_island_whole(i, w, h), 0);
        let whole = take(duo_island_state(i, 0.0, w, h));
        assert_eq!(whole["camera"]["zoom"], whole["camera"]["zoom_max"]);
        assert_eq!(
            take(duo_island_pick(i, 0.0, w, h, 2.0, 2.0, -1)),
            json!({
                "member": null,
                "tile": null,
                "ground": null,
                "own": false,
                "obstacle": null,
                "machine": null,
                "node": null,
                "land_tile": null
            })
        );
        // a camera put back (an island loaded again keeps the player's): exactly where it was
        let (x, z) =
            (moved["camera"]["target"][0].as_f64().unwrap(), moved["camera"]["target"][1].as_f64().unwrap());
        let zoom = moved["camera"]["zoom"].as_f64().unwrap();
        assert_eq!(duo_island_look(i, w, h, x as f32, z as f32, zoom as f32), 0);
        assert_eq!(take(duo_island_state(i, 0.0, w, h))["camera"], moved["camera"]);
        // out of range: kept inside (far off and too near: the area's edge, the nearest zoom)
        assert_eq!(duo_island_look(i, w, h, 1.0e9, -1.0e9, 0.001), 0);
        let kept = take(duo_island_state(i, 0.0, w, h));
        assert_eq!(kept["camera"]["zoom"], kept["camera"]["zoom_min"]);
        assert_eq!(duo_island_look(i, 0, h, 0.0, 0.0, 100.0), -1);
        assert_eq!(duo_island_whole(i, w, h), 0);

        // bad numbers are refused
        assert_eq!(duo_island_zoom(i, w, h, 0.0, 0.0, 0.0), -1);
        assert_eq!(duo_island_pan(i, 0, h, 1.0, 1.0), -1);
        assert!(duo_island_state(i, 0.0, w, -1).is_null());
        // the faded set (drawn from the next frame: flyview's island tests show it): any ids, none,
        // but not a null list of some
        let on_its_way = [1_u32, 7, 99];
        assert_eq!(duo_island_fade(i, on_its_way.as_ptr(), on_its_way.len()), 0);
        assert_eq!(duo_island_fade(i, std::ptr::null(), 0), 0);
        assert_eq!(duo_island_fade(i, std::ptr::null(), 2), -1);
        // the selection (drawn from the next frame: flyview's island tests show the outline): the
        // set as given, smallest first, cleared with none; a null list of some refused
        let picked = [7_u32, 2, 99];
        assert_eq!(duo_island_select(i, picked.as_ptr(), picked.len()), 0);
        assert_eq!(take(duo_island_state(i, 0.0, w, h))["selected"], json!([2, 7, 99]));
        assert_eq!(duo_island_select(i, std::ptr::null(), 2), -1);
        assert_eq!(duo_island_select(i, std::ptr::null(), 0), 0);
        assert_eq!(take(duo_island_state(i, 0.0, w, h))["selected"], json!([]));
        // a poof is asked for the next draw (it starts there if its member is here and not faded)
        assert_eq!(duo_island_poof(i, 3), 0);
        assert_eq!(take(duo_island_state(i, 0.0, w, h))["poofs"], json!([]));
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
            duo_island_load(std::ptr::null(), bad.as_ptr(), std::ptr::null(), shaders().as_ptr()).is_null()
        );
        assert!(last_error().contains("no places"), "{}", last_error());
        // a place far bigger than the view lays out (it would take the worker hours)
        let huge = CString::new(r#"{ "places": [ { "kind": "meadow", "capacity": 65535 } ] }"#).unwrap();
        assert!(
            duo_island_load(std::ptr::null(), huge.as_ptr(), std::ptr::null(), shaders().as_ptr()).is_null()
        );
        assert!(last_error().contains("capacity"), "{}", last_error());
        // a kit is read from a ROM
        let kit = CString::new(flyview::island::kit::KIT_JSON).unwrap();
        let l = layout();
        assert!(duo_island_load(std::ptr::null(), l.as_ptr(), kit.as_ptr(), shaders().as_ptr()).is_null());
        assert!(last_error().contains("no ROM"), "{}", last_error());
        // a shader folder that isn't one
        let nowhere = CString::new("/no/such/folder").unwrap();
        assert!(duo_island_load(std::ptr::null(), l.as_ptr(), std::ptr::null(), nowhere.as_ptr()).is_null());
        // a decoration on a kind the kit doesn't have is set aside, with the reason: the island
        // loads without it (review S6)
        let odd = CString::new(
            r#"{ "places": [ { "kind": "meadow", "capacity": 16,
                               "decorations": [ { "kind": "statue", "tile": [3, 18] } ] } ] }"#,
        )
        .unwrap();
        let (i, status) = load(None, &odd, None);
        assert_eq!(status, 1);
        let info: serde_json::Value = serde_json::from_str(&take_text(duo_island_info(i))).unwrap();
        assert!(info["set_aside"][0].as_str().unwrap().contains("statue"), "{info}");
        assert_eq!(info["decorations"], 0);
        duo_island_free(i);
        // null is ignored or refused everywhere
        let null = std::ptr::null_mut();
        assert_eq!((duo_island_status(null), duo_island_progress(null)), (-1, -1));
        assert!(
            duo_island_state(null, 0.0, 8, 8).is_null()
                && duo_island_pick(null, 0.0, 8, 8, 0.0, 0.0, -1).is_null()
        );
        assert_eq!(duo_island_fade(null, std::ptr::null(), 0), -1);
        assert_eq!(duo_island_select(null, std::ptr::null(), 0), -1);
        assert_eq!(duo_island_poof(null, 1), -1);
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
        // (the land's rocks and stumps: our shapes in the game's pictures, piece 4c-1; the ore
        // piece's ore rock, the ore stone's spreads and Mine, waiting for their models; 4c-3b's
        // crates, berry bush, Ball Workshop and Still. The clay pit, ore stone, stonecutter and
        // the rest with "from": "model" are drawn from art/pocket/machines/, not stand-ins.)
        let ours = [
            "fence",
            "flowers",
            "path",
            "boulder",
            "ore_rock",
            "rock",
            "stump",
            "ball_workshop",
            "berry_bush",
            "brick_crate",
            "iron_crate",
            "mine",
            "ore_vein_spread_large",
            "ore_vein_spread_medium",
            "ore_vein_spread_small",
            "still",
            "wooden_crate",
        ];
        assert_eq!(parts, ours);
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
    // SAFETY: `rom` outlives the lease, ended after the free (which waits for the worker).
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        let l = layout();
        let i = duo_island_load(lease, l.as_ptr(), std::ptr::null(), shaders().as_ptr());
        assert!(!i.is_null(), "{}", last_error());
        duo_island_free(i);
        duo_rom_lease_end(lease);
    }
}

#[test]
fn a_cart_gone_while_loading_fails_the_load_instead_of_reading_it() {
    let Some(rom) = rom() else {
        eprintln!("no ROM: skipped");
        return;
    };
    // SAFETY: (whole test) the ROM's bytes live until after the lease has ended (the end waits
    // for the worker's reading); the island and the strings are freed once.
    unsafe {
        let lease = duo_rom_lease_new(rom.as_ptr(), rom.len());
        let l = layout();
        let i = duo_island_load(lease, l.as_ptr(), std::ptr::null(), shaders().as_ptr());
        assert!(!i.is_null(), "{}", last_error());
        // the cart goes: the end waits for the worker to let go of the bytes
        duo_rom_lease_end(lease);
        drop(rom);
        let start = std::time::Instant::now();
        while duo_island_status(i) == 0 {
            assert!(start.elapsed().as_secs() < 60, "still loading after a minute");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // (ended before the worker began reading, or while it read the kit: it is told at the next
        // stage, long before the end of the load)
        assert_eq!(duo_island_status(i), -1);
        assert_eq!(take_text(duo_island_error(i)), "the cart has gone");
        duo_island_free(i);
    }
}
