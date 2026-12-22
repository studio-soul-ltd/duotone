//! The island's factory (docs/POCKET_DIMENSION.md "Plan: piece 4c-2"): machines on cleared
//! land, running alone and worked, routes carrying between them and the house, the chain wood →
//! planks → a second machine, and that the file and time away keep it all.

mod common;

use common::*;
use duo_pocket::catalog::{BRICKS, PLANKS, SAWMILL, STONE, STONECUTTER, Thing, WOOD, Want};
use duo_pocket::factory::{End, Leg};
use duo_pocket::{Context, MemberId, Pocket, PocketError, Site, Type};

/// The stand-in land's open start runs over tiles 10–25; home is (12, 16).
const MILL_AT: (u16, u16) = (20, 20);
const CUTTER_AT: (u16, u16) = (20, 12);

fn pouch(p: &Pocket, material: u16) -> u16 {
    held(p, material)
}

fn fighter(level: u8) -> duo_pocket::MonBytes {
    mon(66, [Type::FIGHTING, Type::FIGHTING], level)
}

fn flyer(level: u8) -> duo_pocket::MonBytes {
    mon(519, [Type::NORMAL, Type::FLYING], level)
}

/// An island with wood in the Crates and a sawmill at MILL_AT.
fn mill(c: &Context) -> (Pocket, u16) {
    let mut p = island();
    p.add_material(WOOD, 30);
    let id = p.place_machine(SAWMILL, MILL_AT, 0, c).unwrap();
    // (the rest into the Crates, where routes from the house take it)
    assert_eq!(p.put_in(Thing::Material(WOOD), 20, c), Ok(0));
    (p, id)
}

#[test]
fn a_machine_is_paid_for_and_stands_only_on_cleared_land() {
    let c = open();
    let mut p = island();
    assert_eq!(p.place_machine(SAWMILL, MILL_AT, 0, &c), Err(PocketError::NotEnough));
    p.add_material(WOOD, 20);
    let covered = (0..48)
        .flat_map(|z| (0..64).map(move |x| (x, z)))
        .find(|&t| LAND.fresh_land().obstacle_at(t).is_some())
        .unwrap();
    assert_eq!(p.place_machine(SAWMILL, covered, 0, &c), Err(PocketError::NotCleared));
    assert_eq!(p.place_machine(SAWMILL, (63, 47), 0, &c), Err(PocketError::NotCleared), "half off the land");
    assert_eq!(p.place_machine(99, MILL_AT, 0, &c), Err(PocketError::NoSuchMachine));
    let id = p.place_machine(SAWMILL, MILL_AT, 0, &c).unwrap();
    assert_eq!(pouch(&p, WOOD), 10, "10 wood paid");
    assert_eq!(p.place_machine(SAWMILL, (21, 21), 0, &c), Err(PocketError::TileTaken), "over the first");
    // moved: away from itself is fine, onto covered land isn't
    assert_eq!(p.move_machine(id, (21, 20), 1, &c), Ok(()));
    assert_eq!(p.move_machine(id, covered, 0, &c), Err(PocketError::NotCleared));
    // picked up: half its cost back
    assert_eq!(p.remove_machine(id, &c), Ok(()));
    assert_eq!(pouch(&p, WOOD), 15);
    assert_eq!(p.remove_machine(id, &c), Err(PocketError::NoSuchMachine));
}

#[test]
fn a_route_carries_wood_in_and_the_machine_runs_alone() {
    let c = open();
    let (mut p, id) = mill(&c);
    let carrier = p.admit(grass(10), &c).unwrap();
    let r = p.add_route(End::HOUSE, End::Machine(id), Want::material(WOOD), carrier, &c).unwrap();
    // home (12, 16) to the mill's middle (21, 21): 14 tiles, 28 s a leg; a load of 2
    live(&mut p, 0, 27, &c);
    let route = p.island().unwrap().routes().iter().find(|x| x.id == r).unwrap().clone();
    assert_eq!((route.leg, route.hand), (Leg::Going, 2), "on its way with two");
    assert_eq!(pouch(&p, WOOD), 18, "30, less the mill's 10, less the load");
    live(&mut p, 27, 1, &c);
    let m = p.island().unwrap().placed_machine(id).unwrap().clone();
    assert!(m.started, "the wood arrived: a batch began at once");
    // alone: 60 s a batch
    live(&mut p, 28, 60, &c);
    assert_eq!(
        p.island().unwrap().placed_machine(id).unwrap().output.get(&Thing::Material(PLANKS)),
        Some(&1)
    );
    let r = p.take_report();
    assert!(r.jobs.iter().any(|j| j.site == Site::Route(1) && j.worker == carrier), "the carrier was paid");
    assert!(!r.jobs.iter().any(|j| j.site == Site::Machine(id)), "nobody works it: no pay");
}

#[test]
fn a_fitting_worker_makes_it_faster() {
    let c = open();
    let (mut p, id) = mill(&c);
    let w = p.admit(fighter(10), &c).unwrap();
    let carrier = p.admit(grass(10), &c).unwrap();
    p.add_route(End::HOUSE, End::Machine(id), Want::material(WOOD), carrier, &c).unwrap();
    assert_eq!(p.work_machine(id, w, &c), Ok(None));
    // one star: 1 + 2 = 3 a second, 20 s a batch (the wood arrives at 28 s)
    live(&mut p, 0, 28 + 20, &c);
    assert_eq!(
        p.island().unwrap().placed_machine(id).unwrap().output.get(&Thing::Material(PLANKS)),
        Some(&1)
    );
    assert!(p.take_report().jobs.iter().any(|j| j.site == Site::Machine(id) && j.worker == w));
    // one job at a time: to the route instead, it leaves the machine
    p.add_route(End::Machine(id), End::HOUSE, Want::material(PLANKS), w, &c).unwrap();
    assert_eq!(p.island().unwrap().placed_machine(id).unwrap().worker, None);
}

#[test]
fn a_full_box_stops_it_and_a_carrier_waits_for_room() {
    let c = open();
    let (mut p, id) = mill(&c);
    stock(&mut p, WOOD, 79, &c); // (the house holds 99 of a kind)
    let carrier = p.admit(grass(10), &c).unwrap();
    p.add_route(End::HOUSE, End::Machine(id), Want::material(WOOD), carrier, &c).unwrap();
    // nobody takes the planks: ten fill the box (and the wood box fills up behind it)
    live(&mut p, 0, 3 * HOUR, &c);
    let m = p.island().unwrap().placed_machine(id).unwrap().clone();
    assert_eq!(m.output.get(&Thing::Material(PLANKS)), Some(&10), "its box is full");
    assert!(!m.started, "so it stopped");
    assert_eq!(m.input.get(&Thing::Material(WOOD)), Some(&10), "its wood box is full too");
    // the carrier takes nothing while there's no room at the mill: it waits at the house
    let route = p.island().unwrap().routes()[0].clone();
    assert_eq!((route.leg, route.hand), (Leg::AtStart, 0), "it waits at the start, empty-handed");
    let left = pouch(&p, WOOD);
    live(&mut p, 3 * HOUR, HOUR, &c);
    assert_eq!(pouch(&p, WOOD), left, "and keeps waiting");
}

#[test]
fn the_chain_builds_a_second_machine() {
    let c = open();
    let (mut p, mill) = mill(&c);
    stock(&mut p, WOOD, 79, &c);
    let (a, b, w) =
        (p.admit(grass(10), &c).unwrap(), p.admit(grass(10), &c).unwrap(), p.admit(fighter(10), &c).unwrap());
    p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), a, &c).unwrap();
    p.add_route(End::Machine(mill), End::HOUSE, Want::material(PLANKS), b, &c).unwrap();
    p.work_machine(mill, w, &c).unwrap();
    live(&mut p, 0, HOUR, &c);
    assert!(pouch(&p, PLANKS) >= 6, "planks made and brought home ({})", pouch(&p, PLANKS));
    // the stonecutter, paid in planks, cuts stone into bricks
    let cutter = p.place_machine(STONECUTTER, CUTTER_AT, 0, &c).unwrap();
    stock(&mut p, STONE, 10, &c);
    let d = p.admit(fighter(12), &c).unwrap();
    p.add_route(End::HOUSE, End::Machine(cutter), Want::material(STONE), d, &c).unwrap();
    live(&mut p, HOUR, HOUR, &c);
    assert!(
        p.island()
            .unwrap()
            .placed_machine(cutter)
            .unwrap()
            .output
            .get(&Thing::Material(BRICKS))
            .is_some_and(|&n| n > 0)
    );
}

#[test]
fn routes_that_cant_carry_it_are_refused() {
    let c = open();
    let (mut p, mill) = mill(&c);
    let x = p.admit(grass(10), &c).unwrap();
    assert_eq!(p.add_route(End::HOUSE, End::HOUSE, Want::material(WOOD), x, &c), Err(PocketError::BadRoute));
    assert_eq!(
        p.add_route(End::HOUSE, End::Machine(mill), Want::material(STONE), x, &c),
        Err(PocketError::BadRoute),
        "it takes no stone"
    );
    assert_eq!(
        p.add_route(End::Machine(mill), End::HOUSE, Want::material(WOOD), x, &c),
        Err(PocketError::BadRoute),
        "it makes no wood"
    );
    assert_eq!(
        p.add_route(End::HOUSE, End::Machine(9), Want::material(WOOD), x, &c),
        Err(PocketError::NoSuchMachine)
    );
    assert_eq!(
        p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), MemberId(999), &c),
        Err(PocketError::NoSuchMember)
    );
}

#[test]
fn a_flyer_is_faster_and_a_strong_carrier_carries_more() {
    let c = open();
    let (mut p, mill) = mill(&c);
    let bird = p.admit(flyer(10), &c).unwrap();
    p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), bird, &c).unwrap();
    // flying: 14 s a leg; Normal fits carrying: a load of 3
    live(&mut p, 0, 14, &c);
    let m = p.island().unwrap().placed_machine(mill).unwrap();
    assert!(
        m.started && m.input.get(&Thing::Material(WOOD)) == Some(&1),
        "3 arrived, 2 into a batch ({:?})",
        m.input
    );
}

#[test]
fn picking_up_a_machine_ends_its_routes_and_gives_everything_back() {
    let c = open();
    let (mut p, mill) = mill(&c);
    let carrier = p.admit(grass(10), &c).unwrap();
    p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), carrier, &c).unwrap();
    live(&mut p, 0, 10, &c);
    assert_eq!(pouch(&p, WOOD), 18, "two on their way");
    p.remove_machine(mill, &c).unwrap();
    let island = p.island().unwrap();
    assert!(island.routes().is_empty() && island.route_of(carrier).is_none());
    assert_eq!(pouch(&p, WOOD), 18 + 2 + 5, "the load back, half the cost back");
}

#[test]
fn picking_up_a_machine_mid_batch_gives_its_batch_back() {
    let c = open();
    let (mut p, mill) = mill(&c);
    let carrier = p.admit(grass(10), &c).unwrap();
    p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), carrier, &c).unwrap();
    // the wood arrives and the batch starts (it takes its 2 Wood); picked up in its first second
    // (a batch is 5 s: D7)
    let mut at = 0;
    while !p.island().unwrap().placed_machine(mill).unwrap().started {
        assert!(at < 10 * MIN, "the batch never started");
        live(&mut p, at, 1, &c);
        at += 1;
    }
    let m = p.island().unwrap().placed_machine(mill).unwrap().clone();
    assert!(m.started && m.input.values().sum::<u16>() == 0, "the batch under way took its wood ({m:?})");
    let (before, hand) = (pouch(&p, WOOD), p.island().unwrap().routes()[0].hand);
    p.remove_machine(mill, &c).unwrap();
    assert_eq!(pouch(&p, WOOD), before + hand + 2 + 5, "the load, the batch's wood and half the cost back");
}

/// An island with the chain running.
fn chain(c: &Context) -> Pocket {
    let (mut p, mill) = mill(c);
    stock(&mut p, WOOD, 60, c);
    let (a, b, w) =
        (p.admit(grass(10), c).unwrap(), p.admit(flyer(10), c).unwrap(), p.admit(fighter(10), c).unwrap());
    p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), a, c).unwrap();
    p.add_route(End::Machine(mill), End::HOUSE, Want::material(PLANKS), b, c).unwrap();
    p.work_machine(mill, w, c).unwrap();
    live(&mut p, 0, 7 * MIN, c);
    p
}

#[test]
fn the_file_keeps_the_factory_and_time_away_runs_it_the_same() {
    let c = open();
    let p = chain(&c);
    let bytes = p.save();
    let back = Pocket::load(&bytes).unwrap();
    assert_eq!(back.save(), bytes, "written back byte for byte");
    assert_eq!(back.island().unwrap().machines(), p.island().unwrap().machines());
    assert_eq!(back.island().unwrap().routes(), p.island().unwrap().routes());
    let mut a = Pocket::load(&bytes).unwrap();
    let mut away = Pocket::load(&bytes).unwrap();
    live(&mut a, 7 * MIN, 2 * HOUR, &c);
    away.resume(T0 + (7 * MIN + 2 * HOUR) as i64, 0);
    away.settle(&c);
    assert_eq!(a.save(), away.save());
    assert!(pouch(&a, PLANKS) > 0);
}

#[test]
fn a_file_with_a_pokemon_on_two_jobs_is_refused() {
    let c = open();
    let mut p = chain(&c);
    p.settle(&c);
    let bytes = p.save();
    // the mill's worker written as the first route's carrier: the routes section's body is u16
    // next id, u8 count, then the first route's u16 id, end (u8 + u16), end, u16 material, u32
    // carrier
    let worker = p.island().unwrap().machines()[0].worker.unwrap().0;
    let mut bad = bytes.clone();
    let carrier_at = section_body(&bytes, duo_pocket::file::TAG_ROUTES) + 2 + 1 + 2 + 3 + 3 + 2;
    let carrier = p.island().unwrap().routes()[0].carrier.unwrap().0;
    assert_eq!(bad[carrier_at..carrier_at + 4], carrier.to_le_bytes(), "the carrier's place");
    bad[carrier_at..carrier_at + 4].copy_from_slice(&worker.to_le_bytes());
    assert!(Pocket::load(&bad).is_err());
}

#[test]
fn the_factory_waits_for_the_dex_like_any_job() {
    let c = open();
    let p = chain(&c);
    let saved = p.save();
    // the app starts an hour later; the engine's data is still loading at its first tick
    let mut q = Pocket::load(&saved).unwrap();
    q.resume(T0 + (7 * MIN + HOUR) as i64, 0);
    let loading = duo_pocket::Context { dex: &Loading, ..c };
    q.settle(&loading);
    assert_eq!(q.island().unwrap().machines(), p.island().unwrap().machines(), "nothing run yet");
    assert_eq!(q.island().unwrap().routes(), p.island().unwrap().routes());
    let mill = p.island().unwrap().machines()[0].id;
    let w = p.island().unwrap().machines()[0].worker.unwrap();
    assert_eq!(q.work_machine(mill, w, &loading), Err(PocketError::NotReady));
    // loaded: the hour is run as if it had been loaded all along
    q.settle(&c);
    let mut r = Pocket::load(&saved).unwrap();
    r.resume(T0 + (7 * MIN + HOUR) as i64, 0);
    r.settle(&c);
    assert_eq!(q.save(), r.save());
}
