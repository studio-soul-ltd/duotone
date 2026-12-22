//! NSBMD files ("BMD0") and the models in them, read into parts and written back byte for byte.
//!
//! An NSBMD is a Nitro container: a 16-byte header, then one u32 offset per section. Map models
//! have one section, **MDL0** (the models); other NSBMDs can also carry **TEX0** (textures),
//! which we keep as raw bytes. Black 2's map models take their textures from the map texture set
//! (`a/0/1/4`, zone header field 1) instead, bound **by name** when the map loads.
//!
//! ```text
//! BMD0  "BMD0", u16 0xFEFF, u16 version (2), u32 file size, u16 16, u16 sections, u32 offset × sections
//! MDL0  "MDL0", u32 size, dictionary of models (data u32 = offset from MDL0's start), the models
//! model (offsets from the model's start)
//!   +0x00 u32 size, u32 render commands (SBC), u32 materials, u32 shapes, u32 skinning matrices
//!   +0x14 info, 0x2C bytes (see `Info`)
//!   +0x40 nodes: dictionary (data u32 = offset from the dictionary's start), then each node's
//!         transform (flags u16 + optional translation / rotation / scale)
//!   SBC   render command list (a byte code: which node matrix, which material, which shape)
//!   materials  u16 texture dictionary offset, u16 palette dictionary offset (from the block's
//!         start), dictionary of materials (u32 offset from the block's start), dictionary of
//!         texture names and one of palette names (data: u16 offset of a list of material
//!         numbers, u8 how many, u8 0 = not bound yet), the lists, then the materials
//!   shapes  dictionary (u32 offset from the block's start), 16-byte headers (u16 tag 0, u16 16,
//!         u32 flags, u32 offset of the GPU display list from the header, u32 its size), lists
//!   skinning matrices: none in map models (the offset = the model's size)
//! ```
//!
//! `Bmd::to_bytes` lays everything out again in that order with the same padding (4-byte
//! alignment), rebuilding every dictionary; a test checks every map model in the ROM comes back
//! identical.

use crate::bytes::{align4, put_u16, put_u32, set_u16, set_u32, slice, u16_at, u32_at};
use crate::dict::{Dict, Entry, Name};
use crate::{Error, Result};

/// A whole NSBMD file.
#[derive(Clone, Debug, PartialEq)]
pub struct Bmd {
    /// Header version (2 in Black 2's map models).
    pub version: u16,
    pub sections: Vec<Section>,
}

/// One section of an NSBMD.
#[derive(Clone, Debug, PartialEq)]
pub enum Section {
    /// MDL0: the models, by name.
    Models(Vec<(Name, Model)>),
    /// Anything else (TEX0 …), kept as it was (size included).
    Raw(Vec<u8>),
}

/// The model's info block (0x2C bytes at model + 0x14), with the fields named.
///
/// Fixed-point numbers: `fx32` = 1.19.12 (4096 = 1.0), `fx16` = 1.3.12.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    /// +0 render command type, +1 scaling rule, +2 texture matrix mode (all 0 in map models).
    pub sbc_type: u8,
    pub scaling_rule: u8,
    pub tex_mtx_mode: u8,
    /// +3 nodes, +4 materials, +5 shapes.
    pub nodes: u8,
    pub materials: u8,
    pub shapes: u8,
    /// +6 first matrix stack slot not used by the render commands.
    pub first_unused_mtx: u8,
    /// +7 padding.
    pub pad: u8,
    /// +8 fx32: the display lists' vertices are multiplied by this (render command 0x0B);
    /// +0xC its inverse (command 0x2B). Map models: 64.0 and 1/64.
    pub pos_scale: i32,
    pub inv_pos_scale: i32,
    /// +0x10 counts of vertices, polygons, triangles and quads (statistics from the converter).
    pub vertices: u16,
    pub polygons: u16,
    pub triangles: u16,
    pub quads: u16,
    /// +0x18 fx16 bounding box: x, y, z of the low corner, then width, height, depth; each
    /// multiplied by `box_scale` (+0x24 fx32; +0x28 its inverse).
    pub bbox: [i16; 6],
    pub box_scale: i32,
    pub inv_box_scale: i32,
}

impl Info {
    pub const SIZE: usize = 0x2C;

    fn parse(b: &[u8]) -> Result<Info> {
        let i16_at = |at| u16_at(b, at).map(|v| v as i16);
        Ok(Info {
            sbc_type: b[0],
            scaling_rule: b[1],
            tex_mtx_mode: b[2],
            nodes: b[3],
            materials: b[4],
            shapes: b[5],
            first_unused_mtx: b[6],
            pad: b[7],
            pos_scale: u32_at(b, 8)? as i32,
            inv_pos_scale: u32_at(b, 0xC)? as i32,
            vertices: u16_at(b, 0x10)?,
            polygons: u16_at(b, 0x12)?,
            triangles: u16_at(b, 0x14)?,
            quads: u16_at(b, 0x16)?,
            bbox: [i16_at(0x18)?, i16_at(0x1A)?, i16_at(0x1C)?, i16_at(0x1E)?, i16_at(0x20)?, i16_at(0x22)?],
            box_scale: u32_at(b, 0x24)? as i32,
            inv_box_scale: u32_at(b, 0x28)? as i32,
        })
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[
            self.sbc_type,
            self.scaling_rule,
            self.tex_mtx_mode,
            self.nodes,
            self.materials,
            self.shapes,
            self.first_unused_mtx,
            self.pad,
        ]);
        put_u32(out, self.pos_scale as u32);
        put_u32(out, self.inv_pos_scale as u32);
        for v in [self.vertices, self.polygons, self.triangles, self.quads] {
            put_u16(out, v);
        }
        for v in self.bbox {
            put_u16(out, v as u16);
        }
        put_u32(out, self.box_scale as u32);
        put_u32(out, self.inv_box_scale as u32);
    }
}

/// One model.
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub info: Info,
    /// Nodes (bones / transforms): name and the transform bytes as stored.
    pub nodes: Vec<(Name, Vec<u8>)>,
    /// The render command list, with its padding to 4 bytes.
    pub sbc: Vec<u8>,
    pub materials: Vec<Material>,
    /// Texture name → the materials (by number) that use it.
    pub textures: Vec<Binding>,
    /// Palette name → the materials that use it.
    pub palettes: Vec<Binding>,
    pub shapes: Vec<Shape>,
    /// Skinning matrices (raw; empty in map models).
    pub evp: Vec<u8>,
}

/// A material: name and its stored bytes (u16 tag 0, u16 size, then the GPU state: diffuse /
/// ambient u32, specular / emission u32, polygon attributes u32 + mask u32, texture parameters
/// u32 + mask u32, u16 palette base, u16 flags, u16 width, u16 height, fx32 × 2 texture scale,
/// optional texture matrix). See `crate::mat` for the fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Material {
    pub name: Name,
    pub data: Vec<u8>,
}

/// A texture or palette name and the materials it goes on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub name: Name,
    pub materials: Vec<u8>,
    /// 0 in the file; the game sets 1 once it has bound the texture.
    pub flag: u8,
}

/// A shape: one GPU display list (vertices and polygons).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shape {
    pub name: Name,
    /// Header +0 (0).
    pub tag: u16,
    /// Header +4: bit 0 has normals, 1 colours, 2 texture coordinates, 3 restores matrices.
    pub flags: u32,
    /// The display list: packed GPU commands (see `crate::gpu`).
    pub dl: Vec<u8>,
}

fn fmt_err<T>(what: String) -> Result<T> {
    Err(Error::Format(what))
}

impl Bmd {
    /// Reads an NSBMD. `b` may be longer than the file (its size field says where it ends).
    pub fn parse(b: &[u8]) -> Result<Bmd> {
        if b.get(0..4) != Some(b"BMD0") || u16_at(b, 4)? != 0xFEFF || u16_at(b, 0xC)? != 16 {
            return fmt_err("not an NSBMD (BMD0 header)".into());
        }
        let version = u16_at(b, 6)?;
        let size = u32_at(b, 8)? as usize;
        let b = slice(b, 0, size)?;
        let count = u16_at(b, 0xE)? as usize;
        let offs: Vec<usize> =
            (0..count).map(|i| u32_at(b, 16 + 4 * i).map(|v| v as usize)).collect::<Result<_>>()?;
        let mut sections = Vec::new();
        for (i, &at) in offs.iter().enumerate() {
            let end = offs.get(i + 1).copied().unwrap_or(size);
            let sec = slice(b, at, end - at)?;
            if sec.get(0..4) == Some(b"MDL0") {
                sections.push(Section::Models(parse_mdl0(sec)?));
            } else {
                sections.push(Section::Raw(sec.to_vec()));
            }
        }
        Ok(Bmd { version, sections })
    }

    /// Writes the NSBMD.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        out.extend_from_slice(b"BMD0");
        put_u16(&mut out, 0xFEFF);
        put_u16(&mut out, self.version);
        put_u32(&mut out, 0); // file size, filled in at the end
        put_u16(&mut out, 16);
        put_u16(&mut out, self.sections.len() as u16);
        let table = out.len();
        for _ in &self.sections {
            put_u32(&mut out, 0);
        }
        for (i, s) in self.sections.iter().enumerate() {
            align4(&mut out);
            let at = out.len() as u32;
            set_u32(&mut out, table + 4 * i, at);
            match s {
                Section::Models(m) => out.extend_from_slice(&write_mdl0(m)?),
                Section::Raw(r) => out.extend_from_slice(r),
            }
        }
        let n = out.len() as u32;
        set_u32(&mut out, 8, n);
        Ok(out)
    }

    /// The first model (map models have exactly one).
    pub fn model(&self) -> Option<&Model> {
        self.sections.iter().find_map(|s| match s {
            Section::Models(m) => m.first().map(|(_, m)| m),
            Section::Raw(_) => None,
        })
    }

    /// The first model, to change it.
    pub fn model_mut(&mut self) -> Option<&mut Model> {
        // Rust note: `iter_mut` hands out `&mut` references, so we can change what we find.
        self.sections.iter_mut().find_map(|s| match s {
            Section::Models(m) => m.first_mut().map(|(_, m)| m),
            Section::Raw(_) => None,
        })
    }
}

fn parse_mdl0(b: &[u8]) -> Result<Vec<(Name, Model)>> {
    let (dict, _, _) = Dict::parse(b, 8)?;
    let offs: Vec<usize> = dict.u32s().into_iter().map(|v| v as usize).collect();
    let mut models = Vec::new();
    for (i, e) in dict.entries.iter().enumerate() {
        let at = offs[i];
        let size = u32_at(b, at)? as usize;
        models.push((e.name, Model::parse(slice(b, at, size)?)?));
    }
    Ok(models)
}

fn write_mdl0(models: &[(Name, Model)]) -> Result<Vec<u8>> {
    let mut dict = Dict::new(4);
    for (name, _) in models {
        dict.entries.push(Entry { name: *name, data: vec![0; 4] });
    }
    let mut bodies = Vec::new();
    let mut at = align_up(8 + dict.size());
    for (i, (_, m)) in models.iter().enumerate() {
        let body = m.to_bytes()?;
        dict.entries[i].data = (at as u32).to_le_bytes().to_vec();
        at = align_up(at + body.len());
        bodies.push(body);
    }
    let mut out = Vec::new();
    out.extend_from_slice(b"MDL0");
    put_u32(&mut out, 0);
    out.extend_from_slice(&dict.to_bytes()?);
    for body in bodies {
        align4(&mut out);
        out.extend_from_slice(&body);
    }
    let n = out.len() as u32;
    set_u32(&mut out, 4, n);
    Ok(out)
}

fn align_up(n: usize) -> usize {
    n.div_ceil(4) * 4
}

/// Splits `b[start..end]` at the (ascending) offsets `offs` into blobs.
fn split(b: &[u8], offs: &[usize], end: usize, what: &str) -> Result<Vec<Vec<u8>>> {
    let mut out = Vec::new();
    for (i, &at) in offs.iter().enumerate() {
        let next = offs.get(i + 1).copied().unwrap_or(end);
        if next < at {
            return fmt_err(format!("{what} {i} isn't stored in order"));
        }
        out.push(slice(b, at, next - at)?.to_vec());
    }
    Ok(out)
}

impl Model {
    /// Reads a model from its bytes (`b` starts at the model's size field).
    pub fn parse(b: &[u8]) -> Result<Model> {
        let size = u32_at(b, 0)? as usize;
        let sbc_at = u32_at(b, 4)? as usize;
        let mat_at = u32_at(b, 8)? as usize;
        let shp_at = u32_at(b, 0xC)? as usize;
        let evp_at = u32_at(b, 0x10)? as usize;
        let info = Info::parse(slice(b, 0x14, Info::SIZE)?)?;
        if !(0x40 < sbc_at && sbc_at <= mat_at && mat_at <= shp_at && shp_at <= evp_at && evp_at <= size) {
            return fmt_err("model blocks aren't in the usual order".into());
        }

        // Nodes.
        let (ndict, nsize, _) = Dict::parse(b, 0x40)?;
        let noffs: Vec<usize> = ndict.u32s().into_iter().map(|v| 0x40 + v as usize).collect();
        if noffs.first().is_some_and(|&o| o != 0x40 + nsize) {
            return fmt_err("node data doesn't follow its dictionary".into());
        }
        let nblobs = split(b, &noffs, sbc_at, "node")?;
        let nodes = ndict.entries.iter().map(|e| e.name).zip(nblobs).collect();

        let sbc = slice(b, sbc_at, mat_at - sbc_at)?.to_vec();

        // Materials.
        let m = slice(b, mat_at, shp_at - mat_at)?;
        let tex_at = u16_at(m, 0)? as usize;
        let pal_at = u16_at(m, 2)? as usize;
        let (mdict, msize, _) = Dict::parse(m, 4)?;
        let (tdict, tsize, _) = Dict::parse(m, tex_at)?;
        let (pdict, psize, _) = Dict::parse(m, pal_at)?;
        if tex_at != 4 + msize || pal_at != tex_at + tsize {
            return fmt_err("material dictionaries aren't back to back".into());
        }
        let bindings = |d: &Dict| -> Result<Vec<Binding>> {
            d.entries
                .iter()
                .map(|e| {
                    let at = u16::from_le_bytes([e.data[0], e.data[1]]) as usize;
                    let n = e.data[2] as usize;
                    Ok(Binding { name: e.name, materials: slice(m, at, n)?.to_vec(), flag: e.data[3] })
                })
                .collect()
        };
        let textures = bindings(&tdict)?;
        let palettes = bindings(&pdict)?;
        let moffs: Vec<usize> = mdict.u32s().into_iter().map(|v| v as usize).collect();
        // The material lists sit between the dictionaries and the first material.
        let lists_at = pal_at + psize;
        let list_len: usize = textures.iter().chain(&palettes).map(|t| t.materials.len()).sum();
        if let Some(&first) = moffs.first() {
            if first != align_up(lists_at + list_len) {
                return fmt_err(format!("first material at {first:#x}, expected after the lists"));
            }
        }
        let mblobs = split(m, &moffs, m.len(), "material")?;
        let materials =
            mdict.entries.iter().zip(mblobs).map(|(e, data)| Material { name: e.name, data }).collect();

        // Shapes.
        let s = slice(b, shp_at, evp_at - shp_at)?;
        let (sdict, ssize, _) = Dict::parse(s, 0)?;
        let mut shapes = Vec::new();
        let mut dl_end = ssize + 16 * sdict.entries.len();
        for (i, (e, hdr)) in sdict.entries.iter().zip(sdict.u32s()).enumerate() {
            let h = hdr as usize;
            if h != ssize + 16 * i || u16_at(s, h + 2)? != 16 {
                return fmt_err(format!("shape {i}: header not where expected"));
            }
            let dl_at = h + u32_at(s, h + 8)? as usize;
            let dl_len = u32_at(s, h + 12)? as usize;
            if dl_at != dl_end {
                return fmt_err(format!("shape {i}: display list at {dl_at:#x}, expected {dl_end:#x}"));
            }
            dl_end = dl_at + dl_len;
            shapes.push(Shape {
                name: e.name,
                tag: u16_at(s, h)?,
                flags: u32_at(s, h + 4)?,
                dl: slice(s, dl_at, dl_len)?.to_vec(),
            });
        }
        if dl_end != s.len() {
            return fmt_err(format!("{} bytes after the last display list", s.len() - dl_end));
        }
        let evp = slice(b, evp_at, size - evp_at)?.to_vec();
        Ok(Model { info, nodes, sbc, materials, textures, palettes, shapes, evp })
    }

    /// Writes the model (its size field first).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = vec![0u8; 0x14];
        self.info.write(&mut out);
        // Nodes.
        let mut ndict = Dict::new(4);
        for (name, _) in &self.nodes {
            ndict.entries.push(Entry { name: *name, data: vec![0; 4] });
        }
        // Each node's offset counts from the dictionary's start; the data follows it.
        let mut at = ndict.size();
        for (i, (_, data)) in self.nodes.iter().enumerate() {
            ndict.entries[i].data = (at as u32).to_le_bytes().to_vec();
            at += data.len();
        }
        out.extend_from_slice(&ndict.to_bytes()?);
        for (_, data) in &self.nodes {
            out.extend_from_slice(data);
        }
        align4(&mut out);
        let sbc_at = out.len();
        out.extend_from_slice(&self.sbc);
        align4(&mut out);
        let mat_at = out.len();
        out.extend_from_slice(&self.materials_block()?);
        align4(&mut out);
        let shp_at = out.len();
        out.extend_from_slice(&self.shapes_block()?);
        align4(&mut out);
        let evp_at = out.len();
        out.extend_from_slice(&self.evp);
        let size = out.len();
        for (k, v) in [size, sbc_at, mat_at, shp_at, evp_at].into_iter().enumerate() {
            set_u32(&mut out, 4 * k, v as u32);
        }
        Ok(out)
    }

    fn materials_block(&self) -> Result<Vec<u8>> {
        let mut mdict = Dict::new(4);
        for m in &self.materials {
            mdict.entries.push(Entry { name: m.name, data: vec![0; 4] });
        }
        let binding_dict = |list: &[Binding]| {
            let mut d = Dict::new(4);
            for t in list {
                d.entries.push(Entry { name: t.name, data: vec![0; 4] });
            }
            d
        };
        let mut tdict = binding_dict(&self.textures);
        let mut pdict = binding_dict(&self.palettes);
        let tex_at = 4 + mdict.size();
        let pal_at = tex_at + tdict.size();
        let mut at = pal_at + pdict.size();
        // Rust note: a closure that changes something it captured must be `mut` itself.
        let mut fill = |d: &mut Dict, list: &[Binding]| -> Result<()> {
            for (e, t) in d.entries.iter_mut().zip(list) {
                if at > 0xFFFF || t.materials.len() > 255 {
                    return fmt_err("material block too big".into());
                }
                e.data = vec![(at & 0xFF) as u8, (at >> 8) as u8, t.materials.len() as u8, t.flag];
                at += t.materials.len();
            }
            Ok(())
        };
        fill(&mut tdict, &self.textures)?;
        fill(&mut pdict, &self.palettes)?;
        let mut mat_at = align_up(at);
        for (e, m) in mdict.entries.iter_mut().zip(&self.materials) {
            e.data = (mat_at as u32).to_le_bytes().to_vec();
            mat_at += m.data.len();
        }
        let mut out = vec![0u8; 4];
        set_u16(&mut out, 0, tex_at as u16);
        set_u16(&mut out, 2, pal_at as u16);
        out.extend_from_slice(&mdict.to_bytes()?);
        out.extend_from_slice(&tdict.to_bytes()?);
        out.extend_from_slice(&pdict.to_bytes()?);
        for t in self.textures.iter().chain(&self.palettes) {
            out.extend_from_slice(&t.materials);
        }
        align4(&mut out);
        for m in &self.materials {
            out.extend_from_slice(&m.data);
        }
        Ok(out)
    }

    fn shapes_block(&self) -> Result<Vec<u8>> {
        let mut sdict = Dict::new(4);
        for s in &self.shapes {
            sdict.entries.push(Entry { name: s.name, data: vec![0; 4] });
        }
        let head = sdict.size();
        for (i, e) in sdict.entries.iter_mut().enumerate() {
            e.data = ((head + 16 * i) as u32).to_le_bytes().to_vec();
        }
        let mut out = sdict.to_bytes()?;
        let mut dl_at = head + 16 * self.shapes.len();
        for (i, s) in self.shapes.iter().enumerate() {
            if !s.dl.len().is_multiple_of(4) {
                return fmt_err(format!("shape {i}: display list size isn't a multiple of 4"));
            }
            put_u16(&mut out, s.tag);
            put_u16(&mut out, 16);
            put_u32(&mut out, s.flags);
            put_u32(&mut out, (dl_at - (head + 16 * i)) as u32);
            put_u32(&mut out, s.dl.len() as u32);
            dl_at += s.dl.len();
        }
        for s in &self.shapes {
            out.extend_from_slice(&s.dl);
        }
        Ok(out)
    }
}
