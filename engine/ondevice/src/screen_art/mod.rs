//! The game's screen parts and fonts, read from the player's own ROM while the app runs (nothing
//! is written to disk): tiles, buttons, icons and letters for the app's own menus
//! (docs/UI_LOOK_BUILD.md).
//!
//! ```text
//! let art = ScreenArt::open(Duotone.nds);   // never fails: see missing()
//! art.part("xmenu.tile", Some((252, 50)), &[("face", 0xFF21_5A9C)])   // Err says what's wrong with the question
//! art.glyph(Face::Words, 'A')
//! ```
//!
//! What a part is stands in `src/ui/parts.json` (compiled in): which files of the ROM, which tiles,
//! which rectangle, where it stretches, and a checksum of its colours and palette numbers. Numbers only: no
//! pixel of the game's is in this repository.
//!
//! **The promise**: a part or a font is either exactly the picture the list was made from, or it is
//! in [`ScreenArt::missing`] with the reason. A cut-off, damaged or different ROM never gives a
//! wrong picture and never panics (the tests damage a ROM in every place).
//!
//! A part made from one of the game's 3D models is an extra: a screen has something else to show
//! without it, so it is in [`ScreenArt::without`], not in `missing`.
//!
//! Inside: `font` (the game's font files), `model` (a still picture of a 3D model), this file (the list,
//! putting a part together, stretching and colouring it). The DS's tile, palette, screen and texture files are read by `crate::nitro`.

mod font;
mod model;
#[cfg(test)]
mod tests;
#[cfg(any(test, feature = "toy-rom"))]
pub mod toy;

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::Deserialize;
use serde::de::IgnoredAny;

use font::Font;
pub use font::{Face, Glyph};

use crate::nds::{Narc, Rom};
use crate::{nitro, png};

const LIST: &str = include_str!("../../../../src/ui/parts.json");
/// No picture is made wider or higher than this (a caller's mistake must not eat the memory).
const MOST: usize = 4096;

// ---- the list -----------------------------------------------------------------------------------
/// `src/ui/parts.json`. Its `_about` explains every field.
///
/// Rust note: `#[derive(Deserialize)]` writes the JSON reader for a struct; `deny_unknown_fields`
/// makes a misspelt field an error instead of silence.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(rename = "_about")]
    _about: IgnoredAny,
    fonts: Fonts,
    parts: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fonts {
    file: String,
    /// a checksum per [`Face`], of the font's file
    sums: [String; Face::ALL.len()],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// where it is in the ROM
    rom: InRom,
    /// x, y, width, height in the laid-out tiles (absent: all of them)
    rect: Option<[usize; 4]>,
    /// instead of `rect`: a picture of `size` put together from pieces
    size: Option<[usize; 2]>,
    #[serde(default)]
    copies: Vec<[usize; 7]>,
    #[serde(default)]
    clear: Vec<u8>,
    grow: Option<Grow>,
    #[serde(default)]
    roles: BTreeMap<String, Vec<u8>>,
    /// how the camera stands before a `model`
    camera: Option<model::Camera>,
    /// of the part at its own size ([`checksum`]); of a `model`: of its file
    sum: String,
    /// the mock-ups it was compared with (tests/screen_art_mac.rs)
    #[serde(default, rename = "mockups")]
    _mockups: IgnoredAny,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InRom {
    file: String,
    /// its tiles and their palette, or `texture`
    tiles: Option<usize>,
    palette: Option<usize>,
    /// instead of tiles: a file of pictures of someone on the map, and which of them, side by side
    texture: Option<usize>,
    #[serde(default)]
    pictures: Vec<usize>,
    /// instead of tiles: the file of a 3D model
    model: Option<usize>,
    /// the palette row (absent: each tile's own, from the screen)
    row: Option<u8>,
    /// how the tiles are laid out: one of these three
    screen: Option<usize>,
    map: Option<Vec<Vec<u16>>>,
    grid: Option<[u16; 3]>,
    /// tiles left out before number 0: a screen entry counts to 1023, a file may hold more
    #[serde(default)]
    skip: usize,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Grow {
    x: [usize; 2],
    y: [usize; 2],
    slant: Option<usize>,
}

// ---- reading ------------------------------------------------------------------------------------
/// The ROM's archives, each opened once.
struct Archives<'a> {
    rom: Result<&'a Rom, String>,
    open: HashMap<String, Result<Narc, String>>,
}

impl Archives<'_> {
    /// File `n` of the archive at `path`, unpacked.
    fn file(&mut self, path: &str, n: usize) -> Result<Vec<u8>, String> {
        // Rust note: `clone()` of a `Result<&Rom, String>` copies the reference, not the ROM.
        let rom = self.rom.clone()?;
        let archive = self
            .open
            .entry(path.to_string())
            .or_insert_with(|| rom.narc(path).map_err(|e| e.to_string()))
            .as_ref()
            .map_err(String::clone)?;
        if n >= archive.len() {
            return Err(format!("{path} has no file {n}"));
        }
        nitro::unpacked(archive.get(n))
    }
}

/// A part at its own size: a palette number per pixel (0 = see-through) and the palette.
struct Part {
    wide: usize,
    high: usize,
    numbers: Vec<u8>,
    /// 0xAARRGGBB; entry 0 is clear
    palette: Vec<u32>,
    /// 16, or 256 when its numbers are the whole palette's
    in_a_row: usize,
    grow: Option<Grow>,
    roles: BTreeMap<String, Vec<u8>>,
}

/// A finished picture: 0xAARRGGBB per pixel, rows top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub wide: usize,
    pub high: usize,
    pub pixels: Vec<u32>,
}

/// Every part and font of the list, ready to be asked for (from any thread).
#[derive(Default)]
pub struct ScreenArt {
    parts: BTreeMap<String, Part>,
    /// the parts that are pictures of a 3D model
    models: BTreeMap<String, Picture>,
    fonts: BTreeMap<Face, Font>,
    missing: BTreeMap<String, String>,
    without: BTreeMap<String, String>,
}

impl ScreenArt {
    /// Reads every part from the ROM file at `rom`. What can't be read is in [`ScreenArt::missing`].
    pub fn open(rom: &Path) -> ScreenArt {
        ScreenArt::read(LIST, rom)
    }

    fn read(list: &str, rom: &Path) -> ScreenArt {
        let mut art = ScreenArt::default();
        let list: List = match serde_json::from_str(list) {
            Ok(list) => list,
            Err(e) => {
                art.missing.insert("parts.json".into(), e.to_string());
                return art;
            }
        };
        let rom = Rom::open(rom).map_err(|e| e.to_string());
        let mut archives = Archives { rom: rom.as_ref().map_err(String::clone), open: HashMap::new() };
        for (face, sum) in Face::ALL.into_iter().zip(&list.fonts.sums) {
            let font = archives.file(&list.fonts.file, face as usize).and_then(|file| {
                same(sum, png::crc32(&[&file]))?;
                Font::parse(face, file)
            });
            match font {
                Ok(font) => _ = art.fonts.insert(face, font),
                Err(why) => _ = art.missing.insert(format!("font {face:?}"), why),
            }
        }
        for (name, entry) in list.parts {
            if let Some(file) = entry.rom.model {
                match read_model(&entry, file, &mut archives) {
                    Ok(picture) => _ = art.models.insert(name, picture),
                    Err(why) => _ = art.without.insert(name, why),
                }
                continue;
            }
            match read_part(entry, &mut archives) {
                Ok(part) => _ = art.parts.insert(name, part),
                Err(why) => _ = art.missing.insert(name, why),
            }
        }
        art
    }

    /// What couldn't be read, by name, with the reason. Empty = everything is there.
    pub fn missing(&self) -> &BTreeMap<String, String> {
        &self.missing
    }

    /// The 3D models that couldn't be read or drawn, with the reason: the screens do without them.
    pub fn without(&self) -> &BTreeMap<String, String> {
        &self.without
    }

    /// How many parts there are.
    pub fn count(&self) -> usize {
        self.parts.len() + self.models.len()
    }

    /// What it takes in memory.
    pub fn bytes(&self) -> usize {
        self.parts.values().map(|p| p.numbers.len() + 4 * p.palette.len()).sum::<usize>()
            + self.models.values().map(|p| 4 * p.pixels.len()).sum::<usize>()
            + self.fonts.values().map(Font::bytes).sum::<usize>()
    }

    /// The part at its own size, or stretched to `size` (as its `grow` says). `tones` = other
    /// colours for its roles (0xAARRGGBB). `Err` says what is wrong with the question, all of them
    /// slips in a screen's code: no such part, a role it hasn't got, a size it can't be made in.
    pub fn part(
        &self,
        name: &str,
        size: Option<(usize, usize)>,
        tones: &[(&str, u32)],
    ) -> Result<Picture, String> {
        if let Some(model) = self.models.get(name) {
            self.size(name, size)?;
            return match tones.first() {
                Some((role, _)) => Err(format!("{name} has no role {role}")),
                None => Ok(model.clone()),
            };
        }
        let part = self.named(name)?;
        let mut palette = part.palette.clone();
        for (role, tone) in tones {
            let numbers = part.roles.get(*role).ok_or_else(|| format!("{name} has no role {role}"))?;
            for &n in numbers {
                // (a role names a palette number: of 16, in whichever row the part's tiles use)
                for colour in palette.iter_mut().skip(n as usize).step_by(part.in_a_row) {
                    *colour = *tone;
                }
            }
        }
        let (wide, high) = self.size(name, size)?;
        let pixels = part.numbers_at(wide, high).map(|n| palette[n as usize]).collect();
        Ok(Picture { wide, high, pixels })
    }

    /// How big [`ScreenArt::part`]'s picture will be: `size`, or the part's own. `Err` as there.
    pub fn size(&self, name: &str, size: Option<(usize, usize)>) -> Result<(usize, usize), String> {
        let (own, stretches) = match self.models.get(name) {
            Some(model) => ((model.wide, model.high), None),
            None => self.named(name).map(|part| ((part.wide, part.high), Some(part)))?,
        };
        let Some((wide, high)) = size else { return Ok(own) };
        if (wide, high) == own || stretches.is_some_and(|part| part.can_be(wide, high)) {
            Ok((wide, high))
        } else {
            Err(format!("{name} ({} x {}) can't be made {wide} x {high}", own.0, own.1))
        }
    }

    fn named(&self, name: &str) -> Result<&Part, String> {
        let why = self.missing.get(name).or_else(|| self.without.get(name));
        self.parts.get(name).ok_or_else(|| match why {
            Some(why) => format!("{name} is missing: {why}"),
            None => format!("no part is called {name}"),
        })
    }

    /// One letter of a font. A character it doesn't have comes out as its question mark, as in the
    /// game; ₽, ▶ and ◀ are ours, in every font. `None` when the font is missing.
    pub fn glyph(&self, face: Face, letter: char) -> Option<Glyph> {
        self.fonts.get(&face)?.glyph(letter)
    }

    /// Whether the font has the letter: when not, [`ScreenArt::glyph`] gives its question mark.
    pub fn has_letter(&self, face: Face, letter: char) -> bool {
        self.fonts.get(&face).is_some_and(|font| font.has(letter))
    }

    /// For text the game draws itself: the letter's number in its font, and how far the next one is (the
    /// game's own table of widths, its font's CWDH block, says the same). `None` when the game hasn't got it.
    pub fn game_letter(&self, face: Face, letter: char) -> Option<(u16, u8)> {
        self.fonts.get(&face)?.game_letter(letter)
    }
}

/// `Err` unless `sum` (from the list) is the checksum `have`.
fn same(sum: &str, have: u32) -> Result<(), String> {
    let have = format!("{have:08x}");
    if sum == have {
        Ok(())
    } else {
        Err(format!("not the picture we know: checksum {have}, the list has {sum}"))
    }
}

/// Of what a part is made of: every pixel's colour (its bytes blue, green, red, alpha), then every
/// pixel's palette number. The numbers count too: where a palette has one colour twice, only they
/// tell which pixels a role recolours.
fn checksum(part: &Part) -> u32 {
    let colours: Vec<u8> =
        part.numbers.iter().flat_map(|&n| part.palette[n as usize].to_le_bytes()).collect();
    png::crc32(&[&colours, &part.numbers])
}

fn read_model(entry: &Entry, file: usize, archives: &mut Archives) -> Result<Picture, String> {
    let (Some(size), Some(camera)) = (entry.size, &entry.camera) else {
        return Err("the list must say a model's size and camera".into());
    };
    let file = archives.file(&entry.rom.file, file)?;
    // (of the file, not of the picture: fractions may round another way on another computer)
    same(&entry.sum, png::crc32(&[&file]))?;
    model::picture(&file, size, camera)
}

fn read_part(entry: Entry, archives: &mut Archives) -> Result<Part, String> {
    let part = from_rom(&entry, archives)?;
    let part = Part { grow: entry.grow, roles: entry.roles, ..part };
    if let Some(Grow { x, y, slant }) = &part.grow
        && (x[0] > x[1]
            || x[1] >= part.wide
            || y[0] > y[1]
            || y[1] >= part.high
            || slant.is_some_and(|s| s >= part.wide))
    {
        return Err("it stretches outside itself".into());
    }
    same(&entry.sum, checksum(&part))?;
    Ok(part)
}

/// Where a part's pixels come from: a surface of palette numbers.
enum Source {
    Tiles {
        tiles: nitro::Tiles,
        layout: nitro::Layout,
        palette: Vec<u32>,
        row: Option<u8>,
    },
    /// pictures side by side, each as often as the list names it
    Pictures {
        all: nitro::Frames,
        shown: Vec<usize>,
    },
}

impl Source {
    fn open(place: &InRom, archives: &mut Archives) -> Result<Source, String> {
        match (place.texture, place.tiles, place.palette) {
            (Some(texture), None, None) => {
                if (place.row, place.screen, &place.map, place.grid, place.skip)
                    != (None, None, &None, None, 0)
                {
                    return Err("a texture has no row, screen, map, grid or skip".into());
                }
                let all = nitro::Frames::parse(&archives.file(&place.file, texture)?)?;
                Ok(Source::Pictures { all, shown: place.pictures.clone() })
            }
            (None, Some(tiles), Some(palette)) if place.pictures.is_empty() => {
                let tiles = nitro::Tiles::parse(archives.file(&place.file, tiles)?)?.from(place.skip);
                let palette = nitro::palette(&archives.file(&place.file, palette)?)?;
                Ok(Source::Tiles { tiles, layout: layout(place, archives)?, palette, row: place.row })
            }
            _ => Err("the list must say tiles and palette, or texture and pictures".into()),
        }
    }

    fn size(&self) -> (usize, usize) {
        match self {
            Source::Tiles { layout, .. } => (layout.wide * 8, layout.high * 8),
            Source::Pictures { all, shown } => (all.wide * shown.len(), all.high),
        }
    }

    /// How many colours a palette row has here.
    fn in_a_row(&self) -> usize {
        if matches!(self, Source::Tiles { tiles, .. } if tiles.of_256()) { 256 } else { 16 }
    }

    /// The number at a pixel within its row, and the row.
    fn number(&self, x: usize, y: usize) -> Result<(u8, u8), String> {
        match self {
            Source::Tiles { tiles, layout, row, .. } => {
                let (n, own) = layout.pixel(tiles, x, y)?;
                Ok((n, row.unwrap_or(own)))
            }
            Source::Pictures { all, shown } => {
                let n = shown.get(x / all.wide).ok_or("outside the pictures")?;
                Ok((all.number(*n, x % all.wide, y)?, 0))
            }
        }
    }

    fn palette(&self) -> &[u32] {
        match self {
            Source::Tiles { palette, .. } => palette,
            Source::Pictures { all, .. } => &all.palette,
        }
    }
}

fn layout(place: &InRom, archives: &mut Archives) -> Result<nitro::Layout, String> {
    match (place.screen, &place.map, place.grid) {
        (Some(screen), None, None) => nitro::Layout::screen(&archives.file(&place.file, screen)?),
        (None, Some(rows), None) => nitro::Layout::rows(rows),
        (None, None, Some([first, wide, high])) => Ok(nitro::Layout::grid(first, wide, high)),
        _ => Err("the list must say one of screen, map and grid".into()),
    }
}

fn from_rom(entry: &Entry, archives: &mut Archives) -> Result<Part, String> {
    let source = Source::open(&entry.rom, archives)?;
    let in_a_row = source.in_a_row();
    let colours = source.palette().len();
    // the palette number at a place of the source
    let number = |x: usize, y: usize| -> Result<u8, String> {
        let (n, row) = source.number(x, y)?;
        if n == 0 || entry.clear.contains(&n) {
            return Ok(0);
        }
        let n = n as usize + in_a_row * row as usize;
        u8::try_from(n)
            .ok()
            .filter(|_| n < colours)
            .ok_or_else(|| format!("palette number {n} is past its palette"))
    };
    let (all_wide, all_high) = source.size();
    let whole = [0, 0, all_wide, all_high];
    let (size, copies) = match (entry.size, entry.rect) {
        (Some(size), None) => (size, entry.copies.clone()),
        (None, rect) => {
            let [x, y, w, h] = rect.unwrap_or(whole);
            ([w, h], vec![[x, y, w, h, 0, 0, 0]])
        }
        _ => return Err("the list must say rect or size, not both".into()),
    };
    let [wide, high] = size;
    if wide == 0 || high == 0 || wide > MOST || high > MOST {
        return Err(format!("{wide} x {high} is no size for a part"));
    }
    let mut numbers = vec![0u8; wide * high];
    for [x, y, w, h, to_x, to_y, flip] in copies {
        if to_x + w > wide || to_y + h > high {
            return Err("a piece reaches outside the part".into());
        }
        for (line, across) in (0..h).flat_map(|line| (0..w).map(move |across| (line, across))) {
            let from = if flip != 0 { w - 1 - across } else { across };
            numbers[(to_y + line) * wide + to_x + across] = number(x + from, y + line)?;
        }
    }
    Ok(Part {
        wide,
        high,
        numbers,
        palette: source.palette().to_vec(),
        in_a_row,
        grow: None,
        roles: BTreeMap::new(),
    })
}

impl Part {
    /// Its own size, or one its `grow` can be stretched to: never smaller, and with `slant` at least
    /// as many columns added as rows.
    fn can_be(&self, wide: usize, high: usize) -> bool {
        let (Some(more_columns), Some(more_rows)) =
            (wide.checked_sub(self.wide), high.checked_sub(self.high))
        else {
            return false;
        };
        match &self.grow {
            _ if more_columns == 0 && more_rows == 0 => true,
            None => false,
            Some(grow) => wide <= MOST && high <= MOST && (grow.slant.is_none() || more_rows <= more_columns),
        }
    }

    /// Its numbers at a size it [can be](Part::can_be): the columns `grow.x` and the rows `grow.y`
    /// are repeated, the rest stays as it is. With `slant`, that column is repeated once more on
    /// every added row, so a slanted edge goes on.
    fn numbers_at(&self, wide: usize, high: usize) -> impl Iterator<Item = u8> {
        let (more_columns, more_rows) = (wide - self.wide, high - self.high);
        // (a part that doesn't stretch is only asked for its own size: nothing is repeated)
        let ([x0, x1], [y0, y1], slant) =
            self.grow.as_ref().map_or(([0, 0], [0, 0], None), |g| (g.x, g.y, g.slant));
        (0..high).flat_map(move |y| {
            // the part's own row for this one, and how many rows were put in above it
            let (row, added) = if y <= y1 {
                (y, 0)
            } else if y <= y1 + more_rows {
                (y0 + (y - y1 - 1) % (y1 - y0 + 1), y - y1)
            } else {
                (y - more_rows, 0)
            };
            let line = &self.numbers[row * self.wide..(row + 1) * self.wide];
            let slanted = if slant.is_some() { added } else { 0 };
            let mut out = Vec::with_capacity(wide);
            for (x, &n) in line.iter().enumerate() {
                out.push(n);
                if slant == Some(x) {
                    out.extend(std::iter::repeat_n(n, slanted));
                }
                if x == x1 {
                    out.extend(line[x0..=x1].iter().cycle().take(more_columns - slanted));
                }
            }
            out
        })
    }
}
