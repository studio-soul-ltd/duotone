//! The store file's land and factory sections (0x0014 cleared, 0x0015 clearing, 0x0016
//! machines, 0x0017 routes, 0x0018 machines' more, 0x0019 forest: their layouts in the parent
//! module's notes), moved out of file.rs
//! (review S4). The writers give a section's body; the readers check it as they go. A box's
//! things and a route's thing are packed `u16`s (crate::catalog::Thing::pack, Want::pack: a
//! material its number as before 4c-3b, an item `0x8000 | id`, a group `0x4000 | id`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::{FileError, Reader, Writer, read_whole};
use crate::catalog::{Thing, Want};
use crate::crates::Holder;
use crate::factory::{End, Leg, MACHINES_MAX, Machine, MachineId, NODES_MAX, ROUTES_MAX, Route, RouteId};
use crate::island::{CLEARING_MAX, ClearJob, Island};
use crate::land::{Cleared, Cover, Forest, LAND_MAX, NodeSize, Obstacle};
use crate::store::{MemberId, Store};

pub(super) fn cleared(island: &Island) -> Vec<u8> {
    let runs = island.cleared.runs();
    let mut w = Writer::default();
    w.u32(runs.len() as u32);
    for (x, z, n) in runs {
        w.u16(x);
        w.u16(z);
        w.u16(n);
    }
    w.0
}

pub(super) fn clearing(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(island.clearing.len() as u8);
    for job in &island.clearing {
        w.u16(job.tile.0);
        w.u16(job.tile.1);
        w.u32(job.worker.map_or(0, |m| m.0));
        w.u32(job.progress);
    }
    w.0
}

pub(super) fn boxed(w: &mut Writer, b: &BTreeMap<Thing, u16>) {
    w.u8(b.len() as u8);
    for (&t, &n) in b {
        w.u16(t.pack());
        w.u16(n);
    }
}

fn end(w: &mut Writer, e: End) {
    match e {
        End::Crates(Holder::House) => {
            w.u8(0);
            w.u16(0);
        }
        End::Machine(id) => {
            w.u8(1);
            w.u16(id);
        }
        End::Crates(Holder::Crate(id)) => {
            w.u8(2);
            w.u16(id);
        }
    }
}

pub(super) fn machines(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.u16(island.next_machine);
    // (the rules keep built machines and nodes each under their caps, 128 + 127: one byte; were
    // there ever more, only as many as the count says are written, so the file still loads)
    debug_assert!(island.machines.len() <= usize::from(u8::MAX), "{} machines", island.machines.len());
    let count = u8::try_from(island.machines.len()).unwrap_or(u8::MAX);
    w.u8(count);
    for m in island.machines.iter().take(usize::from(count)) {
        w.u16(m.id);
        w.u16(m.kind);
        w.u16(m.tile.0);
        w.u16(m.tile.1);
        w.u8(m.turn);
        w.u32(m.progress);
        w.u8(u8::from(m.started));
        w.u32(m.worker.map_or(0, |id| id.0));
        boxed(&mut w, &m.input);
        boxed(&mut w, &m.output);
    }
    w.0
}

pub(super) fn routes(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.u16(island.next_route);
    w.u8(island.routes.len() as u8);
    for r in &island.routes {
        w.u16(r.id);
        end(&mut w, r.from);
        end(&mut w, r.to);
        w.u16(r.want.pack());
        w.u32(r.carrier.map_or(0, |id| id.0));
        w.u16(r.hand);
        w.u8(leg_byte(r.leg));
        w.u32(r.progress);
    }
    w.0
}

pub(super) fn read_cleared(r: &mut Reader) -> Result<Cleared, FileError> {
    let n = r.u32()? as usize;
    if n == 0 || n > usize::from(LAND_MAX) * usize::from(LAND_MAX) {
        return Err(FileError::Invalid("cleared tiles"));
    }
    let mut runs: Vec<(u16, u16, u16)> = Vec::with_capacity(n.min(4096));
    for _ in 0..n {
        let (x, z, len) = (r.u16()?, r.u16()?, r.u16()?);
        let after_last =
            runs.last().is_none_or(|&(px, pz, pn)| (z, u32::from(x)) > (pz, u32::from(px) + u32::from(pn)));
        if len == 0 || u32::from(x) + u32::from(len) > u32::from(LAND_MAX) || z >= LAND_MAX || !after_last {
            return Err(FileError::Invalid("cleared tiles"));
        }
        runs.push((x, z, len));
    }
    Ok(Cleared::from_runs(&runs))
}

pub(super) fn read_clearing(r: &mut Reader, store: &Store) -> Result<Vec<ClearJob>, FileError> {
    let n = usize::from(r.u8()?);
    if n > CLEARING_MAX {
        return Err(FileError::Invalid("too many tiles being cleared"));
    }
    let (mut tiles, mut workers) = (BTreeSet::new(), BTreeSet::new());
    let mut jobs = Vec::with_capacity(n);
    for _ in 0..n {
        let tile = (r.u16()?, r.u16()?);
        let worker = match r.u32()? {
            0 => None,
            id => Some(MemberId(id)),
        };
        let progress = r.u32()?;
        let bad = tile.0 >= LAND_MAX
            || tile.1 >= LAND_MAX
            || !tiles.insert(tile)
            || worker.is_some_and(|w| store.member(w).is_none() || !workers.insert(w))
            || (worker.is_none() && progress == 0);
        if bad {
            return Err(FileError::Invalid("a tile being cleared"));
        }
        jobs.push(ClearJob { tile, worker, progress });
    }
    Ok(jobs)
}

pub(super) fn read_box(r: &mut Reader) -> Result<BTreeMap<Thing, u16>, FileError> {
    let mut b = BTreeMap::new();
    for _ in 0..r.u8()? {
        let (t, n) = (Thing::unpack(r.u16()?), r.u16()?);
        let Some(t) = t.filter(|_| n > 0) else { return Err(FileError::Invalid("a machine's box")) };
        if b.insert(t, n).is_some() {
            return Err(FileError::Invalid("a machine's box"));
        }
    }
    Ok(b)
}

fn read_end(r: &mut Reader) -> Result<End, FileError> {
    match (r.u8()?, r.u16()?) {
        (0, 0) => Ok(End::HOUSE),
        (1, id) => Ok(End::Machine(id)),
        (2, id) if id != 0 => Ok(End::Crates(Holder::Crate(id))),
        _ => Err(FileError::Invalid("a route's end")),
    }
}

/// A route's or a pick's leg in the file: 0 at the start, 1 going, 2 returning.
pub(super) fn leg_byte(leg: Leg) -> u8 {
    match leg {
        Leg::AtStart => 0,
        Leg::Going => 1,
        Leg::Returning => 2,
    }
}

/// The leg a byte names (`None`: none).
pub(super) fn read_leg(b: u8) -> Option<Leg> {
    match b {
        0 => Some(Leg::AtStart),
        1 => Some(Leg::Going),
        2 => Some(Leg::Returning),
        _ => None,
    }
}

fn member_or_none(id: u32) -> Option<MemberId> {
    (id != 0).then_some(MemberId(id))
}

pub(super) fn read_machines(r: &mut Reader) -> Result<(MachineId, Vec<Machine>), FileError> {
    let next = r.u16()?;
    let n = usize::from(r.u8()?);
    if next == 0 || n > MACHINES_MAX + NODES_MAX {
        return Err(FileError::Invalid("machines"));
    }
    let mut ids = BTreeSet::new();
    let mut all = Vec::with_capacity(n);
    for _ in 0..n {
        let (id, kind, tile) = (r.u16()?, r.u16()?, (r.u16()?, r.u16()?));
        let (turn, progress, started, worker) = (r.u8()?, r.u32()?, r.u8()?, member_or_none(r.u32()?));
        let (input, output) = (read_box(r)?, read_box(r)?);
        if id == 0
            || id >= next
            || !ids.insert(id)
            || turn > 3
            || started > 1
            || tile.0 >= LAND_MAX
            || tile.1 >= LAND_MAX
        {
            return Err(FileError::Invalid("a machine"));
        }
        all.push(Machine {
            input,
            output,
            progress,
            started: started == 1,
            worker,
            ..Machine::new(id, kind, tile, turn)
        });
    }
    Ok((next, all))
}

/// A building's kind in the file when there is none.
const NO_BUILDING: u16 = 0xFFFF;

/// Every machine an island holds fits section 0x0018's one-byte count (a constant grown past it
/// fails to build: review finding 9, the codec stays lossless).
const _: () = assert!(MACHINES_MAX + NODES_MAX <= u8::MAX as usize);

/// Section 0x0018's body, for the machines that aren't small, bare and unupgraded (`None`: no
/// such machine, so no section: a file without a stone found or a Mine built is as before).
pub(super) fn machines_more(island: &Island) -> Option<Vec<u8>> {
    let more: Vec<&Machine> = island
        .machines
        .iter()
        .filter(|m| m.node_size != NodeSize::Small || m.building.is_some() || m.step > 0)
        .collect();
    if more.is_empty() {
        return None;
    }
    let mut w = Writer::default();
    w.u8(more.len() as u8);
    for m in more {
        w.u16(m.id);
        w.u8(m.node_size as u8);
        w.u16(m.building.unwrap_or(NO_BUILDING));
        w.u8(m.step);
    }
    Some(w.0)
}

/// Section 0x0018 onto the machines read: each entry's machine there and once, its size 1–3.
pub(super) fn read_machines_more(r: &mut Reader, machines: &mut [Machine]) -> Result<(), FileError> {
    let mut ids = BTreeSet::new();
    for _ in 0..r.u8()? {
        let (id, size, building, step) = (r.u16()?, r.u8()?, r.u16()?, r.u8()?);
        let size = NodeSize::from_number(size).ok_or(FileError::Invalid("a node's size"))?;
        let m = machines.iter_mut().find(|m| m.id == id).filter(|_| ids.insert(id));
        let Some(m) = m else { return Err(FileError::Invalid("a machine's size or building")) };
        m.node_size = size;
        m.building = (building != NO_BUILDING).then_some(building);
        m.step = step;
    }
    Ok(())
}

pub(super) fn read_routes(r: &mut Reader, machines: &[Machine]) -> Result<(RouteId, Vec<Route>), FileError> {
    let next = r.u16()?;
    let n = usize::from(r.u8()?);
    if next == 0 || n > ROUTES_MAX {
        return Err(FileError::Invalid("routes"));
    }
    let there = |e: End| match e {
        End::Crates(Holder::House) => true,
        End::Machine(id) | End::Crates(Holder::Crate(id)) => machines.iter().any(|m| m.id == id),
    };
    let mut ids = BTreeSet::new();
    let mut all = Vec::with_capacity(n);
    for _ in 0..n {
        let (id, from, to, want) = (r.u16()?, read_end(r)?, read_end(r)?, Want::unpack(r.u16()?));
        let (carrier, hand) = (member_or_none(r.u32()?), r.u16()?);
        let leg = read_leg(r.u8()?).ok_or(FileError::Invalid("a route's leg"))?;
        let progress = r.u32()?;
        let bad = id == 0 || id >= next || !ids.insert(id) || from == to || !there(from) || !there(to)
            // (stopped, nothing is held and nobody walks)
            || (carrier.is_none() && (hand > 0 || leg != Leg::AtStart));
        if bad {
            return Err(FileError::Invalid("a route"));
        }
        // (what it holds: its one thing; a group route's is in section 0x001C, crate::file::items)
        let held = match want {
            Want::One(t) if hand > 0 => Some(t),
            _ => None,
        };
        all.push(Route { id, from, to, want, carrier, held, hand, leg, progress });
    }
    Ok((next, all))
}

/// Every working Pokémon is stored and has one job: a seat, a tile, a machine or a route.
pub(super) fn one_job_each(island: &Island, store: &Store) -> Result<(), FileError> {
    let mut seen = BTreeSet::new();
    let seats = island.stations.iter().flat_map(|s| &s.seats).filter_map(|s| s.worker);
    let tiles = island.clearing.iter().filter_map(|j| j.worker);
    let machines = island.machines.iter().filter_map(|m| m.worker);
    let routes = island.routes.iter().filter_map(|r| r.carrier);
    for w in seats.chain(tiles).chain(machines).chain(routes) {
        if store.member(w).is_none() || !seen.insert(w) {
            return Err(FileError::Invalid("a Pokémon with two jobs, or one not stored"));
        }
    }
    Ok(())
}

/// No obstacle on a tile, in the forest's nibbles.
const NO_OBSTACLE: u8 = 0xF;
/// A tile the forest hasn't rolled (re-review N1: one a grown land never had), in its nibbles.
const NOT_ROLLED: u8 = 0xE;
// (an obstacle's number takes one nibble, 0xE and 0xF being taken: a 15th kind would be read as
// a tile not rolled, so the list stops at 14 kinds, numbers 0..=13: reviews F6, N1)
const _: () = assert!(Obstacle::ALL.len() < NOT_ROLLED as usize);

/// A forest as text (F19): the file's `0x0019 forest` section's body in hex, two lowercase
/// digits a byte. The island's layout carries it to the island's view (engine/capi's layout,
/// flyview's `LandLayout::forest`), so the view draws the forest the island keeps.
pub fn forest_hex(f: &Forest) -> String {
    let bytes = forest(f);
    let mut text = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        // Rust note: `write!` into a `String` appends to it (std::fmt::Write); it can't fail.
        let _ = write!(text, "{b:02x}");
    }
    text
}

/// A forest from its text ([`forest_hex`]), checked as the file's section is.
pub fn read_forest_hex(text: &str) -> Result<Forest, FileError> {
    let bad = FileError::Invalid("a forest's text");
    let digit = |d: u8| char::from(d).to_digit(16).map(|n| n as u8);
    let digits = text.as_bytes();
    if digits.len() % 2 != 0 {
        return Err(bad);
    }
    let bytes = digits
        .chunks(2)
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect::<Option<Vec<u8>>>()
        .ok_or(bad)?;
    read_forest(&bytes)
}

/// A forest section's whole body (nothing may follow it).
pub(super) fn read_forest(bytes: &[u8]) -> Result<Forest, FileError> {
    read_whole(bytes, read_forest_body)
}

pub(super) fn forest(f: &Forest) -> Vec<u8> {
    let mut w = Writer::default();
    let (width, depth) = f.size();
    w.u16(width);
    w.u16(depth);
    w.u64(f.seed());
    let nibble = |c: &Option<Cover>| match c {
        None => NOT_ROLLED,
        Some(c) => c.obstacle.map_or(NO_OBSTACLE, |o| o as u8),
    };
    // Rust note: `chunks(2)` walks the slice two at a time (the last one alone when it's odd).
    for pair in f.tiles().chunks(2) {
        let high = pair.get(1).map_or(NO_OBSTACLE, nibble);
        w.u8(nibble(&pair[0]) | high << 4);
    }
    let nodes: Vec<_> = f.nodes().iter().filter_map(|&(x, z)| Some((x, z, f.get((x, z))?.node?))).collect();
    w.u16(nodes.len() as u16);
    for (x, z, (kind, size)) in nodes {
        w.u16(x);
        w.u16(z);
        w.u16(kind);
        w.u8(size as u8);
    }
    w.0
}

fn read_forest_body(r: &mut Reader) -> Result<Forest, FileError> {
    let (width, depth) = (r.u16()?, r.u16()?);
    if width == 0 || depth == 0 || width > LAND_MAX || depth > LAND_MAX {
        return Err(FileError::Invalid("the forest's size"));
    }
    let seed = r.u64()?;
    let count = usize::from(width) * usize::from(depth);
    let cover = |n: u8| match n {
        NOT_ROLLED => Ok(None),
        NO_OBSTACLE => Ok(Some(Cover::default())),
        n => Obstacle::from_id(n)
            .map(|o| Some(Cover { obstacle: Some(o), node: None }))
            .ok_or(FileError::Invalid("a forest's obstacle")),
    };
    let mut tiles = Vec::with_capacity(count);
    for byte in r.take(count.div_ceil(2))? {
        tiles.push(cover(byte & 0xF)?);
        if tiles.len() < count {
            tiles.push(cover(byte >> 4)?);
        } else if byte >> 4 != NO_OBSTACLE {
            return Err(FileError::Invalid("a forest's last nibble"));
        }
    }
    let nodes = r.u16()?;
    if usize::from(nodes) > NODES_MAX {
        return Err(FileError::Invalid("more nodes in the forest than an island holds"));
    }
    let mut last: Option<usize> = None;
    for _ in 0..nodes {
        let (x, z, kind) = (r.u16()?, r.u16()?, r.u16()?);
        let size = NodeSize::from_number(r.u8()?).ok_or(FileError::Invalid("a forest node's size"))?;
        if x >= width || z >= depth {
            return Err(FileError::Invalid("a forest node off the land"));
        }
        let i = usize::from(z) * usize::from(width) + usize::from(x);
        if last.is_some_and(|l| i <= l) {
            return Err(FileError::Invalid("the forest's nodes out of order"));
        }
        last = Some(i);
        let Some(tile) = &mut tiles[i] else {
            return Err(FileError::Invalid("a forest node on a tile not rolled"));
        };
        tile.node = Some((kind, size));
    }
    Forest::new((width, depth), seed, tiles).ok_or(FileError::Invalid("the forest"))
}
