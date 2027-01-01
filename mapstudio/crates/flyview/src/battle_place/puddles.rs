//! The puddles that rain leaves on a battle place's floor: each a flat card, on which the shader
//! (`PUDDLE` in `shaders/battle_place_object.glsl`) draws the water in the floor's own big pixels
//! and few tones, with a faint reflection ([`crate::gl::DrawOptions::mirror`]).

use std::sync::Arc;

use super::{Moment, Surface, Weather};
use crate::gl::{ModelInstance, ObjectParams};
use crate::model::{Material, Mesh, Model};

/// Where a puddle's middle is (x, z) and how far it reaches from there each way (battle units).
pub(super) type Pool = [f32; 4];

/// How high they lie: over the floor's joints, under the drops' rings.
const HIGH: f32 = 0.03;
/// How far the ragged edge gets at most, as a share of the reach (the shader's noise adds .35 to
/// the depth and the water ends at -.12: the root of 1.47).
const RAGGED: f32 = 1.22;

/// The puddles at `moment`: only in the rain.
pub(super) fn lie(moment: Moment, pools: &[Pool]) -> Option<ModelInstance> {
    if moment.weather != Weather::Rain || pools.is_empty() {
        return None;
    }
    let mut mesh = Mesh::default();
    for [x, z, wide, long] in pools {
        let first = mesh.positions.len() as u32;
        for [u, v] in [[-RAGGED, -RAGGED], [-RAGGED, RAGGED], [RAGGED, RAGGED], [RAGGED, -RAGGED]] {
            // (the uv: how far it is from the middle, the reach being 1; the colour: the reach)
            mesh.positions.push([x + u * wide, HIGH, z + v * long]);
            mesh.uvs.push([u, v]);
            mesh.colors.push([*wide, *long, 0.0, 0.0]);
        }
        mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    let model = Model { meshes: vec![mesh], materials: vec![Material::default()], textures: vec![] };
    let params = ObjectParams { effect: Surface::Puddle as i32, ..ObjectParams::default() };
    Some(ModelInstance { model: Arc::new(model), origin: [0.0; 3], params })
}

#[cfg(test)]
mod tests {
    use super::super::{file_of, tests::moments, PLACES};
    use super::*;

    #[test]
    fn there_are_puddles_in_the_rain_alone() {
        for moment in moments() {
            assert_eq!(lie(moment, &[[1.0, 2.0, 3.0, 1.0]]).is_some(), moment.weather == Weather::Rain);
            assert!(lie(moment, &[]).is_none());
        }
    }

    /// One puddle's card must not reach into the next: where they lie over each other the water
    /// would be drawn twice.
    #[test]
    fn no_two_puddles_of_a_place_meet() {
        for (name, _) in PLACES {
            let pools = file_of(name).unwrap().puddles;
            for (i, a) in pools.iter().enumerate() {
                for b in &pools[..i] {
                    let apart = |k: usize| (a[k] - b[k]).abs() >= (a[k + 2] + b[k + 2]) * RAGGED;
                    assert!(apart(0) || apart(1), "{name}: {a:?} {b:?}");
                }
            }
        }
    }
}
