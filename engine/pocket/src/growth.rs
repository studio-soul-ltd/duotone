//! How a Pokémon grows under Duotone's limits: the level cap with its EXP bank, and the EV
//! limits with the badge ceiling. **One copy for battles and the island** (review L7, piece 7):
//! the engine host's battle rewards (engine/host/src/rewards.rs) and the island's work
//! (crate::gains) both call these, so the two can't drift apart.
//!
//! Plain numbers in, plain numbers out: the caller looks up the EXP curves (the host with its
//! `Lookup`, the island with its [`crate::Dex`]) and passes the EXP the cap's level needs. The
//! numbers that change with badges (the cap itself, the EV ceiling's curve) are the engine
//! host's; this module only applies them (docs/POCKET_DIMENSION.md "Built: the EV ceiling").

/// No level cap: the Champion is beaten, the new-game settings turned it off, or the game
/// didn't say (0).
pub const NO_CAP: u8 = 100;

/// The game's EV limits (Q24a): one stat, and all six together. Battles, vitamins, the
/// island's machines and the stat training games all stop here (the game's own battle code
/// stopped a stat at 255 with no total: Duotone uses 252 / 510 everywhere since piece 7).
pub const EV_STAT_MAX: u16 = 252;
pub const EV_TOTAL_MAX: u16 = 510;

/// The level cap as every rule reads it: 0 (not known) and anything past 100 mean no cap, so
/// 0 can't turn into "cap 1".
pub fn level_cap(raw: u8) -> u8 {
    if raw == 0 { NO_CAP } else { raw.min(NO_CAP) }
}

/// The EXP the cap still has room for: 0 at or past the cap's level, else the EXP of the cap's
/// level (`exp_at_cap`, from the Pokémon's own curve) less the EXP it has.
pub fn room(level: u8, exp: u32, cap: u8, exp_at_cap: u32) -> u32 {
    if level >= level_cap(cap) { 0 } else { exp_at_cap.saturating_sub(exp) }
}

/// What [`pay_exp`] decided.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Paid {
    /// EXP taken out of the bank into the Pokémon's EXP.
    pub from_bank: u32,
    /// EXP of the new gain that went into the Pokémon's EXP.
    pub from_earned: u32,
    /// The bank afterwards.
    pub banked: u32,
    /// How much of the new gain went into the bank (`banked` less what was left of the old bank).
    pub bank_added: u32,
}

impl Paid {
    /// Everything added to the Pokémon's EXP (what a battle shows: "gained N Exp. Points").
    pub fn exp(self) -> u32 {
        self.from_bank + self.from_earned
    }
}

/// `earned` new EXP under the cap (`room` from [`room`]): **what is already banked is paid
/// first**, then the new EXP, both up to the room; what doesn't fit is banked.
///
/// `bank_limit`: `None` = the bank takes everything (battles). `Some(n)` = new EXP fills the
/// bank only up to `n`, and a bank already at or past `n` takes nothing more (the island's
/// work, Q19b: one level's worth). Sums saturate, so no number can wrap.
pub fn pay_exp(room: u32, banked: u32, earned: u32, bank_limit: Option<u32>) -> Paid {
    let from_bank = banked.min(room);
    let from_earned = earned.min(room - from_bank);
    let old_left = banked - from_bank;
    let over = earned - from_earned;
    // Rust note: `match` on an `Option` handles both cases; `Some(limit) if …` adds a test.
    let banked = match bank_limit {
        None => old_left.saturating_add(over),
        Some(limit) if old_left >= limit => old_left,
        Some(limit) => old_left.saturating_add(over).min(limit),
    };
    Paid { from_bank, from_earned, banked, bank_added: banked - old_left }
}

/// How many more EVs one stat may take: up to the badge `ceiling` (never past
/// [`EV_STAT_MAX`]) and while all six stay within [`EV_TOTAL_MAX`]. `now` = the stat's EVs,
/// `total` = all six. EVs already over the ceiling (a traded Pokémon, an old save) are kept:
/// the ceiling stops gains, it never takes EVs away.
pub fn ev_room(now: u16, total: u16, ceiling: u16) -> u16 {
    let stat_room = ceiling.min(EV_STAT_MAX).saturating_sub(now);
    stat_room.min(EV_TOTAL_MAX.saturating_sub(total))
}

/// Adds `gains` (per stat, in the caller's stat order) to `evs` under [`ev_room`]; stats are
/// filled in that order when the 510 total runs out. Returns what each stat really got; the
/// rest is lost (EVs have no bank: Q24c).
pub fn add_evs(evs: &mut [u16; 6], gains: [u16; 6], ceiling: u16) -> [u16; 6] {
    let mut added = [0u16; 6];
    for s in 0..6 {
        let total: u16 = evs.iter().sum();
        let take = gains[s].min(ev_room(evs[s], total, ceiling));
        evs[s] += take;
        added[s] = take;
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_0_and_over_100_mean_none() {
        assert_eq!(level_cap(0), 100);
        assert_eq!(level_cap(250), 100);
        assert_eq!(level_cap(17), 17);
    }

    #[test]
    fn room_is_0_at_the_cap() {
        assert_eq!(room(17, 4913, 17, 4913), 0);
        assert_eq!(room(20, 8000, 17, 4913), 0);
        assert_eq!(room(16, 4500, 17, 4913), 413);
    }

    #[test]
    fn battles_bank_everything_over_the_room() {
        // the host's old rule: gain = earned + banked, shown = min(gain, room), the rest banked
        for (room_, banked, earned) in [(197, 0, 500), (0, 303, 40), (3635, 3000, 50), (3635, 9000, 10)] {
            let p = pay_exp(room_, banked, earned, None);
            let gain = banked + earned;
            assert_eq!(p.exp(), gain.min(room_));
            assert_eq!(p.banked, gain.saturating_sub(room_));
        }
    }

    #[test]
    fn work_fills_the_bank_up_to_its_limit_only() {
        assert_eq!(pay_exp(0, 0, 600, Some(919)).banked, 600);
        let p = pay_exp(0, 600, 600, Some(919));
        assert_eq!((p.banked, p.bank_added), (919, 319), "the new gain fills the bank to the limit");
        let p = pay_exp(0, 5000, 600, Some(919));
        assert_eq!((p.banked, p.bank_added), (5000, 0), "a bank past the limit takes nothing");
        let p = pay_exp(919, 919, 100, Some(919));
        assert_eq!(
            (p.from_bank, p.from_earned, p.banked, p.bank_added),
            (919, 0, 100, 100),
            "the bank is paid first"
        );
    }

    #[test]
    fn nothing_wraps() {
        let p = pay_exp(0, u32::MAX, u32::MAX, None);
        assert_eq!(p.banked, u32::MAX);
    }

    #[test]
    fn ev_room_keeps_the_ceiling_252_and_510() {
        assert_eq!(ev_room(0, 0, 32), 32);
        assert_eq!(ev_room(25, 25, 32), 7);
        assert_eq!(ev_room(40, 40, 32), 0, "over the ceiling: nothing more, nothing taken");
        assert_eq!(ev_room(250, 250, 300), 2, "a ceiling past 252 still stops at 252");
        assert_eq!(ev_room(0, 504, 252), 6, "510 in all");
    }

    #[test]
    fn add_evs_fills_in_order_and_loses_the_rest() {
        let mut evs = [0, 30, 0, 0, 0, 0];
        assert_eq!(add_evs(&mut evs, [4, 4, 0, 40, 0, 0], 32), [4, 2, 0, 32, 0, 0]);
        assert_eq!(evs, [4, 32, 0, 32, 0, 0]);
        let mut full = [252, 252, 0, 0, 0, 0];
        assert_eq!(add_evs(&mut full, [0, 0, 4, 4, 0, 0], 252), [0, 0, 4, 2, 0, 0]);
    }
}
