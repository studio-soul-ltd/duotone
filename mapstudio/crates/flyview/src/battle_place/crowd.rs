//! What everyone round a battle does, by the clock: the watchers and the far-away Pokémon
//! (docs/BATTLE_PLACES.md "The watchers"). Each acts now and then, at moments of its own: never on
//! a loop, never together.

use super::dice::Dice;
use super::idle::Idle;
use crate::gl::ObjectParams;
use crate::puppet::TICKS_PER_SECOND;

/// Game frames between two pictures of a battle animation that are kept.
pub(super) const STEP: u32 = 4;
/// Steps a second of one walking, of one in the water.
const WALK: f32 = 4.5;
const SWIM: f32 = 1.5;
/// The share of a wing beat the wings are up.
const WINGS_UP: f32 = 0.55;

/// When somebody acts: turns that last `lasts` seconds, with a rest between two that is never the
/// same.
#[derive(Clone)]
pub(super) struct Turns {
    dice: Dice,
    lasts: f32,
    /// Seconds, least and most: before the first turn, between two.
    first: [f32; 2],
    rest: [f32; 2],
    /// When the turn begins (or began); `None` before the first look at the clock.
    begins: Option<f32>,
    /// Turns that are over.
    number: u32,
}

impl Turns {
    /// `start`: the dice's. Two with the same one act together.
    pub(super) fn new(start: u64, lasts: f32, first: [f32; 2], rest: [f32; 2]) -> Turns {
        Turns { dice: Dice::new(start), lasts, first, rest, begins: None, number: 0 }
    }

    fn wait(&mut self, [least, most]: [f32; 2]) -> f32 {
        least + (most - least) * self.dice.roll() as f32
    }

    /// The turn it is at `seconds` (or that comes next), and how far into it: `None` in a rest. To
    /// be asked in the clock's order; a clock that was set back starts a new rest.
    fn at(&mut self, seconds: f32) -> (u32, Option<f32>) {
        let longest = self.first[1].max(self.rest[1]);
        let begins = match self.begins {
            None => seconds + self.wait(self.first),
            Some(b) if seconds >= b + self.lasts => {
                self.number += 1;
                seconds + self.wait(self.rest)
            }
            Some(b) if seconds + longest < b => seconds + self.wait(self.rest),
            Some(b) => b,
        };
        self.begins = Some(begins);
        (self.number, (seconds >= begins).then_some(seconds - begins))
    }
}

/// A far-away Pokémon's pictures, in this order on its card: standing and stepping, seen from the
/// front, then to the left, then to the right.
const FRONT: usize = 0;
const LEFT: usize = 2;
const RIGHT: usize = 4;

/// The way there; every other turn goes back.
#[derive(Clone, Copy)]
pub(super) struct Way {
    pub(super) from: [f32; 3],
    pub(super) to: [f32; 3],
}

impl Way {
    fn along(&self, share: f32) -> [f32; 3] {
        [0, 1, 2].map(|k| self.from[k] + (self.to[k] - self.from[k]) * share)
    }

    /// Which way one looks who goes there (or `back`).
    fn looks(&self, back: bool) -> usize {
        if (self.to[0] > self.from[0]) != back {
            RIGHT
        } else {
            LEFT
        }
    }
}

/// What somebody does in a turn, and in the rests.
#[derive(Clone)]
pub(super) enum Act {
    /// Goes through its battle animation, once or more: the picture at each [`STEP`]. In the rests
    /// it stands about.
    Performs(Vec<usize>, Idle),
    /// Looks one way, looks the other, or hops from one foot to the other.
    Sits,
    /// Goes to the other end of its way, and stays there.
    Walks(Way),
    /// The same in the water.
    Swims(Way),
    /// Crosses the sky; not to be seen in the rests.
    Flies(Flight),
}

/// One flying Pokémon's place in its flock, and its own way of flying.
#[derive(Clone)]
pub(super) struct Flight {
    pub(super) way: Way,
    /// Battle units behind the leader and above it.
    pub(super) behind: f32,
    pub(super) above: f32,
    /// The way goes on so far after its end, for those behind to leave the picture as well.
    pub(super) tail: f32,
    /// Battle units a pixel: it rises and sinks by a few.
    pub(super) pixel: f32,
    /// Wing beats a second, and where in them it starts.
    pub(super) beat: f32,
    pub(super) phase: f32,
}

impl Flight {
    fn at(&self, share: f32, back: bool, seconds: f32) -> (usize, [f32; 3]) {
        let length = (self.way.to[0] - self.way.from[0]).abs();
        let gone = (share * (length + self.tail) - self.behind) / length;
        let mut p = self.way.along(if back { 1.0 - gone } else { gone });
        let glides = (seconds * 0.9 + self.phase).sin() > 0.72;
        let flap = (seconds * self.beat + self.phase).fract();
        let push = if glides { 0.0 } else { 3.0 * (flap * std::f32::consts::TAU).sin() };
        p[1] += self.above + self.pixel * (6.0 * (seconds * 1.3 + self.phase).sin() + push);
        (self.way.looks(back) + usize::from(glides || flap < WINGS_UP), p)
    }
}

/// Somebody with a card of their own.
#[derive(Clone)]
pub(super) struct Actor {
    /// The card's model among the place's.
    pub(super) model: usize,
    pub(super) params: ObjectParams,
    pub(super) origin: [f32; 3],
    /// Where each picture lies on the card's texture.
    pub(super) pictures: Vec<[f32; 2]>,
    pub(super) turns: Turns,
    pub(super) act: Act,
}

/// How a model of the place is drawn now.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// Its number in [`super::BattlePlace::models`].
    pub model: usize,
    /// What it is drawn with.
    pub params: ObjectParams,
    /// Where it stands; `None`: it isn't there now.
    pub origin: Option<[f32; 3]>,
}

impl Actor {
    fn pose(&mut self, seconds: f32) -> Pose {
        let (turn, into) = self.turns.at(seconds);
        let back = turn % 2 == 1;
        let share = into.map(|into| into / self.turns.lasts);
        let foot = |speed: f32| (seconds * speed) as usize % 2;
        let goes = |way: &Way, moving: usize, resting: usize| match share {
            Some(share) => (way.looks(back) + moving, way.along(if back { 1.0 - share } else { share })),
            None => (resting, way.along(if back { 1.0 } else { 0.0 })),
        };
        let (picture, origin) = match &self.act {
            Act::Performs(steps, idle) => {
                let step = |into: f32| (into * TICKS_PER_SECOND) as usize / STEP as usize;
                let picture = into.map_or_else(|| idle.at(seconds), |into| steps[step(into) % steps.len()]);
                (picture, Some(self.origin))
            }
            Act::Sits => {
                let picture = match (into, turn % 3) {
                    (None, _) => FRONT,
                    (_, 0) => LEFT,
                    (_, 1) => FRONT + foot(WALK),
                    _ => RIGHT,
                };
                (picture, Some(self.origin))
            }
            Act::Walks(way) => {
                let (picture, at) = goes(way, foot(WALK), FRONT);
                (picture, Some(at))
            }
            Act::Swims(way) => {
                let (picture, at) = goes(way, foot(SWIM), way.looks(back) + foot(SWIM));
                (picture, Some(at))
            }
            Act::Flies(flight) => match share {
                Some(share) => {
                    let (picture, at) = flight.at(share, back, seconds);
                    (picture, Some(at))
                }
                None => (LEFT, None),
            },
        };
        let [u, v] = self.pictures[picture];
        Pose { model: self.model, params: ObjectParams { color: [u, v, 0.0, 0.0], ..self.params }, origin }
    }
}

/// Everyone round a battle place who moves.
#[derive(Clone, Default)]
pub struct Crowd(pub(super) Vec<Actor>);

impl Crowd {
    /// Everyone's pose `seconds` in. To be asked in the clock's order.
    pub fn at(&mut self, seconds: f32) -> impl Iterator<Item = Pose> + '_ {
        self.0.iter_mut().map(move |a| a.pose(seconds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAY: Way = Way { from: [-10.0, 1.0, -5.0], to: [10.0, 3.0, -5.0] };

    fn actor(start: u64, act: Act) -> Actor {
        let pictures = (0..40).map(|n| [n as f32, 0.0]).collect();
        let turns = Turns::new(start, 2.0, [2.0, 25.0], [10.0, 35.0]);
        Actor { model: 0, params: ObjectParams::default(), origin: [0.0; 3], pictures, turns, act }
    }

    /// Every pose of the first ten minutes, 60 a second: (seconds, picture, where).
    fn watch(mut a: Actor) -> Vec<(f32, usize, Option<[f32; 3]>)> {
        let pose = |frame: u32| {
            let seconds = frame as f32 / 60.0;
            let p = a.pose(seconds);
            (seconds, p.params.color[0] as usize, p.origin)
        };
        (0..36_000).map(pose).collect()
    }

    fn performer(start: u64) -> (Vec<f32>, f32) {
        // (its pictures come after those it stands about with)
        let poses = watch(actor(start, Act::Performs((25..40).collect(), Idle::new(start, 80))));
        let begins = poses.windows(2).filter(|p| p[0].1 < 25 && p[1].1 >= 25).map(|p| p[1].0).collect();
        let moving = poses.iter().filter(|p| p.1 >= 25).count();
        (begins, moving as f32 / poses.len() as f32)
    }

    #[test]
    fn somebody_acts_now_and_then_and_never_on_a_beat() {
        let (begins, share) = performer(1);
        assert!((10..60).contains(&begins.len()) && share < 0.25, "{} times, {share}", begins.len());
        let rests: Vec<f32> = begins.windows(2).map(|b| b[1] - b[0]).collect();
        let shortest = rests.iter().copied().fold(f32::MAX, f32::min);
        let longest = rests.iter().copied().fold(0.0, f32::max);
        assert!(longest - shortest > 10.0, "always about the same rest: {shortest} to {longest}");
        assert_ne!(begins[..5], performer(2).0[..5], "two act together");
    }

    #[test]
    fn the_clock_may_be_set_back() {
        let mut turns = Turns::new(3, 2.0, [2.0, 25.0], [10.0, 35.0]);
        turns.at(5_000.0);
        assert_eq!(turns.at(0.0), (0, None));
        assert!(turns.begins.unwrap() <= 35.0);
    }

    /// No jumps, it faces where it goes, and it gets to both ends.
    #[test]
    fn a_walker_goes_there_and_back() {
        let poses = watch(actor(4, Act::Walks(WAY)));
        for pair in poses.windows(2) {
            let step = pair[1].2.unwrap()[0] - pair[0].2.unwrap()[0];
            assert!(step.abs() < 0.2, "a jump of {step} at {}", pair[1].0);
            // (the last step ends in a rest: it looks to the front again)
            if step.abs() > 0.1 && pair[1].1 != FRONT {
                assert_eq!(pair[1].1 >= RIGHT, step > 0.0, "walks backwards at {}", pair[1].0);
            }
        }
        for end in [WAY.from, WAY.to] {
            assert!(poses.iter().any(|p| p.2 == Some(end)));
        }
    }

    #[test]
    fn a_flock_leaves_the_picture_before_it_rests() {
        let flight =
            |behind| Flight { way: WAY, behind, above: 0.0, tail: 6.0, pixel: 0.05, beat: 3.0, phase: 0.0 };
        for behind in [0.0, 5.0] {
            let poses = watch(actor(5, Act::Flies(flight(behind))));
            let there: Vec<_> = poses.windows(2).filter(|p| p[0].2.is_some() != p[1].2.is_some()).collect();
            assert!(there.len() > 10, "it flew {} times", there.len() / 2);
            for change in there {
                let x = change[0].2.or(change[1].2).unwrap()[0];
                assert!(x.abs() > 9.7, "it came or went in sight, at {x}");
            }
        }
    }
}
