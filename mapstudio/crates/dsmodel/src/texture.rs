//! Pictures → DS textures.
//!
//! The DS's 3D engine wants each side a power of two from 8 to 1024 and one of these formats
//! (numbers as `TEXIMAGE_PARAM` has them; mapmodel's `tex0.rs` decodes them):
//!
//! | format | name | texel | colours | alpha |
//! |---|---|---|---|---|
//! | 2 | 4 colours | 2 bits | 4 | colour 0 see-through (optional) |
//! | 3 | 16 colours | 4 bits | 16 | colour 0 see-through (optional) |
//! | 4 | 256 colours | 8 bits | 256 | colour 0 see-through (optional) |
//! | 1 | A3I5 | 8 bits | 32 | 8 levels per texel |
//! | 6 | A5I3 | 8 bits | 8 | 32 levels per texel |
//! | 7 | direct | 16 bits | any (BGR555) | on / off |
//!
//! [`Format::Auto`] picks the smallest that keeps the picture: soft alpha (texels neither clear
//! nor solid) → A5I3 when 8 colours do, else A3I5; otherwise the smallest palette that holds
//! every colour (+ a see-through colour 0 when the picture has holes), quantised by median cut
//! down to `max_colors` when it doesn't fit. Texels are stored row by row (DS textures are
//! linear, not tiled), 2 / 4-bit texels lowest bits first (the leftmost texel).

use crate::quantize::{self, Rgb555};
use crate::SrcTexture;

/// Which DS format to store a texture in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    /// Choose from the picture (see the module's notes).
    #[default]
    Auto,
    Color4,
    Color16,
    Color256,
    A3I5,
    A5I3,
    Direct,
}

impl Format {
    /// Reads a format name from the command line.
    pub fn parse(s: &str) -> Option<Format> {
        Some(match s {
            "auto" => Format::Auto,
            "4" | "2bpp" => Format::Color4,
            "16" | "4bpp" => Format::Color16,
            "256" | "8bpp" => Format::Color256,
            "a3i5" => Format::A3I5,
            "a5i3" => Format::A5I3,
            "direct" => Format::Direct,
            _ => return None,
        })
    }

    /// The `TEXIMAGE_PARAM` format number.
    pub fn code(self) -> u8 {
        match self {
            Format::A3I5 => 1,
            Format::Color4 => 2,
            Format::Color16 => 3,
            Format::Auto | Format::Color256 => 4,
            Format::A5I3 => 6,
            Format::Direct => 7,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::Auto => "auto",
            Format::Color4 => "4 colours (2 bpp)",
            Format::Color16 => "16 colours (4 bpp)",
            Format::Color256 => "256 colours (8 bpp)",
            Format::A3I5 => "A3I5 (32 colours, 8 alpha levels)",
            Format::A5I3 => "A5I3 (8 colours, 32 alpha levels)",
            Format::Direct => "direct colour (16 bpp)",
        }
    }

    fn bits(self) -> usize {
        match self {
            Format::Color4 => 2,
            Format::Color16 => 4,
            Format::Direct => 16,
            _ => 8,
        }
    }

    /// How many palette colours the format can index.
    pub fn palette_size(self) -> usize {
        match self {
            Format::Color4 => 4,
            Format::Color16 => 16,
            Format::A3I5 => 32,
            Format::A5I3 => 8,
            Format::Direct => 0,
            _ => 256,
        }
    }
}

/// How to convert textures.
#[derive(Clone, Copy, Debug)]
pub struct TexOptions {
    pub format: Format,
    /// Palette formats chosen by `Auto` hold at most this many colours (4, 16 or 256).
    pub max_colors: usize,
}

impl Default for TexOptions {
    fn default() -> Self {
        TexOptions { format: Format::Auto, max_colors: 256 }
    }
}

/// A converted texture, ready for a TEX0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DsTexture {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub format: Format,
    /// Palette colour 0 is see-through (formats 2–4).
    pub color0_transparent: bool,
    /// The texels as the GPU reads them.
    pub texels: Vec<u8>,
    /// BGR555 colours (empty for direct colour).
    pub palette: Vec<Rgb555>,
    /// Size of the source picture.
    pub source_size: (u32, u32),
    /// Distinct DS colours in the source (opaque texels).
    pub source_colors: usize,
}

impl DsTexture {
    /// Colours merged away by quantising (0 = exact).
    pub fn colors_lost(&self) -> usize {
        let kept = self.palette.len() - usize::from(self.color0_transparent);
        if self.format == Format::Direct {
            0
        } else {
            self.source_colors.saturating_sub(kept)
        }
    }
}

/// The power of two a side becomes (8..=1024; the nearest, rounding up at the midpoint).
pub fn pow2_side(n: u32) -> u32 {
    let n = n.clamp(1, 1024);
    let up = n.next_power_of_two();
    let down = up / 2;
    let pick = if down >= 8 && n - down < up - n { down } else { up };
    pick.clamp(8, 1024)
}

/// The picture resampled (nearest texel) to `w` × `h`.
pub fn resize(src: &SrcTexture, w: u32, h: u32) -> Vec<u8> {
    if (w, h) == (src.width, src.height) {
        return src.rgba.clone();
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let sy = ((y as u64 * src.height as u64) / h as u64) as u32;
        for x in 0..w {
            let sx = ((x as u64 * src.width as u64) / w as u64) as u32;
            let o = ((sy * src.width + sx) * 4) as usize;
            out.extend_from_slice(&src.rgba[o..o + 4]);
        }
    }
    out
}

/// Alpha below this is a hole, above `SOLID` solid; in between is soft.
const CLEAR: u8 = 16;
const SOLID: u8 = 240;

/// Converts a picture.
pub fn convert(src: &SrcTexture, opts: TexOptions) -> DsTexture {
    let (w, h) = (pow2_side(src.width), pow2_side(src.height));
    let rgba = resize(src, w, h);
    let px: Vec<[u8; 4]> = rgba.as_chunks::<4>().0.to_vec();
    let holes = px.iter().any(|p| p[3] < CLEAR);
    let soft = px.iter().filter(|p| p[3] >= CLEAR && p[3] <= SOLID).count();
    let opaque_hist =
        quantize::histogram(px.iter().filter(|p| p[3] >= CLEAR).map(|p| quantize::to555(p[0], p[1], p[2])));
    let n_colors = opaque_hist.len();
    let max = opts.max_colors.clamp(2, 256);

    let format = match opts.format {
        Format::Auto => {
            // Soft alpha on more than a sliver of the picture (≥ 1 % of texels) earns an alpha
            // format; a few antialiased edge texels don't.
            if soft * 100 >= px.len() {
                if n_colors <= 8 {
                    Format::A5I3
                } else {
                    Format::A3I5
                }
            } else {
                let need = n_colors + usize::from(holes);
                if need <= 4 && max >= 4 {
                    Format::Color4
                } else if need <= 16 || max < 256 {
                    if max < 16 {
                        Format::Color4
                    } else {
                        Format::Color16
                    }
                } else {
                    Format::Color256
                }
            }
        }
        f => f,
    };

    let (texels, palette, t0) = match format {
        Format::Direct => {
            let mut t = Vec::with_capacity(px.len() * 2);
            for p in &px {
                let v = if p[3] < 128 { 0 } else { quantize::to555(p[0], p[1], p[2]) | 0x8000 };
                t.extend_from_slice(&v.to_le_bytes());
            }
            (t, Vec::new(), false)
        }
        Format::A3I5 | Format::A5I3 => {
            let (cbits, abits) = if format == Format::A3I5 { (5, 3) } else { (3, 5) };
            let palette = quantize::median_cut(&opaque_hist, 1 << cbits);
            let amax = (1u32 << abits) - 1;
            let t = px
                .iter()
                .map(|p| {
                    let i = if palette.is_empty() {
                        0
                    } else {
                        quantize::nearest(&palette, quantize::to555(p[0], p[1], p[2]))
                    };
                    let a = (p[3] as u32 * amax + 127) / 255;
                    (i as u8) | ((a as u8) << cbits)
                })
                .collect();
            (t, palette, false)
        }
        _ => {
            let size = format.palette_size();
            let room = size - usize::from(holes);
            let colors = quantize::median_cut(&opaque_hist, room);
            // Colour 0 is the see-through one when there are holes.
            let mut palette = Vec::new();
            if holes {
                palette.push(0);
            }
            palette.extend(&colors);
            let base = usize::from(holes);
            let idx: Vec<usize> = px
                .iter()
                .map(|p| {
                    if p[3] < CLEAR || colors.is_empty() {
                        0
                    } else {
                        base + quantize::nearest(&colors, quantize::to555(p[0], p[1], p[2]))
                    }
                })
                .collect();
            (pack(&idx, format.bits()), palette, holes)
        }
    };
    DsTexture {
        name: src.name.clone(),
        width: w,
        height: h,
        format,
        color0_transparent: t0,
        texels,
        palette,
        source_size: (src.width, src.height),
        source_colors: n_colors,
    }
}

/// Packs indices `bits` wide into bytes, lowest bits first.
fn pack(idx: &[usize], bits: usize) -> Vec<u8> {
    if bits == 8 {
        return idx.iter().map(|&i| i as u8).collect();
    }
    let per = 8 / bits;
    idx.chunks(per)
        .map(|c| c.iter().enumerate().fold(0u8, |acc, (k, &i)| acc | ((i as u8) << (k * bits))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic(w: u32, h: u32, f: impl Fn(u32, u32) -> [u8; 4]) -> SrcTexture {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend(f(x, y));
            }
        }
        SrcTexture { name: "t".into(), width: w, height: h, rgba }
    }

    #[test]
    fn sides() {
        assert_eq!(pow2_side(16), 16);
        assert_eq!(pow2_side(3), 8);
        assert_eq!(pow2_side(20), 16);
        assert_eq!(pow2_side(24), 32);
        assert_eq!(pow2_side(5000), 1024);
    }

    #[test]
    fn picks_formats() {
        let two = pic(8, 8, |x, _| if x < 4 { [255, 0, 0, 255] } else { [0, 0, 255, 255] });
        let t = convert(&two, TexOptions::default());
        assert_eq!((t.format, t.palette.len(), t.texels.len()), (Format::Color4, 2, 16));
        assert_eq!(t.texels[0], 0b0000_0000);
        assert_eq!(t.texels[1], 0b0101_0101);

        let holes = pic(8, 8, |x, _| if x < 4 { [0, 0, 0, 0] } else { [0, 255, 0, 255] });
        let t = convert(&holes, TexOptions::default());
        assert!(t.color0_transparent);
        assert_eq!(t.palette.len(), 2);

        let soft = pic(8, 8, |x, _| [255, 255, 255, (x * 32) as u8]);
        assert_eq!(convert(&soft, TexOptions::default()).format, Format::A5I3);

        // 64 grey levels: 256 by default, 16 when capped (36 colours lost: 64 → 32 DS greys).
        let grey = pic(64, 8, |x, _| [(x * 4) as u8, (x * 4) as u8, (x * 4) as u8, 255]);
        let t = convert(&grey, TexOptions::default());
        assert_eq!(t.format, Format::Color256);
        assert_eq!(t.colors_lost(), 0);
        let t = convert(&grey, TexOptions { max_colors: 16, ..Default::default() });
        assert_eq!(t.format, Format::Color16);
        assert_eq!(t.colors_lost(), t.source_colors - 16);
    }
}
