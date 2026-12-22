//! Decorations: what the player places freely on the island (docs/POCKET_DIMENSION.md section 4
//! "Upgrades: fixed steps, nothing to place", Q1 "Free placing: decorations only").
//!
//! Fences, lamps, flowers, paths: each is a **kind** (a key of the island kit's `decorations`,
//! src/pocket/island_kit.json, so a new kind needs no code), the **tile** it stands on in its
//! place and a **turn**. They do no work; they are kept in the store's file (crate::file,
//! section 0x0004) and drawn by the island renderer (flyview's `Decoration`, the same three
//! facts).
//!
//! **A kind's name is saved in the file**, so the kit's decoration names are append-only like
//! the other saved lists: never rename or reuse one (a save naming a kind the kit no longer has
//! keeps it, and the renderer refuses to draw it).
//!
//! What the rules check: the place exists, the kind is a short name, the turn is 0–3, a place
//! holds at most [`PER_PLACE_MAX`], the store at most [`TOTAL_MAX`], and two decorations never share a tile in one place. Whether
//! a tile is on the place's ground or under a building is the renderer's to know (its place
//! sizes come from the kit); the placing screen (piece 4) asks it before placing.

use crate::PocketError;
use crate::store::PlaceId;

/// The most decorations in one place (flyview's `layout::DECORATIONS_MAX`: more than its tiles).
pub const PER_PLACE_MAX: usize = 1024;
/// The most decorations in the whole store: the file keeps their number as a u16 (section
/// 0x0004), so a store with more places than 64 can't pass it by filling each one.
pub const TOTAL_MAX: usize = u16::MAX as usize;
/// The longest kind name, in bytes of UTF-8 (the kit's names are short words).
pub const KIND_MAX: usize = 32;

/// One placed decoration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoration {
    /// The place it stands in.
    pub place: PlaceId,
    /// Its kind: a key of the kit's `decorations` (`fence`, `lamp` …).
    pub kind: String,
    /// Its tile (x across, z deep) from the place's north-west corner.
    pub tile: [u16; 2],
    /// Quarter turns counter-clockwise from above (0–3).
    pub turn: u8,
}

impl Decoration {
    /// Whether this decoration could be kept at all (a known place is checked by the caller).
    pub(crate) fn well_formed(&self) -> bool {
        !self.kind.is_empty() && self.kind.len() <= KIND_MAX && self.turn <= 3
    }
}

/// Check that `d` may join `all` (in a store with `places` places).
pub(crate) fn check_new(all: &[Decoration], d: &Decoration, places: usize) -> Result<(), PocketError> {
    if usize::from(d.place) >= places {
        return Err(PocketError::NoSuchPlace);
    }
    if !d.well_formed() {
        return Err(PocketError::BadDecoration);
    }
    if all.len() >= TOTAL_MAX {
        return Err(PocketError::NoRoom);
    }
    let mut here = all.iter().filter(|o| o.place == d.place);
    if here.clone().count() >= PER_PLACE_MAX {
        return Err(PocketError::NoRoom);
    }
    // Rust note: `.clone()` on an iterator (above) copies its position, so the same filter
    // can be walked twice (counted, then searched here) without building a list.
    if here.any(|o| o.tile == d.tile) {
        return Err(PocketError::TileTaken);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Review L2: past the file's u16 count a decoration is refused, never written cut short.
    #[test]
    fn the_whole_store_has_a_cap() {
        let lamp = |place: u8, x: u16| Decoration { place, kind: "lamp".into(), tile: [x, 0], turn: 0 };
        let all: Vec<Decoration> =
            (0..TOTAL_MAX).map(|i| lamp((i / PER_PLACE_MAX) as u8, (i % PER_PLACE_MAX) as u16)).collect();
        assert_eq!(check_new(&all, &lamp(255, 0), 256), Err(PocketError::NoRoom));
        assert_eq!(check_new(&all[..TOTAL_MAX - 1], &lamp(255, 0), 256), Ok(()));
    }
}
