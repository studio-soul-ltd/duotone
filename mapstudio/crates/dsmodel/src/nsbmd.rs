//! A [`DsModel`] → NSBMD bytes, through `nsbmdw`'s model writer (MDL0) and our TEX0.
//!
//! The model has the shape of a map model (one node with the identity transform, render
//! commands `26 … 02 … 0B (04 m 05 s)* 2B 01`, see `nsbmdw::build`), so the editor and the
//! game read it like any map block's model. Materials are written from scratch in the game's
//! own layout (0x2C bytes, no texture matrix; masks and flags copied from vanilla map
//! materials) and bound to their texture / palette **by name**: the NSBMD's own TEX0 when it
//! carries one (previews, stand-alone props), or, in Phase 4b, a zone's texture set that has
//! our textures appended.

use crate::convert::DsModel;
use crate::{tex0, Result};
use nsbmdw::build::{map_sbc, refresh_info};
use nsbmdw::dict::Name;
use nsbmdw::model::{Binding, Bmd, Info, Material, Model, Section, Shape};

/// fx32 1.0.
const ONE: i32 = 4096;

/// The material bytes (u16 tag 0, u16 size 0x2C, then the GPU state).
pub fn material_bytes(m: &crate::convert::DsMaterial, size: (u32, u32)) -> Vec<u8> {
    let mut d = Vec::with_capacity(0x2C);
    let p32 = |d: &mut Vec<u8>, v: u32| d.extend_from_slice(&v.to_le_bytes());
    let p16 = |d: &mut Vec<u8>, v: u16| d.extend_from_slice(&v.to_le_bytes());
    p16(&mut d, 0);
    p16(&mut d, 0x2C);
    p32(&mut d, m.dif_amb);
    p32(&mut d, m.spe_emi);
    p32(&mut d, m.polygon_attr);
    p32(&mut d, 0x3F1F_F8FF); // polygon attribute mask (vanilla)
    p32(&mut d, m.teximage);
    p32(&mut d, 0xFFFF_FFFF); // TEXIMAGE_PARAM mask (vanilla)
    p16(&mut d, 0); // palette base
    p16(&mut d, 0x1FCE); // flags as vanilla map materials: no texture matrix
    p16(&mut d, size.0 as u16);
    p16(&mut d, size.1 as u16);
    p32(&mut d, ONE as u32);
    p32(&mut d, ONE as u32);
    d
}

/// The MDL0 model.
pub fn model(ds: &DsModel) -> Result<Model> {
    let ps = ds.pos_scale.max(ONE);
    let info = Info {
        sbc_type: 0,
        scaling_rule: 0,
        tex_mtx_mode: 0,
        nodes: 1,
        materials: 0,
        shapes: 0,
        first_unused_mtx: 1,
        pad: 0,
        pos_scale: ps,
        inv_pos_scale: ((ONE as i64 * ONE as i64) / ps as i64) as i32,
        vertices: 0,
        polygons: 0,
        triangles: 0,
        quads: 0,
        bbox: [0; 6],
        // Twice pos_scale, as map models have it (the box's size can be twice the reach).
        box_scale: ps * 2,
        inv_box_scale: ((ONE as i64 * ONE as i64) / (ps as i64 * 2)) as i32,
    };
    let mut m = Model {
        info,
        // Flags 0xF807 = no translation / rotation / scale, then an fx16 1.0.
        nodes: vec![(Name::new("root"), vec![0x07, 0xF8, 0x00, 0x10])],
        sbc: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        palettes: Vec::new(),
        shapes: Vec::new(),
        evp: Vec::new(),
    };
    for (i, mat) in ds.materials.iter().enumerate() {
        let size = mat.texture.map_or((0, 0), |t| (ds.textures[t].width, ds.textures[t].height));
        m.materials.push(Material { name: Name::new(&mat.name), data: material_bytes(mat, size) });
        if let Some(t) = mat.texture {
            let tex = &ds.textures[t];
            let bind = |list: &mut Vec<Binding>, name: Name| match list.iter_mut().find(|b| b.name == name) {
                Some(b) => b.materials.push(i as u8),
                None => list.push(Binding { name, materials: vec![i as u8], flag: 0 }),
            };
            bind(&mut m.textures, Name::new(&tex.name));
            if !tex.palette.is_empty() {
                bind(&mut m.palettes, Name::new(&tex0::palette_name(&tex.name)));
            }
        }
    }
    let mut pairs = Vec::new();
    for (i, s) in ds.shapes.iter().enumerate() {
        m.shapes.push(Shape {
            name: Name::new(&format!("polygon{i}")),
            tag: 0,
            flags: s.flags,
            dl: s.dl.to_bytes(),
        });
        pairs.push((s.material as u8, i as u8));
    }
    m.sbc = map_sbc(&pairs);
    refresh_info(&mut m)?;
    Ok(m)
}

/// The NSBMD: MDL0, plus our TEX0 when `with_textures` and there are textures.
pub fn write(ds: &DsModel, with_textures: bool) -> Result<Vec<u8>> {
    let mut sections = vec![Section::Models(vec![(Name::new(&ds.name), model(ds)?)])];
    if with_textures && !ds.textures.is_empty() {
        sections.push(Section::Raw(tex0::write(&ds.textures)?));
    }
    Ok(Bmd { version: 2, sections }.to_bytes()?)
}

/// The textures alone as an NSBTX (`None` when the model has none).
pub fn write_nsbtx(ds: &DsModel) -> Result<Option<Vec<u8>>> {
    if ds.textures.is_empty() {
        return Ok(None);
    }
    Ok(Some(tex0::nsbtx(&tex0::write(&ds.textures)?)))
}
