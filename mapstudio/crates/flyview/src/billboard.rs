//! People and Pokémon as pictures standing in the 3D world (docs/OPENING_SCENE_PLAN.md branch
//! 2, "People in the world", Q22): what makes a flat overworld sprite look part of the town
//! instead of a sticker. Used by every flyover and opening; the Pocket Dimension's island
//! renderer is meant to build on it too, so it knows nothing of plans, timelines or crowds: it
//! takes [`Billboard`]s (a picture, where its feet are) and a [`View`], and makes cards.
//!
//! - **Feet on the ground.** The caller gives the foot on the real ground
//!   ([`crate::ground::Ground::ground_at`]: the tile's own slopes, mid-step too); the card's
//!   bottom edge stands there, `lift` above it while hopping.
//! - **A card that holds at every angle.** Each card turns square on to the line from the eye to
//!   it (not just to the camera's right: at the edge of a wide view it still faces the eye).
//!   From a high camera the game's field shows its people full height, as if the card leaned
//!   back toward the camera; a card that really leaned back would push its head into the wall
//!   behind. So the card stays **upright** (its depth is a standing person's: nothing shows
//!   through walls, feet aren't cut off) and is made **taller by exactly what leaning would
//!   show** ([`card`]): on screen it is the leaned card. Leaning stops at [`MAX_TILT_DEG`],
//!   so a camera straight overhead never stretches anyone into a pole.
//! - **The facing picture follows the camera** ([`pick_facing`]): front, back, left or right
//!   from the angle between the way someone faces and the way the eye looks at them, keeping
//!   the current picture until the angle is [`HYSTERESIS_DEG`] past the 45° boundary, so a
//!   camera turning slowly near a boundary never makes it flicker.
//! - **Part of the light.** The same shaders, fog and sky haze as the town draw them (the sky's
//!   haze works from the depth: an upright card has the depth of where it stands), each tinted
//!   by `shade` (the caller's: the ground's own colour where they stand), and each casts a soft
//!   ground shadow ([`shadow_texture`]) that follows the ground's slope.
//!
//! Everyone comes out as cards ([`PictureMesh`]) for the renderer's card layer
//! ([`crate::gl::GlScene::set_cards`]): each card names its picture by the caller's `Arc`, so a
//! picture goes to the GPU once and later frames send only the corners (the Pocket Dimension's
//! measurement found re-sending the pictures was most of a phone's frame).

use crate::ground::Ground;
use crate::model::{CardShape, PictureMesh, Texture};
use crate::sprites::UNITS_PER_PIXEL;
use crate::vec3::{add, mul, V3};
use std::collections::HashMap;
use std::sync::Arc;

/// How far a card may lean back toward a high camera, degrees. The game's own field camera looks
/// down steeply and shows its people full height; past this a camera is looking almost straight
/// down, where a full-height picture would look like a pole.
pub const MAX_TILT_DEG: f32 = 55.0;

/// How far past the 45° boundary the eye must go before someone's picture changes, degrees.
pub const HYSTERESIS_DEG: f32 = 10.0;

/// The ground shadow's darkness at its middle (0..1).
pub const SHADOW_ALPHA: f32 = 0.42;

/// The ground shadow's width as a share of the picture's width.
pub const SHADOW_WIDTH: f32 = 0.62;

/// The ground shadow's largest radius, world units (a big Pokémon's stays under 28 across).
pub const SHADOW_MAX_RADIUS: f32 = 14.0;

/// While hopping the shadow shrinks by 1 / this of its size per world unit of height…
pub const SHADOW_HOP_SHRINK: f32 = 32.0;

/// …down to at least this share of its size.
pub const SHADOW_HOP_MIN: f32 = 0.6;

/// The shadow's picture, made once ([`shadow_texture`]): every shadow shares this one `Arc`,
/// so the card layer keeps one copy on the GPU.
///
/// Rust note: a `static` with `LazyLock` is made the first time it is used and then shared by
/// everyone, for the whole run.
static SHADOW: std::sync::LazyLock<Arc<Texture>> = std::sync::LazyLock::new(|| Arc::new(shadow_texture()));

/// The radius of the shadow under a picture `w` world units wide, `lift` units above the ground.
pub fn shadow_radius(w: f32, lift: f32) -> f32 {
    let full = (w * SHADOW_WIDTH * 0.5).min(SHADOW_MAX_RADIUS);
    full * (1.0 - lift / SHADOW_HOP_SHRINK).clamp(SHADOW_HOP_MIN, 1.0)
}

/// Where the camera is: what a card turns to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The eye (world units).
    pub eye: V3,
    /// The camera's forward (length 1): used only for someone straight under the eye.
    pub fwd: V3,
}

/// Someone drawn this frame.
#[derive(Clone, Debug)]
pub struct Billboard {
    /// (model, picture facing): names its material, stable across frames.
    pub key: (u16, u16),
    /// The picture.
    pub pic: Arc<Texture>,
    /// The bottom middle of the picture on the ground (world units).
    pub foot: V3,
    /// Height above the ground (a hop), world units; the shadow stays on the ground.
    pub lift: f32,
    /// Whether it has a shadow on the ground (not when it stands on a railing: [`Figure::perch`]).
    ///
    /// [`Figure::perch`]: crate::people::Figure::perch
    pub shadow: bool,
    /// Colour the picture is multiplied by (1, 1, 1 = as the ROM has it).
    pub shade: [f32; 3],
}

/// The way the eye looks at a spot, on the ground (x, z), length 1. Straight under the eye it is
/// the camera's own forward on the ground.
pub fn look_on_ground(view: &View, at: V3) -> (f32, f32) {
    let (dx, dz) = (at[0] - view.eye[0], at[2] - view.eye[2]);
    let len = (dx * dx + dz * dz).sqrt();
    if len > 1e-3 {
        return (dx / len, dz / len);
    }
    let len = (view.fwd[0] * view.fwd[0] + view.fwd[2] * view.fwd[2]).sqrt().max(1e-6);
    (view.fwd[0] / len, view.fwd[2] / len)
}

/// A card's corners standing at `foot` (+ `lift` up), `w` × `h` world units, turned to the eye
/// and lengthened as the leaned card would show (module notes), in the order bottom-left,
/// bottom-right, top-right, top-left (as [`SPRITE_UV`]).
pub fn card(foot: V3, lift: f32, w: f32, h: f32, view: &View) -> [V3; 4] {
    let base = [foot[0], foot[1] + lift, foot[2]];
    let mid = [base[0], base[1] + h * 0.5, base[2]];
    let n = look_on_ground(view, mid);
    // the eye's right, level (looking along n on the ground)
    let right = [-n.1, 0.0, n.0];
    let half = mul(right, w * 0.5);
    let (bl, br) = (add(base, mul(half, -1.0)), add(base, half));
    // how far the eye looks down at it, and the lean that would face it
    let (dx, dy, dz) = (mid[0] - view.eye[0], mid[1] - view.eye[1], mid[2] - view.eye[2]);
    let pitch = (-dy).atan2((dx * dx + dz * dz).sqrt());
    let tilt = pitch.clamp(0.0, MAX_TILT_DEG.to_radians());
    let tall = upright_height(base, h, tilt, n, view.eye);
    let up = [0.0, tall, 0.0];
    [bl, br, add(br, up), add(bl, up)]
}

/// The height of an upright card at `base` that the eye sees exactly as a card `h` tall leaned
/// back by `tilt` (radians) away from it along `n`: where the eye's line through the leaned top
/// meets the upright line above `base`. At least `h`, at most `h / cos MAX_TILT_DEG` (an eye
/// nearly overhead sees an upright line end-on: past that it would need a pole).
fn upright_height(base: V3, h: f32, tilt: f32, n: (f32, f32), eye: V3) -> f32 {
    let top = [base[0] + n.0 * h * tilt.sin(), base[1] + h * tilt.cos(), base[2] + n.1 * h * tilt.sin()];
    // distances along n (level) from the eye to the base and to the leaned top
    let to_base = n.0 * (base[0] - eye[0]) + n.1 * (base[2] - eye[2]);
    let to_top = n.0 * (top[0] - eye[0]) + n.1 * (top[2] - eye[2]);
    if to_top <= 1e-3 || to_base <= 0.0 {
        return h;
    }
    let s = to_base / to_top;
    let y = eye[1] + s * (top[1] - eye[1]);
    (y - base[1]).clamp(h, h / MAX_TILT_DEG.to_radians().cos())
}

/// The angle (radians, -π..π) at which the eye sees someone facing `dir` (x, z) while looking
/// at them along `look` (x, z): 0 = from behind (their back), π/2 = their right side shows as
/// "right", ±π = their front. `look` needn't be of length 1.
pub fn seen_angle(dir: (f32, f32), look: (f32, f32)) -> f32 {
    let len = (look.0 * look.0 + look.1 * look.1).sqrt().max(1e-6);
    let look = (look.0 / len, look.1 / len);
    // the eye's right on the ground (look × up)
    let r = (-look.1, look.0);
    let away = dir.0 * look.0 + dir.1 * look.1;
    let side = dir.0 * r.0 + dir.1 * r.1;
    side.atan2(away)
}

/// Which picture (0 up = their back, 1 down = their front, 2 left, 3 right) shows someone facing
/// `dir` (x, z) to an eye looking at them along `look` (x, z): the nearest to [`seen_angle`]. The
/// game's own camera looks north (0, -1), where this is just the facing; an eye looking east
/// sees someone walking east from behind.
pub fn facing_on_screen(dir: (f32, f32), look: (f32, f32)) -> u16 {
    use std::f32::consts::FRAC_PI_4;
    let a = seen_angle(dir, look);
    if a.abs() <= FRAC_PI_4 {
        0
    } else if a.abs() >= 3.0 * FRAC_PI_4 {
        1
    } else if a > 0.0 {
        3
    } else {
        2
    }
}

/// The middle angle of each picture (0 back, 1 front, 2 left, 3 right), for [`seen_angle`].
fn picture_angle(facing: u16) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    match facing {
        0 => 0.0,
        3 => FRAC_PI_2,
        2 => -FRAC_PI_2,
        _ => PI,
    }
}

/// The picture (0 up = back, 1 down = front, 2 left, 3 right) for someone facing `dir` seen
/// along `look`, keeping `before` (last frame's) until the angle is [`HYSTERESIS_DEG`] past its
/// boundary.
pub fn pick_facing(before: Option<u16>, dir: (f32, f32), look: (f32, f32)) -> u16 {
    use std::f32::consts::{FRAC_PI_4, PI, TAU};
    let a = seen_angle(dir, look);
    if let Some(b) = before {
        // the shortest way round from the picture's middle
        let d = (a - picture_angle(b)).rem_euclid(TAU);
        let d = if d > PI { TAU - d } else { d };
        if d <= FRAC_PI_4 + HYSTERESIS_DEG.to_radians() {
            return b;
        }
    }
    facing_on_screen(dir, look)
}

/// Each person's last picture, by the caller's key `K` (for [`pick_facing`]).
///
/// Rust note: `Facings<K>` is *generic*: `K` is any type the caller names people by (here a
/// `people::Who`), as long as it can be hashed and compared (`Hash + Eq`) to be a map's key.
#[derive(Clone, Debug)]
pub struct Facings<K>(HashMap<K, u16>);

impl<K> Default for Facings<K> {
    fn default() -> Self {
        Facings(HashMap::new())
    }
}

impl<K: std::hash::Hash + Eq> Facings<K> {
    /// The picture for `id` now, remembered for the next frame.
    pub fn pick(&mut self, id: K, dir: (f32, f32), look: (f32, f32)) -> u16 {
        let f = pick_facing(self.0.get(&id).copied(), dir, look);
        self.0.insert(id, f);
        f
    }
}

/// The soft round shadow's picture: black, darkest in the middle, fading out at the rim.
pub fn shadow_texture() -> Texture {
    const N: usize = 32;
    let mut rgba = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let (u, v) = ((x as f32 + 0.5) / N as f32 * 2.0 - 1.0, (y as f32 + 0.5) / N as f32 * 2.0 - 1.0);
            let d = (u * u + v * v).sqrt();
            // full darkness to 55 % of the radius, then a smooth fade to nothing at the rim
            let k = ((1.0 - d) / 0.45).clamp(0.0, 1.0);
            let a = SHADOW_ALPHA * k * k * (3.0 - 2.0 * k);
            rgba[(y * N + x) * 4 + 3] = (a * 255.0).round() as u8;
        }
    }
    Texture { name: "shadow".into(), width: N, height: N, rgba }
}

/// The shadow under a foot: a round patch `r` world units across lying on the ground, as a
/// 3 × 3 grid of corners each on the ground's own height (so it follows slopes and steps), a
/// hair above it, with the shared shadow picture. `None` where there is no ground under the foot.
pub fn shadow_card(foot: V3, r: f32, ground: &dyn Ground) -> Option<PictureMesh> {
    let tile = crate::model::TILE_UNITS;
    // no ground under the foot itself: no shadow
    ground.ground_at(foot[0] / tile, foot[2] / tile)?;
    let grid = std::array::from_fn(|k| {
        let (fx, fz) = ((k % 3) as f32 * 0.5, (k / 3) as f32 * 0.5);
        let (x, z) = (foot[0] + (fx * 2.0 - 1.0) * r, foot[2] + (fz * 2.0 - 1.0) * r);
        let y = ground.ground_at(x / tile, z / tile).unwrap_or(foot[1]);
        [x, y + 0.25, z]
    });
    Some(PictureMesh { pic: SHADOW.clone(), shape: CardShape::Shadow { grid } })
}

/// An upright card with the corners `c` (from [`card`]: bottom-left, bottom-right, top-right,
/// top-left) showing `pic`, its normal toward the eye's side on the ground (`n`, from
/// [`look_on_ground`]), tinted by `shade`.
pub fn upright_card(pic: &Arc<Texture>, c: [V3; 4], n: (f32, f32), shade: [f32; 3]) -> PictureMesh {
    let [r, g, b] = shade;
    PictureMesh {
        pic: pic.clone(),
        shape: CardShape::Upright { corners: c, normal: [-n.0, 0.0, -n.1], color: [r, g, b, 1.0] },
    }
}

/// Everyone as cards for the GPU's card layer: per person a shadow on `ground` (blended in the
/// translucent pass) and then their card (the opaque pass cuts the see-through texels out).
pub fn billboard_cards(people: &[Billboard], view: &View, ground: &dyn Ground) -> Vec<PictureMesh> {
    let mut out = Vec::with_capacity(people.len() * 2);
    for b in people {
        let (w, h) = (b.pic.width as f32 * UNITS_PER_PIXEL, b.pic.height as f32 * UNITS_PER_PIXEL);
        // the shadow stays on the ground, smaller while hopping
        if b.shadow {
            out.extend(shadow_card(b.foot, shadow_radius(w, b.lift), ground));
        }
        let c = card(b.foot, b.lift, w, h, view);
        out.push(upright_card(&b.pic, c, look_on_ground(view, b.foot), b.shade));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{collision, Tile};
    use crate::vec3::{dot, norm, sub};

    fn pic(w: usize, h: usize) -> Arc<Texture> {
        Arc::new(Texture { name: "p".into(), width: w, height: h, rgba: vec![255; w * h * 4] })
    }

    /// The eye `dist` away on the ground and `high` up, looking at the foot from the angle `deg`
    /// (0 = from the south).
    fn view_from(deg: f32, dist: f32, high: f32) -> View {
        let a = deg.to_radians();
        let eye = [a.sin() * dist, high, a.cos() * dist];
        View { eye, fwd: norm(sub([0.0, 0.0, 0.0], eye)) }
    }

    #[test]
    fn a_card_faces_the_eye_from_every_side() {
        for deg in (0..360).step_by(15) {
            let v = view_from(deg as f32, 100.0, 20.0);
            let c = card([0.0; 3], 0.0, 32.0, 32.0, &v);
            // its width is square on to the eye's line: never seen edge-on
            let across = norm(sub(c[1], c[0]));
            let to_eye = norm(sub(v.eye, [0.0, 16.0, 0.0]));
            let level = norm([to_eye[0], 0.0, to_eye[2]]);
            assert!(dot(across, level).abs() < 1e-4, "{deg}°");
            // the bottom stands on the foot, the sides are upright
            assert!((c[0][1] - 0.0).abs() < 1e-5 && (c[3][0] - c[0][0]).abs() < 1e-4);
        }
    }

    #[test]
    fn from_a_high_camera_the_card_shows_full_height() {
        // level eye: just its own height
        let c = card([0.0; 3], 0.0, 32.0, 32.0, &view_from(0.0, 200.0, 16.0));
        assert!((c[2][1] - 32.0).abs() < 0.5, "{}", c[2][1]);
        // the eye 45° up: taller by about 1 / cos 45° (on screen it is the leaned card)
        let c = card([0.0; 3], 0.0, 32.0, 32.0, &view_from(0.0, 1000.0, 1016.0));
        assert!((c[2][1] - 32.0 / 45f32.to_radians().cos()).abs() < 2.0, "{}", c[2][1]);
        // straight overhead: no taller than the leaning limit allows
        let c = card([0.0; 3], 0.0, 32.0, 32.0, &view_from(0.0, 0.5, 400.0));
        assert!(c[2][1] <= 32.0 / MAX_TILT_DEG.to_radians().cos() + 1.0, "{}", c[2][1]);
        // a hop lifts the whole card
        let c = card([0.0; 3], 6.0, 32.0, 32.0, &view_from(0.0, 200.0, 22.0));
        assert!((c[0][1] - 6.0).abs() < 1e-5);
    }

    #[test]
    fn the_picture_follows_the_camera() {
        let north = (0.0, -1.0);
        // the game's camera: the facing itself
        for (f, dir) in [(0, (0.0, -1.0)), (1, (0.0, 1.0)), (2, (-1.0, 0.0)), (3, (1.0, 0.0))] {
            assert_eq!(facing_on_screen(dir, north), f);
        }
        // a camera looking east: walking east = its back, west = its front, north = left
        let east = (1.0, 0.0);
        assert_eq!(facing_on_screen((1.0, 0.0), east), 0);
        assert_eq!(facing_on_screen((-1.0, 0.0), east), 1);
        assert_eq!(facing_on_screen((0.0, -1.0), east), 2);
        assert_eq!(facing_on_screen((0.0, 1.0), east), 3);
        // a camera looking south: right and left swap
        assert_eq!(facing_on_screen((1.0, 0.0), (0.0, 1.0)), 2);
    }

    #[test]
    fn the_picture_follows_the_eye_without_flicker() {
        let south = (0.0, 1.0);
        // facing south, seen from the south (the eye looks north): the front
        assert_eq!(pick_facing(None, south, (0.0, -1.0)), 1);
        // seen from the east (the eye looks west): their left side faces the eye... the right
        // picture is the one whose side faces it: facing south, seen from the east = facing
        // the eye's left = picture 2
        assert_eq!(pick_facing(None, south, (-1.0, 0.0)), 2);
        // walk the eye round in small steps one way, then back: each boundary is crossed once
        // each way, and the change back happens later than the change there
        let mut f = Facings::default();
        let mut changes = Vec::new();
        let mut last = None;
        let steps: Vec<f32> = (0..=90).chain((0..=90).rev()).map(|d| d as f32).collect();
        for (i, deg) in steps.iter().enumerate() {
            let a = deg.to_radians();
            let look = (-a.sin(), -a.cos()); // the eye at angle deg from the south, looking at 0
            let p = f.pick(1, south, look);
            if last.is_some_and(|l| l != p) {
                changes.push((i, *deg, p));
            }
            last = Some(p);
        }
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert!(changes[0].1 >= 45.0 + HYSTERESIS_DEG - 1.0, "{changes:?}");
        assert!(changes[1].1 <= 45.0 - HYSTERESIS_DEG + 1.0, "{changes:?}");
        // jittering round the boundary never changes it
        let mut f = Facings::default();
        let first = f.pick(2, south, (-(44f32.to_radians().sin()), -(44f32.to_radians().cos())));
        for k in 0..50 {
            let deg = 45.0 + if k % 2 == 0 { 3.0 } else { -3.0 };
            let a = (deg as f32).to_radians();
            assert_eq!(f.pick(2, south, (-a.sin(), -a.cos())), first);
        }
    }

    /// Level ground at 4 with a step up to 12 east of x = 2 tiles.
    struct Step;
    impl Ground for Step {
        fn tile(&self, x: i32, z: i32) -> Option<Tile> {
            ((0..8).contains(&x) && (0..8).contains(&z)).then(|| Tile::new(0, collision::FLOOR))
        }
        fn height(&self, x: i32, z: i32) -> Option<f32> {
            self.tile(x, z).map(|_| if x >= 2 { 12.0 } else { 4.0 })
        }
        fn ground_at(&self, x: f32, z: f32) -> Option<f32> {
            self.height(x.floor() as i32, z.floor() as i32)
        }
    }

    #[test]
    fn everyone_gets_a_card_and_a_shadow_on_the_ground() {
        let b = Billboard {
            key: (7, 1),
            pic: pic(32, 32),
            foot: [1.9 * 16.0, 4.0, 24.0],
            lift: 0.0,
            shadow: true,
            shade: [0.5; 3],
        };
        let cards = billboard_cards(std::slice::from_ref(&b), &view_from(0.0, 200.0, 80.0), &Step);
        assert_eq!(cards.len(), 2, "a shadow and a card");
        // one on a railing has no shadow on the ground far below it
        let perched = Billboard { shadow: false, ..b.clone() };
        let alone = billboard_cards(std::slice::from_ref(&perched), &view_from(0.0, 200.0, 80.0), &Step);
        assert_eq!(alone.len(), 1, "only its card");
        // every shadow shares one picture; the card shows the person's own (the same Arc: the
        // card layer uploads it once)
        assert!(Arc::ptr_eq(&cards[0].pic, &SHADOW));
        assert!(Arc::ptr_eq(&cards[1].pic, &b.pic));
        // the shadow lies on the ground under each of its corners (the step shows through it)
        let ys: Vec<f32> = cards[0].shape.positions().iter().map(|p| p[1]).collect();
        assert!(ys.contains(&4.25) && ys.contains(&12.25), "{ys:?}");
        assert_eq!(cards[1].shape.color(), [0.5, 0.5, 0.5, 1.0]);
        // the shadow's picture: dark in the middle, clear at the corner
        let s = shadow_texture();
        assert!(s.rgba[(16 * 32 + 16) * 4 + 3] > 90 && s.rgba[3] == 0);
        // hopping: smaller, never below its limit; a big picture's shadow is capped
        assert_eq!(shadow_radius(32.0, 0.0), 32.0 * SHADOW_WIDTH * 0.5);
        assert!(shadow_radius(32.0, 6.0) < shadow_radius(32.0, 0.0));
        assert_eq!(shadow_radius(32.0, 100.0), shadow_radius(32.0, 0.0) * SHADOW_HOP_MIN);
        assert_eq!(shadow_radius(64.0, 0.0), SHADOW_MAX_RADIUS);
        assert!(billboard_cards(&[], &view_from(0.0, 1.0, 1.0), &Step).is_empty());
        // off the ground: the card but no shadow
        let off = Billboard { foot: [-100.0, 0.0, -100.0], ..b };
        assert_eq!(billboard_cards(&[off], &view_from(0.0, 200.0, 80.0), &Step).len(), 1);
    }
}
