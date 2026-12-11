//! Clearings: a few open patches of grass in the woods, spread round the town, where no tree
//! stands (flight scenery only). Placed from a seed, so the same file always gives the same
//! clearings.
//!
//! # In the file (`"clearings"` in a scenery)
//!
//! ```json
//! "clearings": { "count": 6, "size": [5, 8], "from": 8, "to": 30, "seed": 3 }
//! ```
//!
//! - `count` (1 … 32): how many; one in each slice of the circle round the town (the slices
//!   turned by the seed), so they spread all round it.
//! - `size` (tiles, default `[5, 8]`): the smallest and largest clearing's radius. A clearing is
//!   an oval (its short side 65 … 100 % of its long one), turned any way, its edge a little
//!   ragged.
//! - `from` / `to` (tiles, default 8 / 30): how far its middle is from the town's footprint
//!   ([`crate::town::Town`]), at least its own radius more, so it never reaches the town's
//!   blocks.
//! - `seed`: another number, other clearings.
//!
//! A clearing's middle must lie on one of the forest blocks; where a try lands elsewhere a few
//! more are made, and a slice that finds no place has no clearing.

use crate::seeded::Rand;
use crate::town::Town;
use crate::woods::Square;
use serde::Deserialize;

/// At most this many clearings.
pub const MAX_CLEARINGS: usize = 32;
/// Tries a clearing gets to land on a forest block.
const TRIES: u32 = 8;

/// Open patches in the woods.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Clearings {
    /// How many.
    pub count: usize,
    /// The smallest and largest radius (tiles).
    #[serde(default = "default_size")]
    pub size: [f32; 2],
    /// The nearest a middle comes to the town (tiles, past its own radius).
    #[serde(default = "default_from")]
    pub from: f32,
    /// The furthest (tiles).
    #[serde(default = "default_to")]
    pub to: f32,
    /// Another number, other clearings.
    #[serde(default)]
    pub seed: u32,
}

fn default_size() -> [f32; 2] {
    [5.0, 8.0]
}
fn default_from() -> f32 {
    8.0
}
fn default_to() -> f32 {
    30.0
}

/// One clearing as placed: an oval (tiles).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clearing {
    /// Its middle (tiles x, z).
    pub at: [f32; 2],
    /// Its long and short radius (tiles).
    pub radius: [f32; 2],
    /// Turned (radians).
    pub turn: f32,
    /// Its own number, for the ragged edge.
    seed: u32,
}

impl Clearings {
    /// What's wrong with it without the ROM, as sentences (empty = fine).
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.count == 0 || self.count > MAX_CLEARINGS {
            out.push(format!("scenery: the clearings' count must be 1 .. {MAX_CLEARINGS}"));
        }
        let [lo, hi] = self.size;
        if !(lo >= 1.0 && lo <= hi && hi <= 16.0) {
            out.push(
                "scenery: the clearings' size must be two numbers, 1 .. 16 tiles, the smaller first".into(),
            );
        }
        if !(self.from >= 0.0 && self.from < self.to && self.to <= 200.0) {
            out.push("scenery: the clearings need 0 ≤ from < to ≤ 200 tiles".into());
        }
        out
    }

    /// The clearings round `town` on `squares` (the forest blocks): the same file and squares
    /// always give the same clearings.
    pub fn place(&self, town: &Town, squares: &[Square]) -> Vec<Clearing> {
        let n = crate::model::BLOCK_TILES as f32;
        let on_forest = |x: f32, z: f32| {
            squares.iter().any(|s| x >= s.at[0] && x < s.at[0] + n && z >= s.at[1] && z < s.at[1] + n)
        };
        let Some(middle) = town.middle().or_else(|| squares_middle(squares)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for k in 0..self.count {
            for attempt in 0..TRIES {
                let r = Rand::new(self.seed, &[k as u32, attempt]);
                // its slice of the circle, somewhere inside it
                let angle = std::f32::consts::TAU * (k as f32 + 0.15 + 0.7 * r.unit(0)) / self.count as f32;
                let [lo, hi] = self.size;
                let radius = lo + (hi - lo) * r.unit(1);
                let want = radius + self.from + (self.to - self.from) * r.unit(2);
                // out from the town's middle until it is that far from the footprint
                let (dx, dz) = (angle.cos(), angle.sin());
                let at = (0..800).map(|s| s as f32 * 0.5).find_map(|step| {
                    let (x, z) = (middle[0] + dx * step, middle[1] + dz * step);
                    (town.distance(x, z) >= want).then_some([x, z])
                });
                if let Some(at) = at.filter(|p| on_forest(p[0], p[1])) {
                    let short = radius * (0.65 + 0.35 * r.unit(3));
                    let turn = std::f32::consts::PI * r.unit(4);
                    out.push(Clearing { at, radius: [radius, short], turn, seed: self.seed ^ k as u32 });
                    break;
                }
            }
        }
        out
    }
}

impl Clearing {
    /// Whether a tree standing at (x, z) (tiles) is in the clearing: its middle inside the oval
    /// grown by a tile (a tree's crown is about a tile round), the edge ragged by up to a tile.
    pub fn covers(&self, x: f32, z: f32) -> bool {
        let (dx, dz) = (x - self.at[0], z - self.at[1]);
        let (s, c) = self.turn.sin_cos();
        let (u, v) = (c * dx + s * dz, -s * dx + c * dz);
        let ragged = Rand::new(self.seed, &[x.to_bits(), z.to_bits()]).unit(0) - 0.5;
        let (a, b) = (self.radius[0] + 1.0 + ragged, self.radius[1] + 1.0 + ragged);
        (u / a).powi(2) + (v / b).powi(2) < 1.0
    }
}

/// The middle of the forest blocks' squares (tiles), `None` without any.
fn squares_middle(squares: &[Square]) -> Option<[f32; 2]> {
    if squares.is_empty() {
        return None;
    }
    let half = crate::model::BLOCK_TILES as f32 / 2.0;
    let (sx, sz) = squares.iter().fold((0.0, 0.0), |(x, z), s| (x + s.at[0] + half, z + s.at[1] + half));
    Some([sx / squares.len() as f32, sz / squares.len() as f32])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A town of one block (32 … 64, 704 … 736) with a ring of forest blocks round it.
    fn ring() -> (Town, Vec<Square>) {
        let town = Town { boxes: vec![[32.0, 704.0, 64.0, 736.0]], squares: vec![(32, 704)] };
        let mut squares = Vec::new();
        for i in -1..=3 {
            for j in 21..=25 {
                if (i, j) != (1, 22) {
                    squares.push(Square { at: [i as f32 * 32.0, j as f32 * 32.0], y: 0.0 });
                }
            }
        }
        (town, squares)
    }

    #[test]
    fn clearings_spread_round_the_town_on_the_forest() {
        let (town, squares) = ring();
        let c: Clearings =
            serde_json::from_str(r#"{ "count": 6, "size": [5, 8], "from": 8, "to": 30, "seed": 3 }"#)
                .unwrap();
        assert!(c.problems().is_empty());
        let placed = c.place(&town, &squares);
        assert_eq!(placed, c.place(&town, &squares), "repeatable");
        assert_eq!(placed.len(), 6);
        for p in &placed {
            let d = town.distance(p.at[0], p.at[1]);
            assert!(d >= p.radius[0] + 8.0 - 0.5 && d <= p.radius[0] + 30.0 + 0.5, "{p:?}: {d}");
            assert!(p.radius[0] >= 5.0 && p.radius[0] <= 8.0 && p.radius[1] <= p.radius[0]);
            assert!(p.covers(p.at[0], p.at[1]) && !p.covers(p.at[0] + 10.0, p.at[1] + 10.0));
        }
        // all round: every side of the town has one
        let mid = town.middle().unwrap();
        for (sx, sz) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
            assert!(
                placed.iter().any(|p| (p.at[0] - mid[0]) * sx + (p.at[1] - mid[1]) * sz > 0.0),
                "a clearing toward ({sx}, {sz})"
            );
        }
        // no forest: no clearings
        assert!(c.place(&town, &[]).is_empty());
    }

    #[test]
    fn mistakes_are_refused() {
        let c: Clearings =
            serde_json::from_str(r#"{ "count": 0, "size": [9, 5], "from": 10, "to": 5 }"#).unwrap();
        assert_eq!(c.problems().len(), 3, "{:?}", c.problems());
        assert!(serde_json::from_str::<Clearings>(r#"{ "count": 2, "sise": [1, 2] }"#).is_err());
    }
}
