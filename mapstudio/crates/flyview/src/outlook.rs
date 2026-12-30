//! What lies behind a room's way out: the place its door really leads to, drawn once as a picture
//! with depth. The app shows it through the open ends of the gates between the towns and the
//! routes, so a gate shows the very road it leads to (docs/WORLD_EFFECTS.md "Light in rooms").
//!
//! Nothing is written by hand for a gate. The room's own events say which door is at the way out and
//! where it leads; there the ground, trees and buildings are read from the ROM, only as far as they
//! can be seen from inside, and moved to where they would be if the outdoors went on behind the
//! room's wall. The camera is the room's (looking down 53 degrees from the south: every room the
//! game shows this way), standing where the player sees most of the way out.
//!
//! A road's edge is drawn straight: the game's edge pictures swing in and out ([`road::straighten`]) and the
//! strips they lie on bend by up to half a tile ([`road::bends`]), which reads as a crooked road through a
//! narrow opening. The road from the door is a quarter wider than in the game too, where there is room for
//! it ([`road::widening`]): seen from inside, the game's own looks like a path.
//!
//! The picture is in the light of midday and has no sky: the app gives it the light of the hour. Under it
//! lies a second one as large, how far away each pixel is, so the app can move the view rightly while
//! the player walks: red * 256 + green, 0 = [`View::near`], 65535 = [`View::far`]; blue 255 = nothing is
//! drawn there.

mod lamps;
mod road;
mod wind;

use crate::cut::clip_mesh;
use crate::gl::shaders::ShaderFile;
use crate::gl::{Capture, DrawOptions, GlCamera, GlScene, Layer, ModelInstance, ShaderSet};
use crate::ground::Ground as _;
use crate::model::{Model, TILE_UNITS};
use crate::scene::Archives;
use crate::season::Season;
use crate::vec3::{add, dot, sub, V3};
use lamps::Lamps;
use mapfmt::Warp;
use ndsfs::Rom;
use road::{bends, edges, moved_by, straighten, widening, FLAT};
use std::sync::Arc;
use wind::blown;
pub use wind::{Blown, Loose};

/// How far out of the door is drawn, and as far to both sides of its middle as half of it.
const DEEP: f32 = 256.0;
/// How much of that is looked at from inside: out of the door, to each side, and up.
const SEEN: [f32; 3] = [112.0, 88.0, 72.0];
/// The room's camera, from what it looks at: up and south (field camera setup 0).
const UP: f32 = 194.0;
const SOUTH: f32 = 142.0;
/// Where the player stands who sees the way out best: this far inside it, one at the far end and
/// one at the side (both sides of a room are in view from its middle).
const INSIDE: f32 = 40.0;
const INSIDE_BESIDE: f32 = 72.0;
/// Doors further than this from the way out aren't its.
const REACH: f32 = 3.0 * TILE_UNITS;

/// A way out of a room, in the room's world units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WayOut {
    /// The room's zone.
    pub zone: u32,
    /// The middle of the opening, on the floor.
    pub at: V3,
    /// The way out of it (x, z), one long: (0, -1) = north.
    pub out: [f32; 2],
    /// The season outside.
    pub season: Season,
}

/// The camera a picture was drawn with, in the room's world units, for finding a point of the
/// world in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// The eye.
    pub eye: V3,
    /// The camera's right, up and back, each one long.
    pub axes: [V3; 3],
    /// A point `d` from the eye is at `dot(d, right) / -dot(d, back) * scale[0]` in the picture, -1..1
    /// from left to right (and with up and `scale[1]` from bottom to top).
    pub scale: [f32; 2],
    /// The distance along the line of sight that 0 means.
    pub near: f32,
    /// ... and 65535.
    pub far: f32,
}

/// The place behind a way out, read and ready to draw.
pub struct Outlook {
    /// The zone the door leads to.
    pub zone: u32,
    /// What the wind can bring in from there.
    pub blown: Blown,
    models: Vec<ModelInstance>,
    lamps: Lamps,
    camera: GlCamera,
    view: View,
}

/// The middle of a door, world units (its numbers are its first tile's middle).
fn middle(w: &Warp) -> [f32; 2] {
    let half = |tiles: u16| f32::from(tiles.max(1) - 1) * TILE_UNITS / 2.0;
    [f32::from(w.x) + half(w.width), f32::from(w.z) + half(w.depth)]
}

impl Outlook {
    /// Reads what lies behind `way` from the ROM. An `Err` where there is no door, or nothing to see.
    pub fn read<B: AsRef<[u8]>>(rom: &Rom<B>, way: &WayOut) -> Result<Outlook, String> {
        let mut archives = Archives::open(rom)?;
        archives.season = way.season;
        let away = |w: &Warp| {
            let m = middle(w);
            (m[0] - way.at[0]).hypot(m[1] - way.at[2])
        };
        let here = archives.events_of(way.zone)?;
        let door = here
            .warps
            .iter()
            .min_by(|a, b| away(a).total_cmp(&away(b)))
            .filter(|w| away(w) < REACH)
            .ok_or(format!("zone {}: no door at the way out", way.zone))?;
        let zone = u32::from(door.zone);
        let there = archives.events_of(zone)?;
        let there = there
            .warps
            .get(usize::from(door.door))
            .ok_or(format!("zone {zone} has no door {}", door.door))?;

        // the room's world to the place's: the two doors are one
        let (from, to) = (middle(door), middle(there));
        let shift = [to[0] - from[0], to[1] - from[1]];
        let edge = [way.at[0] + shift[0], way.at[2] + shift[1]];
        // the square outside the door: its middle is half its depth out
        let lo = [0, 1].map(|a| edge[a] + way.out[a] * DEEP / 2.0 - DEEP / 2.0);
        let scene = archives.around(zone, lo, lo.map(|v| v + DEEP))?;
        // the floor goes on as the ground: as high as one step outside
        let step = [0, 1].map(|a| (edge[a] + way.out[a] * TILE_UNITS / 2.0) / TILE_UNITS);
        let ground =
            scene.ground_at(step[0], step[1]).ok_or(format!("zone {zone}: no ground outside its door"))?;
        let moved = [-shift[0], way.at[1] - ground, -shift[1]];

        let models = scene.models(Default::default(), &[]);
        let bent = bends(models.iter().map(|m| (&*m.model, m.origin)));
        let straight: Vec<(Model, V3)> =
            models.iter().map(|m| (moved_by(&m.model, m.origin, &bent), m.origin)).collect();
        let door = Doorway { at: [edge[0], ground, edge[1]], out: way.out };
        let wider = widening(straight.iter().map(|(m, origin)| (m, *origin)), &door);
        let models: Vec<ModelInstance> = models
            .into_iter()
            .zip(&straight)
            .filter_map(|(m, (straight, _))| {
                let mut model = moved_by(straight, m.origin, &wider);
                lights_on(&mut model);
                let mut model = cut(&model, [lo[0] - m.origin[0], lo[1] - m.origin[2]]);
                // (after the cut: a gate is one long tunnel, and only what is left of it outside is the frame)
                without_frame(&mut model, m.origin, &door);
                (!model.meshes.is_empty()).then(|| ModelInstance {
                    model: Arc::new(model),
                    origin: add(m.origin, moved),
                    ..m
                })
            })
            .collect();
        if models.is_empty() {
            return Err(format!("zone {zone}: nothing is drawn outside its door"));
        }
        let (camera, view) = look(way);
        let door = Doorway { at: way.at, out: way.out };
        let blown = blown(models.iter().map(|m| (&*m.model, m.origin)), &door, way.season);
        let lamps = Lamps::of(&models);
        Ok(Outlook { zone, blown, models, lamps, camera, view })
    }

    /// Draws it, `size` pixels wide and high, on the caller's OpenGL context (current): the picture and
    /// under it its distances (RGBA, top row first, twice as high as `size`), and the camera. Their alphas are the lamps:
    /// how much of one is seen in the picture's, how much light they throw there in the distances'. Leaves nothing on
    /// the graphics card.
    pub fn draw(&self, gl: &glow::Context, size: (i32, i32)) -> Result<(Vec<u8>, View), String> {
        let (mut gpu, mut shining, mut capture) =
            (GlScene::default(), GlScene::default(), Capture::default());
        gpu.upload(gl, Layer::Models, &self.models);
        shining.upload(gl, Layer::Models, &self.lamps.masks);
        let shaders =
            ShaderSet { post: Some(Arc::new(ShaderFile::new("outlook", DISTANCE, 1))), ..Default::default() };
        // the screen shader hands on the colours (0), then the distances (1)
        let mut shot = |gpu: &mut GlScene, what| {
            let opts = DrawOptions {
                clear: [0.0; 4],
                post_effect: what,
                post_color: [self.view.near, self.view.far, 0.0, 0.0],
                ..Default::default()
            };
            capture.frame(gl, gpu, size, &self.camera, &shaders, &opts)
        };
        let (colours, distances) = (shot(&mut gpu, 0), shot(&mut gpu, 1));
        let shines = if self.lamps.masks.is_empty() { None } else { shot(&mut shining, 0) };
        capture.destroy(gl);
        gpu.destroy(gl);
        shining.destroy(gl);
        if !gpu.errors.is_empty() {
            return Err(gpu.errors.join("; "));
        }
        let (Some((mut picture, _)), Some((mut distances, _))) = (colours, distances) else {
            return Err("the off-screen picture couldn't be made".into());
        };
        mend(&mut picture, &mut distances, size.0.max(1) as usize);
        self.lamps.light(
            &mut picture,
            &mut distances,
            shines.map(|s| s.0).as_deref(),
            size.0.max(1) as usize,
            &self.view,
        );
        picture.extend(distances);
        Ok((picture, self.view))
    }
}

/// A gap between two pieces of ground is at most so many pixels wide.
const GAP: usize = 3;

/// Fills the thin gaps in a picture (and its distances, as [`DISTANCE`] has them), `wide` pixels across. Where two pieces
/// of ground meet without sharing their corners, the graphics card leaves a row of pixels between them undrawn,
/// which reads as a dark line. Such a pixel takes what is drawn beside the gap; an edge, with nothing on its other side, stays.
fn mend(picture: &mut [u8], distances: &mut [u8], wide: usize) {
    let high = picture.len() / 4 / wide;
    let empty: Vec<bool> = distances.as_chunks::<4>().0.iter().map(|d| d[2] > 127).collect();
    // the nearest drawn pixel within a gap's width, `step` further each time (up or down, left or right)
    let beside = |x: usize, y: usize, step: (isize, isize)| {
        (1..=GAP as isize).find_map(|n| {
            let (x, y) = (x.checked_add_signed(step.0 * n)?, y.checked_add_signed(step.1 * n)?);
            (x < wide && y < high && !empty[y * wide + x]).then_some((n, y * wide + x))
        })
    };
    for i in (0..empty.len()).filter(|i| empty[*i]) {
        let (x, y) = (i % wide, i / wide);
        let across = [(0, 1), (1, 0)].into_iter().find_map(|(dx, dy)| {
            let (before, after) = (beside(x, y, (-dx, -dy))?, beside(x, y, (dx, dy))?);
            // (both sides count what lies between them: 3 pixels missing are 4 steps from side to side)
            (before.0 + after.0 <= GAP as isize + 1).then_some(if before.0 <= after.0 {
                before.1
            } else {
                after.1
            })
        });
        if let Some(from) = across {
            picture.copy_within(from * 4..from * 4 + 4, i * 4);
            distances.copy_within(from * 4..from * 4 + 4, i * 4);
        }
    }
}

/// The screen shader of the two pictures (`duo_color` = near, far). A distance needs two
/// bytes: with one, slopes come out as stairs, which show as combs once the picture is looked at from the side.
const DISTANCE: &str = r"// The outlook's picture, and how far away it is.
#ifdef DUO_STAGE_POST
vec4 duo_post(vec2 uv) {
    if (duo_effect == 0) return duo_sample(uv);
    if (texture(duo_scene_depth, uv).r >= 1.0) return vec4(0.0, 0.0, 1.0, 1.0);
    float far = clamp((duo_depth_at(uv) - duo_color.x) / (duo_color.y - duo_color.x), 0.0, 1.0);
    float steps = floor(far * 65535.0 + 0.5), high = floor(steps / 256.0);
    return vec4(high / 255.0, (steps - high * 256.0) / 255.0, 0.0, 1.0);
}
#endif
";

/// The frame of the door itself, as it is outside: half a tile deep at most, and standing up.
const FRAME: f32 = TILE_UNITS / 2.0;

/// Leaves out the outer frame of the door: the room draws the inside of it, and of this one only a sliver would
/// show, seen along its side (fine lines). What lies flat before the door stays.
fn without_frame(model: &mut Model, origin: V3, door: &Doorway) {
    for mesh in &mut model.meshes {
        let at: Vec<(f32, f32)> = mesh
            .positions
            .iter()
            .map(|p| {
                let p = add(*p, origin);
                (door.from(p)[0], p[1] - door.at[1])
            })
            .collect();
        let frame = |t: &[u32]| {
            let corners = || t.iter().filter_map(|&i| at.get(i as usize));
            corners().all(|c| c.0.abs() <= FRAME) && corners().any(|c| c.1 > FLAT)
        };
        // Rust note: `as_chunks::<3>().0` walks the triangles, `flatten` puts those kept back in one row.
        mesh.indices =
            mesh.indices.as_chunks::<3>().0.iter().filter(|t| !frame(*t)).flatten().copied().collect();
    }
}

/// Gives the lit materials' black corners light. On the DS a corner's normal, in a material its lights shine on, puts the
/// light's colour in place of the one the file says before it: black there only means "not said" (so for every one of the
/// ROM's map models), and the lamps in Pokéstar Studios' ground would be black squares. Without a light, black is black.
fn lights_on(model: &mut Model) {
    for mesh in &mut model.meshes {
        if model.materials.get(mesh.material).is_some_and(|m| m.lit) {
            for c in mesh.colors.iter_mut().filter(|c| c[..3] == [0.0; 3]) {
                c[..3].fill(1.0);
            }
        }
    }
}

/// The part of a model in the square from `lo` (its own x, z), with only the materials and
/// pictures that part uses (a block has some hundred: uploading them is most of the work).
fn cut(model: &Model, lo: [f32; 2]) -> Model {
    let mut out = Model::default();
    let edges = edges(model);
    let mut materials = vec![None; model.materials.len()];
    let mut textures = vec![None; model.textures.len()];
    for mesh in &model.meshes {
        let mut mesh = clip_mesh(mesh, lo, DEEP);
        let Some(material) = model.materials.get(mesh.material).filter(|_| !mesh.indices.is_empty()) else {
            continue;
        };
        // Rust note: `get_or_insert_with` runs its closure only the first time (the slot is `None`).
        mesh.material = *materials[mesh.material].get_or_insert_with(|| {
            let mut material = material.clone();
            material.texture = material.texture.filter(|&t| t < model.textures.len()).map(|t| {
                *textures[t].get_or_insert_with(|| {
                    let picture = &model.textures[t];
                    out.textures
                        .push(edges[t].map_or_else(|| picture.clone(), |across| straighten(picture, across)));
                    out.textures.len() - 1
                })
            });
            out.materials.push(material);
            out.materials.len() - 1
        });
        out.meshes.push(mesh);
    }
    out
}

/// A door seen from outside: its middle on the ground, and the way out of it (x, z).
struct Doorway {
    at: V3,
    out: [f32; 2],
}

impl Doorway {
    /// A place as [how far out of the door, how far to its side].
    fn from(&self, p: V3) -> [f32; 2] {
        let d = [p[0] - self.at[0], p[2] - self.at[2]];
        [d[0] * self.out[0] + d[1] * self.out[1], d[1] * self.out[0] - d[0] * self.out[1]]
    }
}

/// The room's camera on what is seen of the place, no wider than it needs to be.
fn look(way: &WayOut) -> (GlCamera, View) {
    let side = [-way.out[1], way.out[0]];
    let spot = |out: f32, along: f32, up: f32| -> V3 {
        [
            way.at[0] + way.out[0] * out + side[0] * along,
            way.at[1] + up,
            way.at[2] + way.out[1] * out + side[1] * along,
        ]
    };
    let inside = if way.out[0] == 0.0 { INSIDE } else { INSIDE_BESIDE };
    let eye = add(spot(-inside, 0.0, 0.0), [0.0, UP, SOUTH]);
    let target = spot(SEEN[0] / 2.0, 0.0, 0.0);
    // the view alone first (its angles come from what must fit in)
    let v = GlCamera::look_at(eye, target, 1.0, 1.0, 1.0, 2.0).view;
    let axes: [V3; 3] = [0, 1, 2].map(|r| [v[r], v[4 + r], v[8 + r]]);
    let (mut wide, mut high) = (0.0f32, 0.0f32);
    let (mut near, mut far) = (f32::MAX, 0.0f32);
    for corner in 0..8 {
        let of = |bit: usize, low: f32, top: f32| if corner >> bit & 1 == 0 { low } else { top };
        let d = sub(spot(of(0, 0.0, SEEN[0]), of(1, -SEEN[1], SEEN[1]), of(2, 0.0, SEEN[2])), eye);
        let ahead = -dot(d, axes[2]);
        wide = wide.max((dot(d, axes[0]) / ahead).abs());
        high = high.max((dot(d, axes[1]) / ahead).abs());
        near = near.min(ahead);
        far = far.max(ahead);
    }
    // (a treetop nearer than all that, a hole in the ground further)
    let (near, far) = ((near - 32.0).max(16.0), far + 120.0);
    let camera = GlCamera::look_at(eye, target, 2.0 * high.atan(), wide / high, near, far);
    (camera, View { eye, axes, scale: [1.0 / wide, 1.0 / high], near, far })
}

#[cfg(test)]
mod tests {
    use super::lamps::LAMPS;
    use super::*;
    use crate::model::{Material, Mesh, Texture};
    use std::collections::HashSet;

    fn north() -> WayOut {
        WayOut { zone: 438, at: [88.0, 0.0, 16.0], out: [0.0, -1.0], season: Season::Spring }
    }

    #[test]
    fn a_point_is_where_the_view_says() {
        for out in [[0.0, -1.0], [1.0, 0.0], [-1.0, 0.0]] {
            let (camera, view) = look(&WayOut { out, ..north() });
            let p = [88.0 + out[0] * 60.0, 10.0, 16.0 + out[1] * 60.0];
            let d = sub(p, view.eye);
            let ahead = -dot(d, view.axes[2]);
            let seen = camera.project(p).unwrap();
            for a in 0..2 {
                assert!((dot(d, view.axes[a]) / ahead * view.scale[a] - seen[a]).abs() < 1e-3);
                assert!(seen[a].abs() < 1.0, "it is in the picture");
            }
            assert!(view.near < ahead && ahead < view.far);
        }
    }

    #[test]
    fn a_cut_model_keeps_only_what_it_uses() {
        let square = |x: f32, material| Mesh {
            positions: vec![[x, 0.0, 0.0], [x + 8.0, 0.0, 0.0], [x, 0.0, 8.0]],
            indices: vec![0, 1, 2],
            material,
            ..Default::default()
        };
        let material = |t| Material { texture: Some(t), ..Default::default() };
        let model = Model {
            meshes: vec![square(-400.0, 0), square(10.0, 1), square(30.0, 1)],
            materials: vec![material(0), material(1)],
            textures: ["far", "near"].map(|n| Texture { name: n.into(), ..Default::default() }).into(),
        };
        let cut = cut(&model, [0.0, 0.0]);
        assert_eq!((cut.meshes.len(), cut.materials.len(), cut.textures.len()), (2, 1, 1));
        assert_eq!(cut.textures[0].name, "near");
        assert!(cut.meshes.iter().all(|m| m.material == 0) && cut.materials[0].texture == Some(0));
    }

    #[test]
    fn a_thin_gap_is_filled_and_an_edge_stays() {
        // ground with a row missing in the middle and nothing above it (rows 0 to 3)
        let (w, h) = (6, 12);
        let missing = |y: usize| y < 4 || y == 8;
        let picture_of = |ground: [u8; 4], none: [u8; 4]| -> Vec<u8> {
            (0..w * h).flat_map(|i| if missing(i / w) { none } else { ground }).collect()
        };
        let (mut picture, mut distances) =
            (picture_of([90, 200, 90, 255], [0; 4]), picture_of([1, 2, 0, 255], [0, 0, 255, 255]));
        mend(&mut picture, &mut distances, w);
        for (i, (p, d)) in picture.as_chunks::<4>().0.iter().zip(distances.as_chunks::<4>().0).enumerate() {
            let drawn = i / w >= 4;
            assert_eq!((p[1] == 200, d[2] == 0), (drawn, drawn), "row {}", i / w);
        }
    }

    /// A square one unit wide, its corners at `x`, `y` and 0..1, in the colour of `tone`.
    pub(super) fn square(material: usize, x: f32, y: [f32; 2], tone: f32) -> Mesh {
        Mesh {
            positions: vec![[x, y[0], -1.0], [x + 1.0, y[0], -1.0], [x, y[1], -2.0], [x + 1.0, y[1], -2.0]],
            colors: vec![[tone, tone, tone, 1.0]; 4],
            indices: vec![0, 1, 2, 1, 3, 2],
            material,
            ..Default::default()
        }
    }

    #[test]
    fn the_doors_own_frame_is_left_out() {
        // a wall along the way out, from deep in the gate to a little before its door (z 0, the way out is north)
        let wall = |out: f32| Mesh {
            positions: vec![[0.0, 0.0, 100.0], [0.0, 30.0, 100.0], [0.0, 0.0, -out], [0.0, 30.0, -out]],
            colors: vec![[1.0; 4]; 4],
            indices: vec![0, 1, 2, 1, 3, 2],
            ..Default::default()
        };
        let m = Model {
            meshes: vec![wall(8.0), square(0, 0.0, [2.0; 2], 1.0), wall(20.0)],
            materials: vec![Material::default()],
            ..Default::default()
        };
        let mut m = cut(&m, [-DEEP / 2.0, -DEEP]);
        assert!(m.meshes.iter().all(|m| !m.indices.is_empty()));
        without_frame(&mut m, [0.0; 3], &Doorway { at: [0.0; 3], out: [0.0, -1.0] });
        // what is left of the gate's own wall goes; the sill before the door and a wall that goes on stay
        assert_eq!(m.meshes.iter().map(|m| m.indices.is_empty()).collect::<Vec<_>>(), [true, false, false]);
    }

    #[test]
    fn black_is_black_only_where_no_light_shines() {
        let lantern = Mesh {
            colors: vec![[1.0; 4], [1.0; 4], [0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0]],
            ..square(0, 0.0, [2.0; 2], 0.0)
        };
        let mut m = Model {
            meshes: vec![lantern, square(0, 0.0, [2.0; 2], 0.8), square(1, 0.0, [2.0; 2], 0.0)],
            materials: [true, false].map(|lit| Material { lit, ..Default::default() }).into(),
            ..Default::default()
        };
        lights_on(&mut m);
        let tones: Vec<_> =
            m.meshes.iter().map(|m| (m.colors[0][0], m.colors[3][0], m.colors[3][3])).collect();
        assert_eq!(tones, [(1.0, 1.0, 1.0), (0.8, 0.8, 1.0), (0.0, 0.0, 1.0)]);
    }

    /// A place with one ground, `name`d as its picture, and as much bare ground.
    pub(super) fn ground_of(name: &str, tone: [u8; 4]) -> Model {
        let picture =
            |name: &str, p: [u8; 4]| Texture { name: name.into(), width: 1, height: 1, rgba: p.to_vec() };
        let flat = |material, x: f32| Mesh {
            material,
            positions: vec![[x, 0.0, -60.0], [x + 20.0, 0.0, -60.0], [x, 0.0, -40.0]],
            indices: vec![0, 1, 2],
            ..Default::default()
        };
        let of = |t| Material { texture: Some(t), ..Default::default() };
        Model {
            meshes: vec![flat(0, 0.0), flat(1, -20.0)],
            materials: vec![of(0), of(1)],
            textures: vec![picture(name, tone), picture("michi01", [128, 128, 128, 255])],
        }
    }

    /// Each way out of the base ROM's gates (their map files: [`GATES`]) and what is seen there, in `season`.
    fn gates(rom: &Rom<&[u8]>, season: Season) -> Vec<(String, WayOut, Outlook)> {
        /// A way out: the middle of the opening, and the way out of it.
        type Way = ([f32; 3], [f32; 2]);
        const GATES: [(u32, [Way; 2]); 3] = [
            (826, [([88.0, 4.0, 16.0], [0.0, -1.0]), ([88.0, 4.0, 232.0], [0.0, 1.0])]),
            (906, [([88.0, 4.0, 16.0], [0.0, -1.0]), ([88.0, 4.0, 232.0], [0.0, 1.0])]),
            (852, [([32.0, 4.0, 84.0], [-1.0, 0.0]), ([240.0, 4.0, 84.0], [1.0, 0.0])]),
        ];
        let headers = rom.narc_view(mapfmt::paths::ZONE_HEADERS).unwrap();
        let matrices = rom.narc_view(mapfmt::paths::MATRICES).unwrap();
        let count = headers.file(0).unwrap().len() / 48;
        let mut out = Vec::new();
        for zone in 0..count {
            let matrix =
                u16::from_le_bytes(headers.file(0).unwrap()[zone * 48 + 4..][..2].try_into().unwrap());
            let Some(Ok(matrix)) = matrices.file(usize::from(matrix)).map(mapfmt::Matrix::parse) else {
                continue;
            };
            let Some((_, ways)) =
                GATES.iter().find(|g| matrix.zones.is_none() && matrix.maps.first() == Some(&g.0))
            else {
                continue;
            };
            for (at, way) in ways {
                let way = WayOut { zone: zone as u32, at: *at, out: *way, season };
                match Outlook::read(rom, &way) {
                    Ok(o) => out.push((format!("{zone} {:?} to {}", way.out, o.zone), way, o)),
                    Err(e) => eprintln!("{zone} {:?}: {e}", way.out),
                }
            }
        }
        out
    }

    /// Every gate has something in the wind in every season, and winter's is snow but in the desert.
    /// `--nocapture` lists them, and their lamps.
    #[test]
    fn every_gate_has_its_seasons() {
        let Some(path) = ndsfs::default_rom_path() else { return eprintln!("no ROM: skipped") };
        let bytes = std::fs::read(path).unwrap();
        let rom = Rom::from_bytes(&bytes[..]).unwrap();
        for (name, _, o) in gates(&rom, Season::Winter) {
            let names: HashSet<&str> = o
                .models
                .iter()
                .flat_map(|m| &m.model.textures)
                .map(|t| t.name.as_str())
                .filter(|n| LAMPS.iter().any(|l| n.contains(l)))
                .collect();
            println!(
                "{name}: snow {:.2} sand {:.2} plenty {:.2} | lamps {} {names:?}",
                o.blown.snow.share,
                o.blown.sand.share,
                o.blown.plenty,
                o.lamps.at.len()
            );
            assert!((o.blown.snow.share > 0.0) != (o.blown.sand.share > 0.0), "{name}");
        }
        for (name, _, o) in gates(&rom, Season::Summer) {
            println!(
                "{name}: leaves {:.2} petals {:.2} sand {:.2} {:?}",
                o.blown.leaves.share, o.blown.petals.share, o.blown.sand.share, o.blown.tints[0]
            );
        }
    }

    /// The base ROM's gate north of Aspertia: its north door leads to Route 19.
    #[test]
    fn a_gate_looks_out_on_the_place_it_leads_to() {
        let Some(path) = ndsfs::default_rom_path() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let rom = Rom::from_bytes(&bytes[..]).unwrap();
        let o = Outlook::read(&rom, &north()).unwrap();
        assert_eq!(o.zone, 437);
        assert!(!o.models.is_empty());
        assert!(Outlook::read(&rom, &WayOut { at: [88.0, 0.0, 120.0], ..north() }).is_err(), "no door there");
    }
}
