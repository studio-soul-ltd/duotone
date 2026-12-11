//! Nobody walks through anybody (Playwright's note on the prologue, 2026-12-09): the checks
//! that keep an opening's figures off each other's tiles. A figure between two tiles is on
//! both ([`tiles_under`]).
//!
//! - [`problems`] (from [`Timeline::problems`], no town needed): no two actors or extras on one
//!   tile at once, looked at every [`STEP`] through the flight (with the extras) and through
//!   each pick's tail (actors only: the extras are covered by the next rule); and, because the
//!   wait for the pick has no end and the extras walk on, no two extras' paths share a tile,
//!   nor does an extra's path share one with a tile an actor holds from the choice on. An
//!   actor off the ground (on a perch, flying, or flown away) is on no tile.
//! - [`town_problems`] (from [`crate::opening::Opening::new`], which has the town): no actor
//!   stands or walks, and no extra walks, on a town person's home tile or inside a wanderer's
//!   reach (home ± its range). Wanderers step at random ([`crate::crowd`]), so this is a rule
//!   about places, not a timed check.

use crate::crowd::{Motion, Walker};
use crate::people::walkers;
use crate::timeline::{walk_lines, Pick, Role, Timeline};
use std::collections::{BTreeSet, HashMap, HashSet};

/// How often the timed check looks (seconds). Nobody in a timeline goes faster than
/// [`crate::crowd::RUN_SPEED`] ([`Timeline::problems`] refuses it), so everyone moves at most a
/// quarter of a tile between looks and nobody slips past anybody unseen.
const STEP: f32 = 1.0 / 30.0;

/// A tile (x, z).
type Tile = (i32, i32);

/// Everything [`Timeline::problems`] reports about figures on one tile, as sentences (one for
/// each pair). Run only on an otherwise good file (the moves' times are sound).
pub(crate) fn problems(t: &Timeline, say: &mut impl FnMut(String)) {
    let names = names(t);
    let extras = walkers(&[], &t.extras);
    let mut seen = HashSet::new();
    // everyone at one moment, by their number in `names`; a pair on one tile is said once
    let mut look = |at: f32, pick: Option<Pick>, with_extras: bool, say: &mut dyn FnMut(String)| {
        let on_ground = t.actors_at(at, pick).into_iter().filter(|a| a.figure.aloft.is_none());
        let mut figures: Vec<(usize, f32, f32)> =
            on_ground.map(|a| (a.index, a.figure.x, a.figure.z)).collect();
        if with_extras {
            figures.extend(extras.iter().enumerate().map(|(i, (w, offset))| {
                let p = w.pose_at(at + offset, &|_, _| true);
                (t.actors.len() + i, p.x, p.z)
            }));
        }
        let mut on: HashMap<Tile, usize> = HashMap::new();
        for (who, x, z) in figures {
            for tile in tiles_under(x, z) {
                match on.get(&tile) {
                    Some(&other) if other != who => {
                        if seen.insert((other, who)) {
                            say(format!(
                                "{} and {} are both on tile ({}, {}) at {at:.2} s",
                                names[other], names[who], tile.0, tile.1
                            ));
                        }
                    }
                    Some(_) => {}
                    None => {
                        on.insert(tile, who);
                    }
                }
            }
        }
    };
    let flight = t.choice.as_ref().map_or(t.duration, |c| c.t);
    for i in 0..=(flight / STEP) as usize {
        look(i as f32 * STEP, None, true, say);
    }
    let Some(ch) = &t.choice else { return };
    // the tiles the actors hold from the choice on: where the flight left them, then each tail
    // (every actor's own moves are done by the choice, so the flight's last moment is where
    // they stand; one off the ground holds no tile)
    let mut held: HashMap<Tile, usize> = HashMap::new();
    for a in t.actors_at(ch.t, None).into_iter().filter(|a| a.figure.aloft.is_none()) {
        held.extend(tiles_under(a.figure.x, a.figure.z).map(|tile| (tile, a.index)));
    }
    for who in [Role::Boy, Role::Girl] {
        let pick = Some(Pick { who, at: ch.t });
        for i in 0..=(ch.length / STEP) as usize {
            let at = ch.t + i as f32 * STEP;
            look(at, pick, false, say);
            for a in t.actors_at(at, pick).into_iter().filter(|a| a.figure.aloft.is_none()) {
                held.extend(tiles_under(a.figure.x, a.figure.z).map(|tile| (tile, a.index)));
            }
        }
    }
    let paths: Vec<BTreeSet<Tile>> = t.extras.iter().map(|e| path_tiles(&e.path)).collect();
    for (i, mine) in paths.iter().enumerate() {
        let name = &names[t.actors.len() + i];
        for (j, theirs) in paths.iter().enumerate().skip(i + 1) {
            if let Some(tile) = mine.intersection(theirs).next() {
                say(format!(
                    "{name} and {}: their paths share tile ({}, {})",
                    names[t.actors.len() + j],
                    tile.0,
                    tile.1
                ));
            }
        }
        if let Some((tile, a)) = mine.iter().find_map(|tile| held.get(tile).map(|&a| (tile, a))) {
            let actor = &t.actors[a].id;
            say(format!(
                "{name} walks onto tile ({}, {}), where {actor} is after the choice",
                tile.0, tile.1
            ));
        }
    }
}

/// The actors and extras that stand or walk on a town person's home tile or inside a
/// wanderer's reach, as sentences (empty = fine). `town` = the zones' people as the crowd
/// moves them (their motion already fitted to their pictures: [`crate::people::Crowd::new`]).
pub fn town_problems(t: &Timeline, town: &[(Walker, f32)]) -> Vec<String> {
    let names = names(t);
    // every tile each one stands or walks on, by its number in `names`
    let mut claims: Vec<BTreeSet<Tile>> = Vec::new();
    for a in &t.actors {
        let mut tiles: BTreeSet<Tile> = tiles_under(a.at[0], a.at[1]).collect();
        t.walked(a, &mut |x, z| tiles.extend(tiles_under(x, z)));
        claims.push(tiles);
    }
    claims.extend(t.extras.iter().map(|e| path_tiles(&e.path)));
    let mut out = Vec::new();
    for (w, _) in town {
        let (hx, hz) = w.home;
        let range = match w.motion {
            Motion::Still | Motion::LookAround | Motion::StepInPlace => 0,
            Motion::Wander { range } => range,
            // the town's people never walk a path (`crowd::motion_for` makes none): refused
            // rather than checked as if standing
            Motion::Path { .. } => {
                out.push(format!(
                    "the town's person at ({hx}, {hz}) (model {}) walks a path, which this check doesn't cover",
                    w.model
                ));
                continue;
            }
        };
        let reaches = |&(x, z): &Tile| (x - hx).abs() <= range && (z - hz).abs() <= range;
        for (who, tiles) in claims.iter().enumerate() {
            if let Some(&(x, z)) = tiles.iter().find(|tile| reaches(tile)) {
                let what = if range == 0 { "stands".to_string() } else { format!("wanders (± {range})") };
                out.push(format!(
                    "{} goes onto tile ({x}, {z}), where the town's person at ({hx}, {hz}) (model {}) {what}",
                    names[who], w.model
                ));
            }
        }
    }
    out
}

/// The actors' ids, then the extras as `extra N (model M)`: the names messages use.
fn names(t: &Timeline) -> Vec<String> {
    let actors = t.actors.iter().map(|a| a.id.clone());
    let extras = t.extras.iter().enumerate().map(|(i, e)| format!("extra {i} (model {})", e.model));
    actors.chain(extras).collect()
}

/// Every tile an extra's path goes over (its first one included).
fn path_tiles(path: &[[f32; 2]]) -> BTreeSet<Tile> {
    let Some(&first) = path.first() else { return BTreeSet::new() };
    let mut tiles: BTreeSet<Tile> = tiles_under(first[0], first[1]).collect();
    walk_lines(first, std::iter::once(path), &mut |x, z| tiles.extend(tiles_under(x, z)));
    tiles
}

/// The tiles a figure at (x, z) is on: its own, or both (all four) when it is between tiles.
fn tiles_under(x: f32, z: f32) -> impl Iterator<Item = Tile> {
    // Rust note: `move` gives each closure its own copies of the numbers it uses, so the
    // iterator can outlive this function's variables.
    let span = |v: f32| {
        let (lo, hi) = ((v + 1e-3).floor() as i32, (v - 1e-3).ceil() as i32);
        (lo.min(hi), lo.max(hi))
    };
    let ((x0, x1), (z0, z1)) = (span(x), span(z));
    (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| (x, z)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crowd::Motion;

    #[test]
    fn a_figure_between_tiles_is_on_both() {
        assert_eq!(tiles_under(3.0, 4.0).collect::<Vec<_>>(), vec![(3, 4)]);
        assert_eq!(tiles_under(3.5, 4.0).collect::<Vec<_>>(), vec![(3, 4), (4, 4)]);
        assert_eq!(tiles_under(3.5, 4.5).count(), 4);
    }

    #[test]
    fn a_path_covers_its_tiles() {
        let tiles = path_tiles(&[[1.0, 1.0], [3.0, 1.0], [3.0, 2.0]]);
        assert_eq!(tiles.into_iter().collect::<Vec<_>>(), vec![(1, 1), (2, 1), (3, 1), (3, 2)]);
        assert!(path_tiles(&[]).is_empty());
    }

    /// A timeline with one actor standing at (2, 2) and one extra walking (0, 6) → (6, 6).
    fn little() -> Timeline {
        Timeline::parse(
            r#"{ "format": 1, "kind": "opener", "duration": 2, "zones": [1],
                 "camera": { "keys": [ { "t": 0, "eye": [0, 9, 9], "look": [0, 0, 0] } ] },
                 "extras": [ { "model": 9, "path": [[0, 6], [6, 6]] } ],
                 "actors": [ { "id": "nate", "role": "boy", "model": 9, "at": [2, 2] } ] }"#,
        )
        .unwrap()
    }

    fn town(home: Tile, motion: Motion) -> Vec<(Walker, f32)> {
        vec![(Walker { model: 5, home, facing: 1, motion, seed: 0 }, 0.0)]
    }

    #[test]
    fn nobody_goes_where_the_town_stands_or_wanders() {
        let t = little();
        // far away: fine
        assert!(town_problems(&t, &town((20, 20), Motion::Wander { range: 2 })).is_empty());
        // standing two tiles off Nate: fine; wandering two tiles from him: he is in its reach
        assert!(town_problems(&t, &town((4, 2), Motion::Still)).is_empty());
        let p = town_problems(&t, &town((4, 2), Motion::Wander { range: 2 }));
        assert_eq!(
            p,
            vec!["nate goes onto tile (2, 2), where the town's person at (4, 2) (model 5) wanders (± 2)"]
        );
        // someone standing on the extra's path
        let p = town_problems(&t, &town((3, 6), Motion::LookAround));
        assert_eq!(
            p,
            vec![
                "extra 0 (model 9) goes onto tile (3, 6), where the town's person at (3, 6) (model 5) stands"
            ]
        );
        // a town walker on a path, however far away, is refused (not checked as standing)
        let path = Motion::Path { points: vec![(20.0, 20.0), (22.0, 20.0)], speed: 1.0 };
        let p = town_problems(&t, &town((20, 20), path));
        assert_eq!(p.len(), 1);
        assert!(p[0].contains("walks a path"), "{p:?}");
    }
}
