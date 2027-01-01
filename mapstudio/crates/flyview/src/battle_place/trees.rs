//! The trees round a battle place: pictures painted from the leaves and the bark of the game's own
//! tree (one of its textures, so they turn with the season), standing on upright cards that face
//! the camera. The shader turns the cards and bends them in the wind (`TREE` in
//! `shaders/battle_place_object.glsl`).
//!
//! The paint is ours: a tree is a heap of round clumps, each one hanging rows of small round
//! leaves. It is drawn with a generator of its own that never changes, so a place's trees are the
//! same in every battle.

use std::sync::Arc;

use serde::Deserialize;

use super::dice::Dice;
use super::Surface;
use crate::gl::{ModelInstance, ObjectParams};
use crate::model::{Material, Mesh, Model, Texture};
use crate::season::Season;

/// A place's trees, as its file lists them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Trees {
    /// The texture (its material's name) whose leaves and bark they take their colours from.
    colours: String,
    planted: Vec<Planted>,
}

/// One tree: where its foot stands (x, y, z), how tall it is, which of [`PICTURES`], 1 or -1 (the
/// picture turned round), and how bright it is.
///
/// Rust note: a "tuple struct" of plain numbers is read from a plain JSON list.
#[derive(Clone, Copy, Debug, Deserialize)]
struct Planted(f32, f32, f32, f32, usize, f32, f32);

/// What a tree looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Broad,
    Tall,
    Bush,
}

/// The pictures there are: the shape, and whether it is painted finer (for a tree near by). A
/// place's file counts on their order.
const PICTURES: [(Shape, bool); 12] = [
    (Shape::Broad, false),
    (Shape::Broad, false),
    (Shape::Broad, false),
    (Shape::Tall, false),
    (Shape::Tall, false),
    (Shape::Bush, false),
    (Shape::Bush, false),
    (Shape::Broad, true),
    (Shape::Broad, true),
    (Shape::Broad, true),
    (Shape::Tall, true),
    (Shape::Bush, true),
];
/// How much finer.
const FINE: f64 = 1.9;

/// One leaf, in picture points: across, down.
const LEAF: [f64; 2] = [6.0, 5.0];

type Rgb = [u8; 3];

/// The colours of one tree of the game's, dark to light.
pub(super) struct Colours {
    pub(super) leaf: [Rgb; 6],
    pub(super) bark: [Rgb; 3],
}

impl Colours {
    /// From the game's picture of a tree: leaves in its upper rows, bark in its lower ones.
    pub(super) fn of(t: &Texture) -> Result<Colours, String> {
        const LEAVES_END: usize = 46;
        const BARK_STARTS: usize = 51;
        let (mut leaf, mut bark) = (Vec::new(), Vec::new());
        for (i, p) in t.rgba.as_chunks::<4>().0.iter().enumerate() {
            let row = i / t.width.max(1);
            let list = if row < LEAVES_END { &mut leaf } else { &mut bark };
            if p[3] >= 128 && !(LEAVES_END..BARK_STARTS).contains(&row) {
                list.push([p[0], p[1], p[2]]);
            }
        }
        if leaf.is_empty() || bark.is_empty() {
            return Err(format!("{} isn't the picture of a tree", t.name));
        }
        let brightness = |c: &Rgb| f64::from(c[0]) * 0.3 + f64::from(c[1]) * 0.6 + f64::from(c[2]) * 0.1;
        for list in [&mut leaf, &mut bark] {
            list.sort_by(|a, b| brightness(a).total_cmp(&brightness(b)));
        }
        // the colour that so much of the list is darker than
        let at = |list: &[Rgb], share: f64| list[((share * list.len() as f64) as usize).min(list.len() - 1)];
        Ok(Colours {
            leaf: [0.02, 0.22, 0.45, 0.68, 0.88, 0.985].map(|s| at(&leaf, s)),
            bark: [0.1, 0.5, 0.9].map(|s| at(&bark, s)),
        })
    }
}

/// One clump of leaves.
struct Clump {
    x: f64,
    y: f64,
    radius: f64,
    /// Where it sits in the crown, -1 to 1: right, down.
    side: f64,
    low: f64,
    /// The higher ones lie over the lower.
    order: f64,
}

/// A number from 0 to 1 that belongs to a leaf.
fn speck(x: f64, y: f64, k: f64) -> f64 {
    let v = (x * 12.9898 + y * 78.233 + k * 37.719).sin() * 43_758.545_3;
    v - v.floor()
}

/// To the nearest whole number, halves up.
fn whole(v: f64) -> f64 {
    (v + 0.5).floor()
}

/// A picture being painted.
struct Canvas {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl Canvas {
    fn put(&mut self, x: f64, y: f64, c: Rgb) {
        if x < 0.0 || y < 0.0 || x >= self.width as f64 || y >= self.height as f64 {
            return;
        }
        let at = (y as usize * self.width + x as usize) * 4;
        self.rgba[at..at + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
    }
}

/// How a shape is built, in points of a picture that isn't a finer one; the rest are shares.
struct Build {
    width: f64,
    height: f64,
    /// The crown's middle, from the top, and its half height, of the picture's.
    middle: f64,
    reach: f64,
    /// The trunk's half width (0: none to be seen).
    trunk: f64,
    clumps: f64,
    clump: f64,
    /// How much the crown closes toward its top.
    pointed: f64,
}

impl Shape {
    fn build(self) -> Build {
        let tree = Build {
            width: 68.0,
            height: 76.0,
            middle: 0.40,
            reach: 0.29,
            trunk: 4.0,
            clumps: 30.0,
            clump: 7.2,
            pointed: 0.0,
        };
        match self {
            Shape::Broad => tree,
            Shape::Tall => Build {
                width: 48.0,
                height: 82.0,
                middle: 0.42,
                reach: 0.33,
                trunk: 3.0,
                pointed: 0.42,
                ..tree
            },
            Shape::Bush => Build {
                width: 52.0,
                height: 30.0,
                middle: 0.56,
                reach: 0.30,
                trunk: 0.0,
                clumps: 15.0,
                clump: 6.0,
                ..tree
            },
        }
    }
}

/// Paints picture `number` of [`PICTURES`]: the trunk, then a clump at a time from the back.
fn paint(number: usize, colours: &Colours, snowy: bool) -> Texture {
    let (shape, near) = PICTURES[number];
    let b = shape.build();
    let fine = if near { FINE } else { 1.0 };
    let mut dice = Dice::new(4021 + number as u64 * 613);
    let (w, h) = (whole(b.width * fine), whole(b.height * fine));
    let mut canvas =
        Canvas { width: w as usize, height: h as usize, rgba: vec![0; w as usize * h as usize * 4] };
    let (cx, cy) = (w / 2.0, h * b.middle);
    let (rx, ry) = (w * 0.5 - 11.5 * fine, h * b.reach);
    if b.trunk > 0.0 {
        trunk(&mut canvas, &colours.bark, [cx, cy, ry], b.trunk * fine);
    }
    let count = whole(b.clumps * if near { 1.5 } else { 1.0 });
    // (a finer picture has more clumps, each a little smaller for its size)
    let size = if near { fine * 0.82 } else { 1.0 };
    let mut clumps: Vec<Clump> = (0..count as u32)
        .map(|i| {
            let i = f64::from(i);
            let (turn, out) = (i * 2.39996 + dice.roll() * 0.5, ((i + 0.5) / count).sqrt());
            let (side, low) = (turn.cos() * out, turn.sin() * out);
            let narrow = 1.0 - b.pointed * (-low).max(0.0);
            let x = cx + side * rx * narrow + (dice.roll() - 0.5) * 3.0;
            let y = cy + low * ry + (dice.roll() - 0.5) * 3.0;
            let radius = (b.clump + dice.roll() * 3.0 - if out > 0.8 { 1.6 } else { 0.0 }) * size;
            Clump { x, y, radius, side, low, order: 0.0 }
        })
        .collect();
    for c in &mut clumps {
        c.order = c.y + (dice.roll() - 0.5) * 6.0;
    }
    clumps.sort_by(|a, b| b.order.total_cmp(&a.order));
    for c in &clumps {
        let light = 2.15 - c.low * 1.35 - c.side * 0.45 + (dice.roll() - 0.5) * 0.7;
        leaves(&mut canvas, &colours.leaf, c, light, snowy);
    }
    Texture { name: format!("tree {number}"), width: w as _, height: h as _, rgba: canvas.rgba }
}

/// The trunk from the crown's middle down, wider at the foot, and the two boughs under the crown.
fn trunk(canvas: &mut Canvas, bark: &[Rgb; 3], [cx, cy, ry]: [f64; 3], half: f64) {
    let foot = canvas.height as f64 - 1.0;
    let mut y = cy.floor();
    while y <= foot {
        let down = (y - cy) / (foot - cy);
        let r = half * (0.62 + 0.35 * down) + if down > 0.86 { (down - 0.86) * 16.0 } else { 0.0 };
        let middle = cx + (y * 0.13 + canvas.width as f64).sin() * 1.2;
        let mut x = (middle - r).ceil();
        while x < middle + r {
            let across = (x - middle) / r;
            canvas.put(
                x,
                y,
                bark[if across < -0.25 {
                    2
                } else if across < 0.4 {
                    1
                } else {
                    0
                }],
            );
            x += 1.0;
        }
        y += 1.0;
    }
    for side in [-1.0, 1.0] {
        for k in (0..14).map(f64::from) {
            let (x, y) = (whole(cx + side * k), whole(cy + ry + 2.0 - k * 0.9));
            canvas.put(x, y, bark[0]);
            canvas.put(x, y + 1.0, bark[1]);
        }
    }
}

/// One clump: rows of round leaves that hang over it, each leaf one tone, lighter in its middle and
/// with a dark seam under it.
fn leaves(canvas: &mut Canvas, tones: &[Rgb; 6], c: &Clump, light: f64, snowy: bool) {
    /// Whole leaves added before counting them, so that no count is below 0.
    const AHEAD: f64 = 40.0;
    let [lw, lh] = LEAF;
    let (r, wide) = (c.radius, c.radius * 1.15);
    let mut y = (c.y - r).floor();
    while y <= c.y + r {
        let mut x = (c.x - wide).floor();
        while x <= c.x + wide {
            let (px, py) = (x, y);
            x += 1.0;
            let (u, v) = ((px - c.x) / wide, (py - c.y) / r);
            let edge = 1.0 - 0.13 * (v.atan2(u) * 3.5 + c.x).sin().abs();
            let out = u.hypot(v);
            if out > edge {
                continue;
            }
            // which leaf this is, and where in it (across -1 to 1, down 0 to 1)
            let hang = r * 0.42 * u * u;
            let down = (py - c.y + hang + AHEAD * lh) / lh;
            let row = down.floor();
            let shift = (row % 2.0) * lw / 2.0;
            let across = (px - c.x + shift + AHEAD * lw) / lw;
            let column = across.floor();
            let (lx, ly) = ((across - column) * 2.0 - 1.0, down - row);
            // the whole leaf's tone, by where its middle is in the clump
            let leaf_v = (row * lh + lh * 0.5 - AHEAD * lh - hang) / r;
            let leaf_u = ((column + 0.5) * lw - shift - AHEAD * lw) / wide;
            let mut tone = light - leaf_v * 1.9 - leaf_u * 0.6 + (speck(column, row, c.x) - 0.5) * 0.34;
            if out > edge - 0.16 && v > -0.1 {
                tone -= 1.2;
            }
            tone -= 1.1 * (c.side.abs() - 0.55).max(0.0);
            let seam = ly > 0.88 - 0.34 * lx * lx && lx * lx + ly * ly > 1.02;
            tone += if seam {
                -0.85
            } else if lx * lx * 1.1 + (ly - 0.5) * (ly - 0.5) * 4.0 < 0.62 {
                0.45
            } else {
                -0.1
            };
            let snow = -v * 1.2 - c.low * 0.55 - u * 0.25 + (speck(px, py, 2.0) - 0.5) * 0.25;
            let colour = match snow {
                s if snowy && s > 1.15 => [0xea, 0xf2, 0xfc],
                s if snowy && s > 0.86 => [0xc6, 0xd6, 0xec],
                s if snowy && s > 0.62 => [0x8f, 0xa8, 0xd0],
                _ => tones[whole(tone).clamp(0.0, 5.0) as usize],
            };
            canvas.put(px, py, colour);
        }
        y += 1.0;
    }
}

impl Trees {
    /// The name of the material whose picture the trees take their colours from.
    pub(super) fn colours(&self) -> &str {
        &self.colours
    }

    /// Paints and plants them: one model, a mesh for each picture.
    ///
    /// A card's corner carries what the shader needs to turn it: its position is the card's middle
    /// at the corner's height; its colour holds how far right of there the corner goes, and how
    /// bright the tree is.
    pub(super) fn plant(&self, colours: &Colours, season: Season) -> Result<ModelInstance, String> {
        let mut model = Model::default();
        for number in 0..PICTURES.len() {
            let picture = paint(number, colours, season == Season::Winter);
            let shape = picture.width as f32 / picture.height as f32;
            let mut mesh = Mesh { material: number, ..Mesh::default() };
            for t in self.planted.iter().filter(|t| t.4 == number) {
                let Planted(x, y, z, tall, _, turned, bright) = *t;
                let half = tall * shape / 2.0;
                let first = mesh.positions.len() as u32;
                for (right, up) in [(-1.0, 0.0), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)] {
                    mesh.positions.push([x, y + up * tall, z]);
                    mesh.uvs.push([(right * turned + 1.0) / 2.0, 1.0 - up]);
                    mesh.colors.push([right * half, bright, 0.0, 1.0]);
                }
                mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
            }
            model.materials.push(Material {
                name: picture.name.clone(),
                texture: Some(number),
                clamp: [true; 2],
                ..Material::default()
            });
            model.textures.push(picture);
            model.meshes.push(mesh);
        }
        if let Some(t) = self.planted.iter().find(|t| t.4 >= PICTURES.len()) {
            return Err(format!("no picture {} of a tree", t.4));
        }
        let params = ObjectParams { effect: Surface::Tree as i32, ..ObjectParams::default() };
        Ok(ModelInstance { model: Arc::new(model), origin: [0.0; 3], params })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game_tree() -> Texture {
        let row = |y: u32| if y < 46 { [40, 90 + y as u8, 50, 255] } else { [90 + y as u8, 60, 40, 255] };
        Texture {
            name: "tree".into(),
            width: 8,
            height: 64,
            rgba: (0..64).flat_map(|y| [row(y); 8]).flatten().collect(),
        }
    }

    #[test]
    fn every_picture_stands_on_its_foot_and_reaches_no_edge() {
        let colours = Colours::of(&game_tree()).unwrap();
        for number in 0..PICTURES.len() {
            let t = paint(number, &colours, false);
            let (w, h) = (t.width, t.height);
            let shown = |x: usize, y: usize| t.rgba[(y * w + x) * 4 + 3] == 255;
            assert!((0..h).all(|y| !shown(0, y) && !shown(w - 1, y)), "{number}: cut off at a side");
            assert!((0..w).all(|x| !shown(x, 0)), "{number}: cut off at the top");
            assert!((0..w).any(|x| shown(x, h - 1) || shown(x, h - 2)), "{number}: floats");
        }
    }

    #[test]
    fn a_picture_is_the_same_every_time_and_white_only_in_winter() {
        let colours = Colours::of(&game_tree()).unwrap();
        let summer = paint(0, &colours, false);
        assert_eq!(summer.rgba, paint(0, &colours, false).rgba);
        let white = |t: &Texture| t.rgba.as_chunks::<4>().0.contains(&[0xea, 0xf2, 0xfc, 255]);
        assert!(!white(&summer) && white(&paint(0, &colours, true)));
    }

    #[test]
    fn a_card_is_as_wide_as_its_picture() {
        let trees =
            Trees { colours: "tree".into(), planted: vec![Planted(1.0, 2.0, 3.0, 76.0, 0, -1.0, 0.9)] };
        let colours = Colours::of(&game_tree()).unwrap();
        let made = trees.plant(&colours, Season::Summer).unwrap();
        let mesh = &made.model.meshes[0];
        assert_eq!(mesh.positions[2], [1.0, 78.0, 3.0]);
        assert_eq!(mesh.colors[1], [34.0, 0.9, 0.0, 1.0]);
        assert_eq!((mesh.uvs[0], mesh.uvs[1]), ([1.0, 1.0], [0.0, 1.0]), "turned round");
        let none = Trees { colours: "tree".into(), planted: vec![Planted(0.0, 0.0, 0.0, 1.0, 12, 1.0, 1.0)] };
        assert!(none.plant(&colours, Season::Summer).is_err());
    }
}
