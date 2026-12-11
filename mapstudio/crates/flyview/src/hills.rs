//! Hills: the woods' ground stepped into terraces like Aspertia's own: flat grass plateaus a
//! whole level apart, sheer cliff walls between them in the game's cliff pictures with the
//! game's grass lip along their tops, low one-tile ledges inside the plateaus, and a few flower
//! patches in the open grass. Flight scenery only: the town's own blocks never change.
//!
//! - **Where it rises:** a smooth height (value noise in two layers, repeatable from a seed)
//!   that is 0 within `flat` tiles of the town's footprint (what the zones' blocks draw, their
//!   trees past the blocks' edges included: [`Town`]), rises over `ramp` tiles and is `height[0]`
//!   tiles high by the town, `height[1]` from `far` tiles out.
//! - **Terraces:** the forest blocks are cut into cells of [`CELL_TILES`] (the tile grid's
//!   2 × 2, as the game's trees stand); each cell takes the height under its middle rounded down
//!   to whole levels of `step` tiles (Aspertia's terraces: 3), so the outlines run along the grid
//!   with corners and bays. A cell standing above all its neighbours, or below all of them, is
//!   levelled with them (no one-cell spikes or pits). The first level is the forest block's own
//!   (`y` in the file), level with the town's edge. Last of all, every cell within `flat` tiles
//!   (at least a cell) of the footprint, or beside one of the zones' blocks, is set back to that
//!   first level, whatever the noise, the levelling and the ledges did: no wall faces the town,
//!   so nothing there may stand higher.
//! - **Walls:** where a cell is higher than the one beside it, a wall stands on their shared
//!   side, facing the lower one: a whole level or more is a **cliff** (the `rim` picture's band
//!   along the top, the game's grass lip, then the `cliff` picture down to the lower ground), less
//!   is a **ledge** (the `ledges`' `face` picture along its top tile, the cliff's below that:
//!   the face's picture is clamped downward, so stretched it would show its last row as
//!   posts). Where the woods end with nothing beside them (not the town) a cliff hangs
//!   [`SKIRT_TILES`] down, so no gap shows from outside.
//! - **Ledges** (optional): patches of cells one tile higher than their plateau (a third of a
//!   level), each two rectangles of cells (an L or a step), one in each clearing first and the
//!   rest scattered; only cells on the patch's own level rise.
//! - **Standing on them:** a tree, and each piece of a forest block's other meshes (signs,
//!   shadows), is lifted as a whole by the ground under its middle, and left out where higher
//!   ground lies within its reach (a cliff or a ledge would cut through it):
//!   [`Terraces::stand`], [`Terraces::settle`].
//! - **Flowers** (optional): small flat patches of a ground picture (`decals`) in the
//!   clearings, each on one tile of a cell's top.
//!
//! The pictures are the zones' own materials, named in the file and read from the zones' blocks
//! (an unknown name is an error); the grass on top is the forest blocks' own ground.
//!
//! # In the file (`"hills"` in a scenery)
//!
//! ```json
//! "hills": { "height": [3, 12], "wavelength": 56, "flat": 4, "ramp": 16, "far": 60, "seed": 5,
//!            "step": 3, "cliff": "yamagake01", "rim": "gake1_1",
//!            "ledges": { "count": 24, "size": [4, 10], "face": "gake01a", "seed": 9 },
//!            "decals": { "material": "kisetu_hana", "count": 18, "seed": 4 } }
//! ```

use crate::clearings::Clearing;
use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::seeded::Rand;
use crate::town::Town;
use crate::woods::Square;
use serde::Deserialize;
use std::collections::BTreeMap;

/// A terrace cell is this many tiles across (the game's trees stand on a 2-tile grid).
pub const CELL_TILES: f32 = 2.0;
/// A wall at the woods' outer edge hangs this many tiles below the ground.
pub const SKIRT_TILES: f32 = 48.0;
/// The grass lip's band along a cliff's top (world units; the Pocket island's own).
pub const RIM_BAND: f32 = 10.0;
/// A ledge rises this many tiles.
pub const LEDGE_TILES: f32 = 1.0;
/// A flower patch lies this far over the grass (units), so the two never flicker.
pub const DECAL_LIFT: f32 = 0.3;

/// Terraced ground past the town.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Hills {
    /// The hills' tops near the town and far out (tiles).
    #[serde(default = "default_height")]
    pub height: [f32; 2],
    /// About this many tiles from one hilltop to the next.
    #[serde(default = "default_wavelength")]
    pub wavelength: f32,
    /// The ground stays level this many tiles round the town.
    #[serde(default = "default_flat")]
    pub flat: f32,
    /// Then rises over this many tiles.
    #[serde(default = "default_ramp")]
    pub ramp: f32,
    /// From this many tiles out the hills are `height[1]` high.
    #[serde(default = "default_far")]
    pub far: f32,
    /// Another number, other hills.
    #[serde(default)]
    pub seed: u32,
    /// One level (tiles): a terrace's step.
    #[serde(default = "default_step")]
    pub step: f32,
    /// The cliffs' picture: a zone's material.
    #[serde(default = "default_cliff")]
    pub cliff: String,
    /// The grass lip along a cliff's top: a zone's material.
    #[serde(default = "default_rim")]
    pub rim: String,
    /// Low ledges in the plateaus.
    #[serde(default)]
    pub ledges: Option<Ledges>,
    /// Flower patches in the clearings.
    #[serde(default)]
    pub decals: Option<Decals>,
}

/// Low one-tile ledges.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Ledges {
    /// How many patches.
    pub count: usize,
    /// A patch's rectangles are this many tiles across, smallest and largest.
    #[serde(default = "default_ledge_size")]
    pub size: [f32; 2],
    /// The ledge's face: a zone's material.
    #[serde(default = "default_face")]
    pub face: String,
    /// Another number, other ledges.
    #[serde(default)]
    pub seed: u32,
}

/// Small patches of a ground picture in the clearings.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Decals {
    /// The picture: a zone's material.
    #[serde(default = "default_decal")]
    pub material: String,
    /// How many.
    pub count: usize,
    /// Another number, other places.
    #[serde(default)]
    pub seed: u32,
}

fn default_height() -> [f32; 2] {
    [3.0, 12.0]
}
fn default_wavelength() -> f32 {
    56.0
}
fn default_flat() -> f32 {
    4.0
}
fn default_ramp() -> f32 {
    16.0
}
fn default_far() -> f32 {
    60.0
}
fn default_step() -> f32 {
    3.0
}
fn default_cliff() -> String {
    "yamagake01".into()
}
fn default_rim() -> String {
    "gake1_1".into()
}
fn default_ledge_size() -> [f32; 2] {
    [4.0, 10.0]
}
fn default_face() -> String {
    "gake01a".into()
}
fn default_decal() -> String {
    "kisetu_hana".into()
}

impl Hills {
    /// What's wrong with it without the ROM, as sentences (empty = fine).
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !self.height.iter().all(|h| (0.0..=40.0).contains(h)) {
            out.push("scenery: the hills' height must be two numbers, 0 .. 40 tiles".into());
        }
        if !(4.0..=256.0).contains(&self.wavelength) {
            out.push("scenery: the hills' wavelength must be 4 .. 256 tiles".into());
        }
        if !(0.0..=64.0).contains(&self.flat) || !(1.0..=128.0).contains(&self.ramp) {
            out.push("scenery: the hills' flat must be 0 .. 64 tiles and their ramp 1 .. 128".into());
        }
        if !(1.0..=560.0).contains(&self.far) {
            out.push("scenery: the hills' far must be 1 .. 560 tiles".into());
        }
        if !(2.0..=16.0).contains(&self.step) {
            out.push("scenery: the hills' step must be 2 .. 16 tiles".into());
        }
        if let Some(l) = &self.ledges {
            let [lo, hi] = l.size;
            if l.count > 64 || !(lo >= CELL_TILES && lo <= hi && hi <= 32.0) {
                out.push(
                    "scenery: the ledges need a count up to 64 and a size of 2 .. 32 tiles, the smaller first".into(),
                );
            }
        }
        if self.decals.as_ref().is_some_and(|d| d.count > 128) {
            out.push("scenery: at most 128 decals".into());
        }
        out
    }
}

/// The smooth height the terraces are cut from.
struct Land<'a> {
    hills: &'a Hills,
    town: &'a Town,
}

impl Land<'_> {
    /// The height at (x, z) (tiles): 0 near the town, the hills further out.
    fn height(&self, x: f32, z: f32) -> f32 {
        let h = self.hills;
        let d = self.town.distance(x, z);
        let rise = smoothstep((d - h.flat) / h.ramp);
        if rise == 0.0 {
            return 0.0;
        }
        let top = h.height[0] + (h.height[1] - h.height[0]) * (d / h.far).min(1.0);
        rise * top * (0.15 + 0.85 * self.noise(x, z))
    }

    /// Two layers of value noise (the second half as wide, a third as strong), 0 … 1, its
    /// middle stretched (two layers mixed seldom reach their ends).
    fn noise(&self, x: f32, z: f32) -> f32 {
        let w = self.hills.wavelength;
        let a = value_noise(self.hills.seed, x / w, z / w);
        let b = value_noise(self.hills.seed.wrapping_add(1), x * 2.0 / w, z * 2.0 / w);
        smoothstep(((a + 0.3 * b) / 1.3 - 0.1) / 0.8)
    }
}

/// One terrace cell: its forest block's lift (tiles, the file's `y`) and how much higher its
/// ground stands than that block's (world units: whole levels and a ledge).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Cell {
    block_y: f32,
    lift: f32,
}

impl Cell {
    /// Its ground's height over the forest blocks' own ground at lift 0 (units).
    fn level(&self) -> f32 {
        self.block_y * TILE_UNITS + self.lift
    }
}

/// A material and its picture, as the terraces draw it.
pub type Picture = (Material, Option<Texture>);

/// The pictures the terraces are drawn with.
#[derive(Clone, Debug)]
pub struct Pictures {
    /// The grass on top (the forest blocks' ground).
    pub grass: Picture,
    /// The ground's height in a forest block (units) and its corners' colour.
    pub ground: (f32, [f32; 4]),
    /// The cliffs.
    pub cliff: Picture,
    /// The grass lip along a cliff's top.
    pub rim: Picture,
    /// The ledges' face (when there are ledges).
    pub face: Option<Picture>,
    /// The flower patches (when there are any).
    pub decal: Option<Picture>,
}

/// The terraced ground over the forest blocks: every cell's height, and its model.
pub struct Terraces {
    cells: BTreeMap<(i32, i32), Cell>,
    /// The town: no wall faces its blocks.
    town: Town,
    /// One level (units).
    step: f32,
    /// The flower patches: (cell i, cell j, which tile of the cell 0 … 3).
    decals: Vec<(i32, i32, i32)>,
}

impl Terraces {
    /// The terraces of `hills` over `squares` (the forest blocks) round `town`, with ledges and
    /// flowers in `clearings` first.
    pub fn new(hills: &Hills, town: &Town, squares: &[Square], clearings: &[Clearing]) -> Terraces {
        let land = Land { hills, town };
        let per = (crate::model::BLOCK_TILES as f32 / CELL_TILES) as i32;
        let step = hills.step * TILE_UNITS;
        // Rust note: a `BTreeMap` keeps its keys in order, so walking it always gives the same
        // cells in the same order (the model comes out the same every run).
        let mut tiers: BTreeMap<(i32, i32), (f32, i32)> = BTreeMap::new();
        for sq in squares {
            let (i0, j0) = ((sq.at[0] / CELL_TILES).floor() as i32, (sq.at[1] / CELL_TILES).floor() as i32);
            for i in i0..i0 + per {
                for j in j0..j0 + per {
                    let h = land.height((i as f32 + 0.5) * CELL_TILES, (j as f32 + 0.5) * CELL_TILES);
                    tiers.insert((i, j), (sq.y, (h / hills.step).floor() as i32));
                }
            }
        }
        level_spikes(&mut tiers);
        let mut cells: BTreeMap<(i32, i32), Cell> =
            tiers.iter().map(|(&k, &(y, tier))| (k, Cell { block_y: y, lift: tier as f32 * step })).collect();
        let decals = match &hills.decals {
            Some(d) => decal_places(d, &cells, clearings),
            None => Vec::new(),
        };
        if let Some(l) = &hills.ledges {
            raise_ledges(l, &mut cells, clearings);
        }
        // last: by the town the ground is the town's own level, whatever came before (no wall
        // is drawn toward the town, so a lifted cell there would float over a gap)
        let near = hills.flat.max(CELL_TILES);
        for (&(i, j), c) in cells.iter_mut() {
            if beside_town(town, (i, j), near) {
                c.lift = 0.0;
            }
        }
        Terraces { cells, town: town.clone(), step, decals }
    }

    /// Stands one object (all its `meshes`) on the terraces as a whole: lifted by the ground
    /// under its `middle` (x, z, world units). False, and the meshes left as they were, where
    /// higher ground lies within `reach` units of the middle: a cliff or a ledge would cut
    /// through it, so it is left out.
    pub fn stand(&self, meshes: &mut [Mesh], middle: [f32; 2], reach: f32) -> bool {
        if self.higher_near(middle[0], middle[1], reach) {
            return false;
        }
        let lift = self.lift_at(middle[0], middle[1]);
        for p in meshes.iter_mut().flat_map(|m| &mut m.positions) {
            p[1] += lift;
        }
        true
    }

    /// Each piece of `meshes` (triangles joined by shared corners: one sign, one shadow) stood
    /// on the terraces as [`Terraces::stand`] stands an object: from the middle of its box, its
    /// reach half the box's longer side; the pieces that would stand against higher ground are
    /// left out.
    pub fn settle(&self, meshes: Vec<Mesh>) -> Vec<Mesh> {
        meshes.into_iter().map(|m| self.settle_mesh(m)).collect()
    }

    fn settle_mesh(&self, mut mesh: Mesh) -> Mesh {
        let piece = pieces(&mesh);
        // each piece's box (x0, z0, x1, z1)
        let mut boxes: BTreeMap<usize, [f32; 4]> = BTreeMap::new();
        for (p, &k) in mesh.positions.iter().zip(&piece) {
            let b = boxes.entry(k).or_insert([p[0], p[2], p[0], p[2]]);
            *b = [b[0].min(p[0]), b[1].min(p[2]), b[2].max(p[0]), b[3].max(p[2])];
        }
        // each piece's lift, `None` = left out
        let lifts: BTreeMap<usize, Option<f32>> = boxes
            .iter()
            .map(|(&k, b)| {
                let middle = [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0];
                let reach = (b[2] - b[0]).max(b[3] - b[1]) / 2.0;
                let kept = !self.higher_near(middle[0], middle[1], reach);
                (k, kept.then(|| self.lift_at(middle[0], middle[1])))
            })
            .collect();
        let lift_of = |corner: u32| piece.get(corner as usize).and_then(|k| lifts.get(k).copied().flatten());
        mesh.indices = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|t| lift_of(t[0]).is_some())
            .flatten()
            .copied()
            .collect();
        for (p, k) in mesh.positions.iter_mut().zip(&piece) {
            if let Some(Some(lift)) = lifts.get(k) {
                p[1] += lift;
            }
        }
        mesh
    }

    /// How much higher the ground stands at (x, z) (world units) than its forest block's own
    /// (0 off the terraces).
    pub fn lift_at(&self, x: f32, z: f32) -> f32 {
        self.cell_at(x, z).map_or(0.0, |c| c.lift)
    }

    /// Whether ground higher than at (x, z) (world units) lies within `reach` units of it: a
    /// tree there would stand in a cliff or a ledge.
    pub fn higher_near(&self, x: f32, z: f32, reach: f32) -> bool {
        let Some(here) = self.cell_at(x, z).map(Cell::level) else { return false };
        let d = reach * std::f32::consts::FRAC_1_SQRT_2;
        [(reach, 0.0), (-reach, 0.0), (0.0, reach), (0.0, -reach), (d, d), (d, -d), (-d, d), (-d, -d)]
            .iter()
            .any(|&(dx, dz)| self.cell_at(x + dx, z + dz).is_some_and(|c| c.level() > here + 0.5))
    }

    fn cell_at(&self, x: f32, z: f32) -> Option<&Cell> {
        let size = CELL_TILES * TILE_UNITS;
        self.cells.get(&((x / size).floor() as i32, (z / size).floor() as i32))
    }

    /// The terraces' model: the plateaus' grass (each run of cells along a row at one height as
    /// one quad), the walls (cliffs with their lip, ledges) and the flower patches; one mesh per
    /// picture.
    pub fn model(&self, p: &Pictures) -> Model {
        let mut b = ModelBuilder::default();
        let grass = b.material(&p.grass);
        let cliff = b.material(&p.cliff);
        let rim = b.material(&p.rim);
        let face = p.face.as_ref().map(|f| b.material(f));
        let decal = p.decal.as_ref().map(|d| b.material(d));
        let (ground_y, colour) = p.ground;
        let size = CELL_TILES * TILE_UNITS;
        // the tops: runs of cells along a row at one height
        let mut rows: BTreeMap<i32, Vec<(i32, f32)>> = BTreeMap::new();
        for (&(i, j), c) in &self.cells {
            rows.entry(j).or_default().push((i, c.level()));
        }
        for (j, row) in rows {
            let mut k = 0;
            while k < row.len() {
                let (start, level) = row[k];
                let mut end = k;
                while end + 1 < row.len() && row[end + 1].0 == row[end].0 + 1 && row[end + 1].1 == level {
                    end += 1;
                }
                let (x0, x1) = (start as f32 * size, (row[end].0 + 1) as f32 * size);
                let (z0, z1) = (j as f32 * size, (j + 1) as f32 * size);
                b.flat(grass, [x0, z0, x1, z1], level + ground_y, Repeat::World(64.0), colour);
                k = end + 1;
            }
        }
        // the walls: each cell's sides that look down on lower ground (or on nothing)
        for (&(i, j), c) in &self.cells {
            let top = c.level() + ground_y;
            for (di, dj) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
                let beside = (i + di, j + dj);
                let bottom = match self.cells.get(&beside) {
                    Some(o) if o.level() < c.level() - 0.01 => o.level() + ground_y,
                    Some(_) => continue,
                    None if self.on_town(beside) => continue,
                    None => top - SKIRT_TILES * TILE_UNITS,
                };
                // the side's ends (units), left to right as seen from the lower side
                let (x0, z0) = (i as f32 * size, j as f32 * size);
                let (a, bb) = match (di, dj) {
                    (0, -1) => ([x0 + size, z0], [x0, z0]),
                    (0, _) => ([x0, z0 + size], [x0 + size, z0 + size]),
                    (-1, _) => ([x0, z0], [x0, z0 + size]),
                    _ => ([x0 + size, z0 + size], [x0 + size, z0]),
                };
                let side = Side { a, b: bb, out: [di as f32, 0.0, dj as f32], colour };
                match face {
                    // lower than a level: the ledge's face along the top (its picture once: it
                    // doesn't repeat downward), the cliff's below it when there is more
                    Some(f) if top - bottom < self.step - 0.5 => {
                        let band = (top - LEDGE_TILES * TILE_UNITS).max(bottom);
                        b.wall(f, &side, top, band, LEDGE_TILES * TILE_UNITS);
                        b.wall(cliff, &side, band, bottom, self.step);
                    }
                    _ => {
                        b.wall(rim, &side, top, top - RIM_BAND, RIM_BAND);
                        b.wall(cliff, &side, top - RIM_BAND, bottom, self.step);
                    }
                }
            }
        }
        if let Some(d) = decal {
            for &(i, j, quarter) in &self.decals {
                let Some(c) = self.cells.get(&(i, j)) else { continue };
                // one tile of the cell (its quarter), the picture once across it
                let x0 = i as f32 * size + (quarter & 1) as f32 * TILE_UNITS;
                let z0 = j as f32 * size + (quarter >> 1) as f32 * TILE_UNITS;
                let y = c.level() + ground_y + DECAL_LIFT;
                b.flat(d, [x0, z0, x0 + TILE_UNITS, z0 + TILE_UNITS], y, Repeat::Once, colour);
            }
        }
        b.model
    }

    /// Whether the cell `(i, j)` lies on one of the zones' blocks.
    fn on_town(&self, (i, j): (i32, i32)) -> bool {
        self.town.on_block(i as f32 * CELL_TILES, j as f32 * CELL_TILES)
    }
}

/// Whether the cell `(i, j)` lies within `near` tiles of the town's footprint (from its middle)
/// or beside one of the zones' blocks (a neighbour, corners too, on one).
fn beside_town(town: &Town, (i, j): (i32, i32), near: f32) -> bool {
    let middle = ((i as f32 + 0.5) * CELL_TILES, (j as f32 + 0.5) * CELL_TILES);
    town.distance(middle.0, middle.1) < near
        || (-1..=1).any(|di| {
            (-1..=1).any(|dj| town.on_block((i + di) as f32 * CELL_TILES, (j + dj) as f32 * CELL_TILES))
        })
}

/// Each corner's piece (a number shared by every corner of one piece): corners of one triangle,
/// and corners at the same place, belong together.
fn pieces(mesh: &Mesh) -> Vec<usize> {
    // Rust note: a "union-find": each corner points at another of its piece (`parent`), and
    // following the pointers ends at the piece's one root, its number. Joining two pieces
    // points one root at the other.
    fn root(parent: &mut [usize], mut k: usize) -> usize {
        while parent[k] != k {
            parent[k] = parent[parent[k]];
            k = parent[k];
        }
        k
    }
    fn join(parent: &mut [usize], a: usize, b: usize) {
        let (ra, rb) = (root(parent, a), root(parent, b));
        parent[ra.max(rb)] = ra.min(rb);
    }
    let n = mesh.positions.len();
    let mut parent: Vec<usize> = (0..n).collect();
    // Rust note: `f32::to_bits` gives a float's exact bits, so equal places compare equal as keys.
    let mut first_at: BTreeMap<[u32; 3], usize> = BTreeMap::new();
    for (k, p) in mesh.positions.iter().enumerate() {
        match first_at.get(&p.map(f32::to_bits)) {
            Some(&f) => join(&mut parent, f, k),
            None => {
                first_at.insert(p.map(f32::to_bits), k);
            }
        }
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| i as usize);
        if a < n && b < n && c < n {
            join(&mut parent, a, b);
            join(&mut parent, a, c);
        }
    }
    (0..n).map(|k| root(&mut parent, k)).collect()
}

/// Cells higher than every neighbour they have, or lower than every one, levelled with them:
/// twice, so a two-cell spike goes too.
fn level_spikes(tiers: &mut BTreeMap<(i32, i32), (f32, i32)>) {
    for _ in 0..2 {
        let before = tiers.clone();
        for (&(i, j), cell) in tiers.iter_mut() {
            let around: Vec<i32> = [(0, -1), (0, 1), (-1, 0), (1, 0)]
                .iter()
                .filter_map(|(di, dj)| before.get(&(i + di, j + dj)).map(|c| c.1))
                .collect();
            let (Some(&lo), Some(&hi)) = (around.iter().min(), around.iter().max()) else { continue };
            cell.1 = cell.1.clamp(lo, hi);
        }
    }
}

/// Every ledge patch raised: patch k's middle in clearing k (while there are clearings), else
/// on a cell picked from the seed; two rectangles of cells (the second, smaller, at one of the
/// first's corners), only the cells on the middle's own level rising.
fn raise_ledges(l: &Ledges, cells: &mut BTreeMap<(i32, i32), Cell>, clearings: &[Clearing]) {
    let keys: Vec<(i32, i32)> = cells.keys().copied().collect();
    if keys.is_empty() {
        return;
    }
    let cell_of = |x: f32, z: f32| ((x / CELL_TILES).floor() as i32, (z / CELL_TILES).floor() as i32);
    let rise = LEDGE_TILES * TILE_UNITS;
    for k in 0..l.count {
        let r = Rand::new(l.seed, &[k as u32]);
        let middle = match clearings.get(k) {
            Some(c) => cell_of(c.at[0], c.at[1]),
            None => keys[((r.unit(0) * keys.len() as f32) as usize).min(keys.len() - 1)],
        };
        let Some(own) = cells.get(&middle).map(|c| c.lift) else { continue };
        let [lo, hi] = l.size;
        let span = |u: f32| (((lo + (hi - lo) * u) / CELL_TILES).round() as i32).max(1);
        let (w, d) = (span(r.unit(1)), span(r.unit(2)));
        let first = (middle.0 - w / 2, middle.1 - d / 2);
        let (w2, d2) = ((w + 1) / 2, (d + 1) / 2);
        let corner = (r.unit(3) * 4.0) as i32;
        let second = (
            if corner & 1 == 0 { first.0 - w2 / 2 } else { first.0 + w - w2 / 2 },
            if corner & 2 == 0 { first.1 - d2 / 2 } else { first.1 + d - d2 / 2 },
        );
        let mut raised: Vec<(i32, i32)> = Vec::new();
        for ((x0, z0), (ww, dd)) in [(first, (w, d)), (second, (w2, d2))] {
            for i in x0..x0 + ww {
                for j in z0..z0 + dd {
                    if !raised.contains(&(i, j)) && cells.get(&(i, j)).is_some_and(|c| c.lift == own) {
                        raised.push((i, j));
                    }
                }
            }
        }
        for key in raised {
            if let Some(c) = cells.get_mut(&key) {
                c.lift += rise;
            }
        }
    }
}

/// The flower patches' places: patch k in clearing k mod n, the cell under a point near its
/// middle and one tile of that cell (its quarter 0 … 3); none without clearings.
fn decal_places(
    d: &Decals,
    cells: &BTreeMap<(i32, i32), Cell>,
    clearings: &[Clearing],
) -> Vec<(i32, i32, i32)> {
    if clearings.is_empty() {
        return Vec::new();
    }
    (0..d.count)
        .filter_map(|k| {
            let c = &clearings[k % clearings.len()];
            let r = Rand::new(d.seed, &[k as u32]);
            let a = std::f32::consts::TAU * r.unit(0);
            let reach = c.radius[1] * 0.7 * r.unit(1);
            let (x, z) = (c.at[0] + a.cos() * reach, c.at[1] + a.sin() * reach);
            let key = ((x / CELL_TILES).floor() as i32, (z / CELL_TILES).floor() as i32);
            cells.contains_key(&key).then_some((key.0, key.1, (r.unit(2) * 4.0) as i32 & 3))
        })
        .collect()
}

/// How a flat quad's picture lies.
#[derive(Clone, Copy)]
enum Repeat {
    /// Every this many units, lined up across the world (neighbouring quads meet seamlessly).
    World(f32),
    /// Once across the quad.
    Once,
}

/// One side of a cell where a wall stands: its ends (x, z units, left to right seen from the
/// lower side), the way it faces, its corners' colour.
struct Side {
    a: [f32; 2],
    b: [f32; 2],
    out: [f32; 3],
    colour: [f32; 4],
}

/// The terraces' model being put together: each picture once, one mesh a material.
#[derive(Default)]
struct ModelBuilder {
    model: Model,
}

impl ModelBuilder {
    /// The material (and its picture) added, its mesh started; its index.
    fn material(&mut self, (mat, pic): &Picture) -> usize {
        let mut mat = mat.clone();
        mat.texture = pic.as_ref().map(|p| {
            self.model.textures.push(p.clone());
            self.model.textures.len() - 1
        });
        self.model.materials.push(mat);
        let k = self.model.materials.len() - 1;
        self.model.meshes.push(Mesh { material: k, ..Default::default() });
        k
    }

    /// A flat quad over the box `[x0, z0, x1, z1]` at height `y`, facing up.
    fn flat(
        &mut self,
        material: usize,
        [x0, z0, x1, z1]: [f32; 4],
        y: f32,
        repeat: Repeat,
        colour: [f32; 4],
    ) {
        let mesh = &mut self.model.meshes[material];
        let base = mesh.positions.len() as u32;
        // counter-clockwise seen from above (+y): its front faces up
        for (x, z) in [(x0, z1), (x1, z1), (x1, z0), (x0, z0)] {
            mesh.positions.push([x, y, z]);
            mesh.normals.push([0.0, 1.0, 0.0]);
            mesh.uvs.push(match repeat {
                Repeat::World(r) => [x / r, z / r],
                Repeat::Once => [(x - x0) / (x1 - x0), (z - z0) / (z1 - z0)],
            });
            mesh.colors.push(colour);
        }
        mesh.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// An upright quad along `side` between heights `top` and `bottom`, its picture once a tile
    /// across and once every `v_span` units down from the top.
    fn wall(&mut self, material: usize, side: &Side, top: f32, bottom: f32, v_span: f32) {
        if top - bottom < 0.01 {
            return;
        }
        let mesh = &mut self.model.meshes[material];
        let base = mesh.positions.len() as u32;
        let (a, b) = (side.a, side.b);
        let len = ((b[0] - a[0]).abs() + (b[1] - a[1]).abs()) / TILE_UNITS;
        let v = (top - bottom) / v_span;
        // bottom-left, bottom-right, top-right, top-left seen from outside: its front faces out
        for (p, uv) in [
            ([a[0], bottom, a[1]], [0.0, v]),
            ([b[0], bottom, b[1]], [len, v]),
            ([b[0], top, b[1]], [len, 0.0]),
            ([a[0], top, a[1]], [0.0, 0.0]),
        ] {
            mesh.positions.push(p);
            mesh.normals.push(side.out);
            mesh.uvs.push(uv);
            mesh.colors.push(side.colour);
        }
        mesh.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

/// 0 below 0, 1 above 1, a smooth S between.
fn smoothstep(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Value noise at (x, z) (in lattice squares): a repeatable random value at each lattice point
/// (from `seed`), blended smoothly between them; 0 … 1.
fn value_noise(seed: u32, x: f32, z: f32) -> f32 {
    let (i, j) = (x.floor(), z.floor());
    let (fx, fz) = (x - i, z - j);
    // Rust note: `as i32 as u32` keeps a negative lattice number's bits (−1 → 0xFFFF_FFFF).
    let at = |di: f32, dj: f32| Rand::new(seed, &[(i + di) as i32 as u32, (j + dj) as i32 as u32]).unit(0);
    // the quintic fade: smooth slopes across the lattice lines (no creases)
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v) = (fade(fx), fade(fz));
    let top = at(0.0, 0.0) + (at(1.0, 0.0) - at(0.0, 0.0)) * u;
    let bottom = at(0.0, 1.0) + (at(1.0, 1.0) - at(0.0, 1.0)) * u;
    top + (bottom - top) * v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TileGrid, TileKind};
    use crate::scene::Block;

    fn hills() -> Hills {
        serde_json::from_str(
            r#"{ "height": [3, 12], "wavelength": 56, "flat": 4, "ramp": 16, "far": 60, "seed": 5 }"#,
        )
        .unwrap()
    }

    fn town_block() -> Block {
        Block {
            zone: 427,
            bx: 1,
            bz: 22,
            map_file: 280,
            tiles: TileGrid::filled(32, 32, TileKind::Grass.tile()),
            heights: vec![0.0; 1024],
            surface: None,
            model: None,
        }
    }

    /// The town's one block (32 … 64, 704 … 736) and a ring of forest blocks two deep round it.
    fn ring() -> (Town, Vec<Square>) {
        let block = town_block();
        let town = Town::of(std::slice::from_ref(&block), &[]);
        let mut squares = Vec::new();
        for i in -1..=3 {
            for j in 20..=24 {
                if (i, j) != (1, 22) {
                    squares.push(Square { at: [i as f32 * 32.0, j as f32 * 32.0], y: 0.0 });
                }
            }
        }
        (town, squares)
    }

    fn pictures() -> Pictures {
        let mat = |n: &str| (Material { name: n.into(), lit: true, ..Default::default() }, None);
        Pictures {
            grass: mat("grass01ax"),
            ground: (-3.0, [0.8, 0.8, 0.8, 1.0]),
            cliff: mat("yamagake01"),
            rim: mat("gake1_1"),
            face: Some(mat("gake01a")),
            decal: Some(mat("kisetu_hana")),
        }
    }

    #[test]
    fn terraces_step_up_in_whole_levels_away_from_the_town() {
        let (town, squares) = ring();
        assert_eq!(town.boxes, [[32.0, 704.0, 64.0, 736.0]], "no model: its square");
        let h = hills();
        assert!(h.problems().is_empty());
        let t = Terraces::new(&h, &town, &squares, &[]);
        assert_eq!(t.cells.len(), squares.len() * 256);
        // every cell on a whole level; level with the town by it; higher further out
        for c in t.cells.values() {
            assert_eq!((c.lift / (3.0 * TILE_UNITS)).fract(), 0.0, "{c:?}");
        }
        assert_eq!(t.lift_at(30.0 * 16.0, 720.0 * 16.0), 0.0, "by the town's west edge");
        let far: Vec<f32> =
            (0..32).map(|k| t.lift_at((-32.0 + k as f32 * 5.0) * 16.0, 642.0 * 16.0)).collect();
        assert!(far.iter().any(|&l| l >= 2.0 * 48.0), "{far:?}");
        assert!(far.iter().any(|&l| l != far[0]), "not one height");
        // no cell above or below all four neighbours
        for (&(i, j), c) in &t.cells {
            let around: Vec<f32> = [(0, -1), (0, 1), (-1, 0), (1, 0)]
                .iter()
                .filter_map(|(a, b)| t.cells.get(&(i + a, j + b)))
                .map(|n| n.lift)
                .collect();
            if around.len() == 4 {
                assert!(
                    around.iter().any(|&l| l >= c.lift) && around.iter().any(|&l| l <= c.lift),
                    "spike at ({i}, {j})"
                );
            }
        }
        // the same file, the same terraces
        assert_eq!(t.cells, Terraces::new(&h, &town, &squares, &[]).cells);
    }

    #[test]
    fn cliffs_stand_between_levels_and_trees_keep_off_them() {
        let (town, squares) = ring();
        let mut t = Terraces::new(&hills(), &town, &squares, &[]);
        // a cell two levels up beside a level one, near the town (where the ground is level)
        t.cells.insert((14, 360), Cell { block_y: 0.0, lift: 96.0 });
        t.cells.insert((15, 360), Cell { block_y: 0.0, lift: 0.0 });
        let m = t.model(&pictures());
        let names: Vec<&str> = m.materials.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["grass01ax", "yamagake01", "gake1_1", "gake01a", "kisetu_hana"]);
        let east_x = 15.0 * 32.0;
        let (cliff, rim) = (&m.meshes[1], &m.meshes[2]);
        let found = cliff
            .positions
            .chunks(4)
            .zip(cliff.normals.chunks(4))
            .find(|(p, n)| p.iter().all(|q| q[0] == east_x) && n[0][0] == 1.0 && p[0][2] >= 360.0 * 32.0);
        let (p, _) = found.expect("the cliff on the cell's east side, facing east");
        let ys: Vec<f32> = p.iter().map(|q| q[1]).collect();
        assert!(ys.contains(&(96.0 - 3.0 - RIM_BAND)) && ys.contains(&-3.0), "{ys:?}");
        assert!(rim.positions.iter().any(|q| q[0] == east_x && q[1] == 93.0), "the lip on top");
        // its front faces out (counter-clockwise seen from the east)
        let face = crate::vec3::cross(crate::vec3::sub(p[1], p[0]), crate::vec3::sub(p[2], p[0]));
        assert!(face[0] > 0.0, "{face:?}");
        // the woods' outer edge hangs a cliff; no wall faces the town's block
        assert!(cliff.positions.iter().any(|q| q[1] < -3.0 - 40.0 * 16.0), "a skirt");
        let on_town = |q: &&[f32; 3]| q[0] == 32.0 * 16.0 && q[2] > 704.0 * 16.0 && q[2] < 736.0 * 16.0;
        assert!(!cliff.positions.iter().chain(&rim.positions).any(|q| on_town(&q)));
        // a tree beside the high cell would stand in its cliff: kept off; one on top is fine
        let z = 360.5 * 32.0;
        assert!(t.higher_near(east_x + 6.0, z, 12.0));
        assert!(!t.higher_near(14.5 * 32.0, z, 12.0), "on the top, nothing higher");
        assert_eq!(t.lift_at(14.5 * 32.0, z), 96.0);
    }

    #[test]
    fn ledges_rise_a_tile_in_the_clearings_and_flowers_lie_there() {
        let (town, squares) = ring();
        let mut h = hills();
        h.ledges = Some(serde_json::from_str(r#"{ "count": 3, "size": [4, 8], "seed": 2 }"#).unwrap());
        h.decals = Some(serde_json::from_str(r#"{ "count": 6, "seed": 1 }"#).unwrap());
        let clearings: crate::clearings::Clearings =
            serde_json::from_str(r#"{ "count": 2, "from": 4, "to": 12, "seed": 3 }"#).unwrap();
        let placed = clearings.place(&town, &squares);
        assert_eq!(placed.len(), 2);
        let plain = Terraces::new(&hills(), &town, &squares, &placed);
        let t = Terraces::new(&h, &town, &squares, &placed);
        // the clearings' middles rose one tile
        for c in &placed {
            let (x, z) = (c.at[0] * 16.0, c.at[1] * 16.0);
            assert_eq!(t.lift_at(x, z), plain.lift_at(x, z) + 16.0, "{c:?}");
        }
        // only ever by a tile
        for (k, c) in &t.cells {
            let d = c.lift - plain.cells[k].lift;
            assert!(d == 0.0 || d == 16.0, "{k:?}: {d}");
        }
        let m = t.model(&pictures());
        assert!(!m.meshes[3].indices.is_empty(), "ledge faces");
        assert_eq!(m.meshes[4].indices.len() / 3, 2 * 6, "six flower patches");
    }

    #[test]
    fn mistakes_are_refused() {
        let h: Hills = serde_json::from_str(
            r#"{ "height": [4, 50], "wavelength": 2, "flat": -1, "far": 0, "step": 1, "ledges": { "count": 99 } }"#,
        )
        .unwrap();
        assert_eq!(h.problems().len(), 6, "{:?}", h.problems());
        assert!(serde_json::from_str::<Hills>(r#"{ "hieght": [1, 2] }"#).is_err());
    }

    #[test]
    fn nothing_rises_by_the_town_whatever_the_seeds() {
        let (town, squares) = ring();
        let mut h = hills();
        h.flat = 0.0;
        h.ramp = 1.0;
        let mut lifted_somewhere = false;
        for seed in 0..64 {
            h.seed = seed;
            h.ledges = Some(Ledges { count: 64, size: [4.0, 10.0], face: default_face(), seed });
            let t = Terraces::new(&h, &town, &squares, &[]);
            for (&(i, j), c) in &t.cells {
                lifted_somewhere |= c.lift > 0.0;
                let middle = ((i as f32 + 0.5) * CELL_TILES, (j as f32 + 0.5) * CELL_TILES);
                let touches = (-1..=1).any(|a| {
                    (-1..=1).any(|b| town.on_block((i + a) as f32 * CELL_TILES, (j + b) as f32 * CELL_TILES))
                });
                if touches || town.distance(middle.0, middle.1) < CELL_TILES {
                    assert_eq!(c.lift, 0.0, "seed {seed}: cell ({i}, {j}) by the town");
                }
            }
        }
        assert!(lifted_somewhere, "the test would pass with no hills at all");
    }

    /// A quad (two triangles) across `[x0, z0, x1, z1]` (units) at height 0.
    fn quad([x0, z0, x1, z1]: [f32; 4]) -> Mesh {
        Mesh {
            positions: vec![[x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Default::default()
        }
    }

    #[test]
    fn signs_stand_whole_and_keep_off_cliffs() {
        let (town, squares) = ring();
        let mut t = Terraces::new(&hills(), &town, &squares, &[]);
        // a level-high step between cells (10, 360) and (11, 360) (level ground round them),
        // the low side to the west
        t.cells.insert((10, 360), Cell { block_y: 0.0, lift: 0.0 });
        t.cells.insert((11, 360), Cell { block_y: 0.0, lift: 48.0 });
        t.cells.insert((12, 360), Cell { block_y: 0.0, lift: 48.0 });
        let (z0, z1) = (360.0 * 32.0 + 12.0, 360.0 * 32.0 + 20.0);
        let step = 11.0 * 32.0;
        // three signs in one mesh: across the step (stretched before), on the top, by the
        // cliff's foot
        let signs = [
            [step - 6.0, z0, step + 2.0, z1],
            [step + 40.0, z0, step + 48.0, z1],
            [step - 8.0, z0, step, z1],
        ];
        let mut mesh = Mesh::default();
        for (k, b) in signs.into_iter().enumerate() {
            let q = quad(b);
            mesh.positions.extend(q.positions);
            mesh.indices.extend(q.indices.iter().map(|i| i + 4 * k as u32));
        }
        let settled = t.settle(vec![mesh.clone()]);
        let s = &settled[0];
        // no triangle stretched: every corner of a kept triangle lifted the same
        for tri in s.indices.as_chunks::<3>().0 {
            let lift = |i: u32| s.positions[i as usize][1] - mesh.positions[i as usize][1];
            assert!(tri.iter().all(|&i| lift(i) == lift(tri[0])), "{tri:?}");
        }
        // the one on the top stands on it; the two at the step are left out
        assert_eq!(s.indices, [4, 5, 6, 4, 6, 7]);
        assert!(s.positions[4..8].iter().all(|p| p[1] == 48.0));
        // a tree: lifted whole, or left out by the cliff
        let mut tree = vec![quad([step + 36.0, z0, step + 60.0, z1])];
        assert!(t.stand(&mut tree, [12.5 * 32.0, 360.5 * 32.0], 12.0));
        assert!(tree[0].positions.iter().all(|p| p[1] == 48.0));
        assert!(!t.stand(&mut tree, [10.5 * 32.0, 360.5 * 32.0], 20.0), "its crown would be in the cliff");
    }
}
