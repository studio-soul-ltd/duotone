//! Map files: NARC `a/0/0/8` (1,065 in Black 2). One file = one 32 x 32-tile map block: its 3D
//! model, its tiles (what you can walk on, grass, water, ledges) and its buildings.
//!
//! ## The container (found 2026-11-27 by reading every map file; all 1,065 fit it exactly)
//!
//! ```text
//! +0       2 chars  kind: "WB", "GC", "NG" or "RD" (which sections follow, below)
//! +2       u16      section count n
//! +4       u32 x n  each section's start, from the file's start
//! +4+4n    u32      the file's total size
//! +8+4n    ...      the sections, back to back in order (each a multiple of 4 bytes long)
//! ```
//!
//! | Kind | Files | Sections |
//! |---|---|---|
//! | `WB` | 961 | model, tiles, buildings |
//! | `GC` | 60 | model, tiles, a second tile layer (bridges: the layer over / under), buildings |
//! | `NG` | 36 | model, buildings (no tiles at all) |
//! | `RD` | 8 | model, 24-byte tiles, buildings (used by matrices 276, 277, 376) |
//!
//! **Model** = an NSBMD file ("BMD0"), the `mapmodel` crate's business.
//!
//! **Tiles** (see [`TileGrid`]): u16 width, u16 height (32 x 32, except map 120: 64 x 64), then 8 bytes per tile row by row
//! (24 in `RD`), then a table of 8-byte entries the tiles' first 4 bytes refer to (terrain).
//!
//! **Buildings** (see [`Building`]): u32 count, then 16 bytes each.

use crate::{bytes, Error, Result};

/// Tile behaviour (byte 4) of tall grass, where wild Pokémon appear (with collision 0x24: Route 19's
/// grass, seen in game 2026-12-01, tools/events/geo.py). 31 with collision 0x80 is plain ground.
pub const BEHAVIOUR_GRASS: u8 = 4;
/// Tile behaviour of dark (very tall) grass, also collision 0x24.
pub const BEHAVIOUR_DARK_GRASS: u8 = 6;
/// The behaviours that are grass: tall and dark (both always with collision 0x24 in the base ROM).
pub const GRASS_BEHAVIOURS: [u8; 2] = [BEHAVIOUR_GRASS, BEHAVIOUR_DARK_GRASS];
/// Tile behaviour 0: nothing special (1, the most common floor, is also plain).
pub const BEHAVIOUR_NONE: u8 = 0;
/// Tile behaviour of plain ground (always collision 0x80 in the base ROM, 16,607 tiles; taken for
/// tall grass until 2026-12-20).
pub const BEHAVIOUR_PLAIN_GROUND: u8 = 31;
/// Tile behaviour of water (Surf; its collision byte is 0x16, which has the blocked bit clear).
pub const BEHAVIOUR_WATER: u8 = 63;
/// Tile behaviours (byte 4) of one-way ledges: 0x72–0x75, with collision 0x01. Counted over
/// all 1,065 map files by mapgen's `stats` (2026-11-27): 0x75 forms the long horizontal lines
/// (the most common), 0x72 / 0x73 vertical ones, 0x74 is rare. The direction of each (east,
/// west, north, south guessed from Gen 4) isn't checked in game yet.
pub const BEHAVIOUR_LEDGES: std::ops::RangeInclusive<u8> = 0x72..=0x75;
/// Collision byte of a ledge tile.
pub const COLLISION_LEDGE: u8 = 0x01;
/// Collision byte of tall grass (behaviours 4 / 6, e.g. map file 278): bit 0x04 = a step rolls a
/// wild encounter. First taken for a ledge, then for a walkable slope (until 2026-12-20).
pub const COLLISION_GRASS: u8 = 0x24;
/// Collision byte of plain open floor.
pub const COLLISION_FLOOR: u8 = 0x80;
/// Collision byte of walkable floor of a second kind the game uses as much.
pub const COLLISION_FLOOR2: u8 = 0x88;
/// Collision byte of water (blocked bit clear, but only Surf gets you on it: the game checks the
/// behaviour).
pub const COLLISION_WATER: u8 = 0x16;
/// Collision byte of a plain blocked tile.
pub const COLLISION_BLOCKED: u8 = 0x81;
/// The blocked bit of the collision byte.
pub const BLOCKED_BIT: u8 = 0x01;

/// One tile: 8 bytes.
///
/// ```text
/// +0  u32  terrain: low u16 = a kind (0 flat, 2 = refers to entry `high u16` of the grid's
///          terrain table, others 4, 28, 32, 44, 64, 80, ...), high u16 = a value (a height
///          index or a table entry). Exact meaning not worked out yet (heights / slopes).
/// +4  u8   behaviour: 4 tall grass, 6 dark grass, 63 water, 0x72–0x75 ledges, 1 most floor,
///          31 plain ground, 0 ... (76 values)
/// +5  u8   unknown (0, or 0xFF on 58 tiles)
/// +6  u8   collision: bit 0 set = blocked. 0x80 / 0x88 floor, 0x81 blocked, 0x24 grass, 0x01 ledge,
///          0x16 water, 0x01 counter (with behaviour 0xD4), 0x84, 0x02, ... (23 values)
/// +7  u8   unknown flags (0, 1, 128, 129, 127)
/// ```
/// Found by geo.py / daily_dealer.py (behaviour, collision) and value counts over all maps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Tile {
    /// The 8 bytes.
    pub raw: [u8; 8],
}

impl Tile {
    /// Bytes 0–3: the terrain word (heights / slopes; see the type's notes).
    pub fn terrain(&self) -> u32 {
        bytes::u32_at(&self.raw, 0)
    }

    /// Byte 4: what the tile does (grass, water, ledge, ...).
    pub fn behaviour(&self) -> u8 {
        self.raw[4]
    }

    /// Byte 6: the collision byte.
    pub fn collision(&self) -> u8 {
        self.raw[6]
    }

    /// The blocked bit of the collision byte (water isn't "blocked": see [`Tile::is_water`]).
    pub fn blocked(&self) -> bool {
        self.collision() & BLOCKED_BIT != 0
    }

    /// Tall or dark grass (behaviour 4 or 6).
    pub fn is_grass(&self) -> bool {
        GRASS_BEHAVIOURS.contains(&self.behaviour())
    }

    /// Water (behaviour 63).
    pub fn is_water(&self) -> bool {
        self.behaviour() == BEHAVIOUR_WATER
    }

    /// A one-way ledge (behaviour 0x72–0x75).
    pub fn is_ledge(&self) -> bool {
        BEHAVIOUR_LEDGES.contains(&self.behaviour())
    }

    /// Sets byte 4.
    pub fn set_behaviour(&mut self, v: u8) {
        self.raw[4] = v;
    }

    /// Sets byte 6.
    pub fn set_collision(&mut self, v: u8) {
        self.raw[6] = v;
    }

    /// Sets or clears only the blocked bit of the collision byte.
    pub fn set_blocked(&mut self, blocked: bool) {
        if blocked {
            self.raw[6] |= BLOCKED_BIT;
        } else {
            self.raw[6] &= !BLOCKED_BIT;
        }
    }

    /// One character for a text picture: `~` water, `v` ledge, `"` grass, `#` blocked, `.` floor.
    pub fn ascii(&self) -> char {
        if self.is_water() {
            '~'
        } else if self.is_ledge() {
            'v'
        } else if self.is_grass() {
            '"'
        } else if self.blocked() {
            '#'
        } else {
            '.'
        }
    }
}

/// A map file's tiles (its tile section).
///
/// ```text
/// +0  u16  width (32; map file 120 alone is 64, used by the 1 x 1 matrix 87)
/// +2  u16  height (32; 64 in map file 120)
/// +4  ...  width * height tiles, row by row: 8 bytes each ([`Tile`]); in `RD` maps 24 bytes each:
///          16 bytes of their own (kept in `wide`) then 8 laid out like a Tile (behaviour at +20,
///          collision at +22: values 0x80 / 0x81 / 0x24, checked)
/// ..  ...  the terrain table: 8-byte entries (4 u16; sloped / raised tiles' shapes?), kept
///          raw in `terrain_extra`; 0–~100 entries a map, none in `RD`
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileGrid {
    /// Width in tiles.
    pub width: usize,
    /// Height in tiles.
    pub height: usize,
    /// The tiles, row by row (`tiles[z * width + x]`).
    pub tiles: Vec<Tile>,
    /// `RD` maps only: each tile's first 16 bytes (meaning unknown). Empty otherwise.
    pub wide: Vec<[u8; 16]>,
    /// The bytes after the tiles (the terrain table, 8-byte entries), unchanged.
    pub terrain_extra: Vec<u8>,
}

impl TileGrid {
    /// An empty grid (0 x 0), for maps without tiles (`NG`).
    pub fn empty() -> TileGrid {
        TileGrid { width: 0, height: 0, tiles: Vec::new(), wide: Vec::new(), terrain_extra: Vec::new() }
    }

    /// Parses a tile section; `wide` = 24-byte tiles (`RD` maps).
    pub fn parse(b: &[u8], wide: bool) -> Result<TileGrid> {
        bytes::slice(b, 0, 4, "tile section header")?;
        let width = bytes::u16_at(b, 0) as usize;
        let height = bytes::u16_at(b, 2) as usize;
        let stride = if wide { 24 } else { 8 };
        let n = width * height;
        bytes::slice(b, 4, n * stride, "tiles")?;
        let mut tiles = Vec::with_capacity(n);
        let mut wide_part = Vec::new();
        for k in 0..n {
            let at = 4 + k * stride;
            if wide {
                wide_part.push(bytes::array::<16>(b, at, "tile")?);
                tiles.push(Tile { raw: bytes::array(b, at + 16, "tile")? });
            } else {
                tiles.push(Tile { raw: bytes::array(b, at, "tile")? });
            }
        }
        let terrain_extra = b[4 + n * stride..].to_vec();
        Ok(TileGrid { width, height, tiles, wide: wide_part, terrain_extra })
    }

    /// Writes the tile section back out.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        bytes::put_u16(&mut out, self.width as u16);
        bytes::put_u16(&mut out, self.height as u16);
        // Rust note: `enumerate()` gives each item with its index.
        for (k, t) in self.tiles.iter().enumerate() {
            if let Some(w) = self.wide.get(k) {
                out.extend_from_slice(w);
            }
            out.extend_from_slice(&t.raw);
        }
        out.extend_from_slice(&self.terrain_extra);
        out
    }

    /// The tile at (x, z), `None` outside the grid.
    pub fn get(&self, x: usize, z: usize) -> Option<&Tile> {
        if x < self.width && z < self.height {
            self.tiles.get(z * self.width + x)
        } else {
            None
        }
    }

    /// The tile at (x, z) to change, `None` outside the grid.
    ///
    /// Rust note: `&mut` is a borrow that may change what it points at; only one can exist at a
    /// time, which is how Rust prevents two pieces of code editing the same thing at once.
    pub fn get_mut(&mut self, x: usize, z: usize) -> Option<&mut Tile> {
        if x < self.width && z < self.height {
            self.tiles.get_mut(z * self.width + x)
        } else {
            None
        }
    }

    /// A text picture, one line per row: see [`Tile::ascii`].
    pub fn ascii(&self) -> String {
        let mut s = String::with_capacity((self.width + 1) * self.height);
        for z in 0..self.height {
            for x in 0..self.width {
                s.push(self.tiles[z * self.width + x].ascii());
            }
            s.push('\n');
        }
        s
    }
}

/// One building / prop placed on the map (16 bytes).
///
/// ```text
/// +0   fx32  x       (fx32 = 20.12 fixed point: 4096 = 1.0; a tile is 16.0, the block's
/// +4   fx32  y        middle is 0, so x and z run -256.0 .. 256.0)
/// +8   fx32  z       NEGATED: the game draws the building at block z = -this (ov36 0x21832F8
///                    `negs`; tile row = 16 - z / 16; Aspertia's house doors match only so)
/// +12  u16   rotation about the up axis (0x10000 = a full turn: 0, 0x4000, 0x8000, 0xC000 mostly)
/// +14  u8    high byte of the building id (0 or 1)
/// +15  u8    low byte of the building id: id = (byte 14 << 8) | byte 15, looked up in the
///            zone's building pack (`crate::buildings`; checked over every zone 2026-12-02)
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Building {
    /// x, fx32.
    pub x: i32,
    /// y (height), fx32.
    pub y: i32,
    /// z, fx32.
    pub z: i32,
    /// Rotation, 0x10000 = a full turn.
    pub rotation: u16,
    /// Byte 14: the id's high byte (0 or 1). (Named before its meaning was known.)
    pub unknown_14: u8,
    /// Byte 15: the id's low byte.
    pub model: u8,
}

impl Building {
    /// The building id in the zone's pack: `(byte 14 << 8) | byte 15`.
    pub fn id(&self) -> u16 {
        ((self.unknown_14 as u16) << 8) | self.model as u16
    }

    /// Sets the building id (both bytes).
    pub fn set_id(&mut self, id: u16) {
        self.unknown_14 = (id >> 8) as u8;
        self.model = id as u8;
    }
}

/// A whole map file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapFile {
    /// The 2-character kind: `WB`, `GC`, `NG` or `RD`.
    pub kind: [u8; 2],
    /// The 3D model (NSBMD, starts "BMD0"), unchanged.
    pub model: Vec<u8>,
    /// The tiles ([`TileGrid::empty`] for `NG`, which has none).
    pub permissions: TileGrid,
    /// `GC` only: the second tile layer.
    pub second_layer: Option<TileGrid>,
    /// The buildings.
    pub buildings: Vec<Building>,
}

impl MapFile {
    /// Parses a map file.
    pub fn parse(b: &[u8]) -> Result<MapFile> {
        bytes::slice(b, 0, 4, "map file header")?;
        let kind = [b[0], b[1]];
        let n = bytes::u16_at(b, 2) as usize;
        bytes::slice(b, 4, 4 * n + 4, "map file offsets")?;
        let mut starts: Vec<usize> = (0..n).map(|k| bytes::u32_at(b, 4 + 4 * k) as usize).collect();
        let size = bytes::u32_at(b, 4 + 4 * n) as usize;
        if size != b.len() || starts.first() != Some(&(8 + 4 * n)) {
            return Err(Error::Format(format!(
                "map file: size field {size} (file {}) or first section {:?} isn't as expected",
                b.len(),
                starts.first()
            )));
        }
        starts.push(b.len());
        // Rust note: `windows(2)` gives every pair of neighbours: [start, next start].
        let mut sections = Vec::with_capacity(n);
        for w in starts.windows(2) {
            if w[1] < w[0] || w[1] > b.len() {
                return Err(Error::Format("map file: sections out of order".into()));
            }
            sections.push(&b[w[0]..w[1]]);
        }
        // Rust note: `match` on a tuple of (kind, count) picks the layout; `_` matches anything.
        let (model, tiles, second, builds) = match (&kind, n) {
            (b"WB", 3) => (sections[0], Some((sections[1], false)), None, sections[2]),
            (b"RD", 3) => (sections[0], Some((sections[1], true)), None, sections[2]),
            (b"GC", 4) => (sections[0], Some((sections[1], false)), Some(sections[2]), sections[3]),
            (b"NG", 2) => (sections[0], None, None, sections[1]),
            _ => {
                return Err(Error::Format(format!(
                    "map file: unknown kind {:?} with {n} sections",
                    String::from_utf8_lossy(&kind)
                )))
            }
        };
        let permissions = match tiles {
            Some((s, wide)) => TileGrid::parse(s, wide)?,
            None => TileGrid::empty(),
        };
        // Rust note: `Option::map` runs a function on the value inside, if any; `transpose`
        // turns Option<Result<T>> into Result<Option<T>> so `?` can be used on it.
        let second_layer = second.map(|s| TileGrid::parse(s, false)).transpose()?;
        Ok(MapFile {
            kind,
            model: model.to_vec(),
            permissions,
            second_layer,
            buildings: parse_buildings(builds)?,
        })
    }

    /// Writes the map file back out.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut sections = vec![self.model.clone()];
        if &self.kind != b"NG" {
            sections.push(self.permissions.to_bytes());
        }
        if let Some(l) = &self.second_layer {
            sections.push(l.to_bytes());
        }
        let mut builds = Vec::with_capacity(4 + 16 * self.buildings.len());
        bytes::put_u32(&mut builds, self.buildings.len() as u32);
        for d in &self.buildings {
            bytes::put_u32(&mut builds, d.x as u32);
            bytes::put_u32(&mut builds, d.y as u32);
            bytes::put_u32(&mut builds, d.z as u32);
            bytes::put_u16(&mut builds, d.rotation);
            builds.push(d.unknown_14);
            builds.push(d.model);
        }
        sections.push(builds);

        let n = sections.len();
        let total = 8 + 4 * n + sections.iter().map(Vec::len).sum::<usize>();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.kind);
        bytes::put_u16(&mut out, n as u16);
        let mut at = 8 + 4 * n;
        for s in &sections {
            bytes::put_u32(&mut out, at as u32);
            at += s.len();
        }
        bytes::put_u32(&mut out, total as u32);
        for s in &sections {
            out.extend_from_slice(s);
        }
        out
    }

    /// The kind as text ("WB", ...).
    pub fn kind_str(&self) -> String {
        String::from_utf8_lossy(&self.kind).into_owned()
    }
}

fn parse_buildings(b: &[u8]) -> Result<Vec<Building>> {
    bytes::slice(b, 0, 4, "building count")?;
    let n = bytes::u32_at(b, 0) as usize;
    if b.len() != 4 + 16 * n {
        return Err(Error::Format(format!("buildings: {n} entries but {} bytes", b.len())));
    }
    Ok((0..n)
        .map(|k| {
            let at = 4 + 16 * k;
            Building {
                x: bytes::u32_at(b, at) as i32,
                y: bytes::u32_at(b, at + 4) as i32,
                z: bytes::u32_at(b, at + 8) as i32,
                rotation: bytes::u16_at(b, at + 12),
                unknown_14: b[at + 14],
                model: b[at + 15],
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(wide: bool) -> TileGrid {
        let mut g = TileGrid {
            width: 2,
            height: 2,
            tiles: vec![Tile { raw: [0, 0, 3, 0, 1, 0, 0x80, 0] }; 4],
            wide: if wide { vec![[7; 16]; 4] } else { Vec::new() },
            terrain_extra: if wide { Vec::new() } else { vec![1, 2, 3, 4, 5, 6, 7, 8] },
        };
        g.get_mut(1, 0).unwrap().set_blocked(true);
        g.get_mut(0, 1).unwrap().set_behaviour(BEHAVIOUR_GRASS);
        g
    }

    #[test]
    fn tiles_and_ascii() {
        let g = grid(false);
        assert_eq!(g.ascii(), ".#\n\".\n");
        assert_eq!(g.get(1, 0).unwrap().collision(), COLLISION_BLOCKED);
        assert!(g.get(2, 0).is_none());
        assert_eq!(TileGrid::parse(&g.to_bytes(), false).unwrap(), g);
        let w = grid(true);
        assert_eq!(w.to_bytes().len(), 4 + 4 * 24);
        assert_eq!(TileGrid::parse(&w.to_bytes(), true).unwrap(), w);
    }

    #[test]
    fn container_round_trip() {
        let m = MapFile {
            kind: *b"GC",
            model: b"BMD0....".to_vec(),
            permissions: grid(false),
            second_layer: Some(grid(false)),
            buildings: vec![Building {
                x: -4096 * 72,
                y: 0,
                z: 4096 * 8,
                rotation: 0x8000,
                unknown_14: 1,
                model: 69,
            }],
        };
        let b = m.to_bytes();
        assert_eq!(&b[0..4], b"GC\x04\x00");
        assert_eq!(bytes::u32_at(&b, 4), 24);
        assert_eq!(MapFile::parse(&b).unwrap(), m);
        let ng = MapFile { kind: *b"NG", permissions: TileGrid::empty(), second_layer: None, ..m };
        assert_eq!(MapFile::parse(&ng.to_bytes()).unwrap(), ng);
    }
}
