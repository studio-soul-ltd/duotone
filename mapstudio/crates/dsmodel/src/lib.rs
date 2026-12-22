//! **dsmodel**: models made in Blockbench, Blender or anything that exports glTF / OBJ, turned
//! into models the DS can draw (Map Studio, docs/MAP_EDITOR_PLAN.md §2c, Phase 4a).
//!
//! read → check → convert → preview:
//!
//! 1. Readers make a [`Scene`] (plain floats, any texture size, polygons of 3 or 4 corners):
//!    [`gltf`] (`.gltf` / `.glb`), [`obj`] (`.obj` + `.mtl`), [`bbmodel`] (Blockbench).
//! 2. [`texture`] turns each picture into a DS texture: power-of-two size, a format chosen from
//!    its colours and alpha (2 / 4 / 8 bpp palettes, A3I5, A5I3, direct), a deterministic
//!    median-cut palette, colour 0 see-through for alpha holes.
//! 3. [`convert`] makes the DS geometry: fx16 positions with a model scale, 10-bit normals or
//!    vertex colours baked from a fixed light, texel coordinates, triangle strips where
//!    triangles share edges, quads kept as quads; plus a [`convert::Report`] of budgets and
//!    warnings.
//! 4. [`nsbmd`] writes it as an NSBMD (an MDL0 written with `nsbmdw`, plus our own TEX0 from
//!    [`tex0`]); [`preview`] draws the source and the converted model side by side with
//!    `mapmodel`'s software renderer.
//! 5. [`bake`] puts placed models into a zone's block models and its texture sets (Phase 4b,
//!    run by the build step `src/events/zz_models.py`).
//!
//! Units: the game's world units, a tile = 16. A Blockbench pixel is one unit (16 px = a tile,
//! as Blockbench's own block); glTF / OBJ metres are 16 units (1 m = a tile) unless a scale is
//! given. +y is up, −z north, +x east, as in both the game and Blockbench.
//!
//! Only our own art goes in. [`bake`] alone reads game files (the block models and texture
//! sets the build step hands it, under build/) and writes them back with our models added.

pub mod b64;
pub mod bake;
pub mod bbmodel;
pub mod convert;
pub mod gltf;
pub mod math;
pub mod nsbmd;
pub mod obj;
pub mod pngread;
pub mod preview;
pub mod quantize;
pub mod retexture;
pub mod rig;
pub mod tex0;
pub mod texture;

use std::fmt;
use std::path::Path;

/// What can go wrong.
#[derive(Debug)]
pub enum Error {
    /// The file isn't what it says or uses something we can't read (the text says what).
    Format(String),
    /// Reading a file failed.
    Io(std::io::Error),
    /// Writing the NSBMD failed (`nsbmdw`).
    Write(nsbmdw::Error),
    /// Reading our NSBMD back failed (`mapmodel`).
    Read(mapmodel::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Format(s) => write!(f, "{s}"),
            Error::Io(e) => write!(f, "{e}"),
            Error::Write(e) => write!(f, "writing the NSBMD: {e}"),
            Error::Read(e) => write!(f, "reading the NSBMD back: {e}"),
        }
    }
}

impl std::error::Error for Error {}

// Rust note: `From` lets `?` turn these error types into ours by itself.
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
impl From<nsbmdw::Error> for Error {
    fn from(e: nsbmdw::Error) -> Self {
        Error::Write(e)
    }
}
impl From<mapmodel::Error> for Error {
    fn from(e: mapmodel::Error) -> Self {
        Error::Read(e)
    }
}

/// Our `Result`.
pub type Result<T> = std::result::Result<T, Error>;

/// Shorthand for a format error.
pub(crate) fn bad<T>(what: impl Into<String>) -> Result<T> {
    Err(Error::Format(what.into()))
}

/// How a texture continues past its edge, per axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Wrap {
    /// Starts again.
    #[default]
    Repeat,
    /// Every other copy mirrored.
    Mirror,
    /// The edge texel stretches on.
    Clamp,
}

/// A picture as read from the source: any size, RGBA8, rows top to bottom.
#[derive(Clone, Debug)]
pub struct SrcTexture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A material as the source has it.
#[derive(Clone, Debug)]
pub struct SrcMaterial {
    pub name: String,
    /// Index into [`Scene::textures`].
    pub texture: Option<usize>,
    /// Base colour (RGBA 0..1), multiplied with the texture.
    pub color: [f32; 4],
    /// Both sides drawn.
    pub double_sided: bool,
    /// The source asks for blending (glTF `BLEND`, OBJ `d` < 1): the DS can only fade a whole
    /// polygon, so the material's alpha is used.
    pub blend: bool,
    /// Across (s) and down (t).
    pub wrap: [Wrap; 2],
}

impl SrcMaterial {
    /// A plain white material.
    pub fn new(name: &str) -> SrcMaterial {
        SrcMaterial {
            name: name.into(),
            texture: None,
            color: [1.0; 4],
            double_sided: false,
            blend: false,
            wrap: [Wrap::Repeat; 2],
        }
    }
}

/// Polygons with one material. Every corner list (`normals`, `uvs`, `colors`) is either empty
/// or as long as `positions`.
#[derive(Clone, Debug, Default)]
pub struct SrcMesh {
    /// Index into [`Scene::materials`].
    pub material: usize,
    /// Source units (see [`Scene::unit_scale`]).
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// 0..1 across the texture, (0, 0) = top-left (readers flip OBJ's bottom-up v).
    pub uvs: Vec<[f32; 2]>,
    /// Vertex colours, RGBA 0..1.
    pub colors: Vec<[f32; 4]>,
    /// 3 or 4 indices each, counter-clockwise seen from the front.
    pub polys: Vec<Vec<u32>>,
    /// The bone it hangs from (an index into [`Scene::rig`]'s bones; 0 when there is no rig).
    pub bone: usize,
}

/// A whole model as read.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub meshes: Vec<SrcMesh>,
    pub materials: Vec<SrcMaterial>,
    pub textures: Vec<SrcTexture>,
    /// World units per source unit by default (Blockbench 1, glTF / OBJ 16).
    pub unit_scale: f32,
    /// Things in the file we don't carry over (skinning, animations …), for the report.
    pub unsupported: Vec<String>,
    /// Its bones and animations, when read with them (the readers' `parse_rigged`: the Pocket
    /// island's machines). `None`: a still model (what the DS import reads).
    pub rig: Option<rig::Rig>,
}

impl Scene {
    /// Notes an unsupported feature once.
    pub(crate) fn note(&mut self, what: impl Into<String>) {
        let w = what.into();
        if !self.unsupported.contains(&w) {
            self.unsupported.push(w);
        }
    }

    /// The number of source polygons.
    pub fn polygon_count(&self) -> usize {
        self.meshes.iter().map(|m| m.polys.len()).sum()
    }
}

/// Reads a model by its file extension: `.gltf`, `.glb`, `.obj`, `.bbmodel`.
pub fn load(path: &Path) -> Result<Scene> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    // Rust note: matching on `&str` needs `.as_str()` to turn the owned `String` into one.
    match ext.as_str() {
        "gltf" | "glb" => gltf::load(path),
        "obj" => obj::load(path),
        "bbmodel" => bbmodel::load(path),
        _ => bad(format!("{}: unknown model type (want .gltf, .glb, .obj or .bbmodel)", path.display())),
    }
}

/// Reads a model with its bones and animations from memory: a Blockbench project or glTF
/// (`.gltf` text or `.glb`), told apart by its bytes (a GLB's magic, else the JSON's `elements`
/// for Blockbench). Only embedded pictures and buffers are read (nothing beside it on disk).
pub fn parse_rigged(bytes: &[u8]) -> Result<Scene> {
    if bytes.get(0..4) == Some(b"glTF") {
        return gltf::parse_rigged(bytes, None);
    }
    let doc: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| Error::Format(format!("model JSON: {e}")))?;
    if doc.get("elements").is_some() {
        bbmodel::parse_rigged(bytes, None)
    } else {
        gltf::parse_rigged(bytes, None)
    }
}
