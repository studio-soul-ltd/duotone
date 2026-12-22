//! A flight's effects in one place: everything drawn or done on top of the map and its people
//! (the leaves, the wind's gusts, dust, the Unown swarm, the battle pictures, the mist, the
//! shakes, the floating camera, the repainted, swaying and grass-bladed map). A flythrough plan
//! ([`crate::plan::Plan`]) and an opening's timeline ([`crate::timeline::Timeline`]) each hold
//! one [`Effects`], read from the file's `effects` object:
//!
//! ```json
//! "effects": {
//!   "leaves":   { "count": 300, "span": 40 },
//!   "gusts":    { "count": 40 },
//!   "dust":     { "count": 320 },
//!   "unown":    { "size": 0.5, "keys": [ { "t": 0, "speed": 1, "spread": 1 } ] },
//!   "battlers": [ { "species": 483, "at": [64.5, 86.5], "height": 5.5 } ],
//!   "mist":     [ { "t": 0, "fog": [5, 30] } ],
//!   "shakes":   [ { "t": 4, "for": 1, "strength": 0.3 } ],
//!   "float":    { "bank": 0.3, "max_bank": 15 },
//!   "repaint":  [ { "material": "tree", "rows": [16, 32], "from": [0, 16] } ],
//!   "sway":     [ { "material": "tree", "reach": 2 } ],
//!   "grass":    { }
//! }
//! ```
//!
//! Every field is optional (left out = not drawn) and an unknown one is refused. The fields'
//! own meaning is their module's: [`crate::leaves`], [`crate::gusts`], [`crate::dust`],
//! [`crate::swarm`], [`crate::battle_cards`], [`crate::camera_fx`] (mist, shakes, float),
//! [`crate::repaint`], [`crate::sway`], [`crate::grass`].
//!
//! **Adding an effect** is one field here and its lines in [`Effects::problems`] and in
//! [`Effects::models`] (it changes the map's models, made once) or [`Effects::sprites`] (it is
//! made again every frame); the camera's ([`crate::plan::Plan::pose`]) and the drawing options'
//! ([`crate::plan::Plan::draw_options`]) read their fields there. Nothing else copies them.

use crate::gl::{ModelInstance, ObjectParams};
use crate::model::Model;
use crate::scene::Scene;
use crate::season::Season;
use crate::vec3::V3;
use serde::Deserialize;
use std::sync::Arc;

/// A flight's effects (see the module's notes for the file).
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    /// Leaves blowing through the air with the wind ([`crate::leaves::Leaves`]).
    #[serde(default)]
    pub leaves: Option<crate::leaves::Leaves>,
    /// The wind made visible: pale wisps streaking past ([`crate::gusts::Gusts`]).
    #[serde(default)]
    pub gusts: Option<crate::gusts::Gusts>,
    /// Dust hanging in the air, glinting ([`crate::dust::Dust`]).
    #[serde(default)]
    pub dust: Option<crate::dust::Dust>,
    /// Unown streaming round the zones' swarm rings, at a pace that changes over time
    /// ([`crate::swarm::Unown`]; none = not drawn, also when the ROM has no rings for these
    /// zones).
    #[serde(default)]
    pub unown: Option<crate::swarm::Unown>,
    /// Pokémon standing as their battle pictures, animated ([`crate::battle_cards`]; the
    /// readers add the animations: [`crate::scene::Scene::add_battlers`]).
    #[serde(default)]
    pub battlers: Vec<crate::battle_cards::BattleCard>,
    /// The fog's range over time (mist rolling in and clearing: [`crate::camera_fx::MistKey`]);
    /// none = the plan's `fog` throughout.
    #[serde(default)]
    pub mist: Vec<crate::camera_fx::MistKey>,
    /// The camera's shakes ([`crate::camera_fx::Shake`]: `t`, `for`, `strength` in tiles).
    #[serde(default)]
    pub shakes: Vec<crate::camera_fx::Shake>,
    /// The camera flown like something floating ([`crate::camera_fx::Float`]: it leans into
    /// its turns, bobs and drifts); none = on rails.
    #[serde(default)]
    pub float: Option<crate::camera_fx::Float>,
    /// Rows of the map's pictures repainted in the flight ([`crate::repaint`]: the trees'
    /// shadowed lower halves).
    #[serde(default)]
    pub repaint: Vec<crate::repaint::Repaint>,
    /// Materials bending in the wind ([`crate::sway`]).
    #[serde(default)]
    pub sway: Vec<crate::sway::Sway>,
    /// Tall grass drawn as blades ([`crate::grass`]).
    #[serde(default)]
    pub grass: Option<crate::grass::Grass>,
}

/// Where a frame's moving effects are drawn from: the moment, the camera and the weather.
#[derive(Clone, Copy, Debug)]
pub struct SpriteView {
    /// Seconds into the flight.
    pub t: f32,
    /// The camera's place (world units).
    pub eye: V3,
    /// The camera's right and up axes (camera-facing quads lie along them).
    pub right: V3,
    /// See [`SpriteView::right`].
    pub up: V3,
    /// Where the wind blows, degrees (the plan's `wind`).
    pub wind: f32,
    /// The season drawn (the leaves' kinds).
    pub season: Season,
}

impl Effects {
    /// Everything wrong with the effects, as sentences (empty = fine).
    pub fn problems(&self) -> Vec<String> {
        // Rust note: `Option::iter()` gives zero or one item, so `flat_map` over it runs the
        // check only when the effect is there.
        let mut out: Vec<String> = Vec::new();
        out.extend(self.unown.iter().flat_map(crate::swarm::Unown::problems));
        out.extend(self.battlers.iter().flat_map(crate::battle_cards::BattleCard::problems));
        out.extend(crate::repaint::problems(&self.repaint));
        out.extend(crate::camera_fx::problems(&self.mist, &self.shakes));
        out.extend(self.float.iter().flat_map(crate::camera_fx::Float::problems));
        out.extend(self.gusts.iter().flat_map(crate::gusts::Gusts::problems));
        out.extend(self.dust.iter().flat_map(crate::dust::Dust::problems));
        out.extend(crate::sway::problems(&self.sway));
        out.extend(self.grass.iter().flat_map(crate::grass::Grass::problems));
        out
    }

    /// The map's models (`all`, made once) changed by the effects that change the map: the
    /// repainted rows, the swaying materials, then the grass's blades added as one more model.
    pub fn models(&self, all: &mut Vec<ModelInstance>, scene: &Scene, params: ObjectParams) {
        if !self.repaint.is_empty() {
            for m in all.iter_mut() {
                m.model = Arc::new(crate::repaint::repainted(&m.model, &self.repaint));
            }
        }
        if !self.sway.is_empty() {
            for m in all.iter_mut() {
                m.model = Arc::new(crate::sway::swaying(&m.model, &self.sway));
            }
        }
        if let Some(blades) = self.grass.as_ref().and_then(|g| crate::grass::grass_model(g, scene)) {
            all.push(ModelInstance { model: Arc::new(blades), origin: [0.0; 3], params });
        }
    }

    /// The moving effects at `view`, as models to draw over the map, in drawing order: the
    /// solid ones first (leaves, gusts, battle pictures, Unown), the see-through ones last (the
    /// dust: they write no depth, so whatever is drawn after them would cover the motes in front
    /// of it). A caller adding more see-through sprites (the roof's drips) puts them after these.
    pub fn sprites(&self, view: &SpriteView, scene: &Scene, params: ObjectParams) -> Vec<ModelInstance> {
        let SpriteView { t, eye, right, up, wind, season } = *view;
        let mut out = Vec::new();
        let mut put = |m: Model| {
            if !m.meshes.is_empty() {
                out.push(ModelInstance { model: Arc::new(m), origin: [0.0; 3], params });
            }
        };
        if let Some(l) = &self.leaves {
            put(crate::leaves::leaves_model(l, season, t, eye, right, up, wind.to_radians()));
        }
        if let Some(g) = &self.gusts {
            put(crate::gusts::gusts_model(g, t, eye, wind.to_radians()));
        }
        if !self.battlers.is_empty() {
            let ground = |x, z| crate::ground::Ground::ground_at(scene, x, z);
            put(crate::battle_cards::cards_model(&self.battlers, &scene.battlers, t, right, ground));
        }
        if let Some(u) = &self.unown {
            put(crate::swarm::unown_model(u, &scene.swarm, t, eye, right, up));
        }
        // see-through, last
        if let Some(d) = &self.dust {
            put(crate::dust::dust_model(d, t, eye, right, up));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_is_optional_and_a_typo_is_refused() {
        let e: Effects = serde_json::from_str("{}").unwrap();
        assert_eq!(e, Effects::default());
        assert!(e.problems().is_empty());
        let bad = serde_json::from_str::<Effects>(r#"{"leafs": {}}"#).unwrap_err().to_string();
        assert!(bad.contains("leafs"), "{bad}");
    }

    #[test]
    fn the_problems_of_every_effect_come_back() {
        let e: Effects = serde_json::from_str(
            r#"{"dust": {"heights": [3, 1]}, "shakes": [{"t": 1, "for": 0, "strength": 1}]}"#,
        )
        .unwrap();
        assert_eq!(e.problems().len(), 2, "{:?}", e.problems());
    }

    #[test]
    fn no_effects_draw_nothing() {
        let view = SpriteView {
            t: 1.0,
            eye: [0.0; 3],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            wind: 0.0,
            season: Season::Spring,
        };
        let e = Effects::default();
        assert!(e.sprites(&view, &Scene::default(), ObjectParams::default()).is_empty());
        let mut models = Vec::new();
        e.models(&mut models, &Scene::default(), ObjectParams::default());
        assert!(models.is_empty());
    }
}
