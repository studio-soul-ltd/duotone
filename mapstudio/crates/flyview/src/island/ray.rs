//! Rays against what the island draws (a tap's pick): a card, a part's triangles, a box, a
//! picture's drawn texels.

use crate::model::Texture;
use crate::vec3::{add, cross, dot, mul, sub, V3};

/// Where the ray from `eye` along `dir` meets a card (corners bottom-left, bottom-right,
/// top-right, top-left; a parallelogram): (distance, u across 0..1 from the left, v up 0..1
/// from the bottom), or `None` when it misses or the card is behind.
pub fn hit_card(eye: V3, dir: V3, c: &[V3; 4]) -> Option<(f32, f32, f32)> {
    let (e1, e2) = (sub(c[1], c[0]), sub(c[3], c[0]));
    let n = cross(e1, e2);
    let denom = dot(n, dir);
    if denom.abs() < 1e-8 {
        return None;
    }
    let d = dot(n, sub(c[0], eye)) / denom;
    if d <= 0.0 {
        return None;
    }
    let p = sub(add(eye, mul(dir, d)), c[0]);
    // p = u e1 + v e2: solve the 2 × 2 system of its dot products with e1 and e2
    let (a, b, cc) = (dot(e1, e1), dot(e1, e2), dot(e2, e2));
    let (pe1, pe2) = (dot(p, e1), dot(p, e2));
    let det = a * cc - b * b;
    if det.abs() < 1e-8 {
        return None;
    }
    let u = (pe1 * cc - pe2 * b) / det;
    let v = (pe2 * a - pe1 * b) / det;
    ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some((d, u, v))
}

/// Where the ray from `from` along `dir` first meets a part's triangles, the part standing at
/// `at` turned `turn` quarter turns (as crate::island::place's builder puts it): its distance.
pub(super) fn hit_part(m: &crate::model::Model, at: V3, turn: u8, from: V3, dir: V3) -> Option<f32> {
    // the ray in the part's own frame: moved back from `at` and turned back
    let (s, c) = (turn as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
    let back = |v: V3| [c * v[0] - s * v[2], v[1], s * v[0] + c * v[2]];
    let (o, d) = (back(sub(from, at)), back(dir));
    let mut best: Option<f32> = None;
    for mesh in &m.meshes {
        for t in mesh.indices.as_chunks::<3>().0 {
            let corner = |k: usize| mesh.positions.get(t[k] as usize).copied();
            let (Some(a), Some(b), Some(cc)) = (corner(0), corner(1), corner(2)) else { continue };
            if let Some(h) = hit_triangle(o, d, a, b, cc) {
                best = Some(best.map_or(h, |x: f32| x.min(h)));
            }
        }
    }
    best
}

/// Where the ray from `o` along `d` meets the triangle (a, b, c), either side: its distance
/// (Möller and Trumbore's test).
pub fn hit_triangle(o: V3, d: V3, a: V3, b: V3, c: V3) -> Option<f32> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inv;
    (t > 0.0).then_some(t)
}

/// Where the ray from `from` along `dir` enters the box (min `lo`, max `hi`): its distance, or
/// `None` when it misses or the box is behind (the slab test: the ray's stretch inside each
/// axis's pair of planes, overlapped).
pub fn hit_box(from: V3, dir: V3, lo: V3, hi: V3) -> Option<f32> {
    let (mut enter, mut leave) = (f32::MIN, f32::MAX);
    for k in 0..3 {
        if dir[k].abs() < 1e-9 {
            if from[k] < lo[k] || from[k] > hi[k] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[k] - from[k]) / dir[k], (hi[k] - from[k]) / dir[k]);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    (enter <= leave && leave > 0.0).then_some(enter.max(0.0))
}

/// True when the picture's texel at (u across, v up from the bottom) is drawn.
pub(super) fn opaque_at(pic: &Texture, u: f32, v: f32) -> bool {
    let x = ((u * pic.width as f32) as usize).min(pic.width.saturating_sub(1));
    let y = (((1.0 - v) * pic.height as f32) as usize).min(pic.height.saturating_sub(1));
    pic.rgba.get((y * pic.width + x) * 4 + 3).is_some_and(|&a| a > 0)
}
