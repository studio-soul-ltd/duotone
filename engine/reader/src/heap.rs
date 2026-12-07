//! The game's heap blocks, found by the source file's name the game writes into each block.
//!
//! A block in use has the u16 0x5544 at its header, its source file's name (`procsys.c`,
//! `btl_setup.c`, `box2_seq.c` …) 0x14 bytes after the header, and its data 0x18 or 0x1C bytes
//! after the name (both are seen; the screens try both). The app's screens find the game's own
//! screens and the battle's set-up this way where no mailbox points at them.

use std::collections::HashMap;

use crate::memory::{GameMemory, MAIN_RAM, MAIN_RAM_SIZE, in_main_ram};

/// The u16 at a block's header while it is in use.
pub const USED: u16 = 0x5544;
/// From the header to the name.
pub const NAME_FROM_HEADER: u32 = 0x14;
/// From the name to the data (either).
pub const DATA_FROM_NAME: [u32; 2] = [0x18, 0x1C];

/// Is `data` the data of a block in use whose name is `name`?
pub fn block_used(mem: &impl GameMemory, data: u32, name: &str) -> bool {
    if !in_main_ram(data) {
        return false;
    }
    let n = name.as_bytes();
    DATA_FROM_NAME.iter().any(|&d| {
        let at = data.wrapping_sub(d);
        mem.bytes(at, n.len()).is_some_and(|b| b == n)
            && mem.u16_at(at.wrapping_sub(NAME_FROM_HEADER)) == Some(USED)
    })
}

/// Every block in use with one of `names`, by name: their data addresses, in memory order. One
/// pass over main RAM (it reads all 4 MB once).
pub fn find_blocks(mem: &impl GameMemory, names: &[&str]) -> HashMap<String, Vec<u32>> {
    let mut out: HashMap<String, Vec<u32>> = names.iter().map(|n| ((*n).to_owned(), Vec::new())).collect();
    let Some(ram) = mem.bytes(MAIN_RAM, MAIN_RAM_SIZE as usize) else { return out };
    // names are 4-byte aligned in the blocks: compare the first word, then the rest + its 0
    for o in (NAME_FROM_HEADER as usize..ram.len().saturating_sub(16)).step_by(4) {
        for name in names {
            let n = name.as_bytes();
            if ram.get(o..o + n.len()) != Some(n) || ram.get(o + n.len()) != Some(&0) {
                continue;
            }
            let header = o - NAME_FROM_HEADER as usize;
            if u16::from_le_bytes([ram[header], ram[header + 1]]) != USED {
                continue;
            }
            for d in DATA_FROM_NAME {
                let data = MAIN_RAM + o as u32 + d;
                if block_used(mem, data, name) {
                    out.entry((*name).to_owned()).or_default().push(data);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Ram;

    /// Main RAM with one block named `name` at `header` (data 0x18 after the name).
    pub fn ram_with_block(header: usize, name: &str, used: bool) -> Vec<u8> {
        let mut ram = vec![0u8; MAIN_RAM_SIZE as usize];
        if used {
            ram[header..header + 2].copy_from_slice(&USED.to_le_bytes());
        }
        let at = header + NAME_FROM_HEADER as usize;
        ram[at..at + name.len()].copy_from_slice(name.as_bytes());
        ram
    }

    #[test]
    fn a_used_block_is_found_by_its_name() {
        let ram = ram_with_block(0x1000, "btl_setup.c", true);
        let mem = Ram(&ram);
        let data = MAIN_RAM + 0x1000 + NAME_FROM_HEADER + 0x18;
        assert!(block_used(&mem, data, "btl_setup.c"));
        assert!(!block_used(&mem, data, "procsys.c"), "another name");
        let found = find_blocks(&mem, &["btl_setup.c", "procsys.c"]);
        // (0x1C after the name finds the same name too: both are offered, as the screens try both)
        assert!(found["btl_setup.c"].contains(&data));
        assert!(found["procsys.c"].is_empty());
    }

    #[test]
    fn a_free_block_is_not() {
        let ram = ram_with_block(0x1000, "btl_setup.c", false);
        let mem = Ram(&ram);
        assert!(!block_used(&mem, MAIN_RAM + 0x1000 + NAME_FROM_HEADER + 0x18, "btl_setup.c"));
        assert!(find_blocks(&mem, &["btl_setup.c"])["btl_setup.c"].is_empty());
    }
}
