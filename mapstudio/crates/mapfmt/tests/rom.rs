//! Round trips over the user's ROM: every zone header, matrix, map file, events file and camera
//! setup / limits / areas file must
//! parse and write back to exactly the same bytes, and every zone's field camera must build from
//! them. Skips (passes, with a note) without a ROM.

use mapfmt::{
    camera_areas, camera_areas_to_bytes, camera_limits, camera_limits_to_bytes, camera_setups,
    camera_setups_to_bytes, paths, zone_headers, zone_headers_to_bytes, MapFile, Matrix, ZoneEvents,
};

fn rom() -> Option<ndsfs::Rom> {
    // Rust note: `?` works on Option too: `None` makes this function return `None` at once.
    let path = ndsfs::default_rom_path()?;
    Some(ndsfs::Rom::open(&path).expect("open the ROM"))
}

#[test]
fn every_zone_header_round_trips() {
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let table = &rom.narc(paths::ZONE_HEADERS).unwrap().files[0];
    let zones = zone_headers(table).unwrap();
    assert_eq!(zones.len(), 615);
    assert_eq!(&zone_headers_to_bytes(&zones), table);
    // Aspertia City (zone 427): script 854, story text 169 (CLAUDE.md), world matrix 0.
    assert_eq!((zones[427].scripts(), zones[427].text(), zones[427].matrix()), (854, 169, 0));
}

#[test]
fn every_camera_setup_and_limits_file_round_trips() {
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let table = &rom.narc(paths::CAMERA_SETUPS).unwrap().files[0];
    let setups = camera_setups(table).unwrap();
    assert_eq!(setups.len(), 45);
    assert_eq!(&camera_setups_to_bytes(&setups), table);
    // The default setup (538 zones): distance 237, pitch 0x25D8 (53.2°), fov 0x0E38 (20°).
    assert_eq!((setups[0].distance, setups[0].pitch, setups[0].fov), (237, 0x25D8, 0x0E38));
    let files = &rom.narc(paths::CAMERA_LIMITS).unwrap().files;
    assert_eq!(files.len(), 444);
    for (i, f) in files.iter().enumerate() {
        let limits = camera_limits(f).unwrap_or_else(|e| panic!("camera limits {i}: {e}"));
        assert_eq!(&camera_limits_to_bytes(&limits), f, "camera limits {i}");
    }
    let zones = zone_headers(&rom.narc(paths::ZONE_HEADERS).unwrap().files[0]).unwrap();
    // Aspertia's Pokémon Center (435): the Centers' camera setup 3 and its matrix's limits (13).
    assert_eq!((zones[435].camera_setup(), zones[435].camera_limits()), (3, Some(13)));
}

#[test]
fn every_camera_areas_file_round_trips() {
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let files = &rom.narc(paths::CAMERA_AREAS).unwrap().files;
    assert_eq!(files.len(), 8); // the game's (tools/data/camera.py GAME_AREA_FILES, codebuild camera_areas.rs)
    for (i, f) in files.iter().enumerate() {
        let areas = camera_areas(f).unwrap_or_else(|e| panic!("camera areas {i}: {e}"));
        assert_eq!(&camera_areas_to_bytes(&areas), f, "camera areas {i}");
    }
    // file 6: two one-row pitch blends, 9688 -> 3288 -> 1496, rectangles from tile (408, 441)
    let six = camera_areas(&files[6]).unwrap();
    assert_eq!(
        (six[0].x, six[0].z, six[0].pitch1, six[1].pitch2, six[1].functions),
        (408, 441, 9688, 1496, [1, 2, 3, 4])
    );
}

#[test]
fn every_matrix_round_trips() {
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let narc = rom.narc(paths::MATRICES).unwrap();
    for (i, f) in narc.files.iter().enumerate() {
        let m = Matrix::parse(f).unwrap_or_else(|e| panic!("matrix {i}: {e}"));
        assert_eq!(&m.to_bytes(), f, "matrix {i}");
    }
    let world = Matrix::parse(&narc.files[0]).unwrap();
    assert_eq!((world.width, world.height, world.zones.is_some()), (29, 27, true));
}

#[test]
fn every_map_file_round_trips() {
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let narc = rom.narc(paths::MAPS).unwrap();
    let mut kinds = std::collections::BTreeMap::new();
    for (i, f) in narc.files.iter().enumerate() {
        let m = MapFile::parse(f).unwrap_or_else(|e| panic!("map {i}: {e}"));
        assert_eq!(&m.to_bytes(), f, "map {i}");
        assert_eq!(&m.model[..4], b"BMD0", "map {i}");
        if &m.kind != b"NG" {
            // 32 x 32 tiles, except map 120 (64 x 64: see docs/MAP_STUDIO.md)
            let size = (m.permissions.width, m.permissions.height);
            assert!(size == (32, 32) || (i == 120 && size == (64, 64)), "map {i}: {size:?}");
        }
        *kinds.entry(m.kind_str()).or_insert(0) += 1;
    }
    let want: std::collections::BTreeMap<String, i32> = [("WB", 961), ("GC", 60), ("NG", 36), ("RD", 8)]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    assert_eq!(kinds, want);
}

#[test]
fn every_events_file_round_trips() {
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let narc = rom.narc(paths::EVENTS).unwrap();
    for (i, f) in narc.files.iter().enumerate() {
        let e = ZoneEvents::parse(f).unwrap_or_else(|e| panic!("events {i}: {e}"));
        assert_eq!(&e.to_bytes().unwrap(), f, "events {i}");
    }
}

/// The proof that `mapfmt::terrain` reads heights as the game does: the height it works out
/// under every character, warp, trigger and piece of furniture of every zone, against the
/// height stored for that thing in the zone's events file (1/16 tiles; a character's is fx32).
#[test]
fn heights_match_the_events() {
    use mapfmt::terrain::{TerrainTables, OVERLAY, UNIT_FX};
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let tables = TerrainTables::from_overlay(&rom.overlay(OVERLAY).unwrap()).unwrap();
    assert_eq!((tables.normals.len(), tables.distances.len()), (316, 1285));
    let zones = zone_headers(&rom.narc(paths::ZONE_HEADERS).unwrap().files[0]).unwrap();
    let (matrices, maps, events) = (
        rom.narc(paths::MATRICES).unwrap(),
        rom.narc(paths::MAPS).unwrap(),
        rom.narc(paths::EVENTS).unwrap(),
    );
    // Rust note: a HashMap as a cache: each map file is parsed once, the first time it's asked for.
    let mut cache: std::collections::HashMap<u32, Option<MapFile>> = std::collections::HashMap::new();
    // [within 1/64 unit, within 1 unit (1/16 tile), further off], and things with no ground to compare
    let (mut counts, mut no_ground) = ([0usize; 3], 0usize);
    for z in &zones {
        let (Some(mf), Some(ef)) =
            (matrices.files.get(z.matrix() as usize), events.files.get(z.events() as usize))
        else {
            continue;
        };
        let (Ok(matrix), Ok(ev)) = (Matrix::parse(mf), ZoneEvents::parse(ef)) else { continue };
        // (tile x, tile z, stored height in fx32)
        let mut things: Vec<(i32, i32, i32)> = Vec::new();
        things.extend(ev.furniture.iter().map(|f| (f.x as i32, f.z as i32, f.height * UNIT_FX)));
        things.extend(ev.npcs.iter().map(|n| (n.x as i32, n.z as i32, n.height)));
        things.extend(
            ev.warps
                .iter()
                .map(|w| ((w.x as i16 as i32) >> 4, (w.z as i16 as i32) >> 4, w.y as i16 as i32 * UNIT_FX)),
        );
        things.extend(ev.triggers.iter().map(|t| (t.x as i32, t.z as i32, t.height as i32 * UNIT_FX)));
        for (tx, tz, stored) in things {
            // Rust note: a closure called on the spot, so `?` can leave early with `None`.
            let found = (|| {
                if tx < 0 || tz < 0 {
                    return None;
                }
                let map = matrix.map_at(tx as usize / 32, tz as usize / 32)?;
                let m = cache
                    .entry(map)
                    .or_insert_with(|| maps.files.get(map as usize).and_then(|b| MapFile::parse(b).ok()))
                    .as_ref()?;
                if m.permissions.width != 32 {
                    return None;
                }
                let (x, z) = m.permissions.tile_centre(tx as usize % 32, tz as usize % 32);
                // a bridge map has two layers: the thing stands on one of them
                let layers = [Some(&m.permissions), m.second_layer.as_ref()];
                layers
                    .into_iter()
                    .flatten()
                    .filter_map(|g| g.height_at(Some(&tables), x, z))
                    .map(|h| (h - stored).abs())
                    .min()
            })();
            match found {
                None => no_ground += 1,
                Some(off) if off <= UNIT_FX / 64 => counts[0] += 1,
                Some(off) if off <= UNIT_FX => counts[1] += 1,
                Some(_) => counts[2] += 1,
            }
        }
    }
    eprintln!(
        "heights vs events: {} exact, {} within 1/16 tile, {} off, {} with no ground",
        counts[0], counts[1], counts[2], no_ground
    );
    let total: usize = counts.iter().sum();
    assert!(total > 7000, "only {total} things compared");
    // what's left over doesn't stand on the ground: doors in walls, things on tables, bridges
    assert!(counts[0] * 100 >= total * 88, "{counts:?}");
    assert!((counts[0] + counts[1]) * 100 >= total * 95, "{counts:?}");

    // Floccesy Ranch (zone 445): the raised field in its south-west block is 2.5 tiles up, as
    // measured in the game (the player's height there, 2026-11-28)
    let ranch = Matrix::parse(&matrices.files[zones[445].matrix() as usize]).unwrap();
    let block = MapFile::parse(&maps.files[ranch.map_at(0, 1).unwrap() as usize]).unwrap();
    let h = block.permissions.tile_height(Some(&tables), 6, 8).unwrap();
    assert!((h - 40 * UNIT_FX).abs() < UNIT_FX / 16, "{h}");
}

/// Every building pack (`a/2/2/5`, `a/2/2/6`) and the area table round-trip, and the zone →
/// area → pack chain finds the buildings map files place (docs/MAP_STUDIO.md "Buildings").
#[test]
fn building_packs_round_trip_and_match_the_zones() {
    use mapfmt::buildings::{areas, areas_to_bytes, PackKey, AREA_FILE, INDOOR_PACKS, OUTDOOR_PACKS};
    use mapfmt::BuildingPack;
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let mut packs = std::collections::HashMap::new();
    for (path, count) in [(OUTDOOR_PACKS, 70), (INDOOR_PACKS, 93)] {
        let narc = rom.narc(path).unwrap();
        assert_eq!(narc.files.len(), count, "{path}");
        let list: Vec<BuildingPack> = narc
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let p = BuildingPack::parse(f).unwrap_or_else(|e| panic!("{path} {i}: {e}"));
                assert_eq!(&p.to_bytes(), f, "{path} {i}");
                p
            })
            .collect();
        packs.insert(path, list);
    }
    let table = rom.file_by_path(AREA_FILE).unwrap();
    let areas = areas(table).unwrap();
    assert_eq!(areas.len(), 409);
    assert_eq!(&areas_to_bytes(&areas), table);
    // every area's texture set is its own number
    assert!(areas.iter().enumerate().all(|(i, a)| a.texture_set() as usize == i));

    let zones = zone_headers(&rom.narc(paths::ZONE_HEADERS).unwrap().files[0]).unwrap();
    let (matrices, maps) = (rom.narc(paths::MATRICES).unwrap(), rom.narc(paths::MAPS).unwrap());
    let (mut ok, mut bad) = (0, Vec::new());
    for (z, h) in zones.iter().enumerate() {
        let m = Matrix::parse(&matrices.files[h.matrix() as usize]).unwrap();
        let mut ids = std::collections::BTreeSet::new();
        for (k, &f) in m.maps.iter().enumerate() {
            let mine = m.zones.as_ref().is_none_or(|zs| zs[k] as usize == z);
            if f != mapfmt::matrix::NO_MAP && mine {
                ids.extend(
                    MapFile::parse(&maps.files[f as usize])
                        .unwrap()
                        .buildings
                        .iter()
                        .map(mapfmt::Building::id),
                );
            }
        }
        if ids.is_empty() {
            continue;
        }
        let key = PackKey::for_zone(&areas, h).unwrap();
        let p = &packs[key.packs_narc()][key.pack as usize];
        if ids.iter().all(|&id| p.find(id).is_some()) {
            ok += 1;
        } else {
            bad.push(z);
        }
    }
    // 4 zones place ids their pack lacks (the game draws nothing there)
    assert_eq!((ok, bad.clone()), (487, vec![239, 296, 437, 598]), "{bad:?}");
    // Floccesy Ranch (445): outdoor pack 53; Aspertia (427): 52
    assert_eq!(PackKey::for_zone(&areas, &zones[445]), Some(PackKey { outdoors: true, pack: 53 }));
    assert_eq!(PackKey::for_zone(&areas, &zones[427]), Some(PackKey { outdoors: true, pack: 52 }));
}

#[test]
fn every_zones_field_camera_builds_and_places_the_eye() {
    use mapfmt::fieldcam::{tile_centre, FieldCamera, FX};
    let Some(rom) = rom() else { return eprintln!("no ROM: skipped") };
    let zones = zone_headers(&rom.narc(paths::ZONE_HEADERS).unwrap().files[0]).unwrap();
    let setups = camera_setups(&rom.narc(paths::CAMERA_SETUPS).unwrap().files[0]).unwrap();
    let limits = &rom.narc(paths::CAMERA_LIMITS).unwrap().files;
    let areas = &rom.narc(paths::CAMERA_AREAS).unwrap().files;
    for (zone, header) in zones.iter().enumerate() {
        // Rust note: `find_map` stops at the first entry the closure answers with `Some`.
        let file = mapfmt::camera::GAME_ZONE_AREAS
            .iter()
            .find_map(|&(z, f)| (usize::from(z) == zone).then(|| areas[usize::from(f)].as_slice()));
        let mut cam = FieldCamera::for_zone(header, &setups, limits, file)
            .unwrap_or_else(|e| panic!("zone {zone}: {e}"));
        let shot = cam.follow([tile_centre(10), 0, tile_centre(10)]);
        // The eye is `distance` from the target (to the fx32 rounding of a unit vector), and
        // never below it (pitch 0 in setup 4, the fixed camera of zone 250: level).
        let d: f64 = (0..3).map(|i| f64::from(shot.eye[i] - shot.target[i]).powi(2)).sum::<f64>().sqrt();
        let want = f64::from(shot.pose.distance);
        assert!(
            (d - want).abs() <= want / 500.0 + 2.0 * f64::from(FX),
            "zone {zone}: eye {d} from the target, distance {want}"
        );
        assert!(shot.eye[1] >= shot.target[1], "zone {zone}: the eye is below the target");
    }
}
