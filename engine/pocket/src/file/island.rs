//! The store file's island sections, read (the island's own: 0x0010 clock, 0x0011 stations,
//! 0x0013 built; then its land: 0x0014-0x001C and the optional 0x8005 since and 0x8006 sped_up; their layouts in the
//! parent module's notes). Moved out of file.rs as it is (the 4c-3b branch 3 review, finding 3).

use std::collections::BTreeSet;
use std::sync::Arc;

use super::items::{loads_known, read_crates, read_picks, read_things_more};
use super::land::{
    one_job_each, read_cleared, read_clearing, read_forest, read_machines, read_machines_more, read_routes,
};
use super::{
    FileError, NO_CROP, Reader, STATION_BENCH, STATION_FARM, STATION_MACHINE, STATION_MINE, TAG_BUILT,
    TAG_CLEARED, TAG_CLEARING, TAG_CLOCK, TAG_CRATES, TAG_FOREST, TAG_MACHINES, TAG_MACHINES_MORE, TAG_PICKS,
    TAG_ROUTES, TAG_SINCE, TAG_SPED_UP, TAG_STATIONS, TAG_THINGS_MORE, TIME_LIMIT, read_whole, since,
    sped_up,
};
use crate::catalog::{MaterialId, Thing};
use crate::clock::Clock;
use crate::crates::Materials;
use crate::island::{Island, MACHINE_SEATS_MAX, Order, Seat, Station, Work};
use crate::land::Cleared;
use crate::store::{MemberId, Store};
use crate::types::Stat;

/// The island and its land, from the file's sections (`section`: a known section's body by its
/// tag); an old file's station mine's cart goes into `materials`. `None`: no island yet (then no
/// land section may be there).
pub(super) fn read<'a>(
    section: &dyn Fn(u16) -> Option<&'a [u8]>,
    store: &Store,
    materials: &mut Materials,
) -> Result<Option<Island>, FileError> {
    let mut island = match [TAG_CLOCK, TAG_STATIONS, TAG_BUILT].map(section) {
        [None, None, None] => None,
        [Some(c), Some(s), Some(b)] => Some(read_island(c, s, b, store, materials)?),
        _ => return Err(FileError::Invalid("part of the island missing")),
    };
    let land = [
        TAG_CLEARED,
        TAG_CLEARING,
        TAG_MACHINES,
        TAG_ROUTES,
        TAG_MACHINES_MORE,
        TAG_FOREST,
        TAG_CRATES,
        TAG_PICKS,
        TAG_THINGS_MORE,
    ]
    .map(section);
    match &mut island {
        None if land.iter().any(Option::is_some) => return Err(FileError::Invalid("land without an island")),
        None => {}
        Some(island) => {
            if let Some(body) = land[0] {
                island.cleared = read_whole(body, read_cleared)?;
            }
            if let Some(body) = land[1] {
                island.clearing = read_whole(body, |r| read_clearing(r, store))?;
            }
            if let Some(body) = land[2] {
                (island.next_machine, island.machines) = read_whole(body, read_machines)?;
            }
            if let Some(body) = land[3] {
                (island.next_route, island.routes) = read_whole(body, |r| read_routes(r, &island.machines))?;
            }
            if let Some(body) = land[4] {
                read_whole(body, |r| read_machines_more(r, &mut island.machines))?;
            }
            if let Some(body) = land[5] {
                island.forest = Some(Arc::new(read_forest(body)?));
            }
            if let Some(body) = land[6] {
                island.crates = read_whole(body, |r| read_crates(r, &island.machines))?;
            }
            if let Some(body) = land[7] {
                island.picks = read_whole(body, |r| read_picks(r, &mut island.machines, store))?;
            }
            if let Some(body) = land[8] {
                read_whole(body, |r| read_things_more(r, &mut island.routes, &mut island.machines))?;
            }
            if let Some(body) = section(TAG_SINCE) {
                island.since = since::read_since(body);
            }
            if let Some(body) = section(TAG_SPED_UP) {
                sped_up::read_sped_up(body, island);
            }
            loads_known(&island.routes)?;
            one_job_each(island, store)?;
        }
    }
    Ok(island)
}

/// The island's own sections; an old file's station mine's cart goes into `materials` (as far as
/// they hold: F12).
fn read_island(
    clock: &[u8],
    stations: &[u8],
    built: &[u8],
    store: &Store,
    materials: &mut Materials,
) -> Result<Island, FileError> {
    let (now, seen_wall, settled_at) = read_whole(clock, |r| Ok((r.u64()?, r.i64()?, r.u64()?)))?;
    if now > TIME_LIMIT || seen_wall.unsigned_abs() > TIME_LIMIT {
        return Err(FileError::Invalid("a time past any real one"));
    }
    if settled_at > now {
        return Err(FileError::Invalid("settled past the clock"));
    }
    let (stations, cart) = read_whole(stations, |r| read_stations(r, store))?;
    for (m, n) in cart {
        materials.add(m, n);
    }
    let built = read_whole(built, |r| {
        let mut built = BTreeSet::new();
        for _ in 0..r.u16()? {
            if !built.insert(r.u16()?) {
                return Err(FileError::Invalid("an upgrade built twice"));
            }
        }
        Ok(built)
    })?;
    Ok(Island {
        clock: Clock::from_saved(now, seen_wall),
        settled_at,
        stations,
        crates: Default::default(),
        picks: Vec::new(),
        built,
        cleared: Cleared::default(),
        clearing: Vec::new(),
        machines: Vec::new(),
        next_machine: 1,
        routes: Vec::new(),
        next_route: 1,
        forest: None,
        since: Default::default(),
        sped_up: None,
    })
}

/// The stations, and what an old file's station mine held in its cart (its materials: the mine
/// itself is retired and left out, its worker free; the ore piece, F12).
type Stations = (Vec<Station>, Vec<(MaterialId, u16)>);

fn read_stations(r: &mut Reader, store: &Store) -> Result<Stations, FileError> {
    let mut stations: Vec<Station> = Vec::new();
    let mut cart = Vec::new();
    let mut workers = BTreeSet::new();
    for _ in 0..r.u8()? {
        let kind = r.u8()?;
        let mut seats = Vec::new();
        for _ in 0..r.u8()? {
            let worker = match r.u32()? {
                0 => None,
                id => Some(MemberId(id)),
            };
            if let Some(w) = worker
                && (store.member(w).is_none() || !workers.insert(w))
            {
                return Err(FileError::Invalid("a seat's worker"));
            }
            seats.push(Seat { worker, progress: r.u32()? });
        }
        let work = match kind {
            STATION_FARM => {
                let crop = r.u16()?;
                Work::Farm { crop: (crop != NO_CROP).then_some(crop), bin: r.bin()? }
            }
            STATION_MINE => {
                if seats.len() != 1 {
                    return Err(FileError::Invalid("seats"));
                }
                for g in r.bin()?.loads {
                    if let Thing::Material(m) = g.what {
                        cart.push((m, g.count));
                    }
                }
                continue;
            }
            STATION_BENCH => {
                let mut orders = Vec::new();
                for _ in 0..r.u16()? {
                    let recipe = r.u16()?;
                    let left = r.u16()?;
                    let n = r.u8()?;
                    let paid = r.pairs(usize::from(n))?;
                    if left == 0 {
                        return Err(FileError::Invalid("an empty order"));
                    }
                    orders.push(Order { recipe, left, paid });
                }
                Work::Bench { orders, tray: r.goods()? }
            }
            STATION_MACHINE => {
                Work::Machine { stat: Stat::from_id(r.u8()?).ok_or(FileError::Invalid("stat"))? }
            }
            _ => return Err(FileError::Invalid("station kind")),
        };
        let most = if matches!(work, Work::Machine { .. }) { MACHINE_SEATS_MAX } else { 1 };
        if seats.is_empty() || seats.len() > most {
            return Err(FileError::Invalid("seats"));
        }
        if let Work::Machine { stat } = work
            && stations.iter().any(|s| s.work == Work::Machine { stat })
        {
            return Err(FileError::Invalid("two machines for one stat"));
        }
        stations.push(Station { seats, work });
    }
    Ok((stations, cart))
}
