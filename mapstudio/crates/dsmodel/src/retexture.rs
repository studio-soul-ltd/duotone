//! Textures for the texture palette (Map editor 1b): a picture from one of the game's texture
//! sets or one of our PNGs, made into a DS texture of a given size and name, the same way for
//! the build (`dsmodel bake`'s `extra_textures`) and for Map Studio's preview.
//!
//! The picture is resampled (nearest texel) to the size the material it replaces uses, so the
//! material's texture coordinates fit, then quantised by [`crate::texture::convert`] (format
//! picked from its colours and alpha, at most `colors` palette colours).

use crate::texture::{self, DsTexture, Format, TexOptions};
use crate::{bad, Result, SrcTexture};

/// A game texture `name` of a texture set (NSBTX bytes), decoded to RGBA.
pub fn game_picture(set: &[u8], name: &str) -> Result<SrcTexture> {
    let all = mapmodel::parse_textures(set)?;
    match all.into_iter().find(|t| t.name == name) {
        Some(t) => Ok(SrcTexture { name: t.name, width: t.width, height: t.height, rgba: t.rgba }),
        None => bad(format!("the texture set has no texture {name:?}")),
    }
}

/// What making one texture found worth saying.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    /// The source's size, when it had to be resampled.
    pub resized_from: Option<(u32, u32)>,
    /// Colours lost to quantising.
    pub colors_lost: usize,
    /// Texel + palette bytes it adds to a texture set.
    pub bytes: usize,
}

/// `src` as a DS texture called `name`, `width` × `height`, at most `colors` colours. With
/// `opaque` every texel is drawn solid: a see-through one keeps the colour its picture holds
/// (a game texture's colour-0 texels decode as palette colour 0 with alpha 0, so they get that).
pub fn make(
    src: &SrcTexture,
    name: &str,
    width: u32,
    height: u32,
    colors: u32,
    opaque: bool,
) -> Result<(DsTexture, Notes)> {
    if !width.is_power_of_two()
        || !height.is_power_of_two()
        || !(8..=1024).contains(&width)
        || !(8..=1024).contains(&height)
    {
        return bad(format!("texture {name}: {width} × {height} isn't a DS size"));
    }
    if src.rgba.len() != (src.width * src.height * 4) as usize || src.width == 0 || src.height == 0 {
        return bad(format!("texture {name}: the picture's size doesn't match its pixels"));
    }
    let mut rgba = texture::resize(src, width, height);
    if opaque {
        fill_see_through(&mut rgba, width as usize, height as usize);
    }
    let sized = SrcTexture { name: name.to_string(), width, height, rgba };
    let t = texture::convert(&sized, TexOptions { format: Format::Auto, max_colors: colors as usize });
    let notes = Notes {
        resized_from: ((src.width, src.height) != (width, height)).then_some((src.width, src.height)),
        colors_lost: t.colors_lost(),
        bytes: t.texels.len() + (t.palette.len() * 2).div_ceil(16) * 16,
    };
    Ok((DsTexture { name: name.to_string(), ..t }, notes))
}

/// Makes every texel of `rgba` (`w` × `h`) solid: a see-through one takes the colour of the
/// nearest solid texel (counting across the edges, the texture repeats), grown out one ring at a
/// time. A game texture's see-through texels hold palette colour 0, often a key colour (white in
/// `doukutu01`, the cave mouth's rock edge: tiled solid it came out as tan rock, a dark band and
/// white squares, 2026-12-02); a picture with no solid texel at all just keeps its colours.
fn fill_see_through(rgba: &mut [u8], w: usize, h: usize) {
    let mut solid: Vec<bool> = rgba.chunks(4).map(|p| p[3] >= 128).collect();
    if solid.iter().any(|&s| s) {
        while solid.iter().any(|&s| !s) {
            let (before, prev) = (rgba.to_vec(), solid.clone());
            for y in 0..h {
                for x in 0..w {
                    if prev[y * w + x] {
                        continue;
                    }
                    // Rust note: `find` gives the first neighbour that is solid (4 sides first,
                    // then the corners), as `Some(index)`.
                    let near = [
                        (1, 0),
                        (w - 1, 0),
                        (0, 1),
                        (0, h - 1),
                        (1, 1),
                        (w - 1, 1),
                        (1, h - 1),
                        (w - 1, h - 1),
                    ]
                    .iter()
                    .map(|(dx, dy)| ((y + dy) % h) * w + (x + dx) % w)
                    .find(|&k| prev[k]);
                    if let Some(k) = near {
                        let i = y * w + x;
                        rgba[i * 4..i * 4 + 3].copy_from_slice(&before[k * 4..k * 4 + 3]);
                        solid[i] = true;
                    }
                }
            }
        }
    }
    rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
}

/// The DS texture decoded back to RGBA (what the game will show), through our TEX0 writer and
/// mapmodel's decoder.
pub fn as_the_game_shows(t: &DsTexture) -> Result<SrcTexture> {
    let sec = crate::tex0::write(std::slice::from_ref(t))?;
    let back = mapmodel::parse_textures(&crate::tex0::nsbtx(&sec))?;
    match back.into_iter().next() {
        Some(b) => Ok(SrcTexture { name: b.name, width: b.width, height: b.height, rgba: b.rgba }),
        None => bad("the texture didn't decode"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn checker(w: u32, h: u32) -> SrcTexture {
        let mut rgba = Vec::new();
        for y in 0..h {
            for x in 0..w {
                rgba.extend(if (x / 4 + y / 4) % 2 == 0 { [200, 40, 40, 255] } else { [40, 40, 200, 255] });
            }
        }
        SrcTexture { name: "c".into(), width: w, height: h, rgba }
    }

    #[test]
    fn made_at_the_size_asked_and_reads_back() {
        let (t, n) = make(&checker(40, 24), "tx_ground", 32, 32, 16, false).unwrap();
        assert_eq!((t.name.as_str(), t.width, t.height), ("tx_ground", 32, 32));
        assert_eq!(n.resized_from, Some((40, 24)));
        assert_eq!(n.colors_lost, 0);
        let back = as_the_game_shows(&t).unwrap();
        assert_eq!((back.width, back.height), (32, 32));
        assert!(back.rgba[0] > 150 && back.rgba[2] < 80, "first texel red: {:?}", &back.rgba[0..4]);
        assert!(make(&checker(8, 8), "x", 24, 32, 16, false).is_err());
    }

    #[test]
    fn opaque_fills_see_through_texels_with_their_colour() {
        let mut c = checker(8, 8);
        c.rgba[3] = 0; // texel 0 see-through (red underneath)
        let (t, _) = make(&c, "tx_path", 8, 8, 16, false).unwrap();
        assert_eq!(as_the_game_shows(&t).unwrap().rgba[3], 0);
        let (t, _) = make(&c, "tx_path", 8, 8, 16, true).unwrap();
        let back = as_the_game_shows(&t).unwrap();
        assert!(back.rgba[3] == 255 && back.rgba[0] > 150, "{:?}", &back.rgba[0..4]);
        assert!(!t.color0_transparent);
    }

    #[test]
    fn opaque_fills_from_the_nearest_solid_texel_not_the_key_colour() {
        // a white key colour under see-through texels (as a game texture's colour 0)
        let mut c = checker(8, 8);
        for x in 0..8 {
            for y in [2usize, 3] {
                let i = (y * 8 + x) * 4;
                c.rgba[i..i + 4].copy_from_slice(&[255, 255, 255, 0]);
            }
        }
        let (t, _) = make(&c, "tx_path", 8, 8, 16, true).unwrap();
        let back = as_the_game_shows(&t).unwrap();
        assert!(
            back.rgba.chunks(4).all(|p| p[3] == 255 && !(p[0] > 200 && p[1] > 200 && p[2] > 200)),
            "no white left"
        );
    }
}
