//! Woods: the forest blocks' trees taken out and the same trees scattered over the blocks
//! instead, so the forest past the town reads as woods and not as a tree farm.
//!
//! The game's forest blocks (map 9's `ki02*`, map 244's and map 281's `ki03*`) draw their trees
//! as a lattice: each layer of the trees (the ground shadow, the crowns, the trunk) is one big
//! quad whose picture repeats every 2 tiles, so every tree stands on the same 2-tile grid, the
//! same height, in rows that run on from block to block. Here one tree is cut out of a block (its
//! 2 × 2-tile cell of those quads, [`cut_tree`]) and copies of it are laid over each forest block
//! ([`Woods::scatter`]): near the grid or off it (`jitter`), turned or square (`turn`), of a few
//! sizes, sunk a little, kinds in patches when there are several, and fewer toward the distance.
//! The openings use one kind, map 281's round Aspertia tree, packed 2 tiles apart and square to
//! the grid, as the game's own woods stand.
//!
//! # In the file (`"woods"` in a scenery; the openings')
//!
//! ```json
//! "woods": { "trees": [ { "map": 281 } ], "spacing": 2.0, "jitter": 0.15,
//!            "size": [0.95, 1.05], "turn": 0, "seed": 7,
//!            "thin": { "centre": [56, 720], "from": 45, "to": 100, "keep": 0.35, "patch": 6 } }
//! ```
//!
//! - `trees`: the kinds, each a map file whose model holds trees (materials named `ki` and a
//!   digit, [`is_tree`]); drawn with `zone`'s texture set (default the flight's first zone).
//! - `spacing` (tiles, default 2.6): about this far from a tree to the next; a tree is 2 tiles
//!   across, so above 2 the ground shows between them.
//! - `jitter` (0 … 1, default 0.9): how far a tree strays from its place, as a share of
//!   `spacing`. `size` (default `[0.8, 1.3]`): smallest and largest tree. `seed`: another
//!   scatter of the same woods.
//! - `turn` (degrees, default 360): a tree is turned by up to this much; 0 keeps every tree
//!   square to the grid, as the game's own forests stand.
//! - `thin` (optional): every tree within `from` tiles of `centre`, then fewer, to only `keep`
//!   of them (0 … 1) from `to` tiles on. With `patch` (tiles, default 0 = tree by tree) whole
//!   patches that size go or stay together, so the far woods are groves and meadows rather
//!   than scattered trees.
//!
//! With `woods`, the forest blocks keep only what isn't a tree (their grass): pick blocks
//! that are forest through (map 9) so no path runs under the scattered trees.

use crate::cut::clip_mesh;
use crate::model::{Mesh, Model, BLOCK_TILES, TILE_UNITS};
use crate::seeded::Rand;
use serde::Deserialize;

/// At most this many kinds of tree.
pub const MAX_KINDS: usize = 8;
/// A tree's cell: 2 tiles across (the game's trees stand on a 2-tile grid).
pub const CELL_UNITS: f32 = 2.0 * TILE_UNITS;
/// A tree sinks into the ground by up to this many tiles (the crowns' heights vary more).
pub const MAX_SINK_TILES: f32 = 0.4;

/// The scattered woods over a scenery's forest blocks.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Woods {
    /// The kinds of tree, one cut from each map file's model.
    pub trees: Vec<TreeKind>,
    /// About this many tiles from one tree to the next.
    #[serde(default = "default_spacing")]
    pub spacing: f32,
    /// How far a tree strays from its place, as a share of `spacing` (0 … 1).
    #[serde(default = "default_jitter")]
    pub jitter: f32,
    /// The smallest and the largest tree (1 = as the game draws it).
    // Rust note: `default = "default_size"` names a function serde calls when the file leaves
    // the field out (a plain `default` would give the type's own default, here 0s).
    #[serde(default = "default_size")]
    pub size: [f32; 2],
    /// Another number, another scatter.
    #[serde(default)]
    pub seed: u32,
    /// A tree is turned by up to this many degrees (0 = square to the grid).
    #[serde(default = "default_turn")]
    pub turn: f32,
    /// Fewer trees toward the distance.
    #[serde(default)]
    pub thin: Option<Thin>,
}

/// One kind of tree: the map file it is cut from and the zone whose pictures draw it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct TreeKind {
    /// The map file.
    pub map: u32,
    /// The zone whose texture set draws it (default: the flight's first zone).
    #[serde(default)]
    pub zone: Option<u32>,
}

/// Fewer trees away from a point: all of them within `from` tiles, only `keep` of them from
/// `to` tiles on, in a straight line between.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Thin {
    /// The point (tiles x, z).
    pub centre: [f32; 2],
    /// Every tree up to here (tiles).
    pub from: f32,
    /// Only `keep` of them from here (tiles).
    pub to: f32,
    /// The share kept far away (0 … 1).
    pub keep: f32,
    /// Patches this many tiles across go or stay together (0 = tree by tree).
    #[serde(default)]
    pub patch: f32,
}

fn default_spacing() -> f32 {
    2.6
}
fn default_jitter() -> f32 {
    0.9
}
fn default_size() -> [f32; 2] {
    [0.8, 1.3]
}
fn default_turn() -> f32 {
    360.0
}

/// One forest block's square for the woods: its top-left corner (tiles x, z) and its lift
/// (tiles).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Square {
    /// The top-left corner (tiles x, z).
    pub at: [f32; 2],
    /// Lifted this many tiles.
    pub y: f32,
}

/// One tree as [`Woods::scatter`] places it: where (world units x, z), which kind, its size,
/// how far it is turned (radians) and sunk (world units, below 0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    /// The tree's middle (world units x, y of its ground, z).
    pub at: [f32; 3],
    /// Index into the kinds.
    pub kind: usize,
    /// Grown this much across.
    pub size: f32,
    /// And this much up.
    pub height: f32,
    /// Turned (radians, counter-clockwise from above).
    pub turn: f32,
}

impl Woods {
    /// What's wrong with it without the ROM, as sentences (empty = fine).
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.trees.is_empty() || self.trees.len() > MAX_KINDS {
            out.push(format!("scenery: the woods need 1 .. {MAX_KINDS} kinds of tree"));
        }
        if !(1.5..=8.0).contains(&self.spacing) {
            out.push("scenery: the woods' spacing must be 1.5 .. 8 tiles".into());
        }
        if !(0.0..=1.0).contains(&self.jitter) {
            out.push("scenery: the woods' jitter must be 0 .. 1".into());
        }
        let [lo, hi] = self.size;
        if !(lo > 0.0 && lo <= hi && hi <= 3.0) {
            out.push(
                "scenery: the woods' size must be two numbers, above 0, the smaller first, at most 3".into(),
            );
        }
        if !(0.0..=360.0).contains(&self.turn) {
            out.push("scenery: the woods' turn must be 0 .. 360 degrees".into());
        }
        if let Some(t) = &self.thin {
            if !(t.from >= 0.0
                && t.from < t.to
                && (0.0..=1.0).contains(&t.keep)
                && (0.0..=64.0).contains(&t.patch))
            {
                out.push(
                    "scenery: the woods' thin needs 0 ≤ from < to, keep 0 .. 1 and patch 0 .. 64".into(),
                );
            }
        }
        out
    }

    /// The trees over `squares` (forest blocks), as placed: the same woods and squares always
    /// give the same trees, each of a kind in `trees` (none when there are no kinds).
    pub fn scatter(&self, squares: &[Square]) -> Vec<Tree> {
        let kinds = self.trees.len();
        if kinds == 0 {
            return Vec::new();
        }
        let size = BLOCK_TILES as f32;
        let n = (size / self.spacing).round().max(1.0) as usize;
        let step = size / n as f32;
        let mut out = Vec::new();
        for sq in squares {
            let [x0, z0] = sq.at;
            for i in 0..n {
                for j in 0..n {
                    let r = Rand::new(self.seed, &[x0.to_bits(), z0.to_bits(), i as u32, j as u32]);
                    let stray = |k: u32| (r.unit(k) - 0.5) * self.jitter * step;
                    let [lo, hi] = self.size;
                    let s = lo + (hi - lo) * r.unit(5);
                    let turn = self.turn.to_radians() * r.unit(8);
                    // the whole tree stays on its own square (never over a zone's block beside
                    // it): its middle kept this far in, the turned 2 × 2-tile tree's reach
                    let reach = (s * (turn.cos().abs() + turn.sin().abs())).min(size / 2.0);
                    let x = (x0 + (i as f32 + 0.5) * step + stray(0)).clamp(x0 + reach, x0 + size - reach);
                    let z = (z0 + (j as f32 + 0.5) * step + stray(1)).clamp(z0 + reach, z0 + size - reach);
                    if self.thinned(r.unit(2), x, z) {
                        continue;
                    }
                    // most trees take their patch's kind (8 × 8 tiles), some another
                    let patch =
                        Rand::new(self.seed, &[(x / 8.0).floor().to_bits(), (z / 8.0).floor().to_bits()]);
                    let pick = if r.unit(3) < 0.75 { patch.unit(0) } else { r.unit(4) };
                    let kind = ((pick * kinds as f32) as usize).min(kinds - 1);
                    out.push(Tree {
                        at: [
                            x * TILE_UNITS,
                            (sq.y - MAX_SINK_TILES * r.unit(6)) * TILE_UNITS,
                            z * TILE_UNITS,
                        ],
                        kind,
                        size: s,
                        height: s * (0.9 + 0.2 * r.unit(7)),
                        turn,
                    });
                }
            }
        }
        out
    }

    /// Whether the tree at (x, z) (tiles) is left out by the thinning: `own` is the tree's own
    /// random number, used when patches don't decide together.
    fn thinned(&self, own: f32, x: f32, z: f32) -> bool {
        let Some(t) = &self.thin else { return false };
        let d = ((x - t.centre[0]).powi(2) + (z - t.centre[1]).powi(2)).sqrt();
        let u = ((d - t.from) / (t.to - t.from)).clamp(0.0, 1.0);
        let kept = 1.0 + (t.keep - 1.0) * u;
        let roll = if t.patch > 0.0 {
            let (px, pz) = ((x / t.patch).floor(), (z / t.patch).floor());
            Rand::new(self.seed ^ 0x5EED, &[px as i32 as u32, pz as i32 as u32]).unit(0)
        } else {
            own
        };
        roll > kept
    }
}

/// A tree's material: `ki` and a digit (the game's `ki02ax`, `ki03bx`, …; not `kisetu_*`, the
/// seasons' flowers).
pub fn is_tree(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() > 2 && b[..2].eq_ignore_ascii_case(b"ki") && b[2].is_ascii_digit()
}

/// The model without its trees ([`is_tree`]).
pub fn without_trees(m: &Model) -> Model {
    let mut out = m.clone();
    out.meshes.retain(|x| !m.materials.get(x.material).is_some_and(|mat| is_tree(&mat.name)));
    out
}

/// One tree cut out of a block's model (block corner 0): its tree materials' triangles inside
/// one 2 × 2-tile cell, moved so the cell's middle is at x = z = 0 (heights kept). The cells
/// are lined up so the trees' upright planes run through their middles, and the cell with the
/// most triangles (nearest the block's middle of those) is the tree. Refuses a model without
/// trees.
pub fn cut_tree(m: &Model) -> Result<Model, String> {
    let trees: Vec<&Mesh> = m
        .meshes
        .iter()
        .filter(|x| m.materials.get(x.material).is_some_and(|mat| is_tree(&mat.name)))
        .collect();
    let offset = [plane_offset(&trees, 0), plane_offset(&trees, 2)];
    let cells = (BLOCK_TILES as f32 * TILE_UNITS / CELL_UNITS) as i32;
    let mid = BLOCK_TILES as f32 * TILE_UNITS / 2.0;
    let mut best: Option<(usize, f32, [f32; 2])> = None;
    for i in -1..=cells {
        for j in -1..=cells {
            let lo = [i as f32 * CELL_UNITS + offset[0], j as f32 * CELL_UNITS + offset[1]];
            let count: usize =
                trees.iter().map(|mesh| clip_mesh(mesh, lo, CELL_UNITS).indices.len() / 3).sum();
            let centre = [lo[0] + CELL_UNITS / 2.0, lo[1] + CELL_UNITS / 2.0];
            let d = (centre[0] - mid).powi(2) + (centre[1] - mid).powi(2);
            if count > 0 && best.is_none_or(|(c, bd, _)| count > c || (count == c && d < bd)) {
                best = Some((count, d, lo));
            }
        }
    }
    let (_, _, lo) = best.ok_or("no trees (no material named ki and a digit)")?;
    let (cx, cz) = (lo[0] + CELL_UNITS / 2.0, lo[1] + CELL_UNITS / 2.0);
    let meshes = trees
        .iter()
        .map(|mesh| {
            let mut cut = clip_mesh(mesh, lo, CELL_UNITS);
            for p in &mut cut.positions {
                *p = [p[0] - cx, p[1], p[2] - cz];
            }
            cut
        })
        .filter(|x| !x.indices.is_empty())
        .collect();
    Ok(Model { meshes, materials: m.materials.clone(), textures: m.textures.clone() })
}

/// How far a cut tree (`kind`, [`cut_tree`]) reaches from its middle at size 1 (units): the
/// largest |x| or |z| of its triangles' corners. A tree grown `size` times reaches that × `size`.
pub fn reach(kind: &Model) -> f32 {
    kind.meshes
        .iter()
        .flat_map(|m| m.indices.iter().filter_map(|&i| m.positions.get(i as usize)))
        .map(|p| p[0].abs().max(p[2].abs()))
        .fold(0.0, f32::max)
}

/// Where the cells start along `axis` (0 = x, 2 = z) so the trees' upright planes across that
/// axis run through the cells' middles: from the first upright triangle lying at one x (or z).
fn plane_offset(trees: &[&Mesh], axis: usize) -> f32 {
    for mesh in trees {
        for t in mesh.indices.as_chunks::<3>().0 {
            let p = |i: u32| mesh.positions.get(i as usize).copied().unwrap_or_default();
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            let flat_across = (a[axis] - b[axis]).abs() < 0.01 && (a[axis] - c[axis]).abs() < 0.01;
            let tall = (a[1] - b[1]).abs().max((a[1] - c[1]).abs()) > 1.0;
            if flat_across && tall {
                return (a[axis] - CELL_UNITS / 2.0).rem_euclid(CELL_UNITS);
            }
        }
    }
    0.0
}

/// `tree` (a kind, cut by [`cut_tree`]) set where [`Woods::scatter`] put it: grown, turned
/// about its middle, moved.
pub fn place(kind: &Model, tree: &Tree) -> Vec<Mesh> {
    let (s, c) = tree.turn.sin_cos();
    let turn = |x: f32, z: f32| [c * x + s * z, -s * x + c * z];
    kind.meshes
        .iter()
        .map(|mesh| {
            let mut mesh = mesh.clone();
            for p in &mut mesh.positions {
                let [x, z] = turn(p[0] * tree.size, p[2] * tree.size);
                *p = [tree.at[0] + x, tree.at[1] + p[1] * tree.height, tree.at[2] + z];
            }
            for n in &mut mesh.normals {
                let [x, z] = turn(n[0], n[2]);
                *n = [x, n[1], z];
            }
            mesh
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Material;

    /// A block of four trees in a lattice: crossed planes 2 tiles apart (x = 16, 48 and z = 16,
    /// 48) running 64 units, a crown layer, and the ground.
    fn lattice() -> Model {
        let quad = |p: [[f32; 3]; 4], m: usize| Mesh {
            uvs: p.iter().map(|q| [q[0] / 32.0 + q[2] / 32.0, q[1] / 50.0]).collect(),
            positions: p.to_vec(),
            indices: vec![0, 1, 2, 0, 2, 3],
            material: m,
            ..Default::default()
        };
        let mut meshes = Vec::new();
        for k in [16.0, 48.0] {
            meshes.push(quad([[k, 3.0, 0.0], [k, 3.0, 64.0], [k, 56.0, 64.0], [k, 56.0, 0.0]], 0));
            meshes.push(quad([[0.0, 3.0, k], [64.0, 3.0, k], [64.0, 56.0, k], [0.0, 56.0, k]], 0));
        }
        meshes.push(quad([[0.0, 22.0, 0.0], [0.0, 22.0, 64.0], [64.0, 22.0, 64.0], [64.0, 22.0, 0.0]], 1));
        meshes.push(quad([[0.0, 0.0, 0.0], [0.0, 0.0, 512.0], [512.0, 0.0, 512.0], [512.0, 0.0, 0.0]], 2));
        let mat = |n: &str| Material { name: n.into(), ..Default::default() };
        Model {
            meshes,
            materials: vec![mat("ki02ax"), mat("ki02bx"), mat("grass01ax")],
            textures: Vec::new(),
        }
    }

    #[test]
    fn a_tree_is_one_cell_of_the_lattice() {
        assert!(is_tree("ki02ax") && is_tree("KI03dx") && !is_tree("kisetu_hana") && !is_tree("ki"));
        let tree = cut_tree(&lattice()).unwrap();
        // two crossed planes and one crown piece, each its rectangle: 2 triangles, 4 corners;
        // no grass
        assert!(tree.meshes.iter().all(|m| tree.materials[m.material].name.starts_with("ki")));
        let tris: usize = tree.meshes.iter().map(|m| m.indices.len() / 3).sum();
        let corners: usize = tree.meshes.iter().map(|m| m.positions.len()).sum();
        assert_eq!((tris, corners), (6, 12), "{tree:?}");
        for p in tree.meshes.iter().flat_map(|m| &m.positions) {
            assert!(p[0].abs() <= 16.0 + 1e-3 && p[2].abs() <= 16.0 + 1e-3, "inside its cell: {p:?}");
        }
        // it reaches as far as its widest corner, no further than its cell
        let r = reach(&tree);
        assert!(r > 0.0 && r <= 16.0 + 1e-3, "{r}");
        // the planes run through the cell's middle
        let planes: Vec<_> = tree.meshes.iter().filter(|m| m.material == 0).collect();
        assert!(planes.iter().any(|m| m.positions.iter().all(|p| p[0].abs() < 1e-3)));
        assert!(planes.iter().any(|m| m.positions.iter().all(|p| p[2].abs() < 1e-3)));
        // a piece of a repeating picture keeps its own corners: one repeat across
        let m = planes[0];
        let (lo, hi) = m.uvs.iter().fold((f32::MAX, f32::MIN), |(a, b), uv| (a.min(uv[0]), b.max(uv[0])));
        assert!((hi - lo - 1.0).abs() < 1e-3, "{lo} .. {hi}");
        let bare = without_trees(&lattice());
        assert_eq!(bare.meshes.len(), 1, "the grass alone");
        assert!(cut_tree(&bare).unwrap_err().contains("no trees"));
    }

    #[test]
    fn the_scatter_is_repeatable_and_off_the_grid() {
        let w: Woods =
            serde_json::from_str(r#"{ "trees": [ { "map": 9 }, { "map": 244 } ], "seed": 3 }"#).unwrap();
        assert!(w.problems().is_empty());
        let sq = [Square { at: [0.0, 0.0], y: 1.0 }, Square { at: [32.0, 0.0], y: 1.0 }];
        let a = w.scatter(&sq);
        assert_eq!(a, w.scatter(&sq), "the same file, the same woods");
        assert_eq!(a.len(), 2 * 12 * 12, "32 / 2.6 → 12 a side, none thinned");
        let other = Woods { seed: 4, ..w.clone() }.scatter(&sq);
        assert_ne!(a, other);
        for t in &a {
            assert!(t.at[0] >= 0.0 && t.at[0] <= 64.0 * 16.0 && t.at[2] >= 0.0 && t.at[2] <= 32.0 * 16.0);
            assert!(t.size >= 0.8 && t.size <= 1.3 && t.at[1] <= 16.0 && t.at[1] >= 16.0 - 0.4 * 16.0 - 1e-3);
        }
        // off the grid: few trees sit on their cell's middle, and both kinds show
        let on_grid =
            a.iter().filter(|t| ((t.at[0] / 16.0) % (32.0 / 12.0) - 16.0 / 12.0).abs() < 0.05).count();
        assert!(on_grid < a.len() / 10, "{on_grid}");
        assert!(a.iter().any(|t| t.kind == 0) && a.iter().any(|t| t.kind == 1));
        // thinned: all near, a third far
        let thin = Woods {
            thin: Some(Thin { centre: [0.0, 0.0], from: 10.0, to: 40.0, keep: 0.3, patch: 0.0 }),
            ..w.clone()
        };
        let t = thin.scatter(&[Square { at: [0.0, 0.0], y: 0.0 }, Square { at: [96.0, 96.0], y: 0.0 }]);
        let near = t.iter().filter(|x| x.at[0] < 512.0).count();
        let far = t.len() - near;
        assert!(near > 80 && far > 20 && far < 70, "{near} {far}");
        // square to the grid when the turn is 0
        assert!(Woods { turn: 0.0, ..w.clone() }.scatter(&sq).iter().all(|t| t.turn == 0.0));
        // thinned by patches: the trees of one patch go or stay together
        let patchy = Woods {
            thin: Some(Thin { centre: [0.0, 0.0], from: 0.0, to: 1.0, keep: 0.5, patch: 8.0 }),
            ..w.clone()
        };
        let kept = patchy.scatter(&sq);
        let patch_of = |t: &Tree| ((t.at[0] / 128.0).floor() as i32, (t.at[2] / 128.0).floor() as i32);
        let all = w.scatter(&sq);
        for t in &all {
            let p = patch_of(t);
            let here = all.iter().filter(|x| patch_of(x) == p).count();
            let left = kept.iter().filter(|x| patch_of(x) == p).count();
            assert!(left == 0 || left == here, "patch {p:?}: {left} of {here}");
        }
        assert!(!kept.is_empty() && kept.len() < all.len());
        // no kinds, no trees (and no panic)
        assert!(Woods { trees: Vec::new(), ..w.clone() }.scatter(&sq).is_empty());
        // a tree never reaches past its square: its middle is its turned half-width inside
        let wild = Woods { jitter: 1.0, size: [1.3, 1.3], ..w.clone() };
        for t in wild.scatter(&sq) {
            let reach = t.size * (t.turn.cos().abs() + t.turn.sin().abs()) * 16.0;
            let x0 = if t.at[0] < 512.0 { 0.0 } else { 512.0 };
            assert!(t.at[0] - reach >= x0 - 1e-2 && t.at[0] + reach <= x0 + 512.0 + 1e-2, "{t:?}");
            assert!(t.at[2] - reach >= -1e-2 && t.at[2] + reach <= 32.0 * 16.0 + 1e-2, "{t:?}");
        }
    }

    #[test]
    fn a_placed_tree_is_grown_turned_and_moved() {
        let tree = cut_tree(&lattice()).unwrap();
        let t = Tree {
            at: [100.0, 16.0, 200.0],
            kind: 0,
            size: 2.0,
            height: 1.5,
            turn: std::f32::consts::FRAC_PI_2,
        };
        let meshes = place(&tree, &t);
        for (m, src) in meshes.iter().zip(&tree.meshes) {
            for (p, q) in m.positions.iter().zip(&src.positions) {
                // a quarter turn: x → −z, z → x
                assert!(
                    (p[0] - (100.0 + 2.0 * q[2])).abs() < 1e-3 && (p[2] - (200.0 - 2.0 * q[0])).abs() < 1e-3
                );
                assert!((p[1] - (16.0 + 1.5 * q[1])).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn mistakes_are_refused() {
        let w: Woods = serde_json::from_str(
            r#"{ "trees": [], "spacing": 1, "jitter": 2, "size": [1.2, 1.0], "thin": { "centre": [0, 0], "from": 5, "to": 5, "keep": 2 } }"#,
        )
        .unwrap();
        assert_eq!(w.problems().len(), 5, "{:?}", w.problems());
        assert!(serde_json::from_str::<Woods>(r#"{ "trees": [ { "map": 9, "zoen": 1 } ] }"#).is_err());
    }
}
