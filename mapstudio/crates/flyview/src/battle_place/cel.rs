//! Pictures on upright cards: one whose texture holds all of its pictures side by side, of which
//! `duo_color.xy` shows one, and which the shader turns to the camera (`WATCHER` in
//! `shaders/battle_place_object.glsl`). The watchers' and the far-away Pokémon's.

use std::sync::Arc;

use super::Surface;
use crate::gl::{ModelInstance, ObjectParams};
use crate::model::{Material, Mesh, Model, Texture};
use crate::puppet::Frame;

/// The widest texture.
const WIDEST: usize = 2048;

/// One picture of an animation.
#[derive(Clone, PartialEq)]
pub(super) struct Cel {
    pub(super) width: usize,
    pub(super) height: usize,
    /// Red, green, blue, 255 where it is drawn.
    pub(super) rgba: Vec<[u8; 4]>,
}

impl Cel {
    pub(super) fn new(width: usize, height: usize) -> Cel {
        Cel { width, height, rgba: vec![[0; 4]; width * height] }
    }

    pub(super) fn plain(frame: &Frame, colours: &[[u8; 3]; 16]) -> Cel {
        let coloured = |c: &u8| {
            let [r, g, b] = colours[*c as usize];
            if *c == 0 {
                [0; 4]
            } else {
                [r, g, b, 255]
            }
        };
        Cel { width: frame.width, height: frame.height, rgba: frame.index.iter().map(coloured).collect() }
    }

    pub(super) fn drawn(&self, x: i32, y: i32) -> bool {
        let inside = x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32;
        inside && self.rgba[y as usize * self.width + x as usize][3] != 0
    }

    /// Colours a pixel (one outside is left out).
    pub(super) fn put(&mut self, [x, y]: [i32; 2], [r, g, b]: [u8; 3]) {
        if x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32 {
            self.rgba[y as usize * self.width + x as usize] = [r, g, b, 255];
        }
    }

    pub(super) fn line(&mut self, from: [i32; 2], to: [i32; 2], colour: [u8; 3]) {
        let steps = (to[0] - from[0]).abs().max((to[1] - from[1]).abs()).max(1);
        for i in 0..=steps {
            let at = |k: usize| from[k] + ((to[k] - from[k]) as f32 * i as f32 / steps as f32).round() as i32;
            self.put([at(0), at(1)], colour);
        }
    }

    /// The box of what is drawn: x, y, x, y (end exclusive).
    pub(super) fn bounds(&self) -> Option<[usize; 4]> {
        let drawn = (0..self.rgba.len()).filter(|i| self.rgba[*i][3] != 0);
        drawn.map(|i| (i % self.width, i / self.width)).fold(None, |b: Option<[usize; 4]>, (x, y)| {
            let b = b.unwrap_or([x, y, x + 1, y + 1]);
            Some([b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)])
        })
    }

    /// The part in `b`, a see-through pixel round it, turned round if `turned`.
    pub(super) fn cut(&self, b: [usize; 4], turned: bool) -> Cel {
        let mut out = Cel::new(b[2] - b[0] + 2, b[3] - b[1] + 2);
        for y in b[1]..b[3] {
            for x in b[0]..b[2] {
                let to = if turned { b[2] - x } else { x - b[0] + 1 };
                out.rgba[(y - b[1] + 1) * out.width + to] = self.rgba[y * self.width + x];
            }
        }
        out
    }

    /// With `room` see-through columns more on each side.
    pub(super) fn widened(&self, room: usize) -> Cel {
        let mut out = Cel::new(self.width + 2 * room, self.height);
        out.paste(self, [room, 0], 1);
        out
    }

    /// Lays `other` over it with its corner at `at`, each of its pixels `size` wide and high.
    pub(super) fn paste(&mut self, other: &Cel, at: [usize; 2], size: usize) {
        for (i, p) in other.rgba.iter().enumerate().filter(|(_, p)| p[3] != 0) {
            let corner = [at[0] + i % other.width * size, at[1] + i / other.width * size];
            for k in 0..size * size {
                self.put([corner[0] + k % size, corner[1] + k / size].map(|v| v as i32), [p[0], p[1], p[2]]);
            }
        }
    }

    /// In the hour's colour.
    pub(super) fn tinted(&self, mood: [f32; 3]) -> Cel {
        let tint = |p: &[u8; 4]| {
            let [r, g, b] = [0, 1, 2].map(|k| (f32::from(p[k]) * mood[k]).min(255.0) as u8);
            [r, g, b, p[3]]
        };
        Cel { width: self.width, height: self.height, rgba: self.rgba.iter().map(tint).collect() }
    }
}

/// How a card stands on its spot.
#[derive(Clone, Copy)]
pub(super) struct Stand {
    /// The spot (battle units).
    pub(super) at: [f32; 3],
    /// The column of its pictures that is over the spot, and the row that is level with it.
    pub(super) middle: f32,
    pub(super) feet: f32,
    /// Battle units a pixel.
    pub(super) pixel: f32,
    /// It throws a shadow.
    pub(super) casts: bool,
}

/// The card that shows one of `cels` (all of one size), and where each of them lies on its texture.
pub(super) fn card(cels: &[Cel], stand: Stand) -> (ModelInstance, Vec<[f32; 2]>) {
    let (w, h) = (cels[0].width, cels[0].height);
    let across = (WIDEST / w).min(cels.len());
    let (width, height) = (across * w, cels.len().div_ceil(across) * h);
    let mut rgba = vec![0; width * height * 4];
    for (n, cel) in cels.iter().enumerate() {
        let (left, top) = (n % across * w, n / across * h);
        for (row, pixels) in cel.rgba.chunks(w).enumerate() {
            let at = ((top + row) * width + left) * 4;
            rgba[at..at + w * 4].copy_from_slice(pixels.as_flattened());
        }
    }
    let place = |n: usize| [(n % across * w) as f32 / width as f32, (n / across * h) as f32 / height as f32];
    let mut mesh = Mesh::default();
    for (right, down) in [(0, h), (w, h), (w, 0), (0, 0)] {
        // (as a tree's: the middle at the corner's height, and how far right of there it goes)
        mesh.positions.push([0.0, (stand.feet - down as f32) * stand.pixel, 0.0]);
        mesh.colors.push([(right as f32 - stand.middle) * stand.pixel, 0.0, 0.0, 1.0]);
        mesh.uvs.push([right as f32 / width as f32, down as f32 / height as f32]);
    }
    mesh.indices = vec![0, 1, 2, 0, 2, 3];
    let params = ObjectParams {
        effect: Surface::Watcher as i32,
        casts: stand.casts,
        color: [0.0; 4],
        ..ObjectParams::default()
    };
    let texture = Texture { name: "watcher".into(), width, height, rgba };
    let card = ModelInstance { origin: stand.at, ..instance(mesh, texture, params) };
    (card, (0..cels.len()).map(place).collect())
}

pub(super) fn instance(mesh: Mesh, texture: Texture, params: ObjectParams) -> ModelInstance {
    let material =
        Material { name: texture.name.clone(), texture: Some(0), clamp: [true; 2], ..Material::default() };
    let model = Model { meshes: vec![mesh], materials: vec![material], textures: vec![texture] };
    ModelInstance { model: Arc::new(model), origin: [0.0; 3], params }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_stands_on_its_feet_in_the_middle_of_its_spot() {
        let cels = [Cel::new(22, 32), Cel::new(22, 32)];
        let stand = Stand { at: [1.0, 2.0, 3.0], middle: 11.0, feet: 31.0, pixel: 0.1, casts: false };
        let (card, places) = card(&cels, stand);
        assert_eq!((card.origin, places), ([1.0, 2.0, 3.0], vec![[0.0, 0.0], [0.5, 0.0]]));
        let mesh = &card.model.meshes[0];
        assert!((mesh.positions[0][1] + 0.1).abs() < 1e-5 && (mesh.positions[2][1] - 3.1).abs() < 1e-5);
        assert!((mesh.colors[0][0] + 1.1).abs() < 1e-5 && (mesh.colors[1][0] - 1.1).abs() < 1e-5);
    }
}
