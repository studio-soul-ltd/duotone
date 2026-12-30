//! # What a player's Pokemon wear, as their game says it
//!
//! A player dresses their Pokemon (docs/DRESS_UP.md), and the other player sees the outfits in the battles
//! they share. An outfit goes over the wire as it is in the save: an entry of the wardrobe (`OutfitEntry` in
//! src/mailboxes/IRONSAVE.json: whose it is, the props and their places), so nothing here has to know what a
//! prop is. The reader of an entry takes any bytes: a place is kept within its reach, and a prop it doesn't
//! know isn't drawn. **A change of that layout needs a new protocol version.**

use crate::{from_hex, to_hex};

/// Bytes of one entry. (melonDS's OutfitCoop.cpp compares both numbers, as coop.h has them, with the save's.)
pub const OUTFIT_BYTES: usize = 52;
/// The most entries in one message: all a wardrobe has. A Pokemon has one for each look of its own.
pub const MAX_OUTFITS: usize = 64;

/// One entry of a wardrobe.
pub type Outfit = [u8; OUTFIT_BYTES];

/// The entries as [`crate::Message::Outfits`] carries them: hex text each.
pub fn outfits_to_text(outfits: &[Outfit]) -> Vec<String> {
    outfits.iter().map(|o| to_hex(o)).collect()
}

/// ... and back. `None` when there are too many, or one isn't an entry (a broken or hostile sender).
///
/// Rust note: `try_into` turns the bytes (of any number) into an array of exactly [`OUTFIT_BYTES`], or fails.
/// `collect` into an `Option<Vec<_>>` is `None` as soon as one is, as in [`from_hex`].
pub fn outfits_from_text(texts: &[String]) -> Option<Vec<Outfit>> {
    if texts.len() > MAX_OUTFITS {
        return None;
    }
    texts.iter().map(|t| from_hex(t)?.try_into().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_come_back_as_they_were() {
        let all: Vec<Outfit> = (0..64u8).map(|i| [i; OUTFIT_BYTES]).collect();
        assert_eq!(outfits_from_text(&outfits_to_text(&all)), Some(all));
        assert_eq!(outfits_from_text(&[]), Some(vec![]), "nobody is dressed");
    }

    #[test]
    fn what_is_no_wardrobe_is_refused() {
        let entry = "00".repeat(OUTFIT_BYTES);
        let refused = |texts: &[String]| outfits_from_text(texts).is_none();
        assert!(refused(&vec![entry.clone(); MAX_OUTFITS + 1]), "too many");
        assert!(refused(&[entry.clone(), entry[2..].into()]), "too short");
        assert!(refused(&[format!("{entry}00")]), "too long");
        assert!(refused(&["zz".repeat(OUTFIT_BYTES)]), "no hex");
    }

    #[test]
    fn a_whole_wardrobe_fits_in_one_line() {
        let outfits = outfits_to_text(&[[0xFF; OUTFIT_BYTES]; MAX_OUTFITS]);
        let mut line = vec![];
        crate::write_message(&mut line, &crate::Message::Outfits { player_id: 255, outfits }).unwrap();
        assert!(line.len() < crate::MAX_LINE, "{}", line.len());
    }
}
