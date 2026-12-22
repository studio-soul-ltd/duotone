//! Our own models for the island's machines and nodes (docs/POCKET_DIMENSION.md decision D4b,
//! "Built: the machines' own models"): Blockbench projects (or glTF) in `art/pocket/machines/`,
//! built into the library by `build.rs`, named by the kit (`{"from": "model", "file":
//! "sawmill.bbmodel"}`: [`super::kit::PartFile::Model`]). Our art, not the ROM's: they draw
//! the same with or without a ROM.
//!
//! **Three looks by state, from the model's own animations.** A model's clips named `idle`,
//! `working` and `full` ([`MachineState::name`]) play on loop while its machine is in that
//! state; a missing one falls back to `idle`, and with none the model stands still. Nothing here
//! knows one machine from another: a new machine is a model file and a kit line.
//!
//! **How a model moves.** Its bones (Blockbench's groups, glTF's nodes: [`dsmodel::rig`]) that
//! no clip ever moves are its [`Motion::still`] part, drawn with the island's other machines in
//! one model; each bone that moves is a [`Piece`] of its own, uploaded once for every machine
//! of its kind and drawn at each by a transform every frame ([`Motion::poses`],
//! [`super::animated`]: `GlScene::set_placements`), so a frame sends a few matrices, never
//! triangles.

use super::kit::LIFT;
use super::layout::MachineState;
use crate::model::{Material, Mesh, Model, Texture};
use dsmodel::math::{poly_normal, Mat4};
use dsmodel::rig::Rig;
use std::collections::BTreeMap;
use std::sync::Arc;

// (the list `build.rs` wrote: `FILES`)
include!(concat!(env!("OUT_DIR"), "/machine_models.rs"));

/// The bytes of our model `file` (`sawmill.bbmodel`), if it is built in.
pub fn file(name: &str) -> Option<&'static [u8]> {
    FILES.iter().find(|(n, _)| *n == name).map(|(_, b)| *b)
}

/// The names of the models built in.
pub fn names() -> impl Iterator<Item = &'static str> {
    FILES.iter().map(|(n, _)| *n)
}

/// A model read for the island: its whole look standing still (idle's first moment) and, when
/// a clip moves part of it, how.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub model: Model,
    pub motion: Option<Motion>,
}

/// A model whose clips move some of its bones.
#[derive(Clone, Debug, PartialEq)]
pub struct Motion {
    rig: Rig,
    /// The rig's [`Rig::rest_inverse`], kept (the same every frame).
    rest_inverse: Vec<Mat4>,
    /// The part's space (lifted, turned and scaled as the kit says) from the model's own, and
    /// back: the rig's transforms are in the model's own.
    to_part: Mat4,
    from_part: Mat4,
    /// The bones no clip moves, in the part's space.
    pub still: Model,
    /// The bones that move, each with its triangles resting in the part's space.
    pub pieces: Vec<Piece>,
    /// The clip for each state (idle, working, full; [`MachineState`]'s order).
    clips: [Option<usize>; 3],
}

/// One moving bone's triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// Its bone in the rig.
    pub bone: usize,
    /// (shared by every machine of its kind: the island uploads it once, [`super::animated`];
    /// only the materials and pictures it uses)
    pub model: Arc<Model>,
}

/// The states in [`Motion::clips`]' order.
const STATES: [MachineState; 3] = [MachineState::Idle, MachineState::Working, MachineState::Full];

impl Motion {
    /// The clip `state` plays: its own, else idle's, else none (at rest).
    fn clip_of(&self, state: MachineState) -> Option<usize> {
        let k = STATES.iter().position(|&s| s == state).unwrap_or(0);
        self.clips[k].or(self.clips[0])
    }

    /// Each piece's transform in the part's space at `t` seconds of `state`'s clip (on loop),
    /// in [`Motion::pieces`]' order.
    pub fn poses(&self, state: MachineState, t: f32) -> Vec<Mat4> {
        let (mut bones, mut out) = (Vec::new(), Vec::new());
        self.poses_into(state, t, &mut bones, &mut out);
        out
    }

    /// [`Motion::poses`] into `out` (emptied first), `bones` its working list: nothing
    /// allocated once both have grown (the island poses its machines every frame).
    pub fn poses_into(&self, state: MachineState, t: f32, bones: &mut Vec<Mat4>, out: &mut Vec<Mat4>) {
        self.rig.pose_into(self.clip_of(state), t, &self.rest_inverse, bones);
        out.clear();
        out.extend(self.pieces.iter().map(|p| self.to_part.mul(&bones[p.bone]).mul(&self.from_part)));
    }

    /// How long `state`'s clip lasts, seconds (0: it has none).
    pub fn length(&self, state: MachineState) -> f32 {
        self.clip_of(state).and_then(|c| self.rig.clips().get(c)).map_or(0.0, |c| c.length)
    }
}

/// Reads model `name` (the kit's `file`) from `bytes`: grown `scale` times, turned `turn`
/// degrees counter-clockwise from above, its pictures named in `tint` multiplied by their
/// colour (one model, several colours: the Apricorn trees' fruit), standing on the grass
/// ([`LIFT`]) with its origin at the footprint's middle (the artist's rules:
/// `art/pocket/machines/README.md`). `pictures` replaces the model's pictures, by name (dsmodel's:
/// a Blockbench picture's name without `.png`, `"wood"` for `wood.png`), with the game's (the kit reads them from the
/// ROM); a name the model has no picture of is an error (a misspelt kit line would otherwise
/// quietly draw our own picture).
pub fn load(
    name: &str,
    bytes: &[u8],
    scale: f32,
    turn: f32,
    tint: &BTreeMap<String, [u8; 3]>,
    pictures: &BTreeMap<String, Texture>,
) -> Result<Loaded, String> {
    let scene = dsmodel::parse_rigged(bytes).map_err(|e| format!("{name}: {e}"))?;
    let rig = scene.rig.clone().unwrap_or_default();
    let k = scale * scene.unit_scale;
    let to_part = Mat4::translate([0.0, LIFT, 0.0]).mul(&Mat4::axis(1, turn)).mul(&Mat4::scale([k, k, k]));
    let from_part = to_part.inverse_affine().ok_or(format!("{name}: a scale of 0"))?;
    if let Some(slot) = pictures.keys().find(|k| !scene.textures.iter().any(|t| t.name == **k)) {
        return Err(format!("{name}: the model has no picture {slot:?}"));
    }
    let textures: Vec<Texture> = scene
        .textures
        .iter()
        .map(|t| {
            let own = || Texture {
                name: t.name.clone(),
                width: t.width as usize,
                height: t.height as usize,
                rgba: t.rgba.clone(),
            };
            // the game's picture keeps our name: the materials and the tint find it by it
            let picture =
                pictures.get(&t.name).map_or_else(own, |g| Texture { name: t.name.clone(), ..g.clone() });
            match tint.get(&t.name) {
                Some(&c) => tinted(&picture, c),
                None => picture,
            }
        })
        .collect();
    let materials: Vec<Material> = scene
        .materials
        .iter()
        .map(|m| Material {
            name: m.name.clone(),
            texture: m.texture,
            clamp: m.wrap.map(|w| w == dsmodel::Wrap::Clamp),
            flip: m.wrap.map(|w| w == dsmodel::Wrap::Mirror),
            ..Default::default()
        })
        .collect();
    // each bone's meshes, in the part's space (the materials and pictures stay shared until a
    // moving piece takes the ones it uses)
    let bones = rig.bones().len().max(1);
    let mut by_bone: Vec<Vec<Mesh>> = vec![Vec::new(); bones];
    for src in &scene.meshes {
        let colour = scene.materials.get(src.material).map_or([1.0; 4], |m| m.color);
        let mut mesh = Mesh { material: src.material, ..Default::default() };
        for poly in &src.polys {
            let corners: Vec<[f32; 3]> =
                poly.iter().map(|&i| to_part.point(src.positions[i as usize])).collect();
            let n = poly_normal(&corners);
            let base = mesh.positions.len() as u32;
            for (&i, c) in poly.iter().zip(&corners) {
                let i = i as usize;
                mesh.positions.push(*c);
                mesh.normals.push(n);
                mesh.uvs.push(src.uvs.get(i).copied().unwrap_or([0.0; 2]));
                let v = src.colors.get(i).copied().unwrap_or([1.0; 4]);
                mesh.colors.push([0, 1, 2, 3].map(|c| v[c] * colour[c]));
            }
            // a fan: a quad is two triangles
            for j in 1..poly.len().saturating_sub(1) as u32 {
                mesh.indices.extend_from_slice(&[base, base + j, base + j + 1]);
            }
        }
        if let Some(m) = by_bone.get_mut(src.bone) {
            m.push(mesh);
        }
    }
    let moving = rig.moving();
    let is_moving = |b: usize| moving.get(b).copied().unwrap_or(false);
    let mut still_meshes = Vec::new();
    let mut pieces = Vec::new();
    for (bone, meshes) in by_bone.into_iter().enumerate() {
        if meshes.is_empty() {
            continue;
        }
        if is_moving(bone) {
            pieces.push(Piece { bone, model: Arc::new(only_what_it_uses(meshes, &materials, &textures)) });
        } else {
            still_meshes.extend(meshes);
        }
    }
    let still = Model { meshes: still_meshes, materials, textures };
    if still.meshes.is_empty() && pieces.is_empty() {
        return Err(format!("{name}: no triangles"));
    }
    let clips = STATES.map(|s| rig.clip(s.name()));
    let rest_inverse = rig.rest_inverse();
    let motion = Motion { rig, rest_inverse, to_part, from_part, still, pieces, clips };
    // the whole model standing still: the moving pieces as idle's first moment shows them
    let mut whole = motion.still.clone();
    for (p, pose) in motion.pieces.iter().zip(motion.poses(MachineState::Idle, 0.0)) {
        for mesh in &p.model.meshes {
            let mut mesh = mesh.clone();
            for v in &mut mesh.positions {
                *v = pose.point(*v);
            }
            for n in &mut mesh.normals {
                *n = pose.normal(*n);
            }
            whole.meshes.push(mesh);
        }
    }
    let motion = (!motion.pieces.is_empty()).then_some(motion);
    Ok(Loaded { model: whole, motion })
}

/// A model of `meshes` (numbering `materials`, which number `textures`) with only the materials
/// they use and the pictures those use, copied (a piece is uploaded on its own: it needn't carry
/// the whole model's pictures).
fn only_what_it_uses(mut meshes: Vec<Mesh>, all_materials: &[Material], all_textures: &[Texture]) -> Model {
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut material_of = BTreeMap::new();
    let mut texture_of = BTreeMap::new();
    for mesh in &mut meshes {
        let old = mesh.material;
        mesh.material = *material_of.entry(old).or_insert_with(|| {
            let mut mat = all_materials.get(old).cloned().unwrap_or_default();
            mat.texture = mat.texture.and_then(|t| {
                let picture = all_textures.get(t)?;
                Some(*texture_of.entry(t).or_insert_with(|| {
                    textures.push(picture.clone());
                    textures.len() - 1
                }))
            });
            materials.push(mat);
            materials.len() - 1
        });
    }
    Model { meshes, materials, textures }
}

/// `picture` with every pixel multiplied by `colour` (255: unchanged).
pub fn tinted(picture: &Texture, colour: [u8; 3]) -> Texture {
    let mut out = picture.clone();
    for px in out.rgba.as_chunks_mut::<4>().0 {
        for (v, c) in px.iter_mut().zip(colour) {
            *v = (u16::from(*v) * u16::from(c) / 255) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A post and a wheel turning round z in `working`, a pile shrunk to nothing in `idle`.
    const WHEEL: &str = r#"{"meta":{"format_version":"4.10"},"resolution":{"width":16,"height":16},
        "elements":[
          {"uuid":"post","from":[-2,0,-2],"to":[2,10,2],"faces":{"up":{"uv":[0,0,1,1],"texture":0}}},
          {"uuid":"rim","from":[9,9,-1],"to":[11,11,1],"faces":{"north":{"uv":[0,0,1,1],"texture":0}}},
          {"uuid":"pile","from":[4,0,4],"to":[6,2,6],"faces":{"up":{"uv":[0,0,1,1],"texture":0}}}],
        "outliner":[{"name":"root","uuid":"g0","origin":[0,0,0],"children":["post",
          {"name":"wheel","uuid":"g1","origin":[0,10,0],"children":["rim"]},
          {"name":"pile","uuid":"g2","origin":[5,0,5],"children":["pile"]}]}],
        "textures":[],
        "animations":[{"name":"working","loop":"loop","length":1,"animators":{
          "g1":{"name":"wheel","type":"bone","keyframes":[
            {"channel":"rotation","data_points":[{"x":"0","y":"0","z":"0"}],"time":0,"interpolation":"linear"},
            {"channel":"rotation","data_points":[{"x":"0","y":"0","z":"360"}],"time":1,"interpolation":"linear"}]}}},
          {"name":"idle","loop":"loop","length":1,"animators":{
          "g2":{"name":"pile","type":"bone","keyframes":[
            {"channel":"scale","data_points":[{"x":"0","y":"0","z":"0"}],"time":0,"interpolation":"step"}]}}}]}"#;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    #[test]
    fn still_bones_and_moving_pieces() {
        let l = load("wheel", WHEEL.as_bytes(), 1.0, 0.0, &BTreeMap::new(), &BTreeMap::new()).unwrap();
        let m = l.motion.unwrap();
        // the post stands still; the wheel and the pile move (one piece each)
        assert_eq!(m.still.meshes.len(), 1);
        assert_eq!(m.pieces.len(), 2);
        // standing on the grass
        assert!(m.still.meshes[0].positions.iter().all(|p| p[1] >= LIFT - 1e-4));
        // a quarter second into working: the rim a quarter turn round the hub
        let wheel = m.pieces.iter().position(|p| p.bone == 2).unwrap();
        let pose = m.poses(MachineState::Working, 0.25)[wheel];
        assert!(close(pose.point([10.0, 10.0 + LIFT, 0.0]), [0.0, 20.0 + LIFT, 0.0]));
        // full has no clip of its own: idle's (the pile hidden, the wheel at rest)
        let pile = m.pieces.iter().position(|p| p.bone == 3).unwrap();
        let full = m.poses(MachineState::Full, 0.5);
        assert!(close(full[pile].point([4.0, 2.0 + LIFT, 6.0]), [5.0, LIFT, 5.0]));
        assert!(close(full[wheel].point([10.0, 10.0 + LIFT, 0.0]), [10.0, 10.0 + LIFT, 0.0]));
        assert_eq!(m.length(MachineState::Working), 1.0);
        // the whole still model shows idle's first moment: the pile shrunk to its pivot
        let ys: Vec<f32> = l.model.meshes.iter().flat_map(|x| &x.positions).map(|p| p[1]).collect();
        assert!(ys.iter().all(|&y| y >= LIFT - 1e-3));
    }

    #[test]
    fn grown_turned_and_tinted() {
        let mut tint = BTreeMap::new();
        tint.insert("fruit".to_string(), [255, 0, 0]);
        let l = load("wheel", WHEEL.as_bytes(), 2.0, 90.0, &tint, &BTreeMap::new()).unwrap();
        let m = l.motion.unwrap();
        // grown twice and turned a quarter: the post's top (2 across) now spans z ±4
        let p = &m.still.meshes[0].positions;
        assert!(p.iter().all(|v| (v[1] - (20.0 + LIFT)).abs() < 1e-3));
        assert!(p.iter().any(|v| (v[2].abs() - 4.0).abs() < 1e-3));
        // a turned, grown wheel still turns round its own (moved) hub
        let wheel = m.pieces.iter().position(|p| p.bone == 2).unwrap();
        let hub = [0.0, 20.0 + LIFT, 0.0];
        assert!(close(m.poses(MachineState::Working, 0.37)[wheel].point(hub), hub));
    }

    #[test]
    fn every_built_in_model_reads() {
        for name in names() {
            let l = load(name, file(name).unwrap(), 1.0, 0.0, &BTreeMap::new(), &BTreeMap::new()).unwrap();
            assert!(!l.model.meshes.is_empty(), "{name}");
        }
    }

    #[test]
    fn the_games_pictures_replace_ours_by_name() {
        let game = Texture { name: "cart".into(), width: 2, height: 2, rgba: vec![200; 16] };
        let mut pictures = BTreeMap::new();
        pictures.insert("wood".to_string(), game);
        let l =
            load("sawmill", file("sawmill.bbmodel").unwrap(), 1.0, 0.0, &BTreeMap::new(), &pictures).unwrap();
        // the game's pixels under our name (the materials find it by its place, the tint by it)
        let wood = l.model.textures.iter().find(|t| t.name == "wood").unwrap();
        assert_eq!((wood.width, wood.height, wood.rgba[0]), (2, 2, 200));
        // the others keep our own (16 by 16)
        assert!(l.model.textures.iter().filter(|t| t.name != "wood").all(|t| t.width == 16));
        // a name the model has no picture of is a mistake, said
        pictures.insert("wod".to_string(), pictures["wood"].clone());
        let e = load("sawmill", file("sawmill.bbmodel").unwrap(), 1.0, 0.0, &BTreeMap::new(), &pictures)
            .unwrap_err();
        assert!(e.contains("\"wod\""), "{e}");
    }

    #[test]
    fn a_piece_carries_only_its_own_pictures() {
        let l =
            load("sawmill", file("sawmill.bbmodel").unwrap(), 1.0, 0.0, &BTreeMap::new(), &BTreeMap::new())
                .unwrap();
        let m = l.motion.unwrap();
        for p in &m.pieces {
            let used: std::collections::BTreeSet<usize> = p.model.meshes.iter().map(|x| x.material).collect();
            assert_eq!(used.len(), p.model.materials.len());
            assert!(p.model.textures.len() <= p.model.materials.len());
            assert!(p.model.materials.iter().all(|x| x.texture.is_none_or(|t| t < p.model.textures.len())));
        }
        assert!(m.pieces.iter().any(|p| p.model.textures.len() < l.model.textures.len()));
    }

    #[test]
    fn a_tint_multiplies() {
        let t = Texture { name: "t".into(), width: 1, height: 1, rgba: vec![200, 100, 255, 255] };
        assert_eq!(tinted(&t, [255, 128, 0]).rgba, vec![200, 50, 0, 255]);
    }
}
