//! **nsbmdw**: reading Black 2's map models (NSBMD, "BMD0") into parts and writing them back,
//! byte for byte, so edited or generated geometry can go into the game.
//!
//! Research spike for Duotone Map Studio (notes in docs/MAP_STUDIO.md, "Writing models back").
//! Reading order:
//!
//! 1. `bytes`  : little-endian helpers.
//! 2. `dict`   : Nitro dictionaries (name tables with a Patricia lookup tree; the game finds
//!    textures by name through them).
//! 3. `model`  : the NSBMD container, MDL0 and one model's blocks.
//! 4. `gpu`    : GPU display lists (vertices, polygons): decoding, re-encoding, moving vertices.
//! 5. `build`  : making new shapes / models (a flat grid of textured quads).
//! 6. `mapfile`: finding the model in a map file (temporary; `mapfmt` owns map files).
//! 7. `tex0w`  : texture sets (TEX0 / NSBTX) read and written byte for byte, our textures appended.
//!
//! Never write a ROM or anything made from one into git; test output goes to `build/`.

pub mod build;
pub mod bytes;
pub mod dict;
pub mod gpu;
pub mod mapfile;
pub mod model;
pub mod tex0w;

use std::fmt;

/// What can go wrong.
#[derive(Debug)]
pub enum Error {
    /// The bytes aren't laid out as we expect (the text says how).
    Format(String),
    /// Reading the ROM failed.
    Rom(ndsfs::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Format(s) => write!(f, "{s}"),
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

/// Rust note: our own `Result` with `Error` filled in.
pub type Result<T> = std::result::Result<T, Error>;
