//! The tie between a save and its store file: **record 3 of our save block** (docs/SAVE_BLOCK.md
//! "Record 3: the store file's tie").
//!
//! Each time the game saves, the keeper writes the store file first and hands the game the
//! file's tie; the game writes it into record 3 of our save block, which the block's seal
//! covers. At load, the store file whose tie equals the save's record is the one that save was
//! made with. The app never needs the seal key: it only reads the record, and the game (which
//! has the key) writes it.
//!
//! Record 3, version 2, 32 bytes (little-endian), in our save block's record list (id u16 3,
//! version u16 2, length u32 32, then):
//!
//! ```text
//! +0x00 u32 generation   the file's generation (crate::Keeper::commit raises it by one)
//! +0x04 u32 pokemon      how many Pokémon the store holds
//! +0x08 u8[16] hash      the first 16 bytes of SHA-256 over the whole file
//! +0x18 u32 flags        bit 0: the old PC was moved across (piece 2b-2); 0 until then
//! +0x1C u32 spare        0
//! ```
//!
//! The first 24 bytes are the tie ([`TIE_BYTES`]); version 1 (the tie alone) was never written by
//! a game. The game writes version 2 (src/code/save/save_block.cpp `StoreRecord`); whether the
//! flags stay is review M3's question for piece 2b-2 (docs/POCKET_DIMENSION.md, open points).
//! **Append-only**, like the other records: a later version only adds bytes after these, so every
//! reader takes the first 24 bytes of any version ≥ 1. Those 24 bytes are `DuoPocketTie` in
//! engine/capi's header, so the game's side (piece 2b-1) copies them without a conversion.
//!
//! Why SHA-256 and not a quick checksum: the record is sealed but the file isn't, so the hash is
//! what makes an edited file show; with a checksum, an edited file could be padded until it
//! matched again (an optional section can carry any bytes).

use sha2::{Digest, Sha256};

/// Our save block's record id and version for the tie (src/code/save/save_block.cpp's record
/// list: 1 the Pokédex, 2 the new-game settings, 3 this).
pub const RECORD_ID: u16 = 3;
/// The version the game writes (version 1, the tie alone, was never written by a game).
pub const RECORD_VERSION: u16 = 2;
/// The tie's bytes: the first of any version's record (`DuoPocketTie`).
pub const TIE_BYTES: usize = 24;
/// The record's bytes (version 2: the tie, the flags, a spare word).
pub const RECORD_BYTES: usize = 32;

/// What ties a save to one store file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tie {
    pub generation: u32,
    pub pokemon: u32,
    pub hash: [u8; 16],
}

impl Tie {
    /// The tie of a store file's bytes.
    pub fn of(file: &[u8], generation: u32, pokemon: u32) -> Tie {
        let digest = Sha256::digest(file);
        let mut hash = [0u8; 16];
        hash.copy_from_slice(&digest[..16]);
        Tie { generation, pokemon, hash }
    }

    /// The tie's 24 bytes (`DuoPocketTie`, the mailbox's `PocketTie`).
    pub fn to_bytes(&self) -> [u8; TIE_BYTES] {
        let mut out = [0u8; TIE_BYTES];
        out[0..4].copy_from_slice(&self.generation.to_le_bytes());
        out[4..8].copy_from_slice(&self.pokemon.to_le_bytes());
        out[8..24].copy_from_slice(&self.hash);
        out
    }

    /// The record as the game writes it ([`RECORD_VERSION`]: the tie, flags 0, spare 0).
    pub fn to_record(&self) -> [u8; RECORD_BYTES] {
        let mut out = [0u8; RECORD_BYTES];
        out[..TIE_BYTES].copy_from_slice(&self.to_bytes());
        out
    }

    /// A record's data (any version ≥ 1 with at least 24 bytes: later versions only add).
    pub fn from_record(version: u16, data: &[u8]) -> Option<Tie> {
        if version < 1 || data.len() < TIE_BYTES {
            return None;
        }
        let word = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
        let mut hash = [0u8; 16];
        hash.copy_from_slice(&data[8..24]);
        Some(Tie { generation: word(0), pokemon: word(4), hash })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_record_reads_back() {
        let t = Tie::of(b"a store file", 7, 31);
        assert_eq!(Tie::from_record(RECORD_VERSION, &t.to_record()), Some(t));
        assert_eq!(&t.to_record()[TIE_BYTES..], &[0; 8], "flags and spare 0");
        // version 1's 24 bytes, and a later version's longer record: the first 24 are the tie
        assert_eq!(Tie::from_record(1, &t.to_bytes()), Some(t));
        let mut longer = t.to_record().to_vec();
        longer.extend_from_slice(&[9, 9, 9, 9]);
        assert_eq!(Tie::from_record(3, &longer), Some(t));
        assert_eq!(Tie::from_record(0, &t.to_record()), None);
        assert_eq!(Tie::from_record(1, &t.to_record()[..23]), None);
    }

    /// The hash is SHA-256's first 16 bytes (FIPS 180-2's "abc" example).
    #[test]
    fn the_hash_is_sha256s_first_half() {
        let t = Tie::of(b"abc", 1, 0);
        let want =
            [0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23];
        assert_eq!(t.hash, want);
        assert_ne!(Tie::of(b"abd", 1, 0).hash, want, "one byte changes it");
    }
}
