//! The ore piece (docs/POCKET_DIMENSION.md "Plan: the fit piece", F8, F10, F12, F14, F15): small
//! ore rocks cleared once for ore and a stone, ore stones seen from afar and found when reached,
//! their sizes, and the Mine built over a stone.

mod common;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use common::*;
use duo_pocket::catalog::{BRICKS, IRON_ORE, MINE, MOVE_ROCK_SMASH, ORE_VEIN, PLANKS, STONE, Thing, Want};
use duo_pocket::factory::{End, MachineId};
use duo_pocket::{Context, LandPlan, LandShape, Limits, NodeSize, Obstacle, Pocket, PocketError, Tile, Type};

/// The start's east edge is x 25 (the stand-in's start is 16 × 16 from 10,10): x 26 is the first
/// column outside it, reached from the start.
const STONE_TILE: Tile = (26, 17);
/// Small ore rocks placed by hand just outside the start (so a new island can clear them).
const ORE_ROCKS: [Tile; 3] = [(26, 11), (26, 12), (26, 13)];
/// The tiles round [`STONE_TILE`] (a Mine's 3 × 3, less the stone and its start-side column).
const ROUND: [Tile; 5] = [(26, 16), (26, 18), (27, 16), (27, 17), (27, 18)];

/// The stand-in land with a large ore stone at [`STONE_TILE`] (the tiles round it cleared by
/// hand) and three small ore rocks.
static LAND_ORE: LazyLock<LandPlan> = LazyLock::new(|| {
    let mut edits: BTreeMap<Tile, Option<Obstacle>> = ROUND.into_iter().map(|t| (t, None)).collect();
    edits.extend(ORE_ROCKS.map(|t| (t, Some(Obstacle::OreRock))));
    LandPlan::new(LandShape {
        edits,
        node_edits: BTreeMap::from([(STONE_TILE, Some(ORE_VEIN))]),
        size_edits: BTreeMap::from([(STONE_TILE, NodeSize::Large)]),
        ..LandPlan::stand_in().shape()
    })
    .unwrap()
});

fn on(land: &'static LandPlan, badges: u8) -> Context<'static> {
    Context {
        catalog: &CATALOG,
        dex: &DEX,
        limits: Limits { level_cap: 100, ev_ceiling: 252, badges, known: true },
        plan: land,
    }
}

fn rocky(level: u8) -> duo_pocket::MonBytes {
    mon(74, [Type::ROCK, Type::GROUND], level)
}

fn pouch(p: &Pocket, material: u16) -> u16 {
    held(p, material)
}

/// The stone's machine number (found at once: its west neighbour is the start).
fn stone(p: &Pocket) -> MachineId {
    p.island().unwrap().node_on(STONE_TILE, &CATALOG).expect("found: its tile is reached").id
}

fn output(p: &Pocket, id: MachineId) -> u16 {
    p.island()
        .unwrap()
        .placed_machine(id)
        .unwrap()
        .output
        .get(&Thing::Material(IRON_ORE))
        .copied()
        .unwrap_or(0)
}

/// An island on [`LAND_ORE`] with a rock type stored and the Mine's cost in the pouch.
fn with_mine_cost(c: &Context) -> (Pocket, duo_pocket::MemberId) {
    let mut p = island();
    let r = p.admit(rocky(10), c).unwrap();
    p.add_material(STONE, 20);
    p.add_material(PLANKS, 10);
    (p, r)
}

// ---- small ore rocks (F14) ----

#[test]
fn an_ore_rock_takes_45_seconds_and_leaves_two_or_three_ore_and_a_stone_rolled_by_its_tile() {
    let c = on(&LAND_ORE, 0);
    let rule = CATALOG.clearing(Obstacle::OreRock).expect("in the catalog");
    let t = ORE_ROCKS[0];
    assert_eq!(LAND_ORE.fresh_land().obstacle_at(t), Some(Obstacle::OreRock));
    let cleared_by = |p: &mut Pocket| {
        let r = p.admit(rocky(10), &c).unwrap();
        p.clear(r, t, &c).unwrap();
        // one star (it fits): 45 seconds, no badge needed
        live(p, 0, 44, &c);
        assert!(!p.island().unwrap().cleared().is_clear(&LAND_ORE.fresh_land(), t), "not at 44 s");
        live(p, 44, 1, &c);
        assert!(p.island().unwrap().cleared().is_clear(&LAND_ORE.fresh_land(), t));
        (pouch(p, IRON_ORE), pouch(p, STONE))
    };
    let (mut a, mut b) = (island(), island());
    let first = cleared_by(&mut a);
    assert_eq!(first, cleared_by(&mut b), "the same tile, the same drops");
    let expect = rule.drops_at(LAND_ORE.fresh_land().tile_roll(t));
    let ore = expect.iter().find(|d| d.0 == IRON_ORE).unwrap().1;
    assert_eq!(first, (ore, 1));
    assert!((2..=3).contains(&ore), "{ore}");
    // over the land's tiles both counts come up
    let (w, h) = LAND_ORE.size();
    let counts: std::collections::BTreeSet<u16> = (0..h)
        .flat_map(|z| (0..w).map(move |x| (x, z)))
        .map(|t| {
            rule.drops_at(LAND_ORE.fresh_land().tile_roll(t)).iter().find(|d| d.0 == IRON_ORE).unwrap().1
        })
        .collect();
    assert_eq!(counts, [2, 3].into());
    assert_eq!(rule.drop_range(), [(IRON_ORE, 2, 3), (STONE, 1, 1)]);
}

#[test]
fn an_ore_rock_by_a_pokemon_that_doesnt_fit_takes_twice_as_long() {
    // F1: no stars, half the speed of one star
    let c = on(&LAND_ORE, 0);
    let mut p = island();
    let e = p.admit(electric(10), &c).unwrap();
    let t = ORE_ROCKS[1];
    p.clear(e, t, &c).unwrap();
    live(&mut p, 0, 89, &c);
    assert!(!p.island().unwrap().cleared().is_clear(&LAND_ORE.fresh_land(), t), "not at 89 s");
    live(&mut p, 89, 1, &c);
    assert!(p.island().unwrap().cleared().is_clear(&LAND_ORE.fresh_land(), t));
    assert!(pouch(&p, IRON_ORE) >= 2);
}

#[test]
fn rock_smash_helps_with_an_ore_rock() {
    let c = on(&LAND_ORE, 0);
    let mut p = island();
    let mut m = rocky(10);
    m[22..24].copy_from_slice(&MOVE_ROCK_SMASH.to_le_bytes());
    let r = p.admit(m, &c).unwrap();
    let t = ORE_ROCKS[2];
    p.clear(r, t, &c).unwrap();
    // two stars: under half of 45 s
    live(&mut p, 0, 23, &c);
    assert!(p.island().unwrap().cleared().is_clear(&LAND_ORE.fresh_land(), t));
}

// ---- ore stones: seen from afar, found when reached, sized (F8, F15) ----

#[test]
fn an_ore_stone_stands_in_the_open_and_is_found_when_reached_not_when_cleared() {
    // a stone deep in the forest, under an edit that says tree, a tree between it and the start
    let deep: Tile = (28, 17);
    let between: Tile = (27, 17);
    let land: &'static LandPlan = Box::leak(Box::new(
        LandPlan::new(LandShape {
            edits: BTreeMap::from([
                (deep, Some(Obstacle::Tree)),
                (between, Some(Obstacle::Tree)),
                ((26, 17), Some(Obstacle::Tree)),
                ((27, 16), Some(Obstacle::Tree)),
                ((27, 18), Some(Obstacle::Tree)),
            ]),
            node_edits: BTreeMap::from([(deep, Some(ORE_VEIN))]),
            ..LandPlan::stand_in().shape()
        })
        .unwrap(),
    ));
    let fresh = land.fresh_land();
    assert_eq!(fresh.obstacle_at(deep), None, "nothing covers a stone seen from afar");
    assert_eq!(fresh.node_at(deep), Some(ORE_VEIN));
    assert!(fresh.seen_tiles().any(|t| t == deep));
    let c = on(land, 0);
    let mut p = island();
    let g = p.admit(grass(10), &c).unwrap();
    live(&mut p, 0, MIN, &c);
    assert!(p.island().unwrap().node_on(deep, &CATALOG).is_none(), "seen, not reached");
    // the stone's own tile has nothing to clear
    assert_eq!(p.clear(g, deep, &c), Err(PocketError::NothingToClear));
    // clear (26,17): (27,17) is now next to reached ground, the stone not yet
    p.clear(g, (26, 17), &c).unwrap();
    live(&mut p, MIN, MIN, &c);
    assert!(p.island().unwrap().node_on(deep, &CATALOG).is_none(), "two tiles away");
    // clear (27,17): its east neighbour is the stone, found at once
    p.clear(g, between, &c).unwrap();
    live(&mut p, 2 * MIN, MIN, &c);
    let found = p.island().unwrap().node_on(deep, &CATALOG).expect("reached");
    assert_eq!((found.kind, found.node_size), (ORE_VEIN, NodeSize::Small), "no size given: small");
}

#[test]
fn a_stones_size_comes_from_its_distance_or_an_edit_and_never_changes_on_load() {
    // F18: one stone an area, on tiles the start doesn't reach; larger far from home (12,16)
    let spread = LandPlan::new(LandShape {
        area_nodes: vec![(ORE_VEIN, 1)],
        size_from_home: vec![(NodeSize::Medium, 10), (NodeSize::Large, 22)],
        ..LandPlan::stand_in().shape()
    })
    .unwrap();
    let fresh = spread.fresh_land();
    let stones: Vec<Tile> = fresh.seen_tiles().collect();
    assert_eq!(stones.len(), 2, "one in each of the two areas: {stones:?}");
    let reach = duo_pocket::Reach::of(&fresh, &duo_pocket::Cleared::default());
    assert!(stones.iter().all(|&t| !reach.touches(t)), "none found at once");
    let east = *stones.iter().find(|t| spread.areas()[1].rect.contains(**t)).expect("the east area's");
    assert_eq!(fresh.node_size_at(east), NodeSize::Large, "22 or more tiles from home");
    // (each stone's size by its distance from home: medium from 10 tiles, large from 22)
    for &(x, z) in &stones {
        let far = (f64::from(x) - 12.0).hypot(f64::from(z) - 16.0);
        let want = if far >= 22.0 {
            NodeSize::Large
        } else if far >= 10.0 {
            NodeSize::Medium
        } else {
            NodeSize::Small
        };
        assert_eq!(fresh.node_size_at((x, z)), want, "{x},{z}: {far:.1} tiles from home");
    }
    assert_eq!(spread.areas_short(), &[], "every area got its stone");
    let again = LandPlan::new(spread.shape()).unwrap();
    assert_eq!(again.fresh_land().seen_tiles().collect::<Vec<_>>(), stones, "the same land, the same stones");
    // the busy island's stone is large by an edit; reload it on a land that says small
    let c = on(&LAND_ORE, 0);
    let mut p = island();
    p.admit(grass(5), &c).unwrap();
    assert_eq!(p.island().unwrap().node_on(STONE_TILE, &CATALOG).unwrap().node_size, NodeSize::Large);
    let small: &'static LandPlan = Box::leak(Box::new(
        LandPlan::new(LandShape { size_edits: BTreeMap::new(), ..LAND_ORE.shape() }).unwrap(),
    ));
    assert_eq!(small.fresh_land().node_size_at(STONE_TILE), NodeSize::Small);
    let mut back = Pocket::load(&p.save()).unwrap();
    let own = back.island().unwrap().land(small);
    assert_eq!(own.node_size_at(STONE_TILE), NodeSize::Large, "the island's forest keeps the size (F19)");
    live(&mut back, 0, HOUR, &on(small, 0));
    let stone = back.island().unwrap().node_on(STONE_TILE, &CATALOG).unwrap();
    assert_eq!(stone.node_size, NodeSize::Large, "a found stone keeps its size");
}

#[test]
fn a_stone_worked_by_hand_gives_its_size_in_ore_a_batch() {
    let c = on(&LAND_ORE, 1);
    let (mut p, r) = with_mine_cost(&c);
    let s = stone(&p);
    live(&mut p, 0, HOUR, &c);
    assert_eq!(output(&p, s), 0, "alone, a stone gives nothing");
    p.work_machine(s, r, &c).unwrap();
    live(&mut p, HOUR, 10 * MIN, &c);
    let ore = output(&p, s);
    assert!(ore > 0 && ore % 3 == 0, "a large stone: three a batch ({ore})");
}

// ---- the Mine (F10) ----

#[test]
fn the_mine_is_refused_until_its_badges_its_cost_and_its_ground() {
    let c = on(&LAND_ORE, 3);
    let mut p = island();
    let r = p.admit(rocky(10), &c).unwrap();
    let s = stone(&p);
    assert_eq!(p.build_on(s, MINE, &on(&LAND_ORE, 2)), Err(PocketError::Locked), "3 badges");
    assert_eq!(p.build_on(s, MINE, &c), Err(PocketError::NotEnough));
    p.add_material(STONE, 20);
    p.add_material(PLANKS, 10);
    assert_eq!(p.build_on(s, ORE_VEIN, &c), Err(PocketError::NoBuilding), "not a building");
    assert_eq!(p.build_on(99, MINE, &c), Err(PocketError::NoSuchMachine));
    assert_eq!(p.place_machine(MINE, (12, 12), 0, &c), Err(PocketError::NotPlaceable), "only over a stone");
    assert_eq!(p.remove_building(s, &c), Err(PocketError::NoBuilding));
    // a Pokémon standing round it doesn't matter; the pouch pays once
    p.clear(r, (26, 11), &c).ok();
    p.build_on(s, MINE, &c).unwrap();
    assert_eq!((pouch(&p, STONE), pouch(&p, PLANKS)), (0, 0));
    assert_eq!(p.build_on(s, MINE, &c), Err(PocketError::AlreadyBuilt));
    let m = p.island().unwrap().placed_machine(s).unwrap();
    assert_eq!((m.building, m.step, m.tile), (Some(MINE), 0, STONE_TILE));
}

#[test]
fn the_mine_needs_its_eight_tiles_cleared_and_free() {
    let c = on(&LAND_ORE, 3);
    // a tree on one of the eight
    let treed: &'static LandPlan = Box::leak(Box::new(
        LandPlan::new(LandShape {
            edits: BTreeMap::from([((27, 18), Some(Obstacle::Tree))]),
            ..LAND_ORE.shape()
        })
        .unwrap(),
    ));
    let t = on(treed, 3);
    let (mut p, _) = with_mine_cost(&t);
    let s = stone(&p);
    assert_eq!(p.build_on(s, MINE, &t), Err(PocketError::NotCleared));
    // a second stone on one of the eight
    let crowded: &'static LandPlan = Box::leak(Box::new(
        LandPlan::new(LandShape {
            node_edits: BTreeMap::from([(STONE_TILE, Some(ORE_VEIN)), ((27, 18), Some(ORE_VEIN))]),
            ..LAND_ORE.shape()
        })
        .unwrap(),
    ));
    let k = on(crowded, 3);
    let (mut p, _) = with_mine_cost(&k);
    let s = stone(&p);
    assert_eq!(p.build_on(s, MINE, &k), Err(PocketError::TileTaken));
    // a machine on one of the eight (a 2 × 2 sawmill on the start, over 25,16)
    let (mut p, _) = with_mine_cost(&c);
    let s = stone(&p);
    for (m, n) in CATALOG.machine(duo_pocket::catalog::SAWMILL).unwrap().cost.clone() {
        p.add_material(m, n);
    }
    p.place_machine(duo_pocket::catalog::SAWMILL, (24, 15), 0, &c).unwrap();
    assert_eq!(p.build_on(s, MINE, &c), Err(PocketError::TileTaken));
    // (a stone at the land's edge: the Mine would go off it, NotCleared: factory::centred)
}

#[test]
fn the_mine_runs_alone_slowly_and_fast_when_worked() {
    let c = on(&LAND_ORE, 3);
    let (mut p, r) = with_mine_cost(&c);
    let s = stone(&p);
    p.build_on(s, MINE, &c).unwrap();
    // alone (G7): 50 s a batch, the stone's size in ore
    live(&mut p, 0, 49, &c);
    assert_eq!(output(&p, s), 0, "not at 49 s");
    live(&mut p, 49, 1, &c);
    assert_eq!(output(&p, s), 3);
    // a rock type (one star): rate 3 + 2, 10 s a batch
    p.work_machine(s, r, &c).unwrap();
    live(&mut p, 50, 30, &c);
    assert_eq!(output(&p, s), 3 + 9);
    // full at its 20: waits
    live(&mut p, 80, HOUR, &c);
    assert_eq!(output(&p, s), 18, "another batch of 3 wouldn't fit in 20");
}

#[test]
fn the_mine_upgrades_in_fixed_steps_and_comes_down_leaving_the_stone_as_it_was() {
    let c = on(&LAND_ORE, 3);
    let (mut p, _) = with_mine_cost(&c);
    let s = stone(&p);
    p.build_on(s, MINE, &c).unwrap();
    let steps = CATALOG.machine(MINE).unwrap().steps().to_vec();
    assert_eq!(steps.len(), 3);
    for step in &steps {
        for &(m, n) in &step.cost {
            p.add_material(m, n);
        }
    }
    assert_eq!(p.upgrade_machine(s, &c), Err(PocketError::Locked), "step 1 at 4 badges");
    let all = on(&LAND_ORE, 8);
    for _ in &steps {
        p.upgrade_machine(s, &all).unwrap();
    }
    assert_eq!(p.upgrade_machine(s, &all), Err(PocketError::NoMoreSteps));
    let m = p.island().unwrap().placed_machine(s).unwrap();
    assert_eq!(m.step, 3);
    let w = duo_pocket::factory::Working::of(m, &CATALOG).unwrap();
    assert_eq!((w.rate_alone(), w.rate_worked(), w.holds()), (3, 9, 40), "the last step's numbers");
    // take it down: half of the Mine and its steps back; the stone as it was
    let before: BTreeMap<u16, u16> =
        [STONE, PLANKS, BRICKS, IRON_ORE].into_iter().map(|m| (m, pouch(&p, m))).collect();
    p.remove_building(s, &all).unwrap();
    let back = |m: u16| pouch(&p, m) - before.get(&m).copied().unwrap_or(0);
    assert_eq!((back(STONE), back(PLANKS)), (10, 5 + 7), "half of 20 stone; half of 10 + 15 planks");
    assert_eq!((back(BRICKS), back(IRON_ORE)), (5 + 7 + 10, 5 + 15));
    let stone = p.island().unwrap().placed_machine(s).unwrap();
    assert_eq!((stone.building, stone.step, stone.node_size), (None, 0, NodeSize::Large));
    assert_eq!(p.remove_machine(s, &all), Err(PocketError::NotPlaceable), "the stone stays");
    assert_eq!(p.upgrade_machine(s, &all), Err(PocketError::NoBuilding), "nothing to upgrade");
}

#[test]
fn a_mine_taken_down_leaves_its_ore_in_the_stones_box_carried_out_before_the_stone_runs_again() {
    // lib.rs's promise (review finding 4): the Mine's box (40 after step 2) stays above the
    // stone's own 10, nothing lost; the stone waits until a route makes room
    let c = on(&LAND_ORE, 5);
    let (mut p, r) = with_mine_cost(&c);
    let s = stone(&p);
    p.build_on(s, MINE, &c).unwrap();
    for step in &CATALOG.machine(MINE).unwrap().steps()[..2] {
        for &(m, n) in &step.cost {
            p.add_material(m, n);
        }
        p.upgrade_machine(s, &c).unwrap();
    }
    p.work_machine(s, r, &c).unwrap();
    live(&mut p, 0, HOUR, &c);
    assert_eq!(output(&p, s), 39, "full: 13 batches of 3, another wouldn't fit in 40");
    p.remove_building(s, &c).unwrap();
    live(&mut p, HOUR, HOUR, &c);
    assert_eq!(output(&p, s), 39, "kept, past the stone's 10; the stone waits, worked or not");
    let carrier = p.admit(rocky(10), &c).unwrap();
    p.add_route(End::Machine(s), End::HOUSE, Want::material(IRON_ORE), carrier, &c).unwrap();
    let before = pouch(&p, IRON_ORE);
    live(&mut p, 2 * HOUR, 2 * HOUR, &c);
    let carried = pouch(&p, IRON_ORE) - before;
    assert!(carried >= 39, "all of it carried out, and the stone ran again ({carried})");
}

#[test]
fn an_area_whose_tries_miss_its_one_free_tile_is_noted_short() {
    use duo_pocket::land::{Area, AreaShort, Rect};
    use duo_pocket::types::PlaceKind;
    // open ground but a 3 × 3 block of trees far from home: only its middle, which no reached
    // tile touches, may take an area's stone, and 64 tries over 3072 tiles miss it
    let block: BTreeMap<Tile, Option<Obstacle>> =
        (58..=60).flat_map(|x| (40..=42).map(move |z| ((x, z), Some(Obstacle::Tree)))).collect();
    let shape = |count| LandShape {
        areas: vec![Area { kind: PlaceKind::Meadow, rect: Rect { at: (0, 0), size: (64, 48) } }],
        edits: block.clone(),
        home: (2, 2),
        area_nodes: vec![(ORE_VEIN, count)],
        seen: LandShape::seen_from(&CATALOG),
        ..LandShape::open((64, 48))
    };
    let land = LandPlan::new(shape(1)).unwrap();
    assert_eq!(land.fresh_land().seen_tiles().count(), 0, "the tries missed (59,41)");
    assert_eq!(land.areas_short(), &[AreaShort { area: 0, kind: ORE_VEIN, asked: 1, missing: 1 }]);
    // a stone placed there by hand counts toward the area: nothing short
    let by_hand =
        LandPlan::new(LandShape { node_edits: BTreeMap::from([((59, 41), Some(ORE_VEIN))]), ..shape(1) })
            .unwrap();
    assert_eq!(by_hand.areas_short(), &[]);
    // an area with no free tile at all (the block gone: all open, all reached) holds none by design
    let open = LandPlan::new(LandShape { edits: BTreeMap::new(), ..shape(1) }).unwrap();
    assert_eq!(open.areas_short(), &[]);
}

// ---- the player's limits not known yet (piece 5's review, B1) ----

/// The app's island clock runs from its first frame, on the title screen, before the game's first
/// free field step has said the player's level cap and badges (`Limits::known`). The time away
/// then waits: nothing is paid and nothing runs, and the clock keeps the time. Once the game has
/// said them, the time is run with its numbers: the stone (1 badge) is worked, and work EXP stops
/// at the cap. Twin: none (a test window starts with no time away).
#[test]
fn time_away_waits_for_the_players_limits_and_is_run_with_them() {
    let said = |level_cap| Context {
        limits: Limits { level_cap, ev_ceiling: 252, badges: 1, known: true },
        ..on(&LAND_ORE, 1)
    };
    let mut p = island();
    let miner = p.admit(rocky(18), &said(18)).unwrap();
    let s = stone(&p);
    p.work_machine(s, miner, &said(18)).unwrap();
    // off-type at the Speed machine: work EXP every pay, at the cap 18 already
    let trainee = p.admit(fire(18), &said(18)).unwrap();
    p.assign(trainee, MACHINE, 0, &said(18)).unwrap();
    let saved = p.save();
    let away = 4 * HOUR;
    // the app starts 4 hours later: its clock resumes on the title screen, nothing said yet
    let mut q = Pocket::load(&saved).unwrap();
    q.resume(T0 + away as i64, 0);
    let unknown =
        Context { limits: Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: false }, ..said(18) };
    assert!(!unknown.ready() && said(18).ready());
    q.settle(&unknown);
    assert_eq!(output(&q, s), 0, "the stone isn't run under limits nobody said");
    assert_eq!(q.take_report(), duo_pocket::Report::default(), "nothing paid, nothing done");
    assert_eq!(
        q.save(),
        {
            let mut resumed = Pocket::load(&saved).unwrap();
            resumed.resume(T0 + away as i64, 0);
            resumed.save()
        },
        "nothing changed but the clock"
    );
    assert_eq!(q.island().unwrap().clock().now(), away, "the clock keeps the time away");
    assert_eq!(q.work_machine(s, miner, &unknown), Err(PocketError::NotReady), "changes wait too");
    assert_eq!(q.take_out(trainee, &unknown), Err(PocketError::NotReady));
    // the game's first free field step: 1 badge, the cap 18; the time away is run with them
    q.settle(&said(18));
    assert!(output(&q, s) > 0, "the stone was worked");
    assert!(q.take_report().at_cap.contains(&trainee), "the trainee's bank filled at the cap");
    let f = facts(&q.store().member(trainee).unwrap().mon);
    let one_level = 19u32.pow(3) - 18u32.pow(3);
    assert_eq!(f.level, 18);
    let rest = u32::from(q.store().member(trainee).unwrap().bank_rest);
    assert_eq!(f.banked + rest, one_level, "one level banked at the cap, no EXP past it");
    // the same as if the game had said them before the clock resumed
    let mut all_along = Pocket::load(&saved).unwrap();
    all_along.resume(T0 + away as i64, 0);
    all_along.settle(&said(18));
    assert_eq!(q.save(), all_along.save(), "no time lost and none run twice");
}
