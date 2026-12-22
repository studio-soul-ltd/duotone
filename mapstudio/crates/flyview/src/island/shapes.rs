//! Our own stand-in shapes for the island's kit (the house's panels, the farm's bed, mounds,
//! rocks, pillars, ore spreads, domes, stumps, ground tiles): the mesh builders
//! [`super::kit::Kit`] draws a part with until a Blockbench model replaces it. Moved out of
//! kit.rs (the ore piece's review, finding 3), which keeps the kit file's format, the loading and
//! the lookups.

use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::vec3::V3;

/// One quad: its corners, its normal and its corners' picture coordinates.
type Quad = ([V3; 4], V3, [[f32; 2]; 4]);

/// A model of quads, all with one picture.
fn quads(name: &str, pic: Texture, faces: &[Quad], colour: [f32; 4]) -> Model {
    let mut m = Mesh { material: 0, ..Default::default() };
    for (corners, n, uvs) in faces {
        let base = m.positions.len() as u32;
        for (c, uv) in corners.iter().zip(uvs) {
            m.positions.push(*c);
            m.normals.push(*n);
            m.uvs.push(*uv);
            m.colors.push(colour);
        }
        m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let material = Material { name: name.into(), texture: Some(0), ..Default::default() };
    Model { meshes: vec![m], materials: vec![material], textures: vec![pic] }
}

/// A box `w` × `d` (world units, centred) and `h` high: four sides and a top, the sides a
/// little darker. Its picture repeats every tile.
fn box_faces(w: f32, d: f32, h: f32) -> Vec<Quad> {
    let (x0, x1, z0, z1) = (-w / 2.0, w / 2.0, -d / 2.0, d / 2.0);
    let t = TILE_UNITS;
    let uv = |a: f32, b: f32| [[0.0, b / t], [a / t, b / t], [a / t, 0.0], [0.0, 0.0]];
    vec![
        ([[x0, 0.0, z1], [x1, 0.0, z1], [x1, h, z1], [x0, h, z1]], [0.0, 0.0, 1.0], uv(w, h)),
        ([[x1, 0.0, z0], [x0, 0.0, z0], [x0, h, z0], [x1, h, z0]], [0.0, 0.0, -1.0], uv(w, h)),
        ([[x0, 0.0, z0], [x0, 0.0, z1], [x0, h, z1], [x0, h, z0]], [-1.0, 0.0, 0.0], uv(d, h)),
        ([[x1, 0.0, z1], [x1, 0.0, z0], [x1, h, z0], [x1, h, z1]], [1.0, 0.0, 0.0], uv(d, h)),
        ([[x0, h, z1], [x1, h, z1], [x1, h, z0], [x0, h, z0]], [0.0, 1.0, 0.0], uv(w, d)),
    ]
}

/// A plain coloured box (a stand-in).
pub(super) fn plain_box(name: &str, w: f32, d: f32, h: f32, colour: [u8; 3]) -> Model {
    let pic = super::place::picture(name, 2, 2, |_, _| [colour[0], colour[1], colour[2], 255]);
    quads(name, pic, &box_faces(w, d, h), [1.0; 4])
}

/// A fence panel: one tile along x, `high` tiles up, through the tile's middle (both sides
/// drawn: a material's default).
pub(super) fn panel(pic: Texture, high: f32) -> Model {
    let (h, w) = (high * TILE_UNITS, TILE_UNITS / 2.0);
    let face = (
        [[-w, 0.0, 0.0], [w, 0.0, 0.0], [w, h, 0.0], [-w, h, 0.0]],
        [0.0, 0.0, 1.0],
        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    );
    quads("fence", pic, &[face], [1.0; 4])
}

/// A raised flower bed: 0.8 of a tile square, a quarter of a tile high, `side` round it and
/// `top` (the flowers) over it.
pub(super) fn bed(side: Texture, top: Texture) -> Model {
    let s = 0.8 * TILE_UNITS;
    let h = 0.25 * TILE_UNITS;
    let faces = box_faces(s, s, h);
    let mut m = quads("bed side", side, &faces[..4], [0.9, 0.9, 0.9, 1.0]);
    let (corners, n, _) = faces[4];
    // the flowers: the whole picture over the top, a hair above the sides' top edge
    let lifted = corners.map(|c| [c[0], c[1] + 0.3, c[2]]);
    merge(
        &mut m,
        quads("bed top", top, &[(lifted, n, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])], [1.0; 4]),
    );
    m
}

/// Adds `b`'s meshes, materials and pictures to `a` (their numbers moved past `a`'s).
fn merge(a: &mut Model, b: Model) {
    let (moff, toff) = (a.materials.len(), a.textures.len());
    a.textures.extend(b.textures);
    a.materials.extend(b.materials.into_iter().map(|mut m| {
        m.texture = m.texture.map(|t| t + toff);
        m
    }));
    a.meshes.extend(b.meshes.into_iter().map(|mut x| {
        x.material += moff;
        x
    }));
}

/// A rocky mound `size` tiles square with a dark mouth on its south side (the mine: the game
/// has no cave mouth that stands alone).
pub(super) fn mound(rock: Texture, size: u16) -> Model {
    let r = size as f32 * TILE_UNITS / 2.0;
    let h = r * 0.9;
    let mut m = dome("mound", rock, r, h);
    // the mouth: a dark arch standing just out of the mound's south side
    let dark = super::place::picture("mouth", 2, 2, |_, _| [24, 20, 26, 255]);
    let (mw, mh, z) = (r * 0.8, h * 0.5, r * 1.02);
    let mouth = quads(
        "mouth",
        dark,
        &[(
            [[-mw / 2.0, 0.0, z], [mw / 2.0, 0.0, z], [mw / 2.0, mh, z], [-mw / 2.0, mh, z]],
            [0.0, 0.0, 1.0],
            [[0.0; 2]; 4],
        )],
        [1.0; 4],
    );
    merge(&mut m, mouth);
    m
}

/// A rock of the land: a rough dome `size` tiles across, `high` times as tall as wide.
pub(super) fn rock_dome(rock: Texture, size: f32, high: f32) -> Model {
    let r = size * TILE_UNITS / 2.0;
    dome("rock", rock, r, r * 2.0 * high)
}

/// A pillar of rock a tile across and `high` tiles tall: a tall, narrow dome (an ore stone, seen
/// over the forest's crowns).
pub(super) fn pillar(rock: Texture, high: f32) -> Model {
    dome("pillar", rock, TILE_UNITS * 0.45, high * TILE_UNITS)
}

/// `m` (a dome: a rock, a pillar) with veins of `colour` across it: three slanting ribbons of
/// plain colour laid just over its surface, so the ore reads at a glance whatever the rock's
/// picture (nothing when `None`).
pub(super) fn with_streaks(mut m: Model, colour: Option<[u8; 3]>) -> Model {
    const AROUND: usize = 24;
    const VEINS: [f32; 3] = [0.18, 0.47, 0.76];
    let Some(c) = colour else { return m };
    let all = m.meshes.iter().flat_map(|mesh| mesh.positions.iter());
    let (r, h) = all.fold((0.0f32, 0.0f32), |(r, h), p| (r.max(p[0].hypot(p[2])), h.max(p[1])));
    if r <= 0.0 || h <= 0.0 {
        return m;
    }
    // (a point of the dome at height fraction `t`, angle `a` round it, a little outside)
    let at = |t: f32, a: f32| {
        let t = t.clamp(0.0, 0.97);
        let ring = (1.0 - t * t).sqrt() * r * 1.04;
        let (s, c) = a.sin_cos();
        [c * ring, t * h, s * ring]
    };
    let mut faces: Vec<Quad> = Vec::new();
    for (k, &mid) in VEINS.iter().enumerate() {
        let width = 0.11 - 0.02 * k as f32;
        for j in 0..AROUND {
            let (a0, a1) = (
                j as f32 / AROUND as f32 * std::f32::consts::TAU,
                (j + 1) as f32 / AROUND as f32 * std::f32::consts::TAU,
            );
            // (slanting: the vein climbs one way round and falls the other)
            let (t0, t1) = (mid + 0.12 * (a0 + k as f32).sin(), mid + 0.12 * (a1 + k as f32).sin());
            let corners = [at(t0 - width, a0), at(t1 - width, a1), at(t1 + width, a1), at(t0 + width, a0)];
            let n = [a0.cos(), 0.4, a0.sin()];
            faces.push((corners, n, [[0.0; 2]; 4]));
        }
    }
    let pic = super::place::picture("vein", 2, 2, move |_, _| [c[0], c[1], c[2], 255]);
    merge(&mut m, quads("vein", pic, &faces, [1.0; 4]));
    m
}

/// Flat cracks and streaks on the ground round the middle, out to `radius` tiles past its own
/// tile (a node's size), wide enough to show between the trees round it: quads laid out from
/// the middle like spokes, in pairs pointing opposite ways (so the middle stays the middle when
/// [`settle`] centres it), cracks in `crack`, every third pair in `streak`, a little above the
/// ground. Their own colours; no picture.
pub(super) fn spread(radius: f32, crack: [u8; 3], streak: [u8; 3]) -> Model {
    const PAIRS: usize = 7;
    const ABOVE: f32 = 0.3;
    let r = (radius + 0.5) * TILE_UNITS;
    let (mut cracks, mut streaks): (Vec<Quad>, Vec<Quad>) = (Vec::new(), Vec::new());
    for k in 0..PAIRS {
        let a = k as f32 / PAIRS as f32 * std::f32::consts::PI + 0.25 * (k as f32 * 1.7).sin();
        let is_streak = k % 3 == 0;
        let (near, far) = (TILE_UNITS * 0.3, r * (0.8 + 0.2 * ((k * 5 % 7) as f32 / 6.0)));
        // (wide at the middle, narrowing out: a crack, not a road)
        let (w_near, w_far) = if is_streak { (6.0, 3.0) } else { (4.5, 2.0) };
        for a in [a, a + std::f32::consts::PI] {
            let (s, c) = a.sin_cos();
            let side = |w: f32| (-s * w / 2.0, c * w / 2.0);
            let ((nx0, nz0), (nx1, nz1)) = (side(w_near), side(w_far));
            let (x0, z0, x1, z1) = (c * near, s * near, c * far, s * far);
            let quad: Quad = (
                [
                    [x0 - nx0, ABOVE, z0 - nz0],
                    [x0 + nx0, ABOVE, z0 + nz0],
                    [x1 + nx1, ABOVE, z1 + nz1],
                    [x1 - nx1, ABOVE, z1 - nz1],
                ],
                [0.0, 1.0, 0.0],
                [[0.0; 2]; 4],
            );
            if is_streak {
                streaks.push(quad);
            } else {
                cracks.push(quad);
            }
        }
    }
    let plain = |colour: [u8; 3]| {
        super::place::picture("spread", 2, 2, move |_, _| [colour[0], colour[1], colour[2], 255])
    };
    let mut m = quads("spread crack", plain(crack), &cracks, [1.0; 4]);
    merge(&mut m, quads("spread streak", plain(streak), &streaks, [1.0; 4]));
    m
}

/// A dome of radius `r` and height `h` (world units), a little wobbly, in `pic`.
fn dome(name: &str, pic: Texture, r: f32, h: f32) -> Model {
    const AROUND: usize = 16;
    const RINGS: usize = 5;
    let mut mesh = Mesh { material: 0, ..Default::default() };
    for j in 0..=RINGS {
        let a = j as f32 / RINGS as f32 * std::f32::consts::FRAC_PI_2;
        let (ring, y) = (a.cos(), a.sin() * h);
        for k in 0..=AROUND {
            let b = k as f32 / AROUND as f32 * std::f32::consts::TAU;
            let wob = 1.0 + 0.08 * (b * 3.0 + j as f32).sin();
            let (x, z) = (b.cos() * r * ring * wob, b.sin() * r * ring * wob);
            mesh.positions.push([x, y, z]);
            mesh.normals.push(crate::vec3::norm([x / r, y / h, z / r]));
            mesh.uvs.push([k as f32 / 4.0, j as f32 / 2.0]);
            mesh.colors.push([1.0; 4]);
        }
    }
    let w = (AROUND + 1) as u32;
    for j in 0..RINGS as u32 {
        for k in 0..AROUND as u32 {
            let a = j * w + k;
            mesh.indices.extend_from_slice(&[a, a + w, a + w + 1, a, a + w + 1, a + 1]);
        }
    }
    Model {
        meshes: vec![mesh],
        materials: vec![Material { name: name.into(), texture: Some(0), ..Default::default() }],
        textures: vec![pic],
    }
}

/// How brown a stump's bark and rings are drawn (the picture's colours times this).
const STUMP_TINT: [f32; 4] = [0.72, 0.52, 0.34, 1.0];

/// An old stump: a short trunk (a 10-sided tube) with a flat top, in `bark` browned.
pub(super) fn stump(bark: Texture) -> Model {
    const AROUND: usize = 10;
    let (r, h) = (TILE_UNITS * 0.35, 8.0);
    let mut mesh = Mesh { material: 0, ..Default::default() };
    for k in 0..=AROUND {
        let b = k as f32 / AROUND as f32 * std::f32::consts::TAU;
        let (x, z) = (b.cos() * r, b.sin() * r);
        for y in [0.0, h] {
            mesh.positions.push([x, y, z]);
            mesh.normals.push([b.cos(), 0.0, b.sin()]);
            mesh.uvs.push([k as f32 / 2.0, y / h]);
            mesh.colors.push(STUMP_TINT);
        }
    }
    for k in 0..AROUND as u32 {
        let a = 2 * k;
        mesh.indices.extend_from_slice(&[a, a + 1, a + 3, a, a + 3, a + 2]);
    }
    // the top: a fan round its middle, lighter (the cut wood)
    let middle = mesh.positions.len() as u32;
    mesh.positions.push([0.0, h, 0.0]);
    mesh.normals.push([0.0, 1.0, 0.0]);
    mesh.uvs.push([0.5, 0.5]);
    let top = [STUMP_TINT[0] * 1.3, STUMP_TINT[1] * 1.3, STUMP_TINT[2] * 1.3, 1.0];
    mesh.colors.push(top);
    for k in 0..=AROUND {
        let b = k as f32 / AROUND as f32 * std::f32::consts::TAU;
        mesh.positions.push([b.cos() * r, h, b.sin() * r]);
        mesh.normals.push([0.0, 1.0, 0.0]);
        mesh.uvs.push([0.5 + 0.5 * b.cos(), 0.5 + 0.5 * b.sin()]);
        mesh.colors.push(top);
    }
    for k in 0..AROUND as u32 {
        mesh.indices.extend_from_slice(&[middle, middle + 2 + k, middle + 1 + k]);
    }
    Model {
        meshes: vec![mesh],
        materials: vec![Material { name: "stump".into(), texture: Some(0), ..Default::default() }],
        textures: vec![bark],
    }
}

/// A flat tile (lifted off the grass by [`settle`]).
pub(super) fn flat_tile(pic: Texture) -> Model {
    let w = TILE_UNITS / 2.0;
    let y = 0.0;
    let face = (
        [[-w, y, w], [w, y, w], [w, y, -w], [-w, y, -w]],
        [0.0, 1.0, 0.0],
        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    );
    quads("tile", pic, &[face], [1.0; 4])
}

/// `m` (a tree, a bush) with fruit of `colour` hanging round the top of it: a ring of small
/// plain-coloured cubes just outside its crown, so a tree's Apricorns read at a glance whatever
/// the game's leaves (nothing when `None`).
pub(super) fn with_fruit(mut m: Model, colour: Option<[u8; 3]>) -> Model {
    const FRUIT: usize = 7;
    let Some(c) = colour else { return m };
    let Some((lo, hi)) = super::kit::extent(&m) else { return m };
    let (cx, cz) = ((lo[0] + hi[0]) / 2.0, (lo[2] + hi[2]) / 2.0);
    let r = ((hi[0] - lo[0]).min(hi[2] - lo[2]) / 2.0) * 0.8;
    let s = (TILE_UNITS * 0.16).min(r * 0.5).max(1.0);
    let mut faces: Vec<Quad> = Vec::new();
    for k in 0..FRUIT {
        let a = k as f32 / FRUIT as f32 * std::f32::consts::TAU + 0.4;
        // (two heights, alternately: the crown's lower and middle thirds)
        let y = lo[1] + (hi[1] - lo[1]) * if k % 2 == 0 { 0.45 } else { 0.62 };
        let (x, z) = (cx + a.cos() * r, cz + a.sin() * r);
        for (corners, n, uv) in box_faces(s, s, s) {
            faces.push((corners.map(|p| [p[0] + x, p[1] + y, p[2] + z]), n, uv));
        }
    }
    let pic = super::place::picture("fruit", 2, 2, move |_, _| [c[0], c[1], c[2], 255]);
    merge(&mut m, quads("fruit", pic, &faces, [1.0; 4]));
    m
}

/// A leafy bush: a low dome `size` tiles across in `leaves`.
pub(super) fn bush(leaves: Texture, size: f32) -> Model {
    let r = size * TILE_UNITS / 2.0;
    dome("bush", leaves, r, r * 1.1)
}

/// A block `size` tiles across and deep, `high` tiles high, in `pic` tinted `tint`, with a band
/// of `band` round the top of its sides (a crate's lid, a workshop's sign).
pub(super) fn block(pic: Texture, size: [f32; 2], high: f32, tint: [u8; 3], band: Option<[u8; 3]>) -> Model {
    let (w, d, h) = (size[0] * TILE_UNITS, size[1] * TILE_UNITS, high * TILE_UNITS);
    let shade = |k: u8| f32::from(k) / 255.0;
    let mut m =
        quads("block", pic, &box_faces(w, d, h), [shade(tint[0]), shade(tint[1]), shade(tint[2]), 1.0]);
    if let Some(c) = band {
        // a hair outside the sides, the top fifth of them
        let (bw, bd, bh) = (w + 0.6, d + 0.6, h * 0.2);
        let faces: Vec<Quad> = box_faces(bw, bd, bh)[..4]
            .iter()
            .map(|(corners, n, uv)| (corners.map(|p| [p[0], p[1] + h * 0.72, p[2]]), *n, *uv))
            .collect();
        let pic = super::place::picture("band", 2, 2, move |_, _| [c[0], c[1], c[2], 255]);
        merge(&mut m, quads("band", pic, &faces, [1.0; 4]));
    }
    m
}
