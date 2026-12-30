//! A part that is one of the game's 3D models: a still picture of it, made once when the ROM is read
//! (the Trainer Card's big badges). The model is read and drawn by Map Studio's `mapmodel`.

use mapmodel::render::{Image, View, cutout};
use serde::Deserialize;

use super::Picture;

/// How the model stands before the camera. The game's models of this kind lie flat, face up; here one
/// stands up, its middle in the middle of the picture.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Camera {
    /// degrees the camera stands to the right: that side's edge shows
    pub(super) turn: f32,
    /// how far away it is, in the model's units
    pub(super) away: f32,
    /// pixels a unit
    pub(super) dots: f32,
}

/// Drawn this many times larger each way, then each pixel is the middle of its dots: smooth edges.
const FINER: usize = 4;

/// The picture of the model in `file` (an NSBMD with its own textures), `size` = wide and high.
pub(super) fn picture(file: &[u8], [wide, high]: [usize; 2], camera: &Camera) -> Result<Picture, String> {
    let (mut model, textures) = mapmodel::load_map_model(file, None).map_err(|e| e.to_string())?;
    if let Some(bare) = model.materials.iter().find(|m| m.texture_name.is_some() && m.texture.is_none()) {
        return Err(format!("its material {} has no texture", bare.name));
    }
    let (low, top) = model.bounds();
    let middle = [0, 1, 2].map(|i| f32::midpoint(low[i], top[i]));
    for at in model.meshes.iter_mut().flat_map(|mesh| &mut mesh.positions) {
        *at = [at[0] - middle[0], middle[2] - at[2], at[1] - middle[1]];
    }
    let (across, ahead) = camera.turn.to_radians().sin_cos();
    let view = View::Look {
        eye: [across * camera.away, 0.0, ahead * camera.away],
        target: [0.0; 3],
        fov: 2.0 * (high as f32 / 2.0 / (camera.away * camera.dots)).atan().to_degrees(),
    };
    let fine = cutout(&model, &textures, view, (wide * FINER) as u32, (high * FINER) as u32);
    let pixels = (0..wide * high).map(|at| middle_of(&fine, at % wide * FINER, at / wide * FINER)).collect();
    Ok(Picture { wide, high, pixels })
}

/// The colour of `FINER` x `FINER` dots of `fine` from (x, y) on, each counted by how solid it is.
fn middle_of(fine: &Image, x: usize, y: usize) -> u32 {
    let mut sum = [0u32; 4];
    for (line, across) in (0..FINER).flat_map(|line| (0..FINER).map(move |across| (line, across))) {
        let at = ((y + line) * fine.width as usize + x + across) * 4;
        let alpha = fine.rgba[at + 3] as u32;
        for (sum, colour) in sum.iter_mut().zip(&fine.rgba[at..at + 3]) {
            *sum += *colour as u32 * alpha;
        }
        sum[3] += alpha;
    }
    let [r, g, b] = [0, 1, 2].map(|i| (sum[i] + sum[3] / 2).checked_div(sum[3]).unwrap_or(0));
    (sum[3] / (FINER * FINER) as u32) << 24 | r << 16 | g << 8 | b
}
