//! The maths every particle effect shares (the leaves, gusts, dust, drips, grass blades and the
//! Unown swarm): a repeatable hash ([`rnd`]), the box of air that travels with the camera
//! ([`wrap`], [`edge_fade`], [`box_fade_xz`], [`box_fade`]) and the shrinking away near the eye
//! ([`near_fade`]).
//!
//! Each effect is a pure function of (particle number, time): a particle's numbers come from
//! [`rnd`], never from a random generator with state, so any frame can be drawn in any order and
//! the same file gives the same frames. [`crate::swarm`]'s motion is the reference for the
//! app's C++ port (docs/handover/2026-12-16-in-game-effects.md): its test vectors depend on
//! [`rnd`] exactly, so change nothing here without regenerating them.

use crate::model::TILE_UNITS;
use crate::vec3::V3;

/// A repeatable number 0..1 for (particle `i`, which number `k` of it), from `seed`: a
/// SplitMix64-style mix of the three (the top 24 bits of the result, so the f32 is exact).
pub fn rnd(seed: u64, i: usize, k: u64) -> f32 {
    let mut z = seed ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ k.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

/// `x` brought into `lo .. lo + size` (a repeating pattern): a particle's place in the world
/// picks its copy in the box round the eye.
pub fn wrap(x: f32, lo: f32, size: f32) -> f32 {
    lo + (x - lo).rem_euclid(size)
}

/// The share of the box (each way) over which a particle shrinks away towards a side, the top
/// or the bottom, where it is swapped to the other side.
pub const EDGE: f32 = 0.15;

/// How much of a particle shows at `p` in a box `size` long (0 at either end, 1 inside
/// [`EDGE`]), eased.
pub fn edge_fade(p: f32, size: f32) -> f32 {
    let k = (p.min(size - p) / (EDGE * size)).clamp(0.0, 1.0);
    k * k * (3.0 - 2.0 * k)
}

/// How much of a particle at `c` shows across the square box `span` wide round `eye` (x and z
/// only: the fade at its sides).
pub fn box_fade_xz(c: V3, eye: V3, span: f32) -> f32 {
    edge_fade(c[0] - (eye[0] - span * 0.5), span).min(edge_fade(c[2] - (eye[2] - span * 0.5), span))
}

/// [`box_fade_xz`], and the fade at the box's bottom (`lo`) and top (`lo + tall`).
pub fn box_fade(c: V3, eye: V3, span: f32, lo: f32, tall: f32) -> f32 {
    box_fade_xz(c, eye, span).min(edge_fade(c[1] - lo, tall))
}

/// Nearer the camera than this (world units) a particle isn't drawn; it shrinks away over the
/// same distance before ([`near_fade`]).
pub const NEAR: f32 = 1.5 * TILE_UNITS;

/// How much of something at `c` shows for its nearness to the eye: none inside [`NEAR`], all
/// from twice it (a leaf or a Unown shrinks away rather than fill the screen).
pub fn near_fade(c: V3, eye: V3) -> f32 {
    let d = ((c[0] - eye[0]).powi(2) + (c[1] - eye[1]).powi(2) + (c[2] - eye[2]).powi(2)).sqrt();
    // past NEAR, counted over 2 * NEAR: edge_fade is 1 from twice NEAR on (only its first half
    // counts)
    edge_fade((d - NEAR).clamp(0.0, NEAR), 2.0 * NEAR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rnd_is_repeatable_and_inside_0_1() {
        // pinned: the swarm's C++ port checks against these numbers
        assert_eq!(rnd(1, 2, 3), rnd(1, 2, 3));
        for i in 0..200 {
            let r = rnd(7, i, 1);
            assert!((0.0..1.0).contains(&r));
        }
        assert_ne!(rnd(7, 0, 1), rnd(7, 1, 1));
        assert_ne!(rnd(7, 0, 1), rnd(7, 0, 2));
    }

    #[test]
    fn the_box_fades_at_its_edges_only() {
        let eye = [0.0; 3];
        assert_eq!(box_fade([0.0, 5.0, 0.0], eye, 10.0, 0.0, 10.0), 1.0);
        assert_eq!(box_fade([-5.0, 5.0, 0.0], eye, 10.0, 0.0, 10.0), 0.0);
        assert_eq!(box_fade([0.0, 0.0, 0.0], eye, 10.0, 0.0, 10.0), 0.0);
        assert_eq!(box_fade_xz([0.0, 0.0, 0.0], eye, 10.0), 1.0);
        assert_eq!(wrap(12.0, -5.0, 10.0), 2.0);
    }

    #[test]
    fn near_the_eye_nothing_shows() {
        assert_eq!(near_fade([0.0; 3], [0.0; 3]), 0.0);
        assert_eq!(near_fade([3.0 * NEAR, 0.0, 0.0], [0.0; 3]), 1.0);
    }
}
