//! Duotone's in-game effects file, `duo/effects.bin`, read: per zone the Unown rings and roaming
//! groups round a boss and its ruin, the essence rising off a boss's dark copy and the wall map
//! the Unown keep off, plus the pictures they're drawn with. The game draws them from it (Duotone's
//! `src/code/field/effects.cpp`), and so does a flight ([`crate::swarm`]: Map Studio's flights and
//! the player's app's cutscene player, which draws the boss reveals' Unown), so the two never
//! read different swarms.
//!
//! **The layout is Duotone's `tools/data/effects.py`** (its writer, and the format's
//! description: every offset and field is listed there once). This is that module's `decode`,
//! field for field: the same refusals (a version it doesn't know, a block not where the header
//! says, padding that isn't zero, a wall map that isn't its size, an eye pair half found), nothing
//! guessed. Its test reads `tests/fixtures/effects_bin.json`, a file and its decoding both written
//! by the Python codec (`tests/test_effects_file.py` keeps the fixture current), so a change of
//! layout on one side fails the other's test.
//!
//! Places and lengths are the DS's fixed point: [`FX_TILE`] a tile.

use std::collections::BTreeMap;

/// Where the build puts it in the ROM's file system (`tools/data/area_effects.py` `EFFECTS_FILE`).
pub const EFFECTS_FILE: &str = "duo/effects.bin";
/// The file's first four bytes.
pub const MAGIC: &[u8; 4] = b"DFX1";
/// The layout this reads (`effects.py` `VERSION`; 2 added the wall map). A file of another
/// version is refused, saying which side is older.
pub const VERSION: u16 = 2;
/// A tile in the file's fixed point (4096 a world unit, 16 units a tile).
pub const FX_TILE: f32 = 65536.0;
/// A letter's frame: 32 x 32 pixels, 4 bits each.
pub const LETTER_SIZE: u32 = 32;
pub const FRAME_BYTES: usize = 32 * 32 / 2;
/// The letters' shared palette: 16 colours, BGR555.
pub const PALETTE_BYTES: usize = 32;
/// An emitter's `eye_x` / `eye_y` when its copy's eyes weren't found.
pub const NO_EYES: u8 = 0xFF;
/// A wall map's tiles as rows of text ([`Walls`]): blocked, open (`effects.py` `BLOCKED`, `OPEN`).
pub const BLOCKED: char = '#';
pub const OPEN: char = '.';

const HEADER: usize = 24;
const ZONE_ENTRY: usize = 8;
const ZONE_HEAD: usize = 8;
const RING: usize = 24;
const GROUP: usize = 24;
const EMITTER: usize = 20;
const PUFF_HEAD: usize = 8;
const WALLS_HEAD: usize = 8;

// Rust note: `#[cfg_attr(test, derive(serde::Serialize))]` adds the derive only when the tests are
// built: they turn a decoded file into JSON to compare with the Python codec's decoding.

/// The whole file (`effects.py` `decode`'s dict).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct EffectsFile {
    pub letters: Letters,
    pub puff: Puff,
    /// Per zone number, in rising order.
    pub zones: BTreeMap<u16, Zone>,
}

/// The Unown pictures: the ROM's walking Unown, each letter's two camera-facing frames.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct Letters {
    /// [`PALETTE_BYTES`] bytes: 16 BGR555 colours, colour 0 see-through.
    pub palette: Vec<u8>,
    /// Per letter its two frames of [`FRAME_BYTES`] (4 bits a pixel, low nibble first).
    pub frames: Vec<[Vec<u8>; 2]>,
}

/// The essence's puff: `w` x `h` pixels of A3I5 (5 bits colour, 3 bits alpha).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct Puff {
    pub w: u16,
    pub h: u16,
    /// BGR555 colours.
    pub palette: Vec<u16>,
    pub pixels: Vec<u8>,
}

/// One zone's record.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct Zone {
    /// The story flag that ends the swarm (the boss's gone flag; 0 = never).
    pub gone_flag: u16,
    /// The var that is 1 while the dark copy turns (0 = none).
    pub burst_var: u16,
    pub rings: Vec<Ring>,
    pub groups: Vec<Group>,
    pub emitters: Vec<Emitter>,
    /// The tiles the Unown keep off (0 x 0 at (0, 0): none).
    pub walls: Walls,
}

/// A ring round the boss or one of its props ([`FX_TILE`]s; `h` the ground there).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct Ring {
    pub x: i32,
    pub z: i32,
    pub h: i32,
    pub radius: i32,
    pub lift: i32,
    pub count: u16,
    /// The boss's own ring.
    pub boss: bool,
}

/// A group roaming round a home ([`FX_TILE`]s; `h` the ground there).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct Group {
    pub x: i32,
    pub z: i32,
    pub h: i32,
    pub roam: i32,
    pub lift: i32,
    pub count: u16,
}

/// The essence rising off a dark copy (a flight doesn't draw it; read so nothing is skipped).
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Serialize))]
pub struct Emitter {
    pub x: i32,
    pub z: i32,
    pub h: i32,
    /// The dark copy's flag: the essence shows while it's clear.
    pub hide_flag: u16,
    /// Its sprite's size (DS pixels).
    pub size: u16,
    /// The dark copy's model.
    pub model: u16,
    /// Its eyes on its sprite (pixels from the top left; [`NO_EYES`]: none).
    pub eye_x: u8,
    pub eye_y: u8,
}

/// A zone's wall map: the tiles round its rings the ring Unown keep off (trees, cliffs, the pillars;
/// Duotone's `area_swarms.swarm_walls`), as `effects.py` decodes it. Tiles off it are open (it
/// covers everywhere the motion looks: [`crate::swarm::wall_target`]). None: `Default` (0 x 0 at
/// (0, 0), nothing blocked).
#[derive(Clone, Debug, Default, PartialEq)]
// (the swarm's motion vectors and the fixture's comparison write and read it as JSON: tests only)
#[cfg_attr(test, derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Walls {
    /// Its first tile across and down.
    pub x: i32,
    pub z: i32,
    /// Tiles across and down (0 = no walls).
    pub w: usize,
    pub h: usize,
    /// `h` rows of `w` tiles, [`BLOCKED`] or [`OPEN`].
    pub rows: Vec<String>,
}

impl Walls {
    /// Whether tile (`tx`, `tz`) is blocked.
    pub fn blocked(&self, tx: i32, tz: i32) -> bool {
        let (x, z) = (tx - self.x, tz - self.z);
        if x < 0 || z < 0 || x as usize >= self.w || z as usize >= self.h {
            return false;
        }
        self.rows[z as usize].as_bytes().get(x as usize) == Some(&(BLOCKED as u8))
    }
}

/// Little-endian reads from `b` that say what ran past its end instead of panicking.
struct Bytes<'a> {
    b: &'a [u8],
    /// What is being read (the start of every error).
    what: String,
}

impl Bytes<'_> {
    fn err<T>(&self, why: impl std::fmt::Display) -> Result<T, String> {
        Err(format!("{EFFECTS_FILE}: {}{why}", self.what))
    }
    /// `n` bytes at `at`.
    fn take(&self, at: usize, n: usize) -> Result<&[u8], String> {
        // Rust note: `get(range)` is a slice that may not be there (`None`) where `b[range]`
        // would panic; `ok_or_else` turns the `None` into an error.
        at.checked_add(n)
            .and_then(|end| self.b.get(at..end))
            .ok_or_else(|| format!("{EFFECTS_FILE}: {}runs past the end", self.what))
    }
    fn u8(&self, at: usize) -> Result<u8, String> {
        Ok(self.take(at, 1)?[0])
    }
    fn u16(&self, at: usize) -> Result<u16, String> {
        let s = self.take(at, 2)?;
        Ok(u16::from_le_bytes([s[0], s[1]]))
    }
    fn i16(&self, at: usize) -> Result<i16, String> {
        Ok(self.u16(at)? as i16)
    }
    fn u32(&self, at: usize) -> Result<u32, String> {
        let s = self.take(at, 4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn i32(&self, at: usize) -> Result<i32, String> {
        Ok(self.u32(at)? as i32)
    }
    /// Refuses bytes `at..end` that aren't all zero (the file is then not one Duotone wrote).
    fn zero(&self, at: usize, end: usize, of: &str) -> Result<(), String> {
        if self.take(at, end.saturating_sub(at))?.iter().any(|&v| v != 0) {
            return self.err(format_args!("{of}: padding isn't zero"));
        }
        Ok(())
    }
}

fn pad4(n: usize) -> usize {
    (n + 3) & !3
}

impl EffectsFile {
    /// Reads the file (`effects.py` `decode`): refused, with the reason, unless it's one the
    /// codec would write.
    pub fn decode(raw: &[u8]) -> Result<EffectsFile, String> {
        let f = Bytes { b: raw, what: String::new() };
        if raw.len() < HEADER {
            return f.err("too short for its header");
        }
        if f.take(0, 4)? != MAGIC {
            return f.err("not an effects file");
        }
        let version = f.u16(4)?;
        if version > VERSION {
            return f.err(format_args!(
                "version {version} is newer than this app reads ({VERSION}): the ROM needs the app made with it"
            ));
        }
        if version != VERSION {
            return f.err(format_args!(
                "version {version} is older than this app reads ({VERSION}): build the ROM again"
            ));
        }
        let (zone_count, letters, frame_bytes) =
            (f.u16(6)? as usize, f.u16(8)? as usize, f.u16(10)? as usize);
        let (letters_at, puff_at, zones_at) = (f.u32(12)? as usize, f.u32(16)? as usize, f.u32(20)? as usize);
        if frame_bytes != FRAME_BYTES {
            return f.err(format_args!("{frame_bytes} bytes a frame (only {FRAME_BYTES})"));
        }
        // (every sum below is of numbers already held to the file's length, or checked, so none can
        // overflow a 32-bit usize: the web Map Studio and 32-bit Android read this too)
        if letters_at != HEADER {
            return f.err("the letters aren't where the header says");
        }
        let end = HEADER + PALETTE_BYTES + letters * 2 * FRAME_BYTES; // (u16 letters: at most 64 MiB)
        if end > raw.len() {
            return f.err("the letters aren't where the header says");
        }
        let palette = f.take(letters_at, PALETTE_BYTES)?.to_vec();
        let frames = (0..letters)
            .map(|k| {
                let at = letters_at + PALETTE_BYTES + k * 2 * FRAME_BYTES;
                Ok([f.take(at, FRAME_BYTES)?.to_vec(), f.take(at + FRAME_BYTES, FRAME_BYTES)?.to_vec()])
            })
            // Rust note: collecting an iterator of `Result`s into one `Result<Vec<_>, _>` stops at
            // the first error.
            .collect::<Result<Vec<_>, String>>()?;
        if puff_at != pad4(end) {
            return f.err("the puff isn't right after the letters");
        }
        f.zero(end, puff_at, "after the letters")?;
        let (w, h, colours) = (f.u16(puff_at)?, f.u16(puff_at + 2)?, f.u8(puff_at + 4)? as usize);
        f.zero(puff_at + 5, puff_at + PUFF_HEAD, "puff header")?;
        let mut at = puff_at + PUFF_HEAD;
        let puff_palette = (0..colours).map(|k| f.u16(at + 2 * k)).collect::<Result<Vec<_>, _>>()?;
        at += colours * 2;
        f.zero(at, pad4(at), "puff palette")?;
        at = pad4(at);
        // u16 x u16: fits a 32-bit usize.
        let n = w as usize * h as usize;
        // Rust note: `checked_add` is `None` where the sum would overflow; `is_none_or` is true for
        // `None` or when its test says yes.
        if at.checked_add(n).is_none_or(|e| e > raw.len()) {
            return f.err("the puff's pixels run past the end");
        }
        let pixels = f.take(at, n)?.to_vec();
        at += n;
        if zones_at != pad4(at) {
            return f.err("the zone table isn't right after the puff");
        }
        f.zero(at, zones_at, "after the puff")?;
        let mut zones = BTreeMap::new();
        let Some(mut expect) = zones_at.checked_add(zone_count * ZONE_ENTRY) else {
            return f.err("the zone table runs past the end");
        };
        let mut last: Option<u16> = None;
        for i in 0..zone_count {
            let e = zones_at + i * ZONE_ENTRY;
            let (zone, size, rec) = (f.u16(e)?, f.u16(e + 2)? as usize, f.u32(e + 4)? as usize);
            if last.is_some_and(|l| zone <= l) {
                return f.err("zones out of order");
            }
            last = Some(zone);
            if rec != expect {
                return f.err(format_args!("zone {zone}'s record isn't next"));
            }
            zones.insert(zone, decode_zone(f.take(rec, size)?, zone)?);
            expect = rec + size; // (rec is `expect`, inside the file: `take` checked it)
        }
        if expect != raw.len() {
            return f.err("bytes after the last zone");
        }
        Ok(EffectsFile {
            letters: Letters { palette, frames },
            puff: Puff { w, h, palette: puff_palette, pixels },
            zones,
        })
    }
}

/// One zone's record (`effects.py` `_decode_zone`).
fn decode_zone(rec: &[u8], zone: u16) -> Result<Zone, String> {
    let r = Bytes { b: rec, what: format!("zone {zone}: ") };
    let (gone_flag, burst_var) = (r.u16(0)?, r.u16(2)?);
    let (rings, groups, emitters) = (r.u8(4)? as usize, r.u8(5)? as usize, r.u8(6)? as usize);
    r.zero(7, 8, "head")?;
    let mut at = ZONE_HEAD;
    let mut out = Zone {
        gone_flag,
        burst_var,
        rings: Vec::new(),
        groups: Vec::new(),
        emitters: Vec::new(),
        walls: Walls::default(),
    };
    for _ in 0..rings {
        let boss = r.u8(at + 22)?;
        r.zero(at + 23, at + RING, "ring")?;
        if boss > 1 {
            return r.err(format_args!("a ring's boss is {boss}"));
        }
        out.rings.push(Ring {
            x: r.i32(at)?,
            z: r.i32(at + 4)?,
            h: r.i32(at + 8)?,
            radius: r.i32(at + 12)?,
            lift: r.i32(at + 16)?,
            count: r.u16(at + 20)?,
            boss: boss == 1,
        });
        at += RING;
    }
    for _ in 0..groups {
        r.zero(at + 22, at + GROUP, "group")?;
        out.groups.push(Group {
            x: r.i32(at)?,
            z: r.i32(at + 4)?,
            h: r.i32(at + 8)?,
            roam: r.i32(at + 12)?,
            lift: r.i32(at + 16)?,
            count: r.u16(at + 20)?,
        });
        at += GROUP;
    }
    for _ in 0..emitters {
        let e = Emitter {
            x: r.i32(at)?,
            z: r.i32(at + 4)?,
            h: r.i32(at + 8)?,
            hide_flag: r.u16(at + 12)?,
            size: r.u16(at + 14)?,
            model: r.u16(at + 16)?,
            eye_x: r.u8(at + 18)?,
            eye_y: r.u8(at + 19)?,
        };
        if (e.eye_x == NO_EYES) != (e.eye_y == NO_EYES) {
            return r.err(format_args!("an emitter's eyes at ({}, {}): both or neither", e.eye_x, e.eye_y));
        }
        out.emitters.push(e);
        at += EMITTER;
    }
    let (x, z, w, h) =
        (r.i16(at)? as i32, r.i16(at + 2)? as i32, r.u16(at + 4)? as usize, r.u16(at + 6)? as usize);
    at += WALLS_HEAD;
    let stride = w.div_ceil(8);
    let mut rows = Vec::with_capacity(h);
    for _ in 0..h {
        let Ok(row) = r.take(at, stride) else {
            return r.err("its wall map runs past its record");
        };
        // bit n of byte k = tile 8k + n across; the bits past w must be 0
        let bit = |t: usize| row[t >> 3] >> (t & 7) & 1 == 1;
        if (w..stride * 8).any(bit) {
            return r.err("its wall map: padding isn't zero");
        }
        rows.push((0..w).map(|t| if bit(t) { BLOCKED } else { OPEN }).collect());
        at += stride;
    }
    // (`effects.py` `_check_walls`: the rows are their size by construction; none only at (0, 0))
    if (w == 0) != (h == 0) || (w == 0 && (x != 0 || z != 0)) {
        return r.err(format_args!("its wall map is {w} x {h} at ({x}, {z})"));
    }
    out.walls = Walls { x, z, w, h, rows };
    r.zero(at, pad4(at), "its wall map")?;
    at = pad4(at);
    if at != rec.len() {
        return r.err(format_args!("its record is {} bytes, its contents {at}", rec.len()));
    }
    Ok(out)
}

/// A place or length of the file in tiles.
pub fn tiles(fx: i32) -> f32 {
    fx as f32 / FX_TILE
}

#[cfg(test)]
pub(crate) mod tests;
