//! MDL0 sections: the models inside an NSBMD.
//!
//! An MDL0 is a dictionary of models (`read::dict_offsets` at +8, offsets from the MDL0's start).
//! A Black 2 map's NSBMD holds one model. Each model (offsets from the model's start):
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0x00 | u32 | size |
//! | 0x04 | u32 | offset of the **render commands** (the model's "program", see [`Op`]) |
//! | 0x08 | u32 | offset of the **materials** |
//! | 0x0C | u32 | offset of the **shapes** ("pieces": GPU display lists) |
//! | 0x10 | u32 | offset of the inverse bind matrices (skinned models only) |
//! | 0x17 | u8 | number of bones ("objects", "nodes") |
//! | 0x18 | u8 | number of materials |
//! | 0x19 | u8 | number of shapes |
//! | 0x1C | fx32 | **up scale**: positions are stored small (fx16 is only ±8) and scaled up by this |
//! | 0x20 | fx32 | down scale (1 / up scale) |
//! | 0x24 | u16 × 4 | vertex, polygon, triangle, quad counts |
//! | 0x2C | fx16 × 6 | bounding box min x/y/z, max x/y/z (before the up scale) |
//! | 0x40 | dict | the bones, offsets from here (see [`read_bone`]) |
//!
//! Credit: layouts follow apicula's `nitro/model.rs` and `nitro/render_cmds.rs`
//! (github.com/scurest/apicula, 0BSD licence), checked against the user's ROM.

use crate::math::Mat4;
use crate::read::{bits, dict, dict_offsets, fx16, fx32, slice, u16_at, u32_at, u8_at};
use crate::{Cull, Error, Material, Result};

/// One step of a model's render commands, already simplified.
///
/// The game draws a model by running its render commands: they set up the GPU's matrix stack
/// from the bones, pick a material, then draw a shape, and so on.
#[derive(Debug, Clone)]
pub(crate) enum Op {
    /// current matrix = matrix stack[slot]
    Load(u8),
    /// matrix stack[slot] = current matrix
    Store(u8),
    /// current matrix = current matrix × bone matrix
    MulBone(u8),
    /// current matrix = Σ weight × stack[slot] × inverse bind[i] (skinning)
    Skin(Vec<(f64, u8, u8)>),
    /// current matrix = current matrix × scale(up scale)
    ScaleUp,
    /// current matrix = current matrix × scale(down scale)
    ScaleDown,
    /// Use this material for the following draws.
    Material(u8),
    /// Draw this shape.
    Draw(u8),
}

/// A model as stored, before its shapes are turned into triangles.
pub(crate) struct RawModel<'a> {
    pub name: String,
    pub materials: Vec<Material>,
    /// Each shape's GPU display list bytes, with its name.
    pub shapes: Vec<(String, &'a [u8])>,
    /// Each bone's rest matrix (translation × rotation × scale).
    pub bones: Vec<Mat4>,
    pub bone_names: Vec<String>,
    pub inv_binds: Vec<Mat4>,
    pub ops: Vec<Op>,
    pub up_scale: f64,
    pub down_scale: f64,
}

/// Reads every model of an MDL0 section (`sec` starts at its `MDL0` stamp).
pub(crate) fn read_mdl0(sec: &[u8]) -> Result<Vec<RawModel<'_>>> {
    dict_offsets(sec, 8)?
        .into_iter()
        .map(|(off, name)| {
            let m = sec.get(off..).ok_or_else(|| Error::Format(format!("model {name} is past the end")))?;
            read_model(m, name)
        })
        .collect()
}

fn read_model(m: &[u8], name: String) -> Result<RawModel<'_>> {
    let cmds = u32_at(m, 0x04)? as usize;
    let mats = u32_at(m, 0x08)? as usize;
    let shapes_at = u32_at(m, 0x0C)? as usize;
    let inv_at = u32_at(m, 0x10)? as usize;
    let n_bones = u8_at(m, 0x17)? as usize;
    let up_scale = fx32(u32_at(m, 0x1C)?);
    let down_scale = fx32(u32_at(m, 0x20)?);

    let mut bones = Vec::new();
    let mut bone_names = Vec::new();
    for (off, bname) in dict_offsets(m, 0x40)? {
        bones.push(read_bone(m, 0x40 + off)?);
        bone_names.push(bname);
    }

    let mut shapes = Vec::new();
    for (off, sname) in dict_offsets(m, shapes_at)? {
        // A shape header: u16 0, u16 size (16), u32 ?, u32 display list offset (from the
        // shape's start), u32 display list length.
        let s = shapes_at + off;
        let at = s + u32_at(m, s + 8)? as usize;
        let len = u32_at(m, s + 12)? as usize;
        shapes.push((sname, slice(m, at, len, "display list")?));
    }

    let materials = read_materials(m, mats)?;
    let ops = read_ops(m, cmds)?;
    let inv_binds = read_inv_binds(m, inv_at, n_bones);

    // Check the commands only name things that exist, so drawing can't index out of range.
    for op in &ops {
        let ok = match op {
            Op::MulBone(i) => (*i as usize) < bones.len(),
            Op::Material(i) => (*i as usize) < materials.len(),
            Op::Draw(i) => (*i as usize) < shapes.len(),
            Op::Skin(terms) => terms.iter().all(|t| (t.2 as usize) < inv_binds.len()),
            _ => true,
        };
        if !ok {
            return Err(Error::Format(format!("model {name}: render command {op:?} names a missing item")));
        }
    }
    Ok(RawModel { name, materials, shapes, bones, bone_names, inv_binds, ops, up_scale, down_scale })
}

/// Reads one bone ("object") at `at`: a u16 of flags, then only the parts the flags say exist.
///
/// | Flag bits | Meaning |
/// |---|---|
/// | 0 | 1 = no translation (else 3 × fx32 follow) |
/// | 1 | 1 = no rotation (else, unless bit 3, a full 3 × 3 matrix of fx16: the first entry is the u16 right after the flags, 8 more follow the translation) |
/// | 2 | 1 = no scale (else 3 × fx32 follow) |
/// | 3 | 1 = "pivot" rotation: two fx16 `a`, `b` (cos, sin) and bits 4–7 = which axis, 8–11 = signs |
fn read_bone(m: &[u8], at: usize) -> Result<Mat4> {
    let flags = u16_at(m, at)? as u32;
    // The rotation matrix's first entry sits here, next to the flags (for 4-byte alignment).
    let m0 = u16_at(m, at + 2)?;
    let mut p = at + 4;
    let mut out = Mat4::IDENTITY;
    if bits(flags, 0, 1) == 0 {
        let (x, y, z) = (fx32(u32_at(m, p)?), fx32(u32_at(m, p + 4)?), fx32(u32_at(m, p + 8)?));
        p += 12;
        out = Mat4::translate(x, y, z);
    }
    let mut rot = None;
    if bits(flags, 3, 4) == 1 {
        let a = fx16(u16_at(m, p)?);
        let b = fx16(u16_at(m, p + 2)?);
        p += 4;
        rot = Some(pivot(bits(flags, 4, 8), bits(flags, 8, 12), a, b));
    } else if bits(flags, 1, 2) == 0 {
        let mut v = [fx16(m0); 9];
        for (i, x) in v.iter_mut().enumerate().skip(1) {
            *x = fx16(u16_at(m, p + 2 * (i - 1))?);
        }
        p += 16;
        rot = Some([[v[0], v[1], v[2]], [v[3], v[4], v[5]], [v[6], v[7], v[8]]]);
    }
    // Rust note: `if let Some(r) = rot` runs the block only when `rot` holds a value, naming it `r`.
    if let Some(r) = rot {
        out = out * Mat4::from_cols3(r);
    }
    if bits(flags, 2, 3) == 0 {
        let s = [fx32(u32_at(m, p)?), fx32(u32_at(m, p + 4)?), fx32(u32_at(m, p + 8)?)];
        out = out * Mat4::scale(s[0], s[1], s[2]);
    }
    Ok(out)
}

/// A "pivot" rotation matrix from two numbers, as three columns: `select` picks where the ±1
/// sits, the other four places get `a b / c d` with signs from `neg`.
/// Ported from apicula's `pivot_mat` (0BSD).
pub(crate) fn pivot(select: u32, neg: u32, a: f64, b: f64) -> [[f64; 3]; 3] {
    let o = if neg & 1 == 0 { 1.0 } else { -1.0 };
    let c = if neg & 2 == 0 { b } else { -b };
    let d = if neg & 4 == 0 { a } else { -a };
    match select {
        0 => [[o, 0.0, 0.0], [0.0, a, b], [0.0, c, d]],
        1 => [[0.0, o, 0.0], [a, 0.0, b], [c, 0.0, d]],
        2 => [[0.0, 0.0, o], [a, b, 0.0], [c, d, 0.0]],
        3 => [[0.0, a, b], [o, 0.0, 0.0], [0.0, c, d]],
        4 => [[a, 0.0, b], [0.0, o, 0.0], [c, 0.0, d]],
        5 => [[a, b, 0.0], [0.0, 0.0, o], [c, d, 0.0]],
        6 => [[0.0, a, b], [0.0, c, d], [o, 0.0, 0.0]],
        7 => [[a, 0.0, b], [c, 0.0, d], [0.0, o, 0.0]],
        8 => [[a, b, 0.0], [c, d, 0.0], [0.0, 0.0, o]],
        _ => [[-a, 0.0, 0.0], [0.0; 3], [0.0; 3]],
    }
}

/// Reads the materials block at `at`:
///
/// - +0 u16: offset of the texture → materials dictionary, +2 u16: palette → materials;
/// - +4: the materials dictionary (u32 offsets from the block's start).
///
/// The two "pairing" dictionaries are how a material learns its texture's and palette's name:
/// each entry is named after a texture (or palette) and holds u16 offset, u8 count of a list of
/// material numbers (u8 each) that use it.
///
/// Each material (offsets from its start):
///
/// | Offset | Size | What |
/// |---|---|---|
/// | 0x04 | u32 | `DIF_AMB`: diffuse colour (bits 0–14), bit 15 = diffuse is the starting vertex colour, ambient (16–30) |
/// | 0x08 | u32 | `SPE_EMI`: specular (0–14), emission (16–30) |
/// | 0x0C | u32 | `POLYGON_ATTR`: lights 0–3, mode 4–5, draw back face 6, draw front face 7, alpha 16–20 (0 = wireframe) |
/// | 0x10 | u32 | polygon attribute mask |
/// | 0x14 | u32 | `TEXIMAGE_PARAM`: repeat / mirror bits (the texture's own entry has its size and format) |
/// | 0x1C | u16 | palette base |
/// | 0x1E | u16 | flags: bit 0 = a texture matrix follows; bits 1, 2, 3 = its scale, rotation, translation are absent |
/// | 0x20 | u16, u16 | texture width, height (texture coordinates are in texels of this size) |
/// | 0x24 | fx32 × 2 | (usually 1.0) |
/// | 0x2C | ... | the texture matrix parts: scale (fx32 × 2), rotation (u16 × 2), translation (fx32 × 2) |
fn read_materials(m: &[u8], at: usize) -> Result<Vec<Material>> {
    let tex_pairs = at + u16_at(m, at)? as usize;
    let pal_pairs = at + u16_at(m, at + 2)? as usize;
    let mut mats = Vec::new();
    for (off, name) in dict_offsets(m, at + 4)? {
        mats.push(read_material(m, at + off, name)?);
    }
    // Rust note: `for (data, name) in ...` destructures each (bytes, String) pair.
    for (pairs, is_tex) in [(tex_pairs, true), (pal_pairs, false)] {
        for (data, name) in dict(m, pairs)? {
            let list = at + u16_at(data, 0)? as usize;
            let count = data.get(2).copied().unwrap_or(0) as usize;
            for &i in slice(m, list, count, "material list")? {
                if let Some(mat) = mats.get_mut(i as usize) {
                    if is_tex {
                        mat.texture_name = Some(name.clone());
                    } else {
                        mat.palette_name = Some(name.clone());
                    }
                }
            }
        }
    }
    Ok(mats)
}

fn read_material(m: &[u8], at: usize, name: String) -> Result<Material> {
    let rgb =
        |v: u32| [bits(v, 0, 5) as f32 / 31.0, bits(v, 5, 10) as f32 / 31.0, bits(v, 10, 15) as f32 / 31.0];
    let dif_amb = u32_at(m, at + 0x04)?;
    let spe_emi = u32_at(m, at + 0x08)?;
    let poly = u32_at(m, at + 0x0C)?;
    let teximage = u32_at(m, at + 0x14)?;
    let flags = u16_at(m, at + 0x1E)? as u32;
    let width = u16_at(m, at + 0x20)? as u32;
    let height = u16_at(m, at + 0x22)? as u32;

    // The texture matrix: only its scale is used (maps use it to tile a texture more than once);
    // rotation and translation are read past and noted in `texture_matrix_unsupported`.
    let mut uv_scale = [1.0f32, 1.0];
    let mut uv_offset = [0.0f32, 0.0];
    let mut unsupported = false;
    if flags & 1 != 0 {
        let mut p = at + 0x2C;
        if flags & 2 == 0 {
            uv_scale = [fx32(u32_at(m, p)?) as f32, fx32(u32_at(m, p + 4)?) as f32];
            p += 8;
        }
        if flags & 4 == 0 {
            unsupported = true;
            p += 4;
        }
        if flags & 8 == 0 {
            uv_offset = [fx32(u32_at(m, p)?) as f32, fx32(u32_at(m, p + 4)?) as f32];
        }
    }

    let alpha5 = bits(poly, 16, 21);
    // Bit 6 set = back faces are drawn, bit 7 set = front faces are drawn.
    let cull = match (bits(poly, 6, 7), bits(poly, 7, 8)) {
        (1, 1) => Cull::None,
        (0, 1) => Cull::Back,
        (1, 0) => Cull::Front,
        _ => Cull::Both,
    };
    Ok(Material {
        name,
        texture_name: None,
        palette_name: None,
        texture: None,
        alpha: if alpha5 == 0 { 1.0 } else { alpha5 as f32 / 31.0 },
        wireframe: alpha5 == 0,
        diffuse: rgb(dif_amb),
        diffuse_is_vertex_color: bits(dif_amb, 15, 16) != 0,
        ambient: rgb(bits(dif_amb, 16, 31)),
        specular: rgb(spe_emi),
        emission: rgb(bits(spe_emi, 16, 31)),
        lights: bits(poly, 0, 4) as u8,
        polygon_mode: bits(poly, 4, 6) as u8,
        repeat_s: bits(teximage, 16, 17) != 0,
        repeat_t: bits(teximage, 17, 18) != 0,
        flip_s: bits(teximage, 18, 19) != 0,
        flip_t: bits(teximage, 19, 20) != 0,
        texture_size: [width, height],
        uv_scale,
        uv_offset,
        texture_matrix_unsupported: unsupported,
        cull,
    })
}

/// Reads the render commands at `at` into [`Op`]s. Each command is a byte, then a fixed number
/// of parameter bytes (command 0x09's length depends on its second byte):
///
/// | Cmd | Params | What |
/// |---|---|---|
/// | 0x00 | 0 | nothing |
/// | 0x01 | 0 | end |
/// | 0x02 | 2 | bone visibility (bone, visible) |
/// | 0x03 | 1 | load stack slot |
/// | 0x04 / 0x24 / 0x44 | 1 | material |
/// | 0x05 | 1 | draw shape |
/// | 0x06 / 0x26 / 0x46 / 0x66 | 3 / 4 / 4 / 5 | bone, parent, ?, then 0x26 store slot, 0x46 load slot (first), 0x66 store + load |
/// | 0x09 | 2 + 3n | skin: store slot, n, then n × (slot, inverse bind, weight / 256) |
/// | 0x0B / 0x2B | 0 | scale up / down |
/// | 0x07, 0x08, 0x0C, 0x0D, 0x47 | 1, 1, 2, 2, 2 | billboards, environment maps: skipped |
fn read_ops(m: &[u8], mut p: usize) -> Result<Vec<Op>> {
    let mut ops = Vec::new();
    // Rust note: `loop` runs until a `break` or `return`.
    loop {
        let cmd = u8_at(m, p)?;
        let n = match cmd {
            0x00 | 0x01 | 0x0B | 0x2B | 0x40 | 0x80 => 0,
            0x03 | 0x04 | 0x05 | 0x07 | 0x08 | 0x24 | 0x44 => 1,
            0x02 | 0x0C | 0x0D | 0x47 => 2,
            0x06 => 3,
            0x26 | 0x46 => 4,
            0x66 => 5,
            0x09 => 2 + 3 * u8_at(m, p + 2)? as usize,
            _ => return Err(Error::Format(format!("unknown render command {cmd:#04x} at {p:#x}"))),
        };
        let a = slice(m, p + 1, n, "render command")?;
        p += 1 + n;
        match cmd {
            0x01 => return Ok(ops),
            0x03 => ops.push(Op::Load(a[0])),
            0x04 | 0x24 | 0x44 => ops.push(Op::Material(a[0])),
            0x05 => ops.push(Op::Draw(a[0])),
            0x06 | 0x26 | 0x46 | 0x66 => {
                if cmd == 0x46 {
                    ops.push(Op::Load(a[3]));
                }
                if cmd == 0x66 {
                    ops.push(Op::Load(a[4]));
                }
                ops.push(Op::MulBone(a[0]));
                if cmd == 0x26 || cmd == 0x66 {
                    ops.push(Op::Store(a[3]));
                }
            }
            0x09 => {
                let terms =
                    a[2..].as_chunks::<3>().0.iter().map(|t| (t[2] as f64 / 256.0, t[0], t[1])).collect();
                ops.push(Op::Skin(terms));
                ops.push(Op::Store(a[0]));
            }
            0x0B => ops.push(Op::ScaleUp),
            0x2B => ops.push(Op::ScaleDown),
            _ => {}
        }
    }
}

/// Inverse bind matrices (for skinning): per bone a 4 × 3 matrix of fx32 then a 3 × 3 one (for
/// normals, unused), 84 bytes. Read as many as fit; map models don't use them.
fn read_inv_binds(m: &[u8], at: usize, n: usize) -> Vec<Mat4> {
    let mut out = Vec::new();
    for i in 0..n {
        let base = at + i * 84;
        let mut v = [0.0; 12];
        for (k, x) in v.iter_mut().enumerate() {
            match u32_at(m, base + 4 * k) {
                Ok(w) => *x = fx32(w),
                Err(_) => return out,
            }
        }
        out.push(Mat4::from_ds_4x3(&v));
    }
    out
}
