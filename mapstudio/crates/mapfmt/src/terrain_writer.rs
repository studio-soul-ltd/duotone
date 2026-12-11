//! Writing walking heights into an existing map's tiles (Map editor phase 6: sculpting any map).
//!
//! [`crate::terrain`] reads the game's ground: a tile names a plane (a normal and a distance from
//! the game's two fixed lists in overlay 36) or, cut corner to corner, an entry of the map's own
//! table with two planes. This module goes the other way for **one tile at a time**: given the
//! heights the ground should have at the tile's four corners, it finds the planes the game's
//! lists can express and writes the tile's terrain word (and bit 31, the cut), adding entries to
//! the map's table when a tile is cut in two.
//!
//! Unlike the generated areas (`areagen::ground`, where every slope is a whole number of levels
//! a tile), a game map's ground can sit at any height and slope any way the game's own maps do,
//! so the normal is looked up by its slope among **all** 316 of the game's normals. When none has
//! the slope (within [`SLOPE_TOLERANCE`]) or no distance puts the plane within [`MAX_OFF`] of
//! the corners, the tile can't be written that way ([`WriteError`]): the editor shows it before
//! anything is saved.
//!
//! The map's existing table entries are kept as they are (tiles nobody edits still point at
//! them); new entries are appended, an entry equal to one already there is shared.

use crate::map::Tile;
use crate::terrain::{Plane, TerrainEntry, TerrainTables, UNIT_FX};
use std::collections::HashMap;

/// The most a walkable tile's ground may be off, in world units (1/16 tile), because the game
/// only has the distances its own maps needed (the same limit as the generated areas).
pub const MAX_OFF: f32 = 0.5;
/// How far (rise per world unit) a game normal's slope may be from the slope wanted.
pub const SLOPE_TOLERANCE: f32 = 0.01;
/// The most entries a map's table may have after our additions (the game's largest has 163;
/// nothing bigger has been seen to work).
pub const MAX_ENTRIES: usize = 163;

/// A tile's four corner heights in world units (block-centred, a tile = 16 units).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corners {
    pub nw: f32,
    pub ne: f32,
    pub sw: f32,
    pub se: f32,
}

impl Corners {
    /// All four at one height.
    pub fn level(h: f32) -> Corners {
        Corners { nw: h, ne: h, sw: h, se: h }
    }

    /// All four corners in one plane (flat or one slope).
    pub fn coplanar(&self) -> bool {
        (self.nw + self.se - self.ne - self.sw).abs() < 0.01
    }

    /// The cut a tile that isn't coplanar prefers: through the corner that stands out (north-west
    /// to south-east when the other two, north-east and south-west, are equal), as the game's own
    /// hill corners and `areagen::ground::TileShape::cut_nw_se` do.
    pub fn prefers_nw_se(&self) -> bool {
        (self.ne - self.sw).abs() < 0.01 && (self.nw - self.se).abs() >= 0.01
    }

    /// The lowest corner.
    pub fn low(&self) -> f32 {
        self.nw.min(self.ne).min(self.sw).min(self.se)
    }

    /// The highest corner.
    pub fn high(&self) -> f32 {
        self.nw.max(self.ne).max(self.sw).max(self.se)
    }

    /// The height at (fx, fz) inside the tile (0 … 16 each, fz growing south), on the two
    /// triangles of the cut `nw_se` (for a coplanar tile both cuts give the same).
    pub fn height(&self, fx: f32, fz: f32, nw_se: bool) -> f32 {
        let (u, v) = (fx / 16.0, fz / 16.0);
        if nw_se {
            // the diagonal from the north-west corner to the south-east one
            if u > v {
                // north-east half: nw, ne, se
                self.nw + (self.ne - self.nw) * u + (self.se - self.ne) * v
            } else {
                // south-west half: nw, sw, se
                self.nw + (self.se - self.sw) * u + (self.sw - self.nw) * v
            }
        } else if u + v < 1.0 {
            // north-west half: nw, ne, sw
            self.nw + (self.ne - self.nw) * u + (self.sw - self.nw) * v
        } else {
            // south-east half: ne, sw, se
            self.se + (self.se - self.sw) * (u - 1.0) + (self.se - self.ne) * (v - 1.0)
        }
    }
}

/// Why a tile couldn't be written.
#[derive(Clone, Debug, PartialEq)]
pub enum WriteError {
    /// None of the game's normals has this slope (rise per unit eastwards, southwards).
    NoSlope(f32, f32),
    /// The nearest distance leaves the plane this far off (world units) somewhere on the tile.
    Off(f32),
    /// The map's table would grow past [`MAX_ENTRIES`].
    TableFull,
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::NoSlope(gx, gz) => {
                write!(f, "the game has no ground slope like this ({gx:.2} east, {gz:.2} south per unit)")
            }
            WriteError::Off(off) => {
                write!(f, "the game's ground lists have no plane here ({off:.1} units off)")
            }
            WriteError::TableFull => write!(f, "the map's terrain table is full ({MAX_ENTRIES} cut tiles)"),
        }
    }
}

/// One plane worked out for a triangle: the numbers of its normal and distance, how far off.
#[derive(Clone, Copy, Debug)]
struct Fit {
    normal: u16,
    distance: u16,
    off: f32,
}

/// Writes tiles' walking heights into one map's tiles and table.
pub struct TerrainWriter<'a> {
    tables: &'a TerrainTables,
    /// The table: the map's own entries first, then ours.
    entries: Vec<TerrainEntry>,
    /// Entry bytes → number (the first of equal ones), to share equal entries.
    ids: HashMap<[u8; 8], u16>,
    /// Slope (in 1/1000 units) → normal number, filled as slopes turn up.
    normals: HashMap<(i32, i32), Option<u16>>,
}

impl<'a> TerrainWriter<'a> {
    /// A writer for a map whose table is `table` (its `terrain_extra` bytes; whole 8-byte
    /// entries, anything after them is dropped when [`TerrainWriter::table`] writes it back).
    pub fn new(tables: &'a TerrainTables, table: &[u8]) -> TerrainWriter<'a> {
        let entries: Vec<TerrainEntry> = table.as_chunks::<8>().0.iter().map(TerrainEntry::parse).collect();
        let mut ids = HashMap::new();
        for (i, e) in entries.iter().enumerate() {
            // Rust note: `entry(..).or_insert(..)` keeps the first number for equal entries.
            ids.entry(e.to_bytes()).or_insert(i as u16);
        }
        TerrainWriter { tables, entries, ids, normals: HashMap::new() }
    }

    /// The table bytes (the map's entries, then the ones we added).
    pub fn table(&self) -> Vec<u8> {
        self.entries.iter().flat_map(super::terrain::TerrainEntry::to_bytes).collect()
    }

    /// How many entries the table has now.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// No entries at all.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The number of the game's normal whose slope is (gx, gz) (rise per unit eastwards and
    /// southwards). From `crate::terrain`: height = −(n.x·x − n.z·z + d) / n.y, so the ground
    /// rises eastwards by −n.x / n.y and southwards by n.z / n.y.
    pub fn normal_for(&mut self, gx: f32, gz: f32) -> Option<u16> {
        let key = ((gx * 1000.0).round() as i32, (gz * 1000.0).round() as i32);
        if let Some(n) = self.normals.get(&key) {
            return *n;
        }
        let mut best: Option<(f32, usize)> = None;
        for (i, n) in self.tables.normals.iter().enumerate() {
            if n[1] <= 0 {
                continue;
            }
            let off = (-(n[0] as f32) / n[1] as f32 - gx).abs() + (n[2] as f32 / n[1] as f32 - gz).abs();
            // Rust note: `is_none_or` = "there's no best yet, or this one beats it".
            if best.is_none_or(|(b, _)| off < b) {
                best = Some((off, i));
            }
        }
        let found = best.filter(|(off, _)| *off < SLOPE_TOLERANCE).map(|(_, i)| i as u16);
        self.normals.insert(key, found);
        found
    }

    /// The plane through three points (block-centred world units, `[x, y, z]`): its normal and
    /// distance numbers and how far off it is at the three points.
    fn fit(&mut self, p: [[f32; 3]; 3]) -> Result<Fit, WriteError> {
        // the slope of the plane through the three points: solve y = a + gx·x + gz·z
        let (a, b, c) = (p[0], p[1], p[2]);
        let (ux, uz, uy) = (b[0] - a[0], b[2] - a[2], b[1] - a[1]);
        let (vx, vz, vy) = (c[0] - a[0], c[2] - a[2], c[1] - a[1]);
        let det = ux * vz - uz * vx;
        if det.abs() < 1e-6 {
            return Err(WriteError::NoSlope(0.0, 0.0));
        }
        let gx = (uy * vz - uz * vy) / det;
        let gz = (ux * vy - uy * vx) / det;
        let normal = self.normal_for(gx, gz).ok_or(WriteError::NoSlope(gx, gz))?;
        let n = self.tables.normals[normal as usize];
        // the distance that puts the plane through the triangle's middle
        let mid = [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0, (a[2] + b[2] + c[2]) / 3.0];
        let fx = |v: f32| (v * UNIT_FX as f32).round() as i32;
        let want = Plane::distance_for(n, fx(mid[0]), fx(mid[2]), fx(mid[1]));
        let (distance, _) = self.tables.nearest_distance(want);
        let plane = Plane { normal: n, d: self.tables.distances[distance as usize] };
        let mut off = 0f32;
        for q in p {
            let h = plane.height(fx(q[0]), fx(q[2])).ok_or(WriteError::NoSlope(gx, gz))?;
            off = off.max((h as f32 / UNIT_FX as f32 - q[1]).abs());
        }
        Ok(Fit { normal, distance, off })
    }

    /// Writes tile `tile`'s terrain word (and bit 31 for a cut tile) for corner heights `c`; the
    /// tile's north-west corner is at (x0, z0) (block-centred world units). Returns how far off
    /// the ground is at worst (world units). An error leaves the tile as it was.
    ///
    /// A tile whose corners lie in one plane gets one plane; otherwise it's cut corner to corner,
    /// the cut [`Corners::prefers_nw_se`] first, then the other way if that fits better.
    pub fn write(&mut self, tile: &mut Tile, x0: f32, z0: f32, c: Corners) -> Result<f32, WriteError> {
        let (x1, z1) = (x0 + 16.0, z0 + 16.0);
        let (nw, ne, sw, se) = ([x0, c.nw, z0], [x1, c.ne, z0], [x0, c.sw, z1], [x1, c.se, z1]);
        if c.coplanar() {
            // the plane through three corners; checked at the fourth too
            let f = self.fit([nw, ne, sw])?;
            let plane = Plane {
                normal: self.tables.normals[f.normal as usize],
                d: self.tables.distances[f.distance as usize],
            };
            let fxu = |v: f32| (v * UNIT_FX as f32).round() as i32;
            let h = plane.height(fxu(se[0]), fxu(se[2])).unwrap_or(0) as f32 / UNIT_FX as f32;
            let off = f.off.max((h - c.se).abs());
            if off > MAX_OFF {
                return Err(WriteError::Off(off));
            }
            tile.set_terrain(((f.distance as u32) << 16) | ((f.normal as u32) << 2));
            return Ok(off);
        }
        // two triangles; the first is the north-east half (cut north-west to south-east) or the
        // north-west half (cut north-east to south-west), as bit 31 says
        let mut try_cut = |nw_se: bool| -> Result<(Fit, Fit), WriteError> {
            if nw_se {
                Ok((self.fit([nw, ne, se])?, self.fit([nw, sw, se])?))
            } else {
                Ok((self.fit([nw, ne, sw])?, self.fit([ne, sw, se])?))
            }
        };
        let first = c.prefers_nw_se();
        let (cut, (a, b)) = match try_cut(first) {
            Ok(r) if r.0.off.max(r.1.off) <= MAX_OFF => (first, r),
            other => match (other, try_cut(!first)) {
                (_, Ok(r)) if r.0.off.max(r.1.off) <= MAX_OFF => (!first, r),
                (Ok(r), _) => return Err(WriteError::Off(r.0.off.max(r.1.off))),
                (Err(e), _) => return Err(e),
            },
        };
        let e = TerrainEntry {
            low_bits: 1,
            first_normal: a.normal,
            second_normal: b.normal,
            first_distance: a.distance,
            second_distance: b.distance,
        };
        let id = match self.ids.get(&e.to_bytes()) {
            Some(&id) => id,
            None => {
                if self.entries.len() >= MAX_ENTRIES {
                    return Err(WriteError::TableFull);
                }
                self.entries.push(e);
                let id = self.entries.len() as u16 - 1;
                self.ids.insert(e.to_bytes(), id);
                id
            }
        };
        tile.set_terrain(((id as u32) << 16) | 2);
        if cut {
            tile.raw[7] |= 0x80;
        } else {
            tile.raw[7] &= 0x7F;
        }
        Ok(a.off.max(b.off))
    }

    /// Writes a level tile at height `h` (world units), whatever the corners: for tiles nobody
    /// walks on (a cliff keeps its foot's height) or ground that can't be written otherwise.
    pub fn write_level(&mut self, tile: &mut Tile, x0: f32, z0: f32, h: f32) -> Result<f32, WriteError> {
        self.write(tile, x0, z0, Corners::level(h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::TileGrid;
    use crate::terrain::FLAT_NORMAL;

    /// Stand-in lists: level, the four 1-in-2 slopes, and every distance a few test tiles need.
    fn tables() -> TerrainTables {
        let normals = vec![FLAT_NORMAL, [-1831, 3662, 0], [1831, 3662, 0], [0, 3662, 1831], [0, 3662, -1831]];
        let mut distances = vec![1, 2, 3, 0];
        for n in &normals {
            for x in (-256..=256).step_by(16) {
                for z in [-256, -240, -224, 0, 16] {
                    for h in [0, 8, 16, 24, 40] {
                        let d = Plane::distance_for(*n, x * UNIT_FX, z * UNIT_FX, h * UNIT_FX);
                        if !distances.contains(&d) {
                            distances.push(d);
                        }
                    }
                }
            }
        }
        TerrainTables { normals: normals.clone(), distances }
    }

    fn grid(tiles: Vec<Tile>, table: Vec<u8>) -> TileGrid {
        TileGrid { width: 32, height: 32, tiles, wide: Vec::new(), terrain_extra: table }
    }

    #[test]
    fn corner_heights_on_either_cut() {
        let c = Corners { nw: 0.0, ne: 8.0, sw: 8.0, se: 8.0 };
        // the odd corner is the north-west one: cut through it
        assert!(!c.coplanar() && c.prefers_nw_se());
        assert_eq!(c.height(0.0, 0.0, true), 0.0);
        assert_eq!(c.height(16.0, 16.0, true), 8.0);
        assert_eq!(c.height(8.0, 8.0, true), 4.0); // on the cut, between nw and se
        assert_eq!(c.height(8.0, 8.0, false), 8.0); // cut the other way: between ne and sw
        let s = Corners { nw: 0.0, ne: 0.0, sw: 0.0, se: 8.0 };
        assert!(s.prefers_nw_se());
        assert_eq!(s.height(8.0, 8.0, true), 4.0);
        assert_eq!(s.height(16.0, 0.0, true), 0.0);
        assert_eq!(Corners::level(3.0).height(5.0, 11.0, true), 3.0);
    }

    #[test]
    fn written_tiles_read_back() {
        let t = tables();
        let mut tiles = vec![Tile { raw: [0, 0, 3, 0, 0, 0, 0x80, 0] }; 1024];
        let mut w = TerrainWriter::new(&t, &[]);
        // tile (0, 0): level 1.5 tiles up; tile (1, 0): rising eastwards 24 → 32; tile (0, 1): a
        // hill corner (only the south-east corner up)
        let at = |x: usize, z: usize| ((x as f32) * 16.0 - 256.0, (z as f32) * 16.0 - 256.0);
        let (x0, z0) = at(0, 0);
        assert!(w.write(&mut tiles[0], x0, z0, Corners::level(24.0)).unwrap() < 0.01);
        let (x0, z0) = at(1, 0);
        assert!(
            w.write(&mut tiles[1], x0, z0, Corners { nw: 24.0, ne: 32.0, sw: 24.0, se: 32.0 }).unwrap()
                < 0.01
        );
        let (x0, z0) = at(0, 1);
        assert!(
            w.write(&mut tiles[32], x0, z0, Corners { nw: 0.0, ne: 0.0, sw: 0.0, se: 8.0 }).unwrap() < 0.01
        );
        assert_eq!(w.len(), 1);
        assert_eq!(tiles[32].raw[7] & 0x80, 0x80);
        let g = grid(tiles, w.table());
        let h = |x, z| g.tile_height(Some(&t), x, z).unwrap() as f32 / UNIT_FX as f32;
        assert!((h(0, 0) - 24.0).abs() < 0.01);
        assert!((h(1, 0) - 28.0).abs() < 0.01);
        assert!((h(0, 1) - 4.0).abs() < 0.01);
    }

    #[test]
    fn missing_slopes_and_distances_are_refused() {
        let t = tables();
        let mut tile = Tile { raw: [0, 0, 3, 0, 0, 0, 0x80, 0] };
        let before = tile;
        let mut w = TerrainWriter::new(&t, &[]);
        // a 45° slope: not in these lists
        let e = w.write(&mut tile, 0.0, 0.0, Corners { nw: 0.0, ne: 16.0, sw: 0.0, se: 16.0 }).unwrap_err();
        assert!(matches!(e, WriteError::NoSlope(..)), "{e:?}");
        // level, but at a height no distance is near
        let e = w.write(&mut tile, 0.0, 0.0, Corners::level(3.3)).unwrap_err();
        assert!(matches!(e, WriteError::Off(_)), "{e:?}");
        assert_eq!(tile, before);
    }

    #[test]
    fn the_maps_own_entries_stay_and_equal_ones_are_shared() {
        let t = tables();
        let old = TerrainEntry {
            low_bits: 1,
            first_normal: 0,
            second_normal: 0,
            first_distance: 3,
            second_distance: 3,
        }
        .to_bytes();
        let mut w = TerrainWriter::new(&t, &old);
        let mut a = Tile::default();
        let mut b = Tile::default();
        w.write(&mut a, -256.0, -256.0, Corners { nw: 0.0, ne: 0.0, sw: 0.0, se: 8.0 }).unwrap();
        w.write(&mut b, -256.0, -256.0, Corners { nw: 0.0, ne: 0.0, sw: 0.0, se: 8.0 }).unwrap();
        assert_eq!(w.len(), 2);
        assert_eq!(&w.table()[..8], &old);
        assert_eq!(a.terrain(), b.terrain());
        assert_eq!(a.terrain() >> 16, 1);
    }
}
