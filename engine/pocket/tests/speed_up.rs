//! The speeding-up keeper (Celebi, docs/POCKET_DIMENSION.md 7.2 row 9, "Built: the stations reach
//! the app"): it looks after one station or placed machine, which runs `times` as fast; the
//! player's pick is kept in the store's file (the optional 0x8006 sped_up).

mod common;

use std::sync::LazyLock;

use common::*;
use duo_pocket::catalog::{Catalog, KeeperDef, KeeperJob, SAWMILL, WOOD, WOODEN_CRATE};
use duo_pocket::file::TAG_SPED_UP;
use duo_pocket::{Context, KeeperSpot, Limits, Pocket, PocketError};

/// The stand-in with a keeper that comes with the first badge and doubles the speed.
static WITH_KEEPER: LazyLock<Catalog> = LazyLock::new(|| Catalog {
    keepers: vec![KeeperDef {
        key: "celebi".into(),
        name: "Celebi".into(),
        badges: 1,
        job: KeeperJob::SpeedsUp { times: 2 },
    }],
    ..Catalog::stand_in()
});

fn kept(badges: u8) -> Context<'static> {
    Context {
        catalog: &WITH_KEEPER,
        dex: &DEX,
        limits: Limits { level_cap: 100, ev_ceiling: 252, badges, known: true },
        plan: &LAND,
    }
}

/// A Grass farmer on Oran Berries: 3 minutes a harvest alone.
fn farm(p: &mut Pocket, c: &Context) {
    let id = p.admit(grass(10), c).unwrap();
    p.plant(FARM, 0, c).unwrap();
    p.assign(id, FARM, 0, c).unwrap();
}

fn harvests(p: &mut Pocket) -> Vec<u64> {
    p.take_report().jobs.iter().map(|j| j.at).collect()
}

#[test]
fn the_sped_up_station_runs_twice_as_fast_and_only_it() {
    let c = kept(1);
    let mut p = island();
    farm(&mut p, &c);
    p.speed_up(Some(KeeperSpot::Station(FARM)), &c).unwrap();
    live(&mut p, 0, 5 * MIN, &c);
    assert_eq!(harvests(&mut p), [90, 180, 270], "3 minutes a harvest, halved");
    // looking after something else: the farm is back to its own speed (its bin emptied first)
    p.collect(FARM, &c).unwrap();
    p.speed_up(Some(KeeperSpot::Station(BENCH)), &c).unwrap();
    live(&mut p, 5 * MIN, 6 * MIN, &c);
    assert_eq!(harvests(&mut p), [8 * MIN, 11 * MIN], "from 5:00 on at 3 minutes again");
}

#[test]
fn nothing_sped_up_before_its_badge_nor_in_a_catalog_without_a_keeper() {
    let mut p = island();
    assert_eq!(p.speed_up(Some(KeeperSpot::Station(FARM)), &kept(0)), Err(PocketError::Locked));
    assert_eq!(p.speed_up(Some(KeeperSpot::Station(FARM)), &open()), Err(PocketError::CantSpeedUp));
    assert_eq!(p.speed_up(Some(KeeperSpot::Station(9)), &kept(1)), Err(PocketError::CantSpeedUp));
    assert_eq!(p.speed_up(Some(KeeperSpot::Machine(77)), &kept(1)), Err(PocketError::CantSpeedUp));
    assert_eq!(p.island().unwrap().sped_up(&WITH_KEEPER), None);
}

#[test]
fn a_crate_is_not_sped_up_and_a_machine_taken_away_is_forgotten() {
    let c = kept(1);
    let mut p = island();
    p.add_material(WOOD, 30);
    p.add_material(duo_pocket::catalog::PLANKS, 20);
    let mill = p.place_machine(SAWMILL, (20, 20), 0, &c).unwrap();
    let crate_ = p.place_machine(WOODEN_CRATE, (20, 12), 0, &c).unwrap();
    assert_eq!(p.speed_up(Some(KeeperSpot::Machine(crate_)), &c), Err(PocketError::CantSpeedUp));
    p.speed_up(Some(KeeperSpot::Machine(mill)), &c).unwrap();
    p.remove_machine(mill, &c).unwrap();
    assert_eq!(p.island().unwrap().sped_up(&WITH_KEEPER), None);
}

#[test]
fn the_pick_is_kept_in_the_file_and_none_writes_no_section() {
    let c = kept(1);
    let mut p = island();
    p.speed_up(Some(KeeperSpot::Station(BENCH)), &c).unwrap();
    let saved = p.save();
    let back = Pocket::load(&saved).unwrap();
    assert_eq!(back.island().unwrap().sped_up(&WITH_KEEPER), Some(KeeperSpot::Station(BENCH)));
    assert_eq!(back.save(), saved, "written back byte for byte");
    assert_eq!(section_at(&saved, TAG_SPED_UP).map(|(_, len)| len), Some(3), "a kind, an id");
    p.speed_up(None, &c).unwrap();
    assert_eq!(section_at(&p.save(), TAG_SPED_UP), None, "looking after nothing: no section");
}

#[test]
fn a_damaged_or_stale_pick_is_dropped_not_refused() {
    let c = kept(1);
    let mut p = island();
    p.speed_up(Some(KeeperSpot::Station(BENCH)), &c).unwrap();
    let mut bytes = p.save();
    let (at, _) = section_at(&bytes, TAG_SPED_UP).unwrap();
    bytes[at + 1] = 9; // station 9: the island has three
    assert_eq!(Pocket::load(&bytes).unwrap().island().unwrap().sped_up(&WITH_KEEPER), None);
    bytes[at] = 7; // a kind this version doesn't know
    assert_eq!(Pocket::load(&bytes).unwrap().island().unwrap().sped_up(&WITH_KEEPER), None);
}

/// What the file kept is sped up only while a keeper in the catalog speeds things up (the rule is
/// asked when the work runs, not only when the spot is picked).
#[test]
fn a_kept_spot_runs_at_its_own_speed_without_a_speeding_keeper() {
    let c = kept(1);
    let mut p = island();
    farm(&mut p, &c);
    p.speed_up(Some(KeeperSpot::Station(FARM)), &c).unwrap();
    live(&mut p, 0, 4 * MIN, &open());
    assert_eq!(harvests(&mut p), [3 * MIN], "no keeper in this catalog: its own speed");
}

#[test]
fn an_older_files_crate_pick_is_kept_but_no_ones() {
    // A pick a file kept that can't be sped up (an older version let a crate be picked): read and
    // written back as it is, but neither the work nor the view takes it (Island::sped_up).
    let c = kept(1);
    let mut p = island();
    p.add_material(WOOD, 30);
    p.add_material(duo_pocket::catalog::PLANKS, 20);
    let mill = p.place_machine(SAWMILL, (20, 20), 0, &c).unwrap();
    let crate_ = p.place_machine(WOODEN_CRATE, (20, 12), 0, &c).unwrap();
    p.speed_up(Some(KeeperSpot::Machine(mill)), &c).unwrap();
    let mut bytes = p.save();
    let (at, _) = section_at(&bytes, TAG_SPED_UP).unwrap();
    bytes[at + 1..at + 3].copy_from_slice(&crate_.to_le_bytes());
    let back = Pocket::load(&bytes).unwrap();
    assert_eq!(back.island().unwrap().sped_up(&WITH_KEEPER), None);
    assert_eq!(back.save(), bytes, "kept in the file as it was");
}
