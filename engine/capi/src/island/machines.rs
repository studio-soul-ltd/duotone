//! The island's factory as the view shows it (Pocket piece 4c-2): the machines and routes in the
//! layout, and where each carrier is now ([`duo_pocket_island_walks`], for `duo_island_walks`:
//! review B1). Moved out of island.rs (review R3).

use std::ffi::c_char;
use std::ptr;

use duo_pocket::{Dex, Land, factory, picking};
use flyview::island::layout::{
    MachineLayout, MachineState, PickWalk, RouteLayout, RouteWalk, SeenLayout, Walks,
};
use flyview::island::walk::Leg;

use super::json_to_c;
use crate::pocket::{DuoPocket, catalog, game_dex, island_land};
use crate::{DuoEngine, set_error};

/// The island's machines as the view draws them: its kit part (the kind's key; the building's,
/// for a node with one over it: the Mine over an ore stone), its tiles, what it is doing, and a
/// node's ground spread by its size ([`spread_of`]).
pub(super) fn machines_of(island: &duo_pocket::Island, limits: duo_pocket::Limits) -> Vec<MachineLayout> {
    let catalog = catalog();
    island
        .machines()
        .iter()
        .filter_map(|m| {
            let w = factory::Working::of(m, catalog)?;
            let r = w.rect()?;
            // (a node found before its badges stands idle: the runner doesn't run it either)
            let runs = limits.unlocks(w.own) && (m.worker.is_some() || w.rate_alone() > 0);
            let state = if m.output_full(&w) {
                MachineState::Full
            } else if m.started && runs {
                MachineState::Working
            } else {
                MachineState::Idle
            };
            Some(MachineLayout {
                id: m.id,
                kind: w.runs().key.to_string(),
                tile: [r.at.0, r.at.1],
                size: [r.size.0, r.size.1],
                turn: m.turn,
                worker: m.worker.map(|w| w.0),
                state,
                spread: spread_of(w.own, m.node_size),
                node: w.own.is_node().then_some([m.tile.0, m.tile.1]),
            })
        })
        .collect()
}

/// The kit part for a sized node's spread on the ground (`ore_vein_spread_large`: the ore piece,
/// F8), `None` for a kind that isn't sized.
fn spread_of(def: &duo_pocket::catalog::MachineDef, size: duo_pocket::NodeSize) -> Option<String> {
    def.is_sized().then(|| format!("{}_spread_{}", def.key, size.key()))
}

/// The nodes seen from afar that the island hasn't found yet (the ore piece, F15): each tile,
/// its kit part and spread.
pub(super) fn seen_of(island: &duo_pocket::Island, land: &Land) -> Vec<SeenLayout> {
    let catalog = catalog();
    land.seen_tiles()
        .filter(|&t| island.node_on(t, catalog).is_none())
        .filter_map(|t| {
            let def = catalog.machine(land.node_at(t)?)?;
            Some(SeenLayout {
                tile: [t.0, t.1],
                kind: def.key.to_string(),
                spread: spread_of(def, def.size_on(land, t)),
            })
        })
        .collect()
}

/// The island's routes as the view draws them: their ends and carrier only. Where a carrier is
/// goes by [`duo_pocket_island_walks`], so a carrier walking never changes the layout (review
/// R1: no new island for it).
pub(super) fn routes_of(island: &duo_pocket::Island, land: &Land) -> Vec<RouteLayout> {
    let catalog = catalog();
    let tile = |e| factory::end_tile(e, island.machines(), catalog, land).map(|(x, z)| [x as u16, z as u16]);
    island
        .routes()
        .iter()
        .filter_map(|r| {
            Some(RouteLayout {
                id: r.id,
                from: tile(r.from)?,
                to: tile(r.to)?,
                carrier: r.carrier.map(|c| c.0),
            })
        })
        .collect()
}

/// Where route `r`'s carrier is, as the view shows it: its stage (the rules' `Route::stage`, by
/// name), how far along its leg, a leg's seconds at its pace. A carrier whose record doesn't
/// read is shown waiting at the start, as the rules leave it (review N3). `None` for a route
/// whose ends aren't there. `land` is the island's ([`island_land`], made once for all its
/// routes: review F4).
pub(crate) fn walk_of(
    r: &factory::Route,
    island: &duo_pocket::Island,
    land: &Land,
    store: &duo_pocket::Store,
    dex: &dyn Dex,
) -> Option<RouteWalk> {
    let catalog = catalog();
    let tiles = factory::distance(r.from, r.to, island.machines(), catalog, land)?;
    let facts = r.carrier.and_then(|c| store.member(c)).and_then(|m| dex.read(&m.mon));
    let Some(facts) = facts else {
        let seconds = tiles.max(1) * catalog.carry.walk_seconds;
        return Some(RouteWalk { id: r.id, leg: Leg::AtStart, along: 0.0, leg_seconds: seconds as f32 });
    };
    let seconds = factory::leg_seconds(catalog, &facts, tiles).max(1);
    let along = (r.progress as f32 / seconds as f32).min(1.0);
    let leg = match r.stage(seconds) {
        factory::Stage::AtStart => Leg::AtStart,
        factory::Stage::Going => Leg::Going,
        factory::Stage::AtEnd => Leg::AtEnd,
        factory::Stage::Returning => Leg::Returning,
    };
    Some(RouteWalk { id: r.id, leg, along, leg_seconds: seconds as f32 })
}

/// Where pick `p`'s picker is, as the view shows it (4c-3b): its stage (the rules'
/// `Pick::stage`, by name: picking at the plant, carrying the fruit to its holder, waiting there
/// while the Crates are full, walking back), how far along its leg, and its trip's ends (the
/// rules' `picking::Trip`). `None` when its plant is gone or its picker's record doesn't read (the
/// rules drop such a pick).
pub(crate) fn pick_walk_of(
    p: &picking::Pick,
    island: &duo_pocket::Island,
    land: &Land,
    store: &duo_pocket::Store,
    dex: &dyn Dex,
) -> Option<PickWalk> {
    let facts = store.member(p.picker).and_then(|m| dex.read(&m.mon))?;
    let trip = picking::Trip::of(p, island.machines(), catalog(), land, &facts)?;
    let need = p.need(&trip).max(1);
    let (leg, along) = match p.stage(&trip) {
        factory::Stage::AtStart => (Leg::AtStart, 0.0),
        factory::Stage::Going => (Leg::Going, p.progress as f32 / need as f32),
        factory::Stage::AtEnd => (Leg::AtEnd, 1.0),
        factory::Stage::Returning => (Leg::Returning, (p.progress as f32 / need as f32).min(1.0)),
    };
    let tile = |(x, z): (u32, u32)| [x as u16, z as u16];
    Some(PickWalk {
        member: p.picker.0,
        from: tile(trip.from),
        to: tile(trip.to),
        leg,
        along,
        leg_seconds: trip.walk.max(1) as f32,
    })
}

/// Where every route's carrier and every picker is now (`duo_island_walks`'s `walks`), as JSON
/// `{routes: [{id, leg ("at_start", "going", "returning", "at_end"), along, leg_seconds}],
/// picks: [{member, from, to, leg, along, leg_seconds}]}` (flyview::island::layout::Walks): the
/// app sends it to the island as the island's clock steps, so carriers and pickers walk as the
/// rules run them without a new layout (review B1). `engine` = the loaded engine or NULL (a
/// carrier's pace: without it, every carrier waits and nobody picks). Both lists empty before the
/// Pocket Key; NULL for a null `pocket`. Free with `duo_string_free`. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle; `engine` is null or a live engine, both for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_island_walks(
    pocket: *const DuoPocket,
    engine: *const DuoEngine,
) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    // SAFETY: the caller promises a live engine or null for the call.
    let dex = unsafe { game_dex(engine) };
    let pocket = p.keeper.pocket();
    let walks = pocket.island().map_or_else(Walks::default, |island| {
        let land = island_land(island);
        let store = pocket.store();
        Walks {
            routes: island.routes().iter().filter_map(|r| walk_of(r, island, &land, store, &dex)).collect(),
            picks: island
                .picks()
                .iter()
                .filter_map(|p| pick_walk_of(p, island, &land, store, &dex))
                .collect(),
        }
    });
    json_to_c(&walks)
}
