//! Nitro containers: the outer wrapper of every NSBMD / NSBTX / NSBCA... file.
//!
//! A container starts with a 16-byte header, then a list of section offsets:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0 | 4 | stamp: `BMD0` (model), `BTX0` (textures), `BCA0` (bone animation), ... |
//! | 4 | u16 | byte-order mark, always 0xFEFF |
//! | 6 | u16 | version (BMD0 2, BTX0 1 in Black 2) |
//! | 8 | u32 | the whole file's size |
//! | 12 | u16 | header size, always 16 |
//! | 14 | u16 | number of sections |
//! | 16 | u32 × n | each section's offset from the file's start |
//!
//! Each section starts with its own 4-byte stamp (`MDL0` models, `TEX0` textures and palettes)
//! and a u32 size. Offsets inside a section count from the section's start, so we hand each
//! section out as its own slice.

use crate::read::{slice, u16_at, u32_at};
use crate::{Error, Result};

/// One section of a container: its stamp and its bytes (from its stamp to its end).
pub(crate) struct Section<'a> {
    /// `*b"MDL0"`, `*b"TEX0"`, ...
    pub stamp: [u8; 4],
    /// The section's bytes; offset 0 is its stamp.
    pub bytes: &'a [u8],
}

/// The 4-byte stamp at the start of `b`, if it has 4 bytes.
pub(crate) fn stamp(b: &[u8]) -> Option<[u8; 4]> {
    // Rust note: `try_into` turns a slice into a fixed-size array, failing if the length differs;
    // `.ok()` turns that failure into `None`.
    b.get(0..4)?.try_into().ok()
}

/// The sections of the Nitro container `b`, with the container's own stamp.
pub(crate) fn sections(b: &[u8]) -> Result<([u8; 4], Vec<Section<'_>>)> {
    let st = stamp(b).ok_or_else(|| Error::Format("file shorter than 4 bytes".into()))?;
    if u16_at(b, 4)? != 0xFEFF {
        return Err(Error::Format(format!(
            "{} isn't a Nitro container (no 0xFEFF byte-order mark)",
            show(st)
        )));
    }
    if u16_at(b, 12)? != 16 {
        return Err(Error::Format("Nitro header size isn't 16".into()));
    }
    let n = u16_at(b, 14)? as usize;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let off = u32_at(b, 16 + 4 * i)? as usize;
        let size = u32_at(b, off + 4)? as usize;
        let bytes = slice(b, off, size, "Nitro section")?;
        out.push(Section { stamp: stamp(bytes).unwrap_or([0; 4]), bytes });
    }
    Ok((st, out))
}

/// A stamp as text, for messages ("BMD0").
pub(crate) fn show(st: [u8; 4]) -> String {
    String::from_utf8_lossy(&st).into_owned()
}
