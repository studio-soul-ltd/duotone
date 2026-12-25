//! Changing a Pokémon's EVs by hand (docs/ITEMS.md "Changing EVs"): a stat may be lowered to 0,
//! and raised again as far as it ever was. Pure rules, as [`crate::candies`]: EVs go in, how far
//! each stat may go comes out.
//!
//! - What a stat reached is in the Pokémon's record (`duo_reader::ev_memory`).
//! - What it may be raised to now is [`growth::ev_room`]'s answer (the badges' ceiling, 252 a
//!   stat, 510 in all), and never more than it reached. EVs over the ceiling are kept, as
//!   everywhere: once lowered they come back only up to it.
//!
//! The game writes the change and checks it again (src/code/include/mon_evs.h `MonEvs_Change`).

use duo_pocket::growth;

/// One press changes a stat's EVs by this many: the stat formula counts them in fours.
const STEP: u16 = 4;

/// What keeps a stat from going higher than [`Row::most`].
// Rust note: the numbers are the app's (`DUO_EV_STOP_*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Stop {
    /// It never had more: battles, machines, vitamins and candies raise that.
    Reached = 0,
    /// The player's EV ceiling: another badge raises it.
    Ceiling = 1,
    /// The six stats together have all the EVs they can (510).
    Total = 2,
}

/// One stat, and where its EVs may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub now: u16,
    /// The most it ever had.
    pub reached: u16,
    /// The most it may be set to now (never below `now`).
    pub most: u16,
    /// One press less, one press more: the next multiple of 4 (`now` itself at the end).
    pub less: u16,
    pub more: u16,
    pub stop: Stop,
}

/// The six stats' rows for a Pokémon with these EVs under the player's `ceiling`.
pub fn rows(evs: [u16; 6], reached: [u16; 6], ceiling: u16) -> [Row; 6] {
    let total: u16 = evs.iter().sum();
    std::array::from_fn(|stat| {
        let (now, reached) = (evs[stat], reached[stat].max(evs[stat]));
        let allowed = now + growth::ev_room(now, total, ceiling);
        let most = reached.min(allowed);
        let stop = if reached <= allowed {
            Stop::Reached
        } else if allowed >= ceiling {
            Stop::Ceiling
        } else {
            Stop::Total
        };
        let less = now.saturating_sub(1) / STEP * STEP;
        let more = ((now / STEP + 1) * STEP).min(most);
        Row { now, reached, most, less, more, stop }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(evs: [u16; 6], reached: [u16; 6], ceiling: u16, stat: usize) -> Row {
        rows(evs, reached, ceiling)[stat]
    }

    #[test]
    fn lowered_it_comes_back_as_far_as_it_was() {
        let r = row([0; 6], [0, 252, 0, 0, 0, 0], 252, 1);
        assert_eq!(r, Row { now: 0, reached: 252, most: 252, less: 0, more: 4, stop: Stop::Reached });
        assert_eq!(row([0; 6], [0, 252, 0, 0, 0, 0], 252, 0).most, 0, "never trained: nothing to give back");
    }

    #[test]
    fn a_press_goes_to_the_next_multiple_of_four() {
        let r = row([30, 0, 0, 0, 0, 0], [40, 0, 0, 0, 0, 0], 252, 0);
        assert_eq!((r.less, r.more), (28, 32));
        let r = row([28, 0, 0, 0, 0, 0], [30, 0, 0, 0, 0, 0], 252, 0);
        assert_eq!((r.less, r.more), (24, 30), "the last press takes what is left");
        let r = row([3, 0, 0, 0, 0, 0], [0; 6], 252, 0);
        assert_eq!((r.less, r.more, r.reached), (0, 3, 3), "not above what it has");
    }

    #[test]
    fn the_ceiling_holds_it_and_takes_nothing() {
        let r = row([0; 6], [100, 0, 0, 0, 0, 0], 32, 0);
        assert_eq!((r.most, r.stop), (32, Stop::Ceiling));
        let r = row([100, 0, 0, 0, 0, 0], [100, 0, 0, 0, 0, 0], 32, 0);
        assert_eq!((r.most, r.more, r.less), (100, 100, 96), "over the ceiling: kept");
        let r = row([96, 0, 0, 0, 0, 0], [100, 0, 0, 0, 0, 0], 32, 0);
        assert_eq!((r.most, r.more, r.stop), (96, 96, Stop::Ceiling), "but no way back up");
    }

    #[test]
    fn all_six_stay_within_510() {
        let r = row([252, 252, 0, 0, 0, 0], [252, 252, 252, 0, 0, 0], 252, 2);
        assert_eq!((r.most, r.more, r.stop), (6, 4, Stop::Total));
        let r = row([252, 252, 4, 0, 0, 0], [252, 252, 252, 0, 0, 0], 252, 2);
        assert_eq!((r.most, r.more), (6, 6));
    }

    #[test]
    fn an_old_saves_255_can_be_lowered() {
        let r = row([255, 0, 0, 0, 0, 0], [255, 0, 0, 0, 0, 0], 252, 0);
        assert_eq!((r.most, r.less, r.more), (255, 252, 255));
    }
}
