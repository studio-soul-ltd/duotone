//! Where each Pokémon on a job is (moved out of mod.rs: re-review R2-1): who clears which tile,
//! works which machine, walks which route, and the land's tiles the places hold.

use std::collections::HashMap;

use super::layout::{self, Layout};
use super::place::{self, Place};
use super::{land, walk, Away};

/// The jobs in a layout, by member id: who clears which tile, works which machine, walks which
/// route.
pub(super) fn jobs(
    layout: &Layout,
    land: &land::Land,
    held: &dyn Fn(duo_pocket::land::Tile) -> bool,
) -> HashMap<u32, Away> {
    let clearing = layout.land.clearing.iter().filter_map(|c| Some((c.member?, Away::Clearing(c.tile))));
    let machines = layout.land.machines.iter().filter_map(|m| Some((m.worker?, Away::Machine(m.id))));
    let routes = layout
        .land
        .routes
        .iter()
        .filter_map(|r| Some((r.carrier?, Away::Walking(walk_of(r, land, held, None)))));
    clearing.chain(machines).chain(routes).collect()
}

/// The house, a station or a decoration stands on the land's `tile` (the places know them; the
/// land doesn't).
pub(super) fn held_by_places(places: &[Place], (x, z): duo_pocket::land::Tile) -> bool {
    places.iter().any(|p| {
        let (px, pz) = (f32::from(x) - p.origin.0, f32::from(z) - p.origin.1);
        (0.0..f32::from(p.size.0)).contains(&px)
            && (0.0..f32::from(p.size.1)).contains(&pz)
            && matches!(
                p.taken(px as u16, pz as u16),
                Some(place::Taken::Fixed(_) | place::Taken::Decoration(_))
            )
    })
}

/// A picker's walk between its plant and its crate (their stopping points, as a route's).
pub(super) fn pick_walk(
    w: &layout::PickWalk,
    land: &land::Land,
    held: &dyn Fn(duo_pocket::land::Tile) -> bool,
) -> walk::Walk {
    let mid = |[x, z]: [u16; 2]| (f32::from(x) + 0.5, f32::from(z) + 0.5);
    let (from, to) = (land.end_at(w.from, mid(w.to), held), land.end_at(w.to, mid(w.from), held));
    walk::Walk { from, to, leg: w.leg, along: w.along, seconds: w.leg_seconds }
}

/// Route `r`'s walk between its ends' stopping points ([`land::Land::end_at`]), as `at` says
/// (none yet: waiting at the start).
pub(super) fn walk_of(
    r: &layout::RouteLayout,
    land: &land::Land,
    held: &dyn Fn(duo_pocket::land::Tile) -> bool,
    at: Option<&layout::RouteWalk>,
) -> walk::Walk {
    let mid = |[x, z]: [u16; 2]| (f32::from(x) + 0.5, f32::from(z) + 0.5);
    let (from, to) = (land.end_at(r.from, mid(r.to), held), land.end_at(r.to, mid(r.from), held));
    let (leg, along, seconds) =
        at.map_or((walk::Leg::AtStart, 0.0, 1.0), |w| (w.leg, w.along, w.leg_seconds));
    walk::Walk { from, to, leg, along, seconds }
}
