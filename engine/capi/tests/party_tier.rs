//! The party tier's C API (docs/PARTY_TIER.md): `duo_party_tier` / `duo_party_tier_json` over
//! party records as the app has them in RAM, `duo_wild_info` and `duo_wild_levels` for the screens.

use std::ffi::CStr;

use duo_engine::affixes::Affixes;
use duo_engine::party::{PartyMon, Stats};
use duo_engine_c::*;
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

/// A party record (220 bytes, encrypted as in RAM) of this rarity, an Egg or not.
fn record(pid: u32, rarity: u8, egg: bool) -> Vec<u8> {
    let mon = PartyMon {
        species: 506,
        level: 10,
        ivs: Stats::all(31),
        affixes: Affixes {
            rarity,
            ids: Vec::new(),
            grades: Vec::new(),
            veteran_type: None,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut p = PartyBytes::from_party_mon(pid, &mon, 30);
    if egg {
        p.blocks[1][0x13] |= 0x40; // the IV word's bit 30
    }
    p.encode().to_vec()
}

fn tier(records: &[Vec<u8>], partner: i32, off: i32) -> i32 {
    let bytes: Vec<u8> = records.concat();
    // SAFETY: `bytes` holds `records.len()` records of 220 bytes.
    unsafe { duo_party_tier(bytes.as_ptr(), records.len() as i32, partner, off) }
}

#[test]
fn the_party_tier_of_records_in_ram() {
    // a party of six: five Gifted and this one
    let five_and = |last: Vec<u8>| -> Vec<Vec<u8>> {
        (1..6).map(|pid| record(pid, 2, false)).chain(std::iter::once(last)).collect()
    };
    let six = five_and(record(6, 2, false));
    assert_eq!(tier(&six[..5], 0, 0), 0, "five Gifted: none");
    assert_eq!(tier(&six, 0, 0), 2, "six Gifted");
    assert_eq!(tier(&five_and(record(6, 2, true)), 0, 0), 0, "an Egg is plain");
    assert_eq!(tier(&five_and(record(6, 4, false)), 0, 0), 2);
    assert_eq!(tier(&five_and(vec![0; PARTY_SIZE]), 0, 0), 0, "an empty slot is plain");
    assert_eq!(tier(&six[..1], 3, 0), 3, "the partner's higher tier");
    assert_eq!(tier(&six, 9, 0), 2, "a partner above 4 is none");
    assert_eq!(tier(&six, 4, 1), 0, "affixes off");
    assert_eq!(tier(&[], 0, 0), 0);
    // SAFETY: null with no records is allowed; the others are refused before reading.
    unsafe {
        assert_eq!(duo_party_tier(std::ptr::null(), 0, 1, 0), 1);
        assert_eq!(duo_party_tier(std::ptr::null(), 2, 0, 0), -1);
        assert_eq!(duo_party_tier(std::ptr::null(), 7, 0, 0), -1);
        assert_eq!(duo_party_tier(std::ptr::null(), -1, 0, 0), -1);
    }
}

/// A JSON string this API returned, read and freed.
fn json(p: *mut std::ffi::c_char) -> serde_json::Value {
    assert!(!p.is_null());
    // SAFETY: a string this API returned, freed once below.
    let text = unsafe { CStr::from_ptr(p) }.to_str().unwrap().to_owned();
    // SAFETY: as above.
    unsafe { duo_string_free(p) };
    serde_json::from_str(&text).unwrap()
}

#[test]
fn the_count_to_the_next_tier_of_records_in_ram() {
    let progress = |records: &[Vec<u8>], partner, off| {
        let bytes: Vec<u8> = records.concat();
        // SAFETY: `bytes` holds `records.len()` records of 220 bytes.
        json(unsafe { duo_party_tier_json(bytes.as_ptr(), records.len() as i32, partner, off) })
    };
    let five_and = |rarity, last: Vec<u8>| -> Vec<Vec<u8>> {
        (1..6).map(|pid| record(pid, rarity, false)).chain(std::iter::once(last)).collect()
    };
    let v = progress(&five_and(2, record(6, 1, false)), 0, 0);
    assert_eq!(
        (v["tier"].as_str(), v["next_word"].as_str(), v["reach"].as_u64(), v["min_count"].as_u64()),
        (Some("trained"), Some("Gifted"), Some(5), Some(6))
    );
    let v = progress(&five_and(3, record(6, 3, true)), 0, 0);
    assert_eq!(
        (v["tier"].as_str(), v["next"].as_str(), v["reach"].as_u64()),
        (Some("none"), Some("trained"), Some(5)),
        "an Egg doesn't count"
    );
    let v = progress(&[record(1, 4, false)], 3, 0);
    assert_eq!(
        (v["tier"].as_str(), v["own"].as_str(), v["next"].as_str(), v["reach"].as_u64()),
        (Some("champion"), Some("none"), Some("legendary"), Some(1))
    );
    assert_eq!(progress(&[record(1, 4, false)], 0, 1)["affixes_off"], true);
    // SAFETY: refused before reading.
    assert!(unsafe { duo_party_tier_json(std::ptr::null(), 2, 0, 0) }.is_null());
    assert_eq!(duo_partner_tier_var(), i32::from(duo_engine::party_tier::PARTNER_TIER_VAR));
}

#[test]
fn the_wild_info_answers_every_zone() {
    let read = |zone, tier| json(duo_wild_info(zone, -1, tier));
    let route = read(128, 2);
    assert_eq!((route["tier_word"].as_str(), route["row"].as_str()), (Some("Gifted"), Some("route_odds")));
    let woods = read(220, 0);
    assert_eq!(
        (woods["name"].as_str(), woods["row"].as_str()),
        (Some("Floccesy Woods"), Some("dungeon_odds"))
    );
    assert_eq!(read(220, 9)["tier"], "none", "a tier above 4 is none");
    assert!(duo_wild_info(-1, -1, 0).is_null() && duo_wild_info(0x10000, -1, 0).is_null());
    let woods = read(220, 2);
    let rest = i32::from(duo_engine::party_tier::table().dungeon_levels[2].rest);
    assert_eq!(duo_wild_level(220, 2, 17), 17 + rest, "the Woods at Gifted");
    assert_eq!(duo_wild_level(128, 2, 17), 17, "a route as written");
    assert_eq!((duo_wild_level(-1, 0, 5), duo_wild_level(220, 0, 300)), (-1, -1));
    assert!(woods["tier_only"].as_array().is_some_and(|l| !l.is_empty()), "the Woods' tier-only species");
}

/// The party's strongest and the levels a dungeon's title card shows, from records in RAM.
#[test]
fn a_dungeons_levels_for_a_party_in_ram() {
    use duo_engine_c::reader::{DuoMon, duo_reader_decode};
    let mon = |egg| {
        let bytes = record(1, 0, egg);
        let mut out = std::mem::MaybeUninit::<DuoMon>::uninit();
        // SAFETY: `bytes` is one record; `out` is read only once the call says it was written.
        unsafe {
            assert_eq!(duo_reader_decode(bytes.as_ptr(), bytes.len(), out.as_mut_ptr()), 1);
            out.assume_init()
        }
    };
    let party = |levels: &[(u8, bool)]| -> Vec<DuoMon> {
        levels.iter().map(|&(level, egg)| DuoMon { level, ..mon(egg) }).collect()
    };
    let strongest = |levels: &[(u8, bool)], cap| {
        let mons = party(levels);
        // SAFETY: `mons` holds as many as its length says.
        unsafe { duo_party_strongest(mons.as_ptr(), mons.len() as i32, cap) }
    };
    assert_eq!(strongest(&[(15, false), (16, false), (40, true)], 17), 16, "an Egg doesn't count");
    assert_eq!(strongest(&[(24, false)], 17), 17, "at most the cap");
    assert_eq!(strongest(&[(24, false)], 0), 0, "no cap known yet");
    // SAFETY: refused before reading.
    assert_eq!(unsafe { duo_party_strongest(std::ptr::null(), 2, 17) }, 0);

    let levels = |zone, tier, strongest| {
        let mut out = DuoWildLevels::default();
        // SAFETY: live arrays and a writable struct.
        let known = unsafe {
            duo_wild_levels(zone, tier, strongest, &[15, 18], &[17, 17], std::ptr::null(), &mut out)
        };
        (known == 1).then_some((out.ordinary, out.strong))
    };
    assert_eq!(levels(220, 0, 24), Some(([15, 18], [25, 25])), "after Cheren");
    assert_eq!(levels(221, 2, 17), Some(([17, 20], [20, 20])), "a Gifted party");
    assert_eq!(levels(221, 0, 0), Some(([15, 18], [0, 0])), "nobody to measure");
    assert_eq!(levels(128, 0, 24), None, "a route");
}
