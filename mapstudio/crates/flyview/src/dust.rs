//! Dust hanging in a cave's air (Palkia's reveal in the Rift Grotto; Playwright 2026-12-16:
//! "dust particles in the air"): tiny pale motes in a box of air round the camera, drifting
//! slowly every way, rising and sinking a little, and glinting now and then as if they caught a
//! light. Where each one is depends only on its number, the seed and the time, so a re-render
//! gives the same frames.
//!
//! Like the leaves ([`crate::leaves`]) each mote's place is fixed in the world and the box only
//! picks the copy of the repeating pattern near the camera (real parallax); a mote shrinks away
//! near the box's sides, top and bottom, where it is swapped to the other side. Motes are
//! see-through, so they write no depth and the screen's fog can't reach them: one fades by its
//! own distance instead ([`FAR`]), as a gust's wisp does ([`crate::gusts`]).
//!
//! `blasts` throw the dust away from a spot (Playwright 2026-12-16: "when palkia roars make all
//! the dust around them push away from her"): at `t` a front spreads out from `at` at `speed`
//! tiles a second, and each mote it reaches is thrown straight away from the spot, quickly and
//! then slowing, up to `distance` tiles when right by it and less further off (halving every
//! `reach` tiles); it stays where it was thrown and drifts on from there.
//!
//! # In the file (`"dust"` in a plan or a timeline; every field optional)
//!
//! ```json
//! "dust": { "count": 320, "span": 18, "heights": [0.2, 5], "drift": 0.25, "size": 0.09,
//!           "strength": 0.7, "seed": 1,
//!           "blasts": [ { "t": 10.1, "at": [41.5, 2.5, 21.5], "distance": 3, "reach": 3, "speed": 16 } ] }
//! ```

use crate::model::{push_quad, Material, Mesh, Model, Texture, CARD_UV, TILE_UNITS};
use crate::particles::{box_fade, near_fade, rnd, wrap};
use crate::vec3::{sub, V3};
use serde::Deserialize;

/// The `dust` settings.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Dust {
    /// How many motes in the box.
    #[serde(default = "default_count")]
    pub count: usize,
    /// The box's width and depth in tiles, round the camera.
    #[serde(default = "default_span")]
    pub span: f32,
    /// Lowest and highest heights, tiles.
    #[serde(default = "default_heights")]
    pub heights: [f32; 2],
    /// How fast a mote drifts at most, tiles a second.
    #[serde(default = "default_drift")]
    pub drift: f32,
    /// A mote's width, tiles (each is between half and all of it).
    #[serde(default = "default_size")]
    pub size: f32,
    /// How much of what is behind a mote it covers at most (0..1).
    #[serde(default = "default_strength")]
    pub strength: f32,
    /// Changes every mote.
    #[serde(default)]
    pub seed: u64,
    /// Moments the dust is thrown away from a spot (a roar).
    #[serde(default)]
    pub blasts: Vec<Blast>,
}

/// The dust thrown away from a spot.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Blast {
    /// When it starts, seconds.
    pub t: f32,
    /// Where from: tiles x, height, z.
    pub at: [f32; 3],
    /// How far a mote right by the spot is thrown, tiles.
    #[serde(default = "default_blast_distance")]
    pub distance: f32,
    /// Every this many tiles further off, a mote is thrown half as far.
    #[serde(default = "default_blast_reach")]
    pub reach: f32,
    /// How fast the front spreads, tiles a second.
    #[serde(default = "default_blast_speed")]
    pub speed: f32,
}

fn default_blast_distance() -> f32 {
    3.0
}
fn default_blast_reach() -> f32 {
    3.0
}
fn default_blast_speed() -> f32 {
    16.0
}

/// How quickly a thrown mote slows (per second): most of its way in the first third of one.
const THROW_EASE: f32 = 7.0;

impl Blast {
    /// How far (world units) the blast has moved something whose place is `c` at `t`.
    fn push(&self, c: V3, t: f32) -> V3 {
        let at = self.at.map(|v| v * TILE_UNITS);
        let off = sub(c, at);
        let d = off.iter().map(|x| x * x).sum::<f32>().sqrt();
        let since = t - self.t - d / (self.speed * TILE_UNITS);
        if since <= 0.0 || d < 1e-3 {
            return [0.0; 3];
        }
        let far = self.distance * TILE_UNITS * 0.5f32.powf(d / (self.reach * TILE_UNITS));
        let k = far * (1.0 - (-since * THROW_EASE).exp()) / d;
        off.map(|v| v * k)
    }
}

fn default_count() -> usize {
    320
}
fn default_span() -> f32 {
    18.0
}
fn default_heights() -> [f32; 2] {
    [0.2, 5.0]
}
fn default_drift() -> f32 {
    0.25
}
fn default_size() -> f32 {
    0.09
}
fn default_strength() -> f32 {
    0.7
}

/// At most this many motes (a guard against a typo drawing millions).
pub const MAX_MOTES: usize = 5000;

/// From this far (tiles) a mote starts to fade; at twice it, it's gone.
pub const FAR: f32 = 7.0;

/// The motes' colour: a warm pale grey, lighter than the mist so they show against it.
const COLOUR: [f32; 3] = [0.93, 0.9, 0.84];

impl Dust {
    /// The refusals for a timeline's checks.
    pub fn problems(&self) -> Vec<String> {
        let ok = self.count <= MAX_MOTES
            && self.span > 0.0
            && self.heights[1] > self.heights[0]
            && self.drift >= 0.0
            && self.size > 0.0
            && (0.0..=1.0).contains(&self.strength)
            && self.blasts.iter().all(|b| b.distance >= 0.0 && b.reach > 0.0 && b.speed > 0.0);
        if ok {
            Vec::new()
        } else {
            vec![format!(
                "dust: count at most {MAX_MOTES}, span and size above 0, heights low to high, drift 0 or more, strength 0..1; a blast's distance 0 or more, reach and speed above 0"
            )]
        }
    }
}

/// One mote at `t`: centre (world units), width (world units, 0 = not drawn) and how much it
/// shows (0..1: its glint, the box's edges), for a box round `eye`.
pub fn mote_at(d: &Dust, i: usize, t: f32, eye: V3) -> (V3, f32, f32) {
    let s = d.seed;
    let span = d.span * TILE_UNITS;
    let (lo, hi) = (d.heights[0] * TILE_UNITS, d.heights[1] * TILE_UNITS);
    let tall = (hi - lo).max(1.0);
    // a slow drift its own way (mostly level), with a lazy wander on top
    let speed = d.drift * TILE_UNITS * (0.3 + 0.7 * rnd(s, i, 1));
    let way = rnd(s, i, 2) * std::f32::consts::TAU;
    let rise = (rnd(s, i, 3) - 0.5) * 0.5;
    let (f, phase) = (0.2 + 0.4 * rnd(s, i, 4), rnd(s, i, 5) * std::f32::consts::TAU);
    let wander = 0.35 * TILE_UNITS;
    let x = rnd(s, i, 6) * span + way.cos() * speed * t + wander * (t * f + phase).sin();
    let z = rnd(s, i, 7) * span + way.sin() * speed * t + wander * (t * f * 0.8 + phase * 1.7).cos();
    let y = rnd(s, i, 8) * tall + rise * speed * t + 0.5 * wander * (t * f * 1.3 + phase * 0.6).sin();
    let c = [wrap(x, eye[0] - span * 0.5, span), lo + y.rem_euclid(tall), wrap(z, eye[2] - span * 0.5, span)];
    let edges = box_fade(c, eye, span, lo, tall);
    // thrown by the blasts (after the box's fades: a mote swapped across the box is unseen)
    let c = d.blasts.iter().fold(c, |c, b| {
        let p = b.push(c, t);
        [c[0] + p[0], c[1] + p[1], c[2] + p[2]]
    });
    // most of the time a faint speck; now and then it turns into the light and glints
    let glint = (t * (0.5 + 0.7 * rnd(s, i, 9)) + rnd(s, i, 10) * 7.0).sin().max(0.0).powi(6);
    let show = (0.35 + 0.65 * glint) * edges;
    let size = d.size * TILE_UNITS * (0.5 + 0.5 * rnd(s, i, 11)) * (0.8 + 0.4 * glint);
    (c, size, show)
}

/// A mote's picture: a soft round speck, solid in the middle.
fn mote_texture() -> Texture {
    const N: usize = 8;
    let rgba = (0..N * N)
        .flat_map(|k| {
            let (x, y) = ((k % N) as f32 + 0.5 - N as f32 / 2.0, (k / N) as f32 + 0.5 - N as f32 / 2.0);
            let r = (x * x + y * y).sqrt() / (N as f32 / 2.0);
            let a = (1.0 - r).clamp(0.0, 1.0).powf(0.7);
            [255, 255, 255, (a * 255.0).round() as u8]
        })
        .collect();
    Texture { name: "dust".into(), width: N, height: N, rgba }
}

/// Every mote at `t` as one model of camera-facing squares (`right` / `up` = the camera's axes).
pub fn dust_model(d: &Dust, t: f32, eye: V3, right: V3, up: V3) -> Model {
    let mut m = Model { textures: vec![mote_texture()], ..Default::default() };
    m.materials.push(Material {
        name: "dust".into(),
        texture: Some(0),
        clamp: [true, true],
        ..Default::default()
    });
    let mut mesh = Mesh { material: 0, ..Default::default() };
    for i in 0..d.count {
        let (c, size, show) = mote_at(d, i, t, eye);
        let dist = sub(c, eye).iter().map(|x| x * x).sum::<f32>().sqrt() / TILE_UNITS;
        let far = 1.0 - ((dist - FAR) / FAR).clamp(0.0, 1.0);
        let a = d.strength * show * far * near_fade(c, eye);
        if a <= 0.003 || size <= 0.0 {
            continue;
        }
        let h = size * 0.5;
        let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
            .map(|(sx, sy)| std::array::from_fn(|k| c[k] + (right[k] * sx + up[k] * sy) * h));
        push_quad(&mut mesh, corners, [0.0, 1.0, 0.0], [COLOUR[0], COLOUR[1], COLOUR[2], a], CARD_UV);
    }
    if !mesh.indices.is_empty() {
        m.meshes.push(mesh);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dust() -> Dust {
        serde_json::from_str(r#"{"seed": 4}"#).unwrap()
    }

    #[test]
    fn motes_stay_in_the_box_round_the_camera() {
        let d = dust();
        let eye = [300.0, 20.0, 500.0];
        let half = d.span * TILE_UNITS * 0.5;
        for i in 0..d.count {
            for t in [0.0, 2.5, 11.0] {
                let (c, ..) = mote_at(&d, i, t, eye);
                assert!((c[0] - eye[0]).abs() <= half + 1e-3 && (c[2] - eye[2]).abs() <= half + 1e-3);
                assert!(c[1] >= d.heights[0] * TILE_UNITS - 1e-3 && c[1] <= d.heights[1] * TILE_UNITS + 1e-3);
            }
        }
    }

    #[test]
    fn no_mote_jumps_where_it_can_be_seen() {
        // frame by frame with the camera flying: a mote that moves further than its drift
        // could carry it (swapped across the box) shows on neither frame
        let d = dust();
        let dt = 1.0 / 60.0;
        let eye_at = |t: f32| [300.0 - 70.0 * t, 20.0, 500.0 - 10.0 * t];
        for i in 0..d.count {
            for f in 0..600 {
                let t = f as f32 * dt;
                let (a, _, sa) = mote_at(&d, i, t, eye_at(t));
                let (b, _, sb) = mote_at(&d, i, t + dt, eye_at(t + dt));
                if sub(b, a).iter().map(|x| x * x).sum::<f32>().sqrt() > TILE_UNITS {
                    assert!(sa < 0.05 && sb < 0.05, "mote {i} jumped at {t} (shows {sa} {sb})");
                }
            }
        }
    }

    #[test]
    fn motes_glint_now_and_then() {
        // over a few seconds a mote is mostly faint, sometimes bright
        let d = dust();
        let eye = [0.0, 40.0, 0.0];
        let shows: Vec<f32> = (0..400).map(|f| mote_at(&d, 7, f as f32 / 60.0, eye).2).collect();
        let (lo, hi) = shows.iter().fold((1.0f32, 0.0f32), |(l, h), &s| (l.min(s), h.max(s)));
        assert!(hi > 2.0 * lo.max(0.01), "a glint: {lo} .. {hi}");
    }

    #[test]
    fn the_model_is_one_mesh_of_squares() {
        let d = Dust { count: 40, span: 4.0, heights: [0.0, 4.0], ..dust() };
        let m = dust_model(&d, 1.0, [32.0, 32.0, 32.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert_eq!(m.meshes.len(), 1);
        assert_eq!(m.meshes[0].positions.len() % 4, 0);
        assert!(m.meshes[0].colors.iter().all(|c| c[3] > 0.0 && c[3] <= 1.0));
    }

    #[test]
    fn a_blast_throws_the_dust_away_from_its_spot() {
        let blast = Blast { t: 1.0, at: [10.0, 2.0, 10.0], distance: 3.0, reach: 3.0, speed: 16.0 };
        let u = TILE_UNITS;
        let near = [12.0 * u, 2.0 * u, 10.0 * u];
        let far = [18.0 * u, 2.0 * u, 10.0 * u];
        assert_eq!(blast.push(near, 0.9), [0.0; 3], "nothing before it");
        assert_eq!(blast.push(far, 1.2), [0.0; 3], "nothing before its front gets there");
        let (a, b) = (blast.push(near, 1.3)[0], blast.push(near, 3.0)[0]);
        assert!(a > 0.0 && b > a, "away from the spot (+x), on and slowing: {a} {b}");
        assert!(b <= 3.0 * u * 0.5f32.powf(2.0 / 3.0) + 1e-3, "no further than its share");
        assert!(blast.push(far, 3.0)[0] < b, "less further off");
        // a mote in the box moves away when the blast goes by
        let d = Dust { blasts: vec![blast.clone()], ..dust() };
        let plain = dust();
        let eye = [10.0 * u, 2.0 * u, 10.0 * u];
        let moved = (0..d.count)
            .filter(|&i| {
                let (a, ..) = mote_at(&plain, i, 3.0, eye);
                let (b, ..) = mote_at(&d, i, 3.0, eye);
                let from = |c: V3| sub(c, blast.at.map(|v| v * u)).iter().map(|x| x * x).sum::<f32>().sqrt();
                from(b) > from(a) + 1.0
            })
            .count();
        assert!(moved > d.count / 4, "{moved} of {} thrown", d.count);
    }

    #[test]
    fn bad_numbers_are_refused() {
        assert!(dust().problems().is_empty());
        let bad: Dust = serde_json::from_str(r#"{"heights": [3, 1]}"#).unwrap();
        assert_eq!(bad.problems().len(), 1);
        assert!(serde_json::from_str::<Dust>(r#"{"cout": 4}"#).is_err(), "a misspelt field");
    }
}
