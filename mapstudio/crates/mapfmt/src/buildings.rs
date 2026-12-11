//! Building packs and area data: which 3D models a map file's buildings section places.
//!
//! A map file's third section (see [`crate::Building`]) places **buildings**: houses, barns,
//! fences, signs, trees, lamp posts, doors ... Each entry names a building **id**
//! (`(byte 14 << 8) | byte 15`, 0–511) in the zone's **building pack**. Found 2026-12-02 by
//! checking every zone's ids against every pack (docs/MAP_STUDIO.md "Buildings"):
//!
//! 1. Zone header field 1 is the zone's **area** (`a/0/1/3`, see [`AreaData`]); the area names
//!    the building pack, the texture set (`a/0/1/4`) and whether it's outdoors.
//! 2. Outdoors (area byte 6 = 1) the pack is `a/2/2/5[pack]`, indoors (0) `a/2/2/6[pack]`.
//!    487 of the 491 zones (base ROM) with buildings find every id in that pack this way (the other 4
//!    place a few ids their pack lacks: the game then draws nothing for those).
//! 3. Building models carry no textures of their own: their materials bind by name to the
//!    pack's texture file, `a/1/7/4[pack]` outdoors / `a/1/7/5[pack]` indoors (one NSBTX per
//!    pack, same numbering; 70 / 93 files).
//!
//! ## A building pack ("AB", `a/2/2/5` 70 files, `a/2/2/6` 93)
//!
//! ```text
//! +0       char[2]  "AB"
//! +2       u16      n = 2 × number of buildings
//! +4       u32      offset[n + 1] from the file start (the last = the file's length)
//! ..       entries back to back: first n/2 descriptors, then n/2 models (NSBMD "BMD0",
//!          one MDL0, no TEX0); descriptor k goes with model n/2 + k
//! ```
//!
//! A descriptor ([`PackEntry`]) is a 36-byte header plus up to 4 animation files (BTA0 texture
//! scroll, BCA0 bone, BTP0 texture swap, BMA0 material):
//!
//! ```text
//! +0   u16  building id (what map files place; ascending in 80 of the 163 packs, 8 packs
//!           repeat an id)
//! +2   u16  kind? (0 in 5,451 entries; 1, 10, 7, 2, 11, 13 ...)
//! +4   u16  door: 0xFFFF = none, else a value (0x5D, 0xEC, 0xA4 ...) — doors' entries
//! +6   i16  door offset? (0, -15, 8)
//! +8   u16  0
//! +10  u16  door size? (0x0F, 0x14, 0x1F, 0x10)
//! +12  u32  animation id (0xFFFF = none)
//! +16  u8   animation count (0–3), u8 0–2, u8 count again (0–4), u8 kind (0–4)
//! +20  u32  offset[4] of the animation files, from +16 (-1 = none)
//! ```
//!
//! Everything is kept as raw bytes (the named getters only read them), so writing a pack back
//! gives its bytes exactly; `tests/rom.rs` checks every pack.

use crate::{bytes, Error, Result};

/// The area table: `a/0/1/3`, a plain file (not a NARC) of 10-byte entries (409 in Black 2).
pub const AREA_FILE: &str = "a/0/1/3";
/// Outdoor building packs.
pub const OUTDOOR_PACKS: &str = "a/2/2/5";
/// Indoor building packs.
pub const INDOOR_PACKS: &str = "a/2/2/6";
/// The outdoor packs' textures: one NSBTX per pack, same numbering as `a/2/2/5`.
pub const OUTDOOR_TEXTURES: &str = "a/1/7/4";
/// The indoor packs' textures, numbered as `a/2/2/6`.
pub const INDOOR_TEXTURES: &str = "a/1/7/5";

/// One area (`a/0/1/3` entry, 10 bytes), chosen by zone header field 1.
///
/// ```text
/// +0  u16  building pack (in a/2/2/5 outdoors, a/2/2/6 indoors)
/// +2  u16  map texture set (a/0/1/4); equals the area's own number in every Black 2 entry
/// +4  u16  unknown (0, 0xFFFF, 0x2F ...: maybe a map animation set)
/// +6  u8   1 = outdoors, 0 = indoors (288 / 121)
/// +7  u8   lighting? (0x8C..0x8F mostly: outdoors by season)
/// +8  u8   unknown (0, 1, 7 ...)
/// +9  u8   unknown (1)
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaData {
    /// The 10 bytes.
    pub raw: [u8; 10],
}

impl AreaData {
    /// The building pack number.
    pub fn building_pack(&self) -> u16 {
        bytes::u16_at(&self.raw, 0)
    }

    /// The map texture set (`a/0/1/4`).
    pub fn texture_set(&self) -> u16 {
        bytes::u16_at(&self.raw, 2)
    }

    /// True outdoors: the pack is in `a/2/2/5`, else in `a/2/2/6`.
    pub fn outdoors(&self) -> bool {
        self.raw[6] == 1
    }
}

/// Splits the area table into entries.
pub fn areas(b: &[u8]) -> Result<Vec<AreaData>> {
    if !b.len().is_multiple_of(10) {
        return Err(Error::Format(format!("area table is {} bytes, not a multiple of 10", b.len())));
    }
    Ok(b.as_chunks::<10>().0.iter().map(|c| AreaData { raw: *c }).collect())
}

/// Joins area entries back into the table's bytes.
pub fn areas_to_bytes(a: &[AreaData]) -> Vec<u8> {
    a.iter().flat_map(|x| x.raw).collect()
}

/// One building of a pack: its descriptor (header + animation files) and its model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackEntry {
    /// The descriptor's bytes (36-byte header + animation files), unchanged.
    pub descriptor: Vec<u8>,
    /// The NSBMD ("BMD0"), unchanged.
    pub model: Vec<u8>,
}

impl PackEntry {
    /// The building id map files place (`(byte 14 << 8) | byte 15` of a building entry).
    pub fn id(&self) -> u16 {
        bytes::u16_at(&self.descriptor, 0)
    }

    /// Descriptor +4: the door value, `None` for 0xFFFF (no door).
    pub fn door(&self) -> Option<u16> {
        let v = bytes::u16_at(&self.descriptor, 4);
        (v != 0xFFFF).then_some(v)
    }

    /// The door: its building id in the same pack (descriptor +4) and where it stands in the
    /// building's own units, (+6, +10) as (across, south) i16 world units: the Center's sliding
    /// door, a house's. `None` without one. The game draws the door as a model of its own (it
    /// opens with its animations); a building's model has a hole there.
    pub fn door_at(&self) -> Option<(u16, [f32; 2])> {
        let x = bytes::u16_at(&self.descriptor, 6) as i16;
        let z = bytes::u16_at(&self.descriptor, 10) as i16;
        self.door().map(|d| (d, [f32::from(x), f32::from(z)]))
    }

    /// The animation files in the descriptor (4 slots; `None` = empty), each as its 4-letter
    /// stamp and bytes. A file runs to the next one's start (or the descriptor's end).
    pub fn animations(&self) -> Vec<(String, &[u8])> {
        let d = &self.descriptor;
        // Rust note: `filter_map` keeps only the `Some` results of the closure.
        let mut starts: Vec<usize> = (0..4)
            .filter_map(|k| {
                let o = bytes::u32_at(d, 20 + 4 * k);
                (o != u32::MAX).then_some(16 + o as usize)
            })
            .filter(|&s| s + 4 <= d.len())
            .collect();
        starts.sort_unstable();
        starts
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let end = starts.get(i + 1).copied().unwrap_or(d.len());
                (String::from_utf8_lossy(&d[s..s + 4]).into_owned(), &d[s..end])
            })
            .collect()
    }
}

/// A building pack ("AB").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildingPack {
    /// The buildings in the pack's order.
    pub entries: Vec<PackEntry>,
}

impl BuildingPack {
    /// Parses a pack (checks the stamp, the offsets and that every model is an NSBMD).
    pub fn parse(b: &[u8]) -> Result<BuildingPack> {
        let head = bytes::slice(b, 0, 4, "building pack header")?;
        if &head[..2] != b"AB" {
            return Err(Error::Format("building pack doesn't start with \"AB\"".into()));
        }
        let n = bytes::u16_at(b, 2) as usize;
        if !n.is_multiple_of(2) {
            return Err(Error::Format(format!("building pack has {n} entries, not an even number")));
        }
        bytes::slice(b, 4, 4 * (n + 1), "building pack offsets")?;
        let offs: Vec<usize> = (0..=n).map(|k| bytes::u32_at(b, 4 + 4 * k) as usize).collect();
        if offs[0] != 8 + 4 * n || offs[n] != b.len() || offs.windows(2).any(|w| w[0] > w[1]) {
            return Err(Error::Format(format!(
                "building pack offsets don't run from {} to {} in order",
                8 + 4 * n,
                b.len()
            )));
        }
        let half = n / 2;
        let part = |k: usize| b[offs[k]..offs[k + 1]].to_vec();
        let entries: Vec<PackEntry> =
            (0..half).map(|k| PackEntry { descriptor: part(k), model: part(half + k) }).collect();
        for (k, e) in entries.iter().enumerate() {
            if e.descriptor.len() < 36 {
                return Err(Error::Format(format!(
                    "building {k}: descriptor is {} bytes, under 36",
                    e.descriptor.len()
                )));
            }
            if !e.model.starts_with(b"BMD0") {
                return Err(Error::Format(format!("building {k}: model isn't an NSBMD")));
            }
        }
        Ok(BuildingPack { entries })
    }

    /// Writes the pack back out.
    pub fn to_bytes(&self) -> Vec<u8> {
        let n = 2 * self.entries.len();
        let mut out = Vec::new();
        out.extend_from_slice(b"AB");
        bytes::put_u16(&mut out, n as u16);
        // Rust note: `chain` joins two iterators: all descriptors, then all models.
        let parts: Vec<&[u8]> = self
            .entries
            .iter()
            .map(|e| e.descriptor.as_slice())
            .chain(self.entries.iter().map(|e| e.model.as_slice()))
            .collect();
        let mut at = 8 + 4 * n;
        for p in &parts {
            bytes::put_u32(&mut out, at as u32);
            at += p.len();
        }
        bytes::put_u32(&mut out, at as u32);
        for p in parts {
            out.extend_from_slice(p);
        }
        out
    }

    /// The entry for building `id` (the first, when a pack repeats an id).
    pub fn find(&self, id: u16) -> Option<&PackEntry> {
        self.entries.iter().find(|e| e.id() == id)
    }
}

/// Which building pack: outdoor (`a/2/2/5`, textures `a/1/7/4`) or indoor (`a/2/2/6`, textures
/// `a/1/7/5`), and its number in that archive.
///
/// Rust note: deriving `Hash` lets it be a `HashMap` key; `PartialOrd` / `Ord` let lists of
/// them be sorted.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord, Default)]
pub struct PackKey {
    /// True = `a/2/2/5`, false = `a/2/2/6`.
    pub outdoors: bool,
    /// The file number in that archive.
    pub pack: u16,
}

impl PackKey {
    /// The pack a zone's buildings come from: the zone's area (header field 1) names it.
    pub fn for_zone(areas: &[AreaData], zone: &crate::ZoneHeader) -> Option<PackKey> {
        let a = areas.get(zone.field(1) as usize)?;
        Some(PackKey { outdoors: a.outdoors(), pack: a.building_pack() })
    }

    /// The NARC holding the pack.
    pub fn packs_narc(self) -> &'static str {
        if self.outdoors {
            OUTDOOR_PACKS
        } else {
            INDOOR_PACKS
        }
    }

    /// The NARC holding the pack's textures (same numbering).
    pub fn textures_narc(self) -> &'static str {
        if self.outdoors {
            OUTDOOR_TEXTURES
        } else {
            INDOOR_TEXTURES
        }
    }

    /// "outdoor 53" / "indoor 1" (Map Studio's UI).
    pub fn label(self) -> String {
        format!("{} {}", if self.outdoors { "outdoor" } else { "indoor" }, self.pack)
    }

    /// "outdoor:53" (Map Studio's edit files).
    pub fn to_text(self) -> String {
        format!("{}:{}", if self.outdoors { "outdoor" } else { "indoor" }, self.pack)
    }

    /// Reads [`PackKey::to_text`]'s form back.
    pub fn from_text(s: &str) -> Option<PackKey> {
        let (side, n) = s.split_once(':')?;
        let outdoors = match side {
            "outdoor" => true,
            "indoor" => false,
            _ => return None,
        };
        Some(PackKey { outdoors, pack: n.trim().parse().ok()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: u16, extra: usize) -> PackEntry {
        let mut d = vec![0xFF; 36 + extra];
        d[..2].copy_from_slice(&id.to_le_bytes());
        let mut m = b"BMD0".to_vec();
        m.extend_from_slice(&[1, 2, 3, 4]);
        PackEntry { descriptor: d, model: m }
    }

    #[test]
    fn pack_keys_as_text() {
        let k = PackKey { outdoors: false, pack: 12 };
        assert_eq!(PackKey::from_text(&k.to_text()), Some(k));
        assert_eq!(PackKey::from_text("sideways:1"), None);
        assert_eq!(
            (k.label(), k.packs_narc(), k.textures_narc()),
            ("indoor 12".into(), INDOOR_PACKS, INDOOR_TEXTURES)
        );
    }

    #[test]
    fn pack_round_trip() {
        let p = BuildingPack { entries: vec![entry(3, 0), entry(258, 8)] };
        let b = p.to_bytes();
        assert_eq!(&b[..4], b"AB\x04\x00");
        assert_eq!(bytes::u32_at(&b, 4), 8 + 16);
        let back = BuildingPack::parse(&b).unwrap();
        assert_eq!(back, p);
        assert_eq!(back.find(258).unwrap().descriptor.len(), 44);
        assert!(BuildingPack::parse(&b[..b.len() - 1]).is_err());
    }

    #[test]
    fn area_fields() {
        let a = areas(&[0x35, 0, 0xD6, 0, 0x2F, 0, 1, 0x8C, 0, 1]).unwrap();
        assert_eq!((a[0].building_pack(), a[0].texture_set(), a[0].outdoors()), (53, 214, true));
        assert_eq!(areas_to_bytes(&a), vec![0x35, 0, 0xD6, 0, 0x2F, 0, 1, 0x8C, 0, 1]);
        assert!(areas(&[0; 9]).is_err());
    }
}
