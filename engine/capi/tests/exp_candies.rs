//! The EXP candies' C API (`duo_exp_candy*`, docs/ITEMS.md "The EXP candies") over party records as
//! the app has them in RAM. (No tables are open here: every species grows medium fast, a level's
//! first EXP being its cube.)

use duo_engine::own_items;
use duo_engine::party::PartyMon;
use duo_engine_c::*;
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

const NONE: DuoExpGain = DuoExpGain { exp: 9, level: 9, level_then: 9, why: 9 };

fn record(level: u8, experience: u32) -> [u8; PARTY_SIZE] {
    let mon = PartyMon { species: 498, level, experience, nickname: "Bacon".into(), ..Default::default() };
    PartyBytes::from_party_mon(0x1234_5678, &mon, 50).encode()
}

fn item(name: &str) -> u16 {
    own_items::rows(own_items::DATA).unwrap().into_iter().find(|(_, it)| it["name"] == name).unwrap().0
}

/// The answer for a party: (what the function said, the six places).
fn gains(item: u16, party: &[[u8; PARTY_SIZE]], cap: u8) -> (i32, [DuoExpGain; 6]) {
    let mut out = [NONE; 6];
    // SAFETY: `party` is `len` records in a row; six writable places.
    let said = unsafe {
        duo_exp_candy_gains(item, party.as_ptr().cast(), party.len() as i32, cap, out.as_mut_ptr())
    };
    (said, out)
}

#[test]
fn each_of_the_party_gets_its_own_answer() {
    let mut stale = record(10, 1000);
    stale[20] ^= 0x55; // (its checksum is wrong now)
    let party = [record(10, 1000), record(16, 4096), record(17, 4913), stale];
    let (said, got) = gains(item("Small Candy"), &party, 17);
    let gain = |exp, level, level_then, why| DuoExpGain { exp, level, level_then, why };
    assert_eq!(said, 0);
    assert_eq!(got[0], gain(1000, 10, 12, 0), "two levels");
    assert_eq!(got[1], gain(817, 16, 17, 0), "up to the level cap");
    assert_eq!(got[2], gain(0, 17, 17, 3), "at the cap");
    assert_eq!(got[3..], [gain(0, 0, 0, 1); 3], "a stale record, then two empty places");
}

#[test]
fn what_an_exp_candy_is() {
    assert!(duo_exp_candy(item("Mega Candy")) > duo_exp_candy(item("Mini Candy")));
    assert!(duo_exp_candy(item("Mini Candy")) > 0);
    assert_eq!((duo_exp_candy(50), duo_exp_candy(item("Bitter Drop"))), (0, 0));
}

#[test]
fn bad_arguments_write_nothing() {
    let one = [record(10, 1000)];
    let mini = item("Mini Candy");
    assert_eq!(gains(50, &one, 100), (-1, [NONE; 6]), "the game's Rare Candy");
    for cap in [0, 101] {
        assert_eq!(gains(mini, &one, cap), (-1, [NONE; 6]), "level cap {cap}");
    }
    // SAFETY: null lists are refused before anything is read or written.
    unsafe {
        let mut out = [NONE; 6];
        assert_eq!(duo_exp_candy_gains(mini, std::ptr::null(), 1, 100, out.as_mut_ptr()), -1);
        assert_eq!(duo_exp_candy_gains(mini, one.as_ptr().cast(), 7, 100, out.as_mut_ptr()), -1);
        assert_eq!(duo_exp_candy_gains(mini, one.as_ptr().cast(), 1, 100, std::ptr::null_mut()), -1);
        assert_eq!(out, [NONE; 6]);
    }
}
