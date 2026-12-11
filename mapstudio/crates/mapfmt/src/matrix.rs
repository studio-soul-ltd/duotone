//! Map matrices: NARC `a/0/0/9` (416 in Black 2). A matrix lays map blocks (32 x 32 tiles each)
//! out in a grid.
//!
//! Layout (checked over every matrix: the size always matches exactly, no bytes after):
//!
//! ```text
//! +0  u32  flag: 1 = a zone id per block follows the map ids (the shared world maps: matrices
//!          0 and 175, 29 x 27 blocks), 0 = no zones (a building or a small area of its own)
//! +4  u16  width in blocks
//! +6  u16  height in blocks
//! +8  u32  map file (`a/0/0/8`) per block, row by row; 0xFFFFFFFF = no block there
//! ..  u32  zone per block, same order (only when the flag is 1)
//! ```

use crate::{bytes, Error, Result};

/// "No map block here" in [`Matrix::maps`].
pub const NO_MAP: u32 = 0xFFFF_FFFF;

/// One map matrix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matrix {
    /// Width in blocks.
    pub width: u16,
    /// Height in blocks.
    pub height: u16,
    /// Map file per block, row by row (`width * height` of them); [`NO_MAP`] = none.
    pub maps: Vec<u32>,
    /// Zone per block (same order), when the matrix has them (the flag is 1).
    pub zones: Option<Vec<u32>>,
    /// The flag's value when it is neither 0 nor 1 (never seen; kept so it would survive), else 0.
    pub raw_flag_extra: u32,
}

impl Matrix {
    /// Parses a matrix file.
    pub fn parse(b: &[u8]) -> Result<Matrix> {
        bytes::slice(b, 0, 8, "matrix header")?;
        let flag = bytes::u32_at(b, 0);
        let width = bytes::u16_at(b, 4);
        let height = bytes::u16_at(b, 6);
        let n = width as usize * height as usize;
        let has_zones = flag & 1 != 0;
        let want = 8 + 4 * n * if has_zones { 2 } else { 1 };
        if b.len() != want {
            return Err(Error::Format(format!(
                "matrix {width} x {height} (flag {flag}) should be {want} bytes, is {}",
                b.len()
            )));
        }
        // Rust note: `(0..n).map(..).collect()` builds a Vec from a counting loop.
        let maps = (0..n).map(|k| bytes::u32_at(b, 8 + 4 * k)).collect();
        let zones = has_zones.then(|| (0..n).map(|k| bytes::u32_at(b, 8 + 4 * (n + k))).collect());
        Ok(Matrix { width, height, maps, zones, raw_flag_extra: flag & !1 })
    }

    /// Writes the matrix back out.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + 8 * self.maps.len());
        bytes::put_u32(&mut out, self.raw_flag_extra | self.zones.is_some() as u32);
        bytes::put_u16(&mut out, self.width);
        bytes::put_u16(&mut out, self.height);
        for &m in &self.maps {
            bytes::put_u32(&mut out, m);
        }
        // Rust note: `if let Some(z) = ..` runs the block only when there is a value, naming it z.
        if let Some(zones) = &self.zones {
            for &z in zones {
                bytes::put_u32(&mut out, z);
            }
        }
        out
    }

    /// The map file of block (bx, by), `None` when it's outside or empty.
    pub fn map_at(&self, bx: usize, by: usize) -> Option<u32> {
        if bx >= self.width as usize || by >= self.height as usize {
            return None;
        }
        let m = self.maps[by * self.width as usize + bx];
        (m != NO_MAP).then_some(m)
    }

    /// The zone of block (bx, by), when the matrix has zones.
    pub fn zone_at(&self, bx: usize, by: usize) -> Option<u32> {
        if bx >= self.width as usize || by >= self.height as usize {
            return None;
        }
        // Rust note: `?` on an Option returns None early when it's None.
        let zones = self.zones.as_ref()?;
        Some(zones[by * self.width as usize + bx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_with_and_without_zones() {
        let m = Matrix {
            width: 2,
            height: 1,
            maps: vec![5, NO_MAP],
            zones: Some(vec![427, 0]),
            raw_flag_extra: 0,
        };
        let b = m.to_bytes();
        assert_eq!(b.len(), 8 + 16);
        assert_eq!(Matrix::parse(&b).unwrap(), m);
        assert_eq!(m.map_at(1, 0), None);
        assert_eq!(m.zone_at(0, 0), Some(427));
        let solo = Matrix { width: 1, height: 1, maps: vec![7], zones: None, raw_flag_extra: 0 };
        assert_eq!(Matrix::parse(&solo.to_bytes()).unwrap(), solo);
        assert!(Matrix::parse(&b[..20]).is_err());
    }
}
