//! Unown streaming round a boss and its ruin, in a flight: the leaves' way of drawing
//! ([`crate::leaves`]: camera-facing quads, made again every frame, each one's place depending
//! only on its number and the time) with the ROM's own walking Unown as the pictures.
//!
//! **Where they fly** comes from the ROM: `duo/effects.bin` ([`crate::effects_file`]), written by
//! Duotone's build from an area's `swarm`: per zone the rings (a centre, the ground's height there,
//! how many, radius, lift, whether it's the boss's), the groups, the wall map, and the Unown
//! letters' pictures. The game draws its swarm from the same file (`src/code/field/effects.cpp`),
//! so a flight and the map agree.
//!
//! **How they fly:** a ring's Unown go round in streams (the boss's 5, any other's 2): ribbons
//! of Unown one behind another on the same orbit, each stream with its own speed, radius and
//! tilt (the orbit rises and falls over a lap), neighbouring streams the opposite way. The
//! timeline's `unown` keys set how fast they go and how far out (`speed`, `spread`: the reveal's
//! quickening and its roar's burst); the angle follows the speed's integral, so a change of
//! speed never makes it jump.
//!
//! **Groups** (the file's `groups`) roam the rest of the area, calmly and high above the trees
//! (Playwright's look G, 2026-12-19: "a mix between trail and calm drift"): each group's middle
//! wanders smoothly round its home, and its Unown follow the middle's path one behind another
//! (a trail), each circling slowly round its place on it and bobbing. Their lift (the area's
//! `groups.lift`) puts them over the treetops and the cave's rock, so nothing pushes them.
//!
//! **Walls** (the file's `walls`: the zone's tiles the ring Unown keep off, its trees, cliffs and
//! pillars): each ring Unown's path above is its goal, and the walls push it off them, so it
//! bends round a pillar ([`walls`]: the map, [`wall_target`] and the easing; [`ring_unown`] puts
//! them together).

use crate::effects_file::{tiles, EffectsFile, Letters, EFFECTS_FILE, LETTER_SIZE};
use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::vec3::V3;
use serde::Deserialize;
use std::f32::consts::TAU;
use std::sync::Arc;

// Rust note: `mod walls;` here takes `swarm/walls.rs` as a part of this module (a file of its
// own, for the walls); `pub use` lets other code name its items as `swarm::Walls` and so on.
pub mod walls;
use walls::{eased, frames_back, FPS};
pub use walls::{wall_target, Walls, UNOWN_EASE, UNOWN_MARGIN, UNOWN_WINDOW, WALL_SEARCH};

/// Streams in the boss's ring and in any other.
const BOSS_STREAMS: usize = 5;
const OTHER_STREAMS: usize = 2;
/// The angle between one Unown and the next in a stream (radians), and how far each strays.
const STREAM_GAP: f32 = 0.17;
const STREAM_JITTER: f32 = 0.05;
/// The boss's ring is an ellipse, flatter across the depth (a vortex), as on the map.
const DEPTH_SQUASH: f32 = 0.85;
/// How long each of a letter's two frames shows (seconds): a ring Unown's, a group Unown's
/// (calmer).
const RING_FRAME_SECONDS: f32 = 0.18;
const GROUP_FRAME_SECONDS: f32 = 0.3;

/// The most Unown a ring and a group may have (the file is refused past them).
pub const MAX_RING: usize = 200;
/// See [`MAX_RING`].
pub const MAX_GROUP: usize = 60;

/// One ring of a zone's swarm (tiles; `h` the ground's height at its centre).
#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    /// Centre across and down (tiles, with fractions).
    pub x: f32,
    pub z: f32,
    /// The ground's height there (tiles).
    pub h: f32,
    /// How many Unown (at most [`MAX_RING`]).
    pub count: usize,
    /// Radius (tiles).
    pub radius: f32,
    /// How high above the ground (tiles).
    pub lift: f32,
    /// The boss's own ring (more streams, an ellipse).
    pub boss: bool,
}

/// A group roaming round a home (tiles; `h` the ground's height there).
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    /// Home across and down (tiles, with fractions).
    pub x: f32,
    pub z: f32,
    /// The ground's height there (tiles).
    pub h: f32,
    /// How many Unown (at most [`MAX_GROUP`]).
    pub count: usize,
    /// How far from home the group goes (tiles).
    pub roam: f32,
    /// How high above the ground (tiles): over the trees and the rock round its roam.
    pub lift: f32,
}

/// The swarm of a scene's zones: its rings, its groups, the walls they keep off and the Unown
/// pictures they're drawn with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swarm {
    pub rings: Vec<Ring>,
    pub groups: Vec<Group>,
    /// The zones' wall maps (the rings keep off them).
    pub walls: Vec<Walls>,
    /// The Unown letters (none when no zone has a swarm).
    pub pictures: Pictures,
}

impl Swarm {
    /// The swarm of `zones` in `file` (the ROM's [`EFFECTS_FILE`]), in tiles; none for zones it
    /// doesn't list. A ring or group past [`MAX_RING`] / [`MAX_GROUP`], or Unown to draw in a
    /// file with no letters to draw them with, is an error.
    pub fn from_file(file: &EffectsFile, zones: &[u32]) -> Result<Swarm, String> {
        let mut out = Swarm::default();
        for &z in zones {
            // Rust note: `u16::try_from` fails for a number that doesn't fit (no such zone in the
            // file); `.ok().and_then(..)` turns that into "none".
            let Some(zone) = u16::try_from(z).ok().and_then(|z| file.zones.get(&z)) else { continue };
            if let Some(r) = zone.rings.iter().find(|r| r.count as usize > MAX_RING) {
                return Err(format!(
                    "{EFFECTS_FILE}: zone {z}: a ring of {} Unown (at most {MAX_RING})",
                    r.count
                ));
            }
            if let Some(g) = zone.groups.iter().find(|g| g.count as usize > MAX_GROUP) {
                return Err(format!(
                    "{EFFECTS_FILE}: zone {z}: a group of {} Unown (at most {MAX_GROUP})",
                    g.count
                ));
            }
            if zone.walls.w > 0 {
                out.walls.push(zone.walls.clone());
            }
            out.rings.extend(zone.rings.iter().map(|r| Ring {
                x: tiles(r.x),
                z: tiles(r.z),
                h: tiles(r.h),
                count: r.count as usize,
                radius: tiles(r.radius),
                lift: tiles(r.lift),
                boss: r.boss,
            }));
            out.groups.extend(zone.groups.iter().map(|g| Group {
                x: tiles(g.x),
                z: tiles(g.z),
                h: tiles(g.h),
                count: g.count as usize,
                roam: tiles(g.roam),
                lift: tiles(g.lift),
            }));
            if !(zone.rings.is_empty() && zone.groups.is_empty()) && file.letters.frames.is_empty() {
                // (drawn with no pictures, the swarm would be silently missing)
                return Err(format!("{EFFECTS_FILE}: zone {z} has a swarm, but the file has no letters"));
            }
        }
        if !(out.rings.is_empty() && out.groups.is_empty()) {
            out.pictures = Pictures::from_letters(&file.letters)?;
        }
        Ok(out)
    }
}

/// The timeline's `unown`: the swarm drawn in the flight (with no keys, at its ordinary pace).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Unown {
    /// A Unown's size against a person's (a 32-pixel frame = two tiles high at 1).
    #[serde(default = "default_size")]
    pub size: f32,
    /// How the pace changes over time (between keys it runs straight from one to the next;
    /// before the first and after the last it stays).
    #[serde(default)]
    pub keys: Vec<UnownKey>,
}

/// One moment of the swarm's pace.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UnownKey {
    /// When (seconds).
    pub t: f32,
    /// How fast they go round (1 = their ordinary pace).
    #[serde(default = "one")]
    pub speed: f32,
    /// How far out (1 = the ring's radius).
    #[serde(default = "one")]
    pub spread: f32,
}

fn default_size() -> f32 {
    0.6
}
fn one() -> f32 {
    1.0
}

impl Unown {
    /// The refusals for a timeline's checks: keys out of order, a pace or size that isn't one.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !(self.size > 0.0 && self.size.is_finite()) {
            out.push(format!("unown: size {} isn't above 0", self.size));
        }
        for w in self.keys.windows(2) {
            if w[1].t < w[0].t {
                out.push(format!("unown: key at {} comes after the one at {}", w[1].t, w[0].t));
            }
        }
        for k in &self.keys {
            if !(k.speed >= 0.0 && k.spread >= 0.0 && k.speed.is_finite() && k.spread.is_finite()) {
                out.push(format!("unown: key at {}: speed and spread must be 0 or more", k.t));
            }
        }
        out
    }

    /// (how far round they've gone by `t`: seconds at the ordinary pace, the spread at `t`).
    pub fn pace(&self, t: f32) -> (f32, f32) {
        let k = &self.keys;
        let (Some(first), Some(last)) = (k.first(), k.last()) else { return (t, 1.0) };
        if t <= first.t {
            return (t * first.speed, first.spread);
        }
        // the speed's integral: before the first key at its speed, then each piece's trapezium
        let mut gone = first.t * first.speed;
        for w in k.windows(2) {
            let (a, b) = (w[0], w[1]);
            let span = b.t - a.t;
            if t <= b.t {
                let f = if span > 0.0 { (t - a.t) / span } else { 1.0 };
                let speed = a.speed + (b.speed - a.speed) * f;
                gone += (t - a.t) * (a.speed + speed) * 0.5;
                return (gone, a.spread + (b.spread - a.spread) * f);
            }
            gone += span * (a.speed + b.speed) * 0.5;
        }
        (gone + (t - last.t) * last.speed, last.spread)
    }
}

/// A repeatable number 0..1 for (ring, number, which) ([`crate::leaves`]' mixer).
fn rnd(ring: usize, i: usize, k: u64) -> f32 {
    crate::particles::rnd(0x5357_4152_4D00 ^ (ring as u64).wrapping_mul(0xD1B5_4A32_D192_ED03), i, k)
}

/// When a frame is: how far round the swarm has gone (seconds at the ordinary pace), its spread,
/// and the clock (the bob).
#[derive(Clone, Copy, Debug)]
pub struct When {
    pub gone: f32,
    pub spread: f32,
    pub t: f32,
}

/// Unown `i` of ring `ring` (its number in the file) at `w`: (centre in tiles, how near the
/// ring's front it is from `toward` (-1 the far side, 1 the near side), which letter of
/// `letters`, the clock time its frames are offset by).
pub fn unown_at(
    r: &Ring,
    ring: usize,
    i: usize,
    w: When,
    toward: [f32; 2],
    letters: usize,
) -> (V3, f32, usize, f32) {
    let When { gone, spread, t } = w;
    let streams = if r.boss { BOSS_STREAMS } else { OTHER_STREAMS };
    let (k, at) = (i % streams, i / streams);
    // the stream's own (numbers 1000 + k, so they never repeat a Unown's)
    let st = |w: u64| rnd(ring, 1000 + k, w);
    let way = if (ring + k) % 2 == 1 { -1.0 } else { 1.0 };
    let speed = (0.6 + 0.4 * st(1)) * way;
    let radius = 0.75 + 0.5 * st(2);
    let tilt = 0.2 + 0.5 * st(3);
    let tilt_phase = st(4) * TAU;
    let angle0 = st(0) * TAU - way * at as f32 * STREAM_GAP + (rnd(ring, i, 1) * 2.0 - 1.0) * STREAM_JITTER;
    let a = angle0 + speed * gone;
    let rad = r.radius * radius * (0.94 + 0.12 * rnd(ring, i, 2)) * spread;
    let (s, c) = a.sin_cos();
    let squash = if r.boss { DEPTH_SQUASH } else { 1.0 };
    let (dx, dz) = (rad * c, rad * s * squash);
    let lift = -0.15 + 0.4 * rnd(ring, i, 3);
    let bob = (0.04 + 0.06 * rnd(ring, i, 4))
        * (TAU * (0.8 + 0.6 * rnd(ring, i, 5)) * t + rnd(ring, i, 6) * TAU).sin();
    let y = r.h + r.lift + lift + tilt * (a + tilt_phase).sin() + bob;
    // the near side: toward the eye from the ring's centre
    let len = (dx * dx + dz * dz).sqrt().max(1e-4);
    let near = (dx * toward[0] + dz * toward[1]) / len;
    let letter = (rnd(ring, i, 7) * letters as f32) as usize % letters.max(1);
    ([r.x + dx, y, r.z + dz], near, letter, rnd(ring, i, 8) * 0.36)
}

/// A group's own numbers (5000 + its number: never a ring's).
fn group_rnd(group: usize, i: usize, k: u64) -> f32 {
    rnd(5000 + group, i, k)
}

/// A group's middle's two waves an axis: (Hz, how far: of its roam across and down, of
/// [`GROUP_RISE`] up), each at [`GROUP_PACE`] of that speed times 0.8..1.2.
const GROUP_WAVES: [(f32, f32); 2] = [(0.11, 0.7), (0.29, 0.3)];
const GROUP_PACE: f32 = 0.6;
/// How far a group's middle rises and falls (tiles).
const GROUP_RISE: f32 = 0.6;
/// How far behind the one before each Unown of a group follows the middle's path (seconds).
const TRAIL_SECONDS: f32 = 0.45;
/// How far a group Unown bobs (tiles).
const GROUP_BOB: f32 = 0.15;

/// Where group `gi`'s middle is at `t` against its home (tiles, -1..1 of its roam across, down,
/// and of [`GROUP_RISE`] up): a smooth wander, no jumps (`t` may be before 0: a trail's tail).
fn group_middle(gi: usize, t: f32) -> [f32; 3] {
    let gr = |k: u64| group_rnd(gi, 0, k);
    let wander = |axis: u64| -> f32 {
        GROUP_WAVES
            .iter()
            .enumerate()
            .map(|(n, &(hz, amp))| {
                let k = axis * 10 + n as u64;
                amp * (TAU * hz * GROUP_PACE * (0.8 + 0.4 * gr(k)) * t + gr(k + 5) * TAU).sin()
            })
            .sum()
    };
    [wander(1), wander(2), wander(3)]
}

/// Unown `i` of group `gi` at `t`: (centre in tiles, which letter of `letters`, the clock time
/// its frames are offset by). It is where the group's middle was `i` × [`TRAIL_SECONDS`] ago,
/// on its own slow circle round that (either way), bobbing.
pub fn group_unown_at(g: &Group, gi: usize, i: usize, t: f32, letters: usize) -> (V3, usize, f32) {
    let r = |k: u64| group_rnd(gi, 100 + i, k);
    let [mx, mz, my] = group_middle(gi, t - i as f32 * TRAIL_SECONDS);
    let way = if r(0) < 0.5 { -1.0 } else { 1.0 };
    let a = r(1) * TAU + way * (1.0 + 0.6 * r(2)) * t;
    let rad = 0.3 + 0.25 * r(3);
    let (s, c) = a.sin_cos();
    let bob = GROUP_BOB * (TAU * (0.3 + 0.2 * r(6)) * t + r(7) * TAU).sin();
    let x = g.x + mx * g.roam + rad * c;
    let z = g.z + mz * g.roam + rad * s;
    let y = g.h + g.lift + my * GROUP_RISE + bob;
    let letter = (r(12) * letters as f32) as usize % letters.max(1);
    ([x, y, z], letter, r(13) * 0.6)
}

/// Unown `i` of ring `ring` at `t` off the walls: [`unown_at`]'s place pushed (its goal's push
/// eased over the frames before), the rest as [`unown_at`]'s. `pace` = the timeline's
/// ([`Unown::pace`]).
#[allow(clippy::too_many_arguments)]
pub fn ring_unown(
    r: &Ring,
    ring: usize,
    i: usize,
    pace: &Unown,
    t: f32,
    toward: [f32; 2],
    letters: usize,
    walls: &[Walls],
) -> (V3, f32, usize, f32) {
    let when = |t: f32| {
        let (gone, spread) = pace.pace(t);
        When { gone, spread, t }
    };
    let (c, near, letter, beat) = unown_at(r, ring, i, when(t), toward, letters);
    if walls.is_empty() {
        return (c, near, letter, beat);
    }
    let n = frames_back(t, UNOWN_WINDOW);
    let push = eased(
        UNOWN_EASE,
        (0..=n).rev().map(|j| {
            let (g, ..) = unown_at(r, ring, i, when(t - j as f32 / FPS), toward, letters);
            wall_target(walls, [g[0], g[2]])
        }),
    );
    ([c[0] + push[0], c[1], c[2] + push[1]], near, letter, beat)
}

/// Every Unown of group `gi` at `t` (as [`group_unown_at`]: centre, letter, beat).
pub fn group_unowns(g: &Group, gi: usize, t: f32, letters: usize) -> Vec<(V3, usize, f32)> {
    (0..g.count).map(|i| group_unown_at(g, gi, i, t, letters)).collect()
}

/// The Unown pictures: each letter's two front frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pictures {
    pub frames: Vec<[Arc<Texture>; 2]>,
}

impl Pictures {
    /// The file's letters as pictures, as the game draws them (16 colours of their shared
    /// palette, colour 0 see-through).
    pub fn from_letters(letters: &Letters) -> Result<Pictures, String> {
        let picture = |n: usize, f: usize, texels: &[u8]| {
            mapmodel::decode_texels(
                &format!("unown {n} {f}"),
                3, // (the DS's 16-colour format)
                (LETTER_SIZE, LETTER_SIZE),
                true,
                texels,
                &letters.palette,
            )
            .map(|t| Arc::new(crate::model::picture(t)))
            .map_err(|e| format!("{EFFECTS_FILE}: letter {n}: {e}"))
        };
        let frames = letters
            .frames
            .iter()
            .enumerate()
            .map(|(n, [a, b])| Ok([picture(n, 0, a)?, picture(n, 1, b)?]))
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Pictures { frames })
    }
}

/// The tint of a Unown by how near the ring's front it is: pale blue in front, violet at the
/// sides, a dim blue behind (multiplied with its picture, as the DS's modulate).
fn tint(near: f32) -> [f32; 4] {
    const FRONT: [f32; 3] = [0.78, 0.88, 1.0];
    const SIDE: [f32; 3] = [0.82, 0.68, 1.0];
    const BACK: [f32; 3] = [0.5, 0.56, 0.82];
    let (a, b, f) = if near >= 0.0 { (SIDE, FRONT, near) } else { (SIDE, BACK, -near) };
    let c: [f32; 3] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * f.clamp(0.0, 1.0));
    [c[0], c[1], c[2], 1.0]
}

/// Every Unown at `t` as one model of camera-facing quads (`right` / `up` = the camera's axes,
/// `eye` its place: world units), one material per picture.
pub fn unown_model(u: &Unown, swarm: &Swarm, t: f32, eye: V3, right: V3, up: V3) -> Model {
    let pics = &swarm.pictures;
    let mut m = Model::default();
    if pics.frames.is_empty() {
        return m;
    }
    for (n, pair) in pics.frames.iter().enumerate() {
        for (f, tex) in pair.iter().enumerate() {
            let v = m.textures.len();
            m.textures.push(Texture::clone(tex));
            m.materials.push(Material {
                name: format!("unown {n} {f}"),
                texture: Some(v),
                clamp: [true, true],
                ..Default::default()
            });
            m.meshes.push(Mesh { material: v, ..Default::default() });
        }
    }
    let normal = crate::vec3::cross(right, up);
    // one Unown's quad: centre in tiles, how near its ring's front, letter, frame offset, how long
    // a frame shows
    let mut put = |c: V3, near: f32, letter: usize, beat: f32, frame_seconds: f32| {
        let c: V3 = c.map(|v| v * TILE_UNITS);
        let frame = ((t + beat) / frame_seconds) as usize % 2;
        let tex = &pics.frames[letter][frame];
        // a 32-pixel frame = 32 world units at size 1; a little larger in front
        let h = tex.height as f32 * u.size * (0.9 + 0.2 * near.max(0.0));
        let h = h * crate::particles::near_fade(c, eye);
        if h <= 0.0 {
            return;
        }
        let w = h * tex.width as f32 / tex.height.max(1) as f32;
        let corners = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)]
            .map(|(sx, sy)| std::array::from_fn(|k| c[k] + right[k] * w * sx + up[k] * h * sy));
        crate::model::push_quad(
            &mut m.meshes[letter * 2 + frame],
            corners,
            normal,
            tint(near),
            crate::model::CARD_UV,
        );
    };
    let letters = pics.frames.len();
    for (ri, r) in swarm.rings.iter().enumerate() {
        let to_eye = [eye[0] / TILE_UNITS - r.x, eye[2] / TILE_UNITS - r.z];
        let len = (to_eye[0] * to_eye[0] + to_eye[1] * to_eye[1]).sqrt().max(1e-4);
        let toward = [to_eye[0] / len, to_eye[1] / len];
        for i in 0..r.count {
            let (c, near, letter, beat) = ring_unown(r, ri, i, u, t, toward, letters, &swarm.walls);
            put(c, near, letter, beat, RING_FRAME_SECONDS);
        }
    }
    for (gi, g) in swarm.groups.iter().enumerate() {
        for (c, letter, beat) in group_unowns(g, gi, t, letters) {
            // (a group has no front: the tint between the ring's front and its sides)
            put(c, 0.5, letter, beat, GROUP_FRAME_SECONDS);
        }
    }
    m.meshes.retain(|me| !me.indices.is_empty());
    m
}

#[cfg(test)]
mod tests;
