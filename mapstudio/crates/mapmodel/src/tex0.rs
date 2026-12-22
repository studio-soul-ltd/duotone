//! TEX0 sections: the DS's textures and palettes, and decoding them into RGBA pictures.
//!
//! A TEX0 section sits inside an NSBTX (`BTX0`, Black 2's map texture sets in `a/0/1/4`) or at
//! the end of an NSBMD. It holds three blocks of raw data and two dictionaries naming the items
//! in them. Offsets from the section's start:
//!
//! | Offset | Size | What |
//! |---|---|---|
//! | 0x00 | 4 | `TEX0` |
//! | 0x04 | u32 | section size |
//! | 0x0C | u16 | texel block size / 8 |
//! | 0x0E | u16 | offset of the **texture dictionary** |
//! | 0x14 | u32 | offset of the texel block (formats 1–4, 6, 7) |
//! | 0x1C | u16 | 4×4-compressed texel block size / 8 |
//! | 0x24 | u32 | offset of the 4×4-compressed texel block (format 5: 2 bits a texel) |
//! | 0x28 | u32 | offset of the 4×4 "palette index" block (format 5: a u16 per 4 × 4 block) |
//! | 0x30 | u16 | palette block size / 8 |
//! | 0x34 | u32 | offset of the **palette dictionary** |
//! | 0x38 | u32 | offset of the palette block (BGR555 colours, 2 bytes each) |
//!
//! Texture dictionary entries are 8 bytes: a u32 `TEXIMAGE_PARAM` word (the same bits the DS's
//! GPU command takes, see [`TexParams`]) and a u32 we don't need. Palette dictionary entries
//! are 4 bytes: u16 offset / 8 into the palette block, and a u16 we don't need.
//!
//! A texture and its palette are separate items: materials name both (a texture can be drawn
//! with different palettes). Credit: the layout follows apicula's `nitro/tex.rs` and
//! `nds/decode_texture.rs` (github.com/scurest/apicula, 0BSD licence), checked against the
//! user's ROM.

use crate::read::{bits, dict, slice, u16_at, u32_at};
use crate::{Error, Result, Texture};

/// The bits of a `TEXIMAGE_PARAM` word: how the GPU reads a texture.
///
/// | Bits | What |
/// |---|---|
/// | 0–15 | offset in the texel block / 8 |
/// | 16, 17 | repeat in s (across) / t (down); else the edge texel is stretched (clamp) |
/// | 18, 19 | mirror every other repeat in s / t ("flip") |
/// | 20–22 | width = 8 << n |
/// | 23–25 | height = 8 << n |
/// | 26–28 | format (see [`TexParams::format`]) |
/// | 29 | colour 0 of the palette is see-through (formats 2, 3, 4) |
/// | 30–31 | texture coordinate transform mode (0 = none) |
#[derive(Clone, Copy, Debug)]
pub(crate) struct TexParams(pub u32);

impl TexParams {
    pub fn offset(self) -> usize {
        (bits(self.0, 0, 16) as usize) << 3
    }
    pub fn width(self) -> u32 {
        8 << bits(self.0, 20, 23)
    }
    pub fn height(self) -> u32 {
        8 << bits(self.0, 23, 26)
    }
    /// 1 A3I5 (3-bit alpha, 32 colours), 2 four colours (2 bits a texel), 3 sixteen colours
    /// (4 bits), 4 256 colours (8 bits), 5 4 × 4 compressed, 6 A5I3 (5-bit alpha, 8 colours),
    /// 7 direct colour (16 bits: BGR555 + an alpha bit). 0 = no texture.
    pub fn format(self) -> u8 {
        bits(self.0, 26, 29) as u8
    }
    pub fn color0_transparent(self) -> bool {
        bits(self.0, 29, 30) != 0
    }
    /// Bits per texel of the format (format 5 has a second, half-size block on top).
    pub fn bits_per_texel(self) -> usize {
        // Rust note: `match` on a number picks the first arm that fits; `_` matches anything.
        match self.format() {
            2 | 5 => 2,
            3 => 4,
            1 | 4 | 6 => 8,
            7 => 16,
            _ => 0,
        }
    }
}

/// One texture's raw data, before decoding (it needs a palette for that).
pub(crate) struct RawTexture<'a> {
    pub name: String,
    pub params: TexParams,
    /// The texels (format 5: the 2-bit texels of each 4 × 4 block, a u32 per block).
    pub data: &'a [u8],
    /// Format 5 only: a u16 per 4 × 4 block (palette offset + mode).
    pub data2: &'a [u8],
}

/// One palette: BGR555 colours from its offset to the end of the palette block (a palette's own
/// length isn't stored; the texture's format says how many colours it uses).
pub(crate) struct RawPalette<'a> {
    pub name: String,
    pub data: &'a [u8],
}

/// Everything in a TEX0 section.
pub(crate) struct TexSet<'a> {
    pub textures: Vec<RawTexture<'a>>,
    pub palettes: Vec<RawPalette<'a>>,
}

/// Reads a TEX0 section (`sec` starts at its `TEX0` stamp).
pub(crate) fn read_tex0(sec: &[u8]) -> Result<TexSet<'_>> {
    if sec.get(0..4) != Some(b"TEX0") {
        return Err(Error::Format("not a TEX0 section".into()));
    }
    let tex_dict = u16_at(sec, 0x0E)? as usize;
    let tex_block = u32_at(sec, 0x14)? as usize;
    let comp_block = u32_at(sec, 0x24)? as usize;
    let comp_info = u32_at(sec, 0x28)? as usize;
    let pal_len = (u16_at(sec, 0x30)? as usize) << 3;
    let pal_dict = u32_at(sec, 0x34)? as usize;
    let pal_block = u32_at(sec, 0x38)? as usize;
    let pal_bytes = slice(sec, pal_block, pal_len, "palette block")?;

    let mut textures = Vec::new();
    for (entry, name) in dict(sec, tex_dict)? {
        let params = TexParams(u32_at(entry, 0)?);
        let (w, h) = (params.width() as usize, params.height() as usize);
        let len = w * h * params.bits_per_texel() / 8;
        let (data, data2) = if params.format() == 5 {
            (
                slice(sec, comp_block + params.offset(), len, "4x4 texels")?,
                slice(sec, comp_info + params.offset() / 2, len / 2, "4x4 palette info")?,
            )
        } else {
            (slice(sec, tex_block + params.offset(), len, "texels")?, &[][..])
        };
        textures.push(RawTexture { name, params, data, data2 });
    }

    let mut palettes = Vec::new();
    for (entry, name) in dict(sec, pal_dict)? {
        let off = (u16_at(entry, 0)? as usize) << 3;
        let data = pal_bytes.get(off..).unwrap_or(&[]);
        palettes.push(RawPalette { name, data });
    }
    Ok(TexSet { textures, palettes })
}

impl<'a> TexSet<'a> {
    /// The texture called `name`.
    pub fn texture(&self, name: &str) -> Option<&RawTexture<'a>> {
        self.textures.iter().find(|t| t.name == name)
    }
    /// The palette called `name`.
    pub fn palette(&self, name: &str) -> Option<&RawPalette<'a>> {
        self.palettes.iter().find(|p| p.name == name)
    }
    /// A palette for texture number `i` when no material says which: `<name>_pl` (the usual
    /// naming), else one with the same name, else the only one, else the same index.
    pub fn guess_palette(&self, i: usize) -> Option<&RawPalette<'a>> {
        let t = &self.textures[i];
        let pl = format!("{}_pl", t.name);
        self.palette(&pl)
            .or_else(|| self.palette(&t.name))
            .or_else(|| if self.palettes.len() == 1 { self.palettes.first() } else { None })
            .or_else(|| self.palettes.get(i))
    }
}

/// A BGR555 colour (bits 0–4 red, 5–9 green, 10–14 blue) with a 5-bit alpha as RGBA8.
fn rgba(c: u16, a5: u32) -> [u8; 4] {
    // Widen 5 bits to 8 by copying the top bits into the bottom (31 → 255, 0 → 0).
    let w = |x: u32| ((x << 3) | (x >> 2)) as u8;
    [w(bits(c as u32, 0, 5)), w(bits(c as u32, 5, 10)), w(bits(c as u32, 10, 15)), w(a5)]
}

/// Colour `i` of a palette (black if the palette is shorter: the DS would read whatever follows).
fn color(pal: &[u8], i: usize) -> u16 {
    u16_at(pal, 2 * i).unwrap_or(0)
}

/// Decodes `tex` with `pal` into an RGBA picture (rows top to bottom, 4 bytes a pixel).
///
/// `palette_name` is recorded in the result. Every format but 7 needs a palette.
pub(crate) fn decode(tex: &RawTexture, pal: Option<&RawPalette>) -> Result<Texture> {
    let p = tex.params;
    let (w, h) = (p.width() as usize, p.height() as usize);
    let fmt = p.format();
    let pal = match (fmt, pal) {
        (7, _) => &[][..],
        (_, Some(pal)) => pal.data,
        (_, None) => {
            return Err(Error::Format(format!("texture {} (format {fmt}) has no palette", tex.name)))
        }
    };
    let mut out = Vec::with_capacity(w * h * 4);
    let t0 = p.color0_transparent();
    // Rust note: a closure (`|...| ...`) is a small unnamed function that can use the variables
    // around it (here `pal` and `t0`).
    let indexed = |i: u32| rgba(color(pal, i as usize), if i == 0 && t0 { 0 } else { 31 });
    let d = tex.data;
    match fmt {
        // A3I5: bits 0–4 colour, 5–7 alpha (3 bits widened to 5).
        1 => d.iter().for_each(|&x| {
            let a = bits(x as u32, 5, 8);
            out.extend(rgba(color(pal, bits(x as u32, 0, 5) as usize), (a << 2) | (a >> 1)));
        }),
        // 4 colours: four 2-bit texels a byte, the lowest bits first (leftmost texel).
        2 => {
            d.iter()
                .for_each(|&x| (0..4).for_each(|k| out.extend(indexed(bits(x as u32, 2 * k, 2 * k + 2)))));
        }
        // 16 colours: two 4-bit texels a byte, low nibble first.
        3 => {
            d.iter()
                .for_each(|&x| (0..2).for_each(|k| out.extend(indexed(bits(x as u32, 4 * k, 4 * k + 4)))));
        }
        // 256 colours: a byte a texel.
        4 => d.iter().for_each(|&x| out.extend(indexed(x as u32))),
        5 => decode_4x4(&mut out, tex, pal)?,
        // A5I3: bits 0–2 colour, 3–7 alpha.
        6 => d
            .iter()
            .for_each(|&x| out.extend(rgba(color(pal, bits(x as u32, 0, 3) as usize), bits(x as u32, 3, 8)))),
        // Direct colour: a u16 a texel, BGR555 + bit 15 = opaque.
        7 => d.as_chunks::<2>().0.iter().for_each(|c| {
            let v = u16::from_le_bytes([c[0], c[1]]);
            out.extend(rgba(v, if v & 0x8000 != 0 { 31 } else { 0 }));
        }),
        _ => return Err(Error::Format(format!("texture {} has format {fmt}", tex.name))),
    }
    out.resize(w * h * 4, 0);
    Ok(Texture {
        name: tex.name.clone(),
        palette_name: None,
        width: w as u32,
        height: h as u32,
        format: fmt,
        rgba: out,
    })
}

/// Decodes a texture held outside a TEX0 section (a file of ours that keeps the DS's texels and
/// palette, as Duotone's `duo/effects.bin` keeps the Unown letters) the same way a TEX0's are:
/// `format` and the size as [`TexParams`] has them (`width` / `height` 8 << n, up to 1024), the
/// texels, the palette's BGR555 colours, and whether colour 0 is see-through. Format 5 (4 × 4
/// compressed: two blocks) isn't taken.
pub fn decode_texels(
    name: &str,
    format: u8,
    (width, height): (u32, u32),
    color0_transparent: bool,
    texels: &[u8],
    palette: &[u8],
) -> Result<Texture> {
    // the size code n of 8 << n (8 .. 1024: n 0 .. 7)
    let code = |v: u32| ((8..=1024).contains(&v) && v.is_power_of_two()).then(|| v.trailing_zeros() - 3);
    let (Some(w), Some(h)) = (code(width), code(height)) else {
        return Err(Error::Format(format!("texture {name}: {width} x {height} isn't a DS texture size")));
    };
    if format == 5 || !(1..=7).contains(&format) {
        return Err(Error::Format(format!("texture {name}: format {format} isn't decoded here")));
    }
    let params = TexParams(w << 20 | h << 23 | (format as u32) << 26 | (color0_transparent as u32) << 29);
    let len = width as usize * height as usize * params.bits_per_texel() / 8;
    if texels.len() != len {
        return Err(Error::Format(format!("texture {name}: {} bytes of texels, not {len}", texels.len())));
    }
    let tex = RawTexture { name: name.to_string(), params, data: texels, data2: &[] };
    decode(&tex, Some(&RawPalette { name: name.to_string(), data: palette }))
}

/// Format 5, "4 × 4 compressed": the picture is cut into 4 × 4 blocks. Each block has a u32 of
/// sixteen 2-bit texels (row by row, lowest bits first) and a u16 in the second block: bits 0–13
/// = palette offset / 4 bytes (2 colours), bits 14–15 = mode. With colours c0..c3 at that offset:
///
/// | mode | texel 0 | 1 | 2 | 3 |
/// |---|---|---|---|---|
/// | 0 | c0 | c1 | c2 | see-through |
/// | 1 | c0 | c1 | (c0 + c1) / 2 | see-through |
/// | 2 | c0 | c1 | c2 | c3 |
/// | 3 | c0 | c1 | (5 c0 + 3 c1) / 8 | (3 c0 + 5 c1) / 8 |
fn decode_4x4(out: &mut Vec<u8>, tex: &RawTexture, pal: &[u8]) -> Result<()> {
    let (w, h) = (tex.params.width() as usize, tex.params.height() as usize);
    let bw = w / 4;
    for y in 0..h {
        for x in 0..w {
            let blk = bw * (y / 4) + x / 4;
            let texels = u32_at(tex.data, 4 * blk)?;
            let info = u16_at(tex.data2, 2 * blk)? as u32;
            let t = bits(texels, (2 * (4 * (y % 4) + x % 4)) as u32, (2 * (4 * (y % 4) + x % 4) + 2) as u32);
            let base = (bits(info, 0, 14) as usize) << 1;
            let c = |n: usize| rgba(color(pal, base + n), 31);
            let mix = |a: [u8; 4], wa: u32, b: [u8; 4], wb: u32| -> [u8; 4] {
                let m = |i: usize| ((a[i] as u32 * wa + b[i] as u32 * wb) / (wa + wb)) as u8;
                [m(0), m(1), m(2), 255]
            };
            let px = match (bits(info, 14, 16), t) {
                (_, 0) => c(0),
                (_, 1) => c(1),
                (0, 2) | (2, 2) => c(2),
                (2, 3) => c(3),
                (1, 2) => mix(c(0), 1, c(1), 1),
                (3, 2) => mix(c(0), 5, c(1), 3),
                (3, 3) => mix(c(0), 3, c(1), 5),
                _ => [0, 0, 0, 0],
            };
            out.extend(px);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(rgba(0x7FFF, 31), [255, 255, 255, 255]);
        assert_eq!(rgba(0x001F, 0), [255, 0, 0, 0]);
        assert_eq!(rgba(0x7C00, 31), [0, 0, 255, 255]);
    }

    #[test]
    fn four_colour_texture() {
        // 8 × 8, format 2, colour 0 see-through: texel byte 0b11_10_01_00 = colours 0, 1, 2, 3.
        let params = TexParams((2 << 26) | (1 << 29));
        let data = vec![0b1110_0100u8; 16];
        let pal = [0u8, 0, 0x1F, 0, 0xE0, 0x03, 0x00, 0x7C];
        let tex = RawTexture { name: "t".into(), params, data: &data, data2: &[] };
        let out = decode(&tex, Some(&RawPalette { name: "p".into(), data: &pal })).unwrap();
        assert_eq!((out.width, out.height, out.rgba.len()), (8, 8, 256));
        assert_eq!(&out.rgba[0..16], &[0, 0, 0, 0, 255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255]);
    }

    #[test]
    fn texels_outside_a_tex0_decode_as_in_one() {
        // 8 × 8, 16 colours: texel byte 0x10 = colour 0 (see-through), then colour 1 (red)
        let pal = [0u8, 0, 0x1F, 0];
        let out = decode_texels("t", 3, (8, 8), true, &[0x10; 32], &pal).unwrap();
        assert_eq!((out.width, out.height, out.format), (8, 8, 3));
        assert_eq!(&out.rgba[0..8], &[0, 0, 0, 0, 255, 0, 0, 255]);
        let opaque = decode_texels("t", 3, (8, 8), false, &[0x10; 32], &pal).unwrap();
        assert_eq!(opaque.rgba[3], 255, "colour 0 drawn when it isn't see-through");
        assert!(decode_texels("t", 3, (12, 8), true, &[0; 48], &pal).is_err(), "not 8 << n");
        assert!(decode_texels("t", 3, (8, 8), true, &[0; 31], &pal).is_err(), "too few texels");
        assert!(decode_texels("t", 5, (8, 8), true, &[0; 16], &pal).is_err(), "4 x 4 compressed");
    }
}
