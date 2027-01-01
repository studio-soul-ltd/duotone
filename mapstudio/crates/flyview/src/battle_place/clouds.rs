//! The clouds of a battle place: banks of flat pixels in four tones of the hour, before, between and
//! above the mountains, and torn strips of mist at their feet. More and heavier ones when it rains or
//! snows; in a sandstorm or in mist only strips, some of them close.
//!
//! They are one model, and the shader lets them drift (`CLOUD` in `shaders/battle_place_object.glsl`):
//! the wind carries each to the end of its layer, where it starts again at the beginning. A layer is
//! wide enough that no camera sees its ends.

use serde::Deserialize;

use super::cel::{instance, Cel};
use super::dice::Dice;
use super::wild::{EYE, LOOKS_AT};
use super::{Light, Moment, Surface, Weather};
use crate::gl::{ModelInstance, ObjectParams};
use crate::model::{Mesh, Texture};

/// A place's clouds, as its file lists them: the layers of a fair sky, of a heavy one and of haze, each list
/// from the farthest to the nearest (they are blended in that order).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Clouds {
    fair: Vec<Layer>,
    heavy: Vec<Layer>,
    haze: Vec<Layer>,
}

/// Clouds at one depth.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    count: u32,
    z: f32,
    /// How high their middles are, lowest and highest.
    y: [f32; 2],
    /// Battle units a pixel.
    pixel: f32,
    /// Their pictures' smallest and largest size, in pixels.
    wide: [f64; 2],
    high: [f64; 2],
    /// Battle units a second, in the wind's middle strength.
    speed: f32,
    /// How much they hide, 0 to 1.
    opacity: f32,
    /// Strips of mist, not banks.
    #[serde(default)]
    mist: bool,
}

type Rgb = [u8; 3];

/// See-through rows between two pictures on the texture.
const GAP: usize = 1;
/// How wide a layer is for each unit it is away: the camera's pans show less than this.
const SPREAD: f32 = 2.2;
/// Snow clouds are slower than rain clouds.
const SNOW_SPEED: f32 = 0.85;

/// A number between two.
fn between(dice: &mut Dice, [low, high]: [f64; 2]) -> f64 {
    low + dice.roll() * (high - low)
}

impl Clouds {
    fn layers(&self, weather: Weather) -> &[Layer] {
        match weather {
            Weather::Fair => &self.fair,
            Weather::Rain | Weather::Snow => &self.heavy,
            Weather::Sand | Weather::Mist => &self.haze,
        }
    }

    /// Paints them all, in the light's tones.
    ///
    /// A card's corner carries what the shader needs to move it: its position is the layer's left
    /// end at the corner's height; its colour holds how far right of its middle the corner is, where
    /// the cloud starts, how wide its layer is, and its speed.
    pub(super) fn gather(&self, moment: Moment, light: &Light) -> ModelInstance {
        let tones = light.clouds.map(|c| c.map(|v| (v * 255.0).round() as u8));
        let heavy = moment.weather.falls();
        let slower = if moment.weather == Weather::Snow { SNOW_SPEED } else { 1.0 };
        let mut dice = Dice::new(977);
        let mut mesh = Mesh::default();
        let mut pictures: Vec<(Cel, u8)> = Vec::new();
        for layer in self.layers(moment.weather) {
            let away = EYE[2] - layer.z;
            let middle = EYE[0] + away * (LOOKS_AT[0] - EYE[0]) / (EYE[2] - LOOKS_AT[2]);
            let span = away * SPREAD + layer.wide[1] as f32 * layer.pixel;
            for i in 0..layer.count {
                let [w, h] = [layer.wide, layer.high].map(|size| between(&mut dice, size).round() as usize);
                let picture = if layer.mist {
                    mist(w, h, &tones, &mut dice)
                } else {
                    bank(w, h, &tones, heavy, &mut dice)
                };
                let starts = (i as f32 + 0.2 + dice.roll() as f32 * 0.6) * span / layer.count as f32;
                let y = between(&mut dice, layer.y.map(f64::from)) as f32;
                let speed = layer.speed * slower * (0.85 + dice.roll() as f32 * 0.3);
                let top = pictures.iter().map(|(p, _)| p.height + GAP).sum::<usize>();
                let first = mesh.positions.len() as u32;
                for (right, down) in [(0, h), (w, h), (w, 0), (0, 0)] {
                    let up = (h as f32 / 2.0 - down as f32) * layer.pixel;
                    mesh.positions.push([middle - span / 2.0, y + up, layer.z]);
                    mesh.colors.push([(right as f32 - w as f32 / 2.0) * layer.pixel, starts, span, speed]);
                    // (in pixels, until the texture's size is known)
                    mesh.uvs.push([right as f32, (top + down) as f32]);
                }
                mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
                pictures.push((picture, (layer.opacity * 255.0).round() as u8));
            }
        }
        let texture = stack(&pictures);
        for uv in &mut mesh.uvs {
            *uv = [uv[0] / texture.width as f32, uv[1] / texture.height as f32];
        }
        instance(mesh, texture, ObjectParams { effect: Surface::Cloud as i32, ..ObjectParams::default() })
    }
}

/// The pictures one above the other on a texture, each as see-through as its number says.
fn stack(pictures: &[(Cel, u8)]) -> Texture {
    let width = pictures.iter().map(|(p, _)| p.width).max().unwrap_or(1);
    let mut rgba = Vec::new();
    for (picture, opacity) in pictures {
        for row in picture.rgba.chunks(picture.width) {
            let shown = row.iter().flat_map(|p| [p[0], p[1], p[2], if p[3] == 0 { 0 } else { *opacity }]);
            rgba.extend(shown);
            rgba.resize(rgba.len() + (width - picture.width) * 4, 0);
        }
        rgba.resize(rgba.len() + GAP * width * 4, 0);
    }
    Texture { name: "clouds".into(), width, height: rgba.len() / width / 4, rgba }
}

/// A bank: puffs along a flat foot, the highest in the middle, lit from above and dark below.
fn bank(width: usize, height: usize, tones: &[Rgb; 4], heavy: bool, dice: &mut Dice) -> Cel {
    let (w, h) = (width as f64, height as f64);
    let foot = h - 3.0;
    let count = (w / 5.0).round();
    let puffs: Vec<[f64; 3]> = (0..count as u32)
        .map(|i| {
            let u = (f64::from(i) + 0.5) / count;
            let swell = 0.55 + 0.45 * (u * 9.0 + w).sin() * (u * 4.0 + h).sin();
            let tall = (std::f64::consts::PI * u).sin().powf(0.7) * swell * h;
            let r = 2.5 + tall * 0.34 * (0.7 + dice.roll() * 0.6);
            [u * (w - 14.0) + 7.0, foot - r * 0.55 - dice.roll() * tall * 0.42, r]
        })
        .collect();
    let mut cel = Cel::new(width, height);
    for y in 0..height {
        for x in 0..width {
            let (px, py) = (x as f64, y as f64);
            // the puff that comes farthest forward here, and how much light it takes
            let front = puffs.iter().filter_map(|[cx, cy, r]| {
                let (u, v) = ((px - cx) / (r * 1.25), (py - cy) / r);
                let out = u * u + v * v;
                (out < 1.0).then(|| ((1.0 - out).sqrt() - cy * 0.02, 0.35 - 0.62 * v - 0.28 * u))
            });
            let Some((_, lit)) = front.max_by(|a, b| a.0.total_cmp(&b.0)) else { continue };
            if py > foot - (px * 0.21 + w).sin().abs() * 1.6 {
                continue;
            }
            let lit = lit - (py / h - 0.45) * if heavy { 1.5 } else { 1.1 };
            let tone = [0.55, 0.16, -0.28].iter().position(|least| lit > *least).unwrap_or(3);
            cel.put([x as i32, y as i32], tones[tone]);
        }
    }
    cel
}

/// A torn strip of mist: long flat rows in two tones, the longest in the middle.
fn mist(width: usize, height: usize, tones: &[Rgb; 4], dice: &mut Dice) -> Cel {
    let w = width as f64;
    let mut cel = Cel::new(width, height);
    for y in 0..height {
        let inner = 1.0 - (y as f64 / (height - 1) as f64 * 2.0 - 1.0).abs();
        let mut short = || ((1.0 - inner) * w * 0.34 * (0.6 + dice.roll() * 0.8)) as usize;
        let (from, to) = (short(), width - short());
        let gaps: Vec<_> = (0..3)
            .map(|_| {
                let at = from + (dice.roll() * to.saturating_sub(from) as f64) as usize;
                let long = 3 + (dice.roll() * 8.0) as usize;
                at..at + if (0.3..=0.7).contains(&inner) { long } else { 0 }
            })
            .collect();
        for x in (from..to).filter(|x| !gaps.iter().any(|g| g.contains(x))) {
            cel.put([x as i32, y as i32], tones[if inner > 0.5 { 1 } else { 2 }]);
        }
    }
    cel
}

#[cfg(test)]
mod tests {
    use super::super::tests::moments;
    use super::super::{file_of, PLACES};
    use super::*;

    #[test]
    fn layers_go_from_the_farthest_to_the_nearest_and_a_heavy_sky_has_more() {
        for (name, _) in PLACES {
            let clouds = file_of(name).unwrap().clouds;
            for layers in [&clouds.fair, &clouds.heavy] {
                assert!(layers.windows(2).all(|l| l[0].z <= l[1].z), "{name}");
            }
            let count = |layers: &[Layer]| layers.iter().map(|l| l.count).sum::<u32>();
            assert!(count(&clouds.heavy) > count(&clouds.fair), "{name}");
        }
    }

    #[test]
    fn every_moment_has_clouds_that_can_be_seen_through() {
        for moment in moments().filter(|m| m.hour % 6 == 0 || m.hour == 19) {
            let clouds = file_of("overlook").unwrap().clouds;
            let made = clouds.gather(moment, &Light::of(moment).unwrap());
            let (mesh, texture) = (&made.model.meshes[0], &made.model.textures[0]);
            assert_eq!(texture.rgba.len(), texture.width * texture.height * 4);
            assert!(texture.width.max(texture.height) <= 2048, "too large for a phone: {}", texture.height);
            let count = clouds.layers(moment.weather).iter().map(|l| l.count as usize).sum::<usize>();
            assert_eq!(mesh.positions.len(), count * 4);
            assert!(mesh.colors.iter().all(|c| c[1] >= 0.0 && c[1] < c[2] && c[3] > 1.0), "{moment:?}");
            let alphas = || texture.rgba.iter().skip(3).step_by(4);
            assert!(alphas().any(|a| (1..250).contains(a)) && alphas().any(|a| *a == 0));
        }
    }

    #[test]
    fn a_bank_is_light_above_and_dark_below() {
        let tones = [[4; 3], [3; 3], [2; 3], [1; 3]];
        let picture = bank(80, 16, &tones, false, &mut Dice::new(5));
        let mean = |rows: std::ops::Range<usize>| {
            let shown: Vec<f64> = picture.rgba[rows.start * 80..rows.end * 80]
                .iter()
                .filter(|p| p[3] != 0)
                .map(|p| f64::from(p[0]))
                .collect();
            assert!(!shown.is_empty());
            shown.iter().sum::<f64>() / shown.len() as f64
        };
        assert!(mean(0..8) > mean(11..16));
    }
}
