//! Where the Battle link's things are in **Game memory**, and how the link reads and writes them.
//!
//! The addresses and offsets here were the app glue's (the fork's `IronEngine.cpp`) until
//! Refactor 5. The mailbox's own layout is its Mailbox description (`crate::mailbox`).
//!
//! **Addresses wrap inside main RAM**, as the glue's did (`MainRAM[addr & MainRAMMask]`): any
//! address is read as the byte of main RAM it lands on, so a junk pointer reads junk bytes instead
//! of failing. The link keeps that, so it behaves as the glue did byte for byte.

use super::notes::ClientQueue;
use duo_reader::memory::{GameMemory, GameMemoryWrite, MAIN_RAM, MAIN_RAM_SIZE};

/// The battle code is loaded: overlay 167's main UI handler starts with these bytes (the battle
/// panel's own check uses the same ones).
pub const BATTLE_CODE_ADDR: u32 = 0x021B_3628;
pub const BATTLE_CODE_BYTES: u32 = 0x1C0D_B5F8;

/// Overlay 167's server command format table (compared with ours before attaching: `scq`).
pub const FORMAT_TABLE: u32 = 0x021D_6E50;
pub const FORMAT_TABLE_SIZE: usize = 0x60;

/// The battle's main module (the mailbox's `mainModule`): +0 the battle's set-up (`BtlSetup*`),
/// +0xC8 the clients' PokeCon (inline), +0x46C the player's client number.
pub const MAIN_SETUP: u32 = 0;
pub const MAIN_POKE_CON: u32 = 0xC8;
pub const MAIN_MY_CLIENT: u32 = 0x46C;
/// ... and +0x10 the clients (`BtlClientWk*` by client number). A client has its own copy of the
/// server command queue it plays, and at +0x13C a **pointer** to it: u32 size, u32 how much of it
/// is read, then the bytes.
pub const MAIN_CLIENTS: u32 = 0x10;
pub const CLIENT_QUEUE: u32 = 0x13C;

/// PokeCon: party[c] at +4 + 0x1C × c = six `BattleMon*` (battle order: the first ones are on
/// the field), then a u8 count at +0x18.
pub const POKE_CON_PARTIES: u32 = 4;
pub const POKE_CON_PARTY_SIZE: u32 = 0x1C;
pub const PARTY_COUNT: u32 = 0x18;

/// A `BattleMon`: +0 its party Pokémon (the 220-byte record), +0xC species, +0xE max HP, +0x10 HP.
pub const BATTLE_MON_SIZE: usize = 0x224;
pub const BATTLE_MON_PARTY: u32 = 0;
pub const BATTLE_MON_SPECIES: u32 = 0xC;
pub const BATTLE_MON_HP: u32 = 0x10;

/// The battle's set-up (`BtlSetup`): +0 the battle type (0 wild, 1 trainer), +4 the rule
/// (0 single, 1 double, 2 triple, 3 rotation), +0x48 `trainerSetups[4]` by client (+0x4C the foe,
/// +0x50 our ally; each one's +0 is the trainer's id), +0x78 the bag
/// (614 × (u16 item, u16 count), the save's).
pub const SETUP_TYPE: u32 = 0;
pub const SETUP_RULE: u32 = 4;
pub const SETUP_FOE_TRAINER: u32 = 0x4C;
pub const SETUP_ALLY_TRAINER: u32 = 0x50;
/// The trainers who stand for the other player: the foe of a VS battle, our ally in a battle
/// together, and nobody in a player's other battles (src/code/coop/partner.cpp `AllyNate` / `AllyRosa`).
pub const PARTNER_TRAINERS: [u32; 2] = [360, 363];
pub const SETUP_BAG: u32 = 0x78;

/// The address in main RAM that `addr` wraps to.
fn wrap(addr: u32) -> u32 {
    MAIN_RAM + (addr & (MAIN_RAM_SIZE - 1))
}

/// A pointer the glue followed only when it pointed into main RAM.
pub fn in_ram(addr: u32) -> bool {
    (MAIN_RAM..MAIN_RAM + MAIN_RAM_SIZE).contains(&addr)
}

/// `out.len()` bytes at `addr` (wrapping; bytes that can't be read stay 0).
pub fn read(mem: &impl GameMemory, addr: u32, out: &mut [u8]) {
    let start = wrap(addr);
    // (all in one piece unless it runs past the end of main RAM: then byte by byte, wrapping)
    if u64::from(start) + out.len() as u64 <= u64::from(MAIN_RAM) + u64::from(MAIN_RAM_SIZE) {
        if !mem.read(start, out) {
            out.fill(0);
        }
        return;
    }
    for (k, byte) in out.iter_mut().enumerate() {
        *byte = mem.u8_at(wrap(addr.wrapping_add(k as u32))).unwrap_or(0);
    }
}

pub fn bytes(mem: &impl GameMemory, addr: u32, len: usize) -> Vec<u8> {
    let mut out = vec![0u8; len];
    read(mem, addr, &mut out);
    out
}

pub fn u8_at(mem: &impl GameMemory, addr: u32) -> u8 {
    let mut b = [0u8; 1];
    read(mem, addr, &mut b);
    b[0]
}

pub fn u32_at(mem: &impl GameMemory, addr: u32) -> u32 {
    let mut b = [0u8; 4];
    read(mem, addr, &mut b);
    u32::from_le_bytes(b)
}

/// Writes `data` at `addr` (wrapping, as [`read`]).
pub fn write(mem: &mut impl GameMemoryWrite, addr: u32, data: &[u8]) {
    let start = wrap(addr);
    if u64::from(start) + data.len() as u64 <= u64::from(MAIN_RAM) + u64::from(MAIN_RAM_SIZE) {
        mem.write(start, data);
        return;
    }
    for (k, byte) in data.iter().enumerate() {
        mem.write(wrap(addr.wrapping_add(k as u32)), &[*byte]);
    }
}

pub fn write_u32(mem: &mut impl GameMemoryWrite, addr: u32, value: u32) {
    write(mem, addr, &value.to_le_bytes());
}

/// The queue the player's own client plays, in the battle whose main module is at `main`.
pub fn client_queue(mem: &impl GameMemory, main: u32) -> ClientQueue {
    let client = u32_at(mem, main + MAIN_CLIENTS + 4 * u32::from(u8_at(mem, main + MAIN_MY_CLIENT) & 3));
    if !in_ram(client) {
        return ClientQueue::default();
    }
    let queue = u32_at(mem, client + CLIENT_QUEUE);
    if !in_ram(queue) {
        return ClientQueue::default(); // (none yet: the battle is still opening)
    }
    ClientQueue { size: u32_at(mem, queue), read: u32_at(mem, queue + 4) }
}

/// All of main RAM, copied once (for a search: the mailbox, a Pokémon's copies).
pub fn all(mem: &impl GameMemory) -> Vec<u8> {
    bytes(mem, MAIN_RAM, MAIN_RAM_SIZE as usize)
}
