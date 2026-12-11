//! Buildings' doors. The game draws a door as a model of its own from the building's pack
//! (the descriptor names it: [`mapfmt::PackEntry::door_at`]), so a building alone has a dark
//! hole where its door goes; the door opens and closes with its two bone animations (the
//! descriptor's BCA0 files, `…_op` and `…_cl`: the Pokémon Center's two panels swing apart, a
//! house's door swings in; [`mapmodel::bca`]).
//!
//! The readers list every door in [`crate::scene::Scene::doors`], apart from its building's
//! model, and [`crate::scene::Scene::models`] draws each shut ([`DoorKit::shut`]). An opening
//! that opens one ([`crate::timeline::DoorMove`]) takes it out of that list and draws it posed
//! every frame.

use crate::model::{building_model, Model, BLOCK_TILES, TILE_UNITS};
use crate::scene::Spot;
use mapfmt::{BuildingPack, PackEntry};
use mapmodel::bca::{read_bca, BoneAnimation};
use std::sync::Arc;

/// The door animations' pace: frames a second (each is 8 frames: about a quarter of a second).
pub const DOOR_FPS: f32 = 30.0;

/// Which of a door's two animations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Swing {
    /// Opening (`…_op`).
    Open,
    /// Closing (`…_cl`).
    Close,
}

/// What draws one kind of door: its model, its pack's textures, where it stands on its
/// building, and its animations.
#[derive(Debug)]
pub struct DoorKit {
    /// The door shut, in the building's own units (made once: every building of the kind
    /// draws it).
    pub shut: Option<Arc<Model>>,
    /// The door's NSBMD.
    pub model: Vec<u8>,
    /// Its pack's texture file (BTX0), shared by the pack's doors.
    pub textures: Option<Arc<Vec<u8>>>,
    /// Where it stands in the building's own units (across, south).
    pub at: [f32; 2],
    /// Opening.
    pub open: Option<BoneAnimation>,
    /// Closing.
    pub close: Option<BoneAnimation>,
}

impl DoorKit {
    /// `building`'s door from its `pack` (`None`: it has none, or the pack lacks the door).
    pub fn read(
        building: &PackEntry,
        pack: &BuildingPack,
        textures: Option<Arc<Vec<u8>>>,
    ) -> Option<DoorKit> {
        let (id, at) = building.door_at()?;
        let door = pack.find(id)?;
        let mut kit =
            DoorKit { shut: None, model: door.model.clone(), textures, at, open: None, close: None };
        for (_, bytes) in door.animations().into_iter().filter(|(st, _)| st == "BCA0") {
            for a in read_bca(bytes).unwrap_or_default() {
                // the game's names end in _op / _cl (door_pc_op, door_op, ...)
                if a.name.ends_with("_op") {
                    kit.open = Some(a);
                } else if a.name.ends_with("_cl") {
                    kit.close = Some(a);
                }
            }
        }
        kit.shut = kit.model(None).map(Arc::new);
        Some(kit)
    }

    /// The door in the building's own units, shut (`pose` `None`) or at a frame of one of its
    /// animations.
    pub fn model(&self, pose: Option<(Swing, f32)>) -> Option<Model> {
        let textures = self.textures.as_deref().map(Vec::as_slice);
        let anim = pose.and_then(|(s, f)| self.animation(s).map(|a| (a, f)));
        let (m, t) = match anim {
            Some((a, frame)) => {
                let posed = |rest: &[mapmodel::math::Mat4]| a.pose(rest, f64::from(frame));
                mapmodel::load_map_model_posed(&self.model, textures, &posed).ok()?
            }
            None => mapmodel::load_map_model(&self.model, textures).ok()?,
        };
        let mut door = building_model(m, t);
        for p in door.meshes.iter_mut().flat_map(|mesh| mesh.positions.iter_mut()) {
            *p = [p[0] + self.at[0], p[1], p[2] + self.at[1]];
        }
        Some(door)
    }

    /// One of its animations.
    pub fn animation(&self, swing: Swing) -> Option<&BoneAnimation> {
        match swing {
            Swing::Open => self.open.as_ref(),
            Swing::Close => self.close.as_ref(),
        }
    }
}

/// A door in a scene: its building's spot in block `block`, and its kit.
#[derive(Clone, Debug)]
pub struct SceneDoor {
    /// Index into [`crate::scene::Scene::blocks`].
    pub block: usize,
    /// Its building's spot (block-centred).
    pub spot: Spot,
    /// What draws it.
    pub kit: Arc<DoorKit>,
}

impl SceneDoor {
    /// Where its middle is in the block model's units (block corner = 0).
    pub fn in_block(&self) -> [f32; 3] {
        let half = BLOCK_TILES as f32 * TILE_UNITS / 2.0;
        let p = self.spot.place([self.kit.at[0], 0.0, self.kit.at[1]]);
        [p[0] + half, p[1], p[2] + half]
    }

    /// Its tile (with fractions) in the world, given its block's origin.
    pub fn tile(&self, block_origin: [f32; 3]) -> [f32; 2] {
        let p = self.in_block();
        [(block_origin[0] + p[0]) / TILE_UNITS, (block_origin[2] + p[2]) / TILE_UNITS]
    }

    /// The door posed (see [`DoorKit::model`]) in block-model units (draw it at the block's
    /// origin).
    pub fn model(&self, pose: Option<(Swing, f32)>) -> Option<Model> {
        match pose {
            None => self.shut(),
            Some(_) => Some(self.placed(&self.kit.model(pose)?)),
        }
    }

    /// The door shut, in block-model units.
    pub fn shut(&self) -> Option<Model> {
        Some(self.placed(self.kit.shut.as_deref()?))
    }

    fn placed(&self, door: &Model) -> Model {
        let mut out = Model::default();
        self.spot.draw_into(&mut out, door);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kit(at: [f32; 2]) -> Arc<DoorKit> {
        Arc::new(DoorKit { shut: None, model: Vec::new(), textures: None, at, open: None, close: None })
    }

    #[test]
    fn a_door_stands_at_its_offset_on_the_building() {
        // building in the block's middle, unturned; door 15 units south of it
        let d = SceneDoor { block: 0, spot: Spot { x: 0, y: 0, z: 0, rotation: 0 }, kit: kit([0.0, 15.0]) };
        let half = BLOCK_TILES as f32 * TILE_UNITS / 2.0;
        assert_eq!(d.in_block(), [half, 0.0, half + 15.0]);
        assert_eq!(d.tile([512.0, 0.0, 0.0]), [(512.0 + half) / 16.0, (half + 15.0) / 16.0]);
    }
}
