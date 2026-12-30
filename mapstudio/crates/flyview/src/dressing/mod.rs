//! The dressing room (docs/DRESS_UP.md "The room"): backstage at the Musical's theatre, where a
//! Pokémon stands on a small low-poly stage and is dressed. Built from the game's own models and
//! pictures, read from the player's ROM at run time (`src/dressup/room.json`: [`file`]), with
//! plain shapes of ours where the game has none ([`shapes`]), its light worked out once
//! ([`light`]).
//!
//! The Pokémon isn't here: it is a sharp-edged picture the app draws over the room, and so is its
//! other side in the mirror. [`Room::view`] says where both go.
//!
//! - [`file`]: what stands where, as data. - `shapes`, `paint`, `light`: how it is made.
//! - this file: reading the ROM ([`Room::read`]) and one moment's camera ([`Room::view`]).

pub mod file;
mod light;
mod paint;
mod shapes;

use crate::cut;
use crate::gl::{Beyond, DrawOptions, GlCamera, ModelInstance, ObjectParams};
use crate::model::{push_quad, Material, Mesh, Model, Texture, BLOCK_TILES, TILE_UNITS};
use crate::scene::Parts;
use crate::vec3::{add, mul, V3};
use file::{PartFile, PictureFile, PlaceFile, RoomFile, What};
use std::collections::HashMap;
use std::sync::Arc;

/// The room, built.
pub struct Room {
    model: Arc<Model>,
    camera: file::CameraFile,
    feet: V3,
    /// The mirror's glass: top left, top right, bottom right, bottom left.
    glass: [V3; 4],
    /// What it shows, where it seems to be, and where the Pokémon's feet are there.
    mirrored: Arc<Model>,
    mirrored_feet: V3,
}

/// Where the Pokémon is in the picture: from the app's layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    /// Its feet, in shares of the picture (0, 0 = top left).
    pub feet: [f32; 2],
    /// How high the picture is for the room's camera: 1 = as its file says, 2 = twice as near.
    pub zoom: f32,
}

/// One moment: the camera, and where things land in the picture (pixels from its top left).
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// The camera to draw with.
    pub camera: GlCamera,
    /// The Pokémon's feet.
    pub feet: [f32; 2],
    /// Pixels a room unit is where the Pokémon stands.
    pub unit: f32,
    /// The mirror's glass: top left, top right, bottom right, bottom left.
    pub glass: [[f32; 2]; 4],
    /// The Pokémon's feet in the mirror.
    pub mirrored_feet: [f32; 2],
    /// Pixels a room unit is where it stands in the mirror.
    pub mirrored_unit: f32,
}

/// The room with everything in its place and no light on yet: all that is read from the ROM.
/// [`Unlit::light`] takes most of the time and needs the ROM no more.
pub struct Unlit<'f> {
    builder: Builder<'f>,
    glass: [V3; 4],
}

impl Unlit<'_> {
    /// The room with its light worked out. `go_on` is asked every few milliseconds: `false`
    /// stops it (`None`), so an app that closes the room meanwhile doesn't wait for it.
    pub fn light(self, go_on: &dyn Fn() -> bool) -> Option<Room> {
        let file = self.builder.file;
        let pieces: Vec<bool> = self.builder.pieces.iter().map(|p| p.mirrored).collect();
        Some(Room::of(self.builder.lit(go_on)?, &pieces, file, self.glass))
    }
}

#[cfg(test)]
impl Unlit<'_> {
    /// The room as big as it gets, without its light (slow in a debug build).
    fn dark(self) -> Room {
        let file = self.builder.file;
        let pieces: Vec<bool> = self.builder.pieces.iter().map(|p| p.mirrored).collect();
        let mut model = self.builder.out;
        model.meshes.iter_mut().for_each(|m| *m = light::cut_small(m));
        Room::of(model, &pieces, file, self.glass)
    }
}

impl Room {
    /// The finished `model`; `mirrored`: which of its meshes the mirror shows.
    fn of(model: Model, mirrored: &[bool], file: &RoomFile, glass: [V3; 4]) -> Room {
        let shows = &file.glass.shows;
        let [x0, y0, z0, x1, y1, z1] = shows.inside;
        let there = Frame::turned(shows.turn, [-1.0, 1.0, 1.0], shows.at);
        let mut seen = Model { textures: model.textures.clone(), ..Default::default() };
        for (mesh, _) in model.meshes.iter().zip(mirrored).filter(|(_, &m)| m) {
            let mut mesh = cut::clip_box(mesh, [x0, y0, z0], [x1, y1, z1]);
            there.carry(&mut mesh, mul(file.feet, -1.0));
            let mat = model.materials[mesh.material].clone();
            mesh.material = seen.materials.len();
            seen.materials.push(mat);
            seen.meshes.push(mesh);
        }
        Room {
            model: Arc::new(model),
            camera: file.camera.clone(),
            feet: file.feet,
            glass,
            mirrored: Arc::new(seen),
            mirrored_feet: shows.at,
        }
    }

    /// Builds the room `file` describes from the game's parts in `rom`.
    pub fn read<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>, file: &RoomFile) -> Result<Room, String> {
        Room::gather(rom, file)?.light(&|| true).ok_or_else(|| "stopped".to_string())
    }

    /// Reads the game's parts from `rom` and puts them where `file` says.
    pub fn gather<'f, B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>, file: &'f RoomFile) -> Result<Unlit<'f>, String> {
        let mut source = Source { parts: Parts::open(rom)?, maps: HashMap::new() };
        let mut b = Builder { file, out: Model::default(), pieces: Vec::new(), textures: HashMap::new() };
        let mut frames: HashMap<&str, Frame> = HashMap::new();
        for p in &file.place {
            let base = match p.on.as_str() {
                "" => Frame::default(),
                on => *frames.get(on).ok_or(format!("{on:?} isn't placed before {:?}", p.name))?,
            };
            for more in p.moves() {
                let frame = base.with(p, more);
                b.put(&mut source, p, &frame)?;
                if !p.name.is_empty() && !frames.contains_key(p.name.as_str()) {
                    frames.insert(&p.name, frame);
                }
            }
        }
        let hung =
            frames.get(file.glass.of.as_str()).ok_or(format!("no {:?} for the glass", file.glass.of))?;
        let ([x0, y0, x1, y1], z) = (file.glass.rect, file.glass.z);
        let glass = [[x0, y1, z], [x1, y1, z], [x1, y0, z], [x0, y0, z]].map(|p| hung.point(p));
        Ok(Unlit { builder: b, glass })
    }

    /// The room's model, for [`crate::gl::GlScene::upload`].
    pub fn models(&self) -> Vec<ModelInstance> {
        vec![standing(self.model.clone())]
    }

    /// What the mirror shows, for [`crate::gl::GlScene::set_beyond`].
    pub fn mirror(&self) -> Beyond {
        let mut pane = Mesh::default();
        let [a, b, c, d] = self.glass;
        push_quad(&mut pane, [d, c, b, a], [0.0, 0.0, 1.0], [1.0; 4], [[0.0; 2]; 4]);
        let pane = Model { meshes: vec![pane], materials: vec![Material::default()], ..Default::default() };
        Beyond { scene: standing(self.mirrored.clone()), pane: standing(Arc::new(pane)) }
    }

    /// How a frame is drawn.
    pub fn options() -> DrawOptions {
        DrawOptions { clear: [0.03, 0.02, 0.06, 1.0], ..Default::default() }
    }

    /// The camera with the Pokémon turned `turned` of the way round (0 = its front, 1 = its back)
    /// in a picture `size` pixels big.
    pub fn view(&self, turned: f32, framing: Framing, size: (u32, u32)) -> View {
        let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
        let c = &self.camera;
        let k = turned.clamp(0.0, 1.0);
        let eye: V3 = std::array::from_fn(|a| c.eye[a] + (c.eye_back[a] - c.eye[a]) * k);
        let mut camera = GlCamera::look_at(eye, c.target, c.fov.to_radians(), w / h, 10.0, 2000.0);
        let zoom = framing.zoom.max(0.1);
        camera.proj[0] *= zoom;
        camera.proj[5] *= zoom;
        // the picture is slid until the feet are where the layout wants them (the lens moves, not
        // the eye: the room keeps its shape however wide the window)
        let at = camera.clip(self.feet);
        for (axis, want) in [(0, framing.feet[0] * 2.0 - 1.0), (1, 1.0 - framing.feet[1] * 2.0)] {
            // (clip w = -z of the camera, so a lens shift is a number in the third column)
            camera.proj[8 + axis] += at[axis] / at[3] - want;
        }
        let pixel = |p: V3| {
            let c = camera.clip(p);
            [(c[0] / c[3] * 0.5 + 0.5) * w, (0.5 - c[1] / c[3] * 0.5) * h]
        };
        let feet = pixel(self.feet);
        let unit = |p: V3| pixel(p)[1] - pixel(add(p, [0.0, 1.0, 0.0]))[1];
        View {
            camera,
            feet,
            unit: unit(self.feet),
            glass: self.glass.map(pixel),
            mirrored_feet: pixel(self.mirrored_feet),
            mirrored_unit: unit(self.mirrored_feet),
        }
    }

    /// Triangles in the room and in its mirror.
    pub fn triangles(&self) -> usize {
        self.model.meshes.iter().chain(&self.mirrored.meshes).map(|m| m.indices.len() / 3).sum()
    }
}

/// A model already where it belongs.
fn standing(model: Arc<Model>) -> ModelInstance {
    ModelInstance { model, origin: [0.0; 3], params: ObjectParams::default() }
}

impl PlaceFile {
    /// How far each of them stands from `at`.
    fn moves(&self) -> Vec<V3> {
        match self.round {
            Some(r) => (0..r.sides)
                .flat_map(|side| (0..r.each).map(move |k| (side, (k as f32 + 0.5) / r.each as f32)))
                .map(|(side, k)| {
                    let [a, b] = [side, side + 1].map(|c| shapes::corner(c, r.sides, r.radius, 0.0));
                    add(mul(a, 1.0 - k), mul(b, k))
                })
                .collect(),
            None => std::iter::once([0.0; 3]).chain(self.also.iter().copied()).collect(),
        }
    }
}

/// Where a placement's own coordinates lie in the room: turned, grown, moved.
#[derive(Clone, Copy)]
struct Frame {
    axes: [V3; 3],
    at: V3,
}

impl Default for Frame {
    fn default() -> Frame {
        Frame { axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], at: [0.0; 3] }
    }
}

impl Frame {
    fn point(&self, p: V3) -> V3 {
        add(self.at, self.way(p))
    }

    fn way(&self, d: V3) -> V3 {
        (0..3).fold([0.0; 3], |sum, k| add(sum, mul(self.axes[k], d[k])))
    }

    /// Turned `turn` degrees (counter-clockwise from above), grown and moved to `at`.
    fn turned(turn: f32, scale: V3, at: V3) -> Frame {
        let (s, c) = turn.to_radians().sin_cos();
        let axes = [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]];
        Frame { axes: std::array::from_fn(|k| mul(axes[k], scale[k])), at }
    }

    /// A placement `p` in these coordinates, moved by `more`.
    fn with(&self, p: &PlaceFile, more: V3) -> Frame {
        let own = Frame::turned(p.turn, p.scale, add(p.at, more));
        Frame { axes: own.axes.map(|a| self.way(a)), at: self.point(own.at) }
    }

    /// `mesh`, first moved by `by`, from these coordinates into the room's.
    fn carry(&self, mesh: &mut Mesh, by: V3) {
        mesh.positions.iter_mut().for_each(|q| *q = self.point(add(*q, by)));
        // (nothing here is sheared, and grown unevenly only a little: good enough for light)
        mesh.normals.iter_mut().for_each(|n| *n = crate::vec3::norm(self.way(*n)));
        if self.mirrored() {
            mesh.indices.as_chunks_mut::<3>().0.iter_mut().for_each(|t| t.swap(1, 2));
        }
    }

    /// Mirrored: its triangles are the other way round.
    fn mirrored(&self) -> bool {
        crate::vec3::dot(crate::vec3::cross(self.axes[0], self.axes[1]), self.axes[2]) < 0.0
    }
}

/// The ROM's map models, each read once.
struct Source<'a> {
    parts: Parts<'a>,
    maps: HashMap<(u32, u32), Model>,
}

impl Source<'_> {
    fn map(&mut self, zone: u32, map: u32) -> Result<&Model, String> {
        if !self.maps.contains_key(&(zone, map)) {
            let mut m = self.parts.map_model(map, zone)?.ok_or(format!("map file {map} has no model"))?;
            // back to the map's own coordinates, its middle at 0
            let half = BLOCK_TILES as f32 * TILE_UNITS / 2.0;
            for p in m.meshes.iter_mut().flat_map(|x| &mut x.positions) {
                *p = [p[0] - half, p[1], p[2] - half];
            }
            self.maps.insert((zone, map), m);
        }
        Ok(&self.maps[&(zone, map)])
    }

    fn picture(&mut self, p: &PictureFile) -> Result<Texture, String> {
        let m = self.map(p.zone, p.map)?;
        let found =
            m.materials.iter().find(|x| x.name == p.material).and_then(|x| m.textures.get(x.texture?));
        let t = found.ok_or(format!("map file {} has no picture {:?}", p.map, p.material))?;
        let t = p.crop.map_or_else(|| t.clone(), |c| shapes::cropped(t, c));
        Ok(paint::painted(&t, &p.paint))
    }

    /// A part's meshes, moved to its origin, each with its material and picture.
    fn part(&mut self, name: &str, p: &PartFile) -> Result<Vec<(Mesh, Material, Option<Texture>)>, String> {
        let building;
        let m = match (p.map, p.building) {
            (Some(map), None) => self.map(p.zone, map)?,
            (None, Some(id)) => {
                building = self.parts.building(p.zone, id)?.ok_or(format!("no building {id}"))?;
                &building
            }
            _ => return Err(format!("{name}: a part is of a map or a building")),
        };
        let mut out = Vec::new();
        for mesh in &m.meshes {
            let Some(mat) = m.materials.get(mesh.material) else { continue };
            if !p.materials.is_empty() && !p.materials.contains(&mat.name) {
                continue;
            }
            let mut cut = match p.inside {
                Some([x0, y0, z0, x1, y1, z1]) => cut::clip_box(mesh, [x0, y0, z0], [x1, y1, z1]),
                None => mesh.clone(),
            };
            if cut.indices.is_empty() {
                continue;
            }
            cut.positions.iter_mut().for_each(|q| *q = add(*q, mul(p.origin, -1.0)));
            let paint = p.paint.get(&mat.name).or_else(|| p.paint.get("")).copied().unwrap_or_default();
            let picture = mat.texture.and_then(|t| m.textures.get(t)).map(|t| paint::painted(t, &paint));
            out.push((cut, mat.clone(), picture));
        }
        if out.is_empty() {
            Err(format!("{name}: nothing of it is there"))
        } else {
            Ok(out)
        }
    }
}

/// One mesh's [`PlaceFile::shines`] and [`PlaceFile::mirrored`].
struct Piece {
    shines: bool,
    mirrored: bool,
}

/// The room being put together.
struct Builder<'f> {
    file: &'f RoomFile,
    out: Model,
    /// What the file says of each of `out`'s meshes.
    pieces: Vec<Piece>,
    /// Pictures already in `out`, by a name of their own.
    textures: HashMap<String, usize>,
}

impl Builder<'_> {
    fn put(&mut self, source: &mut Source<'_>, p: &PlaceFile, frame: &Frame) -> Result<(), String> {
        if let What::Part(name) = &p.what {
            let part = self.file.parts.get(name).ok_or(format!("no part {name:?}"))?;
            for (mesh, mut mat, picture) in source.part(name, part)? {
                let key = format!("{name}/{}", mat.name);
                mat.texture = picture.map(|t| self.texture(key, t));
                mat.lit = false;
                self.add(mesh, mat, p, frame);
            }
            return Ok(());
        }
        for (picture, mesh) in shapes::shape(&p.what) {
            let mut mat = Material::default();
            if let shapes::Picture::Named(name) = picture {
                mat.name = name.to_string();
                mat.texture = Some(match self.textures.get(name) {
                    Some(&t) => t,
                    None => {
                        let file = self.file.pictures.get(name).ok_or(format!("no picture {name:?}"))?;
                        let t = source.picture(file)?;
                        self.texture(name.to_string(), t)
                    }
                });
            }
            self.add(mesh, mat, p, frame);
        }
        Ok(())
    }

    fn texture(&mut self, key: String, t: Texture) -> usize {
        *self.textures.entry(key).or_insert_with(|| {
            self.out.textures.push(t);
            self.out.textures.len() - 1
        })
    }

    fn add(&mut self, mut mesh: Mesh, mat: Material, p: &PlaceFile, frame: &Frame) {
        frame.carry(&mut mesh, [0.0; 3]);
        for c in &mut mesh.colors {
            *c = [c[0] * p.tint[0], c[1] * p.tint[1], c[2] * p.tint[2], c[3] * p.alpha];
        }
        mesh.material = self.out.materials.len();
        self.out.materials.push(mat);
        self.out.meshes.push(mesh);
        self.pieces.push(Piece { shines: p.shines, mirrored: p.mirrored });
    }

    /// The room with its light on (`None`: `go_on` said to stop).
    fn lit(mut self, go_on: &dyn Fn() -> bool) -> Option<Model> {
        // (what is see-through casts no shadow)
        let solid = |m: &Mesh| m.colors.iter().all(|c| c[3] > 0.99);
        let shadows = light::Shadows::new(
            self.out
                .meshes
                .iter()
                .zip(&self.pieces)
                .filter(|(m, piece)| !piece.shines && solid(m))
                .map(|(m, _)| m),
        );
        for (m, piece) in self.out.meshes.iter_mut().zip(&self.pieces) {
            if !piece.shines && solid(m) {
                *m = light::cut_small(m);
                if !light::light(m, &self.file.light, &shadows, go_on) {
                    return None;
                }
            }
        }
        Some(self.out)
    }
}

#[cfg(test)]
mod tests;
