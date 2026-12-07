//! The overlays' little pictures, as PNG files the emulator already reads (one per id), pixel for
//! pixel what tools/gen_battle_data.py writes:
//!
//! - `icons/<species>.png`: PC icons, 32 × 64 (two 32 × 32 animation frames); a/0/0/7, file
//!   8 + 2 × species (NCGR, 4 bits a pixel, 8 × 8 tiles 4 wide), palettes = file 0 (NCLR), the
//!   palette per species = low nibble of `pokeicon_palette_map.bin`'s byte;
//! - `item_icons/<item>.png`: bag icons, 32 × 32; a/0/2/5 via the ARM9 table at 0x02090D50
//!   (u16 picture, u16 palette per item) for the game's items, files 1025 + 2k / 1026 + 2k for
//!   our own (src/items.json, item 639 + k);
//! - `type_icons/type_<t>.png`, `category_<physical|special|status>.png`: 32 × 16; a/0/8/2,
//!   34 + type with palette row from src/types.json, categories 56 / 57 / 58.
//!
//! Why PNG files and not one packed file: the emulator loads these by name in five places
//! (BattlePanel, TextUI, StatTraining, RouteDex, SaveSelect); the files are small (~1,500 of them,
//! ~1.5 MB) and writing them takes well under a second, so the emulator needs no change.

use std::path::Path;

use serde_json::Value;

use crate::battle_data::{ITEMS_JSON, TYPES_JSON};
use crate::nds::{Narc, Rom, le16, le32};
use crate::{Error, png};

/// A BGR555 colour → 8-bit RGB the way the Python tool rounds it (× 255 / 31, rounded down).
fn rgb(c: u16) -> [u8; 3] {
    let f = |v: u16| ((v & 31) as u32 * 255 / 31) as u8;
    [f(c), f(c >> 5), f(c >> 10)]
}

/// A Nitro palette file's (NCLR) colours.
fn palette(nclr: &[u8], first_16_only: bool) -> Vec<[u8; 3]> {
    let Some(pltt) = find(nclr, b"TTLP") else { return vec![] };
    let (size, off) = (le32(nclr, pltt + 16) as usize, le32(nclr, pltt + 20) as usize);
    let n = if first_16_only { 16 } else { size / 2 };
    (0..n).map(|i| rgb(le16(nclr, pltt + 8 + off + 2 * i))).collect()
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Draws `tiles` 8 × 8 tiles, `wide` to a row, of 4-bit pixels into RGBA (colour 0 = clear).
fn draw_tiles(data: &[u8], wide: usize, tiles: usize, colour: impl Fn(u8) -> [u8; 3]) -> (u32, u32, Vec<u8>) {
    let (w, h) = (wide * 8, tiles.div_ceil(wide) * 8);
    let mut rgba = vec![0u8; w * h * 4];
    for t in 0..tiles {
        let (tx, ty) = (t % wide, t / wide);
        for py in 0..8 {
            for px in 0..8 {
                let b = data.get(t * 32 + py * 4 + px / 2).copied().unwrap_or(0);
                let v = if px & 1 == 1 { b >> 4 } else { b & 15 };
                if v != 0 {
                    let o = ((ty * 8 + py) * w + tx * 8 + px) * 4;
                    let [r, g, bl] = colour(v);
                    rgba[o..o + 4].copy_from_slice(&[r, g, bl, 255]);
                }
            }
        }
    }
    (w as u32, h as u32, rgba)
}

/// The character data of an NCGR: (height in tiles, width in tiles, data size, the data).
fn ncgr(file: &[u8]) -> Option<(u16, u16, usize, &[u8])> {
    let c = find(file, b"RAHC")?;
    let size = le32(file, c + 24) as usize;
    let data = file.get(c + 32..(c + 32 + size).min(file.len()))?;
    Some((le16(file, c + 8), le16(file, c + 10), size, data))
}

fn write(dir: &Path, name: &str, (w, h, rgba): (u32, u32, Vec<u8>)) -> Result<(), Error> {
    std::fs::write(dir.join(name), png::encode(w, h, &rgba)).map_err(Error::io)
}

/// PC icons for species 1 .. `species_count` − 1 into `dir`; returns how many.
pub fn pokemon(rom: &Rom, dir: &Path, species_count: usize) -> Result<usize, Error> {
    std::fs::create_dir_all(dir).map_err(Error::io)?;
    let files = rom.narc("a/0/0/7")?;
    let colours = palette(files.get(0), false);
    // Rust note: `as_chunks::<16>()` splits the list into whole groups of 16 (`.0`; any rest is `.1`).
    let palettes: &[[[u8; 3]; 16]] = colours.as_chunks::<16>().0;
    if palettes.is_empty() {
        return Err(Error::new("a/0/0/7 has no icon palettes"));
    }
    let map = rom.file("pokeicon_palette_map.bin").unwrap_or_default();
    let mut count = 0;
    for sp in 1..species_count {
        let file = files.get(8 + 2 * sp);
        if !file.starts_with(b"RGCN") {
            continue;
        }
        let Some((mut th, mut tw, size, data)) = ncgr(file) else { continue };
        if th == 0xFFFF || tw == 0xFFFF {
            // the game's own icons say 0xFFFF (tiles in one line): 4 wide
            tw = 4;
            th = (size / 32 / 4) as u16;
        }
        let p = palettes[(map.get(sp).map_or(0, |b| (b & 15) as usize)).min(palettes.len() - 1)];
        write(
            dir,
            &format!("{sp}.png"),
            draw_tiles(data, tw as usize, tw as usize * th as usize, |v| p[v as usize]),
        )?;
        count += 1;
    }
    Ok(count)
}

const ITEM_ICON_TABLE: usize = 0x0209_0D50 - 0x0200_4000; // in the ARM9 (loaded at 0x02004000)
const VANILLA_ICONS: usize = 1025; // a/0/2/5's own files; ours follow (picture, palette, …)
const VANILLA_ITEMS: usize = 639;

fn item_icon(files: &Narc, picture: usize, pal: usize) -> Option<(u32, u32, Vec<u8>)> {
    let (_, _, _, data) = ncgr(files.get(picture))?;
    let p = palette(files.get(pal), true);
    let tiles = 16.min(data.len() / 32);
    let (_, _, rgba) = draw_tiles(data, 4, tiles, |v| p[v as usize]);
    // always 32 × 32, whatever the tile count
    let mut full = vec![0u8; 32 * 32 * 4];
    let n = rgba.len().min(full.len());
    full[..n].copy_from_slice(&rgba[..n]);
    Some((32, 32, full))
}

/// Item icons into `dir`; returns how many.
pub fn items(rom: &Rom, dir: &Path) -> Result<usize, Error> {
    let files = rom.narc("a/0/2/5")?;
    let kind = |i: usize| -> &[u8] { files.get(i).get(..4).unwrap_or(&[]) };
    let ok =
        |g: usize, p: usize| g < files.len() && p < files.len() && kind(g) == b"RGCN" && kind(p) == b"RLCN";
    let code = rom.arm9()?;
    // the table is only trusted when the Poke Ball's entry (item 4) points at a picture + palette
    let entry = |item: usize| {
        (
            le16(&code, ITEM_ICON_TABLE + 4 * item) as usize,
            le16(&code, ITEM_ICON_TABLE + 4 * item + 2) as usize,
        )
    };
    if ITEM_ICON_TABLE + 8 > code.len()
        || !{
            let (g, p) = entry(4);
            ok(g, p)
        }
    {
        return Err(Error::new(
            "the item icon table isn't where Duotone's ARM9 keeps it (is this ROM made by the Duotone patch?)",
        ));
    }
    std::fs::create_dir_all(dir).map_err(Error::io)?;
    let (mut count, mut item) = (0, 0);
    while ITEM_ICON_TABLE + 4 * item + 4 <= code.len() {
        let (g, p) = entry(item);
        if !ok(g, p) {
            break;
        }
        if item > 0
            && let Some(icon) = item_icon(&files, g, p)
        {
            write(dir, &format!("{item}.png"), icon)?;
            count += 1;
        }
        item += 1;
    }
    // our own items (src/items.json): their pictures follow the game's files
    if item == VANILLA_ITEMS && files.len() > VANILLA_ICONS {
        let ours: Value =
            serde_json::from_str(ITEMS_JSON).map_err(|e| Error::new(format!("src/items.json: {e}")))?;
        let n = ours["items"].as_array().map_or(0, std::vec::Vec::len);
        for k in 0..n {
            let (g, p) = (VANILLA_ICONS + 2 * k, VANILLA_ICONS + 2 * k + 1);
            if let Some(icon) = item_icon(&files, g, p) {
                write(dir, &format!("{}.png", VANILLA_ITEMS + k), icon)?;
                count += 1;
            }
        }
    }
    Ok(count)
}

/// Type and category icons into `dir`; returns how many.
pub fn types(rom: &Rom, dir: &Path) -> Result<usize, Error> {
    let types: Value =
        serde_json::from_str(TYPES_JSON).map_err(|e| Error::new(format!("src/types.json: {e}")))?;
    let rows: Vec<usize> = types["types"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| t["icon_palette"].as_u64().unwrap_or(0) as usize)
        .collect();
    let files = rom.narc("a/0/8/2")?;
    let colours = palette(files.get(33), false);
    std::fs::create_dir_all(dir).map_err(Error::io)?;
    let icon = |entry: usize, row: usize, name: String| -> Result<(), Error> {
        let (_, _, _, data) = ncgr(files.get(entry))
            .ok_or_else(|| Error::new(format!("a/0/8/2 file {entry} isn't a picture")))?;
        let data = &data[..data.len().min(256)];
        let px = draw_tiles(data, 4, 8, |v| colours.get(row * 16 + v as usize).copied().unwrap_or([0; 3]));
        write(dir, &name, px)
    };
    for (t, &row) in rows.iter().enumerate() {
        icon(34 + t, row, format!("type_{t}.png"))?;
    }
    for (name, entry, row) in [("status", 56, 0), ("physical", 57, 0), ("special", 58, 1)] {
        icon(entry, row, format!("category_{name}.png"))?;
    }
    Ok(rows.len() + 3)
}
