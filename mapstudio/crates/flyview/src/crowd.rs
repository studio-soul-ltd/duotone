//! People who move in flythroughs (`plan.rs`): where each person stands, which way they
//! face and which walk-cycle step they show at time `t`, worked out from `t` alone (so the same
//! frame always looks the same).
//!
//! How a person moves follows its movement code in the events file, as the game uses it
//! (docs/EVENT_EDITOR.md): 0 stands (turns now and then), 2 looks around, 3 walks around its
//! tile; walking Pokémon (models 0x1000+) step in place like the game's followers; 14-17 always
//! face one way. A plan can add its own walkers going along a path of tiles (`extras`).
//!
//! Positions are tile numbers with fractions (tile 4 = 4.0; drawn at its middle).

/// Seconds to walk one tile (the game: 16 frames at 60 fps).
pub const TILE_TIME: f32 = 16.0 / 60.0;

/// The game's walking pace, tiles a second (`1 / TILE_TIME`: 16 frames a tile at 60 fps):
/// extras' default ([`crate::plan::Extra`]) and an opening's walks ([`crate::timeline`]).
pub const WALK_SPEED: f32 = 3.75;

/// The game's running pace, tiles a second (8 frames a tile at 60 fps): a run's default and
/// the fastest an opening's walkers may go (so [`crate::crossings`]' looks every 1/30 s
/// see everyone move at most a quarter of a tile).
pub const RUN_SPEED: f32 = 7.5;

/// How a person moves.
#[derive(Clone, Debug, PartialEq)]
pub enum Motion {
    /// Never changes.
    Still,
    /// Turns to a new facing every few seconds.
    LookAround,
    /// Walks a tile at a time round its home, at most `range` tiles away, pausing between.
    Wander {
        /// Tiles from home it may go.
        range: i32,
    },
    /// Plays its walk cycle without moving.
    StepInPlace,
    /// Walks along these tiles (straight lines between them), round and round.
    Path {
        /// The corners, tiles.
        points: Vec<(f32, f32)>,
        /// Tiles a second.
        speed: f32,
    },
}

/// One person.
#[derive(Clone, Debug)]
pub struct Walker {
    /// Overworld model.
    pub model: u16,
    /// Where it starts (tile).
    pub home: (i32, i32),
    /// Its facing at the start (0 up, 1 down, 2 left, 3 right).
    pub facing: u16,
    /// How it moves.
    pub motion: Motion,
    /// Makes each person's choices its own.
    pub seed: u64,
}

/// A person at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Position (tiles, with fractions).
    pub x: f32,
    /// See `x`.
    pub z: f32,
    /// Facing (0 up, 1 down, 2 left, 3 right).
    pub facing: u16,
    /// Which of the four walk-cycle steps (0 and 2 = standing).
    pub step: usize,
    /// The tile it comes from and the one it goes to (the same when standing), for the ground
    /// height under it.
    pub from: (i32, i32),
    /// See `from`.
    pub to: (i32, i32),
    /// The way it faces in the world, as a direction on the ground (x, z; length 1): the way it
    /// walks, or its facing while it stands. Which picture shows depends on the camera too
    /// (`crate::billboard::facing_on_screen`).
    pub dir: (f32, f32),
}

/// The move code's motion (`movement` from the events file, `model` for walking Pokémon).
pub fn motion_for(movement: u16, model: u16) -> Motion {
    if (0x1000..0x2000).contains(&model) {
        return Motion::StepInPlace;
    }
    match movement {
        2 => Motion::LookAround,
        3 => Motion::Wander { range: 2 },
        14..=17 => Motion::Still,
        _ => Motion::LookAround,
    }
}

/// What a model's picture sheet can show (from its frame count: `OverworldSprite::frame_for`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    /// It has a picture for each of the four facings (one side may be the other mirrored).
    pub four_ways: bool,
    /// It has walking frames for each facing.
    pub walk: bool,
}

impl Sheet {
    /// From an overworld sprite's frame count and animation kind (0x10 = one picture only).
    pub fn of(frames: usize, kind: u8) -> Sheet {
        if kind == 0x10 {
            return Sheet { four_ways: false, walk: false };
        }
        Sheet { four_ways: frames >= 4, walk: frames >= 12 || (6..=8).contains(&frames) }
    }
}

/// `motion` cut down to what the sheet can show: nobody walks without walking frames for every
/// facing, nobody turns without a picture for every facing (they stand still instead).
pub fn fit_to_sheet(motion: Motion, sheet: Option<Sheet>) -> Motion {
    let Some(sh) = sheet else { return Motion::Still };
    match motion {
        Motion::Wander { .. } | Motion::Path { .. } if sh.four_ways && sh.walk => motion,
        Motion::Wander { .. } | Motion::Path { .. } | Motion::LookAround if sh.four_ways => {
            Motion::LookAround
        }
        Motion::StepInPlace if sh.walk => motion,
        _ => Motion::Still,
    }
}

/// The ground direction of a facing (x, z).
pub fn dir_of(facing: u16) -> (f32, f32) {
    let (x, z) = step_of(facing);
    (x as f32, z as f32)
}

/// The tile step for a facing.
pub fn step_of(facing: u16) -> (i32, i32) {
    match facing {
        0 => (0, -1),
        2 => (-1, 0),
        3 => (1, 0),
        _ => (0, 1),
    }
}

/// A small, fast random-number maker (SplitMix64): the same seed gives the same numbers.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// A number from `a` to `b`.
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }
    /// 0 .. n-1.
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }
}

impl Walker {
    /// Where it is at `t` seconds. `walkable(x, z)` says whether a tile can be walked onto
    /// (wanderers stay off walls, water and other people's tiles).
    pub fn pose_at(&self, t: f32, walkable: &dyn Fn(i32, i32) -> bool) -> Pose {
        let (hx, hz) = self.home;
        let stand = |x: i32, z: i32, facing: u16| Pose {
            x: x as f32,
            z: z as f32,
            facing,
            step: 0,
            from: (x, z),
            to: (x, z),
            dir: dir_of(facing),
        };
        let mut rng = Rng(self.seed ^ 0xD1B5_4A32_D192_ED03);
        match &self.motion {
            Motion::Still => stand(hx, hz, self.facing),
            Motion::StepInPlace => {
                let mut p = stand(hx, hz, self.facing);
                p.step = ((t / (TILE_TIME * 0.5)).max(0.0) as usize) % 4;
                p
            }
            Motion::LookAround => {
                let mut facing = self.facing;
                let mut at = rng.range(0.0, 2.0);
                while at <= t {
                    // mostly the way it was put (the map maker's choice: a shop, a friend, the
                    // road), now and then a glance to one side and back
                    facing = if facing != self.facing || rng.below(3) == 0 {
                        self.facing
                    } else {
                        let (a, b) = if self.facing < 2 { (2, 3) } else { (0, 1) };
                        if rng.below(2) == 0 {
                            a
                        } else {
                            b
                        }
                    };
                    at += if facing == self.facing { rng.range(2.0, 4.5) } else { rng.range(0.8, 1.6) };
                }
                stand(hx, hz, facing)
            }
            Motion::Wander { range } => {
                let (mut x, mut z, mut facing) = (hx, hz, self.facing);
                let mut clock = rng.range(0.0, 1.5);
                let mut feet = 0usize;
                while clock <= t {
                    // turn, then maybe step that way
                    facing = rng.below(4) as u16;
                    let (dx, dz) = step_of(facing);
                    let (nx, nz) = (x + dx, z + dz);
                    let near = (nx - hx).abs() <= *range && (nz - hz).abs() <= *range;
                    if near && walkable(nx, nz) {
                        let tiles = 1 + rng.below(2) as i32;
                        for _ in 0..tiles {
                            let (nx, nz) = (x + dx, z + dz);
                            if (nx - hx).abs() > *range || (nz - hz).abs() > *range || !walkable(nx, nz) {
                                break;
                            }
                            if t < clock + TILE_TIME {
                                let k = (t - clock) / TILE_TIME;
                                return Pose {
                                    x: x as f32 + dx as f32 * k,
                                    z: z as f32 + dz as f32 * k,
                                    facing,
                                    step: (feet * 2 + (k * 2.0) as usize) % 4,
                                    from: (x, z),
                                    to: (nx, nz),
                                    dir: dir_of(facing),
                                };
                            }
                            clock += TILE_TIME;
                            (x, z) = (nx, nz);
                            feet += 1;
                        }
                    }
                    clock += rng.range(0.5, 1.8);
                }
                stand(x, z, facing)
            }
            Motion::Path { points, speed } => path_pose(points, *speed, t),
        }
    }
}

/// A walker going round `points` at `speed` tiles a second.
fn path_pose(points: &[(f32, f32)], speed: f32, t: f32) -> Pose {
    let tile = |p: (f32, f32)| (p.0.round() as i32, p.1.round() as i32);
    if points.len() < 2 {
        let p = points.first().copied().unwrap_or((0.0, 0.0));
        return Pose { x: p.0, z: p.1, facing: 1, step: 0, from: tile(p), to: tile(p), dir: (0.0, 1.0) };
    }
    // the loop's legs: there and back again when it doesn't close by itself
    let mut legs: Vec<((f32, f32), (f32, f32))> = points.windows(2).map(|w| (w[0], w[1])).collect();
    let back: Vec<_> = legs.iter().rev().map(|&(a, b)| (b, a)).collect();
    legs.extend(back);
    let len = |a: (f32, f32), b: (f32, f32)| ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    let total: f32 = legs.iter().map(|&(a, b)| len(a, b)).sum::<f32>().max(1e-3);
    let walked = (speed * t).max(0.0);
    let mut d = walked % total;
    for &(a, b) in &legs {
        let l = len(a, b);
        if d <= l && l > 0.0 {
            let k = d / l;
            let (x, z) = (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
            let (dx, dz) = (b.0 - a.0, b.1 - a.1);
            let facing = if dx.abs() > dz.abs() {
                if dx > 0.0 {
                    3
                } else {
                    2
                }
            } else if dz > 0.0 {
                1
            } else {
                0
            };
            let (fx, fz) = (x.floor() as i32, z.floor() as i32);
            return Pose {
                x,
                z,
                facing,
                step: (walked * 2.0) as usize % 4,
                from: (fx, fz),
                to: (x.ceil() as i32, z.ceil() as i32),
                dir: (dx / l, dz / l),
            };
        }
        d -= l;
    }
    let p = points[0];
    Pose { x: p.0, z: p.1, facing: 1, step: 0, from: tile(p), to: tile(p), dir: (0.0, 1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walker(motion: Motion) -> Walker {
        Walker { model: 1, home: (10, 10), facing: 1, motion, seed: 7 }
    }

    #[test]
    fn the_same_moment_looks_the_same() {
        let w = walker(Motion::Wander { range: 2 });
        let open = |_: i32, _: i32| true;
        for i in 0..50 {
            let t = i as f32 * 0.37;
            assert_eq!(w.pose_at(t, &open), w.pose_at(t, &open));
        }
    }

    #[test]
    fn wanderers_stay_near_home_and_off_walls() {
        let w = walker(Motion::Wander { range: 2 });
        // only the row z = 10 can be walked
        let row = |_: i32, z: i32| z == 10;
        let mut moved = false;
        for i in 0..400 {
            let p = w.pose_at(i as f32 * 0.05, &row);
            assert!((p.x - 10.0).abs() <= 2.0 && (p.z - 10.0).abs() < 1e-6, "{p:?}");
            moved |= (p.x - 10.0).abs() > 0.5;
        }
        assert!(moved, "it walked somewhere in 20 s");
    }

    #[test]
    fn a_path_walker_faces_the_way_it_goes() {
        let w = walker(Motion::Path { points: vec![(0.0, 0.0), (4.0, 0.0)], speed: 2.0 });
        let p = w.pose_at(1.0, &|_, _| true);
        assert!((p.x - 2.0).abs() < 1e-4 && p.facing == 3);
        // after 4 tiles it comes back
        let p = w.pose_at(2.5, &|_, _| true);
        assert!((p.x - 3.0).abs() < 1e-4 && p.facing == 2);
    }

    #[test]
    fn only_full_sheets_walk() {
        let wander = Motion::Wander { range: 2 };
        assert_eq!(fit_to_sheet(wander.clone(), Some(Sheet::of(12, 0))), wander);
        // four facings but no walking frames: turns on the spot
        assert_eq!(fit_to_sheet(wander.clone(), Some(Sheet::of(4, 0))), Motion::LookAround);
        // one picture: stands
        assert_eq!(fit_to_sheet(wander.clone(), Some(Sheet::of(1, 0))), Motion::Still);
        assert_eq!(fit_to_sheet(Motion::StepInPlace, Some(Sheet::of(12, 0x10))), Motion::Still);
        assert_eq!(fit_to_sheet(Motion::LookAround, None), Motion::Still);
    }

    #[test]
    fn walkers_face_the_way_they_go() {
        // whatever a wanderer does, while it moves its direction is its step
        let w = walker(Motion::Wander { range: 2 });
        for i in 0..400 {
            let p = w.pose_at(i as f32 * 0.03, &|_, _| true);
            if p.from != p.to {
                let (dx, dz) = (p.to.0 - p.from.0, p.to.1 - p.from.1);
                assert_eq!(p.dir, (dx as f32, dz as f32));
            }
        }
        let p = walker(Motion::Path { points: vec![(0.0, 0.0), (3.0, 4.0)], speed: 1.0 })
            .pose_at(1.0, &|_, _| true);
        assert!((p.dir.0 - 0.6).abs() < 1e-5 && (p.dir.1 - 0.8).abs() < 1e-5);
    }

    #[test]
    fn walking_pokemon_step_in_place() {
        assert_eq!(motion_for(0, 0x1000 + 25), Motion::StepInPlace);
        assert_eq!(motion_for(3, 5), Motion::Wander { range: 2 });
        let w = walker(Motion::StepInPlace);
        let steps: Vec<usize> =
            (0..8).map(|i| w.pose_at(i as f32 * TILE_TIME * 0.5, &|_, _| true).step).collect();
        assert_eq!(steps, vec![0, 1, 2, 3, 0, 1, 2, 3]);
    }
}
