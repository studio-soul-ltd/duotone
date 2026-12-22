//! The store file's sections for 4c-3b's things (0x001A crates, 0x001B picks, 0x001C things
//! more: their layouts in the parent module's notes). The writers give a section's body (`None`:
//! nothing to write, so no section: a file without crates, picks or loads is as before); the
//! readers check it as they go, against the machines and routes already read.

use std::collections::BTreeSet;

use super::land::{boxed, leg_byte, read_box, read_leg};
use super::{FileError, Reader, Writer};
use crate::catalog::Thing;
use crate::crates::{Crates, Holder};
use crate::factory::{Machine, Route};
use crate::island::Island;
use crate::picking::Pick;
use crate::store::{MemberId, Store};

/// Section 0x001A's body: each holder's things (`None`: the Crates hold nothing).
pub(super) fn crates(island: &Island) -> Option<Vec<u8>> {
    let held = island.crates.by_holder();
    if held.is_empty() {
        return None;
    }
    let mut w = Writer::default();
    w.len16(held.len());
    for (holder, things) in held {
        w.u16(holder.pack());
        w.len16(things.len());
        for (thing, &n) in things {
            w.u16(thing.pack());
            w.u16(n);
        }
    }
    Some(w.0)
}

/// Section 0x001A: each holder once, the house or a machine of 0x0016; each thing once, a thing
/// (never a group), at least 1. Whether a crate's machine is a crate is the catalog's (the reader
/// has none): one that isn't keeps what it holds and takes nothing new (crate::crates).
pub(super) fn read_crates(r: &mut Reader, machines: &[Machine]) -> Result<Crates, FileError> {
    let bad = || FileError::Invalid("the Crates");
    let mut crates = Crates::default();
    let mut holders = BTreeSet::new();
    for _ in 0..r.u16()? {
        let holder = Holder::unpack(r.u16()?);
        let there = match holder {
            Holder::House => true,
            Holder::Crate(id) => machines.iter().any(|m| m.id == id),
        };
        if !there || !holders.insert(holder) {
            return Err(bad());
        }
        let mut things = BTreeSet::new();
        for _ in 0..r.u16()? {
            let (thing, n) = (Thing::unpack(r.u16()?), r.u16()?);
            let Some(thing) = thing.filter(|t| n > 0 && things.insert(*t)) else { return Err(bad()) };
            crates.set(holder, thing, n);
        }
    }
    Ok(crates)
}

/// Section 0x001B's body (`None`: nobody is picking).
pub(super) fn picks(island: &Island) -> Option<Vec<u8>> {
    if island.picks.is_empty() {
        return None;
    }
    let mut w = Writer::default();
    w.u8(island.picks.len() as u8);
    for p in &island.picks {
        w.u16(p.plant);
        w.u32(p.picker.0);
        w.u16(p.thing.pack());
        w.u16(p.to.pack());
        w.u8(leg_byte(p.leg));
        w.u32(p.progress);
    }
    Some(w.0)
}

/// Section 0x001B: each pick's plant once and its picker once, its thing a thing (never a
/// group), its leg one there is: else the bytes are damaged and the file refused. A pick that is
/// only out of date is **dropped, never refusing the file** (the plan's section 4 "The file"; the
/// review of 4c-3b branch 1, finding 1): one whose plant isn't a machine of 0x0016 (the fruit
/// goes with it), whose picker isn't stored, or whose holder isn't the house or a machine there
/// (the fruit back on its plant, as [`Island::drop_pick`] does).
pub(super) fn read_picks(
    r: &mut Reader,
    machines: &mut [Machine],
    store: &Store,
) -> Result<Vec<Pick>, FileError> {
    let (mut plants, mut pickers) = (BTreeSet::new(), BTreeSet::new());
    let mut all = Vec::new();
    for _ in 0..r.u8()? {
        let (plant, picker, thing) = (r.u16()?, MemberId(r.u32()?), Thing::unpack(r.u16()?));
        let (to, leg, progress) = (Holder::unpack(r.u16()?), read_leg(r.u8()?), r.u32()?);
        let (Some(thing), Some(leg)) = (thing, leg) else { return Err(FileError::Invalid("a pick")) };
        if !plants.insert(plant) || !pickers.insert(picker) {
            return Err(FileError::Invalid("a pick"));
        }
        let p = Pick { plant, picker, thing, to, leg, progress };
        let to_there = match to {
            Holder::House => true,
            Holder::Crate(id) => machines.iter().any(|m| m.id == id),
        };
        let Some(m) = machines.iter_mut().find(|m| m.id == plant) else { continue };
        if store.member(picker).is_some() && to_there {
            all.push(p);
        } else if p.holds_fruit() {
            let have = m.output.entry(thing).or_insert(0);
            *have = have.saturating_add(1);
        }
    }
    Ok(all)
}

/// Section 0x001C's body: what a route holding a load holds whose route carries a group (its one
/// thing is the route's own otherwise), and what each batch under way took (`None`: neither).
pub(super) fn things_more(island: &Island) -> Option<Vec<u8>> {
    let routes: Vec<&Route> =
        island.routes.iter().filter(|r| r.held.is_some() && r.want.thing().is_none()).collect();
    let machines: Vec<&Machine> = island.machines.iter().filter(|m| !m.took.is_empty()).collect();
    if routes.is_empty() && machines.is_empty() {
        return None;
    }
    let mut w = Writer::default();
    w.u8(routes.len() as u8);
    for r in routes {
        w.u16(r.id);
        w.u16(r.held.map_or(0, Thing::pack));
    }
    w.u8(machines.len() as u8);
    for m in machines {
        w.u16(m.id);
        boxed(&mut w, &m.took);
    }
    Some(w.0)
}

/// Section 0x001C onto the routes and machines read: each route there once, carrying a group and
/// holding a load, its thing a thing; each machine there once with a batch under way.
pub(super) fn read_things_more(
    r: &mut Reader,
    routes: &mut [Route],
    machines: &mut [Machine],
) -> Result<(), FileError> {
    let mut ids = BTreeSet::new();
    for _ in 0..r.u8()? {
        let (id, thing) = (r.u16()?, Thing::unpack(r.u16()?));
        let route = routes
            .iter_mut()
            .find(|x| x.id == id && x.hand > 0 && x.want.thing().is_none())
            .filter(|_| ids.insert(id));
        let (Some(route), Some(thing)) = (route, thing) else {
            return Err(FileError::Invalid("a route's load"));
        };
        route.held = Some(thing);
    }
    ids.clear();
    for _ in 0..r.u8()? {
        let id = r.u16()?;
        let took = read_box(r)?;
        let m = machines.iter_mut().find(|m| m.id == id && m.started).filter(|_| ids.insert(id));
        let Some(m) = m else { return Err(FileError::Invalid("a batch's inputs")) };
        m.took = took;
    }
    Ok(())
}

/// Every route holding a load knows what it holds (a group route's from 0x001C).
pub(super) fn loads_known(routes: &[Route]) -> Result<(), FileError> {
    if routes.iter().any(|r| r.hand > 0 && r.held.is_none()) {
        return Err(FileError::Invalid("a route's load"));
    }
    Ok(())
}
