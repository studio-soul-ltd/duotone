//! 4c-3b branch 1 (docs/POCKET_DIMENSION.md "Plan: 4c-3b branch 1"): the linked Crates, routes
//! to and from any crate, building paid from the Crates first, the plants that ripen alone and
//! the free Pokémon that pick them, the Grow helpers, the Ball Workshop's "any Apricorn", and
//! that the file and time away keep it all.

mod common;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use common::*;
use duo_pocket::catalog::{
    APRICORN, APRICORN_TREES, APRICORNS, BALL_WORKSHOP, IRON_ORE, PLANKS, POKE_BALL, Thing, WOOD,
    WOODEN_CRATE, Want,
};
use duo_pocket::factory::{End, Leg};
use duo_pocket::{Context, Holder, LandPlan, LandShape, Limits, MemberId, Pocket, PocketError, Site, Tile};

/// A red Apricorn tree just outside the stand-in's start (x 26: seen from afar, found at once).
const TREE: Tile = (26, 17);
/// Home (12, 16) to the tree: 14 + 1 tiles, 30 s a way at a walk.
const LEG: u64 = 30;
const RIPE: u64 = 15 * MIN;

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

const RED: Thing = Thing::Material(APRICORNS[0]);

fn tree_id(p: &Pocket) -> u16 {
    p.island().unwrap().machines().iter().find(|m| m.tile == TREE).expect("the tree, found").id
}

fn ripe(p: &Pocket) -> u16 {
    let i = p.island().unwrap();
    i.placed_machine(tree_id(p)).unwrap().output.get(&RED).copied().unwrap_or(0)
}

fn happiness(p: &Pocket, id: MemberId) -> u8 {
    p.store().member(id).unwrap().happiness
}

#[test]
fn a_tree_ripens_alone_and_a_free_pokemon_picks_it_into_the_crates() {
    let c = on_plants();
    let mut p = island();
    let picker = p.admit(fire(10), &c).unwrap(); // (no fitting type: a 6 s pick)
    live(&mut p, 0, RIPE - 1, &c);
    assert_eq!(ripe(&p), 0, "not ripe yet");
    assert!(p.island().unwrap().picks().is_empty());
    let tree = tree_id(&p);
    assert_eq!(p.work_machine(tree, picker, &c), Err(PocketError::NoJob), "nobody works a plant");
    assert_eq!(
        p.add_route(End::Machine(tree), End::HOUSE, Want::One(RED), picker, &c),
        Err(PocketError::BadRoute),
        "a plant runs no batches: its fruit is picked, never carried off by a route"
    );
    let before = happiness(&p, picker);
    live(&mut p, RIPE - 1, 1, &c);
    let picks = p.island().unwrap().picks().to_vec();
    assert_eq!(picks.len(), 1, "ripe: picked at once");
    assert_eq!((picks[0].picker, picks[0].thing, picks[0].to), (picker, RED, Holder::House));
    // the pick (6 s), then one leg to the house: the fruit goes in on arrival
    live(&mut p, RIPE, 6 + LEG - 1, &c);
    assert_eq!(p.island().unwrap().crates().count(RED), 0, "still on its way");
    assert_eq!(p.island().unwrap().picks()[0].leg, Leg::Going);
    live(&mut p, RIPE + 6 + LEG - 1, 1, &c);
    assert_eq!(p.island().unwrap().crates().count(RED), 1, "into the Crates at the house");
    assert_eq!(p.island().unwrap().picks()[0].leg, Leg::Returning, "walking back");
    live(&mut p, RIPE + 6 + LEG, LEG, &c);
    assert!(p.island().unwrap().picks().is_empty(), "back at the tree: free again");
    let r = p.take_report();
    let done = r.jobs.iter().find(|j| j.site == Site::Pick(tree)).expect("reported");
    assert_eq!((done.worker, done.pays, done.exp), (picker, 0, 0), "no EXP for picking (6d)");
    // happiness by the clock's 3-minute marks while it picked (900 s to 966 s: none passed; a
    // later test sees one pass)
    assert_eq!(happiness(&p, picker), before);
}

#[test]
fn a_fitting_picker_goes_first_and_a_worker_isnt_free() {
    let c = on_plants();
    let mut p = island();
    let fire = p.admit(fire(10), &c).unwrap();
    let grass = p.admit(grass(10), &c).unwrap();
    live(&mut p, 0, RIPE, &c);
    assert_eq!(p.island().unwrap().picks()[0].picker, grass, "Grass picks a tree best");
    // the grass type takes a job: its pick is dropped, the fruit back on the tree, the next free
    // one picks it
    let tile = reachable(&PLANTS)[0];
    p.clear(grass, tile, &c).unwrap();
    live(&mut p, RIPE, 1, &c);
    let picks = p.island().unwrap().picks().to_vec();
    assert_eq!(picks.len(), 1);
    assert_eq!(picks[0].picker, fire, "the fire type took over");
    assert_eq!(ripe(&p), 0, "the same fruit");
}

#[test]
fn a_fitting_picker_is_quicker() {
    let c = on_plants();
    let mut p = island();
    p.admit(grass(10), &c).unwrap();
    // a fitting type picks in half the time: 3 s, then the walk home
    live(&mut p, 0, RIPE + 3 + LEG - 1, &c);
    assert_eq!(p.island().unwrap().crates().count(RED), 0);
    live(&mut p, RIPE + 3 + LEG - 1, 1, &c);
    assert_eq!(p.island().unwrap().crates().count(RED), 1);
}

#[test]
fn grow_helpers_speed_ripening_up_to_double() {
    let c = on_plants();
    let mut p = island();
    // nobody else free to pick: one helper with Harvest, the other working
    let helper = p.admit(with_ability(fire(10), duo_pocket::catalog::ABILITY_HARVEST), &c).unwrap();
    // one helper: 4 + 1 quarters a second, 900 × 4 / 5 = 720 s
    live(&mut p, 0, 719, &c);
    assert!(p.island().unwrap().picks().is_empty() && ripe(&p) == 0);
    live(&mut p, 719, 1, &c);
    assert_eq!(p.island().unwrap().picks().len(), 1, "ripe at 12 minutes");
    assert_eq!(p.island().unwrap().picks()[0].picker, helper);
}

#[test]
fn routes_end_and_start_at_any_crate_and_building_pays_the_crates_first() {
    let c = on_plants();
    let mut p = island();
    p.add_material(PLANKS, 8 + 8);
    let a = p.place_machine(WOODEN_CRATE, (20, 20), 0, &c).unwrap();
    assert_eq!(p.materials().count(PLANKS), 8, "the crate paid from the Materials (the Crates were empty)");
    assert_eq!(p.put_in(Thing::Material(PLANKS), 8, &c), Ok(0));
    assert_eq!(p.materials().count(PLANKS), 0);
    // the Ball Workshop pays from the Crates
    let shop = p.place_machine(BALL_WORKSHOP, (16, 20), 0, &c).unwrap();
    assert_eq!(p.island().unwrap().crates().count(Thing::Material(PLANKS)), 0, "paid from the Crates");
    assert_eq!(p.work_machine(a, MemberId(1), &c), Err(PocketError::NoSuchMember));
    let x = p.admit(fire(10), &c).unwrap();
    assert_eq!(p.work_machine(a, x, &c), Err(PocketError::NoJob), "nobody works a crate");
    // routes: Crates at a crate to the workshop, any Apricorn; the Crates at both ends refused
    assert_eq!(
        p.add_route(End::Crates(Holder::Crate(a)), End::HOUSE, Want::Group(APRICORN), x, &c),
        Err(PocketError::BadRoute)
    );
    assert_eq!(
        p.add_route(End::Machine(a), End::Machine(shop), Want::Group(APRICORN), x, &c),
        Err(PocketError::BadRoute),
        "a crate is a Crates end"
    );
    assert_eq!(
        p.add_route(End::Crates(Holder::Crate(shop)), End::HOUSE, Want::item(POKE_BALL), x, &c),
        Err(PocketError::BadRoute),
        "the workshop isn't a crate"
    );
    p.add_route(End::Crates(Holder::Crate(a)), End::Machine(shop), Want::Group(APRICORN), x, &c).unwrap();
    let y = p.admit(fire(10), &c).unwrap();
    p.add_route(End::Crates(Holder::Crate(a)), End::Machine(shop), Want::material(IRON_ORE), y, &c).unwrap();
    let z = p.admit(fire(10), &c).unwrap();
    p.add_route(End::Machine(shop), End::Crates(Holder::Crate(a)), Want::item(POKE_BALL), z, &c).unwrap();
    // pink and blue Apricorns and iron ore in the house's Crates: the crate's routes take them
    for (m, n) in [(APRICORNS[6], 2), (APRICORNS[1], 1), (IRON_ORE, 3)] {
        stock(&mut p, m, n, &c);
    }
    live(&mut p, 0, 30 * MIN, &c);
    let crates = p.island().unwrap().crates();
    assert_eq!(crates.count(Thing::Item(POKE_BALL)), 3, "three Poké Balls, from any Apricorn");
    assert_eq!(crates.count_want(Want::Group(APRICORN), &CATALOG), 0);
}

#[test]
fn a_crate_picked_up_moves_its_things_to_the_others_or_stays() {
    let c = on_plants();
    let mut p = island();
    p.add_material(PLANKS, 8);
    let a = p.place_machine(WOODEN_CRATE, (20, 20), 0, &c).unwrap();
    // eleven kinds: ten fill the house, the eleventh goes into the crate
    for k in 0..11u16 {
        let m =
            if k < 7 { APRICORNS[usize::from(k)] } else { [WOOD, IRON_ORE, PLANKS, 0][usize::from(k - 7)] };
        stock(&mut p, m, 5, &c);
    }
    let held = p.island().unwrap().crates().by_holder();
    assert_eq!(held[&Holder::House].len(), 10);
    assert_eq!(held[&Holder::Crate(a)].len(), 1);
    assert_eq!(p.remove_machine(a, &c), Err(PocketError::NoRoom), "the house has no kind free");
    p.add_material(PLANKS, 8);
    let b = p.place_machine(WOODEN_CRATE, (22, 20), 0, &c).unwrap();
    assert_eq!(p.remove_machine(a, &c), Ok(()));
    let held = p.island().unwrap().crates().by_holder();
    assert_eq!(held[&Holder::Crate(b)].len(), 1, "moved into the other crate");
    assert!(!held.contains_key(&Holder::Crate(a)));
    // (the second crate paid the Crates' 5 planks first, then 3 of the Materials' 8)
    assert_eq!(p.materials().count(PLANKS), 5);
    assert_eq!(p.island().unwrap().crates().count(Thing::Material(PLANKS)), 4, "half the crate's cost back");
}

/// An island with a tree, a crate, a workshop on its routes and a picker, run a while.
fn busy(c: &Context) -> Pocket {
    let mut p = island();
    p.add_material(PLANKS, 16);
    let a = p.place_machine(WOODEN_CRATE, (20, 20), 0, c).unwrap();
    let shop = p.place_machine(BALL_WORKSHOP, (16, 20), 0, c).unwrap();
    let (x, y) = (p.admit(fire(10), c).unwrap(), p.admit(fire(10), c).unwrap());
    p.add_route(End::Crates(Holder::Crate(a)), End::Machine(shop), Want::Group(APRICORN), x, c).unwrap();
    p.add_route(End::HOUSE, End::Machine(shop), Want::material(IRON_ORE), y, c).unwrap();
    p.admit(grass(10), c).unwrap();
    stock(&mut p, IRON_ORE, 20, c);
    live(&mut p, 0, RIPE + 20, c);
    p
}

#[test]
fn the_file_keeps_the_crates_and_picks_and_time_away_runs_them_the_same() {
    let c = on_plants();
    let p = busy(&c);
    assert!(!p.island().unwrap().picks().is_empty(), "a pick under way");
    let bytes = p.save();
    let back = Pocket::load(&bytes).unwrap();
    assert_eq!(back.save(), bytes, "written back byte for byte");
    let (b, i) = (back.island().unwrap(), p.island().unwrap());
    assert_eq!(
        (b.crates(), b.picks(), b.machines(), b.routes()),
        (i.crates(), i.picks(), i.machines(), i.routes())
    );
    assert_eq!(back.materials(), p.materials());
    let mut a = Pocket::load(&bytes).unwrap();
    let mut away = Pocket::load(&bytes).unwrap();
    let start = RIPE + 20;
    live(&mut a, start, 3 * HOUR, &c);
    away.resume(T0 + (start + 3 * HOUR) as i64, 0);
    away.settle(&c);
    assert_eq!(a.save(), away.save());
    assert!(a.island().unwrap().crates().count(Thing::Item(POKE_BALL)) == 0, "nobody carries the balls home");
    let shop = a.island().unwrap().machines().iter().find(|m| m.kind == BALL_WORKSHOP).unwrap();
    assert!(
        shop.output.get(&Thing::Item(POKE_BALL)).is_some_and(|&n| n > 0),
        "Poké Balls made of red Apricorns"
    );
}

/// Runs `p` from `from` to `to` (island seconds), a second at a time: a test that watches a
/// carrier's or a picker's leg.
fn step(p: &mut Pocket, from: u64, to: u64, c: &Context) {
    for now in from + 1..=to {
        p.tick(T0 + now as i64, now);
        p.settle(c);
    }
}

#[test]
fn a_picker_taken_out_loses_its_pick_and_the_file_still_loads() {
    // (review of 4c-3b branch 1, finding 1: the file used to refuse a pick naming a Pokémon gone)
    let c = on_plants();
    let mut p = island();
    let picker = p.admit(fire(10), &c).unwrap();
    live(&mut p, 0, RIPE + 10, &c);
    assert_eq!(p.island().unwrap().picks()[0].leg, Leg::Going, "on its way with the fruit");
    assert_eq!(ripe(&p), 0);
    p.take_out(picker, &c).unwrap();
    assert!(p.island().unwrap().picks().is_empty(), "its pick ended with it");
    assert_eq!(ripe(&p), 1, "the fruit back on the tree");
    let bytes = p.save();
    let back = Pocket::load(&bytes).expect("the file loads");
    assert_eq!(back.save(), bytes);
    // a picker walking back has put its fruit in: given a job then, nothing goes back on the tree
    let other = p.admit(fire(10), &c).unwrap();
    step(&mut p, RIPE + 10, RIPE + 10 + 6 + LEG + 1, &c);
    assert_eq!(p.island().unwrap().picks()[0].leg, Leg::Returning);
    p.clear(other, reachable(&PLANTS)[0], &c).unwrap();
    assert!(p.island().unwrap().picks().is_empty());
    assert_eq!((ripe(&p), p.island().unwrap().crates().count(RED)), (0, 1), "the fruit in, once");
}

#[test]
fn a_crate_picked_up_turns_its_picks_to_the_house_and_the_file_still_loads() {
    let c = on_plants();
    let mut p = island();
    p.add_material(PLANKS, 8);
    // two tiles from the tree: nearer than the house's door
    let a = p.place_machine(WOODEN_CRATE, (24, 17), 0, &c).unwrap();
    p.admit(fire(10), &c).unwrap();
    live(&mut p, 0, RIPE + 7, &c);
    let pick = p.island().unwrap().picks()[0];
    assert_eq!((pick.to, pick.leg), (Holder::Crate(a), Leg::Going));
    p.remove_machine(a, &c).unwrap();
    assert_eq!(p.island().unwrap().picks()[0].to, Holder::House, "carried to the house instead");
    let bytes = p.save();
    let mut back = Pocket::load(&bytes).expect("the file loads");
    assert_eq!(back.save(), bytes);
    step(&mut back, RIPE + 7, RIPE + 7 + LEG, &c);
    assert_eq!(back.island().unwrap().crates().count(RED), 1, "the fruit in the Crates");
}

#[test]
fn a_route_load_given_back_never_goes_into_the_crate_being_picked_up() {
    // (review of 4c-3b branch 1, finding 2: a stopped route's load once went into the crate
    // being picked up, and the file then refused its holder)
    let c = on_plants();
    let mut p = island();
    p.add_material(PLANKS, 8);
    p.add_material(WOOD, 10);
    let a = p.place_machine(WOODEN_CRATE, (20, 24), 0, &c).unwrap();
    let mill = p.place_machine(duo_pocket::catalog::SAWMILL, (20, 20), 0, &c).unwrap();
    // the house's ten kinds full, two Wood in the crate
    for m in APRICORNS.into_iter().chain([IRON_ORE, PLANKS, duo_pocket::catalog::STONE]) {
        stock(&mut p, m, 1, &c);
    }
    stock(&mut p, WOOD, 2, &c);
    assert_eq!(p.island().unwrap().crates().by_holder()[&Holder::Crate(a)].len(), 1);
    let x = p.admit(fire(10), &c).unwrap();
    p.add_route(End::Crates(Holder::Crate(a)), End::Machine(mill), Want::material(WOOD), x, &c).unwrap();
    step(&mut p, 0, 1, &c);
    let r = &p.island().unwrap().routes()[0];
    assert_eq!((r.hand, r.leg), (2, Leg::Going), "both Wood in hand: the crate is empty");
    p.remove_machine(a, &c).unwrap();
    let held = p.island().unwrap().crates().by_holder();
    assert!(!held.contains_key(&Holder::Crate(a)), "nothing went into the crate picked up");
    assert_eq!(held[&Holder::House][&Thing::Material(WOOD)], 2, "at the house, past its room");
    assert!(p.island().unwrap().routes().is_empty());
    let bytes = p.save();
    assert_eq!(Pocket::load(&bytes).expect("the file loads").save(), bytes);
}

#[test]
fn a_route_to_the_crates_waits_while_they_are_full_and_goes_on_with_room() {
    use duo_pocket::catalog::{CLAY, SAWMILL, STONE};
    let c = on_plants();
    let mut p = island();
    p.add_material(WOOD, 10);
    let mill = p.place_machine(SAWMILL, (20, 20), 0, &c).unwrap();
    // nine kinds at the house and two Wood: full
    for m in APRICORNS.into_iter().chain([STONE, CLAY]) {
        stock(&mut p, m, 1, &c);
    }
    stock(&mut p, WOOD, 2, &c);
    let (x, y) = (p.admit(fire(10), &c).unwrap(), p.admit(fire(10), &c).unwrap());
    let bring = p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), x, &c).unwrap();
    p.add_route(End::Machine(mill), End::HOUSE, Want::material(PLANKS), y, &c).unwrap();
    // the Wood carried off (a kind free again), then that route taken away
    step(&mut p, 0, 30, &c);
    p.remove_route(bring, &c).unwrap();
    // the plank made and taken while a kind is free; then the last kind filled behind its back
    step(&mut p, 30, 40, &c);
    assert_eq!(p.island().unwrap().routes()[0].hand, 1, "a plank in hand");
    stock(&mut p, IRON_ORE, 1, &c);
    step(&mut p, 40, 90, &c);
    let r = p.island().unwrap().routes()[0].clone();
    assert_eq!((r.hand, r.leg), (1, Leg::Going), "arrived, waiting with its plank");
    assert_eq!(p.island().unwrap().crates().count(Thing::Material(PLANKS)), 0);
    // a crate built: room, and the plank goes in
    p.add_material(PLANKS, 8);
    p.place_machine(WOODEN_CRATE, (24, 20), 0, &c).unwrap();
    step(&mut p, 90, 92, &c);
    assert_eq!(p.island().unwrap().crates().count(Thing::Material(PLANKS)), 1);
    assert_eq!(p.island().unwrap().routes()[0].leg, Leg::Returning);
}

#[test]
fn a_pick_waits_at_full_crates_and_goes_on_with_room() {
    use duo_pocket::catalog::{CLAY, STONE};
    let c = on_plants();
    let mut p = island();
    p.add_material(PLANKS, 8);
    // nine kinds at the house: one free when the pick begins
    for m in APRICORNS[1..].iter().copied().chain([STONE, CLAY, IRON_ORE]) {
        stock(&mut p, m, 1, &c);
    }
    p.admit(fire(10), &c).unwrap();
    live(&mut p, 0, RIPE + 10, &c);
    assert_eq!(p.island().unwrap().picks()[0].leg, Leg::Going);
    stock(&mut p, WOOD, 1, &c); // (the last kind, filled while it walks)
    step(&mut p, RIPE + 10, RIPE + 6 + LEG + 20, &c);
    let pick = p.island().unwrap().picks()[0];
    assert_eq!(pick.leg, Leg::Going, "arrived, waiting with its fruit");
    assert_eq!(p.island().unwrap().crates().count(RED), 0);
    p.place_machine(WOODEN_CRATE, (24, 20), 0, &c).unwrap();
    step(&mut p, RIPE + 6 + LEG + 20, RIPE + 6 + LEG + 22, &c);
    assert_eq!(p.island().unwrap().crates().count(RED), 1);
    assert_eq!(p.island().unwrap().picks()[0].leg, Leg::Returning);
}

#[test]
fn picking_cheers_its_picker_by_the_clock() {
    // (6d: +1 happiness for each 3-minute mark passed while it picks; the tree ripe since 900 s)
    let c = on_plants();
    let mut p = island();
    live(&mut p, 0, 1070, &c);
    let picker = p.admit(fire(10), &c).unwrap();
    let before = happiness(&p, picker);
    // picked 1070-1076, walking 1076-1106: the mark at 1080 passed
    step(&mut p, 1070, 1110, &c);
    assert_eq!(p.island().unwrap().picks()[0].leg, Leg::Returning);
    assert_eq!(happiness(&p, picker), before + 1);
}

#[test]
fn put_in_takes_only_what_the_catalog_knows() {
    let c = on_plants();
    let mut p = island();
    p.add_material(PLANKS, 3);
    assert_eq!(p.put_in(Thing::Material(PLANKS), 0, &c), Err(PocketError::NothingGiven));
    assert_eq!(p.put_in(Thing::Material(999), 1, &c), Err(PocketError::NoSuchThing), "no such material");
    assert_eq!(p.put_in(Thing::Item(0x8001), 1, &c), Err(PocketError::NoSuchThing), "past the packing");
    assert_eq!(p.put_in(Thing::Item(POKE_BALL), 2, &c), Ok(0));
    assert_eq!(p.put_in(Thing::Material(PLANKS), 3, &c), Ok(0));
    assert_eq!(p.materials().count(PLANKS), 0);
}

#[test]
fn a_craft_by_hand_goes_into_the_crates_or_waits_for_room() {
    use duo_pocket::catalog::{CLAY, STONE};
    let c = on_plants();
    let mut p = island();
    p.add_material(STONE, 4);
    // recipe 2: two Stone make an Antidote (item 18), into the Crates
    let made = p.craft_by_hand(2, &c).unwrap();
    assert_eq!(made, duo_pocket::Goods { what: Thing::Item(18), count: 1 });
    assert_eq!(p.island().unwrap().crates().count(Thing::Item(18)), 1);
    // the house's kinds full of others: a Poké Ball by hand (two Stone and an Iron Ore, held in
    // the Materials) is refused, nothing paid
    for m in APRICORNS.into_iter().chain([CLAY, WOOD]) {
        stock(&mut p, m, 1, &c);
    }
    assert_eq!(p.island().unwrap().crates().kinds_used(), 10);
    p.add_material(IRON_ORE, 1);
    assert_eq!(p.craft_by_hand(0, &c), Err(PocketError::NoRoom));
    assert_eq!((p.materials().count(STONE), p.materials().count(IRON_ORE)), (2, 1), "nothing paid");
}
