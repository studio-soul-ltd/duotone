//! Reading a `.sav`: whether it holds a game, whose (the trainer + secret ID), and the records of
//! our save block in the copy the game would load ([`SaveBlock`]); what the keeper needs from that
//! ([`SaveSays`]: the game and the tie in record 3, crate::tie).
//!
//! **The app's one reader of our save block** (docs/SAVE_BLOCK.md "Which copy"): the keeper uses
//! it, and capi's `duo_save_record` hands any record to the app (the save screen's new-game
//! settings, record 2: melonDS's `NewGameSetup::SaveRecordSettings`). `tools/debug/save_block.py`
//! is the tools' reader; `tests/test_save_block.py` runs both on the same saves
//! (`examples/save_block.rs` prints what this one reads).
//!
//! **The main save in use:** of the game's two copies (0x00000, 0x26000), the one with the
//! higher counter (footer +0x25F94) among those that hold a game (the player block +0x19400:
//! version byte +0x1F 0x14–0x17, first name letter not 0 / 0xFFFF; melonDS's SaveSelect); copy 0
//! on a tie. Looking for a game first keeps a blank copy (all 0xFF, the highest counter of all)
//! from being taken for the newer one. (src/code/save/save_block.cpp's `readMain` takes the
//! higher counter alone; the two agree whenever both copies hold a game, as the game writes them.)
//!
//! **Our block's copy in use**, by save_block.cpp's rules: a copy in area 0 (0x4C000) or 1
//! (0x4DA00) counts when it has the magic `DUOT`, a version this code knows (≤ 1), the sealed
//! flag, a length 40–0x1A00 (the whole area), a right FNV-1a checksum, and was written by
//! this game (trainer) with this main save (counter, exactly); of two, the higher generation
//! (area 0 on a tie). The seal isn't checked here (only the game has the key): the game itself
//! marks an edited block and goes on loading it, and so does this reader.

use crate::tie::{RECORD_ID, Tie};

const MAIN: [usize; 2] = [0x0, 0x26000];
const MAIN_SIZE: usize = 0x26000;
const COUNTER: usize = 0x25F94;
const PLAYER: usize = 0x19400;
const TRAINER: usize = 0x19414;
const AREAS: [usize; 2] = [0x4C000, 0x4DA00];
/// An area's size, and the most a block can be (save_block.cpp `kBlockMax`).
const AREA_SIZE: usize = 0x1A00;
const BLOCK_MAGIC: u32 = 0x544F_5544; // "DUOT"
const BLOCK_VERSION: u16 = 1;
const FLAG_SEALED: u16 = 2;
const HEADER: usize = 40;

/// A save that holds a game, read the way the game reads it.
#[derive(Debug, Clone, Copy)]
pub struct SaveBlock<'a> {
    sav: &'a [u8],
    /// The main-save copy the game continues from (0 or 1).
    pub main_copy: usize,
    /// Its trainer + secret ID (+0x19414).
    pub trainer: u32,
    /// Its save counter (+0x25F94).
    pub counter: u32,
    /// Our block's copy the game would load: its area (0 or 1) and used length. None: no
    /// usable copy (a save from before Duotone's block, another game's, a power cut lost ours).
    block: Option<(usize, usize)>,
}

/// One record of our save block (id 1 the Pokédex, 2 the new-game settings, 3 the store's tie).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record<'a> {
    pub id: u16,
    pub version: u16,
    pub data: &'a [u8],
}

impl<'a> SaveBlock<'a> {
    /// Read a save's bytes (any length). None: it holds no game (no file, a blank one, a new
    /// game not saved yet, too short).
    pub fn of(sav: &'a [u8]) -> Option<SaveBlock<'a>> {
        let main_copy = main_in_use(sav)?;
        let trainer = u32_at(sav, MAIN[main_copy] + TRAINER);
        let counter = u32_at(sav, MAIN[main_copy] + COUNTER);
        Some(SaveBlock { sav, main_copy, trainer, counter, block: block_in_use(sav, trainer, counter) })
    }

    /// The area (0 or 1) of our block's copy in use; None: no usable copy.
    pub fn area(&self) -> Option<usize> {
        self.block.map(|(area, _)| area)
    }

    /// The records of our block's copy in use, in their order (none without a usable copy).
    /// The list ends at the first record that would run past the block's length.
    pub fn records(&self) -> Records<'a> {
        let (at, len) = self.block.map_or((0, 0), |(area, len)| (AREAS[area], len));
        Records { sav: self.sav, at, len, k: HEADER }
    }

    /// Record `id` (the first with that id), if the copy in use has it.
    pub fn record(&self, id: u16) -> Option<Record<'a>> {
        self.records().find(|r| r.id == id)
    }
}

/// The records of one block copy (records follow the 40-byte header: id u16, version u16,
/// length u32, data padded to 4).
///
/// Rust note: a type that implements the `Iterator` trait (one method, `next`, which gives
/// `Some(item)` until it gives `None`) gets every iterator tool for free: `find`, `map`,
/// `collect`, a `for` loop.
#[derive(Debug, Clone)]
pub struct Records<'a> {
    sav: &'a [u8],
    at: usize,
    len: usize,
    k: usize,
}

impl<'a> Iterator for Records<'a> {
    type Item = Record<'a>;

    fn next(&mut self) -> Option<Record<'a>> {
        let (d, at, k) = (self.sav, self.at, self.k);
        if k + 8 > self.len {
            return None;
        }
        let (id, version, n) = (u16_at(d, at + k), u16_at(d, at + k + 2), u32_at(d, at + k + 4) as usize);
        let end = (k + 8).checked_add(n).filter(|&end| end <= self.len);
        let Some(end) = end else {
            self.k = self.len; // a broken list: nothing after it is trusted
            return None;
        };
        self.k = (end + 3) & !3;
        Some(Record { id, version, data: &d[at + k + 8..at + end] })
    }
}

/// What a save says about its store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveSays {
    /// No game in it (no file, a blank one, a new game not saved yet).
    NoGame,
    /// A game: its trainer + secret ID, and the tie in our save block (None: no record 3, or
    /// no usable copy of the block: a save from before the store, or a power cut lost our copy).
    Game { trainer: u32, tie: Option<Tie> },
}

impl SaveSays {
    /// Read a save's bytes (any length: a short or empty one has no game).
    pub fn read(sav: &[u8]) -> SaveSays {
        let Some(save) = SaveBlock::of(sav) else { return SaveSays::NoGame };
        let tie = save.record(RECORD_ID).and_then(|r| Tie::from_record(r.version, r.data));
        SaveSays::Game { trainer: save.trainer, tie }
    }
}

fn u16_at(d: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([d[at], d[at + 1]])
}

fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

/// The main-save copy (0 or 1) the game continues from, if any holds a game.
fn main_in_use(d: &[u8]) -> Option<usize> {
    if d.len() < MAIN[1] + MAIN_SIZE {
        return None;
    }
    let holds_game = |c: usize| {
        let version = d[MAIN[c] + PLAYER + 0x1F];
        let first = u16_at(d, MAIN[c] + PLAYER + 4);
        (0x14..=0x17).contains(&version) && first != 0 && first != 0xFFFF
    };
    // Rust note: `max_by_key` keeps the last of equal keys, so copy 0 is listed last to win a tie
    // (the game's rule: copy 1 only when its counter is higher).
    [1, 0].into_iter().filter(|&c| holds_game(c)).max_by_key(|&c| u32_at(d, MAIN[c] + COUNTER))
}

/// Our save block's copy the game would load: its area and used length.
fn block_in_use(d: &[u8], trainer: u32, counter: u32) -> Option<(usize, usize)> {
    if d.len() < AREAS[1] + AREA_SIZE {
        return None;
    }
    let mut best: Option<(u32, usize, usize)> = None;
    for (area, &a) in AREAS.iter().enumerate() {
        let len = u32_at(d, a + 20) as usize;
        let usable = u32_at(d, a) == BLOCK_MAGIC
            && u16_at(d, a + 4) <= BLOCK_VERSION
            && u16_at(d, a + 6) & FLAG_SEALED != 0
            && (HEADER..=AREA_SIZE).contains(&len)
            && checksum(&d[a..a + len]) == u32_at(d, a + 24)
            && u32_at(d, a + 16) == trainer
            && u32_at(d, a + 12) == counter;
        let generation = u32_at(d, a + 8);
        // the higher generation; area 0 on a tie (save_block.cpp's `>`)
        if usable && best.is_none_or(|(g, _, _)| generation > g) {
            best = Some((generation, area, len));
        }
    }
    best.map(|(_, area, len)| (area, len))
}

/// FNV-1a (32-bit) over a block's used bytes with its checksum field (bytes 24–27) as 0.
fn checksum(block: &[u8]) -> u32 {
    block.iter().enumerate().fold(0x811C_9DC5u32, |h, (i, &b)| {
        let b = if (24..28).contains(&i) { 0 } else { b };
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// Test saves: a save with a game for `trainer` whose block's copy in area 0 holds `records`
/// (this crate's tests, and other crates' with the feature `test-saves`: capi's Pocket link).
#[cfg(any(test, feature = "test-saves"))]
pub mod test_saves {
    use super::*;

    /// A save with one main copy holding a game (counter 5), and, when `records` is Some, our
    /// block's copy in area 0 with those records.
    pub fn save(trainer: u32, records: Option<&[(u16, u16, &[u8])]>) -> Vec<u8> {
        let mut d = vec![0xFFu8; AREAS[1] + AREA_SIZE];
        let c = MAIN[0];
        d[c + PLAYER + 4..c + PLAYER + 6].copy_from_slice(&0x0150u16.to_le_bytes());
        d[c + PLAYER + 0x1F] = 0x15;
        d[c + TRAINER..c + TRAINER + 4].copy_from_slice(&trainer.to_le_bytes());
        d[c + COUNTER..c + COUNTER + 4].copy_from_slice(&5u32.to_le_bytes());
        if let Some(records) = records {
            write_block(&mut d, 0, 1, trainer, records);
        }
        d
    }

    /// Our block's copy in `area` (generation `generation`, counter 5) with `records`.
    pub fn write_block(
        d: &mut [u8],
        area: usize,
        generation: u32,
        trainer: u32,
        records: &[(u16, u16, &[u8])],
    ) {
        let a = AREAS[area];
        let mut body = Vec::new();
        for &(id, version, data) in records {
            body.extend_from_slice(&id.to_le_bytes());
            body.extend_from_slice(&version.to_le_bytes());
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(data);
            while body.len() % 4 != 0 {
                body.push(0);
            }
        }
        let len = HEADER + body.len();
        let mut h = vec![0u8; HEADER];
        h[0..4].copy_from_slice(&BLOCK_MAGIC.to_le_bytes());
        h[4..6].copy_from_slice(&1u16.to_le_bytes());
        h[6..8].copy_from_slice(&FLAG_SEALED.to_le_bytes());
        h[8..12].copy_from_slice(&generation.to_le_bytes());
        h[12..16].copy_from_slice(&5u32.to_le_bytes());
        h[16..20].copy_from_slice(&trainer.to_le_bytes());
        h[20..24].copy_from_slice(&(len as u32).to_le_bytes());
        d[a..a + HEADER].copy_from_slice(&h);
        d[a + HEADER..a + len].copy_from_slice(&body);
        let sum = checksum(&d[a..a + len]);
        d[a + 24..a + 28].copy_from_slice(&sum.to_le_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::test_saves::{save, write_block};
    use super::*;
    use crate::tie::RECORD_VERSION;

    #[test]
    fn a_blank_or_short_save_has_no_game() {
        assert_eq!(SaveSays::read(&[]), SaveSays::NoGame);
        assert_eq!(SaveSays::read(&vec![0xFF; 512 << 10]), SaveSays::NoGame);
        assert_eq!(SaveSays::read(&save(1, None)[..0x4B000]), SaveSays::NoGame);
        assert!(SaveBlock::of(&[]).is_none());
    }

    #[test]
    fn a_game_without_our_record() {
        assert_eq!(SaveSays::read(&save(0xABCD, None)), SaveSays::Game { trainer: 0xABCD, tie: None });
        let settings_only = save(0xABCD, Some(&[(2, 1, &[0, 0, 0, 0, 0, 0, 0, 0])]));
        assert_eq!(SaveSays::read(&settings_only), SaveSays::Game { trainer: 0xABCD, tie: None });
    }

    #[test]
    fn the_tie_is_read_from_the_copy_in_use() {
        let tie = Tie::of(b"store", 3, 2);
        let rec = tie.to_record();
        let d = save(0xABCD, Some(&[(1, 1, &[7; 6]), (2, 1, &[0; 8]), (3, RECORD_VERSION, &rec)]));
        assert_eq!(SaveSays::read(&d), SaveSays::Game { trainer: 0xABCD, tie: Some(tie) });
        // another game's block, a block out of step with the main save, a broken checksum: no tie
        let other = save(0xABCD, Some(&[(3, RECORD_VERSION, &rec)]));
        let mut d2 = other.clone();
        d2[AREAS[0] + 16] ^= 1;
        assert_eq!(SaveSays::read(&d2), SaveSays::Game { trainer: 0xABCD, tie: None });
        let mut d3 = other.clone();
        d3[AREAS[0] + 12] ^= 1;
        assert_eq!(SaveSays::read(&d3), SaveSays::Game { trainer: 0xABCD, tie: None });
        let mut d4 = other;
        d4[AREAS[0] + HEADER + 9] ^= 1;
        assert_eq!(SaveSays::read(&d4), SaveSays::Game { trainer: 0xABCD, tie: None });
    }

    #[test]
    fn every_record_is_read_in_its_order() {
        let d = save(0xABCD, Some(&[(1, 1, &[7; 6]), (2, 1, &[1, 0, 0, 0, 0, 0, 0, 0]), (9, 4, &[])]));
        let s = SaveBlock::of(&d).unwrap();
        assert_eq!((s.main_copy, s.trainer, s.counter, s.area()), (0, 0xABCD, 5, Some(0)));
        let ids: Vec<(u16, u16, usize)> = s.records().map(|r| (r.id, r.version, r.data.len())).collect();
        assert_eq!(ids, [(1, 1, 6), (2, 1, 8), (9, 4, 0)]);
        assert_eq!(s.record(2).unwrap().data[0], 1);
        assert_eq!(s.record(3), None);
    }

    #[test]
    fn the_newer_block_copy_is_used_and_area_0_wins_a_tie() {
        let mut d = save(0xABCD, Some(&[(2, 1, &[1; 8])]));
        write_block(&mut d, 1, 2, 0xABCD, &[(2, 1, &[2; 8])]);
        assert_eq!(SaveBlock::of(&d).unwrap().area(), Some(1));
        write_block(&mut d, 1, 1, 0xABCD, &[(2, 1, &[2; 8])]);
        assert_eq!(SaveBlock::of(&d).unwrap().area(), Some(0), "equal generations: area 0");
    }

    #[test]
    fn a_blank_second_main_copy_is_not_the_newer_one() {
        // copy 1 is all 0xFF (counter 0xFFFFFFFF) but holds no game: copy 0 is in use
        let d = save(0x1234, None);
        assert_eq!(main_in_use(&d), Some(0));
    }

    #[test]
    fn a_block_may_fill_its_area_and_no_more() {
        let big = vec![0u8; AREA_SIZE - HEADER - 8];
        let mut d = save(9, Some(&[(7, 1, &big)]));
        assert_eq!(SaveBlock::of(&d).unwrap().record(7).unwrap().data.len(), big.len());
        let (a, past) = (AREAS[0], AREA_SIZE + 4);
        d[a + 20..a + 24].copy_from_slice(&(past as u32).to_le_bytes());
        let sum = checksum(&d[a..a + past]);
        d[a + 24..a + 28].copy_from_slice(&sum.to_le_bytes());
        assert_eq!(SaveBlock::of(&d).unwrap().area(), None);
    }

    /// Every byte of the record list changed (the checksum put right, so the list is read):
    /// never a panic.
    #[test]
    fn a_damaged_record_list_never_panics() {
        let tie = Tie::of(b"store", 3, 2);
        let d = save(9, Some(&[(2, 1, &[0; 8]), (3, RECORD_VERSION, &tie.to_record())]));
        let a = AREAS[0];
        let len = u32_at(&d, a + 20) as usize;
        for at in a + HEADER..a + len {
            for v in [0x00, 0x01, 0x7F, 0xFF] {
                let mut bad = d.clone();
                bad[at] = v;
                let sum = checksum(&bad[a..a + len]);
                bad[a + 24..a + 28].copy_from_slice(&sum.to_le_bytes());
                let _ = SaveSays::read(&bad);
                let _ = SaveBlock::of(&bad).map(|s| s.records().count());
            }
        }
    }
}
