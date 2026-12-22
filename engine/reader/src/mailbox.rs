//! Finding a game module's mailbox in main RAM: the one finder every link uses (the Battle link,
//! engine/host `link`; the Pocket link, engine/capi `pocket_link`).
//!
//! A mailbox (docs/MAILBOXES.md) starts with its 8-letter magic, and its `self` word holds its own
//! address once the game has published it; a copy whose `self` is anything else is not live (an
//! old image, or bytes that happen to spell the magic). The game allocates on 4-byte boundaries,
//! so only those are looked at.
//!
//! [`copies`] reads the memory a piece at a time ([`PIECE`] bytes), never all 4 MB at once, and
//! gives every live copy, lowest address first. Where to look ([`Area`]): our modules live in
//! PMC's pool at the top of main RAM (docs/SAVE_BLOCK.md "Memory"), so [`Area::Pool`] (the top
//! [`POOL_BYTES`]) finds them; [`Area::All`] is the whole of main RAM. *When* to look is each
//! link's own rule (the Battle link: for a while after a battle's code appears; the Pocket link:
//! only while it holds no live copy, plus a slow look at the pool for a newer one).

use crate::memory::{GameMemory, MAIN_RAM, MAIN_RAM_SIZE};

/// The top of main RAM where PMC's pool (every module of ours) lives: 512 KB (the pool is 224 KB;
/// the fork's `MailboxTopScan` looks at the same).
pub const POOL_BYTES: u32 = 512 * 1024;

/// How much is read at a time.
pub const PIECE: u32 = 64 * 1024;

/// Where to look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    /// The top [`POOL_BYTES`] of main RAM: PMC's pool, where our modules (and their mailboxes)
    /// are.
    Pool,
    /// The whole of main RAM.
    All,
}

impl Area {
    /// The first address and the end (exclusive).
    fn range(self) -> (u32, u32) {
        let end = MAIN_RAM + MAIN_RAM_SIZE;
        match self {
            Area::Pool => (end - POOL_BYTES, end),
            Area::All => (MAIN_RAM, end),
        }
    }
}

/// Every live copy of the mailbox `magic` in `area` (its `self` word, at `off_self`, holds its own
/// address), lowest address first. A piece that can't be read is skipped.
pub fn copies(mem: &impl GameMemory, magic: &[u8; 8], off_self: usize, area: Area) -> Vec<u32> {
    let head = (off_self + 4).max(magic.len()) as u32;
    let (start, end) = area.range();
    let mut found = Vec::new();
    let mut buf = vec![0u8; (PIECE + head) as usize];
    let mut at = start;
    while at < end {
        // each piece reads `head` bytes past its end, so a copy that starts near the end of one
        // piece is still read whole (and found once: only starts inside the piece count)
        let len = (PIECE + head).min(end - at) as usize;
        let piece = &mut buf[..len];
        if mem.read(at, piece) {
            let starts = (PIECE as usize).min(len.saturating_sub(head as usize - 1));
            for o in (0..starts).step_by(4) {
                if piece[o..o + 8] != magic[..] {
                    continue;
                }
                let s = o + off_self;
                let addr = at + o as u32;
                if u32::from_le_bytes([piece[s], piece[s + 1], piece[s + 2], piece[s + 3]]) == addr {
                    found.push(addr);
                }
            }
        }
        at = at.saturating_add(PIECE);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Ram;

    const MAGIC: &[u8; 8] = b"IRONTEST";
    const OFF_SELF: usize = 0xC;

    fn put(ram: &mut [u8], addr: u32, self_word: u32) {
        let o = (addr - MAIN_RAM) as usize;
        ram[o..o + 8].copy_from_slice(MAGIC);
        ram[o + OFF_SELF..o + OFF_SELF + 4].copy_from_slice(&self_word.to_le_bytes());
    }

    #[test]
    fn every_live_copy_is_found_once_lowest_first() {
        let mut ram = vec![0u8; MAIN_RAM_SIZE as usize];
        let top = MAIN_RAM + MAIN_RAM_SIZE;
        let a = top - 0x1_0000 - 8; // across two pieces' boundary
        let b = top - 0x40;
        let low = MAIN_RAM + 0x1000;
        for at in [a, b, low] {
            put(&mut ram, at, at);
        }
        put(&mut ram, top - 0x2_0000, 0x1234_5678); // `self` isn't its address: not live
        assert_eq!(copies(&Ram(&ram), MAGIC, OFF_SELF, Area::Pool), vec![a, b]);
        assert_eq!(copies(&Ram(&ram), MAGIC, OFF_SELF, Area::All), vec![low, a, b]);
    }

    #[test]
    fn a_copy_off_the_four_byte_grid_is_not_one() {
        let mut ram = vec![0u8; MAIN_RAM_SIZE as usize];
        let at = MAIN_RAM + MAIN_RAM_SIZE - 0x102;
        put(&mut ram, at, at);
        assert!(copies(&Ram(&ram), MAGIC, OFF_SELF, Area::All).is_empty());
    }
}
