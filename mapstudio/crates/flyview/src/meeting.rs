//! The place where the player stands and whom they face there: what the team preview shows behind
//! its window for everyone but a Leader (docs/EMULATOR_BATTLE_UI.md "The place behind the team
//! preview"). The Leaders' places are known beforehand; here all of it is found out: the map round
//! the player, whichever zones it is made of, the trainer on it, and a camera that nothing hides
//! them from.

use crate::daytime::Daytime;
use crate::gl::ModelInstance;
use crate::ground::{walkable, Ground};
use crate::model::{Cull, TILE_UNITS};
use crate::people::Person;
use crate::scene::{Archives, Scene};
use crate::season::Season;
use crate::vec3::{cross, dot, sub, V3};
use ndsfs::Rom;

/// The player's moment before a battle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Meeting {
    /// The zone the player is in.
    pub zone: u32,
    /// Their tile (across, down).
    pub at: (i32, i32),
    /// The way they face (0 up, 1 down, 2 left, 3 right).
    pub facing: u16,
    /// The trainer they are about to battle.
    pub trainer: u16,
    /// The overworld model of an opponent no events file places: another player.
    pub visitor: Option<u16>,
    /// The season the map is drawn in.
    pub season: Season,
}

/// Where the camera finds whoever the player faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Subject {
    /// Their tile, or the player's own when there is nobody.
    pub at: (i32, i32),
    /// The floor's height there, in tiles.
    pub floor: f32,
    /// How far south of them the camera stands, in tiles.
    pub away: f32,
    /// How far over the floor.
    pub up: f32,
    /// Is anybody there?
    pub somebody: bool,
}

/// A place read for a meeting.
pub struct Place {
    /// The map and its people, the trainer turned to the camera.
    pub scene: Scene,
    /// Whom the camera looks at.
    pub subject: Subject,
}

/// The game's part of the day over `zone` at the DS clock's `hour` ([`crate::plan::Plan::hour`]), under
/// the open sky; `None` in a room or a cave.
pub fn hour_outside<B: AsRef<[u8]>>(
    rom: &Rom<B>,
    zone: u32,
    season: Season,
    hour: u32,
) -> Result<Option<Daytime>, String> {
    let mut archives = Archives::open(rom)?;
    archives.season = season;
    Ok(archives.outdoors(zone).then(|| Daytime::of(season, hour)))
}

/// How much of the map is read: tiles west and east, north, and south of the player.
const REACH: (f32, f32, f32) = (40.0, 56.0, 18.0);
/// A trainer's NPC runs script 3000 + their id, the second of a pair 5000 + it.
const TRAINER_SCRIPTS: [u16; 2] = [3000, 5000];
/// Scripts of what lies about: an item's ball isn't who the player faces.
const ITEM_SCRIPTS: std::ops::Range<u16> = 7000..8000;
/// How far away somebody the player looks at may stand, and anybody else (tiles).
const AHEAD: i32 = 8;
const NEARBY: i32 = 6;
/// The movement code of someone who stands still, and the facing towards the camera.
const STILL: u16 = 14;
const SOUTH: u16 = 1;
/// The camera's places, first choice first: tiles south and tiles up. The first is the Leaders';
/// the steeper ones look over a wall or a tree in front, the last nearly as the game's own camera.
const CAMERAS: [(f32, f32); 4] = [(13.4, 4.6), (12.0, 6.8), (10.4, 9.0), (8.0, 11.0)];

/// Reads the place of `m` from the ROM. Whoever one of the story flags `set` hides isn't there.
pub fn read<B: AsRef<[u8]>>(rom: &Rom<B>, m: &Meeting, set: &[u16]) -> Result<Place, String> {
    let mut archives = Archives::open(rom)?;
    archives.season = m.season;
    let (x, z) = (m.at.0 as f32, m.at.1 as f32);
    let (side, north, south) = REACH;
    let lo = [x - side, z - north].map(|v| v * TILE_UNITS);
    let hi = [x + side, z + south].map(|v| v * TILE_UNITS);
    let mut scene = archives.around(m.zone, lo, hi)?;
    if scene.tile(m.at.0, m.at.1).is_none() {
        return Err(format!("zone {} has no map at ({}, {})", m.zone, m.at.0, m.at.1));
    }
    let mut zones: Vec<u32> = scene.blocks.iter().map(|b| b.zone).chain([m.zone]).collect();
    zones.sort_unstable();
    zones.dedup();
    let mut scripts = Vec::new();
    for zone in zones {
        // (a neighbour whose events can't be read has nobody in it; the place is still worth seeing)
        let Ok(events) = archives.events_of(zone) else { continue };
        for n in &events.npcs {
            let p = Person::of(zone, n);
            if p.is_there(set) && scene.tile(p.x, p.z).is_some() {
                scene.people.push(p);
                scripts.push(n.script);
            }
        }
    }
    let who = turn_to_camera(&mut scene, &scripts, m);
    let at = who.map_or(m.at, |i| (scene.people[i].x, scene.people[i].z));
    scene.scenery.extend(crate::landmarks::read(rom, &[m.zone])?);
    let floor = scene.ground_at(at.0 as f32 + 0.5, at.1 as f32 + 0.5).unwrap_or(0.0) / TILE_UNITS;
    let (away, up) = clear_camera(&scene.models(Default::default(), &[]), at, floor);
    Ok(Place { scene, subject: Subject { at, floor, away, up, somebody: who.is_some() } })
}

/// The tile in front of the player.
fn in_front(m: &Meeting) -> (i32, i32) {
    let (dx, dz) = way(m.facing);
    (m.at.0 + dx, m.at.1 + dz)
}

/// One step that way.
fn way(facing: u16) -> (i32, i32) {
    match facing {
        0 => (0, -1),
        2 => (-1, 0),
        3 => (1, 0),
        _ => (0, 1),
    }
}

/// Finds whom the player faces, turns them to the camera and has them stand still: their number
/// among the scene's people (`None`: nobody). `scripts` are the people's, in their order.
///
/// The trainer of the battle is known by their script; they have walked up to the player, or the
/// player to them, so they stand in front of the player if there is room. A visitor stands there
/// too. In a battle a story script starts, nobody is named: then it is whoever the player looks at,
/// or else the nearest.
fn turn_to_camera(scene: &mut Scene, scripts: &[u16], m: &Meeting) -> Option<usize> {
    let front = in_front(m);
    let named =
        scripts.iter().position(|s| TRAINER_SCRIPTS.iter().any(|t| s.checked_sub(*t) == Some(m.trainer)));
    let taken = |scene: &Scene| scene.people.iter().any(|p| (p.x, p.z) == front);
    let i = if let Some(model) = m.visitor {
        let at = if walkable(scene, front.0, front.1) && !taken(scene) { front } else { m.at };
        let id = u16::MAX;
        scene.people.push(Person {
            zone: m.zone,
            id,
            model,
            movement: STILL,
            facing: SOUTH,
            x: at.0,
            z: at.1,
            flag: 0,
        });
        scene.people.len() - 1
    } else if let Some(i) = named {
        if walkable(scene, front.0, front.1) && !taken(scene) {
            (scene.people[i].x, scene.people[i].z) = front;
        }
        i
    } else {
        whom_they_see(&scene.people, scripts, m)?
    };
    let p = &mut scene.people[i];
    (p.movement, p.facing) = (STILL, SOUTH);
    Some(i)
}

/// The nearest person the player looks at (a tile to either side counts), else the nearest at all.
fn whom_they_see(people: &[Person], scripts: &[u16], m: &Meeting) -> Option<usize> {
    let (dx, dz) = way(m.facing);
    let near = |ahead: bool| {
        let far = |p: &Person| {
            let (x, z) = (p.x - m.at.0, p.z - m.at.1);
            let (along, beside) = (x * dx + z * dz, (x * dz + z * dx).abs());
            let seen = if ahead {
                along > 0 && along <= AHEAD && beside <= 1
            } else {
                x.abs().max(z.abs()) <= NEARBY
            };
            seen.then_some(x * x + z * z)
        };
        let all = people.iter().zip(scripts).enumerate();
        all.filter(|(_, (_, s))| !ITEM_SCRIPTS.contains(s))
            .filter_map(|(i, (p, _))| Some((far(p)?, i)))
            .min()
            .map(|(_, i)| i)
    };
    near(true).or_else(|| near(false))
}

/// The first of [`CAMERAS`] that sees someone at `at` from their knees to their head (the last when
/// none does).
fn clear_camera(models: &[ModelInstance], at: (i32, i32), floor: f32) -> (f32, f32) {
    let (x, z) = (at.0 as f32 + 0.5, at.1 as f32 + 0.5);
    let world = |p: V3| p.map(|v| v * TILE_UNITS);
    let sees = |&(away, up): &(f32, f32)| {
        let eye = world([x, floor + up, z + away]);
        [0.4, 1.3].iter().all(|h| !hidden(models, eye, world([x, floor + h, z])))
    };
    CAMERAS.into_iter().find(sees).unwrap_or(CAMERAS[CAMERAS.len() - 1])
}

/// Does a triangle the camera would draw lie between `eye` and `target` (world units)?
fn hidden(models: &[ModelInstance], eye: V3, target: V3) -> bool {
    let ray = sub(target, eye);
    models.iter().any(|m| {
        let from = sub(eye, m.origin);
        m.model.meshes.iter().any(|mesh| {
            let cull = m.model.materials.get(mesh.material).map_or(Cull::None, |mat| mat.cull);
            // Rust note: `as_chunks::<3>()` views the list as fixed-size triples (plus the rest).
            cull != Cull::Both
                && mesh.indices.as_chunks::<3>().0.iter().any(|t| {
                    let [Some(&a), Some(&b), Some(&c)] = t.map(|i| mesh.positions.get(i as usize)) else {
                        return false;
                    };
                    crosses(from, ray, [a, b, c], cull)
                })
        })
    })
}

/// Does the ray `from` + t × `ray`, t in 0..1, go through the triangle's drawn side? (Möller and
/// Trumbore's sums. The last bit doesn't count: a person touches the floor they stand on.)
fn crosses(from: V3, ray: V3, [a, b, c]: [V3; 3], cull: Cull) -> bool {
    let (ab, ac) = (sub(b, a), sub(c, a));
    let p = cross(ray, ac);
    let det = dot(ab, p);
    // det > 0: the ray meets the front
    let drawn = match cull {
        Cull::Back => det > 0.0,
        Cull::Front => det < 0.0,
        _ => true,
    };
    if !drawn || det.abs() < 1e-6 {
        return false;
    }
    let s = sub(from, a);
    let u = dot(s, p) / det;
    let q = cross(s, ab);
    let v = dot(ray, q) / det;
    let t = dot(ac, q) / det;
    u >= 0.0 && v >= 0.0 && u + v <= 1.0 && t > 0.0 && t < 0.98
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Material, Mesh, Model, TileGrid, TileKind};
    use crate::scene::Block;
    use std::sync::Arc;

    const HERE: Meeting =
        Meeting { zone: 1, at: (10, 10), facing: 0, trainer: 40, visitor: None, season: Season::Spring };

    fn person(id: u16, x: i32, z: i32) -> Person {
        Person { zone: 1, id, model: 7, movement: 3, facing: 2, x, z, flag: 0 }
    }

    /// A field of grass with these people on it.
    fn field(people: Vec<Person>) -> Scene {
        let block = Block {
            zone: 1,
            bx: 0,
            bz: 0,
            map_file: 0,
            tiles: TileGrid::filled(32, 32, TileKind::Grass.tile()),
            heights: vec![0.0; 1024],
            surface: None,
            model: None,
        };
        Scene { blocks: vec![block], people, ..Scene::default() }
    }

    #[test]
    fn the_battles_trainer_stands_before_the_player_and_faces_the_camera() {
        let mut s = field(vec![person(0, 11, 10), person(1, 10, 4)]);
        assert_eq!(turn_to_camera(&mut s, &[1, 3040], &HERE), Some(1));
        let p = s.people[1];
        assert_eq!((p.x, p.z, p.movement, p.facing), (10, 9, STILL, SOUTH));
        // the second of a pair counts too, and with somebody in the way they stay where they are
        let mut s = field(vec![person(0, 10, 9), person(1, 10, 4)]);
        assert_eq!(turn_to_camera(&mut s, &[1, 5040], &HERE), Some(1));
        assert_eq!((s.people[1].x, s.people[1].z), (10, 4));
    }

    #[test]
    fn a_story_battles_trainer_is_whoever_the_player_looks_at() {
        // the nearer one is behind; the one ahead stands a tile to the side; a ball lies between
        let people = vec![person(0, 10, 11), person(1, 11, 6), person(2, 10, 9)];
        let scripts = [1, 2, 7001];
        assert_eq!(whom_they_see(&people, &scripts, &HERE), Some(1));
        let turned = Meeting { facing: 1, ..HERE };
        assert_eq!(whom_they_see(&people, &scripts, &turned), Some(0));
        // nobody ahead: the nearest; nobody near: nobody
        let left = Meeting { facing: 2, ..HERE };
        assert_eq!(whom_they_see(&people, &scripts, &left), Some(0));
        let far = Meeting { at: (28, 28), ..HERE };
        assert_eq!(whom_they_see(&people, &scripts, &far), None);
    }

    #[test]
    fn a_visitor_comes_from_no_events_file() {
        let mut s = field(vec![]);
        let m = Meeting { visitor: Some(240), ..HERE };
        assert_eq!(turn_to_camera(&mut s, &[], &m), Some(0));
        assert_eq!((s.people[0].model, s.people[0].x, s.people[0].z), (240, 10, 9));
        // at the map's edge there is no tile in front: where the player stands
        let mut s = field(vec![]);
        turn_to_camera(&mut s, &[], &Meeting { at: (10, 0), ..m });
        assert_eq!((s.people[0].x, s.people[0].z), (10, 0));
    }

    /// A wall `high` tiles high, 4 tiles south of the middle of tile (10, 10), seen from the south
    /// when `cull` says so.
    fn wall(high: f32, cull: Cull) -> Vec<ModelInstance> {
        let (z, top) = (14.5 * TILE_UNITS, high * TILE_UNITS);
        let mesh = Mesh {
            positions: vec![[0.0, 0.0, z], [512.0, 0.0, z], [512.0, top, z], [0.0, top, z]],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Mesh::default()
        };
        let model = Model {
            materials: vec![Material { cull, ..Material::default() }],
            meshes: vec![mesh],
            ..Model::default()
        };
        vec![ModelInstance { model: Arc::new(model), origin: [0.0; 3], params: Default::default() }]
    }

    #[test]
    fn the_camera_looks_over_what_stands_in_front() {
        assert_eq!(clear_camera(&[], (10, 10), 0.0), CAMERAS[0]);
        assert_eq!(clear_camera(&wall(1.0, Cull::Back), (10, 10), 0.0), CAMERAS[0]);
        assert_eq!(clear_camera(&wall(2.4, Cull::Back), (10, 10), 0.0), CAMERAS[1]);
        assert_eq!(clear_camera(&wall(40.0, Cull::Back), (10, 10), 0.0), CAMERAS[3]);
        // a room's near wall shows only its inside: the camera sees through its back
        assert_eq!(clear_camera(&wall(40.0, Cull::Front), (10, 10), 0.0), CAMERAS[0]);
    }
}
