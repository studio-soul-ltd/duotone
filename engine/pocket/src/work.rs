//! Running the island up to its clock: jobs finish, bins fill, workers gain
//! (docs/POCKET_DIMENSION.md Q8, Q9.1, Q9.4, Q9.4b, Q9.6, Q19, Q19a–d, Q24b).
//!
//! [`settle`] moves the island from the time it was last run to the clock's time, one finished
//! job at a time, in the order they finish. The same code runs a minute of live play and a day
//! away, so "while you were away" is exactly what would have happened with the app open.
//!
//! A seat **runs** while it has a worker whose record reads and its station has something to do:
//! a farm with a crop and room in its bin, a bench with an order,
//! a machine whose stat the worker can still gain in (under the badge ceiling). A seat that
//! doesn't run keeps its progress and waits. So time away is capped by the bins, the orders and
//! the ceiling for free (Q19a).
//!
//! A tile being cleared (piece 4c-1) runs the same way while its worker's record reads and the
//! tile still has its obstacle: the worker does twice its stars a second, or 1 if it doesn't fit
//! (crate::stars::clearing_rate, F1); done, the tile is cleared (any node seen from afar it now
//! reaches is found, F15) and its drops go into the Crates (an ore rock's rolled by its tile: the
//! same every load, F14). While the Crates have no room for its drops it waits (4c-3b, pick).
//!
//! **The plants** (4c-3b, crate::picking) ripen by themselves, one fruit a time into their box,
//! faster with each Grow helper of their Place; **picks** carry a fruit to the Crates: a free
//! Pokémon of the plant's Place walks over, picks it, walks to the nearest crate and puts it in
//! (waiting there while the Crates are full). Picking pays happiness only (6d): +1 for every
//! [`PAY_SECONDS`] mark of the clock while it picks.
//!
//! **What happened since the player last looked** (4c-3b branch 3, crate::since) is counted
//! here, once, where each thing happens: a tile cleared, a fruit into the Crates, a machine's
//! batch (with or without a worker); and a load waiting at the Crates for room marks them full.
//!
//! **Pay is by time worked** (F2): every second a worker's job runs counts on the worker
//! (`Member::worked`); as each of its jobs finishes it is paid one job's pay, the work EXP (Q19a,
//! Q19b) and +1 happiness (Q19), for every [`PAY_SECONDS`] built up, the rest kept for the next.
//! So a job's length never changes how fast Pokémon level up, and a Pokémon that doesn't fit
//! earns as much an hour as one that does (it only works slower). Each finished job also gives
//! what the station makes (a happier worker sometimes makes one extra: Q19.1) and the machine's
//! EVs (Q24b, a session's: not by time). Every Pokémon living in a place that suits it also grows
//! happier with time (Q6, Q9.1).

use std::collections::BTreeMap;

use crate::catalog::{Goods, MachineDef, Plant, Thing};
use crate::factory::{self, End, Leg, MachineId, RouteId, Stage, Working};
use crate::gains::{
    ExpAdded, HAPPINESS_PER_JOB, HAPPINESS_PLACE_SECONDS, Mood, PAY_SECONDS, add_work_exp, at_level_cap,
    work_exp,
};
use crate::island::{ClearJob, Island, KeeperSpot, StationId};
use crate::land::{Land, Tile};
use crate::mon::MonFacts;
use crate::picking::{self, Pick};
use crate::rng::Rng;
use crate::since::Line;
use crate::stars::{clearing_rate, clearing_units, stars};
use crate::store::{Member, MemberId, Store};
use crate::{Context, Report};

/// The report keeps at most this many finished jobs (the newest): enough for the "+EXP" signs
/// between two frames and the away summary's counts.
pub const REPORT_JOBS_MAX: usize = 256;

/// Where a job was done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Site {
    Station(StationId),
    /// A tile of the land, cleared (piece 4c-1).
    Clearing(Tile),
    /// A placed machine's batch (piece 4c-2).
    Machine(MachineId),
    /// A load carried along a route and put down.
    Route(RouteId),
    /// A fruit picked off a plant and put into the Crates (4c-3b: no pay, happiness only).
    Pick(MachineId),
}

/// One finished job, for the island's "+EXP" sign and the away summary (Q19c).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobDone {
    /// Island time it finished.
    pub at: u64,
    pub site: Site,
    pub worker: MemberId,
    /// The job's pays it brought: one for every [`PAY_SECONDS`] the worker built up since its
    /// last (F2; 0 while under that: a seconds-long job pays every few jobs).
    pub pays: u32,
    /// EXP that went into the worker, and into its bank (the pays' EXP: the "+EXP" sign).
    pub exp: u32,
    pub banked: u32,
    /// EVs a machine gave.
    pub evs: u16,
    /// What it made (a machine makes nothing; a clearing leaves its drops).
    pub made: Vec<Goods>,
}

/// A worker's facts while the island runs: read once, changed by each job, written back at the
/// end.
struct Sheet {
    facts: MonFacts,
    level_before: u8,
    changed: bool,
}

/// What runs: a station's seat, or a tile being cleared (its index in the island's list).
#[derive(Clone, Copy)]
enum Job {
    Seat {
        station: usize,
        seat: usize,
    },
    Clear(usize),
    /// A placed machine's batch, a route's leg (their indexes in the island's lists).
    Machine(usize),
    Route(usize),
    /// A plant ripening its next fruit, a pick's trip (their indexes in the island's lists).
    Ripen(usize),
    Pick(usize),
}

/// A job that runs now: work units a second, how many it needs, and who works it (paid by its
/// time: `None` for a machine running alone).
struct Run {
    job: Job,
    rate: u32,
    need: u32,
    worker: Option<MemberId>,
}

/// One run of the island: its parts, borrowed for the run, and what the run keeps between jobs.
///
/// Rust note: `'a` is a *lifetime*: it tells the compiler these borrowed parts live at least as
/// long as the `Runner`, so it can't outlive the island it works on.
struct Runner<'a> {
    store: &'a mut Store,
    island: &'a mut Island,
    rng: &'a mut Rng,
    report: &'a mut Report,
    ctx: &'a Context<'a>,
    /// The island's land ([`Island::land`]: its own forest on the plan), made once a run.
    land: &'a Land<'a>,
    /// Each worker's sheet; `None` remembers "its record didn't read", so it isn't read again.
    sheets: BTreeMap<MemberId, Option<Sheet>>,
    /// Who lives in a place that suits it (read at the first happiness mark of the run).
    place_fits: Option<Vec<(MemberId, bool)>>,
    /// A load waited at the Crates for room during the run (crate::since: "Your Crates are
    /// full"): noted by [`Runner::running`], given to the island's counts at the run's end.
    crates_waited: bool,
}

/// Run the island from its last run up to its clock.
pub(crate) fn settle(
    store: &mut Store,
    island: &mut Island,
    rng: &mut Rng,
    report: &mut Report,
    ctx: &Context,
) {
    let land = island.land(ctx.plan);
    // (a tile whose obstacle is gone, or that is off the land, has nothing left to clear: forgotten)
    island.clearing.retain(|j| island.cleared.obstacle_at(&land, j.tile).is_some());
    // (the nodes seen from afar that are reached: a new island's, a loaded one's, a land grown)
    island.find_reached_nodes(&land, ctx.catalog);
    let mut run = Runner {
        store,
        island,
        rng,
        report,
        ctx,
        land: &land,
        sheets: BTreeMap::new(),
        place_fits: None,
        crates_waited: false,
    };
    run.up_to(run.island.clock.now());
    if run.crates_waited {
        run.island.since.crates_full = true;
    }
    run.write_back();
}

/// A Pokémon leaving the store ([`crate::Pocket::take_out`]) is paid the whole pays it has
/// built up and not been paid yet (F2; **(pick)**, Playwright's design question, 2026-12-14):
/// work EXP into its record for every [`PAY_SECONDS`] of `worked`, so at most under one pay (3
/// minutes) is lost. The happiness a pay brings stays behind with the store, as all its island
/// happiness does. A record that doesn't read is left as it is (`take_out` waits for the dex
/// while a pay is owed).
pub(crate) fn pay_out(member: &mut Member, ctx: &Context) {
    if member.worked < PAY_SECONDS {
        return;
    }
    let Some(mut facts) = read_facts(member, ctx) else { return };
    let mood = Mood::of(member.happiness);
    pay(&mut facts, &mut member.worked, mood, ctx);
    ctx.dex.write(&mut member.mon, &facts);
}

/// The one pay rule (F2), for a finished job ([`Runner::paid`]) and a Pokémon leaving the store
/// ([`pay_out`]): `worked`'s whole pays, one job's work EXP for every [`PAY_SECONDS`], go into
/// `facts`; the rest of `worked` is kept for the next. Returns the pays and where their EXP went.
fn pay(facts: &mut MonFacts, worked: &mut u32, mood: Mood, ctx: &Context) -> (u32, ExpAdded) {
    let pays = *worked / PAY_SECONDS;
    *worked %= PAY_SECONDS;
    if pays == 0 {
        return (0, ExpAdded::default());
    }
    let earned = work_exp(facts.base_exp, facts.level, mood).saturating_mul(pays);
    (pays, add_work_exp(ctx.dex, facts, earned, ctx.limits.cap()))
}

/// A member's facts as the pay sees them: its record, with the part of a bank unit kept beside
/// it (`Member::bank_rest`) added back (`None`: the record doesn't read).
pub(crate) fn read_facts(member: &Member, ctx: &Context) -> Option<MonFacts> {
    let mut facts = ctx.dex.read(&member.mon)?;
    facts.banked += u32::from(member.bank_rest);
    Some(facts)
}

impl Runner<'_> {
    fn up_to(&mut self, target: u64) {
        // one finished job a turn; jobs finishing at the same moment take one turn each
        loop {
            let t = self.island.settled_at;
            self.begin();
            if !self.crates_waited && self.waits_on_crates() {
                self.crates_waited = true;
            }
            let runs = self.running();
            let due = runs
                .iter()
                .map(|r| {
                    let left = r.need.saturating_sub(*self.progress(r.job));
                    (t + u64::from(left.div_ceil(r.rate)), r.job)
                })
                .min_by_key(|(at, _)| *at)
                .filter(|(at, _)| *at <= target);
            let until = due.map_or(target, |(at, _)| at).max(t);
            for r in &runs {
                let progress = self.progress(r.job);
                let done = u64::from(*progress) + (until - t) * u64::from(r.rate);
                *progress = done.min(u64::from(r.need)) as u32;
                if let Some(m) = r.worker.and_then(|w| self.store.member_mut(w)) {
                    // (a turn is at most a job's time, under u32 seconds: the sum saturates anyway)
                    m.worked = m.worked.saturating_add(u32::try_from(until - t).unwrap_or(u32::MAX));
                }
                if let Job::Pick(k) = r.job {
                    // (picking pays happiness only, by the clock's marks: the same live and away)
                    let picker = self.island.picks[k].picker;
                    self.store.cheer(picker, picking::marks(t, until));
                }
            }
            self.grow_happier(t, until);
            self.island.settled_at = until;
            match due {
                Some((at, Job::Seat { station, seat })) => self.finish(station, seat, at),
                Some((at, Job::Clear(k))) => self.finish_clearing(k, at),
                Some((at, Job::Machine(k))) => self.finish_machine(k, at),
                Some((at, Job::Route(k))) => self.finish_leg(k, at),
                Some((_, Job::Ripen(k))) => self.finish_ripening(k),
                Some((at, Job::Pick(k))) => self.finish_pick(k, at),
                None => break,
            }
        }
    }

    /// A job's progress.
    fn progress(&mut self, job: Job) -> &mut u32 {
        match job {
            Job::Seat { station, seat } => &mut self.island.stations[station].seats[seat].progress,
            Job::Clear(k) => &mut self.island.clearing[k].progress,
            Job::Machine(k) => &mut self.island.machines[k].progress,
            Job::Route(k) => &mut self.island.routes[k].progress,
            Job::Ripen(k) => &mut self.island.machines[k].progress,
            Job::Pick(k) => &mut self.island.picks[k].progress,
        }
    }

    /// The worker's sheet, read the first time it is asked for (`None`: its record doesn't
    /// read, or it isn't in the store).
    fn sheet(&mut self, worker: MemberId) -> Option<&Sheet> {
        let member = self.store.member(worker)?;
        // Rust note: `entry(…).or_insert_with(…)` reads the worker's record the first time only;
        // later calls find the sheet already there.
        let ctx = self.ctx;
        self.sheets
            .entry(worker)
            .or_insert_with(|| {
                read_facts(member, ctx).map(|facts| Sheet {
                    facts,
                    level_before: facts.level,
                    changed: false,
                })
            })
            .as_ref()
    }

    /// What starts now, before the turn's jobs are counted (review S1): each machine that can
    /// starts its batch (takes its inputs, G7); then each carrier waiting at its route's start
    /// takes up to its load when the start has some and the end has room (G2).
    fn begin(&mut self) {
        let catalog = self.ctx.catalog;
        for m in &mut self.island.machines {
            let Some(w) = Working::of(m, catalog) else { continue };
            if !m.started && m.can_start(&w) {
                m.start(&w);
            }
        }
        for k in 0..self.island.routes.len() {
            let Some(facts) = self.ready_to_set_off(k) else { continue };
            let r = &self.island.routes[k];
            let (from, to, want) = (r.from, r.to, r.want);
            // (one thing a trip: the first of what it carries the start has and the end takes)
            let Some(thing) = want
                .things(&catalog.groups)
                .into_iter()
                .find(|&t| self.available(from, t) > 0 && self.room(to, t) > 0)
            else {
                continue;
            };
            let n = factory::load(catalog, &facts).min(self.available(from, thing));
            self.take_from(from, thing, n);
            let r = &mut self.island.routes[k];
            (r.held, r.hand, r.leg, r.progress) = (Some(thing), n, Leg::Going, 0);
        }
        self.begin_picks();
    }

    /// The carrier of route `k` when it can set off now, as far as the route goes (its carrier
    /// waits at the start, the way between its ends is there, the carrier's record reads): its
    /// facts. Whether the start has something the end takes is the caller's.
    fn ready_to_set_off(&mut self, k: usize) -> Option<MonFacts> {
        let (catalog, land) = (self.ctx.catalog, self.land);
        let r = &self.island.routes[k];
        let (Some(carrier), Leg::AtStart) = (r.carrier, r.leg) else { return None };
        factory::distance(r.from, r.to, &self.island.machines, catalog, land)?;
        self.sheet(carrier).map(|sh| sh.facts)
    }

    /// The picks (crate::picking): a pick whose picker left the store, took a job, moved to
    /// another Place or whose record no longer reads, or whose plant is gone, is dropped (a fruit
    /// its picker holds back on the plant: [`Island::drop_pick`]); then each plant with ripe fruit
    /// and nobody picking it gets the best free picker of its Place (a fitting one first, then the
    /// lowest id), while the Crates have room for the fruit.
    fn begin_picks(&mut self) {
        let catalog = self.ctx.catalog;
        let places = self.store.places().len();
        let mut k = 0;
        while k < self.island.picks.len() {
            let p = self.island.picks[k];
            let plant = self
                .island
                .placed_machine(p.plant)
                .filter(|m| catalog.machine(m.kind).is_some_and(MachineDef::is_plant));
            let place = plant.and_then(|m| self.ctx.plan.place_near(m.tile, places));
            let stays = place.is_some()
                && self.store.member(p.picker).is_some_and(|m| Some(m.place) == place)
                && !self.island.has_job(p.picker)
                && self.sheet(p.picker).is_some();
            if stays {
                k += 1;
            } else {
                self.island.drop_pick(p.picker);
            }
        }
        let space = self.island.crate_space(catalog);
        for i in 0..self.island.machines.len() {
            let m = &self.island.machines[i];
            let Some(plant) = catalog.machine(m.kind).and_then(MachineDef::plant) else { continue };
            if self.island.picks.iter().any(|p| p.plant == m.id) {
                continue;
            }
            let thing = plant.fruit;
            if m.output.get(&thing).copied().unwrap_or(0) == 0 || self.island.crates.room(thing, &space) == 0
            {
                continue;
            }
            let (id, tile) = (m.id, m.tile);
            let Some(picker) = self.picker_for(i) else { continue };
            let (to, _) = picking::nearest_holder(tile, &self.island.machines, catalog, self.land);
            factory::take(&mut self.island.machines[i].output, thing, 1);
            self.island.picks.push(Pick::new(id, picker, thing, to));
        }
    }

    /// The picker plant `i` (an index into the island's machines) would get now: the best free
    /// Pokémon of the Place nearest it ([`Runner::best_picker`]). None: not a plant, no Place
    /// near it, or nobody free there (all working, picking, or none admitted).
    fn picker_for(&mut self, i: usize) -> Option<MemberId> {
        let catalog = self.ctx.catalog;
        let m = &self.island.machines[i];
        let plant = catalog.machine(m.kind).and_then(MachineDef::plant)?;
        let place = self.ctx.plan.place_near(m.tile, self.store.places().len())?;
        self.best_picker(place, plant)
    }

    /// The free Pokémon of `place` (crate::picking::free_of; not picking, its record read) best
    /// at picking `plant`: one of its pickers' types first, then the lowest id.
    fn best_picker(&mut self, place: crate::store::PlaceId, plant: &Plant) -> Option<MemberId> {
        let free: Vec<MemberId> = picking::free_of(self.store, self.island, place)
            .into_iter()
            .filter(|&id| !self.island.picks.iter().any(|p| p.picker == id))
            .collect();
        let mut best: Option<(bool, MemberId)> = None;
        for id in free {
            let Some(facts) = self.sheet(id).map(|sh| sh.facts) else { continue };
            let well = picking::picks_well(&facts, plant);
            if best.is_none_or(|(b, _)| well && !b) {
                best = Some((well, id));
            }
        }
        best.map(|(_, id)| id)
    }

    /// Whether something bound for the Crates waits for room now ("Your Crates are full",
    /// crate::since), asked once a turn after [`Runner::begin`] has started what it could:
    /// - a tile being cleared whose drops don't fit (its worker waits at the tile);
    /// - a route into the Crates holding a load they have no room for (on its way or arrived),
    ///   or still at its start, ready to set off ([`Runner::ready_to_set_off`], begin's own
    ///   test), while the start has something it carries and the Crates no room for any of it;
    /// - a plant with ripe fruit the Crates have no room for while a picker would come for it
    ///   ([`Runner::picker_for`], begin_picks' own choice: Answer 12, the line shows when a
    ///   carrier waits), and a pick carrying a fruit they have no room for.
    ///
    /// A route into a machine's box, or a machine whose own box is full, isn't the Crates': not
    /// counted here.
    fn waits_on_crates(&mut self) -> bool {
        let catalog = self.ctx.catalog;
        let space = self.island.crate_space(catalog);
        let no_room = |island: &Island, thing: Thing| island.crates.room(thing, &space) == 0;
        let land = self.land;
        for job in &self.island.clearing {
            let Some(rule) = job
                .worker
                .and_then(|_| self.island.cleared.obstacle_at(land, job.tile))
                .and_then(|o| catalog.clearing(o))
            else {
                continue;
            };
            if !self.drops_fit(job.tile, rule) {
                return true;
            }
        }
        for k in 0..self.island.routes.len() {
            let r = &self.island.routes[k];
            if !matches!(r.to, End::Crates(_)) {
                continue;
            }
            let waits = match (r.leg, r.held) {
                (Leg::Going, Some(thing)) => r.carrier.is_some() && no_room(self.island, thing),
                (Leg::AtStart, None) => {
                    let (from, wanted) = (r.from, r.want.things(&catalog.groups));
                    let offered: Vec<Thing> =
                        wanted.into_iter().filter(|&t| self.available(from, t) > 0).collect();
                    !offered.is_empty()
                        && offered.into_iter().all(|t| no_room(self.island, t))
                        && self.ready_to_set_off(k).is_some()
                }
                _ => false,
            };
            if waits {
                return true;
            }
        }
        for i in 0..self.island.machines.len() {
            let m = &self.island.machines[i];
            let Some(plant) = catalog.machine(m.kind).and_then(MachineDef::plant) else { continue };
            let ripe = m.output.get(&plant.fruit).copied().unwrap_or(0) > 0;
            let picking = self.island.picks.iter().any(|p| p.plant == m.id);
            if ripe && !picking && no_room(self.island, plant.fruit) && self.picker_for(i).is_some() {
                return true;
            }
        }
        self.island.picks.iter().any(|p| p.leg != Leg::Returning && no_room(self.island, p.thing))
    }

    /// Whether the drops of clearing `tile` by `rule` fit in the Crates now (they wait for room
    /// there: 4c-3b, pick).
    fn drops_fit(&self, tile: Tile, rule: &crate::catalog::Clearing) -> bool {
        let drops: Vec<(Thing, u16)> = rule
            .drops_at(self.land.tile_roll(tile))
            .into_iter()
            .map(|(m, n)| (Thing::Material(m), n))
            .collect();
        self.island.crates.fits_all(&drops, &self.island.crate_space(self.ctx.catalog))
    }

    /// The jobs that run now: the seats, the tiles being cleared, the machines, the routes. It
    /// changes nothing on the island (`begin` did that); it only reads the workers' sheets
    /// (cached on first reading).
    fn running(&mut self) -> Vec<Run> {
        let mut runs = Vec::new();
        for s in 0..self.island.stations.len() {
            for k in 0..self.island.stations[s].seats.len() {
                let Some(worker) = self.island.stations[s].seats[k].worker else { continue };
                let mood = Mood::of(self.store.member(worker).map_or(0, |m| m.happiness));
                let Some(facts) = self.sheet(worker).map(|sh| sh.facts) else { continue };
                let work = &self.island.stations[s].work;
                let Some(need) = work.need(self.ctx.catalog, &facts, mood, self.ctx.limits.ev_ceiling) else {
                    continue;
                };
                let job = Job::Seat { station: s, seat: k };
                runs.push(Run { job, rate: work.rate(&facts), need, worker: Some(worker) });
            }
        }
        for k in 0..self.island.clearing.len() {
            let job = self.island.clearing[k];
            let Some(worker) = job.worker else { continue };
            // (the tile's obstacle and its rule: a tile cleared some other way has nothing left)
            let Some(obstacle) = self.island.cleared.obstacle_at(self.land, job.tile) else { continue };
            let Some(rule) = self.ctx.catalog.clearing(obstacle) else { continue };
            let Some(facts) = self.sheet(worker).map(|sh| sh.facts) else { continue };
            // (its drops wait for room in the Crates: 4c-3b, pick)
            if !self.drops_fit(job.tile, rule) {
                continue;
            }
            // (any Pokémon clears; one that doesn't fit at half a one-star's speed: F1)
            let rate = clearing_rate(stars(&facts, &rule.fitting, &rule.moves));
            runs.push(Run {
                job: Job::Clear(k),
                rate,
                need: clearing_units(rule.seconds),
                worker: Some(worker),
            });
        }
        self.running_machines(&mut runs);
        self.running_routes(&mut runs);
        self.running_plants(&mut runs);
        self.sped_up(&mut runs);
        runs
    }

    /// The speeding-up keeper's work (7.2 row 9, crate::catalog::KeeperJob::SpeedsUp): what it
    /// looks after (every seat of a station; a machine's batch, or a plant's ripening) runs `times`
    /// as fast, from the badge it comes with, while the spot can be sped up
    /// (Island::can_speed_up). Its pay is by time worked, as ever (F2): only the work goes faster.
    fn sped_up(&self, runs: &mut [Run]) {
        let Some((keeper, times)) = self.ctx.catalog.speeder() else { return };
        let Some(spot) = self.island.sped_up(self.ctx.catalog) else { return };
        if keeper.badges > self.ctx.limits.badges {
            return;
        }
        for r in runs.iter_mut() {
            let kept = match (spot, r.job) {
                (KeeperSpot::Station(s), Job::Seat { station, .. }) => usize::from(s) == station,
                (KeeperSpot::Machine(id), Job::Machine(k) | Job::Ripen(k)) => {
                    self.island.machines[k].id == id
                }
                _ => false,
            };
            if kept {
                r.rate = r.rate.saturating_mul(times);
            }
        }
    }

    /// The plants ripening (their box not full: one fruit a `seconds` alone, faster with the Grow
    /// helpers of their Place: crate::picking::grow_helpers) and the picks under way, leg by leg
    /// as a route's (one arrived at its holder waits while the Crates are full).
    fn running_plants(&mut self, runs: &mut Vec<Run>) {
        let catalog = self.ctx.catalog;
        let places = self.store.places().len();
        for k in 0..self.island.machines.len() {
            let m = &self.island.machines[k];
            let Some(plant) = catalog.machine(m.kind).and_then(MachineDef::plant) else { continue };
            let ripe: u16 = m.output.values().sum();
            if ripe >= plant.most {
                continue;
            }
            let helpers = match self.ctx.plan.place_near(m.tile, places) {
                Some(place) => {
                    let free = picking::free_of(self.store, self.island, place);
                    picking::grow_helpers(&free, catalog, |id| self.sheet(id).map(|sh| sh.facts))
                }
                None => 0,
            };
            let r = picking::Ripening::of(plant, catalog, helpers);
            runs.push(Run { job: Job::Ripen(k), rate: r.rate, need: r.need, worker: None });
        }
        let space = self.island.crate_space(catalog);
        for k in 0..self.island.picks.len() {
            let p = self.island.picks[k];
            let Some(trip) = self.trip_of(&p) else { continue };
            if p.stage(&trip) == Stage::AtEnd && self.island.crates.room(p.thing, &space) == 0 {
                continue; // (at its holder, waiting for room)
            }
            runs.push(Run { job: Job::Pick(k), rate: 1, need: p.need(&trip), worker: None });
        }
    }

    /// Pick `p`'s trip for its picker (`None`: the plant or the picker's record is gone; the pick
    /// is dropped at the next turn's start).
    fn trip_of(&mut self, p: &Pick) -> Option<picking::Trip> {
        let facts = self.sheet(p.picker)?.facts;
        picking::Trip::of(p, &self.island.machines, self.ctx.catalog, self.land, &facts)
    }

    /// The machines whose batch is under way (G7): alone at speed 1, faster with a fitting worker
    /// (a node with a building over it: the building's speeds, F10).
    fn running_machines(&mut self, runs: &mut Vec<Run>) {
        let catalog = self.ctx.catalog;
        for k in 0..self.island.machines.len() {
            let Some(w) = Working::of(&self.island.machines[k], catalog) else { continue };
            if !self.ctx.limits.unlocks(w.own) {
                continue; // (a node found before its Gym: G5)
            }
            let worker = self.island.machines[k].worker;
            let facts = worker.and_then(|w| self.sheet(w).map(|sh| sh.facts));
            let rate = factory::machine_rate(&w, facts.as_ref());
            if self.island.machines[k].started && rate > 0 {
                // (a worker whose record doesn't read isn't working it: no pay for the time)
                let worker = worker.filter(|_| facts.is_some());
                runs.push(Run { job: Job::Machine(k), rate, need: w.seconds().max(1), worker });
            }
        }
    }

    /// The routes whose carrier walks now (G2): one still at its start waits (`begin` found
    /// nothing to take, or no room at the end); on its way it walks; arrived, it waits for room;
    /// then it walks back.
    fn running_routes(&mut self, runs: &mut Vec<Run>) {
        let (catalog, land) = (self.ctx.catalog, self.land);
        for k in 0..self.island.routes.len() {
            let Some(carrier) = self.island.routes[k].carrier else { continue };
            let Some(facts) = self.sheet(carrier).map(|sh| sh.facts) else { continue };
            let (from, to, held) =
                (self.island.routes[k].from, self.island.routes[k].to, self.island.routes[k].held);
            let Some(tiles) = factory::distance(from, to, &self.island.machines, catalog, land) else {
                continue;
            };
            let need = factory::leg_seconds(catalog, &facts, tiles);
            let runs_now = match self.island.routes[k].stage(need) {
                Stage::AtStart => false,
                Stage::Going | Stage::Returning => true,
                Stage::AtEnd => held.is_none_or(|t| self.room(to, t) > 0),
            };
            if runs_now {
                runs.push(Run { job: Job::Route(k), rate: 1, need, worker: Some(carrier) });
            }
        }
    }

    /// How much of `thing` `end` has to give (the Crates; a machine's output box).
    fn available(&self, end: End, thing: Thing) -> u16 {
        match end {
            End::Crates(_) => self.island.crates.count(thing).min(u32::from(u16::MAX)) as u16,
            End::Machine(id) => {
                self.island.placed_machine(id).map_or(0, |m| m.output.get(&thing).copied().unwrap_or(0))
            }
        }
    }

    /// How much of `thing` `end` has room for (the Crates; a machine's input box).
    fn room(&self, end: End, thing: Thing) -> u16 {
        match end {
            End::Crates(_) => self.island.crates.room(thing, &self.island.crate_space(self.ctx.catalog)),
            End::Machine(id) => self
                .island
                .placed_machine(id)
                .map_or(0, |m| Working::of(m, self.ctx.catalog).map_or(0, |w| m.room_for(&w, thing))),
        }
    }

    fn take_from(&mut self, end: End, thing: Thing, n: u16) {
        match end {
            End::Crates(_) => {
                self.island.crates.take(crate::catalog::Want::One(thing), n, self.ctx.catalog);
            }
            End::Machine(id) => {
                if let Some(m) = self.island.machines.iter_mut().find(|m| m.id == id) {
                    factory::take(&mut m.output, thing, n);
                }
            }
        }
    }

    /// Puts `n` of `thing` into `end` (call with no more than its [`Runner::room`]). None is
    /// nothing: no empty line is left in a box (the file refuses one).
    fn put_into(&mut self, end: End, thing: Thing, n: u16) {
        if n == 0 {
            return;
        }
        match end {
            End::Crates(_) => self.island.give_back(thing, n, self.ctx.catalog),
            End::Machine(id) => {
                if let Some(m) = self.island.machines.iter_mut().find(|m| m.id == id) {
                    *m.input.entry(thing).or_insert(0) += n;
                }
            }
        }
    }

    /// Machine `k`'s batch is done at island time `at`: its outputs in its box, its worker paid.
    fn finish_machine(&mut self, k: usize, at: u64) {
        let Some(w) = Working::of(&self.island.machines[k], self.ctx.catalog) else { return };
        let m = &mut self.island.machines[k];
        m.finish(&w);
        let (id, worker, kind) = (m.id, m.worker, m.kind);
        self.island.since.add(Line::Batches(kind), 1);
        let Some(worker) = worker else { return };
        let mood = Mood::of(self.store.member(worker).map_or(0, |m| m.happiness));
        let made = w.outputs().map(|(what, count)| Goods { what, count }).collect();
        self.paid(worker, mood, at, Site::Machine(id), 0, made);
    }

    /// Plant `k` ripened a fruit: onto it (no worker: nobody is paid).
    fn finish_ripening(&mut self, k: usize) {
        let m = &mut self.island.machines[k];
        m.progress = 0;
        if let Some(plant) = self.ctx.catalog.machine(m.kind).and_then(MachineDef::plant) {
            *m.output.entry(plant.fruit).or_insert(0) += 1;
        }
    }

    /// Pick `k`'s leg is done at island time `at`: picked, its picker sets off with the fruit;
    /// arrived, the fruit goes into the Crates (room was waited for: [`Runner::running_plants`]),
    /// the report is told (no pay: its happiness came by the clock) and it walks back; back, the
    /// pick is over and its picker free again.
    fn finish_pick(&mut self, k: usize, at: u64) {
        let p = self.island.picks[k];
        match p.leg {
            Leg::AtStart => (self.island.picks[k].leg, self.island.picks[k].progress) = (Leg::Going, 0),
            Leg::Going => {
                let space = self.island.crate_space(self.ctx.catalog);
                if self.island.crates.put(p.thing, 1, &space) > 0 {
                    return; // (no room after all: it waits there)
                }
                (self.island.picks[k].leg, self.island.picks[k].progress) = (Leg::Returning, 0);
                self.island.since.add(Line::Picked(p.thing), 1);
                let jobs = &mut self.report.jobs;
                if jobs.len() >= REPORT_JOBS_MAX {
                    jobs.remove(0);
                }
                let made = vec![Goods { what: p.thing, count: 1 }];
                jobs.push(JobDone {
                    at,
                    site: Site::Pick(p.plant),
                    worker: p.picker,
                    pays: 0,
                    exp: 0,
                    banked: 0,
                    evs: 0,
                    made,
                });
            }
            Leg::Returning => {
                self.island.picks.remove(k);
            }
        }
    }

    /// Route `k`'s leg is done at island time `at`: arrived, it puts down what fits (the rest
    /// waits with it for room) and is paid for it; back, it is at the start again.
    fn finish_leg(&mut self, k: usize, at: u64) {
        let r = &self.island.routes[k];
        let (id, to, held, hand, carrier) = (r.id, r.to, r.held, r.hand, r.carrier);
        match r.leg {
            Leg::Going => {
                let Some(thing) = held else {
                    // (nothing in hand: walk back)
                    let r = &mut self.island.routes[k];
                    (r.hand, r.leg, r.progress) = (0, Leg::Returning, 0);
                    return;
                };
                let n = hand.min(self.room(to, thing));
                self.put_into(to, thing, n);
                let r = &mut self.island.routes[k];
                r.hand -= n;
                if r.hand == 0 {
                    (r.held, r.leg, r.progress) = (None, Leg::Returning, 0);
                }
                let Some(carrier) = carrier.filter(|_| n > 0) else { return };
                let mood = Mood::of(self.store.member(carrier).map_or(0, |m| m.happiness));
                self.paid(carrier, mood, at, Site::Route(id), 0, vec![Goods { what: thing, count: n }]);
            }
            Leg::Returning | Leg::AtStart => {
                let r = &mut self.island.routes[k];
                (r.leg, r.progress) = (Leg::AtStart, 0);
            }
        }
    }

    /// The job at station `s`, seat `k` finished at island time `at`.
    fn finish(&mut self, s: usize, k: usize, at: u64) {
        let station = &mut self.island.stations[s];
        station.seats[k].progress = 0;
        let Some(worker) = station.seats[k].worker else { return };
        let Some(Some(sheet)) = self.sheets.get_mut(&worker) else { return };
        let mood = Mood::of(self.store.member(worker).map_or(0, |m| m.happiness));
        let bonus = u16::from(self.rng.below(100) < mood.bonus_percent());
        let ceiling = self.ctx.limits.ev_ceiling;
        let (made, evs) = station.work.produce(self.ctx.catalog, bonus, &mut sheet.facts, mood, ceiling);
        self.paid(worker, mood, at, Site::Station(s as StationId), evs, made.into_iter().collect());
    }

    /// The tile at `k` of the island's clearing list finished at island time `at`: cleared, the
    /// node it hid found (piece 4c-3a), its drops into the Crates (room was waited for:
    /// [`Runner::running`]), the worker paid as for any job, the job gone.
    fn finish_clearing(&mut self, k: usize, at: u64) {
        let job = self.island.clearing.remove(k);
        let Some(worker) = job.worker else { return };
        let land = self.land;
        let Some(obstacle) = self.island.cleared.obstacle_at(land, job.tile) else { return };
        let node = land.node_at(job.tile);
        if node.is_some() && !self.island.room_for_node(self.ctx.catalog) {
            // (no room for the node it hides: the tile stays covered and the job stops, its
            // progress kept, rather than the node be lost: reviews B1, R2)
            self.island.clearing.insert(k, ClearJob { worker: None, ..job });
            return;
        }
        self.island.cleared.set(land, job.tile);
        self.island.since.add(Line::Cleared(obstacle), 1);
        if let Some(kind) = node {
            self.island.found_node(kind, job.tile, self.ctx.catalog, land);
        }
        self.island.find_reached_nodes(land, self.ctx.catalog);
        let drops = self
            .ctx
            .catalog
            .clearing(obstacle)
            .map_or_else(Vec::new, |r| r.drops_at(land.tile_roll(job.tile)));
        for &(material, count) in &drops {
            self.island.give_back(Thing::Material(material), count, self.ctx.catalog);
        }
        let made = drops.iter().map(|&(m, count)| Goods { what: Thing::Material(m), count }).collect();
        let mood = Mood::of(self.store.member(worker).map_or(0, |m| m.happiness));
        self.paid(worker, mood, at, Site::Clearing(job.tile), 0, made);
    }

    /// A finished job: the worker is paid for the time it built up (F2: one job's pay, work EXP
    /// into its sheet and +1 happiness, for every [`PAY_SECONDS`]; the rest kept), and the report.
    fn paid(&mut self, worker: MemberId, mood: Mood, at: u64, site: Site, evs: u16, made: Vec<Goods>) {
        let Some(Some(sheet)) = self.sheets.get_mut(&worker) else { return };
        let Some(member) = self.store.member_mut(worker) else { return };
        // (written back whatever the pay: a stat machine's session put its EVs in the sheet)
        sheet.changed = true;
        let (pays, added) = pay(&mut sheet.facts, &mut member.worked, mood, self.ctx);
        self.store.cheer(worker, u64::from(pays) * u64::from(HAPPINESS_PER_JOB));
        let jobs = &mut self.report.jobs;
        if jobs.len() >= REPORT_JOBS_MAX {
            jobs.remove(0);
        }
        jobs.push(JobDone { at, site, worker, pays, exp: added.exp, banked: added.banked, evs, made });
    }

    /// Every Pokémon living in a place that suits it grows 1 happier for each
    /// [`HAPPINESS_PLACE_SECONDS`] mark the clock passes between `from` and `to`.
    fn grow_happier(&mut self, from: u64, to: u64) {
        let marks = to / HAPPINESS_PLACE_SECONDS - from / HAPPINESS_PLACE_SECONDS;
        if marks == 0 {
            return;
        }
        let (store, dex) = (&*self.store, self.ctx.dex);
        let fits = self.place_fits.get_or_insert_with(|| {
            store
                .members()
                .iter()
                .map(|m| {
                    let kind = store.places()[usize::from(m.place)].kind;
                    (m.id, dex.read(&m.mon).is_some_and(|f| kind.fits(f.types)))
                })
                .collect()
        });
        for &(id, fit) in fits.iter() {
            if fit {
                self.store.cheer(id, marks);
            }
        }
    }

    /// Write the workers' changed facts back into their records; note level-ups (the card's
    /// "!") and who reached a full bank.
    fn write_back(self) {
        let ctx = self.ctx;
        for (id, sheet) in self.sheets {
            let Some(sheet) = sheet.filter(|s| s.changed) else { continue };
            let Some(member) = self.store.member_mut(id) else { continue };
            ctx.dex.write(&mut member.mon, &sheet.facts);
            member.bank_rest =
                (sheet.facts.banked % ctx.dex.bank_unit().max(1)).min(u32::from(u8::MAX)) as u8;
            if sheet.facts.level > sheet.level_before {
                let from = member.unseen_from.map_or(sheet.level_before, |u| u.min(sheet.level_before));
                member.unseen_from = Some(from);
                let entry = self.report.levelled.entry(id).or_insert((sheet.level_before, sheet.facts.level));
                entry.1 = sheet.facts.level;
            }
            if at_level_cap(ctx.dex, &sheet.facts, ctx.limits.cap()) {
                self.report.at_cap.insert(id);
            }
        }
    }
}
