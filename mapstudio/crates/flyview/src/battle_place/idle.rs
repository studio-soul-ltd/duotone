//! How a watcher stands about: it breathes and sways. The game's battle pictures have no such
//! movement, so it is made from the picture at rest, in whole pixels: a breath out takes rows out
//! of the body, and what is above comes down; swaying bends the body to the side, the more the
//! higher up.

use super::cel::Cel;
use super::dice::Dice;

/// Where the body gives way, as shares of its height from the top, in the order it does: the waist
/// first, then the knees, the chest and what is between.
const GIVES_WAY: [f32; 5] = [0.6, 0.76, 0.5, 0.68, 0.55];
/// A breath is a pixel deep for so many pixels of height, but never less than `SHALLOWEST`.
const PER_DEPTH: usize = 18;
const SHALLOWEST: usize = 2;
/// Pixels the head goes to each side.
pub(super) const SWAY: i32 = 2;
/// The body bends above here (a share of its height from the top): the feet stay.
const BENDS_ABOVE: f32 = 0.85;
/// Seconds a breath takes, least and most.
const BREATH: [f32; 2] = [1.9, 3.0];

/// One watcher's way of standing about.
#[derive(Clone)]
pub(super) struct Idle {
    breath: f32,
    phase: f32,
    /// Pixels a breath is deep.
    depth: usize,
}

impl Idle {
    /// Of a body `height` pixels high; `start`: its dice's.
    pub(super) fn new(start: u64, height: usize) -> Idle {
        let mut dice = Dice::new(start);
        let breath = BREATH[0] + (BREATH[1] - BREATH[0]) * dice.roll() as f32;
        let depth = (height / PER_DEPTH).clamp(SHALLOWEST, GIVES_WAY.len());
        Idle { breath, phase: 100.0 * dice.roll() as f32, depth }
    }

    /// Its pictures, made from the one at `rest` (it is number [`SWAY`]), whose body fills the
    /// rows `body` (first, end) and which has [`SWAY`] free columns on each side.
    pub(super) fn pictures(&self, rest: &Cel, body: [usize; 2]) -> Vec<Cel> {
        let leans = |sink| (-SWAY..=SWAY).map(move |lean| posed(rest, body, sink, lean));
        (0..=self.depth).flat_map(leans).collect()
    }

    /// Which of [`Idle::pictures`] shows.
    pub(super) fn at(&self, seconds: f32) -> usize {
        let t = seconds + self.phase;
        let out = 0.5 - 0.5 * (t / self.breath * std::f32::consts::TAU).cos();
        let sink = (out * self.depth as f32).round() as usize;
        // (two waves that never line up the same way twice)
        let weight = (t * 0.95).sin() + (t * 0.58 + 1.0).sin();
        let lean = (weight * 1.4).round().clamp(-SWAY as f32, SWAY as f32) as i32;
        sink * (2 * SWAY as usize + 1) + (lean + SWAY) as usize
    }
}

/// `rest` with its body `sink` rows lower and its head `lean` pixels to the right.
fn posed(rest: &Cel, [top, feet]: [usize; 2], sink: usize, lean: i32) -> Cel {
    let row = |share: f32| top + ((feet - top) as f32 * share) as usize;
    let gives_way = &GIVES_WAY.map(row)[..sink];
    let bends = row(BENDS_ABOVE);
    let mut cel = Cel::new(rest.width, rest.height);
    for (i, p) in rest.rgba.iter().enumerate().filter(|(_, p)| p[3] != 0) {
        let (x, y) = (i % rest.width, i / rest.width);
        if gives_way.contains(&y) {
            continue;
        }
        let down = gives_way.iter().filter(|r| y < **r).count();
        // (full at the head, down to nothing at the knees; an umbrella is above the head)
        let high = bends.saturating_sub(y) as f32 / (bends - top) as f32;
        let aside = (lean as f32 * (high * 1.3).min(1.0)).round() as i32;
        cel.put([x as i32 + aside, (y + down) as i32], [p[0], p[1], p[2]]);
    }
    cel
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body 80 rows high, two columns wide, under a see-through row.
    fn body() -> Cel {
        let mut cel = Cel::new(8, 82);
        cel.line([3, 1], [3, 80], [200, 0, 0]);
        cel.line([4, 1], [4, 80], [200, 0, 0]);
        cel
    }

    #[test]
    fn the_feet_stay_and_the_head_moves() {
        let idle = Idle::new(1, 80);
        let pictures = idle.pictures(&body(), [1, 81]);
        assert!(pictures[SWAY as usize] == body(), "the one at rest");
        assert_eq!(pictures.len(), 25);
        for (n, picture) in pictures.iter().enumerate() {
            let [left, top, right, feet] = picture.bounds().unwrap();
            assert_eq!((top, feet), (1 + n / 5, 81), "picture {n}");
            assert!(picture.drawn(3, 80) && picture.drawn(4, 80), "picture {n}: its feet moved");
            assert_eq!((left, right), [(1, 5), (2, 5), (3, 5), (3, 6), (3, 7)][n % 5], "picture {n}");
            assert!((top..feet).all(|y| (0..8).any(|x| picture.drawn(x, y as i32))), "a gap in {n}");
        }
    }

    #[test]
    fn it_never_stands_still_for_long_and_no_two_breathe_together() {
        let watch = |start| {
            let idle = Idle::new(start, 80);
            (0..7_200).map(|frame| idle.at(frame as f32 / 60.0)).collect::<Vec<_>>()
        };
        let one = watch(1);
        assert!((0..25).all(|picture| one.contains(&picture)), "it doesn't use all its pictures");
        let longest = one.chunk_by(|a, b| a == b).map(<[usize]>::len).max().unwrap();
        assert!(longest < 60, "still for {longest} frames");
        assert_ne!(one, watch(2));
    }
}
