//! 4c-3b branch 3 (docs/POCKET_DIMENSION.md "Plan: 4c-3b branch 3"): what happened since the
//! player last looked at the island, for the "While you were away" card: counted once where it
//! happens, the same live and away, started again by a look, and kept by the store file's
//! optional section 0x8005.

mod common;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use common::*;
use duo_pocket::catalog::{
    APRICORN_TREES, APRICORNS, BALL_WORKSHOP, IRON_ORE, PLANKS, SAWMILL, STONE, Thing, WOOD, Want,
};
use duo_pocket::factory::End;
use duo_pocket::file::TAG_SINCE;
use duo_pocket::since::SHOW_AFTER;
use duo_pocket::{Context, LandPlan, LandShape, Limits, Line, Pocket, Tile, Type};

const MILL_AT: Tile = (20, 20);
/// A red Apricorn tree just outside the stand-in's start (as tests/items.rs).
const TREE: Tile = (26, 17);

static PLANTS: LazyLock<LandPlan> = LazyLock::new(|| {
    LandPlan::new(LandShape {
        node_edits: BTreeMap::from([(TREE, Some(APRICORN_TREES[0]))]),
        ..LandPlan::stand_in().shape()
    })
    .unwrap()
});

fn on_plants() -> Context<'static> {
    Context {
        catalog: &CATALOG,
        dex: &DEX,
        limits: Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true },
        plan: &PLANTS,
    }
}

fn fighter(level: u8) -> duo_pocket::MonBytes {
    mon(66, [Type::FIGHTING, Type::FIGHTING], level)
}

/// What the card would count now: {line: count}.
fn lines(p: &Pocket) -> BTreeMap<Line, u32> {
    p.island().unwrap().away().since.lines().clone()
}

/// An island with a sawmill fed from the house by a carrier (its batches run alone).
fn mill(c: &Context) -> Pocket {
    let mut p = island();
    p.add_material(WOOD, 10);
    let mill = p.place_machine(SAWMILL, MILL_AT, 0, c).unwrap();
    stock(&mut p, WOOD, 40, c);
    let carrier = p.admit(grass(10), c).unwrap();
    p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), carrier, c).unwrap();
    p
}

#[test]
fn a_new_island_has_nothing_to_say() {
    let p = island();
    let away = p.island().unwrap().away();
    assert_eq!((away.seconds, away.since.anything(), away.due()), (0, false, false));
}

#[test]
fn a_machines_batches_count_alone_and_worked() {
    let c = open();
    let mut p = mill(&c);
    // the wood arrives at 28 s, a batch alone takes 60 s
    live(&mut p, 0, 28 + 60, &c);
    assert_eq!(lines(&p), BTreeMap::from([(Line::Batches(SAWMILL), 1)]), "alone, nobody paid, still counted");
    let mill = p.island().unwrap().machines()[0].id;
    let w = p.admit(fighter(10), &c).unwrap();
    p.work_machine(mill, w, &c).unwrap();
    live(&mut p, 88, 10 * MIN, &c);
    let n = lines(&p)[&Line::Batches(SAWMILL)];
    assert!(n > 1, "worked batches counted too ({n})");
    let made = p.take_report().jobs.iter().filter(|j| j.site == duo_pocket::Site::Machine(mill)).count();
    assert!(n as usize >= made, "every batch in the report is counted, and the alone ones besides");
}

#[test]
fn a_tile_cleared_is_counted_by_its_obstacle() {
    let c = open();
    let mut p = island();
    let w = p.admit(fighter(10), &c).unwrap();
    let tile = reachable(&LAND)[0];
    let obstacle = LAND.fresh_land().obstacle_at(tile).unwrap();
    p.clear(w, tile, &c).unwrap();
    live(&mut p, 0, HOUR, &c);
    assert_eq!(lines(&p), BTreeMap::from([(Line::Cleared(obstacle), 1)]));
    assert!(!p.island().unwrap().away().since.crates_full());
}

#[test]
fn a_fruit_is_counted_once_it_is_in_the_crates() {
    let c = on_plants();
    let mut p = island();
    p.admit(fire(10), &c).unwrap();
    let red = Thing::Material(APRICORNS[0]);
    // ripe at 15 min, a 6 s pick, then the walk home (30 s)
    live(&mut p, 0, 15 * MIN + 6 + 29, &c);
    assert!(lines(&p).is_empty(), "picked, still on its way");
    live(&mut p, 15 * MIN + 35, 1, &c);
    assert_eq!(lines(&p), BTreeMap::from([(Line::Picked(red), 1)]));
}

#[test]
fn a_load_waiting_at_full_crates_marks_them_full() {
    let c = open();
    let mut p = island();
    // the house's room for wood, stone and ore taken: a clearing's drops can't go in
    for m in [WOOD, STONE, IRON_ORE] {
        stock(&mut p, m, 99, &c);
    }
    let w = p.admit(fighter(10), &c).unwrap();
    p.clear(w, reachable(&LAND)[0], &c).unwrap();
    live(&mut p, 0, HOUR, &c);
    let away = p.island().unwrap().away();
    assert!(away.since.lines().is_empty(), "nothing cleared: it waits");
    assert!(away.since.crates_full());
    assert!(away.due(), "full Crates are news (an hour away)");
}

/// Whether the card would say "Your Crates are full".
fn full(p: &Pocket) -> bool {
    p.island().unwrap().away().since.crates_full()
}

#[test]
fn a_route_home_into_full_crates_marks_them_full_and_again_after_a_look() {
    let c = open();
    let mut p = mill(&c);
    // Planks at 99 in the house (its room for them taken) and a route home for them
    stock(&mut p, PLANKS, 99, &c);
    let mill = p.island().unwrap().machines()[0].id;
    let carrier = p.admit(grass(10), &c).unwrap();
    p.add_route(End::Machine(mill), End::HOUSE, Want::material(PLANKS), carrier, &c).unwrap();
    live(&mut p, 0, 3 * HOUR, &c);
    assert!(full(&p), "the Planks never leave the mill: the Crates are full");
    assert!(p.island().unwrap().away().due());
    // looked at, and still full: the next time away says so again
    assert!(p.away_seen());
    assert!(!full(&p));
    live(&mut p, 3 * HOUR, HOUR, &c);
    assert!(full(&p), "still full after a look");
}

#[test]
fn ripe_fruit_with_no_room_marks_the_crates_full() {
    let c = on_plants();
    let mut p = island();
    stock(&mut p, APRICORNS[0], 99, &c);
    p.admit(fire(10), &c).unwrap();
    live(&mut p, 0, 3 * HOUR, &c);
    assert!(lines(&p).is_empty(), "nothing picked: no room");
    assert!(full(&p));
    assert!(p.island().unwrap().away().due(), "the card says so");
}

#[test]
fn ripe_fruit_with_nobody_to_pick_it_isnt_the_crates_full() {
    let c = on_plants();
    let mut p = island();
    stock(&mut p, APRICORNS[0], 99, &c);
    live(&mut p, 0, 3 * HOUR, &c);
    assert!(!full(&p), "no Pokémon admitted: no picker waits");
}

#[test]
fn ripe_fruit_whose_place_has_only_a_worker_isnt_the_crates_full() {
    let c = on_plants();
    let mut p = island();
    p.add_material(PLANKS, 16);
    let shop = p.place_machine(BALL_WORKSHOP, (16, 20), 0, &c).unwrap();
    let carrier = p.admit(fire(10), &c).unwrap();
    // (its only Pokémon carries Iron Ore to the workshop: a job, so not free to pick)
    p.add_route(End::HOUSE, End::Machine(shop), Want::material(IRON_ORE), carrier, &c).unwrap();
    stock(&mut p, APRICORNS[0], 99, &c);
    live(&mut p, 0, 3 * HOUR, &c);
    assert!(!full(&p), "nobody free to pick: no picker waits");
}

#[test]
fn a_route_into_a_machine_waiting_isnt_the_crates() {
    let c = open();
    let mut p = mill(&c);
    // the house's wood goes to the mill; its box fills and the carrier waits for the mill
    stock(&mut p, WOOD, 59, &c);
    live(&mut p, 0, 3 * HOUR, &c);
    assert!(!full(&p), "the mill's box is full, not the Crates");
}

#[test]
fn due_after_ten_minutes_and_a_look_starts_again() {
    let c = open();
    let mut p = mill(&c);
    live(&mut p, 0, SHOW_AFTER - 1, &c);
    let away = p.island().unwrap().away();
    assert!(away.since.anything());
    assert!(!away.due(), "under ten minutes");
    live(&mut p, SHOW_AFTER - 1, 1, &c);
    assert!(p.island().unwrap().away().due());
    // looked at: from where the island has been run up to, nothing counted
    assert!(p.away_seen());
    let away = p.island().unwrap().away();
    assert_eq!((away.seconds, away.since.anything(), away.since.from()), (0, false, SHOW_AFTER));
    assert!(!p.away_seen(), "nothing to start again");
    // the clock moved on but the island didn't run yet: not away yet
    p.tick(T0 + (SHOW_AFTER + HOUR) as i64, SHOW_AFTER + HOUR);
    assert_eq!(p.island().unwrap().away().seconds, 0);
    p.settle(&c);
    assert_eq!(p.island().unwrap().away().seconds, HOUR);
    assert!(!Pocket::new().away_seen(), "no island: nothing");
}

#[test]
fn away_counts_the_same_as_live() {
    let c = open();
    let p = mill(&c);
    let bytes = p.save();
    let mut a = Pocket::load(&bytes).unwrap();
    let mut away = Pocket::load(&bytes).unwrap();
    live(&mut a, 0, 2 * HOUR, &c);
    away.resume(T0 + (2 * HOUR) as i64, 0);
    away.settle(&c);
    assert_eq!(lines(&a), lines(&away));
    assert_eq!(a.island().unwrap().away().seconds, 2 * HOUR);
    assert!(!lines(&a).is_empty());
}

#[test]
fn the_file_keeps_the_counts_and_never_refuses_for_them() {
    let c = open();
    let mut p = mill(&c);
    live(&mut p, 0, HOUR, &c);
    let bytes = p.save();
    let at = section_body(&bytes, TAG_SINCE);
    let back = Pocket::load(&bytes).unwrap();
    assert_eq!(back.save(), bytes, "written back byte for byte");
    assert_eq!(lines(&back), lines(&p));
    // a line of a kind from a later version is dropped alone (from u64, flags u8, count u16, then
    // the lines: kind u8 at +11)
    let mut later = bytes.clone();
    later[at + 11] = 9;
    let read = Pocket::load(&later).unwrap();
    assert!(lines(&read).is_empty());
    assert_eq!(read.island().unwrap().away().since.from(), 0, "the rest kept");
    // a body that doesn't read (too many lines): the counts start again, the file still loads
    let mut damaged = bytes.clone();
    damaged[at + 9..at + 11].copy_from_slice(&u16::MAX.to_le_bytes());
    let read = Pocket::load(&damaged).unwrap();
    assert!(!read.island().unwrap().away().since.anything());
    assert_eq!(read.island().unwrap().machines(), p.island().unwrap().machines());
}

#[test]
fn an_island_that_never_counted_writes_no_section() {
    let p = island();
    let bytes = p.save();
    assert_eq!(Pocket::load(&bytes).unwrap().save(), bytes);
    let mut at = 14;
    while at < bytes.len() {
        let tag = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        assert_ne!(tag, TAG_SINCE, "no since section");
        let len = u32::from_le_bytes([bytes[at + 2], bytes[at + 3], bytes[at + 4], bytes[at + 5]]) as usize;
        at += 6 + len;
    }
}
