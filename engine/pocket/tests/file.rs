//! The store's own file: round trips, the version-1 fixture, the sections' rules, and damaged
//! files refused without a panic (docs/POCKET_DIMENSION.md Q25).

mod common;

use common::*;
use duo_pocket::catalog::{Goods, IRON_ORE, RIFT_CRYSTAL, STONE, Thing};
use duo_pocket::file::{FileError, MAGIC, TAG_CLOCK, TAG_MEMBERS, TIME_LIMIT};
use duo_pocket::island::Work;
use duo_pocket::{MemberId, Pocket, Stat};

/// The version-1 fixture, written by `make_the_version_1_fixture`. **Version 1 is a draft until
/// the 7.2 update ships** (src/file.rs): until then a deliberate change to the layout may remake
/// the fixture; the release commit freezes it, and from then on a failing
/// `version_1_fixture_loads_and_writes_back_the_same` means old saves broke: give the file a new
/// version (or a new section) instead.
const FIXTURE: &[u8] = include_bytes!("fixtures/pocket_v1.bin");

/// An island with something in every part of the file: workers, a planted farm with harvests,
/// a mine, bench orders still queued and a tray, a machine with two seats, the pouch, upgrades,
/// a level-up not yet seen.
fn busy_pocket() -> Pocket {
    let c = ctx(100, 252, 2);
    let mut p = island();
    let farmer = p.admit(grass(10), &c).unwrap();
    p.plant(FARM, 0, &c).unwrap();
    p.assign(farmer, FARM, 0, &c).unwrap();
    let miner = p.admit(mon(74, [duo_pocket::Type::ROCK, duo_pocket::Type::GROUND], 12), &c).unwrap();
    p.assign(miner, MINE, 0, &c).unwrap();
    let trainee = p.admit(electric(2), &c).unwrap();
    p.assign(trainee, MACHINE, 0, &c).unwrap();
    p.add_material(STONE, 40).unwrap();
    p.add_material(IRON_ORE, 50).unwrap();
    p.add_material(RIFT_CRYSTAL, 25).unwrap();
    p.build(duo_pocket::catalog::UP_MORE_SPACE, None, &c).unwrap();
    p.build(duo_pocket::catalog::UP_MACHINE_SEAT, Some(Stat::Speed), &c).unwrap();
    let second = p.admit(fire(20), &c).unwrap();
    p.assign(second, MACHINE, 1, &c).unwrap();
    p.order(BENCH, 0, 3, &c).unwrap(); // Poké Balls: done
    p.order(BENCH, 3, 20, &c).unwrap(); // Super Potions, 2.5 min each: still queued
    let crafter = p.admit(fire(15), &c).unwrap();
    p.assign(crafter, BENCH, 0, &c).unwrap();
    live(&mut p, 0, 21 * MIN, &c);
    p.generation = 7;
    p
}

/// Where section `tag`'s body starts in a file, and its length.
fn section(bytes: &[u8], tag: u16) -> (usize, usize) {
    let mut at = 14;
    while at < bytes.len() {
        let t = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let len = u32::from_le_bytes(bytes[at + 2..at + 6].try_into().unwrap()) as usize;
        if t == tag {
            return (at + 6, len);
        }
        at += 6 + len;
    }
    panic!("no section {tag:#x}");
}

/// The file with `extra` bytes added at its end, its length field put right.
fn with_extra(bytes: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out.extend_from_slice(extra);
    let len = (out.len() - 14) as u32;
    out[10..14].copy_from_slice(&len.to_le_bytes());
    out
}

#[test]
fn a_file_reads_back_as_it_was() {
    let p = busy_pocket();
    let bytes = p.save();
    let q = Pocket::load(&bytes).unwrap();
    assert_eq!(q.save(), bytes);
    assert_eq!(q.store(), p.store());
    assert_eq!(q.island().unwrap().stations(), p.island().unwrap().stations());
    assert_eq!(q.island().unwrap().pouch(), p.island().unwrap().pouch());
    assert_eq!(q.island().unwrap().clock().now(), p.island().unwrap().clock().now());
    assert_eq!(q.generation, 7);
}

#[test]
fn a_store_without_an_island_reads_back() {
    let mut p = Pocket::new();
    p.admit(grass(5), &open()).unwrap();
    let q = Pocket::load(&p.save()).unwrap();
    assert_eq!(q, p);
}

#[test]
fn a_loaded_island_runs_on_exactly_as_one_never_saved() {
    let c = open();
    let mut a = busy_pocket();
    let mut b = Pocket::load(&a.save()).unwrap();
    let now = a.island().unwrap().clock().now();
    for p in [&mut a, &mut b] {
        p.resume(T0 + now as i64 + 3600, 0);
        p.settle(&c);
    }
    assert_eq!(a.save(), b.save());
}

#[test]
#[ignore = "writes the version-1 fixture: run once, never again (saves keep the format for ever)"]
fn make_the_version_1_fixture() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pocket_v1.bin");
    std::fs::write(path, busy_pocket().save()).unwrap();
}

#[test]
fn version_1_fixture_loads_and_writes_back_the_same() {
    let p = Pocket::load(FIXTURE).unwrap();
    assert_eq!(p.save(), FIXTURE, "version 1's layout changed");
    assert_eq!(&FIXTURE[..8], MAGIC);
    assert_eq!(u16::from_le_bytes([FIXTURE[8], FIXTURE[9]]), 1);
    assert_eq!(p.generation, 7);
    // the store
    assert_eq!(p.store().space(), 24);
    let ids: Vec<u32> = p.store().members().iter().map(|m| m.id.0).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5]);
    assert_eq!(facts(&p.store().member(MemberId(1)).unwrap().mon).species, 540);
    assert_eq!(p.store().member(MemberId(3)).unwrap().unseen_from, Some(2));
    // the island
    let island = p.island().unwrap();
    assert_eq!(island.clock().now(), 21 * MIN);
    assert_eq!(island.clock().seen_wall(), T0 + 21 * 60);
    let st = island.stations();
    assert_eq!(st.len(), 4);
    match &st[usize::from(FARM)].work {
        Work::Farm { crop, bin } => {
            assert_eq!(*crop, Some(0));
            assert_eq!(bin.loads, vec![Goods { what: Thing::Item(155), count: 3 }; 3]);
        }
        _ => panic!("station 0 is the farm"),
    }
    assert_eq!(st[usize::from(FARM)].seats[0].worker, Some(MemberId(1)));
    match &st[usize::from(BENCH)].work {
        Work::Bench { orders, tray } => {
            assert_eq!(orders.len(), 1, "Super Potions still queued");
            assert_eq!(orders[0].recipe, 3);
            assert!(orders[0].left > 0 && orders[0].left < 20);
            assert_eq!(orders[0].paid, vec![(IRON_ORE, 2), (RIFT_CRYSTAL, 1)]);
            assert!(tray.contains(&Goods { what: Thing::Item(4), count: 3 }));
        }
        _ => panic!("station 2 is the bench"),
    }
    assert!(st[usize::from(BENCH)].seats[0].progress > 0, "a craft half made");
    assert!(matches!(st[usize::from(MACHINE)].work, Work::Machine { stat: Stat::Speed }));
    let seats: Vec<Option<MemberId>> = st[usize::from(MACHINE)].seats.iter().map(|s| s.worker).collect();
    assert_eq!(seats, [Some(MemberId(3)), Some(MemberId(4))]);
    assert_eq!(island.pouch().get(&STONE), Some(&(40 - 12 - 6)));
    let built: Vec<u16> = island.built().iter().copied().collect();
    assert_eq!(built, [duo_pocket::catalog::UP_MORE_SPACE, duo_pocket::catalog::UP_MACHINE_SEAT]);
}

#[test]
fn an_unknown_optional_section_is_kept_and_written_back() {
    let good = busy_pocket().save();
    let newer = with_extra(&good, &[0x01, 0x80, 3, 0, 0, 0, 7, 8, 9]); // tag 0x8001, 3 bytes
    let p = Pocket::load(&newer).unwrap();
    assert_eq!(p.save(), newer);
}

#[test]
fn an_unknown_required_section_is_refused() {
    let good = busy_pocket().save();
    let newer = with_extra(&good, &[0x50, 0x00, 0, 0, 0, 0]); // tag 0x0050, nothing in it
    assert_eq!(Pocket::load(&newer), Err(FileError::UnknownSection(0x50)));
    let early = with_extra(&good, &[0x05, 0x00, 0, 0, 0, 0]); // after 0x0013: out of order
    assert_eq!(Pocket::load(&early), Err(FileError::Invalid("sections out of order")));
}

#[test]
fn impossible_values_are_refused() {
    let good = busy_pocket().save();
    let (members, _) = section(&good, TAG_MEMBERS);
    let mut bad = good.clone();
    bad[members..members + 4].copy_from_slice(&u32::MAX.to_le_bytes()); // next member id
    assert!(matches!(Pocket::load(&bad), Err(FileError::Invalid(_))));
    let mut bad = good.clone();
    bad[members + 6 + 5] = 101; // the first member's happiness
    assert_eq!(Pocket::load(&bad), Err(FileError::Invalid("happiness")));
    let (clock, _) = section(&good, TAG_CLOCK);
    let mut bad = good.clone();
    bad[clock..clock + 8].copy_from_slice(&(TIME_LIMIT + 1).to_le_bytes());
    assert!(matches!(Pocket::load(&bad), Err(FileError::Invalid(_))));
}

/// Every single byte of a file changed to a handful of values: each load either refuses it or
/// gives a pocket that can be run, changed and saved, never a panic (review L1).
#[test]
fn flipped_bytes_never_panic() {
    let c = open();
    let good = busy_pocket().save();
    for at in 0..good.len() {
        for v in [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF, good[at] ^ 0x10] {
            let mut bad = good.clone();
            bad[at] = v;
            if let Ok(mut p) = Pocket::load(&bad) {
                p.resume(T0 + 86_400, 0);
                p.settle(&c);
                let _ = p.admit(grass(5), &c);
                let _ = Pocket::load(&p.save()).unwrap();
            }
        }
    }
}

#[test]
fn damaged_files_are_refused() {
    let good = busy_pocket().save();
    assert_eq!(Pocket::load(b"not a pocket"), Err(FileError::BadMagic));
    assert_eq!(Pocket::load(&good[..good.len() - 1]), Err(FileError::Truncated));
    let mut longer = good.clone();
    longer.push(0);
    assert_eq!(Pocket::load(&longer), Err(FileError::TrailingBytes));
    let mut newer = good.clone();
    newer[8] = 2;
    assert_eq!(Pocket::load(&newer), Err(FileError::NewerVersion(2)));
    // every shorter file is refused, never a panic
    for n in 0..good.len() {
        assert!(Pocket::load(&good[..n]).is_err(), "{n} bytes");
    }
}

#[test]
fn a_seat_naming_a_pokemon_not_stored_is_refused() {
    let c = open();
    let mut p = island();
    let id = p.admit(grass(5), &c).unwrap();
    p.assign(id, FARM, 0, &c).unwrap();
    let mut bytes = p.save();
    // the first member's id: after the next id (4) and the count (2)
    let (members, _) = section(&bytes, TAG_MEMBERS);
    let at = members + 6;
    assert_eq!(u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()), id.0);
    bytes[at] = 0;
    assert!(matches!(Pocket::load(&bytes), Err(FileError::Invalid(_))));
}
