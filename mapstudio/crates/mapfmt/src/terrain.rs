//! Terrain: how high the ground is on each tile, exactly as the game works it out.
//!
//! Decoded 2026-11-28 from the game's own code (US Black 2, overlay 36 = the field code).
//!
//! ## The idea
//!
//! The ground under a tile is a tilted flat sheet: a **plane**. A plane is stored as a
//! **normal** (an arrow pointing straight out of the sheet: `(0, 1, 0)` = level ground) and a
//! **distance** `d`. The height at a spot (x, z) is then
//!
//! ```text
//! height = -(normal.x * x  -  normal.z * z  +  d) / normal.y
//! ```
//!
//! with x and z measured from the **middle of the map block** (a tile is 16.0 wide, so they run
//! −256.0 .. 256.0), everything in fx32 (20.12 fixed point: 4096 = 1.0, 0x10000 = one tile).
//! The minus before `normal.z` is the game's (it negates the table's z).
//!
//! The game keeps one list of normals and one list of distances **for the whole game**, inside
//! overlay 36, and a tile only stores two small numbers that pick from them:
//!
//! ```text
//! tile +0  u16  bits 0-1 = kind: 0 one plane, 2 two triangles (below), 1 / 3 = level ground
//!               at height 0 (never used by the game's maps)
//!               bits 2-15 = the normal's number            (kind 0)
//! tile +2  u16  the distance's number                       (kind 0)
//!               or the number of an entry of the map's own table (kind 2)
//! tile +4  u32  behaviour, collision ... ; bit 31 = which way a kind-2 tile is cut
//! ```
//!
//! A kind-2 tile is cut corner to corner into **two triangles**, each with its own plane. Its
//! entry in the table after the tiles (8 bytes) is:
//!
//! ```text
//! +0  u16  bits 2-15 = the first triangle's normal (bits 0-1 are always 1 in the game's maps)
//! +2  u16  the second triangle's normal
//! +4  u16  the first triangle's distance
//! +6  u16  the second triangle's distance
//! ```
//!
//! With (fx, fz) = the spot inside the tile (0 .. 0x10000 each, fz growing southwards):
//! bit 31 clear → the first triangle is where `fx + fz < 0x10000` (the north-west half);
//! bit 31 set → where `fx > fz` (the north-east half).
//!
//! `RD` map files (8 of them) don't use the game-wide lists: each 24-byte tile carries its two
//! planes itself (`+0` i16 × 3 first normal, `+6` i16 × 3 second normal, `+12` i32 first
//! distance, `+16` i32 second distance, then `+20` the u32 behaviour word with the same bit 31).
//! In a [`TileGrid`] the first 16 of those bytes are `wide[k]` and the last 8 `tiles[k].raw`, so
//! the second distance is where a normal tile has its terrain word.
//!
//! ## Where this is in the game
//!
//! | what | address (overlay 36 loads at 0x0217F600) |
//! |---|---|
//! | table of map kinds: magic, loader, height function × 2 (16 B each: WB, GC, NG, RD) | 0x021CA938 |
//! | `WB` height function (calls the shared one for layer 0) | 0x0218A8D0 |
//! | `GC` height functions (both layers / the first only) | 0x0218A9D0 / 0x0218AA30 |
//! | `RD` height function (planes inside the tile) | 0x0218AC90 |
//! | the shared tile → plane → height function | 0x021C7028 |
//! | normals: 316 × (i16 x, y, z) | 0x021D2A04 |
//! | distances: 1,285 × i32 (fx32) | 0x021D3174 |
//! | 64-bit multiply / `FX_Div` (ARM9) | 0x0208D60C / 0x02073DF0 |
//!
//! The function's result per layer is 16 bytes: i16 normal x, y, −z, pad, u32 the tile's
//! behaviour word without bit 31, fx32 height (+ a base height the caller passes).
//!
//! ## How we know it's right
//!
//! `tests/rom.rs` (`heights_match_the_events`) works out the height under every character,
//! warp, trigger and piece of furniture of every zone and compares it with the height stored in
//! the events file: 7,242 of 7,552 agree within 1/16 tile (6,710 within 1/1024 tile), and
//! what's left is things that don't stand on the ground (doors in walls, items on tables).
//! Floccesy Ranch's raised field comes out at 2.5 tiles, as measured in the game.
//!
//! Nothing here is copied from the ROM: the two lists are read from the user's own ROM when
//! needed ([`TerrainTables::from_overlay`]).

use crate::map::{Tile, TileGrid};
use crate::{bytes, Error, Result};

/// The overlay the two lists are in (the field code).
pub const OVERLAY: u32 = 36;
/// Where the normals start in overlay 36 (RAM 0x021D2A04).
pub const NORMALS_AT: usize = 0x53404;
/// How many normals there are (the highest number any map uses is 315).
pub const NORMAL_COUNT: usize = 316;
/// Where the distances start in overlay 36 (RAM 0x021D3174).
pub const DISTANCES_AT: usize = 0x53B74;
/// How many distances there are (the highest number any map uses is 1284).
pub const DISTANCE_COUNT: usize = 1285;
/// One tile in fx32 (a tile is 16.0 world units).
pub const TILE_FX: i32 = 0x10000;
/// One world unit (1/16 tile) in fx32.
pub const UNIT_FX: i32 = 0x1000;
/// The normal the game's flat ground uses (number 0): straight up, a hair short of 1.0.
pub const FLAT_NORMAL: [i16; 3] = [0, 4094, 0];

/// A flat sheet of ground: a normal and a distance (see the module notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plane {
    /// The normal as stored (fx16: 4096 = 1.0): x, y (up), z.
    pub normal: [i16; 3],
    /// The distance, fx32.
    pub d: i32,
}

/// `a * b` for fx numbers the way the game does it: 64-bit, rounded to nearest.
fn fx_mul(a: i32, b: i32) -> i32 {
    // Rust note: `as i64` widens to 64 bits so the product can't overflow; `as i32` at the end
    // keeps the low 32 bits, as the game's `lsr 12 / lsl 20` pair does.
    ((a as i64 * b as i64 + 0x800) >> 12) as i32
}

/// The DS's `FX_Div`: the hardware divider on `a << 32`, then rounded to 20.12.
fn fx_div(a: i32, b: i32) -> i32 {
    // Rust note: `/` on integers rounds toward zero, like the DS's divider.
    let q = ((a as i64) << 32) / b as i64;
    ((q + 0x80000) >> 20) as i32
}

impl Plane {
    /// Level ground at height 0.
    pub const LEVEL: Plane = Plane { normal: [0, 0x1000, 0], d: 0 };

    /// The height (fx32) at (x, z), both fx32 from the block's middle. `None` for an upright
    /// plane (normal.y = 0: the game would divide by zero; no map tile has one).
    pub fn height(&self, x: i32, z: i32) -> Option<i32> {
        let [nx, ny, nz] = self.normal;
        if ny == 0 {
            return None;
        }
        // the game's order: z's term, x's term, then the distance
        let sum = fx_mul(-(nz as i32), z).wrapping_add(fx_mul(nx as i32, x)).wrapping_add(self.d);
        Some(fx_div(sum.wrapping_neg(), ny as i32))
    }

    /// The distance a plane with this `normal` needs to be `height` high at (x, z) (all fx32).
    /// The opposite of [`Plane::height`], for writing maps.
    pub fn distance_for(normal: [i16; 3], x: i32, z: i32, height: i32) -> i32 {
        let [nx, ny, nz] = normal;
        -(fx_mul(-(nz as i32), z) + fx_mul(nx as i32, x) + fx_mul(ny as i32, height))
    }
}

/// The game-wide lists of normals and distances (from the user's ROM, never stored by us).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerrainTables {
    /// The normals: x, y, z as i16 (4096 = 1.0).
    pub normals: Vec<[i16; 3]>,
    /// The distances, fx32.
    pub distances: Vec<i32>,
}

impl TerrainTables {
    /// Reads both lists out of overlay 36's bytes ([`ndsfs::Rom::overlay`]`(36)`). Checks two
    /// values every map relies on, so a wrong overlay or game version is refused.
    pub fn from_overlay(ov: &[u8]) -> Result<TerrainTables> {
        let n = bytes::slice(ov, NORMALS_AT, NORMAL_COUNT * 6, "terrain normals")?;
        let d = bytes::slice(ov, DISTANCES_AT, DISTANCE_COUNT * 4, "terrain distances")?;
        // Rust note: `as_chunks::<6>()` cuts a slice into arrays of 6 bytes (and a rest we
        // don't need: `.0` takes the arrays).
        let normals: Vec<[i16; 3]> = n
            .as_chunks::<6>()
            .0
            .iter()
            .map(|c| [bytes::u16_at(c, 0) as i16, bytes::u16_at(c, 2) as i16, bytes::u16_at(c, 4) as i16])
            .collect();
        let distances: Vec<i32> = d.as_chunks::<4>().0.iter().map(|c| bytes::u32_at(c, 0) as i32).collect();
        let t = TerrainTables { normals, distances };
        t.check()?;
        Ok(t)
    }

    /// Normal 0 must be level ground and distance 3 must be 0: the game's most common tile
    /// (terrain word 0x00030000) is level ground at height 0.
    fn check(&self) -> Result<()> {
        if self.normals.first() != Some(&FLAT_NORMAL) || self.distances.get(3) != Some(&0) {
            return Err(Error::Format(
                "the terrain lists aren't where they are in the US Black 2's overlay 36".into(),
            ));
        }
        Ok(())
    }

    /// The lists as one small file, for handing them to another program (the area generator,
    /// the browser): "TERR", u16 normal count, u16 distance count, the normals, the distances.
    /// Made from the user's ROM at build time; never commit one.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = b"TERR".to_vec();
        bytes::put_u16(&mut out, self.normals.len() as u16);
        bytes::put_u16(&mut out, self.distances.len() as u16);
        for n in &self.normals {
            for v in n {
                bytes::put_u16(&mut out, *v as u16);
            }
        }
        for d in &self.distances {
            bytes::put_u32(&mut out, *d as u32);
        }
        out
    }

    /// Reads a file made by [`TerrainTables::to_bytes`].
    pub fn from_bytes(b: &[u8]) -> Result<TerrainTables> {
        if bytes::slice(b, 0, 8, "terrain lists")?[..4] != *b"TERR" {
            return Err(Error::Format("not a terrain lists file (no TERR)".into()));
        }
        let (nn, nd) = (bytes::u16_at(b, 4) as usize, bytes::u16_at(b, 6) as usize);
        let n = bytes::slice(b, 8, nn * 6, "terrain normals")?;
        let d = bytes::slice(b, 8 + nn * 6, nd * 4, "terrain distances")?;
        let t = TerrainTables {
            normals: n
                .as_chunks::<6>()
                .0
                .iter()
                .map(|c| [bytes::u16_at(c, 0) as i16, bytes::u16_at(c, 2) as i16, bytes::u16_at(c, 4) as i16])
                .collect(),
            distances: d.as_chunks::<4>().0.iter().map(|c| bytes::u32_at(c, 0) as i32).collect(),
        };
        t.check()?;
        Ok(t)
    }

    /// The plane of normal `normal` and distance `distance` (their numbers), `None` when either
    /// is past the end of its list.
    pub fn plane(&self, normal: u16, distance: u16) -> Option<Plane> {
        Some(Plane {
            normal: *self.normals.get(normal as usize)?,
            d: *self.distances.get(distance as usize)?,
        })
    }

    /// The number of the normal equal to `n`, if the game has it.
    pub fn find_normal(&self, n: [i16; 3]) -> Option<u16> {
        self.normals.iter().position(|v| *v == n).map(|i| i as u16)
    }

    /// The distance closest to `d`: its number and how far off it is (fx32). The game only has
    /// the distances its own maps needed, so a new map takes the nearest.
    pub fn nearest_distance(&self, d: i32) -> (u16, i32) {
        // Rust note: `min_by_key` picks the item with the smallest key; `abs_diff` is |a - b|
        // without overflow.
        let (i, v) = self
            .distances
            .iter()
            .enumerate()
            .min_by_key(|(_, v)| v.abs_diff(d))
            .expect("the list isn't empty");
        (i as u16, (*v as i64 - d as i64).unsigned_abs() as i32)
    }

    /// A terrain word (tile bytes 0–3) for one plane with normal number `normal` that is
    /// `height` (fx32) high at the spot (x, z) (fx32 from the block's middle): the word, and
    /// how far off the height is there (fx32, because the nearest distance was taken).
    pub fn word_for(&self, normal: u16, x: i32, z: i32, height: i32) -> Option<(u32, i32)> {
        let n = *self.normals.get(normal as usize)?;
        if n[1] == 0 {
            return None;
        }
        let (di, _) = self.nearest_distance(Plane::distance_for(n, x, z, height));
        let got = Plane { normal: n, d: self.distances[di as usize] }.height(x, z)?;
        Some((((di as u32) << 16) | ((normal as u32) << 2), (got - height).abs()))
    }
}

/// What a tile's terrain word says ([`Tile::shape`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// One plane: the numbers of its normal and distance.
    Plane { normal: u16, distance: u16 },
    /// Two triangles: the number of the entry in the map's table. `north_east` = bit 31 of the
    /// tile's second word: the first triangle is the north-east half (else the north-west).
    Split { entry: u16, north_east: bool },
    /// Kinds 1 and 3: level ground at height 0 (the game's maps never use them).
    Level,
}

impl Tile {
    /// The terrain word decoded (see the [module notes](self)).
    pub fn shape(&self) -> Shape {
        let (lo, hi) = (bytes::u16_at(&self.raw, 0), bytes::u16_at(&self.raw, 2));
        match lo & 3 {
            0 => Shape::Plane { normal: lo >> 2, distance: hi },
            2 => Shape::Split { entry: hi, north_east: self.raw[7] & 0x80 != 0 },
            _ => Shape::Level,
        }
    }

    /// Sets bytes 0–3 (a word from [`TerrainTables::word_for`]).
    pub fn set_terrain(&mut self, word: u32) {
        self.raw[..4].copy_from_slice(&word.to_le_bytes());
    }
}

/// One entry of a map's own terrain table: a tile cut into two triangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerrainEntry {
    /// The low 2 bits of the first u16 (1 in every entry of the game's maps; the game ignores
    /// them). Kept so writing gives back the same bytes.
    pub low_bits: u8,
    /// The first triangle's normal (number).
    pub first_normal: u16,
    /// The second triangle's normal.
    pub second_normal: u16,
    /// The first triangle's distance (number).
    pub first_distance: u16,
    /// The second triangle's distance.
    pub second_distance: u16,
}

impl TerrainEntry {
    /// Reads one 8-byte entry.
    pub fn parse(b: &[u8; 8]) -> TerrainEntry {
        let a = bytes::u16_at(b, 0);
        TerrainEntry {
            low_bits: (a & 3) as u8,
            first_normal: a >> 2,
            second_normal: bytes::u16_at(b, 2),
            first_distance: bytes::u16_at(b, 4),
            second_distance: bytes::u16_at(b, 6),
        }
    }

    /// Writes it back.
    pub fn to_bytes(&self) -> [u8; 8] {
        let mut out = Vec::with_capacity(8);
        bytes::put_u16(&mut out, (self.first_normal << 2) | self.low_bits as u16);
        bytes::put_u16(&mut out, self.second_normal);
        bytes::put_u16(&mut out, self.first_distance);
        bytes::put_u16(&mut out, self.second_distance);
        out.try_into().expect("8 bytes")
    }
}

/// Is the spot (fx, fz) inside a tile (0 .. 0x10000 each) in the tile's *first* triangle?
fn in_first(fx: i32, fz: i32, north_east: bool) -> bool {
    if north_east {
        fx > fz
    } else {
        fx + fz < TILE_FX
    }
}

impl TileGrid {
    /// The map's own terrain table decoded (whole 8-byte entries of `terrain_extra`).
    pub fn terrain_entries(&self) -> Vec<TerrainEntry> {
        self.terrain_extra.as_chunks::<8>().0.iter().map(TerrainEntry::parse).collect()
    }

    /// Entry `i` of the map's own terrain table.
    pub fn terrain_entry(&self, i: usize) -> Option<TerrainEntry> {
        let c = self.terrain_extra.get(i * 8..i * 8 + 8)?;
        Some(TerrainEntry::parse(c.try_into().expect("8 bytes")))
    }

    /// The plane under the spot (x, z), fx32 from the block's middle (so −256.0 .. 256.0 for a
    /// 32-tile block), following the game's function at 0x021C7028. `None` outside the grid or
    /// when the tile names a normal / distance / entry that doesn't exist. `tables` may be
    /// `None` for `RD` grids, whose tiles carry their planes themselves.
    pub fn plane_at(&self, tables: Option<&TerrainTables>, x: i32, z: i32) -> Option<Plane> {
        let half = (self.width as i32 * TILE_FX) / 2;
        let (xx, zz) = (x + half, z + half);
        if xx < 0 || zz < 0 {
            return None;
        }
        let (tx, tz) = ((xx / TILE_FX) as usize, (zz / TILE_FX) as usize);
        let (fx, fz) = (xx % TILE_FX, zz % TILE_FX);
        let k = tz * self.width + tx;
        let tile = self.get(tx, tz)?;
        let north_east = tile.raw[7] & 0x80 != 0;
        // `RD`: both planes are in the tile's first 16 bytes
        if let Some(w) = self.wide.get(k) {
            let at = |o: usize| bytes::u16_at(w, o) as i16;
            return Some(if in_first(fx, fz, north_east) {
                Plane { normal: [at(0), at(2), at(4)], d: bytes::u32_at(w, 12) as i32 }
            } else {
                // the second distance is bytes 16–19 of the 24: the start of `tile.raw`
                Plane { normal: [at(6), at(8), at(10)], d: tile.terrain() as i32 }
            });
        }
        match tile.shape() {
            Shape::Plane { normal, distance } => tables?.plane(normal, distance),
            Shape::Split { entry, north_east } => {
                let e = self.terrain_entry(entry as usize)?;
                if in_first(fx, fz, north_east) {
                    tables?.plane(e.first_normal, e.first_distance)
                } else {
                    tables?.plane(e.second_normal, e.second_distance)
                }
            }
            Shape::Level => Some(Plane::LEVEL),
        }
    }

    /// The ground's height (fx32) at (x, z), fx32 from the block's middle.
    pub fn height_at(&self, tables: Option<&TerrainTables>, x: i32, z: i32) -> Option<i32> {
        self.plane_at(tables, x, z)?.height(x, z)
    }

    /// The (x, z) of the middle of tile (tx, tz), fx32 from the block's middle: where a
    /// character on that tile stands.
    pub fn tile_centre(&self, tx: usize, tz: usize) -> (i32, i32) {
        let half = (self.width as i32 * TILE_FX) / 2;
        (tx as i32 * TILE_FX + TILE_FX / 2 - half, tz as i32 * TILE_FX + TILE_FX / 2 - half)
    }

    /// The height (fx32) at the middle of tile (tx, tz).
    pub fn tile_height(&self, tables: Option<&TerrainTables>, tx: usize, tz: usize) -> Option<i32> {
        let (x, z) = self.tile_centre(tx, tz);
        self.height_at(tables, x, z)
    }

    /// Every tile's height at its middle in world units (16 = a tile), row by row; 0.0 where
    /// it can't be worked out.
    pub fn tile_heights(&self, tables: Option<&TerrainTables>) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.tiles.len());
        for tz in 0..self.height {
            for tx in 0..self.width {
                out.push(self.tile_height(tables, tx, tz).map_or(0.0, |h| h as f32 / UNIT_FX as f32));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tiny stand-in for the game's lists: level, a 1-in-2 slope rising to the north, and a
    /// few distances.
    fn tables() -> TerrainTables {
        // level ground 2 tiles up (d = -ny * height), fillers, 0 at number 3 as in the game
        let distances = vec![-2 * 16 * 4094, 1 << 20, 2 << 20, 0, 4 << 20, 12345];
        TerrainTables { normals: vec![FLAT_NORMAL, [0, 3662, 1831]], distances }
    }

    #[test]
    fn fixed_point_like_the_ds() {
        assert_eq!(fx_mul(0x1000, 0x1000), 0x1000);
        assert_eq!(fx_mul(-0x1000, 0x800), -0x800);
        assert_eq!(fx_div(0x1000, 0x1000), 0x1000);
        assert_eq!(fx_div(-0x3000, 0x2000), -0x1800);
        assert_eq!(fx_div(1, 3), 1365); // 0.3333 → 1365 / 4096
    }

    #[test]
    fn level_and_sloped_planes() {
        let t = tables();
        let flat = t.plane(0, 0).unwrap();
        // 2 tiles = 32 units; the game's own rounding gives a hair more
        let h = flat.height(1234, -99999).unwrap();
        assert!((h - 32 * UNIT_FX).abs() < 8, "{h}");
        // the slope: z to the north is negative, and the ground rises half a unit per unit
        let slope = Plane { normal: [0, 3662, 1831], d: 0 };
        assert_eq!(slope.height(0, 0), Some(0));
        let up = slope.height(0, -16 * UNIT_FX).unwrap();
        assert!((up + 8 * UNIT_FX).abs() < 8 || (up - 8 * UNIT_FX).abs() < 8, "{up}");
        assert_eq!(Plane { normal: [4096, 0, 0], d: 0 }.height(0, 0), None);
    }

    #[test]
    fn distance_for_is_heights_opposite() {
        for n in [FLAT_NORMAL, [0, 3662, 1831], [-2895, 2895, 0], [255, 4087, 0]] {
            for (x, z, h) in [
                (0, 0, 0),
                (40 * UNIT_FX, -100 * UNIT_FX, 24 * UNIT_FX),
                (-200 * UNIT_FX, 8 * UNIT_FX, -16 * UNIT_FX),
            ] {
                let p = Plane { normal: n, d: Plane::distance_for(n, x, z, h) };
                assert!((p.height(x, z).unwrap() - h).abs() <= 2, "{n:?} at ({x}, {z})");
            }
        }
    }

    #[test]
    fn tiles_pick_planes() {
        let t = tables();
        let mut g = TileGrid {
            width: 2,
            height: 2,
            tiles: vec![Tile { raw: [0, 0, 3, 0, 1, 0, 0x80, 0] }; 4],
            wide: Vec::new(),
            terrain_extra: Vec::new(),
        };
        // tile (1, 0): level, 2 tiles up
        g.get_mut(1, 0).unwrap().set_terrain(0);
        // tile (0, 1): two triangles, entry 0: first = level at 0 (normal 0, distance 3),
        // second = level 2 tiles up (normal 0, distance 0)
        g.get_mut(0, 1).unwrap().set_terrain(0x0000_0002);
        g.terrain_extra = TerrainEntry {
            low_bits: 1,
            first_normal: 0,
            second_normal: 0,
            first_distance: 3,
            second_distance: 0,
        }
        .to_bytes()
        .to_vec();
        assert_eq!(g.get(0, 0).unwrap().shape(), Shape::Plane { normal: 0, distance: 3 });
        assert_eq!(g.get(0, 1).unwrap().shape(), Shape::Split { entry: 0, north_east: false });
        assert_eq!(g.tile_height(Some(&t), 0, 0), Some(0));
        assert!((g.tile_height(Some(&t), 1, 0).unwrap() - 32 * UNIT_FX).abs() < 8);
        // inside tile (0, 1): the block is 2 tiles wide, so its middle is the grid's middle
        let (cx, cz) = g.tile_centre(0, 1);
        let q = TILE_FX / 4;
        assert_eq!(g.height_at(Some(&t), cx - q, cz - q), Some(0)); // north-west half: first
        assert!(g.height_at(Some(&t), cx + q, cz + q).unwrap() > 31 * UNIT_FX); // south-east: second
                                                                                // cut the other way: the first triangle is the north-east half
        g.get_mut(0, 1).unwrap().raw[7] |= 0x80;
        assert_eq!(g.height_at(Some(&t), cx + q, cz - q), Some(0));
        assert!(g.height_at(Some(&t), cx - q, cz + q).unwrap() > 31 * UNIT_FX);
        // outside, and a distance that doesn't exist
        assert_eq!(g.height_at(Some(&t), 5 * TILE_FX, 0), None);
        g.get_mut(0, 0).unwrap().set_terrain(0x0FFF_0000);
        assert_eq!(g.tile_height(Some(&t), 0, 0), None);
        assert_eq!(g.tile_heights(Some(&t)).len(), 4);
        // the entry writes back to the same bytes
        let e = g.terrain_entries()[0];
        assert_eq!(e.to_bytes().to_vec(), g.terrain_extra);
    }

    #[test]
    fn rd_tiles_carry_their_planes() {
        let mut w = [0u8; 16];
        w[2..4].copy_from_slice(&4094i16.to_le_bytes()); // first: level
        w[8..10].copy_from_slice(&4094i16.to_le_bytes()); // second: level, 1 tile up
        let mut tile = Tile::default();
        tile.set_terrain((-16 * 4094i32) as u32); // the second distance
        let g = TileGrid { width: 1, height: 1, tiles: vec![tile], wide: vec![w], terrain_extra: Vec::new() };
        let q = TILE_FX / 4;
        assert_eq!(g.height_at(None, -q, -q), Some(0));
        assert!((g.height_at(None, q, q).unwrap() - 16 * UNIT_FX).abs() < 8);
    }

    #[test]
    fn words_and_files() {
        let t = tables();
        // level ground 2 tiles up at any spot: distance 0, normal 0 → word 0
        let (word, off) = t.word_for(0, 5 * UNIT_FX, 9 * UNIT_FX, 32 * UNIT_FX).unwrap();
        assert_eq!(word, 0);
        assert!(off < 8);
        // level ground at 0: distance 3
        assert_eq!(t.word_for(0, 0, 0, 0).unwrap().0, 0x0003_0000);
        assert_eq!(t.nearest_distance(12000), (5, 345));
        assert_eq!(t.find_normal([0, 3662, 1831]), Some(1));
        assert_eq!(TerrainTables::from_bytes(&t.to_bytes()).unwrap(), t);
        assert!(TerrainTables::from_bytes(b"nope....").is_err());
    }
}
