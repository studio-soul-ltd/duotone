//! The game's field camera, worked out the way the game does it: where the eye and the point
//! looked at are for a player standing anywhere, from a zone's camera setup, camera limits and
//! camera areas ([`crate::camera`]). One model for every tool that shows an area as the game will
//! (Map Studio's game camera, flyview, areagen's margins and checks), so none of them guesses.
//!
//! The numbers are the game's own, integer for integer (fx32: 4096 = 1.0; angles: 0x10000 =
//! 360°), found by disassembly of overlay 36 and ARM9 (2026-12-18; names the pokebw2 decomp's,
//! facts only) and checked against the game's RAM (`tests/fieldcam.rs`: readings from
//! tools/debug/area_camera.py and area_camera_turns.py). Every frame:
//!
//! 1. **Camera areas** (`FieldCameraArea_Update`): the last area holding the player's tile sets
//!    pitch, yaw and distance from its blend ([`CameraArea::blend`]); outside every area the
//!    camera keeps the values it has.
//! 2. **The target** (`FieldCameraApply_MakeEyeByTarget`): the watched point (the player's
//!    position) is kept inside each target limit ([`clamp`]).
//! 3. **The eye**: from the target along pitch and yaw, `distance` away ([`eye_from_target`]),
//!    then kept inside each eye limit.
//! 4. **Drawn**: the G3D camera gets `target + target offset` (FieldCamera +0x60: a following
//!    setup's target, (0, 4, 0) units in Black 2's: the camera looks a little above the feet) and
//!    `eye + eye offset` (+0x30: 0 in every reading; not modelled).
//!
//! **What the readings pin, and what rests on disassembly alone.** The window tests' 54 stops
//! (pitch 22°, distance 200; three depth bands; turns of -20, -10 and 20° along rows) pin the
//! sine table, the eye's direction and length, the target limits' rectangle, the blend along
//! rows (its t and its rounding toward 0) and the target offset. Never met in a reading, so
//! from the disassembly only (each with a unit test of what the code says): the values held
//! outside every area (ours cover the whole map), the last of overlapping areas winning (ours
//! don't overlap), the distance blend's rounding (every turn tested kept the distance), the
//! areas along columns (width 1), the eye limits (ours have none) and cos pitch's floor of
//! 0x200 (only near 83°).
//!
//! What isn't modelled: the circle and keep-out limits (Black 2 uses them once, Castelia), the
//! camera's lag (it settles a frame after a step; [`FieldCamera::follow`] is the settled camera),
//! and the fov / target offset blend of the area functions 5-7 (no area of ours uses them).

use crate::camera::{
    camera_areas, camera_limits, CameraArea, CameraLimit, CameraSetup, EYE, INSIDE_RECT, TARGET,
};
use crate::{Error, Result, ZoneHeader};

/// fx32's 1.0.
pub const FX: i32 = 4096;
/// World units in a tile.
pub const TILE_UNITS: i32 = 16;
/// An fx32 point (x east, y up, z south).
pub type Fx3 = [i32; 3];

/// The centre of tile `t` (zone tiles) in fx32: 16 t + 8 units.
pub fn tile_centre(t: i32) -> i32 {
    (t * TILE_UNITS + TILE_UNITS / 2) * FX
}

/// The game's sine and cosine of an angle (0x10000 = 360°), fx32: its 4096-step table (ARM9
/// 0x20946BC, s16 pairs, the angle's top 12 bits pick one), which holds sin and cos rounded to the
/// nearest 1/4096 (checked entry for entry against the ROM, 2026-12-18).
pub fn sin_cos(angle: u16) -> (i32, i32) {
    let a = f64::from(angle >> 4) * std::f64::consts::TAU / 4096.0;
    // Rust note: `as i32` on a float drops the fraction; `round` first makes it the nearest.
    ((a.sin() * 4096.0).round() as i32, (a.cos() * 4096.0).round() as i32)
}

/// The game's VEC_Normalize (ARM9 0x2074254): the vector made 1.0 long, with the DS's divider
/// (2^56 / length², truncated) and square root unit (the whole root of 4 length²).
pub fn normalize(v: Fx3) -> Fx3 {
    let sq: i64 = v.iter().map(|&c| i64::from(c) * i64::from(c)).sum();
    if sq == 0 {
        return [0; 3];
    }
    let inv = (1i64 << 56) / sq;
    // Rust note: `isqrt` is the whole square root (rounded down), as the DS's unit gives.
    let root = (sq as u64 * 4).isqrt() as i64;
    let k = inv.wrapping_mul(root);
    // the high word of k x c, plus 4096, shifted 13: (k c + 2^44) >> 45 in 32 bits
    v.map(|c| (((k.wrapping_mul(i64::from(c)) >> 32) as i32).wrapping_add(4096)) >> 13)
}

/// The eye `distance` (fx32) from `target` along `pitch` (the elevation) and `yaw` (0 = the eye
/// due south, a positive yaw east), as `FieldCameraApply_MakeEyeByTarget`'s helper (overlay 36
/// 0x218593C) works it out: the direction (sin yaw cos pitch, sin pitch, cos yaw cos pitch) to the
/// nearest 1/4096, cos pitch at least 0x200 (≈ 83°), normalised, times the distance (truncated),
/// plus the target.
pub fn eye_from_target(target: Fx3, pitch: u16, yaw: u16, distance: i32) -> Fx3 {
    let (sin_y, cos_y) = sin_cos(yaw);
    let (sin_p, cos_p) = sin_cos(pitch);
    let cos_p = cos_p.abs().max(0x200);
    let round = |a: i32, b: i32| ((i64::from(a) * i64::from(b) + 0x800) >> 12) as i32;
    let dir = normalize([round(sin_y, cos_p), sin_p, round(cos_y, cos_p)]);
    // VEC_MultAdd (ARM9 0x2074494): (distance x component) >> 12, then + target
    std::array::from_fn(|k| ((i64::from(distance) * i64::from(dir[k])) >> 12) as i32 + target[k])
}

/// `v` kept inside every limit that applies to it ([`TARGET`] or [`EYE`]): an inside rectangle's
/// x and z clamped to its whole-unit bounds (overlay 36 0x2186884; y never changes). The circle
/// and keep-out shapes are left alone (not modelled).
pub fn clamp(limits: &[CameraLimit], applies_to: u32, v: Fx3) -> Fx3 {
    let mut v = v;
    for l in limits.iter().filter(|l| l.applies_to == applies_to && l.shape == INSIDE_RECT) {
        let [x0, x1, z0, z1] = l.values;
        // Rust note: `clamp` would panic on min > max; the game just tries min, then max.
        v[0] = if v[0] < x0 * FX {
            x0 * FX
        } else if v[0] > x1 * FX {
            x1 * FX
        } else {
            v[0]
        };
        v[2] = if v[2] < z0 * FX {
            z0 * FX
        } else if v[2] > z1 * FX {
            z1 * FX
        } else {
            v[2]
        };
    }
    v
}

/// The camera's own values (FieldCamera +0x78 pitch, +0x7A yaw, +0x7C distance fx32, +0x80 fov:
/// half the vertical view angle), which the camera areas change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pose {
    pub pitch: u16,
    pub yaw: u16,
    pub distance: i32,
    pub fov: u16,
}

impl Pose {
    /// A setup's values (its angles are u32 in the file, u16 in the camera).
    pub fn of(setup: &CameraSetup) -> Pose {
        Pose {
            pitch: setup.pitch as u16,
            yaw: setup.yaw as u16,
            distance: setup.distance * FX,
            fov: setup.fov,
        }
    }
}

/// The tile a position (fx32) is on, as the camera areas see it: (position - 8 units) / 16,
/// toward 0 (so tile t runs from its centre to the next one's: the areas' grid is half a tile off
/// the map's).
fn area_tile(pos: i32) -> i32 {
    ((pos - TILE_UNITS / 2 * FX) >> 12) / TILE_UNITS
}

impl CameraArea {
    /// The area holds `pos` (the check function 1, overlay 36 0x21A3350): its tile inside
    /// [x, x + width) x [z, z + length), or along x (width 1) [x, x + length) x [z, z + across).
    pub fn holds(&self, pos: Fx3) -> bool {
        let (w, d) = if self.width == 1 { (self.length, self.across) } else { (self.width, self.length) };
        // the game compares the tiles as u16
        let (tx, tz) = (area_tile(pos[0]) as u16, area_tile(pos[2]) as u16);
        let inside =
            |t: u16, first: u16, n: u16| t >= first && u32::from(t) < u32::from(first) + u32::from(n);
        inside(tx, self.x, w) && inside(tz, self.z, d)
    }

    /// Pitch, yaw and distance at `pos` (`RECT_PitchYawTZ`, overlay 36 0x21A33D0): t = (position
    /// minus 8 units minus the first tile) / length, by the DS's divider (to the nearest 1/4096); the
    /// angles value1 + (value2 - value1) t, rounded toward 0, in u16 (so a yaw blend never crosses
    /// 0°); the distance to the nearest. `pose`'s fov is kept.
    pub fn blend(&self, pos: Fx3, pose: Pose) -> Pose {
        let (at, first) = if self.width == 1 { (pos[0], self.x) } else { (pos[2], self.z) };
        let num = i64::from(at - TILE_UNITS / 2 * FX - (i32::from(first) << 16));
        let den = i64::from(i32::from(self.length) << 16);
        // FX_Div (ARM9 0x2073DF0): (num << 32) / den, truncated, then (+ 2^19) >> 20
        let t = if den == 0 { 0 } else { ((((num << 32) / den) + (1 << 19)) >> 20) as i32 };
        let angle = |a: u16, b: u16| {
            let d = (i32::from(b) - i32::from(a)) * t;
            // Rust note: `/` on integers rounds toward 0, as the game's shift-with-sign does.
            (i32::from(a) + d / 4096) as u16
        };
        let d = (i64::from(self.distance2 - self.distance1) * i64::from(t) + 0x800) >> 12;
        Pose {
            pitch: angle(self.pitch1, self.pitch2),
            yaw: angle(self.yaw1, self.yaw2),
            distance: self.distance1 + d as i32,
            fov: pose.fov,
        }
    }
}

/// Where the camera is for one player position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shot {
    /// The camera's values at the time.
    pub pose: Pose,
    /// The target after the limits (FieldCamera +0x54).
    pub target: Fx3,
    /// The eye after the limits (FieldCamera +0x3C).
    pub eye: Fx3,
    /// The setup's target offset, added to the target when drawn (the eye's is 0).
    pub offset: Fx3,
    /// The setup's near and far planes (fx32): the game draws nothing past `far`.
    pub near: i32,
    pub far: i32,
}

impl Shot {
    /// The eye as drawn, in world units.
    pub fn eye_units(&self) -> [f32; 3] {
        self.eye.map(|v| v as f32 / FX as f32)
    }

    /// The point looked at as drawn, in world units.
    pub fn target_units(&self) -> [f32; 3] {
        std::array::from_fn(|k| (self.target[k] + self.offset[k]) as f32 / FX as f32)
    }

    /// The near and far planes in world units.
    pub fn clip_units(&self) -> (f32, f32) {
        (self.near as f32 / FX as f32, self.far as f32 / FX as f32)
    }

    /// The vertical view angle in radians (the fov is half of it).
    pub fn fov_y(&self) -> f32 {
        f32::from(self.pose.fov) * 2.0 * std::f32::consts::TAU / 65536.0
    }
}

/// A zone's field camera: its setup, limits and camera areas, and the values the areas left.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldCamera {
    pub setup: CameraSetup,
    pub limits: Vec<CameraLimit>,
    pub areas: Vec<CameraArea>,
    /// The camera's values now (the setup's until an area changes them).
    pub pose: Pose,
}

impl FieldCamera {
    /// A zone's camera as it is when the field is built (the setup's values).
    pub fn new(setup: CameraSetup, limits: Vec<CameraLimit>, areas: Vec<CameraArea>) -> FieldCamera {
        FieldCamera { pose: Pose::of(&setup), setup, limits, areas }
    }

    /// A zone's camera from its header: its setup (`setups`: `a/0/5/9` file 0's), its limits file
    /// (`limits`: the `a/1/0/9` files; none = no limits) and its camera areas file's bytes, if the
    /// zone has one (the game's table [`crate::camera::GAME_ZONE_AREAS`], or the build's for ours).
    pub fn for_zone(
        header: &ZoneHeader,
        setups: &[CameraSetup],
        limits: &[Vec<u8>],
        areas: Option<&[u8]>,
    ) -> Result<FieldCamera> {
        let n = usize::from(header.camera_setup());
        let setup = setups.get(n).ok_or_else(|| Error::Format(format!("no camera setup {n}")))?;
        let limits = match header.camera_limits() {
            Some(k) => camera_limits(
                limits
                    .get(usize::from(k))
                    .ok_or_else(|| Error::Format(format!("no camera limits file {k}")))?,
            )?,
            None => Vec::new(),
        };
        let areas = areas.map(camera_areas).transpose()?.unwrap_or_default();
        Ok(FieldCamera::new(setup.clone(), limits, areas))
    }

    /// The player (their position, fx32) has moved: the last camera area holding them sets the
    /// values (outside every area they stay), then the camera is placed. A following camera
    /// (`bind` 1) watches the player; a fixed one its setup's point.
    pub fn follow(&mut self, player: Fx3) -> Shot {
        // Rust note: `rev().find` = the last that matches.
        if let Some(a) = self.areas.iter().rev().find(|a| a.holds(player)) {
            self.pose = a.blend(player, self.pose);
        }
        self.shot(player)
    }

    /// The camera for `player` with the values it has now (no camera area run).
    pub fn shot(&self, player: Fx3) -> Shot {
        let watched = if self.setup.bind == 1 { player } else { self.setup.target };
        let target = clamp(&self.limits, TARGET, watched);
        let p = self.pose;
        let eye = clamp(&self.limits, EYE, eye_from_target(target, p.pitch, p.yaw, p.distance));
        let offset = if self.setup.bind == 1 { self.setup.target } else { [0; 3] };
        Shot { pose: p, target, eye, offset, near: self.setup.near, far: self.setup.far }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(pitch_deg: f64, distance: i32) -> CameraSetup {
        CameraSetup::following((pitch_deg * 65536.0 / 360.0).round() as u32, distance)
    }

    #[test]
    fn the_table_is_sine_to_the_nearest_4096th() {
        assert_eq!(sin_cos(0), (0, 4096));
        assert_eq!(sin_cos(0x4000), (4096, 0));
        assert_eq!(sin_cos(0x8000), (0, -4096));
        // 30°: 0x1555 >> 4 = 341 steps = 29.97°
        assert_eq!(sin_cos(0x1555), (2046, 3548));
    }

    #[test]
    fn normalize_makes_a_unit_vector() {
        assert_eq!(normalize([0, 4096, 0]), [0, 4096, 0]);
        assert_eq!(normalize([3 * 4096, 0, 4 * 4096]), [2458, 0, 3277]);
        assert_eq!(normalize([0; 3]), [0; 3]);
    }

    #[test]
    fn the_eye_sits_up_and_behind_by_pitch_and_yaw() {
        let t = [tile_centre(71), 0, tile_centre(40)];
        let e = eye_from_target(t, 0x0FA5, 0, 200 * FX); // 22°
        let d = [e[0] - t[0], e[1] - t[1], e[2] - t[2]].map(|v| v as f64 / 4096.0);
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        assert!((len - 200.0).abs() < 0.05, "{len}");
        assert_eq!(d[0], 0.0);
        assert!((d[1].atan2(d[2]).to_degrees() - 22.0).abs() < 0.05);
        // a positive yaw puts the eye east
        let east = eye_from_target(t, 0x0FA5, 0x0AAA, 200 * FX);
        assert!(east[0] > t[0]);
    }

    #[test]
    fn limits_clamp_x_and_z_only() {
        let band = CameraLimit { shape: INSIDE_RECT, applies_to: TARGET, values: [0, 2048, 616, 648] };
        assert_eq!(clamp(std::slice::from_ref(&band), TARGET, [5, 7, 600 * FX]), [5, 7, 616 * FX]);
        assert_eq!(clamp(std::slice::from_ref(&band), TARGET, [-1, 7, 700 * FX]), [0, 7, 648 * FX]);
        assert_eq!(clamp(&[band], EYE, [-1, 7, 700 * FX]), [-1, 7, 700 * FX]);
    }

    fn turn(first: u16, length: u16, yaw1: u16, yaw2: u16) -> CameraArea {
        CameraArea {
            z: first,
            width: 128,
            length,
            pitch1: 0x0FA5,
            yaw1,
            distance1: 200 * FX,
            pitch2: 0x0FA5,
            yaw2,
            distance2: 200 * FX,
            ..CameraArea::default()
        }
    }

    #[test]
    fn an_area_holds_tiles_from_its_first_tiles_centre() {
        let a = turn(42, 4, 0xFFFF, 0xF1C7);
        assert!(!a.holds([tile_centre(71), 0, tile_centre(41)]));
        assert!(!a.holds([tile_centre(71), 0, tile_centre(42) - 1]));
        assert!(a.holds([tile_centre(71), 0, tile_centre(42)]));
        assert!(a.holds([tile_centre(71), 0, tile_centre(45)]));
        assert!(!a.holds([tile_centre(71), 0, tile_centre(46)]));
        assert!(!a.holds([tile_centre(128), 0, tile_centre(44)]));
    }

    #[test]
    fn the_blend_matches_the_turn_tests_rows() {
        // area_camera_turns.py's want_yaw for -20°: rows 42..45 of a 4-row turn from 0xFFFF
        let a = turn(42, 4, 0xFFFF, 0xF1C7);
        let yaw = |row| a.blend([tile_centre(71), 0, tile_centre(row)], Pose::of(&setup(22.0, 200))).yaw;
        let want = |k: i32| (0xFFFF + (0xF1C7 - 0xFFFF) * ((k << 12) / 4) / 4096) as u16;
        assert_eq!((42..46).map(yaw).collect::<Vec<_>>(), (0..4).map(want).collect::<Vec<_>>());
        // a 3-row turn: t = 1/3 and 2/3 rounded to the nearest 4096th (1365, 2731)
        let b = turn(10, 3, 0, 3000);
        let yaw3 = |row| b.blend([0, 0, tile_centre(row)], Pose::of(&setup(22.0, 200))).yaw;
        assert_eq!([yaw3(10), yaw3(11), yaw3(12)], [0, 999, 2000]);
    }

    #[test]
    fn the_last_area_holding_the_player_wins_and_its_values_stay_after() {
        // the first area (rows 0-59) overlaps the turn (42-45) and the stretch after it (46-95)
        let wide = turn(0, 60, 0x0100, 0x0100);
        let mut cam = FieldCamera::new(
            setup(22.0, 200),
            Vec::new(),
            vec![wide, turn(42, 4, 0xFFFF, 0xF1C7), turn(46, 50, 0xF1C7, 0xF1C7)],
        );
        let yaw_at = |cam: &mut FieldCamera, row| cam.follow([tile_centre(71), 0, tile_centre(row)]).pose.yaw;
        assert_eq!(yaw_at(&mut cam, 40), 0x0100, "only the first holds row 40");
        assert_eq!(yaw_at(&mut cam, 42), 0xFFFF, "rows 42-45: the turn, listed after it, wins");
        assert_eq!(yaw_at(&mut cam, 50), 0xF1C7, "row 50: the last area wins");
        // past every area (row 100): the camera keeps its values
        assert_eq!(yaw_at(&mut cam, 100), 0xF1C7);
        assert_eq!(yaw_at(&mut cam, 40), 0x0100);
    }

    #[test]
    fn the_distance_blends_to_the_nearest_unit_fraction() {
        // a 3-row turn: t = 1365 on its second row; 3 fx32 units x 1365 / 4096 = 0.9998: 1, where
        // truncating would give 0; going down, -0.9998 is -1 (the shift floors after the + 0x800)
        let mut a = turn(10, 3, 0, 0);
        a.distance2 = a.distance1 + 3;
        let at =
            |a: &CameraArea, row| a.blend([0, 0, tile_centre(row)], Pose::of(&setup(22.0, 200))).distance;
        assert_eq!([at(&a, 10), at(&a, 11), at(&a, 12)], [a.distance1, a.distance1 + 1, a.distance1 + 2]);
        a.distance2 = a.distance1 - 3;
        assert_eq!(at(&a, 11), a.distance1 - 1);
    }

    #[test]
    fn a_steep_camera_keeps_cos_pitch_at_least_0x200() {
        let t = [0, 0, 0];
        // z / y of the eye: 90° and 89° are both floored to cos 0x200 (z = y / 8)
        let slope = |pitch| {
            let e = eye_from_target(t, pitch, 0, 200 * FX);
            e[2] as f64 / e[1] as f64
        };
        assert!((slope(0x4000) - 0.125).abs() < 0.002, "{}", slope(0x4000));
        // 89°
        assert!((slope(0x3F4A) - 0.125).abs() < 0.002, "{}", slope(0x3F4A));
        // 80°: cos (0x2C7) is above the floor, the true slope cos / sin
        let want = 80f64.to_radians().cos() / 80f64.to_radians().sin();
        assert!((slope(0x38E4) - want).abs() < 0.002, "{}", slope(0x38E4));
    }

    #[test]
    fn eye_limits_hold_the_eye_and_leave_the_target() {
        // the eye about 185 units south of the target: kept north of z = 700 units
        let wall = CameraLimit { shape: INSIDE_RECT, applies_to: EYE, values: [0, 2048, 0, 700] };
        let cam = FieldCamera::new(setup(22.0, 200), vec![wall], Vec::new());
        let player = [tile_centre(60), 0, tile_centre(40)];
        let free = FieldCamera::new(setup(22.0, 200), Vec::new(), Vec::new()).shot(player);
        let s = cam.shot(player);
        assert!(free.eye[2] > 700 * FX);
        assert_eq!(s.eye, [free.eye[0], free.eye[1], 700 * FX]);
        assert_eq!(s.target, free.target);
    }

    #[test]
    fn a_shot_follows_the_player_inside_the_band_and_draws_above_the_feet() {
        let band = CameraLimit { shape: INSIDE_RECT, applies_to: TARGET, values: [0, 2048, 632, 664] };
        let cam = FieldCamera::new(setup(22.0, 200), vec![band], Vec::new());
        let s = cam.shot([tile_centre(60), 0, tile_centre(45)]);
        assert_eq!(s.target, [tile_centre(60), 0, 664 * FX]);
        assert_eq!(s.target_units(), [968.0, 4.0, 664.0]);
        assert!((s.fov_y().to_degrees() - 40.0).abs() < 0.01);
    }
}
