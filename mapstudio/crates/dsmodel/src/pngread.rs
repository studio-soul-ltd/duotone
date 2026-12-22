//! Reading PNG pictures as RGBA8 (any colour type / bit depth the png crate knows).

use crate::{bad, Result, SrcTexture};

/// Decodes PNG bytes into a [`SrcTexture`] called `name`.
pub fn decode(name: &str, bytes: &[u8]) -> Result<SrcTexture> {
    if bytes.get(0..8) != Some(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A][..]) {
        if bytes.get(0..3) == Some(&[0xFF, 0xD8, 0xFF][..]) {
            return bad(format!("texture {name}: JPEG isn't read: save it as PNG"));
        }
        return bad(format!("texture {name}: not a PNG"));
    }
    let mut dec = png::Decoder::new(bytes);
    // Rust note: `Transformations` are bit flags; `|` combines them. EXPAND turns palettes and
    // low bit depths into 8-bit channels, STRIP_16 makes 16-bit channels 8-bit.
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().map_err(|e| crate::Error::Format(format!("texture {name}: {e}")))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info =
        reader.next_frame(&mut buf).map_err(|e| crate::Error::Format(format!("texture {name}: {e}")))?;
    let (w, h) = (info.width, info.height);
    let px = (w * h) as usize;
    let data = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => data.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return bad(format!("texture {name}: palette PNG wasn't expanded")),
    };
    if rgba.len() != px * 4 {
        return bad(format!("texture {name}: unexpected PNG size"));
    }
    Ok(SrcTexture { name: name.into(), width: w, height: h, rgba })
}

/// Writes RGBA8 pixels as PNG bytes (fixtures, tests).
pub fn encode(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, width, height);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().expect("PNG header into memory");
        w.write_image_data(rgba).expect("PNG data into memory");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip() {
        let px: Vec<u8> = (0..16 * 4).map(|i| (i * 7) as u8).collect();
        let t = decode("t", &encode(4, 4, &px)).unwrap();
        assert_eq!((t.width, t.height), (4, 4));
        assert_eq!(t.rgba, px);
    }
}
