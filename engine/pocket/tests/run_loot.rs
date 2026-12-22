//! A dungeon run's loot paid into the store (Duotone's docs/DUNGEON_REVAMP.md Q7, "Built:
//! run-loot"; duo_pocket's run_loot): a material into the player's Materials, then the Crates;
//! an item into the Crates as far as they have room; what isn't taken stays the game's (owed).

mod common;

use common::*;
use duo_pocket::catalog::{PLANKS, POTION, Thing};
use duo_pocket::crates::MATERIALS_MAX;
use duo_pocket::{Pocket, PocketError, RunLootTaken};

const POT: Thing = Thing::Item(POTION);
const PLANK: Thing = Thing::Material(PLANKS);

fn in_crates(p: &Pocket, thing: Thing) -> u32 {
    p.island().unwrap().crates().count(thing)
}

#[test]
fn a_material_goes_into_the_materials_without_the_island() {
    let c = open();
    let mut p = Pocket::new();
    assert_eq!(p.receive_run_loot(PLANK, 5, &c), Ok(RunLootTaken { materials: 5, crates: 0 }));
    assert_eq!(p.materials().count(PLANKS), 5);
}

#[test]
fn what_the_materials_cant_hold_goes_into_the_crates() {
    let c = open();
    let mut p = island();
    p.add_material(PLANKS, MATERIALS_MAX - 2);
    let taken = p.receive_run_loot(PLANK, 10, &c).unwrap();
    assert_eq!(taken, RunLootTaken { materials: 2, crates: 8 });
    assert_eq!(p.materials().count(PLANKS), MATERIALS_MAX);
    assert_eq!(in_crates(&p, PLANK), 8);
}

#[test]
fn full_materials_and_no_island_take_nothing() {
    let c = open();
    let mut p = Pocket::new();
    p.add_material(PLANKS, MATERIALS_MAX);
    assert_eq!(p.receive_run_loot(PLANK, 3, &c), Ok(RunLootTaken::default()), "it stays owed");
}

#[test]
fn an_item_goes_into_the_crates_while_the_island_is_open() {
    let c = open();
    let mut closed = Pocket::new();
    assert_eq!(closed.receive_run_loot(POT, 3, &c), Ok(RunLootTaken::default()), "no island: no Crates");
    let mut p = island();
    let taken = p.receive_run_loot(POT, 3, &c).unwrap();
    assert_eq!(taken, RunLootTaken { materials: 0, crates: 3 });
    assert_eq!(taken.total(), 3);
    assert_eq!(in_crates(&p, POT), 3);
}

#[test]
fn an_item_never_goes_past_the_crates_room() {
    // the house's kinds all taken by materials: a Potion has nowhere to go and stays owed (the
    // Crate Terminal's put_in from the Bag goes past the room instead: the Bag has let it go,
    // while run loot still has its place in the game's record)
    let c = open();
    let mut p = island();
    for m in 0..10u16 {
        if c.catalog.knows(duo_pocket::catalog::Want::material(m)) {
            p.add_material(m, 99);
            let _ = p.put_in(Thing::Material(m), 99, &c);
        }
    }
    let room = {
        let i = p.island().unwrap();
        i.crates().room(POT, &i.crate_space(c.catalog))
    };
    assert_eq!(room, 0, "full");
    assert_eq!(p.receive_run_loot(POT, 4, &c), Ok(RunLootTaken::default()));
    assert_eq!(in_crates(&p, POT), 0);
}

#[test]
fn an_unknown_thing_or_nothing_is_refused() {
    let c = open();
    let mut p = island();
    assert_eq!(p.receive_run_loot(PLANK, 0, &c), Err(PocketError::NothingGiven));
    assert_eq!(p.receive_run_loot(Thing::Material(999), 1, &c), Err(PocketError::NoSuchThing));
}
