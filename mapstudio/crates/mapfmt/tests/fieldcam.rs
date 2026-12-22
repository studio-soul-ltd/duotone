//! The field camera model (`mapfmt::fieldcam`) against the game's own numbers: for every stop the
//! window tests read, the model given the same camera files and the same watched point must put
//! the camera's values, the target and the eye exactly where the game's RAM had them.
//!
//! The fixtures (`tests/fixtures/fieldcam/*.json`) are written by the window tests
//! (`tools/debug/area_camera.py`: the Rift Grotto with Playwright's side camera, pitch 22° and
//! distance 200, and three depth bands; `tools/debug/area_camera_turns.py`: turns of -20, -10
//! and 20° across rows 42-46), copied from `build/shots/area-camera-fixtures/`. Each holds the
//! grotto's camera setup, limits file and camera areas file (hex, as built into the test ROM) and,
//! per stop in walking order, the player's tile and the FieldCamera's raw fields
//! (`area_camera.fixture_stop`): measured numbers of our own camera, no game data.

use mapfmt::camera::{camera_areas, camera_limits, CameraSetup};
use mapfmt::fieldcam::{tile_centre, FieldCamera};
use serde_json::Value;

fn hex(v: &Value) -> Vec<u8> {
    let s = v.as_str().expect("a hex string");
    (0..s.len()).step_by(2).map(|k| u8::from_str_radix(&s[k..k + 2], 16).unwrap()).collect()
}

fn ints<const N: usize>(v: &Value) -> [i32; N] {
    let list: Vec<i32> = v.as_array().unwrap().iter().map(|x| x.as_i64().unwrap() as i32).collect();
    list.try_into().expect("the fixture's length")
}

/// Every fixture: (its name, its JSON).
fn fixtures() -> Vec<(String, Value)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fieldcam");
    let mut out: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            (name, serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap())
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[test]
fn the_model_puts_the_camera_where_the_game_did_at_every_stop() {
    let all = fixtures();
    assert!(all.len() >= 4, "the bands' and the turns' fixtures: {}", all.len());
    let mut stops = 0;
    for (name, f) in &all {
        let setup = CameraSetup::parse(&hex(&f["setup"])).unwrap();
        let limits = camera_limits(&hex(&f["limits"])).unwrap();
        let areas = if f["areas"].is_null() { Vec::new() } else { camera_areas(&hex(&f["areas"])).unwrap() };
        let turning = !areas.is_empty();
        let mut cam = FieldCamera::new(setup, limits, areas);
        for (k, s) in f["stops"].as_array().unwrap().iter().enumerate() {
            let at = format!("{name} stop {k} (tile {})", s["tile"]);
            let [tx, tz]: [i32; 2] = ints(&s["tile"]);
            let watched: [i32; 3] = ints(&s["watched"]);
            // the camera watches the player's tile centre (on this flat floor, y 0)
            assert_eq!([watched[0], watched[2]], [tile_centre(tx), tile_centre(tz)], "{at}");
            let shot = cam.follow(watched);
            let [pitch, yaw, distance, fov]: [i32; 4] = ints(&s["pose"]);
            let pose = shot.pose;
            assert_eq!(
                [i32::from(pose.pitch), i32::from(pose.yaw), pose.distance, i32::from(pose.fov)],
                [pitch, yaw, distance, fov],
                "{at}: pitch, yaw, distance, fov"
            );
            assert_eq!(shot.target, ints::<3>(&s["target"]), "{at}: the target");
            assert_eq!(shot.eye, ints::<3>(&s["eye"]), "{at}: the eye");
            assert_eq!(shot.offset, ints::<3>(&s["target_offset"]), "{at}: the target's offset");
            assert_eq!(ints::<3>(&s["eye_offset"]), [0; 3], "{at}: the eye's offset");
            stops += 1;
        }
        assert!(!turning || name.starts_with("turn"), "{name}: camera areas only in the turns' fixtures");
    }
    assert!(stops >= 40, "{stops} stops");
}
