//! Each island keeps its own forest (docs/POCKET_DIMENSION.md F19): what stood on every tile when
//! an island first ran is written into its store file, and its land is built from that for good,
//! so a plan whose numbers change later (seed, densities, edits, nodes) changes only new islands.

mod common;

use common::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use duo_pocket::catalog::{CLAY_PIT, ORE_VEIN};
use duo_pocket::factory::NODES_MAX;
use duo_pocket::file::{FileError, TAG_FOREST, forest_hex, read_forest_hex};
use duo_pocket::land::Rect;
use duo_pocket::{Context, Cover, Forest, Land, LandPlan, LandShape, NodeSize, Obstacle, Pocket, Tile};

/// Every tile of `land`, row by row.
fn tiles(land: &Land) -> impl Iterator<Item = Tile> + use<> {
    let (w, h) = land.size();
    (0..h).flat_map(move |z| (0..w).map(move |x| (x, z)))
}

/// `plan` kept for the whole test (a context borrows it for `'static`).
fn keep(plan: LandPlan) -> &'static LandPlan {
    Box::leak(Box::new(plan))
}

/// The stand-in land with other numbers: another seed, more rocks, a few nodes.
fn reshuffled() -> &'static LandPlan {
    keep(
        LandPlan::new(LandShape {
            seed: 0xD1FF_E2E7,
            density: vec![(Obstacle::Tree, 300), (Obstacle::Rock, 300), (Obstacle::OreRock, 50)],
            nodes: vec![(ORE_VEIN, 30)],
            ..LAND.shape()
        })
        .unwrap(),
    )
}

/// `p` run once on `plan` (its first run writes the forest down).
fn run_on(p: &mut Pocket, plan: &'static LandPlan) {
    p.settle(&Context { plan, ..open() });
}

/// The forest `p`'s island keeps.
fn kept(p: &Pocket) -> &Forest {
    p.island().unwrap().forest().expect("written down")
}

#[test]
fn an_island_keeps_the_forest_it_first_ran_with() {
    let mut p = island();
    assert!(p.island().unwrap().forest().is_none(), "not written before its first run");
    run_on(&mut p, &LAND);
    let first = LAND.fresh_land();
    assert_eq!(kept(&p), &**first.forest(), "the plan's, written down");
    // the plan's numbers change: the island's land is still what it was, tile for tile
    let later = reshuffled();
    assert!(
        tiles(&first).any(|t| later.fresh_land().obstacle_at(t) != first.obstacle_at(t)),
        "another forest"
    );
    let own = p.island().unwrap().land(later);
    for t in tiles(&first) {
        assert_eq!(own.obstacle_at(t), first.obstacle_at(t), "{t:?}");
        assert_eq!(own.node_at(t), first.node_at(t), "{t:?}");
        assert_eq!(own.tile_roll(t), first.tile_roll(t), "what a cleared tile gives: {t:?}");
    }
    // and the rules run on it: a tree the new plan doesn't have is still cleared as a tree
    let c = Context { plan: later, ..open() };
    let tree = reachable(&LAND)
        .into_iter()
        .find(|&t| {
            first.obstacle_at(t) == Some(Obstacle::Tree)
                && later.fresh_land().obstacle_at(t) != Some(Obstacle::Tree)
        })
        .unwrap();
    let g = p.admit(grass(10), &c).unwrap();
    assert_eq!(p.clearing_task(tree, &c).unwrap().rule.obstacle, Obstacle::Tree);
    p.clear(g, tree, &c).unwrap();
    live(&mut p, 0, 15, &c);
    assert!(p.island().unwrap().cleared().has(tree), "cleared in a one-star's 15 s");
    // a new island gets the new forest
    let mut q = island();
    run_on(&mut q, later);
    assert_eq!(kept(&q), &**later.fresh_land().forest());
}

#[test]
fn the_forest_is_written_with_the_island_and_read_back() {
    let mut p = island();
    run_on(&mut p, &LAND);
    let back = Pocket::load(&p.save()).unwrap();
    assert_eq!(back.island().unwrap().forest(), p.island().unwrap().forest());
    assert_eq!(
        back.island().unwrap().land(reshuffled()).forest(),
        LAND.fresh_land().forest(),
        "after a load"
    );
    // a file from before F19 (no forest): the plan's land until its first run writes it down
    let old = island();
    let bytes = old.save();
    assert!(!has_section(&bytes, TAG_FOREST), "not run: nothing to write");
    let mut loaded = Pocket::load(&bytes).unwrap();
    let now = reshuffled();
    assert_eq!(loaded.island().unwrap().land(now).forest(), now.fresh_land().forest());
    run_on(&mut loaded, now);
    assert!(has_section(&loaded.save(), TAG_FOREST));
    assert_eq!(kept(&loaded), &**now.fresh_land().forest());
}

#[test]
fn the_forest_in_text_round_trips_and_a_bad_one_is_refused() {
    let land = LAND.fresh_land();
    let text = forest_hex(land.forest());
    assert_eq!(read_forest_hex(&text).unwrap(), **land.forest());
    // 64 × 48 obstacles, two a byte, and the nodes: about 3 KB of bytes
    assert!(text.len() / 2 < 64 * 48 / 2 + 7 * 127 + 16, "{} bytes", text.len() / 2);
    let bad = |text: &str| read_forest_hex(text).err();
    assert!(bad("0").is_some() && bad("zz").is_some() && bad("+f").is_some(), "not hex");
    // a size of 0, an obstacle number nobody knows, a node off the land, nodes out of order
    let forest =
        |size: (u16, u16), tiles: Vec<Option<Cover>>| forest_hex(&Forest::new(size, 7, tiles).unwrap());
    let one = forest((1, 1), vec![Some(Cover::default())]);
    assert_eq!(bad(&format!("0000{}", &one[4..])), Some(FileError::Invalid("the forest's size")));
    let mut unknown = one.clone();
    unknown.replace_range(24..26, "f9");
    assert_eq!(bad(&unknown), Some(FileError::Invalid("a forest's obstacle")));
    let mut last = one.clone();
    last.replace_range(24..26, "0f");
    assert_eq!(bad(&last), Some(FileError::Invalid("a forest's last nibble")));
    let node = Cover { obstacle: Some(Obstacle::Tree), node: Some((ORE_VEIN, NodeSize::Large)) };
    let two = forest((2, 1), vec![Some(node), Some(node)]);
    assert_eq!(read_forest_hex(&two).unwrap().get((1, 0)), Some(node));
    assert_eq!(read_forest_hex(&two).unwrap().nodes(), &[(0, 0), (1, 0)]);
    let swapped = format!("{}{}{}{}", &two[..30], &two[44..58], &two[30..44], &two[58..]);
    assert_eq!(bad(&swapped), Some(FileError::Invalid("the forest's nodes out of order")));
    let off = format!("{}0200{}", &two[..30], &two[34..]);
    assert_eq!(bad(&off), Some(FileError::Invalid("a forest node off the land")));
    // a tile not rolled (re-review N1) round-trips, and holds no node
    let holed = Forest::new((2, 1), 7, vec![None, Some(node)]).unwrap();
    let text = forest_hex(&holed);
    assert_eq!(&text[24..26], "0e", "a tree above a tile not rolled");
    assert_eq!(read_forest_hex(&text).unwrap(), holed);
    assert!(holed.get((0, 0)).is_none() && holed.get((1, 0)).is_some());
    let on_hole = format!("{}0e{}", &two[..24], &two[26..]);
    assert_eq!(bad(&on_hole), Some(FileError::Invalid("a forest node on a tile not rolled")));
}

#[test]
fn a_land_made_bigger_writes_its_new_tiles_down_once() {
    let mut p = island();
    run_on(&mut p, &LAND);
    let first = LAND.fresh_land();
    let wider = keep(LandPlan::new(LandShape { size: (80, 48), ..reshuffled().shape() }).unwrap());
    let grown = wider.fresh_land();
    let from = |t: Tile| if t.0 < 64 { &first } else { &grown };
    // its next run writes the grown forest down: the file holds the new width
    run_on(&mut p, wider);
    assert_eq!(kept(&p).size(), (80, 48));
    let back = Pocket::load(&p.save()).unwrap();
    assert_eq!(back.island().unwrap().forest(), p.island().unwrap().forest(), "the file holds it");
    let own = back.island().unwrap().land(wider);
    assert_eq!(own.size(), (80, 48));
    for t in tiles(&own) {
        assert_eq!(own.obstacle_at(t), from(t).obstacle_at(t), "{t:?}");
        assert_eq!(own.node_at(t), from(t).node_at(t), "{t:?}");
    }
    // the plan changes again (a new seed): nothing moves, the new strip included (review F1)
    let again = keep(LandPlan::new(LandShape { seed: 0x0A6A_1A6A, ..wider.shape() }).unwrap());
    assert!(tiles(&own).any(|t| t.0 >= 64 && again.fresh_land().obstacle_at(t) != own.obstacle_at(t)));
    let still = back.island().unwrap().land(again);
    for t in tiles(&own) {
        assert_eq!(still.obstacle_at(t), own.obstacle_at(t), "{t:?}");
        assert_eq!(still.node_at(t), own.node_at(t), "{t:?}");
    }
    let mut back = back;
    run_on(&mut back, again);
    assert_eq!(back.island().unwrap().forest(), p.island().unwrap().forest(), "not grown again");
}

#[test]
fn a_land_made_narrower_and_deeper_rolls_its_corner_when_it_first_has_it() {
    // re-review N1, the stand-in's 64 × 48 as the built-in land's 104 × 80: 64 × 48 → 80 × 40
    // → 80 × 48. The corner x 64..80, z 40..48 is in neither the kept forest nor the second
    // plan: not rolled, off the land, until the third plan has it and the island's run rolls it
    let mut p = island();
    run_on(&mut p, &LAND);
    let wide = keep(LandPlan::new(LandShape { size: (80, 40), ..reshuffled().shape() }).unwrap());
    run_on(&mut p, wide);
    assert_eq!(kept(&p).size(), (80, 48));
    let corner = |(x, z): Tile| x >= 64 && z >= 40;
    let all = |w: u16, h: u16| (0..h).flat_map(move |z| (0..w).map(move |x| (x, z)));
    assert!(all(80, 48).filter(|&t| corner(t)).all(|t| kept(&p).get(t).is_none()), "the corner isn't rolled");
    assert!(all(80, 48).filter(|&t| !corner(t)).all(|t| kept(&p).get(t).is_some()), "the rest is");
    // the file holds the tiles not rolled
    let mut back = Pocket::load(&p.save()).unwrap();
    assert_eq!(back.island().unwrap().forest(), p.island().unwrap().forest());
    // the full plan: until the run, the corner is off the land (re-review N2), then its roll
    let full = keep(LandPlan::new(LandShape { size: (80, 48), seed: 0x0C0A_4E42, ..wide.shape() }).unwrap());
    let before = back.island().unwrap().land(full);
    assert!(
        all(80, 48).filter(|&t| corner(t)).all(|t| !before.on_land(t) && before.obstacle_at(t).is_none())
    );
    run_on(&mut back, full);
    let after = back.island().unwrap().land(full);
    let rolled = full.fresh_land();
    for t in all(80, 48) {
        let from = if corner(t) { rolled.obstacle_at(t) } else { before.obstacle_at(t) };
        assert_eq!(after.obstacle_at(t), from, "{t:?}");
    }
    assert!(all(80, 48).filter(|&t| corner(t)).any(|t| after.obstacle_at(t).is_some()), "not bare ground");
    assert_eq!(kept(&back).tiles().iter().filter(|c| c.is_none()).count(), 0, "all rolled now");
    let again = Pocket::load(&back.save()).unwrap();
    assert_eq!(again.island().unwrap().forest(), back.island().unwrap().forest(), "and written down");
}

#[test]
fn a_grown_plans_new_strip_is_off_the_land_until_the_island_runs() {
    // re-review N2: an island loaded on a plan grown since: before its next run, nothing in the
    // new strip reads as open ground; the first change it makes runs it, rolling the strip
    let mut p = island();
    run_on(&mut p, &LAND);
    let wider = keep(LandPlan::new(LandShape { size: (80, 48), ..LAND.shape() }).unwrap());
    let c = Context { plan: wider, ..open() };
    let strip = wider.fresh_land();
    let tree = (0..48).map(|z| (70, z)).find(|&t| strip.obstacle_at(t) == Some(Obstacle::Tree)).unwrap();
    let mut back = Pocket::load(&p.save()).unwrap();
    let land = back.island().unwrap().land(wider);
    assert!(!land.on_land(tree) && land.obstacle_at(tree).is_none(), "off the land, not open ground");
    assert!(!back.island().unwrap().cleared().is_clear(&land, tree));
    assert!(matches!(back.clearing_task(tree, &c), Err(duo_pocket::PocketError::NothingToClear)));
    // a change runs the island first: the strip is the plan's roll, a machine there is refused
    back.add_material(duo_pocket::catalog::WOOD, 30);
    assert_eq!(
        back.place_machine(duo_pocket::catalog::SAWMILL, tree, 0, &c),
        Err(duo_pocket::PocketError::NotCleared)
    );
    assert_eq!(back.island().unwrap().land(wider).obstacle_at(tree), Some(Obstacle::Tree));
    assert_eq!(back.clearing_task(tree, &c).unwrap().rule.obstacle, Obstacle::Tree);
}

#[test]
fn a_grown_land_keeps_the_first_new_nodes_up_to_the_cap() {
    // a land all trees: the kept one holds NODES_MAX - 5 pits by hand; the wider plan holds 20
    // pits by hand in its new strip (and none in the old part), so 5 of them fit
    let trees = LandShape {
        density: vec![(Obstacle::Tree, 1000)],
        start: vec![Rect { at: (0, 0), size: (2, 2) }],
        ..LandShape::open((64, 48))
    };
    let old: BTreeMap<Tile, Option<u16>> =
        (0..NODES_MAX - 5).map(|i| ((10 + (i % 40) as u16, 10 + (i / 40) as u16), Some(CLAY_PIT))).collect();
    let first = keep(LandPlan::new(LandShape { node_edits: old, ..trees.clone() }).unwrap());
    let strip: BTreeMap<Tile, Option<u16>> =
        (0..20).map(|i| ((70 + (i % 4), 5 + i / 4), Some(CLAY_PIT))).collect();
    let wider = keep(LandPlan::new(LandShape { size: (80, 48), node_edits: strip, ..trees }).unwrap());
    assert_eq!(wider.fresh_land().node_count(), 20, "a sound plan on its own");
    let mut p = island();
    run_on(&mut p, first);
    run_on(&mut p, wider);
    let own = p.island().unwrap().land(wider);
    assert_eq!(own.node_count(), NODES_MAX, "the cap, never past it");
    let new: Vec<Tile> = own.nodes().filter(|t| t.0 >= 64).collect();
    assert_eq!(new, vec![(70, 5), (71, 5), (72, 5), (73, 5), (70, 6)], "the first five, row by row");
}

#[test]
fn a_land_made_smaller_shows_only_its_own_tiles_and_keeps_the_rest() {
    let mut p = island();
    run_on(&mut p, &LAND);
    let first = LAND.fresh_land();
    let areas = vec![LAND.areas()[0]];
    let small = keep(LandPlan::new(LandShape { size: (32, 32), areas, ..LAND.shape() }).unwrap());
    let own = p.island().unwrap().land(small);
    assert_eq!(own.size(), (32, 32));
    assert_eq!(own.obstacle_at((40, 40)), None, "off the land");
    assert_eq!(own.node_at((40, 40)), None);
    assert!(own.nodes().all(|(x, z)| x < 32 && z < 32));
    for t in tiles(&own) {
        assert_eq!(own.obstacle_at(t), first.obstacle_at(t), "{t:?}");
    }
    // it runs on the smaller land, and the forest it keeps stays whole
    run_on(&mut p, small);
    assert_eq!(kept(&p), &**first.forest(), "not cut down");
    let back = p.island().unwrap().land(&LAND);
    assert!(
        tiles(&first).all(|t| back.obstacle_at(t) == first.obstacle_at(t)),
        "all back when it grows again"
    );
}

#[test]
fn a_node_on_open_ground_stays_seen_whatever_the_plan_says_of_its_kind() {
    // a stone seen from afar (F15) just past a reachable tree, out of reach itself
    let plan = &*LAND;
    let fresh = plan.fresh_land();
    let reach = duo_pocket::Reach::of(&fresh, &duo_pocket::Cleared::default());
    let (tree, stone) = reachable(plan)
        .into_iter()
        .filter(|&t| fresh.obstacle_at(t) == Some(Obstacle::Tree))
        .find_map(|(x, z)| {
            let beyond = [(x + 1, z), (x, z + 1)].into_iter().chain(x.checked_sub(1).map(|x| (x, z)));
            beyond
                .filter(|&s| fresh.obstacle_at(s).is_some() && !reach.touches(s) && !reach.has(s))
                .map(|s| ((x, z), s))
                .next()
        })
        .expect("a tree with covered ground behind it");
    let seen = keep(
        LandPlan::new(LandShape { node_edits: BTreeMap::from([(stone, Some(ORE_VEIN))]), ..plan.shape() })
            .unwrap(),
    );
    assert!(seen.fresh_land().seen_tiles().any(|t| t == stone), "seen: it stands in the open");
    let mut p = island();
    run_on(&mut p, seen);
    // an update makes the kind hidden: the kept stone still stands in the open, and is found
    let hidden = keep(LandPlan::new(LandShape { seen: BTreeSet::new(), ..seen.shape() }).unwrap());
    assert_eq!(hidden.fresh_land().obstacle_at(stone), fresh.obstacle_at(stone), "a new island's is hidden");
    let own = p.island().unwrap().land(hidden);
    assert!(own.seen_tiles().any(|t| t == stone), "the forest says seen, not the plan");
    let c = Context { plan: hidden, ..open() };
    let g = p.admit(grass(10), &c).unwrap();
    p.clear(g, tree, &c).unwrap();
    live(&mut p, 0, 15, &c);
    assert!(p.island().unwrap().node_on(stone, &CATALOG).is_some(), "found once its neighbour is reached");
}

#[test]
fn the_same_forest_shares_its_tiles_rather_than_copying_them() {
    let mut p = island();
    run_on(&mut p, &LAND);
    let kept = p.island().unwrap().forest().unwrap();
    assert!(Arc::ptr_eq(p.island().unwrap().land(reshuffled()).forest(), kept), "one forest, shared");
}

/// The file holds a section with `tag`.
fn has_section(bytes: &[u8], tag: u16) -> bool {
    let mut at = 14;
    while at < bytes.len() {
        let t = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let len = u32::from_le_bytes(bytes[at + 2..at + 6].try_into().unwrap()) as usize;
        if t == tag {
            return true;
        }
        at += 6 + len;
    }
    false
}
