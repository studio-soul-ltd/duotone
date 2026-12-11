//! Leaves blowing across a flythrough (`plan.rs`): small pixel-art leaves in the air round
//! the camera, carried by the wind, swaying, spinning, slowly falling. Where each one is depends
//! only on its number, the seed and the time, so a re-render gives the same frames.
//!
//! They live in a box of air that travels with the camera, but each leaf's place is fixed in the
//! world (the box only decides which copy of the repeating pattern is near): moving the camera
//! gives real parallax, and a leaf that leaves the box on one side comes back on the other.
//! Near the box's sides, top and bottom a leaf shrinks to nothing ([`EDGE`]), so the swap is
//! never seen.

use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::season::Season;
use crate::vec3::V3;
use serde::Deserialize;

/// The `leaves` settings of a flythrough plan or an opening's timeline (a misspelt field is
/// refused, as everywhere in the timeline).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Leaves {
    /// How many in the box (the box is `span` tiles across and deep).
    #[serde(default = "default_count")]
    pub count: usize,
    /// The box's width and depth in tiles, round the camera.
    #[serde(default = "default_span")]
    pub span: f32,
    /// Lowest and highest heights, tiles.
    #[serde(default = "default_heights")]
    pub heights: [f32; 2],
    /// Wind speed, tiles a second (the direction is the plan's `wind`).
    #[serde(default = "default_speed")]
    pub speed: f32,
    /// Changes every leaf.
    #[serde(default)]
    pub seed: u64,
    /// The kinds blowing about, each about as often (none = the season's: [`LeafKind::of`]).
    #[serde(default)]
    pub kinds: Vec<LeafKind>,
}

/// A kind of leaf (or a snowflake): its picture.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LeafKind {
    /// A dark green leaf.
    Green,
    /// A light green leaf.
    Light,
    /// An orange autumn leaf.
    Orange,
    /// A red autumn leaf.
    Red,
    /// A golden autumn leaf.
    Gold,
    /// A snowflake (round: its tumble doesn't show).
    Snow,
}

impl LeafKind {
    /// The kinds a season blows about when the file names none: greens in spring and summer,
    /// autumn's colours, winter's snow.
    pub fn of(season: Season) -> &'static [LeafKind] {
        match season {
            Season::Spring | Season::Summer => &[LeafKind::Green, LeafKind::Light],
            Season::Autumn => &[LeafKind::Orange, LeafKind::Red, LeafKind::Gold],
            Season::Winter => &[LeafKind::Snow],
        }
    }

    /// Its picture: shape (`.` see-through, `d` dark edge, `m` mid, `l` light, `r` the rib)
    /// and those four colours.
    fn look(self) -> (&'static [&'static str; 8], [[u8; 3]; 4]) {
        const LEAF: [&str; 8] =
            ["......dd", "....ddld", "...dlllm", "..dllrmd", ".dlmrmd.", ".dmrmd..", "drmdd...", "dd......"];
        const FLAKE: [&str; 8] =
            ["........", "........", "...dd...", "..dlld..", "..dlmd..", "...dd...", "........", "........"];
        match self {
            LeafKind::Green => (&LEAF, [[34, 86, 44], [66, 140, 60], [118, 190, 86], [40, 100, 46]]),
            LeafKind::Light => (&LEAF, [[70, 104, 30], [128, 168, 52], [190, 214, 96], [88, 124, 36]]),
            LeafKind::Orange => (&LEAF, [[110, 52, 24], [196, 112, 40], [236, 176, 78], [140, 70, 28]]),
            LeafKind::Red => (&LEAF, [[96, 24, 20], [170, 46, 32], [214, 92, 60], [120, 34, 24]]),
            LeafKind::Gold => (&LEAF, [[120, 88, 20], [206, 162, 44], [246, 214, 96], [150, 110, 28]]),
            LeafKind::Snow => (&FLAKE, [[184, 196, 220], [226, 232, 244], [255, 255, 255], [226, 232, 244]]),
        }
    }
}

impl Leaves {
    /// The kinds blowing about in `season`: the file's, else the season's.
    pub fn kinds_in(&self, season: Season) -> &[LeafKind] {
        if self.kinds.is_empty() {
            LeafKind::of(season)
        } else {
            &self.kinds
        }
    }
}

fn default_count() -> usize {
    420
}
fn default_span() -> f32 {
    44.0
}
fn default_heights() -> [f32; 2] {
    [0.5, 14.0]
}
fn default_speed() -> f32 {
    2.4
}

/// The share of the box (each way) over which a leaf shrinks away towards a side, the top or
/// the bottom, where it is swapped to the other side.
pub const EDGE: f32 = 0.15;

/// How much of a leaf shows at `p` in a box `size` long (0 at either end, 1 inside [`EDGE`]),
/// eased.
fn edge_fade(p: f32, size: f32) -> f32 {
    let k = (p.min(size - p) / (EDGE * size)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// Nearer the camera than this (world units) a leaf isn't drawn; it shrinks away over the
/// same distance before ([`leaves_model`]).
const NEAR: f32 = 1.5 * TILE_UNITS;

/// How far a leaf at `c` is past [`NEAR`] from the camera (0 inside it; [`edge_fade`] of this
/// over `2 * NEAR` is 1 from twice [`NEAR`] on, as only its first half counts).
fn near_eye(c: V3, eye: V3) -> f32 {
    let d = ((c[0] - eye[0]).powi(2) + (c[1] - eye[1]).powi(2) + (c[2] - eye[2]).powi(2)).sqrt();
    (d - NEAR).clamp(0.0, NEAR)
}

/// A repeatable number 0..1 for (leaf, which).
fn rnd(seed: u64, i: usize, k: u64) -> f32 {
    let mut z = seed ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ k.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

/// `x` brought into `lo .. lo + size` (a repeating pattern).
fn wrap(x: f32, lo: f32, size: f32) -> f32 {
    lo + (x - lo).rem_euclid(size)
}

/// One leaf at time `t`: centre (world units), size (world units), spin (radians), how much of
/// its face shows (-1..1: it tumbles), which of `kinds` kinds it is.
pub fn leaf_at(l: &Leaves, i: usize, t: f32, eye: V3, wind: f32, kinds: usize) -> (V3, f32, f32, f32, usize) {
    let s = l.seed;
    let span = l.span * TILE_UNITS;
    let (lo_h, hi_h) = (l.heights[0] * TILE_UNITS, l.heights[1] * TILE_UNITS);
    let (wx, wz) = (wind.cos(), wind.sin());
    let speed = l.speed * TILE_UNITS * (0.7 + 0.6 * rnd(s, i, 1));
    let fall = TILE_UNITS * (0.25 + 0.5 * rnd(s, i, 2));
    let phase = rnd(s, i, 3) * std::f32::consts::TAU;
    let sway = TILE_UNITS * (0.4 + 0.8 * rnd(s, i, 4));
    let f = 0.6 + 0.9 * rnd(s, i, 5);
    // the leaf's place in the world (before the box)
    let x = rnd(s, i, 6) * span + wx * speed * t - wz * sway * (t * f + phase).sin();
    let z = rnd(s, i, 7) * span + wz * speed * t + wx * sway * (t * f + phase).sin();
    let y = rnd(s, i, 8) * (hi_h - lo_h) - fall * t + 0.4 * TILE_UNITS * (t * f * 1.7 + phase).cos();
    let tall = (hi_h - lo_h).max(1.0);
    let c =
        [wrap(x, eye[0] - span * 0.5, span), lo_h + y.rem_euclid(tall), wrap(z, eye[2] - span * 0.5, span)];
    let fade = edge_fade(c[0] - (eye[0] - span * 0.5), span)
        .min(edge_fade(c[2] - (eye[2] - span * 0.5), span))
        .min(edge_fade(c[1] - lo_h, tall));
    let size = TILE_UNITS * (0.28 + 0.3 * rnd(s, i, 9)) * fade;
    let spin = phase + t * (1.0 + 2.5 * rnd(s, i, 10)) * if rnd(s, i, 11) > 0.5 { 1.0 } else { -1.0 };
    let face = (t * (1.5 + 2.0 * rnd(s, i, 12)) + phase).cos();
    let variant = (rnd(s, i, 13) * kinds as f32) as usize % kinds.max(1);
    (c, size, spin, face, variant)
}

/// The pictures of `kinds` (8 × 8 pixels), pixel art in the game's manner: a leaf with a
/// dark edge, a midrib and a light side; a snowflake a small round blob.
pub fn leaf_textures(kinds: &[LeafKind]) -> Vec<Texture> {
    kinds
        .iter()
        .enumerate()
        .map(|(n, kind)| {
            let (shape, c) = kind.look();
            let mut rgba = Vec::with_capacity(8 * 8 * 4);
            for row in shape {
                for ch in row.chars() {
                    let px = match ch {
                        'd' => Some(c[0]),
                        'm' => Some(c[1]),
                        'l' => Some(c[2]),
                        'r' => Some(c[3]),
                        _ => None,
                    };
                    match px {
                        Some(p) => rgba.extend_from_slice(&[p[0], p[1], p[2], 255]),
                        None => rgba.extend_from_slice(&[0, 0, 0, 0]),
                    }
                }
            }
            Texture { name: format!("leaf{n}"), width: 8, height: 8, rgba }
        })
        .collect()
}

/// Every leaf at `t` as one model of camera-facing quads (`right` / `up` = the camera's axes),
/// of the kinds `season` blows about ([`Leaves::kinds_in`]).
pub fn leaves_model(l: &Leaves, season: Season, t: f32, eye: V3, right: V3, up: V3, wind: f32) -> Model {
    let kinds = l.kinds_in(season);
    let mut m = Model { textures: leaf_textures(kinds), ..Default::default() };
    for v in 0..kinds.len() {
        m.materials.push(Material {
            name: format!("leaf {v}"),
            texture: Some(v),
            clamp: [true, true],
            ..Default::default()
        });
        m.meshes.push(Mesh { material: v, ..Default::default() });
    }
    let n = [
        right[1] * up[2] - right[2] * up[1],
        right[2] * up[0] - right[0] * up[2],
        right[0] * up[1] - right[1] * up[0],
    ];
    for i in 0..l.count {
        let (c, size, spin, face, v) = leaf_at(l, i, t, eye, wind, kinds.len());
        // too close it would fill the screen: it shrinks away from 3 tiles to 1.5
        let size = size * edge_fade(near_eye(c, eye), 2.0 * NEAR);
        // the quad's axes: turned by `spin` in the camera's plane, its width tumbling
        let (sn, cs) = spin.sin_cos();
        // a leaf tumbles (its width turns with `face`); a snowflake is round and doesn't
        let tumbles = kinds[v] != LeafKind::Snow;
        let w = size * 0.5 * if tumbles { face.abs().max(0.15) } else { 1.0 };
        let h = size * 0.5;
        let ax: V3 = std::array::from_fn(|k| (right[k] * cs + up[k] * sn) * w);
        let ay: V3 = std::array::from_fn(|k| (-right[k] * sn + up[k] * cs) * h);
        let mesh = &mut m.meshes[v];
        let base = mesh.positions.len() as u32;
        for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            mesh.positions.push(std::array::from_fn(|k| c[k] + ax[k] * sx + ay[k] * sy));
            mesh.normals.push(n);
            mesh.colors.push([1.0; 4]);
        }
        // a leaf turned over shows its other side mirrored
        if face >= 0.0 {
            mesh.uvs.extend_from_slice(&[[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
        } else {
            mesh.uvs.extend_from_slice(&[[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]]);
        }
        mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    m.meshes.retain(|me| !me.indices.is_empty());
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leaves() -> Leaves {
        Leaves { count: 50, span: 40.0, heights: [1.0, 10.0], speed: 2.0, seed: 3, kinds: Vec::new() }
    }

    #[test]
    fn leaves_stay_in_the_box_round_the_camera() {
        let l = leaves();
        let eye = [500.0, 100.0, 800.0];
        for i in 0..l.count {
            for t in [0.0, 1.3, 7.9] {
                let (c, ..) = leaf_at(&l, i, t, eye, 0.4, 2);
                let half = l.span * TILE_UNITS * 0.5;
                assert!((c[0] - eye[0]).abs() <= half + 1e-3 && (c[2] - eye[2]).abs() <= half + 1e-3);
                assert!(c[1] >= 16.0 - 1e-3 && c[1] <= 160.0 + 1e-3);
            }
        }
    }

    #[test]
    fn the_wind_carries_them_its_way() {
        // over a short time, without the box wrapping, leaves go downwind on average
        let l = Leaves { span: 4000.0, ..leaves() };
        let eye = [0.0, 0.0, 0.0];
        let moved: f32 = (0..l.count)
            .map(|i| leaf_at(&l, i, 0.5, eye, 0.0, 2).0[0] - leaf_at(&l, i, 0.0, eye, 0.0, 2).0[0])
            .sum();
        assert!(moved > 0.0);
    }

    #[test]
    fn no_leaf_jumps_where_it_can_be_seen() {
        // frame by frame at 30 a second, with the camera flying: a leaf that moves further
        // than the wind and its sway could carry it (it was swapped across the box) is
        // invisible on both frames
        let l = leaves();
        let dt = 1.0 / 30.0;
        let eye_at = |t: f32| [500.0 + 90.0 * t, 100.0 - 4.0 * t, 800.0 - 60.0 * t];
        for i in 0..l.count {
            for f in 0..300 {
                let t = f as f32 * dt;
                let (a, sa, ..) = leaf_at(&l, i, t, eye_at(t), 0.4, 2);
                let (b, sb, ..) = leaf_at(&l, i, t + dt, eye_at(t + dt), 0.4, 2);
                let moved = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
                if moved > TILE_UNITS {
                    assert!(sa < 0.05 && sb < 0.05, "leaf {i} jumped {moved} at {t} (sizes {sa} {sb})");
                }
            }
        }
    }

    #[test]
    fn the_model_has_a_quad_per_leaf() {
        let l = leaves();
        let m =
            leaves_model(&l, Season::Spring, 1.0, [0.0, 2000.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0);
        let quads: usize = m.meshes.iter().map(|me| me.indices.len() / 6).sum();
        assert_eq!(quads, l.count);
        assert_eq!(m.textures.len(), 2, "spring: the two greens");
    }

    #[test]
    fn the_season_picks_the_kinds_unless_the_file_does() {
        let l = leaves();
        assert_eq!(l.kinds_in(Season::Summer), [LeafKind::Green, LeafKind::Light]);
        assert!(!l.kinds_in(Season::Spring).contains(&LeafKind::Orange), "no autumn leaves in spring");
        assert_eq!(l.kinds_in(Season::Winter), [LeafKind::Snow]);
        let m =
            leaves_model(&l, Season::Autumn, 1.0, [0.0, 2000.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0);
        assert_eq!((m.textures.len(), m.meshes.len()), (3, 3));
        let own = Leaves { kinds: vec![LeafKind::Gold], ..leaves() };
        assert_eq!(own.kinds_in(Season::Winter), [LeafKind::Gold]);
        assert_eq!(leaf_textures(&[LeafKind::Snow, LeafKind::Red]).len(), 2);
    }
}
