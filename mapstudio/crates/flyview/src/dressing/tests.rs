use super::*;
use crate::vec3::sub;

#[test]
fn the_built_in_file_reads() {
    let f = RoomFile::parse(file::ROOM_JSON).expect("room.json");
    for p in &f.place {
        if let What::Part(name) = &p.what {
            assert!(f.parts.contains_key(name), "{name}");
        }
    }
}

/// The project's own ROM, or `$DUOTONE_BASE_ROM` (`None`: the test is skipped).
fn rom() -> Option<ndsfs::Rom<Vec<u8>>> {
    let path = std::env::var_os("DUOTONE_BASE_ROM").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../rom/base.nds"),
        std::path::PathBuf::from,
    );
    ndsfs::Rom::from_bytes(std::fs::read(path).ok()?).ok()
}

#[test]
fn the_room_is_built_from_the_game_and_the_feet_are_where_the_app_wants_them() {
    let Some(rom) = rom() else { return };
    let file = RoomFile::parse(file::ROOM_JSON).expect("room.json");
    let room = Room::gather(&rom, &file).expect("every part is in the ROM").dark();
    assert!(room.triangles() < 150_000, "{} triangles: too heavy for a phone", room.triangles());
    let wall = room.model.meshes.iter().flat_map(|m| &m.positions).filter(|p| p[2] < -80.0 && p[1] < 100.0);
    let (left, right) = wall.fold((0f32, 0f32), |(l, r), p| (l.min(p[0]), r.max(p[0])));
    for size in [(1920, 1080), (2400, 1080), (3440, 1440), (1280, 720)] {
        for turned in [0.0, 0.5, 1.0] {
            let v = room.view(turned, Framing { feet: [0.33, 0.65], zoom: 1.0 }, size);
            assert!((v.feet[0] - 0.33 * size.0 as f32).abs() < 0.5, "{:?}", v.feet);
            assert!((v.feet[1] - 0.65 * size.1 as f32).abs() < 0.5, "{:?}", v.feet);
            assert!(v.unit > 1.0);
            // the big curtain goes past both sides of the picture
            for (x, side) in [(left, -1.0), (right, 1.0)] {
                let c = v.camera.clip([x, 60.0, -88.0]);
                assert!(c[0] / c[3] * side > 1.02, "{size:?}, turned {turned}: the curtain ends at {x}");
            }
            // in the mirror it stands inside the glass, near its lower edge, smaller than on the stage
            let ([a, b, c, d], [x, y]) = (v.glass, v.mirrored_feet);
            let (left, right) = (a[0].max(d[0]), b[0].min(c[0]));
            let (top, bottom) = (a[1].max(b[1]), c[1].min(d[1]));
            assert!((0.3..0.7).contains(&((x - left) / (right - left))), "turned {turned}: {x}");
            assert!((0.8..0.95).contains(&((y - top) / (bottom - top))), "turned {turned}: {y}");
            assert!((0.4..0.7).contains(&(v.mirrored_unit / v.unit)), "{} of {}", v.mirrored_unit, v.unit);
            // the glass is a real four-sided thing, its left before its right, its top over its bottom
            let [a, b, c, d] = v.glass;
            assert!(a[0] < b[0] && d[0] < c[0] && a[1] < d[1] && b[1] < c[1], "{:?}", v.glass);
        }
    }
}

#[test]
fn lighting_stops_when_told() {
    let Some(rom) = rom() else { return };
    let file = RoomFile::parse(file::ROOM_JSON).expect("room.json");
    let asked = std::cell::Cell::new(0);
    let made = Room::gather(&rom, &file).expect("read").light(&|| {
        asked.set(asked.get() + 1);
        asked.get() < 5
    });
    assert!(made.is_none());
    assert_eq!(asked.get(), 5);
}

#[test]
fn the_stage_has_flat_sides_and_its_bulbs_stand_along_them() {
    let f = RoomFile::parse(file::ROOM_JSON).expect("room.json");
    let mut counts = Vec::new();
    for p in &f.place {
        counts.extend(match &p.what {
            What::Drum { sides, .. } | What::Ring { sides, .. } => Some(*sides),
            _ => p.round.map(|r| r.sides),
        });
        if let What::Drum { sides, .. } = &p.what {
            let (_, wall) = shapes::shape(&p.what).pop().expect("its side");
            let mut ways: Vec<_> = wall.normals.iter().map(|n| n.map(f32::to_bits)).collect();
            ways.dedup();
            assert_eq!(ways.len(), *sides, "one normal for each side");
            assert!(wall.normals.iter().any(|n| n[2] > 0.999), "a side, not a corner, is to the front");
        }
        if let Some(r) = p.round {
            let all = p.moves();
            assert_eq!(all.len(), r.sides * r.each);
            let gap = |a: V3, b: V3| crate::vec3::dot(sub(a, b), sub(a, b)).sqrt();
            let along = gap(all[0], all[1]);
            for side in all.chunks(r.each) {
                assert!(side.windows(2).all(|w| (gap(w[0], w[1]) - along).abs() < 0.01), "evenly spaced");
            }
            let corners = (0..r.sides).map(|k| shapes::corner(k, r.sides, r.radius, 0.0));
            assert!(
                corners.into_iter().all(|c| all.iter().all(|&b| gap(b, c) > along * 0.4)),
                "none on a corner"
            );
        }
    }
    assert!(counts.len() >= 5 && counts.iter().all(|&n| n == counts[0]), "every tier lines up: {counts:?}");
}
