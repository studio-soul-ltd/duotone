//! The candies' C API (`duo_candy_*`, docs/ITEMS.md "The candies") over party records as the app
//! has them in RAM.

use duo_engine::own_items;
use duo_engine::party::{PartyMon, Stats};
use duo_engine_c::*;
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

fn record(evs: Stats) -> [u8; PARTY_SIZE] {
    let mon = PartyMon { species: 498, level: 20, nickname: "Bacon".into(), evs, ..Default::default() };
    PartyBytes::from_party_mon(0x1234_5678, &mon, 50).encode()
}

fn item(name: &str) -> u16 {
    own_items::rows(own_items::DATA).unwrap().into_iter().find(|(_, it)| it["name"] == name).unwrap().0
}

/// The answer for a party: (what the function said, the gains, why not).
fn gains(item: u16, party: &[[u8; PARTY_SIZE]], ceiling: u16) -> (i32, [u8; 6], [u8; 6]) {
    let (mut gains, mut why) = ([0xEE; 6], [0xEE; 6]);
    let count = party.len() as i32;
    // SAFETY: `party` is `count` records in a row; 6 writable bytes each.
    let said = unsafe {
        duo_candy_gains(item, party.as_ptr().cast(), count, ceiling, gains.as_mut_ptr(), why.as_mut_ptr())
    };
    (said, gains, why)
}

#[test]
fn each_of_the_party_gets_its_own_answer() {
    let spa = |n| record(Stats { spa: n, ..Stats::default() });
    let mut stale = spa(0);
    stale[20] ^= 0x55; // (its checksum is wrong now)
    let full = record(Stats { hp: 252, atk: 252, def: 6, ..Stats::default() });
    let party = [spa(0), spa(25), spa(32), stale, full];
    // the regular Sp. Atk candy gives 12; the ceiling with no badge is 32
    let (said, got, why) = gains(item("Spicy Candy"), &party, duo_ev_ceiling(0, 0));
    assert_eq!((said, got, why), (0, [12, 7, 0, 0, 0, 0], [0, 0, 4, 1, 5, 1]));
}

#[test]
fn what_a_candy_is() {
    let (mut stat, mut amount) = (9, 9);
    // SAFETY: two writable bytes; null is refused.
    unsafe {
        assert_eq!(duo_candy(item("Bitter Drop"), &raw mut stat, &raw mut amount), 1);
        assert_eq!((stat, amount), (0, 4));
        assert_eq!(duo_candy(item("Ragged Tooth"), &raw mut stat, &raw mut amount), 0, "an affix item");
        assert_eq!(duo_candy(item("Bitter Drop"), std::ptr::null_mut(), &raw mut amount), 0);
        assert_eq!((stat, amount), (0, 4), "nothing written");
    }
}

#[test]
fn bad_arguments_write_nothing() {
    let one = [record(Stats::default())];
    assert_eq!(gains(50, &one, 252), (-1, [0xEE; 6], [0xEE; 6]), "the game's Rare Candy");
    // SAFETY: null lists are refused before anything is read or written.
    unsafe {
        let mut six = [0u8; 6];
        let id = item("Bitter Drop");
        assert_eq!(duo_candy_gains(id, std::ptr::null(), 1, 252, six.as_mut_ptr(), six.as_mut_ptr()), -1);
        assert_eq!(duo_candy_gains(id, one.as_ptr().cast(), 7, 252, six.as_mut_ptr(), six.as_mut_ptr()), -1);
        assert_eq!(
            duo_candy_gains(id, one.as_ptr().cast(), 1, 252, std::ptr::null_mut(), six.as_mut_ptr()),
            -1
        );
    }
}
