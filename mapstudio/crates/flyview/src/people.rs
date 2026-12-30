//! Everyone in a flythrough at one moment, as sprites standing on the ground: the zones' own
//! people (moving as their movement code says: [`crate::crowd`]) and a plan's extra walkers.
//!
//! The map under them comes through [`crate::ground::Ground`], so the same code works on Map Studio's open
//! maps (with the project's edits) and on a [`crate::scene::Scene`] read from the ROM.

use crate::billboard::{look_on_ground, Billboard, Facings, View};
use crate::crowd::{fit_to_sheet, motion_for, Motion, Sheet, Walker};
use crate::ground::{walkable, Ground};
use crate::model::{Texture, TILE_UNITS};
use crate::plan::Extra;
use crate::vec3::V3;
use mapmodel::overworld::OverworldSprite;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

/// One person a zone's events place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Person {
    /// The zone whose events place it.
    pub zone: u32,
    /// Its id within the zone (the events file's; scripts move characters by it).
    pub id: u16,
    /// Overworld model.
    pub model: u16,
    /// Movement code (the events file's).
    pub movement: u16,
    /// Facing at the start (0 up, 1 down, 2 left, 3 right).
    pub facing: u16,
    /// Tile across.
    pub x: i32,
    /// Tile down.
    pub z: i32,
    /// Its hide flag: while the game has this story flag set, the character isn't there
    /// (0 = always there).
    pub flag: u16,
}

impl Person {
    /// `zone`'s character `n`.
    pub fn of(zone: u32, n: &mapfmt::Npc) -> Person {
        Person {
            zone,
            id: n.id,
            model: n.model,
            movement: n.movement,
            facing: n.facing,
            x: n.x as i32,
            z: n.z as i32,
            flag: n.flag,
        }
    }

    /// Is it there while the story flags `set` are set (all others clear)?
    pub fn is_there(&self, set: &[u16]) -> bool {
        self.flag == 0 || !set.contains(&self.flag)
    }
}

/// Everyone who stands on somebody else's tile, one sentence a tile. The game's events files do
/// this for characters a script swaps with their hide flags (a Gym Leader before and after the
/// battle: the picture's `flags_set` should name one) and for a few groups that share one
/// flag or have none (probably moved by a script: leave them out, or keep them out of the
/// picture). Zones drawn together share their tiles' numbers, so people of two zones count too.
pub fn shared_tiles(people: &[Person]) -> Vec<String> {
    let mut by_tile: BTreeMap<(i32, i32), Vec<&Person>> = BTreeMap::new();
    for p in people {
        by_tile.entry((p.x, p.z)).or_default().push(p);
    }
    let named = |p: &&Person| format!("zone {} id {} (hide flag {:#x})", p.zone, p.id, p.flag);
    by_tile
        .iter()
        .filter(|(_, on)| on.len() > 1)
        .map(|((x, z), on)| {
            let who: Vec<String> = on.iter().map(named).collect();
            format!("{} of the town's people share tile ({x}, {z}): {}", on.len(), who.join(", "))
        })
        .collect()
}

/// Walkers for the zones' people, then the plan's extras; each with its offset in seconds.
pub fn walkers(people: &[Person], extras: &[Extra]) -> Vec<(Walker, f32)> {
    let mut out = Vec::new();
    for n in people {
        let seed = (n.x as u64) << 32 ^ (n.z as u64) << 8 ^ n.model as u64;
        let walker = Walker {
            model: n.model,
            home: (n.x, n.z),
            facing: n.facing,
            motion: motion_for(n.movement, n.model),
            seed,
        };
        out.push((walker, 0.0));
    }
    for (i, e) in extras.iter().enumerate() {
        let first = e.path.first().copied().unwrap_or([0.0, 0.0]);
        let walker = Walker {
            model: e.model,
            home: (first[0] as i32, first[1] as i32),
            facing: 1,
            motion: Motion::Path { points: e.path.iter().map(|p| (p[0], p[1])).collect(), speed: e.speed },
            seed: 1000 + i as u64,
        };
        out.push((walker, e.offset));
    }
    out
}

/// Who a figure is: keeps each one's picture steady from frame to frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    /// The crowd's walker number n (the zones' people, then a plan's extras).
    Crowd(usize),
    /// A timeline's actor number n.
    Actor(usize),
}

/// Someone placed in the world at one moment: a walker of the crowd, or an actor of an
/// opening's timeline. [`Pictures::dress`] turns figures into [`Billboard`]s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    /// Who.
    pub id: Who,
    /// Overworld model.
    pub model: u16,
    /// Position (tiles with fractions; tile 4 = 4.0, drawn at its middle).
    pub x: f32,
    /// See `x`.
    pub z: f32,
    /// The way they face in the world, on the ground (x, z; length 1).
    pub dir: (f32, f32),
    /// Which of the four walk-cycle steps (0 and 2 = standing).
    pub step: usize,
    /// Height above the ground (a hop), world units.
    pub lift: f32,
    /// Off the ground (an opening's actor on a perch or flying); `None` for everyone else.
    pub aloft: Option<Aloft>,
    /// Running: the step shows the sheet's running pictures when it has them
    /// (`OverworldSprite::run_cycle`), else the walking ones.
    pub run: bool,
}

/// Overworld models' frames, read once each, and the pictures cut from them.
#[derive(Default)]
pub struct Pictures {
    /// Each model's frames (`None` = none readable: [`Pictures::dress`] asks for a still).
    pub frames: HashMap<u16, Option<OverworldSprite>>,
    /// Pictures made from them, by (model, frame, mirrored).
    cut: HashMap<(u16, usize, bool), Arc<Texture>>,
    /// Each figure's last picture facing (no flicker near 45°).
    facings: Facings<Who>,
}

impl Pictures {
    /// Reads `model`'s frames with `frames_of` unless they're already here.
    pub fn load(&mut self, model: u16, frames_of: &mut impl FnMut(u16) -> Option<OverworldSprite>) {
        self.frames.entry(model).or_insert_with(|| frames_of(model));
    }

    /// The size of `model`'s pictures in pixels (`None`: no frames read, so it isn't drawn
    /// unless the caller has a still picture for it).
    pub fn size(&self, model: u16) -> Option<(u32, u32)> {
        let sprite = self.frames.get(&model)?.as_ref()?;
        sprite.frames.first().map(|p| (p.width, p.height))
    }

    /// What `model`'s frames can show (`None`: no frames read).
    pub fn sheet(&self, model: u16) -> Option<Sheet> {
        self.frames.get(&model).and_then(Option::as_ref).map(|s| Sheet::of(s.frames.len(), s.kind))
    }

    /// The figures as billboards seen from `view`, standing on `ground`: each one's picture
    /// for the way the eye sees them ([`crate::billboard::pick_facing`]) and walk step, its foot
    /// on the ground's real height. `still(model, facing)` gives a picture for a model without
    /// frames (`None`: left out). `shade(x, z)` tints each (the spot under its feet, tiles with
    /// fractions; `[1; 3]` = as the ROM has it).
    pub fn dress(
        &mut self,
        figures: &[Figure],
        view: &View,
        ground: &dyn Ground,
        mut still: impl FnMut(u16, u16) -> Option<Arc<Texture>>,
        mut shade: impl FnMut(f32, f32) -> [f32; 3],
    ) -> Vec<Billboard> {
        let mut out = Vec::new();
        for f in figures {
            let (gx, gz) = spot_of(f);
            let foot = foot_of(f, ground);
            let facing = self.facings.pick(f.id, f.dir, look_on_ground(view, foot));
            let pic = match self.frames.get(&f.model).and_then(Option::as_ref) {
                Some(sprite) => {
                    let run = f.run.then(|| sprite.run_cycle(facing)).flatten();
                    let cycle = run.unwrap_or_else(|| sprite.walk_cycle(facing));
                    let (i, mirror) = cycle[f.step % 4];
                    self.cut
                        .entry((f.model, i, mirror))
                        .or_insert_with(|| Arc::new(crate::model::picture(sprite.frame_picture(i, mirror))))
                        .clone()
                }
                None => match still(f.model, facing) {
                    Some(pic) => pic,
                    None => continue,
                },
            };
            let (lift, shadow) = (f.rise(), f.shadow());
            out.push(Billboard { key: (f.model, facing), pic, foot, lift, shadow, shade: shade(gx, gz) });
        }
        out
    }
}

/// The middle of the spot a figure stands on, tiles with fractions (tile 4 is drawn at 4.5).
pub fn spot_of(f: &Figure) -> (f32, f32) {
    (f.x + 0.5, f.z + 0.5)
}

/// Where a figure's picture stands: the middle of its spot, on the ground's real height there
/// (or at its [`Aloft::from`] tile; world units). [`Pictures::dress`] stands people here, and the opening's boxes on screen
/// ([`crate::opening::Opening::on_screen`]) are worked out from the same point.
pub fn foot_of(f: &Figure, ground: &dyn Ground) -> V3 {
    let (gx, gz) = spot_of(f);
    let (hx, hz) = f.aloft.map_or((gx, gz), |a| (a.from[0] + 0.5, a.from[1] + 0.5));
    [gx * TILE_UNITS, ground.ground_at(hx, hz).unwrap_or(0.0), gz * TILE_UNITS]
}

/// How a figure is off the ground ([`Figure::aloft`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aloft {
    /// The tile whose ground it is measured from (where it took off), not the ground under
    /// it, so it doesn't drop and jump with the ground below (cliffs, the map's edge).
    pub from: [f32; 2],
    /// Height of what it stands on (a railing, a roof), world units; 0 = flying from the
    /// ground. Drawn that much higher, with no shadow on the ground far below it.
    pub perch: f32,
}

impl Figure {
    /// How high above its ground it is drawn, world units: its hop or flight and its perch.
    pub fn rise(&self) -> f32 {
        self.lift + self.aloft.map_or(0.0, |a| a.perch)
    }

    /// Whether it casts a shadow on the ground (not from a perch).
    pub fn shadow(&self) -> bool {
        self.aloft.is_none_or(|a| a.perch == 0.0)
    }
}

/// The people of a shot with their pictures.
pub struct Crowd {
    /// Everyone, with their offset in seconds: the zones' people first, then the extras
    /// ([`walkers`]).
    pub walkers: Vec<(Walker, f32)>,
    /// How many of `walkers` are the zones' people: walker `i` from here on is extra
    /// `i - town` (its number in the timeline's `extras`, as the messages name it).
    pub town: usize,
    /// Their models' frames and pictures.
    pub pictures: Pictures,
}

impl Crowd {
    /// Loads each model's frames once (`frames_of`), then cuts everyone's motion down to what
    /// their sheet can show. An extra walker without walking frames for every facing is refused.
    /// `town` = how many of `walkers` are the zones' people (they come first: [`walkers`]).
    pub fn new(
        mut walkers: Vec<(Walker, f32)>,
        town: usize,
        mut frames_of: impl FnMut(u16) -> Option<OverworldSprite>,
    ) -> Result<Crowd, String> {
        let mut pictures = Pictures::default();
        for (w, _) in &walkers {
            pictures.load(w.model, &mut frames_of);
        }
        for (i, (w, _)) in walkers.iter_mut().enumerate() {
            let sheet = pictures.sheet(w.model);
            if let Motion::Path { .. } = w.motion {
                if sheet.is_none_or(|sh| !(sh.four_ways && sh.walk)) {
                    let n =
                        pictures.frames.get(&w.model).and_then(Option::as_ref).map_or(0, |s| s.frames.len());
                    return Err(format!(
                        "extra {} (model {}) has no walking frames for every facing ({n} frames): pick a townsperson with 12",
                        i.saturating_sub(town),
                        w.model
                    ));
                }
            }
            w.motion = fit_to_sheet(w.motion.clone(), sheet);
        }
        Ok(Crowd { walkers, town, pictures })
    }

    /// The tiles extra walkers cross that people can't stand on, as warnings.
    pub fn path_warnings(&self, ground: &dyn Ground) -> Vec<String> {
        let mut out = Vec::new();
        for (i, (w, _)) in self.walkers.iter().enumerate() {
            let Motion::Path { points, .. } = &w.motion else { continue };
            for pair in points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil() as i32).max(1);
                for k in 0..=n {
                    let f = k as f32 / n as f32;
                    let (x, z) =
                        ((a.0 + (b.0 - a.0) * f).round() as i32, (a.1 + (b.1 - a.1) * f).round() as i32);
                    if !walkable(ground, x, z) {
                        out.push(format!(
                            "extra {} (model {}) crosses tile ({x}, {z}), which can't be walked",
                            i.saturating_sub(self.town),
                            w.model
                        ));
                    }
                }
            }
        }
        out
    }

    /// Everyone at time `t` (ids = their place in `walkers`). `ground` keeps wanderers on tiles
    /// people can stand on.
    pub fn at(&self, t: f32, ground: &dyn Ground) -> Vec<Figure> {
        // who stands where right now (wanderers keep off each other's home tiles)
        let homes: HashSet<(i32, i32)> = self.walkers.iter().map(|(w, _)| w.home).collect();
        let free = |x: i32, z: i32| !homes.contains(&(x, z)) && walkable(ground, x, z);
        let mut out = Vec::new();
        for (i, (w, offset)) in self.walkers.iter().enumerate() {
            let p = w.pose_at(t + offset, &free);
            out.push(Figure {
                id: Who::Crowd(i),
                model: w.model,
                x: p.x,
                z: p.z,
                dir: p.dir,
                step: p.step,
                lift: 0.0,
                aloft: None,
                run: false,
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{collision, Tile};

    /// A flat floor 10 × 10 tiles at height 8, with a wall at (5, 5).
    struct Floor;
    impl Ground for Floor {
        fn tile(&self, x: i32, z: i32) -> Option<Tile> {
            if !(0..10).contains(&x) || !(0..10).contains(&z) {
                return None;
            }
            let c = if (x, z) == (5, 5) { collision::BLOCKED } else { collision::FLOOR };
            Some(Tile::new(0, c))
        }
        fn height(&self, x: i32, z: i32) -> Option<f32> {
            self.tile(x, z).map(|_| 8.0)
        }
    }

    /// Two zones drawn together have one set of tiles; a group with one flag is named too.
    #[test]
    fn a_shared_tile_is_named_across_zones_and_flags() {
        let p = |zone, id, x, flag| Person { zone, id, model: 7, movement: 0, facing: 1, x, z: 3, flag };
        let said = shared_tiles(&[p(1, 0, 2, 0), p(2, 0, 2, 0), p(1, 1, 5, 9), p(1, 2, 5, 9), p(1, 3, 6, 9)]);
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].contains("zone 1 id 0") && said[0].contains("zone 2 id 0"), "{said:?}");
        assert!(said[1].contains("tile (5, 3)"), "{said:?}");
    }

    #[test]
    fn people_stand_on_the_ground() {
        let people = [Person { zone: 1, id: 0, model: 7, movement: 14, facing: 1, x: 2, z: 3, flag: 0 }];
        let w = walkers(&people, &[]);
        assert_eq!(w[0].0.home, (2, 3));
        let pic = Arc::new(Texture { name: "p".into(), width: 2, height: 2, rgba: vec![255; 16] });
        let mut crowd = Crowd::new(w, 1, |_| None).unwrap();
        let figures = crowd.at(1.0, &Floor);
        assert_eq!((figures[0].x, figures[0].z), (2.0, 3.0));
        let view = View { eye: [40.0, 100.0, 200.0], fwd: [0.0, -0.5, -0.86] };
        let drawn = crowd.pictures.dress(&figures, &view, &Floor, |_, _| Some(pic.clone()), |_, _| [1.0; 3]);
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].foot, [2.5 * TILE_UNITS, 8.0, 3.5 * TILE_UNITS]);
        // no picture at all: left out
        assert!(crowd.pictures.dress(&figures, &view, &Floor, |_, _| None, |_, _| [1.0; 3]).is_empty());
    }

    #[test]
    fn one_off_the_ground_keeps_the_height_it_took_off_from() {
        // the floor is 8 high on tiles 0..10 and nothing past them: a figure over tile 20
        // stands at 0, unless it is measured from where it took off
        let f = Figure {
            id: Who::Actor(0),
            model: 7,
            x: 20.0,
            z: 3.0,
            dir: (1.0, 0.0),
            step: 0,
            lift: 30.0,
            aloft: None,
            run: false,
        };
        assert_eq!(foot_of(&f, &Floor)[1], 0.0);
        let flying = Figure { aloft: Some(Aloft { from: [2.0, 3.0], perch: 0.0 }), ..f };
        assert_eq!(foot_of(&flying, &Floor), [20.5 * TILE_UNITS, 8.0, 3.5 * TILE_UNITS]);
    }

    #[test]
    fn extra_walkers_need_walking_frames_and_floor() {
        let extra = Extra { model: 9, path: vec![[1.0, 5.0], [8.0, 5.0]], speed: 3.75, offset: 0.0 };
        // one townsperson first, so the extra is walker 1 but extra 0 (its number in the file)
        let people = [Person { zone: 1, id: 0, model: 7, movement: 14, facing: 1, x: 2, z: 3, flag: 0 }];
        let w = walkers(&people, std::slice::from_ref(&extra));
        let e = Crowd::new(w.clone(), 1, |_| None).err().expect("no frames: refused");
        assert!(e.starts_with("extra 0 (model 9) has no walking frames"), "{e}");
        // a crowd with the path kept (as if it had frames) warns about the wall it crosses
        let crowd = Crowd { walkers: w, town: 1, pictures: Pictures::default() };
        let warnings = crowd.path_warnings(&Floor);
        assert_eq!(warnings, ["extra 0 (model 9) crosses tile (5, 5), which can't be walked"]);
    }
}
