//! The swarm's tests (the file's shape, the motion, the walls in the motion and the DS port's
//! vectors); the walls' own are in `walls.rs`.

use super::*;

fn ring(boss: bool) -> Ring {
    Ring { x: 10.5, z: 20.5, h: 2.0, count: 40, radius: 2.0, lift: 1.0, boss }
}

/// The effects file of `tests/fixtures/effects_bin.json` (written by Duotone's Python codec; the
/// reader's own tests are `effects_file`'s).
fn fixture_file() -> EffectsFile {
    EffectsFile::decode(&crate::effects_file::tests::fixture().0).unwrap()
}

fn group() -> Group {
    Group { x: 30.5, z: 40.5, h: 1.0, count: 7, roam: 5.0, lift: 1.8 }
}

#[test]
fn the_file_gives_the_zones_rings_groups_walls_and_letters() {
    let f = fixture_file();
    let r = Swarm::from_file(&f, &[221]).unwrap();
    // zone 221's ring: x 3, z 5, h -0.5, radius 170394 / 65536, the boss's (tiles from the fixed point)
    assert_eq!(r.rings.len(), 1);
    let ring = &r.rings[0];
    assert_eq!((ring.x, ring.z, ring.h, ring.count, ring.boss), (3.0, 5.0, -0.5, 40, true));
    assert!((ring.radius - 2.6).abs() < 1e-4);
    assert_eq!(r.groups.len(), 1);
    assert_eq!(r.walls.len(), 1);
    assert!(r.walls[0].blocked(-2, 3) && !r.walls[0].blocked(-1, 3) && r.walls[0].blocked(7, 3));
    // the letters as the game draws them: 16 colours, colour 0 see-through
    assert_eq!(r.pictures.frames.len(), 2);
    let px = &r.pictures.frames[1][0].rgba;
    assert_eq!(px[3], 0, "colour 0 see-through");
    // colour 1 of the palette, bytes 2-3: BGR555 0x0302 = red 2, green 24, blue 0 (5 bits widened)
    assert_eq!(&px[4..8], &[16, 198, 0, 255]);
    // zone 220 has nothing to draw (and no walls); a zone it doesn't list: none at all
    assert_eq!(Swarm::from_file(&f, &[220]).unwrap(), Swarm::default());
    assert_eq!(Swarm::from_file(&f, &[427, 70_000]).unwrap(), Swarm::default());
}

#[test]
fn too_many_unown_are_refused() {
    let mut f = fixture_file();
    f.zones.get_mut(&221).unwrap().rings[0].count = 999;
    assert!(Swarm::from_file(&f, &[221]).unwrap_err().contains("at most 200"));
}

#[test]
fn a_swarm_in_a_file_without_letters_is_refused() {
    let mut f = fixture_file();
    f.letters.frames.clear();
    let e = Swarm::from_file(&f, &[221]).unwrap_err();
    assert!(e.contains("no letters"), "{e}");
    assert_eq!(
        Swarm::from_file(&f, &[220]).unwrap(),
        Swarm::default(),
        "a zone with nothing to draw needs none"
    );
}

#[test]
fn a_group_stays_near_home_and_high() {
    // round its home within its roam and its Unown's circles; at its lift, give or take the
    // middle's rise and a bob (over the trees: nothing pushes it)
    let g = group();
    for f in 0..300 {
        let t = f as f32 * 0.1;
        for i in 0..g.count {
            let (p, ..) = group_unown_at(&g, 0, i, t, 26);
            let d = ((p[0] - g.x).powi(2) + (p[2] - g.z).powi(2)).sqrt();
            assert!(d <= g.roam * 2.0f32.sqrt() + 0.55, "{d} tiles from home at {t}");
            let up = p[1] - g.h - g.lift;
            assert!(up.abs() <= GROUP_RISE + GROUP_BOB + 1e-4, "{up} tiles off its lift at {t}");
        }
    }
}

#[test]
fn a_group_is_a_trail_along_its_middles_path() {
    // Unown i is where the middle was i trail steps ago, its own circle round that
    let g = group();
    for f in 0..200 {
        let t = f as f32 * 0.37;
        for i in 0..g.count {
            let (p, ..) = group_unown_at(&g, 2, i, t, 26);
            let [mx, mz, _] = group_middle(2, t - i as f32 * TRAIL_SECONDS);
            let off = (p[0] - g.x - mx * g.roam).hypot(p[2] - g.z - mz * g.roam);
            assert!((0.3 - 1e-4..=0.55 + 1e-4).contains(&off), "Unown {i} {off} off its trail at {t}");
        }
    }
}

#[test]
fn a_group_drifts_calmly() {
    // no lurch, no buzz: a frame's step is small and changes little from one frame to the next
    let g = group();
    let at = |i: usize, f: u32| group_unown_at(&g, 3, i, f as f32 / 60.0, 26).0;
    let (mut fastest, mut sharpest) = (0.0f32, 0.0f32);
    for f in 1..3600 {
        for i in 0..g.count {
            let (a, b, c) = (at(i, f - 1), at(i, f), at(i, f + 1));
            let v0: [f32; 3] = std::array::from_fn(|k| b[k] - a[k]);
            let v1: [f32; 3] = std::array::from_fn(|k| c[k] - b[k]);
            fastest = fastest.max(v1.iter().map(|v| v * v).sum::<f32>().sqrt());
            sharpest = sharpest.max((0..3).map(|k| (v1[k] - v0[k]).powi(2)).sum::<f32>().sqrt());
        }
    }
    // (roam 5: the middle at most ~3.7 tiles a second, the circle ~0.9: under 0.08 a frame)
    assert!(fastest < 0.08, "a step of {fastest} tiles a frame");
    assert!(sharpest < 0.002, "a turn of {sharpest} tiles a frame a frame");
}

#[test]
fn they_stay_round_their_ring() {
    let r = ring(true);
    for i in 0..r.count {
        for gone in [0.0, 3.3, 17.0] {
            let (c, near, letter, _) =
                unown_at(&r, 0, i, When { gone, spread: 1.0, t: gone }, [0.0, 1.0], 26);
            let d = ((c[0] - r.x).powi(2) + (c[2] - r.z).powi(2)).sqrt();
            assert!(d <= r.radius * 1.25 * 1.06 + 1e-3, "Unown {i} {d} tiles out");
            assert!(c[1] > r.h && c[1] < r.h + r.lift + 1.5, "height {}", c[1]);
            assert!((-1.0..=1.0).contains(&near) && letter < 26);
        }
    }
}

#[test]
fn a_stream_is_a_ribbon_one_behind_another() {
    // the boss's ring has 5 streams: Unown 0, 5, 10 ... are one stream, a gap apart
    let r = ring(true);
    let angle = |i: usize| {
        let (c, ..) = unown_at(&r, 0, i, When { gone: 0.0, spread: 1.0, t: 0.0 }, [0.0, 1.0], 26);
        ((c[2] - r.z) / DEPTH_SQUASH).atan2(c[0] - r.x)
    };
    let gap = |a: f32, b: f32| ((a - b + TAU * 1.5).rem_euclid(TAU) - TAU * 0.5).abs();
    for i in [0, 5, 10] {
        let g = gap(angle(i), angle(i + 5));
        assert!(
            (STREAM_GAP - 2.0 * STREAM_JITTER..=STREAM_GAP + 2.0 * STREAM_JITTER).contains(&g),
            "gap {g}"
        );
    }
}

#[test]
fn the_pace_is_the_speeds_integral() {
    let u = Unown { size: 0.6, keys: vec![] };
    assert_eq!(u.pace(2.0), (2.0, 1.0), "no keys: the ordinary pace");
    let u = Unown {
        size: 0.6,
        keys: vec![
            UnownKey { t: 1.0, speed: 1.0, spread: 1.0 },
            UnownKey { t: 3.0, speed: 3.0, spread: 0.5 },
        ],
    };
    assert!((u.pace(1.0).0 - 1.0).abs() < 1e-5);
    // 1 s at 1, then 2 s from 1 to 3 (an average of 2): 5
    assert!((u.pace(3.0).0 - 5.0).abs() < 1e-5);
    assert!((u.pace(2.0).1 - 0.75).abs() < 1e-5);
    // after the last key: on at 3
    assert!((u.pace(4.0).0 - 8.0).abs() < 1e-5);
    // never a jump: tiny steps give tiny changes
    for f in 0..400 {
        let t = f as f32 * 0.01;
        assert!((u.pace(t + 0.01).0 - u.pace(t).0).abs() < 0.04);
    }
}

#[test]
fn bad_keys_are_refused() {
    let u = Unown {
        size: 0.0,
        keys: vec![
            UnownKey { t: 2.0, speed: 1.0, spread: 1.0 },
            UnownKey { t: 1.0, speed: -1.0, spread: 1.0 },
        ],
    };
    assert_eq!(u.problems().len(), 3);
}

/// The test vectors the game's C++ port of this motion is checked against
/// (`tests/code/effects/swarm_vectors.json`, read by Duotone's `tests/test_effects_code.py`):
/// Unown of the trailer's two swarms' kinds (a boss's ring, a ruin's ring, roaming groups) at
/// set frames (60 a second, as the game's clock), with `near` from an eye due south, as the
/// field camera looks. `UPDATE_SWARM_VECTORS=1 cargo test` writes the file again; otherwise
/// this checks it still matches this file's motion (so the game and the flights can't drift).
#[test]
fn the_ds_ports_test_vectors_are_current() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/code/effects/swarm_vectors.json");
    let rings = [
        (0, Ring { x: 64.5, z: 86.5, h: 2.0, count: 44, radius: 2.6, lift: 1.4, boss: true }),
        (1, Ring { x: 60.5, z: 80.5, h: 2.0, count: 12, radius: 1.1, lift: 1.2, boss: false }),
        (13, Ring { x: 70.5, z: 90.5, h: 0.0, count: 12, radius: 1.1, lift: 1.2, boss: false }),
    ];
    let groups = [
        (0, Group { x: 30.5, z: 40.5, h: 1.0, count: 7, roam: 4.0, lift: 5.1 }),
        (5, Group { x: 12.5, z: 20.5, h: 0.5, count: 6, roam: 3.0, lift: 4.6 }),
    ];
    let frames = [0u32, 31, 82, 474, 3612, 36000];
    const LETTERS: usize = 26;
    let walls = [test_walls()];
    let pace = Unown { size: 0.6, keys: vec![] };
    let round = |v: f32| (v as f64 * 1000.0).round() / 1000.0;
    let mut out = Vec::new();
    for &f in &frames {
        let t = f as f32 / 60.0;
        for (ri, r) in &rings {
            for i in 0..r.count {
                let (c, near, letter, beat) = ring_unown(r, *ri, i, &pace, t, [0.0, 1.0], LETTERS, &walls);
                out.push(serde_json::json!({"kind": "ring", "ring": ri, "x": round(r.x), "z": round(r.z),
                    "h": round(r.h), "radius": round(r.radius), "lift": round(r.lift), "boss": r.boss,
                    "i": i, "frame": f, "pos": c.map(round), "near": round(near), "letter": letter,
                    "beat": round(beat)}));
            }
        }
        for (gi, g) in &groups {
            for (i, (c, letter, beat)) in group_unowns(g, *gi, t, LETTERS).into_iter().enumerate() {
                out.push(serde_json::json!({"kind": "group", "group": gi, "x": round(g.x), "z": round(g.z),
                    "h": round(g.h), "roam": round(g.roam), "lift": round(g.lift), "i": i, "frame": f,
                    "pos": c.map(round), "letter": letter, "beat": round(beat)}));
            }
        }
    }
    // wall_target itself, for goals near the pillars and the trees and all through the block
    // (up to 7 tiles deep: the open corner 7.8 away is not taken; nothing past 6.4)
    let mut targets = Vec::new();
    let mut target = |p: [f32; 2]| {
        let t = wall_target(&walls, p);
        targets.push(serde_json::json!({"p": p.map(round), "t": t.map(round)}));
    };
    for p in [[61.9, 84.5], [62.2, 84.5], [61.8, 83.8], [30.6, 40.5], [31.5, 45.0], [9.7, 20.0]] {
        target(p);
    }
    for z in 0..30 {
        for x in 0..30 {
            target([43.25 + x as f32 * 0.5, 59.25 + z as f32 * 0.5]);
        }
    }
    if std::env::var_os("UPDATE_SWARM_VECTORS").is_some() {
        let doc = serde_json::json!({
            "_doc": "Written by mapstudio flyview swarm/tests.rs (the_ds_ports_test_vectors_are_current, \
                     UPDATE_SWARM_VECTORS=1): Unown positions (tiles) the game's port \
                     (src/code/field/effects_motion.h) must match; tests/test_effects_code.py checks it.",
            "letters": LETTERS, "walls": walls[0], "vectors": out, "targets": targets});
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string(&doc).unwrap() + "\n").unwrap();
        return;
    }
    let file: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&path).expect("the vectors file (UPDATE_SWARM_VECTORS=1 writes it)"),
    )
    .unwrap();
    assert_eq!(
        serde_json::from_value::<Walls>(file["walls"].clone()).ok().as_ref(),
        Some(&walls[0]),
        "the walls changed: UPDATE_SWARM_VECTORS=1 cargo test writes them again"
    );
    assert_eq!(
        file["targets"].as_array().map(Vec::len),
        Some(targets.len()),
        "the targets changed: UPDATE_SWARM_VECTORS=1 cargo test writes them again"
    );
    for (a, b) in file["targets"].as_array().unwrap().iter().zip(&targets) {
        let near = |k: &str| {
            a[k].as_array()
                .unwrap()
                .iter()
                .zip(b[k].as_array().unwrap())
                .all(|(x, y)| (x.as_f64().unwrap() - y.as_f64().unwrap()).abs() <= 0.0015)
        };
        assert!(near("p") && near("t"), "target {a} in the file, {b} now: UPDATE_SWARM_VECTORS=1 cargo test");
    }
    let had = file["vectors"].as_array().unwrap();
    assert_eq!(
        had.len(),
        out.len(),
        "the vectors changed: UPDATE_SWARM_VECTORS=1 cargo test writes them again"
    );
    // (a thousandth of a tile: libm's sines may differ in the last place between computers)
    let close = |a: &serde_json::Value, b: &serde_json::Value| match (a.as_f64(), b.as_f64()) {
        (Some(x), Some(y)) => (x - y).abs() <= 0.0015,
        _ => a == b,
    };
    for (a, b) in had.iter().zip(&out) {
        for (k, v) in b.as_object().unwrap() {
            let w = &a[k];
            let same = match (v.as_array(), w.as_array()) {
                (Some(p), Some(q)) => p.iter().zip(q).all(|(x, y)| close(x, y)),
                _ => close(v, w),
            };
            assert!(same, "{k}: {w} in the file, {v} now ({b}): UPDATE_SWARM_VECTORS=1 cargo test");
        }
    }
}

/// The vectors' wall map (tiles 0..80 across, 10..100 down): the boss ring's four inner
/// pillars and the two ruin rings' own pillars, a band of trees from the tile past group 0's
/// home and a wall along group 5's (which the groups fly over: their vectors show the walls
/// don't move them), and a 14 x 14 block (44..58, 60..74) with its first tile open, for goals
/// deep in a wall (the targets' vectors).
fn test_walls() -> Walls {
    let (x0, z0, w, h) = (0, 10, 80, 90);
    let blocked = |x: i32, z: i32| {
        [(62, 84), (66, 84), (62, 88), (66, 88), (60, 80), (70, 90)].contains(&(x, z))
            || ((31..40).contains(&x) && (30..50).contains(&z))
            || (x < 10 && (12..30).contains(&z))
            || ((44..58).contains(&x) && (60..74).contains(&z) && (x, z) != (44, 60))
    };
    let rows = (z0..z0 + h as i32)
        .map(|z| (x0..x0 + w as i32).map(|x| if blocked(x, z) { '#' } else { '.' }).collect())
        .collect();
    Walls { x: x0, z: z0, w, h, rows }
}

/// How far inside a blocked tile `p` is (0 = not in one).
fn depth_in(walls: &Walls, p: [f32; 2]) -> f32 {
    let (tx, tz) = (p[0].floor() as i32, p[1].floor() as i32);
    if !walls.blocked(tx, tz) {
        return 0.0;
    }
    let (fx, fz) = (p[0] - tx as f32, p[1] - tz as f32);
    fx.min(1.0 - fx).min(fz).min(1.0 - fz)
}

#[test]
fn the_boss_ring_flows_round_its_pillars() {
    // without walls some Unown cross the pillars; with them none is inside one (beyond a
    // sliver while it bends round), and each still stays near its orbit
    let walls = [test_walls()];
    let r = Ring { x: 64.5, z: 86.5, h: 2.0, count: 44, radius: 2.6, lift: 1.4, boss: true };
    let pace = Unown { size: 0.6, keys: vec![] };
    let (mut crossed, mut worst) = (0, 0.0f32);
    for f in (600..1800).step_by(7) {
        let t = f as f32 / 60.0;
        for i in 0..r.count {
            let (bare, ..) = unown_at(&r, 0, i, When { gone: t, spread: 1.0, t }, [0.0, 1.0], 26);
            crossed += (depth_in(&walls[0], [bare[0], bare[2]]) > 0.0) as usize;
            let (c, ..) = ring_unown(&r, 0, i, &pace, t, [0.0, 1.0], 26, &walls);
            worst = worst.max(depth_in(&walls[0], [c[0], c[2]]));
            assert!((c[0] - bare[0]).hypot(c[2] - bare[2]) < 1.6, "pushed far off its orbit");
        }
    }
    assert!(crossed > 20, "the test's pillars aren't in the ring's way ({crossed})");
    assert!(worst < 0.1, "a Unown {worst} tiles inside a pillar");
}

#[test]
fn a_push_eases_and_the_window_matches_frame_by_frame() {
    // the game keeps each push from frame to frame; worked out again from the window before,
    // it comes out the same
    let walls = [test_walls()];
    let r = Ring { x: 64.5, z: 86.5, h: 2.0, count: 44, radius: 2.6, lift: 1.4, boss: true };
    let pace = Unown { size: 0.6, keys: vec![] };
    for i in [0, 7, 23] {
        let mut v = [0.0f32; 2];
        for f in 0..=900u32 {
            let t = f as f32 / FPS;
            let (g, ..) = unown_at(&r, 0, i, When { gone: t, spread: 1.0, t }, [0.0, 1.0], 26);
            let tg = wall_target(&walls, [g[0], g[2]]);
            v = if f == 0 {
                tg
            } else {
                [v[0] + (tg[0] - v[0]) * UNOWN_EASE, v[1] + (tg[1] - v[1]) * UNOWN_EASE]
            };
            if f % 150 == 0 && f > 0 {
                let (c, ..) = ring_unown(&r, 0, i, &pace, t, [0.0, 1.0], 26, &walls);
                assert!((c[0] - g[0] - v[0]).abs() < 0.01 && (c[2] - g[2] - v[1]).abs() < 0.01);
            }
        }
    }
}

#[test]
fn no_walls_no_push() {
    let r = ring(true);
    let pace = Unown { size: 0.6, keys: vec![] };
    for i in 0..r.count {
        let (c, ..) = ring_unown(&r, 0, i, &pace, 7.0, [0.0, 1.0], 26, &[]);
        assert_eq!(c, unown_at(&r, 0, i, When { gone: 7.0, spread: 1.0, t: 7.0 }, [0.0, 1.0], 26).0);
    }
}

#[test]
fn the_model_has_a_quad_per_unown_in_view() {
    let pic = Arc::new(Texture { name: "u".into(), width: 32, height: 32, rgba: vec![255; 32 * 32 * 4] });
    let pics = Pictures { frames: vec![[pic.clone(), pic.clone()], [pic.clone(), pic]] };
    let mut swarm =
        Swarm { rings: vec![ring(true), ring(false)], groups: vec![group()], walls: vec![], pictures: pics };
    let u = Unown { size: 0.6, keys: vec![] };
    // the eye far off: none shrinks away for being too near
    let m = unown_model(&u, &swarm, 1.0, [0.0, 2000.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let quads: usize = m.meshes.iter().map(|me| me.indices.len() / 6).sum();
    assert_eq!(quads, 80 + 7);
    assert_eq!(m.textures.len(), 4);
    swarm.pictures = Pictures::default();
    assert!(unown_model(&u, &swarm, 1.0, [0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]).meshes.is_empty());
}
