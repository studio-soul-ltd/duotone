//! The game-memory seam: all the reader is given is "read the game's memory".
//!
//! [`GameMemory`] is one function, `read(address, buffer)`. Its adapters:
//!
//! - [`Ram`]: a slice of the DS's main RAM (4 MB at 0x0200_0000) borrowed for a moment, as the
//!   app's emulator thread has it (the app's C++ hands the C interface a read function instead:
//!   engine/capi `DuoGameMemory`, which is also a [`GameMemory`]).
//! - [`RamDump`]: a saved memory dump (the main RAM written to a file), for tests and tools.
//!
//! Writing is a second trait beside it, [`GameMemoryWrite`] (`write(address, bytes)`), for the
//! one part that writes: the battle engine's Battle link (engine/host `link`: the relay's
//! requests, a wild Pokémon's rolled affixes). Everything that only reads keeps taking
//! `&impl GameMemory`. Its adapters: [`RamMut`] (a slice the caller may change: the Pretend game
//! in tests) and the app's C++ write function (engine/capi `DuoGameMemory.write`).

use std::path::Path;

/// The DS's main RAM: 4 MB from this address (mirrored above; the game uses this copy).
pub const MAIN_RAM: u32 = 0x0200_0000;
pub const MAIN_RAM_SIZE: u32 = 0x0040_0000;

/// An address in main RAM (where every pointer the reader follows must point).
pub fn in_main_ram(addr: u32) -> bool {
    (MAIN_RAM..MAIN_RAM + MAIN_RAM_SIZE).contains(&addr)
}

/// Something that can read the game's memory.
///
/// Rust note: a *trait* is a set of functions a type promises to have (like an interface in
/// other languages). Code written against `impl GameMemory` works with any adapter.
pub trait GameMemory {
    /// Fills `out` with the bytes at `addr`…; false (and `out` left as it was or partly filled)
    /// when any of them isn't readable.
    fn read(&self, addr: u32, out: &mut [u8]) -> bool;

    /// A little-endian u8 / u16 / u32 at `addr` (None when it can't be read).
    fn u8_at(&self, addr: u32) -> Option<u8> {
        let mut b = [0u8; 1];
        self.read(addr, &mut b).then_some(b[0])
    }

    fn u16_at(&self, addr: u32) -> Option<u16> {
        let mut b = [0u8; 2];
        self.read(addr, &mut b).then(|| u16::from_le_bytes(b))
    }

    fn u32_at(&self, addr: u32) -> Option<u32> {
        let mut b = [0u8; 4];
        self.read(addr, &mut b).then(|| u32::from_le_bytes(b))
    }

    /// `len` bytes at `addr` (None when they can't all be read).
    fn bytes(&self, addr: u32, len: usize) -> Option<Vec<u8>> {
        let mut v = vec![0u8; len];
        self.read(addr, &mut v).then_some(v)
    }

    /// A pointer at `addr` that points into main RAM (None for null, junk or unreadable).
    fn pointer_at(&self, addr: u32) -> Option<u32> {
        self.u32_at(addr).filter(|&p| in_main_ram(p))
    }
}

/// Something that can also write the game's memory (the Battle link's requests).
///
/// Rust note: `GameMemoryWrite: GameMemory` makes this a *subtrait*: whatever can write can also
/// read, so a function that takes `&mut impl GameMemoryWrite` may call `read` too.
pub trait GameMemoryWrite: GameMemory {
    /// Writes `bytes` at `addr`…; false (and nothing written) when any of them isn't writable.
    fn write(&mut self, addr: u32, bytes: &[u8]) -> bool;

    /// A little-endian u32 at `addr`.
    fn write_u32(&mut self, addr: u32, value: u32) -> bool {
        self.write(addr, &value.to_le_bytes())
    }
}

/// Main RAM as a slice: `ram[0]` is the byte at [`MAIN_RAM`].
///
/// Rust note: `'a` is a *lifetime*: the slice is borrowed, and the compiler checks the `Ram`
/// is never used after the memory it borrows is gone.
#[derive(Clone, Copy)]
pub struct Ram<'a>(pub &'a [u8]);

impl GameMemory for Ram<'_> {
    fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        let Some(start) = addr.checked_sub(MAIN_RAM) else { return false };
        let start = start as usize;
        // Rust note: `get(a..b)` gives None instead of stopping the program when the range is
        // outside the slice.
        match self.0.get(start..start + out.len()) {
            Some(src) => {
                out.copy_from_slice(src);
                true
            }
            None => false,
        }
    }
}

/// Main RAM as a slice the holder may change (reads as [`Ram`] does).
pub struct RamMut<'a>(pub &'a mut [u8]);

impl GameMemory for RamMut<'_> {
    fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        Ram(self.0).read(addr, out)
    }
}

impl GameMemoryWrite for RamMut<'_> {
    fn write(&mut self, addr: u32, bytes: &[u8]) -> bool {
        let Some(start) = addr.checked_sub(MAIN_RAM) else { return false };
        let start = start as usize;
        // Rust note: `get_mut(a..b)` is `get` for a slice we may change: None when the range is
        // outside it, so nothing is written past the end.
        match self.0.get_mut(start..start + bytes.len()) {
            Some(dst) => {
                dst.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }
}

/// A saved memory dump: main RAM written to a file (4 MB, the byte at [`MAIN_RAM`] first). Made
/// from a test window with tools/debug/ram_dump.py (the control port's `read`). A dump holds the
/// game's code and data, so dumps stay in build/ (git-ignored), never in the repository.
pub struct RamDump {
    bytes: Vec<u8>,
}

impl RamDump {
    pub fn new(bytes: Vec<u8>) -> RamDump {
        RamDump { bytes }
    }

    pub fn load(path: &Path) -> std::io::Result<RamDump> {
        Ok(RamDump { bytes: std::fs::read(path)? })
    }

    pub fn ram(&self) -> Ram<'_> {
        Ram(&self.bytes)
    }
}

impl GameMemory for RamDump {
    fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        self.ram().read(addr, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_inside_main_ram_and_refuses_outside() {
        let mut bytes = vec![0u8; 64];
        bytes[8..12].copy_from_slice(&0x0201_0000u32.to_le_bytes());
        bytes[12..14].copy_from_slice(&0xBEEFu16.to_le_bytes());
        let ram = Ram(&bytes);
        assert_eq!(ram.u32_at(MAIN_RAM + 8), Some(0x0201_0000));
        assert_eq!(ram.pointer_at(MAIN_RAM + 8), Some(0x0201_0000));
        assert_eq!(ram.u16_at(MAIN_RAM + 12), Some(0xBEEF));
        assert_eq!(ram.pointer_at(MAIN_RAM + 12), None, "0x0000BEEF isn't in main RAM");
        assert_eq!(ram.u32_at(MAIN_RAM + 62), None, "runs off the end");
        assert_eq!(ram.u8_at(0x0100_0000), None, "below main RAM");
    }

    #[test]
    fn writes_inside_main_ram_and_refuses_outside() {
        let mut bytes = vec![0u8; 16];
        let mut ram = RamMut(&mut bytes);
        assert!(ram.write_u32(MAIN_RAM + 4, 0x1234_5678));
        assert_eq!(ram.u32_at(MAIN_RAM + 4), Some(0x1234_5678));
        assert!(!ram.write(MAIN_RAM + 14, &[1, 2, 3]), "runs off the end");
        assert!(!ram.write(0x0100_0000, &[1]), "below main RAM");
        assert_eq!(bytes[12..], [0, 0, 0, 0], "a refused write changes nothing");
    }
}
