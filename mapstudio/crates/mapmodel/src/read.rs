//! Small helpers for reading Nitro files: little-endian numbers, fixed-point numbers, 16-byte
//! names and the "dictionary" (info block) every Nitro section uses to list its items by name.
//!
//! Every read checks it stays inside the slice and returns [`Error::Format`] instead of
//! panicking, so a broken file gives a readable error, never a crash.

use crate::{Error, Result};

/// The bytes `at .. at + len` of `b`, or an error saying what was being read.
pub(crate) fn slice<'a>(b: &'a [u8], at: usize, len: usize, what: &str) -> Result<&'a [u8]> {
    // Rust note: `checked_add` returns `None` on overflow instead of wrapping round, so a huge
    // offset from a broken file can't make the range check pass by accident.
    let end = at.checked_add(len).ok_or_else(|| Error::Format(format!("{what}: offset overflows")))?;
    b.get(at..end).ok_or_else(|| {
        Error::Format(format!("{what}: bytes {at:#x}..{end:#x} are past the end ({:#x})", b.len()))
    })
}

/// A byte at `at`.
pub(crate) fn u8_at(b: &[u8], at: usize) -> Result<u8> {
    Ok(slice(b, at, 1, "u8")?[0])
}

/// A little-endian u16 at `at` (the DS stores the low byte first).
pub(crate) fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    let s = slice(b, at, 2, "u16")?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

/// A little-endian u32 at `at`.
pub(crate) fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    let s = slice(b, at, 4, "u32")?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// Bits `lo .. hi` of `v` (bit 0 = the lowest), shifted down: `bits(0b1101_0000, 4, 8) = 0b1101`.
pub(crate) fn bits(v: u32, lo: u32, hi: u32) -> u32 {
    (v >> lo) & ((1u32 << (hi - lo)) - 1)
}

/// The low `n` bits of `v` read as a signed (two's complement) number.
///
/// Rust note: `as` converts between number types. Shifting the field up to the top of an `i32`
/// and back down again copies its sign bit into all the bits above it ("sign extension").
pub(crate) fn signed(v: u32, n: u32) -> i32 {
    ((v << (32 - n)) as i32) >> (32 - n)
}

/// A DS "fx32" fixed-point number: a signed 32-bit integer counting 1/4096ths (12 fraction bits),
/// so `0x1000` = 1.0. Model scales, bone translations and texture matrices use it.
pub(crate) fn fx32(v: u32) -> f64 {
    v as i32 as f64 / 4096.0
}

/// A DS "fx16" fixed-point number: a signed 16-bit integer counting 1/4096ths (1 sign, 3 integer,
/// 12 fraction bits: -8 to just under 8). Vertex positions and rotation matrices use it.
pub(crate) fn fx16(v: u16) -> f64 {
    v as i16 as f64 / 4096.0
}

/// A 16-byte Nitro name at `at`: ASCII, padded with zero bytes (trimmed here).
pub(crate) fn name_at(b: &[u8], at: usize) -> Result<String> {
    let raw = slice(b, at, 16, "name")?;
    let end = raw.iter().position(|&c| c == 0).unwrap_or(16);
    // Rust note: `from_utf8_lossy` never fails: bytes that aren't valid text become '�'.
    Ok(String::from_utf8_lossy(&raw[..end]).into_owned())
}

/// Reads a Nitro **dictionary** ("info block") at `at`: a list of (data, name) pairs. Every list
/// in a Nitro file (models in MDL0, materials, shapes, bones, textures, palettes) is one.
///
/// Layout (offsets from the dictionary's start):
///
/// | Offset | Size | What |
/// |---|---|---|
/// | 0 | u8 | always 0 |
/// | 1 | u8 | count `n` |
/// | 2 | u16 | the whole dictionary's size in bytes |
/// | 4 | u16, u16, u32 | a header for the lookup tree (8, size, 0x17F); unused here |
/// | 12 | 4 × n | the lookup tree (a Patricia tree to find names fast); unused here |
/// | 12 + 4n | u16 | size of one data entry `d` |
/// | 14 + 4n | u16 | size of the data part |
/// | 16 + 4n | d × n | the data entries (often a u32 offset to the item) |
/// | 16 + 4n + dn | 16 × n | the names |
///
/// Returns each entry's `d` data bytes with its name.
pub(crate) fn dict(b: &[u8], at: usize) -> Result<Vec<(&[u8], String)>> {
    if u8_at(b, at)? != 0 {
        return Err(Error::Format(format!("dictionary at {at:#x} doesn't start with 0")));
    }
    let n = u8_at(b, at + 1)? as usize;
    let data_head = at + 12 + 4 * n;
    let d = u16_at(b, data_head)? as usize;
    let data = data_head + 4;
    let names = data + d * n;
    // Rust note: `(0..n).map(...).collect()` builds a Vec from each index; collecting into
    // `Result<Vec<_>>` stops at the first error and returns it.
    (0..n)
        .map(|i| Ok((slice(b, data + d * i, d, "dictionary entry")?, name_at(b, names + 16 * i)?)))
        .collect()
}

/// A dictionary whose entries are u32 offsets (the most common kind).
pub(crate) fn dict_offsets(b: &[u8], at: usize) -> Result<Vec<(usize, String)>> {
    dict(b, at)?
        .into_iter()
        .map(|(data, name)| {
            if data.len() < 4 {
                return Err(Error::Format(format!(
                    "dictionary of {name}: entries are {} bytes, not 4",
                    data.len()
                )));
            }
            Ok((u32_at(data, 0)? as usize, name))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_point() {
        assert_eq!(fx32(0x1000), 1.0);
        assert_eq!(fx32(0xFFFF_F800), -0.5);
        assert_eq!(fx16(0x8000), -8.0);
        assert_eq!(signed(0x3FF, 10), -1);
        assert_eq!(signed(0x1FF, 10), 511);
        assert_eq!(bits(0b1101_0000, 4, 8), 0b1101);
    }

    #[test]
    fn dictionary() {
        // A dictionary with two u32 entries named "a" and "bc".
        let mut b = vec![0u8, 2, 0, 0, 8, 0, 0, 0, 0x7F, 1, 0, 0];
        b.extend([0u8; 8]); // lookup tree, 4 bytes each
        b.extend([4u8, 0, 8 + 4, 0]); // entry size 4, data part size
        b.extend(0x10u32.to_le_bytes());
        b.extend(0x20u32.to_le_bytes());
        let mut name = [0u8; 16];
        name[0] = b'a';
        b.extend(name);
        name[0] = b'b';
        name[1] = b'c';
        b.extend(name);
        let d = dict_offsets(&b, 0).unwrap();
        assert_eq!(d, vec![(0x10, "a".to_string()), (0x20, "bc".to_string())]);
    }
}
