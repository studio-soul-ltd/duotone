//! The island's camera: **isometric** (docs/POCKET_DIMENSION.md section 10, Q1 "The look"):
//! orthographic, so a tile is the same size everywhere on the screen, the tile grid at 45° to
//! the screen, looking down a fixed [`PITCH_DEG`] (the classic isometric elevation, as teaser B).
//! It never turns. The player moves it in two ways: a drag **pans** ([`IsoCamera::pan`], the
//! ground under the finger follows the finger) and a pinch or the wheel **zooms**
//! ([`IsoCamera::zoom_at`]: the view's scale; the ground under the fingers stays put) between
//! the whole island and a few Pokémon. [`IsoCamera::clamped`] keeps it over the island.
//! Landscape only (Q1). The player's own character never walks the island: only the Pokémon
//! move.
//!
//! Also the sums the island needs from a camera: the ray under a tap ([`IsoCamera::ray`]: every
//! ray runs the same way, from the pixel's point on the near plane), where a point lands on
//! screen ([`project`]) and whether a box is in view at all ([`in_view`]).

use crate::billboard::View;
use crate::gl::GlCamera;
use crate::vec3::{add, cross, mul, norm, sub, V3};

/// The fixed turn, degrees: the camera stands south-east of its point, so the grid's rows and
/// columns run at 45° across the screen.
pub const YAW_DEG: f32 = 45.0;
/// How far down it looks, degrees: isometric's classic elevation is 30–35° (a tile is about
/// twice as wide as it is deep on the screen, as in teaser B).
pub const PITCH_DEG: f32 = 35.0;
/// The nearest zoom: half the view's height, world units (a few Pokémon fill a 16:9 screen:
/// about 9 tiles high, 16 across).
pub const ZOOM_MIN: f32 = 72.0;
/// How far back a card's eye stands from it, world units ([`IsoCamera::view_at`]: only the
/// direction counts).
pub const EYE_BACK: f32 = 4000.0;
/// The near plane, world units in front of the eye.
pub const NEAR: f32 = 50.0;
/// How much room is left round the whole island at the widest zoom (1 = touching the edges).
pub const FIT_MARGIN: f32 = 1.06;
/// How tall the island's things stand and how deep its sides go, world units: the room the
/// whole-island view keeps above and below the ground's diamond.
pub const HEADROOM: (f32, f32) = (90.0, 70.0);

/// Where the camera is: the ground point in the view's middle, and how much it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IsoCamera {
    /// The point in the middle of the view (world units; y is the ground's 0).
    pub target: V3,
    /// Half the view's height, world units (the zoom: smaller = nearer).
    pub zoom: f32,
}

/// What a camera may do on one island: where its point may go (world units: (min x, min z),
/// (max x, max z)) and how far out it may zoom (the whole island fits the screen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    /// The area its point stays inside.
    pub area: ([f32; 2], [f32; 2]),
    /// The widest zoom (half the view's height, world units).
    pub zoom_max: f32,
}

impl Bounds {
    /// The bounds for an island covering `area`, shown in a picture of shape `aspect` (width /
    /// height): zoomed fully out, the area's four corners (the grid turned 45°), its things
    /// and its sides fit the screen.
    pub fn of(area: ([f32; 2], [f32; 2]), aspect: f32) -> Bounds {
        let ([x0, z0], [x1, z1]) = area;
        let (w, d) = (x1 - x0, z1 - z0);
        // turned 45°: across the screen (w + d) / √2; up the screen the same times sin(pitch),
        // plus the things above the ground and the sides below it, seen at cos(pitch)
        let across = (w + d) / std::f32::consts::SQRT_2;
        let p = PITCH_DEG.to_radians();
        let up = across * p.sin() + (HEADROOM.0 + HEADROOM.1) * p.cos();
        let fit = (across / (2.0 * aspect.max(0.1))).max(up / 2.0) * FIT_MARGIN;
        Bounds { area, zoom_max: fit.max(ZOOM_MIN) }
    }
}

impl IsoCamera {
    /// The camera over the middle of `bounds`, zoomed fully out (the whole island).
    pub fn whole(bounds: &Bounds) -> IsoCamera {
        let ([x0, z0], [x1, z1]) = bounds.area;
        IsoCamera { target: [(x0 + x1) / 2.0, 0.0, (z0 + z1) / 2.0], zoom: bounds.zoom_max }
    }

    /// The direction from the point to the eye (length 1).
    fn back() -> V3 {
        let (y, p) = (YAW_DEG.to_radians(), PITCH_DEG.to_radians());
        [y.sin() * p.cos(), p.sin(), y.cos() * p.cos()]
    }

    /// How far in front of and behind its point the view reaches, world units: everything on
    /// screen lies nearer than this along the view (the ground in view, with the things on it),
    /// and no farther, so the depth buffer's steps stay fine at every zoom.
    pub fn reach(&self) -> f32 {
        self.zoom * 3.0 + 600.0
    }

    /// The eye: [`IsoCamera::reach`] (and the near plane) back from the point.
    pub fn eye(&self) -> V3 {
        add(self.target, mul(IsoCamera::back(), self.reach() + NEAR))
    }

    /// The camera's forward, right and up (right is level).
    pub fn axes(&self) -> (V3, V3, V3) {
        let fwd = mul(IsoCamera::back(), -1.0);
        let right = norm(cross(fwd, [0.0, 1.0, 0.0]));
        (fwd, right, cross(right, fwd))
    }

    /// The camera for a picture `size` pixels wide and high.
    pub fn camera(&self, size: (u32, u32)) -> GlCamera {
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        GlCamera::ortho(self.eye(), self.target, self.zoom, aspect, NEAR, NEAR + 2.0 * self.reach())
    }

    /// What a card standing at `foot` turns to: an eye straight back along the view from it,
    /// so every card leans the same way (the view has no perspective, so neither do they).
    pub fn view_at(&self, foot: V3) -> View {
        View { eye: add(foot, mul(IsoCamera::back(), EYE_BACK)), fwd: self.axes().0 }
    }

    /// The same camera with its numbers in range: the point inside the area, the zoom between
    /// [`ZOOM_MIN`] and the bounds' widest (a number that isn't one goes to the whole island's).
    pub fn clamped(self, b: &Bounds) -> IsoCamera {
        let whole = IsoCamera::whole(b);
        let ([x0, z0], [x1, z1]) = b.area;
        let ok = |v: f32, d: f32| if v.is_finite() { v } else { d };
        IsoCamera {
            target: [
                ok(self.target[0], whole.target[0]).clamp(x0, x1),
                0.0,
                ok(self.target[2], whole.target[2]).clamp(z0, z1),
            ],
            zoom: ok(self.zoom, whole.zoom).clamp(ZOOM_MIN, b.zoom_max),
        }
    }

    /// The ray through pixel (x, y) of a `size` picture (from its top-left): (its point on the
    /// eye's plane, direction of length 1: the view's forward, the same for every pixel).
    pub fn ray(&self, size: (u32, u32), x: f32, y: f32) -> (V3, V3) {
        let (fwd, right, up) = self.axes();
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let (nx, ny) = (2.0 * x / w - 1.0, 1.0 - 2.0 * y / h);
        let side = add(mul(right, nx * self.zoom * w / h), mul(up, ny * self.zoom));
        (add(self.eye(), side), fwd)
    }

    /// Where the ray under pixel (x, y) meets the ground's level (y = 0), world units.
    pub fn ground_under(&self, size: (u32, u32), x: f32, y: f32) -> V3 {
        let (from, dir) = self.ray(size, x, y);
        // the view looks down: every ray comes down
        let k = from[1] / (-dir[1]).max(1e-4);
        add(from, mul(dir, k))
    }

    /// The camera after a drag of (dx, dy) pixels on a `size` picture: the ground under the
    /// finger moves with the finger. Clamped to `b`.
    pub fn pan(self, size: (u32, u32), dx: f32, dy: f32, b: &Bounds) -> IsoCamera {
        let from = self.ground_under(size, 0.0, 0.0);
        let to = self.ground_under(size, dx, dy);
        IsoCamera { target: sub(self.target, sub(to, from)), ..self }.clamped(b)
    }

    /// The camera after zooming by `factor` (above 1 = nearer: a pinch spreading by that much, a
    /// wheel step) about pixel (x, y): the ground under it stays under it (while the point stays
    /// inside the area). Clamped to `b`.
    pub fn zoom_at(self, size: (u32, u32), factor: f32, x: f32, y: f32, b: &Bounds) -> IsoCamera {
        let factor = if factor.is_finite() && factor > 0.0 { factor } else { 1.0 };
        let before = self.ground_under(size, x, y);
        let zoomed = IsoCamera { zoom: self.zoom / factor, ..self }.clamped(b);
        let after = zoomed.ground_under(size, x, y);
        IsoCamera { target: add(zoomed.target, sub(before, after)), ..zoomed }.clamped(b)
    }
}

/// Where a world point lands in a `size` picture, pixels from its top-left (`None` behind the
/// eye).
pub fn project(cam: &GlCamera, size: (u32, u32), p: V3) -> Option<[f32; 2]> {
    let [x, y, _] = cam.project(p)?;
    Some([(x + 1.0) / 2.0 * size.0 as f32, (1.0 - y) / 2.0 * size.1 as f32])
}

/// True unless the box (min, max: world units) lies wholly outside one side of the camera's
/// view (each of its corners past the same clip plane).
pub fn in_view(cam: &GlCamera, min: V3, max: V3) -> bool {
    // Rust note: `std::array::from_fn` fills a fixed-size array by calling the closure with each
    // index: the eight corners, on the stack (no allocation each frame).
    let corners: [[f32; 4]; 8] = std::array::from_fn(|k| {
        cam.clip([
            if k & 1 == 0 { min[0] } else { max[0] },
            if k & 2 == 0 { min[1] } else { max[1] },
            if k & 4 == 0 { min[2] } else { max[2] },
        ])
    });
    // the six planes: -w < x, y, z < w
    let outside = |f: fn(&[f32; 4]) -> bool| corners.iter().all(f);
    !(outside(|c| c[0] < -c[3])
        || outside(|c| c[0] > c[3])
        || outside(|c| c[1] < -c[3])
        || outside(|c| c[1] > c[3])
        || outside(|c| c[2] < -c[3])
        || outside(|c| c[2] > c[3]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vec3::dot;

    fn bounds() -> Bounds {
        Bounds::of(([0.0, 0.0], [352.0, 352.0]), 16.0 / 9.0)
    }

    #[test]
    fn the_view_is_fixed_at_45_degrees_looking_down() {
        let c = IsoCamera::whole(&bounds());
        let (fwd, right, _) = c.axes();
        assert!((fwd[1] + PITCH_DEG.to_radians().sin()).abs() < 1e-5);
        // the grid's x and z axes cross the screen at 45°: equal and opposite on the right
        assert!((right[0].abs() - right[2].abs()).abs() < 1e-5 && right[1].abs() < 1e-6);
    }

    #[test]
    fn a_tile_is_the_same_size_everywhere() {
        let c = IsoCamera::whole(&bounds());
        let size = (1920, 1080);
        let cam = c.camera(size);
        let width = |x: f32, z: f32| {
            let a = project(&cam, size, [x, 0.0, z]).unwrap();
            let b = project(&cam, size, [x + 16.0, 0.0, z]).unwrap();
            (b[0] - a[0], b[1] - a[1])
        };
        let (near, far) = (width(300.0, 300.0), width(10.0, 10.0));
        assert!((near.0 - far.0).abs() < 1e-3 && (near.1 - far.1).abs() < 1e-3, "{near:?} {far:?}");
        // and a tile is about twice as wide as it is deep (isometric)
        let deep = {
            let a = project(&cam, size, [0.0, 0.0, 0.0]).unwrap();
            let b = project(&cam, size, [16.0, 0.0, 16.0]).unwrap();
            (b[1] - a[1]).abs()
        };
        let wide = {
            let a = project(&cam, size, [16.0, 0.0, 0.0]).unwrap();
            let b = project(&cam, size, [0.0, 0.0, 16.0]).unwrap();
            (b[0] - a[0]).abs()
        };
        assert!((1.6..2.0).contains(&(wide / deep)), "{wide} / {deep}");
    }

    #[test]
    fn zoomed_out_the_whole_island_is_on_screen() {
        let b = bounds();
        let c = IsoCamera::whole(&b);
        let size = (1920, 1080);
        let cam = c.camera(size);
        let mut xs = Vec::new();
        for (x, z) in [(0.0, 0.0), (352.0, 0.0), (0.0, 352.0), (352.0, 352.0)] {
            for y in [-HEADROOM.1, 0.0, HEADROOM.0] {
                let [px, py] = project(&cam, size, [x, y, z]).unwrap();
                assert!(
                    (0.0..1920.0).contains(&px) && (0.0..1080.0).contains(&py),
                    "({x}, {y}, {z}) at {px}, {py}"
                );
                xs.push(px);
            }
        }
        // and fills a good part of it
        let span = xs.iter().copied().fold(f32::MIN, f32::max) - xs.iter().copied().fold(f32::MAX, f32::min);
        assert!(span > 1920.0 * 0.5, "{span}");
    }

    #[test]
    fn numbers_out_of_range_are_brought_back() {
        let b = bounds();
        let c = IsoCamera { target: [-50.0, 3.0, 999.0], zoom: 1.0 }.clamped(&b);
        assert_eq!(c.target, [0.0, 0.0, 352.0]);
        assert_eq!(c.zoom, ZOOM_MIN);
        let c = IsoCamera { target: [f32::NAN; 3], zoom: f32::INFINITY }.clamped(&b);
        assert_eq!(c, IsoCamera::whole(&b));
    }

    #[test]
    fn a_drag_moves_the_ground_with_the_finger() {
        let b = bounds();
        let size = (1280, 720);
        let c = IsoCamera { target: [176.0, 0.0, 176.0], zoom: 150.0 };
        let grabbed = c.ground_under(size, 500.0, 300.0);
        let moved = c.pan(size, 60.0, -40.0, &b);
        let under = moved.ground_under(size, 560.0, 260.0);
        // exact everywhere: no perspective
        assert!(
            (under[0] - grabbed[0]).abs() < 1e-2 && (under[2] - grabbed[2]).abs() < 1e-2,
            "{grabbed:?} {under:?}"
        );
        // a drag can't take the point off the island
        let far = c.pan(size, 1e6, 1e6, &b);
        assert!(far.target[0] >= 0.0 && far.target[2] <= 352.0);
    }

    #[test]
    fn a_pinch_keeps_the_ground_under_the_fingers() {
        let b = bounds();
        let size = (1280, 720);
        let c = IsoCamera { target: [176.0, 0.0, 176.0], zoom: 180.0 };
        let before = c.ground_under(size, 800.0, 400.0);
        let z = c.zoom_at(size, 1.5, 800.0, 400.0, &b);
        assert!((z.zoom - 120.0).abs() < 1e-3);
        let after = z.ground_under(size, 800.0, 400.0);
        assert!((after[0] - before[0]).abs() < 1e-2 && (after[2] - before[2]).abs() < 1e-2);
        // never nearer than the nearest, never farther than the whole island
        assert_eq!(c.zoom_at(size, 100.0, 640.0, 360.0, &b).zoom, ZOOM_MIN);
        assert_eq!(c.zoom_at(size, 0.001, 640.0, 360.0, &b).zoom, b.zoom_max);
        assert_eq!(c.zoom_at(size, f32::NAN, 640.0, 360.0, &b), c.clamped(&b));
    }

    #[test]
    fn a_rays_point_projects_back_to_its_pixel() {
        let c = IsoCamera { target: [100.0, 0.0, 100.0], zoom: 160.0 };
        let size = (1280, 720);
        let (from, dir) = c.ray(size, 640.0, 360.0);
        assert!(dot(dir, norm(sub(c.target, from))) > 0.99999);
        let cam = c.camera(size);
        for (x, y) in [(100.0, 600.0), (1200.0, 30.0)] {
            let (from, dir) = c.ray(size, x, y);
            let q = add(from, mul(dir, 3000.0));
            let back = project(&cam, size, q).unwrap();
            assert!((back[0] - x).abs() < 0.5 && (back[1] - y).abs() < 0.5, "{back:?}");
        }
    }

    #[test]
    fn a_box_beside_the_view_is_out_of_it() {
        let c = IsoCamera { target: [100.0, 0.0, 100.0], zoom: 160.0 };
        let cam = c.camera((1280, 720));
        assert!(in_view(&cam, [90.0, -5.0, 90.0], [110.0, 5.0, 110.0]));
        let side = add(c.target, mul(c.axes().1, 2000.0));
        assert!(!in_view(&cam, sub(side, [10.0; 3]), add(side, [10.0; 3])));
    }
}
