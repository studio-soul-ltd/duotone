//! An opening ready to play: a [`Timeline`] flown over its [`Scene`] with the town's people and
//! the timeline's actors. Per frame it gives what the GPU draws ([`Flyover::frame`]'s models,
//! camera and options) and the moment's [`Sample`] (cards to draw on top, the phase, where the
//! actors are). Map Studio's `--opening` renders through it; the app's opening (branch 3's
//! `duo_opening_*`) is meant to as well.
//!
//! ```no_run
//! # fn play(gl: &glow::Context, scene: flyview::scene::Scene,
//! #         lib: &flyview::gl::shaders::ShaderLibrary) -> Result<(), String> {
//! use flyview::gl::{GlScene, Layer, Target};
//! let timeline = flyview::timeline::Timeline::load("src/opening/opener.json".as_ref())?;
//! let mut opening = flyview::opening::Opening::new(timeline, scene, |_model| None)?;
//! let shaders = opening.fly.plan.shaders(lib)?;
//! let mut gpu = GlScene::default();
//! gpu.upload(gl, Layer::Models, &opening.fly.models());
//! let size = (1920, 1080);
//! let (f, sample) = opening.frame(2.0, size, None, |_, _| None);
//! gpu.set_cards(gl, &f.cards);
//! gpu.upload(gl, Layer::Sprites, &f.sprites);
//! let whole = [0, 0, size.0 as i32, size.1 as i32];
//! gpu.draw(gl, &f.camera, &shaders, &f.options, Target { viewport: whole, scissor: whole });
//! // then the cards on top: sample.cards (kind, opacity), their words from flyview::cards
//! # let _ = sample; Ok(()) }
//! ```

use crate::billboard::{card, View};
use crate::door::{SceneDoor, Swing};
use crate::flyover::{Flyover, Frame};
use crate::gl::{ModelInstance, ObjectParams};
use crate::model::{PictureMesh, Texture};
use crate::people::{foot_of, Figure};
use crate::ring::ring_card;
use crate::scene::Scene;
use crate::sprites::UNITS_PER_PIXEL;
use crate::timeline::{Pick, Role, Sample, Timeline};
use mapmodel::overworld::OverworldSprite;
use std::collections::HashMap;
use std::sync::Arc;

/// Where an actor shows in the picture (for the choice: what the player taps or highlights).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OnScreen {
    /// Its place in [`Timeline::actors`].
    pub index: usize,
    /// Its part.
    pub role: Role,
    /// The box round its picture, in pixels from the picture's top-left corner: left, top,
    /// width, height (it may reach past the picture's edges).
    pub rect: [f32; 4],
}

/// A timeline over its town.
pub struct Opening {
    /// The timeline.
    pub timeline: Timeline,
    /// The flight over the town (its plan is [`Timeline::plan`]).
    pub fly: Flyover,
    /// Who has the ring on the floor round them ([`crate::ring`]): the boy or the girl, set by
    /// the player's app while one is chosen in its new look. `None` (nobody) in Map Studio.
    pub ring: Option<Role>,
    /// The doors the timeline opens (its `doors`, in order): each taken out of the scene's
    /// doors and drawn here every frame.
    doors: Vec<SceneDoor>,
    /// Posed doors already made: (door, pose as swing and whole frame) → model.
    posed: HashMap<PoseKey, Option<Arc<crate::model::Model>>>,
}

/// A posed door's key: which of the opening's doors, and its pose (swing, whole frame; `None`
/// shut).
type PoseKey = (usize, Option<(Swing, u32)>);

/// Which of `doors` is nearest `at` (a tile), within a tile and a half of its middle.
fn door_near(doors: &[SceneDoor], blocks: &[crate::scene::Block], at: [f32; 2]) -> Option<usize> {
    let gap = |d: &SceneDoor| {
        let p = d.tile(blocks[d.block].origin());
        (p[0] - (at[0] + 0.5)).hypot(p[1] - (at[1] + 0.5))
    };
    (0..doors.len())
        .filter(|&i| gap(&doors[i]) <= 1.5)
        .min_by(|&a, &b| gap(&doors[a]).total_cmp(&gap(&doors[b])))
}

impl Opening {
    /// The timeline over `scene` (its zones), every model's frames read once with `frames_of`
    /// (the town's people and the actors), without the people the timeline leaves out.
    /// Refuses a timeline whose actors or extras stand or walk where people can't, or that
    /// leaves out someone the zones don't have, or whose actors or extras go where the town's
    /// people stand or wander ([`crate::crossings::town_problems`]).
    pub fn new(
        timeline: Timeline,
        scene: Scene,
        frames_of: impl FnMut(u16) -> Option<OverworldSprite>,
    ) -> Result<Opening, String> {
        Opening::build(timeline, scene, frames_of).map_err(|p| p.join("; "))
    }

    /// As [`Opening::new`], with every problem it finds as its own sentence (the ground, the
    /// extras' paths and the town's people are all looked at, so one fix doesn't uncover the
    /// next): what the event editor's "Opening" panel shows (`mapstudio --check-opening`).
    pub fn build(
        timeline: Timeline,
        mut scene: Scene,
        mut frames_of: impl FnMut(u16) -> Option<OverworldSprite>,
    ) -> Result<Opening, Vec<String>> {
        timeline.leave_out_of(&mut scene.people).map_err(|e| vec![e])?;
        let mut problems = timeline.ground_problems(&scene);
        // the doors it opens: taken out of the scene's (drawn shut there) and drawn here every
        // frame; a door opened twice is taken once
        let mut doors: Vec<SceneDoor> = Vec::new();
        for m in &timeline.doors {
            if m.close.is_some_and(|c| c < m.open) {
                problems.push(format!(
                    "the door at {:?} shuts ({:?}) before it opens ({})",
                    m.at, m.close, m.open
                ));
            }
            let d = match door_near(&scene.doors, &scene.blocks, m.at) {
                Some(i) => scene.doors.remove(i),
                None => match door_near(&doors, &scene.blocks, m.at) {
                    Some(i) => doors[i].clone(),
                    None => {
                        problems.push(format!("no building's door within a tile and a half of {:?}", m.at));
                        continue;
                    }
                },
            };
            doors.push(d);
        }
        // Rust note: `&mut frames_of` is itself a function that can be called many times, so
        // the flyover borrows it and we can still use it afterwards.
        let mut fly = match Flyover::new(timeline.plan().clone(), scene, &mut frames_of) {
            Ok(fly) => fly,
            Err(e) => {
                problems.push(e);
                return Err(problems);
            }
        };
        problems.extend(fly.warnings());
        problems.extend(crate::crossings::town_problems(&timeline, fly.town_walkers()));
        if !problems.is_empty() {
            return Err(problems);
        }
        for a in &timeline.actors {
            fly.crowd.pictures.load(a.model, &mut frames_of);
        }
        Ok(Opening { timeline, fly, ring: None, doors, posed: HashMap::new() })
    }

    /// The moment `t` seconds in (with the pick, if made) for a picture `size` pixels wide and
    /// high: what to draw, and the sample (cards, phase, actors). `still(model, facing)` gives a
    /// picture for a model without frames.
    pub fn frame(
        &mut self,
        t: f32,
        size: (u32, u32),
        pick: Option<Pick>,
        still: impl FnMut(u16, u16) -> Option<Arc<Texture>>,
    ) -> (Frame, Sample) {
        let sample = self.timeline.sample(t, pick);
        let actors: Vec<Figure> = sample.actors.iter().map(|a| a.figure).collect();
        let mut frame = self.fly.frame(t, size, still, &actors);
        for (i, (m, d)) in self.timeline.doors.iter().zip(&self.doors).enumerate() {
            let length = |s: Swing| d.kit.animation(s).map_or(0.0, |a| f32::from(a.frames));
            // whole frames, as the DS plays them (and each made once)
            let pose =
                m.pose(t, length(Swing::Open), length(Swing::Close)).map(|(s, f)| (s, f.floor() as u32));
            let model = self
                .posed
                .entry((i, pose))
                .or_insert_with(|| d.model(pose.map(|(s, f)| (s, f as f32))).map(Arc::new))
                .clone();
            if let Some(model) = model {
                let origin = self.fly.scene.blocks[d.block].origin();
                frame.sprites.push(ModelInstance { model, origin, params: ObjectParams::default() });
            }
        }
        frame.cards.extend(self.ring.and_then(|role| self.ring_round(role, &sample)));
        (frame, sample)
    }

    /// Where the eye is at `t`, for the cards that turn to it.
    fn view(&self, t: f32) -> View {
        View { eye: self.fly.plan.pose(t).eye, fwd: self.fly.plan.axes(t).0 }
    }

    /// The ring round `role`'s actor, on the ground also while they hop; `None` when nobody in
    /// the scene plays them, or their model has no frames (they aren't drawn either).
    fn ring_round(&self, role: Role, sample: &Sample) -> Option<PictureMesh> {
        // Rust note: `?` in a function that gives an `Option` returns `None` at once.
        let figure = &sample.actors.iter().find(|a| a.role == role)?.figure;
        let size = self.fly.crowd.pictures.size(figure.model)?;
        ring_card(role, foot_of(figure, &self.fly.scene), size, &self.view(sample.t))
    }

    /// Where each actor of `sample` shows in a picture `size` pixels wide and high: the box round
    /// its card as [`Flyover::frame`] stands it (its first frame's size, on the ground, turned to
    /// the eye). An actor wholly or partly behind the camera, or whose model has no frames (not
    /// drawn without a still picture), is left out.
    pub fn on_screen(&self, sample: &Sample, size: (u32, u32)) -> Vec<OnScreen> {
        let plan = &self.fly.plan;
        let camera = plan.camera(sample.t, size);
        let view = self.view(sample.t);
        let (w, h) = (size.0 as f32, size.1 as f32);
        let mut out = Vec::new();
        for a in &sample.actors {
            let f = &a.figure;
            // an actor without frames isn't drawn by the app (it has no still pictures)
            let Some((pw, ph)) = self.fly.crowd.pictures.size(f.model) else { continue };
            let foot = foot_of(f, &self.fly.scene);
            let corners =
                card(foot, f.rise(), pw as f32 * UNITS_PER_PIXEL, ph as f32 * UNITS_PER_PIXEL, &view);
            // Rust note: collecting `Option`s into `Option<Vec<_>>` gives `None` if any is `None`.
            let Some(points) = corners.iter().map(|&c| camera.project(c)).collect::<Option<Vec<_>>>() else {
                continue;
            };
            // normalised device coordinates (-1..1, y up) → pixels from the top-left
            let xs = points.iter().map(|p| (p[0] + 1.0) * 0.5 * w);
            let ys = points.iter().map(|p| (1.0 - p[1]) * 0.5 * h);
            let (left, right) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
            let (top, bottom) = ys.fold((f32::MAX, f32::MIN), |(lo, hi), y| (lo.min(y), hi.max(y)));
            out.push(OnScreen {
                index: a.index,
                role: a.role,
                rect: [left, top, right - left, bottom - top],
            });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Material, Mesh, Model, TileGrid, TileKind, TILE_UNITS};
    use crate::people::Person;
    use crate::scene::Block;

    fn scene() -> Scene {
        let mut model = Model::default();
        model.materials.push(Material::default());
        model.meshes.push(Mesh::default());
        let block = Block {
            zone: 1,
            bx: 0,
            bz: 0,
            map_file: 0,
            tiles: TileGrid::filled(32, 32, TileKind::Floor.tile()),
            heights: vec![0.0; 1024],
            surface: None,
            model: Some(model),
        };
        Scene { blocks: vec![block], ..Default::default() }
    }

    const OPENER: &str = r#"{
      "format": 1, "kind": "opener", "duration": 3, "zones": [1],
      "camera": { "keys": [ { "t": 0, "eye": [4, 8, 20], "look": [4, 0, 4] },
                            { "t": 3, "eye": [6, 4, 12], "look": [5, 0, 5] } ] },
      "actors": [ { "id": "a", "role": "boy", "model": 9, "at": [4, 4],
                    "moves": [ { "t": 0.5, "do": "walk", "path": [[4, 6]] } ] },
                  { "id": "b", "role": "girl", "model": 10, "at": [6, 4] } ],
      "cards": [ { "t": 1, "for": 1.5, "kind": "logo" } ]
    }"#;

    /// A walking sheet of 12 blank 32 × 32 frames, for any model.
    fn frames(_model: u16) -> Option<OverworldSprite> {
        let t = mapmodel::Texture {
            name: String::new(),
            palette_name: None,
            width: 32,
            height: 32,
            format: 7,
            rgba: vec![255; 32 * 32 * 4],
        };
        Some(OverworldSprite { kind: 0, frames: vec![t; 12] })
    }

    fn pic() -> Arc<Texture> {
        Arc::new(Texture { name: "p".into(), width: 16, height: 16, rgba: vec![255; 16 * 16 * 4] })
    }

    #[test]
    fn a_frame_draws_the_actors_and_samples_the_cards() {
        let t = Timeline::parse(OPENER).unwrap();
        let mut o = Opening::new(t, scene(), |_| None).unwrap();
        let (f, s) = o.frame(1.5, (320, 180), None, |_, _| Some(pic()));
        // two actors: a card and a shadow each
        assert_eq!(f.cards.len(), 4);
        assert_eq!(s.cards.len(), 1);
        assert_eq!(f.camera, o.fly.plan.camera(1.5, (320, 180)));
    }

    #[test]
    fn the_same_file_gives_the_same_frames() {
        let run = || {
            let mut o = Opening::new(Timeline::parse(OPENER).unwrap(), scene(), |_| None).unwrap();
            (0..30)
                .map(|i| {
                    let (f, s) = o.frame(i as f32 * 0.1, (64, 36), None, |_, _| Some(pic()));
                    (f.cards.iter().map(|x| x.shape).collect::<Vec<_>>(), f.cards.len(), s, f.camera)
                })
                .collect::<Vec<_>>()
        };
        assert!(run() == run());
    }

    #[test]
    fn build_says_every_problem_on_its_own() {
        let mut t = Timeline::parse(OPENER).unwrap();
        t.actors[0].at = [40.0, 4.0];
        t.actors[1].at = [41.0, 4.0];
        let p = Opening::build(t, scene(), |_| None).err().unwrap();
        // both actors are named (a's walk, off the town too, adds its own lines)
        assert!(p[0].starts_with("a: stands on tile (40, 4)"), "{p:?}");
        assert!(p.last().unwrap().starts_with("b: stands on tile (41, 4)"), "{p:?}");
    }

    #[test]
    fn the_actors_boxes_are_where_the_camera_sees_them() {
        // without frames an actor isn't drawn, so it has no box
        let mut bare = Opening::new(Timeline::parse(OPENER).unwrap(), scene(), |_| None).unwrap();
        let (_, s) = bare.frame(0.0, (320, 180), None, |_, _| None);
        assert!(bare.on_screen(&s, (320, 180)).is_empty());
        let mut o = Opening::new(Timeline::parse(OPENER).unwrap(), scene(), frames).unwrap();
        let (_, s) = o.frame(0.0, (320, 180), None, |_, _| None);
        let boxes = o.on_screen(&s, (320, 180));
        assert_eq!(boxes.len(), 2);
        let (a, b) = (boxes[0], boxes[1]);
        assert_eq!((a.index, a.role, b.role), (0, Role::Boy, Role::Girl));
        // the boy's box is centred across on his foot (tile 4 is drawn at its middle, 4.5), the
        // girl (tile 6) is to his right
        let cam = o.fly.plan.camera(0.0, (320, 180));
        let foot = cam.project([4.5 * TILE_UNITS, 0.0, 4.5 * TILE_UNITS]).unwrap();
        let mid = |r: [f32; 4]| r[0] + r[2] / 2.0;
        assert!((mid(a.rect) - (foot[0] + 1.0) * 160.0).abs() < 0.5, "{a:?}");
        assert!(mid(b.rect) > mid(a.rect) + 5.0, "{b:?}");
        for r in [a.rect, b.rect] {
            assert!(r[2] > 2.0 && r[3] > 2.0 && r[0] >= 0.0 && r[1] >= 0.0 && r[0] + r[2] <= 320.0, "{r:?}");
        }
        // twice the picture's size: twice the box
        let big = o.on_screen(&s, (640, 360));
        assert!((big[0].rect[2] - 2.0 * a.rect[2]).abs() < 0.01);
    }

    #[test]
    fn the_ring_is_one_more_card_round_the_one_who_is_chosen() {
        let mut o = Opening::new(Timeline::parse(OPENER).unwrap(), scene(), frames).unwrap();
        let size = (1280, 720);
        // (what tells two cards apart: whose picture it is, and where it stands)
        let cards = |o: &mut Opening| -> Vec<_> {
            let (f, _) = o.frame(0.0, size, None, |_, _| None);
            f.cards.iter().map(|c| (Arc::as_ptr(&c.pic), c.shape)).collect()
        };
        let without = cards(&mut o);
        let mut pictures = Vec::new();
        for role in [Role::Boy, Role::Girl] {
            o.ring = Some(role);
            let with = cards(&mut o);
            assert_eq!(with[..without.len()], without[..], "{role:?}: nobody else is drawn differently");
            assert_eq!(with.len(), without.len() + 1, "{role:?}");
            let (pic, ring) = with[without.len()];
            pictures.push(pic);
            // round their feet as the picture shows them, and wider than they are
            let (_, s) = o.frame(0.0, size, None, |_, _| None);
            let boxes = o.on_screen(&s, size);
            let w = boxes.iter().find(|b| b.role == role).unwrap().rect[2];
            let camera = o.fly.plan.camera(0.0, size);
            let on_screen = |at: [f32; 3]| {
                let p = camera.project(at).unwrap();
                [(p[0] + 1.0) * 640.0, (1.0 - p[1]) * 360.0]
            };
            let seen = |k: usize| on_screen(ring.positions()[k]);
            let middle = seen(4);
            // Their feet, on the middle line of their card. Not measured on their box: the card is
            // turned to the eye, so one side of it is nearer, looks bigger, and moves the box a few
            // pixels to that side and down.
            let tile = if role == Role::Boy { 4.5 } else { 6.5 };
            let foot = [tile * TILE_UNITS, 0.0, 4.5 * TILE_UNITS];
            let side = 32.0 * UNITS_PER_PIXEL;
            let corners = card(foot, 0.0, side, side, &o.view(0.0));
            let feet = on_screen([foot[0], (corners[3][1] - corners[0][1]) * crate::ring::FEET_UP, foot[2]]);
            // (it lies a little over the floor: two pixels here)
            let off = [middle[0] - feet[0], middle[1] - feet[1]];
            assert!(off[0].abs() < 1.0 && off[1].abs() < 2.5, "{role:?}: {middle:?} for {feet:?}");
            assert!(seen(5)[0] - seen(3)[0] > w * 0.8, "{role:?}");
        }
        assert_ne!(pictures[0], pictures[1], "each has their own colours");
        // nobody to be round: none
        o.ring = Some(Role::Pokemon);
        assert_eq!(cards(&mut o).len(), without.len());
        let mut bare = Opening::new(Timeline::parse(OPENER).unwrap(), scene(), |_| None).unwrap();
        bare.ring = Some(Role::Boy);
        assert!(cards(&mut bare).is_empty());
    }

    /// The project's openings over the town as the app reads it: the ROM's bytes alone, people's
    /// pictures through [`crate::sprites::RomSprites`] (Map Studio's own test goes through its
    /// map source). The built `build/Duotone.nds` when there is one (the app holds that ROM, with
    /// the project's own map edits), else the user's base ROM; skipped without either.
    #[test]
    fn the_projects_openings_play_from_the_rom_alone() {
        let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../build/Duotone.nds");
        let Some(path) = built.is_file().then_some(built).or_else(ndsfs::default_rom_path) else {
            eprintln!("no ROM: skipped");
            return;
        };
        eprintln!("ROM: {}", path.display());
        let bytes = std::fs::read(path).unwrap();
        let rom = ndsfs::Rom::from_bytes(&bytes[..]).unwrap();
        let sprites = crate::sprites::RomSprites::read(&rom).unwrap();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src/opening");
        // the public export publishes these crates but not the opening files
        if !dir.is_dir() {
            eprintln!("no src/opening: skipped");
            return;
        }
        // the two openings fly over the same town: their scenery is the same (pasted in both
        // files; nothing else keeps them in step)
        let scenery = |name: &str| Timeline::load(&dir.join(name)).unwrap().plan().scenery.clone();
        assert_eq!(scenery("prologue.json"), scenery("opener.json"), "the openings' scenery differs");
        for name in ["prologue.json", "opener.json"] {
            let t = Timeline::load(&dir.join(name)).unwrap();
            let scene = Scene::read_plan(&rom, t.plan()).unwrap();
            // the scenery: the mountains' ring, what the forest blocks keep (map 9's signs), the
            // terraces, the woods' one kind of tree (map 281's), and the bed under the ponds, from
            // the ROM
            assert_eq!(scene.scenery.len(), 5, "{name}: ring, forest, terraces, trees, water floor");
            assert_eq!(
                scene.scenery.iter().filter(|m| crate::water::is_floor(m)).count(),
                1,
                "{name}: one water floor"
            );
            let tris = crate::scenery::triangles(&scene.scenery);
            eprintln!("{name}: scenery {tris} triangles");
            assert!((52_000..64_000).contains(&tris), "{name}: {tris}");
            let mut o = Opening::new(t, scene, |m| sprites.frames(m)).unwrap();
            // every actor's model has its frames (the heroes and Rosa's Pokémon)
            for a in &o.timeline.actors {
                assert!(o.fly.crowd.pictures.sheet(a.model).is_some(), "{name}: {} has no frames", a.id);
            }
            // at the camera's resting key the boy and the girl are on screen
            let rest = o.timeline.camera.keys.last().unwrap().t;
            let (f, s) = o.frame(rest, (1280, 720), None, |_, _| None);
            assert!(!f.cards.is_empty());
            let boxes = o.on_screen(&s, (1280, 720));
            for role in [Role::Boy, Role::Girl] {
                let b =
                    boxes.iter().find(|b| b.role == role).unwrap_or_else(|| panic!("{name}: no {role:?}"));
                let [x, y, w, h] = b.rect;
                assert!(
                    x >= 0.0 && y >= 0.0 && x + w <= 1280.0 && y + h <= 720.0 && w > 4.0,
                    "{name}: {b:?}"
                );
            }
        }
    }

    /// Two of the town's people on one tile never cost a player the opening: it plays, and the
    /// editor is told ([`Flyover::shared_tiles`]).
    #[test]
    fn a_shared_tile_does_not_refuse_the_opening() {
        let mut town = scene();
        let one = Person { zone: 1, id: 0, model: 7, movement: 14, facing: 1, x: 20, z: 20, flag: 1 };
        town.people = vec![one, Person { id: 1, flag: 2, ..one }];
        let o = Opening::build(Timeline::parse(OPENER).unwrap(), town, frames).unwrap();
        assert_eq!(o.fly.scene.people.len(), 2);
        assert_eq!(o.fly.shared_tiles().len(), 1);
    }

    #[test]
    fn actors_must_stand_on_the_town() {
        let mut t = Timeline::parse(OPENER).unwrap();
        t.actors[1].at = [40.0, 4.0];
        let e = Opening::new(t, scene(), |_| None).err().unwrap();
        assert!(e.contains("b: stands on tile (40, 4)"), "{e}");
    }
}
