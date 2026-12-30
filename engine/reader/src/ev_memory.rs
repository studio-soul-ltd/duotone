//! The EV memory: the most EVs a Pokémon ever had in each stat, kept in its own record
//! (docs/SAVE_BLOCK.md "The EV memory"), so a player may lower a stat and raise it again.
//!
//! **Where:** the game's contest stats Cool to Tough (block A +0x16..+0x1A, record 0x1E–0x22),
//! which nothing in Black 2 uses. 40 bits, the lowest first: six numbers of 6 bits in steps of 4
//! EVs (the game's order: HP, Attack, Defense, Speed, Sp. Atk, Sp. Def), then the 4-bit [`MARK`].
//! Without the mark the bytes are something else (0, or a gift Pokémon's contest stats) and
//! nothing is remembered.
//!
//! **Only lowering a stat writes here** (src/code/include/mon_evs.h, the same layout): what a stat
//! reached is the larger of the number here and the EVs it has now ([`reached`]).

/// How many bytes the memory takes.
pub const BYTES: usize = 5;
/// EVs are remembered in steps of this many: the stat formula counts them in fours. Rounded up, so
/// a stat lowered from 1 EV gets it back (up to 3 more than it had).
pub const STEP: u8 = 4;
/// The top four bits when the bytes are ours.
const MARK: u64 = 0x9;
const MARK_SHIFT: u32 = 36;
const STAT_BITS: u32 = 6;
const STAT_MASK: u64 = (1 << STAT_BITS) - 1;

/// The EVs remembered per stat (0 = none).
pub fn unpack(bytes: [u8; BYTES]) -> [u8; 6] {
    // Rust note: `rev` + `fold` reads the bytes as one number, the last byte on top.
    let word = bytes.iter().rev().fold(0u64, |w, &b| w << 8 | u64::from(b));
    if word >> MARK_SHIFT != MARK {
        return [0; 6];
    }
    // Rust note: `from_fn` makes the array by calling the closure with each place's number.
    std::array::from_fn(|stat| (word >> (STAT_BITS * stat as u32) & STAT_MASK) as u8 * STEP)
}

/// The bytes that remember these EVs (each rounded up to a [`STEP`]; 252 at most).
pub fn pack(evs: [u8; 6]) -> [u8; BYTES] {
    let step = |ev: u8| u64::from(ev.div_ceil(STEP)).min(STAT_MASK); // (an old save's 255 is 252)
    let steps = evs.iter().rev().fold(0u64, |w, &ev| w << STAT_BITS | step(ev));
    let word = MARK << MARK_SHIFT | steps;
    std::array::from_fn(|k| (word >> (8 * k)) as u8)
}

/// The most each stat ever had: what is remembered, or what it has now when that is more.
pub fn reached(remembered: [u8; 6], now: [u8; 6]) -> [u8; 6] {
    std::array::from_fn(|stat| remembered[stat].max(now[stat]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_numbers_go_in_and_come_out() {
        let evs = [252, 0, 4, 128, 60, 248];
        assert_eq!(unpack(pack(evs)), evs);
        assert_eq!(unpack(pack([252; 6])), [252; 6]);
        assert_eq!(unpack(pack([0; 6])), [0; 6]);
    }

    /// The bytes themselves: tests/test_mon_evs_code.py holds the game's code to the same ones.
    #[test]
    fn the_layout_is_fixed() {
        assert_eq!(pack([252, 0, 4, 128, 57, 248]), [0x3F, 0x10, 0x80, 0x8F, 0x9F]);
        assert_eq!(pack([0; 6]), [0, 0, 0, 0, 0x90]);
    }

    #[test]
    fn a_number_between_steps_rounds_up() {
        assert_eq!(unpack(pack([30, 3, 255, 1, 4, 7])), [32, 4, 252, 4, 4, 8]);
    }

    #[test]
    fn bytes_that_are_not_ours_remember_nothing() {
        assert_eq!(unpack([0; BYTES]), [0; 6]);
        assert_eq!(unpack([255; BYTES]), [0; 6], "a gift Pokémon's full contest stats");
        assert_eq!(unpack([0x12, 0x34, 0x56, 0x78, 0]), [0; 6], "the EXP bank from before Engine 12");
    }

    #[test]
    fn reached_is_the_larger() {
        assert_eq!(reached([252, 0, 28, 0, 0, 0], [0, 40, 30, 0, 0, 0]), [252, 40, 30, 0, 0, 0]);
    }
}
