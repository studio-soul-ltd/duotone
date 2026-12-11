//! The island's parts, from the game: the ground's pictures (grass, path, cliff) and the models
//! of its buildings, stations, trees and decorations, read from the player's ROM at run time
//! as the opening's scenery is (docs/POCKET_DIMENSION.md section 10, Q1 "The world is built from
//! the game's own assets"). Nothing ROM-made is written or committed: the data file
//! (`src/pocket/island_kit.json`, [`KIT_JSON`]) holds only numbers and names.
//!
//! # In the file
//!
//! ```json
//! { "ground": { "grass": { "zone": 427, "map": 280, "material": "grass01ax" },
//!               "cliff": …, "rim": … },
//!   "buildings": { "house": { "from": "building", "zone": 445, "id": 311 }, … },
//!   "decorations": { "lamp": { "from": "piece", "zone": 427, "map": 280,
//!                              "materials": ["C12_ight"], "tiles": [0.5, 4.5, 2.5, 6.5] }, … } }
//! ```
//!
//! - A **picture** is a map material's: map file `map` (`a/0/0/8`) drawn with `zone`'s texture
//!   set, its material `material` (`islandview parts` lists them).
//! - `buildings` are the fixed things: `house`, `well`, `tree` and one per station kind (`farm`,
//!   `mine`, `bench`, `machine`); all are needed.
//! - `decorations` are the kinds a player places freely (Q1 "Free placing"); the layout names
//!   them by these keys, so a new kind is a new entry here, no code.
//! - Where a part comes from (`from`):
//!   - `building`: building `id` of `zone`'s pack (`a/2/2/5` / `a/2/2/6`), as a map file
//!     places it;
//!   - `piece`: the triangles of `materials` (all, when empty) of map file `map`'s model whose
//!     middles lie in the tile box `tiles` (x0, z0, x1, z1 on that block): one lamp of a town;
//!   - `tree`: one tree cut from a map file's model ([`crate::woods::cut_tree`]);
//!   - **our own shapes with the game's pictures** (the game has nothing that fits as a
//!     whole): `panel` (a fence panel along the tile), `bed` (a raised flower bed: `side` and
//!     `top`), `mound` (a rocky mound with a dark mouth: the mine), `tile` (a flat tile: a path).
//!   - `scale` (default 1) grows it; `turn` (degrees, default 0) turns it counter-clockwise
//!     from above.
//!
//! Every part is moved so its footprint's middle is at x = z = 0 and its lowest point just above
//! the grass ([`LIFT`]);
//! its **footprint** is the whole tiles it covers. [`Kit::stand_ins`] is the same kit made of
//! plain shapes (no ROM: tests, and the phone's timing).

use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::scene::Parts;
use crate::vec3::V3;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

/// The data file built in (`src/pocket/island_kit.json`).
pub const KIT_JSON: &str = include_str!("../../../../../src/pocket/island_kit.json");

/// The fixed things every kit has (besides one per station kind).
pub const FIXED: [&str; 3] = ["house", "well", "tree"];

/// A map material's picture.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PictureRef {
    /// Whose texture set draws it.
    pub zone: u32,
    /// The map file (`a/0/0/8`).
    pub map: u32,
    /// The material's name.
    pub material: String,
}

/// The ground's pictures.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GroundFile {
    /// The grass on top (one repeat a tile; the grid is drawn on it).
    pub grass: PictureRef,
    /// The plate's earth sides.
    pub cliff: PictureRef,
    /// The band of grass and earth along the top of the sides.
    pub rim: PictureRef,
}

/// Where a part comes from.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "from", rename_all = "snake_case", deny_unknown_fields)]
pub enum PartFile {
    /// A building of a zone's pack.
    Building {
        /// Whose pack.
        zone: u32,
        /// The building's id.
        id: u16,
        /// Grows it.
        #[serde(default = "one")]
        scale: f32,
        /// Turns it, degrees.
        #[serde(default)]
        turn: f32,
    },
    /// Some of a map model's triangles.
    Piece {
        /// Whose texture set.
        zone: u32,
        /// The map file.
        map: u32,
        /// The materials kept (empty: all).
        #[serde(default)]
        materials: Vec<String>,
        /// The box on the block, tiles: x0, z0, x1, z1.
        tiles: [f32; 4],
        /// Grows it.
        #[serde(default = "one")]
        scale: f32,
        /// Turns it, degrees.
        #[serde(default)]
        turn: f32,
    },
    /// One tree of a map model.
    Tree {
        /// Whose texture set.
        zone: u32,
        /// The map file.
        map: u32,
        /// Grows it.
        #[serde(default = "one")]
        scale: f32,
    },
    /// A fence panel: one tile long, `high` tiles high, standing along x through the tile's
    /// middle, its picture across it.
    Panel {
        /// The picture.
        picture: PictureRef,
        /// Tiles high.
        #[serde(default = "panel_high")]
        high: f32,
    },
    /// A raised flower bed filling most of a tile.
    Bed {
        /// The sides' picture.
        side: PictureRef,
        /// The top's picture (the flowers).
        top: PictureRef,
    },
    /// A rocky mound with a dark mouth, `size` tiles square.
    Mound {
        /// The rock's picture.
        rock: PictureRef,
        /// Tiles across and deep.
        #[serde(default = "mound_size")]
        size: u16,
    },
    /// A flat tile lying on the ground.
    Tile {
        /// Its picture.
        picture: PictureRef,
    },
}

impl PartFile {
    /// Our own shape (the game has no model that fits): only its pictures are the game's.
    pub fn own_shape(&self) -> bool {
        matches!(
            self,
            PartFile::Panel { .. } | PartFile::Bed { .. } | PartFile::Mound { .. } | PartFile::Tile { .. }
        )
    }
}

fn one() -> f32 {
    1.0
}
fn panel_high() -> f32 {
    0.9
}
fn mound_size() -> u16 {
    3
}

/// The data file.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct KitFile {
    /// What the file is (ignored).
    #[serde(default, rename = "_doc")]
    pub doc: String,
    /// The ground's pictures.
    pub ground: GroundFile,
    /// The fixed things, by name ([`FIXED`] and the station kinds).
    pub buildings: BTreeMap<String, PartFile>,
    /// The kinds of decoration, by name.
    pub decorations: BTreeMap<String, PartFile>,
}

impl KitFile {
    /// Reads and checks a data file: every fixed thing named, sizes and scales in range.
    pub fn parse(json: &str) -> Result<KitFile, String> {
        let f: KitFile = serde_json::from_str(json).map_err(|e| format!("the island's kit: {e}"))?;
        let stations = super::layout::StationKind::ALL.map(super::layout::StationKind::name);
        for name in FIXED.iter().chain(&stations) {
            if !f.buildings.contains_key(*name) {
                return Err(format!("the island's kit has no {name:?}"));
            }
        }
        for (name, p) in f.buildings.iter().chain(&f.decorations) {
            let scale = match p {
                PartFile::Building { scale, .. }
                | PartFile::Piece { scale, .. }
                | PartFile::Tree { scale, .. } => *scale,
                PartFile::Mound { size, .. } => *size as f32,
                PartFile::Panel { high, .. } => *high,
                _ => 1.0,
            };
            if !(0.1..=8.0).contains(&scale) {
                return Err(format!("the island's kit: {name}'s size {scale} is out of range"));
            }
        }
        Ok(f)
    }
}

/// One part, ready to place: its footprint's middle at x = z = 0, its lowest point at [`LIFT`].
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Its model.
    pub model: Model,
    /// The whole tiles it covers (across, deep).
    pub footprint: (u16, u16),
    /// How tall it is, world units.
    pub high: f32,
    /// A stand-in: our own shape, because the game has no model that fits (a [`PartFile`]
    /// panel, bed, mound or tile: only its pictures are the game's), or the whole kit is
    /// [`Kit::stand_ins`] (no ROM).
    pub stand_in: bool,
}

/// The ground's pictures and every part.
#[derive(Clone, Debug)]
pub struct Kit {
    /// The grass, one tile a repeat, with the grid's lines drawn on it.
    pub grass: Texture,
    /// The plate's sides.
    pub cliff: Texture,
    /// The band along the top of the sides.
    pub rim: Texture,
    /// The fixed things, by name.
    pub buildings: BTreeMap<String, Part>,
    /// The decoration kinds, by name.
    pub decorations: BTreeMap<String, Part>,
    /// What couldn't be read from the ROM (a wrong number in the kit file, a broken model), one
    /// line each: those parts and pictures are drawn as their stand-ins ([`Kit::stand_ins`]).
    pub problems: Vec<String>,
}

/// How much darker the grid's lines are than the grass (0..1).
pub const GRID_DARK: f32 = 0.78;

impl Kit {
    /// Reads the kit `file` names from the ROM (map models and building packs, in place). A part
    /// or picture that can't be read is its stand-in instead, with the reason in
    /// [`Kit::problems`]: one wrong number in the kit file doesn't cost the player the island.
    /// (`Err` only when the ROM has no map models or building packs at all.)
    pub fn read<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>, file: &KitFile) -> Result<Kit, String> {
        let parts = Parts::open(rom)?;
        // each map model read once (Rust note: a `RefCell` lets the two closures below both use
        // the cache, each borrowing it only while it looks or adds)
        let maps: std::cell::RefCell<HashMap<(u32, u32), Model>> = Default::default();
        let map = |zone: u32, m: u32| -> Result<Model, String> {
            if let Some(x) = maps.borrow().get(&(zone, m)) {
                return Ok(x.clone());
            }
            let model = parts.map_model(m, zone)?.ok_or(format!("map file {m} has no model"))?;
            maps.borrow_mut().insert((zone, m), model.clone());
            Ok(model)
        };
        let pic = |r: &PictureRef| -> Result<Texture, String> {
            let m = map(r.zone, r.map)?;
            let mat = m.materials.iter().find(|x| x.name == r.material);
            mat.and_then(|x| x.texture)
                .and_then(|t| m.textures.get(t))
                .cloned()
                .ok_or(format!("map file {} (zone {}) has no picture {:?}", r.map, r.zone, r.material))
        };
        let mut problems = Vec::new();
        let g = &file.ground;
        let (mut ground, standing_in) = (Vec::new(), stand_in_ground());
        for (name, r, stand_in) in [
            ("grass", &g.grass, standing_in.0),
            ("cliff", &g.cliff, standing_in.1),
            ("rim", &g.rim, standing_in.2),
        ] {
            ground.push(pic(r).unwrap_or_else(|e| {
                problems.push(format!("the {name}: {e}"));
                stand_in
            }));
        }
        let [grass, cliff, rim]: [Texture; 3] = ground.try_into().map_err(|_| "three ground pictures")?;
        let read_part = |name: &str, p: &PartFile| -> Result<Part, String> {
            let model = match p {
                PartFile::Building { zone, id, scale, turn } => {
                    let m = parts
                        .building(*zone, *id)?
                        .ok_or(format!("{name}: zone {zone}'s pack has no building {id}"))?;
                    transformed(&m, *scale, *turn)
                }
                PartFile::Piece { zone, map: m, materials, tiles, scale, turn } => {
                    let cut = cut_piece(&map(*zone, *m)?, materials, *tiles);
                    if cut.meshes.is_empty() {
                        return Err(format!("{name}: nothing of map file {m} in tiles {tiles:?}"));
                    }
                    transformed(&cut, *scale, *turn)
                }
                PartFile::Tree { zone, map: m, scale } => {
                    let tree =
                        crate::woods::cut_tree(&map(*zone, *m)?).map_err(|e| format!("{name}: {e}"))?;
                    transformed(&lone_tree(&tree), *scale, 0.0)
                }
                PartFile::Panel { picture, high } => panel(pic(picture)?, *high),
                PartFile::Bed { side, top } => bed(pic(side)?, pic(top)?),
                PartFile::Mound { rock, size } => mound(pic(rock)?, *size),
                PartFile::Tile { picture } => flat_tile(pic(picture)?),
            };
            if model.meshes.is_empty() {
                return Err(format!("{name}: no triangles"));
            }
            Ok(settle(model, p.own_shape()))
        };
        let mut part = |name: &String, p: &PartFile| {
            read_part(name, p).unwrap_or_else(|e| {
                problems.push(e);
                stand_in_part(name)
            })
        };
        let buildings = file.buildings.iter().map(|(name, p)| (name.clone(), part(name, p))).collect();
        let decorations = file.decorations.iter().map(|(name, p)| (name.clone(), part(name, p))).collect();
        Ok(Kit { grass: with_grid(&grass), cliff, rim, buildings, decorations, problems })
    }

    /// The built-in data file read from the ROM.
    pub fn read_default<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>) -> Result<Kit, String> {
        Kit::read(rom, &KitFile::parse(KIT_JSON)?)
    }

    /// The same kit made of plain shapes and colours (no ROM): the kinds of [`KIT_JSON`], each
    /// a box of about the game part's size.
    pub fn stand_ins() -> Kit {
        let file = KitFile::parse(KIT_JSON).expect("the built-in kit reads");
        let parts = |names: &BTreeMap<String, PartFile>| -> BTreeMap<String, Part> {
            names.keys().map(|name| (name.clone(), stand_in_part(name))).collect()
        };
        let (grass, cliff, rim) = stand_in_ground();
        Kit {
            grass: with_grid(&grass),
            cliff,
            rim,
            buildings: parts(&file.buildings),
            decorations: parts(&file.decorations),
            problems: Vec::new(),
        }
    }

    /// The fixed thing `name`.
    pub fn building(&self, name: &str) -> Option<&Part> {
        self.buildings.get(name)
    }

    /// The decoration kind `name`.
    pub fn decoration(&self, name: &str) -> Option<&Part> {
        self.decorations.get(name)
    }

    /// True when every part is a plain stand-in shape.
    pub fn is_stand_in(&self) -> bool {
        self.buildings.values().chain(self.decorations.values()).all(|p| p.stand_in)
    }

    /// The names of the parts drawn as stand-ins ([`Part::stand_in`]), buildings then
    /// decorations.
    pub fn stand_in_parts(&self) -> Vec<&str> {
        let all = self.buildings.iter().chain(&self.decorations);
        all.filter(|(_, p)| p.stand_in).map(|(name, _)| name.as_str()).collect()
    }
}

/// A cut tree's own pieces span its whole cell (2 tiles) across: its crowns are whole-cell
/// squares and its trunk two crossed planes through the middle. The lattice's neighbouring
/// trees leave smaller bits in the cell (a quarter of a crown, a plane along the cell's edge).
/// A triangle is the tree's when it spans at least this much of the cell (world units)…
pub const TREE_SPAN: f32 = 28.0;
/// …and, when it stands upright, lies within this of the middle.
pub const TREE_MIDDLE: f32 = 4.0;

/// A tree cut from a forest block ([`crate::woods::cut_tree`]: its 2 × 2-tile cell, middle at
/// 0) without the neighbours' bits that fall in its cell ([`TREE_SPAN`]): one tree, alone.
pub fn lone_tree(m: &Model) -> Model {
    let mut out = m.clone();
    for mesh in &mut out.meshes {
        let keep: Vec<u32> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|tri| {
                // a triangle with a corner past the end is dropped (a broken model)
                let Some(ps) =
                    tri.iter().map(|&k| mesh.positions.get(k as usize).copied()).collect::<Option<Vec<V3>>>()
                else {
                    return false;
                };
                let span = |a: usize| {
                    let (lo, hi) =
                        ps.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[a]), hi.max(p[a])));
                    (lo, hi, hi - lo)
                };
                let ((x0, x1, sx), (z0, z1, sz)) = (span(0), span(2));
                let near = |lo: f32, hi: f32| lo.abs().max(hi.abs()) <= TREE_MIDDLE;
                // lying (a crown or the shadow), upright along z through the middle, along x
                (sx >= TREE_SPAN && sz >= TREE_SPAN)
                    || (sz >= TREE_SPAN && near(x0, x1))
                    || (sx >= TREE_SPAN && near(z0, z1))
            })
            .flatten()
            .copied()
            .collect();
        mesh.indices = keep;
    }
    out.meshes.retain(|x| !x.indices.is_empty());
    out
}

/// `m` turned `turn` degrees (counter-clockwise from above) and grown `scale` times.
fn transformed(m: &Model, scale: f32, turn: f32) -> Model {
    let (s, c) = turn.to_radians().sin_cos();
    let mut out = m.clone();
    for mesh in &mut out.meshes {
        for p in &mut mesh.positions {
            *p = [scale * (c * p[0] + s * p[2]), scale * p[1], scale * (-s * p[0] + c * p[2])];
        }
        for n in &mut mesh.normals {
            *n = [c * n[0] + s * n[2], n[1], -s * n[0] + c * n[2]];
        }
    }
    out
}

/// The stand-in for part `name`: a plain box of about the game part's size and colour.
fn stand_in_part(name: &str) -> Part {
    let (w, d, h, colour): (f32, f32, f32, [u8; 3]) = match name {
        "house" => (5.0, 5.0, 60.0, [196, 120, 96]),
        "well" => (3.0, 3.0, 22.0, [150, 160, 176]),
        "tree" => (1.6, 1.6, 52.0, [52, 120, 70]),
        "farm" => (4.0, 5.0, 4.0, [120, 84, 56]),
        "mine" => (3.0, 3.0, 30.0, [120, 104, 92]),
        "bench" => (2.0, 2.0, 16.0, [170, 130, 90]),
        "machine" => (2.0, 1.0, 38.0, [196, 70, 64]),
        "fence" => (1.0, 0.15, 14.0, [236, 236, 236]),
        "lamp" => (0.3, 0.3, 40.0, [60, 90, 70]),
        "flowers" => (0.8, 0.8, 5.0, [230, 120, 160]),
        "path" => (1.0, 1.0, 0.5, [222, 196, 140]),
        _ => (1.0, 1.0, 12.0, [180, 180, 180]),
    };
    settle(plain_box(name, w * TILE_UNITS, d * TILE_UNITS, h, colour), true)
}

/// The stand-in ground pictures: grass (without the grid), the sides, the rim band.
fn stand_in_ground() -> (Texture, Texture, Texture) {
    let grass = super::place::picture("grass", 32, 32, |x, y| {
        let n = super::place::hash01((x * 32 + y) as u32, 7);
        let k = ((n - 0.5) * 16.0) as i32;
        [(86 + k) as u8, (150 + k) as u8, (78 + k / 2) as u8, 255]
    });
    let earth = |name: &str, top: bool| {
        super::place::picture(name, 16, 16, move |x, y| {
            let k = ((super::place::hash01((x * 16 + y) as u32, 3) - 0.5) * 20.0) as i32;
            if top && y < 5 {
                [(80 + k) as u8, (140 + k) as u8, 70, 255]
            } else {
                [(112 + k) as u8, (86 + k) as u8, (70 + k) as u8, 255]
            }
        })
    };
    (grass, earth("cliff", false), earth("rim", true))
}

/// The box round a model's corners (min, max), `None` when it has none.
pub fn extent(m: &Model) -> Option<(V3, V3)> {
    let mut it = m.meshes.iter().flat_map(|x| &x.positions).peekable();
    it.peek()?;
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in it {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    Some((lo, hi))
}

/// How far above the grass a part's lowest point stands, world units: flat things (a path, a
/// plot's soil, a building's shadow) would flicker against the grass at the same height.
pub const LIFT: f32 = 0.6;

/// A part from a model: moved so its footprint's middle is at x = z = 0 and its lowest point at
/// y = [`LIFT`], its footprint the whole tiles it covers (at least one).
fn settle(mut m: Model, stand_in: bool) -> Part {
    let Some((lo, hi)) = extent(&m) else {
        return Part { model: m, footprint: (1, 1), high: 0.0, stand_in };
    };
    let mid = [(lo[0] + hi[0]) / 2.0, lo[1] - LIFT, (lo[2] + hi[2]) / 2.0];
    for mesh in &mut m.meshes {
        for p in &mut mesh.positions {
            *p = [p[0] - mid[0], p[1] - mid[1], p[2] - mid[2]];
        }
    }
    // a hair under a whole tile still counts as that tile (a 2-tile tree is 2.0 + rounding)
    let tiles = |a: f32| (((a / TILE_UNITS) - 0.05).ceil().max(1.0)) as u16;
    Part { footprint: (tiles(hi[0] - lo[0]), tiles(hi[2] - lo[2])), high: hi[1] - lo[1], model: m, stand_in }
}

/// The triangles of `materials` (all when empty) of a block model whose middles lie in the tile
/// box (x0, z0, x1, z1), with only the materials and pictures they use.
pub fn cut_piece(m: &Model, materials: &[String], tiles: [f32; 4]) -> Model {
    let t = TILE_UNITS;
    let inside =
        |p: V3| p[0] >= tiles[0] * t && p[0] <= tiles[2] * t && p[2] >= tiles[1] * t && p[2] <= tiles[3] * t;
    let mut out = Model::default();
    let mut material_of: HashMap<usize, usize> = HashMap::new();
    let mut texture_of: HashMap<usize, usize> = HashMap::new();
    for mesh in &m.meshes {
        let Some(mat) = m.materials.get(mesh.material) else { continue };
        if !materials.is_empty() && !materials.contains(&mat.name) {
            continue;
        }
        let mut cut = Mesh { material: 0, ..Default::default() };
        let mut index_of: HashMap<u32, u32> = HashMap::new();
        for tri in mesh.indices.as_chunks::<3>().0 {
            // a triangle with a corner past the end is left out (a broken model)
            let Some(ps) =
                tri.iter().map(|&i| mesh.positions.get(i as usize).copied()).collect::<Option<Vec<V3>>>()
            else {
                continue;
            };
            let middle =
                [(ps[0][0] + ps[1][0] + ps[2][0]) / 3.0, 0.0, (ps[0][2] + ps[1][2] + ps[2][2]) / 3.0];
            if !inside(middle) {
                continue;
            }
            for &i in tri {
                let next = index_of.len() as u32;
                let k = *index_of.entry(i).or_insert_with(|| {
                    let i = i as usize;
                    cut.positions.push(mesh.positions[i]);
                    if let Some(n) = mesh.normals.get(i) {
                        cut.normals.push(*n);
                    }
                    if let Some(uv) = mesh.uvs.get(i) {
                        cut.uvs.push(*uv);
                    }
                    if let Some(c) = mesh.colors.get(i) {
                        cut.colors.push(*c);
                    }
                    next
                });
                cut.indices.push(k);
            }
        }
        if cut.indices.is_empty() {
            continue;
        }
        let next = out.materials.len();
        cut.material = *material_of.entry(mesh.material).or_insert_with(|| {
            let mut mat = mat.clone();
            // (a picture number past the model's pictures: drawn untextured)
            mat.texture = mat.texture.and_then(|tex| {
                let picture = m.textures.get(tex)?;
                let n = out.textures.len();
                Some(*texture_of.entry(tex).or_insert_with(|| {
                    out.textures.push(picture.clone());
                    n
                }))
            });
            out.materials.push(mat);
            next
        });
        out.meshes.push(cut);
    }
    out
}

/// A copy of a picture scaled to 32 × 32 with the grid's lines (its left and top edges a little
/// darker): one repeat a tile, so the tiles show.
fn with_grid(t: &Texture) -> Texture {
    let n = 32;
    super::place::picture(&format!("{} grid", t.name), n, n, |x, y| {
        let (sx, sy) = (x * t.width.max(1) / n, y * t.height.max(1) / n);
        let i = (sy * t.width + sx) * 4;
        let px = t.rgba.get(i..i + 4).map_or([0, 0, 0, 255], |p| [p[0], p[1], p[2], 255]);
        let k = if x == 0 || y == 0 { GRID_DARK } else { 1.0 };
        [(px[0] as f32 * k) as u8, (px[1] as f32 * k) as u8, (px[2] as f32 * k) as u8, 255]
    })
}

/// One quad: its corners, its normal and its corners' picture coordinates.
type Quad = ([V3; 4], V3, [[f32; 2]; 4]);

/// A model of quads, all with one picture.
fn quads(name: &str, pic: Texture, faces: &[Quad], colour: [f32; 4]) -> Model {
    let mut m = Mesh { material: 0, ..Default::default() };
    for (corners, n, uvs) in faces {
        let base = m.positions.len() as u32;
        for (c, uv) in corners.iter().zip(uvs) {
            m.positions.push(*c);
            m.normals.push(*n);
            m.uvs.push(*uv);
            m.colors.push(colour);
        }
        m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    let material = Material { name: name.into(), texture: Some(0), ..Default::default() };
    Model { meshes: vec![m], materials: vec![material], textures: vec![pic] }
}

/// A box `w` × `d` (world units, centred) and `h` high: four sides and a top, the sides a
/// little darker. Its picture repeats every tile.
fn box_faces(w: f32, d: f32, h: f32) -> Vec<Quad> {
    let (x0, x1, z0, z1) = (-w / 2.0, w / 2.0, -d / 2.0, d / 2.0);
    let t = TILE_UNITS;
    let uv = |a: f32, b: f32| [[0.0, b / t], [a / t, b / t], [a / t, 0.0], [0.0, 0.0]];
    vec![
        ([[x0, 0.0, z1], [x1, 0.0, z1], [x1, h, z1], [x0, h, z1]], [0.0, 0.0, 1.0], uv(w, h)),
        ([[x1, 0.0, z0], [x0, 0.0, z0], [x0, h, z0], [x1, h, z0]], [0.0, 0.0, -1.0], uv(w, h)),
        ([[x0, 0.0, z0], [x0, 0.0, z1], [x0, h, z1], [x0, h, z0]], [-1.0, 0.0, 0.0], uv(d, h)),
        ([[x1, 0.0, z1], [x1, 0.0, z0], [x1, h, z0], [x1, h, z1]], [1.0, 0.0, 0.0], uv(d, h)),
        ([[x0, h, z1], [x1, h, z1], [x1, h, z0], [x0, h, z0]], [0.0, 1.0, 0.0], uv(w, d)),
    ]
}

/// A plain coloured box (a stand-in).
fn plain_box(name: &str, w: f32, d: f32, h: f32, colour: [u8; 3]) -> Model {
    let pic = super::place::picture(name, 2, 2, |_, _| [colour[0], colour[1], colour[2], 255]);
    quads(name, pic, &box_faces(w, d, h), [1.0; 4])
}

/// A fence panel: one tile along x, `high` tiles up, through the tile's middle (both sides
/// drawn: a material's default).
fn panel(pic: Texture, high: f32) -> Model {
    let (h, w) = (high * TILE_UNITS, TILE_UNITS / 2.0);
    let face = (
        [[-w, 0.0, 0.0], [w, 0.0, 0.0], [w, h, 0.0], [-w, h, 0.0]],
        [0.0, 0.0, 1.0],
        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    );
    quads("fence", pic, &[face], [1.0; 4])
}

/// A raised flower bed: 0.8 of a tile square, a quarter of a tile high, `side` round it and
/// `top` (the flowers) over it.
fn bed(side: Texture, top: Texture) -> Model {
    let s = 0.8 * TILE_UNITS;
    let h = 0.25 * TILE_UNITS;
    let faces = box_faces(s, s, h);
    let mut m = quads("bed side", side, &faces[..4], [0.9, 0.9, 0.9, 1.0]);
    let (corners, n, _) = faces[4];
    // the flowers: the whole picture over the top, a hair above the sides' top edge
    let lifted = corners.map(|c| [c[0], c[1] + 0.3, c[2]]);
    merge(
        &mut m,
        quads("bed top", top, &[(lifted, n, [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])], [1.0; 4]),
    );
    m
}

/// Adds `b`'s meshes, materials and pictures to `a` (their numbers moved past `a`'s).
fn merge(a: &mut Model, b: Model) {
    let (moff, toff) = (a.materials.len(), a.textures.len());
    a.textures.extend(b.textures);
    a.materials.extend(b.materials.into_iter().map(|mut m| {
        m.texture = m.texture.map(|t| t + toff);
        m
    }));
    a.meshes.extend(b.meshes.into_iter().map(|mut x| {
        x.material += moff;
        x
    }));
}

/// A rocky mound `size` tiles square with a dark mouth on its south side (the mine: the game
/// has no cave mouth that stands alone).
fn mound(rock: Texture, size: u16) -> Model {
    let r = size as f32 * TILE_UNITS / 2.0;
    let h = r * 0.9;
    const AROUND: usize = 16;
    const RINGS: usize = 5;
    let mut mesh = Mesh { material: 0, ..Default::default() };
    for j in 0..=RINGS {
        let a = j as f32 / RINGS as f32 * std::f32::consts::FRAC_PI_2;
        let (ring, y) = (a.cos(), a.sin() * h);
        for k in 0..=AROUND {
            let b = k as f32 / AROUND as f32 * std::f32::consts::TAU;
            let wob = 1.0 + 0.08 * (b * 3.0 + j as f32).sin();
            let (x, z) = (b.cos() * r * ring * wob, b.sin() * r * ring * wob);
            mesh.positions.push([x, y, z]);
            mesh.normals.push(crate::vec3::norm([x / r, y / h, z / r]));
            mesh.uvs.push([k as f32 / 4.0, j as f32 / 2.0]);
            mesh.colors.push([1.0; 4]);
        }
    }
    let w = (AROUND + 1) as u32;
    for j in 0..RINGS as u32 {
        for k in 0..AROUND as u32 {
            let a = j * w + k;
            mesh.indices.extend_from_slice(&[a, a + w, a + w + 1, a, a + w + 1, a + 1]);
        }
    }
    let mut m = Model {
        meshes: vec![mesh],
        materials: vec![Material { name: "mound".into(), texture: Some(0), ..Default::default() }],
        textures: vec![rock],
    };
    // the mouth: a dark arch standing just out of the mound's south side
    let dark = super::place::picture("mouth", 2, 2, |_, _| [24, 20, 26, 255]);
    let (mw, mh, z) = (r * 0.8, h * 0.5, r * 1.02);
    let mouth = quads(
        "mouth",
        dark,
        &[(
            [[-mw / 2.0, 0.0, z], [mw / 2.0, 0.0, z], [mw / 2.0, mh, z], [-mw / 2.0, mh, z]],
            [0.0, 0.0, 1.0],
            [[0.0; 2]; 4],
        )],
        [1.0; 4],
    );
    merge(&mut m, mouth);
    m
}

/// A flat tile (lifted off the grass by [`settle`]).
fn flat_tile(pic: Texture) -> Model {
    let w = TILE_UNITS / 2.0;
    let y = 0.0;
    let face = (
        [[-w, y, w], [w, y, w], [w, y, -w], [-w, y, -w]],
        [0.0, 1.0, 0.0],
        [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
    );
    quads("tile", pic, &[face], [1.0; 4])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_file_reads_and_names_every_fixed_thing() {
        let f = KitFile::parse(KIT_JSON).unwrap();
        for k in ["house", "well", "tree", "farm", "mine", "bench", "machine"] {
            assert!(f.buildings.contains_key(k), "{k}");
        }
        for k in ["fence", "lamp", "flowers", "path"] {
            assert!(f.decorations.contains_key(k), "{k}");
        }
        // a missing fixed thing or an unknown field is refused
        let without_house = KIT_JSON.replace("\"house\"", "\"hut\"");
        assert!(KitFile::parse(&without_house).is_err());
        let odd = KIT_JSON.replacen("\"ground\"", "\"colour\": 1, \"ground\"", 1);
        assert!(KitFile::parse(&odd).is_err());
    }

    #[test]
    fn stand_ins_settle_on_whole_tiles() {
        let k = Kit::stand_ins();
        assert!(k.is_stand_in());
        assert_eq!(k.building("house").unwrap().footprint, (5, 5));
        assert_eq!(k.decoration("lamp").unwrap().footprint, (1, 1));
        for p in k.buildings.values().chain(k.decorations.values()) {
            let (lo, hi) = extent(&p.model).unwrap();
            assert!((lo[1] - LIFT).abs() < 1e-4, "stands just above the grass");
            assert!(((lo[0] + hi[0]) / 2.0).abs() < 1e-3 && ((lo[2] + hi[2]) / 2.0).abs() < 1e-3, "centred");
        }
        // the grid's lines are drawn on the grass
        let g = &k.grass;
        assert!(g.rgba[1] < g.rgba[(33 * 4) + 1], "the edge is darker than the inside");
    }

    #[test]
    fn a_lone_tree_drops_its_neighbours_pieces() {
        let quad = |x0: f32, x1: f32, z0: f32, z1: f32| Mesh {
            positions: vec![[x0, 20.0, z0], [x0, 20.0, z1], [x1, 20.0, z1], [x1, 20.0, z0]],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Default::default()
        };
        // its whole-cell crown (cut as the game's are), and a quarter of a neighbour's in the cell's corner
        let m = Model {
            meshes: vec![quad(-16.0, 16.0, -16.0, 16.0), quad(0.0, 16.0, -16.0, 0.0)],
            ..Default::default()
        };
        let t = lone_tree(&m);
        assert_eq!(t.meshes.len(), 1);
        assert_eq!(t.meshes[0].indices.len(), 6);
        // the trunk's plane through the middle stays; a plane along the cell's edge goes
        let plane = |x: f32| Mesh {
            positions: vec![[x, 3.0, -16.0], [x, 3.0, 16.0], [x, 56.0, 16.0], [x, 56.0, -16.0]],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Default::default()
        };
        let t = lone_tree(&Model { meshes: vec![plane(0.0), plane(-16.0)], ..Default::default() });
        assert_eq!(t.meshes.len(), 1);
        assert_eq!(t.meshes[0].positions[0][0], 0.0);
    }

    #[test]
    fn a_piece_keeps_only_its_box_and_its_pictures() {
        // two quads of two materials, one at tile (1, 1) and one at (10, 10)
        let quad = |x: f32, mat: usize| Mesh {
            positions: vec![[x, 0.0, x], [x + 8.0, 0.0, x], [x + 8.0, 0.0, x + 8.0], [x, 0.0, x + 8.0]],
            uvs: vec![[0.0; 2]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: mat,
            ..Default::default()
        };
        let m = Model {
            meshes: vec![quad(16.0, 0), quad(160.0, 1)],
            materials: vec![
                Material { name: "a".into(), texture: Some(1), ..Default::default() },
                Material { name: "b".into(), texture: Some(0), ..Default::default() },
            ],
            textures: vec![
                Texture { name: "tb".into(), ..Default::default() },
                Texture { name: "ta".into(), ..Default::default() },
            ],
        };
        let cut = cut_piece(&m, &[], [0.5, 0.5, 2.0, 2.0]);
        assert_eq!(cut.meshes.len(), 1);
        assert_eq!(cut.meshes[0].indices.len(), 6);
        assert_eq!(cut.textures.len(), 1);
        assert_eq!(cut.textures[0].name, "ta");
        assert!(cut_piece(&m, &["b".to_string()], [0.5, 0.5, 2.0, 2.0]).meshes.is_empty());
        // a broken model (a corner past the end, a picture number past the pictures) is cut
        // without a panic: the broken triangle left out, the picture dropped
        let mut broken = m.clone();
        broken.meshes[0].indices.extend([0, 1, 99]);
        broken.materials[0].texture = Some(7);
        let cut = cut_piece(&broken, &[], [0.5, 0.5, 2.0, 2.0]);
        assert_eq!(cut.meshes[0].indices.len(), 6);
        assert!(cut.textures.is_empty() && cut.materials[0].texture.is_none());
        assert!(lone_tree(&broken).meshes.iter().all(|x| x.indices.len() % 3 == 0));
        let p = settle(cut, false);
        assert_eq!(p.footprint, (1, 1));
    }

    /// The built-in kit from the user's ROM: every part found, the lamp and fence a tile.
    /// Skipped without a ROM.
    #[test]
    fn the_kit_reads_from_the_rom() {
        let Some(path) = ndsfs::default_rom_path() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let rom = ndsfs::Rom::from_bytes(&bytes[..]).unwrap();
        let k = Kit::read_default(&rom).unwrap();
        assert!(!k.is_stand_in());
        for (name, p) in k.buildings.iter().chain(&k.decorations) {
            assert!(!p.model.meshes.is_empty(), "{name}");
            assert!(p.footprint.0 <= 8 && p.footprint.1 <= 8, "{name}: {:?}", p.footprint);
        }
        assert_eq!(k.decoration("lamp").unwrap().footprint, (1, 1));
        // the game has nothing for these: our shapes with the game's pictures
        assert_eq!(k.stand_in_parts(), ["mine", "fence", "flowers", "path"]);
        assert!(k.problems.is_empty(), "{:?}", k.problems);
        // a wrong number in the kit file: that part is its stand-in, the reason kept
        let mut file = KitFile::parse(KIT_JSON).unwrap();
        file.buildings
            .insert("machine".into(), PartFile::Building { zone: 427, id: 9999, scale: 1.0, turn: 0.0 });
        file.ground.rim.material = "no such picture".into();
        let k = Kit::read(&rom, &file).unwrap();
        assert!(k.building("machine").unwrap().stand_in);
        assert_eq!(k.problems.len(), 2, "{:?}", k.problems);
        assert!(k.problems.iter().any(|p| p.contains("9999")), "{:?}", k.problems);
        assert!(!k.building("house").unwrap().stand_in);
    }
}
