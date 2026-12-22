//! The store's own file: round trips, the version-1 fixture, the sections' rules, and damaged
//! files refused without a panic (docs/POCKET_DIMENSION.md Q25).

mod common;

use std::collections::BTreeMap;
use std::sync::LazyLock;

use common::*;
use duo_pocket::catalog::{
    ABILITY_HARVEST, APRICORN, APRICORN_TREES, APRICORNS, BALL_WORKSHOP, BRICKS, CLAY, Goods, IRON_ORE, MINE,
    ORE_VEIN, PLANKS, POTION, RIFT_CRYSTAL, STONE, Thing, WOOD, WOODEN_CRATE, Want,
};
use duo_pocket::factory::{End, Leg};
use duo_pocket::file::{
    FIRST_OPTIONAL_TAG, FileError, MAGIC, TAG_CLOCK, TAG_CRATES, TAG_DECORATIONS, TAG_FOREST,
    TAG_MACHINES_MORE, TAG_MATERIALS, TAG_MEMBERS, TAG_PAY, TAG_PICKS, TAG_STATIONS, TAG_THINGS_MORE,
    TAG_TIPS, TAG_VIEW, TIME_LIMIT,
};
use duo_pocket::gains::WORKED_MAX;
use duo_pocket::island::Work;
use duo_pocket::{
    Context, Decoration, Holder, LandPlan, LandShape, Limits, MemberId, NodeSize, PcOrder, Pocket,
    PocketError, Stat,
};

/// The version-1 fixture, written by `make_the_version_1_fixture`. **Version 1 is a draft until
/// the 7.2 update ships** (src/file.rs): until then a deliberate change to the layout may remake
/// the fixture; the release commit freezes it, and from then on a failing
/// `version_1_fixture_loads_and_writes_back_the_same` means old saves broke: give the file a new
/// version (or a new section) instead.
const FIXTURE: &[u8] = include_bytes!("fixtures/pocket_v1.bin");
/// The version-1 fixture as it was before the fit piece (2026-12-14): no heads-up count, no pay
/// built up (sections 0x8003, 0x8004), a station mine. Kept as an old file that must still load.
const BEFORE_FIT: &[u8] = include_bytes!("fixtures/pocket_v1_before_fit.bin");
/// The version-1 fixture as it was before the ore piece (2026-12-14): the station mine with a
/// worker and a cart, no section 0x0018. Kept as an old file that must still load.
const BEFORE_ORE: &[u8] = include_bytes!("fixtures/pocket_v1_before_ore.bin");
/// The version-1 fixture as it was before F19 (2026-12-15): the island has run but keeps no
/// forest (no section 0x0019). Kept as an old file that must still load.
const BEFORE_FOREST: &[u8] = include_bytes!("fixtures/pocket_v1_before_forest.bin");
/// The version-1 fixture as it was before 4c-3b (2026-12-15): the pouch (section 0x0012, now
/// the player's Materials), no crates, picks or plants (no sections 0x001A-0x001C). Kept as an
/// old file that must still load, and write back byte for byte.
const BEFORE_ITEMS: &[u8] = include_bytes!("fixtures/pocket_v1_before_items.bin");

/// Where the busy island's ore stone stands: just east of the stand-in land's start (its west
/// neighbour is the start, so it is found at once), large.
const STONE_TILE: (u16, u16) = (26, 17);

/// Where the busy island's red Apricorn tree stands (4c-3b): north of the stone, just east of
/// the start (found at once).
const TREE_TILE: (u16, u16) = (26, 14);

/// The stand-in land with a large ore stone at [`STONE_TILE`] and the tiles round it cleared by
/// hand, so a Mine fits there, and a red Apricorn tree at [`TREE_TILE`].
static ORE_LAND: LazyLock<LandPlan> = LazyLock::new(|| {
    let stand_in = LandPlan::stand_in();
    let round = [(26, 16), (26, 18), (27, 16), (27, 17), (27, 18)];
    LandPlan::new(LandShape {
        edits: round.into_iter().map(|t| (t, None)).collect(),
        node_edits: BTreeMap::from([(STONE_TILE, Some(ORE_VEIN)), (TREE_TILE, Some(APRICORN_TREES[0]))]),
        size_edits: BTreeMap::from([(STONE_TILE, NodeSize::Large)]),
        ..stand_in.shape()
    })
    .unwrap()
});

/// A context on [`ORE_LAND`] with `badges`.
fn ore(badges: u8) -> Context<'static> {
    Context {
        catalog: &CATALOG,
        dex: &DEX,
        limits: Limits { level_cap: 100, ev_ceiling: 252, badges, known: true },
        plan: &ORE_LAND,
    }
}

/// An island with something in every part of the file: workers, a planted farm with harvests,
/// an ore stone found with a Mine over it, upgraded once and worked, bench orders still queued
/// and a tray, a machine with two seats, the pouch, upgrades, a level-up not yet seen,
/// decorations, the game it belongs to, the heads-up shown twice, pay built up; and 4c-3b's: a
/// crate holding things, the Crates' things, a Ball Workshop whose "any Apricorn" carrier waits
/// at its full box with a load, and a free Pokémon of two Grow helpers walking back from picking
/// the red Apricorn tree.
fn busy_pocket() -> Pocket {
    let c = ore(4);
    let mut p = island();
    let farmer = p.admit(grass(10), &c).unwrap();
    p.plant(FARM, 0, &c).unwrap();
    p.assign(farmer, FARM, 0, &c).unwrap();
    let miner = p.admit(mon(74, [duo_pocket::Type::ROCK, duo_pocket::Type::GROUND], 12), &c).unwrap();
    let stone = p.island().unwrap().node_on(STONE_TILE, &CATALOG).expect("found: its tile is reached").id;
    for (m, n) in [(STONE, 20), (PLANKS, 10), (BRICKS, 10), (IRON_ORE, 10)] {
        p.add_material(m, n);
    }
    p.build_on(stone, MINE, &c).unwrap();
    p.upgrade_machine(stone, &c).unwrap();
    p.work_machine(stone, miner, &c).unwrap();
    let trainee = p.admit(electric(2), &c).unwrap();
    p.assign(trainee, MACHINE, 0, &c).unwrap();
    p.add_material(STONE, 40);
    p.add_material(IRON_ORE, 50);
    p.add_material(RIFT_CRYSTAL, 25);
    p.build(duo_pocket::catalog::UP_MORE_SPACE, None, &c).unwrap();
    p.build(duo_pocket::catalog::UP_MACHINE_SEAT, Some(Stat::Speed), &c).unwrap();
    let second = p.admit(fire(20), &c).unwrap();
    p.assign(second, MACHINE, 1, &c).unwrap();
    p.order(BENCH, 0, 3, &c).unwrap(); // Poké Balls: done
    p.order(BENCH, 3, 20, &c).unwrap(); // Super Potions, 2.5 min each: still queued
    let crafter = p.admit(fire(15), &c).unwrap();
    p.assign(crafter, BENCH, 0, &c).unwrap();
    // 4c-3b: a crate and the Workshop by the house, Apricorns and more in the Crates (ten kinds
    // at the house, the Bricks in the crate), an "any Apricorn" route, two Grow helpers free
    p.add_material(PLANKS, 16);
    let a = p.place_machine(WOODEN_CRATE, (14, 22), 0, &c).unwrap();
    let shop = p.place_machine(BALL_WORKSHOP, (16, 22), 0, &c).unwrap();
    for m in APRICORNS {
        stock(&mut p, m, 3, &c);
    }
    for (m, n) in [(CLAY, 5), (WOOD, 5), (BRICKS, 3)] {
        stock(&mut p, m, n, &c);
    }
    p.put_in(Thing::Item(POTION), 2, &c).unwrap();
    // (a Normal type carries three: the box's tenth Apricorn leaves two in its hand, waiting)
    let carrier = p.admit(mon(506, [duo_pocket::Type::NORMAL, duo_pocket::Type::NORMAL], 12), &c).unwrap();
    p.add_route(End::Crates(Holder::Crate(a)), End::Machine(shop), Want::Group(APRICORN), carrier, &c)
        .unwrap();
    for _ in 0..2 {
        p.admit(with_ability(fire(10), ABILITY_HARVEST), &c).unwrap();
    }
    live(&mut p, 0, 21 * MIN, &c);
    p.place_decoration(lamp(3, 9)).unwrap();
    p.place_decoration(Decoration { place: 0, kind: "fence".into(), tile: [4, 9], turn: 1 }).unwrap();
    p.generation = 7;
    p.trainer = 0x1234_5678;
    p.fit_tip_seen(false);
    p.fit_tip_seen(false);
    p
}

/// The file without its optional sections (so a test can add sections at its end in tag order).
fn without_optional(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes[..14].to_vec();
    let mut at = 14;
    while at < bytes.len() {
        let t = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let len = u32::from_le_bytes(bytes[at + 2..at + 6].try_into().unwrap()) as usize;
        if t < FIRST_OPTIONAL_TAG {
            out.extend_from_slice(&bytes[at..at + 6 + len]);
        }
        at += 6 + len;
    }
    let len = (out.len() - 14) as u32;
    out[10..14].copy_from_slice(&len.to_le_bytes());
    out
}

fn lamp(x: u16, z: u16) -> Decoration {
    Decoration { place: 0, kind: "lamp".into(), tile: [x, z], turn: 0 }
}

/// Where section `tag`'s body starts in a file, and its length.
fn section(bytes: &[u8], tag: u16) -> (usize, usize) {
    let mut at = 14;
    while at < bytes.len() {
        let t = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let len = u32::from_le_bytes(bytes[at + 2..at + 6].try_into().unwrap()) as usize;
        if t == tag {
            return (at + 6, len);
        }
        at += 6 + len;
    }
    panic!("no section {tag:#x}");
}

/// Whether the file has a section with this tag.
fn has_section(bytes: &[u8], tag: u16) -> bool {
    let mut at = 14;
    while at < bytes.len() {
        let t = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        if t == tag {
            return true;
        }
        at += 6 + u32::from_le_bytes(bytes[at + 2..at + 6].try_into().unwrap()) as usize;
    }
    false
}

/// The file with `extra` bytes added at its end, its length field put right.
fn with_extra(bytes: &[u8], extra: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    out.extend_from_slice(extra);
    let len = (out.len() - 14) as u32;
    out[10..14].copy_from_slice(&len.to_le_bytes());
    out
}

#[test]
fn a_file_reads_back_as_it_was() {
    let p = busy_pocket();
    let bytes = p.save();
    let q = Pocket::load(&bytes).unwrap();
    assert_eq!(q.save(), bytes);
    assert_eq!(q.store(), p.store());
    assert_eq!(q.island().unwrap().stations(), p.island().unwrap().stations());
    assert_eq!(q.materials(), p.materials());
    assert_eq!(q.island().unwrap().crates(), p.island().unwrap().crates());
    assert_eq!(q.island().unwrap().clock().now(), p.island().unwrap().clock().now());
    assert_eq!(q.generation, 7);
}

#[test]
fn a_store_without_an_island_reads_back() {
    let mut p = Pocket::new();
    p.admit(grass(5), &open()).unwrap();
    let q = Pocket::load(&p.save()).unwrap();
    assert_eq!(q, p);
}

#[test]
fn a_loaded_island_runs_on_exactly_as_one_never_saved() {
    let c = ore(4);
    let mut a = busy_pocket();
    let mut b = Pocket::load(&a.save()).unwrap();
    let now = a.island().unwrap().clock().now();
    for p in [&mut a, &mut b] {
        p.resume(T0 + now as i64 + 3600, 0);
        p.settle(&c);
    }
    assert_eq!(a.save(), b.save());
}

#[test]
#[ignore = "writes the version-1 fixture: run once, never again (saves keep the format for ever)"]
fn make_the_version_1_fixture() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pocket_v1.bin");
    std::fs::write(path, busy_pocket().save()).unwrap();
}

#[test]
fn version_1_fixture_loads_and_writes_back_the_same() {
    let p = Pocket::load(FIXTURE).unwrap();
    assert_eq!(p.save(), FIXTURE, "version 1's layout changed");
    assert_eq!(&FIXTURE[..8], MAGIC);
    assert_eq!(u16::from_le_bytes([FIXTURE[8], FIXTURE[9]]), 1);
    assert_eq!(p.generation, 7);
    assert_eq!(p.trainer, 0x1234_5678);
    assert_eq!(
        p.decorations(),
        [lamp(3, 9), Decoration { place: 0, kind: "fence".into(), tile: [4, 9], turn: 1 }]
    );
    // the store
    assert_eq!(p.store().space(), 24);
    let ids: Vec<u32> = p.store().members().iter().map(|m| m.id.0).collect();
    assert_eq!(ids, [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(facts(&p.store().member(MemberId(1)).unwrap().mon).species, 540);
    assert_eq!(p.store().member(MemberId(3)).unwrap().unseen_from, Some(2));
    // the island
    let island = p.island().unwrap();
    assert_eq!(
        island.forest().map(|f| &**f),
        Some(&**ORE_LAND.fresh_land().forest()),
        "the forest it first ran with"
    );
    assert_eq!(island.clock().now(), 21 * MIN);
    assert_eq!(island.clock().seen_wall(), T0 + 21 * 60);
    let st = island.stations();
    assert_eq!(st.len(), 3, "farm, bench, machine: no station mine (F12)");
    match &st[usize::from(FARM)].work {
        Work::Farm { crop, bin } => {
            assert_eq!(*crop, Some(0));
            assert_eq!(bin.loads, vec![Goods { what: Thing::Item(155), count: 3 }; 3]);
        }
        _ => panic!("station 0 is the farm"),
    }
    assert_eq!(st[usize::from(FARM)].seats[0].worker, Some(MemberId(1)));
    match &st[usize::from(BENCH)].work {
        Work::Bench { orders, tray } => {
            assert_eq!(orders.len(), 1, "Super Potions still queued");
            assert_eq!(orders[0].recipe, 3);
            assert!(orders[0].left > 0 && orders[0].left < 20);
            assert_eq!(orders[0].paid, vec![(IRON_ORE, 2), (RIFT_CRYSTAL, 1)]);
            assert!(tray.contains(&Goods { what: Thing::Item(4), count: 3 }));
        }
        _ => panic!("station 1 is the bench"),
    }
    assert!(st[usize::from(BENCH)].seats[0].progress > 0, "a craft half made");
    assert!(matches!(st[usize::from(MACHINE)].work, Work::Machine { stat: Stat::Speed }));
    let seats: Vec<Option<MemberId>> = st[usize::from(MACHINE)].seats.iter().map(|s| s.worker).collect();
    assert_eq!(seats, [Some(MemberId(3)), Some(MemberId(4))]);
    assert_eq!(held(&p, STONE), 40 - 12 - 6);
    let built: Vec<u16> = island.built().iter().copied().collect();
    assert_eq!(built, [duo_pocket::catalog::UP_MORE_SPACE, duo_pocket::catalog::UP_MACHINE_SEAT]);
    // the fit piece's optional sections: the heads-up shown twice, pay built up
    assert_eq!(p.store().fit_tips(), 2);
    assert!(p.store().fit_tip());
    assert!(p.store().members().iter().any(|m| m.worked > 0));
    // the ore piece's: the large stone, its Mine upgraded once, worked by member 2, ore made
    let stone = island.node_on(STONE_TILE, &CATALOG).unwrap();
    assert_eq!((stone.node_size, stone.building, stone.step), (NodeSize::Large, Some(MINE), 1));
    assert_eq!(stone.worker, Some(MemberId(2)));
    assert!(
        stone.output.get(&Thing::Material(IRON_ORE)).is_some_and(|&n| n > 0 && n % 3 == 0),
        "{:?}",
        stone.output
    );
    assert!(has_section(FIXTURE, TAG_MACHINES_MORE));
    // 4c-3b's: the crate holding two Potions; the Crates' Apricorns, Clay, Wood and Bricks at the
    // house; member 7 walking back from the red tree, its Apricorn in; member 6 at the Workshop's
    // full box holding two White Apricorns ("any Apricorn": section 0x001C)
    let crate_id = island.machines().iter().find(|m| m.kind == WOODEN_CRATE).unwrap().id;
    let held = island.crates().by_holder();
    assert_eq!(held[&Holder::Crate(crate_id)], BTreeMap::from([(Thing::Item(POTION), 2)]));
    assert_eq!(held[&Holder::House][&Thing::Material(CLAY)], 5);
    assert_eq!(
        island.crates().count_want(Want::Group(APRICORN), &CATALOG),
        11,
        "21 less 11 carried, a picked one"
    );
    let tree = island.machines().iter().find(|m| m.tile == TREE_TILE).unwrap();
    let pick = island.picks()[0];
    assert_eq!((pick.plant, pick.picker, pick.leg), (tree.id, MemberId(7), Leg::Returning));
    let r = &island.routes()[0];
    assert_eq!((r.want, r.held, r.hand), (Want::Group(APRICORN), Some(Thing::Material(APRICORNS[3])), 2));
    assert_eq!(r.from, End::Crates(Holder::Crate(crate_id)));
    for tag in [TAG_CRATES, TAG_PICKS, TAG_THINGS_MORE] {
        assert!(has_section(FIXTURE, tag), "{tag:#x}");
    }
}

#[test]
fn a_file_from_before_4c_3b_loads_and_writes_back_the_same() {
    let p = Pocket::load(BEFORE_ITEMS).unwrap();
    assert_eq!(p.save(), BEFORE_ITEMS, "nothing new written for an island without the Crates");
    let pouch: BTreeMap<u16, u16> = p.materials().all().iter().map(|(&m, &n)| (m, n)).collect();
    assert_eq!(pouch, old_pouch(BEFORE_ITEMS), "its pouch is the player's Materials");
    let island = p.island().unwrap();
    assert!(island.crates().is_empty() && island.picks().is_empty());
}

/// The busy file with section `tag`'s body changed by `damage` (the section's length kept).
fn damaged(tag: u16, damage: impl FnOnce(&mut [u8])) -> Result<Pocket, FileError> {
    let mut bytes = busy_pocket().save();
    let (at, len) = section(&bytes, tag);
    damage(&mut bytes[at..at + len]);
    Pocket::load(&bytes)
}

#[test]
fn damaged_crates_picks_and_loads_are_refused() {
    // 0x001A: u16 holders { u16 holder, u16 things { u16 thing, u16 count } }, the house first
    let orphan = damaged(TAG_CRATES, |b| b[2..4].copy_from_slice(&999u16.to_le_bytes()));
    assert_eq!(orphan.err(), Some(FileError::Invalid("the Crates")), "a holder that isn't there");
    let group = damaged(TAG_CRATES, |b| b[6..8].copy_from_slice(&(0x4000u16 | APRICORN).to_le_bytes()));
    assert_eq!(group.err(), Some(FileError::Invalid("the Crates")), "a group in the Crates");
    // 0x001B: u8 picks { u16 plant, u32 picker, u16 thing, u16 holder, u8 leg, u32 progress }
    let group = damaged(TAG_PICKS, |b| b[7..9].copy_from_slice(&(0x4000u16 | APRICORN).to_le_bytes()));
    assert_eq!(group.err(), Some(FileError::Invalid("a pick")), "a pick of a group");
    assert_eq!(damaged(TAG_PICKS, |b| b[11] = 3).err(), Some(FileError::Invalid("a pick")), "no leg 3");
    // 0x001C: u8 routes { u16 route id, u16 thing }: route 1 carries a group; none carries one thing
    let one = damaged(TAG_THINGS_MORE, |b| b[1..3].copy_from_slice(&2u16.to_le_bytes()));
    assert_eq!(one.err(), Some(FileError::Invalid("a route's load")), "a route that isn't there");
    let thing = damaged(TAG_THINGS_MORE, |b| b[3..5].copy_from_slice(&(0x4000u16 | APRICORN).to_le_bytes()));
    assert_eq!(thing.err(), Some(FileError::Invalid("a route's load")), "a group in hand");
}

#[test]
fn a_route_carrying_one_thing_has_no_load_in_section_0x001c() {
    // the busy file's group route made a one-thing route (its want, in section 0x0017): its load
    // is its own thing, so a 0x001C line for it is damage
    let mut bytes = busy_pocket().save();
    let (at, _) = section(&bytes, duo_pocket::file::TAG_ROUTES);
    // (u16 next, u8 count, then u16 id, end from (3), end to (3), u16 want)
    let want = at + 3 + 2 + 3 + 3;
    assert_eq!(u16::from_le_bytes([bytes[want], bytes[want + 1]]), 0x4000 | APRICORN);
    bytes[want..want + 2].copy_from_slice(&APRICORNS[3].to_le_bytes());
    assert_eq!(Pocket::load(&bytes).err(), Some(FileError::Invalid("a route's load")));
}

#[test]
fn a_pick_out_of_date_is_dropped_on_read_never_refusing_the_file() {
    // (the plan's section 4 "The file"; the review of 4c-3b branch 1, finding 1)
    let good = busy_pocket().save();
    let tree = |p: &Pocket| {
        let i = p.island().unwrap();
        i.machines().iter().find(|m| m.tile == TREE_TILE).unwrap().output.clone()
    };
    let before = tree(&Pocket::load(&good).unwrap());
    // its picker not stored (walking back: its fruit already in, nothing back on the tree)
    let p = damaged(TAG_PICKS, |b| b[3..7].copy_from_slice(&99u32.to_le_bytes())).unwrap();
    assert!(p.island().unwrap().picks().is_empty());
    assert_eq!(tree(&p), before);
    // its holder a crate that isn't there, the fruit still in hand: back on the tree
    let p = damaged(TAG_PICKS, |b| {
        b[9..11].copy_from_slice(&999u16.to_le_bytes());
        b[11] = 1; // going
    })
    .unwrap();
    assert!(p.island().unwrap().picks().is_empty());
    assert_eq!(tree(&p).values().sum::<u16>(), before.values().sum::<u16>() + 1, "the fruit back");
    // its plant gone: the pick with it
    let p = damaged(TAG_PICKS, |b| b[1..3].copy_from_slice(&999u16.to_le_bytes())).unwrap();
    assert!(p.island().unwrap().picks().is_empty());
}

/// The materials an old file's station mine held in its cart (its stations section read by
/// hand: the rules read the mine only to empty it).
fn old_cart(bytes: &[u8]) -> BTreeMap<u16, u16> {
    let (at, _) = section(bytes, TAG_STATIONS);
    let mut r = at;
    let mut take = |n: usize| {
        r += n;
        &bytes[r - n..r]
    };
    let u16_of = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
    let mut cart = BTreeMap::new();
    for _ in 0..take(1)[0] {
        let kind = take(1)[0];
        let seats = take(1)[0];
        take(8 * usize::from(seats));
        match kind {
            0 => {
                take(2);
                take(1);
                skip_goods(&mut take, None);
            }
            1 => {
                take(1);
                skip_goods(&mut take, Some(&mut cart));
            }
            2 => {
                for _ in 0..u16_of(take(2)) {
                    take(4);
                    let n = take(1)[0];
                    take(4 * usize::from(n));
                }
                skip_goods(&mut take, None);
            }
            _ => {
                take(1);
            }
        }
    }
    cart
}

/// Reads a goods list off `take`, adding its materials to `into`.
fn skip_goods<'a>(take: &mut impl FnMut(usize) -> &'a [u8], mut into: Option<&mut BTreeMap<u16, u16>>) {
    let u16_of = |b: &[u8]| u16::from_le_bytes([b[0], b[1]]);
    for _ in 0..u16_of(take(2)) {
        let (what, id, count) = (take(1)[0], u16_of(take(2)), u16_of(take(2)));
        if let (1, Some(c)) = (what, into.as_deref_mut()) {
            *c.entry(id).or_insert(0) += count;
        }
    }
}

/// The pouch an old file holds (its section read by hand).
fn old_pouch(bytes: &[u8]) -> BTreeMap<u16, u16> {
    let (at, _) = section(bytes, TAG_MATERIALS);
    let n = usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
    (0..n)
        .map(|k| {
            let e = at + 2 + 4 * k;
            (u16::from_le_bytes([bytes[e], bytes[e + 1]]), u16::from_le_bytes([bytes[e + 2], bytes[e + 3]]))
        })
        .collect()
}

#[test]
fn a_file_from_before_the_fit_piece_loads() {
    let p = Pocket::load(BEFORE_FIT).unwrap();
    assert_eq!(p.store().fit_tips(), 0, "the heads-up not shown yet");
    assert!(p.store().members().iter().all(|m| m.worked == 0), "no pay built up");
    assert_eq!(p.store().members().len(), 5);
    assert_eq!(p.island().unwrap().stations().len(), 3, "its station mine gone (F12)");
    assert_eq!(Pocket::load(&p.save()).unwrap(), p, "written back without it, and read the same");
}

#[test]
fn an_island_from_before_the_forest_writes_down_the_land_at_its_next_run() {
    let mut p = Pocket::load(BEFORE_FOREST).unwrap();
    assert!(p.island().unwrap().forest().is_none());
    assert!(!has_section(&p.save(), TAG_FOREST), "written back as it was");
    p.resume(T0 + 22 * 60, 0);
    p.settle(&ore(4));
    assert_eq!(p.island().unwrap().forest().map(|f| &**f), Some(&**ORE_LAND.fresh_land().forest()));
    assert!(has_section(&p.save(), TAG_FOREST));
    let back = Pocket::load(&p.save()).unwrap();
    assert_eq!(back.island().unwrap().forest(), p.island().unwrap().forest(), "and kept");
}

#[test]
fn an_old_islands_mine_empties_its_cart_into_the_materials() {
    let cart = old_cart(BEFORE_ORE);
    assert!(!cart.is_empty(), "the old fixture's mine had found something");
    let before = old_pouch(BEFORE_ORE);
    let p = Pocket::load(BEFORE_ORE).unwrap();
    let island = p.island().unwrap();
    for (m, n) in &cart {
        let had = before.get(m).copied().unwrap_or(0);
        assert_eq!(held(&p, *m), had + n, "material {m}: nothing lost");
    }
    // the mine is gone, its worker free (member 2), the rest where it was
    let kinds: Vec<&str> = island
        .stations()
        .iter()
        .map(|s| match s.work {
            Work::Farm { .. } => "farm",
            Work::Bench { .. } => "bench",
            Work::Machine { .. } => "machine",
        })
        .collect();
    assert_eq!(kinds, ["farm", "bench", "machine"]);
    assert!(!island.has_job(MemberId(2)), "the miner has no job now");
    assert_eq!(island.stations()[usize::from(FARM)].seats[0].worker, Some(MemberId(1)));
    assert_eq!(island.stations()[usize::from(MACHINE)].seats.len(), 2);
    // a stand-in for the old cart's upgrade (1) in `built` reads and does nothing
    let again = Pocket::load(&p.save()).unwrap();
    assert_eq!(again, p);
    assert!(!has_section(&p.save(), TAG_MACHINES_MORE), "no stone, no Mine: no new section");
}

#[test]
fn a_stones_size_and_its_mine_round_trip_and_damage_is_refused() {
    let p = busy_pocket();
    let bytes = p.save();
    let back = Pocket::load(&bytes).unwrap();
    let stone = back.island().unwrap().node_on(STONE_TILE, &CATALOG).unwrap();
    assert_eq!((stone.node_size, stone.building, stone.step), (NodeSize::Large, Some(MINE), 1));
    let (at, len) = section(&bytes, TAG_MACHINES_MORE);
    assert_eq!(len, 1 + 6, "one machine: id, size, building, step");
    let mut bad = bytes.clone();
    bad[at + 3] = 4; // no size 4
    assert_eq!(Pocket::load(&bad), Err(FileError::Invalid("a node's size")));
    let mut bad = bytes.clone();
    bad[at + 1..at + 3].copy_from_slice(&999u16.to_le_bytes()); // no machine 999
    assert_eq!(Pocket::load(&bad), Err(FileError::Invalid("a machine's size or building")));
}

#[test]
fn the_heads_up_count_and_the_pay_round_trip() {
    let mut p = busy_pocket();
    let bytes = p.save();
    assert!(has_section(&bytes, TAG_TIPS) && has_section(&bytes, TAG_PAY));
    let (at, len) = section(&bytes, TAG_TIPS);
    assert_eq!(&bytes[at..at + len], &[2]);
    let back = Pocket::load(&bytes).unwrap();
    assert_eq!(back.store(), p.store(), "every member's pay, the count");
    assert_eq!(back.save(), bytes);
    // "Don't tell me again": never again, and saved so
    p.fit_tip_seen(true);
    let q = Pocket::load(&p.save()).unwrap();
    assert_eq!((q.store().fit_tips(), q.store().fit_tip()), (duo_pocket::store::FIT_TIPS_MAX, false));
    // a new store writes neither section
    let fresh = island().save();
    assert!(!has_section(&fresh, TAG_TIPS) && !has_section(&fresh, TAG_PAY));
}

#[test]
fn a_damaged_pay_or_tips_section_never_refuses_the_file() {
    let bytes = busy_pocket().save();
    let (pay, len) = section(&bytes, TAG_PAY);
    let count = usize::from(u16::from_le_bytes([bytes[pay], bytes[pay + 1]]));
    assert_eq!(len, 2 + 8 * count);
    // an entry for a Pokémon not stored: dropped; one past a day: capped at a day
    let mut bad = bytes.clone();
    bad[pay + 2..pay + 6].copy_from_slice(&999u32.to_le_bytes());
    let p = Pocket::load(&bad).unwrap();
    assert!(p.store().member(MemberId(999)).is_none());
    let mut bad = bytes.clone();
    bad[pay + 6..pay + 10].copy_from_slice(&u32::MAX.to_le_bytes());
    let first = MemberId(u32::from_le_bytes(bytes[pay + 2..pay + 6].try_into().unwrap()));
    assert_eq!(Pocket::load(&bad).unwrap().store().member(first).unwrap().worked, WORKED_MAX);
    // a count past the most reads as the most
    let (tips, _) = section(&bytes, TAG_TIPS);
    let mut bad = bytes.clone();
    bad[tips] = 200;
    assert_eq!(Pocket::load(&bad).unwrap().store().fit_tips(), duo_pocket::store::FIT_TIPS_MAX);
}

#[test]
fn an_unknown_optional_section_is_kept_and_written_back() {
    let good = busy_pocket().save();
    let newer = with_extra(&good, &[0xFF, 0x80, 3, 0, 0, 0, 7, 8, 9]); // tag 0x80FF, 3 bytes
    let p = Pocket::load(&newer).unwrap();
    assert_eq!(p.save(), newer);
}

#[test]
fn the_pc_order_is_written_only_once_chosen() {
    let mut p = busy_pocket();
    let plain = p.save();
    assert!(!has_section(&plain, TAG_VIEW), "a player who never sorted: no view section");
    p.set_pc_order(PcOrder::Arrival);
    assert_eq!(p.save(), plain, "arrival chosen without ever sorting: the file as before");
    p.set_pc_order(PcOrder::Level);
    let sorted = p.save();
    assert_eq!(Pocket::load(&sorted).unwrap().pc_order(), PcOrder::Level);
    assert_eq!(section(&sorted, TAG_VIEW).1, 1, "one byte: the order's number");
    p.set_pc_order(PcOrder::Arrival);
    let back = p.save();
    assert_eq!(Pocket::load(&back).unwrap().pc_order(), PcOrder::Arrival);
    assert_eq!(Pocket::load(&back).unwrap().save(), back, "an explicit arrival is kept as written");
}

#[test]
fn a_newer_view_section_is_kept_byte_for_byte() {
    let good = without_optional(&busy_pocket().save());
    // a newer Duotone's order (number 9) with a byte it added, and its optional section 0x8000
    let newer = with_extra(&good, &[0x00, 0x80, 1, 0, 0, 0, 5, 0x01, 0x80, 2, 0, 0, 0, 9, 42]);
    let mut p = Pocket::load(&newer).unwrap();
    assert_eq!(p.pc_order(), PcOrder::Arrival, "an order this version doesn't know shows as arrival");
    assert_eq!(p.save(), newer, "decode -> encode: identical bytes");
    p.set_pc_order(PcOrder::Name);
    let again = p.save();
    assert_eq!(Pocket::load(&again).unwrap().pc_order(), PcOrder::Name);
    let (at, len) = section(&again, TAG_VIEW);
    assert_eq!(&again[at..at + len], &[PcOrder::Name as u8, 42], "only the first byte changed");
    assert!(has_section(&again, 0x8000), "the newer section is still there, in tag order");
}

#[test]
fn an_unknown_required_section_is_refused() {
    let good = without_optional(&busy_pocket().save());
    let newer = with_extra(&good, &[0x50, 0x00, 0, 0, 0, 0]); // tag 0x0050, nothing in it
    assert_eq!(Pocket::load(&newer), Err(FileError::UnknownSection(0x50)));
    let early = with_extra(&good, &[0x05, 0x00, 0, 0, 0, 0]); // after 0x0013: out of order
    assert_eq!(Pocket::load(&early), Err(FileError::Invalid("sections out of order")));
}

#[test]
fn impossible_values_are_refused() {
    let good = busy_pocket().save();
    let (members, _) = section(&good, TAG_MEMBERS);
    let mut bad = good.clone();
    bad[members..members + 4].copy_from_slice(&u32::MAX.to_le_bytes()); // next member id
    assert!(matches!(Pocket::load(&bad), Err(FileError::Invalid(_))));
    let mut bad = good.clone();
    bad[members + 6 + 5] = 101; // the first member's happiness
    assert_eq!(Pocket::load(&bad), Err(FileError::Invalid("happiness")));
    let (clock, _) = section(&good, TAG_CLOCK);
    let mut bad = good.clone();
    bad[clock..clock + 8].copy_from_slice(&(TIME_LIMIT + 1).to_le_bytes());
    assert!(matches!(Pocket::load(&bad), Err(FileError::Invalid(_))));
    // a damaged forest refuses the whole file (review F8): a size of 0, a node off the land
    let (forest, _) = section(&good, TAG_FOREST);
    let mut bad = good.clone();
    bad[forest..forest + 2].copy_from_slice(&0u16.to_le_bytes());
    assert_eq!(Pocket::load(&bad), Err(FileError::Invalid("the forest's size")));
    let (w, d) = (
        u16::from_le_bytes([good[forest], good[forest + 1]]),
        u16::from_le_bytes([good[forest + 2], good[forest + 3]]),
    );
    let nodes = forest + 4 + 8 + (usize::from(w) * usize::from(d)).div_ceil(2);
    assert!(u16::from_le_bytes([good[nodes], good[nodes + 1]]) > 0, "the busy land holds nodes");
    let mut bad = good.clone();
    bad[nodes + 2..nodes + 4].copy_from_slice(&w.to_le_bytes()); // the first node's x
    assert_eq!(Pocket::load(&bad), Err(FileError::Invalid("a forest node off the land")));
}

/// Every single byte of a file changed to a handful of values: each load either refuses it or
/// gives a pocket that can be run, changed and saved, never a panic (review L1).
#[test]
fn flipped_bytes_never_panic() {
    let c = ore(4);
    let good = busy_pocket().save();
    for at in 0..good.len() {
        for v in [0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF, good[at] ^ 0x10] {
            let mut bad = good.clone();
            bad[at] = v;
            if let Ok(mut p) = Pocket::load(&bad) {
                p.resume(T0 + 86_400, 0);
                p.settle(&c);
                let _ = p.admit(grass(5), &c);
                let _ = Pocket::load(&p.save()).unwrap();
            }
        }
    }
}

#[test]
fn damaged_files_are_refused() {
    let good = busy_pocket().save();
    assert_eq!(Pocket::load(b"not a pocket"), Err(FileError::BadMagic));
    assert_eq!(Pocket::load(&good[..good.len() - 1]), Err(FileError::Truncated));
    let mut longer = good.clone();
    longer.push(0);
    assert_eq!(Pocket::load(&longer), Err(FileError::TrailingBytes));
    let mut newer = good.clone();
    newer[8] = 2;
    assert_eq!(Pocket::load(&newer), Err(FileError::NewerVersion(2)));
    // every shorter file is refused, never a panic
    for n in 0..good.len() {
        assert!(Pocket::load(&good[..n]).is_err(), "{n} bytes");
    }
}

#[test]
fn a_seat_naming_a_pokemon_not_stored_is_refused() {
    let c = open();
    let mut p = island();
    let id = p.admit(grass(5), &c).unwrap();
    p.assign(id, FARM, 0, &c).unwrap();
    let mut bytes = p.save();
    // the first member's id: after the next id (4) and the count (2)
    let (members, _) = section(&bytes, TAG_MEMBERS);
    let at = members + 6;
    assert_eq!(u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()), id.0);
    bytes[at] = 0;
    assert!(matches!(Pocket::load(&bytes), Err(FileError::Invalid(_))));
}

#[test]
fn decorations_follow_the_rules() {
    let mut p = Pocket::new();
    assert_eq!(p.place_decoration(lamp(1, 1)), Ok(0));
    assert_eq!(p.place_decoration(lamp(1, 1)), Err(PocketError::TileTaken));
    assert_eq!(p.place_decoration(Decoration { place: 1, ..lamp(2, 2) }), Err(PocketError::NoSuchPlace));
    assert_eq!(p.place_decoration(Decoration { turn: 4, ..lamp(2, 2) }), Err(PocketError::BadDecoration));
    assert_eq!(
        p.place_decoration(Decoration { kind: String::new(), ..lamp(2, 2) }),
        Err(PocketError::BadDecoration)
    );
    let long = "x".repeat(duo_pocket::decor::KIND_MAX + 1);
    assert_eq!(p.place_decoration(Decoration { kind: long, ..lamp(2, 2) }), Err(PocketError::BadDecoration));
    assert_eq!(p.place_decoration(lamp(2, 2)), Ok(1));
    assert_eq!(p.remove_decoration(0), Ok(lamp(1, 1)));
    assert_eq!(p.decorations(), [lamp(2, 2)]);
    assert_eq!(p.remove_decoration(5), Err(PocketError::NoSuchDecoration));
    for x in 0..duo_pocket::decor::PER_PLACE_MAX as u16 - 1 {
        p.place_decoration(lamp(100 + x, 0)).unwrap();
    }
    assert_eq!(p.place_decoration(lamp(0, 50)), Err(PocketError::NoRoom), "a full place");
    // a full place's file reads back
    let q = Pocket::load(&p.save()).unwrap();
    assert_eq!(q.decorations(), p.decorations());
}

#[test]
fn a_file_with_two_decorations_on_one_tile_is_refused() {
    let mut p = Pocket::new();
    p.place_decoration(lamp(1, 1)).unwrap();
    p.place_decoration(lamp(1, 2)).unwrap();
    let mut bytes = p.save();
    // the second one's z (count u16, then place u8, x u16, z u16 …; an entry is 7 bytes and the kind: 11 for "lamp")
    let (body, _) = section(&bytes, TAG_DECORATIONS);
    let second_z = body + 2 + 11 + 3;
    assert_eq!(u16::from_le_bytes([bytes[second_z], bytes[second_z + 1]]), 2);
    bytes[second_z] = 1;
    assert_eq!(Pocket::load(&bytes), Err(FileError::Invalid("two decorations on one tile")));
}
