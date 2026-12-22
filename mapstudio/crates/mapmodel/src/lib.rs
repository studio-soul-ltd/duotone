//! Black 2's 3D map models (NSBMD, inside the map files) and textures (NSBTX, `a/0/1/4`), read
//! into triangles and pictures the editor can draw. Owned by the "models" piece
//! (docs/MAP_STUDIO.md, "Models").
//!
//! ```no_run
//! # fn main() -> mapmodel::Result<()> {
//! let rom = ndsfs::Rom::open(&ndsfs::default_rom_path().unwrap())?;
//! let map = &rom.narc("a/0/0/8")?.files[279];          // one Aspertia City map block
//! let nsbmd = mapmodel::mapfile::find_nsbmd(map)?;      // its 3D model
//! let set = &rom.narc("a/0/1/4")?.files[210];           // Aspertia's texture set
//! let (model, textures) = mapmodel::load_map_model(nsbmd, Some(set))?;
//! println!("{} meshes, {} textures", model.meshes.len(), textures.len());
//! # Ok(()) }
//! ```
//!
//! ## Units
//!
//! Positions come out in the game's world units, as fx32 numbers mean them: **1.0 = one fx32
//! unit, a tile is 16 units**, a map block (32 × 32 tiles) is 512 units and its model is centred
//! on (0, 0): tile (tx, tz) covers x = -256 + 16 tx .. -240 + 16 tx and the same for z. +x is
//! east, +z is south (down the screen on the map), +y is up. A model may reach past its block
//! (Aspertia's map 279 spans x -384..384: trees drawn over the neighbouring blocks' edges).
//!
//! ## How a model is read
//!
//! 1. `container` splits the file into sections (`MDL0` models, `TEX0` textures).
//! 2. `mdl0` reads each model: bones, materials, shapes (GPU display lists), render commands.
//! 3. `gpu` runs the render commands and display lists like the DS would, giving [`Mesh`]es.
//! 4. `tex0` decodes textures; [`load_map_model`] matches them to materials by name.
//! 5. [`render`] draws a model into a picture without a GPU (for checking and debugging).

// Rust note: `mod x;` includes the file `x.rs` as a module. `pub mod` makes it usable from
// outside the crate; plain `mod` keeps it private to this crate.
pub mod bca;
mod container;
mod gpu;
pub mod mapfile;
pub mod math;
mod mdl0;
pub mod overworld;
mod read;
pub mod render;
mod tex0;

// Rust note: `pub use` makes an item of a private module part of this crate's public face.
pub use tex0::decode_texels;

use std::fmt;

/// Everything that can go wrong reading a model or its textures.
#[derive(Debug)]
pub enum Error {
    /// The bytes aren't laid out as expected (the text says what and where).
    Format(String),
    /// Reading the ROM failed.
    Rom(ndsfs::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Format(s) => write!(f, "model data: {s}"),
            Error::Rom(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<ndsfs::Error> for Error {
    fn from(e: ndsfs::Error) -> Self {
        Error::Rom(e)
    }
}

/// A `T`, or one of our [`Error`]s.
pub type Result<T> = std::result::Result<T, Error>;

/// Which faces of a material's triangles are *not* drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Cull {
    /// Both sides are drawn.
    None,
    /// Back faces are hidden (the usual case).
    #[default]
    Back,
    /// Front faces are hidden.
    Front,
    /// Nothing is drawn.
    Both,
}

/// Triangles drawn with one material: one shape of the model, already moved into place.
///
/// Every vertex has a position, a normal, a texture coordinate and a colour (the four `Vec`s are
/// equally long); every three `indices` make a triangle, counter-clockwise = front.
///
/// Rust note: `Default` gives every field its "empty" value (empty Vecs, 0), so
/// `Mesh { material: 3, ..Default::default() }` makes an empty mesh for material 3.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    /// World positions (see "Units" above).
    pub positions: Vec<[f32; 3]>,
    /// Unit normals: from the model's `NORMAL` commands, or, when the shape has none (most map
    /// shapes light by vertex colour instead), each triangle's own facing.
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates, 0..1 across the texture (values outside repeat or clamp, see the
    /// material). (0, 0) is the **top-left** texel, v grows downward, as the DS has it.
    pub uvs: Vec<[f32; 2]>,
    /// RGBA 0..1: the vertex colour (`COLOR` commands, else the material's diffuse colour when
    /// it says so, else white), alpha = the material's alpha.
    pub colors: Vec<[f32; 4]>,
    /// Three per triangle, into the vertex lists.
    pub indices: Vec<u32>,
    /// Index into [`Model::materials`].
    pub material: usize,
    /// Which shape of the model (its number in the shapes block) this mesh was drawn from, so
    /// editors can point at "a piece" of the model.
    pub shape: usize,
}

/// How a mesh is drawn: texture, transparency, which faces show. Read from the model's
/// materials block (layout in `mdl0.rs`).
#[derive(Clone, Debug, Default)]
pub struct Material {
    /// The material's name (16 bytes in the file).
    pub name: String,
    /// The texture it uses, by name (matched in the model's own TEX0 or the map's texture set).
    pub texture_name: Option<String>,
    /// The palette it uses, by name.
    pub palette_name: Option<String>,
    /// Index into the textures [`load_map_model`] returns; `None` until resolved, or when the
    /// material has no texture or its texture wasn't found.
    pub texture: Option<usize>,
    /// 0..1, from the polygon attribute's 5-bit alpha (31 = opaque).
    pub alpha: f32,
    /// The DS draws alpha-0 polygons as outlines only.
    pub wireframe: bool,
    /// Diffuse colour (RGB 0..1).
    pub diffuse: [f32; 3],
    /// The diffuse colour is also the starting vertex colour.
    pub diffuse_is_vertex_color: bool,
    /// Ambient colour.
    pub ambient: [f32; 3],
    /// Specular colour.
    pub specular: [f32; 3],
    /// Emission colour.
    pub emission: [f32; 3],
    /// Which of the DS's 4 lights light it (bits 0–3); 0 = vertex colours only.
    pub lights: u8,
    /// Polygon mode: 0 modulate (texture × colour), 1 decal, 2 toon / highlight, 3 shadow.
    pub polygon_mode: u8,
    /// The texture repeats across (s) / down (t); else its edge texels stretch on.
    pub repeat_s: bool,
    /// See `repeat_s`.
    pub repeat_t: bool,
    /// Every other repeat is mirrored across (s) / down (t).
    pub flip_s: bool,
    /// See `flip_s`.
    pub flip_t: bool,
    /// The texture size the model's texture coordinates were made for (width, height).
    pub texture_size: [u32; 2],
    /// Texture matrix scale (already applied to [`Mesh::uvs`]).
    pub uv_scale: [f32; 2],
    /// Texture matrix translation in texels (already applied to [`Mesh::uvs`]).
    pub uv_offset: [f32; 2],
    /// The material has a texture matrix rotation, which isn't applied.
    pub texture_matrix_unsupported: bool,
    /// Which faces are hidden.
    pub cull: Cull,
}

/// A decoded picture: `width × height` pixels, 4 bytes each (R, G, B, A), rows top to bottom.
#[derive(Clone, Debug)]
pub struct Texture {
    /// The texture's name in its TEX0.
    pub name: String,
    /// The palette it was decoded with (`None` for direct-colour textures, or until known).
    pub palette_name: Option<String>,
    /// Width in pixels (8 to 1024).
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The DS format it was stored in (1–7, see `tex0.rs`).
    pub format: u8,
    /// The pixels.
    pub rgba: Vec<u8>,
}

/// One model: its meshes and materials.
#[derive(Clone, Debug, Default)]
pub struct Model {
    /// The model's name in the MDL0.
    pub name: String,
    /// Every shape drawn, in drawing order.
    pub meshes: Vec<Mesh>,
    /// The materials meshes point at.
    pub materials: Vec<Material>,
    /// Bone names (map models have one or a few).
    pub bones: Vec<String>,
    /// The model's up scale (positions are stored as fx16, at most ±8, and scaled by this).
    pub up_scale: f32,
}

impl Model {
    /// The smallest box holding every vertex: (min, max). Zeros for an empty model.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in self.meshes.iter().flat_map(|m| m.positions.iter()) {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        if lo[0] > hi[0] {
            return ([0.0; 3], [0.0; 3]);
        }
        (lo, hi)
    }

    /// The number of triangles in all meshes.
    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|m| m.indices.len() / 3).sum()
    }
}

/// Reads every model in an NSBMD (`BMD0` file): geometry and materials. Textures aren't
/// matched to materials here ([`Material::texture`] stays `None`): use [`load_map_model`].
pub fn parse_nsbmd(bytes: &[u8]) -> Result<Vec<Model>> {
    parse_nsbmd_posed(bytes, None)
}

/// A pose: the bones' matrices from their rest matrices (an animation's frame:
/// [`bca::BoneAnimation::pose`]).
pub type Pose<'a> = &'a dyn Fn(&[math::Mat4]) -> Vec<math::Mat4>;

/// [`parse_nsbmd`] with the bones in `pose` (`None` = at rest).
fn parse_nsbmd_posed(bytes: &[u8], pose: Option<Pose<'_>>) -> Result<Vec<Model>> {
    let (st, sections) = container::sections(bytes)?;
    if &st != b"BMD0" {
        return Err(Error::Format(format!("expected BMD0, found {}", container::show(st))));
    }
    let mut models = Vec::new();
    for sec in sections.iter().filter(|s| &s.stamp == b"MDL0") {
        for mut raw in mdl0::read_mdl0(sec.bytes)? {
            if let Some(pose) = pose {
                raw.bones = pose(&raw.bones);
            }
            let meshes = gpu::build_meshes(&raw)?;
            models.push(Model {
                name: raw.name.clone(),
                meshes,
                materials: raw.materials.clone(),
                bones: raw.bone_names.clone(),
                up_scale: raw.up_scale as f32,
            });
        }
    }
    Ok(models)
}

/// The TEX0 section of `bytes`: an NSBTX (`BTX0`), an NSBMD with its own textures, or a bare
/// `TEX0` section. `Ok(None)` for a container without one.
fn find_tex0(bytes: &[u8]) -> Result<Option<&[u8]>> {
    if bytes.get(0..4) == Some(b"TEX0") {
        return Ok(Some(bytes));
    }
    let (_, sections) = container::sections(bytes)?;
    Ok(sections.into_iter().find(|s| &s.stamp == b"TEX0").map(|s| s.bytes))
}

/// Decodes every texture of an NSBTX (or an NSBMD's own TEX0, or a bare TEX0 section).
///
/// A texture's palette isn't stored with it (materials name both), so each is decoded with its
/// best-guess palette: `<texture>_pl`, else one of the same name, else the only one, else the one
/// at the same index. Textures that can't be decoded are left out.
pub fn parse_textures(nsbtx_or_tex0: &[u8]) -> Result<Vec<Texture>> {
    // Rust note: `let ... else` binds the value when the pattern matches and otherwise runs the
    // `else` block, which must leave the function (here: return an empty list).
    let Some(sec) = find_tex0(nsbtx_or_tex0)? else {
        return Ok(Vec::new());
    };
    let set = tex0::read_tex0(sec)?;
    let mut out = Vec::new();
    for (i, t) in set.textures.iter().enumerate() {
        let pal = set.guess_palette(i);
        if let Ok(mut tex) = tex0::decode(t, pal) {
            tex.palette_name = pal.map(|p| p.name.clone());
            out.push(tex);
        }
    }
    Ok(out)
}

/// What [`load_map_model_report`] found for each texture a material names.
#[derive(Clone, Debug, Default)]
pub struct Resolution {
    /// Materials whose texture was found and decoded.
    pub resolved: Vec<String>,
    /// (material, texture name, why) for those that weren't.
    pub missing: Vec<(String, String, String)>,
}

/// Reads a map's model (the first model of `nsbmd`) and decodes the textures its materials use,
/// looking first in the NSBMD's own TEX0 and then in `texture_set` (the map's NSBTX from
/// `a/0/1/4`). Each material's [`Material::texture`] then points into the returned list (one
/// entry per texture + palette pair used).
pub fn load_map_model(nsbmd: &[u8], texture_set: Option<&[u8]>) -> Result<(Model, Vec<Texture>)> {
    let (model, textures, _) = load_map_model_report(nsbmd, texture_set)?;
    Ok((model, textures))
}

/// [`load_map_model`] with the bones in `pose` (a door opening: [`bca`]).
pub fn load_map_model_posed(
    nsbmd: &[u8],
    texture_set: Option<&[u8]>,
    pose: Pose<'_>,
) -> Result<(Model, Vec<Texture>)> {
    let (model, textures, _) = load_report(nsbmd, texture_set, Some(pose))?;
    Ok((model, textures))
}

/// [`load_map_model`], also saying which materials' textures were found.
pub fn load_map_model_report(
    nsbmd: &[u8],
    texture_set: Option<&[u8]>,
) -> Result<(Model, Vec<Texture>, Resolution)> {
    load_report(nsbmd, texture_set, None)
}

/// [`load_map_model_report`], posed.
fn load_report(
    nsbmd: &[u8],
    texture_set: Option<&[u8]>,
    pose: Option<Pose<'_>>,
) -> Result<(Model, Vec<Texture>, Resolution)> {
    let mut model = parse_nsbmd_posed(nsbmd, pose)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::Format("the NSBMD holds no model".into()))?;
    // Rust note: `Option<Result<..>>::transpose` swaps the two, so `?` can act on the Result.
    let own = find_tex0(nsbmd)?.map(tex0::read_tex0).transpose()?;
    let shared = match texture_set {
        Some(b) => find_tex0(b)?.map(tex0::read_tex0).transpose()?,
        None => None,
    };
    let sets: Vec<&tex0::TexSet> = own.iter().chain(shared.iter()).collect();

    let mut textures: Vec<Texture> = Vec::new();
    let mut report = Resolution::default();
    for mat in &mut model.materials {
        let Some(tname) = mat.texture_name.clone() else { continue };
        let pname = mat.palette_name.clone();
        // Already decoded for another material?
        if let Some(i) = textures.iter().position(|t| t.name == tname && t.palette_name == pname) {
            mat.texture = Some(i);
            report.resolved.push(mat.name.clone());
            continue;
        }
        let mut why = "not in the model's TEX0 or the texture set".to_string();
        for set in &sets {
            let Some(raw) = set.texture(&tname) else { continue };
            // The palette is looked for in the same set first, then in the other.
            let pal = pname
                .as_deref()
                .and_then(|p| set.palette(p))
                .or_else(|| sets.iter().find_map(|s| pname.as_deref().and_then(|p| s.palette(p))));
            match tex0::decode(raw, pal) {
                Ok(mut tex) => {
                    tex.palette_name = pname.clone().filter(|_| pal.is_some());
                    textures.push(tex);
                    mat.texture = Some(textures.len() - 1);
                    why.clear();
                }
                Err(e) => why = e.to_string(),
            }
            break;
        }
        if why.is_empty() {
            report.resolved.push(mat.name.clone());
        } else {
            report.missing.push((mat.name.clone(), tname, why));
        }
    }
    Ok((model, textures, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The user's ROM, or `None` (the test then skips: CI has no ROM).
    fn rom() -> Option<ndsfs::Rom> {
        let path = ndsfs::default_rom_path()?;
        Some(ndsfs::Rom::open(&path).expect("open ROM"))
    }

    #[test]
    fn aspertia_loads_with_textures() {
        let Some(rom) = rom() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let maps = rom.narc("a/0/0/8").unwrap();
        let sets = rom.narc("a/0/1/4").unwrap();
        // Aspertia City (zone 427): map files 279 / 280, texture set 210 (zone header field 1).
        for id in [279usize, 280] {
            let nsbmd = mapfile::find_nsbmd(&maps.files[id]).unwrap();
            let (model, textures, report) = load_map_model_report(nsbmd, Some(&sets.files[210])).unwrap();
            assert!(model.triangle_count() > 100, "map {id}: {} triangles", model.triangle_count());
            assert!(!textures.is_empty());
            assert!(report.missing.is_empty(), "map {id}: missing {:?}", report.missing);
            // A block is 512 units across, centred on 0; the model reaches up to 8 tiles past
            // it (scenery seen over the edge). apicula gives the same bounds for map 279.
            let (lo, hi) = model.bounds();
            assert!(lo[0] >= -512.0 && hi[0] <= 512.0 && lo[2] >= -512.0 && hi[2] <= 512.0, "{lo:?} {hi:?}");
            assert!(lo[0] < -200.0 && hi[0] > 200.0, "{lo:?} {hi:?}");
            for t in &textures {
                assert_eq!(t.rgba.len(), (t.width * t.height * 4) as usize);
            }
        }
    }

    #[test]
    fn every_texture_set_parses() {
        let Some(rom) = rom() else { return };
        let sets = rom.narc("a/0/1/4").unwrap();
        for (i, set) in sets.files.iter().enumerate() {
            parse_textures(set).unwrap_or_else(|e| panic!("texture set {i}: {e}"));
        }
    }
}
