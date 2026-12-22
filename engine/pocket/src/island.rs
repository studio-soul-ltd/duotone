//! The island's working parts: stations and their seats, bins, the bench's orders, the Crates
//! (4c-3b: the pouch became the player's Materials, crate::crates), the plants' picks and the
//! upgrades built (docs/POCKET_DIMENSION.md 7.2 rows 4 and 8; Q8, Q9.4b, Q13, Q16, Q24e).
//!
//! The island opens with a berry farm, the workbench and **one stat machine**, its stat the
//! player's choice (Q24e). (Piece 1's station mine, with its cart of weighted finds, is retired:
//! the ore piece, F12. Ore comes from ore rocks, ore stones and Mines now; an old island's mine
//! is gone when it loads, its cart emptied into the pouch: crate::file.) Each station has seats
//! for workers: one each, a machine two after a later upgrade. A farm with a worker cycles by
//! itself and puts each harvest in its **bin**, which holds 3 at first (Q9.4b); a full bin waits
//! for the player.
//!
//! Time is never handled here: crate::work runs the stations up to the clock.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::PocketError;
use crate::catalog::{
    Catalog, CropId, Effect, Goods, MachineDef, MachineKind, MaterialId, RecipeId, Thing, UpgradeId,
};
use crate::clock::Clock;
use crate::crates::{self, Crates, Holder, Materials, Space};
use crate::factory::{End, Leg, Machine, MachineId, NODES_MAX, Route, RouteId};
use crate::gains::{EV_SESSION_SECONDS, Mood, session_evs};
use crate::land::{Cleared, Forest, Land, LandPlan, NodeSize, Tile};
use crate::mon::MonFacts;
use crate::picking::Pick;
use crate::reach::Reach;
use crate::since::{Away, Since};
use crate::store::MemberId;
use crate::types::{FIT_SPEED, Job, Stat};

/// A farm's bin holds this many harvests at first (Q9.4b).
pub const BIN_START: u8 = 3;
/// A machine has at most this many seats (Q24e: "a second place").
pub const MACHINE_SEATS_MAX: usize = 2;

/// A station's number: its index in the island's list (stations are only ever added).
pub type StationId = u8;

/// At most this many tiles being cleared at once (more Pokémon than this never work the land
/// together; it bounds the file).
pub const CLEARING_MAX: usize = 64;

/// A tile being cleared (piece 4c-1): its worker (`None`: stopped, its progress kept for the
/// next one) and how far it is, in work units (crate::stars::clearing_units: two a one-star
/// second; a worker does crate::stars::clearing_rate a second, 1 when it doesn't fit: F1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClearJob {
    pub tile: Tile,
    pub worker: Option<MemberId>,
    pub progress: u32,
}

/// One worker's place at a station, and how far its current job is (in work units: an off-type
/// worker does 1 a second, a fitting one `FIT_SPEED`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Seat {
    pub worker: Option<MemberId>,
    pub progress: u32,
}

/// A farm's bin.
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
            Work::Bench { .. } => Job::Bench,
            Work::Machine { stat } => Job::Machine(*stat),
        }
    }

    /// The work units the next job needs, or `None` when there's nothing to do for this worker
    /// now (a full bin, no crop, no order, a stat it can't gain in).
    pub fn need(&self, catalog: &Catalog, worker: &MonFacts, mood: Mood, ev_ceiling: u16) -> Option<u32> {
        let need = match self {
            Work::Farm { crop, bin } if !bin.is_full() => {
                crop.and_then(|c| catalog.crop(c)).map(|c| c.seconds)
            }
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

fn add_to_tray(tray: &mut Vec<Goods>, g: Goods) {
    match tray.iter_mut().find(|t| t.what == g.what) {
        Some(t) => t.count = t.count.saturating_add(g.count),
        None => tray.push(g),
    }
}

/// What a keeper looks after (Celebi's speed-up, Q17: crate::catalog::KeeperJob): a station, or a
/// placed machine that works (a maker, a node or a building over one, a plant; not a crate:
/// [`Island::can_speed_up`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeeperSpot {
    Station(StationId),
    Machine(MachineId),
}

/// The island: open once the player has the Pocket Key (Q3, Q4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Island {
    pub(crate) clock: Clock,
    /// The island time the stations have been run up to.
    pub(crate) settled_at: u64,
    pub(crate) stations: Vec<Station>,
    /// What the Crates hold (4c-3b: the house and every crate built, linked: crate::crates).
    pub(crate) crates: Crates,
    /// The plants being picked now (4c-3b: crate::picking), one picker a plant.
    pub(crate) picks: Vec<Pick>,
    pub(crate) built: BTreeSet<UpgradeId>,
    /// The land's tiles Pokémon have cleared (crate::land).
    pub(crate) cleared: Cleared,
    /// The tiles being cleared, in the order started.
    pub(crate) clearing: Vec<ClearJob>,
    /// The machines placed (crate::factory, piece 4c-2), and the next one's number.
    pub(crate) machines: Vec<Machine>,
    pub(crate) next_machine: MachineId,
    /// The routes, and the next one's number.
    pub(crate) routes: Vec<Route>,
    pub(crate) next_route: RouteId,
    /// What stood on every tile of the land when the island first ran (F19: the store file's
    /// `0x0019 forest`; crate::land::Forest). `None` until then (a new island, or one from a file
    /// written before F19): its land is the plan's as it is now, and [`crate::Pocket::settle`]
    /// writes that down.
    pub(crate) forest: Option<Arc<Forest>>,
    /// What happened since the player last looked (4c-3b branch 3: crate::since; the file's
    /// optional `0x8005 since`).
    pub(crate) since: Since,
    /// What the speeding-up keeper (Celebi) looks after now (the file's optional `0x8006
    /// sped_up`); `None`: nothing.
    pub(crate) sped_up: Option<KeeperSpot>,
}

impl Island {
    /// The island as it opens: farm, bench and one machine for `stat` (Q24e).
    pub fn open(wall: i64, timer: u64, stat: Stat) -> Island {
        Island {
            clock: Clock::start(wall, timer),
            settled_at: 0,
            stations: vec![
                Station::new(Work::Farm { crop: None, bin: Bin::new() }),
                Station::new(Work::Bench { orders: Vec::new(), tray: Vec::new() }),
                Station::new(Work::Machine { stat }),
            ],
            crates: Crates::default(),
            picks: Vec::new(),
            built: BTreeSet::new(),
            cleared: Cleared::default(),
            clearing: Vec::new(),
            machines: Vec::new(),
            next_machine: 1,
            routes: Vec::new(),
            next_route: 1,
            forest: None,
            since: Since::default(),
            sped_up: None,
        }
    }

    /// What the speeding-up keeper looks after now: the kept pick while it can be sped up
    /// ([`Island::can_speed_up`]: an older file's pick that no longer fits, a crate's, is kept in
    /// the file but is no one's pick), so the work and the app's view answer the same.
    pub fn sped_up(&self, catalog: &Catalog) -> Option<KeeperSpot> {
        self.sped_up.filter(|&s| self.can_speed_up(s, catalog))
    }

    /// Whether `spot` can be sped up: a station there, or a placed machine that works (not a
    /// crate). The one rule for a spot: checked when it is picked and when the work runs, so a
    /// spot an older file kept that no longer fits is simply not sped up.
    pub fn can_speed_up(&self, spot: KeeperSpot, catalog: &Catalog) -> bool {
        match spot {
            KeeperSpot::Station(s) => usize::from(s) < self.stations.len(),
            KeeperSpot::Machine(id) => self
                .placed_machine(id)
                .and_then(|m| catalog.machine(m.kind))
                .is_some_and(|d| d.crate_kinds().is_none()),
        }
    }

    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    pub fn stations(&self) -> &[Station] {
        &self.stations
    }

    /// The "While you were away" card's facts now (crate::since): the island seconds run since
    /// the player last looked, and what was counted.
    pub fn away(&self) -> Away<'_> {
        Away { seconds: self.settled_at.saturating_sub(self.since.from), since: &self.since }
    }

    /// What the Crates hold (4c-3b).
    pub fn crates(&self) -> &Crates {
        &self.crates
    }

    /// How many kinds each holder of the Crates has room for: the house's, then each crate's by
    /// id (a crate whose kind the catalog doesn't know: none). Worked out from the machines, never
    /// stored.
    pub fn crate_space(&self, catalog: &Catalog) -> Space {
        let mut holders = vec![(Holder::House, catalog.house_kinds)];
        for m in &self.machines {
            if let Some(kinds) = catalog.machine(m.kind).and_then(MachineDef::crate_kinds) {
                holders.push((Holder::Crate(m.id), kinds));
            }
        }
        Space { holders, stack: catalog.crate_stack }
    }

    /// The plants being picked now (4c-3b).
    pub fn picks(&self) -> &[Pick] {
        &self.picks
    }

    /// Things given back into the Crates (a machine picked up, an order cancelled, a stopped
    /// route's load): what doesn't fit stays at the house past its room, never lost
    /// ([`Crates::put_over`]).
    pub(crate) fn give_back(&mut self, thing: Thing, n: u16, catalog: &Catalog) {
        if n > 0 {
            let space = self.crate_space(catalog);
            self.crates.put_over(thing, n, &space);
        }
    }

    pub fn built(&self) -> &BTreeSet<UpgradeId> {
        &self.built
    }

    pub fn cleared(&self) -> &Cleared {
        &self.cleared
    }

    /// The forest it keeps (F19), once it has run.
    pub fn forest(&self) -> Option<&Arc<Forest>> {
        self.forest.as_ref()
    }

    /// Its land (F19): `plan`'s areas, start and home with the forest it has kept since it first
    /// ran, so a plan whose numbers changed since reshuffles nothing on it; `plan`'s own forest
    /// before it first ran ([`LandPlan::fresh_land`]). Every rule that reads a tile reads it
    /// here. Cheap: it borrows the plan and shares the forest.
    pub fn land<'p>(&self, plan: &'p LandPlan) -> Land<'p> {
        match &self.forest {
            Some(forest) => plan.with_forest(forest),
            None => plan.fresh_land(),
        }
    }

    /// Each run (crate::Pocket::settle): the island writes down the forest it keeps (F19). At
    /// its first run, `plan`'s own (a new island's, and one from a file written before F19).
    /// Later, only when `plan` has tiles the forest hasn't rolled (grown past it, or a corner it
    /// never had): those rolled by `plan` once and kept from then on (review F1, re-review N1:
    /// crate::land::Forest::grown_for).
    pub(crate) fn keep_forest(&mut self, plan: &LandPlan) {
        let grown = match &self.forest {
            None => Some(Arc::clone(plan.fresh_land().forest())),
            Some(kept) => kept.grown_for(plan).map(Arc::new),
        };
        if let Some(forest) = grown {
            self.forest = Some(forest);
        }
    }

    pub fn clearing(&self) -> &[ClearJob] {
        &self.clearing
    }

    pub fn machines(&self) -> &[Machine] {
        &self.machines
    }

    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// `tile` is covered and can be cleared now: one of its four neighbours is reached ground
    /// (D3, F5; worked out afresh: crate::reach).
    pub fn can_clear(&self, land: &Land, tile: Tile) -> bool {
        self.cleared.obstacle_at(land, tile).is_some() && Reach::of(land, &self.cleared).touches(tile)
    }

    /// How many machines the player built (nodes left out: piece 4c-3a).
    pub fn built_machines(&self, catalog: &Catalog) -> usize {
        self.machines.iter().filter(|m| !catalog.is_node(m.kind)).count()
    }

    /// A node of `kind` found on `tile` (its obstacle just cleared, piece 4c-3a; or its tile
    /// reached, F15), standing there from now on with empty boxes and nobody working it, its
    /// size the land's for that tile (F8: kept for good, whatever the land says later). Its
    /// caller has made sure there is room for it ([`Island::room_for_node`]).
    pub(crate) fn found_node(&mut self, kind: MachineKind, tile: Tile, catalog: &Catalog, land: &Land) {
        debug_assert!(self.room_for_node(catalog));
        let id = self.next_machine;
        self.next_machine = id + 1;
        let size = catalog.machine(kind).map_or(NodeSize::Small, |d| d.size_on(land, tile));
        self.machines.push(Machine { node_size: size, ..Machine::new(id, kind, tile, 0) });
    }

    /// Every node seen from afar (F15) whose tile is reached now (a neighbour is reached ground:
    /// crate::reach) and that isn't found yet is found (as far as there is room: one left over is
    /// found once there is). The rules ask this whenever the reach may have grown: before the
    /// island runs (a new island's, a loaded one's, a land made bigger since:
    /// crate::Island::keep_forest), and as each tile is cleared.
    ///
    /// The reach is worked out afresh, once a call, and only while a stone is still to be found
    /// (crate::reach: a fill takes microseconds, so nothing is kept); finding a node doesn't
    /// change it (machines don't block reach).
    pub(crate) fn find_reached_nodes(&mut self, land: &Land, catalog: &Catalog) {
        let unfound: Vec<(Tile, MachineKind)> = land
            .seen_tiles()
            .filter(|&t| self.node_on(t, catalog).is_none())
            .filter_map(|t| land.node_at(t).map(|kind| (t, kind)))
            .collect();
        if unfound.is_empty() {
            return;
        }
        let reach = Reach::of(land, &self.cleared);
        for (tile, kind) in unfound {
            if reach.touches(tile) && self.room_for_node(catalog) {
                self.found_node(kind, tile, catalog, land);
            }
        }
    }

    /// The node standing on `tile`, if one was found there.
    pub fn node_on(&self, tile: Tile, catalog: &Catalog) -> Option<&Machine> {
        self.machines.iter().find(|m| m.tile == tile && catalog.is_node(m.kind))
    }

    /// One more node can be found: a machine number left (`next_machine` doesn't wrap) and the
    /// nodes found under [`NODES_MAX`]. A land hides at most that many (`LandPlan::new`), but a
    /// save keeps the nodes it found while a later land may hide others, so clearing a node's
    /// tile asks this first: without room the tile stays covered, never a node lost or a save
    /// file's count past its byte (reviews B1, R2).
    pub fn room_for_node(&self, catalog: &Catalog) -> bool {
        self.next_machine.checked_add(1).is_some()
            && self.machines.len() - self.built_machines(catalog) < NODES_MAX
    }

    /// The placed machine `id` (crate::factory: not a stat machine's station).
    pub fn placed_machine(&self, id: MachineId) -> Option<&Machine> {
        self.machines.iter().find(|m| m.id == id)
    }

    /// The machine `worker` works, if any.
    pub fn machine_of(&self, worker: MemberId) -> Option<MachineId> {
        self.machines.iter().find(|m| m.worker == Some(worker)).map(|m| m.id)
    }

    /// The route `carrier` carries along, if any.
    pub fn route_of(&self, carrier: MemberId) -> Option<RouteId> {
        self.routes.iter().find(|r| r.carrier == Some(carrier)).map(|r| r.id)
    }

    /// The tile `worker` is clearing, if any.
    pub fn clearing_of(&self, worker: MemberId) -> Option<Tile> {
        self.clearing.iter().find(|j| j.worker == Some(worker)).map(|j| j.tile)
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

    /// `worker` has a job on the island (any kind: keep in step with [`Island::free`], which
    /// ends each kind).
    pub fn has_job(&self, worker: MemberId) -> bool {
        self.seat_of(worker).is_some()
            || self.clearing_of(worker).is_some()
            || self.machine_of(worker).is_some()
            || self.route_of(worker).is_some()
    }

    /// Free every job `worker` has (it left the store, or took another job): its seats, and a
    /// tile it was clearing (stopped, its progress kept; one not started is forgotten). A pick
    /// isn't a job, but it ends too ([`Island::drop_pick`]): so no pick ever names a Pokémon that
    /// left the store or works (review of 4c-3b branch 1, finding 1).
    pub(crate) fn free(&mut self, worker: MemberId, catalog: &Catalog) {
        self.drop_pick(worker);
        for seat in self.stations.iter_mut().flat_map(|s| s.seats.iter_mut()) {
            if seat.worker == Some(worker) {
                seat.worker = None;
            }
        }
        for job in &mut self.clearing {
            if job.worker == Some(worker) {
                job.worker = None;
            }
        }
        self.clearing.retain(|j| j.worker.is_some() || j.progress > 0);
        for m in &mut self.machines {
            if m.worker == Some(worker) {
                m.worker = None;
            }
        }
        let stopped: Vec<usize> =
            (0..self.routes.len()).filter(|&k| self.routes[k].carrier == Some(worker)).collect();
        for k in stopped {
            self.stop_route(k, catalog);
        }
    }

    /// `picker`'s pick ends, if it has one: a fruit it still holds goes back on its plant
    /// (crate::picking: a picker given a job, taken out or moved to another Place).
    pub(crate) fn drop_pick(&mut self, picker: MemberId) {
        let Some(k) = self.picks.iter().position(|p| p.picker == picker) else { return };
        let p = self.picks.remove(k);
        if p.holds_fruit()
            && let Some(m) = self.machines.iter_mut().find(|m| m.id == p.plant)
        {
            let have = m.output.entry(p.thing).or_insert(0);
            *have = have.saturating_add(1);
        }
    }

    /// Machine `k` taken off the island (picked up: crate::Pocket::remove_machine), in the one
    /// order that keeps the store sound (review of 4c-3b branch 1, findings 1 and 2):
    /// 1. a crate first empties into the other holders (refused `NoRoom`, nothing changed, when
    ///    they can't take all it holds);
    /// 2. it leaves the machines, so nothing given back below can go into it;
    /// 3. the routes touching it stop (what their carriers held into the Crates) and go, and the
    ///    picks carrying to it turn to the house;
    /// 4. what its boxes hold and what its batch under way took come back into the Crates.
    ///
    /// Gives the machine (its boxes empty) for its cost's half.
    pub(crate) fn take_away(&mut self, k: usize, catalog: &Catalog) -> Result<Machine, PocketError> {
        let id = self.machines[k].id;
        let def = catalog.machine(self.machines[k].kind);
        if def.and_then(MachineDef::crate_kinds).is_some() {
            let space = self.crate_space(catalog);
            self.crates.empty_crate(id, &space)?;
        }
        let mut m = self.machines.remove(k);
        if self.sped_up == Some(KeeperSpot::Machine(id)) {
            self.sped_up = None; // (nothing to speed up there any more)
        }
        let touches = |e: End| matches!(e, End::Machine(x) | End::Crates(Holder::Crate(x)) if x == id);
        let touching: Vec<usize> = (0..self.routes.len())
            .filter(|&r| touches(self.routes[r].from) || touches(self.routes[r].to))
            .collect();
        for &r in &touching {
            self.stop_route(r, catalog);
        }
        self.routes.retain(|r| !touches(r.from) && !touches(r.to));
        for p in &mut self.picks {
            if p.to == Holder::Crate(id) {
                p.to = Holder::House;
            }
        }
        // (a plant's own picks go with it: the land's plants aren't picked up, but kept sound)
        self.picks.retain(|p| p.plant != id);
        // (a batch under way took its inputs when it started: they come back too, G8; a file from
        // before 4c-3b didn't keep what it took: its kind's inputs, all single things then)
        if m.started && m.took.is_empty() {
            m.took = def.map_or_else(Default::default, |d| {
                d.inputs().iter().filter_map(|&(want, n)| Some((want.thing()?, n))).collect()
            });
        }
        let (input, output, took) =
            (std::mem::take(&mut m.input), std::mem::take(&mut m.output), std::mem::take(&mut m.took));
        for (thing, n) in input.into_iter().chain(output).chain(took) {
            self.give_back(thing, n, catalog);
        }
        Ok(m)
    }

    /// Route `k` stopped: its carrier gone, what it held into the Crates (never into a machine's
    /// box, which may have filled meanwhile: review N5; given back, so nothing is lost), its walk
    /// begun again from the start.
    pub(crate) fn stop_route(&mut self, k: usize, catalog: &Catalog) {
        let r = &mut self.routes[k];
        r.carrier = None;
        r.leg = Leg::AtStart;
        r.progress = 0;
        let (held, hand) = (r.held.take(), std::mem::take(&mut r.hand));
        if let Some(thing) = held {
            self.give_back(thing, hand, catalog);
        }
    }

    /// Half of what `def` and its first `steps` upgrades cost (rounded down) back into the Crates:
    /// a machine or building picked up (G1, F10).
    pub(crate) fn give_back_half(&mut self, def: &MachineDef, steps: u8, catalog: &Catalog) {
        let paid = def.steps().iter().take(usize::from(steps)).flat_map(|s| &s.cost);
        for &(material, n) in def.cost.iter().chain(paid) {
            self.give_back(Thing::Material(material), n / 2, catalog);
        }
    }

    /// `cost` can be paid: the Crates and the player's `materials` hold it together (1d).
    pub fn can_pay(&self, materials: &Materials, cost: &[(MaterialId, u16)]) -> bool {
        crates::can_pay(&self.crates, materials, cost)
    }

    /// Takes `cost`, all or nothing: from the Crates first, then `materials` (1d).
    pub(crate) fn pay(
        &mut self,
        materials: &mut Materials,
        cost: &[(MaterialId, u16)],
        catalog: &Catalog,
    ) -> Result<(), PocketError> {
        crates::pay(&mut self.crates, materials, cost, catalog)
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

    /// Order `count` crafts of `recipe` at a bench, paying for all of them now (the Crates first,
    /// then `materials`).
    pub(crate) fn order(
        &mut self,
        station: StationId,
        recipe: RecipeId,
        count: u16,
        catalog: &Catalog,
        materials: &mut Materials,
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
        self.pay(materials, &cost, catalog)?;
        if let Work::Bench { orders, .. } = &mut self.station_mut(station)?.work {
            orders.push(Order { recipe, left: count, paid: r.inputs.clone() });
        }
        Ok(())
    }

    /// Cancel a bench's orders: what the crafts not made yet were paid comes back into the Crates
    /// (given back: nothing lost).
    pub(crate) fn cancel_orders(&mut self, station: StationId, catalog: &Catalog) -> Result<(), PocketError> {
        let st = self.station_mut(station)?;
        let Work::Bench { orders, .. } = &mut st.work else { return Err(PocketError::WrongStation) };
        // Rust note: `std::mem::take` moves the list out and leaves an empty one in its place,
        // so the station can be changed while we go through what was taken.
        let taken = std::mem::take(orders);
        st.seats[0].progress = 0;
        for o in taken {
            for &(m, n) in &o.paid {
                self.give_back(Thing::Material(m), n.saturating_mul(o.left), catalog);
            }
        }
        Ok(())
    }

    /// Empty a farm's bin or a bench's tray into the Crates (4c-3b, 5: one way into the Bag for
    /// the whole island): what doesn't fit stays where it was. Gives what went in.
    pub(crate) fn collect(
        &mut self,
        station: StationId,
        catalog: &Catalog,
    ) -> Result<Vec<Goods>, PocketError> {
        let space = self.crate_space(catalog);
        let st = self.stations.get_mut(usize::from(station)).ok_or(PocketError::NoSuchStation)?;
        let loads = match &mut st.work {
            Work::Farm { bin, .. } => &mut bin.loads,
            Work::Bench { tray, .. } => tray,
            Work::Machine { .. } => return Err(PocketError::WrongStation),
        };
        let mut moved = Vec::new();
        for g in loads.iter_mut() {
            let left = self.crates.put(g.what, g.count, &space);
            if left < g.count {
                moved.push(Goods { what: g.what, count: g.count - left });
            }
            g.count = left;
        }
        loads.retain(|g| g.count > 0);
        Ok(moved)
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
