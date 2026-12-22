//! Gusts across a flythrough (`plan.rs`): the wind made visible, as pale wisps that streak
//! past downwind, curling a little, each drawn in, carried along and faded out over a second or
//! so, then born again somewhere else. Like the leaves ([`crate::leaves`]) they live in a box of
//! air that travels with the camera, and where each one is depends only on its number, the seed
//! and the time, so a re-render gives the same frames.
//!
//! A wisp is a thin ribbon of [`POINTS`] points turned edge-on to the eye along its length, its
//! see-through amount in the vertex colours: soft across (its picture) and along (thin at both
//! ends). See-through things write no depth, so the screen's fog can't reach them: a wisp fades
//! by its own distance instead ([`FAR`]).

use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::particles::{box_fade_xz, near_fade, rnd, wrap};
use crate::vec3::{cross, norm, sub, V3};
use serde::Deserialize;

/// The `gusts` settings of a flythrough plan or an opening's timeline (all optional).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Gusts {
    /// How many wisps in the box at once.
    #[serde(default = "default_count")]
    pub count: usize,
    /// The box's width and depth in tiles, round the camera.
    #[serde(default = "default_span")]
    pub span: f32,
    /// Lowest and highest heights, tiles.
    #[serde(default = "default_heights")]
    pub heights: [f32; 2],
    /// How fast they streak, tiles a second (the direction is the plan's `wind`).
    #[serde(default = "default_speed")]
    pub speed: f32,
    /// How long a wisp is at its longest, tiles.
    #[serde(default = "default_length")]
    pub length: f32,
    /// How much of the sky behind a wisp's middle it covers at most (0..1).
    #[serde(default = "default_strength")]
    pub strength: f32,
    /// Changes every wisp.
    #[serde(default)]
    pub seed: u64,
}

fn default_count() -> usize {
    40
}
fn default_span() -> f32 {
    30.0
}
fn default_heights() -> [f32; 2] {
    [0.5, 7.0]
}
fn default_speed() -> f32 {
    10.0
}
fn default_length() -> f32 {
    3.5
}
fn default_strength() -> f32 {
    0.35
}

/// Points along a wisp.
pub const POINTS: usize = 10;

/// From this far (tiles) a wisp starts to fade; at twice it, it's gone.
pub const FAR: f32 = 9.0;

/// The wisps' colour: near white, brighter than the mist so they show against it.
const COLOUR: [f32; 3] = [0.96, 0.97, 1.0];

impl Gusts {
    /// The refusals for a timeline's checks.
    pub fn problems(&self) -> Vec<String> {
        let ok = self.span > 0.0
            && self.heights[1] > self.heights[0]
            && self.speed >= 0.0
            && self.length > 0.0
            && (0.0..=1.0).contains(&self.strength);
        if ok {
            Vec::new()
        } else {
            vec!["gusts: span and length above 0, heights low to high, speed 0 or more, strength 0..1".into()]
        }
    }
}

/// One wisp at `t`: its points (world units, head first) and how much of it shows (0..1, its
/// life's fade with the box's edges), for a box round `eye` and a wind `wind` radians.
pub fn wisp_at(g: &Gusts, i: usize, t: f32, eye: V3, wind: f32) -> ([V3; POINTS], f32) {
    let s = g.seed;
    // its lives: each lasts `life` seconds, and each life starts somewhere new
    let life = 0.8 + 0.9 * rnd(s, i, 1);
    let clock = t / life + rnd(s, i, 2);
    let (n, ph) = (clock.floor(), clock.fract());
    let seed = s ^ (n as i64 as u64).wrapping_mul(0xA24B_AED4_963E_E407);
    let span = g.span * TILE_UNITS;
    let (lo, hi) = (g.heights[0] * TILE_UNITS, g.heights[1] * TILE_UNITS);
    let dir = norm([wind.cos(), 0.08, wind.sin()]);
    let speed = g.speed * TILE_UNITS * (0.75 + 0.5 * rnd(seed, i, 3));
    let travelled = speed * ph * life;
    let start = [rnd(seed, i, 4) * span, lo + rnd(seed, i, 5) * (hi - lo), rnd(seed, i, 6) * span];
    let head: V3 = std::array::from_fn(|k| start[k] + dir[k] * travelled);
    // the box round the eye (each wisp's place fixed in the world; the box picks the copy)
    let head = [wrap(head[0], eye[0] - span * 0.5, span), head[1], wrap(head[2], eye[2] - span * 0.5, span)];
    // it draws itself out behind its head, then trails at full length
    let length = g.length * TILE_UNITS * (0.6 + 0.6 * rnd(seed, i, 7)) * (ph * 3.0).min(1.0);
    let side = norm(cross(dir, [0.0, 1.0, 0.0]));
    let (curl, phase) =
        (TILE_UNITS * (0.15 + 0.35 * rnd(seed, i, 8)), rnd(seed, i, 9) * std::f32::consts::TAU);
    let points = std::array::from_fn(|j| {
        let u = j as f32 / (POINTS - 1) as f32;
        // a lazy S: sideways and up, the curl drifting as it goes
        let bend = (u * 2.6 + phase + t * 1.7).sin() * curl * u;
        let lift = (u * 1.9 + phase * 1.3 + t * 1.1).cos() * curl * 0.5 * u;
        std::array::from_fn(|k| head[k] - dir[k] * length * u + side[k] * bend + [0.0, lift, 0.0][k])
    });
    let fade = box_fade_xz(head, eye, span) * (std::f32::consts::PI * ph).sin();
    (points, fade.max(0.0))
}

/// The wisp's picture: one pixel along, soft across (see-through at both edges).
fn wisp_texture() -> Texture {
    let across = [0.0, 0.55, 1.0, 1.0, 1.0, 1.0, 0.55, 0.0];
    let rgba = across.iter().flat_map(|a: &f32| [255, 255, 255, (a * 255.0).round() as u8]).collect();
    Texture { name: "gust".into(), width: 1, height: across.len(), rgba }
}

/// Every wisp at `t` as one model of ribbons turned edge-on to `eye`.
pub fn gusts_model(g: &Gusts, t: f32, eye: V3, wind: f32) -> Model {
    let mut m = Model { textures: vec![wisp_texture()], ..Default::default() };
    m.materials.push(Material {
        name: "gust".into(),
        texture: Some(0),
        clamp: [true, true],
        ..Default::default()
    });
    let mut mesh = Mesh { material: 0, ..Default::default() };
    let half_width = TILE_UNITS * 0.13;
    for i in 0..g.count {
        let (points, fade) = wisp_at(g, i, t, eye, wind);
        let dist = sub(points[0], eye).iter().map(|x| x * x).sum::<f32>().sqrt() / TILE_UNITS;
        let far = 1.0 - ((dist - FAR) / FAR).clamp(0.0, 1.0);
        let show = g.strength * fade * far * near_fade(points[POINTS / 2], eye);
        if show <= 0.003 {
            continue;
        }
        let base = mesh.positions.len() as u32;
        for (j, p) in points.iter().enumerate() {
            let along = norm(sub(points[j.saturating_sub(1)], points[(j + 1).min(POINTS - 1)]));
            let w = norm(cross(along, sub(*p, eye))).map(|x| x * half_width);
            let u = j as f32 / (POINTS - 1) as f32;
            // thin at both ends, thickest a third of the way back from the head
            let a = show * (std::f32::consts::PI * u).sin().max(0.0).powf(0.6) * (1.0 - 0.4 * u);
            for (side, v) in [(-1.0, 0.0), (1.0, 1.0)] {
                mesh.positions.push(std::array::from_fn(|k| p[k] + w[k] * side));
                mesh.normals.push([0.0, 1.0, 0.0]);
                mesh.colors.push([COLOUR[0], COLOUR[1], COLOUR[2], a]);
                mesh.uvs.push([0.5, v]);
            }
            if j > 0 {
                let (a0, b0, a1, b1) = (
                    base + 2 * j as u32 - 2,
                    base + 2 * j as u32 - 1,
                    base + 2 * j as u32,
                    base + 2 * j as u32 + 1,
                );
                mesh.indices.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
            }
        }
    }
    if !mesh.indices.is_empty() {
        m.meshes.push(mesh);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gusts() -> Gusts {
        serde_json::from_str(r#"{"seed": 5}"#).unwrap()
    }

    #[test]
    fn a_wisp_streaks_downwind_and_fades_in_and_out() {
        let g = gusts();
        let eye = [400.0, 40.0, 400.0];
        // over its life its head goes downwind (+x for a wind of 0), and it shows only mid-life
        let mut seen = false;
        for i in 0..g.count {
            let (a, fa) = wisp_at(&g, i, 1.00, eye, 0.0);
            let (b, fb) = wisp_at(&g, i, 1.02, eye, 0.0);
            if fa > 0.2 && fb > 0.2 && (b[0][0] - a[0][0]).abs() < TILE_UNITS {
                assert!(b[0][0] > a[0][0], "wisp {i} goes downwind");
                seen = true;
            }
            assert!((0.0..=1.0).contains(&fa));
        }
        assert!(seen);
    }

    #[test]
    fn no_wisp_jumps_where_it_can_be_seen() {
        // frame by frame at 30 a second, the camera flying: a head that moves further than the
        // wind carries it (a new life, or swapped across the box) is invisible on one frame
        let g = gusts();
        let dt = 1.0 / 30.0;
        let eye_at = |t: f32| [500.0 + 150.0 * t, 40.0, 800.0 - 90.0 * t];
        for i in 0..g.count {
            for f in 0..240 {
                let t = f as f32 * dt;
                let (a, fa) = wisp_at(&g, i, t, eye_at(t), 0.6);
                let (b, fb) = wisp_at(&g, i, t + dt, eye_at(t + dt), 0.6);
                let moved = sub(b[0], a[0]).iter().map(|x| x * x).sum::<f32>().sqrt();
                if moved > 2.0 * g.speed * TILE_UNITS * dt {
                    assert!(fa.min(fb) < 0.12, "wisp {i} jumped {moved} at {t} ({fa} {fb})");
                }
            }
        }
    }

    #[test]
    fn the_model_is_see_through_ribbons() {
        let g = gusts();
        let m = gusts_model(&g, 2.0, [480.0, 40.0, 480.0], 0.3);
        assert_eq!(m.meshes.len(), 1);
        let mesh = &m.meshes[0];
        assert_eq!(mesh.positions.len() % (2 * POINTS), 0, "two points across at each step");
        assert!(mesh.colors.iter().all(|c| (0.0..=g.strength + 1e-6).contains(&c[3])));
        assert!(gusts_model(&Gusts { count: 0, ..g.clone() }, 2.0, [0.0; 3], 0.0).meshes.is_empty());
    }

    #[test]
    fn bad_gusts_are_refused() {
        assert!(gusts().problems().is_empty());
        assert_eq!(Gusts { strength: 2.0, ..gusts() }.problems().len(), 1);
        assert_eq!(Gusts { heights: [3.0, 1.0], ..gusts() }.problems().len(), 1);
    }
}
