//! What is in the air of a battle place: petals in spring, leaves in autumn, dust in a summer
//! evening's sun, fireflies in a summer night, and the weather's rain, snow and sand. Also the soft glow
//! round a lamp, which is made as a firefly's is.
//!
//! Each kind is one model, a card for every flake, and the shader moves them (`FALLING`, `RAIN`,
//! `RINGS` and `GLOW` in `shaders/battle_place_object.glsl`) on the place's one wind, that of the
//! clouds and the trees. A flake that leaves its strip on one side or at the ground comes in again
//! on the other. A strip is as wide as the camera sees at its depth, and a little more.

use super::cel::{instance, Cel};
use super::dice::Dice;
use super::wild::{EYE, LOOKS_AT};
use super::{Light, Moment, PartOfDay, Surface, Weather};
use crate::gl::{ModelInstance, ObjectParams};
use crate::model::{Mesh, Texture};
use crate::season::Season;

type Rgb = [u8; 3];

/// How high the air is that things fall through (`AIR` in the shader).
const AIR: f64 = 12.0;
/// How far away the farthest flake is, behind the middle of the battle.
const DEEP: f64 = 29.0;

/// One kind of thing that falls.
struct Kind {
    count: u32,
    /// A flake's width and height (battle units).
    size: [f32; 2],
    tones: &'static [Rgb],
    /// How much brighter than the hour's mood makes it.
    bright: f32,
    /// How much it hides, 0 to 1.
    opacity: f32,
    /// The nearest it comes to the camera (battle units in front of the middle).
    near: f64,
    surface: Surface,
    /// How much of the wind's speed it takes, and how fast it falls (battle units a second).
    carry: f32,
    fall: f32,
    /// How far it swings, how far a gust lifts it, and how fast it tumbles.
    flutter: f32,
    lift: f32,
    spin: f32,
    /// How many of them, 0 to 1, lie on the ground and are blown over it.
    ground: f64,
}

const PETALS: Kind = Kind {
    count: 300,
    size: [0.17, 0.12],
    tones: &[[255, 198, 211], [240, 156, 184], [255, 233, 236]],
    bright: 1.0,
    opacity: 1.0,
    near: 6.0,
    surface: Surface::Falling,
    carry: 0.95,
    fall: 0.9,
    flutter: 0.45,
    lift: 0.7,
    spin: 0.8,
    ground: 0.12,
};
const LEAVES: Kind = Kind {
    count: 230,
    size: [0.27, 0.18],
    tones: &[[216, 98, 58], [242, 154, 69], [255, 208, 107], [160, 60, 60]],
    carry: 1.15,
    fall: 1.25,
    flutter: 0.5,
    lift: 0.9,
    spin: 1.0,
    ground: 0.3,
    ..PETALS
};
const SNOW: Kind = Kind {
    count: 640,
    size: [0.12, 0.12],
    tones: &[[255, 255, 255], [228, 238, 255]],
    bright: 1.5,
    carry: 0.8,
    fall: 1.7,
    flutter: 0.25,
    lift: 0.3,
    spin: 0.4,
    ground: 0.0,
    ..PETALS
};
const DUST: Kind = Kind {
    count: 130,
    size: [0.07, 0.07],
    tones: &[[255, 230, 173]],
    bright: 1.8,
    opacity: 0.8,
    carry: 0.35,
    fall: 0.15,
    flutter: 0.4,
    lift: 0.0,
    spin: 0.0,
    ground: 0.0,
    ..PETALS
};
/// Grains drawn out by the storm, nearly level.
const SAND: Kind = Kind {
    count: 760,
    size: [0.34, 0.05],
    tones: &[[232, 200, 140], [206, 168, 108], [250, 226, 172]],
    opacity: 0.75,
    carry: 4.2,
    fall: 1.0,
    flutter: 0.15,
    lift: 0.5,
    spin: 0.0,
    ground: 0.25,
    ..PETALS
};
/// Few, short and faint, none close to the camera: a calm rain.
const RAIN: Kind = Kind {
    count: 380,
    size: [0.026, 0.95],
    tones: &[[220, 236, 255], [185, 212, 246]],
    bright: 1.15,
    opacity: 0.27,
    near: -1.0,
    surface: Surface::Rain,
    carry: 0.8,
    fall: 14.0,
    flutter: 0.0,
    lift: 0.0,
    spin: 0.0,
    ground: 0.0,
};

/// The rings drops leave on the ground, all the time.
const RINGS: u32 = 70;
const FIREFLIES: u32 = 60;

/// Everything in the air at `moment`; `lamps`: where lamps hang, which glow when they are lit.
pub(super) fn gather(moment: Moment, light: &Light, lamps: &[[f32; 3]]) -> Vec<ModelInstance> {
    let part = moment.part_of_day();
    let mut out = Vec::new();
    if light.lamps > 0.0 && !lamps.is_empty() {
        out.push(lamp_glow(lamps, light.lamps));
    }
    match (moment.weather, moment.season) {
        (Weather::Rain, _) => out.extend([RAIN.scatter(light), rings()]),
        (Weather::Snow, _) => out.push(SNOW.scatter(light)),
        (Weather::Sand, _) => out.push(SAND.scatter(light)),
        (Weather::Mist, _) => {}
        (Weather::Fair, Season::Spring) => out.push(PETALS.scatter(light)),
        (Weather::Fair, Season::Autumn) => out.push(LEAVES.scatter(light)),
        (Weather::Fair, Season::Summer) if part == PartOfDay::Gold => out.push(DUST.scatter(light)),
        (Weather::Fair, Season::Summer) if part == PartOfDay::Night => out.push(fireflies()),
        (Weather::Fair, _) => {}
    }
    out
}

impl Kind {
    /// Its flakes. A corner carries what the shader needs: its position is the strip's left end, the
    /// height the flake starts at (which also is its die for all else) and its depth; its colour
    /// where in the strip it starts, how fast it is beside the others (below 0: it lies on the
    /// ground), how it tumbles, and the strip's width; its uv how far it is from the flake's middle.
    fn scatter(&self, light: &Light) -> ModelInstance {
        let mut dice = Dice::new(5501);
        let mut mesh = Mesh::default();
        for _ in 0..self.count {
            let z = self.near - dice.roll() * (DEEP + self.near);
            let (left, wide) = strip(z);
            let position = [left, (dice.roll() * AIR) as f32, z as f32];
            let starts = dice.roll() as f32 * wide;
            let pace = 0.8 + dice.roll() as f32 * 0.4;
            let turn = if dice.roll() < 0.5 { -1.0 } else { 1.0 };
            let tumble = turn * (1.5 + dice.roll() as f32 * 2.5);
            let lies = dice.roll() < self.ground;
            let color = [starts, if lies { -pace } else { pace }, tumble, wide];
            let [w, h] = self.size.map(|s| s / 2.0);
            quad(&mut mesh, position, color, [[-w, -h], [w, -h], [w, h], [-w, h]]);
        }
        let alpha = (self.opacity * 255.0).round() as u8;
        let tone = |c: &Rgb| {
            let [r, g, b] =
                [0, 1, 2].map(|k| (f32::from(c[k]) * light.mood[k] * self.bright).min(255.0) as u8);
            [r, g, b, alpha]
        };
        let rgba = self.tones.iter().flat_map(tone).collect();
        let texture = Texture { name: "flakes".into(), width: self.tones.len(), height: 1, rgba };
        let params = ObjectParams {
            effect: self.surface as i32,
            color: [self.carry, self.fall, self.flutter, self.lift],
            strength: self.spin,
            ..ObjectParams::default()
        };
        instance(mesh, texture, params)
    }
}

/// The left end and the width of what the camera sees at depth `z`, with some to spare.
fn strip(z: f64) -> (f32, f32) {
    let away = EYE[2] - z as f32;
    let middle = EYE[0] + away * (LOOKS_AT[0] - EYE[0]) / (EYE[2] - LOOKS_AT[2]);
    let wide = away * 1.25 + 8.0;
    (middle - wide / 2.0, wide)
}

/// Adds a card whose four corners differ only in their uv.
fn quad(mesh: &mut Mesh, position: [f32; 3], color: [f32; 4], uvs: [[f32; 2]; 4]) {
    let first = mesh.positions.len() as u32;
    mesh.positions.extend([position; 4]);
    mesh.colors.extend([color; 4]);
    mesh.uvs.extend(uvs);
    mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
}

const WHOLE: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// Rings on the wet ground, each at another spot every time. Colour: its number, when it starts.
fn rings() -> ModelInstance {
    let mut dice = Dice::new(733);
    let mut mesh = Mesh::default();
    for i in 0..RINGS {
        quad(&mut mesh, [0.0; 3], [i as f32, dice.roll() as f32, 0.0, 0.0], WHOLE);
    }
    const PICTURE: [&str; 8] =
        ["..####..", ".#....#.", "#......#", "#......#", "#......#", "#......#", ".#....#.", "..####.."];
    let mut ring = Cel::new(8, 8);
    for (y, row) in PICTURE.iter().enumerate() {
        for (x, _) in row.bytes().enumerate().filter(|(_, c)| *c == b'#') {
            ring.put([x as i32, y as i32], [223, 240, 255]);
        }
    }
    let texture = Texture { name: "ring".into(), width: 8, height: 8, rgba: ring.rgba.concat() };
    instance(mesh, texture, ObjectParams { effect: Surface::Rings as i32, ..ObjectParams::default() })
}

/// Lights that wander over the floor and beyond it, and come and go.
fn fireflies() -> ModelInstance {
    let mut dice = Dice::new(311);
    let mut mesh = Mesh::default();
    for _ in 0..FIREFLIES {
        let mut roll = || dice.roll() as f32;
        let at = [(roll() - 0.5) * 36.0, 0.8 + roll() * 6.0, -roll() * 28.0];
        quad(&mut mesh, at, [0.30, roll() * 6.0, roll() * 6.0, 0.95], WHOLE);
    }
    glow(mesh, [216, 255, 122], 1.0)
}

fn lamp_glow(lamps: &[[f32; 3]], lit: f32) -> ModelInstance {
    let mut mesh = Mesh::default();
    for at in lamps {
        quad(&mut mesh, *at, [3.4, 0.0, 0.0, 0.62 * lit], WHOLE);
    }
    glow(mesh, [255, 201, 138], 0.0)
}

/// Soft round lights: `mesh`'s colours are half a card's size, two numbers of its own and how
/// bright it is; `alive`: 1 when they wander and blink.
fn glow(mesh: Mesh, [r, g, b]: Rgb, alive: f32) -> ModelInstance {
    const SIZE: usize = 32;
    let pixel = |i: usize| {
        let from_middle = |v: usize| (v as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
        let out = from_middle(i % SIZE).hypot(from_middle(i / SIZE)).min(1.0);
        [r, g, b, (255.0 * (1.0 - out).powi(2)) as u8]
    };
    let rgba = (0..SIZE * SIZE).flat_map(pixel).collect();
    let texture = Texture { name: "glow".into(), width: SIZE, height: SIZE, rgba };
    let params = ObjectParams { effect: Surface::Glow as i32, strength: alive, ..ObjectParams::default() };
    instance(mesh, texture, params)
}

#[cfg(test)]
mod tests {
    use super::super::tests::moments;
    use super::*;

    const LAMP: [[f32; 3]; 1] = [[-11.0, 6.0, -16.0]];

    fn in_the_air(moment: Moment) -> Vec<i32> {
        let light = Light::of(moment).unwrap();
        gather(moment, &light, &LAMP).iter().map(|m| m.params.effect).collect()
    }

    #[test]
    fn each_moment_has_its_own_things_in_the_air() {
        let of = |season, hour, weather| in_the_air(Moment { season, hour, weather });
        let [falling, rain, rings, glow] =
            [Surface::Falling, Surface::Rain, Surface::Rings, Surface::Glow].map(|s| s as i32);
        assert_eq!(of(Season::Spring, 12, Weather::Fair), [falling]);
        assert!(of(Season::Summer, 12, Weather::Fair).is_empty());
        assert_eq!(of(Season::Summer, 23, Weather::Fair), [glow, glow]);
        assert!(of(Season::Winter, 12, Weather::Fair).is_empty());
        assert_eq!(of(Season::Winter, 23, Weather::Snow), [glow, falling]);
        assert_eq!(of(Season::Winter, 12, Weather::Sand), [falling]);
        assert_eq!(of(Season::Spring, 12, Weather::Mist), [glow]);
        assert_eq!(of(Season::Autumn, 12, Weather::Rain), [glow, rain, rings]);
    }

    #[test]
    fn every_flake_starts_inside_its_strip_and_a_card_shares_all_but_its_uv() {
        for moment in moments().filter(|m| m.hour % 6 == 5) {
            for made in gather(moment, &Light::of(moment).unwrap(), &LAMP) {
                let mesh = &made.model.meshes[0];
                assert_eq!(mesh.positions.len(), mesh.uvs.len());
                for (p, c) in mesh.positions.chunks(4).zip(mesh.colors.chunks(4)) {
                    assert!(p.iter().all(|q| *q == p[0]) && c.iter().all(|q| *q == c[0]));
                    let falls = [Surface::Falling as i32, Surface::Rain as i32].contains(&made.params.effect);
                    assert!(!falls || (0.0..=c[0][3]).contains(&c[0][0]), "{moment:?}");
                }
            }
        }
    }
}
