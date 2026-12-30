//! A Pokémon's affixes in its record (docs/SAVE_BLOCK.md "Affixes in the Pokémon's own data"):
//! **the one place that knows where they are and how a grade is packed.** Every reader and writer
//! of these bytes goes through here: the game data reader ([`slots`]), the currency items
//! ([`Affixes::to_bytes`]), a wild roll written into the game's memory ([`Affixes::write_blocks`]).
//! (Python's copy, for the test tools: tools/data/pokemon.py.)
//!
//! Ten bytes and two bits Black 2 never uses (0 in every Pokémon it makes), in the 128 decrypted block bytes:
//!
//! | record | block + | what |
//! |---|---|---|
//! | 0x42 | B +0x1A | bits 4–5: bits 8–9 of the taught move (the other bits aren't ours: [`BITS_TAUGHT`]) |
//! | 0x43 | B +0x1B | bits 0–2 the rarity, bits 3–7 the Veteran's type + 1 (0 = none) |
//! | 0x44–0x47 | B +0x1C | up to 4 prefixes |
//! | 0x64–0x67 | C +0x1C | up to 4 suffixes |
//! | 0x85 | D +0x1D | bits 0–7 of the move Mew taught it (0 with the two bits: none) |
//!
//! **One affix's byte:** bits 0–5 its id (1–63, 0 = empty), bits 6–7 its grade (1–3, **0 = none
//! written**: a Pokémon from before grades, read as the affix's `was` grade). A build from before
//! grades sees an id above 63 in a graded byte, which it doesn't know, and leaves the affix out.
//!
//! **The taught move** ("Taught by Mew") is the game's own move number, 10 bits. A build from before
//! it reads neither place and writes neither.
//!
//! **Lossless:** reading a record's bytes and writing them back gives the same bytes
//! whenever every id is one the table knows, each kind is on its own side and the slots are filled
//! from the first (what every writer here produces), with any grade bits, a 0 among them.
//! Nothing is written when a Pokémon is only read (a battle, a screen), so a byte this build can't
//! read (an id from a newer one, a damaged record) stays as it is; it is passed over, never an
//! error. Only something that changes the set writes it (a currency item, a wild roll), and
//! that writes them all anew.

use super::{Affixes, Kind, MAX_GRADE, MAX_ID, table};

/// Block B's byte with the rarity and the Veteran's type.
pub const BYTE_RARITY: usize = 0x1B;
/// Where the four affix bytes start, in block B (prefixes) and in block C (suffixes).
pub const BYTES_IDS: usize = 0x1C;
/// How many slots each kind has.
pub const SLOTS: usize = 4;
/// Block B's byte with the top two bits of the taught move, and which bits those are. The others:
/// the hidden-ability flag, N's flag, the top of the ability's number, two free ones.
pub const BYTE_TAUGHT_HIGH: usize = 0x1A;
pub const BITS_TAUGHT: u8 = 0b0011_0000;
/// Block D's byte with the low eight bits of the taught move.
pub const BYTE_TAUGHT: usize = 0x1D;
/// How many of a record's bytes hold the rarity and the affixes ([`Affixes::to_bytes`]).
pub const RECORD_BYTES: usize = 1 + 2 * SLOTS;

/// How far the grade is moved up in an affix's byte (past the id's 6 bits).
const GRADE_SHIFT: u32 = 6;

/// The rarity (0 plain … 4 Legendary; 5–7 as the byte has them: nobody writes those) and the
/// Veteran's type (the game's number; `None`: none written) in the rarity byte.
pub fn rarity_and_type(byte: u8) -> (u8, Option<u8>) {
    let vet = byte >> 3;
    (byte & 7, (vet != 0).then(|| vet - 1))
}

/// One affix's byte from its id and its written grade (0 = none).
pub fn pack(id: u8, grade: u8) -> u8 {
    (id & MAX_ID) | (grade.min(MAX_GRADE) << GRADE_SHIFT)
}

/// The id and the written grade (0 = none) in one affix's byte. Never fails: any byte reads.
pub fn unpack(byte: u8) -> (u8, u8) {
    (byte & MAX_ID, byte >> GRADE_SHIFT)
}

/// The affixes in one side's four bytes that this build knows, as (id, written grade), in the
/// slots' order. An empty slot and an id the table doesn't know (a newer save, a damaged record)
/// are passed over.
pub fn slots(bytes: &[u8]) -> impl Iterator<Item = (u8, u8)> + '_ {
    let t = table();
    bytes.iter().map(|&b| unpack(b)).filter(move |&(id, _)| id != 0 && t.get(id).is_some())
}

/// The taught move in block B's and block D's byte (`None`: none written).
pub fn taught(high: u8, low: u8) -> Option<u16> {
    let id = u16::from((high & BITS_TAUGHT) >> 4) << 8 | u16::from(low);
    (id != 0).then_some(id)
}

impl Affixes {
    /// From the game's bytes: `b`, `c`, `d` = blocks B, C and D (32 bytes each, decrypted).
    pub fn from_blocks(b: &[u8; 32], c: &[u8; 32], d: &[u8; 32]) -> Self {
        let sides = [&b[BYTES_IDS..BYTES_IDS + SLOTS], &c[BYTES_IDS..BYTES_IDS + SLOTS]];
        // (`unzip` gives `grades` one entry per id: the same length, as everywhere in memory)
        let (ids, grades) = sides.into_iter().flat_map(slots).unzip();
        let (rarity, veteran_type) = rarity_and_type(b[BYTE_RARITY]);
        let taught = taught(b[BYTE_TAUGHT_HIGH], d[BYTE_TAUGHT]);
        Affixes { rarity, ids, grades, veteran_type, taught }
    }

    /// Into the game's bytes (the other bytes of the blocks untouched). Each grade goes in as it
    /// is written in `grades` (0 stays 0: reading and writing changes nothing).
    pub fn write_blocks(&self, b: &mut [u8; 32], c: &mut [u8; 32], d: &mut [u8; 32]) {
        let t = table();
        let [low, high] = self.taught.unwrap_or(0).to_le_bytes();
        d[BYTE_TAUGHT] = low;
        b[BYTE_TAUGHT_HIGH] = (b[BYTE_TAUGHT_HIGH] & !BITS_TAUGHT) | ((high << 4) & BITS_TAUGHT);
        let vet = self.veteran_type.map_or(0, |v| v.min(30) + 1);
        b[BYTE_RARITY] = (self.rarity & 7) | (vet << 3);
        b[BYTES_IDS..BYTES_IDS + SLOTS].fill(0);
        c[BYTES_IDS..BYTES_IDS + SLOTS].fill(0);
        let (mut p, mut s) = (0, 0);
        for (n, &id) in self.ids.iter().enumerate() {
            let byte = pack(id, self.grade_written(n));
            match t.get(id).map(|d| d.kind) {
                Some(Kind::Prefix) if p < SLOTS => {
                    b[BYTES_IDS + p] = byte;
                    p += 1;
                }
                Some(Kind::Suffix) if s < SLOTS => {
                    c[BYTES_IDS + s] = byte;
                    s += 1;
                }
                _ => {}
            }
        }
    }

    /// The nine bytes a record keeps them in, in its order: the rarity byte (record 0x43), the 4
    /// prefixes (0x44–0x47), the 4 suffixes (0x64–0x67). What [`Affixes::write_blocks`] writes but
    /// for the taught move (`taught`: it goes with what happens to the moves, [`super::Step`]), for a
    /// caller that sends them to the game instead of holding the record.
    pub fn to_bytes(&self) -> [u8; RECORD_BYTES] {
        let (mut b, mut c, mut d) = ([0u8; 32], [0u8; 32], [0u8; 32]);
        self.write_blocks(&mut b, &mut c, &mut d);
        let mut out = [0u8; RECORD_BYTES];
        out[0] = b[BYTE_RARITY];
        out[1..1 + SLOTS].copy_from_slice(&b[BYTES_IDS..BYTES_IDS + SLOTS]);
        out[1 + SLOTS..].copy_from_slice(&c[BYTES_IDS..BYTES_IDS + SLOTS]);
        out
    }
}
