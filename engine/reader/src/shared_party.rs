//! The party as co-op sends it to the partner's game (docs/COOP.md "The party a battle together
//! uses"): its records as the game holds them, and its **print**, one number that says which
//! version of the party it is.
//!
//! The partner's game puts the records in a battle together, and at the battle's end the owner's
//! game gets their HP, PP, items and EXP back. So a battle must not begin with an old party: the
//! battle's start carries the print of the one it was built with, and the owner's game joins only
//! if its party still has that print.
//!
//! **The print crosses the network: two versions of the app must work out the same number.** So
//! what it is made of never changes ([`print`]'s test pins one).

use crate::memory::GameMemory;
use crate::mon::{PARTY_SIZE, PartyBytes};
use crate::save::{GameData, PARTY_CAPACITY, PARTY_HEADER};

/// The party of the game whose field's player state is at `player_state`: its Pokémon's records, one
/// after another, and their [`print`]. None when it can't be read whole right now: no party there, or
/// the game is just writing one of its Pokémon (a frame later it reads).
pub fn read(mem: &impl GameMemory, player_state: u32) -> Option<(Vec<u8>, u32)> {
    let at = GameData::from_player_state(player_state)?.party_addr(mem)?;
    let count = mem.u32_at(at + 4)?;
    if mem.u32_at(at)? != PARTY_CAPACITY || count > PARTY_CAPACITY {
        return None;
    }
    let records = mem.bytes(at + PARTY_HEADER, PARTY_SIZE * count as usize)?;
    let version = print(&records)?;
    Some((records, version))
}

/// Which version of a party `records` is (never 0: that is "not said"): FNV-1a over how many
/// Pokémon it has and each one's decrypted record, its order included. Left out is what changes as
/// its owner walks and no battle writes back: the friendship (an Egg's steps) and the Pokérus days.
/// None when one doesn't decrypt, or is still open in the game's hands.
pub fn print(records: &[u8]) -> Option<u32> {
    // Rust note: `as_chunks::<220>()` gives the bytes as arrays of 220 and what is left over.
    let (records, rest) = records.as_chunks::<PARTY_SIZE>();
    if !rest.is_empty() || records.len() > PARTY_CAPACITY as usize {
        return None;
    }
    let mut hash = Fnv::new();
    hash.add(&[records.len() as u8]);
    for record in records {
        let mut p = PartyBytes::decode(record).ok()?;
        if p.plain {
            return None;
        }
        p.forget_walking();
        hash.add(&p.pid.to_le_bytes());
        for block in &p.blocks {
            hash.add(block);
        }
        hash.add(&p.stats);
    }
    Some(hash.0.max(1))
}

/// FNV-1a, 32 bits.
struct Fnv(u32);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0x811C_9DC5)
    }

    fn add(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u32::from(b)).wrapping_mul(0x0100_0193);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bytes::{put16, put32};
    use crate::memory::{MAIN_RAM, MAIN_RAM_SIZE, Ram};
    use duo_engine::party::{MoveSlot, PartyMon, Status};

    fn oshawott() -> PartyMon {
        PartyMon {
            species: 501,
            level: 12,
            hp: 20,
            experience: 1_500,
            moves: vec![MoveSlot { id: 33, pp: 35, pp_ups: 0 }],
            friendship: 70,
            ..Default::default()
        }
    }

    fn record(pid: u32, mon: &PartyMon) -> Vec<u8> {
        PartyBytes::from_party_mon(pid, mon, 34).encode().to_vec()
    }

    #[test]
    fn a_print_is_the_same_number_in_every_version() {
        // crosses the network: if this fails, the print changed, not the test
        assert_eq!(print(&[record(1, &oshawott()), record(2, &oshawott())].concat()), Some(353_791_726));
    }

    #[test]
    fn what_a_battle_uses_or_writes_back_changes_the_print() {
        let print_of = |mon: &PartyMon| print(&record(7, mon)).unwrap();
        let was = print_of(&oshawott());
        let other_move = vec![MoveSlot { id: 55, pp: 35, pp_ups: 0 }];
        let used_pp = vec![MoveSlot { id: 33, pp: 34, pp_ups: 0 }];
        for (what, mon) in [
            ("HP", PartyMon { hp: 34, ..oshawott() }),
            ("status", PartyMon { status: Status::Poison, ..oshawott() }),
            ("item", PartyMon { item: 155, ..oshawott() }),
            ("EXP", PartyMon { experience: 1_501, ..oshawott() }),
            ("a move", PartyMon { moves: other_move, ..oshawott() }),
            ("PP", PartyMon { moves: used_pp, ..oshawott() }),
        ] {
            assert_ne!(print_of(&mon), was, "{what}");
        }
    }

    #[test]
    fn who_and_in_which_order_changes_the_print() {
        let (a, b) = (record(1, &oshawott()), record(2, &oshawott()));
        let both = print(&[a.clone(), b.clone()].concat());
        assert_ne!(both, print(&[b, a.clone()].concat()));
        assert_ne!(both, print(&a));
        assert!(print(&[]).is_some(), "nobody is a version too");
    }

    #[test]
    fn walking_does_not_change_the_print() {
        let walked = PartyMon { friendship: 71, ..oshawott() };
        assert_eq!(print(&record(7, &walked)), print(&record(7, &oshawott())));
    }

    #[test]
    fn the_party_of_the_player_state_is_read_whole_or_not_at_all() {
        let (state, party) = (MAIN_RAM + 0x1000 + GameData::PLAYER_STATE, MAIN_RAM + 0x5000);
        let at = |addr: u32| (addr - MAIN_RAM) as usize;
        let mut ram = vec![0; MAIN_RAM_SIZE as usize];
        let records = [record(1, &oshawott()), record(2, &oshawott())].concat();
        put32(&mut ram, at(MAIN_RAM + 0x1000 + GameData::PARTY_POINTER), party);
        put32(&mut ram, at(party), PARTY_CAPACITY);
        put32(&mut ram, at(party) + 4, 2);
        ram[at(party) + 8..][..records.len()].copy_from_slice(&records);
        assert_eq!(read(&Ram(&ram), state), print(&records).map(|version| (records, version)));

        // the game is writing the second one: its checksum isn't right yet
        let torn = at(party) + 8 + PARTY_SIZE + 6;
        let checksum = crate::bytes::u16_at(&ram, torn);
        put16(&mut ram, torn, !checksum);
        assert_eq!(read(&Ram(&ram), state), None);
        put16(&mut ram, torn, checksum);
        assert!(read(&Ram(&ram), state).is_some());

        put32(&mut ram, at(party), 5);
        assert_eq!(read(&Ram(&ram), state), None, "not a party");
        assert_eq!(read(&Ram(&ram), 0), None, "not on a map");
    }
}
