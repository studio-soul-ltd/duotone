//! The land and clearing (docs/POCKET_DIMENSION.md "Plan: piece 4c-1", the fit piece's D3, F1,
//! F2): which tiles may be cleared (reach), how long it takes by stars, what it leaves, how it
//! pays, and that the file and time away keep it.

mod common;

use common::*;
use std::collections::BTreeMap;

use duo_pocket::catalog::{Catalog, MOVE_CUT, STONE, WOOD};
use duo_pocket::gains::PAY_SECONDS;
use duo_pocket::island::CLEARING_MAX;
use duo_pocket::land::Rect;
use duo_pocket::{
    Context, LandPlan, LandShape, MonBytes, Obstacle, Pocket, PocketError, Site, Thing, Tile, Type,
};

/// The first tile of the stand-in land holding `obstacle` that a new island can clear (next to
/// the meadow: D3), past `skip` of them.
fn tile_of(obstacle: Obstacle, skip: usize) -> Tile {
    reachable(&LAND)
        .into_iter()
        .filter(|&t| LAND.fresh_land().obstacle_at(t) == Some(obstacle))
        .nth(skip)
        .expect("the stand-in land has it")
}

/// A Pokémon as `mon` makes it, with a move, fully evolved or not, and a rarity
/// (common::PretendDex's bytes 22–31).
fn with(mut m: MonBytes, moves: [u16; 4], evolved: bool, rarity: u8) -> MonBytes {
    for (k, mv) in moves.iter().enumerate() {
        m[22 + 2 * k..24 + 2 * k].copy_from_slice(&mv.to_le_bytes());
    }
    m[30] = u8::from(evolved);
    m[31] = rarity;
    m
}

fn rocky(level: u8) -> MonBytes {
    mon(74, [Type::ROCK, Type::GROUND], level)
}

fn pouch(p: &Pocket, material: u16) -> u16 {
    held(p, material)
}

#[test]
fn a_tree_cleared_leaves_wood_and_open_ground() {
    let c = open();
    let mut p = island();
    let tree = tile_of(Obstacle::Tree, 0);
    let g = p.admit(grass(10), &c).unwrap();
    assert_eq!(p.clear(g, tree, &c), Ok(None));
    assert_eq!(p.island().unwrap().clearing_of(g), Some(tree));
    // one star: 15 seconds (D7)
    live(&mut p, 0, 14, &c);
    assert!(!p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tree), "not yet");
    live(&mut p, 14, 1, &c);
    let island = p.island().unwrap();
    assert!(island.cleared().is_clear(&LAND.fresh_land(), tree));
    assert!(island.clearing().is_empty(), "the job is done");
    assert_eq!(pouch(&p, WOOD), 3);
    let r = p.take_report();
    let done = r.jobs.iter().find(|j| j.site == Site::Clearing(tree)).expect("reported");
    assert_eq!(done.worker, g);
    assert_eq!((done.pays, done.exp), (0, 0), "15 s: a twelfth of a job's pay, built up (F2)");
    assert_eq!(p.store().member(g).unwrap().worked, 15);
    assert_eq!(done.made[0].what, Thing::Material(WOOD));
}

#[test]
fn stars_make_it_quicker() {
    let c = open();
    let mut p = island();
    let tree = tile_of(Obstacle::Tree, 0);
    // four stars: fitting, fully evolved, knows Cut, Gifted: 15 s / 4 = 3.75 s, so 4
    let best = p.admit(with(grass(10), [MOVE_CUT, 0, 0, 0], true, 2), &c).unwrap();
    p.clear(best, tree, &c).unwrap();
    live(&mut p, 0, 3, &c);
    assert!(!p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tree));
    live(&mut p, 3, 1, &c);
    assert!(p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tree));
}

#[test]
fn what_cant_be_cleared_is_refused_and_nothing_changes() {
    let c = open();
    let mut p = island();
    let (tree, rock, boulder) =
        (tile_of(Obstacle::Tree, 0), tile_of(Obstacle::Rock, 0), tile_of(Obstacle::Boulder, 0));
    let g = p.admit(grass(10), &c).unwrap();
    let r = p.admit(rocky(10), &c).unwrap();
    let far = (0..64).map(|x| (x, 0)).find(|&t| LAND.fresh_land().obstacle_at(t).is_some()).unwrap();
    let before = p.save();
    assert_eq!(p.clear(g, far, &c), Err(PocketError::NotReached), "the land's edge, far from the meadow");
    assert_eq!(p.clear(r, boulder, &c), Err(PocketError::Locked), "a boulder needs a badge");
    assert_eq!(p.clear(g, (12, 12), &c), Err(PocketError::NothingToClear), "the start is open ground");
    assert_eq!(p.clear(g, (64, 0), &c), Err(PocketError::NothingToClear), "off the land");
    assert_eq!(p.clear(duo_pocket::MemberId(9999), tree, &c), Err(PocketError::NoSuchMember));
    assert_eq!(p.save(), before);
    // with the badge; and grass may break a rock, slowly (F1)
    assert_eq!(p.clear(r, boulder, &ctx(100, 252, 1)), Ok(None));
    assert_eq!(p.clear(g, rock, &c), Ok(None));
    // before the Pocket Key: no island
    let mut closed = Pocket::new();
    let g2 = closed.admit(grass(10), &c).unwrap();
    assert_eq!(closed.clear(g2, tree, &c), Err(PocketError::IslandClosed));
}

#[test]
fn one_job_at_a_time_and_a_stopped_tile_keeps_its_progress() {
    let c = open();
    let mut p = island();
    let (t1, t2) = (tile_of(Obstacle::Tree, 0), tile_of(Obstacle::Tree, 1));
    let g = p.admit(grass(10), &c).unwrap();
    p.assign(g, FARM, 0, &c).unwrap();
    p.clear(g, t1, &c).unwrap();
    assert_eq!(p.island().unwrap().seat_of(g), None, "it left the farm");
    live(&mut p, 0, 10, &c);
    // to another tile: the first keeps its 10 seconds (2 work units a second: crate::stars)
    p.clear(g, t2, &c).unwrap();
    let jobs = p.island().unwrap().clearing().to_vec();
    let first = jobs.iter().find(|j| j.tile == t1).unwrap();
    assert_eq!((first.worker, first.progress), (None, 20));
    // a second Pokémon takes over the first: 5 seconds left
    let h = p.admit(grass(10), &c).unwrap();
    assert_eq!(p.clear(h, t1, &c), Ok(None));
    live(&mut p, 10, 5, &c);
    assert!(p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), t1));
    // stopped: the worker idle, the progress kept; to the farm again
    p.stop_clearing(t2, &c).unwrap();
    assert_eq!(p.island().unwrap().clearing_of(g), None);
    p.assign(g, FARM, 0, &c).unwrap();
    assert!(p.island().unwrap().clearing().iter().all(|j| j.worker.is_none()));
}

#[test]
fn a_worker_taken_out_stops_and_a_stopped_tile_not_started_is_forgotten() {
    let c = open();
    let mut p = island();
    let tree = tile_of(Obstacle::Tree, 0);
    let g = p.admit(grass(10), &c).unwrap();
    p.clear(g, tree, &c).unwrap();
    p.take_out(g, &c).unwrap();
    assert!(p.island().unwrap().clearing().is_empty(), "no progress: nothing to keep");
}

#[test]
fn as_many_tiles_as_can_be() {
    let c = open();
    let mut p = island();
    // (trees and rocks: any Pokémon clears either, F1)
    let tiles: Vec<Tile> = reachable(&LAND)
        .into_iter()
        .filter(|&t| matches!(LAND.fresh_land().obstacle_at(t), Some(Obstacle::Tree | Obstacle::Rock)))
        .collect();
    for &t in &tiles[..CLEARING_MAX] {
        let g = p.admit_from_old_pc(grass(10), &c).unwrap();
        p.clear(g, t, &c).unwrap();
    }
    let g = p.admit_from_old_pc(grass(10), &c).unwrap();
    assert_eq!(p.clear(g, tiles[CLEARING_MAX], &c), Err(PocketError::TooMany));
    // one already being cleared still changes hands
    assert!(p.clear(g, tiles[0], &c).unwrap().is_some());
}

#[test]
fn a_clearing_waits_while_the_crates_are_full() {
    let c = open();
    let mut p = island();
    stock(&mut p, WOOD, 99, &c); // (the house: 99 of a kind)
    let g = p.admit(grass(10), &c).unwrap();
    let tree = tile_of(Obstacle::Tree, 0);
    p.clear(g, tree, &c).unwrap();
    live(&mut p, 0, 60, &c);
    assert!(
        !p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tree),
        "no room for its wood: it waits"
    );
    assert_eq!(p.island().unwrap().clearing()[0].progress, 0);
    // a crate makes room: the clearing goes on, and its wood goes into the crate
    p.add_material(duo_pocket::catalog::PLANKS, 8);
    let id = p.place_machine(duo_pocket::catalog::WOODEN_CRATE, (20, 20), 0, &c).unwrap();
    live(&mut p, 60, 15, &c);
    assert!(p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tree));
    assert_eq!(pouch(&p, WOOD), 99 + 3);
    let crates = p.island().unwrap().crates().by_holder();
    assert_eq!(crates[&duo_pocket::Holder::Crate(id)][&duo_pocket::Thing::Material(WOOD)], 3);
}

/// An island clearing two trees and a rock, one stopped half way, one tree cleared already.
fn clearing(c: &duo_pocket::Context) -> Pocket {
    let mut p = island();
    let (g1, g2, r) =
        (p.admit(grass(10), c).unwrap(), p.admit(grass(20), c).unwrap(), p.admit(rocky(15), c).unwrap());
    p.clear(g1, tile_of(Obstacle::Tree, 0), c).unwrap();
    live(&mut p, 0, 15, c);
    p.clear(g1, tile_of(Obstacle::Tree, 1), c).unwrap();
    p.clear(g2, tile_of(Obstacle::Tree, 2), c).unwrap();
    p.clear(r, tile_of(Obstacle::Rock, 0), c).unwrap();
    live(&mut p, 15, 5, c);
    p.stop_clearing(tile_of(Obstacle::Tree, 2), c).unwrap();
    p
}

/// The island time [`clearing`] ends at.
const CLEARING_ENDS: u64 = 20;

#[test]
fn the_file_keeps_the_land() {
    let c = open();
    let mut p = clearing(&c);
    p.settle(&c);
    let bytes = p.save();
    let back = Pocket::load(&bytes).unwrap();
    assert_eq!(back.island().unwrap().cleared(), p.island().unwrap().cleared());
    assert_eq!(back.island().unwrap().clearing(), p.island().unwrap().clearing());
    assert_eq!(back.save(), bytes, "written back byte for byte");
    // an island with nothing cleared writes neither section: as a file from before 4c-1
    let fresh = island();
    let tags = |b: &[u8]| {
        let mut at = 14;
        let mut tags = Vec::new();
        while at < b.len() {
            tags.push(u16::from_le_bytes([b[at], b[at + 1]]));
            at += 6 + u32::from_le_bytes([b[at + 2], b[at + 3], b[at + 4], b[at + 5]]) as usize;
        }
        tags
    };
    let t = tags(&fresh.save());
    assert!(!t.contains(&0x0014) && !t.contains(&0x0015), "{t:x?}");
    assert!(tags(&bytes).contains(&0x0014) && tags(&bytes).contains(&0x0015));
}

#[test]
fn live_time_and_time_away_clear_the_same() {
    let c = open();
    let saved = clearing(&c).save();
    let mut a = Pocket::load(&saved).unwrap();
    let mut away = Pocket::load(&saved).unwrap();
    live(&mut a, CLEARING_ENDS, 2 * HOUR, &c);
    away.resume(T0 + (CLEARING_ENDS + 2 * HOUR) as i64, 0);
    away.settle(&c);
    assert_eq!(a.save(), away.save());
    let island = a.island().unwrap();
    assert!(island.cleared().count(&LAND.fresh_land()) >= 3, "both trees and the rock, by now");
    assert!(pouch(&a, STONE) >= 2 && pouch(&a, WOOD) >= 6);
}

#[test]
fn time_away_waits_for_the_dex_and_isnt_lost() {
    let c = open();
    let mut p = island();
    let tree = tile_of(Obstacle::Tree, 0);
    let g = p.admit(grass(10), &c).unwrap();
    p.clear(g, tree, &c).unwrap();
    let saved = p.save();
    // the app starts an hour later; the engine's data is still loading at its first tick
    let mut q = Pocket::load(&saved).unwrap();
    q.resume(T0 + HOUR as i64, 0);
    let loading = duo_pocket::Context { dex: &Loading, ..c };
    q.settle(&loading);
    assert!(!q.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tree), "nothing run yet");
    assert_eq!(q.clear(g, tile_of(Obstacle::Tree, 1), &loading), Err(PocketError::NotReady));
    // loaded: the hour is run as it should be (the tree cleared 15 seconds in)
    q.settle(&c);
    assert!(q.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tree));
    let mut r = Pocket::load(&saved).unwrap();
    r.resume(T0 + HOUR as i64, 0);
    r.settle(&c);
    assert_eq!(q.save(), r.save(), "the same as if it had been loaded all along");
}

#[test]
fn damaged_land_sections_are_refused() {
    let c = open();
    let mut p = island();
    let g = p.admit(grass(10), &c).unwrap();
    p.clear(g, tile_of(Obstacle::Tree, 0), &c).unwrap();
    live(&mut p, 0, 15, &c);
    p.clear(g, tile_of(Obstacle::Tree, 1), &c).unwrap();
    let bytes = p.save();
    // the sections' bodies: 0x0014 one run (x, z, 1), 0x0015 one job
    let body = |tag: u16| section_body(&bytes, tag);
    let refused = |patch: &dyn Fn(&mut Vec<u8>)| {
        let mut bad = bytes.clone();
        patch(&mut bad);
        Pocket::load(&bad).is_err()
    };
    let cleared = body(0x0014);
    assert!(refused(&|b| b[cleared + 8..cleared + 10].copy_from_slice(&0u16.to_le_bytes())), "a run of 0");
    assert!(
        refused(&|b| b[cleared + 4..cleared + 6].copy_from_slice(&600u16.to_le_bytes())),
        "a row past the largest land"
    );
    let runs = |b: &mut Vec<u8>, rs: &[(u16, u16, u16)]| {
        // (the section's body rewritten with these runs: its length and the file's own fixed up)
        let mut body_bytes = (rs.len() as u32).to_le_bytes().to_vec();
        for &(x, z, n) in rs {
            for v in [x, z, n] {
                body_bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let old_len =
            u32::from_le_bytes([b[cleared - 4], b[cleared - 3], b[cleared - 2], b[cleared - 1]]) as usize;
        b.splice(cleared..cleared + old_len, body_bytes.iter().copied());
        b[cleared - 4..cleared].copy_from_slice(&(body_bytes.len() as u32).to_le_bytes());
        let all = (b.len() - 14) as u32;
        b[10..14].copy_from_slice(&all.to_le_bytes());
    };
    assert!(!refused(&|b| runs(b, &[(1, 1, 2), (5, 1, 1)])), "two runs apart on a row: fine");
    assert!(refused(&|b| runs(b, &[(1, 1, 2), (3, 1, 1)])), "a run touching the one before");
    assert!(refused(&|b| runs(b, &[(1, 1, 3), (2, 1, 1)])), "a run over the one before");
    assert!(refused(&|b| runs(b, &[(1, 2, 1), (1, 1, 1)])), "a row out of order");
    assert!(refused(&|b| runs(b, &[])), "a section of no runs");
    let clearing = body(0x0015);
    assert!(
        refused(&|b| b[clearing + 5..clearing + 9].copy_from_slice(&999u32.to_le_bytes())),
        "a worker not stored"
    );
    assert!(refused(&|b| b[clearing] = 65), "more than CLEARING_MAX");
    assert!(Pocket::load(&bytes).is_ok(), "the file itself loads");
}

#[test]
fn a_working_pokemon_waits_for_the_dex_too() {
    let c = open();
    let mut p = island();
    let g = p.admit(grass(10), &c).unwrap();
    let idle = p.admit(grass(10), &c).unwrap();
    p.clear(g, tile_of(Obstacle::Tree, 0), &c).unwrap();
    p.resume(T0 + HOUR as i64, 0);
    let loading = duo_pocket::Context { dex: &Loading, ..c };
    // its work since the island was last run would be lost: it waits
    assert_eq!(p.take_out(g, &loading), Err(PocketError::NotReady));
    assert_eq!(p.mon_mut(g, &loading).err(), Some(PocketError::NotReady));
    assert_eq!(p.set_record(g, grass(10), &loading), Err(PocketError::NotReady));
    // one with no job changes nothing the island runs
    assert!(p.take_out(idle, &loading).is_ok());
    // loaded: its hour is run first, the tree cleared (by it) before it leaves
    p.take_out(g, &c).unwrap();
    assert!(p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tile_of(Obstacle::Tree, 0)));
    assert!(p.take_report().jobs.iter().any(|j| j.worker == g && matches!(j.site, Site::Clearing(_))));
}

// ---- reach (D3, F5) ----

/// A 9 × 5 land under trees, its door at 1,2 in an open 3 × 3 start, a forest gap at 6,2.
///
/// ```text
/// z0  T T T T T T T T T
/// z1  . . . T T T T T T
/// z2  . H . T T T . T T
/// z3  . . . T T T T T T
/// z4  T T T T T T T T T
/// ```
static WOODS: std::sync::LazyLock<LandPlan> = std::sync::LazyLock::new(|| {
    LandPlan::new(LandShape {
        start: vec![Rect { at: (0, 1), size: (3, 3) }],
        density: vec![(Obstacle::Tree, 1000)],
        edits: BTreeMap::from([((6, 2), None)]),
        home: (1, 2),
        ..LandShape::open((9, 5))
    })
    .unwrap()
});

fn woods() -> Context<'static> {
    Context { plan: &WOODS, ..open() }
}

#[test]
fn only_a_tile_next_to_reached_ground_is_cleared_and_a_path_reaches_a_gap() {
    let c = woods();
    let mut p = island();
    let g = p.admit(grass(10), &c).unwrap();
    assert!(p.clearing_task((3, 2), &c).unwrap().reached, "next to the meadow");
    let before = p.save();
    assert_eq!(p.clear(g, (4, 2), &c), Err(PocketError::NotReached), "behind a tree");
    assert_eq!(p.clear(g, (7, 2), &c), Err(PocketError::NotReached), "past a gap no path reaches");
    assert_eq!(p.save(), before, "nothing changed");
    // a path: each tree opens the next
    let mut at = 0;
    for x in 3..6 {
        p.clear(g, (x, 2), &c).unwrap();
        live(&mut p, at, 15, &c);
        at += 15;
    }
    let reach = duo_pocket::Reach::of(&WOODS.fresh_land(), p.island().unwrap().cleared());
    assert!(reach.has((6, 2)), "the gap joined");
    assert!(p.clearing_task((7, 2), &c).unwrap().reached, "and what's past it");
    assert_eq!(p.clear(g, (7, 2), &c), Ok(None), "can be cleared");
    // a reloaded island works it out the same (reach is never in the file)
    let back = Pocket::load(&p.save()).unwrap();
    assert!(back.clearing_task((6, 1), &c).unwrap().reached, "above the gap");
    assert!(!back.clearing_task((8, 0), &c).unwrap().reached, "a corner still far");
}

#[test]
fn the_clearing_task_says_what_the_rules_would_do() {
    let c = woods();
    let mut p = island();
    let g = p.admit(grass(10), &c).unwrap();
    assert_eq!(Pocket::new().clearing_task((3, 2), &c).err(), Some(PocketError::IslandClosed));
    assert_eq!(p.clearing_task((1, 2), &c).err(), Some(PocketError::NothingToClear), "open ground");
    let near = p.clearing_task((3, 2), &c).unwrap();
    assert_eq!((near.rule.name.as_str(), near.locked, near.reached), ("Tree", false, true));
    assert!(near.takes_workers() && near.job.is_none() && near.progress() == 0.0);
    let far = p.clearing_task((4, 2), &c).unwrap();
    assert!(!far.reached && !far.takes_workers(), "nobody until a way is cleared");
    // locked: a boulder's badge not won yet (an island made on a land with a boulder there: an
    // island keeps the forest it was made with, F19)
    let edits = BTreeMap::from([((6, 2), None), ((3, 2), Some(Obstacle::Boulder))]);
    let boulders = LandPlan::new(LandShape { edits, ..WOODS.shape() }).unwrap();
    let at = |badges| Context { plan: &boulders, limits: duo_pocket::Limits { badges, ..c.limits }, ..c };
    let mut q = island();
    let qg = q.admit(grass(10), &at(0)).unwrap();
    let task = q.clearing_task((3, 2), &at(0)).unwrap();
    assert!(task.locked && task.reached && !task.takes_workers(), "locked");
    assert_eq!(q.clear(qg, (3, 2), &at(0)), Err(PocketError::Locked));
    assert!(q.clearing_task((3, 2), &at(1)).unwrap().takes_workers(), "a badge won");
    // being cleared: its job and how far
    p.clear(g, (3, 2), &c).unwrap();
    live(&mut p, 0, 3, &c);
    let task = p.clearing_task((3, 2), &c).unwrap();
    assert_eq!(task.job.and_then(|j| j.worker), Some(g));
    assert!((task.progress() - 3.0 / 15.0).abs() < 1e-6, "3 s of a one-star's 15 ({})", task.progress());
}

#[test]
fn a_job_already_given_keeps_going_when_its_tile_isnt_reached() {
    // given on the stand-in land, where it is next to the meadow; the land's start and home then
    // change (a file edited: Map Studio; the island keeps its forest, F19) so that it no longer is
    let c = open();
    let mut p = island();
    let tree = tile_of(Obstacle::Tree, 0);
    let g = p.admit(grass(10), &c).unwrap();
    p.clear(g, tree, &c).unwrap();
    let plan = LandPlan::new(LandShape { start: Vec::new(), home: (0, 0), ..LAND.shape() }).unwrap();
    let later = Context { plan: &plan, ..c };
    let walled = p.island().unwrap().land(&plan);
    assert!(!p.island().unwrap().can_clear(&walled, tree), "no reached ground touches it now");
    assert!(p.clearing_task(tree, &later).unwrap().reached, "but its job keeps it");
    // another Pokémon may still take it over, and it is cleared
    let h = p.admit(grass(10), &later).unwrap();
    assert_eq!(p.clear(h, tree, &later), Ok(Some(g)));
    live(&mut p, 0, 15, &later);
    assert!(p.island().unwrap().cleared().is_clear(&walled, tree));
}

// ---- a Pokémon that doesn't fit, and pay by time (F1, F2) ----

#[test]
fn a_pokemon_that_doesnt_fit_clears_at_half_a_one_stars_speed_and_earns() {
    let c = open();
    let mut p = island();
    let e = p.admit(electric(10), &c).unwrap();
    let before = facts(&p.store().member(e).unwrap().mon).exp;
    // six trees, 30 s each (a one-star's 15 s, twice): 3 minutes, one job's pay
    let mut at = 0;
    for k in 0..6 {
        p.clear(e, tile_of(Obstacle::Tree, k), &c).unwrap();
        live(&mut p, at, 29, &c);
        assert!(
            !p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tile_of(Obstacle::Tree, k)),
            "not at 29 s"
        );
        live(&mut p, at + 29, 1, &c);
        assert!(
            p.island().unwrap().cleared().is_clear(&LAND.fresh_land(), tile_of(Obstacle::Tree, k)),
            "at 30 s"
        );
        at += 30;
    }
    let pays: Vec<u32> = p.take_report().jobs.iter().map(|j| j.pays).collect();
    assert_eq!(pays, [0, 0, 0, 0, 0, 1], "paid as the 3 minutes fill");
    let m = p.store().member(e).unwrap();
    assert_eq!((m.worked, m.happiness), (0, 1));
    assert!(facts(&m.mon).exp > before, "the job's EXP");
    assert_eq!(pouch(&p, WOOD), 18);
}

/// A pocket whose bench crafts Antidotes (recipe 2) taking `seconds` each, for an hour, by an
/// electric Pokémon (off-type at the bench: one work unit a second); the EXP and happiness it
/// gained, and how many crafts it finished.
fn an_hour_at_the_bench(seconds: u32) -> (u32, u8, usize) {
    let mut catalog = Catalog::stand_in();
    catalog.recipes.iter_mut().find(|r| r.id == 2).unwrap().seconds = seconds;
    let c = Context { catalog: &catalog, ..open() };
    let mut p = island();
    p.add_material(STONE, 999);
    p.order(BENCH, 2, 300, &c).unwrap();
    let e = p.admit(electric(30), &c).unwrap();
    let before = facts(&p.store().member(e).unwrap().mon).exp;
    p.assign(e, BENCH, 0, &c).unwrap();
    live(&mut p, 0, HOUR, &c);
    let jobs = p.take_report().jobs.len();
    let m = p.store().member(e).unwrap();
    (facts(&m.mon).exp - before, m.happiness, jobs)
}

#[test]
fn pay_is_by_time_worked_whatever_a_job_takes() {
    let (quick_exp, quick_happy, quick_jobs) = an_hour_at_the_bench(15);
    let (slow_exp, slow_happy, slow_jobs) = an_hour_at_the_bench(3 * 60);
    assert_eq!((quick_jobs, slow_jobs), (240, 20));
    assert_eq!(quick_exp, slow_exp, "the same EXP an hour");
    assert!(quick_exp > 0);
    assert_eq!(quick_happy, slow_happy, "and the same happiness");
    assert_eq!(
        u32::from(slow_happy),
        3600 / PAY_SECONDS,
        "a pay every 3 minutes (its place doesn't suit it)"
    );
}

#[test]
fn a_pokemon_leaving_the_store_is_paid_its_whole_pays() {
    // a 30-minute craft, left after 7 minutes: two whole pays (6 minutes), 1 minute lost (pick)
    let mut catalog = Catalog::stand_in();
    catalog.recipes.iter_mut().find(|r| r.id == 2).unwrap().seconds = 30 * 60;
    let c = Context { catalog: &catalog, ..open() };
    let mut p = island();
    p.add_material(STONE, 99);
    p.order(BENCH, 2, 1, &c).unwrap();
    let e = p.admit(electric(30), &c).unwrap();
    let before = facts(&p.store().member(e).unwrap().mon);
    p.assign(e, BENCH, 0, &c).unwrap();
    live(&mut p, 0, 7 * 60, &c);
    assert_eq!(p.store().member(e).unwrap().worked, 7 * 60, "nothing finished: nothing paid yet");
    // the dex still loading: it waits, as its pay would be lost
    let loading = Context { dex: &Loading, ..c };
    assert_eq!(p.take_out(e, &loading), Err(PocketError::NotReady));
    let out = facts(&p.take_out(e, &c).unwrap());
    let pay = duo_pocket::gains::work_exp(before.base_exp, before.level, duo_pocket::gains::Mood::Neutral);
    assert_eq!(out.exp - before.exp, 2 * pay, "two pays' EXP in the record handed back");
    // one with less than a pay owed leaves at once, whatever the dex
    let f = p.admit(electric(30), &c).unwrap();
    p.assign(f, BENCH, 0, &c).unwrap();
    live(&mut p, 7 * 60, 60, &c);
    assert_eq!(p.take_out(f, &c).map(|m| facts(&m).exp), Ok(before.exp), "under a pay: none");
}
