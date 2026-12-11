//! The island's working parts: stations and their seats, bins, the bench's orders, the material
//! pouch and the upgrades built (docs/POCKET_DIMENSION.md 7.2 rows 4 and 8; Q8, Q9.4b, Q13, Q16,
//! Q24e).
//!
//! The island opens with a berry farm, a mine, the workbench and **one stat machine**, its stat
//! the player's choice (Q24e). Each station has seats for workers: one each, a machine two after
//! a later upgrade. A farm or mine with a worker cycles by itself and puts each harvest in its
//! **bin**, which holds 3 at first (Q9.4b); a full bin waits for the player.
//!
//! Time is never handled here: crate::work runs the stations up to the clock.

use std::collections::{BTreeMap, BTreeSet};

use crate::PocketError;
use crate::catalog::{Catalog, CropId, Effect, Goods, MaterialId, RecipeId, Thing, UpgradeId};
use crate::clock::Clock;
use crate::gains::{EV_SESSION_SECONDS, Mood, session_evs};
use crate::mon::MonFacts;
use crate::rng::Rng;
use crate::store::MemberId;
use crate::types::{FIT_SPEED, Job, Stat};

/// A farm's bin or a mine's cart holds this many harvests at first (Q9.4b).
pub const BIN_START: u8 = 3;
/// A pouch holds up to this many of each material (§4: "no cap that matters").
pub const POUCH_MAX: u16 = 999;
/// A machine has at most this many seats (Q24e: "a second place").
pub const MACHINE_SEATS_MAX: usize = 2;

/// A station's number: its index in the island's list (stations are only ever added).
pub type StationId = u8;

/// One worker's place at a station, and how far its current job is (in work units: an off-type
/// worker does 1 a second, a fitting one `FIT_SPEED`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seat {
    pub worker: Option<MemberId>,
    pub progress: u32,
}

/// A farm's bin or a mine's cart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bin {
    pub size: u8,
    pub loads: Vec<Goods>,
}

impl Bin {
    pub fn new() -> Bin {
        Bin { size: BIN_START, loads: Vec::new() }
    }

    pub fn is_full(&self) -> bool {
        self.loads.len() >= usize::from(self.size)
    }
}

impl Default for Bin {
    fn default() -> Self {
        Bin::new()
    }
}

/// Crafts ordered at the bench: `left` more of `recipe`, paid when ordered. `paid` is what one
/// craft cost then, so a cancel gives back exactly that even if the recipe changes later.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub recipe: RecipeId,
    pub left: u16,
    pub paid: Vec<(MaterialId, u16)>,
}

/// What a station does, with what it holds.
///
/// Rust note: an enum's variants can carry their own fields (`Farm { crop, bin }`), so a farm
/// can't have a bench's orders by mistake; `match` then says what to do with each kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Work {
    Farm { crop: Option<CropId>, bin: Bin },
    Mine { bin: Bin },
    Bench { orders: Vec<Order>, tray: Vec<Goods> },
    Machine { stat: Stat },
}

/// One station on the island.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Station {
    pub seats: Vec<Seat>,
    pub work: Work,
}

impl Station {
    fn new(work: Work) -> Station {
        Station { seats: vec![Seat::default()], work }
    }

    pub fn job(&self) -> Job {
        self.work.job()
    }
}

/// Everything that differs between station kinds lives in these few methods, so a new kind is
/// one more arm in each (plus the file's): crate::work only runs time, EXP and happiness.
impl Work {
    pub fn job(&self) -> Job {
        match self {
            Work::Farm { .. } => Job::Farm,
            Work::Mine { .. } => Job::Mine,
            Work::Bench { .. } => Job::Bench,
            Work::Machine { stat } => Job::Machine(*stat),
        }
    }

    /// The work units the next job needs, or `None` when there's nothing to do for this worker
    /// now (a full bin, no crop, no order, a stat it can't gain in, a mine with nothing to find).
    pub fn need(&self, catalog: &Catalog, worker: &MonFacts, mood: Mood, ev_ceiling: u16) -> Option<u32> {
        let need = match self {
            Work::Farm { crop, bin } if !bin.is_full() => {
                crop.and_then(|c| catalog.crop(c)).map(|c| c.seconds)
            }
            Work::Mine { bin } if !bin.is_full() && ore_weights(catalog) > 0 => Some(catalog.mine_seconds),
            Work::Bench { orders, .. } => {
                orders.first().and_then(|o| catalog.recipe(o.recipe)).map(|r| r.seconds)
            }
            Work::Machine { stat } => {
                let fits = self.job().fits(worker.types);
                (session_evs(worker, *stat, fits, mood, ev_ceiling) > 0).then_some(EV_SESSION_SECONDS)
            }
            _ => None,
        };
        need.map(|n| n.max(1))
    }

    /// Work units a second: a fitting type works faster at the ordinary jobs; a machine's
    /// session is the same 5 minutes for everyone (a fitting type gains more EVs instead: Q24b).
    pub fn rate(&self, worker: &MonFacts) -> u32 {
        match self {
            Work::Machine { .. } => 1,
            _ if self.job().fits(worker.types) => FIT_SPEED,
            _ => 1,
        }
    }

    /// One job finished: what it made (put in the bin or tray; `bonus` extra), and for a machine
    /// the EVs it gave (added to `worker`).
    pub fn produce(
        &mut self,
        catalog: &Catalog,
        rng: &mut Rng,
        bonus: u16,
        worker: &mut MonFacts,
        mood: Mood,
        ev_ceiling: u16,
    ) -> (Option<Goods>, u16) {
        let fits = self.job().fits(worker.types);
        match self {
            Work::Farm { crop, bin } => {
                let made = crop
                    .and_then(|c| catalog.crop(c))
                    .map(|c| Goods { what: Thing::Item(c.item), count: c.per_harvest + bonus });
                bin.loads.extend(made);
                (made, 0)
            }
            Work::Mine { bin } => {
                let made =
                    pick_ore(rng, catalog).map(|(m, n)| Goods { what: Thing::Material(m), count: n + bonus });
                bin.loads.extend(made);
                (made, 0)
            }
            Work::Bench { orders, tray } => {
                let made = orders
                    .first()
                    .and_then(|o| catalog.recipe(o.recipe))
                    .map(|r| Goods { what: Thing::Item(r.item), count: r.count + bonus });
                if let Some(g) = made {
                    add_to_tray(tray, g);
                }
                if let Some(first) = orders.first_mut() {
                    first.left = first.left.saturating_sub(1);
                    if first.left == 0 {
                        orders.remove(0);
                    }
                }
                (made, 0)
            }
            Work::Machine { stat } => {
                let evs = session_evs(worker, *stat, fits, mood, ev_ceiling);
                let e = &mut worker.evs[stat.index()];
                // session_evs keeps it at 252 at most, so it fits a byte
                *e = (u16::from(*e) + evs) as u8;
                (None, evs)
            }
        }
    }
}

/// The mine's ores' weights together (0 = nothing to find: the mine doesn't run).
fn ore_weights(catalog: &Catalog) -> u32 {
    catalog.ores.iter().map(|o| o.weight).sum()
}

/// The mine's find: one of the catalog's ores by weight.
fn pick_ore(rng: &mut Rng, catalog: &Catalog) -> Option<(MaterialId, u16)> {
    let total = ore_weights(catalog);
    if total == 0 {
        return None;
    }
    let mut roll = rng.below(total);
    for o in &catalog.ores {
        if roll < o.weight {
            return Some((o.material, o.count));
        }
        roll -= o.weight;
    }
    None
}

fn add_to_tray(tray: &mut Vec<Goods>, g: Goods) {
    match tray.iter_mut().find(|t| t.what == g.what) {
        Some(t) => t.count = t.count.saturating_add(g.count),
        None => tray.push(g),
    }
}

/// The island: open once the player has the Pocket Key (Q3, Q4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Island {
    pub(crate) clock: Clock,
    /// The island time the stations have been run up to.
    pub(crate) settled_at: u64,
    pub(crate) stations: Vec<Station>,
    pub(crate) pouch: BTreeMap<MaterialId, u16>,
    pub(crate) built: BTreeSet<UpgradeId>,
}

impl Island {
    /// The island as it opens: farm, mine, bench and one machine for `stat` (Q24e).
    pub fn open(wall: i64, timer: u64, stat: Stat) -> Island {
        Island {
            clock: Clock::start(wall, timer),
            settled_at: 0,
            stations: vec![
                Station::new(Work::Farm { crop: None, bin: Bin::new() }),
                Station::new(Work::Mine { bin: Bin::new() }),
                Station::new(Work::Bench { orders: Vec::new(), tray: Vec::new() }),
                Station::new(Work::Machine { stat }),
            ],
            pouch: BTreeMap::new(),
            built: BTreeSet::new(),
        }
    }

    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    pub fn stations(&self) -> &[Station] {
        &self.stations
    }

    pub fn pouch(&self) -> &BTreeMap<MaterialId, u16> {
        &self.pouch
    }

    pub fn built(&self) -> &BTreeSet<UpgradeId> {
        &self.built
    }

    pub(crate) fn station_mut(&mut self, id: StationId) -> Result<&mut Station, PocketError> {
        self.stations.get_mut(usize::from(id)).ok_or(PocketError::NoSuchStation)
    }

    /// The seat a worker has, if any.
    pub fn seat_of(&self, worker: MemberId) -> Option<(StationId, usize)> {
        self.stations.iter().enumerate().find_map(|(s, st)| {
            st.seats.iter().position(|seat| seat.worker == Some(worker)).map(|k| (s as StationId, k))
        })
    }

    /// Free every seat `worker` has (it left the store, or took another job).
    pub(crate) fn free(&mut self, worker: MemberId) {
        for seat in self.stations.iter_mut().flat_map(|s| s.seats.iter_mut()) {
            if seat.worker == Some(worker) {
                seat.worker = None;
            }
        }
    }

    /// Add to the pouch; what doesn't fit under [`POUCH_MAX`] is given back.
    pub fn add_material(&mut self, material: MaterialId, count: u16) -> u16 {
        let have = self.pouch.entry(material).or_insert(0);
        let fits = count.min(POUCH_MAX - *have);
        *have += fits;
        count - fits
    }

    /// The pouch holds all of `cost`.
    pub fn can_pay(&self, cost: &[(MaterialId, u16)]) -> bool {
        cost.iter().all(|&(m, n)| self.pouch.get(&m).copied().unwrap_or(0) >= n)
    }

    /// Take `cost` from the pouch, all or nothing.
    pub(crate) fn pay(&mut self, cost: &[(MaterialId, u16)]) -> Result<(), PocketError> {
        if !self.can_pay(cost) {
            return Err(PocketError::NotEnough);
        }
        for &(m, n) in cost {
            if let Some(have) = self.pouch.get_mut(&m) {
                *have -= n;
            }
        }
        self.pouch.retain(|_, n| *n > 0);
        Ok(())
    }

    /// Plant a crop on a farm (a different crop starts the cycle again).
    pub(crate) fn plant(
        &mut self,
        station: StationId,
        crop: CropId,
        catalog: &Catalog,
    ) -> Result<(), PocketError> {
        catalog.crop(crop).ok_or(PocketError::NoSuchCrop)?;
        let st = self.station_mut(station)?;
        let Work::Farm { crop: planted, .. } = &mut st.work else { return Err(PocketError::WrongStation) };
        if *planted != Some(crop) {
            *planted = Some(crop);
            st.seats[0].progress = 0;
        }
        Ok(())
    }

    /// Order `count` crafts of `recipe` at a bench, paying for all of them now.
    pub(crate) fn order(
        &mut self,
        station: StationId,
        recipe: RecipeId,
        count: u16,
        catalog: &Catalog,
    ) -> Result<(), PocketError> {
        let r = catalog.recipe(recipe).ok_or(PocketError::NoSuchRecipe)?;
        if count == 0 {
            return Err(PocketError::NothingOrdered);
        }
        if !matches!(self.stations.get(usize::from(station)).map(|s| &s.work), Some(Work::Bench { .. })) {
            return Err(PocketError::WrongStation);
        }
        let cost: Vec<(MaterialId, u16)> =
            r.inputs.iter().map(|&(m, n)| (m, n.saturating_mul(count))).collect();
        self.pay(&cost)?;
        if let Work::Bench { orders, .. } = &mut self.station_mut(station)?.work {
            orders.push(Order { recipe, left: count, paid: r.inputs.clone() });
        }
        Ok(())
    }

    /// Cancel a bench's orders: what the crafts not made yet were paid comes back (what doesn't
    /// fit in the pouch is lost, which only happens at 999).
    pub(crate) fn cancel_orders(&mut self, station: StationId) -> Result<(), PocketError> {
        let st = self.station_mut(station)?;
        let Work::Bench { orders, .. } = &mut st.work else { return Err(PocketError::WrongStation) };
        // Rust note: `std::mem::take` moves the list out and leaves an empty one in its place,
        // so the station can be changed while we go through what was taken.
        let taken = std::mem::take(orders);
        st.seats[0].progress = 0;
        for o in taken {
            for &(m, n) in &o.paid {
                self.add_material(m, n.saturating_mul(o.left));
            }
        }
        Ok(())
    }

    /// Empty a station's bin or tray: materials go to the pouch (what doesn't fit stays), bag
    /// items are handed back for the bag.
    pub(crate) fn collect(&mut self, station: StationId) -> Result<Vec<Goods>, PocketError> {
        let st = self.station_mut(station)?;
        let loads = match &mut st.work {
            Work::Farm { bin, .. } | Work::Mine { bin } => std::mem::take(&mut bin.loads),
            Work::Bench { tray, .. } => std::mem::take(tray),
            Work::Machine { .. } => return Err(PocketError::WrongStation),
        };
        let mut items = Vec::new();
        let mut kept = Vec::new();
        for g in loads {
            match g.what {
                Thing::Item(_) => items.push(g),
                Thing::Material(m) => {
                    let left = self.add_material(m, g.count);
                    if left > 0 {
                        kept.push(Goods { what: g.what, count: left });
                    }
                }
            }
        }
        if let Work::Farm { bin, .. } | Work::Mine { bin } = &mut self.station_mut(station)?.work {
            bin.loads = kept;
        }
        Ok(items)
    }

    /// Apply an upgrade's effect (its checks and payment are the caller's).
    pub(crate) fn apply(&mut self, effect: Effect, stat: Option<Stat>) -> Result<(), PocketError> {
        match effect {
            Effect::FarmBin(by) => {
                for st in &mut self.stations {
                    if let Work::Farm { bin, .. } = &mut st.work {
                        bin.size = bin.size.saturating_add(by);
                    }
                }
            }
            Effect::MineCart(by) => {
                for st in &mut self.stations {
                    if let Work::Mine { bin } = &mut st.work {
                        bin.size = bin.size.saturating_add(by);
                    }
                }
            }
            Effect::Machine => {
                let stat = stat.ok_or(PocketError::NeedsStat)?;
                if self.machine(stat).is_some() {
                    return Err(PocketError::StatTaken);
                }
                self.stations.push(Station::new(Work::Machine { stat }));
            }
            Effect::MachineSeat => {
                let stat = stat.ok_or(PocketError::NeedsStat)?;
                let k = self.machine(stat).ok_or(PocketError::NoSuchStation)?;
                let seats = &mut self.stations[k].seats;
                if seats.len() >= MACHINE_SEATS_MAX {
                    return Err(PocketError::AlreadyBuilt);
                }
                seats.push(Seat::default());
            }
            // the store's part: crate::Pocket::build
            Effect::Space(_) => {}
        }
        Ok(())
    }

    /// The machine training `stat`, if there is one.
    pub fn machine(&self, stat: Stat) -> Option<usize> {
        self.stations.iter().position(|s| s.work == Work::Machine { stat })
    }
}
