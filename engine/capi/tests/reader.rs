//! The game data reader's C API used the way the app uses it: memory through a read function,
//! the tables from a folder.

use std::ffi::{c_int, c_void};

use duo_engine::affixes::Affixes;
use duo_engine::party::{MoveSlot, PartyMon, Stats};
use duo_engine_c::*;
use duo_reader::bytes::put32;
use duo_reader::memory::MAIN_RAM;
use duo_reader::mon::{BOX_SIZE, PartyBytes};
use duo_reader::save::{GameData, SaveInRam};

/// The app's read function: `user` is the RAM (a Vec<u8>, main RAM from 0x0200_0000).
unsafe extern "C" fn read_ram(user: *mut c_void, addr: u32, out: *mut u8, len: u32) -> c_int {
    // SAFETY: the tests pass a live Vec<u8> as `user`.
    let ram = unsafe { &*user.cast::<Vec<u8>>() };
    let Some(start) = addr.checked_sub(MAIN_RAM).map(|s| s as usize) else { return 0 };
    let Some(src) = ram.get(start..start + len as usize) else { return 0 };
    // SAFETY: the reader hands a buffer of `len` writable bytes.
    unsafe { std::ptr::copy_nonoverlapping(src.as_ptr(), out, src.len()) };
    1
}

fn tepig() -> PartyMon {
    PartyMon {
        species: 498,
        level: 7,
        nickname: "Bacon".into(),
        gender: 1,
        nature: 3,
        ability: 66,
        item: 155,
        moves: vec![MoveSlot { id: 33, pp: 35, pp_ups: 1 }, MoveSlot { id: 52, pp: 25, pp_ups: 0 }],
        ivs: Stats::all(31),
        experience: 400,
        hp: 21,
        ball: 4,
        affixes: Affixes { rarity: 2, ids: vec![1], veteran_type: None },
        ..Default::default()
    }
}

/// Main RAM with the save's data at 0x0220_0000: a party of two, box 0 slot 2, two badges.
fn ram() -> (Vec<u8>, u32) {
    let mut ram = vec![0u8; 0x40_0000];
    let save = MAIN_RAM + 0x20_0000;
    let party = save + SaveInRam::PARTY;
    let at = |a: u32| (a - MAIN_RAM) as usize;
    ram[at(party)..at(party) + 4].copy_from_slice(&6u32.to_le_bytes());
    ram[at(party) + 4..at(party) + 8].copy_from_slice(&2u32.to_le_bytes());
    for (k, pid) in [0x1234_5678u32, 0x0BAD_F00D].into_iter().enumerate() {
        let rec = PartyBytes::from_party_mon(pid, &tepig(), 24).encode();
        let o = at(party) + 8 + 220 * k;
        ram[o..o + 220].copy_from_slice(&rec);
    }
    let boxed = PartyBytes::from_party_mon(0x7777_0001, &tepig(), 24).encode();
    let b = at(SaveInRam { base: save }.box_record(0, 2));
    ram[b..b + BOX_SIZE].copy_from_slice(&boxed[..BOX_SIZE]);
    ram[at(save + SaveInRam::BADGES)] = 0b101;
    ram[at(save + SaveInRam::DEX + SaveInRam::DEX_CAUGHT) + 497 / 8] |= 1 << (497 % 8);
    (ram, party)
}

fn name(units: &[u16]) -> String {
    String::from_utf16_lossy(&units[..units.iter().position(|&u| u == 0).unwrap_or(units.len())])
}

const TABLES: &str = "T\t0\tNormal\nT\t9\tFire\nS\t498\tTepig\nY\t498\t9 9\nB\t498\t65 63 45 45 45 45\nW\t498\t3\n\
    M\t52\tEmber\t9\tspecial\t40\tadjacent\t100\t25\t0\tMay burn.\nI\t155\tOran Berry\tRestores 10 HP.\t20\t1\n\
    K\t66\tBlaze\nZ\t29\t12\tRoute 19\nE\t12\t0\tgrass\t506\t2\t4\t40\nR\t29\t734,736\nL\t0\t17\t156\nH\t1025\t621\n";

#[test]
fn a_party_a_box_and_the_names_through_the_c_api() {
    let (mut ram, party_addr) = ram();
    let mem = DuoGameMemory { user: (&raw mut ram).cast(), read: Some(read_ram), write: None };
    let dir = std::env::temp_dir().join(format!("duo-capi-reader-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("battle_data.tsv"), TABLES).unwrap();
    let dir_c = std::ffi::CString::new(dir.to_str().unwrap()).unwrap();

    // SAFETY: (whole test) `mem` reads a Vec that lives to the end; every out pointer is a live
    // array of the size promised; strings are CStrings kept alive.
    unsafe {
        assert_eq!(duo_data_open(dir_c.as_ptr()), 1);
        let generation = duo_data_generation();
        assert!(generation >= 1);

        let mut mons = [std::mem::zeroed::<DuoMon>(); 6];
        assert_eq!(duo_reader_party(&mem, party_addr, mons.as_mut_ptr()), 2);
        let m = &mons[0];
        assert_eq!(
            (m.pid, m.species, m.level, m.hp, m.stats[0], m.item, m.ability),
            (0x1234_5678, 498, 7, 21, 24, 155, 66)
        );
        assert_eq!((m.party, m.gender, m.nature, m.nicknamed, m.rarity), (1, 1, 3, 1, 2));
        assert_eq!((m.prefix_count, m.prefixes[0]), (1, 1));
        assert_eq!((m.moves[0], m.pp[0], m.pp_ups[0], m.moves[1]), (33, 35, 1, 52));
        assert_eq!(name(&m.nickname), "Bacon");
        assert_eq!(duo_reader_party(&mem, party_addr + 4, mons.as_mut_ptr()), -1, "not a party");

        // the party as co-op sends it, found from the player state, and the same print for its bytes
        let state = MAIN_RAM + 0x1000 + GameData::PLAYER_STATE;
        put32(&mut ram, 0x1000 + GameData::PARTY_POINTER as usize, party_addr);
        let (mut records, mut print) = (vec![0u8; PARTY_RECORDS_BYTES], 0);
        // (the stamp is the game's: src/code/coop/party_stamp.h)
        let stamp = duo_reader::shared_party::stamp(
            &ram[(party_addr - MAIN_RAM) as usize + 8..][..PARTY_RECORDS_BYTES / 3],
        );
        assert_eq!(duo_party_read(&mem, state, stamp ^ 1, records.as_mut_ptr(), &mut print), -1, "half open");
        assert_eq!(duo_party_read(&mem, state, stamp, records.as_mut_ptr(), &mut print), 2);
        let first = PartyBytes::from_party_mon(0x1234_5678, &tepig(), 24).encode();
        assert_eq!(records[..first.len()], first);
        assert_ne!(print, 0);
        assert_eq!(duo_party_print(records.as_ptr(), 2), print);
        assert_ne!(duo_party_print(records.as_ptr(), 1), print);
        assert_eq!(duo_party_print(records.as_ptr(), 7), 0);
        assert_eq!(duo_party_read(&mem, 0, stamp, records.as_mut_ptr(), &mut print), -1, "not on a map");

        // a record's bytes changed (the EV training, the tests' party boost): EVs, then a level
        let mut rec = PartyBytes::from_party_mon(0x1234_5678, &tepig(), 24).encode();
        let evs = [4u8, 252, 0, 0, 0, 0];
        assert_eq!(duo_record_set_evs(rec.as_mut_ptr(), rec.len(), evs.as_ptr()), 1);
        let mut e = std::mem::zeroed::<DuoMon>();
        assert_eq!(duo_reader_decode(rec.as_ptr(), rec.len(), &mut e), 1);
        // level 7, base Atk 63, IV 31, 252 EVs, Lonely (3: +Atk): ((126 + 31 + 63) * 7 / 100 + 5) * 1.1 = 22
        assert_eq!((e.evs, e.stats[1]), (evs, 22));
        assert_eq!(duo_record_set_level(rec.as_mut_ptr(), rec.len(), 20), 1);
        assert_eq!(duo_reader_decode(rec.as_ptr(), rec.len(), &mut e), 1);
        assert_eq!((e.level, e.hp, e.experience), (20, e.stats[0], 5_460));
        let mut boxed = rec[..136].to_vec();
        assert_eq!(duo_record_toggle_marking(boxed.as_mut_ptr(), boxed.len(), 2), 1);
        assert_eq!(duo_reader_decode(boxed.as_ptr(), boxed.len(), &mut e), 1);
        assert_eq!(e.markings, 1 << 2);
        assert_eq!(duo_record_swap_moves(boxed.as_mut_ptr(), boxed.len(), 0, 3), i32::from(e.moves[3] != 0));
        let mut junk = [0u8; 220];
        assert_eq!(
            duo_record_set_level(junk.as_mut_ptr(), junk.len(), 20),
            0,
            "an empty slot isn't a record"
        );

        let save = duo_reader_save_from_party(party_addr);
        assert_eq!(save, party_addr - SaveInRam::PARTY);
        assert_eq!(duo_reader_badges(&mem, save), 2);
        assert_eq!(duo_reader_dex_caught(&mem, save, 498), 1);
        assert_eq!(duo_reader_dex_caught(&mem, save, 499), 0);
        let mut slots = [std::mem::zeroed::<DuoMon>(); 30];
        assert_eq!(duo_reader_box(&mem, save, 0, slots.as_mut_ptr()), 30);
        let b = &slots[2];
        assert_eq!((b.species, b.party, b.experience), (498, 0, 400));
        // level 8 from 400 EXP on Tepig's curve (medium slow: 314 at 8, 419 at 9), stats from the B line
        assert_eq!(b.level, 8);
        assert_eq!(b.stats[0], 30, "HP (65 base, 31 IVs, 0 EVs, level 8)");
        assert_eq!(slots[0].species, 0, "an empty slot");
        let mut one = std::mem::zeroed::<DuoMon>();
        assert_eq!(duo_reader_record(&mem, duo_reader_box_record(save, 0, 2), 0, &mut one), 1);
        assert_eq!(duo_reader_record(&mem, duo_reader_box_record(save, 0, 3), 0, &mut one), 0, "empty");
        let rec = PartyBytes::from_party_mon(5, &tepig(), 24).encode();
        assert_eq!(duo_reader_decode(rec.as_ptr(), rec.len(), &mut one), 1);
        assert_eq!(duo_reader_decode(rec.as_ptr(), 100, &mut one), -1, "too short");

        let mut buf = [0 as std::ffi::c_char; 64];
        let text = |kind: c_int, id: i32, buf: &mut [std::ffi::c_char]| {
            let n = duo_data_text(kind, id, buf.as_mut_ptr(), buf.len());
            (n, std::ffi::CStr::from_ptr(buf.as_ptr()).to_str().unwrap().to_owned())
        };
        assert_eq!(text(TEXT_SPECIES, 498, &mut buf), (5, "Tepig".into()));
        assert_eq!(text(TEXT_ITEM_DESCRIPTION, 155, &mut buf).1, "Restores 10 HP.");
        assert_eq!(text(TEXT_ZONE_PLACE, 29, &mut buf).1, "Route 19");
        assert_eq!(text(TEXT_SPECIES, 9999, &mut buf).0, 0, "none");
        let mut small = [0 as std::ffi::c_char; 4];
        assert_eq!(text(TEXT_ITEM, 155, &mut small), (10, "Ora".into()), "cut to fit, whole length returned");

        let mut mv = DuoMoveFacts::default();
        assert_eq!(duo_data_move(52, &mut mv), 1);
        assert_eq!((mv.kind, mv.category, mv.power, mv.pp), (9, 2, 40, 25));
        let mut sp = DuoSpeciesFacts::default();
        assert_eq!(duo_data_species(498, &mut sp), 1);
        assert_eq!((sp.types, sp.growth), ([9, 9], 3));
        assert_eq!(duo_data_level_cap(0, std::ptr::null_mut()), 17);
        assert_eq!((duo_data_species_count(), duo_data_last_move()), (1025, 621));
        assert_eq!((duo_data_level_exp(498, 9), duo_data_level_exp(498, 1)), (419, 0), "Tepig: medium slow");
        assert_eq!(duo_data_level_exp(9999, 10), 1000, "unknown: medium fast");
        assert_eq!(duo_data_zone_encounters(29), 12);
        let mut enc = [DuoEncounter::default(); 4];
        assert_eq!(duo_data_encounters(12, enc.as_mut_ptr(), enc.len()), 1);
        assert_eq!((enc[0].species, enc[0].method, enc[0].chance), (506, 0, 40));
        assert_eq!(duo_data_count(LIST_ZONE_TRAINERS, 29), 2);
        assert_eq!(duo_data_count(LIST_ITEMS, 0), 1);
        let mut items = [0i32; 2];
        assert_eq!(duo_data_list(LIST_ITEMS, 0, items.as_mut_ptr(), items.len()), 1);
        assert_eq!(items[0], 155);
        assert_eq!(duo_data_count(LIST_MEGAS, 0), 0);
        let mut ids = [0i32; 4];
        assert_eq!(duo_data_list(LIST_ZONE_TRAINERS, 29, ids.as_mut_ptr(), ids.len()), 2);
        assert_eq!(&ids[..2], &[734, 736]);

        // a changed file: reloaded now; a broken one is refused and the old names stay
        std::fs::write(dir.join("battle_data.tsv"), TABLES.replace("Tepig", "Pignite")).unwrap();
        assert_eq!(duo_data_reload_now(), 1);
        assert!(duo_data_generation() > generation);
        assert_eq!(text(TEXT_SPECIES, 498, &mut buf).1, "Pignite");
        std::fs::write(dir.join("battle_data.tsv"), "S\t498\tBroken").unwrap();
        assert_eq!(duo_data_reload_now(), -1);
        let why = duo_data_last_error();
        assert!(!why.is_null());
        duo_string_free(why);
        assert_eq!(text(TEXT_SPECIES, 498, &mut buf).1, "Pignite", "the old tables stay");

        // another folder: its tables, and the generation still moves on (caches start again)
        let before = duo_data_generation();
        let other = dir.join("other");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("battle_data.tsv"), TABLES).unwrap();
        let other_c = std::ffi::CString::new(other.to_str().unwrap()).unwrap();
        assert_eq!(duo_data_open(other_c.as_ptr()), 1);
        assert!(duo_data_generation() > before);
        assert_eq!(text(TEXT_SPECIES, 498, &mut buf).1, "Tepig");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_structs_are_laid_out_as_duo_engine_h_says() {
    // the offsets a C compiler gives duo_engine.h's structs (checked with cc, 2026-12-07)
    assert_eq!(std::mem::size_of::<DuoMon>(), 152);
    assert_eq!(std::mem::offset_of!(DuoMon, species), 16);
    assert_eq!(std::mem::offset_of!(DuoMon, nickname), 54);
    assert_eq!(std::mem::offset_of!(DuoMon, form), 96);
    assert_eq!(std::mem::offset_of!(DuoMon, veteran_type), 104);
    assert_eq!(std::mem::offset_of!(DuoMon, met_date), 114);
    assert_eq!(std::mem::offset_of!(DuoMon, prefixes), 142);
    assert_eq!(std::mem::size_of::<DuoMoveFacts>(), 8);
    assert_eq!(std::mem::size_of::<DuoSpeciesFacts>(), 9);
    assert_eq!(std::mem::size_of::<DuoItemFacts>(), 8);
    assert_eq!(std::mem::size_of::<DuoEncounter>(), 8);
    // (three pointers: user, read, write)
    assert_eq!(std::mem::size_of::<DuoGameMemory>(), 3 * std::mem::size_of::<usize>());
}

/// The Stats pages' call: the Swift (27) changes the Speed and is named for it; no affixes change
/// nothing; a null pointer is refused.
#[test]
fn the_app_gets_a_pokemons_stats_with_its_affixes() {
    let stats = [40u16, 30, 31, 80, 33, 34];
    let (mut out, mut by) = ([0u16; 6], [9u8; 6]);
    // SAFETY: every pointer is to a live array of the size the call asks for, or null where said.
    unsafe {
        let ids = [27u8];
        assert_eq!(duo_affix_stats(ids.as_ptr(), 1, stats.as_ptr(), out.as_mut_ptr(), by.as_mut_ptr()), 1);
        assert_eq!(out, [40, 30, 31, 92, 33, 34]);
        assert_eq!(by, [0, 0, 0, 27, 0, 0]);
        let none = std::ptr::null();
        assert_eq!(duo_affix_stats(none, 0, stats.as_ptr(), out.as_mut_ptr(), by.as_mut_ptr()), 0);
        assert_eq!((out, by), (stats, [0; 6]));
        assert_eq!(duo_affix_stats(none, 1, stats.as_ptr(), out.as_mut_ptr(), by.as_mut_ptr()), -1);
    }
}
