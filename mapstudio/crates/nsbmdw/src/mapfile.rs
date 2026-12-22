//! Finding the model inside a Black 2 map file (`a/0/0/8`). **Temporary helper**: the formats
//! piece (`mapfmt`) owns map files; this is only what the model spike needs.
//!
//! A map file starts with a 2-letter kind ("WB" 961 files, "GC" 60, "NG" 36, "RD" 8), a u16
//! section count `n`, then `n + 1` u32 offsets from the file's start: section *i* runs from
//! offset *i* to offset *i + 1*, and the last offset is the file's size. Section 0 is always
//! the model (an NSBMD with only MDL0, sized exactly to the next offset: checked over all 1,065
//! files); the others are the tile data (collision, behaviours) and more.

use crate::bytes::{put_u16, put_u32, slice, u16_at, u32_at};
use crate::{Error, Result};

/// A map file cut into its sections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapFile {
    /// The 2-byte kind ("WB", "GC", "NG", "RD").
    pub kind: [u8; 2],
    /// The sections; `sections[0]` is the model (NSBMD).
    pub sections: Vec<Vec<u8>>,
}

impl MapFile {
    /// Cuts a map file into its sections.
    pub fn parse(b: &[u8]) -> Result<MapFile> {
        let kind = [*b.first().unwrap_or(&0), *b.get(1).unwrap_or(&0)];
        let n = u16_at(b, 2)? as usize;
        let offs: Vec<usize> =
            (0..=n).map(|i| u32_at(b, 4 + 4 * i).map(|v| v as usize)).collect::<Result<_>>()?;
        if offs[0] != 4 + 4 * (n + 1) || offs[n] != b.len() {
            return Err(Error::Format("map file: section table doesn't match the file".into()));
        }
        let mut sections = Vec::new();
        for w in offs.windows(2) {
            if w[1] < w[0] {
                return Err(Error::Format("map file: sections out of order".into()));
            }
            sections.push(slice(b, w[0], w[1] - w[0])?.to_vec());
        }
        if sections[0].get(0..4) != Some(b"BMD0") {
            return Err(Error::Format("map file: section 0 isn't a model".into()));
        }
        Ok(MapFile { kind, sections })
    }

    /// Puts the file back together (the same bytes when nothing changed).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&self.kind);
        put_u16(&mut out, self.sections.len() as u16);
        let mut at = 4 + 4 * (self.sections.len() + 1);
        put_u32(&mut out, at as u32);
        for s in &self.sections {
            at += s.len();
            put_u32(&mut out, at as u32);
        }
        for s in &self.sections {
            out.extend_from_slice(s);
        }
        out
    }
}
