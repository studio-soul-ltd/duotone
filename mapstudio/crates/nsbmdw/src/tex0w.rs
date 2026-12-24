//! TEX0 sections read into parts and written back byte for byte, with new textures appended:
//! how our own textures get into a zone's map texture set (`a/0/1/4`, an NSBTX = `BTX0` with
//! one TEX0; docs/MAP_STUDIO.md "Texture sets: our textures appended").
//!
//! Layout (offsets from the section's start; every one of the 409 vanilla sets is laid out this
//! way, blocks back to back with no padding, checked by `tests/rom_round_trip.rs`):
//!
//! ```text
//! 0x00 "TEX0", u32 section size
//! 0x08 u32 0
//! 0x0C u16 texel block size / 8,     0x0E u16 texture dictionary offset (0x3C)
//! 0x10 u32 0,                        0x14 u32 texel block offset
//! 0x18 u32 0
//! 0x1C u16 4×4 texel block size / 8, 0x1E u16 = the texture dictionary offset,  0x20 u32 0
//! 0x24 u32 4×4 texel block offset,   0x28 u32 4×4 info block offset
//! 0x2C u32 0
//! 0x30 u16 palette block size / 8,   0x32 u16 flags (0x8000 in 405 sets, 0 in 4)
//! 0x34 u32 palette dictionary offset, 0x38 u32 palette block offset
//! 0x3C texture dictionary, palette dictionary, texel block, 4×4 texels, 4×4 info, palettes
//! ```
//!
//! Dictionary entries: a texture = u32 `TEXIMAGE_PARAM` (bits 0–15 = offset / 8 in the texel
//! block; size, format, colour-0 bit) + u32 `width | height << 11 | 1 << 31` (all 35,076 vanilla
//! entries); a palette = u16 offset / 8 in the palette block + u16 1 for a four-colour palette
//! (format 2), else 0. Every vanilla palette starts on 16 bytes (the GPU's palette base counts
//! in 16-byte steps for every format but four-colour), so ours do too.
//!
//! Appending keeps every existing byte: new texels go after the old ones (8-byte aligned, as the
//! offset field counts in 8s), new palettes after the old ones (16-byte aligned), and only the
//! dictionaries are rebuilt (their trees from the names, as Nintendo's tools make them).
//! Format 5 (4 × 4 compressed) textures are kept when present but can't be added.

use crate::bytes::{put_u16, put_u32, slice, u16_at, u32_at};
use crate::dict::{Dict, Entry, Name};
use crate::{Error, Result};

/// The largest map texture set measured safe in melonDS (2026-12-02, `tools/debug/models_rom.py
/// --ladder`: Floccesy Woods' winter set at 270 KB of texels drew everything; at 334 KB the
/// people's sprites went black, at 398 KB the whole screen; docs/MAP_STUDIO.md "How big a texture
/// set loads"). The largest vanilla set is 171 KB.
pub const SET_TEXELS_MAX: usize = 270 * 1024;

/// A TEX0 section in parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tex0 {
    /// Texture dictionary (8-byte entries).
    pub textures: Dict,
    /// Palette dictionary (4-byte entries).
    pub palettes: Dict,
    /// Formats 1–4, 6, 7.
    pub texels: Vec<u8>,
    /// Format 5's 2-bit texels.
    pub texels_4x4: Vec<u8>,
    /// Format 5's u16 per 4 × 4 block.
    pub info_4x4: Vec<u8>,
    /// BGR555 colours.
    pub palette_block: Vec<u8>,
    /// The u16 at 0x32 (0x8000 in nearly every vanilla set; meaning unknown, kept).
    pub palette_flags: u16,
    /// The u32 fields at 0x08, 0x10, 0x18, 0x20, 0x2C (always 0 in vanilla, kept).
    pub zeros: [u32; 5],
}

/// A texture to add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTexture {
    /// ≤ 16 bytes, not already in the set.
    pub name: String,
    /// `TEXIMAGE_PARAM` without the offset (bits 16–31: repeat / flip, size, format, colour 0).
    pub params: u32,
    /// The texels (width × height × bits per texel / 8 bytes).
    pub texels: Vec<u8>,
    /// Its palette: name and BGR555 colours (none for direct-colour textures).
    pub palette: Option<(String, Vec<u16>)>,
}

impl NewTexture {
    /// Width in texels, from the size bits.
    pub fn width(&self) -> u32 {
        8 << ((self.params >> 20) & 7)
    }
    /// Height in texels.
    pub fn height(&self) -> u32 {
        8 << ((self.params >> 23) & 7)
    }
    /// The format (1–7).
    pub fn format(&self) -> u32 {
        (self.params >> 26) & 7
    }
    /// The bytes its texels must take.
    pub fn texel_bytes(&self) -> usize {
        let bpp = match self.format() {
            2 | 5 => 2,
            3 => 4,
            1 | 4 | 6 => 8,
            7 => 16,
            _ => 0,
        };
        (self.width() * self.height()) as usize * bpp / 8
    }
    /// Makes every texel fully see-through (the GPU draws nothing where it's bound), its name, size
    /// and palette as they were. Only the formats whose texels hold their own alpha (1 and 6).
    pub fn clear(&mut self) -> Result<()> {
        if !matches!(self.format(), 1 | 6) {
            return Err(Error::Format(format!(
                "texture {:?}: format {} has no alpha of its own, so it can't be cleared",
                self.name,
                self.format()
            )));
        }
        self.texels.fill(0);
        Ok(())
    }
}

impl Default for Tex0 {
    fn default() -> Self {
        Tex0::new()
    }
}

impl Tex0 {
    /// An empty set (palette flags as vanilla's: 0x8000).
    pub fn new() -> Tex0 {
        Tex0 {
            textures: Dict::new(8),
            palettes: Dict::new(4),
            texels: Vec::new(),
            texels_4x4: Vec::new(),
            info_4x4: Vec::new(),
            palette_block: Vec::new(),
            palette_flags: 0x8000,
            zeros: [0; 5],
        }
    }

    /// Reads a TEX0 section (`sec` starts at "TEX0"; bytes past its size field are ignored).
    pub fn parse(sec: &[u8]) -> Result<Tex0> {
        if sec.get(0..4) != Some(b"TEX0") {
            return Err(Error::Format("not a TEX0 section".into()));
        }
        let size = u32_at(sec, 4)? as usize;
        let sec = slice(sec, 0, size)?;
        let tex_len = (u16_at(sec, 0x0C)? as usize) << 3;
        let tex_dict = u16_at(sec, 0x0E)? as usize;
        let tex_at = u32_at(sec, 0x14)? as usize;
        let c_len = (u16_at(sec, 0x1C)? as usize) << 3;
        let c_at = u32_at(sec, 0x24)? as usize;
        let ci_at = u32_at(sec, 0x28)? as usize;
        let pal_len = (u16_at(sec, 0x30)? as usize) << 3;
        let palette_flags = u16_at(sec, 0x32)?;
        let pal_dict = u32_at(sec, 0x34)? as usize;
        let pal_at = u32_at(sec, 0x38)? as usize;
        let (textures, tsize, _) = Dict::parse(sec, tex_dict)?;
        let (palettes, psize, _) = Dict::parse(sec, pal_dict)?;
        // The layout `to_bytes` writes; anything else can't be written back the same.
        let expect = [
            (tex_dict, 0x3C),
            (pal_dict, tex_dict + tsize),
            (tex_at, pal_dict + psize),
            (c_at, tex_at + tex_len),
            (ci_at, c_at + c_len),
            (pal_at, ci_at + c_len / 2),
            (size, pal_at + pal_len),
        ];
        if expect.iter().any(|(a, b)| a != b) || u16_at(sec, 0x1E)? as usize != tex_dict {
            return Err(Error::Format(format!("TEX0 blocks aren't in the usual order: {expect:x?}")));
        }
        let zeros = [
            u32_at(sec, 0x08)?,
            u32_at(sec, 0x10)?,
            u32_at(sec, 0x18)?,
            u32_at(sec, 0x20)?,
            u32_at(sec, 0x2C)?,
        ];
        Ok(Tex0 {
            textures,
            palettes,
            texels: slice(sec, tex_at, tex_len)?.to_vec(),
            texels_4x4: slice(sec, c_at, c_len)?.to_vec(),
            info_4x4: slice(sec, ci_at, c_len / 2)?.to_vec(),
            palette_block: slice(sec, pal_at, pal_len)?.to_vec(),
            palette_flags,
            zeros,
        })
    }

    /// Writes the section.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let td = self.textures.to_bytes()?;
        let pd = self.palettes.to_bytes()?;
        let fits = |len: usize, what: &str| {
            if !len.is_multiple_of(8) || len >> 3 > 0xFFFF {
                Err(Error::Format(format!("{what}: {len} bytes (must be a multiple of 8, under 512 KB)")))
            } else {
                Ok((len >> 3) as u16)
            }
        };
        let tex_len = fits(self.texels.len(), "texel block")?;
        let c_len = fits(self.texels_4x4.len(), "4x4 texel block")?;
        let pal_len = fits(self.palette_block.len(), "palette block")?;
        if self.info_4x4.len() * 2 != self.texels_4x4.len() {
            return Err(Error::Format("4x4 info block isn't half the 4x4 texel block".into()));
        }
        let tex_dict = 0x3C;
        let pal_dict = tex_dict + td.len();
        let tex_at = pal_dict + pd.len();
        let c_at = tex_at + self.texels.len();
        let ci_at = c_at + self.texels_4x4.len();
        let pal_at = ci_at + self.info_4x4.len();
        let size = pal_at + self.palette_block.len();

        let mut o = Vec::with_capacity(size);
        o.extend_from_slice(b"TEX0");
        put_u32(&mut o, size as u32);
        put_u32(&mut o, self.zeros[0]);
        put_u16(&mut o, tex_len);
        put_u16(&mut o, tex_dict as u16);
        put_u32(&mut o, self.zeros[1]);
        put_u32(&mut o, tex_at as u32);
        put_u32(&mut o, self.zeros[2]);
        put_u16(&mut o, c_len);
        put_u16(&mut o, tex_dict as u16);
        put_u32(&mut o, self.zeros[3]);
        put_u32(&mut o, c_at as u32);
        put_u32(&mut o, ci_at as u32);
        put_u32(&mut o, self.zeros[4]);
        put_u16(&mut o, pal_len);
        put_u16(&mut o, self.palette_flags);
        put_u32(&mut o, pal_dict as u32);
        put_u32(&mut o, pal_at as u32);
        o.extend_from_slice(&td);
        o.extend_from_slice(&pd);
        o.extend_from_slice(&self.texels);
        o.extend_from_slice(&self.texels_4x4);
        o.extend_from_slice(&self.info_4x4);
        o.extend_from_slice(&self.palette_block);
        Ok(o)
    }

    /// The texture names in the set.
    pub fn texture_names(&self) -> Vec<String> {
        self.textures.entries.iter().map(|e| e.name.text()).collect()
    }

    /// The palette names in the set.
    pub fn palette_names(&self) -> Vec<String> {
        self.palettes.entries.iter().map(|e| e.name.text()).collect()
    }

    /// Texel + palette bytes: what the set takes in texture / palette VRAM.
    pub fn vram_bytes(&self) -> (usize, usize) {
        (self.texels.len() + self.texels_4x4.len() + self.info_4x4.len(), self.palette_block.len())
    }

    /// The texture `name` as [`Tex0::add`] takes it, texels and palette byte for byte: how a
    /// texture goes from one set to another. `palette` is the palette the material binds with it
    /// (`None` for a direct-colour texture). A set doesn't store how many colours a palette has:
    /// it is read up to the next palette, at most what the format can index.
    pub fn texture(&self, name: &Name, palette: Option<&Name>) -> Result<NewTexture> {
        let lacks =
            |what: &str, n: &Name| Error::Format(format!("the texture set has no {what} {:?}", n.text()));
        let entry =
            self.textures.entries.iter().find(|e| e.name == *name).ok_or_else(|| lacks("texture", name))?;
        let params = u32_at(&entry.data, 0)?;
        let mut t =
            NewTexture { name: name.text(), params: params & 0xFFFF_0000, texels: Vec::new(), palette: None };
        let most_colours = match t.format() {
            1 => 32,
            2 => 4,
            3 => 16,
            4 => 256,
            6 => 8,
            7 => 0,
            f => return Err(Error::Format(format!("texture {:?}: format {f} can't be taken out", t.name))),
        };
        t.texels = slice(&self.texels, ((params & 0xFFFF) as usize) << 3, t.texel_bytes())?.to_vec();
        if most_colours > 0 {
            let pn = palette
                .ok_or_else(|| Error::Format(format!("texture {:?} needs a palette's name", t.name)))?;
            let start = |e: &Entry| u16_at(&e.data, 0).map(|v| (v as usize) << 3);
            let entry =
                self.palettes.entries.iter().find(|e| e.name == *pn).ok_or_else(|| lacks("palette", pn))?;
            let at = start(entry)?;
            // Rust note: collecting `Result`s stops at the first error; `?` then hands it on.
            let starts = self.palettes.entries.iter().map(start).collect::<Result<Vec<_>>>()?;
            let next = starts.into_iter().filter(|&s| s > at).min().unwrap_or(self.palette_block.len());
            let bytes = slice(&self.palette_block, at, (next - at).min(most_colours * 2))?;
            let colours = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
            t.palette = Some((pn.text(), colours));
        }
        Ok(t)
    }

    /// Appends `t` (its texels after the old ones, its palette after the old palettes). A
    /// palette whose name is already in the set with the same colours is shared, not added.
    pub fn add(&mut self, t: &NewTexture) -> Result<()> {
        let name = Name::new(&t.name);
        if t.name.is_empty() || t.name.len() > 16 {
            return Err(Error::Format(format!("texture name {:?}: 1 to 16 bytes", t.name)));
        }
        if self.textures.entries.iter().any(|e| e.name == name) {
            return Err(Error::Format(format!("the texture set already has a texture called {:?}", t.name)));
        }
        let format = t.format();
        if format == 0 || format == 5 {
            return Err(Error::Format(format!("texture {:?}: format {format} can't be added", t.name)));
        }
        if t.texels.len() != t.texel_bytes() {
            return Err(Error::Format(format!(
                "texture {:?}: {} texel bytes, the size says {}",
                t.name,
                t.texels.len(),
                t.texel_bytes()
            )));
        }
        if self.textures.entries.len() >= 255 {
            return Err(Error::Format("a texture set holds at most 255 textures".into()));
        }
        // The palette first (so a failure leaves the set as it was).
        let mut new_palette = None;
        if let Some((pname, colours)) = &t.palette {
            let pn = Name::new(pname);
            if pname.is_empty() || pname.len() > 16 {
                return Err(Error::Format(format!("palette name {pname:?}: 1 to 16 bytes")));
            }
            let bytes: Vec<u8> = colours.iter().flat_map(|c| c.to_le_bytes()).collect();
            match self.palettes.entries.iter().find(|e| e.name == pn) {
                Some(e) => {
                    let at = (u16::from_le_bytes([e.data[0], e.data[1]]) as usize) << 3;
                    if self.palette_block.get(at..at + bytes.len()) != Some(&bytes[..]) {
                        return Err(Error::Format(format!(
                            "the texture set already has a different palette called {pname:?}"
                        )));
                    }
                }
                None => {
                    if self.palettes.entries.len() >= 255 {
                        return Err(Error::Format("a texture set holds at most 255 palettes".into()));
                    }
                    new_palette = Some((pn, bytes));
                }
            }
        }
        while !self.texels.len().is_multiple_of(8) {
            self.texels.push(0);
        }
        let at = self.texels.len();
        if (at + t.texels.len()) >> 3 > 0xFFFF {
            return Err(Error::Format("the texel block would pass 512 KB".into()));
        }
        self.texels.extend_from_slice(&t.texels);
        let mut data = Vec::with_capacity(8);
        put_u32(&mut data, (t.params & 0xFFFF_0000) | (at >> 3) as u32);
        put_u32(&mut data, (t.width() & 0x7FF) | ((t.height() & 0x7FF) << 11) | (1 << 31));
        self.textures.entries.push(Entry { name, data });
        if let Some((pn, mut bytes)) = new_palette {
            while !self.palette_block.len().is_multiple_of(16) {
                self.palette_block.push(0);
            }
            let pat = self.palette_block.len();
            while !bytes.len().is_multiple_of(8) {
                bytes.push(0);
            }
            self.palette_block.extend_from_slice(&bytes);
            let mut data = Vec::with_capacity(4);
            put_u16(&mut data, (pat >> 3) as u16);
            put_u16(&mut data, u16::from(format == 2));
            self.palettes.entries.push(Entry { name: pn, data });
        }
        // the block sizes are stored / 8
        while !self.texels.len().is_multiple_of(8) {
            self.texels.push(0);
        }
        Ok(())
    }
}

/// An NSBTX (`BTX0`) file: its 0x14-byte header kept, its TEX0 in parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Btx0 {
    /// Bytes 4..8 (byte-order mark 0xFEFF, version 1) and 0x0C..0x10 (header size, 1 section).
    pub header: [u8; 8],
    pub tex0: Tex0,
}

impl Btx0 {
    /// Reads an NSBTX with one TEX0 section right after its 0x14-byte header.
    pub fn parse(b: &[u8]) -> Result<Btx0> {
        if b.get(0..4) != Some(b"BTX0") || u16_at(b, 0x0E)? != 1 || u32_at(b, 0x10)? != 0x14 {
            return Err(Error::Format("not an NSBTX with one section".into()));
        }
        if u32_at(b, 8)? as usize != b.len() {
            return Err(Error::Format("NSBTX size field doesn't match the file".into()));
        }
        let mut header = [0u8; 8];
        header[..4].copy_from_slice(slice(b, 4, 4)?);
        header[4..].copy_from_slice(slice(b, 0x0C, 4)?);
        let tex0 = Tex0::parse(slice(b, 0x14, b.len() - 0x14)?)?;
        if 0x14 + u32_at(b, 0x18)? as usize != b.len() {
            return Err(Error::Format("NSBTX has bytes after its TEX0".into()));
        }
        Ok(Btx0 { header, tex0 })
    }

    /// A new NSBTX around `tex0` (header as vanilla's).
    pub fn new(tex0: Tex0) -> Btx0 {
        Btx0 { header: [0xFF, 0xFE, 0x01, 0x00, 0x10, 0x00, 0x01, 0x00], tex0 }
    }

    /// Writes the file.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let sec = self.tex0.to_bytes()?;
        let mut o = Vec::with_capacity(0x14 + sec.len());
        o.extend_from_slice(b"BTX0");
        o.extend_from_slice(&self.header[..4]);
        put_u32(&mut o, (0x14 + sec.len()) as u32);
        o.extend_from_slice(&self.header[4..]);
        put_u32(&mut o, 0x14);
        o.extend_from_slice(&sec);
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tex(name: &str, format: u32, pal: Option<(&str, usize)>) -> NewTexture {
        // 8 × 8; params: size bits 0 (8 × 8), format, repeat s / t.
        let params = (format << 26) | (3 << 16);
        let mut t = NewTexture {
            name: name.into(),
            params,
            texels: Vec::new(),
            palette: pal.map(|(n, c)| (n.to_string(), vec![0x7FFF; c])),
        };
        t.texels = (0..t.texel_bytes()).map(|i| i as u8).collect();
        t
    }

    #[test]
    fn empty_set_writes_and_reads_back() {
        let s = Tex0::new();
        let b = s.to_bytes().unwrap();
        assert_eq!(Tex0::parse(&b).unwrap(), s);
    }

    #[test]
    fn appending_keeps_old_bytes_and_aligns() {
        let mut s = Tex0::new();
        s.add(&tex("four", 2, Some(("four_pl", 4)))).unwrap();
        let before = s.clone();
        s.add(&tex("sixteen", 3, Some(("sixteen_pl", 16)))).unwrap();
        s.add(&tex("direct", 7, None)).unwrap();
        // old texels and palettes untouched at the front
        assert_eq!(&s.texels[..before.texels.len()], &before.texels[..]);
        assert_eq!(&s.palette_block[..before.palette_block.len()], &before.palette_block[..]);
        // the 16-colour palette starts on 16 bytes (the four-colour one took 8)
        let off =
            u16::from_le_bytes([s.palettes.entries[1].data[0], s.palettes.entries[1].data[1]]) as usize * 8;
        assert_eq!(off % 16, 0);
        assert_eq!(s.palettes.entries[0].data[2], 1, "four-colour flag");
        assert_eq!(s.palettes.entries[1].data[2], 0);
        // round trip
        let back = Tex0::parse(&s.to_bytes().unwrap()).unwrap();
        assert_eq!(back, s);
        // a clash is refused and changes nothing
        let snap = s.clone();
        assert!(s.add(&tex("four", 2, None)).is_err());
        assert!(s.add(&tex("x", 3, Some(("four_pl", 16)))).is_err());
        assert_eq!(s, snap);
        // a palette with the same name and colours is shared
        s.add(&tex("four2", 2, Some(("four_pl", 4)))).unwrap();
        assert_eq!(s.palettes.entries.len(), snap.palettes.entries.len());
    }

    /// A texture taken out of a set and put into another is the same texture, its palette no
    /// longer than it was; a missing one is named.
    #[test]
    fn a_texture_moves_between_sets_unchanged() {
        let four = tex("four", 2, Some(("four_pl", 4)));
        let sixteen = tex("sixteen", 3, Some(("sixteen_pl", 16)));
        let alpha = tex("alpha", 6, Some(("alpha_pl", 8)));
        let direct = tex("direct", 7, None);
        let mut s = Tex0::new();
        for t in [&four, &sixteen, &alpha, &direct] {
            s.add(t).unwrap();
        }
        for t in [&sixteen, &alpha, &direct] {
            let palette = t.palette.as_ref().map(|(n, _)| Name::new(n));
            let got = s.texture(&Name::new(&t.name), palette.as_ref()).unwrap();
            // (a set's entry doesn't hold the repeat bits 16-19: the material's own do)
            assert_eq!(got.params & 0xFFF0_0000, t.params & 0xFFF0_0000);
            assert_eq!((&got.texels, &got.palette), (&t.texels, &t.palette));
        }
        // four colours take 8 bytes and the next palette starts on 16: no more than four come out
        let got = s.texture(&Name::new("four"), Some(&Name::new("four_pl"))).unwrap();
        assert_eq!(got.palette, four.palette);
        let missing = s.texture(&Name::new("none"), None).unwrap_err();
        assert!(missing.to_string().contains("no texture \"none\""), "{missing}");
        assert!(s.texture(&Name::new("four"), None).is_err(), "no palette named");
        assert!(s.texture(&Name::new("four"), Some(&Name::new("x_pl"))).is_err());
    }

    #[test]
    fn a_cleared_texture_keeps_its_size_and_palette() {
        let mut haze = NewTexture { texels: vec![0x58; 64], ..tex("haze", 6, Some(("haze_pl", 8))) };
        let before = haze.clone();
        haze.clear().unwrap();
        assert!(haze.texels.iter().all(|t| *t == 0));
        assert_eq!(NewTexture { texels: before.texels.clone(), ..haze }, before);
        assert!(tex("solid", 3, Some(("solid_pl", 16))).clear().is_err());
    }

    #[test]
    fn btx0_wraps() {
        let mut s = Tex0::new();
        s.add(&tex("a", 4, Some(("a_pl", 256)))).unwrap();
        let f = Btx0::new(s);
        let b = f.to_bytes().unwrap();
        assert_eq!(&b[0..4], b"BTX0");
        assert_eq!(Btx0::parse(&b).unwrap(), f);
    }
}
