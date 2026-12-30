//! The game data reader's C API used the way the app uses it: memory through a read function,
//! the tables from a folder.

use std::ffi::{c_int, c_void};

use duo_engine::affixes::{self, Affixes};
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
        affixes: Affixes {
            rarity: 2,
            ids: vec![1],
            grades: vec![],
            veteran_type: None,
            ..Default::default()
        },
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
    K\t66\tBlaze\nZ\t29\t12\tRoute 19\nE\t12\t0\tgrass\t506\t2\t4\t40\nR\t29\t734,736\nL\t0\t17\t156\n\
    A\t1\tprefix\trare\tTitled\tFirst line,\\nsecond line.\tDialga's Champion\nA\t2\tsuffix\tcommon\tPlain\tWords.\nH\t1025\t621\n";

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
        let (mut records, mut print, mut able) = (vec![0u8; PARTY_RECORDS_BYTES], 0, 0);
        // (the stamp is the game's: src/code/coop/party_stamp.h)
        let stamp = duo_reader::shared_party::stamp(
            &ram[(party_addr - MAIN_RAM) as usize + 8..][..PARTY_RECORDS_BYTES / 3],
        );
        assert_eq!(
            duo_party_read(&mem, state, stamp ^ 1, records.as_mut_ptr(), &mut print, &mut able),
            -1,
            "half open"
        );
        assert_eq!(duo_party_read(&mem, state, stamp, records.as_mut_ptr(), &mut print, &mut able), 2);
        let first = PartyBytes::from_party_mon(0x1234_5678, &tepig(), 24).encode();
        assert_eq!(records[..first.len()], first);
        assert_ne!(print, 0);
        assert_eq!(able, 2);
        assert_eq!(duo_party_print(records.as_ptr(), 2), print);
        assert_ne!(duo_party_print(records.as_ptr(), 1), print);
        assert_eq!(duo_party_print(records.as_ptr(), 7), 0);
        assert_eq!(duo_party_able(records.as_ptr(), 2), 2);
        assert_eq!(duo_party_able(records.as_ptr(), 7), -1);
        assert_eq!(
            duo_party_read(&mem, 0, stamp, records.as_mut_ptr(), &mut print, &mut able),
            -1,
            "not on a map"
        );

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
        assert_eq!(text(TEXT_AFFIX_TEXT, 1, &mut buf).1, "First line,\nsecond line.");
        assert_eq!(text(TEXT_AFFIX_SUBTITLE, 1, &mut buf), (17, "Dialga's Champion".into()));
        assert_eq!(
            [2, 3].map(|id| text(TEXT_AFFIX_SUBTITLE, id, &mut buf).0),
            [0, 0],
            "no subtitle, no affix"
        );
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

        // what its EVs give: a Lv. 100 Tepig's 252 are 63 points with a nature that changes nothing
        let mut trained = mons[0];
        (trained.level, trained.nature, trained.evs) = (100, 0, [252, 252, 0, 4, 252, 0]);
        let mut gives = [9u16; 6];
        assert_eq!(duo_mon_ev_stats(&trained, gives.as_mut_ptr()), 1);
        assert_eq!(gives, [63, 63, 0, 1, 63, 0]);
        trained.species = 1;
        assert_eq!(duo_mon_ev_stats(&trained, gives.as_mut_ptr()), 0, "the tables don't know it");
        assert_eq!(gives, [63, 63, 0, 1, 63, 0], "and nothing is written");
        assert_eq!(duo_mon_ev_stats(std::ptr::null(), gives.as_mut_ptr()), 0);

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
    assert_eq!(std::mem::size_of::<DuoMon>(), 160);
    assert_eq!(std::mem::offset_of!(DuoMon, species), 16);
    assert_eq!(std::mem::offset_of!(DuoMon, nickname), 54);
    assert_eq!(std::mem::offset_of!(DuoMon, form), 96);
    assert_eq!(std::mem::offset_of!(DuoMon, veteran_type), 104);
    assert_eq!(std::mem::offset_of!(DuoMon, met_date), 114);
    assert_eq!(std::mem::offset_of!(DuoMon, prefixes), 142);
    assert_eq!(std::mem::offset_of!(DuoMon, prefix_grades), 150);
    assert_eq!(std::mem::size_of::<DuoMoveFacts>(), 8);
    assert_eq!(std::mem::size_of::<DuoSpeciesFacts>(), 9);
    assert_eq!(std::mem::size_of::<DuoItemFacts>(), 8);
    assert_eq!(std::mem::size_of::<DuoEncounter>(), 8);
    // (three pointers: user, read, write)
    assert_eq!(std::mem::size_of::<DuoGameMemory>(), 3 * std::mem::size_of::<usize>());
}

/// A record of Bacon with the Swift (27) at `grade` as written (0 = none) and these Speed EVs.
fn decoded(grade: u8, speed_evs: u16) -> DuoMon {
    let affixes =
        Affixes { rarity: 1, ids: vec![27], grades: vec![grade], veteran_type: None, ..Default::default() };
    let mon = PartyMon { affixes, evs: Stats { spe: speed_evs, ..Default::default() }, ..tepig() };
    let record = PartyBytes::from_party_mon(0x1234_5678, &mon, 24).encode();
    // SAFETY: a zeroed DuoMon is a valid one (plain numbers), and the call fills it from 220 bytes.
    unsafe {
        let mut out = std::mem::zeroed::<DuoMon>();
        assert_eq!(duo_reader_decode(record.as_ptr(), record.len(), &mut out), 1);
        out
    }
}

/// Affix grades for the screens (docs/BATTLE_ENGINE.md "Affix grades", "For the screens"): the
/// grade beside each id, the stats at that grade with the player's EVs counted or not, and each
/// number split into what the grade gives and what the EVs add.
#[test]
fn the_app_gets_a_pokemons_grades_and_what_its_evs_add() {
    // a record from before grades reads as the grade the Swift always had (2); a written one as is
    let grades = [0u8, 1, 2, 3]
        .map(|written| decoded(written, 0).prefix_grades[0].max(decoded(written, 0).suffix_grades[0]));
    assert_eq!(grades, [2, 1, 2, 3]);
    let speed_with = |grade: u8, evs: u16, count: c_int| {
        let mut mon = decoded(grade, evs);
        mon.stats = [40, 30, 31, 80, 33, 34];
        let (mut out, mut by) = ([0u16; 6], [9u8; 6]);
        // SAFETY: a live DuoMon and arrays of the 6 entries the call asks for.
        let changed = unsafe { duo_mon_affix_stats(&mon, count, out.as_mut_ptr(), by.as_mut_ptr()) };
        assert_eq!((changed, by), (1, [0, 0, 0, 27, 0, 0]));
        assert_eq!((out[0], out[1], out[2], out[4], out[5]), (40, 30, 31, 33, 34), "only the Speed");
        out[3]
    };
    // Speed 80 × 11/10, 23/20, 6/5 by grade; from before grades as 0.2.x showed it (92)
    assert_eq!([1, 2, 3, 0].map(|grade| speed_with(grade, 0, 1)), [88, 92, 96, 92]);
    // the player's EVs: half-way to the next grade at 126, the next grade at 252 (and 5/4 at 3)
    assert_eq!([0, 126, 252].map(|evs| speed_with(1, evs, 1)), [88, 90, 92]);
    assert_eq!(speed_with(3, 252, 1), 100);
    // not a player's own Pokémon: its EVs count for nothing
    assert_eq!(speed_with(1, 252, 0), 88);

    // the numbers, split
    let strengths = |mon: &DuoMon, count: c_int| -> serde_json::Value {
        // SAFETY: a live DuoMon; the string is ours until freed.
        unsafe {
            let text = duo_mon_affix_strengths(mon, count);
            let json = std::ffi::CStr::from_ptr(text).to_str().unwrap().to_owned();
            duo_string_free(text);
            serde_json::from_str(&json).unwrap()
        }
    };
    let ratio = |num: u64, den: u64| serde_json::json!({"num": num, "den": den});
    let own = strengths(&decoded(2, 126), 1);
    assert_eq!(own.as_array().unwrap().len(), 1);
    assert_eq!(
        (&own[0]["id"], &own[0]["grade"], &own[0]["grades"], &own[0]["evs"]),
        (&27.into(), &2.into(), &3.into(), &126.into())
    );
    assert_eq!(own[0]["ev_stats"], serde_json::json!(["spe"]));
    let factor = &own[0]["numbers"][0];
    assert_eq!(factor["name"], "factor");
    assert_eq!(
        (&factor["grade"], &factor["now"], &factor["most"]),
        (&ratio(23, 20), &ratio(47, 40), &ratio(6, 5))
    );
    assert_eq!(
        (&own[0]["name"], &own[0]["split"]),
        (
            &format!("{} II", affixes::table().get(27).unwrap().name).into(),
            &"15% + 2.5% from Speed EVs".into()
        )
    );
    assert!(own[0]["detail"].as_str().unwrap().contains("17.5%"), "{}", own[0]["detail"]);
    assert_eq!((&own[0]["now"], &own[0]["most"]), (&"17.5%".into(), &"20%".into()), "for the EVs page");
    let others = strengths(&decoded(2, 126), 0);
    assert_eq!(others[0]["split"], "", "no EVs of others are said");
    assert_eq!((&others[0]["evs"], &others[0]["numbers"][0]["now"]), (&0.into(), &ratio(23, 20)));
    // SAFETY: null is allowed and answered with null / -1.
    unsafe {
        assert!(duo_mon_affix_strengths(std::ptr::null(), 1).is_null());
        let mut out = [0u16; 6];
        assert_eq!(duo_mon_affix_stats(std::ptr::null(), 1, out.as_mut_ptr(), std::ptr::null_mut()), -1);
        // no affixes change nothing
        let plain = DuoMon { stats: [40, 30, 31, 80, 33, 34], ..std::mem::zeroed() };
        let mut by = [9u8; 6];
        assert_eq!(duo_mon_affix_stats(&plain, 1, out.as_mut_ptr(), by.as_mut_ptr()), 0);
        assert_eq!((out, by), (plain.stats, [0; 6]));
    }
}

/// The Prodigy (docs/BATTLE_ENGINE.md "The Prodigy") through the app's calls: the stats worked out anew
/// from its raised base stats, its last form named, and nothing of either once it is there.
#[test]
fn a_prodigys_stats_and_words_reach_the_app() {
    let set = Affixes { rarity: 3, ids: vec![49], grades: vec![3], veteran_type: None, ..Default::default() };
    let decoded = |species: u16| {
        let mon = PartyMon { species, level: 50, nature: 0, affixes: set.clone(), ..tepig() };
        let record = PartyBytes::from_party_mon(0x1234_5678, &mon, 24).encode();
        // SAFETY: a zeroed DuoMon is a valid one, and the call fills it from the 220 bytes.
        unsafe {
            let mut out = std::mem::zeroed::<DuoMon>();
            assert_eq!(duo_reader_decode(record.as_ptr(), record.len(), &mut out), 1);
            // (the game's own numbers: Tepig 63 45 45 45 45, Emboar 123 65 65 100 65, IVs 31)
            out.stats = if species == 498 { [140, 83, 65, 65, 65, 65] } else { [185, 143, 85, 85, 120, 85] };
            out
        }
    };
    let shown = |mon: &DuoMon| {
        let (mut out, mut by) = ([0u16; 6], [9u8; 6]);
        // SAFETY: a live DuoMon and arrays of the 6 entries the call asks for; the string is freed.
        unsafe {
            duo_mon_affix_stats(mon, 1, out.as_mut_ptr(), by.as_mut_ptr());
            let text = duo_mon_affix_strengths(mon, 1);
            let words: serde_json::Value =
                serde_json::from_str(std::ffi::CStr::from_ptr(text).to_str().unwrap()).unwrap();
            duo_string_free(text);
            (out, by, words[0].clone())
        }
    };
    let (stats, by, words) = shown(&decoded(498));
    assert_eq!((stats, by), ([140, 143, 85, 85, 120, 85], [0, 49, 49, 49, 49, 49]), "Emboar's, but for HP");
    assert_eq!(words["detail"], "Its stats, except HP, are at least as good as Emboar's.");
    assert!(words.get("text").is_none(), "the usual words: {words}");
    let (stats, by, words) = shown(&decoded(500));
    assert_eq!((stats, by), ([185, 143, 85, 85, 120, 85], [0; 6]));
    assert_eq!(words["text"], "It is at its last form, so this does nothing now.");
    assert_eq!(words["detail"], words["text"]);
}
