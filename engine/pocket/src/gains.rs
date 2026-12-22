//! What workers gain: happiness, work EXP with the bank's one level, EVs from a stat machine
//! (docs/POCKET_DIMENSION.md Q19, Q19a, Q19b, Q19.1, Q24a–c).

use crate::growth;
use crate::mon::{Dex, MonFacts, level_for};
use crate::types::Stat;

/// Island happiness runs from 0 to this. It is the island's own number, kept in the store's
/// file, not the game's friendship byte: the island never changes Return, Frustration or
/// happiness evolutions (rule 3). **Open for Playwright** (all the happiness numbers).
pub const HAPPINESS_MAX: u8 = 100;
/// From here a Pokémon is happy (×1.5), and from [`HAPPIEST_FROM`] happiest (×2).
pub const HAPPY_FROM: u8 = 40;
pub const HAPPIEST_FROM: u8 = 80;
/// Each job's pay raises the worker's happiness by this (Q19; one pay every [`PAY_SECONDS`]
/// worked: F2).
pub const HAPPINESS_PER_JOB: u8 = 1;
/// A worker earns one job's pay ([`work_exp`] and [`HAPPINESS_PER_JOB`]) for every this many
/// island seconds it works, at any job (F2, replacing Q19a's "per finished job"): counted in
/// seconds on the worker ([`crate::store::Member::worked`]) and paid in whole pays as its jobs
/// finish, so a job's length never changes how fast Pokémon level or grow happy.
pub const PAY_SECONDS: u32 = 3 * 60;
/// The most unpaid seconds a worker can hold: far past anything real (pays come as each job
/// finishes, and the longest job, a crop, takes at most half an hour:
/// [`crate::catalog::MAX_CYCLE_SECONDS`]). A store file saying more is damaged there: crate::file
/// reads it as this.
pub const WORKED_MAX: u32 = 24 * 60 * 60;
/// Living in a place that suits it raises a Pokémon's happiness by 1 every this many island
/// seconds (Q6, Q9.1).
pub const HAPPINESS_PLACE_SECONDS: u64 = 10 * 60;
/// The chance, in percent, that a finished harvest or craft gives one extra (Q19.1): happy,
/// happiest (a neutral worker never does).
pub const BONUS_PERCENT_HAPPY: u32 = 10;
pub const BONUS_PERCENT_HAPPIEST: u32 = 20;

/// A stat machine's session: this many island seconds (Q24b).
pub const EV_SESSION_SECONDS: u32 = 5 * 60;
/// EVs one session gives before the fitting-type and happiness factors (Q24b).
pub const EVS_PER_SESSION: u16 = 8;
/// The game's EV limits (Q24a): a stat, and all six together (crate::growth, shared with the
/// battles).
pub use growth::{EV_STAT_MAX, EV_TOTAL_MAX};

/// How happy a Pokémon is, in the three steps that multiply what it gains.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mood {
    Neutral,
    Happy,
    Happiest,
}

impl Mood {
    pub fn of(happiness: u8) -> Mood {
        if happiness >= HAPPIEST_FROM {
            Mood::Happiest
        } else if happiness >= HAPPY_FROM {
            Mood::Happy
        } else {
            Mood::Neutral
        }
    }

    /// Its factor in halves: ×1 = 2, ×1.5 = 3, ×2 = 4 (whole numbers keep the sums exact).
    pub fn halves(self) -> u32 {
        match self {
            Mood::Neutral => 2,
            Mood::Happy => 3,
            Mood::Happiest => 4,
        }
    }

    /// The chance of a bonus yield, in percent.
    pub fn bonus_percent(self) -> u32 {
        match self {
            Mood::Neutral => 0,
            Mood::Happy => BONUS_PERCENT_HAPPY,
            Mood::Happiest => BONUS_PERCENT_HAPPIEST,
        }
    }
}

/// The EXP one job's pay is (Q19a; one every [`PAY_SECONDS`] worked): ¼ of what beating a wild
/// Pokémon of the worker's own species and level gives by the engine's Gen 5 formula (wild, one
/// participant: `floor(b·L/5) + 1`, since the level factor is 1 at equal levels), × the mood.
/// Whose base EXP counts ("a wild Pokémon of the worker's own level") is taken as the worker's
/// own species'. **Open for Playwright.**
pub fn work_exp(base_exp: u16, level: u8, mood: Mood) -> u32 {
    let wild = u32::from(base_exp) * u32::from(level) / 5 + 1;
    wild * mood.halves() / 8
}

/// What adding EXP did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ExpAdded {
    /// EXP that went into the Pokémon's EXP (and may have levelled it).
    pub exp: u32,
    /// EXP that went into the bank.
    pub banked: u32,
}

/// The level cap as the rules use it (crate::growth::level_cap, the battles' own rule): 0 (the
/// relay didn't say) and anything past 100 mean no cap, 100.
pub use growth::level_cap;

/// The most the bank takes from work (Q19b): the EXP from the cap's level to the next.
pub fn bank_limit(dex: &dyn Dex, mon: &MonFacts, cap: u8) -> u32 {
    let cap = level_cap(cap);
    if cap >= 100 {
        return 0;
    }
    dex.exp_at(mon.species, mon.form, cap + 1).saturating_sub(dex.exp_at(mon.species, mon.form, cap))
}

/// The worker's bank is full: its card says "At the level cap" (Q19b).
pub fn at_level_cap(dex: &dyn Dex, mon: &MonFacts, cap: u8) -> bool {
    mon.level >= level_cap(cap) && mon.banked >= bank_limit(dex, mon, cap)
}

/// Add work EXP to `mon` under the level cap `cap`, the battles' rule with Q19b's limit.
///
/// As in battle (engine/host rewards.rs), what is already banked is paid first while there is
/// room under the cap. What doesn't fit goes to the bank **only while it holds less than one
/// level's worth**: work fills the bank up to [`bank_limit`] and no further (battle EXP, banked by
/// the host, isn't limited, so a bank may already hold more; work then adds nothing to it).
///
/// The bank is exact here. The record keeps it in whole units of 32; the store keeps what's under
/// a unit beside the record (crate::store::Member::bank_rest), so nothing is lost per job and the
/// island comes out the same however often it is settled.
pub fn add_work_exp(dex: &dyn Dex, mon: &mut MonFacts, earned: u32, cap: u8) -> ExpAdded {
    let cap = level_cap(cap);
    let exp_at_cap = dex.exp_at(mon.species, mon.form, cap);
    let room = growth::room(mon.level, mon.exp, cap, exp_at_cap);
    let paid = growth::pay_exp(room, mon.banked, earned, Some(bank_limit(dex, mon, cap)));
    mon.exp += paid.exp();
    mon.banked = paid.banked;
    mon.level = mon.level.max(level_for(dex, mon.species, mon.form, mon.exp));
    ExpAdded { exp: paid.from_earned, banked: paid.bank_added }
}

/// What one machine session would give `mon` in `stat`: 8 × the fitting factor × the mood,
/// then up to the badge ceiling (Q24a, Q24c), 252 a stat and 510 in all. 0 = it can't gain
/// (the machine then stands still for it).
pub fn session_evs(mon: &MonFacts, stat: Stat, fits: bool, mood: Mood, ceiling: u16) -> u16 {
    let factor = if fits { crate::types::FIT_EV_FACTOR } else { 1 };
    // Rust note: `as u16` turns one number type into another; the mood's halves are 2–4, so
    // the result always fits.
    let full = EVS_PER_SESSION * factor * mood.halves() as u16 / 2;
    let now = u16::from(mon.evs[stat.index()]);
    let total: u16 = mon.evs.iter().map(|&e| u16::from(e)).sum();
    full.min(growth::ev_room(now, total, ceiling))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Type;

    /// Medium Fast (level³), the simplest curve.
    struct Cube;
    impl Dex for Cube {
        fn read(&self, _: &crate::mon::MonBytes) -> Option<MonFacts> {
            None
        }
        fn write(&self, _: &mut crate::mon::MonBytes, _: &MonFacts) {}
        fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
            u32::from(level).pow(3)
        }
        fn bank_unit(&self) -> u32 {
            1
        }
    }

    fn mon(level: u8, banked: u32) -> MonFacts {
        MonFacts {
            species: 540,
            form: 0,
            types: [Type::BUG, Type::GRASS],
            base_exp: 62,
            level,
            exp: u32::from(level).pow(3),
            banked,
            evs: [0; 6],
            moves: [0; 4],
            fully_evolved: false,
            rarity: 0,
            ability: 0,
        }
    }

    #[test]
    fn a_quarter_of_a_wild_battle_times_the_mood() {
        // Sewaddle (base 62) Lv 12: a wild one of its level gives 62·12/5 + 1 = 149
        assert_eq!(work_exp(62, 12, Mood::Neutral), 149 / 4);
        assert_eq!(work_exp(62, 12, Mood::Happy), 149 * 3 / 8);
        assert_eq!(work_exp(62, 12, Mood::Happiest), 149 / 2);
    }

    #[test]
    fn moods() {
        assert_eq!(Mood::of(0), Mood::Neutral);
        assert_eq!(Mood::of(HAPPY_FROM), Mood::Happy);
        assert_eq!(Mood::of(HAPPIEST_FROM), Mood::Happiest);
    }

    #[test]
    fn below_the_cap_exp_goes_in_and_levels() {
        let mut m = mon(10, 0);
        let added = add_work_exp(&Cube, &mut m, 400, 17);
        assert_eq!(added, ExpAdded { exp: 400, banked: 0 });
        assert_eq!(m.exp, 1400);
        assert_eq!(m.level, 11); // 11³ = 1331
    }

    #[test]
    fn at_the_cap_work_banks_one_level_only() {
        let mut m = mon(17, 0);
        let one = 18u32.pow(3) - 17u32.pow(3); // 919 (bank unit 1 here)
        let added = add_work_exp(&Cube, &mut m, 600, 17);
        assert_eq!(added, ExpAdded { exp: 0, banked: 600 });
        let added = add_work_exp(&Cube, &mut m, 600, 17);
        assert_eq!(added.banked, one - 600);
        assert_eq!(m.banked, one);
        assert!(at_level_cap(&Cube, &m, 17));
        assert_eq!(add_work_exp(&Cube, &mut m, 600, 17), ExpAdded::default());
        assert_eq!(m.exp, 17u32.pow(3));
    }

    #[test]
    fn a_bank_already_over_one_level_from_battles_takes_no_work() {
        let mut m = mon(17, 5000);
        assert_eq!(add_work_exp(&Cube, &mut m, 600, 17), ExpAdded::default());
        assert_eq!(m.banked, 5000);
    }

    #[test]
    fn after_a_badge_the_bank_pays_out_first() {
        let mut m = mon(17, 919);
        // the cap rose to 18: room = 18³ − 17³ = 919, all of it from the bank
        let added = add_work_exp(&Cube, &mut m, 100, 18);
        assert_eq!(m.level, 18);
        assert_eq!(m.exp, 18u32.pow(3));
        assert_eq!(added.exp, 0);
        assert_eq!(added.banked, 100, "the job's own EXP is banked at the new cap");
        assert_eq!(m.banked, 100);
    }

    #[test]
    fn crossing_the_cap_splits_between_exp_and_bank() {
        let mut m = mon(16, 0);
        let room = 17u32.pow(3) - 16u32.pow(3);
        let added = add_work_exp(&Cube, &mut m, room + 50, 17);
        assert_eq!(added, ExpAdded { exp: room, banked: 50 });
        assert_eq!(m.level, 17);
    }

    #[test]
    fn cap_0_means_no_cap() {
        assert_eq!(level_cap(0), 100);
        assert_eq!(level_cap(250), 100);
        let mut m = mon(5, 0);
        let added = add_work_exp(&Cube, &mut m, 500, 0);
        assert_eq!(added, ExpAdded { exp: 500, banked: 0 });
        assert!(m.level > 5);
        assert!(!at_level_cap(&Cube, &m, 0));
    }

    #[test]
    fn no_bank_at_level_100() {
        let mut m = mon(100, 0);
        assert_eq!(add_work_exp(&Cube, &mut m, 999, 100), ExpAdded::default());
    }

    #[test]
    fn session_evs_rates() {
        let m = mon(10, 0);
        assert_eq!(session_evs(&m, Stat::Speed, false, Mood::Neutral, 252), 8);
        assert_eq!(session_evs(&m, Stat::Speed, true, Mood::Neutral, 252), 16);
        assert_eq!(session_evs(&m, Stat::Speed, false, Mood::Happy, 252), 12);
        assert_eq!(session_evs(&m, Stat::Speed, true, Mood::Happiest, 252), 32);
    }

    #[test]
    fn session_evs_stop_at_the_ceiling_and_the_limits() {
        let mut m = mon(10, 0);
        m.evs[Stat::Attack.index()] = 25;
        assert_eq!(session_evs(&m, Stat::Attack, true, Mood::Happiest, 30), 5);
        m.evs[Stat::Attack.index()] = 30;
        assert_eq!(session_evs(&m, Stat::Attack, true, Mood::Happiest, 30), 0);
        // a ceiling past 252 still stops at 252
        m.evs[Stat::Attack.index()] = 250;
        assert_eq!(session_evs(&m, Stat::Attack, true, Mood::Happiest, 300), 2);
        // 510 in all
        m.evs = [252, 252, 0, 0, 0, 0];
        assert_eq!(session_evs(&m, Stat::Speed, true, Mood::Happiest, 252), 6);
    }
}
