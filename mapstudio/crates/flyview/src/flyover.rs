//! A flyover ready to play: a [`Plan`] over a [`Scene`], with the scene's people. It answers
//! what any frame needs: the map's models (uploaded once: [`Flyover::models`]), and per frame
//! the people as cards, the leaves as a sprite model, the camera and the drawing options
//! ([`Flyover::frame`]). Map Studio's `--flythrough` and the app's opening both draw through it,
//! so the PNG proofs of the one cover the other.
//!
//! ```no_run
//! # fn play(gl: &glow::Context, plan: flyview::plan::Plan, scene: flyview::scene::Scene,
//! #         lib: &flyview::gl::shaders::ShaderLibrary) -> Result<(), String> {
//! use flyview::gl::{GlScene, Layer, Target};
//! let mut fly = flyview::flyover::Flyover::new(plan, scene, |_model| None)?;
//! let shaders = fly.plan.shaders(lib)?;
//! let mut gpu = GlScene::default();
//! gpu.upload(gl, Layer::Models, &fly.models());
//! let size = (1920, 1080);
//! let f = fly.frame(1.5, size, |_, _| None, &[]);
//! gpu.set_cards(gl, &f.cards);
//! gpu.upload(gl, Layer::Sprites, &f.sprites);
//! let whole = [0, 0, size.0 as i32, size.1 as i32];
//! gpu.draw(gl, &f.camera, &shaders, &f.options, Target { viewport: whole, scissor: whole });
//! # Ok(()) }
//! ```

use crate::billboard::{billboard_cards, View};
use crate::crowd::{dir_of, Walker};
use crate::gl::{DrawOptions, GlCamera, ModelInstance, ObjectParams};
use crate::model::{PictureMesh, Texture};
use crate::people::{walkers, Crowd, Figure, Who};
use crate::plan::Plan;
use crate::scene::Scene;
use mapmodel::overworld::OverworldSprite;
use std::collections::HashMap;
use std::sync::Arc;

/// What one frame draws besides the map's models.
pub struct Frame {
    /// The people (and their shadows), for [`crate::gl::GlScene::set_cards`]: their corners are
    /// made again every frame (they turn to the camera), their pictures are the same `Arc`s
    /// every frame, so the GPU keeps them.
    pub cards: Vec<PictureMesh>,
    /// The moving effects ([`crate::effects::Effects::sprites`]) and the roof's drips, for
    /// [`crate::gl::Layer::Sprites`] (made again every frame).
    pub sprites: Vec<ModelInstance>,
    /// The camera.
    pub camera: GlCamera,
    /// Background, fog, sky.
    pub options: DrawOptions,
}

/// A plan, the scene it flies over and everyone in it.
pub struct Flyover {
    /// The plan.
    pub plan: Plan,
    /// The map (ground, models, the zones' people).
    pub scene: Scene,
    /// Everyone walking (the zones' people, then the plan's extras) and their frames.
    pub crowd: Crowd,
    /// The per-object shader values (the defaults).
    params: ObjectParams,
    /// The ground's colour by tile, for tinting people ([`Scene::shade_at`]), filled as needed.
    shades: HashMap<(i32, i32), [f32; 3]>,
    /// The stalactites' tips that drip (none when the roof has no `drips`).
    drips: Vec<crate::drips::Tip>,
}

impl Flyover {
    /// The scene's people and the plan's extras, each model's frames read once with
    /// `frames_of` (`None`: a model with no readable frames; [`Flyover::frame`] then asks for a
    /// still picture). Whoever the plan's `flags_set` hide is left out. Refuses an extra walker
    /// without walking frames.
    pub fn new(
        plan: Plan,
        mut scene: Scene,
        frames_of: impl FnMut(u16) -> Option<OverworldSprite>,
    ) -> Result<Flyover, String> {
        scene.people.retain(|p| p.is_there(&plan.flags_set));
        let crowd = Crowd::new(walkers(&scene.people, &plan.extras), scene.people.len(), frames_of)?;
        let drips = drip_tips(&plan, &scene);
        Ok(Flyover { plan, scene, crowd, params: ObjectParams::default(), shades: HashMap::new(), drips })
    }

    /// The tiles two or more of the drawn people stand on ([`crate::people::shared_tiles`]), for
    /// whoever makes the picture. Not one of [`Flyover::warnings`]: those refuse an opening, and a
    /// player's opening must play even when somebody is drawn twice.
    pub fn shared_tiles(&self) -> Vec<String> {
        if !self.plan.sprites {
            return Vec::new();
        }
        crate::people::shared_tiles(&self.scene.people)
    }

    /// The town's own walkers (the scene's people, as the crowd moves them), without the
    /// plan's extras: [`crate::people::walkers`] puts the scene's people first.
    pub fn town_walkers(&self) -> &[(Walker, f32)] {
        &self.crowd.walkers[..self.crowd.town]
    }

    /// The tiles extra walkers cross that people can't stand on, and forest scenery lying
    /// over the zones' own blocks ([`crate::scenery::overlaps`]), as warnings.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = self.crowd.path_warnings(&self.scene);
        if let Some(s) = &self.plan.scenery {
            out.extend(crate::scenery::overlaps(s, &self.scene.blocks));
        }
        out
    }

    /// The map's models in the world, without the plan's hidden materials (upload them once,
    /// to [`crate::gl::Layer::Models`]).
    pub fn models(&self) -> Vec<ModelInstance> {
        let mut all = self.scene.models(self.params, &self.plan.hide);
        self.plan.effects.models(&mut all, &self.scene, self.params);
        all
    }

    /// The frame `t` seconds in, for a picture `size` pixels wide and high, with `actors` (an
    /// opening's: [`crate::opening`]) among the town's people. `still(model, facing)` gives a
    /// picture for someone whose model has no frames (`None`: left out).
    pub fn frame(
        &mut self,
        t: f32,
        size: (u32, u32),
        still: impl FnMut(u16, u16) -> Option<Arc<Texture>>,
        actors: &[Figure],
    ) -> Frame {
        let plan = &self.plan;
        let (fwd, right, up) = plan.axes(t);
        let pose = plan.pose(t);
        let view = View { eye: pose.eye, fwd };
        // everyone, as cards turned to the eye: a few quads, made again every frame
        let mut figures = if !plan.sprites {
            Vec::new()
        } else if plan.people_move {
            self.crowd.at(t, &self.scene)
        } else {
            standing(&self.scene)
        };
        figures.extend_from_slice(actors);
        // each tile's colour, worked out once (a search through the block's triangles) at its
        // middle, so it doesn't change while someone crosses the tile
        let (scene, shades) = (&self.scene, &mut self.shades);
        let shade = |x: f32, z: f32| {
            let tile = (x.floor() as i32, z.floor() as i32);
            *shades.entry(tile).or_insert_with(|| scene.shade_at(tile.0 as f32 + 0.5, tile.1 as f32 + 0.5))
        };
        let people = self.crowd.pictures.dress(&figures, &view, scene, still, shade);
        let cards = billboard_cards(&people, &view, &self.scene);
        let view =
            crate::effects::SpriteView { t, eye: pose.eye, right, up, wind: plan.wind, season: plan.season };
        let mut sprites = plan.effects.sprites(&view, &self.scene, self.params);
        // the roof's drips after the effects: see-through too (Effects::sprites)
        if let Some(d) = plan.scenery.as_ref().and_then(|s| s.roof.as_ref()).and_then(|r| r.drips.as_ref()) {
            let m = crate::drips::drips_model(d, &self.drips, t, pose.eye, right, up);
            if !m.meshes.is_empty() {
                sprites.push(ModelInstance { model: Arc::new(m), origin: [0.0; 3], params: self.params });
            }
        }
        Frame { cards, sprites, camera: plan.camera(t, size), options: plan.draw_options(t, self.params) }
    }
}

/// The roof's dripping tips over the scene's blocks, each with the ground's height under it
/// (none without a roof with `drips`).
fn drip_tips(plan: &Plan, scene: &Scene) -> Vec<crate::drips::Tip> {
    let Some(roof) = plan.scenery.as_ref().and_then(|s| s.roof.as_ref()) else { return Vec::new() };
    let Some(d) = &roof.drips else { return Vec::new() };
    d.pick(&roof.drip_tips(&scene.blocks), |x, z| crate::ground::Ground::ground_at(scene, x, z))
}

/// The scene's people standing where the events put them, facing their first way (a plan with
/// `people_move` off). Their ids follow the crowd's (the scene's people come first in it).
fn standing(scene: &Scene) -> Vec<Figure> {
    scene
        .people
        .iter()
        .enumerate()
        .map(|(i, p)| Figure {
            id: Who::Crowd(i),
            model: p.model,
            x: p.x as f32,
            z: p.z as f32,
            dir: dir_of(p.facing),
            step: 0,
            lift: 0.0,
            aloft: None,
            run: false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Material, Mesh, Model, TileGrid, TileKind};
    use crate::people::Person;
    use crate::plan::Key;
    use crate::scene::Block;

    /// One grass block at height 4 (its model: a "ground" and a "wall" mesh) with one person,
    /// and a plan looking down at it.
    fn flyover(people_move: bool, hide: Vec<String>) -> Flyover {
        let mut model = Model::default();
        for (i, name) in ["ground", "wall"].into_iter().enumerate() {
            model.materials.push(Material { name: name.into(), ..Default::default() });
            model.meshes.push(Mesh { material: i, ..Default::default() });
        }
        let block = Block {
            zone: 1,
            bx: 0,
            bz: 0,
            map_file: 0,
            tiles: TileGrid::filled(32, 32, TileKind::Grass.tile()),
            heights: vec![4.0; 1024],
            surface: None,
            model: Some(model),
        };
        let person = Person { zone: 1, id: 0, model: 7, movement: 0, facing: 1, x: 3, z: 5, flag: 0 };
        let scene = Scene { blocks: vec![block], people: vec![person], ..Default::default() };
        let key = |t: f32| Key { t, eye: [16.0, 20.0, 40.0], look: [16.0, 0.0, 16.0], fov: None };
        let text = format!(
            r#"{{ "zones": [1], "duration": 2, "people_move": {people_move}, "hide": {hide:?}, "keys": [] }}"#
        );
        let mut plan = crate::plan::PlanFile::parse(&text).unwrap().settings().clone();
        plan.keys = vec![key(0.0), key(2.0)];
        Flyover::new(plan, scene, |_| None).unwrap()
    }

    fn pic() -> Arc<Texture> {
        Arc::new(Texture { name: "p".into(), width: 32, height: 32, rgba: vec![255; 32 * 32 * 4] })
    }

    #[test]
    fn a_frame_has_the_people_the_camera_and_the_options() {
        for people_move in [true, false] {
            let mut fly = flyover(people_move, Vec::new());
            assert_eq!(fly.models()[0].model.meshes.len(), 2);
            let f = fly.frame(1.0, (320, 180), |_, _| Some(pic()), &[]);
            assert!(f.sprites.is_empty(), "no leaves");
            assert_eq!(f.cards.len(), 2, "the one person and their shadow");
            // standing on its tile's ground, at the middle of the tile
            let bottom = f.cards[1].shape.positions()[0];
            assert_eq!(bottom[1], 4.0);
            assert_eq!(f.camera, fly.plan.camera(1.0, (320, 180)));
            assert_eq!(f.options.time, 1.0);
            // without any picture, no one is drawn
            assert!(fly.frame(1.0, (320, 180), |_, _| None, &[]).cards.is_empty());
        }
    }

    #[test]
    fn the_plans_hidden_materials_stay_out_of_the_models() {
        let fly = flyover(true, vec!["wall".into()]);
        let models = fly.models();
        assert_eq!(models[0].model.meshes.len(), 1);
        assert_eq!(models[0].origin, [0.0; 3]);
        assert!(fly.warnings().is_empty());
    }

    #[test]
    fn the_town_walkers_leave_out_the_extras() {
        let mut fly = flyover(true, Vec::new());
        let extra =
            crate::plan::Extra { model: 9, path: vec![[1.0, 1.0], [3.0, 1.0]], speed: 1.0, offset: 0.0 };
        fly.crowd.walkers.extend(crate::people::walkers(&[], &[extra]));
        assert_eq!(fly.crowd.walkers.len(), 2);
        assert_eq!(fly.town_walkers().len(), 1);
        assert_eq!(fly.town_walkers()[0].0.home, (3, 5));
    }

    /// Two characters swapped by the story on one tile: only the one whose flag is clear is
    /// drawn, and a plan that names no flag is warned about the pair.
    #[test]
    fn whoever_a_story_flag_hides_is_not_drawn() {
        let pair = |flags_set: Vec<u16>| {
            let one = flyover(true, Vec::new());
            let before = Person { flag: 0x2fb, ..one.scene.people[0] };
            let after = Person { id: 4, model: 8, flag: 0x2d1, ..before };
            let always = Person { id: 5, x: 9, flag: 0, ..before };
            let scene = Scene { people: vec![before, after, always], ..one.scene };
            Flyover::new(Plan { flags_set, ..one.plan }, scene, |_| None).unwrap()
        };
        let ids = |f: &Flyover| f.scene.people.iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(&pair(vec![0x2d1])), [0, 5], "before the battle");
        assert_eq!(ids(&pair(vec![0x2fb])), [4, 5], "after it");
        let mut fly = pair(vec![0x2d1]);
        assert!(fly.shared_tiles().is_empty());
        let drawn = fly.frame(0.0, (320, 180), |_, _| Some(pic()), &[]);
        assert_eq!(drawn.cards.len(), 4, "two people and their shadows");
        let both = pair(Vec::new());
        let said = both.shared_tiles();
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("tile (3, 5)") && said[0].contains("id 4 (hide flag 0x2d1)"), "{said:?}");
        // nobody drawn: nothing to say
        let mut unseen = pair(Vec::new());
        unseen.plan.sprites = false;
        assert!(unseen.shared_tiles().is_empty());
    }
}
