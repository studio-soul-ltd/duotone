//! Water dripping from a cave's stalactites (Palkia's reveal in the Rift Grotto; Playwright
//! 2026-12-16: "water drips coming from the ceiling"). The drops come from the tips of the
//! roof's stalactites over the open ground ([`crate::roof::Roof::drip_tips`]), so they fall from
//! rock you can see: at each dripping tip a drop swells, lets go, falls faster and faster (drawn
//! as a short streak, longer the faster it goes) and splashes, a ripple spreading on the floor
//! with a few droplets hopping up from it. Then the tip waits for its next drop. Everything
//! depends only on the tip's number, the seed and the time, so a re-render gives the same
//! frames.
//!
//! Drops are see-through: they write no depth and the screen's fog can't reach them, so one
//! fades by its own distance ([`FAR`]), as the dust's motes do ([`crate::dust`]).
//!
//! # In the file (`"drips"` in a scenery's `roof`; every field optional)
//!
//! ```json
//! "drips": { "count": 40, "every": 2.5, "gravity": 9, "splash": 0.35, "strength": 0.8, "seed": 2 }
//! ```

use crate::model::{push_quad, Material, Mesh, Model, Texture, CARD_UV, TILE_UNITS};
use crate::particles::{near_fade, rnd};
use crate::vec3::{cross, norm, sub, V3};
use serde::Deserialize;

/// The `drips` settings.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Drips {
    /// How many of the stalactites drip (picked by the seed; fewer when there are fewer).
    #[serde(default = "default_count")]
    pub count: usize,
    /// Seconds between one tip's drops, on average (each tip has its own beat).
    #[serde(default = "default_every")]
    pub every: f32,
    /// How fast a drop falls faster, tiles a second each second.
    #[serde(default = "default_gravity")]
    pub gravity: f32,
    /// How far a splash's ripple spreads, tiles.
    #[serde(default = "default_splash")]
    pub splash: f32,
    /// How much of what is behind a drop it covers at most (0..1).
    #[serde(default = "default_strength")]
    pub strength: f32,
    /// Changes which tips drip and their beats.
    #[serde(default)]
    pub seed: u64,
}

fn default_count() -> usize {
    40
}
fn default_every() -> f32 {
    2.5
}
fn default_gravity() -> f32 {
    9.0
}
fn default_splash() -> f32 {
    0.35
}
fn default_strength() -> f32 {
    0.8
}

/// At most this many dripping tips.
pub const MAX_DRIPS: usize = 1000;

/// From this far (tiles) a drop starts to fade; at twice it, it's gone.
pub const FAR: f32 = 10.0;

/// How long a drop swells on its tip before it lets go, seconds.
const SWELL: f32 = 0.5;
/// How long a splash lasts, seconds.
const SPLASH: f32 = 0.45;
/// A drop's width, tiles.
const DROP: f32 = 0.05;
/// How long a falling drop's streak is: the way it goes in this long, seconds.
const STREAK: f32 = 0.07;
/// Droplets hopping up from a splash.
const HOPS: usize = 3;

/// The water's colour: a pale blue-white, lighter than the mist.
const COLOUR: [f32; 3] = [0.84, 0.92, 1.0];

/// A dripping tip: where its drops hang (world units) and the floor's height under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tip {
    /// The stalactite's point, world units.
    pub at: V3,
    /// The floor's height under it, world units.
    pub floor: f32,
}

impl Drips {
    /// The refusals for a timeline's checks.
    pub fn problems(&self) -> Vec<String> {
        let ok = self.count <= MAX_DRIPS
            && self.every > 0.0
            && self.gravity > 0.0
            && self.splash >= 0.0
            && (0.0..=1.0).contains(&self.strength);
        if ok {
            Vec::new()
        } else {
            vec![format!(
                "scenery: the roof's drips: count at most {MAX_DRIPS}, every and gravity above 0, splash 0 or more, strength 0..1"
            )]
        }
    }

    /// The tips that drip: `count` of `tips` (tiles x, height, z, as the roof gives them),
    /// picked by the seed, each with the floor's height under it (`floor(x, z)`, tiles in,
    /// world units out; none = the tip is left out).
    pub fn pick(&self, tips: &[V3], floor: impl Fn(f32, f32) -> Option<f32>) -> Vec<Tip> {
        let mut order: Vec<usize> = (0..tips.len()).collect();
        order.sort_by(|&a, &b| rnd(self.seed, a, 0).total_cmp(&rnd(self.seed, b, 0)));
        order
            .into_iter()
            .filter_map(|k| {
                let [x, y, z] = tips[k];
                let at = [x * TILE_UNITS, y * TILE_UNITS, z * TILE_UNITS];
                floor(x, z).filter(|&f| f < at[1]).map(|floor| Tip { at, floor })
            })
            .take(self.count)
            .collect()
    }
}

/// What one tip shows at `t`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drop {
    /// Nothing (between drops).
    Waiting,
    /// A drop swelling on the tip: how big (0..1).
    Swelling(f32),
    /// A drop falling: its bottom (world units) and its speed (world units a second).
    Falling(V3, f32),
    /// A splash: how far through it (0..1).
    Splash(f32),
}

/// Tip `i`'s drop at `t` (its beat: `every`, each tip between 0.6 and 1.4 times it, never shorter
/// than a drop takes; each tip starts somewhere in its beat).
pub fn drop_at(d: &Drips, tip: &Tip, i: usize, t: f32) -> Drop {
    let g = d.gravity * TILE_UNITS;
    let height = (tip.at[1] - tip.floor).max(0.0);
    let fall = (2.0 * height / g).sqrt();
    let beat = (d.every * (0.6 + 0.8 * rnd(d.seed, i, 1))).max(SWELL + fall + SPLASH + 0.1);
    let u = (t + rnd(d.seed, i, 2) * beat).rem_euclid(beat);
    if u < SWELL {
        Drop::Swelling(u / SWELL)
    } else if u < SWELL + fall {
        let s = u - SWELL;
        Drop::Falling([tip.at[0], tip.at[1] - 0.5 * g * s * s, tip.at[2]], g * s)
    } else if u < SWELL + fall + SPLASH {
        Drop::Splash((u - SWELL - fall) / SPLASH)
    } else {
        Drop::Waiting
    }
}

/// A soft round speck (a drop, a droplet).
fn speck_texture() -> Texture {
    picture("drip", |r| (1.0 - r).clamp(0.0, 1.0).powf(0.5))
}

/// A ripple: a thin soft ring.
fn ring_texture() -> Texture {
    picture("ripple", |r| (1.0 - ((r - 0.82) / 0.16).abs()).clamp(0.0, 1.0))
}

/// A 16 × 16 white picture whose see-through amount is `alpha(r)`, r = 0 in the middle, 1 at
/// the edge's middle.
fn picture(name: &str, alpha: impl Fn(f32) -> f32) -> Texture {
    const N: usize = 16;
    let rgba = (0..N * N)
        .flat_map(|k| {
            let (x, y) = ((k % N) as f32 + 0.5 - N as f32 / 2.0, (k / N) as f32 + 0.5 - N as f32 / 2.0);
            let r = (x * x + y * y).sqrt() / (N as f32 / 2.0);
            [255, 255, 255, (alpha(r) * 255.0).round() as u8]
        })
        .collect();
    Texture { name: name.into(), width: N, height: N, rgba }
}

/// The drops of `tips` at `t` as one model: a mesh of specks and streaks (facing the camera:
/// `right` / `up` its axes) and one of ripples (flat on the floor).
pub fn drips_model(d: &Drips, tips: &[Tip], t: f32, eye: V3, right: V3, up: V3) -> Model {
    let mut m = Model { textures: vec![speck_texture(), ring_texture()], ..Default::default() };
    for (k, name) in ["drip", "ripple"].into_iter().enumerate() {
        m.materials.push(Material {
            name: name.into(),
            texture: Some(k),
            clamp: [true, true],
            ..Default::default()
        });
    }
    let (mut specks, mut ripples) =
        (Mesh { material: 0, ..Default::default() }, Mesh { material: 1, ..Default::default() });
    let w = DROP * TILE_UNITS;
    for (i, tip) in tips.iter().enumerate() {
        let dist = sub(tip.at, eye).iter().map(|x| x * x).sum::<f32>().sqrt() / TILE_UNITS;
        let far = 1.0 - ((dist - FAR) / FAR).clamp(0.0, 1.0);
        let a = d.strength * far;
        if a <= 0.003 {
            continue;
        }
        match drop_at(d, tip, i, t) {
            Drop::Waiting => {}
            Drop::Swelling(k) => {
                let size = w * (0.3 + 0.9 * k);
                let c = [tip.at[0], tip.at[1] - size * 0.5, tip.at[2]];
                square(&mut specks, c, right, up, size, a * near_fade(c, eye));
            }
            Drop::Falling(p, speed) => {
                // a streak from the drop up along the way it came, as long as a blur of it
                let length = (speed * STREAK).max(w);
                streak(&mut specks, p, length, w, eye, a * near_fade(p, eye));
            }
            Drop::Splash(k) => {
                let floor = [tip.at[0], tip.floor + 0.04 * TILE_UNITS, tip.at[2]];
                let fade = 1.0 - k;
                let r = d.splash * TILE_UNITS * (0.25 + 0.75 * (1.0 - (1.0 - k).powi(2)));
                ripple(&mut ripples, floor, r, a * fade * near_fade(floor, eye));
                // droplets thrown up and out, falling back
                for h in 0..HOPS {
                    let way = (h as f32 / HOPS as f32 + rnd(d.seed, i, 3)) * std::f32::consts::TAU;
                    let out = r * 0.7;
                    let up_by =
                        0.28 * TILE_UNITS * 4.0 * k * (1.0 - k) * (0.6 + 0.4 * rnd(d.seed, i, 4 + h as u64));
                    let c = [floor[0] + way.cos() * out, floor[1] + up_by, floor[2] + way.sin() * out];
                    square(&mut specks, c, right, up, w * 0.6, a * fade * near_fade(c, eye));
                }
            }
        }
    }
    for mesh in [specks, ripples] {
        if !mesh.indices.is_empty() {
            m.meshes.push(mesh);
        }
    }
    m
}

/// A camera-facing square of `size` round `c`.
fn square(mesh: &mut Mesh, c: V3, right: V3, up: V3, size: f32, a: f32) {
    let h = size * 0.5;
    quad(
        mesh,
        std::array::from_fn(|k| c[k] - right[k] * h - up[k] * h),
        right.map(|v| v * size),
        up.map(|v| v * size),
        a,
    );
}

/// A streak from `bottom` up `length`, `width` across, turned to face the eye round the upright.
fn streak(mesh: &mut Mesh, bottom: V3, length: f32, width: f32, eye: V3, a: f32) {
    let across = norm(cross([0.0, 1.0, 0.0], sub(eye, bottom)));
    let corner = std::array::from_fn(|k| bottom[k] - across[k] * width * 0.5);
    quad(mesh, corner, across.map(|v| v * width), [0.0, length, 0.0], a);
}

/// A ring of radius `r` lying flat round `c`.
fn ripple(mesh: &mut Mesh, c: V3, r: f32, a: f32) {
    quad(mesh, [c[0] - r, c[1], c[2] - r], [2.0 * r, 0.0, 0.0], [0.0, 0.0, 2.0 * r], a);
}

/// One quad from `corner` along `u` and `v` (the whole picture on it), see-through `a`.
fn quad(mesh: &mut Mesh, corner: V3, u: V3, v: V3, a: f32) {
    if a <= 0.003 {
        return;
    }
    let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .map(|(su, sv)| std::array::from_fn(|k| corner[k] + u[k] * su + v[k] * sv));
    push_quad(mesh, corners, [0.0, 1.0, 0.0], [COLOUR[0], COLOUR[1], COLOUR[2], a], CARD_UV);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drips() -> Drips {
        serde_json::from_str(r#"{"seed": 2}"#).unwrap()
    }

    fn tip() -> Tip {
        Tip { at: [100.0, 4.0 * TILE_UNITS, 100.0], floor: 0.0 }
    }

    #[test]
    fn a_drop_swells_falls_faster_and_faster_then_splashes() {
        let d = drips();
        let mut seen = Vec::new();
        let mut last: Option<(f32, f32)> = None;
        for f in 0..(60.0 * 2.0 * d.every * 1.4) as usize {
            let state = drop_at(&d, &tip(), 0, f as f32 / 60.0);
            let kind = match state {
                Drop::Waiting => 0,
                Drop::Swelling(_) => 1,
                Drop::Falling(p, speed) => {
                    assert!(
                        p[1] <= tip().at[1] && p[1] >= tip().floor - 1e-3,
                        "between the tip and the floor"
                    );
                    if let Some((y, v)) = last {
                        assert!(p[1] < y && speed > v, "it falls faster and faster");
                    }
                    last = Some((p[1], speed));
                    2
                }
                Drop::Splash(_) => 3,
            };
            if kind != 2 {
                last = None;
            }
            if seen.last() != Some(&kind) {
                seen.push(kind);
            }
        }
        let cycle: String = seen.iter().map(ToString::to_string).collect();
        assert!(cycle.contains("1230"), "swell, fall, splash, wait: {cycle}");
    }

    #[test]
    fn a_long_fall_still_fits_its_beat() {
        // a tip high over the floor and a short beat: every drop still lands before the next
        let d = Drips { every: 0.2, ..drips() };
        let high = Tip { at: [0.0, 12.0 * TILE_UNITS, 0.0], floor: 0.0 };
        let splashes =
            (0..600).filter(|&f| matches!(drop_at(&d, &high, 3, f as f32 / 60.0), Drop::Splash(_))).count();
        assert!(splashes > 0);
    }

    #[test]
    fn the_seed_picks_the_tips_and_floors_must_be_below() {
        let d = Drips { count: 2, ..drips() };
        let tips = [[1.0, 4.0, 1.0], [2.0, 4.0, 2.0], [3.0, 4.0, 3.0], [4.0, 4.0, 4.0]];
        let picked = d.pick(&tips, |x, _| if x < 3.5 { Some(0.0) } else { Some(100.0 * TILE_UNITS) });
        assert_eq!(picked.len(), 2);
        assert!(picked.iter().all(|p| p.at[0] < 3.5 * TILE_UNITS), "a tip under its floor drips nowhere");
        assert_eq!(picked, d.pick(&tips, |x, _| if x < 3.5 { Some(0.0) } else { Some(100.0 * TILE_UNITS) }));
    }

    #[test]
    fn the_model_draws_specks_and_ripples() {
        let d = drips();
        let tips: Vec<Tip> = (0..30).map(|k| Tip { at: [k as f32 * 8.0, 64.0, 0.0], floor: 0.0 }).collect();
        let m = drips_model(&d, &tips, 3.0, [100.0, 30.0, 60.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert!(!m.meshes.is_empty());
        assert!(m.meshes.iter().all(|me| me.positions.len() % 4 == 0 && me.indices.len() % 6 == 0));
    }

    #[test]
    fn bad_numbers_are_refused() {
        assert!(drips().problems().is_empty());
        let bad: Drips = serde_json::from_str(r#"{"every": 0}"#).unwrap();
        assert_eq!(bad.problems().len(), 1);
        assert!(serde_json::from_str::<Drips>(r#"{"evry": 2}"#).is_err(), "a misspelt field");
    }
}
