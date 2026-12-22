//! Reach: the ground the house can be walked to from (docs/POCKET_DIMENSION.md D3, F5; the fit
//! piece).
//!
//! **Reached ground** is open ground joined to the house's door ([`Land::home`]) by open
//! ground, four sides, no diagonals. A covered tile can be cleared only when one of its four
//! neighbours is reached, so the island opens outward from the meadow and the far corners are
//! earned. The forest's own gaps count once a cleared path reaches them (a gap already touching
//! the meadow counts at once).
//!
//! Reach is worked out from the land and what has been cleared ([`Reach::of`]): nothing new in
//! the file. **Machines don't block it** (the land counts, not what stands on it), so building
//! never walls anything in. Reach only grows (a cleared tile never comes back), so a clearing job
//! given once never loses its reach.
//!
//! It is worked out each time it is asked for ([`crate::Island::can_clear`], the clearing task:
//! [`crate::Pocket::clearing_task`]), never kept: a fill over the land's bits takes microseconds,
//! and a land changed while the app runs (Map Studio's paint panel, D2) is then right by
//! construction. If a profile ever shows it costs something, keep one then.

use crate::land::{Cleared, Land, Tile};

/// Which of a land's tiles are reached (one bit a tile, row by row).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reach {
    /// The land's size (tiles across, down).
    size: (u16, u16),
    bits: Vec<u64>,
}

impl Reach {
    /// Reach on `land` with `cleared`: a flood fill from the house's door over open tiles. The
    /// door itself always counts (the house stands there), so a land whose door a test covers
    /// still opens from it.
    pub fn of(land: &Land, cleared: &Cleared) -> Reach {
        let (w, h) = land.size();
        let words = (usize::from(w) * usize::from(h)).div_ceil(64);
        let mut reach = Reach { size: (w, h), bits: vec![0; words] };
        reach.spread(land, cleared, land.home());
        reach
    }

    /// `tile` is reached ground (off the land: never).
    pub fn has(&self, tile: Tile) -> bool {
        self.index(tile).is_some_and(|i| self.bits[i / 64] & (1 << (i % 64)) != 0)
    }

    /// One of `tile`'s four neighbours is reached ground: a covered `tile` can be cleared.
    pub fn touches(&self, tile: Tile) -> bool {
        neighbours(tile).any(|t| self.has(t))
    }

    /// How many tiles are reached.
    pub fn count(&self) -> usize {
        self.bits.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// Mark `from` and every open tile joined to it (four sides).
    fn spread(&mut self, land: &Land, cleared: &Cleared, from: Tile) {
        let Some(i) = self.index(from) else { return };
        self.set(i);
        // Rust note: a `Vec` used as a stack: `pop` takes the last tile pushed, so the fill runs
        // depth first without recursion (no stack overflow on a land of 512 × 512).
        let mut todo = vec![from];
        while let Some(t) = todo.pop() {
            for n in neighbours(t) {
                let Some(k) = self.index(n) else { continue };
                if !self.has(n) && cleared.is_clear(land, n) {
                    self.set(k);
                    todo.push(n);
                }
            }
        }
    }

    fn set(&mut self, i: usize) {
        self.bits[i / 64] |= 1 << (i % 64);
    }

    /// The tile's bit (`None`: off the land).
    fn index(&self, (x, z): Tile) -> Option<usize> {
        (x < self.size.0 && z < self.size.1)
            .then(|| usize::from(z) * usize::from(self.size.0) + usize::from(x))
    }
}

/// A tile's four neighbours on the land's grid (those past its north or west edge left out; those
/// past its south or east edge are off the land, which [`Reach::has`] answers no for).
fn neighbours((x, z): Tile) -> impl Iterator<Item = Tile> {
    [
        x.checked_sub(1).map(|x| (x, z)),
        x.checked_add(1).map(|x| (x, z)),
        z.checked_sub(1).map(|z| (x, z)),
        z.checked_add(1).map(|z| (x, z)),
    ]
    .into_iter()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::land::{LandPlan, LandShape, Obstacle, Rect};
    use std::collections::BTreeMap;

    /// A 9 × 5 land under trees, its door at 1,2 in an open 3 × 3 start, a forest gap at 6,2.
    ///
    /// ```text
    /// z0  T T T T T T T T T
    /// z1  . . . T T T T T T
    /// z2  . H . T T T . T T
    /// z3  . . . T T T T T T
    /// z4  T T T T T T T T T
    /// ```
    fn land() -> LandPlan {
        let edits = BTreeMap::from([((6, 2), None)]);
        LandPlan::new(LandShape {
            start: vec![Rect { at: (0, 1), size: (3, 3) }],
            density: vec![(Obstacle::Tree, 1000)],
            edits,
            home: (1, 2),
            ..LandShape::open((9, 5))
        })
        .unwrap()
    }

    #[test]
    fn a_tile_next_to_the_meadow_is_reached_and_a_forest_gap_isnt() {
        let (plan, cleared) = (land(), Cleared::default());
        let land = plan.fresh_land();
        let r = Reach::of(&land, &cleared);
        assert_eq!(r.count(), 9, "the start");
        assert!(r.touches((3, 2)) && r.touches((1, 0)), "next to the meadow");
        assert!(!r.touches((4, 2)), "two trees in");
        assert!(!r.has((6, 2)) && !r.touches((7, 2)), "the gap counts only once a path reaches it");
        assert!(!r.touches((5, 0)), "no diagonals");
    }

    #[test]
    fn a_path_cleared_to_a_gap_reaches_it() {
        let plan = land();
        let land = plan.fresh_land();
        let mut cleared = Cleared::default();
        for t in [(3, 2), (4, 2), (5, 2)] {
            cleared.set(&land, t);
        }
        let r = Reach::of(&land, &cleared);
        assert!(r.has((6, 2)), "the gap joined");
        assert!(r.touches((7, 2)), "and what's past it");
        // a tile cleared away from the reach (a job from before reach) reaches nothing
        cleared.set(&land, (8, 0));
        assert!(!Reach::of(&land, &cleared).has((8, 0)));
    }
}
