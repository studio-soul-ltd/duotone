//! The island's land and clock for the app (docs/POCKET_DIMENSION.md "Plan: piece 4c-1"):
//! [`duo_pocket_clock`] runs the island's clock from the app's two clocks, [`duo_pocket_play`]
//! moves it on for what the player did (Q9.5), and
//! [`duo_pocket_obstacle`] says what an obstacle is and who can clear it (the island card's
//! "Clear with…"), or what a node seen from afar is before a Pokémon reaches it (the ore piece).
//! The changes themselves (`clear`, `stop_clearing`) go through crate::pocket_pc's
//! `duo_pocket_pc` like every store change.

use std::collections::BTreeMap;
use std::ffi::c_char;
use std::ptr;

use duo_pocket::catalog::{Thing, Want};
use duo_pocket::{Context, MemberId, Play, Pocket, stars};
use serde::Serialize;

use crate::pocket::{DuoPocket, catalog, game_dex, island_land, land_plan};
use crate::pocket_fit::{best_eight, clearing_task};
use crate::pocket_things::{Amount, amount};
use crate::{DuoEngine, set_error, to_c};

/// What the island and the PC page show of the island's own work: how many tiles are cleared,
/// each tile being cleared with its worker, the Crates and the Materials (4c-3b: the pouch
/// before), how many machines and routes (review B1: the factory's output reaches the Crates
/// with nobody touching the store). A change in it is a
/// store change (the page reads the store again; the island is laid out again only if its
/// layout changed); progress alone is not, and where carriers are goes by
/// `duo_pocket_island_walks`.
#[derive(PartialEq)]
struct Shown {
    cleared: u32,
    clearing: Vec<((u16, u16), Option<MemberId>)>,
    crates: BTreeMap<Thing, u32>,
    materials: duo_pocket::Materials,
    machines: usize,
    routes: usize,
}

fn shown(pocket: &Pocket) -> Option<Shown> {
    let island = pocket.island()?;
    Some(Shown {
        cleared: island.cleared().count(&island_land(island)),
        clearing: island.clearing().iter().map(|j| (j.tile, j.worker)).collect(),
        crates: island.crates().all(),
        materials: pocket.materials().clone(),
        machines: island.machines().len(),
        routes: island.routes().len(),
    })
}

/// Runs the island's clock (duo_pocket::Clock) and the island up to it: `woke` = 1 at the app's
/// start, a return to the foreground and a wake from sleep (`resume`: time away counts, capped),
/// else 0 (`tick`, about once a second). `wall` = the device's clock (Unix seconds); `timer` = a
/// timer of the app's that **keeps counting while the device sleeps** (seconds: `CLOCK_BOOTTIME`,
/// `clock_gettime_nsec_np(CLOCK_MONOTONIC)` on macOS, `GetTickCount64` on Windows; not a
/// steady clock that stops in sleep). `engine` = the loaded engine or NULL (a Pokémon's facts:
/// until it has loaded the island isn't run: the time waits). Gives 1 when what the island and
/// the page show changed (a tile cleared, a clearing started or ended, the Crates, a machine or
/// route: [`Shown`]; the store changed, so the page and the island read it again), 0 when not (or before the Pocket Key), -1 for a null `pocket`. Emulator thread only
/// (as duo_pocket_frame).
///
/// # Safety
/// `pocket` is null or a live handle; `engine` is null or a live engine, both for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_clock(
    pocket: *mut DuoPocket,
    engine: *const DuoEngine,
    wall: i64,
    timer: u64,
    woke: i32,
) -> i32 {
    // SAFETY: the caller's promises.
    unsafe {
        run(pocket, engine, |p| {
            if woke != 0 {
                p.resume(wall, timer);
            } else {
                p.tick(wall, timer);
            }
        })
    }
}

/// Moves the island's clock on for what the player did (Q9.5): `what` 0 a battle won (2
/// minutes), 1 a dungeon room (15), 2 a Gym won (30), and runs the island up to it. Answers as
/// [`duo_pocket_clock`] (1: the land changed), -1 also for an unknown `what`. Emulator thread only.
///
/// # Safety
/// As [`duo_pocket_clock`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_play(pocket: *mut DuoPocket, engine: *const DuoEngine, what: i32) -> i32 {
    let play = match what {
        0 => Play::BattleWon,
        1 => Play::DungeonRoom,
        2 => Play::GymWon,
        _ => {
            set_error("what: 0 a battle, 1 a dungeon room, 2 a Gym");
            return -1;
        }
    };
    // SAFETY: the caller's promises.
    unsafe { run(pocket, engine, |p| p.play(play)) }
}

/// Moves the island's clock with `step`, then runs the island up to it: 1 when what the island
/// shows of the land changed (marked as a store change), 0 when not or before the Pocket Key,
/// -1 for a null `pocket`.
///
/// # Safety
/// As [`duo_pocket_clock`].
unsafe fn run(pocket: *mut DuoPocket, engine: *const DuoEngine, step: impl FnOnce(&mut Pocket)) -> i32 {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_mut() }) else {
        set_error("pocket is null");
        return -1;
    };
    // SAFETY: the caller promises a live engine or null for the call.
    let dex = unsafe { game_dex(engine) };
    let ctx = Context { catalog: catalog(), dex: &dex, limits: p.limits(), plan: land_plan() };
    let pocket = p.keeper.pocket_mut();
    if pocket.island().is_none() {
        return 0;
    }
    let before = shown(pocket);
    step(pocket);
    pocket.settle(&ctx);
    if shown(pocket) == before {
        return 0;
    }
    p.link.island_changed();
    1
}

/// `duo_pocket_obstacle`'s answer: one of two cards, named by `"what"` (the ore piece's review
/// finding 5: each card has only its own fields).
///
/// Rust note: `#[serde(tag = "what")]` writes the variant's name into the object as `"what":
/// "obstacle"` (or `"node"`) beside the struct's own fields.
#[derive(Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
enum LandCard {
    Obstacle(ObstacleView),
    Node(SeenNodeView),
}

/// What covers a tile, and who can clear it.
#[derive(Serialize)]
struct ObstacleView {
    tile: [u16; 2],
    /// `tree`, `rock`, `boulder`, `stump`, `ore_rock`; and its name, as the player reads it.
    kind: &'static str,
    name: String,
    /// The most stars a Pokémon can have (each of `who`'s out of this).
    stars_max: u8,
    /// Badges it needs, and whether the player lacks them.
    badges: u8,
    locked: bool,
    /// Island seconds it takes a one-star Pokémon.
    seconds: u32,
    /// The game's type numbers that clear it well, and the moves that help (the game's numbers).
    types: Vec<u8>,
    moves: Vec<u16>,
    /// One of its four neighbours is reached ground, or it is being cleared already (D3): else a
    /// way must be cleared to it first, and nobody is offered.
    reached: bool,
    /// A worker can be set to it now (`ClearTask::takes_workers`: reached and its badges won).
    /// The cards offer Pokémon and Recommend only by this, never rebuilding it from `locked` and
    /// `reached` (which are for their words).
    takes_workers: bool,
    /// What it leaves in the Crates: amounts (crate::pocket_things) with `most` (`count` to
    /// `most`: rolled by the tile, the ore rock's ore: the ore piece, F14).
    drops: Vec<Drop>,
    /// Who is clearing it now (a member's id), and how far (0–1).
    worker: Option<u32>,
    progress: f32,
    /// Who could clear it (D1b: the best eight, its own worker left out; those that don't fit, 0
    /// stars and twice a one-star's time, only when fewer than eight fit): `{id, place, stars,
    /// seconds, busy}` (`busy`: it has another job now, which it would leave). Empty while it is
    /// locked or not reached.
    who: Vec<Who>,
}

/// An amount it leaves, and the most it may.
///
/// Rust note: `#[serde(flatten)]` writes the amount's fields beside `most` in one object.
#[derive(Serialize)]
struct Drop {
    #[serde(flatten)]
    amount: Amount,
    most: u16,
}

/// A node seen from afar, not reached yet (the ore piece, F15): found once a neighbour of its
/// tile is reached ground, so nobody is set to it (no `takes_workers`: the card offers nobody).
#[derive(Serialize)]
struct SeenNodeView {
    tile: [u16; 2],
    /// Its machine's key (`ore_vein`) and name.
    kind: String,
    name: String,
    /// `small`, `medium`, `large` (null for a kind that isn't sized).
    size: Option<&'static str>,
    /// Badges it needs to be worked once found, and whether the player lacks them.
    badges: u8,
    locked: bool,
    /// What a batch gives: an amount with `most` (`count` = `most`).
    drops: Vec<Drop>,
    /// A plant (4c-3b: an Apricorn tree): the seconds one fruit takes to ripen alone, else null.
    ripens: Option<u32>,
}

fn drop(ctx: &Context, (thing, count, most): (Thing, u16, u16)) -> Drop {
    Drop { amount: amount(ctx.catalog, Want::One(thing), u32::from(count)), most }
}

#[derive(Serialize)]
struct Who {
    id: u32,
    place: u8,
    stars: u8,
    seconds: u32,
    busy: bool,
}

/// What covers tile (`x`, `z`) of the land and who can clear it, as JSON: `"what": "obstacle"`
/// with [`ObstacleView`]'s fields (tile, kind, name, stars_max, badges, locked, seconds, types,
/// moves, reached, takes_workers, drops, worker, progress, who); or `"what": "node"` with
/// [`SeenNodeView`]'s (tile, kind, name, size, badges, locked, drops) for the node seen from afar
/// there that no Pokémon has reached yet. NULL with the error "nothing" when nothing covers it
/// (open ground, cleared, off the land, a node found), "closed" before the Pocket Key, or for a
/// null `pocket`. `engine` as [`duo_pocket_clock`]'s (without it nobody can be told to fit: `who`
/// is empty). Free with `duo_string_free`. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle; `engine` is null or a live engine, both for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_obstacle(
    pocket: *const DuoPocket,
    engine: *const DuoEngine,
    x: u16,
    z: u16,
) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    // SAFETY: the caller promises a live engine or null for the call.
    let dex = unsafe { game_dex(engine) };
    let ctx = Context { catalog: catalog(), dex: &dex, limits: p.limits(), plan: land_plan() };
    match land_card(p.keeper.pocket(), (x, z), &ctx) {
        Ok(view) => match serde_json::to_string(&view) {
            Ok(json) => to_c(json),
            Err(e) => {
                set_error(e);
                ptr::null_mut()
            }
        },
        Err(why) => {
            set_error(why);
            ptr::null_mut()
        }
    }
}

/// The card for `tile`: the obstacle's while one covers it, else the seen node's standing there
/// (open ground with no node, or a node already found: "nothing").
fn land_card(pocket: &Pocket, tile: (u16, u16), ctx: &Context) -> Result<LandCard, &'static str> {
    let island = pocket.island().ok_or("closed")?;
    match island.cleared().obstacle_at(&island_land(island), tile) {
        Some(_) => obstacle_view(pocket, tile, ctx).map(LandCard::Obstacle),
        None => seen_view(island, tile, ctx).map(LandCard::Node),
    }
}

fn obstacle_view(pocket: &Pocket, tile: (u16, u16), ctx: &Context) -> Result<ObstacleView, &'static str> {
    let task = clearing_task(pocket, tile, ctx)?;
    let rule = task.rule;
    let worker = task.job.and_then(|j| j.worker);
    let takes_workers = task.takes_workers();
    let who = if takes_workers {
        best_eight(pocket, ctx, &rule.fitting, &rule.moves, worker)
            .iter()
            .map(|x| Who {
                id: x.id.0,
                place: x.place,
                stars: x.stars(),
                seconds: stars::seconds_for(rule.seconds, x.stars()),
                busy: x.busy,
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(ObstacleView {
        tile: [tile.0, tile.1],
        kind: rule.obstacle.key(),
        name: rule.name.clone(),
        stars_max: stars::STARS_MAX,
        badges: rule.badges,
        locked: task.locked,
        seconds: rule.seconds,
        types: rule.fitting.iter().map(|t| t.0).collect(),
        moves: rule.moves.clone(),
        reached: task.reached,
        takes_workers,
        drops: rule
            .drop_range()
            .into_iter()
            .map(|(m, n, most)| drop(ctx, (Thing::Material(m), n, most)))
            .collect(),
        worker: worker.map(|m| m.0),
        progress: task.progress(),
        who,
    })
}

/// The node seen from afar on `tile`, not found yet (so not reached: it is found as soon as it
/// is), for its card: its name, size and what a batch gives.
fn seen_view(
    island: &duo_pocket::Island,
    tile: (u16, u16),
    ctx: &Context,
) -> Result<SeenNodeView, &'static str> {
    let land = &island_land(island);
    let kind = land.node_at(tile).filter(|_| land.seen_tiles().any(|t| t == tile)).ok_or("nothing")?;
    if island.node_on(tile, ctx.catalog).is_some() {
        return Err("nothing");
    }
    let def = ctx.catalog.machine(kind).ok_or("nothing")?;
    let size = def.size_on(land, tile);
    Ok(SeenNodeView {
        tile: [tile.0, tile.1],
        kind: def.key.clone(),
        name: def.name.clone(),
        size: def.is_sized().then(|| size.key()),
        badges: def.badges,
        locked: !ctx.limits.unlocks(def),
        // (a plant's fruit, one each `ripens` seconds; else what a batch gives)
        drops: match def.plant() {
            Some(plant) => vec![drop(ctx, (plant.fruit, 1, 1))],
            None => def.batch(size).map(|(m, n)| drop(ctx, (m, n, n))).collect(),
        },
        ripens: def.plant().map(|plant| plant.seconds),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_pocket::{Catalog, Dex, Limits, MonBytes, MonFacts, Obstacle, Stat, Type};

    /// A pretend reader: byte 0 the type (both), byte 1 its rarity.
    struct Pretend;
    impl Dex for Pretend {
        fn read(&self, mon: &MonBytes) -> Option<MonFacts> {
            (mon[0] != 0xFF).then_some(MonFacts {
                species: 1,
                form: 0,
                types: [Type(mon[0]); 2],
                base_exp: 60,
                level: 10,
                exp: 1000,
                banked: 0,
                evs: [0; 6],
                moves: [0; 4],
                fully_evolved: false,
                rarity: mon[1],
                ability: 0,
            })
        }
        fn write(&self, _: &mut MonBytes, _: &MonFacts) {}
        fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
            u32::from(level).pow(3)
        }
        fn bank_unit(&self) -> u32 {
            32
        }
    }

    /// The obstacle card on `tile` (a test's tile is covered).
    fn obstacle_of(p: &Pocket, tile: (u16, u16), ctx: &Context) -> ObstacleView {
        match land_card(p, tile, ctx) {
            Ok(LandCard::Obstacle(v)) => v,
            _ => panic!("an obstacle's card at {tile:?}"),
        }
    }

    fn mon(typ: Type, rarity: u8) -> MonBytes {
        let mut m = [0u8; 136];
        m[0] = typ.0;
        m[1] = rarity;
        m
    }

    #[test]
    fn an_obstacle_says_who_can_clear_it_best_first() {
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: crate::pocket_limits::no_badges(),
            plan: land_plan(),
        };
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        let water = p.admit(mon(Type::WATER, 0), &ctx).unwrap();
        let grass = p.admit(mon(Type::GRASS, 0), &ctx).unwrap();
        let gifted = p.admit(mon(Type::BUG, 2), &ctx).unwrap();
        // (a tree next to the meadow, so it can be cleared: D3)
        let reach = duo_pocket::Reach::of(&land_plan().fresh_land(), &duo_pocket::Cleared::default());
        let tree = (0..80)
            .flat_map(|z| (0..104).map(move |x| (x, z)))
            .find(|&t| land_plan().fresh_land().obstacle_at(t) == Some(Obstacle::Tree) && reach.touches(t))
            .unwrap();
        let v = obstacle_of(&p, tree, &ctx);
        assert_eq!((v.kind, v.badges, v.locked, v.seconds), ("tree", 0, false, 15));
        assert_eq!(
            (v.drops.len(), v.drops[0].amount.name.as_deref(), v.drops[0].amount.count),
            (1, Some("Wood"), 3)
        );
        let ids: Vec<u32> = v.who.iter().map(|w| w.id).collect();
        assert_eq!(
            ids,
            vec![gifted.0, grass.0, water.0],
            "two stars first; the water type last, as fewer than eight fit"
        );
        assert_eq!((v.who[0].stars, v.who[0].seconds), (2, 8));
        assert_eq!(
            (v.who[2].stars, v.who[2].seconds),
            (0, 30),
            "it doesn't fit: twice a one-star's 15 s (F1)"
        );
        assert!(v.reached && v.takes_workers);
        // a tree no cleared path reaches: nobody offered, and the card is told it takes nobody
        let far =
            (0..104).map(|x| (x, 0)).find(|&t| land_plan().fresh_land().obstacle_at(t).is_some()).unwrap();
        let v = obstacle_of(&p, far, &ctx);
        assert!(!v.reached && !v.takes_workers && v.who.is_empty());
        // being cleared: its worker and progress; the worker isn't offered it again
        p.clear(grass, tree, &ctx).unwrap();
        let v = obstacle_of(&p, tree, &ctx);
        assert_eq!(v.worker, Some(grass.0));
        assert_eq!(v.who.iter().map(|w| w.id).collect::<Vec<_>>(), vec![gifted.0, water.0]);
        // open ground: nothing
        let a = land_plan().areas()[0].rect;
        assert_eq!(land_card(&p, a.at, &ctx).err(), Some("nothing"));
    }

    #[test]
    fn the_factorys_own_work_is_a_change_and_its_carriers_walk_as_the_rules_run_them() {
        use duo_pocket::catalog::{SAWMILL, WOOD};
        use duo_pocket::factory::End;
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: crate::pocket_limits::no_badges(),
            plan: land_plan(),
        };
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        p.add_material(WOOD, 30);
        let mill = p.place_machine(SAWMILL, (40, 40), 0, &ctx).unwrap();
        assert_eq!(p.put_in(Thing::Material(WOOD), 20, &ctx), Ok(0), "the wood into the Crates");
        let carrier = p.admit(mon(Type::FIGHTING, 0), &ctx).unwrap();
        p.add_route(End::HOUSE, End::Machine(mill), Want::material(WOOD), carrier, &ctx).unwrap();
        let walk = |p: &Pocket| {
            let island = p.island().unwrap();
            crate::island::machines::walk_of(
                &island.routes()[0],
                island,
                &island_land(island),
                p.store(),
                &Pretend,
            )
            .unwrap()
        };
        assert_eq!(walk(&p).leg, flyview::island::walk::Leg::AtStart, "waiting at the house");
        let before = shown(&p);
        let layout =
            serde_json::to_string(&crate::island::layout_of(&p, crate::pocket_limits::no_badges(), |_| {
                Some((1, 0))
            }))
            .unwrap();
        // a few seconds on: the carrier took wood from the Crates, nobody touching the store
        p.tick(1_800_000_004, 4);
        p.settle(&ctx);
        assert!(shown(&p) != before, "the Crates changed: the page must hear of it");
        let after =
            serde_json::to_string(&crate::island::layout_of(&p, crate::pocket_limits::no_badges(), |_| {
                Some((1, 0))
            }))
            .unwrap();
        assert_eq!(after, layout, "but the island's layout is the same: no new island for a trip");
        let w = walk(&p);
        assert!(w.leg == flyview::island::walk::Leg::Going && w.along > 0.0, "on its way ({w:?})");
    }

    #[test]
    fn an_ore_stone_not_reached_yet_has_a_card_and_an_ore_rock_says_its_range() {
        use duo_pocket::catalog::IRON_ORE;
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: crate::pocket_limits::no_badges(),
            plan: land_plan(),
        };
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        // the first ore stone, behind its tree: seen, not reached; nobody to set to it
        let Ok(LandCard::Node(v)) = land_card(&p, (28, 41), &ctx) else { panic!("the stone's card") };
        assert_eq!((v.kind.as_str(), v.name.as_str(), v.size), ("ore_vein", "Ore Stone", Some("small")));
        assert_eq!((v.drops[0].amount.id, v.drops[0].amount.count, v.drops[0].most), (IRON_ORE, 1, 1));
        let json = serde_json::to_value(LandCard::Node(v)).unwrap();
        assert_eq!(json["what"], "node", "the card says which it is");
        assert!(json.get("takes_workers").is_none(), "and it takes nobody: no offer");
        // its tree cleared: found, a machine now (its card is the factory's)
        let grass = p.admit(mon(Type::GRASS, 0), &ctx).unwrap();
        p.clear(grass, (29, 41), &ctx).unwrap();
        p.tick(1_800_003_600, 3600);
        p.settle(&ctx);
        assert_eq!(land_card(&p, (28, 41), &ctx).err(), Some("nothing"));
        // an ore rock: two or three ore (rolled by the tile) and a stone
        let rock = (0..80)
            .flat_map(|z| (0..104).map(move |x| (x, z)))
            .find(|&t| land_plan().fresh_land().obstacle_at(t) == Some(Obstacle::OreRock))
            .expect("the land has ore rocks");
        let v = obstacle_of(&p, rock, &ctx);
        let ranges: Vec<(&str, u32, u16)> = v
            .drops
            .iter()
            .map(|d| (d.amount.name.as_deref().unwrap_or("?"), d.amount.count, d.most))
            .collect();
        assert_eq!(ranges, [("Iron Ore", 2, 3), ("Stone", 1, 1)]);
        assert_eq!((v.kind, v.seconds, v.badges), ("ore_rock", 45, 0));
    }

    #[test]
    fn before_the_key_there_is_no_land() {
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true },
            plan: land_plan(),
        };
        assert_eq!(land_card(&Pocket::new(), (0, 0), &ctx).err(), Some("closed"));
    }
}
