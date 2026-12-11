//! Finding the 3D model inside a map file, and guessing a map's texture set.
//!
//! **Temporary**: the `mapfmt` crate (being written alongside) reads map files, zone headers and
//! matrices properly. Until it lands, these small helpers do just enough for this crate's tools
//! and tests; switch them over to `mapfmt` then.

use crate::read::{u16_at, u32_at};
use crate::{Error, Result};

/// The NSBMD inside a map file (`a/0/0/8`): found by its `BMD0` stamp, cut to the length its own
/// header gives (u32 at +8). In Black 2 the map container starts with a 2-letter tag, a u16
/// section count and u32 section offsets; the NSBMD is the first section (at 0x14 for a
/// 3-section file) — but we only rely on the stamp.
pub fn find_nsbmd(map: &[u8]) -> Result<&[u8]> {
    let at = map
        .windows(4)
        .position(|w| w == b"BMD0")
        .ok_or_else(|| Error::Format("no BMD0 in the map file".into()))?;
    let size = u32_at(map, at + 8)? as usize;
    map.get(at..at + size).ok_or_else(|| Error::Format("the map file's BMD0 is cut short".into()))
}

/// The texture sets (`a/0/1/4` entries, zone header field [1]) that map file `map_id` may be
/// drawn with, most likely first: the set of the zone its matrix block names, then the sets of
/// every zone whose matrix uses it. (The world map's matrix is shared by many zones with
/// different sets, so the first isn't always right: [`best_texture_set`] tries them.)
///
/// Zone headers: `a/0/1/2` entry 0, 48 bytes (24 u16) a zone, field [2] = matrix (`a/0/0/9`). A
/// matrix: u32 flag (1 = a zone per block follows the map ids), u16 width, u16 height, u32 map
/// file per block, then (flag 1) u32 zone per block.
pub fn texture_set_candidates(rom: &ndsfs::Rom, map_id: u32) -> Result<Vec<u16>> {
    let zones = rom.narc("a/0/1/2")?.files.swap_remove(0);
    let matrices = rom.narc("a/0/0/9")?;
    let n_zones = zones.len() / 48;
    let field = |zone: usize, f: usize| u16_at(&zones, zone * 48 + 2 * f);
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for zone in 0..n_zones {
        let Some(mx) = matrices.files.get(field(zone, 2)? as usize) else { continue };
        let flag = u32_at(mx, 0)?;
        let (w, h) = (u16_at(mx, 4)? as usize, u16_at(mx, 6)? as usize);
        for b in 0..w * h {
            if u32_at(mx, 8 + 4 * b)? != map_id {
                continue;
            }
            if flag == 1 {
                let z = u32_at(mx, 8 + 4 * (w * h + b))? as usize;
                if z < n_zones {
                    first.push(field(z, 1)?);
                }
            }
            rest.push(field(zone, 1)?);
        }
    }
    first.extend(rest);
    let mut seen = Vec::new();
    // Rust note: `retain` keeps the items the closure says yes to (here: the first of each).
    first.retain(|t| {
        let new = !seen.contains(t);
        seen.push(*t);
        new
    });
    Ok(first)
}

/// The candidate texture set under which the most of the map's materials find their textures
/// (the first such when tied), with the number still missing. `None` if no zone uses the map.
pub fn best_texture_set(rom: &ndsfs::Rom, map_id: u32, nsbmd: &[u8]) -> Result<Option<(u16, usize)>> {
    let sets = rom.narc("a/0/1/4")?;
    let mut best: Option<(u16, usize)> = None;
    for t in texture_set_candidates(rom, map_id)? {
        let Some(set) = sets.files.get(t as usize) else { continue };
        let missing = crate::load_map_model_report(nsbmd, Some(set))?.2.missing.len();
        if best.is_none_or(|(_, m)| missing < m) {
            best = Some((t, missing));
        }
        if missing == 0 {
            break;
        }
    }
    Ok(best)
}
