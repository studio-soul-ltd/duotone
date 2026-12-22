//! A cave's roof, drawn only in a flight (Palkia's reveal in the Rift Grotto; Playwright
//! 2026-12-15: "make it look like there's a roof, and as we're going there should be noticeable
//! stalactites and stalagmites"). The game's own cave has none (its camera looks down from
//! above, so a roof would hide the map); in a flight the camera is down among the walls, and
//! without one the cave opens onto the sky.
//!
//! - **The roof**: a ceiling over the zones' blocks, high over the open ground (`height` tiles
//!   above it) and coming down to `low` tiles over the rock, over `reach` tiles of rock from the
//!   nearest open tile (floor, grass or water), so it meets the walls' tops and the cave is
//!   closed. Its corners wander a little up and down (`seed`), so it isn't a flat sheet. Drawn
//!   in a zone `material` (its picture repeats a texel to a world unit, as the map's own), darker
//!   the higher it is.
//! - **Stalactites**: `count` cones hanging from the roof over the open ground and the rock
//!   beside it, `length` and `width` (tiles) picked between the two numbers; over open ground no
//!   tip comes lower than `clear` tiles above it (the camera and the people pass under them).
//! - **Stalagmites**: cones standing on the rock beside the open ground (two or three tiles in:
//!   clear of a camera flying along a way, which cuts its corners a little), rising `length`
//!   tiles from the floor's level (their foot is in the rock), so they line the walls along
//!   every passage. They never stand on open ground: nothing blocks a way.
//! - `clear_of`: spots (tiles x, z) and radii (tiles) with no cone at all (a boss's island,
//!   where the Pokémon's picture stands).
//! - `drips` (optional, [`crate::drips`]): water dripping from the tips of the stalactites over
//!   the open ground ([`Roof::drip_tips`]; drawn each frame by the flight, not in this model).
//!
//! # In the file (`"roof"` in a scenery)
//!
//! ```json
//! "roof": { "height": 6, "low": 1.6, "reach": 3, "material": "d0gake_001", "seed": 3,
//!           "stalactites": { "count": 260, "length": [0.6, 2.4], "width": [0.3, 0.8] },
//!           "stalagmites": { "count": 140, "length": [1.6, 3.2], "width": [0.4, 1.0] },
//!           "clear": 3.6, "clear_of": [ { "at": [41.5, 16.5], "radius": 3.5 } ] }
//! ```
//!
//! The pictures are the zones' own materials, by name (an unknown one is an error), as the
//! hills' ([`crate::hills`]). Nothing here has tiles: nobody stands on it.

use crate::model::{Cull, Material, Mesh, Model, Texture, TileKind, BLOCK_TILES, TILE_UNITS};
use crate::scene::Block;
use crate::seeded::Rand;
use serde::Deserialize;
use std::collections::VecDeque;

/// At most this many cones of each kind (a guard against a typo drawing thousands).
pub const MAX_CONES: usize = 2000;
/// A cone's sides.
const SIDES: usize = 7;
/// How far the roof's corners wander up and down (tiles).
const WANDER: f32 = 0.35;

/// The roof's settings.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Roof {
    /// Over the open ground (tiles above the floor).
    pub height: f32,
    /// Where it meets the rock (tiles above the floor).
    pub low: f32,
    /// Over how many tiles of rock it comes down from `height` to `low`.
    pub reach: f32,
    /// The zone material it is drawn in (and its cones, unless they name their own).
    pub material: String,
    /// Changes the wander and where the cones go.
    #[serde(default)]
    pub seed: u32,
    /// Cones hanging from it.
    #[serde(default)]
    pub stalactites: Option<Cones>,
    /// Cones standing on the rock beside the open ground.
    #[serde(default)]
    pub stalagmites: Option<Cones>,
    /// No stalactite's tip lower than this over open ground (tiles above the floor).
    #[serde(default = "default_clear")]
    pub clear: f32,
    /// Spots with no cone at all.
    #[serde(default)]
    pub clear_of: Vec<Spot>,
    /// Water dripping from the stalactites' tips ([`crate::drips`]).
    #[serde(default)]
    pub drips: Option<crate::drips::Drips>,
}

fn default_clear() -> f32 {
    3.6
}

/// One kind of cone.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cones {
    /// How many.
    pub count: usize,
    /// Shortest and longest (tiles).
    pub length: [f32; 2],
    /// Narrowest and widest at the foot (tiles).
    pub width: [f32; 2],
    /// Their own zone material (none = the roof's).
    #[serde(default)]
    pub material: Option<String>,
}

/// A spot kept clear of cones.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    /// Tiles x, z.
    pub at: [f32; 2],
    /// Tiles.
    pub radius: f32,
}

impl Roof {
    /// The refusals for a timeline's checks.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let ok = |v: f32| v.is_finite() && v > 0.0;
        if !(ok(self.low) && ok(self.height) && self.height >= self.low) {
            out.push("scenery: the roof's low and height must be above 0, height at least low".into());
        }
        if !ok(self.reach) {
            out.push("scenery: the roof's reach must be above 0".into());
        }
        if !(self.clear.is_finite() && self.clear >= 0.0) {
            out.push("scenery: the roof's clear must be 0 or more".into());
        }
        for (name, c) in [("stalactites", &self.stalactites), ("stalagmites", &self.stalagmites)] {
            let Some(c) = c else { continue };
            if c.count > MAX_CONES {
                out.push(format!("scenery: the roof's {name}: at most {MAX_CONES}"));
            }
            for (what, [a, b]) in [("length", c.length), ("width", c.width)] {
                if !(ok(a) && ok(b) && b >= a) {
                    out.push(format!("scenery: the roof's {name}: {what} must be two numbers above 0, the second at least the first"));
                }
            }
        }
        if self.clear_of.iter().any(|s| !(s.radius.is_finite() && s.radius >= 0.0)) {
            out.push("scenery: the roof's clear_of radii must be 0 or more".into());
        }
        if let Some(d) = &self.drips {
            if self.stalactites.is_none() {
                out.push("scenery: the roof's drips need stalactites to drip from".into());
            }
            out.extend(d.problems());
        }
        out
    }

    /// The roof and its cones as one model (world units, origin 0) over `blocks`, drawn in
    /// the pictures `picture(name)` gives (the zones' materials: [`crate::scenery`]).
    pub fn model(
        &self,
        blocks: &[Block],
        mut picture: impl FnMut(&str) -> Result<(Material, Option<Texture>), String>,
    ) -> Result<Model, String> {
        let map = Rock::of(blocks);
        let mut model = Model { meshes: Vec::new(), materials: Vec::new(), textures: Vec::new() };
        let mut add = |name: &str, model: &mut Model| -> Result<(usize, [f32; 2]), String> {
            let (mut mat, pic) = picture(name)?;
            let size = pic.as_ref().map_or([64.0, 64.0], |p| [p.width as f32, p.height as f32]);
            mat.texture = pic.map(|p| {
                model.textures.push(p);
                model.textures.len() - 1
            });
            // its own colours only (the corners carry the shading), both sides drawn, the
            // picture repeating every way (a wall's picture is made to stretch its see-through
            // top row upward, which would cut a cone off flat)
            mat.lit = false;
            mat.cull = Cull::None;
            mat.clamp = [false, false];
            model.materials.push(mat);
            Ok((model.materials.len() - 1, size))
        };
        let (roof_mat, roof_size) = add(&self.material, &mut model)?;
        model.meshes.push(self.ceiling(&map, roof_mat, roof_size));
        for (k, (cones, hanging)) in
            [(&self.stalactites, true), (&self.stalagmites, false)].into_iter().enumerate()
        {
            let Some(c) = cones else { continue };
            let (mat, size) = match &c.material {
                Some(name) => add(name, &mut model)?,
                None => (roof_mat, roof_size),
            };
            let mesh = self.cones(&map, c, hanging, STALACTITES + k as u32, mat, size);
            if !mesh.indices.is_empty() {
                model.meshes.push(mesh);
            }
        }
        Ok(model)
    }

    /// The roof's height over tile (x, z) (tiles above the floor): high over the open ground,
    /// down to `low` `reach` tiles into the rock (smoothly), `low` where there is no map.
    fn over(&self, map: &Rock, x: i32, z: i32) -> f32 {
        let Some(d) = map.distance(x, z) else { return self.low };
        let k = (d as f32 / self.reach).min(1.0);
        let k = k * k * (3.0 - 2.0 * k);
        self.height + (self.low - self.height) * k
    }

    /// The ceiling: a corner at every tile corner of the map, at the mean of its four tiles'
    /// heights, wandering a little; facing down.
    fn ceiling(&self, map: &Rock, material: usize, size: [f32; 2]) -> Mesh {
        let rand = Rand::new(self.seed, &[0]);
        let (x0, z0, w, h) = (map.x0, map.z0, map.width as i32, map.height as i32);
        let mut mesh = Mesh { material, ..Default::default() };
        let corner_height = |cx: i32, cz: i32| {
            let around = [(cx - 1, cz - 1), (cx, cz - 1), (cx - 1, cz), (cx, cz)];
            let mean = around.iter().map(|&(x, z)| self.over(map, x, z)).sum::<f32>() / 4.0;
            let k = ((cz - z0) * (w + 1) + (cx - x0)) as u32;
            mean + (rand.unit(k) - 0.5) * 2.0 * WANDER
        };
        for cz in z0..=z0 + h {
            for cx in x0..=x0 + w {
                let y = corner_height(cx, cz);
                let (ux, uz) = (cx as f32 * TILE_UNITS, cz as f32 * TILE_UNITS);
                mesh.positions.push([ux, y * TILE_UNITS, uz]);
                mesh.uvs.push([ux / size[0], uz / size[1]]);
                // darker the higher: the lamp-less top of the cave
                let lit = (0.95 - 0.08 * y).clamp(0.35, 0.9);
                mesh.colors.push([lit, lit, lit, 1.0]);
            }
        }
        let row = (w + 1) as u32;
        for z in 0..h as u32 {
            for x in 0..w as u32 {
                // tiles with no map under them and none beside: no roof (the matrix's holes)
                if map.distance(x0 + x as i32, z0 + z as i32).is_none() {
                    continue;
                }
                let a = z * row + x;
                let (b, c, d) = (a + 1, a + row, a + row + 1);
                // seen from below: clockwise from above
                mesh.indices.extend_from_slice(&[a, b, c, b, d, c]);
            }
        }
        mesh
    }

    /// The tips of the stalactites over the open ground (tiles x, height, z), where water can
    /// drip from ([`crate::drips`]); none without stalactites.
    pub fn drip_tips(&self, blocks: &[Block]) -> Vec<[f32; 3]> {
        let Some(c) = &self.stalactites else { return Vec::new() };
        let map = Rock::of(blocks);
        self.placements(&map, c, true, STALACTITES)
            .into_iter()
            .filter(|p| p.over_open)
            .map(|p| [p.foot[0], p.tip, p.foot[2]])
            .collect()
    }

    /// `c.count` cones drawn in `material` ([`Roof::placements`]).
    fn cones(
        &self,
        map: &Rock,
        c: &Cones,
        hanging: bool,
        salt: u32,
        material: usize,
        size: [f32; 2],
    ) -> Mesh {
        let mut mesh = Mesh { material, ..Default::default() };
        for p in self.placements(map, c, hanging, salt) {
            cone(&mut mesh, p.foot, p.tip, p.radius, p.turn, size);
        }
        mesh
    }

    /// Where `c.count` cones go: hanging from the roof (`hanging`) over the open ground and
    /// the rock within a tile of it, or standing on the rock two or three tiles in from the open
    /// ground. The one place they are worked out (the model's cones, the drips' tips).
    fn placements(&self, map: &Rock, c: &Cones, hanging: bool, salt: u32) -> Vec<Placed> {
        let spots: Vec<(i32, i32, u32)> = map
            .tiles()
            .filter(|&(_, _, d)| if hanging { d <= 1 } else { (2..=3).contains(&d) })
            .filter(|&(x, z, _)| {
                let (fx, fz) = (x as f32 + 0.5, z as f32 + 0.5);
                !self.clear_of.iter().any(|s| (fx - s.at[0]).hypot(fz - s.at[1]) < s.radius)
            })
            .collect();
        let mut out = Vec::new();
        if spots.is_empty() {
            return out;
        }
        let rand = Rand::new(self.seed, &[salt]);
        let pick = |a: [f32; 2], v: f32| a[0] + (a[1] - a[0]) * v;
        for i in 0..c.count as u32 {
            let r = |k: u32| rand.unit(i * 8 + k);
            let (x, z, d) = spots[((r(0) * spots.len() as f32) as usize).min(spots.len() - 1)];
            let (fx, fz) = (x as f32 + r(1), z as f32 + r(2));
            let radius = pick(c.width, r(3)) / 2.0;
            let mut length = pick(c.length, r(4));
            let (foot, tip) = if hanging {
                let roof = self.over(map, x, z) + WANDER;
                if d == 0 {
                    length = length.min((roof - self.clear).max(0.0));
                }
                (roof, roof - length)
            } else {
                (0.0, length)
            };
            if length <= 0.05 {
                continue;
            }
            out.push(Placed { foot: [fx, foot, fz], tip, radius, turn: r(5), over_open: d == 0 });
        }
        out
    }
}

/// The salt of the stalactites' placements (the stalagmites' is the next: [`Roof::model`]'s
/// order).
const STALACTITES: u32 = 1;

/// One cone's place (tiles): its foot's middle, its point's height, its foot's radius, the
/// ring's turn (0..1), and whether it hangs over open ground.
struct Placed {
    foot: [f32; 3],
    tip: f32,
    radius: f32,
    turn: f32,
    over_open: bool,
}

/// One cone: its foot a ring of `radius` tiles round `foot` (tiles x, height, z), its point at
/// height `tip` above (x, z); `turn` (0..1) turns the ring. Lighter toward the point.
fn cone(mesh: &mut Mesh, foot: [f32; 3], tip: f32, radius: f32, turn: f32, size: [f32; 2]) {
    let u = TILE_UNITS;
    let first = mesh.positions.len() as u32;
    let around = 2.0 * std::f32::consts::PI * radius * u / size[0];
    for s in 0..=SIDES {
        let a = (s as f32 / SIDES as f32 + turn) * std::f32::consts::TAU;
        mesh.positions.push([
            (foot[0] + radius * a.cos()) * u,
            foot[1] * u,
            (foot[2] + radius * a.sin()) * u,
        ]);
        mesh.uvs.push([around * s as f32 / SIDES as f32, 0.0]);
        mesh.colors.push([0.55, 0.55, 0.6, 1.0]);
    }
    let span = (tip - foot[1]).abs() * u / size[1];
    for s in 0..SIDES {
        let k = mesh.positions.len() as u32;
        mesh.positions.push([foot[0] * u, tip * u, foot[2] * u]);
        mesh.uvs.push([around * (s as f32 + 0.5) / SIDES as f32, span]);
        mesh.colors.push([0.85, 0.85, 0.9, 1.0]);
        let (a, b) = (first + s as u32, first + s as u32 + 1);
        mesh.indices.extend_from_slice(&[a, b, k]);
    }
}

/// The zones' tiles as open ground or rock, and each tile's distance (in tiles, 4 ways) from
/// the nearest open one.
struct Rock {
    x0: i32,
    z0: i32,
    width: usize,
    height: usize,
    /// Row by row; `None` = no map there.
    distance: Vec<Option<u32>>,
}

impl Rock {
    fn of(blocks: &[Block]) -> Rock {
        let b = BLOCK_TILES as i32;
        let xs = blocks.iter().map(|k| k.bx as i32 * b);
        let zs = blocks.iter().map(|k| k.bz as i32 * b);
        let (x0, z0) = (xs.clone().min().unwrap_or(0), zs.clone().min().unwrap_or(0));
        let (x1, z1) = (xs.max().map_or(0, |x| x + b), zs.max().map_or(0, |z| z + b));
        let (width, height) = ((x1 - x0) as usize, (z1 - z0) as usize);
        let mut distance = vec![None; width * height];
        let mut queue = VecDeque::new();
        let mut map = vec![false; width * height];
        for k in blocks {
            for lz in 0..k.tiles.height {
                for lx in 0..k.tiles.width {
                    let (x, z) = (k.bx * BLOCK_TILES + lx, k.bz * BLOCK_TILES + lz);
                    let i = (z as i32 - z0) as usize * width + (x as i32 - x0) as usize;
                    map[i] = true;
                    if k.tiles.tiles[lz * k.tiles.width + lx].kind() != TileKind::Blocked {
                        distance[i] = Some(0);
                        queue.push_back(i);
                    }
                }
            }
        }
        // Rust note: a breadth-first search from every open tile at once: each tile gets the
        // number of steps to the nearest one.
        while let Some(i) = queue.pop_front() {
            let d = distance[i].unwrap_or(0);
            let (x, z) = (i % width, i / width);
            let next = [(x.wrapping_sub(1), z), (x + 1, z), (x, z.wrapping_sub(1)), (x, z + 1)];
            for (nx, nz) in next {
                if nx < width && nz < height {
                    let j = nz * width + nx;
                    if map[j] && distance[j].is_none() {
                        distance[j] = Some(d + 1);
                        queue.push_back(j);
                    }
                }
            }
        }
        Rock { x0, z0, width, height, distance }
    }

    /// Tile (x, z)'s distance from the open ground, `None` off the map.
    fn distance(&self, x: i32, z: i32) -> Option<u32> {
        let (lx, lz) = (x - self.x0, z - self.z0);
        if lx < 0 || lz < 0 || lx as usize >= self.width || lz as usize >= self.height {
            return None;
        }
        self.distance[lz as usize * self.width + lx as usize]
    }

    /// Every tile on the map: (x, z, distance).
    fn tiles(&self) -> impl Iterator<Item = (i32, i32, u32)> + '_ {
        self.distance.iter().enumerate().filter_map(|(i, d)| {
            d.map(|d| (self.x0 + (i % self.width) as i32, self.z0 + (i / self.width) as i32, d))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Tile, TileGrid};

    /// One block: a corridor of open floor along row 10, rock everywhere else.
    fn block() -> Block {
        let n = BLOCK_TILES;
        let tiles =
            (0..n * n).map(|i| if i / n == 10 { Tile::new(0, 0) } else { Tile::new(0, 0x81) }).collect();
        Block {
            zone: 1,
            bx: 0,
            bz: 0,
            map_file: 0,
            tiles: TileGrid { width: n, height: n, tiles },
            heights: vec![0.0; n * n],
            surface: None,
            model: None,
        }
    }

    fn roof() -> Roof {
        Roof {
            height: 6.0,
            low: 1.5,
            reach: 3.0,
            material: "rock".into(),
            seed: 1,
            stalactites: Some(Cones { count: 200, length: [0.5, 4.0], width: [0.3, 0.6], material: None }),
            stalagmites: Some(Cones { count: 100, length: [1.5, 3.0], width: [0.4, 0.8], material: None }),
            clear: 3.6,
            clear_of: vec![Spot { at: [5.5, 10.5], radius: 3.0 }],
            drips: None,
        }
    }

    fn picture(_: &str) -> Result<(Material, Option<Texture>), String> {
        Ok((Material::default(), None))
    }

    #[test]
    fn it_is_high_over_the_open_ground_and_meets_the_rock() {
        let map = Rock::of(&[block()]);
        let r = roof();
        assert_eq!(map.distance(4, 10), Some(0));
        assert_eq!(map.distance(4, 13), Some(3));
        assert_eq!(r.over(&map, 4, 10), 6.0, "high over the corridor");
        assert_eq!(r.over(&map, 4, 20), 1.5, "down to the rock's top further in");
        assert!(r.over(&map, 4, 11) < 6.0 && r.over(&map, 4, 11) > 1.5, "coming down between");
    }

    #[test]
    fn no_cone_comes_low_over_the_way_or_stands_on_it_or_near_a_kept_spot() {
        let r = roof();
        let m = r.model(&[block()], picture).unwrap();
        assert_eq!(m.meshes.len(), 3, "the ceiling, the stalactites, the stalagmites");
        assert!(m.materials.iter().all(|x| x.cull == Cull::None), "both sides drawn");
        assert!(m.materials.iter().all(|x| x.clamp == [false, false]), "the pictures repeat");
        let u = TILE_UNITS;
        // a cone's point: a corner standing alone on its own (x, z), the last SIDES of each
        let points = |mesh: &Mesh| -> Vec<[f32; 3]> {
            mesh.positions.chunks(2 * SIDES + 1).flat_map(|c| c[SIDES + 1..].iter().copied()).collect()
        };
        for p in points(&m.meshes[1]) {
            let (x, z) = ((p[0] / u).floor(), (p[2] / u).floor());
            if z == 10.0 {
                assert!(p[1] / u >= r.clear - 1e-3, "a stalactite over the way ends at {}", p[1] / u);
            }
            assert!((p[0] / u - 5.5).hypot(p[2] / u - 10.5) >= 3.0 - 1.0, "clear of the kept spot");
            let _ = x;
        }
        for p in points(&m.meshes[2]) {
            let z = (p[2] / u).floor();
            assert!(z != 10.0, "a stalagmite stands on the way");
        }
    }

    #[test]
    fn drips_come_from_the_tips_of_the_stalactites_over_the_way() {
        let r = roof();
        let m = r.model(&[block()], picture).unwrap();
        let u = TILE_UNITS;
        let points: Vec<[f32; 3]> = m.meshes[1]
            .positions
            .chunks(2 * SIDES + 1)
            .map(|c| c[SIDES + 1])
            .map(|p| [p[0] / u, p[1] / u, p[2] / u])
            .collect();
        let tips = r.drip_tips(&[block()]);
        assert!(!tips.is_empty());
        for t in &tips {
            assert_eq!(t[2].floor(), 10.0, "over the way, the block's only open row");
            assert!(t[1] >= r.clear - 1e-3, "no lower than the clear height");
            assert!(
                points.iter().any(|p| (p[0] - t[0]).abs() < 1e-3
                    && (p[1] - t[1]).abs() < 1e-3
                    && (p[2] - t[2]).abs() < 1e-3),
                "a drawn stalactite's point"
            );
        }
        let bare = Roof { stalactites: None, ..roof() };
        assert!(bare.drip_tips(&[block()]).is_empty());
    }

    #[test]
    fn drips_need_stalactites() {
        let drips = Some(serde_json::from_str(r#"{"seed": 1}"#).unwrap());
        assert!(Roof { drips: drips.clone(), ..roof() }.problems().is_empty());
        assert_eq!(Roof { drips, stalactites: None, ..roof() }.problems().len(), 1);
    }

    #[test]
    fn bad_numbers_are_refused() {
        let mut r = roof();
        assert!(r.problems().is_empty());
        r.height = 1.0;
        r.stalactites.as_mut().unwrap().length = [2.0, 1.0];
        assert_eq!(r.problems().len(), 2);
    }
}
