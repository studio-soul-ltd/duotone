//! The ring on the floor round the character who is being chosen (the opening's choice, in the
//! app's new look: docs/UI_LOOK_BUILD.md): part of the scene, so it lies under everyone's feet
//! and whoever stands in front of it hides it.
//!
//! It is a card lying down, like a shadow ([`crate::billboard::shadow_card`]), with a picture of
//! our own drawn here: an oval line of the game's hard pixels in the character's colours.
//!
//! - **The picture is as flat as it is seen.** The approved picture's ring is made of square
//!   pixels *on screen*, but the floor is seen from low down: a round picture's rows would be
//!   squeezed to a third of a pixel and its line would break up. So the picture is an oval,
//!   [`WIDE`] × [`HIGH`], stretched over a square of floor: seen from the choice's camera its
//!   pixels come out square again.
//! - **It is square on to the eye**, as the people's cards are, so its rows stay level.
//! - **It lies where the feet are seen.** A person's picture has an empty border under the feet
//!   ([`FEET_UP`]), so they are seen a little behind the spot the picture stands on. The ring's
//!   middle is the floor there.

use crate::billboard::{card, look_on_ground, View};
use crate::model::{CardShape, PictureMesh, Texture};
use crate::sprites::UNITS_PER_PIXEL;
use crate::timeline::Role;
use crate::vec3::V3;
use std::sync::{Arc, LazyLock};

/// The picture's width in its own pixels (the approved one's: 72 for Nate, 80 for Rosa, who
/// stands nearer).
pub const WIDE: usize = 74;

/// The picture's height: how flat the choice's camera sees the floor.
pub const HIGH: usize = 24;

/// Half of the square of floor it covers, world units (a tile is 16).
pub const RADIUS: f32 = 16.0;

/// How far up a person's picture their feet are, as a share of its height. The app's name tag
/// and its spotlight stand on the same line (the fork's `OpeningScreen`, `Spot::FeetDown`).
pub const FEET_UP: f32 = 0.10;

/// How high above the floor it lies, world units: over the shadow (0.25), so the ring is whole.
const ABOVE: f32 = 0.5;

/// The line's dark edge, both sides of it.
const EDGE: [u8; 3] = [0x10, 0x10, 0x18];

/// Nate's and Rosa's: the line's outer pixel and its inner one.
const NATE: [[u8; 3]; 2] = [[0xa8, 0xd8, 0xff], [0x3a, 0x8c, 0xff]];
const ROSA: [[u8; 3]; 2] = [[0xff, 0xb8, 0xc8], [0xff, 0x4a, 0x6e]];

/// The two pictures, made once: the card layer keeps a picture on the GPU for as long as it is
/// handed the same `Arc`.
static PICTURES: LazyLock<[Arc<Texture>; 2]> =
    LazyLock::new(|| [NATE, ROSA].map(|colours| Arc::new(picture(colours))));

/// The ring's picture: four ovals inside each other, a pixel each, and nothing within.
fn picture([light, strong]: [[u8; 3]; 2]) -> Texture {
    let mut rgba = vec![0u8; WIDE * HIGH * 4];
    let (mx, my) = ((WIDE - 1) as f32 / 2.0, (HIGH - 1) as f32 / 2.0);
    // is the pixel within the oval `k` pixels smaller all round
    let within = |x: usize, y: usize, k: usize| {
        let (rx, ry) = (WIDE as f32 / 2.0 - k as f32, HIGH as f32 / 2.0 - k as f32);
        ((x as f32 - mx) / rx).powi(2) + ((y as f32 - my) / ry).powi(2) <= 1.0
    };
    for y in 0..HIGH {
        for x in 0..WIDE {
            // Rust note: `(0..4).rev().find(...)` looks for the innermost oval the pixel is in,
            // and `Option<usize>` says there may be none.
            let innermost = (0..5).rev().find(|&k| within(x, y, k));
            let colour = match innermost {
                Some(0 | 3) => EDGE,
                Some(1) => light,
                Some(2) => strong,
                _ => continue, // outside, or inside the ring: see-through
            };
            let at = (y * WIDE + x) * 4;
            rgba[at..at + 3].copy_from_slice(&colour);
            rgba[at + 3] = 255;
        }
    }
    Texture { name: "ring".into(), width: WIDE, height: HIGH, rgba }
}

/// The floor's spot (at `foot`'s height) that the eye sees behind the feet of a picture `w` × `h`
/// pixels standing on `foot`. Seen from the floor or lower there is none: the foot itself.
fn under_the_feet(foot: V3, (w, h): (u32, u32), view: &View) -> V3 {
    let corners = card(foot, 0.0, w as f32 * UNITS_PER_PIXEL, h as f32 * UNITS_PER_PIXEL, view);
    let feet = foot[1] + (corners[3][1] - corners[0][1]) * FEET_UP;
    let above_feet = view.eye[1] - feet;
    if above_feet < 1.0 {
        return foot;
    }
    // along the eye's line through the feet, down to the floor; no further than a tile
    let far = (view.eye[1] - foot[1]) / above_feet - 1.0;
    let (dx, dz) = ((foot[0] - view.eye[0]) * far, (foot[2] - view.eye[2]) * far);
    let short = (crate::model::TILE_UNITS / dx.hypot(dz).max(1e-3)).min(1.0);
    [foot[0] + dx * short, foot[1], foot[2] + dz * short]
}

/// The ring round someone whose picture is `size` pixels and stands on `foot`, in the colours of
/// `role`; `None` for anyone but the boy and the girl. The floor is taken as level, at the
/// foot's height: the choice stands on a level one, and a railing's or a cliff's tile behind it
/// must not bend the ring.
pub fn ring_card(role: Role, foot: V3, size: (u32, u32), view: &View) -> Option<PictureMesh> {
    let pic = match role {
        Role::Boy => &PICTURES[0],
        Role::Girl => &PICTURES[1],
        _ => return None,
    };
    let middle = under_the_feet(foot, size, view);
    let n = look_on_ground(view, middle);
    // Rust note: `from_fn` makes the array by calling the function with each index, 0 to 8.
    let grid = std::array::from_fn(|k| {
        let across = ((k % 3) as f32 - 1.0) * RADIUS; // to the eye's right
        let away = (1.0 - (k / 3) as f32) * RADIUS; // the picture's first row is the far one
        [middle[0] - n.1 * across + n.0 * away, foot[1] + ABOVE, middle[2] + n.0 * across + n.1 * away]
    });
    Some(PictureMesh { pic: pic.clone(), shape: CardShape::Shadow { grid } })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vec3::{norm, sub};

    fn view(eye: V3) -> View {
        View { eye, fwd: norm(sub([0.0; 3], eye)) }
    }

    fn pixel(t: &Texture, x: usize, y: usize) -> [u8; 4] {
        let at = (y * t.width + x) * 4;
        [t.rgba[at], t.rgba[at + 1], t.rgba[at + 2], t.rgba[at + 3]]
    }

    #[test]
    fn its_line_is_a_pixel_of_each_colour_between_two_dark_ones() {
        for (t, [light, strong]) in PICTURES.iter().zip([NATE, ROSA]) {
            // up the middle column, and in from the left along the middle row
            // (Rust note: `as fn(…)` makes both closures the one type an array needs)
            for at in [(|k| (WIDE / 2, k)) as fn(usize) -> (usize, usize), |k| (k, HIGH / 2)] {
                for (k, colour) in [EDGE, light, strong, EDGE].into_iter().enumerate() {
                    let (x, y) = at(k);
                    assert_eq!(pixel(t, x, y)[..3], colour, "{x}, {y}");
                    assert_eq!(pixel(t, x, y)[3], 255);
                }
                let (x, y) = at(4);
                assert_eq!(pixel(t, x, y)[3], 0, "the inside is the floor");
            }
            assert_eq!(pixel(t, 0, 0)[3], 0, "and so is the corner");
            // whole or not there: a half see-through texel would be drawn in the blended pass
            assert!(t.rgba.chunks(4).all(|p| p[3] == 0 || p[3] == 255));
            // the same on both sides
            for y in 0..HIGH {
                for x in 0..WIDE {
                    assert_eq!(pixel(t, x, y), pixel(t, WIDE - 1 - x, HIGH - 1 - y));
                }
            }
        }
    }

    #[test]
    fn it_lies_level_and_square_on_to_the_eye_round_the_feet_as_they_are_seen() {
        let foot = [100.0, 12.0, 50.0];
        for eye in [[100.0, 70.0, 230.0], [260.0, 60.0, 120.0], [40.0, 90.0, -80.0]] {
            let v = view(eye);
            let ring = ring_card(Role::Boy, foot, (32, 32), &v).unwrap();
            let grid = ring.shape.positions();
            assert!(grid.iter().all(|p| p[1] == foot[1] + ABOVE));
            // its middle, the floor behind the feet: the eye's line to it goes through them
            let (middle, c) = (grid[4], card(foot, 0.0, 32.0, 32.0, &v));
            let feet = foot[1] + (c[3][1] - c[0][1]) * FEET_UP;
            let along = ((foot[0] - eye[0]).hypot(foot[2] - eye[2]))
                / ((middle[0] - eye[0]).hypot(middle[2] - eye[2]));
            let seen = eye[1] + (foot[1] - eye[1]) * along;
            assert!((seen - feet).abs() < 0.05, "{eye:?}: {seen} for {feet}");
            // the far row is further from the eye, and its two ends as far as each other
            let far = |p: V3| (p[0] - eye[0]).hypot(p[2] - eye[2]);
            assert!(far(grid[1]) > far(grid[4]) && far(grid[4]) > far(grid[7]));
            assert!((far(grid[0]) - far(grid[2])).abs() < 0.01, "{eye:?}");
            // as wide as it is deep
            let long = |a: V3, b: V3| (a[0] - b[0]).hypot(a[2] - b[2]);
            assert!((long(grid[3], grid[5]) - 2.0 * RADIUS).abs() < 0.01);
            assert!((long(grid[1], grid[7]) - 2.0 * RADIUS).abs() < 0.01);
        }
    }

    #[test]
    fn only_the_two_to_choose_from_have_one_each_with_a_picture_of_its_own() {
        let v = view([0.0, 60.0, 200.0]);
        let of = |role| ring_card(role, [0.0; 3], (32, 32), &v);
        let (boy, girl) = (of(Role::Boy).unwrap(), of(Role::Girl).unwrap());
        assert!(!Arc::ptr_eq(&boy.pic, &girl.pic));
        // the same picture every frame: the card layer uploads it once
        assert!(Arc::ptr_eq(&boy.pic, &of(Role::Boy).unwrap().pic));
        assert!(of(Role::Pokemon).is_none() && of(Role::Extra).is_none());
    }

    #[test]
    fn an_eye_on_the_floor_leaves_it_round_the_foot() {
        let ring = ring_card(Role::Girl, [5.0, 0.0, 6.0], (32, 32), &view([5.0, 1.0, 90.0])).unwrap();
        let middle = ring.shape.positions()[4];
        assert!((middle[0] - 5.0).abs() < 1e-3 && (middle[2] - 6.0).abs() < 1e-3);
        // and just over the feet it doesn't run off towards the horizon
        let ring = ring_card(Role::Girl, [5.0, 0.0, 6.0], (32, 32), &view([5.0, 4.5, 90.0])).unwrap();
        assert!((ring.shape.positions()[4][2] - 6.0).abs() <= crate::model::TILE_UNITS + 1e-3);
    }
}
