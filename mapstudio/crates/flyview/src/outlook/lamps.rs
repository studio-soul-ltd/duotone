//! The lamps outside: where they shine in the picture, and the light they throw on the ground.

use super::View;
use crate::gl::ModelInstance;
use crate::model::{Mesh, Texture};
use crate::vec3::{add, V3};
use std::sync::Arc;

/// The game's names for what gives light, as parts of its textures' names: `gaitou` and `gai` are street lamps,
/// `l_hikari` a lamp's light. (A post has such a name too: it shines where its picture is bright, [`shines`].)
pub(super) const LAMPS: [&str; 5] = ["light", "lamp", "gaitou", "gai0", "l_hikari"];
/// A lamp's light on the ground reaches so far, and so much further for each unit it hangs higher.
const LAMP_REACHES: f32 = 26.0;
const LAMP_SPREADS: f32 = 0.5;
/// Parts of lamps nearer to each other than this are one.
const LAMP_WIDE: f32 = 20.0;

/// The lamps in view.
#[derive(Default)]
pub(super) struct Lamps {
    /// The place again, white where a lamp shines and black elsewhere: what hides a lamp hides its light. Empty without lamps.
    pub(super) masks: Vec<ModelInstance>,
    /// Their middles.
    pub(super) at: Vec<V3>,
}

/// Whether a lamp's picture shines at a pixel: bright, and white or warm (its post and its shade aren't).
fn shines(p: &[u8]) -> bool {
    let bright = (0.3 * f32::from(p[0]) + 0.59 * f32::from(p[1]) + 0.11 * f32::from(p[2])) / 255.0;
    p[3] > 127 && (bright > 0.9 || (bright > 0.66 && p[0] >= p[2]))
}

impl Lamps {
    pub(super) fn of(models: &[ModelInstance]) -> Lamps {
        let is_lamp = |t: &Texture| {
            LAMPS.iter().any(|n| t.name.contains(n)) && t.rgba.as_chunks::<4>().0.iter().any(|p| shines(p))
        };
        let mut found: Vec<(V3, f32)> = Vec::new();
        for m in models {
            let texture = |mesh: &Mesh| {
                m.model.materials.get(mesh.material).and_then(|x| m.model.textures.get(x.texture?))
            };
            for mesh in m.model.meshes.iter().filter(|mesh| texture(mesh).is_some_and(is_lamp)) {
                for t in mesh.indices.as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| add(mesh.positions[i as usize], m.origin));
                    let middle = [0, 1, 2].map(|i| (a[i] + b[i] + c[i]) / 3.0);
                    let near = |at: V3| (at[0] - middle[0]).hypot(at[2] - middle[2]) < LAMP_WIDE;
                    // (the mean of its triangles: `n` of them so far)
                    match found.iter_mut().find(|f| near(f.0)) {
                        Some((at, n)) => {
                            for i in 0..3 {
                                at[i] = (at[i] * *n + middle[i]) / (*n + 1.0);
                            }
                            *n += 1.0;
                        }
                        None => found.push((middle, 1.0)),
                    }
                }
            }
        }
        if found.is_empty() {
            return Lamps::default();
        }
        let masks = models
            .iter()
            .map(|m| {
                let mut model = (*m.model).clone();
                for t in &mut model.textures {
                    let lamp = is_lamp(t);
                    for p in t.rgba.as_chunks_mut::<4>().0 {
                        let on = if lamp && shines(p) { 255 } else { 0 };
                        p[..3].fill(on);
                    }
                }
                for mesh in &mut model.meshes {
                    let plain = model.materials.get(mesh.material).is_none_or(|x| x.texture.is_none());
                    for c in &mut mesh.colors {
                        c[..3].fill(if plain { 0.0 } else { 1.0 });
                    }
                }
                for x in &mut model.materials {
                    x.lit = false;
                }
                ModelInstance { model: Arc::new(model), origin: m.origin, params: m.params }
            })
            .collect();
        Lamps { masks, at: found.into_iter().map(|f| f.0).collect() }
    }

    /// Writes them into the alphas of a picture and its distances (as [`super::DISTANCE`] has them), `wide` pixels across.
    pub(super) fn light(
        &self,
        picture: &mut [u8],
        distances: &mut [u8],
        shines: Option<&[u8]>,
        wide: usize,
        view: &View,
    ) {
        let high = picture.len() / 4 / wide;
        for i in 0..picture.len() / 4 {
            picture[i * 4 + 3] = shines.map_or(0, |s| s[i * 4]);
            let d = &mut distances[i * 4..i * 4 + 4];
            d[3] = 0;
            if self.at.is_empty() || d[2] > 127 {
                continue;
            }
            let ahead =
                view.near + (f32::from(d[0]) * 256.0 + f32::from(d[1])) / 65535.0 * (view.far - view.near);
            let across = ((i % wide) as f32 + 0.5) / wide as f32 * 2.0 - 1.0;
            let up = 1.0 - ((i / wide) as f32 + 0.5) / high as f32 * 2.0;
            let k = [across / view.scale[0] * ahead, up / view.scale[1] * ahead, -ahead];
            let place = [0, 1, 2].map(|a| view.eye[a] + (0..3).map(|n| view.axes[n][a] * k[n]).sum::<f32>());
            d[3] = (self.thrown(place) * 255.0) as u8;
        }
    }

    /// How much of their light falls on a place, 0..1: it falls down, on what is no higher than they are.
    fn thrown(&self, place: V3) -> f32 {
        let of = |at: &V3| {
            let over = at[1] - place[1];
            let reach = LAMP_REACHES + LAMP_SPREADS * over.max(0.0);
            let far = (place[0] - at[0]).hypot(place[2] - at[2]) / reach;
            if over < -8.0 || far >= 1.0 {
                0.0
            } else {
                (1.0 - far * far).powi(2)
            }
        };
        self.at.iter().map(of).fold(0.0, f32::max)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::ground_of;
    use super::*;

    /// A lamp shines where its picture is bright; its light falls on the ground under it.
    #[test]
    fn a_lamp_lights_the_ground_under_it() {
        let mut m = ground_of("gaitou02", [255, 230, 150, 255]);
        m.meshes[0].positions.iter_mut().for_each(|p| p[1] = 40.0);
        let place = ModelInstance { model: Arc::new(m), origin: [0.0; 3], params: Default::default() };
        let lamps = Lamps::of(&[place]);
        assert_eq!((lamps.at.len(), lamps.masks.len()), (1, 1));
        let masks = &lamps.masks[0].model.textures;
        assert_eq!((masks[0].rgba[0], masks[1].rgba[0]), (255, 0), "the ground doesn't shine");
        let [x, _, z] = lamps.at[0];
        assert!(lamps.thrown([x, 0.0, z]) > 0.99 && lamps.thrown([x + 60.0, 0.0, z]) == 0.0);
        assert!(lamps.thrown([x, 90.0, z]) == 0.0, "not on the roof over it");
        assert!(Lamps::of(&[]).masks.is_empty());
    }
}
