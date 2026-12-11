//! Running a model: its render commands and the shapes' GPU display lists, turned into meshes.
//!
//! A shape is a **display list**: the exact bytes the game sends to the DS's 3D chip. Commands
//! are packed four at a time: one 32-bit word holds four 1-byte command numbers (lowest byte
//! first), then come the parameters of the first, the second, the third and the fourth, each a
//! whole number of 32-bit words. The commands we act on (GBATEK "DS 3D Video" has them all):
//!
//! | Cmd | Words | What |
//! |---|---|---|
//! | 0x14 `MTX_RESTORE` | 1 | current matrix = stack[n & 31] (skinned shapes switch bones mid-list) |
//! | 0x18 / 0x19 / 0x1A `MTX_MULT_4x4/4x3/3x3` | 16 / 12 / 9 | current ×= matrix |
//! | 0x1B `MTX_SCALE` / 0x1C `MTX_TRANS` | 3 | current ×= scale / move (fx32) |
//! | 0x20 `COLOR` | 1 | vertex colour BGR555 |
//! | 0x21 `NORMAL` | 1 | normal: three 10-bit signed numbers / 512 (the DS then lights it) |
//! | 0x22 `TEXCOORD` | 1 | s, t: two signed 16-bit numbers / 16, in texels |
//! | 0x23 `VTX_16` | 2 | x, y, z as fx16 |
//! | 0x24 `VTX_10` | 1 | x, y, z: 10-bit signed / 64 |
//! | 0x25 / 0x26 / 0x27 `VTX_XY/XZ/YZ` | 1 | two coordinates as fx16, the third kept from the last vertex |
//! | 0x28 `VTX_DIFF` | 1 | last vertex + three 10-bit signed / 4096 |
//! | 0x40 `BEGIN_VTXS` | 1 | start a primitive: 0 triangles, 1 quads, 2 triangle strip, 3 quad strip |
//! | 0x41 `END_VTXS` | 0 | (no effect; the next BEGIN ends the last primitive) |
//!
//! Other commands (lighting set-up, polygon attributes...) are skipped by their parameter count.
//! The way the steps fit together follows apicula's `primitives/mod.rs` (0BSD licence).

use crate::math::Mat4;
use crate::mdl0::{Op, RawModel};
use crate::read::{bits, fx32, signed, u32_at};
use crate::{Error, Mesh, Result};

/// The parameter words each GPU command takes (`None` = not a command).
fn param_words(cmd: u8) -> Option<usize> {
    Some(match cmd {
        0x00 | 0x11 | 0x15 | 0x41 => 0,
        0x10 | 0x12 | 0x13 | 0x14 | 0x20..=0x22 | 0x24..=0x2B | 0x30..=0x33 | 0x40 | 0x50 | 0x60 | 0x72 => 1,
        0x23 | 0x71 => 2,
        0x1B | 0x1C | 0x70 => 3,
        0x1A => 9,
        0x17 | 0x19 => 12,
        0x16 | 0x18 => 16,
        0x34 => 32,
        _ => return None,
    })
}

/// The GPU's state while a model is drawn.
struct Gpu {
    cur: Mat4,
    stack: [Mat4; 32],
}

/// A vertex being built: the last colour / normal / texture coordinate set apply to it.
#[derive(Clone, Copy)]
struct Vtx {
    pos: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
    color: [f32; 4],
}

/// Turns a model's render commands into meshes (one per shape drawn) for `crate::Model`.
pub(crate) fn build_meshes(model: &RawModel) -> Result<Vec<Mesh>> {
    let mut gpu = Gpu { cur: Mat4::IDENTITY, stack: [Mat4::IDENTITY; 32] };
    let mut material = 0usize;
    let mut meshes = Vec::new();
    for op in &model.ops {
        match op {
            Op::Load(i) => gpu.cur = gpu.stack[*i as usize & 31],
            Op::Store(i) => gpu.stack[*i as usize & 31] = gpu.cur,
            Op::MulBone(i) => gpu.cur = gpu.cur * model.bones[*i as usize],
            Op::Skin(terms) => {
                let mut m = Mat4([[0.0; 4]; 4]);
                for &(w, slot, inv) in terms {
                    m = m.plus(&(gpu.stack[slot as usize & 31] * model.inv_binds[inv as usize]).times(w));
                }
                gpu.cur = m;
            }
            Op::ScaleUp => gpu.cur = gpu.cur * Mat4::scale(model.up_scale, model.up_scale, model.up_scale),
            Op::ScaleDown => {
                gpu.cur = gpu.cur * Mat4::scale(model.down_scale, model.down_scale, model.down_scale);
            }
            Op::Material(i) => material = *i as usize,
            Op::Draw(i) => {
                let (name, list) = &model.shapes[*i as usize];
                let mut mesh = run_list(&mut gpu, list, model, material)
                    .map_err(|e| Error::Format(format!("shape {name}: {e}")))?;
                mesh.shape = *i as usize;
                meshes.push(mesh);
            }
        }
    }
    Ok(meshes)
}

/// Runs one display list with `material` bound, returning its triangles.
fn run_list(gpu: &mut Gpu, list: &[u8], model: &RawModel, material: usize) -> Result<Mesh> {
    let mat = model.materials.get(material);
    // Texture coordinates are in texels; dividing by the texture's size makes them 0..1.
    let (tw, th) = match mat {
        Some(m) if m.texture_size[0] > 0 && m.texture_size[1] > 0 => {
            (m.texture_size[0] as f32, m.texture_size[1] as f32)
        }
        _ => (1.0, 1.0),
    };
    let (uv_scale, uv_offset) = mat.map_or(([1.0, 1.0], [0.0, 0.0]), |m| (m.uv_scale, m.uv_offset));
    let alpha = mat.map_or(1.0, |m| m.alpha);
    let start_color = match mat {
        Some(m) if m.diffuse_is_vertex_color => [m.diffuse[0], m.diffuse[1], m.diffuse[2], alpha],
        _ => [1.0, 1.0, 1.0, alpha],
    };

    let mut mesh = Mesh { material, ..Default::default() };
    let mut has_normal = false;
    let mut v = Vtx { pos: [0.0; 3], normal: [0.0; 3], uv: [0.0; 2], color: start_color };
    // The last position *before* the matrix (VTX_XY etc. and VTX_DIFF build on it).
    let mut raw = [0.0f64; 3];
    let mut prim: Option<u32> = None;
    let mut prim_verts: Vec<Vtx> = Vec::new();

    let mut p = 0usize;
    while p + 4 <= list.len() {
        let packed = u32_at(list, p)?;
        p += 4;
        for k in 0..4 {
            let cmd = bits(packed, 8 * k, 8 * k + 8) as u8;
            let n =
                param_words(cmd).ok_or_else(|| Error::Format(format!("unknown GPU command {cmd:#04x}")))?;
            if p + 4 * n > list.len() {
                return Err(Error::Format(format!("GPU command {cmd:#04x} runs past the end of the list")));
            }
            // Rust note: `|i| ...` used as `w(0)` reads parameter word i of this command.
            let w = |i: usize| u32_at(list, p + 4 * i).unwrap_or(0);
            let words: Vec<f64> = (0..n).map(|i| fx32(w(i))).collect();
            let mut vertex = None;
            match cmd {
                0x14 => gpu.cur = gpu.stack[(w(0) & 31) as usize],
                0x18 => gpu.cur = gpu.cur * Mat4::from_ds_4x4(&words.clone().try_into().unwrap_or([0.0; 16])),
                0x19 => gpu.cur = gpu.cur * Mat4::from_ds_4x3(&words.clone().try_into().unwrap_or([0.0; 12])),
                0x1A => {
                    let mut v12 = [0.0; 12];
                    v12[..9].copy_from_slice(&words);
                    gpu.cur = gpu.cur * Mat4::from_ds_4x3(&v12);
                }
                0x1B => gpu.cur = gpu.cur * Mat4::scale(words[0], words[1], words[2]),
                0x1C => gpu.cur = gpu.cur * Mat4::translate(words[0], words[1], words[2]),
                0x20 => {
                    let c = w(0);
                    v.color = [
                        bits(c, 0, 5) as f32 / 31.0,
                        bits(c, 5, 10) as f32 / 31.0,
                        bits(c, 10, 15) as f32 / 31.0,
                        alpha,
                    ];
                }
                0x21 => {
                    let c = w(0);
                    let n = [
                        signed(bits(c, 0, 10), 10),
                        signed(bits(c, 10, 20), 10),
                        signed(bits(c, 20, 30), 10),
                    ];
                    let t = gpu.cur.vector([n[0] as f64 / 512.0, n[1] as f64 / 512.0, n[2] as f64 / 512.0]);
                    let len = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt().max(1e-9);
                    v.normal = [(t[0] / len) as f32, (t[1] / len) as f32, (t[2] / len) as f32];
                    has_normal = true;
                }
                0x22 => {
                    let c = w(0);
                    let s = signed(bits(c, 0, 16), 16) as f32 / 16.0;
                    let t = signed(bits(c, 16, 32), 16) as f32 / 16.0;
                    v.uv = [(s * uv_scale[0] + uv_offset[0]) / tw, (t * uv_scale[1] + uv_offset[1]) / th];
                }
                0x23 => {
                    let (a, b) = (w(0), w(1));
                    vertex = Some(
                        [signed(a & 0xFFFF, 16), signed(a >> 16, 16), signed(b & 0xFFFF, 16)]
                            .map(|x| x as f64 / 4096.0),
                    );
                }
                0x24 => {
                    let a = w(0);
                    vertex = Some([0, 10, 20].map(|s| signed(bits(a, s, s + 10), 10) as f64 / 64.0));
                }
                0x25..=0x27 => {
                    let a = w(0);
                    let (x, y) =
                        (signed(a & 0xFFFF, 16) as f64 / 4096.0, signed(a >> 16, 16) as f64 / 4096.0);
                    let mut q = raw;
                    match cmd {
                        0x25 => (q[0], q[1]) = (x, y),
                        0x26 => (q[0], q[2]) = (x, y),
                        _ => (q[1], q[2]) = (x, y),
                    }
                    vertex = Some(q);
                }
                0x28 => {
                    let a = w(0);
                    let d = [0, 10, 20].map(|s| signed(bits(a, s, s + 10), 10) as f64 / 4096.0);
                    vertex = Some([raw[0] + d[0], raw[1] + d[1], raw[2] + d[2]]);
                }
                0x40 => {
                    if let Some(kind) = prim {
                        finish(&mut mesh, kind, &prim_verts);
                    }
                    prim = Some(w(0) & 3);
                    prim_verts.clear();
                }
                _ => {}
            }
            if let Some(q) = vertex {
                raw = q;
                let t = gpu.cur.point(q);
                v.pos = [t[0] as f32, t[1] as f32, t[2] as f32];
                prim_verts.push(v);
            }
            p += 4 * n;
        }
    }
    if let Some(kind) = prim {
        finish(&mut mesh, kind, &prim_verts);
    }
    if !has_normal {
        flat_normals(&mut mesh);
    }
    Ok(mesh)
}

/// Adds a finished primitive's vertices to the mesh as triangles.
///
/// Quads `0 1 2 3` become triangles (0 1 2) (0 2 3); a triangle strip `0 1 2 3...` gives (0 1 2)
/// (1 3 2) (2 3 4)... (every other one turned round so all face the same way); a quad strip
/// `0 1 2 3 4 5...` gives quads (0 1 3 2) (2 3 5 4)...
fn finish(mesh: &mut Mesh, kind: u32, vs: &[Vtx]) {
    let base = mesh.positions.len() as u32;
    for v in vs {
        mesh.positions.push(v.pos);
        mesh.normals.push(v.normal);
        mesh.uvs.push(v.uv);
        mesh.colors.push(v.color);
    }
    let n = vs.len() as u32;
    let mut tri = |a: u32, b: u32, c: u32| mesh.indices.extend([base + a, base + b, base + c]);
    match kind {
        0 => (0..n / 3).for_each(|i| tri(3 * i, 3 * i + 1, 3 * i + 2)),
        1 => (0..n / 4).for_each(|i| {
            let q = 4 * i;
            tri(q, q + 1, q + 2);
            tri(q, q + 2, q + 3);
        }),
        2 => (0..n.saturating_sub(2)).for_each(|i| {
            if i % 2 == 0 {
                tri(i, i + 1, i + 2);
            } else {
                tri(i, i + 2, i + 1);
            }
        }),
        _ => (0..n.saturating_sub(2) / 2).for_each(|i| {
            let q = 2 * i;
            tri(q, q + 1, q + 3);
            tri(q, q + 3, q + 2);
        }),
    }
}

/// Gives a mesh without normals (most map shapes carry vertex colours instead) one normal per
/// triangle's corners, so the editor and our renderer can still shade it.
fn flat_normals(mesh: &mut Mesh) {
    // Rust note: `as_chunks::<3>()` views the list as fixed-size `[u32; 3]` pieces (and the
    // leftover, ignored with `.0`).
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| mesh.positions[i as usize]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 {
            for &i in t {
                mesh.normals[i as usize] = [n[0] / len, n[1] / len, n[2] / len];
            }
        }
    }
}
