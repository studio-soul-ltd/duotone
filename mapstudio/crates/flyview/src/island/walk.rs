//! A carrier walking its route (docs/POCKET_DIMENSION.md "Plan: piece 4c-2"; grill G2), as the
//! view shows it.
//!
//! The rules run the routes (`duo-pocket`'s `factory`): which leg a carrier is on, how far along,
//! whether it waits. The app tells the view about once a second ([`super::Island::set_walks`],
//! the C API's `duo_island_walks`: no new layout needed, review B1); between two of those the
//! view walks each carrier on by its own clock, **to the end of its leg and no further**: the
//! next word from the rules says whether it turns back, puts down, or waits there.

use serde::{Deserialize, Serialize};

/// Where a carrier is on its route: waiting at the start, going, coming back, or waiting at the
/// end (its end had no room): `duo-pocket`'s `factory::Stage`, by name in the walks' JSON
/// ("at_start", "going", "returning", "at_end").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Leg {
    #[default]
    AtStart,
    Going,
    Returning,
    AtEnd,
}

/// One carrier's walk.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walk {
    /// The route's ends (tiles, world).
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// Where it was when the rules last said: its leg, how far along it (0–1), seconds a leg takes.
    pub leg: Leg,
    pub along: f32,
    pub seconds: f32,
}

impl Walk {
    /// Where it is `since` seconds after the rules last said (tiles, world): on along its leg,
    /// stopping at the leg's end.
    pub fn at(&self, since: f32) -> (f32, f32) {
        let on = (self.along + since.max(0.0) / self.seconds.max(0.001)).min(1.0);
        let k = match self.leg {
            Leg::AtStart => 0.0,
            Leg::AtEnd => 1.0,
            Leg::Going => on,
            Leg::Returning => 1.0 - on,
        };
        (self.from.0 + (self.to.0 - self.from.0) * k, self.from.1 + (self.to.1 - self.from.1) * k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk(leg: Leg, along: f32) -> Walk {
        Walk { from: (0.0, 0.0), to: (10.0, 0.0), leg, along, seconds: 10.0 }
    }

    #[test]
    fn it_walks_its_leg_and_stops_at_the_end_of_it() {
        let w = walk(Leg::Going, 0.0);
        assert_eq!(w.at(0.0), (0.0, 0.0));
        assert_eq!(w.at(5.0), (5.0, 0.0));
        assert_eq!(w.at(10.0), (10.0, 0.0), "there");
        assert_eq!(w.at(15.0), (10.0, 0.0), "and there it stays till the rules say more");
        let back = walk(Leg::Returning, 0.0);
        assert_eq!(back.at(5.0), (5.0, 0.0), "on its way back");
        assert_eq!(back.at(30.0), (0.0, 0.0), "home");
    }

    #[test]
    fn it_starts_where_the_rules_saw_it_and_waits_at_either_end() {
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4;
        assert!(near(walk(Leg::Going, 0.3).at(0.0), (3.0, 0.0)));
        assert!(near(walk(Leg::Returning, 0.3).at(0.0), (7.0, 0.0)), "coming back, a third of the way");
        assert_eq!(walk(Leg::AtStart, 0.0).at(100.0), (0.0, 0.0), "waiting at the start");
        assert_eq!(walk(Leg::AtEnd, 1.0).at(100.0), (10.0, 0.0), "waiting at the end");
    }
}
