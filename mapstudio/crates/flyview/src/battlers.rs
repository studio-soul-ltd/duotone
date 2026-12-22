//! Pokémon's battle pictures read from the ROM in place, for the Pocket Dimension's island
//! (docs/POCKET_DIMENSION.md Q23: billboards of battle sprites, read at run time, never stored).
//!
//! The battle sprites live in the archive `a/0/0/4`, 20 files per species at `20 × species + k`
//! (docs/SPRITES.md "Files"; `tools/data/pokegra.py` is the full codec). Two are read here:
//!
//! - `k = 0`, the front **still**: an NCGR, LZ11-compressed, 96 × 96 pixels at 4 bits a pixel,
//!   its 8 × 8 tiles in the order of the four hardware objects the game draws it with (64 × 64,
//!   32 × 64, 64 × 32, 32 × 32: [`STILL_BLOCKS`]);
//! - `k = 18`, the normal **palette**: an NCLR of 16 BGR555 colours, colour 0 see-through.
//!
//! In a Duotone build #650–721 are our fan sprites at the same places (docs/SPRITE_AI.md), so
//! they come out of the same code. The base ROM has 649 species: what lies at `20 × 650` and
//! after there is the Egg, cutscene pictures and forms, so a caller on the base ROM must not ask
//! for species past 649 (a store can't hold one there). Alternate forms (their own pictures,
//! found through the reader's form table) are not read yet: a form shows its species' picture.
//!
//! A picture comes out **cut to its drawn pixels** ([`trim`]): the still sits somewhere in its
//! 96 × 96 box, and the card stands on the picture's bottom edge, so the bottom row of drawn
//! pixels must be the feet.

use crate::model::Texture;
use ndsfs::{NarcView, Rom};

/// The battle sprites' archive.
pub const ARCHIVE: &str = "a/0/0/4";

/// Files per species in [`ARCHIVE`].
pub const FILES_PER_SPECIES: usize = 20;

/// The still's file within a species' 20 (front).
pub const STILL: usize = 0;

/// The normal palette's file within a species' 20.
pub const PALETTE: usize = 18;

/// The still's side, pixels.
pub const STILL_SIZE: usize = 96;

/// The still's tiles come in these blocks (x, y, width, height, pixels), each block's tiles row
/// by row: the hardware objects' order (`tools/data/pokegra.py` `STILL_BLOCKS[96]`).
pub const STILL_BLOCKS: [(usize, usize, usize, usize); 4] =
    [(0, 0, 64, 64), (64, 0, 32, 64), (0, 64, 64, 32), (64, 64, 32, 32)];

/// The battle pictures of a ROM, read in place.
pub struct BattleSprites<'a> {
    narc: NarcView<'a>,
}

impl<'a> BattleSprites<'a> {
    /// Opens the archive (nothing is decoded until [`BattleSprites::front`] asks).
    pub fn read<B: AsRef<[u8]>>(rom: &'a Rom<B>) -> Result<BattleSprites<'a>, String> {
        let narc = rom.narc_view(ARCHIVE).map_err(|e| format!("{ARCHIVE}: {e}"))?;
        Ok(BattleSprites { narc })
    }

    /// Species `species`'s front still, cut to its drawn pixels; `None` when the files aren't
    /// there or don't read as a still and a palette (or nothing is drawn).
    pub fn front(&self, species: u16) -> Option<Texture> {
        let base = species as usize * FILES_PER_SPECIES;
        let still = lz11(self.narc.file(base + STILL)?)?;
        let colours = palette(self.narc.file(base + PALETTE)?)?;
        let pixels = still_pixels(&still)?;
        let mut rgba = vec![0u8; STILL_SIZE * STILL_SIZE * 4];
        for (i, &p) in pixels.iter().enumerate() {
            if p != 0 {
                let [r, g, b] = colours[p as usize];
                rgba[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, 255]);
            }
        }
        let full =
            Texture { name: format!("pokemon {species}"), width: STILL_SIZE, height: STILL_SIZE, rgba };
        trim(&full)
    }
}

/// Decompresses LZ11 (the DS's LZ77 variant with three length forms; `tools/data/pokegra.py`
/// `lz11_decompress`). `None` on anything that isn't whole LZ11 data.
pub fn lz11(d: &[u8]) -> Option<Vec<u8>> {
    if *d.first()? != 0x11 {
        return None;
    }
    let mut n = d.get(1..4)?.iter().rev().fold(0usize, |a, &b| a << 8 | b as usize);
    let mut i = 4;
    if n == 0 {
        n = u32::from_le_bytes(d.get(4..8)?.try_into().ok()?) as usize;
        i = 8;
    }
    // a still is 4,608 bytes and a sheet 16,384: anything far bigger is not a sprite
    if n > 1 << 20 {
        return None;
    }
    let mut o = Vec::with_capacity(n);
    while o.len() < n {
        let flags = *d.get(i)?;
        i += 1;
        for bit in 0..8 {
            if o.len() >= n {
                break;
            }
            if flags & (0x80 >> bit) == 0 {
                o.push(*d.get(i)?);
                i += 1;
                continue;
            }
            let a = *d.get(i)? as usize;
            let b = |k: usize| d.get(i + k).map(|&x| x as usize);
            let (length, dist) = match a >> 4 {
                0 => {
                    let r = ((a & 15) << 4 | b(1)? >> 4) + 0x11;
                    let dist = ((b(1)? & 15) << 8 | b(2)?) + 1;
                    i += 3;
                    (r, dist)
                }
                1 => {
                    let r = ((a & 15) << 12 | b(1)? << 4 | b(2)? >> 4) + 0x111;
                    let dist = ((b(2)? & 15) << 8 | b(3)?) + 1;
                    i += 4;
                    (r, dist)
                }
                t => {
                    let dist = ((a & 15) << 8 | b(1)?) + 1;
                    i += 2;
                    (t + 1, dist)
                }
            };
            if dist > o.len() {
                return None;
            }
            for _ in 0..length {
                o.push(o[o.len() - dist]);
            }
        }
    }
    o.truncate(n);
    Some(o)
}

/// Finds a Nitro section by its magic (written backwards in the file, e.g. `RAHC`).
pub(crate) fn section(file: &[u8], magic: &[u8; 4]) -> Option<usize> {
    file.windows(4).position(|w| w == magic)
}

/// A still NCGR's pixels (palette numbers 0–15), row by row, 96 × 96. Its character section
/// declares 8-bit sizes (docs/SPRITES.md "Codec notes"), so the data is taken as 4-bit tiles,
/// as many as a still holds.
fn still_pixels(ncgr: &[u8]) -> Option<Vec<u8>> {
    let c = section(ncgr, b"RAHC")?;
    let data = ncgr.get(c + 32..c + 32 + STILL_SIZE * STILL_SIZE / 2)?;
    let mut out = vec![0u8; STILL_SIZE * STILL_SIZE];
    let mut tile = 0;
    for (bx, by, bw, bh) in STILL_BLOCKS {
        for ty in 0..bh / 8 {
            for tx in 0..bw / 8 {
                for k in 0..64 {
                    let byte = data[tile * 32 + k / 2];
                    let v = if k % 2 == 1 { byte >> 4 } else { byte & 15 };
                    out[(by + ty * 8 + k / 8) * STILL_SIZE + bx + tx * 8 + k % 8] = v;
                }
                tile += 1;
            }
        }
    }
    Some(out)
}

/// An NCLR's first 16 colours as 8-bit RGB (× 255 / 31, rounded down, as the Python tools).
pub(crate) fn palette(nclr: &[u8]) -> Option<[[u8; 3]; 16]> {
    let t = section(nclr, b"TTLP")?;
    let off = u32::from_le_bytes(nclr.get(t + 20..t + 24)?.try_into().ok()?) as usize;
    let mut out = [[0u8; 3]; 16];
    for (i, c) in out.iter_mut().enumerate() {
        let at = t + 8 + off + 2 * i;
        let v = u16::from_le_bytes(nclr.get(at..at + 2)?.try_into().ok()?);
        let f = |x: u16| ((x & 31) as u32 * 255 / 31) as u8;
        *c = [f(v), f(v >> 5), f(v >> 10)];
    }
    Some(out)
}

/// `t` cut to the box round its drawn (not see-through) pixels; `None` when nothing is drawn.
pub fn trim(t: &Texture) -> Option<Texture> {
    let drawn = |x: usize, y: usize| t.rgba[(y * t.width + x) * 4 + 3] > 0;
    let rows: Vec<usize> = (0..t.height).filter(|&y| (0..t.width).any(|x| drawn(x, y))).collect();
    let cols: Vec<usize> = (0..t.width).filter(|&x| (0..t.height).any(|y| drawn(x, y))).collect();
    let (&y0, &y1, &x0, &x1) = (rows.first()?, rows.last()?, cols.first()?, cols.last()?);
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in y0..=y1 {
        let row = (y * t.width + x0) * 4;
        rgba.extend_from_slice(&t.rgba[row..row + w * 4]);
    }
    Some(Texture { name: t.name.clone(), width: w, height: h, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lz11_reads_literals_and_each_kind_of_copy() {
        // "abc" then a short copy (length 4, distance 3) = "abcabca"
        let short = [0x11, 7, 0, 0, 0b0001_0000, b'a', b'b', b'c', 0x30, 0x02];
        assert_eq!(lz11(&short).unwrap(), b"abcabca");
        // "ab" then a medium copy: kind 0, length (0 << 4 | 0) + 0x11 = 17, distance 2
        let mut d = vec![0x11, 19, 0, 0, 0b0010_0000, b'a', b'b', 0x00, 0x00, 0x01];
        assert_eq!(lz11(&d).unwrap(), b"abababababababababa");
        // a long copy: kind 1, length 0x111 = 273 from one byte back
        d = vec![0x11, 0x12, 0x01, 0, 0b0100_0000, b'z', 0x10, 0x00, 0x00, 0x00];
        assert_eq!(lz11(&d).unwrap(), vec![b'z'; 274]);
        // broken: not LZ11, a copy from before the start, cut short
        // a file too short for its header: nothing (not a panic)
        for short in [&[][..], &[0x11], &[0x11, 4], &[0x11, 4, 0], &[0x11, 0, 0, 0, 1]] {
            assert!(lz11(short).is_none(), "{short:?}");
        }
        assert!(lz11(&[0x10, 1, 0, 0, 0, 1]).is_none());
        assert!(lz11(&[0x11, 4, 0, 0, 0x80, 0x30, 0x05]).is_none());
        assert!(lz11(&[0x11, 9, 0, 0, 0, b'a']).is_none());
    }

    #[test]
    fn a_still_is_laid_out_in_its_four_blocks() {
        // a still whose every tile is filled with its own number (mod 16): the first tile of the
        // second block (64 × 64 = 64 tiles in) sits at x 64, y 0
        let mut ncgr = b"RAHC".to_vec();
        ncgr.resize(32, 0);
        for tile in 0..144u8 {
            ncgr.extend(std::iter::repeat_n((tile % 16) * 0x11, 32));
        }
        let px = still_pixels(&ncgr).unwrap();
        assert_eq!(px[0], 0);
        assert_eq!(px[8], 1, "the first block's second tile");
        assert_eq!(px[64], 64 % 16, "the second block starts at x 64");
        assert_eq!(px[64 * STILL_SIZE], (64 + 32) % 16, "the third block starts at y 64");
        assert_eq!(px[64 * STILL_SIZE + 64], (64 + 32 + 32) % 16, "the fourth at (64, 64)");
        // too short: no still
        assert!(still_pixels(&ncgr[..1000]).is_none());
    }

    #[test]
    fn trimming_keeps_only_the_drawn_box() {
        let mut t = Texture { name: "t".into(), width: 8, height: 8, rgba: vec![0; 256] };
        for (x, y) in [(2, 3), (5, 6)] {
            t.rgba[(y * 8 + x) * 4 + 3] = 255;
        }
        let c = trim(&t).unwrap();
        assert_eq!((c.width, c.height), (4, 4));
        assert_eq!(c.rgba[3], 255);
        assert_eq!(c.rgba[(3 * 4 + 3) * 4 + 3], 255);
        assert!(trim(&Texture { rgba: vec![0; 256], ..t }).is_none());
    }

    /// The base ROM from `DUOTONE_ROM` (`None`: the test is skipped).
    fn rom() -> Option<Rom> {
        let path = std::env::var_os("DUOTONE_ROM")?;
        Rom::open(std::path::Path::new(&path)).ok()
    }

    #[test]
    fn reads_battle_pictures_from_the_rom() {
        let Some(rom) = rom() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let sprites = BattleSprites::read(&rom).unwrap();
        // every species of the base game reads, and fits its box
        for species in 1..=649 {
            let t = sprites.front(species).unwrap_or_else(|| panic!("species {species}"));
            assert!(t.width <= STILL_SIZE && t.height <= STILL_SIZE && t.width > 8 && t.height > 8);
        }
        // Pikachu: cut to its drawn pixels, the bottom row drawn (its feet)
        let p = sprites.front(25).unwrap();
        assert!(p.width < 80 && p.height < 80, "{}x{}", p.width, p.height);
        let bottom = &p.rgba[(p.height - 1) * p.width * 4..];
        assert!(bottom.chunks(4).any(|px| px[3] == 255));
    }
}
