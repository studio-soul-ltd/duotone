//! The room's plain shapes: what the game has no model for, with the game's pictures on it (the
//! stage, the big curtain, the mirror's frame), and light itself (a lamp's glow, the beam).

use super::file::What;
use crate::model::{push_quad, Mesh, Texture};
use crate::vec3::{add, cross, mul, norm, sub, V3};
use std::f32::consts::TAU;

/// A shape's meshes, each with the picture it wants.
pub(super) enum Picture<'a> {
    /// One of the file's, repeating.
    Named(&'a str),
    /// None: plain colours.
    None,
}

/// The meshes of `what` ([`What::Part`] has none here).
pub(super) fn shape(what: &What) -> Vec<(Picture<'_>, Mesh)> {
    use Picture::Named;
    match what {
        What::Part(_) => Vec::new(),
        What::Floor { picture, size, repeat } => {
            let [w, d] = size.map(|s| s / 2.0);
            let mut m = Mesh::default();
            let uv = |x: f32, z: f32| [x / repeat[0], z / repeat[1]];
            push_quad(
                &mut m,
                [[-w, 0.0, d], [w, 0.0, d], [w, 0.0, -d], [-w, 0.0, -d]],
                [0.0, 1.0, 0.0],
                [1.0; 4],
                [uv(-w, d), uv(w, d), uv(w, -d), uv(-w, -d)],
            );
            vec![(Named(picture), m)]
        }
        What::Cloth { picture, size, folds, deep, repeat } => {
            vec![(Named(picture), cloth(*size, *folds, *deep, *repeat))]
        }
        What::Drum { top, side, sides, radius, high, repeat, side_repeat } => {
            let mut disc = Mesh::default();
            let up = [0.0, 1.0, 0.0];
            let uv = |p: V3| [p[0] / repeat[0], p[2] / repeat[1]];
            for k in 0..*sides {
                let (a, b) = (corner(k, *sides, *radius, *high), corner(k + 1, *sides, *radius, *high));
                let c = [0.0, *high, 0.0];
                triangle(&mut disc, [c, b, a], [up; 3], [uv(c), uv(b), uv(a)]);
            }
            vec![(Named(top), disc), (Named(side), wall(*sides, *radius, *high, *side_repeat, 1.0))]
        }
        What::Ring { picture, sides, inner, outer, high } => {
            let mut m = wall(*sides, *outer, *high, [*high, *high], 1.0);
            join(&mut m, wall(*sides, *inner, *high, [*high, *high], -1.0));
            // (the picture runs along each side in its own size: the corners are mitred, not stretched)
            let wide = outer - inner;
            let along = |r: f32| (std::f32::consts::PI / *sides as f32).sin() * r / wide;
            let (o, i) = (along(*outer), along(*inner));
            for k in 0..*sides {
                let at = |k, r| corner(k, *sides, r, *high);
                push_quad(
                    &mut m,
                    [at(k + 1, *outer), at(k, *outer), at(k, *inner), at(k + 1, *inner)],
                    [0.0, 1.0, 0.0],
                    [1.0; 4],
                    [[o, 1.0], [-o, 1.0], [-i, 0.0], [i, 0.0]],
                );
            }
            vec![(Named(picture), m)]
        }
        What::Frame { picture, size, wide, deep } => {
            let ([w, h], b) = ([size[0] / 2.0, size[1]], *wide);
            let mut m = Mesh::default();
            for (x, y, sx, sy) in [
                (-w + b / 2.0, 0.0, b, h),
                (w - b / 2.0, 0.0, b, h),
                (0.0, 0.0, 2.0 * w - 2.0 * b, b),
                (0.0, h - b, 2.0 * w - 2.0 * b, b),
            ] {
                let mut bar = solid([sx, sy, *deep]);
                bar.positions.iter_mut().for_each(|p| *p = add(*p, [x, y, 0.0]));
                join(&mut m, bar);
            }
            vec![(Named(picture), m)]
        }
        What::Halo { colour, radius } => {
            let mut m = Mesh::default();
            let c = |a: f32| [colour[0], colour[1], colour[2], a];
            // three rings of falling strength: one straight fall from the middle looks like a cone
            let steps = [(0.0, 0.85), (0.22, 0.5), (0.5, 0.17), (1.0, 0.0)];
            for w in steps.windows(2) {
                for k in 0..24 {
                    let at = |k: usize, r: f32| {
                        let (s, c) = (TAU * k as f32 / 24.0).sin_cos();
                        [c * r * radius, s * r * radius, 0.0]
                    };
                    let corners = [at(k, w[0].0), at(k, w[1].0), at(k + 1, w[1].0), at(k + 1, w[0].0)];
                    push_quad(&mut m, corners, [0.0, 0.0, 1.0], c(w[0].1), [[0.0; 2]; 4]);
                    let n = m.colors.len();
                    m.colors[n - 3] = c(w[1].1);
                    m.colors[n - 2] = c(w[1].1);
                }
            }
            vec![(Picture::None, m)]
        }
        What::Beam { colour, top, radius } => vec![(Picture::None, beam(*colour, *top, *radius))],
        What::Shade { size, dark } => {
            let mut m = Mesh::default();
            for (inner, outer, a, b) in [(0.0, 0.5, *dark, *dark * 0.6), (0.5, 1.0, *dark * 0.6, 0.0)] {
                for k in 0..32 {
                    let at = |k: usize, r: f32| {
                        let (s, c) = (TAU * k as f32 / 32.0).sin_cos();
                        [c * r * size[0], 0.0, s * r * size[1]]
                    };
                    let corners = [at(k + 1, inner), at(k + 1, outer), at(k, outer), at(k, inner)];
                    push_quad(&mut m, corners, [0.0, 1.0, 0.0], [0.05, 0.02, 0.08, a], [[0.0; 2]; 4]);
                    let n = m.colors.len();
                    m.colors[n - 3][3] = b;
                    m.colors[n - 2][3] = b;
                }
            }
            vec![(Picture::None, m)]
        }
    }
}

/// Corner `k` of a platform of so many sides, `radius` from its middle. The middle of a side, not a
/// corner, is to the front (+z).
pub(super) fn corner(k: usize, sides: usize, radius: f32, y: f32) -> V3 {
    let (s, c) = (TAU * ((k % sides) as f32 - 0.5) / sides as f32 + TAU / 4.0).sin_cos();
    [c * radius, y, s * radius]
}

/// A platform's flat sides, `high`, seen from outside (`way` 1) or inside (-1).
fn wall(sides: usize, radius: f32, high: f32, repeat: [f32; 2], way: f32) -> Mesh {
    let mut m = Mesh::default();
    // (a whole number of repeats round it: no seam)
    let round = 2.0 * radius * (TAU / 2.0 / sides as f32).sin() * sides as f32;
    let times = (round / repeat[0]).round().max(1.0);
    for k in 0..sides {
        let (a, b) = if way > 0.0 { (k + 1, k) } else { (k, k + 1) };
        let u = |k: usize| k as f32 / sides as f32 * times;
        let v = high / repeat[1];
        let at = |k, y| corner(k, sides, radius, y);
        let corners = [at(a, 0.0), at(b, 0.0), at(b, high), at(a, high)];
        // one normal for the whole side: its edges stay hard
        let out = mul(norm([corners[0][0] + corners[1][0], 0.0, corners[0][2] + corners[1][2]]), way);
        push_quad(&mut m, corners, out, [1.0; 4], [[u(a), v], [u(b), v], [u(b), 0.0], [u(a), 0.0]]);
    }
    m
}

/// Hanging cloth: a sheet waving `folds` times across, its folds fuller towards the bottom.
fn cloth([w, h]: [f32; 2], folds: f32, deep: f32, repeat: [f32; 2]) -> Mesh {
    let across = ((folds * 10.0) as usize).max(1);
    let down = 10usize;
    let point = |i: f32, j: f32| -> V3 {
        let (x, y) = (i / across as f32, j / down as f32);
        // two waves of unlike lengths: folds that aren't all the same
        let wave = (x * folds * TAU).sin() * 0.75 + (x * folds * 0.37 * TAU + 1.3).sin() * 0.45;
        [(x - 0.5) * w, y * h, wave * deep * (1.15 - 0.45 * y)]
    };
    let mut m = Mesh::default();
    for j in 0..=down {
        for i in 0..=across {
            let (i, j) = (i as f32, j as f32);
            let p = point(i, j);
            let n = norm(cross(
                sub(point(i + 0.5, j), point(i - 0.5, j)),
                sub(point(i, j + 0.5), point(i, j - 0.5)),
            ));
            m.positions.push(p);
            m.normals.push(n);
            m.uvs.push([(p[0] + w / 2.0) / repeat[0], (h - p[1]) / repeat[1]]);
            m.colors.push([1.0; 4]);
        }
    }
    let row = across as u32 + 1;
    for j in 0..down as u32 {
        for i in 0..across as u32 {
            let a = j * row + i;
            m.indices.extend([a, a + 1, a + row + 1, a, a + row + 1, a + row]);
        }
    }
    m
}

/// A box standing on y = 0, its picture once on every side, along its longer way.
fn solid([w, h, d]: V3) -> Mesh {
    let (x, z) = (w / 2.0, d / 2.0);
    let p = |sx: f32, y: f32, sz: f32| [sx * x, y, sz * z];
    let mut m = Mesh::default();
    let uv = if h > w { [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]] } else { crate::model::CARD_UV };
    for (c, n) in [
        ([p(-1.0, 0.0, 1.0), p(1.0, 0.0, 1.0), p(1.0, h, 1.0), p(-1.0, h, 1.0)], [0.0, 0.0, 1.0]),
        ([p(1.0, 0.0, -1.0), p(-1.0, 0.0, -1.0), p(-1.0, h, -1.0), p(1.0, h, -1.0)], [0.0, 0.0, -1.0]),
        ([p(1.0, 0.0, 1.0), p(1.0, 0.0, -1.0), p(1.0, h, -1.0), p(1.0, h, 1.0)], [1.0, 0.0, 0.0]),
        ([p(-1.0, 0.0, -1.0), p(-1.0, 0.0, 1.0), p(-1.0, h, 1.0), p(-1.0, h, -1.0)], [-1.0, 0.0, 0.0]),
        ([p(-1.0, h, 1.0), p(1.0, h, 1.0), p(1.0, h, -1.0), p(-1.0, h, -1.0)], [0.0, 1.0, 0.0]),
        ([p(-1.0, 0.0, -1.0), p(1.0, 0.0, -1.0), p(1.0, 0.0, 1.0), p(-1.0, 0.0, 1.0)], [0.0, -1.0, 0.0]),
    ] {
        push_quad(&mut m, c, n, [1.0; 4], uv);
    }
    m
}

/// The beam: one sheet of light, soft at its sides and fading on its way down.
fn beam(colour: V3, top: V3, radius: f32) -> Mesh {
    const ACROSS: usize = 16;
    const DOWN: usize = 6;
    let mut m = Mesh::default();
    for j in 0..=DOWN {
        for i in 0..=ACROSS {
            let (x, y) = (i as f32 / ACROSS as f32 * 2.0 - 1.0, j as f32 / DOWN as f32);
            m.positions.push(add([x * radius * (1.0 - 0.72 * y), 0.0, 0.0], mul(top, y)));
            m.normals.push([0.0, 0.0, 1.0]);
            m.uvs.push([0.0; 2]);
            let soft = (1.0 - x * x).powi(2);
            m.colors.push([colour[0], colour[1], colour[2], soft * (0.05 + 0.17 * y)]);
        }
    }
    let row = ACROSS as u32 + 1;
    for a in (0..DOWN as u32).flat_map(|j| (0..ACROSS as u32).map(move |i| j * row + i)) {
        m.indices.extend([a, a + 1, a + row + 1, a, a + row + 1, a + row]);
    }
    m
}

fn triangle(m: &mut Mesh, p: [V3; 3], n: [V3; 3], uv: [[f32; 2]; 3]) {
    let base = m.positions.len() as u32;
    m.positions.extend(p);
    m.normals.extend(n);
    m.uvs.extend(uv);
    m.colors.extend([[1.0; 4]; 3]);
    m.indices.extend([base, base + 1, base + 2]);
}

/// `b`'s triangles added to `a`.
fn join(a: &mut Mesh, b: Mesh) {
    let base = a.positions.len() as u32;
    a.positions.extend(b.positions);
    a.normals.extend(b.normals);
    a.uvs.extend(b.uvs);
    a.colors.extend(b.colors);
    a.indices.extend(b.indices.iter().map(|i| i + base));
}

/// `t` cut to `crop` (x, y, width, height), kept inside it.
pub(super) fn cropped(t: &Texture, [x, y, w, h]: [usize; 4]) -> Texture {
    let (x, y) = (x.min(t.width - 1), y.min(t.height - 1));
    let (w, h) = (w.clamp(1, t.width - x), h.clamp(1, t.height - y));
    let rows =
        (y..y + h).flat_map(|r| t.rgba[(r * t.width + x) * 4..(r * t.width + x + w) * 4].iter().copied());
    Texture { name: t.name.clone(), width: w, height: h, rgba: rows.collect() }
}
