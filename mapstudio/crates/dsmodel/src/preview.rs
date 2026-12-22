//! Pictures of a model before and after conversion, drawn with `mapmodel`'s software renderer:
//! the source as it is (floats, original textures) and the converted model **read back from the
//! NSBMD we wrote** (fx16 positions, quantised textures, DS lighting data), side by side.

use crate::convert::DsModel;
use crate::{nsbmd, Result, Scene, Wrap};
use mapmodel::render::{self, Image, Options, View};
use mapmodel::{Cull, Material, Mesh, Model, Texture};

/// The source scene as a `mapmodel` model, so the same renderer can draw it.
pub fn source_model(scene: &Scene, scale: f32) -> (Model, Vec<Texture>) {
    let textures: Vec<Texture> = scene
        .textures
        .iter()
        .map(|t| Texture {
            name: t.name.clone(),
            palette_name: None,
            width: t.width,
            height: t.height,
            format: 3,
            rgba: t.rgba.clone(),
        })
        .collect();
    let materials = scene
        .materials
        .iter()
        .map(|m| Material {
            name: m.name.clone(),
            texture: m.texture,
            alpha: if m.blend { m.color[3] } else { 1.0 },
            cull: if m.double_sided { Cull::None } else { Cull::Back },
            diffuse: [m.color[0], m.color[1], m.color[2]],
            repeat_s: m.wrap[0] != Wrap::Clamp,
            repeat_t: m.wrap[1] != Wrap::Clamp,
            flip_s: m.wrap[0] == Wrap::Mirror,
            flip_t: m.wrap[1] == Wrap::Mirror,
            ..Default::default()
        })
        .collect();
    let mut meshes = Vec::new();
    for (si, m) in scene.meshes.iter().enumerate() {
        let mut out = Mesh { material: m.material, shape: si, ..Default::default() };
        let color = scene.materials.get(m.material).map_or([1.0; 4], |x| x.color);
        for poly in &m.polys {
            let pts: Vec<[f32; 3]> =
                poly.iter().map(|&i| m.positions[i as usize].map(|v| v * scale)).collect();
            let face_n = crate::math::poly_normal(&pts);
            let base = out.positions.len() as u32;
            for (k, &i) in poly.iter().enumerate() {
                let i = i as usize;
                out.positions.push(pts[k]);
                out.normals.push(m.normals.get(i).copied().unwrap_or(face_n));
                out.uvs.push(m.uvs.get(i).copied().unwrap_or([0.0, 0.0]));
                let vc = m.colors.get(i).copied().unwrap_or([1.0; 4]);
                out.colors.push([color[0] * vc[0], color[1] * vc[1], color[2] * vc[2], 1.0]);
            }
            for k in 2..poly.len() as u32 {
                out.indices.extend([base, base + k - 1, base + k]);
            }
        }
        meshes.push(out);
    }
    (Model { name: "source".into(), meshes, materials, up_scale: 1.0, ..Default::default() }, textures)
}

/// The converted model as the game would read it: written as an NSBMD and read back.
pub fn converted_model(ds: &DsModel) -> Result<(Model, Vec<Texture>)> {
    let bytes = nsbmd::write(ds, true)?;
    Ok(mapmodel::load_map_model(&bytes, None)?)
}

/// The two pictures side by side (source left, converted right), each `size` × `size`.
pub fn side_by_side(scene: &Scene, scale: f32, ds: &DsModel, size: u32, view: View) -> Result<Image> {
    let opts = Options::default();
    let (sm, st) = source_model(scene, scale);
    let (cm, ct) = converted_model(ds)?;
    let a = render::render(&sm, &st, view, size, size, opts);
    let b = render::render(&cm, &ct, view, size, size, opts);
    Ok(a.beside(&b))
}

/// The default preview camera: from the south-east, a little above.
pub const DEFAULT_VIEW: View = View::Angled { yaw: 35.0, pitch: 25.0 };
