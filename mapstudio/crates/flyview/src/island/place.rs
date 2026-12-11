//! One place of the island as geometry: a floating plate on a tile grid with thick earth sides
//! (teaser B's look: docs/POCKET_DIMENSION.md section 10, Q1), its fixed things on whole tiles
//! (in the first place: the house, the stations, the well), trees round its edge, the
//! decorations the player placed, and the spots its Pokémon stand on. The pictures and models
//! are the game's, from the [`Kit`].
//!
//! **Where things are.** Positions are in tiles (16 world units, flyview's `TILE_UNITS`), the
//! whole island in one frame: place `k` starts at x = `k × (PLACE_W + PLACE_GAP)`, z = 0, and
//! is [`PLACE_W`] × [`Place::depth`] tiles. The ground is level (y = 0): the tile grid reads as a
//! board. A decoration's tile and a fixed thing's tile count from the place's north-west corner.
//!
//! **The first place's back rows** hold the fixed things, left to right, row by row: the house,
//! the stations in the island's order, the well. **Buildings never move** (Q1): their spots are
//! ours. The Pokémon stand in front of them; trees stand round the edge where nothing else is.

use super::kit::{Kit, Part};
use super::layout::{Decoration, PlaceLayout, StationKind, StationLayout};
use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::vec3::V3;
use std::collections::HashMap;

/// A place's width, tiles.
pub const PLACE_W: u16 = 22;
/// A place's depth for 16, tiles (deeper for more: [`Place::depth`]).
pub const PLACE_D: u16 = 22;
/// Sky between two places, tiles.
pub const PLACE_GAP: u16 = 8;
/// How deep the plate's earth sides go, world units.
pub const SIDE_DEPTH: f32 = 56.0;
/// The band of grass and earth along the top of the sides, world units.
pub const RIM_BAND: f32 = 10.0;
/// Free tiles between two fixed things, and between them and the plate's edge.
pub const THING_GAP: u16 = 1;
/// How far apart the Pokémon stand when the floor has room, tiles.
pub const APART: f32 = 3.5;
/// How the grass is shaded (the game's grass is bright for its low camera; from above, a
/// little darker reads as teaser B's lawn and lets the Pokémon stand out).
pub const GRASS_SHADE: f32 = 0.84;
/// The tile rows the first place keeps for its Pokémon in front of its fixed things.
pub const FLOOR_MIN: u16 = 9;
/// How the sides are shaded: the south face (toward the camera's left), the east face (its
/// right), the others (never seen).
pub const SIDE_SHADE: [f32; 3] = [0.78, 0.6, 0.5];

/// A fixed thing: a building, a station or a tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    /// Its part in the kit (`house`, `farm`, `tree`, …).
    pub part: String,
    /// The station's number (the layout's index), if it is one.
    pub station: Option<usize>,
    /// The station's kind.
    pub kind: Option<StationKind>,
    /// The words on its sign (stations only).
    pub label: Option<String>,
    /// Its north-west tile, from the place's corner.
    pub tile: (u16, u16),
    /// Tiles across and deep.
    pub size: (u16, u16),
    /// How tall, world units.
    pub high: f32,
}

/// What stands on a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// A fixed thing (index into [`Place::fixed`]).
    Fixed(usize),
    /// A decoration (index into [`Place::decorations`]).
    Decoration(usize),
}

/// One place's geometry.
#[derive(Clone, Debug)]
pub struct Place {
    /// Its number (the layout's index).
    pub index: usize,
    /// Its north-west corner, tiles (world).
    pub origin: (f32, f32),
    /// Tiles across and deep.
    pub size: (u16, u16),
    /// Its fixed things: the buildings and stations (the first place), then the trees.
    pub fixed: Vec<Fixed>,
    /// Its decorations, as the layout gives them (checked).
    pub decorations: Vec<Decoration>,
    /// The tile rows the fixed things take at the back (0: none).
    pub strip: u16,
    /// Where its Pokémon stand, tiles (world), one per member in the layout's order.
    pub spots: Vec<(f32, f32)>,
    /// What stands on each tile, row by row.
    taken: Vec<Option<Taken>>,
}

/// A small, repeatable hash of a number to 0..1 (jitter, phases).
pub fn hash01(n: u32, salt: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

/// A part's footprint turned `turn` quarter turns (an odd turn swaps across and deep).
pub fn turned(size: (u16, u16), turn: u8) -> (u16, u16) {
    if turn % 2 == 1 {
        (size.1, size.0)
    } else {
        size
    }
}

impl Place {
    /// How deep a place for `capacity` is: 22 tiles, 4 more for every 8 over 16.
    pub fn depth(capacity: u16) -> u16 {
        PLACE_D + 4 * capacity.saturating_sub(16).div_ceil(8)
    }

    /// Lays out place `index` of `layout` with the kit's parts (`stations` go in place 0).
    /// Refuses a decoration of a kind the kit lacks, off the place, or on a tile already taken.
    pub fn new(
        index: usize,
        layout: &PlaceLayout,
        stations: &[StationLayout],
        kit: &Kit,
    ) -> Result<Place, String> {
        // (the layout is checked: at most MEMBERS_MAX members, capacity at most CAPACITY_MAX)
        let held = u16::try_from(layout.members.len()).unwrap_or(u16::MAX);
        let size = (PLACE_W, Place::depth(layout.capacity.max(held)));
        let origin = ((index as u16 * (PLACE_W + PLACE_GAP)) as f32, 0.0);
        let mut place = Place {
            index,
            origin,
            size,
            fixed: Vec::new(),
            decorations: Vec::new(),
            strip: 0,
            spots: Vec::new(),
            taken: vec![None; size.0 as usize * size.1 as usize],
        };
        if index == 0 {
            place.lay_fixed(stations, kit)?;
        }
        for d in &layout.decorations {
            place.lay_decoration(d, kit)?;
        }
        place.lay_trees(kit);
        place.spots = place.lay_spots(layout);
        Ok(place)
    }

    /// What stands on tile (x, z) from the place's corner (`None`: free, or off the place).
    pub fn taken(&self, x: u16, z: u16) -> Option<Taken> {
        (x < self.size.0 && z < self.size.1)
            .then(|| self.taken[z as usize * self.size.0 as usize + x as usize])
            .flatten()
    }

    /// True when the `size` tiles from (x, z) are on the place and free.
    pub fn free(&self, (x, z): (u16, u16), size: (u16, u16)) -> bool {
        x as u32 + size.0 as u32 <= self.size.0 as u32
            && z as u32 + size.1 as u32 <= self.size.1 as u32
            && (z..z + size.1).all(|j| (x..x + size.0).all(|i| self.taken(i, j).is_none()))
    }

    fn take(&mut self, (x, z): (u16, u16), size: (u16, u16), what: Taken) {
        for j in z..z + size.1 {
            for i in x..x + size.0 {
                self.taken[j as usize * self.size.0 as usize + i as usize] = Some(what);
            }
        }
    }

    /// The house, the stations and the well, left to right in rows from the back-left corner,
    /// [`THING_GAP`] apart.
    fn lay_fixed(&mut self, stations: &[StationLayout], kit: &Kit) -> Result<(), String> {
        let mut things: Vec<(String, Option<(usize, &StationLayout)>)> = vec![("house".into(), None)];
        things.extend(stations.iter().enumerate().map(|(i, s)| (s.kind.name().to_string(), Some((i, s)))));
        things.push(("well".into(), None));
        let (mut x, mut z, mut row) = (THING_GAP, THING_GAP, 0u16);
        for (name, station) in things {
            let part = kit.building(&name).ok_or(format!("the kit has no {name}"))?;
            let (w, d) = part.footprint;
            if x + w + THING_GAP > self.size.0 {
                (x, z, row) = (THING_GAP, z + row + THING_GAP, 0);
            }
            if x + w + THING_GAP > self.size.0 || z + d + FLOOR_MIN > self.size.1 {
                return Err(format!("the {name} doesn't fit the first place"));
            }
            let i = self.fixed.len();
            self.fixed.push(Fixed {
                part: name,
                station: station.map(|(i, _)| i),
                kind: station.map(|(_, s)| s.kind),
                label: station.map(|(_, s)| s.label()),
                tile: (x, z),
                size: (w, d),
                high: part.high,
            });
            self.take((x, z), (w, d), Taken::Fixed(i));
            x += w + THING_GAP;
            row = row.max(d);
        }
        self.strip = z + row;
        Ok(())
    }

    /// Checks and takes a decoration's tiles.
    fn lay_decoration(&mut self, d: &Decoration, kit: &Kit) -> Result<(), String> {
        let at = |d: &Decoration| {
            format!("place {}: the {} on tile ({}, {})", self.index, d.kind, d.tile[0], d.tile[1])
        };
        let part = kit.decoration(&d.kind).ok_or_else(|| format!("{}: no such kind of decoration", at(d)))?;
        let size = turned(part.footprint, d.turn);
        let tile = (d.tile[0], d.tile[1]);
        if !self.free(tile, size) {
            let what = match self.taken(tile.0, tile.1) {
                Some(Taken::Fixed(i)) => format!("is on the {}", self.fixed[i].part),
                Some(Taken::Decoration(i)) => format!("is on the {}", self.decorations[i].kind),
                None => "is off the place or over something".into(),
            };
            return Err(format!("{} {what}", at(d)));
        }
        self.take(tile, size, Taken::Decoration(self.decorations.len()));
        self.decorations.push(d.clone());
        Ok(())
    }

    /// Trees round the edge, two tiles apart, about half of the free spots (the same ones every
    /// time for a place).
    fn lay_trees(&mut self, kit: &Kit) {
        let Some(tree) = kit.building("tree") else { return };
        let (w, d) = tree.footprint;
        let (sx, sz) = self.size;
        let mut spots: Vec<(u16, u16)> = Vec::new();
        for x in (0..sx.saturating_sub(w)).step_by(2) {
            spots.push((x, 0));
            spots.push((x, sz - d));
        }
        for z in (2..sz.saturating_sub(d + 1)).step_by(2) {
            spots.push((0, z));
            spots.push((sx - w, z));
        }
        for (k, at) in spots.into_iter().enumerate() {
            if hash01(self.index as u32 * 1000 + k as u32, 21) < 0.45 && self.free(at, (w, d)) {
                let i = self.fixed.len();
                self.fixed.push(Fixed {
                    part: "tree".into(),
                    station: None,
                    kind: None,
                    label: None,
                    tile: at,
                    size: (w, d),
                    high: tree.high,
                });
                self.take(at, (w, d), Taken::Fixed(i));
            }
        }
    }

    /// Spots for the place's capacity spread over its whole free floor (between the fixed
    /// things too: a Pokémon may stand by its station): free tiles with nothing next to them
    /// first, picked in an order shuffled by the place's number, each at least [`APART`] tiles from the ones before
    /// (closer, half a tile at a time, only when the floor is too full for that), each nudged a
    /// little off its tile's middle by its member's id. The first members get the first spots.
    fn lay_spots(&self, layout: &PlaceLayout) -> Vec<(f32, f32)> {
        let (ox, oz) = self.origin;
        let n = (layout.capacity as usize).max(layout.members.len()).max(1);
        // free tiles, not on the plate's outer ring (the trees' and the edge's)
        let mut tiles: Vec<(u16, u16)> = (2..self.size.1.saturating_sub(2))
            .flat_map(|z| (2..self.size.0.saturating_sub(2)).map(move |x| (x, z)))
            .filter(|&(x, z)| self.taken(x, z).is_none())
            .collect();
        let salt = self.index as u32;
        tiles.sort_by(|a, b| {
            let h = |t: &(u16, u16)| hash01(t.1 as u32 * 64 + t.0 as u32, 40 + salt);
            h(a).total_cmp(&h(b))
        });
        // tiles with nothing next to them first (a picture standing beside a building or a lamp
        // would cover it), then any free tile when the floor is full
        let clear = |&(x, z): &(u16, u16)| {
            (z.saturating_sub(1)..=z + 1)
                .all(|j| (x.saturating_sub(1)..=x + 1).all(|i| self.taken(i, j).is_none()))
        };
        let (mut first, rest): (Vec<_>, Vec<_>) = tiles.into_iter().partition(clear);
        first.extend(rest);
        let tiles = first;
        let mut apart = APART;
        let mut picked: Vec<(u16, u16)> = Vec::new();
        while picked.len() < n && apart > 0.9 {
            for &t in &tiles {
                if picked.len() >= n {
                    break;
                }
                let far = picked.iter().all(|p| {
                    let (dx, dz) = (p.0 as f32 - t.0 as f32, p.1 as f32 - t.1 as f32);
                    (dx * dx + dz * dz).sqrt() >= apart
                });
                if far {
                    picked.push(t);
                }
            }
            apart -= 0.5;
        }
        layout
            .members
            .iter()
            .enumerate()
            .map(|(i, m)| {
                // more members than free tiles (an old box moved across): they share the last
                let (x, z) =
                    picked.get(i).or(picked.last()).copied().unwrap_or((self.size.0 / 2, self.size.1 / 2));
                let jx = (hash01(m.id, 1) - 0.5) * 0.4;
                let jz = (hash01(m.id, 2) - 0.5) * 0.4;
                (ox + x as f32 + 0.5 + jx, oz + z as f32 + 0.5 + jz)
            })
            .collect()
    }

    /// True when (x, z) tiles (world) is on the place's ground.
    pub fn contains(&self, x: f32, z: f32) -> bool {
        let (lx, lz) = (x - self.origin.0, z - self.origin.1);
        (0.0..=self.size.0 as f32).contains(&lx) && (0.0..=self.size.1 as f32).contains(&lz)
    }

    /// The place's box in world units (min, max), for culling.
    pub fn bounds(&self) -> (V3, V3) {
        let t = TILE_UNITS;
        let top = self.fixed.iter().map(|b| b.high).fold(0.0, f32::max) + 48.0;
        (
            [self.origin.0 * t, -SIDE_DEPTH, self.origin.1 * t],
            [(self.origin.0 + self.size.0 as f32) * t, top, (self.origin.1 + self.size.1 as f32) * t],
        )
    }

    /// The place's middle, tiles (world).
    pub fn middle(&self) -> (f32, f32) {
        (self.origin.0 + self.size.0 as f32 / 2.0, self.origin.1 + self.size.1 as f32 / 2.0)
    }

    /// A fixed thing's or decoration's north-west tile and its tiles across and deep.
    pub fn footprint(&self, what: Taken, kit: &Kit) -> ((u16, u16), (u16, u16)) {
        match what {
            Taken::Fixed(i) => self.fixed.get(i).map_or(((0, 0), (1, 1)), |f| (f.tile, f.size)),
            Taken::Decoration(i) => self.decorations.get(i).map_or(((0, 0), (1, 1)), |d| {
                let size = kit.decoration(&d.kind).map_or((1, 1), |part| turned(part.footprint, d.turn));
                ((d.tile[0], d.tile[1]), size)
            }),
        }
    }

    /// The middle of the `size` tiles from tile `tile` (from the corner), world units on the
    /// ground.
    pub fn at(&self, tile: (u16, u16), size: (u16, u16)) -> V3 {
        let t = TILE_UNITS;
        [
            (self.origin.0 + tile.0 as f32 + size.0 as f32 / 2.0) * t,
            0.0,
            (self.origin.1 + tile.1 as f32 + size.1 as f32 / 2.0) * t,
        ]
    }

    /// The place's model: the grass top, the earth sides, and every fixed thing and decoration,
    /// each part's pictures once and its triangles merged by material (few draw calls).
    pub fn model(&self, kit: &Kit) -> Model {
        let mut b = Builder::default();
        b.add_own("grass", kit.grass.clone(), self.top());
        let [rim, cliff] = self.sides();
        b.add_own("rim", kit.rim.clone(), rim);
        b.add_own("cliff", kit.cliff.clone(), cliff);
        for f in &self.fixed {
            if let Some(part) = kit.building(&f.part) {
                b.add_part(&f.part, part, self.at(f.tile, f.size), 0);
            }
        }
        for d in &self.decorations {
            if let Some(part) = kit.decoration(&d.kind) {
                let size = turned(part.footprint, d.turn);
                b.add_part(
                    &format!("decoration {}", d.kind),
                    part,
                    self.at((d.tile[0], d.tile[1]), size),
                    d.turn,
                );
            }
        }
        b.model
    }

    /// The grass: one quad, its picture repeating once a tile (the grid's lines are in it).
    fn top(&self) -> Mesh {
        let t = TILE_UNITS;
        let (x0, z0) = (self.origin.0 * t, self.origin.1 * t);
        let (w, d) = (self.size.0 as f32, self.size.1 as f32);
        let (x1, z1) = (x0 + w * t, z0 + d * t);
        Mesh {
            positions: vec![[x0, 0.0, z1], [x1, 0.0, z1], [x1, 0.0, z0], [x0, 0.0, z0]],
            normals: vec![[0.0, 1.0, 0.0]; 4],
            uvs: vec![[0.0, d], [w, d], [w, 0.0], [0.0, 0.0]],
            colors: vec![[GRASS_SHADE, GRASS_SHADE, GRASS_SHADE, 1.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: 0,
        }
    }

    /// The four sides: the rim's band along the top, then the earth below it; each side shaded
    /// by which way it faces ([`SIDE_SHADE`]).
    fn sides(&self) -> [Mesh; 2] {
        let t = TILE_UNITS;
        let (x0, z0) = (self.origin.0 * t, self.origin.1 * t);
        let (x1, z1) = (x0 + self.size.0 as f32 * t, z0 + self.size.1 as f32 * t);
        // (from, to, outward normal, shade): south, east, north, west, each run left to right
        // as seen from outside
        let walls: [(V3, V3, V3, f32); 4] = [
            ([x0, 0.0, z1], [x1, 0.0, z1], [0.0, 0.0, 1.0], SIDE_SHADE[0]),
            ([x1, 0.0, z1], [x1, 0.0, z0], [1.0, 0.0, 0.0], SIDE_SHADE[1]),
            ([x1, 0.0, z0], [x0, 0.0, z0], [0.0, 0.0, -1.0], SIDE_SHADE[2]),
            ([x0, 0.0, z0], [x0, 0.0, z1], [-1.0, 0.0, 0.0], SIDE_SHADE[2]),
        ];
        let band = |top: f32, bottom: f32, v_per_unit: f32| {
            let mut m = Mesh::default();
            for (a, b, n, shade) in walls {
                let len = ((b[0] - a[0]).abs() + (b[2] - a[2]).abs()) / t;
                let base = m.positions.len() as u32;
                let v1 = (top - bottom) * v_per_unit;
                for (p, uv) in [
                    ([a[0], bottom, a[2]], [0.0, v1]),
                    ([b[0], bottom, b[2]], [len, v1]),
                    ([b[0], top, b[2]], [len, 0.0]),
                    ([a[0], top, a[2]], [0.0, 0.0]),
                ] {
                    m.positions.push(p);
                    m.normals.push(n);
                    m.uvs.push(uv);
                    m.colors.push([shade, shade, shade, 1.0]);
                }
                m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
            m
        };
        [band(0.0, -RIM_BAND, 1.0 / RIM_BAND), band(-RIM_BAND, -SIDE_DEPTH, 1.0 / (2.0 * t))]
    }
}

/// A place's model being put together: each picture and material once, the triangles of one
/// material in one mesh.
#[derive(Default)]
struct Builder {
    model: Model,
    /// A part's (or own mesh's) name → where its materials start.
    materials: HashMap<String, usize>,
}

impl Builder {
    /// Adds one of our own meshes (its material 0) with its picture.
    fn add_own(&mut self, name: &str, pic: Texture, mesh: Mesh) {
        let part = Model {
            materials: vec![Material { name: name.into(), texture: Some(0), ..Default::default() }],
            textures: vec![pic],
            meshes: vec![mesh],
        };
        self.add_model(name, &part, [0.0; 3], 0);
    }

    /// Adds `part` standing at `at` (world units), turned `turn` quarter turns.
    fn add_part(&mut self, name: &str, part: &Part, at: V3, turn: u8) {
        self.add_model(name, &part.model, at, turn);
    }

    fn add_model(&mut self, name: &str, part: &Model, at: V3, turn: u8) {
        let first = match self.materials.get(name) {
            Some(&f) => f,
            None => {
                let (moff, toff) = (self.model.materials.len(), self.model.textures.len());
                self.model.textures.extend(part.textures.iter().cloned());
                self.model.materials.extend(part.materials.iter().map(|m| {
                    let mut m = m.clone();
                    m.texture = m.texture.map(|t| t + toff);
                    m
                }));
                self.materials.insert(name.to_string(), moff);
                moff
            }
        };
        // a quarter turn counter-clockwise from above, +z south (as a map's buildings)
        let (s, c) = (turn as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
        for mesh in &part.meshes {
            let material = first + mesh.material;
            // the material's one mesh, made the first time
            let k = match self.model.meshes.iter().position(|m| m.material == material) {
                Some(k) => k,
                None => {
                    self.model.meshes.push(Mesh { material, ..Default::default() });
                    self.model.meshes.len() - 1
                }
            };
            let out = &mut self.model.meshes[k];
            let base = out.positions.len() as u32;
            for (i, p) in mesh.positions.iter().enumerate() {
                out.positions.push([at[0] + c * p[0] + s * p[2], at[1] + p[1], at[2] - s * p[0] + c * p[2]]);
                let nv = mesh.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
                out.normals.push([c * nv[0] + s * nv[2], nv[1], -s * nv[0] + c * nv[2]]);
                out.uvs.push(mesh.uvs.get(i).copied().unwrap_or([0.0; 2]));
                out.colors.push(mesh.colors.get(i).copied().unwrap_or([1.0; 4]));
            }
            out.indices.extend(mesh.indices.iter().map(|&i| base + i));
        }
    }
}

/// A made-up picture: `f(x, y)` gives each pixel's RGBA.
pub fn picture(name: &str, w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> Texture {
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            rgba.extend_from_slice(&f(x, y));
        }
    }
    Texture { name: name.into(), width: w, height: h, rgba }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::layout::{PlaceKind, Resident};

    fn meadow(n: u32) -> PlaceLayout {
        PlaceLayout {
            kind: PlaceKind::Meadow,
            capacity: 16,
            members: (1..=n).map(|id| Resident { id, species: 25, form: 0 }).collect(),
            decorations: Vec::new(),
        }
    }

    fn stations() -> Vec<StationLayout> {
        StationKind::ALL.into_iter().map(|kind| StationLayout { kind, crop: None, stat: None }).collect()
    }

    #[test]
    fn the_fixed_things_stand_on_whole_tiles_at_the_back() {
        let kit = Kit::stand_ins();
        let p = Place::new(0, &meadow(16), &stations(), &kit).unwrap();
        let names: Vec<&str> = p.fixed.iter().filter(|f| f.part != "tree").map(|f| f.part.as_str()).collect();
        assert_eq!(names, ["house", "farm", "mine", "bench", "machine", "well"]);
        for f in p.fixed.iter().filter(|f| f.part != "tree") {
            assert!(f.tile.1 + f.size.1 <= p.strip, "{f:?} in the back rows");
            assert_eq!(f.size, kit.building(&f.part).unwrap().footprint);
        }
        // the stations carry their numbers and signs
        let machine = p.fixed.iter().find(|f| f.part == "machine").unwrap();
        assert_eq!((machine.station, machine.label.as_deref()), (Some(3), Some("MACHINE")));
        // nothing overlaps: every fixed thing's tiles are its own
        for (i, f) in p.fixed.iter().enumerate() {
            for z in f.tile.1..f.tile.1 + f.size.1 {
                for x in f.tile.0..f.tile.0 + f.size.0 {
                    assert_eq!(p.taken(x, z), Some(Taken::Fixed(i)));
                }
            }
        }
        assert!(p.fixed.iter().any(|f| f.part == "tree"), "trees round the edge");
    }

    #[test]
    fn sixteen_stand_apart_on_free_tiles_all_over() {
        let kit = Kit::stand_ins();
        let mut l = meadow(16);
        l.decorations = vec![Decoration { kind: "lamp".into(), tile: [10, 14], turn: 0 }];
        let p = Place::new(0, &l, &stations(), &kit).unwrap();
        assert_eq!(p.spots.len(), 16);
        for (i, &(x, z)) in p.spots.iter().enumerate() {
            assert!(p.contains(x, z), "spot {i} off the ground");
            assert_eq!(p.taken(x as u16, z as u16), None, "spot {i} on a taken tile");
            for &(x2, z2) in &p.spots[i + 1..] {
                let d = ((x - x2).powi(2) + (z - z2).powi(2)).sqrt();
                assert!(d > 2.5, "spots too close: {d}");
            }
        }
        // spread out: some at the back half (among the buildings), some at the front
        let half = p.size.1 as f32 / 2.0;
        assert!(p.spots.iter().any(|s| s.1 < half) && p.spots.iter().any(|s| s.1 > half));
        assert!(p.spots.iter().any(|s| s.0 < 7.0) && p.spots.iter().any(|s| s.0 > 15.0));
    }

    #[test]
    fn decorations_are_checked_and_take_their_tiles() {
        let kit = Kit::stand_ins();
        let with = |ds: Vec<Decoration>| {
            let mut l = meadow(4);
            l.decorations = ds;
            Place::new(0, &l, &stations(), &kit)
        };
        let d = |kind: &str, x: u16, z: u16| Decoration { kind: kind.into(), tile: [x, z], turn: 1 };
        let p = with(vec![d("fence", 5, 12), d("fence", 6, 12), d("path", 5, 13)]).unwrap();
        assert_eq!(p.taken(6, 12), Some(Taken::Decoration(1)));
        assert_eq!(p.decorations.len(), 3);
        // an unknown kind, a tile off the place, on the house, or on another decoration
        let e = with(vec![d("statue", 5, 12)]).unwrap_err();
        assert!(e.contains("no such kind"), "{e}");
        assert!(with(vec![d("lamp", PLACE_W, 3)]).is_err());
        let e = with(vec![d("lamp", 1, 1)]).unwrap_err();
        assert!(e.contains("is on the house"), "{e}");
        let e = with(vec![d("lamp", 5, 12), d("path", 5, 12)]).unwrap_err();
        assert!(e.contains("is on the lamp"), "{e}");
    }

    #[test]
    fn the_model_merges_each_material_once() {
        let kit = Kit::stand_ins();
        let mut l = meadow(4);
        l.decorations =
            (3..13).map(|x| Decoration { kind: "fence".into(), tile: [x, 15], turn: 0 }).collect();
        let p = Place::new(0, &l, &stations(), &kit).unwrap();
        let m = p.model(&kit);
        // ten fences: one fence material, one mesh
        let fences: Vec<usize> =
            m.materials.iter().enumerate().filter(|(_, x)| x.name == "fence").map(|(i, _)| i).collect();
        assert_eq!(fences.len(), 1);
        assert_eq!(m.meshes.iter().filter(|x| x.material == fences[0]).count(), 1);
        let mut seen = std::collections::BTreeSet::new();
        assert!(m.meshes.iter().all(|x| seen.insert(x.material)), "one mesh a material");
        // a second place: no fixed things but trees, Pokémon on its whole floor
        let q = Place::new(1, &meadow(16), &stations(), &kit).unwrap();
        assert!(q.fixed.iter().all(|f| f.part == "tree") && q.origin.0 == (PLACE_W + PLACE_GAP) as f32);
        assert!(q.spots.iter().any(|&(_, z)| z < 6.0));
    }

    #[test]
    fn a_bigger_place_is_deeper() {
        assert_eq!(Place::depth(16), PLACE_D);
        assert_eq!(Place::depth(17), PLACE_D + 4);
        assert_eq!(Place::depth(32), PLACE_D + 8);
        let mut big = meadow(40);
        big.capacity = 40;
        let p = Place::new(1, &big, &[], &Kit::stand_ins()).unwrap();
        assert_eq!(p.spots.len(), 40);
        assert!(p.spots.iter().all(|&(x, z)| p.contains(x, z)));
    }
}
