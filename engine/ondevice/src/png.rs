//! A tiny PNG writer (and reader, for tests) for 8-bit RGBA pictures: what the Mac's
//! tools/gen_battle_data.py `_png` writes (no filter, zlib level 9). The compressed bytes may
//! differ from Python's zlib, the pixels never do.

use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib;

/// CRC-32 (the PNG / zip one): the chunks' check values, and the screen parts' (screen_art).
pub(crate) fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for part in parts {
        for &b in *part {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// A PNG file of a `w` × `h` RGBA picture (`rgba` = w × h × 4 bytes, rows top to bottom).
pub fn encode(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let row = w as usize * 4;
    let mut raw = Vec::with_capacity((row + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0); // filter: none
        raw.extend_from_slice(&rgba[y * row..(y + 1) * row]);
    }
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bits, RGBA, deflate, no filter set, no interlace
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &compress_to_vec_zlib(&raw, 9));
    chunk(&mut out, b"IEND", &[]);
    out
}

/// Reads an 8-bit RGBA, non-interlaced PNG back to (w, h, RGBA bytes); `None` for anything else.
/// Handles the five row filters, so it also reads other writers' files (tests compare pixels).
pub fn decode(file: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if file.len() < 8 || &file[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let (mut pos, mut w, mut h, mut idat) = (8, 0u32, 0u32, vec![]);
    while pos + 8 <= file.len() {
        let len = u32::from_be_bytes(file[pos..pos + 4].try_into().ok()?) as usize;
        let kind = &file[pos + 4..pos + 8];
        let data = file.get(pos + 8..pos + 8 + len)?;
        match kind {
            b"IHDR" => {
                if data.len() < 13 {
                    return None;
                }
                w = u32::from_be_bytes(data[0..4].try_into().ok()?);
                h = u32::from_be_bytes(data[4..8].try_into().ok()?);
                if data[8] != 8 || data[9] != 6 || data[12] != 0 {
                    return None;
                }
            }
            b"IDAT" => idat.extend_from_slice(data),
            _ => {}
        }
        pos += 12 + len;
    }
    let raw = decompress_to_vec_zlib(&idat).ok()?;
    let row = w as usize * 4;
    if (row + 1).checked_mul(h as usize).is_none_or(|need| raw.len() < need) {
        return None; // (before making room for a size the file only claims)
    }
    let mut out = vec![0u8; row * h as usize];
    for y in 0..h as usize {
        let line = raw.get(y * (row + 1)..(y + 1) * (row + 1))?;
        let (filter, src) = (line[0], &line[1..]);
        for x in 0..row {
            let a = if x >= 4 { out[y * row + x - 4] as i32 } else { 0 };
            let b = if y > 0 { out[(y - 1) * row + x] as i32 } else { 0 };
            let c = if x >= 4 && y > 0 { out[(y - 1) * row + x - 4] as i32 } else { 0 };
            let predict = match filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc {
                        a
                    } else if pb <= pc {
                        b
                    } else {
                        c
                    }
                }
                _ => return None,
            };
            out[y * row + x] = (src[x] as i32 + predict) as u8;
        }
    }
    Some((w, h, out))
}

#[cfg(test)]
mod tests {
    #[test]
    fn round_trip() {
        let px: Vec<u8> = (0..4 * 3 * 2).map(|i| i as u8 * 7).collect();
        let file = super::encode(3, 2, &px);
        assert_eq!(super::decode(&file), Some((3, 2, px)));
    }

    #[test]
    fn a_false_head_is_refused() {
        let file = super::encode(3, 2, &[7; 24]);
        // the head says it is 3 bytes long, and that is all it is
        let short = [&file[..8], &[0, 0, 0, 3], b"IHDR", &[0; 7]].concat();
        assert_eq!(super::decode(&short), None);
        // 65,535 x 65,535 pixels, in a file with 6
        let mut vast = file.clone();
        vast[16..24].copy_from_slice(&[0, 0, 255, 255, 0, 0, 255, 255]);
        assert_eq!(super::decode(&vast), None);
    }

    #[test]
    fn crc_of_iend() {
        // every PNG ends with the same IEND chunk: its CRC is AE 42 60 82
        assert_eq!(super::crc32(&[b"IEND"]), 0xAE42_6082);
    }
}
