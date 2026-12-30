//! The DS's 2D graphics files ("Nitro"): tiles (NCGR), palettes (NCLR), screens (NSCR) and the map's
//! sprites (BTX0, a texture set; [`Frames`] has its own header's shape). Each of the first three is a
//! 16-byte header, then blocks: a 4-letter tag stored backwards ("RAHC" for CHAR), its size, its
//! content. Every read is checked: a file that says something untrue is an `Err`. New code reads these
//! files here; [`crate::icons`] still has its own reader (its card: move it onto this one).

/// The largest file we unpack (the game's screen graphics are under 100 KB).
const MOST_UNPACKED: usize = 4 << 20;

fn cut_short() -> String {
    "the file is cut short".into()
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, String> {
    // Rust note: `first_chunk::<2>()` gives the first 2 bytes as an array, or `None` if there are fewer.
    b.get(at..).and_then(|b| b.first_chunk()).map(|b| u16::from_le_bytes(*b)).ok_or_else(cut_short)
}

fn u32_at(b: &[u8], at: usize) -> Result<usize, String> {
    b.get(at..).and_then(|b| b.first_chunk()).map(|b| u32::from_le_bytes(*b) as usize).ok_or_else(cut_short)
}

/// `len` bytes from `at`.
fn piece(b: &[u8], at: usize, len: usize) -> Result<&[u8], String> {
    b.get(at..).and_then(|b| b.get(..len)).ok_or_else(cut_short)
}

/// A Nitro file's block: its tag, and all of it with its 8-byte head.
type Block<'a> = (&'a [u8], &'a [u8]);

pub(crate) fn blocks(file: &[u8]) -> Result<Vec<Block<'_>>, String> {
    let mut at = u16_at(file, 12)? as usize;
    let count = u16_at(file, 14)?;
    let mut out = Vec::new();
    for _ in 0..count {
        let size = u32_at(file, at + 4)?;
        if size < 8 {
            return Err("a block smaller than its head".into());
        }
        let block = piece(file, at, size)?;
        out.push((&block[..4], block));
        at += size;
    }
    Ok(out)
}

fn block<'a>(file: &'a [u8], tag: &str) -> Result<&'a [u8], String> {
    let found = blocks(file)?.into_iter().find(|(t, _)| *t == tag.as_bytes());
    found.map(|(_, block)| block).ok_or_else(|| format!("the file has no {tag} block"))
}

/// The file without its packing, if it has one: LZ10 (first byte 0x10) or LZ11 (0x11); a Nitro
/// file starts with an R. After the size comes a flag byte per 8 items, high bit first: 0 = a plain
/// byte, 1 = a copy of what stands up to 4,096 bytes back.
pub(crate) fn unpacked(file: &[u8]) -> Result<Vec<u8>, String> {
    let long_copies = match file.first() {
        Some(0x10) => false,
        Some(0x11) => true,
        _ => return Ok(file.to_vec()),
    };
    let size = u32_at(file, 0)? >> 8;
    if size > MOST_UNPACKED {
        return Err(format!("{size} bytes unpacked: too many for a screen's graphics"));
    }
    let mut bytes = file[4..].iter().map(|&b| b as usize);
    let mut next = || bytes.next().ok_or_else(cut_short);
    let mut out = Vec::with_capacity(size);
    while out.len() < size {
        let flags = next()?;
        for bit in (0..8).rev() {
            if out.len() >= size {
                break;
            }
            if flags >> bit & 1 == 0 {
                out.push(next()? as u8);
                continue;
            }
            // the copy's length stands in its first bytes' bits, the last 12 say how far back
            let first = next()?;
            let (length, high) = match (long_copies, first >> 4) {
                (false, n) => (n + 3, first),
                (true, 0) => {
                    let second = next()?;
                    (((first & 15) << 4 | second >> 4) + 0x11, second)
                }
                (true, 1) => {
                    let (second, third) = (next()?, next()?);
                    (((first & 15) << 12 | second << 4 | third >> 4) + 0x111, third)
                }
                (true, n) => (n + 1, first),
            };
            let back = ((high & 15) << 8 | next()?) + 1;
            let from = out.len().checked_sub(back).ok_or("a copy from before the start")?;
            for i in 0..length {
                out.push(out[from + i]);
            }
        }
    }
    out.truncate(size);
    Ok(out)
}

/// A palette file's colours as 0xAARRGGBB (up to the 256 that 16 rows of 16 can name); the first is
/// clear, as on the DS.
pub(crate) fn palette(file: &[u8]) -> Result<Vec<u32>, String> {
    let b = block(file, "TTLP")?;
    let (size, start) = (u32_at(b, 0x10)?, u32_at(b, 0x14)?);
    colours_of(piece(b, 8 + start, size)?)
}

fn colours_of(colours: &[u8]) -> Result<Vec<u32>, String> {
    let mut out: Vec<u32> =
        colours.as_chunks::<2>().0.iter().take(256).map(|c| shown(u16::from_le_bytes(*c))).collect();
    *out.first_mut().ok_or("an empty palette")? = 0;
    Ok(out)
}

/// A 15-bit colour as the emulator shows it: 5 bits to 6 (as the DS's screen does) to 8, so white is
/// 251. (`icons.rs` spreads the 5 bits to 255, as tools/gen_battle_data.py does: the icon files players
/// have are made that way. Beside each other the two whites differ.)
fn shown(colour: u16) -> u32 {
    let wide = |five: u16| {
        let six = u32::from(five & 31) * 2;
        six << 2 | six >> 4
    };
    0xFF00_0000 | wide(colour) << 16 | wide(colour >> 5) << 8 | wide(colour >> 10)
}

/// A tile file: 8 x 8 pixels a tile. Of 16 colours: 4 bits a pixel, the left one in the low half. Of 256: a
/// byte each, and its number is the whole palette's (such a tile has no row).
pub(crate) struct Tiles {
    data: Vec<u8>,
    of_256: bool,
}

impl Tiles {
    pub(crate) fn parse(file: Vec<u8>) -> Result<Tiles, String> {
        let b = block(&file, "RAHC")?;
        let of_256 = match u32_at(b, 0x0C)? {
            3 => false,
            4 => true,
            other => return Err(format!("{other} is no depth of a tile")),
        };
        if u32_at(b, 0x14)? & 1 != 0 {
            return Err("a picture stored row by row isn't read".into());
        }
        let (size, start) = (u32_at(b, 0x18)?, u32_at(b, 0x1C)?);
        Ok(Tiles { data: piece(b, 8 + start, size)?.to_vec(), of_256 })
    }

    /// Whether a pixel names one of 256 colours, not one of its row's 16.
    pub(crate) fn of_256(&self) -> bool {
        self.of_256
    }

    /// The same with its first `skip` tiles left out: number 0 is the one after them.
    pub(crate) fn from(mut self, skip: usize) -> Tiles {
        // Rust note: `drain` takes a range out of a vector; past its end nothing is left, not a panic.
        let tile = if self.of_256 { 64 } else { 32 };
        self.data.drain(..self.data.len().min(skip.saturating_mul(tile)));
        self
    }

    /// The palette number at (`x`, `y`) of a tile (both 0–7).
    fn number(&self, tile: usize, x: usize, y: usize) -> Result<u8, String> {
        let at = tile * 64 + y * 8 + x;
        let number = if self.of_256 { self.data.get(at).copied() } else { half_byte(&self.data, at) };
        number.ok_or_else(|| format!("no tile {tile}"))
    }
}

/// The 4-bit number `n` of `data`: two to a byte, the first in the low half.
fn half_byte(data: &[u8], n: usize) -> Option<u8> {
    data.get(n / 2).map(|two| if n % 2 == 1 { two >> 4 } else { two & 15 })
}

/// The pictures of someone who walks on the map: a texture set (BTX0) of 16-colour pictures, all in one
/// palette, in the order the game counts them (Nate and Rosa: 0-11 walking, 12-23 running).
pub(crate) struct Frames {
    /// of every picture
    pub(crate) wide: usize,
    pub(crate) high: usize,
    pictures: Vec<Vec<u8>>,
    pub(crate) palette: Vec<u32>,
}

impl Frames {
    pub(crate) fn parse(file: &[u8]) -> Result<Frames, String> {
        if !file.starts_with(b"BTX0") {
            return Err("no texture set".into());
        }
        let set = file.get(u32_at(file, 16)?..).ok_or_else(cut_short)?;
        if !set.starts_with(b"TEX0") {
            return Err("a texture set without textures".into());
        }
        let (pixels, colours) = (u32_at(set, 0x14)?, u32_at(set, 0x38)?);
        // one palette's 16 colours: every picture has the same
        let palettes = entries(set, u16_at(set, 0x34)? as usize)?;
        let [first] = palettes[..] else { return Err(format!("{} palettes, not one", palettes.len())) };
        let first = colours + u16_at(first, 0)? as usize * 8;
        let palette = colours_of(piece(set, first, 32)?)?;

        let (mut size, mut pictures) = (None, Vec::new());
        for entry in entries(set, u16_at(set, 0x0E)? as usize)? {
            // bits 4-6 and 7-9 the size (8 << n), 10-12 the kind (3 = 16 colours), 13 number 0 is clear
            let (at, how) = (u16_at(entry, 0)? as usize * 8, u16_at(entry, 2)?);
            if how >> 10 & 15 != 0b1011 {
                return Err("a texture that isn't of 16 colours with a clear one isn't read".into());
            }
            let own = (8usize << (how >> 4 & 7), 8usize << (how >> 7 & 7));
            if *size.get_or_insert(own) != own {
                return Err("textures of different sizes".into());
            }
            pictures.push(piece(set, pixels + at, own.0 * own.1 / 2)?.to_vec());
        }
        let (wide, high) = size.ok_or("a texture set without textures")?;
        Ok(Frames { wide, high, pictures, palette })
    }

    /// The palette number at a pixel of picture `n`.
    pub(crate) fn number(&self, n: usize, x: usize, y: usize) -> Result<u8, String> {
        let picture = self.pictures.get(n).ok_or_else(|| format!("no picture {n}"))?;
        if x >= self.wide {
            return Err(format!("({x}, {y}) is outside picture {n}"));
        }
        half_byte(picture, y * self.wide + x).ok_or_else(|| format!("({x}, {y}) is outside picture {n}"))
    }
}

/// What a texture set's list at `at` holds: how many, a search tree (not needed: they are taken in order),
/// then each one's bytes, all equally long.
fn entries(set: &[u8], at: usize) -> Result<Vec<&[u8]>, String> {
    let list = set.get(at..).ok_or_else(cut_short)?;
    let count = *list.get(1).ok_or_else(cut_short)? as usize;
    let first = u16_at(list, 6)? as usize;
    let each = u16_at(list, first)? as usize;
    (0..count).map(|i| piece(list, first + 4 + i * each, each)).collect()
}

/// Which tile stands where: rows of screen entries (bits 0–9 the tile, 10 flipped sideways, 11
/// upside down, 12–15 the palette row).
pub(crate) struct Layout {
    pub(crate) wide: usize,
    pub(crate) high: usize,
    entries: Vec<u16>,
}

impl Layout {
    /// From a screen file.
    pub(crate) fn screen(file: &[u8]) -> Result<Layout, String> {
        let b = block(file, "NRCS")?;
        let (wide, high) = (u16_at(b, 8)? as usize / 8, u16_at(b, 10)? as usize / 8);
        let entries = piece(b, 20, wide * high * 2)?;
        let entries = entries.as_chunks::<2>().0.iter().map(|e| u16::from_le_bytes(*e)).collect();
        Ok(Layout { wide, high, entries })
    }

    /// From the list's own rows.
    pub(crate) fn rows(rows: &[Vec<u16>]) -> Result<Layout, String> {
        let wide = rows.first().map_or(0, Vec::len);
        if rows.iter().any(|r| r.len() != wide) {
            return Err("the map's rows aren't equally long".into());
        }
        Ok(Layout { wide, high: rows.len(), entries: rows.concat() })
    }

    /// Tiles that follow each other, `wide` to a row (how the game keeps an icon).
    pub(crate) fn grid(first: u16, wide: u16, high: u16) -> Layout {
        let entries = (0..wide as usize * high as usize).map(|i| first.wrapping_add(i as u16)).collect();
        Layout { wide: wide as usize, high: high as usize, entries }
    }

    /// The palette number and row at a pixel of the laid-out tiles.
    pub(crate) fn pixel(&self, tiles: &Tiles, x: usize, y: usize) -> Result<(u8, u8), String> {
        if x >= self.wide * 8 || y >= self.high * 8 {
            return Err(format!("({x}, {y}) is outside the tiles laid out"));
        }
        let entry = self.entries[y / 8 * self.wide + x / 8];
        let turned = |at: usize, bit: u16| if entry & bit != 0 { 7 - at % 8 } else { at % 8 };
        let number = tiles.number(entry as usize & 1023, turned(x, 1 << 10), turned(y, 1 << 11))?;
        Ok((number, (entry >> 12) as u8))
    }
}
