//! The reader against memory: a synthetic main RAM made with our own encoder, the record shared
//! with the Python codec (tests/fixtures/reader_records.json, also read by
//! tests/test_pokemon_codec.py), and memory dumps from real saves when they are on this machine
//! (build/reader-dumps/, made by tools/debug/ram_dump.py; never committed: a dump holds the game).

use std::path::PathBuf;

use duo_engine::affixes::Affixes;
use duo_engine::party::{MoveSlot, PartyMon, Stats, Status};
use duo_reader::heap;
use duo_reader::memory::{GameMemory, MAIN_RAM, MAIN_RAM_SIZE, Ram, RamDump};
use duo_reader::mon::{BOX_SIZE, PARTY_SIZE, PartyBytes, read_mon};
use duo_reader::save::{GameData, SaveInRam, read_party, read_record};
use serde::Deserialize;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn snivy() -> PartyMon {
    PartyMon {
        species: 495,
        level: 12,
        nickname: "Leafy".into(),
        gender: 1,
        nature: 10,
        ability: 65,
        item: 155,
        moves: vec![MoveSlot { id: 33, pp: 35, pp_ups: 0 }, MoveSlot { id: 22, pp: 25, pp_ups: 2 }],
        ivs: Stats { hp: 31, atk: 7, def: 20, spe: 31, spa: 25, spd: 1 },
        evs: Stats { hp: 4, atk: 0, def: 0, spe: 12, spa: 8, spd: 0 },
        hp: 30,
        status: Status::Poison,
        friendship: 90,
        experience: 1_800,
        ball: 4,
        banked_exp: 320,
        affixes: Affixes {
            rarity: 3,
            ids: vec![1, 19],
            grades: vec![],
            veteran_type: Some(9),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[derive(Deserialize)]
struct Fixture {
    records: Vec<FixtureRecord>,
}

#[derive(Deserialize)]
struct FixtureRecord {
    pid: u32,
    max_hp: u16,
    hex: String,
    species: u16,
    level: u8,
    nickname: String,
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn the_shared_record_is_what_our_encoder_makes() {
    // the same bytes tests/test_pokemon_codec.py decodes with tools/data/pokemon.py
    let text = std::fs::read_to_string(repo().join("tests/fixtures/reader_records.json")).unwrap();
    let f: Fixture = serde_json::from_str(&text).unwrap();
    for r in &f.records {
        let made = PartyBytes::from_party_mon(r.pid, &snivy(), r.max_hp).encode();
        assert_eq!(made.to_vec(), unhex(&r.hex), "the encoder still makes the fixture's bytes");
        let m = read_mon(&made).unwrap();
        assert_eq!((m.species, m.level), (r.species, r.level));
        assert_eq!(String::from_utf16_lossy(&m.nickname), r.nickname);
    }
}

#[test]
fn every_field_reads_as_written() {
    let raw = PartyBytes::from_party_mon(0x0102_3456, &snivy(), 34).encode();
    let m = read_mon(&raw).unwrap();
    assert_eq!((m.species, m.level, m.hp, m.stats[0], m.item, m.ability), (495, 12, 30, 34, 155, 65));
    assert_eq!((m.nature, m.gender, m.friendship, m.experience, m.banked_exp), (10, 1, 90, 1_800, 320));
    assert_eq!(m.moves, [33, 22, 0, 0]);
    assert_eq!((m.pp, m.pp_ups), ([35, 25, 0, 0], [0, 2, 0, 0]));
    assert_eq!(m.ivs, [31, 7, 20, 31, 25, 1]);
    assert_eq!(m.evs, [4, 0, 0, 12, 8, 0]);
    assert_eq!((m.rarity, m.veteran_type), (3, Some(9)));
    assert_eq!(
        (m.prefixes.clone(), m.suffixes.clone()),
        (vec![1], vec![19]),
        "affix 1 a prefix, 19 a suffix"
    );
    assert_eq!(m.status, Status::Poison.to_game());
    assert!(m.party && m.nicknamed && !m.egg);
    // the box form: the same record without its stats part
    let b = read_mon(&raw[..BOX_SIZE]).unwrap();
    assert_eq!((b.species, b.party, b.level, b.hp), (495, false, 0, 0));
    assert_eq!(read_mon(&[0u8; PARTY_SIZE]).unwrap().species, 0, "an empty slot");
    let mut stale = raw;
    stale[40] ^= 1;
    assert!(read_mon(&stale).is_none(), "stale memory doesn't decrypt");
}

/// Main RAM with the save's data at 0x0221_0000 (party of 3, box 2 slot 5), a GameData whose
/// player state is at 0x0230_0114, and a `btl_setup.c` heap block.
fn synthetic_ram() -> (Vec<u8>, SaveInRam) {
    let mut ram = vec![0u8; MAIN_RAM_SIZE as usize];
    let at = |a: u32| (a - MAIN_RAM) as usize;
    let save = SaveInRam { base: MAIN_RAM + 0x21_0000 };
    let party = save.party_addr();
    ram[at(party)..at(party) + 8].copy_from_slice(&[6, 0, 0, 0, 3, 0, 0, 0]);
    for k in 0..3u32 {
        let rec = PartyBytes::from_party_mon(0x1000 + k, &snivy(), 34).encode();
        let o = at(party) + 8 + PARTY_SIZE * k as usize;
        ram[o..o + PARTY_SIZE].copy_from_slice(&rec);
    }
    let boxed = PartyBytes::from_party_mon(0x2000, &snivy(), 34).encode();
    let o = at(save.box_record(2, 5));
    ram[o..o + BOX_SIZE].copy_from_slice(&boxed[..BOX_SIZE]);
    ram[at(save.base + SaveInRam::BADGES)] = 0xFF;
    let game_data = MAIN_RAM + 0x30_0000;
    ram[at(game_data + GameData::PARTY_POINTER)..][..4].copy_from_slice(&party.to_le_bytes());
    let header = at(MAIN_RAM + 0x10_0000);
    ram[header..header + 2].copy_from_slice(&heap::USED.to_le_bytes());
    ram[header + 0x14..header + 0x14 + 11].copy_from_slice(b"btl_setup.c");
    (ram, save)
}

#[test]
fn the_party_and_the_boxes_are_found_in_memory() {
    let (ram, save) = synthetic_ram();
    let mem = Ram(&ram);
    let party = read_party(&mem, save.party_addr()).unwrap();
    assert_eq!(party.len(), 3);
    assert_eq!(party.iter().map(|f| f.mon.pid).collect::<Vec<_>>(), vec![0x1000, 0x1001, 0x1002]);
    assert_eq!(party[1].addr, save.party_addr() + 8 + 220);
    assert!(read_party(&mem, save.party_addr() + 8).is_none(), "not a party");
    let found = GameData::from_player_state(MAIN_RAM + 0x30_0114).unwrap().save(&mem).unwrap();
    assert_eq!(found, save, "the save found from the player state");
    assert_eq!(SaveInRam::from_party(save.party_addr()), Some(save));
    let b = save.read_box(&mem, 2).unwrap();
    assert_eq!((b[5].mon.species, b[5].mon.pid, b[4].mon.species), (495, 0x2000, 0));
    assert!(save.read_box(&mem, 24).is_none());
    assert_eq!(save.badge_count(&mem), Some(8));
    let blocks = heap::find_blocks(&mem, &["btl_setup.c"]);
    assert!(blocks["btl_setup.c"].contains(&(MAIN_RAM + 0x10_0000 + 0x14 + 0x18)));
}

/// The dumps on this machine: `build/reader-dumps/<name>.ram` (main RAM) + `<name>.json` (what
/// the Python codec read from the same window: the party's address and its Pokémon).
#[derive(Deserialize)]
struct DumpFacts {
    /// Every party copy the Python codec found (the first is the one it read `mons` from).
    parties: Vec<u32>,
    mons: Vec<DumpMon>,
}

#[derive(Deserialize)]
struct DumpMon {
    pid: u32,
    species: u16,
    level: u8,
    item: u16,
    hp: u16,
    max_hp: u16,
    ability: u16,
    moves: Vec<u16>,
    nickname: String,
}

#[test]
fn real_dumps_read_as_the_python_codec_reads_them() {
    let dir = repo().join("build/reader-dumps");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("no dumps in {} (tools/debug/ram_dump.py makes them): skipped", dir.display());
        return;
    };
    let mut checked = 0;
    for e in entries.flatten() {
        let path = e.path();
        if path.extension().and_then(|x| x.to_str()) != Some("ram") {
            continue;
        }
        let facts: DumpFacts =
            serde_json::from_str(&std::fs::read_to_string(path.with_extension("json")).unwrap()).unwrap();
        let dump = RamDump::load(&path).unwrap();
        let first = facts.parties[0];
        let party =
            read_party(&dump, first).unwrap_or_else(|| panic!("{}: no party at {first:#x}", path.display()));
        assert_eq!(party.len(), facts.mons.len(), "{}", path.display());
        for (f, want) in party.iter().zip(&facts.mons) {
            let m = &f.mon;
            let moves: Vec<u16> = m.moves.iter().copied().filter(|&x| x != 0).collect();
            assert_eq!(
                (m.pid, m.species, m.level, m.item, m.hp, m.stats[0], m.ability, moves),
                (
                    want.pid,
                    want.species,
                    want.level,
                    want.item,
                    want.hp,
                    want.max_hp,
                    want.ability,
                    want.moves.clone()
                ),
                "{}",
                path.display()
            );
            assert_eq!(String::from_utf16_lossy(&m.nickname), want.nickname);
        }
        // one of the party copies is the save's (its data kept whole in RAM): every box slot
        // there decrypts or is empty, and the badges read
        let save = facts.parties.iter().filter_map(|&p| SaveInRam::from_party(p)).find(|s| {
            (0..SaveInRam::BOX_COUNT).all(|b| {
                (0..SaveInRam::BOX_SLOTS).all(|k| read_record(&dump, s.box_record(b, k), false).is_some())
            })
        });
        let save = save.unwrap_or_else(|| panic!("{}: no party copy is the save's", path.display()));
        assert!(save.badge_count(&dump).is_some());
        assert!(dump.u32_at(save.party_addr()) == Some(6));
        checked += 1;
    }
    eprintln!("{checked} dumps checked");
}

#[test]
fn a_real_battle_data_tsv_reads_whole() {
    // the Mac's build/battle_data.tsv (made from the ROM: never committed); this checkout's, else
    // the main checkout's next to it
    let candidates = [repo().join("build/battle_data.tsv"), repo().join("../Duotone/build/battle_data.tsv")];
    let Some(path) = candidates.iter().find(|p| p.exists()) else {
        eprintln!("no build/battle_data.tsv here (make build makes it): skipped");
        return;
    };
    let text = std::fs::read_to_string(path).unwrap();
    let t = duo_reader::tables::Tables::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(t.species.len() > 700 && t.moves.len() > 600 && t.items.len() > 600, "{}", path.display());
    assert_eq!(t.species[&498].name, "Tepig");
    assert_eq!(t.types.len(), 17, "T lines: 17 types (Fairy's name is the panel's own)");
    // every line of a kind the reader knows was taken (none dropped): count them again by letter
    let count = |k: &str| text.lines().filter(|l| l.split('\t').next() == Some(k)).count();
    assert_eq!(t.encounters.values().map(Vec::len).sum::<usize>(), count("E"));
    assert_eq!(t.credits.len(), count("V"));
    assert_eq!(t.sprites.len(), count("X"));
    assert_eq!(t.megas.len(), count("G"));
}
