//! Baking our models into a zone (Phase 4b, docs/MAP_STUDIO.md "Props baked into blocks"):
//! each placed model becomes extra shapes in the block model (map file) it stands on, its
//! textures are appended to copies of the zone's texture sets, and its footprint's tiles are
//! made blocked.
//!
//! The build step (`src/events/zz_models.py`) does the archive work (which block, which sets,
//! copies, pointing the zone at them) and hands this a [`Spec`] of plain files:
//!
//! ```json
//! {"terrain": "terrain.bin",
//!  "texture_sets": [{"in": "set_0.bin", "out": "set_0_out.bin"}, ...],
//!  "models": {"stone_pillar": {"file": "/abs/src/models/stone_pillar/pillar.bbmodel",
//!             "scale": 1.0, "light": "baked", "colors": 16, "format": "auto",
//!             "footprint": [1, 1], "y_offset": 0.0, "pivot": [8, 0, 8]}},
//!  "pad_kb": 0,
//!  "extra_textures": [{"name": "tx_path", "width": 16, "height": 16, "colors": 16, "opaque": true,
//!                      "set": "src_12.bin", "texture": "road01"} | {..., "png": "/abs/moss.png"}],
//!  "blocks": [{"in": "block_3.bin", "out": "block_3_out.bin",
//!              "props": [{"model": "stone_pillar", "tx": 12, "tz": 9, "turn": 0, "scale": 1.0,
//!                         "y": null, "dx": 0.0, "dz": 0.0, "lift": 0.0, "blocks": true}]}],
//!  "report": "report.json"}
//! ```
//!
//! Units: `tx` / `tz` = the tile in the block (0..32); the model's origin goes to that tile's
//! middle (+ `dx` / `dz` world units), on the ground there (the game's own height function,
//! `mapfmt::terrain`) + `y_offset` + `lift`, or at `y` world units when given; `blocks: false`
//! leaves its footprint walkable; a model's `pivot` (source units) is the point that stands on
//! the spot. `turn` = degrees about +y,
//! counter-clockwise seen from above (as the game's buildings). A tile = 16 world units.
//!
//! `extra_textures` = the texture palette's textures (areagen's `area.json` `textures`, made
//! by [`crate::retexture`]): a game texture from another set or one of our PNGs, at the size of
//! the material it replaces.
//!
//! Every texture set gets the same textures (a zone outdoors has one set per season). Our
//! texture names are `dt<k>_<name>` (k = the model's place in `models`, sorted by name), so they
//! never meet the game's names; materials `dt<k>_<n>`, shapes `dtp<n>`.

use crate::convert::{self, Light, Options};
use crate::texture::{DsTexture, Format, TexOptions};
use crate::{bad, nsbmd, retexture, tex0, Result, Scene, SrcTexture};
use nsbmdw::build::{map_sbc_middle, refresh_info, sbc_with};
use nsbmdw::dict::Name;
use nsbmdw::model::{Binding, Bmd, Material, Model, Shape};
use nsbmdw::tex0w::{Btx0, NewTexture};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One model in the library (`src/models/<name>/model.json`, resolved by the build step).
#[derive(Clone, Debug)]
pub struct LibModel {
    pub file: PathBuf,
    /// World units per source unit (`None` = the reader's default).
    pub scale: Option<f32>,
    pub light: Light,
    pub tex: TexOptions,
    /// Tiles it blocks, across × down before turning (0 × 0 = none).
    pub footprint: (u32, u32),
    /// Raised by this many world units above the ground.
    pub y_offset: f32,
    /// The point of the source (source units) that stands on the tile: subtracted from every
    /// position before scaling (`None` = the file's own origin).
    pub pivot: Option<[f32; 3]>,
}

/// One placement in a block.
#[derive(Clone, Debug)]
pub struct Prop {
    pub model: String,
    pub tx: u32,
    pub tz: u32,
    pub turn: f32,
    pub scale: f32,
    pub y: Option<f32>,
    pub dx: f32,
    pub dz: f32,
    /// World units above the ground (added to the model's `y_offset`; ignored with `y`).
    pub lift: f32,
    /// Its footprint's tiles are made blocked (props.json `"blocks": false` turns it off).
    pub blocks: bool,
}

/// What the build step asks for (see the module notes).
#[derive(Clone, Debug)]
pub struct Spec {
    pub terrain: Option<PathBuf>,
    pub texture_sets: Vec<(PathBuf, PathBuf)>,
    pub models: BTreeMap<String, LibModel>,
    /// A filler texture of this many KB added before ours (the in-game VRAM measurement).
    pub pad_kb: u32,
    /// The texture palette's textures: (name, width, height, colours, picture, drawn solid).
    pub extra_textures: Vec<(String, u32, u32, u32, SrcTexture, bool)>,
    pub blocks: Vec<(PathBuf, PathBuf, Vec<Prop>)>,
    pub report: Option<PathBuf>,
}

fn path_in(base: &Path, v: &Value) -> Option<PathBuf> {
    v.as_str().map(|s| base.join(s))
}

fn num(v: &Value, key: &str, default: f32) -> f32 {
    v.get(key).and_then(Value::as_f64).map_or(default, |f| f as f32)
}

/// A model.json's `"pivot": [x, y, z]` (source units), if it has one.
pub fn pivot_of(m: &Value) -> Option<[f32; 3]> {
    let a = m.get("pivot")?.as_array()?;
    if a.len() != 3 {
        return None;
    }
    Some([a[0].as_f64()? as f32, a[1].as_f64()? as f32, a[2].as_f64()? as f32])
}

/// The scene with `pivot` (source units) moved to its origin.
pub fn shift_scene(scene: &Scene, pivot: Option<[f32; 3]>) -> Scene {
    let mut out = scene.clone();
    if let Some(p) = pivot {
        for m in &mut out.meshes {
            for q in &mut m.positions {
                *q = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
            }
        }
    }
    out
}

/// One placed copy of a library model converted the way it's baked: scaled (the model's unit ×
/// the prop's scale), turned, moved to `at` (block-centred world units, minus the block node's
/// translation), with the block's `pos_scale` and the model's light / texture settings. The
/// build ([`run`]) and Map Studio's live preview (studio `props.rs`) both use it, so the
/// editor shows exactly the polygons and textures the game gets. `scene` = already shifted by
/// the model's pivot ([`shift_scene`]).
pub fn convert_prop(
    scene: &Scene,
    lm: &LibModel,
    name: &str,
    prop_scale: f32,
    turn: f32,
    at: [f32; 3],
    pos_scale: f32,
) -> convert::DsModel {
    let unit = lm.scale.unwrap_or(if scene.unit_scale > 0.0 { scene.unit_scale } else { 1.0 });
    let moved = place_scene(scene, unit * prop_scale, turn, at);
    let opts = Options {
        scale: Some(1.0),
        light: lm.light,
        tex: lm.tex,
        strips: true,
        name: name.to_string(),
        pos_scale: Some(pos_scale),
    };
    convert::convert(&moved, &opts)
}

/// The tiles (in the block, may be outside 0..32) a footprint of `w` × `d` tiles blocks for a
/// prop on tile (`tx`, `tz`): centred on that tile (an even side reaches one more tile toward
/// +x / +z), across and down swapped at an odd number of quarter turns (the turn's quarter turns
/// rounded half away from zero: 45 degrees is one). Duotone's `tools/data/area_swarms.py`
/// `footprint_tiles` does the same for the Unown's wall map; both test against
/// `tests/fixtures/footprint_tiles.json`.
pub fn footprint_tiles(footprint: (u32, u32), tx: i32, tz: i32, turn: f32) -> Vec<(i32, i32)> {
    let (mut w, mut d) = footprint;
    if ((turn / 90.0).round() as i32).rem_euclid(2) == 1 {
        std::mem::swap(&mut w, &mut d);
    }
    let mut out = Vec::new();
    for dz in 0..d as i32 {
        for dx in 0..w as i32 {
            out.push((tx + dx - (w as i32 - 1) / 2, tz + dz - (d as i32 - 1) / 2));
        }
    }
    out
}

impl Spec {
    /// Reads a spec; relative paths are from the spec's folder.
    pub fn read(path: &Path) -> Result<Spec> {
        let base = path.parent().unwrap_or(Path::new("."));
        let text = std::fs::read_to_string(path)?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| crate::Error::Format(format!("{}: {e}", path.display())))?;
        let mut models = BTreeMap::new();
        if let Some(ms) = v.get("models").and_then(Value::as_object) {
            for (name, m) in ms {
                let Some(file) = path_in(base, &m["file"]) else {
                    return bad(format!("model {name}: no file"));
                };
                let light = match m.get("light").and_then(Value::as_str).unwrap_or("baked") {
                    "baked" => Light::Baked,
                    "normals" => Light::Normals,
                    o => return bad(format!("model {name}: light {o:?} (baked or normals)")),
                };
                let fmt = m.get("format").and_then(Value::as_str).unwrap_or("auto");
                let format = Format::parse(fmt)
                    .ok_or_else(|| crate::Error::Format(format!("model {name}: format {fmt:?}")))?;
                let max_colors = m.get("colors").and_then(Value::as_u64).unwrap_or(256) as usize;
                let fp = m.get("footprint").and_then(Value::as_array);
                let footprint = match fp {
                    Some(a) if a.len() == 2 => {
                        (a[0].as_u64().unwrap_or(0) as u32, a[1].as_u64().unwrap_or(0) as u32)
                    }
                    _ => (0, 0),
                };
                models.insert(
                    name.clone(),
                    LibModel {
                        file,
                        scale: m.get("scale").and_then(Value::as_f64).map(|f| f as f32),
                        light,
                        tex: TexOptions { format, max_colors },
                        footprint,
                        y_offset: num(m, "y_offset", 0.0),
                        pivot: pivot_of(m),
                    },
                );
            }
        }
        let mut texture_sets = Vec::new();
        for s in v.get("texture_sets").and_then(Value::as_array).into_iter().flatten() {
            match (path_in(base, &s["in"]), path_in(base, &s["out"])) {
                (Some(i), Some(o)) => texture_sets.push((i, o)),
                _ => return bad("texture_sets: each needs in and out"),
            }
        }
        let mut blocks = Vec::new();
        for b in v.get("blocks").and_then(Value::as_array).into_iter().flatten() {
            let (Some(i), Some(o)) = (path_in(base, &b["in"]), path_in(base, &b["out"])) else {
                return bad("blocks: each needs in and out");
            };
            let mut props = Vec::new();
            for p in b.get("props").and_then(Value::as_array).into_iter().flatten() {
                let model = p.get("model").and_then(Value::as_str).unwrap_or("").to_string();
                if !models.contains_key(&model) {
                    return bad(format!("prop: unknown model {model:?}"));
                }
                let tile = |k: &str| p.get(k).and_then(Value::as_u64).filter(|&t| t < 32).map(|t| t as u32);
                let (Some(tx), Some(tz)) = (tile("tx"), tile("tz")) else {
                    return bad(format!("prop {model}: tx / tz must be tiles 0..32 in the block"));
                };
                props.push(Prop {
                    model,
                    tx,
                    tz,
                    turn: num(p, "turn", 0.0),
                    scale: num(p, "scale", 1.0),
                    y: p.get("y").and_then(Value::as_f64).map(|f| f as f32),
                    dx: num(p, "dx", 0.0),
                    dz: num(p, "dz", 0.0),
                    lift: num(p, "lift", 0.0),
                    blocks: p.get("blocks").and_then(Value::as_bool).unwrap_or(true),
                });
            }
            blocks.push((i, o, props));
        }
        let mut extra_textures = Vec::new();
        for e in v.get("extra_textures").and_then(Value::as_array).into_iter().flatten() {
            let name = e.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let dim = |k: &str| e.get(k).and_then(Value::as_u64).unwrap_or(0) as u32;
            let pic = if let Some(p) = path_in(base, &e["png"]) {
                crate::pngread::decode(
                    &name,
                    &std::fs::read(&p)
                        .map_err(|err| crate::Error::Format(format!("{}: {err}", p.display())))?,
                )?
            } else if let (Some(set), Some(tex)) =
                (path_in(base, &e["set"]), e.get("texture").and_then(Value::as_str))
            {
                retexture::game_picture(&std::fs::read(&set)?, tex)?
            } else {
                return bad(format!("extra texture {name:?}: png or set + texture"));
            };
            let colors = e.get("colors").and_then(Value::as_u64).unwrap_or(16) as u32;
            let opaque = e.get("opaque").and_then(Value::as_bool).unwrap_or(false);
            extra_textures.push((name, dim("width"), dim("height"), colors, pic, opaque));
        }
        Ok(Spec {
            extra_textures,
            terrain: v.get("terrain").and_then(|t| path_in(base, t)),
            texture_sets,
            models,
            pad_kb: v.get("pad_kb").and_then(Value::as_u64).unwrap_or(0) as u32,
            blocks,
            report: v.get("report").and_then(|t| path_in(base, t)),
        })
    }
}

/// The scene moved into place: scaled (source units → world units), turned about +y, moved to
/// `at` (model-local world units of the block).
pub fn place_scene(scene: &Scene, scale: f32, turn_deg: f32, at: [f32; 3]) -> Scene {
    let (s, c) = turn_deg.to_radians().sin_cos();
    // x' = x cos + z sin, z' = −x sin + z cos: counter-clockwise from above with +z south.
    let turn = |p: [f32; 3]| [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c];
    let mut out = scene.clone();
    for m in &mut out.meshes {
        for p in &mut m.positions {
            let q = turn([p[0] * scale, p[1] * scale, p[2] * scale]);
            *p = [q[0] + at[0], q[1] + at[1], q[2] + at[2]];
        }
        for n in &mut m.normals {
            *n = turn(*n);
        }
    }
    out.unit_scale = 1.0;
    out
}

/// What baking one prop into a model added.
#[derive(Clone, Debug, Default)]
pub struct Added {
    pub polygons: usize,
    pub vertices: usize,
    pub warnings: Vec<String>,
}

/// Merges a converted model `ds` (already in `m`'s pos_scale and coordinates) into the block
/// model `m`: materials appended (or reused when one of the same name and bytes is there),
/// bound by name to `ds`'s textures (which the zone's texture set must carry), shapes appended,
/// render commands and counts refreshed. The bounding box only ever grows.
pub fn merge(m: &mut Model, ds: &convert::DsModel, prefix: &str) -> Result<()> {
    if map_sbc_middle(&m.sbc).is_none() {
        return bad("the block model has several nodes (or render commands we don't know): can't add shapes");
    }
    let mut pairs = Vec::new();
    let mut mat_index = Vec::with_capacity(ds.materials.len());
    for (j, mat) in ds.materials.iter().enumerate() {
        let name = Name::new(&format!("{prefix}_{j}"));
        let size = mat.texture.map_or((0, 0), |t| (ds.textures[t].width, ds.textures[t].height));
        let data = nsbmd::material_bytes(mat, size);
        if let Some(i) = m.materials.iter().position(|x| x.name == name) {
            if m.materials[i].data != data {
                return bad(format!("block already has a different material {:?}", name.text()));
            }
            mat_index.push(i);
            continue;
        }
        let i = m.materials.len();
        if i >= 255 {
            return bad("the block would have more than 255 materials");
        }
        m.materials.push(Material { name, data });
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
        mat_index.push(i);
    }
    for s in &ds.shapes {
        let i = m.shapes.len();
        if i >= 255 {
            return bad("the block would have more than 255 shapes");
        }
        m.shapes.push(Shape {
            name: Name::new(&format!("dtp{i}")),
            tag: 0,
            flags: s.flags,
            dl: s.dl.to_bytes(),
        });
        pairs.push((mat_index[s.material] as u8, i as u8));
    }
    m.sbc = sbc_with(&m.sbc, &pairs).expect("checked above");
    let old = m.info.bbox;
    refresh_info(m)?;
    // grow, never shrink, the stored box (x, y, z, width, height, depth)
    let new = m.info.bbox;
    let mut b = [0i16; 6];
    for a in 0..3 {
        let lo = old[a].min(new[a]) as i32;
        let hi = (old[a] as i32 + old[a + 3] as i32).max(new[a] as i32 + new[a + 3] as i32);
        b[a] = lo as i16;
        b[a + 3] =
            i16::try_from(hi - lo).map_err(|_| crate::Error::Format("bounding box doesn't fit".into()))?;
    }
    m.info.bbox = b;
    Ok(())
}

/// Renames a converted model's textures (and so their palettes) to `<prefix>_<name>`, ≤ 13
/// bytes so `<name>_pl` stays unique.
fn rename_textures(ds: &mut convert::DsModel, prefix: &str) {
    for (i, t) in ds.textures.iter_mut().enumerate() {
        let mut n: String = format!("{prefix}_{}", t.name).chars().take(13).collect();
        if n.len() < prefix.len() + 2 {
            n = format!("{prefix}_{i}");
        }
        t.name = n;
    }
    // make them unique after cutting
    let mut seen: Vec<String> = Vec::new();
    for (i, t) in ds.textures.iter_mut().enumerate() {
        if seen.contains(&t.name) {
            t.name = format!("{prefix}_t{i}").chars().take(13).collect();
        }
        seen.push(t.name.clone());
    }
}

/// A filler texture set of `kb` KB (256-colour textures of 256 × 256 = 64 KB, then smaller),
/// for the VRAM measurement: textures `dtpad<n>`, one shared grey palette `dtpad_pl`.
pub fn pad_textures(kb: u32) -> Vec<NewTexture> {
    let mut left = kb as usize * 1024;
    let mut out = Vec::new();
    let mut n = 0;
    // sides 256 × 256 (64 KB) down to 32 × 32 (1 KB), 8 bits a texel
    for log in (2..=5).rev() {
        let side = 8usize << log;
        while left >= side * side {
            let params = (4u32 << 26) | ((log as u32) << 20) | ((log as u32) << 23);
            out.push(NewTexture {
                name: format!("dtpad{n}"),
                params,
                texels: (0..side * side).map(|i| (i % 251) as u8).collect(),
                palette: Some(("dtpad_pl".into(), (0..256).map(|i| (i as u16 >> 3) * 0x421).collect())),
            });
            n += 1;
            left -= side * side;
        }
    }
    out
}

/// Runs a spec: writes every `out` file and the report. Returns the report.
pub fn run(spec: &Spec) -> Result<Value> {
    let tables = match &spec.terrain {
        Some(p) => Some(
            mapfmt::TerrainTables::from_bytes(&std::fs::read(p)?)
                .map_err(|e| crate::Error::Format(format!("terrain: {e}")))?,
        ),
        None => None,
    };
    // Each model read once; converted per placement (its position decides the fx16 values).
    let mut scenes = BTreeMap::new();
    for (k, (name, lm)) in spec.models.iter().enumerate() {
        scenes.insert(name.clone(), (k, shift_scene(&crate::load(&lm.file)?, lm.pivot)));
    }
    let mut all_textures: Vec<DsTexture> = Vec::new();
    let mut block_reports = Vec::new();
    let mut warnings: Vec<String> = Vec::new();
    for (inp, out, props) in &spec.blocks {
        let bytes = std::fs::read(inp)?;
        let mut mf = mapfmt::MapFile::parse(&bytes)
            .map_err(|e| crate::Error::Format(format!("{}: {e}", inp.display())))?;
        let mut bmd = Bmd::parse(&mf.model)?;
        let Some(m) = bmd.model_mut() else { return bad(format!("{}: no model", inp.display())) };
        let before = (m.info.polygons as usize, m.info.vertices as usize);
        let ps = m.info.pos_scale as f32 / 4096.0;
        let t = m.nodes.first().map_or([0; 3], |(_, d)| nsbmdw::build::node_translation(d));
        let mut placed = Vec::new();
        for p in props {
            let lm = &spec.models[&p.model];
            let (k, scene) = &scenes[&p.model];
            let (cx, cz) = mf.permissions.tile_centre(p.tx as usize, p.tz as usize);
            let (x, z) = (cx as f32 / 4096.0 + p.dx, cz as f32 / 4096.0 + p.dz);
            let ground = mf
                .permissions
                .height_at(tables.as_ref(), (x * 4096.0) as i32, (z * 4096.0) as i32)
                .map(|h| h as f32 / 4096.0);
            let y = match (p.y, ground) {
                (Some(y), _) => y,
                (None, Some(g)) => g + lm.y_offset + p.lift,
                (None, None) => {
                    warnings
                        .push(format!("{}: no ground height at tile ({}, {}): 0 used", p.model, p.tx, p.tz));
                    lm.y_offset + p.lift
                }
            };
            let at = [x - t[0] as f32 / 4096.0, y - t[1] as f32 / 4096.0, z - t[2] as f32 / 4096.0];
            let prefix = format!("dt{k}");
            let mut ds = convert_prop(scene, lm, &p.model, p.scale, p.turn, at, ps);
            rename_textures(&mut ds, &prefix);
            for i in &ds.report.issues {
                if i.level == convert::Level::Error {
                    return bad(format!("{} at ({}, {}): {}", p.model, p.tx, p.tz, i.text));
                }
            }
            merge(m, &ds, &prefix)?;
            for t in &ds.textures {
                if !all_textures.iter().any(|a| a.name == t.name) {
                    all_textures.push(t.clone());
                }
            }
            // footprint: tiles blocked
            let mut blocked = 0;
            for (bx, bz) in footprint_tiles(lm.footprint, p.tx as i32, p.tz as i32, p.turn) {
                if !p.blocks || bx < 0 || bz < 0 {
                    continue;
                }
                if let Some(tile) = mf.permissions.get_mut(bx as usize, bz as usize) {
                    tile.set_blocked(true);
                    blocked += 1;
                }
            }
            placed.push(json!({"model": p.model, "tile": [p.tx, p.tz], "at": [x, y, z], "polygons": ds.report.polygons,
                               "vertices": ds.report.vertices, "blocked_tiles": blocked}));
        }
        let after = (m.info.polygons as usize, m.info.vertices as usize);
        if after.0 > convert::POLYS_ERROR {
            warnings.push(format!(
                "{}: {} polygons after baking (the plan's limit ~{} a block)",
                inp.display(),
                after.0,
                convert::POLYS_ERROR
            ));
        }
        mf.model = bmd.to_bytes()?;
        std::fs::write(out, mf.to_bytes())?;
        block_reports.push(json!({"in": inp, "polygons": [before.0, after.0], "vertices": [before.1, after.1], "props": placed}));
    }
    // texture sets: the filler first (so ours are last in VRAM), then the palette's, then the
    // models' textures
    let pad = pad_textures(spec.pad_kb);
    let mut extra = Vec::new();
    for (name, w, h, colors, pic, opaque) in &spec.extra_textures {
        let (t, n) = retexture::make(pic, name, *w, *h, *colors, *opaque)?;
        if let Some((sw, sh)) = n.resized_from {
            warnings.push(format!("texture {name}: {sw} × {sh} resampled to {w} × {h}"));
        }
        if n.colors_lost > 0 {
            warnings.push(format!("texture {name}: {} colours lost to quantising", n.colors_lost));
        }
        extra.push(t);
    }
    let mut set_reports = Vec::new();
    for (inp, out) in &spec.texture_sets {
        let mut set = Btx0::parse(&std::fs::read(inp)?)?;
        let before = set.tex0.vram_bytes();
        for t in &pad {
            set.tex0.add(t)?;
        }
        tex0::append(&mut set.tex0, &extra)?;
        tex0::append(&mut set.tex0, &all_textures)?;
        let after = set.tex0.vram_bytes();
        if after.0 > convert::TEX_BYTES_ERROR {
            warnings.push(format!(
                "{}: {} KB of texels (past the {} KB measured safe in game: the overworld sprites go black)",
                inp.display(),
                after.0 / 1024,
                convert::TEX_BYTES_ERROR / 1024
            ));
        }
        let bytes = set.to_bytes()?;
        std::fs::write(out, &bytes)?;
        set_reports.push(json!({"in": inp, "texels": [before.0, after.0], "palettes": [before.1, after.1], "size": bytes.len()}));
    }
    let report = json!({"blocks": block_reports, "texture_sets": set_reports,
                        "textures": all_textures.iter().map(|t| json!({"name": t.name, "width": t.width, "height": t.height, "format": t.format.name()})).collect::<Vec<_>>(),
                        "palette": extra.iter().map(|t| json!({"name": t.name, "width": t.width, "height": t.height, "format": t.format.name()})).collect::<Vec<_>>(),
                        "pad_kb": spec.pad_kb, "warnings": warnings});
    if let Some(p) = &spec.report {
        std::fs::write(p, serde_json::to_string_pretty(&report).unwrap_or_default())?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_is_the_size_asked() {
        let p = pad_textures(97);
        let bytes: usize = p.iter().map(|t| t.texels.len()).sum();
        assert_eq!(bytes, 97 * 1024);
        assert!(p.iter().all(|t| t.texels.len() == t.texel_bytes()));
    }

    #[test]
    fn footprints_centre_and_swap() {
        assert_eq!(footprint_tiles((1, 1), 5, 6, 0.0), vec![(5, 6)]);
        assert_eq!(footprint_tiles((2, 1), 5, 6, 0.0), vec![(5, 6), (6, 6)]);
        assert_eq!(footprint_tiles((3, 1), 5, 6, 90.0), vec![(5, 5), (5, 6), (5, 7)]);
        assert!(footprint_tiles((0, 0), 5, 6, 0.0).is_empty());
    }

    /// The cases Duotone's `area_swarms.footprint_tiles` is held to as well (turns at 45 degrees
    /// included, where rounding half to even would differ).
    #[test]
    fn footprints_match_the_shared_cases() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/footprint_tiles.json");
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for c in doc["cases"].as_array().unwrap() {
            let n = |v: &Value| v.as_i64().unwrap();
            let fp = (n(&c["footprint"][0]) as u32, n(&c["footprint"][1]) as u32);
            let got = footprint_tiles(
                fp,
                n(&c["tile"][0]) as i32,
                n(&c["tile"][1]) as i32,
                c["turn"].as_f64().unwrap() as f32,
            );
            let want: Vec<(i32, i32)> =
                c["tiles"].as_array().unwrap().iter().map(|t| (n(&t[0]) as i32, n(&t[1]) as i32)).collect();
            assert_eq!(got, want, "{c}");
        }
    }

    #[test]
    fn pivots_move_to_the_origin() {
        let mut s = Scene { unit_scale: 1.0, ..Default::default() };
        s.meshes.push(crate::SrcMesh { positions: vec![[8.0, 2.0, 8.0]], ..Default::default() });
        assert_eq!(shift_scene(&s, Some([8.0, 2.0, 8.0])).meshes[0].positions[0], [0.0; 3]);
        assert_eq!(shift_scene(&s, None).meshes[0].positions[0], [8.0, 2.0, 8.0]);
        assert_eq!(pivot_of(&json!({"pivot": [1, 2.5, 3]})), Some([1.0, 2.5, 3.0]));
    }

    #[test]
    fn turning_is_counter_clockwise_from_above() {
        let mut s = Scene { unit_scale: 1.0, ..Default::default() };
        s.meshes.push(crate::SrcMesh { positions: vec![[1.0, 0.0, 0.0]], ..Default::default() });
        // east turned 90° counter-clockwise (seen from above, +z south) = north (−z)
        let p = place_scene(&s, 1.0, 90.0, [0.0; 3]).meshes[0].positions[0];
        assert!((p[0]).abs() < 1e-5 && (p[2] + 1.0).abs() < 1e-5, "{p:?}");
    }
}
