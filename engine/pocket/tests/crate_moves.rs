//! 4c-3b branch 2 (docs/POCKET_DIMENSION.md "Plan: 4c-3b branch 2"): the Crate Terminal's moves
//! (duo_pocket's crate_moves): things taken out (an item for the game's Bag, a material into the
//! player's Materials), what the Bag didn't take given back, things put in; nothing is ever
//! doubled or lost, whatever the Crates do in between.

mod common;

use common::*;
use duo_pocket::catalog::{PLANKS, POKE_BALL, POTION, STONE, Thing};
use duo_pocket::crates::MATERIALS_MAX;
use duo_pocket::{Holder, Pocket, PocketError};

const BALL: Thing = Thing::Item(POKE_BALL);
const POT: Thing = Thing::Item(POTION);

fn in_crates(p: &Pocket, thing: Thing) -> u32 {
    p.island().unwrap().crates().count(thing)
}

/// How many more of `thing` the Crates have room for (the Crate Terminal's Put in reads this
/// through the factory's `rooms` / `room_new`).
fn room(p: &Pocket, thing: Thing, c: &duo_pocket::Context) -> u16 {
    let island = p.island().unwrap();
    island.crates().room(thing, &island.crate_space(c.catalog))
}

#[test]
fn an_item_taken_out_for_the_bag_and_the_rest_given_back() {
    let c = open();
    let mut p = island();
    p.put_in(BALL, 10, &c).unwrap();
    assert_eq!(p.take_from_crates(BALL, 4, &c), Ok(4));
    assert_eq!(in_crates(&p, BALL), 6, "4 held by the move, in neither place");
    // the Bag took 1 of the 4: 3 come back
    assert_eq!(p.return_to_crates(BALL, 3, &c), Ok(()));
    assert_eq!(in_crates(&p, BALL), 9);
    // more than they hold: what there is
    assert_eq!(p.take_from_crates(BALL, 50, &c), Ok(9));
    assert_eq!(p.take_from_crates(BALL, 1, &c), Err(PocketError::NotEnough), "none left");
}

#[test]
fn what_comes_back_goes_where_it_was_first() {
    let c = open();
    let mut p = island();
    p.put_in(BALL, 5, &c).unwrap();
    assert_eq!(p.take_from_crates(BALL, 2, &c), Ok(2));
    p.return_to_crates(BALL, 2, &c).unwrap();
    let held = p.island().unwrap().crates().by_holder();
    assert_eq!(held[&Holder::House].get(&BALL), Some(&5), "back beside the others");
}

#[test]
fn given_back_past_the_room_when_the_crates_filled_meanwhile() {
    // the race: the Bag takes none, and meanwhile the Crates' every kind filled up (the house's
    // ten: Potions and nine materials, the island's runner or a route, here put in by hand)
    let c = open();
    let mut p = island();
    p.put_in(POT, 99, &c).unwrap();
    assert_eq!(p.take_from_crates(POT, 99, &c), Ok(99));
    for m in 0..10u16 {
        if c.catalog.knows(duo_pocket::catalog::Want::material(m)) {
            p.add_material(m, 99);
            let _ = p.put_in(Thing::Material(m), 99, &c);
        }
    }
    assert_eq!(room(&p, POT, &c), 0, "full");
    p.return_to_crates(POT, 99, &c).unwrap();
    assert_eq!(in_crates(&p, POT), 99, "nothing lost: past the house's room");
}

#[test]
fn an_item_put_in_always_all_goes_in() {
    // the game has let it go already: it can't go back to the Bag
    let c = open();
    let mut p = island();
    for m in 0..10u16 {
        p.add_material(m, 99);
        let _ = p.put_in(Thing::Material(m), 99, &c);
    }
    let room = room(&p, BALL, &c);
    assert_eq!(p.put_in(BALL, room + 5, &c), Ok(0));
    assert_eq!(in_crates(&p, BALL), u32::from(room) + 5);
}

#[test]
fn a_material_taken_out_goes_to_the_materials_up_to_999() {
    let c = open();
    let mut p = island();
    stock(&mut p, PLANKS, 20, &c);
    assert_eq!(p.take_from_crates(Thing::Material(PLANKS), 8, &c), Ok(8));
    assert_eq!(p.materials().count(PLANKS), 8);
    assert_eq!(in_crates(&p, Thing::Material(PLANKS)), 12);
    // the Materials nearly full: only what fits, the rest stays in the Crates
    p.add_material(PLANKS, MATERIALS_MAX - 8 - 5);
    assert_eq!(p.take_from_crates(Thing::Material(PLANKS), 12, &c), Ok(5));
    assert_eq!(p.materials().count(PLANKS), MATERIALS_MAX);
    assert_eq!(in_crates(&p, Thing::Material(PLANKS)), 7);
    assert_eq!(p.take_from_crates(Thing::Material(PLANKS), 1, &c), Err(PocketError::NoRoom));
    assert_eq!(in_crates(&p, Thing::Material(PLANKS)), 7, "nothing changed");
}

#[test]
fn a_material_put_in_comes_from_the_materials_and_the_rest_stays_there() {
    let c = open();
    let mut p = island();
    p.add_material(STONE, 150);
    assert_eq!(p.put_in(Thing::Material(STONE), 200, &c), Err(PocketError::NotEnough));
    // one holder (the house): one stack of 99 a kind
    assert_eq!(p.put_in(Thing::Material(STONE), 150, &c), Ok(51), "51 didn't fit");
    assert_eq!(p.materials().count(STONE), 51, "and stay in the Materials");
}

#[test]
fn materials_never_leave_for_the_game() {
    let c = open();
    let mut p = island();
    assert_eq!(p.return_to_crates(Thing::Material(PLANKS), 1, &c), Err(PocketError::NoSuchThing));
    assert_eq!(p.return_to_crates(BALL, 0, &c), Err(PocketError::NothingGiven));
    assert_eq!(p.take_from_crates(Thing::Item(0x8001), 1, &c), Err(PocketError::NoSuchThing));
    assert_eq!(p.take_from_crates(BALL, 0, &c), Err(PocketError::NothingGiven));
}

#[test]
fn put_in_then_take_out_gives_back_the_same_count() {
    let c = open();
    let mut p = island();
    p.put_in(POT, 7, &c).unwrap();
    assert_eq!(p.take_from_crates(POT, 7, &c), Ok(7));
    assert_eq!(in_crates(&p, POT), 0);
    assert!(p.island().unwrap().crates().is_empty(), "nothing left behind");
}

#[test]
fn the_moves_need_the_island() {
    let c = open();
    let mut p = Pocket::new();
    p.add_material(PLANKS, 3);
    assert_eq!(p.take_from_crates(BALL, 1, &c), Err(PocketError::IslandClosed));
    assert_eq!(p.return_to_crates(BALL, 1, &c), Err(PocketError::IslandClosed));
    assert_eq!(p.put_in(Thing::Material(PLANKS), 3, &c), Err(PocketError::IslandClosed));
    assert_eq!(p.materials().count(PLANKS), 3, "nothing changed");
}
