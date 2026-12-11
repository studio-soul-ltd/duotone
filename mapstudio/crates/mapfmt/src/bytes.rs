//! Small helpers for reading and writing little-endian numbers (shared by every format here).

use crate::{Error, Result};

/// The bytes `at..at + len` of `b`, or a clear error naming `what` when they run past the end.
pub(crate) fn slice<'a>(b: &'a [u8], at: usize, len: usize, what: &str) -> Result<&'a [u8]> {
    // Rust note: `'a` is a *lifetime*: it says the returned slice borrows from `b`, so it can't
    // outlive the bytes it points into. The compiler checks this for us.
    b.get(at..at + len).ok_or_else(|| {
        Error::Format(format!("{what}: {len} bytes at {at:#x} run past the end ({} bytes)", b.len()))
    })
}

/// A fixed-size array copied out of `b` (e.g. one 8-byte tile).
pub(crate) fn array<const N: usize>(b: &[u8], at: usize, what: &str) -> Result<[u8; N]> {
    // Rust note: `const N: usize` is a *const generic*: the same function works for any array
    // length, chosen by the caller's type (`array::<8>(..)` or from the variable it's put into).
    let s = slice(b, at, N, what)?;
    let mut out = [0u8; N];
    out.copy_from_slice(s);
    Ok(out)
}

pub(crate) fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

pub(crate) fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

pub(crate) fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

pub(crate) fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
