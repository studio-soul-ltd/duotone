//! One place of the island as geometry: an **area** of the land (docs/POCKET_DIMENSION.md "Plan:
//! piece 4c-1": one land, each Place an area of it), its fixed things on whole tiles (in the
//! first place: the house, the stations, the well), the decorations the player placed, what
//! still covers its tiles (the land's obstacles: crate::island::land), and the spots its Pokémon
//! stand on. The pictures and models are the game's, from the [`Kit`].
//!
//! **Where things are.** Positions are in tiles (16 world units, flyview's `TILE_UNITS`), the
//! whole island in one frame: a place's corner and size are its area's on the land. The ground
//! is level (y = 0): the tile grid reads as a board. A decoration's tile and a fixed thing's tile
//! count from the place's north-west corner.
//!
//! **The first place's back rows** hold the fixed things, left to right, row by row: the house,
//! the stations in the island's order, the well. **Buildings never move** (Q1): their spots are
//! ours. The Pokémon stand in front of them, only on cleared ground.

use duo_pocket::Obstacle;

use super::kit::{Kit, Part};
use super::land::Land;
use super::layout::{Decoration, PlaceLayout, StationKind, StationLayout};
use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::vec3::{add, V3};
use dsmodel::math::Mat4;
use std::collections::HashMap;

/// How deep the plate's earth sides go, world units.
pub const SIDE_DEPTH: f32 = 56.0;
/// The band of grass and earth along the top of the sides, world units.
pub const RIM_BAND: f32 = 10.0;
/// Free tiles between two fixed things, and between them and the plate's edge.
pub const THING_GAP: u16 = 1;
/// How far apart the Pokémon stand when the floor has room, tiles.
pub const APART: f32 = 3.5;
/// A remembered spot's units in one tile (`duo-pocket`'s `Spot::PER_TILE`).
pub const SPOT_PER_TILE: f32 = 16.0;
/// The nearest two Pokémon may stand, tiles: a drop closer to another is nudged away
/// ([`Place::free_spot`]). About a picture's half width, so two never stand on each other.
pub const SPOT_APART: f32 = 1.25;
/// How near the plate's edge a Pokémon may stand, tiles: off the outer ring of tiles, where the
/// trees and the edge are (as the automatic spots).
pub const STAND_EDGE: f32 = 2.25;
/// The steps a search for free ground takes, tiles.
const SEARCH_STEP: f32 = 0.25;
/// How the grass is shaded (the game's grass is bright for its low camera; from above, a
/// little darker reads as teaser B's lawn and lets the Pokémon stand out).
pub const GRASS_SHADE: f32 = 0.84;
/// The tile rows the first place keeps for its Pokémon in front of its fixed things.
pub const FLOOR_MIN: u16 = 9;
/// How the sides are shaded: the south face (toward the camera's left), the east face (its
/// right), the others (never seen).
pub const SIDE_SHADE: [f32; 3] = [0.78, 0.6, 0.5];

/// A fixed thing: a building or a station.
#[derive(Clone, Debug, PartialEq)]
pub struct Fixed {
    /// Its part in the kit (`house`, `farm`, …).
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
    /// What still covers the land there (the land's: crate::island::land).
    Obstacle(Obstacle),
    /// A machine stands there (its id: piece 4c-2).
    Machine(u16),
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
    /// Its fixed things: the buildings and stations (the first place).
    pub fixed: Vec<Fixed>,
    /// Its decorations, as the layout gives them (checked).
    pub decorations: Vec<Decoration>,
    /// The tile rows the fixed things take at the back (0: none).
    pub strip: u16,
    /// The rows kept from machines (the first place; 0: none): those the fixed things take now,
    /// or with every station to come ([`Place::keep_for`]), so no machine stands where a
    /// station will go (review S6).
    pub kept: u16,
    /// What couldn't be laid (a decoration on something or off the place; the stations to come
    /// when they wouldn't all fit): left out and said, never the whole island refused (review S6).
    pub set_aside: Vec<String>,
    /// Where its Pokémon stand, one per member in the layout's order.
    pub stands: Vec<Stand>,
    /// What stands on each tile, row by row.
    taken: Vec<Option<Taken>>,
}

/// Where a Pokémon stands on its place (piece 4b-4, ADR 0004).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    /// The point, tiles (world): always on the remembered spots' 1/[`SPOT_PER_TILE`] grid, so
    /// remembering it changes nothing.
    pub at: (f32, f32),
    /// True when the island chose it (the layout gave the member no spot): the app remembers it.
    pub auto: bool,
}

/// The Pokémon standing on a place, kept by tile, so "is one too near?" looks only at the
/// tiles round a point, not at everyone ([`Place::standable`]: a place may hold hundreds).
pub struct Crowd {
    origin: (f32, f32),
    size: (u16, u16),
    /// The points standing on each tile, row by row.
    cells: Vec<Vec<(f32, f32)>>,
}

impl Crowd {
    /// Nobody standing on `place` yet.
    pub fn new(place: &Place) -> Crowd {
        Crowd { origin: place.origin, size: place.size, cells: vec![Vec::new(); place.taken.len()] }
    }

    /// The tile (column, row) under a point, kept on the place.
    fn cell(&self, (x, z): (f32, f32)) -> (i32, i32) {
        let to = |a: f32, o: f32, n: u16| ((a - o).floor() as i32).clamp(0, i32::from(n) - 1);
        (to(x, self.origin.0, self.size.0), to(z, self.origin.1, self.size.1))
    }

    /// One more Pokémon standing at `at`.
    pub fn add(&mut self, at: (f32, f32)) {
        let (i, j) = self.cell(at);
        self.cells[j as usize * self.size.0 as usize + i as usize].push(at);
    }

    /// True when one stands closer than [`SPOT_APART`] to `at`.
    pub fn near(&self, at: (f32, f32)) -> bool {
        let (ci, cj) = self.cell(at);
        let reach = SPOT_APART.ceil() as i32;
        let (w, h) = (i32::from(self.size.0), i32::from(self.size.1));
        ((cj - reach).max(0)..=(cj + reach).min(h - 1)).any(|j| {
            ((ci - reach).max(0)..=(ci + reach).min(w - 1))
                .any(|i| self.cells[(j * w + i) as usize].iter().any(|o| dist(*o, at) < SPOT_APART))
        })
    }
}

/// `turn` quarter turns counter-clockwise from above, +z south (as a map's buildings): how a
/// part is turned on the island, its still triangles ([`Builder::add_model`]) and its moving
/// pieces (`super::animated`) alike, so the two can't disagree.
pub fn quarter_turn(turn: u8) -> Mat4 {
    Mat4::axis(1, f32::from(turn % 4) * 90.0)
}

/// A small, repeatable hash of a number to 0..1 (jitter, phases).
pub fn hash01(n: u32, salt: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ salt.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

/// The distance between two points on the ground, tiles.
pub fn dist(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

/// An automatic spot: tile (x, z) (world)'s middle, nudged a little off it by the member's id (so
/// a crowd doesn't stand on a grid).
fn jitter(id: u32, x: u16, z: u16) -> (f32, f32) {
    let jx = (hash01(id, 1) - 0.5) * 0.4;
    let jz = (hash01(id, 2) - 0.5) * 0.4;
    (x as f32 + 0.5 + jx, z as f32 + 0.5 + jz)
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
    /// Lays out place `index` of `layout` on its area of `land` with the kit's parts
    /// (`stations` go in place 0). Refuses a place the land has no area for, the first place's
    /// fixed things not fitting, and a decoration of a kind the kit lacks, off the place, or on a
    /// tile already taken (an obstacle's too: decorations go on cleared ground).
    pub fn new(
        index: usize,
        layout: &PlaceLayout,
        stations: &[StationLayout],
        kit: &Kit,
        land: &Land,
    ) -> Result<Place, String> {
        let area =
            land.plan().areas().get(index).ok_or(format!("the land has no area for place {index}"))?.rect;
        let size = area.size;
        let origin = (f32::from(area.at.0), f32::from(area.at.1));
        let mut place = Place {
            index,
            origin,
            size,
            fixed: Vec::new(),
            decorations: Vec::new(),
            strip: 0,
            kept: 0,
            set_aside: Vec::new(),
            stands: Vec::new(),
            taken: vec![None; size.0 as usize * size.1 as usize],
        };
        for z in 0..size.1 {
            for x in 0..size.0 {
                let tile = (area.at.0 + x, area.at.1 + z);
                if let Some(o) = land.obstacle_at(tile) {
                    place.take((x, z), (1, 1), Taken::Obstacle(o));
                } else if let Some(m) = land.machine_at(tile) {
                    place.take((x, z), (1, 1), Taken::Machine(m));
                }
            }
        }
        if index == 0 {
            place.lay_fixed(stations, kit)?;
        }
        for d in &layout.decorations {
            if let Err(why) = place.lay_decoration(d, kit) {
                place.set_aside.push(why);
            }
        }
        place.stands = place.stand(layout);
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
        let (things, strip) = self.pack(stations, kit)?;
        for thing in things {
            let (tile, size) = (thing.tile, thing.size);
            let i = self.fixed.len();
            self.fixed.push(thing);
            self.take(tile, size, Taken::Fixed(i));
        }
        self.strip = strip;
        self.kept = strip;
        Ok(())
    }

    /// Keeps from machines the rows the fixed things would take with `every` station built (the
    /// first place; review S6): a station built later never lands on a machine. When they
    /// wouldn't all fit, what is laid now is kept and no more (review R5: never the island refused).
    pub fn keep_for(&mut self, every: &[StationKind], kit: &Kit) {
        let stations: Vec<StationLayout> =
            every.iter().map(|&kind| StationLayout { kind, crop: None, stat: None }).collect();
        match self.pack(&stations, kit) {
            Ok((_, rows)) => self.kept = self.kept.max(rows),
            // (said, for the log: re-review R2-3)
            Err(why) => self
                .set_aside
                .push(format!("the stations to come don't all fit ({why}): only those laid are kept")),
        }
    }

    /// Where the house, `stations` and the well go (left to right in rows from the back-left
    /// corner, [`THING_GAP`] apart), and the rows they take.
    fn pack(&self, stations: &[StationLayout], kit: &Kit) -> Result<(Vec<Fixed>, u16), String> {
        let mut things: Vec<(String, Option<(usize, &StationLayout)>)> = vec![("house".into(), None)];
        things.extend(stations.iter().enumerate().map(|(i, s)| (s.kind.name().to_string(), Some((i, s)))));
        things.push(("well".into(), None));
        let (mut x, mut z, mut row) = (THING_GAP, THING_GAP, 0u16);
        let mut out = Vec::new();
        for (name, station) in things {
            let part = kit.building(&name).ok_or(format!("the kit has no {name}"))?;
            let (w, d) = part.footprint;
            if x + w + THING_GAP > self.size.0 {
                (x, z, row) = (THING_GAP, z + row + THING_GAP, 0);
            }
            if x + w + THING_GAP > self.size.0 || z + d + FLOOR_MIN > self.size.1 {
                return Err(format!("the {name} doesn't fit the first place"));
            }
            out.push(Fixed {
                part: name,
                station: station.map(|(i, _)| i),
                kind: station.map(|(_, s)| s.kind),
                label: station.map(|(_, s)| s.label()),
                tile: (x, z),
                size: (w, d),
                high: part.high,
            });
            x += w + THING_GAP;
            row = row.max(d);
        }
        Ok((out, z + row))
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
                Some(Taken::Obstacle(o)) => format!("is under a {}", o.key()),
                Some(Taken::Machine(m)) => format!("is on machine {m}"),
                None => "is off the place or over something".into(),
            };
            return Err(format!("{} {what}", at(d)));
        }
        self.take(tile, size, Taken::Decoration(self.decorations.len()));
        self.decorations.push(d.clone());
        Ok(())
    }

    /// Where each member stands (piece 4b-4, ADR 0004). First every remembered spot a Pokémon
    /// may still stand on ([`Place::standable`], in the layout's order), as it is. Then, each on
    /// the nearest free ground ([`Place::free_spot`]): the remembered ones something now covers
    /// (or another's), and the others from the next automatic spot ([`Place::lay_spots`]).
    /// Every point is one [`Place::stand`] would keep if it were remembered: building the same
    /// layout with every spot remembered stands everyone where they stood. Once the floor is
    /// full (an old PC moved across, over the place's room), the rest stand at their own point,
    /// without a search each.
    fn stand(&self, layout: &PlaceLayout) -> Vec<Stand> {
        let mut crowd = Crowd::new(self);
        let mut at: Vec<Option<Stand>> = vec![None; layout.members.len()];
        let mut later = Vec::new();
        for (i, m) in layout.members.iter().enumerate() {
            match m.spot.map(|s| self.world_of(s)) {
                Some(p) if self.standable(p, &crowd) => {
                    at[i] = Some(Stand { at: p, auto: false });
                    crowd.add(p);
                }
                _ => later.push(i),
            }
        }
        let mut tiles = self.lay_spots(layout).into_iter();
        let mut full = false;
        for i in later {
            let m = &layout.members[i];
            let want = match m.spot {
                Some(s) => self.world_of(s),
                None => tiles.next().map_or_else(|| self.middle(), |(x, z)| jitter(m.id, x, z)),
            };
            let found = if full { None } else { self.free_spot(want, &crowd) };
            full |= found.is_none();
            let p = found.unwrap_or_else(|| self.on_plate(want));
            at[i] = Some(Stand { at: p, auto: m.spot.is_none() });
            crowd.add(p);
        }
        // Rust note: `flatten` keeps what is inside each `Some` (every member has one by now).
        at.into_iter().flatten().collect()
    }

    /// True when a Pokémon may stand at (x, z) tiles (world): on the plate off its outer ring
    /// ([`STAND_EDGE`]), on a tile nothing stands on, at least [`SPOT_APART`] from the `crowd`.
    pub fn standable(&self, (x, z): (f32, f32), crowd: &Crowd) -> bool {
        let (lx, lz) = (x - self.origin.0, z - self.origin.1);
        let inside = |a: f32, n: u16| (STAND_EDGE..=n as f32 - STAND_EDGE).contains(&a);
        inside(lx, self.size.0)
            && inside(lz, self.size.1)
            && self.taken(lx as u16, lz as u16).is_none()
            && !crowd.near((x, z))
    }

    /// `want` (tiles, world) kept off the plate's outer ring and put on the remembered spots'
    /// grid (where a Pokémon stands is always a point a spot can say exactly).
    pub fn on_plate(&self, want: (f32, f32)) -> (f32, f32) {
        let (ox, oz) = self.origin;
        let kept = (
            want.0.clamp(ox + STAND_EDGE, ox + self.size.0 as f32 - STAND_EDGE),
            want.1.clamp(oz + STAND_EDGE, oz + self.size.1 as f32 - STAND_EDGE),
        );
        self.world_of(self.spot_of(kept))
    }

    /// The nearest point to `want` (tiles, world) where a Pokémon may stand ([`Place::standable`])
    /// with the `crowd` standing where they are: `want` itself (on the plate, on the spots' grid)
    /// when it may, else the nearest on a grid of [`SEARCH_STEP`] round it, ring by ring until no
    /// nearer one can be left. `None`: no free ground left on the place. Each check looks at a
    /// few tiles only (the [`Crowd`]), so a whole place's search stays quick.
    pub fn free_spot(&self, want: (f32, f32), crowd: &Crowd) -> Option<(f32, f32)> {
        let start = self.on_plate(want);
        if self.standable(start, crowd) {
            return Some(start);
        }
        // (SEARCH_STEP is a whole number of spot units: every point searched is on the grid)
        let rings = (self.size.0.max(self.size.1) as f32 / SEARCH_STEP).ceil() as i32;
        let mut best: Option<((f32, f32), f32)> = None;
        for k in 1..=rings {
            let r = k as f32 * SEARCH_STEP;
            // a ring's nearest point is r away: past the best found, no ring holds a nearer one
            if best.is_some_and(|(_, d)| r > d) {
                break;
            }
            for j in -k..=k {
                for (dx, dz) in [(j, -k), (j, k), (-k, j), (k, j)] {
                    let p = (start.0 + dx as f32 * SEARCH_STEP, start.1 + dz as f32 * SEARCH_STEP);
                    let d = dist(p, want);
                    if best.is_none_or(|(_, bd)| d < bd) && self.standable(p, crowd) {
                        best = Some((p, d));
                    }
                }
            }
        }
        best.map(|(p, _)| p)
    }

    /// Tiles for the place's capacity spread over its whole free floor (between the fixed
    /// things too: a Pokémon may stand by its station): free tiles with nothing next to them
    /// first, picked in an order shuffled by the place's number, each at least [`APART`] tiles from the ones before
    /// (closer, half a tile at a time, only when the floor is too full for that). The automatic
    /// spots, in the order they are handed out ([`Place::stand`] nudges each a little off its
    /// tile's middle by its member's id: [`jitter`]); the last again when there are more
    /// members than tiles.
    fn lay_spots(&self, layout: &PlaceLayout) -> Vec<(u16, u16)> {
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
        // more members than free tiles (an old box moved across): they share the last
        let last = picked.last().copied().unwrap_or((self.size.0 / 2, self.size.1 / 2));
        picked.resize(n.max(picked.len()), last);
        picked.into_iter().map(|(x, z)| (ox as u16 + x, oz as u16 + z)).collect()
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

    /// A point (tiles, world) as a remembered spot says it: 1/[`SPOT_PER_TILE`] tiles from the
    /// place's north-west corner (kept on the place).
    pub fn spot_of(&self, (x, z): (f32, f32)) -> [u16; 2] {
        let to = |a: f32, o: f32, n: u16| ((a - o).clamp(0.0, n as f32) * SPOT_PER_TILE).round() as u16;
        [to(x, self.origin.0, self.size.0), to(z, self.origin.1, self.size.1)]
    }

    /// A remembered spot's point, tiles (world).
    pub fn world_of(&self, [x, z]: [u16; 2]) -> (f32, f32) {
        (self.origin.0 + f32::from(x) / SPOT_PER_TILE, self.origin.1 + f32::from(z) / SPOT_PER_TILE)
    }

    /// The place's middle, tiles (world).
    pub fn middle(&self) -> (f32, f32) {
        (self.origin.0 + self.size.0 as f32 / 2.0, self.origin.1 + self.size.1 as f32 / 2.0)
    }

    /// A fixed thing's or decoration's north-west tile and its tiles across and deep (`None`:
    /// an obstacle, which is one tile of the land wherever it is taken, or one not here).
    pub fn footprint(&self, what: Taken, kit: &Kit) -> Option<((u16, u16), (u16, u16))> {
        match what {
            Taken::Fixed(i) => self.fixed.get(i).map(|f| (f.tile, f.size)),
            Taken::Decoration(i) => self.decorations.get(i).map(|d| {
                let size = kit.decoration(&d.kind).map_or((1, 1), |part| turned(part.footprint, d.turn));
                ((d.tile[0], d.tile[1]), size)
            }),
            Taken::Obstacle(_) | Taken::Machine(_) => None,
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
}

/// A model being put together (a place's, the land's): each picture and material once, the
/// triangles of one material in one mesh.
#[derive(Default)]
pub(super) struct Builder {
    pub(super) model: Model,
    /// A part's (or own mesh's) name → where its materials start.
    materials: HashMap<String, usize>,
}

impl Builder {
    /// Adds one of our own meshes (its material 0) with its picture.
    pub(super) fn add_own(&mut self, name: &str, pic: Texture, mesh: Mesh) {
        let part = Model {
            materials: vec![Material { name: name.into(), texture: Some(0), ..Default::default() }],
            textures: vec![pic],
            meshes: vec![mesh],
        };
        self.add_model(name, &part, [0.0; 3], 0);
    }

    /// Adds `part` standing at `at` (world units), turned `turn` quarter turns.
    pub(super) fn add_part(&mut self, name: &str, part: &Part, at: V3, turn: u8) {
        self.add_model(name, &part.model, at, turn);
    }

    /// Adds `part` (a model) standing at `at` (world units), turned `turn` quarter turns.
    pub(super) fn add_model(&mut self, name: &str, part: &Model, at: V3, turn: u8) {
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
        let turned = quarter_turn(turn);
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
                out.positions.push(add(at, turned.point(*p)));
                // (a quarter turn has no move and no size: it turns a normal as it turns a
                // point, and keeps its length, so a model without normals keeps none)
                out.normals.push(turned.point(mesh.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0])));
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
    use duo_pocket::land::{Area, Rect};
    use duo_pocket::{LandPlan, LandShape};

    fn meadow(n: u32) -> PlaceLayout {
        PlaceLayout {
            kind: PlaceKind::Meadow,
            capacity: 16,
            members: (1..=n).map(|id| Resident { id, species: 25, form: 0, spot: None }).collect(),
            decorations: Vec::new(),
        }
    }

    /// An open land (nothing to clear) with two 22-tile areas 30 tiles apart, as the plates
    /// once stood.
    fn land() -> Land {
        let area = |x| Area {
            kind: duo_pocket::types::PlaceKind::Meadow,
            rect: Rect { at: (x, 0), size: (22, 22) },
        };
        let plan =
            LandPlan::new(LandShape { areas: vec![area(0), area(30)], ..LandShape::open((52, 22)) }).unwrap();
        Land::new(plan, None, &[])
    }

    fn stations() -> Vec<StationLayout> {
        StationKind::ALL.into_iter().map(|kind| StationLayout { kind, crop: None, stat: None }).collect()
    }

    #[test]
    fn the_fixed_things_stand_on_whole_tiles_at_the_back() {
        let kit = Kit::stand_ins();
        let p = Place::new(0, &meadow(16), &stations(), &kit, &land()).unwrap();
        let names: Vec<&str> = p.fixed.iter().map(|f| f.part.as_str()).collect();
        assert_eq!(names, ["house", "farm", "bench", "machine", "well"]);
        for f in &p.fixed {
            assert!(f.tile.1 + f.size.1 <= p.strip, "{f:?} in the back rows");
            assert_eq!(f.size, kit.building(&f.part).unwrap().footprint);
        }
        // the stations carry their numbers and signs
        let machine = p.fixed.iter().find(|f| f.part == "machine").unwrap();
        assert_eq!((machine.station, machine.label.as_deref()), (Some(2), Some("MACHINE")));
        // nothing overlaps: every fixed thing's tiles are its own
        for (i, f) in p.fixed.iter().enumerate() {
            for z in f.tile.1..f.tile.1 + f.size.1 {
                for x in f.tile.0..f.tile.0 + f.size.0 {
                    assert_eq!(p.taken(x, z), Some(Taken::Fixed(i)));
                }
            }
        }
    }

    #[test]
    fn sixteen_stand_apart_on_free_tiles_all_over() {
        let kit = Kit::stand_ins();
        let mut l = meadow(16);
        l.decorations = vec![Decoration { kind: "lamp".into(), tile: [10, 14], turn: 0 }];
        let p = Place::new(0, &l, &stations(), &kit, &land()).unwrap();
        let spots = ats(&p);
        assert_eq!(spots.len(), 16);
        for (i, &(x, z)) in spots.iter().enumerate() {
            assert!(p.contains(x, z), "spot {i} off the ground");
            assert_eq!(p.taken(x as u16, z as u16), None, "spot {i} on a taken tile");
            for &(x2, z2) in &spots[i + 1..] {
                let d = ((x - x2).powi(2) + (z - z2).powi(2)).sqrt();
                assert!(d > 2.5, "spots too close: {d}");
            }
        }
        // spread out: some at the back half (among the buildings), some at the front
        let half = p.size.1 as f32 / 2.0;
        assert!(spots.iter().any(|s| s.1 < half) && spots.iter().any(|s| s.1 > half));
        assert!(spots.iter().any(|s| s.0 < 7.0) && spots.iter().any(|s| s.0 > 15.0));
    }

    #[test]
    fn decorations_are_checked_and_take_their_tiles() {
        let kit = Kit::stand_ins();
        let with = |ds: Vec<Decoration>| {
            let mut l = meadow(4);
            l.decorations = ds;
            Place::new(0, &l, &stations(), &kit, &land())
        };
        let d = |kind: &str, x: u16, z: u16| Decoration { kind: kind.into(), tile: [x, z], turn: 1 };
        let p = with(vec![d("fence", 5, 12), d("fence", 6, 12), d("path", 5, 13)]).unwrap();
        assert_eq!(p.taken(6, 12), Some(Taken::Decoration(1)));
        assert_eq!(p.decorations.len(), 3);
        // an unknown kind, a tile off the place, on the house, or on another decoration: set
        // aside and said, the place laid without it (review S6)
        let aside = |ds: Vec<Decoration>| {
            let p = with(ds).unwrap();
            assert_eq!(p.set_aside.len(), 1, "{:?}", p.set_aside);
            p.set_aside[0].clone()
        };
        assert!(aside(vec![d("statue", 5, 12)]).contains("no such kind"));
        aside(vec![d("lamp", 22, 3)]);
        assert!(aside(vec![d("lamp", 1, 1)]).contains("is on the house"));
        assert!(aside(vec![d("lamp", 5, 12), d("path", 5, 12)]).contains("is on the lamp"));
    }

    #[test]
    fn the_model_merges_each_material_once() {
        let kit = Kit::stand_ins();
        let mut l = meadow(4);
        l.decorations =
            (3..13).map(|x| Decoration { kind: "fence".into(), tile: [x, 15], turn: 0 }).collect();
        let p = Place::new(0, &l, &stations(), &kit, &land()).unwrap();
        let m = p.model(&kit);
        // ten fences: one fence material, one mesh
        let fences: Vec<usize> =
            m.materials.iter().enumerate().filter(|(_, x)| x.name == "fence").map(|(i, _)| i).collect();
        assert_eq!(fences.len(), 1);
        assert_eq!(m.meshes.iter().filter(|x| x.material == fences[0]).count(), 1);
        let mut seen = std::collections::BTreeSet::new();
        assert!(m.meshes.iter().all(|x| seen.insert(x.material)), "one mesh a material");
        // a second place: no fixed things, its area's corner, Pokémon on its whole floor
        let q = Place::new(1, &meadow(16), &stations(), &kit, &land()).unwrap();
        assert!(q.fixed.is_empty() && q.origin.0 == 30.0);
        assert!(ats(&q).iter().any(|&(_, z)| z < 6.0));
    }

    #[test]
    fn a_place_is_its_area_and_a_place_without_one_is_refused() {
        let mut big = meadow(40);
        big.capacity = 40;
        let p = Place::new(1, &big, &[], &Kit::stand_ins(), &land()).unwrap();
        assert_eq!((p.origin, p.size), ((30.0, 0.0), (22, 22)));
        assert_eq!(p.stands.len(), 40);
        assert!(ats(&p).iter().all(|&(x, z)| p.contains(x, z)));
        let e = Place::new(2, &meadow(1), &[], &Kit::stand_ins(), &land()).unwrap_err();
        assert!(e.contains("no area for place 2"), "{e}");
    }

    #[test]
    fn what_covers_the_land_takes_its_tiles_and_nobody_stands_there() {
        let kit = Kit::stand_ins();
        // the second area covered with trees but its middle row cleared, and one rock left there
        let area = |x| Area {
            kind: duo_pocket::types::PlaceKind::Meadow,
            rect: Rect { at: (x, 0), size: (22, 22) },
        };
        let mut edits = std::collections::BTreeMap::new();
        edits.insert((40, 11), Some(Obstacle::Rock));
        let plan = LandPlan::new(LandShape {
            areas: vec![area(0), area(30)],
            start: vec![Rect { at: (0, 0), size: (22, 22) }],
            density: vec![(Obstacle::Tree, 1000)],
            edits,
            ..LandShape::open((52, 22))
        })
        .unwrap();
        let cleared: Vec<[u16; 2]> = (30..52).filter(|&x| x != 40).map(|x| [x, 11]).collect();
        let land = Land::new(plan, None, &cleared);
        let p = Place::new(1, &meadow(6), &[], &kit, &land).unwrap();
        assert_eq!(p.taken(0, 0), Some(Taken::Obstacle(Obstacle::Tree)));
        assert_eq!(p.taken(10, 11), Some(Taken::Obstacle(Obstacle::Rock)), "an edit stays until cleared");
        assert_eq!(p.taken(3, 11), None);
        for (i, &(x, z)) in ats(&p).iter().enumerate() {
            assert_eq!(p.taken(x as u16, z as u16), None, "member {i} stands on cleared ground");
        }
        // a decoration under a tree is set aside
        let mut l = meadow(0);
        l.decorations = vec![Decoration { kind: "lamp".into(), tile: [5, 5], turn: 0 }];
        let p = Place::new(1, &l, &[], &kit, &land).unwrap();
        assert!(p.decorations.is_empty() && p.set_aside[0].contains("under a tree"), "{:?}", p.set_aside);
    }

    /// Spot units for (x, z) tiles from the place's corner.
    fn sp(x: f32, z: f32) -> [u16; 2] {
        [(x * SPOT_PER_TILE) as u16, (z * SPOT_PER_TILE) as u16]
    }

    /// Where the place's Pokémon stand, in the layout's order.
    fn ats(p: &Place) -> Vec<(f32, f32)> {
        p.stands.iter().map(|s| s.at).collect()
    }

    /// A crowd of Pokémon standing at `at` on `p`.
    fn crowd(p: &Place, at: &[(f32, f32)]) -> Crowd {
        let mut c = Crowd::new(p);
        for &a in at {
            c.add(a);
        }
        c
    }

    /// The layout again with every Pokémon's spot remembered where it stands.
    fn remembered(p: &Place, l: &PlaceLayout) -> PlaceLayout {
        let mut again = l.clone();
        for (m, s) in again.members.iter_mut().zip(&p.stands) {
            m.spot = Some(p.spot_of(s.at));
        }
        again
    }

    #[test]
    fn a_remembered_spot_is_stood_on_and_the_others_keep_clear_of_it() {
        let kit = Kit::stand_ins();
        let mut l = meadow(16);
        l.members[3].spot = Some(sp(11.5, 17.25));
        let p = Place::new(0, &l, &stations(), &kit, &land()).unwrap();
        let spots = ats(&p);
        assert_eq!(spots[3], (11.5, 17.25));
        assert_eq!(p.stands.iter().filter(|s| !s.auto).count(), 1);
        assert!(!p.stands[3].auto && p.stands[0].auto);
        for (i, s) in spots.iter().enumerate().filter(|(i, _)| *i != 3) {
            assert!(dist(*s, spots[3]) >= SPOT_APART, "{i} stands on the remembered one");
        }
        assert_eq!(p.spot_of(spots[3]), sp(11.5, 17.25), "spot units and back");
    }

    #[test]
    fn nobody_remembered_stands_as_before() {
        let kit = Kit::stand_ins();
        let p = Place::new(0, &meadow(16), &stations(), &kit, &land()).unwrap();
        let tiles = p.lay_spots(&meadow(16));
        for (i, s) in p.stands.iter().enumerate() {
            let at = p.on_plate(jitter(i as u32 + 1, tiles[i].0, tiles[i].1));
            assert_eq!(s.at, at, "member {i}: its automatic spot (on the spots' grid)");
        }
        assert!(p.stands.iter().all(|s| s.auto));
    }

    #[test]
    fn a_covered_or_shared_spot_is_moved_to_the_nearest_free_ground() {
        let kit = Kit::stand_ins();
        let mut l = meadow(3);
        // a lamp on the first one's spot; the next two remembered on the same point
        l.decorations = vec![Decoration { kind: "lamp".into(), tile: [10, 14], turn: 0 }];
        l.members[0].spot = Some(sp(10.5, 14.5));
        l.members[1].spot = Some(sp(6.0, 18.0));
        l.members[2].spot = Some(sp(6.0, 18.0));
        let p = Place::new(0, &l, &stations(), &kit, &land()).unwrap();
        let spots = ats(&p);
        let (x, z) = spots[0];
        assert_ne!(p.taken(x as u16, z as u16), Some(Taken::Decoration(0)), "off the lamp");
        assert!(dist(spots[0], (10.5, 14.5)) <= 1.0, "beside it: {:?}", spots[0]);
        assert_eq!(spots[1], (6.0, 18.0));
        let d = dist(spots[2], spots[1]);
        assert!((SPOT_APART..SPOT_APART + SEARCH_STEP * 1.5).contains(&d), "nudged just clear: {d}");
    }

    #[test]
    fn free_ground_is_off_the_edge_the_things_and_the_others() {
        let kit = Kit::stand_ins();
        let p = Place::new(0, &meadow(0), &stations(), &kit, &land()).unwrap();
        // the plate's edge: brought in off the outer ring
        let nobody = Crowd::new(&p);
        let edge = p.free_spot((0.2, 30.0), &nobody).unwrap();
        assert!(p.standable(edge, &nobody) && edge.0 >= STAND_EDGE);
        // the house (the back-left corner): the nearest free ground in front of it
        let house = p.fixed.iter().find(|f| f.part == "house").unwrap();
        let on = (house.tile.0 as f32 + 1.5, house.tile.1 as f32 + 1.5);
        let off = p.free_spot(on, &nobody).unwrap();
        assert!(p.standable(off, &nobody), "{off:?}");
        assert!(p.taken(on.0 as u16, on.1 as u16).is_some());
        // another Pokémon there: at least SPOT_APART away
        let free = (11.0, 15.0);
        assert_eq!(p.free_spot(free, &nobody), Some(free));
        let moved = p.free_spot(free, &crowd(&p, &[free])).unwrap();
        assert!(dist(moved, free) >= SPOT_APART);
    }

    #[test]
    fn remembering_where_they_stand_moves_nobody() {
        let kit = Kit::stand_ins();
        // a crowded place, one with things on it, and one over its room (an old PC moved across)
        let mut over = meadow(60);
        over.capacity = 4;
        for (index, l) in [(0, meadow(16)), (1, meadow(40)), (1, over)] {
            let p = Place::new(index, &l, &stations(), &kit, &land()).unwrap();
            for (i, a) in ats(&p).iter().enumerate() {
                assert_eq!(p.world_of(p.spot_of(*a)), *a, "member {i}: on the spots' grid");
            }
            let again = Place::new(index, &remembered(&p, &l), &stations(), &kit, &land()).unwrap();
            assert_eq!(ats(&again), ats(&p), "{} members: built again, the same", l.members.len());
            assert!(again.stands.iter().all(|s| !s.auto));
        }
    }

    #[test]
    fn a_full_place_stands_quickly() {
        let kit = Kit::stand_ins();
        let mut l = meadow(720);
        l.capacity = 720;
        let start = std::time::Instant::now();
        let p = Place::new(0, &l, &stations(), &kit, &land()).unwrap();
        let again = Place::new(0, &remembered(&p, &l), &stations(), &kit, &land()).unwrap();
        // (a debug build: far under this when built for the game)
        assert!(start.elapsed().as_secs_f32() < 2.0, "{:?}", start.elapsed());
        assert_eq!(ats(&again), ats(&p));
    }
}
