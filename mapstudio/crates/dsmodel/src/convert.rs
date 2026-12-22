//! A [`Scene`] → a DS-ready model ([`DsModel`]): fixed-point geometry as GPU display lists, DS
//! materials, converted textures, and a [`Report`] of what it costs and what didn't carry over.
//!
//! Geometry (the GPU commands are listed in `nsbmdw::gpu`):
//! - **positions**: world = source × scale; stored as fx16 (1.3.12, at most ±8) divided by the
//!   model's `pos_scale`, the smallest power of two that fits the model (map models use 64);
//!   render command 0x0B multiplies them back up.
//! - **lighting**, either [`Light::Baked`] (default, like most map shapes): a `COLOR` per corner
//!   = material colour × vertex colour × (ambient + diffuse × facing a fixed light), the
//!   material's lights off; or [`Light::Normals`]: a 10-bit `NORMAL` per corner, light 0 on, so
//!   the zone's own light shades it as the game's map models are.
//! - **texture coordinates**: texels in 1.11.4 (±2048 texels); a polygon whose coordinates leave
//!   that range is moved by whole texture repeats.
//! - **primitives**: flat convex quads stay quads (Blockbench's faces), the rest are triangles,
//!   chained into **triangle strips** where neighbours share an edge with the same corner data;
//!   lone triangles go into one triangle list. Repeated `COLOR` / `NORMAL` / `TEXCOORD` values
//!   aren't sent again (the GPU keeps the last one).

use crate::math::{self, normalize};
use crate::texture::{self, DsTexture, TexOptions};
use crate::{Scene, Wrap};
use nsbmdw::gpu::{self, Cmd, DisplayList};
use std::collections::HashMap;
use std::fmt;

/// How corners are lit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Light {
    #[default]
    Baked,
    Normals,
}

/// Conversion settings.
#[derive(Clone, Debug)]
pub struct Options {
    /// World units per source unit (`None` = the reader's default: Blockbench 1, glTF / OBJ 16).
    pub scale: Option<f32>,
    pub light: Light,
    pub tex: TexOptions,
    /// Chain triangles into strips (off = plain triangle lists, for comparison).
    pub strips: bool,
    /// The model's name (≤ 16 bytes).
    pub name: String,
    /// A fixed `pos_scale` (world units, a power of two) instead of the smallest that fits:
    /// a prop baked into a block takes the block model's (map blocks: 64).
    pub pos_scale: Option<f32>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            scale: None,
            light: Light::Baked,
            tex: TexOptions::default(),
            strips: true,
            name: "model".into(),
            pos_scale: None,
        }
    }
}

/// The fixed light baked into corner colours: from above, a little toward the camera (south)
/// and the west, as the field's camera sees things.
pub const BAKE_LIGHT: [f32; 3] = [-0.3, 1.0, 0.5];
/// Ambient and diffuse parts of the baked light.
pub const BAKE_AMBIENT: f32 = 0.55;
pub const BAKE_DIFFUSE: f32 = 0.5;

/// Budget lines (see docs/MAP_EDITOR_PLAN.md §2b/§2c). Per-block budgets after merging props
/// into a block are Phase 4c's; these are per model.
pub const POLYS_WARN: usize = 512;
/// Past this a model can't share a block with anything (the plan's ~1,800 a block).
pub const POLYS_ERROR: usize = 1800;
pub const VERTS_WARN: usize = 2048;
/// The DS draws at most 6,144 vertices a frame.
pub const VERTS_ERROR: usize = 6144;
pub const TEX_BYTES_WARN: usize = 64 * 1024;
/// The largest map texture set measured safe in melonDS (2026-12-02, `tools/debug/models_rom.py
/// --ladder`: Floccesy Woods' winter set at 270 KB of texels drew everything; at 334 KB the
/// people's sprites went black, at 398 KB the whole screen; docs/MAP_STUDIO.md "How big a texture
/// set loads"). The largest vanilla set is 171 KB.
pub const TEX_BYTES_ERROR: usize = 270 * 1024;
pub const MATERIALS_WARN: usize = 8;
pub const TEX_SIDE_WARN: u32 = 256;

/// How serious an [`Issue`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Note,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub level: Level,
    pub text: String,
}

/// What a conversion made and what it costs.
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub source_polygons: usize,
    /// Polygons the DS draws (a quad counts once).
    pub polygons: usize,
    pub triangles: usize,
    pub quads: usize,
    /// Triangle strips made, and the triangles in them.
    pub strips: usize,
    pub strip_triangles: usize,
    /// Vertex commands sent (the DS's vertex budget counts these).
    pub vertices: usize,
    /// Display list bytes over all shapes.
    pub display_list_bytes: usize,
    pub texel_bytes: usize,
    pub palette_bytes: usize,
    /// World units per source unit used.
    pub scale: f32,
    /// The model's `pos_scale` (a power of two).
    pub pos_scale: f32,
    /// World-unit bounds (min, max).
    pub bounds: ([f32; 3], [f32; 3]),
    pub issues: Vec<Issue>,
}

impl Report {
    fn add(&mut self, level: Level, text: impl Into<String>) {
        self.issues.push(Issue { level, text: text.into() });
    }
    pub fn errors(&self) -> usize {
        self.issues.iter().filter(|i| i.level == Level::Error).count()
    }
    pub fn warnings(&self) -> usize {
        self.issues.iter().filter(|i| i.level == Level::Warning).count()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (lo, hi) = self.bounds;
        writeln!(f, "scale {} unit(s) per source unit, pos_scale {}", self.scale, self.pos_scale)?;
        writeln!(
            f,
            "size {:.1} × {:.1} × {:.1} units ({:.2} × {:.2} tiles, {:.2} high)",
            hi[0] - lo[0],
            hi[1] - lo[1],
            hi[2] - lo[2],
            (hi[0] - lo[0]) / 16.0,
            (hi[2] - lo[2]) / 16.0,
            (hi[1] - lo[1]) / 16.0
        )?;
        writeln!(
            f,
            "polygons {} (from {}): {} quads, {} triangles ({} in {} strips); {} vertices; display lists {} B",
            self.polygons, self.source_polygons, self.quads, self.triangles, self.strip_triangles, self.strips, self.vertices, self.display_list_bytes
        )?;
        writeln!(f, "textures {} B texels + {} B palettes", self.texel_bytes, self.palette_bytes)?;
        for i in &self.issues {
            let tag = match i.level {
                Level::Note => "note",
                Level::Warning => "WARNING",
                Level::Error => "ERROR",
            };
            writeln!(f, "  {tag}: {}", i.text)?;
        }
        Ok(())
    }
}

/// A DS material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DsMaterial {
    pub name: String,
    /// Index into [`DsModel::textures`].
    pub texture: Option<usize>,
    /// Material +0x04 `DIF_AMB`, +0x08 `SPE_EMI`, +0x0C `POLYGON_ATTR`, +0x14 `TEXIMAGE_PARAM`
    /// (repeat / mirror bits only: the texture's own entry has the rest).
    pub dif_amb: u32,
    pub spe_emi: u32,
    pub polygon_attr: u32,
    pub teximage: u32,
}

/// One shape: a display list drawn with one material.
#[derive(Clone, Debug)]
pub struct DsShape {
    pub material: usize,
    pub dl: DisplayList,
    /// Shape header flags: bit 0 normals, 1 colours, 2 texture coordinates.
    pub flags: u32,
}

/// The converted model.
#[derive(Clone, Debug)]
pub struct DsModel {
    pub name: String,
    /// fx32 (4096 = 1.0): the vertices' multiplier.
    pub pos_scale: i32,
    pub shapes: Vec<DsShape>,
    pub materials: Vec<DsMaterial>,
    pub textures: Vec<DsTexture>,
    pub report: Report,
}

/// One corner as the GPU gets it. Two corners are "the same" for strips only when everything
/// matches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Corner {
    pos: [i16; 3],
    st: [i16; 2],
    /// RGB555 colour (baked) or packed 10-bit normal.
    attr: u32,
}

/// One material's quads and triangles.
type Polys = (Vec<[Corner; 4]>, Vec<[Corner; 3]>);

/// A name cut to `max` bytes (ASCII letters, digits, `_`, `-`, `.`), made unique among `taken`.
fn nitro_name(raw: &str, max: usize, taken: &[String]) -> String {
    let clean: String =
        raw.chars().map(|c| if c.is_ascii_alphanumeric() || "_-.".contains(c) { c } else { '_' }).collect();
    let base: String = if clean.is_empty() { "m".into() } else { clean.chars().take(max).collect() };
    if !taken.contains(&base) {
        return base;
    }
    for n in 1.. {
        let suffix = format!("_{n}");
        let s: String = base.chars().take(max - suffix.len()).collect::<String>() + &suffix;
        if !taken.contains(&s) {
            return s;
        }
    }
    unreachable!()
}

fn rgb555(c: [f32; 3]) -> u32 {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 31.0).round() as u32;
    q(c[0]) | (q(c[1]) << 5) | (q(c[2]) << 10)
}

fn pack_normal(n: [f32; 3]) -> u32 {
    let q = |v: f32| ((v * 512.0).round().clamp(-512.0, 511.0) as i32 as u32) & 0x3FF;
    q(n[0]) | (q(n[1]) << 10) | (q(n[2]) << 20)
}

/// Converts a scene.
pub fn convert(scene: &Scene, opts: &Options) -> DsModel {
    let mut rep = Report { source_polygons: scene.polygon_count(), ..Default::default() };
    let scale = opts.scale.unwrap_or(if scene.unit_scale > 0.0 { scene.unit_scale } else { 1.0 });
    rep.scale = scale;
    for u in &scene.unsupported {
        rep.add(Level::Warning, format!("not carried over: {u}"));
    }

    // Bounds and pos_scale.
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    for m in &scene.meshes {
        for p in &m.positions {
            for a in 0..3 {
                lo[a] = lo[a].min(p[a] * scale);
                hi[a] = hi[a].max(p[a] * scale);
            }
        }
    }
    if lo[0] > hi[0] {
        lo = [0.0; 3];
        hi = [0.0; 3];
        rep.add(Level::Error, "the model has no polygons");
    }
    rep.bounds = (lo, hi);
    let max_abs = (0..3).map(|a| lo[a].abs().max(hi[a].abs())).fold(0.0f32, f32::max);
    let mut ps = 1.0f32;
    while max_abs / ps >= 7.99 && ps < 65536.0 {
        ps *= 2.0;
    }
    if let Some(fixed) = opts.pos_scale {
        ps = fixed;
    }
    rep.pos_scale = ps;
    if max_abs / ps >= 7.99 {
        rep.add(
            Level::Error,
            format!("the model reaches {max_abs:.0} units from its origin: too big for fx16 positions"),
        );
    }
    let fx = |v: f32| ((v / ps) * 4096.0).round().clamp(-32768.0, 32767.0) as i16;

    // Textures: one DS texture per source texture that a used material shows.
    let mut tex_map: HashMap<usize, usize> = HashMap::new();
    let mut textures: Vec<DsTexture> = Vec::new();
    let mut tex_names: Vec<String> = Vec::new();
    let used_mats: Vec<usize> = {
        let mut v: Vec<usize> =
            scene.meshes.iter().filter(|m| !m.polys.is_empty()).map(|m| m.material).collect();
        v.sort();
        v.dedup();
        v
    };
    for &mi in &used_mats {
        let Some(ti) = scene.materials.get(mi).and_then(|m| m.texture) else { continue };
        if tex_map.contains_key(&ti) {
            continue;
        }
        let Some(src) = scene.textures.get(ti) else { continue };
        let mut t = texture::convert(src, opts.tex);
        // ≤ 13 bytes so "<name>_pl" stays a unique 16-byte palette name.
        t.name = nitro_name(&src.name, 13, &tex_names);
        tex_names.push(t.name.clone());
        let (sw, sh) = t.source_size;
        if (sw, sh) != (t.width, t.height) {
            rep.add(
                Level::Warning,
                format!(
                    "texture {}: {sw} × {sh} isn't DS-sized: resampled to {} × {}",
                    t.name, t.width, t.height
                ),
            );
        }
        if t.width > TEX_SIDE_WARN || t.height > TEX_SIDE_WARN {
            rep.add(
                Level::Warning,
                format!("texture {}: {} × {} (the game's maps never go past 256)", t.name, t.width, t.height),
            );
        }
        if t.colors_lost() > 0 {
            rep.add(
                Level::Warning,
                format!(
                    "texture {}: {} colours quantised to {} ({} lost)",
                    t.name,
                    t.source_colors,
                    t.palette.len(),
                    t.colors_lost()
                ),
            );
        }
        rep.add(
            Level::Note,
            format!("texture {}: {} × {} as {}", t.name, t.width, t.height, t.format.name()),
        );
        textures.push(t);
        tex_map.insert(ti, textures.len() - 1);
    }
    let (tb, pb) = crate::tex0::vram_bytes(&textures);
    rep.texel_bytes = tb;
    rep.palette_bytes = pb;

    // Materials.
    let mut materials = Vec::new();
    let mut mat_names: Vec<String> = Vec::new();
    let mut mat_map: HashMap<usize, usize> = HashMap::new();
    for &mi in &used_mats {
        let Some(sm) = scene.materials.get(mi) else { continue };
        let tex = sm.texture.and_then(|t| tex_map.get(&t).copied());
        let name = nitro_name(&sm.name, 16, &mat_names);
        mat_names.push(name.clone());
        let c = sm.color;
        let alpha = if sm.blend { ((c[3] * 31.0).round() as u32).clamp(1, 31) } else { 31 };
        if sm.blend && alpha < 31 {
            rep.add(Level::Note, format!("material {name}: see-through polygons at alpha {alpha} / 31 (the DS fades whole polygons)"));
        }
        let lights = if opts.light == Light::Normals { 1 } else { 0 };
        let faces = if sm.double_sided { 0xC0 } else { 0x80 };
        // Bit 15 = fog, as the game's map materials have it.
        let polygon_attr = lights | faces | (1 << 15) | (alpha << 16);
        let bits = |w: Wrap, rep_bit: u32, flip_bit: u32| match w {
            Wrap::Repeat => 1 << rep_bit,
            Wrap::Mirror => (1 << rep_bit) | (1 << flip_bit),
            Wrap::Clamp => 0,
        };
        let teximage = if tex.is_some() { bits(sm.wrap[0], 16, 18) | bits(sm.wrap[1], 17, 19) } else { 0 };
        // Diffuse (bit 15 = also the starting vertex colour) and ambient, in the game's ratio
        // (0x6739 : 0x7FFF on its map materials), tinted by the material colour.
        let dif = rgb555([c[0] * 0.8, c[1] * 0.8, c[2] * 0.8]) | 0x8000;
        let amb = rgb555([c[0], c[1], c[2]]);
        materials.push(DsMaterial {
            name,
            texture: tex,
            dif_amb: dif | (amb << 16),
            spe_emi: 0,
            polygon_attr,
            teximage,
        });
        mat_map.insert(mi, materials.len() - 1);
    }
    if materials.len() > MATERIALS_WARN {
        rep.add(
            Level::Warning,
            format!(
                "{} materials (each is a separate draw; keep it under {MATERIALS_WARN})",
                materials.len()
            ),
        );
    }

    // Polygons per DS material.
    let light = normalize(BAKE_LIGHT);
    let mut per_mat: Vec<Polys> = vec![(Vec::new(), Vec::new()); materials.len()];
    let (mut dropped, mut split, mut shifted) = (0, 0, 0);
    let mut ignored_colors = false;
    for m in &scene.meshes {
        let Some(&dm) = mat_map.get(&m.material) else { continue };
        let sm = &scene.materials[m.material];
        let tsize = materials[dm].texture.map(|t| (textures[t].width as f32, textures[t].height as f32));
        for poly in &m.polys {
            let idx: Vec<usize> = poly.iter().map(|&i| i as usize).collect();
            if idx.iter().any(|&i| i >= m.positions.len()) || idx.len() < 3 {
                dropped += 1;
                continue;
            }
            let pts: Vec<[f32; 3]> = idx.iter().map(|&i| m.positions[i].map(|v| v * scale)).collect();
            let face_n = math::poly_normal(&pts);
            let area = math::cross(math::sub(pts[1], pts[0]), math::sub(pts[2], pts[0]));
            if math::dot(area, area) < 1e-12 && pts.len() == 3 {
                dropped += 1;
                continue;
            }
            // Texture coordinates in texels × 16, moved by whole repeats when out of range.
            let mut st: Vec<[f32; 2]> = idx
                .iter()
                .map(|&i| match (tsize, m.uvs.get(i)) {
                    (Some((w, h)), Some(uv)) => [uv[0] * w * 16.0, uv[1] * h * 16.0],
                    _ => [0.0, 0.0],
                })
                .collect();
            if let Some((w, h)) = tsize {
                for (a, size) in [(0, w * 16.0), (1, h * 16.0)] {
                    let lo = st.iter().map(|v| v[a]).fold(f32::INFINITY, f32::min);
                    let hi = st.iter().map(|v| v[a]).fold(f32::NEG_INFINITY, f32::max);
                    if lo < -32768.0 || hi > 32767.0 {
                        let k = (lo / size).floor() * size;
                        st.iter_mut().for_each(|v| v[a] -= k);
                        shifted += 1;
                    }
                }
            }
            let corners: Vec<Corner> = (0..idx.len())
                .map(|k| {
                    let i = idx[k];
                    let n = m
                        .normals
                        .get(i)
                        .copied()
                        .filter(|n| math::dot(*n, *n) > 1e-6)
                        .map_or(face_n, normalize);
                    let attr = match opts.light {
                        Light::Normals => {
                            if !m.colors.is_empty() {
                                ignored_colors = true;
                            }
                            pack_normal(n)
                        }
                        Light::Baked => {
                            let vc = m.colors.get(i).copied().unwrap_or([1.0; 4]);
                            let lit = BAKE_AMBIENT + BAKE_DIFFUSE * math::dot(n, light).max(0.0);
                            rgb555([0, 1, 2].map(|c| sm.color[c] * vc[c] * lit))
                        }
                    };
                    let p = pts[k];
                    Corner {
                        pos: [fx(p[0]), fx(p[1]), fx(p[2])],
                        st: [st[k][0].round() as i16, st[k][1].round() as i16],
                        attr,
                    }
                })
                .collect();
            let (quads, tris) = &mut per_mat[dm];
            if corners.len() == 4 && flat_convex(&pts, face_n) {
                quads.push([corners[0], corners[1], corners[2], corners[3]]);
            } else {
                if corners.len() == 4 {
                    split += 1;
                }
                for t in (2..corners.len()).map(|k| [corners[0], corners[k - 1], corners[k]]) {
                    // Corners that met after rounding to fx16: nothing to draw.
                    if t[0].pos != t[1].pos && t[1].pos != t[2].pos && t[0].pos != t[2].pos {
                        tris.push(t);
                    } else {
                        dropped += 1;
                    }
                }
            }
        }
    }
    if dropped > 0 {
        rep.add(Level::Note, format!("{dropped} degenerate polygon(s) left out"));
    }
    if split > 0 {
        rep.add(Level::Note, format!("{split} bent or concave quad(s) drawn as two triangles"));
    }
    if shifted > 0 {
        rep.add(
            Level::Note,
            format!(
                "{shifted} polygon(s) moved by whole texture repeats (texture coordinates past ±2048 texels)"
            ),
        );
    }
    if ignored_colors {
        rep.add(Level::Warning, "vertex colours are only kept with baked lighting (--light baked)");
    }

    // Display lists.
    let mut shapes = Vec::new();
    for (dm, (quads, tris)) in per_mat.into_iter().enumerate() {
        if quads.is_empty() && tris.is_empty() {
            continue;
        }
        let textured = materials[dm].texture.is_some();
        let (strips, singles) = if opts.strips { stripify(&tris) } else { (Vec::new(), tris.clone()) };
        let mut cmds: Vec<Cmd> = Vec::new();
        let mut last_st: Option<[i16; 2]> = None;
        let mut last_attr: Option<u32> = None;
        let mut emit = |cmds: &mut Vec<Cmd>, c: &Corner| {
            if last_attr != Some(c.attr) {
                cmds.push(match opts.light {
                    Light::Normals => Cmd { op: 0x21, params: vec![c.attr] },
                    Light::Baked => Cmd { op: 0x20, params: vec![c.attr] },
                });
                last_attr = Some(c.attr);
            }
            if textured && last_st != Some(c.st) {
                cmds.push(gpu::texcoord(c.st[0], c.st[1]));
                last_st = Some(c.st);
            }
            cmds.push(gpu::vtx16(c.pos[0], c.pos[1], c.pos[2]));
        };
        if !quads.is_empty() {
            cmds.push(gpu::begin(1));
            quads.iter().flatten().for_each(|c| emit(&mut cmds, c));
            cmds.push(gpu::end());
        }
        if !singles.is_empty() {
            cmds.push(gpu::begin(0));
            singles.iter().flatten().for_each(|c| emit(&mut cmds, c));
            cmds.push(gpu::end());
        }
        for s in &strips {
            cmds.push(gpu::begin(2));
            s.iter().for_each(|c| emit(&mut cmds, c));
            cmds.push(gpu::end());
            rep.strips += 1;
            rep.strip_triangles += s.len() - 2;
        }
        rep.quads += quads.len();
        rep.triangles += tris.len();
        let dl = DisplayList::pack(cmds);
        rep.vertices += dl.counts().0;
        rep.display_list_bytes += dl.to_bytes().len();
        let flags = (if opts.light == Light::Normals { 1 } else { 2 }) | if textured { 4 } else { 0 };
        shapes.push(DsShape { material: dm, dl, flags });
    }
    rep.polygons = rep.quads + rep.triangles;

    // Budgets.
    if rep.polygons > POLYS_ERROR {
        rep.add(
            Level::Error,
            format!("{} polygons: past the ~{POLYS_ERROR} a whole map block can draw", rep.polygons),
        );
    } else if rep.polygons > POLYS_WARN {
        rep.add(
            Level::Warning,
            format!("{} polygons: heavy for a prop (warn past {POLYS_WARN})", rep.polygons),
        );
    }
    if rep.vertices > VERTS_ERROR {
        rep.add(Level::Error, format!("{} vertices: past the DS's {VERTS_ERROR} a frame", rep.vertices));
    } else if rep.vertices > VERTS_WARN {
        rep.add(Level::Warning, format!("{} vertices (warn past {VERTS_WARN})", rep.vertices));
    }
    let tex_total = rep.texel_bytes + rep.palette_bytes;
    if tex_total > TEX_BYTES_ERROR {
        rep.add(
            Level::Error,
            format!(
                "{} KB of textures: past the largest texture set measured safe in game ({} KB)",
                tex_total / 1024,
                TEX_BYTES_ERROR / 1024
            ),
        );
    } else if tex_total > TEX_BYTES_WARN {
        rep.add(
            Level::Warning,
            format!(
                "{} KB of textures (warn past {} KB; a zone's set must hold them all)",
                tex_total / 1024,
                TEX_BYTES_WARN / 1024
            ),
        );
    }

    DsModel {
        name: nitro_name(&opts.name, 16, &[]),
        pos_scale: (ps * 4096.0) as i32,
        shapes,
        materials,
        textures,
        report: rep,
    }
}

/// A quad that's flat (the 4th corner within 1 % of its size from the plane of the first 3)
/// and convex (every turn bends the same way as it faces).
fn flat_convex(p: &[[f32; 3]], n: [f32; 3]) -> bool {
    let size = (0..4)
        .map(|i| math::dot(math::sub(p[i], p[(i + 1) % 4]), math::sub(p[i], p[(i + 1) % 4])).sqrt())
        .fold(0.0, f32::max);
    let off = math::dot(math::sub(p[3], p[0]), n).abs();
    let plane_n = normalize(math::cross(math::sub(p[1], p[0]), math::sub(p[2], p[0])));
    let off3 = math::dot(math::sub(p[3], p[0]), plane_n).abs();
    if off.max(off3) > 0.01 * size.max(1e-6) {
        return false;
    }
    (0..4).all(|i| {
        let (a, b, c) = (p[i], p[(i + 1) % 4], p[(i + 2) % 4]);
        math::dot(math::cross(math::sub(b, a), math::sub(c, b)), n) > 0.0
    })
}

/// Chains triangles into strips. Returns the strips (≥ 2 triangles each, as corner lists) and
/// the triangles left alone.
///
/// A strip v0 v1 v2 v3 … draws (v0 v1 v2), (v2 v1 v3), (v2 v3 v4), … : triangle k is
/// (v_k, v_k+1, v_k+2) when k is even and (v_k+1, v_k, v_k+2) when odd, all counter-clockwise.
/// So with the strip ending in x y, the next triangle must hold the edge x → y (k even) or
/// y → x (k odd), in its own counter-clockwise order; its third corner is added. Greedy: each
/// unused triangle in order starts a strip, from whichever of its three rotations goes furthest.
fn stripify(tris: &[[Corner; 3]]) -> (Vec<Vec<Corner>>, Vec<[Corner; 3]>) {
    // Directed edge → the triangles holding it.
    let mut edges: HashMap<(Corner, Corner), Vec<usize>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        for k in 0..3 {
            edges.entry((t[k], t[(k + 1) % 3])).or_default().push(i);
        }
    }
    let mut used = vec![false; tris.len()];
    // Rust note: an inner function can't see the outer one's variables, so everything it needs
    // is passed in.
    fn grow(
        start: [Corner; 3],
        first: usize,
        tris: &[[Corner; 3]],
        edges: &HashMap<(Corner, Corner), Vec<usize>>,
        used: &[bool],
    ) -> (Vec<Corner>, Vec<usize>) {
        let mut strip = start.to_vec();
        let mut taken = vec![first];
        loop {
            let n = strip.len();
            let (x, y) = (strip[n - 2], strip[n - 1]);
            let k = n - 2;
            let edge = if k.is_multiple_of(2) { (x, y) } else { (y, x) };
            let next = edges
                .get(&edge)
                .and_then(|list| list.iter().copied().find(|&t| !used[t] && !taken.contains(&t)));
            let Some(t) = next else { break };
            let tri = tris[t];
            let pos = (0..3).find(|&j| tri[j] == edge.0 && tri[(j + 1) % 3] == edge.1).unwrap_or(0);
            strip.push(tri[(pos + 2) % 3]);
            taken.push(t);
        }
        (strip, taken)
    }
    let mut strips = Vec::new();
    let mut singles = Vec::new();
    for i in 0..tris.len() {
        if used[i] {
            continue;
        }
        let t = tris[i];
        let best = [[t[0], t[1], t[2]], [t[1], t[2], t[0]], [t[2], t[0], t[1]]]
            .into_iter()
            .map(|s| grow(s, i, tris, &edges, &used))
            .max_by_key(|(_, taken)| taken.len())
            .expect("three candidates");
        for &k in &best.1 {
            used[k] = true;
        }
        if best.1.len() >= 2 {
            strips.push(best.0);
        } else {
            singles.push(t);
        }
    }
    (strips, singles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SrcMaterial, SrcMesh};

    /// A flat 3 × 3 grid of squares, each cut into two triangles (18 triangles).
    fn grid_scene() -> Scene {
        let mut m = SrcMesh::default();
        for z in 0..4 {
            for x in 0..4 {
                m.positions.push([x as f32, 0.0, z as f32]);
            }
        }
        for z in 0..3u32 {
            for x in 0..3u32 {
                let (a, b, c, d) = (z * 4 + x, z * 4 + x + 1, (z + 1) * 4 + x + 1, (z + 1) * 4 + x);
                // Counter-clockwise seen from above (+y): a, d, c and a, c, b.
                m.polys.push(vec![a, d, c]);
                m.polys.push(vec![a, c, b]);
            }
        }
        Scene {
            meshes: vec![m],
            materials: vec![SrcMaterial::new("grey")],
            unit_scale: 16.0,
            ..Default::default()
        }
    }

    #[test]
    fn strips_cover_every_triangle_once() {
        let s = grid_scene();
        let ds = convert(&s, &Options::default());
        let r = &ds.report;
        assert_eq!(r.triangles, 18);
        assert!(r.strips >= 1 && r.strip_triangles >= 6, "{r}");
        // Fewer vertices sent than a plain list (54).
        assert!(r.vertices < 54, "{r}");
        // The strips draw the same triangles (as sets of positions, facing up).
        let plain = convert(&s, &Options { strips: false, ..Default::default() });
        let tri_set = |m: &DsModel| {
            let mut out = Vec::new();
            for sh in &m.shapes {
                let mesh = mesh_of(&sh.dl);
                for t in mesh.chunks(3) {
                    let mut t = t.to_vec();
                    // Up-facing check: (b − a) × (c − a) has +y.
                    let n = math::cross(math::sub(t[1], t[0]), math::sub(t[2], t[0]));
                    assert!(n[1] > 0.0, "a triangle faces down");
                    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
                    out.push(t);
                }
            }
            out.sort_by(|a, b| a.partial_cmp(b).unwrap());
            out
        };
        assert_eq!(tri_set(&ds), tri_set(&plain));
        assert_eq!(r.errors(), 0);
        // 48 units across: pos_scale 8 (48 / 8 = 6 < 8).
        assert_eq!(r.pos_scale, 8.0);
    }

    /// Triangles (as positions) a display list draws, decoding strips like the DS.
    fn mesh_of(dl: &DisplayList) -> Vec<[f32; 3]> {
        let mut out = Vec::new();
        let mut kind = 0;
        let mut verts: Vec<[f32; 3]> = Vec::new();
        let flush = |kind: u32, verts: &Vec<[f32; 3]>, out: &mut Vec<[f32; 3]>| match kind {
            0 => out.extend(verts.iter().copied()),
            1 => verts.chunks(4).for_each(|q| out.extend([q[0], q[1], q[2], q[0], q[2], q[3]])),
            _ => (2..verts.len()).for_each(|k| {
                if k % 2 == 0 {
                    out.extend([verts[k - 2], verts[k - 1], verts[k]]);
                } else {
                    out.extend([verts[k - 1], verts[k - 2], verts[k]]);
                }
            }),
        };
        for c in dl.cmds() {
            match c.op {
                0x40 => {
                    kind = c.params[0];
                    verts.clear();
                }
                0x41 => flush(kind, &verts, &mut out),
                0x23 => {
                    let s = |w: u32, sh: u32| ((w >> sh) & 0xFFFF) as u16 as i16 as f32;
                    verts.push([s(c.params[0], 0), s(c.params[0], 16), s(c.params[1], 0)]);
                }
                _ => {}
            }
        }
        out
    }

    #[test]
    fn names_and_packing() {
        assert_eq!(nitro_name("my stone pillar texture", 13, &[]), "my_stone_pill");
        assert_eq!(nitro_name("a", 13, &["a".into()]), "a_1");
        assert_eq!(pack_normal([0.0, 1.0, 0.0]), 511 << 10);
        assert_eq!(pack_normal([0.0, -1.0, 0.0]), 0x200 << 10);
        assert_eq!(rgb555([1.0, 0.0, 1.0]), 31 | (31 << 10));
    }
}
