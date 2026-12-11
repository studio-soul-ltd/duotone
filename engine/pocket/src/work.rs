//! Running the island up to its clock: jobs finish, bins fill, workers gain
//! (docs/POCKET_DIMENSION.md Q8, Q9.1, Q9.4, Q9.4b, Q9.6, Q19, Q19a–d, Q24b).
//!
//! [`settle`] moves the island from the time it was last run to the clock's time, one finished
//! job at a time, in the order they finish. The same code runs a minute of live play and a day
//! away, so "while you were away" is exactly what would have happened with the app open.
//!
//! A seat **runs** while it has a worker whose record reads and its station has something to do:
//! a farm with a crop and room in its bin, a mine with room in its cart, a bench with an order,
//! a machine whose stat the worker can still gain in (under the badge ceiling). A seat that
//! doesn't run keeps its progress and waits. So time away is capped by the bins, the orders and
//! the ceiling for free (Q19a).
//!
//! Each finished job: what the station makes (a happier worker sometimes makes one extra:
//! Q19.1), the machine's EVs (Q24b), the work EXP (Q19a, Q19b), +1 happiness (Q19). Every
//! Pokémon living in a place that suits it also grows happier with time (Q6, Q9.1).

use std::collections::BTreeMap;

use crate::catalog::Goods;
use crate::gains::{HAPPINESS_PER_JOB, HAPPINESS_PLACE_SECONDS, Mood, add_work_exp, at_level_cap, work_exp};
use crate::island::{Island, StationId};
use crate::mon::MonFacts;
use crate::rng::Rng;
use crate::store::{MemberId, Store};
use crate::{Context, Report};

/// The report keeps at most this many finished jobs (the newest): enough for the "+EXP" signs
/// between two frames and the away summary's counts.
pub const REPORT_JOBS_MAX: usize = 256;

/// One finished job, for the island's "+EXP" sign and the away summary (Q19c).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobDone {
    /// Island time it finished.
    pub at: u64,
    pub station: StationId,
    pub worker: MemberId,
    /// EXP that went into the worker, and into its bank.
    pub exp: u32,
    pub banked: u32,
    /// EVs a machine gave.
    pub evs: u16,
    /// What it made (a machine makes nothing).
    pub made: Option<Goods>,
}

/// A worker's facts while the island runs: read once, changed by each job, written back at the
/// end.
struct Sheet {
    facts: MonFacts,
    level_before: u8,
    changed: bool,
}

/// A seat that runs now: work units a second, and how many its job needs.
struct Run {
    station: usize,
    seat: usize,
    rate: u32,
    need: u32,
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
    /// Each worker's sheet; `None` remembers "its record didn't read", so it isn't read again.
    sheets: BTreeMap<MemberId, Option<Sheet>>,
    /// Who lives in a place that suits it (read at the first happiness mark of the run).
    place_fits: Option<Vec<(MemberId, bool)>>,
}

/// Run the island from its last run up to its clock.
pub(crate) fn settle(
    store: &mut Store,
    island: &mut Island,
    rng: &mut Rng,
    report: &mut Report,
    ctx: &Context,
) {
    let mut run = Runner { store, island, rng, report, ctx, sheets: BTreeMap::new(), place_fits: None };
    run.up_to(run.island.clock.now());
    run.write_back();
}

impl Runner<'_> {
    fn up_to(&mut self, target: u64) {
        // one finished job a turn; jobs finishing at the same moment take one turn each
        loop {
            let t = self.island.settled_at;
            let runs = self.running();
            let due = runs
                .iter()
                .map(|r| {
                    let left = r.need.saturating_sub(self.island.stations[r.station].seats[r.seat].progress);
                    (t + u64::from(left.div_ceil(r.rate)), r)
                })
                .min_by_key(|(at, _)| *at)
                .filter(|(at, _)| *at <= target);
            let until = due.as_ref().map_or(target, |(at, _)| *at).max(t);
            for r in &runs {
                let seat = &mut self.island.stations[r.station].seats[r.seat];
                let done = u64::from(seat.progress) + (until - t) * u64::from(r.rate);
                seat.progress = done.min(u64::from(r.need)) as u32;
            }
            self.grow_happier(t, until);
            self.island.settled_at = until;
            match due {
                Some((at, r)) => self.finish(r.station, r.seat, at),
                None => break,
            }
        }
    }

    /// The seats that run now.
    fn running(&mut self) -> Vec<Run> {
        let mut runs = Vec::new();
        for (s, station) in self.island.stations.iter().enumerate() {
            for (k, seat) in station.seats.iter().enumerate() {
                let Some(worker) = seat.worker else { continue };
                let Some(member) = self.store.member(worker) else { continue };
                // Rust note: `entry(…).or_insert_with(…)` reads the worker's record the first
                // time only; later calls find the sheet already there.
                let sheet = self.sheets.entry(worker).or_insert_with(|| {
                    self.ctx.dex.read(&member.mon).map(|mut facts| {
                        facts.banked += u32::from(member.bank_rest);
                        Sheet { facts, level_before: facts.level, changed: false }
                    })
                });
                let Some(sheet) = sheet else { continue };
                let mood = Mood::of(member.happiness);
                let Some(need) =
                    station.work.need(self.ctx.catalog, &sheet.facts, mood, self.ctx.limits.ev_ceiling)
                else {
                    continue;
                };
                let rate = station.work.rate(&sheet.facts);
                runs.push(Run { station: s, seat: k, rate, need });
            }
        }
        runs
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
        let (made, evs) =
            station.work.produce(self.ctx.catalog, self.rng, bonus, &mut sheet.facts, mood, ceiling);
        let earned = work_exp(sheet.facts.base_exp, sheet.facts.level, mood);
        let added = add_work_exp(self.ctx.dex, &mut sheet.facts, earned, self.ctx.limits.cap());
        sheet.changed = true;
        self.store.cheer(worker, u64::from(HAPPINESS_PER_JOB));
        let jobs = &mut self.report.jobs;
        if jobs.len() >= REPORT_JOBS_MAX {
            jobs.remove(0);
        }
        jobs.push(JobDone {
            at,
            station: s as StationId,
            worker,
            exp: added.exp,
            banked: added.banked,
            evs,
            made,
        });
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
