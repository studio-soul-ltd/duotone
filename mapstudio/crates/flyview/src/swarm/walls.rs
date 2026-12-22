//! The walls the ring Unown keep off (a zone's wall map in `duo/effects.bin`: its trees, cliffs and
//! pillars) and how a ring Unown's goal is pushed off them. (The groups fly above the trees and the
//! rock: nothing pushes them, [`super::group_unown_at`].)
//!
//! Each ring Unown's path ([`super::unown_at`]) is its goal; [`wall_target`] is how far the goal
//! must move to be clear. The push follows that frame by frame, a quarter of the way each frame
//! ([`UNOWN_EASE`]), so a Unown bends round a pillar rather than jumping through or across it. The
//! game keeps each push from frame to frame (`effects_motion.h` `pushUnown`); here, where any
//! moment of a flight may be drawn first, a push is worked out again from the frames just before
//! ([`eased`]): the same numbers once the earliest frame's weight has died away
//! ([`UNOWN_WINDOW`]).
//! The game's port (`effects_motion.h` `wallTarget`) is checked against [`wall_target`] by the
//! vectors (`super::tests::the_ds_ports_test_vectors_are_current`).

// (the map itself is the file's: `effects_file::Walls`)
pub use crate::effects_file::Walls;

/// How far a Unown keeps off a blocked tile (tiles); the tiles round its goal looked at (the
/// margin's reach); the farthest an open tile may be for a goal inside a wall to be pushed to it
/// (tiles; Duotone's `area_swarms.WALL_SEARCH` makes the map that wide past the rings' reach).
pub const UNOWN_MARGIN: f32 = 0.4;
const UNOWN_REACH: i32 = 1;
pub const WALL_SEARCH: i32 = 6;
/// How much of the way to its target a push moves a frame (it bends round within a few frames).
pub const UNOWN_EASE: f32 = 0.25;
/// Frames looked back to work a push out again (the first one's weight then 0.75^24 = 0.1%: the
/// same as the game's pushes, kept from frame to frame).
pub const UNOWN_WINDOW: usize = 24;
/// The game's frames a second (a push moves once a frame).
pub(super) const FPS: f32 = 60.0;

fn any_blocked(walls: &[Walls], tx: i32, tz: i32) -> bool {
    walls.iter().any(|w| w.blocked(tx, tz))
}

/// `v` clamped into the tile starting at `tile`.
fn clamp_to(v: f32, tile: i32) -> f32 {
    v.clamp(tile as f32, tile as f32 + 1.0)
}

/// How far (tiles, x / z) the goal `p` must move to be [`UNOWN_MARGIN`] clear of the walls. In the
/// open: away from each blocked tile within a tile that is nearer than the margin, by what it
/// lacks. Inside a blocked tile: to the nearest open tile no more than [`WALL_SEARCH`] tiles away
/// and the margin past its edge (none: no push), so a target is never longer than
/// [`WALL_SEARCH`] + the margin (the game keeps it in 16 bits). The game's `effects_motion.h`
/// `wallTarget`, in fixed point.
pub fn wall_target(walls: &[Walls], p: [f32; 2]) -> [f32; 2] {
    let (margin, reach) = (UNOWN_MARGIN, UNOWN_REACH);
    if walls.is_empty() {
        return [0.0; 2];
    }
    let (tx, tz) = (p[0].floor() as i32, p[1].floor() as i32);
    if !any_blocked(walls, tx, tz) {
        let mut out = [0.0f32; 2];
        for dz in -reach..=reach {
            for dx in -reach..=reach {
                if !any_blocked(walls, tx + dx, tz + dz) {
                    continue;
                }
                let a = [p[0] - clamp_to(p[0], tx + dx), p[1] - clamp_to(p[1], tz + dz)];
                let dist = a[0].hypot(a[1]);
                if dist > 0.0 && dist < margin {
                    let f = (margin - dist) / dist;
                    out = [out[0] + a[0] * f, out[1] + a[1] * f];
                }
            }
        }
        return out;
    }
    // inside: the nearest open tile, ring by ring (a tile r rings out is at least r - 1 away, so
    // once one is found within r, no farther ring can be nearer); one farther than WALL_SEARCH (a
    // corner of the last ring, up to 8.5 tiles) is not taken
    // Rust note: `Option` holds a value or none; `is_none_or(f)` is true when it's none or `f`
    // says yes of its value, `is_some_and(f)` when there is one and `f` says yes.
    let far = (WALL_SEARCH * WALL_SEARCH) as f32;
    let mut best: Option<(f32, [f32; 2])> = None;
    for r in 1..=WALL_SEARCH {
        for dz in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dz.abs() != r {
                    continue; // (the ring only)
                }
                if any_blocked(walls, tx + dx, tz + dz) {
                    continue;
                }
                let a = [clamp_to(p[0], tx + dx) - p[0], clamp_to(p[1], tz + dz) - p[1]];
                let d2 = a[0] * a[0] + a[1] * a[1];
                if d2 <= far && best.is_none_or(|(b, _)| d2 < b) {
                    best = Some((d2, a));
                }
            }
        }
        if best.is_some_and(|(b, _)| b <= (r * r) as f32) {
            break;
        }
    }
    let Some((d2, a)) = best else { return [0.0; 2] };
    let dist = d2.sqrt();
    if dist <= 0.0 {
        return [0.0; 2];
    }
    let f = (dist + margin) / dist;
    [a[0] * f, a[1] * f]
}

/// A push eased over `targets` (oldest first): straight to the first, then `ease` of the way
/// toward each next one (the game's frame-by-frame push, worked out again).
pub(super) fn eased(ease: f32, mut targets: impl Iterator<Item = [f32; 2]>) -> [f32; 2] {
    let mut v = targets.next().unwrap_or([0.0; 2]);
    for t in targets {
        v = [v[0] + (t[0] - v[0]) * ease, v[1] + (t[1] - v[1]) * ease];
    }
    v
}

/// The frames looked back from `t` (at most `window`; none before the flight's start).
pub(super) fn frames_back(t: f32, window: usize) -> usize {
    ((t * FPS + 1e-3).floor().max(0.0) as usize).min(window)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pillar() -> [Walls; 1] {
        [Walls { x: 0, z: 0, w: 3, h: 3, rows: vec!["...".into(), ".#.".into(), "...".into()] }]
    }

    /// A 14 x 14 block (tiles 0..14) with its first tile open: goals up to 7 tiles deep.
    fn block() -> [Walls; 1] {
        let rows =
            (0..14).map(|z| (0..14).map(|x| if (x, z) == (0, 0) { '.' } else { '#' }).collect()).collect();
        [Walls { x: 0, z: 0, w: 14, h: 14, rows }]
    }

    #[test]
    fn the_target_clears_a_tile_by_the_margin() {
        let w = pillar();
        // 0.1 tiles left of the pillar: pushed 0.3 further left
        let t = wall_target(&w, [0.9, 1.5]);
        assert!((t[0] + 0.3).abs() < 1e-5 && t[1].abs() < 1e-5, "{t:?}");
        // inside it, 0.2 from its left edge: out that edge and 0.4 past
        let t = wall_target(&w, [1.2, 1.5]);
        assert!((t[0] + 0.6).abs() < 1e-5 && t[1].abs() < 1e-5, "{t:?}");
        // well clear: none
        assert_eq!(wall_target(&w, [0.2, 0.2]), [0.0; 2]);
        // no walls: none
        assert_eq!(wall_target(&[], [3.5, 3.5]), [0.0; 2]);
    }

    #[test]
    fn a_goal_deep_in_a_wall_is_pushed_no_more_than_the_search_and_the_margin() {
        let w = block();
        // 5.9 tiles in from the block's left edge (x 14 is open: 14 - 8.1): out that edge
        let t = wall_target(&w, [8.1, 7.0]);
        assert!((t[0] - 6.3).abs() < 1e-4 && t[1].abs() < 1e-4, "{t:?}");
        // the open corner tile 6 rings out but 7.8 tiles away: not taken, nor anything else
        assert_eq!(wall_target(&w, [6.5, 6.5]), [0.0; 2]);
        // never longer than the search and the margin, anywhere in it
        for z in 0..28 {
            for x in 0..28 {
                let t = wall_target(&w, [x as f32 * 0.5 + 0.25, z as f32 * 0.5 + 0.25]);
                assert!(t[0].hypot(t[1]) <= WALL_SEARCH as f32 + UNOWN_MARGIN + 1e-4, "{x} {z}: {t:?}");
            }
        }
    }

    #[test]
    fn a_push_eases_toward_its_targets() {
        assert_eq!(eased(0.25, std::iter::empty()), [0.0; 2]);
        assert_eq!(eased(0.25, [[4.0, 0.0]].into_iter()), [4.0, 0.0], "straight to the first");
        assert_eq!(eased(0.25, [[0.0, 0.0], [4.0, 8.0], [4.0, 8.0]].into_iter()), [1.75, 3.5]);
        assert_eq!(frames_back(0.0, 24), 0, "none before the start");
        assert_eq!(frames_back(10.0, 24), 24);
    }
}
