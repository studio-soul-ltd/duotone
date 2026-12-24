//! The draw's dice. Every part of a Rift (its rooms, its boss, its finds …) has dice of its own,
//! named by a word, so a change to one part never changes another: add a find to the list and
//! today's rooms stay where they were.
//!
//! Whole numbers only: the same day gives the same Rift on a phone and on a PC, whatever the Rust
//! version. (The generator is SplitMix64, as the island's `engine/pocket/src/rng.rs`.)

/// Dice for one part of one day's Rift.
#[derive(Debug, Clone)]
pub(crate) struct Dice(u64);

impl Dice {
    /// The dice of `part` ("rooms", "boss") on `day`.
    pub(crate) fn new(day: u32, part: &str) -> Dice {
        let mut dice = Dice(u64::from(day));
        for byte in part.bytes() {
            // Each letter stirs the state, so two words give unrelated dice.
            dice.0 = dice.next() ^ u64::from(byte);
        }
        dice
    }

    fn next(&mut self) -> u64 {
        // Rust note: `wrapping_add` / `wrapping_mul` let the number roll over past the largest
        // u64 instead of stopping the program: that rolling over is how the generator mixes.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from 0 to `n - 1` (`n` at least 1).
    pub(crate) fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// A number from `range[0]` to `range[1]`, both included.
    pub(crate) fn within(&mut self, range: [u8; 2]) -> u8 {
        let [low, high] = range;
        low + self.below(usize::from(high - low) + 1) as u8
    }

    /// `items` in a random order.
    pub(crate) fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }

    /// The place in `items` of one of them, the heavier ones more often; `None` when nothing has any
    /// weight.
    // Rust note: `impl Fn(&T) -> u32` takes any function from an item to its weight.
    pub(crate) fn weighted<T>(&mut self, items: &[T], weight: impl Fn(&T) -> u32) -> Option<usize> {
        let total: u32 = items.iter().map(&weight).sum();
        if total == 0 {
            return None;
        }
        let mut at = self.below(total as usize) as u32;
        items.iter().position(|item| {
            let w = weight(item);
            let here = at < w;
            at = at.saturating_sub(w);
            here
        })
    }
}

/// The entries of an append-only list in the day's order: each id has a score of its own that day and
/// the lowest comes first. So two players who can reach different places still get the same one
/// when both can reach it, and an entry added or taken away moves none of the others.
pub(crate) fn ranked<T>(day: u32, part: &str, mut items: Vec<T>, id: impl Fn(&T) -> u8) -> Vec<T> {
    let part = Dice::new(day, part);
    items.sort_by_cached_key(|item| {
        let mut dice = part.clone();
        dice.0 ^= u64::from(id(item)) << 32;
        // (the id last: two equal scores must still come out in one order)
        (dice.next(), id(item))
    });
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_has_its_own_dice() {
        assert_eq!(Dice::new(5, "rooms").next(), Dice::new(5, "rooms").next());
        assert_ne!(Dice::new(5, "rooms").next(), Dice::new(5, "boss").next());
        assert_ne!(Dice::new(5, "rooms").next(), Dice::new(6, "rooms").next());
    }

    #[test]
    fn weights_are_kept() {
        let mut counts = [0; 3];
        for day in 0..10_000 {
            let picked = Dice::new(day, "test").weighted(&[1, 0, 3], |&w| w).unwrap();
            counts[picked] += 1;
        }
        assert_eq!(counts[1], 0);
        assert!((2_300..2_700).contains(&counts[0]), "{counts:?}");
        assert!(Dice::new(1, "test").weighted(&[1, 2], |_| 0).is_none());
    }

    #[test]
    fn an_entry_taken_away_moves_no_other() {
        for day in 0..500 {
            let all = ranked(day, "test", (1..=20).collect(), |&id| id);
            let less = ranked(day, "test", (1..=20).filter(|id| *id != 7).collect(), |&id| id);
            assert_eq!(all.into_iter().filter(|id| *id != 7).collect::<Vec<_>>(), less);
        }
    }
}
