//! Our converted textures as TEX0: a section of their own (inside our NSBMD, or a stand-alone
//! NSBTX), or appended to a copy of a zone's texture set (Phase 4b, [`append`]). The section
//! itself is `nsbmdw::tex0w` (layout, alignment and the byte-for-byte round trip are there).
//!
//! Format 5 (4 × 4 compressed) isn't written.

use crate::texture::DsTexture;
use crate::{bad, Result};
use nsbmdw::tex0w::{NewTexture, Tex0};

/// The `TEXIMAGE_PARAM` word of `t` at texel offset `offset` (bytes).
pub fn teximage_param(t: &DsTexture, offset: usize) -> u32 {
    let log = |n: u32| n.trailing_zeros() - 3;
    ((offset >> 3) as u32 & 0xFFFF)
        | (log(t.width) << 20)
        | (log(t.height) << 23)
        | ((t.format.code() as u32) << 26)
        | (u32::from(t.color0_transparent) << 29)
}

/// The palette name a texture gets (`<texture>_pl`, Nintendo's habit; cut to 16 bytes).
pub fn palette_name(tex_name: &str) -> String {
    let base: String = tex_name.chars().take(13).collect();
    format!("{base}_pl")
}

/// `t` as a texture to add to a set (its palette named by [`palette_name`]).
pub fn new_texture(t: &DsTexture) -> NewTexture {
    NewTexture {
        name: t.name.clone(),
        params: teximage_param(t, 0),
        texels: t.texels.clone(),
        palette: (!t.palette.is_empty()).then(|| (palette_name(&t.name), t.palette.clone())),
    }
}

/// Appends `textures` to `set` (names must not be in it yet).
pub fn append(set: &mut Tex0, textures: &[DsTexture]) -> Result<()> {
    for t in textures {
        if t.name.len() > 16 {
            return bad(format!("texture name {:?} is longer than 16 bytes", t.name));
        }
        set.add(&new_texture(t))?;
    }
    Ok(())
}

/// Writes a TEX0 section for `textures` alone (names must be unique and ≤ 16 bytes).
pub fn write(textures: &[DsTexture]) -> Result<Vec<u8>> {
    let mut set = Tex0::new();
    append(&mut set, textures)?;
    Ok(set.to_bytes()?)
}

/// A stand-alone NSBTX (`BTX0` container, one TEX0 section).
pub fn nsbtx(tex0: &[u8]) -> Vec<u8> {
    let mut o = Vec::with_capacity(0x14 + tex0.len());
    o.extend_from_slice(b"BTX0");
    o.extend_from_slice(&[0xFF, 0xFE, 0x01, 0x00]);
    o.extend_from_slice(&((0x14 + tex0.len()) as u32).to_le_bytes());
    o.extend_from_slice(&[0x10, 0x00, 0x01, 0x00, 0x14, 0x00, 0x00, 0x00]);
    o.extend_from_slice(tex0);
    o
}

/// The bytes of all texels and palettes (what the textures take in VRAM).
pub fn vram_bytes(textures: &[DsTexture]) -> (usize, usize) {
    let texels = textures.iter().map(|t| t.texels.len()).sum();
    let pals = textures.iter().map(|t| (t.palette.len() * 2).div_ceil(16) * 16).sum();
    (texels, pals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::{convert, TexOptions};
    use crate::SrcTexture;

    #[test]
    fn writes_what_mapmodel_reads() {
        // A 16 × 8 picture: left half red, right half see-through; and an 8 × 8 soft fade.
        let mut a = Vec::new();
        for _y in 0..8 {
            for x in 0..16 {
                a.extend(if x < 8 { [255, 0, 0, 255] } else { [0, 0, 0, 0] });
            }
        }
        let mut b = Vec::new();
        for _y in 0..8 {
            for x in 0..8u8 {
                b.extend([0, 0, 255, x * 36]);
            }
        }
        let texs = [
            convert(
                &SrcTexture { name: "half".into(), width: 16, height: 8, rgba: a.clone() },
                TexOptions::default(),
            ),
            convert(&SrcTexture { name: "fade".into(), width: 8, height: 8, rgba: b }, TexOptions::default()),
        ];
        let sec = write(&texs).unwrap();
        let back = mapmodel::parse_textures(&nsbtx(&sec)).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!((back[0].name.as_str(), back[0].width, back[0].height), ("half", 16, 8));
        assert_eq!(back[0].palette_name.as_deref(), Some("half_pl"));
        assert_eq!(&back[0].rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(back[0].rgba[8 * 4 + 3], 0);
        assert_eq!(back[1].format, 6);
        assert!(back[1].rgba[3] < 10 && back[1].rgba[7 * 4 + 3] > 240);
    }
}
