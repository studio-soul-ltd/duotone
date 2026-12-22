//! Nodes (docs/POCKET_DIMENSION.md "Plan: piece 4c-3, nodes, game items and while away", 4c-3a):
//! machines the land places, hidden under covered tiles, found when cleared, worked only by a
//! Pokémon, locked till their badges. These use the clay pit: the ore stone is seen from afar
//! and found when reached (tests/ore.rs).

mod common;

use std::sync::LazyLock;

use common::*;
use duo_pocket::catalog::{CLAY, CLAY_PIT, Catalog, Thing, Want};
use duo_pocket::factory::End;
use duo_pocket::{Context, LandPlan, LandShape, Obstacle, Pocket, PocketError, Tile, Type};

/// The stand-in land with a clay pit under a few covered tiles (20 in 1000), and one by hand
/// under the first tree next to the meadow (so a new island can reach it: D3).
static PITS: LazyLock<LandPlan> = LazyLock::new(|| {
    let stand_in = LandPlan::stand_in();
    let first = reachable(&stand_in)
        .into_iter()
        .find(|&t| stand_in.fresh_land().obstacle_at(t) == Some(Obstacle::Tree));
    let node_edits = std::collections::BTreeMap::from([(first.unwrap(), Some(CLAY_PIT))]);
    LandPlan::new(LandShape { nodes: vec![(CLAY_PIT, 20)], node_edits, ..stand_in.shape() }).unwrap()
});

fn with_badges(badges: u8) -> Context<'static> {
    Context { plan: &PITS, ..ctx(100, 252, badges) }
}

/// The stand-in catalog with the clay pit locked till badge 1: the game's pit needs none
/// (Playwright, 2026-12-17), but the badge lock on nodes is still a rule (the ore stone's).
static LOCKED_PIT: LazyLock<Catalog> = LazyLock::new(|| {
    let mut c = Catalog::stand_in();
    let pit = c.machines.iter_mut().find(|m| m.kind == CLAY_PIT).expect("the stand-in's clay pit");
    pit.badges = 1;
    c
});

fn locked_pit(badges: u8) -> Context<'static> {
    Context { catalog: &LOCKED_PIT, ..with_badges(badges) }
}

fn fighter(level: u8) -> duo_pocket::MonBytes {
    mon(66, [Type::FIGHTING, Type::FIGHTING], level)
}

fn rocky(level: u8) -> duo_pocket::MonBytes {
    mon(74, [Type::ROCK, Type::GROUND], level)
}

/// The first tree next to the meadow with a clay pit under it.
fn tree() -> Tile {
    reachable(&PITS)
        .into_iter()
        .find(|&t| {
            PITS.fresh_land().obstacle_at(t) == Some(Obstacle::Tree) && PITS.fresh_land().node_at(t).is_some()
        })
        .unwrap()
}

/// An island whose first tree has been cleared by a grass type (the pit found), and its node.
fn found(c: &Context) -> (Pocket, u16) {
    let mut p = island();
    let g = p.admit(grass(10), c).unwrap();
    assert_eq!(PITS.fresh_land().node_at(tree()), Some(CLAY_PIT));
    assert!(PITS.fresh_land().node_at(PITS.start()[0].at).is_none(), "never on open ground");
    p.clear(g, tree(), c).unwrap();
    assert!(p.island().unwrap().machines().is_empty(), "hidden till the tile is cleared");
    live(&mut p, 0, 10 * MIN, c);
    let island = p.island().unwrap();
    assert!(island.cleared().is_clear(&PITS.fresh_land(), tree()));
    let node = island.machines().iter().find(|m| m.tile == tree()).expect("the pit, found");
    assert_eq!(node.kind, CLAY_PIT);
    let id = node.id;
    (p, id)
}

#[test]
fn a_node_is_found_when_its_tile_is_cleared_and_runs_only_while_worked() {
    let c = with_badges(1);
    let (mut p, pit) = found(&c);
    // alone, it gives nothing
    live(&mut p, 10 * MIN, HOUR, &c);
    assert!(p.island().unwrap().placed_machine(pit).unwrap().output.is_empty());
    // worked by a ground type: clay in its box
    let r = p.admit(rocky(10), &c).unwrap();
    p.work_machine(pit, r, &c).unwrap();
    live(&mut p, 70 * MIN, HOUR, &c);
    let ore = p.island().unwrap().placed_machine(pit).unwrap().output.get(&Thing::Material(CLAY)).copied();
    assert!(ore.is_some_and(|n| n > 0), "{ore:?}");
}

#[test]
fn a_node_found_before_its_badge_waits() {
    let c = locked_pit(0);
    let (mut p, pit) = found(&c);
    let r = p.admit(rocky(10), &c).unwrap();
    assert_eq!(p.work_machine(pit, r, &c), Err(PocketError::Locked));
    // won the badge since: it can be worked
    let later = locked_pit(1);
    p.work_machine(pit, r, &later).unwrap();
    live(&mut p, 10 * MIN, HOUR, &later);
    assert!(!p.island().unwrap().placed_machine(pit).unwrap().output.is_empty());
}

#[test]
fn a_node_cant_be_built_moved_or_picked_up_but_its_output_is_carried() {
    let c = with_badges(1);
    let (mut p, pit) = found(&c);
    let open_ground = PITS.start()[0].at;
    assert_eq!(p.place_machine(CLAY_PIT, open_ground, 0, &c), Err(PocketError::NotPlaceable));
    assert_eq!(p.move_machine(pit, open_ground, 0, &c), Err(PocketError::NotPlaceable));
    assert_eq!(p.remove_machine(pit, &c), Err(PocketError::NotPlaceable));
    let (r, carrier) = (p.admit(rocky(10), &c).unwrap(), p.admit(fighter(10), &c).unwrap());
    p.work_machine(pit, r, &c).unwrap();
    p.add_route(End::Machine(pit), End::HOUSE, Want::material(CLAY), carrier, &c).unwrap();
    live(&mut p, 10 * MIN, 2 * HOUR, &c);
    assert!(held(&p, CLAY) > 0, "clay carried home");
    // the file keeps it as it is
    let bytes = p.save();
    assert_eq!(Pocket::load(&bytes).unwrap().save(), bytes);
}

#[test]
fn a_node_placed_by_hand_overrides_the_scatter() {
    use std::collections::BTreeMap;
    let t = tree();
    let none = LandPlan::new(LandShape { node_edits: BTreeMap::from([(t, None)]), ..PITS.shape() }).unwrap();
    assert_eq!(none.fresh_land().node_at(t), None, "taken out by hand");
    let bare = LandPlan::new(LandShape {
        node_edits: BTreeMap::from([(t, Some(CLAY_PIT))]),
        ..LandPlan::stand_in().shape()
    })
    .unwrap();
    assert_eq!(bare.fresh_land().node_at(t), Some(CLAY_PIT), "put in by hand");
    let open = bare.start()[0].at;
    let on_open =
        LandPlan::new(LandShape { node_edits: BTreeMap::from([(open, Some(CLAY_PIT))]), ..bare.shape() })
            .unwrap();
    assert_eq!(on_open.fresh_land().node_at(open), None, "never on open ground");
    let off = LandShape { node_edits: BTreeMap::from([((999, 0), Some(CLAY_PIT))]), ..bare.shape() };
    assert!(LandPlan::new(off).is_err(), "never off the land");
}

#[test]
fn a_land_hiding_more_nodes_than_an_island_holds_is_refused() {
    use duo_pocket::factory::NODES_MAX;
    use duo_pocket::land::PlanError;
    let count = PITS.fresh_land().node_count();
    assert!(count > 0 && count <= NODES_MAX, "{count}");
    let every = LandShape { nodes: vec![(CLAY_PIT, 1000)], ..LandPlan::stand_in().shape() };
    match LandPlan::new(every) {
        Err(PlanError::Nodes(n)) => assert!(n > NODES_MAX, "{n}"),
        other => panic!("a pit under every covered tile: {other:?}"),
    }
}

#[test]
fn a_node_worked_by_a_pokemon_that_doesnt_fit_runs_slowly_and_earns_by_its_time() {
    let c = with_badges(1);
    let (mut p, pit) = found(&c);
    let e = p.admit(mon(522, [Type::ELECTRIC, Type::ELECTRIC], 10), &c).unwrap();
    let before = facts(&p.store().member(e).unwrap().mon).exp;
    p.work_machine(pit, e, &c).unwrap();
    // D6: at its rate_worked (as alone at a machine): a batch in the catalog's 40 s
    live(&mut p, 10 * MIN, 39, &c);
    assert!(p.island().unwrap().placed_machine(pit).unwrap().output.is_empty(), "not at 39 s");
    live(&mut p, 10 * MIN + 39, 1, &c);
    assert_eq!(p.island().unwrap().placed_machine(pit).unwrap().output.get(&Thing::Material(CLAY)), Some(&2));
    // five batches: 200 s worked, one job's pay (F2), 20 s built up towards the next
    live(&mut p, 10 * MIN + 40, 160, &c);
    let m = p.store().member(e).unwrap();
    assert_eq!((m.worked, m.happiness), (20, 1));
    assert!(facts(&m.mon).exp > before);
}
