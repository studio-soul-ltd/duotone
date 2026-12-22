//! Tall grass as blades in a flight. The game draws its tall grass as three flat layers a few
//! units over the ground (a camera looking down sees tufts); from a flight's low camera they read
//! as flat green sheets. A timeline's `grass` stands thin blades on every tile of the tall grass
//! instead (hide the game's upper layers with the plan's `hide`: the lowest one stays as the
//! ground under the blades), coloured from the game's own grass picture, darker at the root, and
//! bending in the wind by their height ([`crate::model::Bend`]: the vertex shader moves them).
//! One model, made once when the map is uploaded; nothing in the ROM changes.

use crate::ground::Ground as _;
use crate::model::{Bend, Cull, Material, Mesh, Model, Texture, TILE_UNITS};
use crate::particles::rnd;
use crate::scene::Scene;
use serde::Deserialize;

/// The timeline's `grass`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Grass {
    /// The tile behaviours that get blades (default 4 and 6: tall and dark grass, docs/MAP_STUDIO.md).
    #[serde(default = "default_behaviours")]
    pub behaviours: Vec<u8>,
    /// Blades on each tile.
    #[serde(default = "default_per_tile")]
    pub per_tile: usize,
    /// A blade's height, tiles (each one 70-115 % of it).
    #[serde(default = "default_height")]
    pub height: f32,
    /// The material whose picture gives the blades' colours (its darker and lighter greens).
    #[serde(default = "default_colours")]
    pub colours: String,
    /// How far a blade's tip moves in the wind, tiles.
    #[serde(default = "default_reach")]
    pub reach: f32,
}

fn default_behaviours() -> Vec<u8> {
    crate::model::behaviour::GRASSES.to_vec()
}
fn default_per_tile() -> usize {
    28
}
fn default_height() -> f32 {
    0.5
}
fn default_colours() -> String {
    "kusa_ec1".into()
}
fn default_reach() -> f32 {
    0.12
}

impl Grass {
    /// The refusals for a timeline's checks.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !(self.height > 0.0 && self.height <= 4.0) {
            out.push("grass: height must be above 0 and at most 4 tiles".to_string());
        }
        if self.per_tile == 0 || self.per_tile > 200 {
            out.push("grass: per_tile must be 1 to 200".to_string());
        }
        if self.reach.is_nan() || self.reach < 0.0 {
            out.push("grass: reach must be 0 or more".to_string());
        }
        out
    }
}

/// A blade's width at the root, world units.
const BLADE_WIDTH: f32 = 1.5;
/// The blades start this far over the ground (over the game's lowest grass layer, at +2).
const ROOT_LIFT: f32 = 1.0;

/// The darker and lighter greens of a picture: the mean of its darkest and of its lightest
/// quarter of drawn texels (0..1). `None` for a picture with nothing drawn.
pub fn greens(t: &Texture) -> Option<([f32; 3], [f32; 3])> {
    let mut px: Vec<[f32; 3]> = t
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 0)
        .map(|p| [p[0], p[1], p[2]].map(|c| c as f32 / 255.0))
        .collect();
    if px.is_empty() {
        return None;
    }
    px.sort_by(|a, b| (a[0] + a[1] + a[2]).total_cmp(&(b[0] + b[1] + b[2])));
    let q = px.len().div_ceil(4);
    let mean = |s: &[[f32; 3]]| -> [f32; 3] {
        std::array::from_fn(|k| s.iter().map(|p| p[k]).sum::<f32>() / s.len() as f32)
    };
    Some((mean(&px[..q]), mean(&px[px.len() - q..])))
}

/// The picture of the first block material named `name`.
fn picture<'s>(scene: &'s Scene, name: &str) -> Option<&'s Texture> {
    scene.blocks.iter().filter_map(|b| b.model.as_ref()).find_map(|m| {
        m.materials.iter().find(|mat| mat.name == name).and_then(|mat| m.textures.get(mat.texture?))
    })
}

/// The blades over every tile of `scene` whose behaviour `g` names, in the world (origin 0):
/// `None` when there is no such tile. Each tile's blades are the same every time (seeded by the
/// tile), tinted by the ground's own shade there ([`Scene::shade_at`]) so they sit in the map's
/// light.
pub fn grass_model(g: &Grass, scene: &Scene) -> Option<Model> {
    let (dark, light) =
        picture(scene, &g.colours).and_then(greens).unwrap_or(([0.10, 0.40, 0.16], [0.30, 0.72, 0.30]));
    let mut mesh = Mesh::default();
    for b in &scene.blocks {
        let o = b.origin();
        for lz in 0..b.tiles.height {
            for lx in 0..b.tiles.width {
                let Some(tile) = b.tiles.get(lx, lz) else { continue };
                if !g.behaviours.contains(&tile.behaviour()) {
                    continue;
                }
                let (x, z) = (o[0] / TILE_UNITS + lx as f32, o[2] / TILE_UNITS + lz as f32);
                let shade = scene.shade_at(x + 0.5, z + 0.5);
                let seed = ((x as i64 as u64) << 32) ^ (z as i64 as u64) ^ 0x0067_7261_7373; // "grass"
                for i in 0..g.per_tile {
                    blade(&mut mesh, scene, g, (x, z), seed, i, (dark, light), shade);
                }
            }
        }
    }
    if mesh.indices.is_empty() {
        return None;
    }
    let mat = Material {
        name: "grass blades".into(),
        cull: Cull::None,
        bend: Bend { reach: g.reach * TILE_UNITS, share: None },
        ..Default::default()
    };
    Some(Model { meshes: vec![mesh], materials: vec![mat], textures: Vec::new() })
}

/// One blade on tile `at`: a thin triangle standing from the ground, turned and leaning a little
/// its own way; its picture coordinate runs from 1 at the root to 0 at the tip (how it bends).
#[allow(clippy::too_many_arguments)]
fn blade(
    mesh: &mut Mesh,
    scene: &Scene,
    g: &Grass,
    at: (f32, f32),
    seed: u64,
    i: usize,
    (dark, light): ([f32; 3], [f32; 3]),
    shade: [f32; 3],
) {
    let r = |k: u64| rnd(seed, i, k);
    let (x, z) = (at.0 + r(1), at.1 + r(2));
    let Some(y) = scene.ground_at(x, z) else { return };
    let (cx, cz) = (x * TILE_UNITS, z * TILE_UNITS);
    let yaw = r(3) * std::f32::consts::TAU;
    let (side_x, side_z) = (yaw.cos() * BLADE_WIDTH * 0.5, yaw.sin() * BLADE_WIDTH * 0.5);
    let h = g.height * TILE_UNITS * (0.7 + 0.45 * r(4));
    let lean = (r(5) - 0.5) * 0.5 * h;
    let (lx, lz) = (-yaw.sin() * lean, yaw.cos() * lean);
    let root = y + ROOT_LIFT;
    let base = mesh.positions.len() as u32;
    mesh.positions.push([cx - side_x, root, cz - side_z]);
    mesh.positions.push([cx + side_x, root, cz + side_z]);
    mesh.positions.push([cx + lx, root + h, cz + lz]);
    mesh.uvs.extend([[0.0, 1.0], [1.0, 1.0], [0.5, 0.0]]);
    let tip_mix = 0.35 + 0.65 * r(6);
    let tip: [f32; 3] = std::array::from_fn(|k| dark[k] + (light[k] - dark[k]) * tip_mix);
    let tint = |c: [f32; 3], by: f32| -> [f32; 4] {
        [c[0] * shade[0] * by, c[1] * shade[1] * by, c[2] * shade[2] * by, 1.0]
    };
    let root_colour = tint(dark, 0.75);
    mesh.colors.extend([root_colour, root_colour, tint(tip, 1.0)]);
    mesh.indices.extend([base, base + 1, base + 2]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture_of(pixels: &[[u8; 4]]) -> Texture {
        Texture { name: "g".into(), width: pixels.len(), height: 1, rgba: pixels.concat() }
    }

    #[test]
    fn greens_are_the_darkest_and_lightest_quarters_of_what_is_drawn() {
        let t =
            picture_of(&[[0, 0, 0, 0], [0, 40, 0, 255], [0, 80, 0, 255], [0, 120, 0, 255], [0, 200, 0, 255]]);
        let (dark, light) = greens(&t).unwrap();
        assert!((dark[1] - 40.0 / 255.0).abs() < 1e-6, "{dark:?}");
        assert!((light[1] - 200.0 / 255.0).abs() < 1e-6, "{light:?}");
        assert!(greens(&picture_of(&[[9, 9, 9, 0]])).is_none());
    }

    #[test]
    fn blades_stand_on_the_grass_tiles_only_and_bend_by_height() {
        use crate::model::{TileGrid, TileKind};
        use crate::scene::Block;
        let mut tiles = TileGrid::filled(32, 32, TileKind::Floor.tile());
        tiles.set(3, 4, TileKind::Grass.tile());
        let b = Block {
            zone: 1,
            bx: 0,
            bz: 0,
            map_file: 0,
            tiles,
            heights: vec![8.0; 1024],
            surface: None,
            model: None,
        };
        let scene = Scene { blocks: vec![b], ..Default::default() };
        let g = Grass { per_tile: 5, ..serde_json::from_str("{}").unwrap() };
        let m = grass_model(&g, &scene).expect("one grass tile");
        let mesh = &m.meshes[0];
        assert_eq!(mesh.indices.len(), 5 * 3, "one triangle a blade");
        for p in &mesh.positions {
            assert!((3.0 * TILE_UNITS..=4.0 * TILE_UNITS).contains(&p[0]) || p[1] > 8.0 + ROOT_LIFT, "{p:?}");
            assert!(p[1] >= 8.0 + ROOT_LIFT, "never under the ground: {p:?}");
        }
        assert_eq!(m.materials[0].bend, Bend { reach: g.reach * TILE_UNITS, share: None });
        // roots at the picture's bottom row (still), tips at its top (the whole reach)
        assert_eq!(&mesh.uvs[..3], &[[0.0, 1.0], [1.0, 1.0], [0.5, 0.0]]);
        let none = Scene { blocks: vec![], ..Default::default() };
        assert!(grass_model(&g, &none).is_none());
    }

    #[test]
    fn the_defaults_pass_and_bad_numbers_are_refused() {
        let g: Grass = serde_json::from_str("{}").unwrap();
        assert!(g.problems().is_empty());
        assert_eq!(g.behaviours, [4, 6]);
        let bad = Grass { height: 0.0, per_tile: 0, reach: -1.0, ..g };
        assert_eq!(bad.problems().len(), 3);
    }
}
