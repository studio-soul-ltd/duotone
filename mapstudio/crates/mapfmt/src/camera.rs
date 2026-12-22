//! The field camera's data: camera setups (NARC `a/0/5/9`), camera limits (NARC `a/1/0/9`) and
//! camera areas (NARC `a/1/5/6`).
//!
//! A zone picks one of each in its header ([`crate::ZoneHeader::camera_setup`], field 14 bits
//! 9–15, and [`crate::ZoneHeader::camera_limits`], field 16). Every frame the game's field camera
//! puts the eye at `distance` from the target along `pitch` and `yaw`, then keeps the target (or
//! the eye) inside or outside each limit. The Python twin is `tools/data/camera.py`; the facts and
//! how they were found are in docs/GAME_FACTS.md ("Field camera").
//!
//! Camera setups: file 0 holds them all, 44 bytes each (45 in Black 2; field 14's 7 bits reach 127):
//!
//! ```text
//! +0x00 s32 distance (whole world units; 16 to a tile)
//! +0x04 u32 pitch   +0x08 u32 yaw   (0x10000 = 360°; pitch = the eye's elevation above the target)
//! +0x0C u32 unknown (0 in all 45)   +0x10 u8 unknown (0 in all 45)
//! +0x11 u8  buffer mode (the GX buffer mode of the frame swap: 0 Z, 1 W)
//! +0x12 u16 fov: half the vertical view angle (0x0E38 = 20°)
//! +0x14 fx32 near   +0x18 fx32 far   (fx32: 4096 = 1.0)
//! +0x1C u32 bind: 1 = follow the player (target = an offset from them), 0 = fixed (target = the point)
//! +0x20 fx32 x 3 target
//! ```
//!
//! Camera limits: one file per set (444 in Black 2): u32 count, then `count` 24-byte limits:
//! u32 shape (1 keep inside a rectangle, 2 keep inside a circle, 3 keep out of a rectangle), u32
//! applies to (0 the target, 1 the eye), four s32: a rectangle's min x, max x, min z, max z (whole
//! units) or a circle's centre x, centre z, radius and two u16 angles (one circle in Black 2).
//!
//! Camera areas: one file per set (8 in Black 2), 72-byte entries back to back, no header. A few
//! zones have a set (the game's lookup, and our own code's for our zones). The last area the player
//! stands in blends the camera from values 1 to values 2 across its `length` tiles:
//!
//! ```text
//! +0x00 u16 x, z: the first tile   +0x04 u16 width (1 = the blend runs along x instead)
//! +0x06 u16 across (an x blend's tiles of z)   +0x08 u16 length   +0x0A u16 unknown (0)
//! +0x0C u16 pitch1, u16 yaw1, fx32 distance1   +0x14 u16 pitch2, u16 yaw2, fx32 distance2
//! +0x1C u32 forbid delay   +0x20 fx32 x 3 target offset 1   +0x2C target offset 2
//! +0x38 u16 fov1, fov2   +0x3C u32 unknown (0)   +0x40 u16 x 4 functions: check, stay, enter, exit
//! ```

use crate::{bytes, Error, Result};

/// NARC paths, as `ndsfs::Rom::narc` takes them.
pub const CAMERA_SETUPS: &str = "a/0/5/9";
/// See [`CAMERA_SETUPS`].
pub const CAMERA_LIMITS: &str = "a/1/0/9";
/// The size of one camera setup in bytes.
pub const SETUP_SIZE: usize = 44;
/// The size of one camera area in bytes.
pub const AREA_SIZE: usize = 72;
/// NARC path of the camera areas.
pub const CAMERA_AREAS: &str = "a/1/5/6";
/// The game's zones with camera areas and their `a/1/5/6` file: `GetCameraIDForZone`'s table
/// (ARM9 0x20900AC, 9 u16 entries: low 11 bits the zone, high 5 the file; docs/GAME_FACTS.md
/// "Camera areas"). Our zones' files come from the build (codebuild `camera-areas`). (The game
/// first swaps 3 zones for others while a story flag says so, ARM9 0x20187D4: not modelled.)
pub const GAME_ZONE_AREAS: [(u16, u16); 9] =
    [(418, 6), (326, 4), (255, 3), (138, 0), (427, 1), (551, 5), (561, 7), (564, 7), (566, 2)];
/// The size of one camera limit in bytes.
pub const LIMIT_SIZE: usize = 24;
/// The highest camera setup a zone header can name (field 14's 7 bits).
pub const MAX_SETUP: u16 = 0x7F;
/// Zone header field 16 when the zone has no camera limits.
pub const NO_LIMITS: u16 = 0xFFFF;
/// [`CameraLimit::shape`]: keep inside a rectangle.
pub const INSIDE_RECT: u32 = 1;
/// [`CameraLimit::shape`]: keep inside a circle.
pub const INSIDE_CIRCLE: u32 = 2;
/// [`CameraLimit::shape`]: keep out of a rectangle.
pub const OUTSIDE_RECT: u32 = 3;
/// [`CameraLimit::applies_to`]: the target.
pub const TARGET: u32 = 0;
/// [`CameraLimit::applies_to`]: the eye.
pub const EYE: u32 = 1;

/// One camera setup (`a/0/5/9` file 0 entry).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraSetup {
    /// Whole world units from the target to the eye.
    pub distance: i32,
    /// The eye's elevation above the target (0x10000 = 360°).
    pub pitch: u32,
    /// The turn round the vertical axis (0x10000 = 360°).
    pub yaw: u32,
    /// +0x0C: unknown (0 in every setup of Black 2).
    pub unknown_12: u32,
    /// +0x10: unknown (0 in every setup of Black 2).
    pub unknown_16: u8,
    /// The GX buffer mode of the frame swap: 0 Z buffering, 1 W buffering.
    pub buffer_mode: u8,
    /// Half the vertical view angle (0x10000 = 360°).
    pub fov: u16,
    /// Near plane, fx32.
    pub near: i32,
    /// Far plane, fx32.
    pub far: i32,
    /// 1: the camera follows the player; 0: it stays put.
    pub bind: u32,
    /// fx32 x, y, z: the offset from the player (bound) or the point looked at (fixed).
    pub target: [i32; 3],
}

/// Reads a little-endian i32 (the shared helpers read unsigned).
fn i32_at(b: &[u8], at: usize) -> i32 {
    // Rust note: `as i32` on a u32 keeps the same 32 bits, read as a signed number.
    bytes::u32_at(b, at) as i32
}

impl CameraSetup {
    /// Black 2's usual field camera, setup 0 (538 zones): 237 units, pitch 0x25D8 (53.2°), a 40°
    /// view, near 1 and far 1024 units, following the player and looking 4 units above the feet.
    pub fn usual() -> CameraSetup {
        CameraSetup::following(0x25D8, 237)
    }

    /// Setup 0 with another pitch (0x10000 = 360°) and distance (whole units): a following
    /// camera, as an area's own camera key makes them (tools/data/area_camera.py).
    pub fn following(pitch: u32, distance: i32) -> CameraSetup {
        const FX: i32 = 4096;
        CameraSetup {
            distance,
            pitch,
            yaw: 0,
            unknown_12: 0,
            unknown_16: 0,
            buffer_mode: 0,
            fov: 0x0E38,
            near: FX,
            far: 1024 * FX,
            bind: 1,
            target: [0, 4 * FX, 0],
        }
    }

    /// Parses one 44-byte setup.
    pub fn parse(b: &[u8]) -> Result<CameraSetup> {
        let b = bytes::slice(b, 0, SETUP_SIZE, "camera setup")?;
        Ok(CameraSetup {
            distance: i32_at(b, 0x00),
            pitch: bytes::u32_at(b, 0x04),
            yaw: bytes::u32_at(b, 0x08),
            unknown_12: bytes::u32_at(b, 0x0C),
            unknown_16: b[0x10],
            buffer_mode: b[0x11],
            fov: bytes::u16_at(b, 0x12),
            near: i32_at(b, 0x14),
            far: i32_at(b, 0x18),
            bind: bytes::u32_at(b, 0x1C),
            target: [i32_at(b, 0x20), i32_at(b, 0x24), i32_at(b, 0x28)],
        })
    }

    /// Writes the setup's 44 bytes onto `out`.
    pub fn write(&self, out: &mut Vec<u8>) {
        bytes::put_u32(out, self.distance as u32);
        bytes::put_u32(out, self.pitch);
        bytes::put_u32(out, self.yaw);
        bytes::put_u32(out, self.unknown_12);
        out.push(self.unknown_16);
        out.push(self.buffer_mode);
        bytes::put_u16(out, self.fov);
        bytes::put_u32(out, self.near as u32);
        bytes::put_u32(out, self.far as u32);
        bytes::put_u32(out, self.bind);
        for v in self.target {
            bytes::put_u32(out, v as u32);
        }
    }
}

/// Every setup of `a/0/5/9` file 0.
pub fn camera_setups(table: &[u8]) -> Result<Vec<CameraSetup>> {
    if !table.len().is_multiple_of(SETUP_SIZE) {
        return Err(Error::Format(format!(
            "camera setup table is {} bytes, not a multiple of {SETUP_SIZE}",
            table.len()
        )));
    }
    table.chunks(SETUP_SIZE).map(CameraSetup::parse).collect()
}

/// Joins setups back into the table's bytes.
pub fn camera_setups_to_bytes(setups: &[CameraSetup]) -> Vec<u8> {
    let mut out = Vec::with_capacity(setups.len() * SETUP_SIZE);
    for s in setups {
        s.write(&mut out);
    }
    out
}

/// One limit of a camera limits file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraLimit {
    /// [`INSIDE_RECT`], [`INSIDE_CIRCLE`] or [`OUTSIDE_RECT`].
    pub shape: u32,
    /// [`TARGET`] or [`EYE`].
    pub applies_to: u32,
    /// A rectangle's min x, max x, min z, max z (whole units); a circle's centre x, centre z,
    /// radius, and its two u16 angles in the last.
    pub values: [i32; 4],
}

impl CameraLimit {
    /// A rectangle's (min x, max x, min z, max z), `None` for a circle.
    pub fn rect(&self) -> Option<[i32; 4]> {
        // Rust note: `matches!` is true when the value fits the pattern; `then_some` turns that
        // into `Some(..)` or `None`.
        matches!(self.shape, INSIDE_RECT | OUTSIDE_RECT).then_some(self.values)
    }
}

/// One `a/1/0/9` file: its limits.
pub fn camera_limits(b: &[u8]) -> Result<Vec<CameraLimit>> {
    bytes::slice(b, 0, 4, "camera limits count")?;
    let count = bytes::u32_at(b, 0) as usize;
    let want = 4 + count * LIMIT_SIZE;
    if b.len() != want {
        return Err(Error::Format(format!(
            "camera limits file with {count} limits should be {want} bytes, is {}",
            b.len()
        )));
    }
    Ok((0..count)
        .map(|k| {
            let at = 4 + k * LIMIT_SIZE;
            CameraLimit {
                shape: bytes::u32_at(b, at),
                applies_to: bytes::u32_at(b, at + 4),
                values: [i32_at(b, at + 8), i32_at(b, at + 12), i32_at(b, at + 16), i32_at(b, at + 20)],
            }
        })
        .collect())
}

/// Writes a camera limits file.
pub fn camera_limits_to_bytes(limits: &[CameraLimit]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + limits.len() * LIMIT_SIZE);
    bytes::put_u32(&mut out, limits.len() as u32);
    for l in limits {
        bytes::put_u32(&mut out, l.shape);
        bytes::put_u32(&mut out, l.applies_to);
        for v in l.values {
            bytes::put_u32(&mut out, v as u32);
        }
    }
    out
}

/// One camera area (an `a/1/5/6` entry): a rectangle where the camera blends from values 1 to
/// values 2 as the player crosses it. Angles in the game's units (0x10000 = 360°), distances fx32.
/// The Python twin is `tools/data/camera.py` `CameraArea`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CameraArea {
    pub x: u16,
    pub z: u16,
    pub width: u16,
    pub across: u16,
    pub length: u16,
    pub unknown_10: u16,
    pub pitch1: u16,
    pub yaw1: u16,
    pub distance1: i32,
    pub pitch2: u16,
    pub yaw2: u16,
    pub distance2: i32,
    pub forbid_delay: u32,
    pub target_offset1: [i32; 3],
    pub target_offset2: [i32; 3],
    pub fov1: u16,
    pub fov2: u16,
    pub unknown_60: u32,
    /// The check, stay, enter and exit functions (indices into the field camera's two tables).
    pub functions: [u16; 4],
}

impl Default for CameraArea {
    /// A one-tile rectangle with the functions Black 2's pitch / yaw / distance areas use
    /// (rectangle, blend, enter, exit; forbid delay 1), as the Python twin's defaults: set the
    /// rectangle and the two values.
    fn default() -> CameraArea {
        CameraArea {
            x: 0,
            z: 0,
            width: 1,
            across: 1,
            length: 1,
            unknown_10: 0,
            pitch1: 0,
            yaw1: 0,
            distance1: 0,
            pitch2: 0,
            yaw2: 0,
            distance2: 0,
            forbid_delay: 1,
            target_offset1: [0; 3],
            target_offset2: [0; 3],
            fov1: 0,
            fov2: 0,
            unknown_60: 0,
            functions: [1, 2, 3, 4],
        }
    }
}

impl CameraArea {
    /// Reads one area from its 72 bytes.
    pub fn parse(b: &[u8]) -> Self {
        let u16_at = |at| bytes::u16_at(b, at);
        let vec_at = |at| [i32_at(b, at), i32_at(b, at + 4), i32_at(b, at + 8)];
        CameraArea {
            x: u16_at(0),
            z: u16_at(2),
            width: u16_at(4),
            across: u16_at(6),
            length: u16_at(8),
            unknown_10: u16_at(0xA),
            pitch1: u16_at(0xC),
            yaw1: u16_at(0xE),
            distance1: i32_at(b, 0x10),
            pitch2: u16_at(0x14),
            yaw2: u16_at(0x16),
            distance2: i32_at(b, 0x18),
            forbid_delay: bytes::u32_at(b, 0x1C),
            target_offset1: vec_at(0x20),
            target_offset2: vec_at(0x2C),
            fov1: u16_at(0x38),
            fov2: u16_at(0x3A),
            unknown_60: bytes::u32_at(b, 0x3C),
            functions: [u16_at(0x40), u16_at(0x42), u16_at(0x44), u16_at(0x46)],
        }
    }

    /// Writes the area's 72 bytes onto `out`.
    pub fn write(&self, out: &mut Vec<u8>) {
        for v in
            [self.x, self.z, self.width, self.across, self.length, self.unknown_10, self.pitch1, self.yaw1]
        {
            bytes::put_u16(out, v);
        }
        bytes::put_u32(out, self.distance1 as u32);
        bytes::put_u16(out, self.pitch2);
        bytes::put_u16(out, self.yaw2);
        bytes::put_u32(out, self.distance2 as u32);
        bytes::put_u32(out, self.forbid_delay);
        for v in self.target_offset1.iter().chain(&self.target_offset2) {
            bytes::put_u32(out, *v as u32);
        }
        bytes::put_u16(out, self.fov1);
        bytes::put_u16(out, self.fov2);
        bytes::put_u32(out, self.unknown_60);
        for f in self.functions {
            bytes::put_u16(out, f);
        }
    }
}

/// One `a/1/5/6` file: its areas.
pub fn camera_areas(b: &[u8]) -> Result<Vec<CameraArea>> {
    if !b.len().is_multiple_of(AREA_SIZE) {
        return Err(Error::Format(format!(
            "camera areas file is {} bytes, not a multiple of {AREA_SIZE}",
            b.len()
        )));
    }
    Ok(b.chunks(AREA_SIZE).map(CameraArea::parse).collect())
}

/// Writes a camera areas file.
pub fn camera_areas_to_bytes(areas: &[CameraArea]) -> Vec<u8> {
    let mut out = Vec::with_capacity(areas.len() * AREA_SIZE);
    for a in areas {
        a.write(&mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_and_limits_round_trip() {
        let s = CameraSetup {
            distance: 200,
            pitch: 0x0FA5,
            yaw: 0,
            unknown_12: 0,
            unknown_16: 0,
            buffer_mode: 1,
            fov: 0x0E38,
            near: 4096,
            far: 1024 * 4096,
            bind: 1,
            target: [0, 4 * 4096, -8],
        };
        let table = camera_setups_to_bytes(&[s.clone(), s.clone()]);
        assert_eq!(table.len(), 2 * SETUP_SIZE);
        assert_eq!(&table[0x11..0x14], &[1, 0x38, 0x0E]);
        assert_eq!(camera_setups(&table).unwrap(), vec![s.clone(), s]);
        assert!(camera_setups(&table[..43]).is_err());

        let l = CameraLimit { shape: INSIDE_RECT, applies_to: TARGET, values: [0, 4096, 600, 664] };
        let file = camera_limits_to_bytes(std::slice::from_ref(&l));
        assert_eq!(file.len(), 28);
        assert_eq!(camera_limits(&file).unwrap(), vec![l.clone()]);
        assert_eq!(l.rect(), Some([0, 4096, 600, 664]));
        assert!(camera_limits(&file[..27]).is_err());
        assert_eq!(CameraLimit { shape: INSIDE_CIRCLE, ..l }.rect(), None);
    }

    #[test]
    fn areas_round_trip() {
        let a = CameraArea {
            x: 5,
            z: 25,
            width: 55,
            across: 1,
            length: 18,
            unknown_10: 0,
            pitch1: 1999,
            yaw1: 0x0AAA,
            distance1: 320 * 4096,
            pitch2: 11237,
            yaw2: 0x1555,
            distance2: -1,
            forbid_delay: 1,
            target_offset1: [0, 66 * 4096, 27 * 4096],
            target_offset2: [-1, 2, 3],
            fov1: 3640,
            fov2: 2690,
            unknown_60: 7,
            functions: [1, 5, 6, 7],
        };
        let file = camera_areas_to_bytes(&[a.clone(), a.clone()]);
        assert_eq!(file.len(), 2 * AREA_SIZE);
        assert_eq!(&file[0x40..0x48], &[1, 0, 5, 0, 6, 0, 7, 0]);
        assert_eq!(camera_areas(&file).unwrap(), vec![a.clone(), a]);
        assert!(camera_areas(&file[..71]).is_err());
    }
}
