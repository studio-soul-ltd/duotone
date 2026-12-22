//! Zone headers: NARC `a/0/1/2`, file 0 = one 48-byte header per zone (615 zones in Black 2).
//!
//! A header is 24 little-endian u16 fields that name the files the zone uses. What each field
//! holds was found from the project's Python tools (tools/events/story.py, geo.py,
//! tools/data/encounters.py, src/events/dev_room.py, tools/kyurem_model.py) and checked over the
//! whole table with `mapfmt-dump zone` (value ranges in docs/MAP_STUDIO.md):
//!
//! | Field | Byte | Meaning |
//! |---|---|---|
//! | 0 | 0x00 | unknown (0x1810 in 417 zones; low byte maybe a map type) |
//! | 1 | 0x02 | map texture set (`a/0/1/4`, NSBTX) |
//! | 2 | 0x04 | map matrix (`a/0/0/9`) |
//! | 3 | 0x06 | script file (`a/0/5/6`) |
//! | 4 | 0x08 | "on entering" script file (`a/0/5/6`, always field 3 + 1) |
//! | 5 | 0x0A | story text file (`a/0/0/3`) |
//! | 6–9 | 0x0C | music in spring, summer, autumn, winter (sound sequence ids 1001–1264 = `SEQ_BGM_*`) |
//! | 10 | 0x14 | low 13 bits: wild encounter file (`a/1/2/7`), 0x1FFF = none; top 3 bits unknown |
//! | 11 | 0x16 | events file (`a/1/2/6`) |
//! | 12 | 0x18 | parent zone (the town a building belongs to; 0 = none) |
//! | 13 | 0x1A | low byte: place name (system text 109); high byte unknown (name banner style?) |
//! | 14 | 0x1C | bits 0–5 weather, 6–8 actor projection (CTRMap's name; 0 or 1), 9–15 camera setup (`a/0/5/9`, [`crate::camera`]; 3 = the Pokémon Centers') |
//! | 15 | 0x1E | bits 5–9 the battle background's field type; the rest unknown |
//! | 16 | 0x20 | camera limits (`a/1/0/9`, [`crate::camera`]), 0xFFFF = none; the matrix's own number in 510 zones (each matrix has its own limits file): never another file's (card 1za3bxu5) |
//! | 17–23 | 0x22 | unknown; 19, 21, 23 are always 0 |

use crate::{bytes, Error, Result};

/// The size of one zone header in bytes.
pub const ZONE_HEADER_SIZE: usize = 48;

/// One zone's header: the 48 bytes as they are, with named getters and setters.
///
/// Keeping the raw bytes (instead of 24 named fields) means nothing can be lost, and a field we
/// learn the meaning of later is just a new getter.
///
/// Rust note: `#[derive(...)]` asks the compiler to write some standard code for us: `Clone`
/// (`.clone()` copies it), `Debug` (`{:?}` prints it), `PartialEq` / `Eq` (`==` compares it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneHeader {
    /// The 48 bytes.
    pub raw: [u8; ZONE_HEADER_SIZE],
}

impl ZoneHeader {
    /// u16 field `i` (0–23).
    pub fn field(&self, i: usize) -> u16 {
        bytes::u16_at(&self.raw, 2 * i)
    }

    /// Sets u16 field `i` (0–23).
    pub fn set_field(&mut self, i: usize, v: u16) {
        // Rust note: `[a..b]` on an array gives a *slice* (a view of part of it); `copy_from_slice`
        // overwrites it, and panics if the lengths differ (they can't here: both are 2).
        self.raw[2 * i..2 * i + 2].copy_from_slice(&v.to_le_bytes());
    }

    /// Field 1: the map texture set (`a/0/1/4`).
    pub fn texture_set(&self) -> u16 {
        self.field(1)
    }

    /// Field 2: the map matrix (`a/0/0/9`).
    pub fn matrix(&self) -> u16 {
        self.field(2)
    }

    /// Field 3: the zone's script file (`a/0/5/6`).
    pub fn scripts(&self) -> u16 {
        self.field(3)
    }

    /// Field 4: the "on entering" script file (`a/0/5/6`).
    pub fn on_enter(&self) -> u16 {
        self.field(4)
    }

    /// Field 5: the zone's story text file (`a/0/0/3`).
    pub fn text(&self) -> u16 {
        self.field(5)
    }

    /// Fields 6–9: the music for `season` 0 spring, 1 summer, 2 autumn, 3 winter.
    pub fn music(&self, season: usize) -> u16 {
        self.field(6 + season.min(3))
    }

    /// Field 10 & 0x1FFF: the wild encounter file (`a/1/2/7`), `None` for 0x1FFF (no wild Pokémon).
    ///
    /// Rust note: `Option<T>` is either `Some(value)` or `None`: Rust's way of saying "maybe
    /// nothing" without a magic number.
    pub fn encounters(&self) -> Option<u16> {
        let v = self.field(10) & 0x1FFF;
        if v == 0x1FFF {
            None
        } else {
            Some(v)
        }
    }

    /// Sets the encounter file (keeping field 10's top 3 bits); `None` = no wild Pokémon.
    pub fn set_encounters(&mut self, file: Option<u16>) {
        let v = file.unwrap_or(0x1FFF) & 0x1FFF;
        self.set_field(10, (self.field(10) & !0x1FFF) | v);
    }

    /// Field 11: the events file (`a/1/2/6`).
    pub fn events(&self) -> u16 {
        self.field(11)
    }

    /// Field 12: the parent zone (0 = none).
    pub fn parent_zone(&self) -> u16 {
        self.field(12)
    }

    /// Field 13's low byte: the place name (line of system text 109).
    pub fn place_name(&self) -> u8 {
        self.raw[0x1A]
    }

    /// Field 14 bits 0–5: the weather.
    pub fn weather(&self) -> u16 {
        self.field(14) & 0x3F
    }

    /// Field 14 bits 6–8: the actors' projection type (CTRMap's name; 0 or 1 in Black 2).
    pub fn actor_projection(&self) -> u16 {
        (self.field(14) >> 6) & 7
    }

    /// Field 14 bits 9–15: the camera setup (`a/0/5/9` file 0 entry).
    pub fn camera_setup(&self) -> u16 {
        self.field(14) >> 9
    }

    /// Sets the camera setup, keeping field 14's other bits.
    ///
    /// # Panics
    /// Past [`crate::camera::MAX_SETUP`] (127): field 14 has 7 bits for it, and a bigger number
    /// would silently name another setup.
    pub fn set_camera_setup(&mut self, setup: u16) {
        assert!(
            setup <= crate::camera::MAX_SETUP,
            "camera setup {setup}: a zone header names only 0-{}",
            crate::camera::MAX_SETUP
        );
        self.set_field(14, (self.field(14) & 0x1FF) | (setup << 9));
    }

    /// Field 16: the camera limits file (`a/1/0/9`); `None` = no limits.
    pub fn camera_limits(&self) -> Option<u16> {
        let v = self.field(16);
        (v != crate::camera::NO_LIMITS).then_some(v)
    }
}

/// Splits the zone header table (`a/0/1/2` file 0) into headers.
pub fn zone_headers(bytes: &[u8]) -> Result<Vec<ZoneHeader>> {
    if !bytes.len().is_multiple_of(ZONE_HEADER_SIZE) {
        return Err(Error::Format(format!(
            "zone header table is {} bytes, not a multiple of {ZONE_HEADER_SIZE}",
            bytes.len()
        )));
    }
    // Rust note: `as_chunks::<N>()` splits a slice into `[u8; N]` arrays (plus a remainder,
    // empty here: checked above); `.0` takes the arrays, `map` turns each into a header and
    // `collect` gathers them into a Vec.
    Ok(bytes.as_chunks::<ZONE_HEADER_SIZE>().0.iter().map(|c| ZoneHeader { raw: *c }).collect())
}

/// Joins headers back into the table's bytes.
pub fn zone_headers_to_bytes(headers: &[ZoneHeader]) -> Vec<u8> {
    // Rust note: `flat_map` turns each header into its bytes and chains them all together.
    headers.iter().flat_map(|h| h.raw).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Rust note: `#[should_panic(expected = …)]` passes only if the test panics with that text.
    #[test]
    #[should_panic(expected = "camera setup 128")]
    fn a_camera_setup_past_field_14s_seven_bits_is_refused() {
        ZoneHeader { raw: [0; 48] }.set_camera_setup(crate::camera::MAX_SETUP + 1);
    }

    #[test]
    fn fields_and_encounters() {
        let mut h = ZoneHeader { raw: [0; 48] };
        h.set_field(2, 0x1234);
        assert_eq!(h.matrix(), 0x1234);
        assert_eq!(&h.raw[4..6], &[0x34, 0x12]);
        h.set_field(10, 0xDFFF);
        assert_eq!(h.encounters(), None);
        h.set_encounters(Some(141));
        assert_eq!(h.field(10), 0xC000 | 141);
        h.set_field(14, 0x0641);
        assert_eq!((h.weather(), h.actor_projection(), h.camera_setup()), (1, 1, 3));
        h.set_camera_setup(45);
        assert_eq!(h.field(14), (45 << 9) | 0x41);
        h.set_field(16, 0xFFFF);
        assert_eq!(h.camera_limits(), None);
        h.set_field(16, 444);
        assert_eq!(h.camera_limits(), Some(444));
        let table = zone_headers_to_bytes(&[h.clone(), h.clone()]);
        assert_eq!(zone_headers(&table).unwrap(), vec![h.clone(), h]);
        assert!(zone_headers(&[0; 47]).is_err());
    }
}
