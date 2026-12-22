//! Little helpers for reading and writing little-endian numbers in byte buffers.
//!
//! The DS is little-endian: the low byte of a number comes first. Reading goes through
//! `ndsfs::u16_at` / `u32_at` (which return an error instead of panicking past the end); writing
//! appends to a `Vec<u8>` or overwrites bytes already there (to fill in an offset once we know it).

use crate::{Error, Result};

/// A byte at `at`, or an error past the end.
pub fn u8_at(b: &[u8], at: usize) -> Result<u8> {
    // Rust note: `.copied()` turns the `Option<&u8>` that `get` gives into an `Option<u8>`.
    b.get(at).copied().ok_or_else(|| Error::Format(format!("byte at {at:#x} is past the end")))
}

/// A little-endian u16 at `at`.
pub fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    Ok(ndsfs::u16_at(b, at)?)
}

/// A little-endian u32 at `at`.
pub fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    Ok(ndsfs::u32_at(b, at)?)
}

/// `len` bytes starting at `at`, or an error when they run past the end.
pub fn slice(b: &[u8], at: usize, len: usize) -> Result<&[u8]> {
    b.get(at..at + len)
        .ok_or_else(|| Error::Format(format!("{len} bytes at {at:#x} run past the end ({:#x})", b.len())))
}

/// Appends a u16.
pub fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Appends a u32.
pub fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// Overwrites the u16 at `at` (it must already be there).
pub fn set_u16(out: &mut [u8], at: usize, v: u16) {
    out[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// Overwrites the u32 at `at`.
pub fn set_u32(out: &mut [u8], at: usize, v: u32) {
    out[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

/// Pads `out` with zero bytes until its length is a multiple of 4 (every Nitro block starts on a
/// 4-byte boundary).
pub fn align4(out: &mut Vec<u8>) {
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}
