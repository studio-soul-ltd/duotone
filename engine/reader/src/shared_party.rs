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
/// after another, and what they say. None when it can't be read whole right now: no party there, or
/// it isn't the one the game's own `stamp` is of ([`stamp`]; 0 = the game hasn't written one): one of
/// its Pokémon is half open, or it changed since (a field frame later it reads).
pub fn read(mem: &impl GameMemory, player_state: u32, stamp: u32) -> Option<(Vec<u8>, Facts)> {
    let at = GameData::from_player_state(player_state)?.party_addr(mem)?;
    let count = mem.u32_at(at + 4)?;
    if mem.u32_at(at)? != PARTY_CAPACITY || count > PARTY_CAPACITY {
        return None;
    }
    let records = mem.bytes(at + PARTY_HEADER, PARTY_SIZE * count as usize)?;
    if self::stamp(&records) != stamp {
        return None;
    }
    let facts = facts(&records)?;
    Some((records, facts))
}

/// One number over a party's records as they lie in memory (never 0). The game decrypts a Pokémon
/// where it lies to read one value of it, and a frame that ends in between shows it half open. When
/// that is its stats part, nothing in the record says so: no flag is set and the checksum is the box
/// part's. So the game writes this number into the co-op mailbox at a point where no record is open
/// (src/code/coop/party_stamp.h: the same FNV-1a over words; tests/test_party_stamp_code.py).
pub fn stamp(records: &[u8]) -> u32 {
    let count = (records.len() / PARTY_SIZE) as u32;
    let words = records.as_chunks::<4>().0.iter().map(|&word| u32::from_le_bytes(word));
    // Rust note: `fold` carries the number from word to word, as a loop with a variable would.
    let stamp = std::iter::once(count)
        .chain(words)
        .fold(0x811C_9DC5_u32, |stamp, word| (stamp ^ word).wrapping_mul(0x0100_0193));
    stamp.max(1)
}

/// What a party's records say about it, from decoding each once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    /// See [`print`].
    pub print: u32,
    /// See [`able`].
    pub able: usize,
}

/// Which version of a party `records` is (never 0: that is "not said"): FNV-1a over how many
/// Pokémon it has and each one's decrypted record, its order included. Left out is what changes as
/// its owner walks and no battle writes back: the friendship (an Egg's steps) and the Pokérus days.
/// None when one doesn't decrypt, or is still open in the game's hands.
pub fn print(records: &[u8]) -> Option<u32> {
    facts(records).map(|f| f.print)
}

/// How many of a party's `records` can fight: Pokémon with HP left, Eggs not counted. None as for
/// [`print`].
pub fn able(records: &[u8]) -> Option<usize> {
    facts(records).map(|f| f.able)
}

fn facts(records: &[u8]) -> Option<Facts> {
    // Rust note: `as_chunks::<220>()` gives the bytes as arrays of 220 and what is left over.
    let (records, rest) = records.as_chunks::<PARTY_SIZE>();
    if !rest.is_empty() || records.len() > PARTY_CAPACITY as usize {
        return None;
    }
    let mut hash = Fnv::new();
    hash.add(&[records.len() as u8]);
    let mut able = 0;
    for record in records {
        let mut p = PartyBytes::decode(record).ok()?;
        if p.plain {
            return None;
        }
        able += usize::from(!p.is_egg() && p.hp() > 0);
        p.forget_walking();
        hash.add(&p.pid.to_le_bytes());
        for block in &p.blocks {
            hash.add(block);
        }
        hash.add(&p.stats);
    }
    Some(Facts { print: hash.0.max(1), able })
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
    use crate::bytes::{put16, put32, u16_at};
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
    fn eggs_and_the_fainted_cannot_fight() {
        let fainted = PartyMon { hp: 0, ..oshawott() };
        let egg = PartyMon { egg: true, ..oshawott() };
        let party = [record(1, &oshawott()), record(2, &fainted), record(3, &egg)].concat();
        assert_eq!(able(&party), Some(1));
        assert_eq!(able(&[record(1, &oshawott()), record(4, &oshawott())].concat()), Some(2));
        assert_eq!(able(&[0x5A; PARTY_SIZE]), None, "not a Pokémon");
        assert_eq!(able(&party[1..]), None, "not whole records");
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
        let (kept, print_of_whole) = (records.clone(), print(&records).unwrap());
        put32(&mut ram, at(MAIN_RAM + 0x1000 + GameData::PARTY_POINTER), party);
        put32(&mut ram, at(party), PARTY_CAPACITY);
        put32(&mut ram, at(party) + 4, 2);
        ram[at(party) + 8..][..records.len()].copy_from_slice(&records);
        let whole = stamp(&records);
        assert_eq!(read(&Ram(&ram), state, whole), facts(&records).map(|facts| (records, facts)));
        assert_eq!(read(&Ram(&ram), state, 0), None, "the game hasn't said a stamp");

        // the game is writing the second one: its checksum isn't right yet
        let torn = at(party) + 8 + PARTY_SIZE + 6;
        let checksum = u16_at(&ram, torn);
        put16(&mut ram, torn, !checksum);
        assert_eq!(read(&Ram(&ram), state, whole), None);
        put16(&mut ram, torn, checksum);
        assert!(read(&Ram(&ram), state, whole).is_some());

        // half open in its stats part: the record itself passes for whole, with another print
        let stats = at(party) + 8 + 136;
        for k in 0..34 {
            let word = u16_at(&ram, stats + 2 * k);
            put16(&mut ram, stats + 2 * k, word ^ 0x5A5A);
        }
        let half_open = &ram[at(party) + 8..][..2 * PARTY_SIZE];
        assert!(print(half_open).is_some_and(|print| print != print_of_whole));
        assert_eq!(read(&Ram(&ram), state, whole), None, "but it isn't what the game's stamp is of");
        ram[at(party) + 8..][..2 * PARTY_SIZE].copy_from_slice(&kept);

        put32(&mut ram, at(party), 5);
        assert_eq!(read(&Ram(&ram), state, whole), None, "not a party");
        assert_eq!(read(&Ram(&ram), 0, whole), None, "not on a map");
    }

    /// The numbers tests/test_party_stamp_code.py holds the game's code to.
    #[test]
    fn a_stamp_is_the_number_the_game_makes() {
        let records: Vec<u8> = (0..2 * PARTY_SIZE).map(|k| (k * 7 % 251) as u8).collect();
        assert_eq!([stamp(&[]), stamp(&records)], [0x50c5d1f, 0xb285fc15]);
    }
}
