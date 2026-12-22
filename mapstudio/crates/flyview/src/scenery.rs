//! Scenery drawn only in a flight (an opening or a flythrough plan): the game's own far-away
//! mountain backdrop repeated in a ring round the town, and forest blocks laid past the zones'
//! edges, so the horizon is hills and woods instead of sky haze whichever way the camera looks.
//! Nothing new is drawn and nothing ROM-made is written: the file names map files, and their
//! models are read from the ROM (or Map Studio's source) when the flight is opened. Scenery is
//! only drawn: it has no tiles, nobody stands on it, and it never touches the game's own maps.
//!
//! # In the file (`"scenery"`, a timeline's or a plan's)
//!
//! ```json
//! "scenery": {
//!   "backdrop": { "map": 281, "materials": ["C12_yama001", "C12_yama003"],
//!                 "centre": [48, 720], "radius": 200, "count": 14, "scale": 4, "y": -8 },
//!   "forest": [ { "map": 9, "at": [0, 704], "y": 1 },
//!               { "map": 9, "at": [64, 704], "y": 1, "turn": 90 } ]
//! }
//! ```
//!
//! - Every piece is a **map file** (`a/0/0/8`, as `mapmodel-tool info` / Map Studio number
//!   them) drawn with a **zone**'s texture set (and its buildings from that zone's pack);
//!   `zone` defaults to the flight's first zone, so the town's own palette draws the trees.
//!   `materials` (optional) keeps only those materials of the map's model (a name the model
//!   lacks is refused); none = the whole model. The flight's `hide` leaves materials out of the
//!   forest blocks as out of the zones' (map 9's `mori01s`, a dark patch in a clearing).
//! - `backdrop`: copies of the piece in a ring of `radius` tiles round `centre` (tiles x, z),
//!   `count` of them, each grown `scale` times (about its own middle; heights from the
//!   ground, 0) and lifted `y` tiles. The piece's **south side faces the ring's middle** (a
//!   backdrop is made to be seen from the south, as the game's camera looks north); `turn`
//!   (degrees, default 0) turns the whole ring. Triangles lying flatter than 60° from upright
//!   are left out (made for the game's low camera, they smear from above). Map 281's
//!   `C12_yama*` (Route 19's mountains: walls at the block's north edge) is the one the
//!   openings use.
//! - `forest`: whole blocks laid with their top-left corner on tile `at` (x, z), lifted `y`
//!   tiles, turned `turn` degrees (0, 90, 180 or 270; counter-clockwise seen from above, as
//!   buildings) about the block's middle. A forest block may not lie over one of the zones'
//!   own blocks ([`overlaps`]: scenery goes **past** the town's edges).
//!
//! - `woods` (optional, [`crate::woods`]): the forest blocks' trees taken out and laid over
//!   their squares again as copies of one cut tree (spacing, jitter, turn, sizes, thinning).
//!
//! - `water` (optional): the zones' see-through water materials (Route 19's pond `ike01`).
//!   Whenever there is scenery the reader lays a lit pond bed under them ([`crate::water`]: the
//!   water's own picture, darker toward the middle), so a pond reads as water and not as the
//!   scenery past it.
//!
//! - `hills` (optional, [`crate::hills`]): the forest blocks' ground stepped into terraces with
//!   cliffs, ledges and flower patches, level by the town and higher further out; the trees
//!   stand on the plateaus.
//!
//! - `clearings` (optional, [`crate::clearings`]): open patches of grass in the woods.
//!
//! - `shore` (tiles, optional, default 0): no tree of the woods within this far of the water
//!   named in `water`, so the ponds lie in open grass.
//!
//! - `roof` (optional, [`crate::roof`]): a cave's ceiling over the zones' blocks, with
//!   stalactites hanging from it and stalagmites on the rock beside the ways.
//!
//! The copies of one map file become **one** model (positions in the world, origin 0), so its
//! pictures are uploaded once whatever the count; each model keeps only the materials and
//! pictures its meshes use ([`prune`]).

use crate::clearings::{Clearing, Clearings};
use crate::hills::{Hills, Picture, Pictures, Terraces};
use crate::model::{Mesh, Model, BLOCK_TILES, TILE_UNITS};
use crate::scene::Block;
use crate::town::Town;
use crate::woods::{Square, Woods};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::Arc;

/// At most this many copies in a ring, and this many forest blocks (a guard against a typo
/// drawing thousands).
pub const MAX_PIECES: usize = 64;
/// A ring's radius (tiles) at most: inside the camera's far plane (12000 units = 750 tiles)
/// with room for the camera to move off the ring's middle.
pub const MAX_RADIUS: f32 = 560.0;
/// A backdrop's `scale` at most.
pub const MAX_SCALE: f32 = 16.0;
/// A backdrop's triangles lean back at most this far from upright (degrees); flatter ones are
/// left out ([`standing`]).
pub const MAX_LEAN_DEG: f32 = 60.0;
/// A `shore` at most (tiles).
pub const MAX_SHORE: f32 = 32.0;

/// The scenery of a flight.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Scenery {
    /// The far mountains, in a ring.
    #[serde(default)]
    pub backdrop: Option<Backdrop>,
    /// Forest blocks past the town's edges.
    #[serde(default)]
    pub forest: Vec<Forest>,
    /// The forest blocks' trees scattered instead of in the game's rows ([`crate::woods`]).
    #[serde(default)]
    pub woods: Option<Woods>,
    /// The zones' see-through water materials, a pond bed laid under them ([`crate::water`]).
    #[serde(default)]
    pub water: Vec<String>,
    /// The forest blocks' ground stepped into terraces past the town ([`crate::hills`]).
    #[serde(default)]
    pub hills: Option<Hills>,
    /// Open patches in the woods ([`crate::clearings`]).
    #[serde(default)]
    pub clearings: Option<Clearings>,
    /// No tree of the woods within this many tiles of the `water` (0 = trees up to it).
    #[serde(default)]
    pub shore: f32,
    /// A cave's roof over the zones' blocks ([`crate::roof`]).
    #[serde(default)]
    pub roof: Option<crate::roof::Roof>,
}

/// Copies of a far-away backdrop in a ring round the town.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Backdrop {
    /// The map file whose model holds the backdrop.
    pub map: u32,
    /// The zone whose texture set draws it (default: the flight's first zone).
    #[serde(default)]
    pub zone: Option<u32>,
    /// The materials kept (none = all).
    #[serde(default)]
    pub materials: Vec<String>,
    /// The ring's middle (tiles x, z).
    pub centre: [f32; 2],
    /// From the middle to each copy's middle (tiles).
    pub radius: f32,
    /// How many copies.
    pub count: usize,
    /// How much bigger each copy is drawn.
    #[serde(default = "one")]
    pub scale: f32,
    /// Lifted by this many tiles (below 0: lowered).
    #[serde(default)]
    pub y: f32,
    /// The whole ring turned by this many degrees.
    #[serde(default)]
    pub turn: f32,
}

fn one() -> f32 {
    1.0
}

/// One forest block.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Forest {
    /// The map file.
    pub map: u32,
    /// The zone whose texture set draws it (default: the flight's first zone).
    #[serde(default)]
    pub zone: Option<u32>,
    /// The materials kept (none = all).
    #[serde(default)]
    pub materials: Vec<String>,
    /// Where its top-left corner goes (tiles x, z).
    pub at: [f32; 2],
    /// Lifted by this many tiles.
    #[serde(default)]
    pub y: f32,
    /// Turned about its middle, degrees: 0, 90, 180 or 270.
    #[serde(default)]
    pub turn: u16,
}

impl Scenery {
    /// What's wrong with it without the ROM, as sentences (empty = fine).
    pub fn problems(&self) -> Vec<String> {
        let mut out = self.roof.as_ref().map_or_default(crate::roof::Roof::problems);
        if let Some(b) = &self.backdrop {
            if b.count == 0 || b.count > MAX_PIECES {
                out.push(format!("scenery: the backdrop's count must be 1 .. {MAX_PIECES}"));
            }
            if !(b.radius > 0.0 && b.radius <= MAX_RADIUS) {
                out.push(format!(
                    "scenery: the backdrop's radius must be above 0 and at most {MAX_RADIUS} tiles"
                ));
            }
            if !(b.scale > 0.0 && b.scale <= MAX_SCALE) {
                out.push(format!("scenery: the backdrop's scale must be above 0 and at most {MAX_SCALE}"));
            }
        }
        if self.forest.len() > MAX_PIECES {
            out.push(format!("scenery: at most {MAX_PIECES} forest blocks"));
        }
        for (i, f) in self.forest.iter().enumerate() {
            if f.turn % 90 != 0 || f.turn >= 360 {
                out.push(format!("scenery: forest {i} (map {}): turn must be 0, 90, 180 or 270", f.map));
            }
        }
        if let Some(w) = &self.woods {
            out.extend(w.problems());
        }
        if let Some(h) = &self.hills {
            out.extend(h.problems());
        }
        if let Some(c) = &self.clearings {
            out.extend(c.problems());
        }
        if !(0.0..=MAX_SHORE).contains(&self.shore) {
            out.push(format!("scenery: the shore must be 0 .. {MAX_SHORE} tiles"));
        } else if self.shore > 0.0 && self.water.is_empty() {
            out.push("scenery: a shore needs the water it is round (\"water\")".into());
        }
        out
    }

    /// The scenery's models, placed in the world (origin 0): one per map file and zone, all
    /// its copies in it, one mesh per material. `model_of(map, zone)` reads a map file's model
    /// as `zone` draws it (block corner 0, as [`crate::scene::Block::model`]); `default_zone` =
    /// the flight's first zone; `hide` = the flight's hidden materials, left out of the forest
    /// too (the backdrop picks its own); `town` = the zones' blocks (the hills start level with
    /// their footprint, the clearings keep off it, the shore is round their water). Refuses a
    /// map without a model, a material its model lacks and water no zone draws.
    pub fn models<'a>(
        &'a self,
        default_zone: u32,
        hide: &[String],
        town: &[Block],
        mut model_of: impl FnMut(u32, u32) -> Result<Option<Model>, String>,
    ) -> Result<Vec<Arc<Model>>, String> {
        let mut read = |map: u32, zone: Option<u32>, keep: &[String]| {
            let m = model_of(map, zone.unwrap_or(default_zone))?
                .ok_or(format!("scenery: map file {map} has no model"))?;
            only_materials(m, keep).map_err(|e| format!("scenery: map file {map}: {e}"))
        };
        let mut out: Vec<Model> = Vec::new();
        // the ring: one piece, its copies merged, its light baked in (the backdrop picks its
        // own materials: the flight's `hide` is not applied)
        if let Some(b) = &self.backdrop {
            let piece = read(b.map, b.zone, &b.materials)?;
            let piece = Piece::of(piece);
            let mut ring = empty_like(&piece.model);
            for k in 0..b.count {
                merge(&mut ring, b.copy(&piece, k));
            }
            bake_light(&mut ring);
            out.push(ring);
        }
        let footprint = Town::of(town, hide);
        let squares = self.squares();
        let clearings: Vec<Clearing> =
            self.clearings.as_ref().map_or_default(|c| c.place(&footprint, &squares));
        // Rust note: `Option::map` turns `Some(hills)` into `Some(Terraces)` and leaves `None`
        // alone.
        let terraces = self.hills.as_ref().map(|h| Terraces::new(h, &footprint, &squares, &clearings));
        // the forest: blocks of the same map file, zone and materials share one model.
        // Rust note: a `Vec` kept in the file's order, so the same file always gives the same
        // models in the same order (a `HashMap` wouldn't).
        let mut forest: Vec<Shared<'a>> = Vec::new();
        for f in &self.forest {
            let key = (f.map, f.zone, f.materials.as_slice());
            let i = match forest.iter().position(|s| s.key == key) {
                Some(i) => i,
                None => {
                    let m = read(f.map, f.zone, &f.materials)?;
                    // the flight's hidden materials stay hidden in the forest too
                    let piece = if hide.is_empty() { m } else { crate::model::without_materials(&m, hide) };
                    // with woods the trees are scattered instead: the block keeps its ground
                    let mut piece =
                        if self.woods.is_some() { crate::woods::without_trees(&piece) } else { piece };
                    let placed = empty_like(&piece);
                    let ground = ForestGround::of(&piece);
                    // on terraces the grass is the terraces' own: the block keeps the rest
                    if let Some(g) = ground.filter(|_| terraces.is_some()) {
                        piece.meshes.retain(|m| m.material != g.material);
                    }
                    forest.push(Shared { key, piece, placed, ground });
                    forest.len() - 1
                }
            };
            let s = &mut forest[i];
            let meshes = f.place(&s.piece);
            // the rest (signs, shadows) stands on the terraces, piece by piece
            let meshes = match &terraces {
                Some(t) => t.settle(meshes),
                None => meshes,
            };
            merge(&mut s.placed, meshes);
        }
        let terraced = match (&self.hills, &terraces) {
            (Some(h), Some(t)) => Some(t.model(&self.terrace_pictures(h, &forest, town)?)),
            _ => None,
        };
        out.extend(forest.into_iter().map(|s| s.placed).filter(|m| !m.meshes.is_empty()));
        out.extend(terraced);
        if let Some(w) = &self.woods {
            let open = Open {
                clearings,
                water: if self.shore > 0.0 {
                    crate::water::triangles(town, &self.water)?
                } else {
                    Vec::new()
                },
                shore: self.shore * TILE_UNITS,
            };
            out.extend(self.woods_models(w, hide, &mut read, terraces.as_ref(), &open)?);
        }
        if let Some(r) = &self.roof {
            out.push(r.model(town, |name| zone_material(town, name, "the roof's"))?);
        }
        Ok(out
            .into_iter()
            .map(|mut m| {
                prune(&mut m);
                Arc::new(m)
            })
            .collect())
    }

    /// The pictures the terraces are drawn with: the first forest block's ground for the grass
    /// (an error when no forest block has flat ground), the rest the zones' own materials.
    fn terrace_pictures(&self, h: &Hills, forest: &[Shared], town: &[Block]) -> Result<Pictures, String> {
        let (s, g) = forest
            .iter()
            .find_map(|s| s.ground.map(|g| (s, g)))
            .ok_or("scenery: the hills need a forest block with flat ground")?;
        let mat = s.piece.materials.get(g.material).cloned().unwrap_or_default();
        let pic = mat.texture.and_then(|k| s.piece.textures.get(k).cloned());
        let named = |name: &str| zone_material(town, name, "the hills'");
        Ok(Pictures {
            grass: (mat, pic),
            ground: (g.y, g.colour),
            cliff: named(&h.cliff)?,
            rim: named(&h.rim)?,
            face: h.ledges.as_ref().map(|l| named(&l.face)).transpose()?,
            decal: h.decals.as_ref().map(|d| named(&d.material)).transpose()?,
        })
    }

    /// The forest blocks' squares (for the woods, the terraces and the clearings).
    fn squares(&self) -> Vec<Square> {
        self.forest.iter().map(|f| Square { at: f.at, y: f.y }).collect()
    }

    /// The woods over the forest blocks: one model per kind of tree, every tree of that kind
    /// in it, standing on the `terraces`' plateaus (none where a cliff or a ledge would cut
    /// through it), none where the ground is kept `open`.
    fn woods_models(
        &self,
        w: &Woods,
        hide: &[String],
        read: &mut impl FnMut(u32, Option<u32>, &[String]) -> Result<Model, String>,
        terraces: Option<&Terraces>,
        open: &Open,
    ) -> Result<Vec<Model>, String> {
        let mut kinds = Vec::new();
        for k in &w.trees {
            let m = read(k.map, k.zone, &[])?;
            let m = if hide.is_empty() { m } else { crate::model::without_materials(&m, hide) };
            kinds.push(
                crate::woods::cut_tree(&m).map_err(|e| format!("scenery: woods: map file {}: {e}", k.map))?,
            );
        }
        // how far each kind's crown reaches at size 1 (units)
        let reach: Vec<f32> = kinds.iter().map(crate::woods::reach).collect();
        let mut placed: Vec<Model> = kinds.iter().map(empty_like).collect();
        for tree in w.scatter(&self.squares()) {
            if open.keeps(tree.at[0], tree.at[2]) {
                continue;
            }
            let mut meshes = crate::woods::place(&kinds[tree.kind], &tree);
            if let Some(t) = terraces {
                let middle = [tree.at[0], tree.at[2]];
                if !t.stand(&mut meshes, middle, reach[tree.kind] * tree.size) {
                    continue;
                }
            }
            merge(&mut placed[tree.kind], meshes);
        }
        Ok(placed.into_iter().filter(|m| !m.meshes.is_empty()).collect())
    }
}

/// Forest blocks sharing one model: their map file, zone and materials kept (`key`), the block
/// as read (`piece`), every copy of it placed in the world (`placed`), and its ground (for the
/// hills' walls).
struct Shared<'a> {
    key: (u32, Option<u32>, &'a [String]),
    piece: Model,
    placed: Model,
    ground: Option<ForestGround>,
}

/// Where the woods keep the ground open: the clearings, and round the water (`shore` units
/// from its triangles, world units).
struct Open {
    clearings: Vec<Clearing>,
    water: Vec<[[f32; 3]; 3]>,
    shore: f32,
}

impl Open {
    /// Whether no tree stands at (x, z) (world units).
    fn keeps(&self, x: f32, z: f32) -> bool {
        self.clearings.iter().any(|c| c.covers(x / TILE_UNITS, z / TILE_UNITS))
            || crate::water::near(&self.water, x, z, self.shore)
    }
}

/// A forest block's ground: its material, its height in the block (units) and its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ForestGround {
    /// The material (an index into the block's model's).
    material: usize,
    /// How high the ground lies in the block (units).
    y: f32,
    /// Its corners' colour.
    colour: [f32; 4],
}

impl ForestGround {
    /// The ground of a block's model: the material with the most flat area facing up; `None`
    /// when nothing lies flat.
    fn of(m: &Model) -> Option<ForestGround> {
        let mut best: Option<(f32, ForestGround)> = None;
        for mesh in &m.meshes {
            let mut area = 0.0;
            for t in mesh.indices.as_chunks::<3>().0 {
                let p = |i: u32| mesh.positions.get(i as usize).copied().unwrap_or_default();
                let n = crate::vec3::cross(
                    crate::vec3::sub(p(t[1]), p(t[0])),
                    crate::vec3::sub(p(t[2]), p(t[0])),
                );
                let len = crate::vec3::dot(n, n).sqrt();
                if len > 0.0 && n[1] / len > 0.9 {
                    area += len / 2.0;
                }
            }
            if area > 0.0 && best.is_none_or(|(a, _)| area > a) {
                let y = mesh.positions.first().map_or(0.0, |p| p[1]);
                let colour = mesh.colors.first().copied().unwrap_or([1.0; 4]);
                best = Some((area, ForestGround { material: mesh.material, y, colour }));
            }
        }
        best.map(|(_, g)| g)
    }
}

/// A zone material by name, with its picture, from the zones' blocks (blocks in order); an
/// error names it (as `whose` material: "the hills'") when no block draws it.
fn zone_material(blocks: &[Block], name: &str, whose: &str) -> Result<Picture, String> {
    blocks
        .iter()
        .filter_map(|b| b.model.as_ref())
        .find_map(|m| {
            let mat = m.materials.iter().find(|x| x.name == name)?;
            Some((mat.clone(), mat.texture.and_then(|t| m.textures.get(t).cloned())))
        })
        .ok_or(format!("scenery: {whose} {name}: no zone draws that material"))
}

/// The materials and pictures no mesh of `m` uses left out, the meshes' and materials' numbers
/// changed to match: a model uploads every picture it holds, used or not (a forest block or a
/// cut tree comes with its whole zone's set).
fn prune(m: &mut Model) {
    let used: BTreeSet<usize> = m.meshes.iter().map(|x| x.material).collect();
    // each old material's new number (`None` = left out)
    let mut renumber = vec![None; m.materials.len()];
    let mut materials = Vec::new();
    for (k, mat) in m.materials.iter().enumerate() {
        if used.contains(&k) {
            renumber[k] = Some(materials.len());
            materials.push(mat.clone());
        }
    }
    for mesh in &mut m.meshes {
        // a number past the list stays past it (drawn with the default material, as before)
        mesh.material = renumber.get(mesh.material).copied().flatten().unwrap_or(materials.len());
    }
    let pictures: BTreeSet<usize> = materials.iter().filter_map(|x| x.texture).collect();
    let mut renumber = vec![None; m.textures.len()];
    let mut textures = Vec::new();
    for (k, tex) in m.textures.iter().enumerate() {
        if pictures.contains(&k) {
            renumber[k] = Some(textures.len());
            textures.push(tex.clone());
        }
    }
    for mat in &mut materials {
        mat.texture = mat.texture.and_then(|k| renumber.get(k).copied().flatten());
    }
    m.materials = materials;
    m.textures = textures;
}

/// A backdrop's piece with what every copy needs worked out once: the middle of its box (x, z)
/// and each mesh's standing triangles ([`standing`]).
struct Piece {
    model: Model,
    middle: [f32; 2],
    standing: Vec<Vec<u32>>,
}

impl Piece {
    fn of(model: Model) -> Piece {
        let (lo, hi) = bounds(&model);
        let middle = [(lo[0] + hi[0]) * 0.5, (lo[2] + hi[2]) * 0.5];
        let standing = model.meshes.iter().map(standing).collect();
        Piece { model, middle, standing }
    }
}

/// A model with `m`'s materials and pictures and no meshes yet.
fn empty_like(m: &Model) -> Model {
    Model { meshes: Vec::new(), materials: m.materials.clone(), textures: m.textures.clone() }
}

/// `meshes` added to `into`, one mesh per material: a draw call each, however many copies.
fn merge(into: &mut Model, meshes: Vec<Mesh>) {
    for mesh in meshes {
        match into.meshes.iter_mut().find(|m| m.material == mesh.material) {
            Some(to) => append(to, mesh),
            None => into.meshes.push(mesh),
        }
    }
}

impl Backdrop {
    /// Copy `k` of the ring's: the piece (block corner 0) moved so its middle is at the
    /// origin, grown, turned so its south side faces the ring's middle, and set on the ring.
    fn copy(&self, piece: &Piece, k: usize) -> Vec<Mesh> {
        let [cx, cz] = piece.middle;
        let a = self.turn.to_radians() + std::f32::consts::TAU * k as f32 / self.count as f32;
        // `out` points from the ring's middle to this copy; the piece's north (-z) goes that
        // way, its east (+x) to the right of someone at the middle looking out
        let out = [a.cos(), a.sin()];
        let east = [-out[1], out[0]];
        let south = [-out[0], -out[1]];
        let middle = [
            (self.centre[0] + out[0] * self.radius) * TILE_UNITS,
            (self.centre[1] + out[1] * self.radius) * TILE_UNITS,
        ];
        let s = self.scale;
        let lift = self.y * TILE_UNITS;
        let turn = |x: f32, z: f32| [x * east[0] + z * south[0], x * east[1] + z * south[1]];
        piece
            .model
            .meshes
            .iter()
            .zip(&piece.standing)
            .map(|(mesh, standing)| {
                let mut mesh = Mesh { indices: standing.clone(), ..mesh.clone() };
                for p in &mut mesh.positions {
                    let [x, z] = turn((p[0] - cx) * s, (p[2] - cz) * s);
                    *p = [middle[0] + x, p[1] * s + lift, middle[1] + z];
                }
                for n in &mut mesh.normals {
                    let [x, z] = turn(n[0], n[2]);
                    *n = [x, n[1], z];
                }
                mesh
            })
            .collect()
    }
}

impl Forest {
    /// The block (`m`, block corner 0) turned about its middle and set at `at`, `y` up.
    fn place(&self, m: &Model) -> Vec<Mesh> {
        let half = BLOCK_TILES as f32 * TILE_UNITS / 2.0;
        let (s, c) = (self.turn as f32).to_radians().sin_cos();
        let (ox, oz) = (self.at[0] * TILE_UNITS + half, self.at[1] * TILE_UNITS + half);
        let lift = self.y * TILE_UNITS;
        // counter-clockwise from above with +z south, as buildings ([`crate::scene::Spot`])
        let turn = |x: f32, z: f32| [c * x + s * z, -s * x + c * z];
        m.meshes
            .iter()
            .map(|mesh| {
                let mut mesh = mesh.clone();
                for p in &mut mesh.positions {
                    let [x, z] = turn(p[0] - half, p[2] - half);
                    *p = [ox + x, p[1] + lift, oz + z];
                }
                for n in &mut mesh.normals {
                    let [x, z] = turn(n[0], n[2]);
                    *n = [x, n[1], z];
                }
                mesh
            })
            .collect()
    }
}

/// The forest blocks that lie over one of `blocks` (the zones' own) or over an earlier forest
/// block, as sentences: scenery goes past the town's edges, never on it, and one block a spot.
pub fn overlaps(scenery: &Scenery, blocks: &[Block]) -> Vec<String> {
    let n = BLOCK_TILES as f32;
    let mut out = Vec::new();
    for (i, f) in scenery.forest.iter().enumerate() {
        let [x, z] = f.at;
        let over = blocks.iter().find(|b| {
            let (bx, bz) = ((b.bx * BLOCK_TILES) as f32, (b.bz * BLOCK_TILES) as f32);
            x < bx + n && bx < x + n && z < bz + n && bz < z + n
        });
        if let Some(b) = over {
            out.push(format!(
                "scenery: forest {i} (map {} at ({x}, {z})) lies over zone {}'s block ({}, {}): put it past the town's edges",
                f.map, b.zone, b.bx, b.bz
            ));
        }
        // two forest blocks on one spot would flicker through each other
        let earlier = scenery.forest[..i].iter().position(|e| {
            let [ex, ez] = e.at;
            x < ex + n && ex < x + n && z < ez + n && ez < z + n
        });
        if let Some(j) = earlier {
            out.push(format!("scenery: forest {i} (map {} at ({x}, {z})) lies over forest {j}", f.map));
        }
    }
    out
}

/// The model with only the materials named in `keep` (all when `keep` is empty), the others'
/// meshes left out. A name the model lacks is an error.
fn only_materials(mut m: Model, keep: &[String]) -> Result<Model, String> {
    if keep.is_empty() {
        return Ok(m);
    }
    if let Some(missing) = keep.iter().find(|k| !m.materials.iter().any(|x| &x.name == *k)) {
        return Err(format!("no material {missing}"));
    }
    m.meshes.retain(|mesh| m.materials.get(mesh.material).is_some_and(|x| keep.contains(&x.name)));
    Ok(m)
}

/// `more`'s triangles added to `into` (same material). A list one of them lacks (normals,
/// pictures' corners, colours) is filled with "none" values (a zero normal = the face's own;
/// white), so every list stays one per corner.
fn append(into: &mut Mesh, more: Mesh) {
    let base = into.positions.len();
    let n = base + more.positions.len();
    let (had_n, had_uv, had_c) = (!into.normals.is_empty(), !into.uvs.is_empty(), !into.colors.is_empty());
    let (has_n, has_uv, has_c) = (!more.normals.is_empty(), !more.uvs.is_empty(), !more.colors.is_empty());
    if had_n || has_n {
        into.normals.resize(base, [0.0; 3]);
        into.normals.extend(more.normals);
        into.normals.resize(n, [0.0; 3]);
    }
    if had_uv || has_uv {
        into.uvs.resize(base, [0.0; 2]);
        into.uvs.extend(more.uvs);
        into.uvs.resize(n, [0.0; 2]);
    }
    if had_c || has_c {
        into.colors.resize(base, [1.0; 4]);
        into.colors.extend(more.colors);
        into.colors.resize(n, [1.0; 4]);
    }
    into.positions.extend(more.positions);
    into.indices.extend(more.indices.iter().map(|&i| i + base as u32));
}

/// Lit materials made unlit, the fixed light baked into their vertex colours as it falls on
/// their own normals turned up (as the town's ground is lit). A backdrop's normals point up (map
/// 281's walls: `NORMAL` (0, 1, 0)); the shaders turn a normal to face the eye, so a lit wall
/// rising past the eye's height would be lit below that line and dark above it.
fn bake_light(m: &mut Model) {
    for mesh in &mut m.meshes {
        if !m.materials.get(mesh.material).is_some_and(|x| x.lit) {
            continue;
        }
        let n = |i: usize| {
            let n = mesh
                .normals
                .get(i)
                .copied()
                .filter(|n| crate::vec3::dot(*n, *n) > 0.25)
                .unwrap_or([0.0, 1.0, 0.0]);
            if n[1] < 0.0 {
                crate::vec3::mul(n, -1.0)
            } else {
                n
            }
        };
        let k: Vec<f32> =
            (0..mesh.positions.len()).map(|i| crate::gl::shaders::host::fixed_light(n(i))).collect();
        mesh.colors.resize(mesh.positions.len(), [1.0; 4]);
        for (c, k) in mesh.colors.iter_mut().zip(k) {
            for v in &mut c[..3] {
                *v *= k;
            }
        }
    }
    for x in &mut m.materials {
        x.lit = false;
    }
}

/// A mesh's triangles that stand up (their face less than [`MAX_LEAN_DEG`] from upright): a
/// backdrop is made for the game's low camera, and its few lying pieces (map 281's `C12_yama001`
/// has a mountain picture lying almost flat in front of its wall) look like a smear from above.
fn standing(mesh: &Mesh) -> Vec<u32> {
    let up = MAX_LEAN_DEG.to_radians().sin();
    // Rust note: `as_chunks::<3>()` views the list as `[u32; 3]` triangles (and the rest).
    mesh.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|t| {
            let p = |i: u32| mesh.positions.get(i as usize).copied().unwrap_or_default();
            let n = crate::vec3::norm(crate::vec3::cross(
                crate::vec3::sub(p(t[1]), p(t[0])),
                crate::vec3::sub(p(t[2]), p(t[0])),
            ));
            n[1].abs() < up
        })
        .flatten()
        .copied()
        .collect()
}

/// The corners of the box round every point of a model (zeros for an empty one).
fn bounds(m: &Model) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for p in m.meshes.iter().flat_map(|x| &x.positions) {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if lo[0] > hi[0] {
        return ([0.0; 3], [0.0; 3]);
    }
    (lo, hi)
}

/// Every triangle of some models (what the scenery adds to a frame).
pub fn triangles(models: &[Arc<Model>]) -> usize {
    models.iter().flat_map(|m| &m.meshes).map(|x| x.indices.len() / 3).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Material, TileGrid, TileKind};

    /// A "block" with a wall (two triangles at its north edge, 10 units up) and a ground mesh.
    fn block() -> Model {
        let wall = Mesh {
            positions: vec![[0.0, 10.0, 0.0], [512.0, 10.0, 0.0], [512.0, 20.0, 0.0], [0.0, 20.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: 0,
            ..Default::default()
        };
        let ground = Mesh {
            positions: vec![[0.0, 0.0, 0.0], [512.0, 0.0, 512.0], [0.0, 0.0, 512.0]],
            indices: vec![0, 1, 2],
            material: 1,
            ..Default::default()
        };
        let mat = |n: &str| Material { name: n.into(), ..Default::default() };
        Model { meshes: vec![wall, ground], materials: vec![mat("yama"), mat("grass")], textures: Vec::new() }
    }

    fn parse(text: &str) -> Scenery {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_ring_faces_its_middle() {
        let s = parse(
            r#"{ "backdrop": { "map": 1, "materials": ["yama"], "centre": [10, 20], "radius": 100, "count": 4, "scale": 2, "y": -1 } }"#,
        );
        let mut asked = Vec::new();
        let models = s
            .models(427, &[], &[], |map, zone| {
                asked.push((map, zone));
                Ok(Some(block()))
            })
            .unwrap();
        assert_eq!(asked, [(1, 427)], "the flight's first zone draws it");
        assert_eq!(models.len(), 1, "one model for the whole ring");
        let ring = &models[0];
        assert_eq!(ring.meshes.len(), 1, "one mesh per material: the wall, the ground left out");
        let wall = &ring.meshes[0];
        assert_eq!((wall.positions.len(), wall.indices.len()), (16, 24), "the wall four times");
        let c = [10.0 * 16.0, 20.0 * 16.0];
        for k in 0..4 {
            let corners = &wall.positions[4 * k..4 * k + 4];
            let mid = corners.iter().fold([0.0f32; 3], |a, p| [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
            let mid = mid.map(|v| v / 4.0);
            let d = ((mid[0] - c[0]).powi(2) + (mid[2] - c[1]).powi(2)).sqrt();
            assert!((d - 1600.0).abs() < 0.5, "copy {k} on the ring: {d}");
            // grown twice from the ground, lowered a tile: 10..20 → 4..24
            assert!(corners.iter().all(|p| p[1] == 4.0 || p[1] == 24.0), "{corners:?}");
            // its south side (the normal) points back to the middle
            let n = wall.normals[4 * k];
            let to_mid = [(c[0] - mid[0]) / d, (c[1] - mid[2]) / d];
            assert!(n[0] * to_mid[0] + n[2] * to_mid[1] > 0.999, "copy {k} faces the middle");
        }
        // copy k's triangles use its own corners
        assert_eq!(&wall.indices[6..9], &[4, 5, 6]);
        // the first copy is east of the middle, its wall across the line out (along z)
        let w = &wall.positions[..4];
        assert!(w.iter().all(|p| (p[0] - w[0][0]).abs() < 1e-3), "{w:?}");
        assert!((w[1][2] - w[0][2]).abs() > 1000.0, "512 units wide, twice");
    }

    #[test]
    fn forest_blocks_are_turned_about_their_middle_and_share_a_model() {
        let s = parse(
            r#"{ "forest": [ { "map": 9, "zone": 6, "at": [64, 0], "y": 1 }, { "map": 9, "zone": 6, "at": [96, 0], "turn": 90 } ] }"#,
        );
        let models = s.models(427, &[], &[], |_, zone| Ok((zone == 6).then(block))).unwrap();
        assert_eq!(models.len(), 1, "the same block twice: one model");
        let m = &models[0];
        assert_eq!(m.meshes.len(), 2, "one mesh per material");
        // the first: moved 64 tiles east, a tile up
        assert_eq!(m.meshes[0].positions[0], [1024.0, 26.0, 0.0]);
        // the second turned a quarter (counter-clockwise from above): its north edge now runs
        // down its west side
        let w = &m.meshes[0].positions[4..];
        assert!(w.iter().all(|p| (p[0] - 1536.0).abs() < 1e-3), "{w:?}");
        assert!((m.meshes[0].normals[4][0] - 1.0).abs() < 1e-5, "its wall faces east now");
        // the flight's hidden materials stay out of the forest, not out of the backdrop
        let hide = ["yama".to_string()];
        let models = s.models(427, &hide, &[], |_, _| Ok(Some(block()))).unwrap();
        assert!(models[0].meshes.iter().all(|x| models[0].materials[x.material].name == "grass"));
        let ring = parse(
            r#"{ "backdrop": { "map": 1, "materials": ["yama"], "centre": [0, 0], "radius": 10, "count": 1 } }"#,
        );
        assert_eq!(ring.models(427, &hide, &[], |_, _| Ok(Some(block()))).unwrap()[0].meshes.len(), 1);
        // the ground had no normals: still none
        assert!(m.meshes[1].normals.is_empty() && m.meshes[1].positions.len() == 6);
    }

    #[test]
    fn a_lit_backdrop_is_lit_once_and_for_all() {
        let mut b = block();
        b.materials[0].lit = true;
        b.meshes[0].normals = vec![[0.0, 1.0, 0.0]; 4];
        let s = parse(
            r#"{ "backdrop": { "map": 1, "materials": ["yama"], "centre": [0, 0], "radius": 10, "count": 2 } }"#,
        );
        let ring = &s.models(1, &[], &[], |_, _| Ok(Some(b.clone()))).unwrap()[0];
        assert!(!ring.materials[0].lit, "unlit: the shaders don't light it again");
        let k = crate::gl::shaders::host::fixed_light([0.0, 1.0, 0.0]);
        assert!(ring.meshes[0].colors.iter().all(|c| (c[0] - k).abs() < 1e-6 && c[3] == 1.0));
        // a wall lying flat is left out of a backdrop
        let mut flat = block();
        flat.meshes[0].positions =
            vec![[0.0, 10.0, 0.0], [512.0, 10.0, 0.0], [512.0, 10.0, 64.0], [0.0, 10.0, 64.0]];
        let ring = &s.models(1, &[], &[], |_, _| Ok(Some(flat.clone()))).unwrap()[0];
        assert!(ring.meshes[0].indices.is_empty());
    }

    #[test]
    fn mistakes_are_refused() {
        let s = parse(
            r#"{ "backdrop": { "map": 1, "materials": ["yamma"], "centre": [0, 0], "radius": 10, "count": 2 } }"#,
        );
        let e = s.models(1, &[], &[], |_, _| Ok(Some(block()))).unwrap_err();
        assert!(e.contains("no material yamma"), "{e}");
        let e = s.models(1, &[], &[], |_, _| Ok(None)).unwrap_err();
        assert!(e.contains("has no model"), "{e}");
        let bad = parse(
            r#"{ "backdrop": { "map": 1, "centre": [0, 0], "radius": 0, "count": 0, "scale": 20 },
                           "forest": [ { "map": 9, "at": [0, 0], "turn": 45 } ] }"#,
        );
        let p = bad.problems();
        assert_eq!(p.len(), 4, "{p:?}");
        assert!(serde_json::from_str::<Scenery>(
            r#"{ "forest": [ { "map": 9, "at": [0, 0], "spin": 1 } ] }"#
        )
        .is_err());
        assert!(parse(r#"{}"#).problems().is_empty());
        let e = zone_material(&[town_block()], "yamagake01", "the hills'").unwrap_err();
        assert!(e.contains("yamagake01"), "{e}");
    }

    #[test]
    fn a_model_keeps_only_what_its_meshes_use() {
        let mat = |n: &str, t: Option<usize>| Material { name: n.into(), texture: t, ..Default::default() };
        let pic = |w: usize| crate::model::Texture {
            width: w,
            height: 1,
            rgba: vec![0; 4 * w],
            ..Default::default()
        };
        let mut m = Model {
            meshes: vec![
                Mesh { material: 2, ..Default::default() },
                Mesh { material: 0, ..Default::default() },
            ],
            materials: vec![mat("a", None), mat("b", Some(0)), mat("c", Some(2))],
            textures: vec![pic(1), pic(2), pic(3)],
        };
        prune(&mut m);
        let names: Vec<&str> = m.materials.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["a", "c"]);
        assert_eq!((m.meshes[0].material, m.meshes[1].material), (1, 0));
        assert_eq!(m.textures.len(), 1);
        assert_eq!((m.materials[1].texture, m.textures[0].width), (Some(0), 3));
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

    #[test]
    fn forest_stays_past_the_towns_edges() {
        let b = town_block();
        let s = parse(
            r#"{ "forest": [ { "map": 9, "at": [0, 704] }, { "map": 9, "at": [40, 710] }, { "map": 7, "at": [-10, 700] } ] }"#,
        );
        let p = overlaps(&s, &[b]);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p[0].contains("forest 1") && p[0].contains("zone 427"), "{}", p[0]);
        assert!(p[1].contains("forest 2") && p[1].contains("over forest 0"), "{}", p[1]);
    }
}
