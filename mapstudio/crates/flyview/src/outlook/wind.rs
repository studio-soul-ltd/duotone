//! What the wind can bring in from the place outside: read from the pictures its ground and plants are made
//! of, in the colours of the season.

use super::{Doorway, SEEN};
use crate::model::{Model, Texture, TILE_UNITS};
use crate::season::Season;
use crate::vec3::{add, cross, dot, sub, V3};

/// Something the wind can carry in from outside.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loose {
    /// How much of the ground outside has it, 0..1.
    pub share: f32,
    /// Its colour (0..1), as the place has it this season.
    pub colour: V3,
}

/// What the wind has with it outside a way out: by the pictures the place is made of ([`Loose`]) and the
/// season ([`AIR`]). Nothing of all this = only dust.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blown {
    /// Leaves of trees, blades of grass (their mean colour; each has one of `tints`).
    pub leaves: Loose,
    /// Petals, where flowers grow.
    pub petals: Loose,
    /// Sand, from a desert or a beach.
    pub sand: Loose,
    /// Snow; its share is how snowy it is, 0..1.
    pub snow: Loose,
    /// The colours of the season's leaves there.
    pub tints: [V3; 4],
    /// How much there is in the air, times.
    pub plenty: f32,
}

/// What a season has in the air.
struct Air {
    /// The colours of its leaves.
    leaves: [V3; 4],
    /// How far they pull a place's own colours to theirs, 0..1 (an evergreen hardly changes in the game).
    pull: f32,
    /// How much there is, times.
    plenty: f32,
    /// Snow in place of leaves, petals and beach sand.
    snows: bool,
}

/// Spring to winter.
const AIR: [Air; 4] = [
    Air {
        leaves: [[0.56, 0.86, 0.3], [0.68, 0.92, 0.42], [0.46, 0.78, 0.28], [0.62, 0.86, 0.24]],
        pull: 0.65,
        plenty: 1.0,
        snows: false,
    },
    Air {
        leaves: [[0.13, 0.46, 0.12], [0.2, 0.56, 0.14], [0.1, 0.38, 0.13], [0.27, 0.6, 0.17]],
        pull: 0.8,
        plenty: 1.0,
        snows: false,
    },
    Air {
        leaves: [[0.93, 0.5, 0.1], [0.8, 0.2, 0.1], [0.96, 0.75, 0.18], [0.54, 0.32, 0.13]],
        pull: 0.85,
        plenty: 1.35,
        snows: false,
    },
    Air { leaves: [[0.6, 0.62, 0.4]; 4], pull: 0.5, plenty: 1.0, snows: true },
];
/// Where nothing grows in view there are a few leaves all the same: the season shows everywhere but in a desert.
const LEAVES_LEAST: f32 = 0.12;
/// From this much of its sand on a place is a desert: it has that in every season, and neither leaves nor snow.
const DESERT_FROM: f32 = 0.1;
/// How snowy winter is at least, and how much more for each part of the ground with snow on it (the game lays
/// it in small patches: 0.018 of the ground in Icirrus City, its snowiest).
const SNOW_LEAST: f32 = 0.45;
const SNOW_RISES: f32 = 30.0;

/// The game's names for what is loose, as its textures' names begin (`_` or a number goes on): trees, grass, flowers, the
/// sand of beaches and of deserts, the snow it lays in winter.
const TREES: [&str; 3] = ["ki0", "ki1", "mori"];
const GRASS: [&str; 3] = ["grass", "kusa", "ue_grass"];
const FLOWERS: [&str; 2] = ["hana", "kisetu_hana"];
const BEACH: [&str; 3] = ["suna", "hama", "sea_jimen"];
const DESERT: [&str; 1] = ["sabaku"];
const SNOW: [&str; 1] = ["kisetu_yuki"];

/// What lies loose where one looks out of `door`: each kind's part of all the ground and plants in view, and its
/// mean colour, as the season has it.
pub(super) fn blown<'a>(
    models: impl Iterator<Item = (&'a Model, V3)>,
    door: &Doorway,
    season: Season,
) -> Blown {
    // the area, and the colour times it
    let mut kinds = [(0.0f32, [0.0f32; 3]); 6];
    let (mut all, mut ground) = (0.0f32, 0.0f32);
    for (model, origin) in models {
        for mesh in &model.meshes {
            let Some(picture) =
                model.materials.get(mesh.material).and_then(|m| model.textures.get(m.texture?))
            else {
                continue;
            };
            let (area, level) = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(|t| {
                    let p = |i: usize| mesh.positions.get(t[i] as usize).map(|p| add(*p, origin));
                    let (a, b, c) = (p(0)?, p(1)?, p(2)?);
                    let middle = door.from([0, 1, 2].map(|i| (a[i] + b[i] + c[i]) / 3.0));
                    let seen = middle[0] <= SEEN[0] + TILE_UNITS && middle[1].abs() <= SEEN[1] + TILE_UNITS;
                    let n = cross(sub(b, a), sub(c, a));
                    let area = dot(n, n).sqrt() / 2.0;
                    seen.then_some((area, if n[1].abs() / 2.0 > area * 0.7 { area } else { 0.0 }))
                })
                .fold((0.0, 0.0), |sum, a| (sum.0 + a.0, sum.1 + a.1));
            all += area;
            ground += level;
            let is = |names: &[&str]| names.iter().any(|n| picture.name.starts_with(n));
            let Some(kind) =
                [&TREES[..], &GRASS, &FLOWERS, &BEACH, &DESERT, &SNOW].iter().position(|names| is(names))
            else {
                continue;
            };
            let (covered, colour) = mean(picture);
            kinds[kind].0 += area * covered;
            for (sum, c) in kinds[kind].1.iter_mut().zip(colour) {
                *sum += c * area * covered;
            }
        }
    }
    let loose = |(area, colour): (f32, V3)| {
        if area <= 0.0 {
            return Loose::default();
        }
        Loose { share: (area / all).min(1.0), colour: colour.map(|c| c / area) }
    };
    let both = |a: (f32, V3), b: (f32, V3)| (a.0 + b.0, add(a.1, b.1));
    let (sand, snowy) = (loose(both(kinds[3], kinds[4])), kinds[5].0 / ground.max(1.0));
    let [trees, grass, petals, _, desert, _] = kinds.map(loose);
    // (a treetop's mean is all shade, bluish; the grass has the season's fresh green: a leaf is between the two)
    let known: Vec<V3> = [trees, grass].iter().filter(|l| l.share > 0.0).map(|l| l.colour).collect();
    let air = &AIR[season.index()];
    let tints = air.leaves.map(|tint| {
        let own = |c: usize| {
            if known.is_empty() {
                tint[c]
            } else {
                known.iter().map(|k| k[c]).sum::<f32>() / known.len() as f32
            }
        };
        [0, 1, 2].map(|c| own(c) + (tint[c] - own(c)) * air.pull)
    });
    let colour = [0, 1, 2].map(|c| tints.iter().map(|t| t[c]).sum::<f32>() / 4.0);
    let none = Loose::default();
    if desert.share > DESERT_FROM {
        return Blown { leaves: none, petals: none, sand, snow: none, tints, plenty: 1.0 };
    }
    if air.snows {
        let share = (SNOW_LEAST + SNOW_RISES * snowy).min(1.0);
        let snow = Loose { share, colour: [0.97, 0.98, 1.0] };
        return Blown {
            leaves: none,
            petals: none,
            sand: none,
            snow,
            tints,
            plenty: air.plenty * (0.7 + 0.9 * share),
        };
    }
    let leaves = Loose { share: (trees.share + grass.share).clamp(LEAVES_LEAST, 1.0), colour };
    Blown { leaves, petals, sand, snow: none, tints, plenty: air.plenty }
}

/// How much of a picture is drawn at all, and the mean colour of that.
fn mean(picture: &Texture) -> (f32, V3) {
    let (mut drawn, mut sum) = (0.0f32, [0.0f32; 3]);
    let pixels = picture.rgba.as_chunks::<4>().0;
    let all = pixels.len().max(1) as f32;
    for p in pixels.iter().filter(|p| p[3] > 127) {
        drawn += 1.0;
        for (s, c) in sum.iter_mut().zip(p) {
            *s += f32::from(*c) / 255.0;
        }
    }
    (drawn / all, sum.map(|s| s / drawn.max(1.0)))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ground_of, square};
    use super::*;
    use crate::model::Material;

    #[test]
    fn the_ground_outside_says_what_blows_in() {
        let picture =
            |name: &str, rgba: [u8; 4]| Texture { name: name.into(), width: 1, height: 1, rgba: rgba.into() };
        let m = Model {
            meshes: vec![square(0, 0.0, [0.0; 2], 1.0), square(1, 2.0, [0.0; 2], 1.0)],
            materials: [0, 1].map(|t| Material { texture: Some(t), ..Default::default() }).into(),
            textures: vec![picture("sabaku01", [255, 204, 102, 255]), picture("michi02a", [90, 90, 90, 255])],
        };
        let door = Doorway { at: [0.0; 3], out: [0.0, -1.0] };
        let b = blown([(&m, [0.0; 3])].into_iter(), &door, Season::Spring);
        assert_eq!((b.sand, b.leaves.share), (Loose { share: 0.5, colour: [1.0, 0.8, 0.4] }, 0.0));
        // what is out of sight doesn't count
        assert_eq!(blown([(&m, [0.0, 0.0, -500.0])].into_iter(), &door, Season::Spring).sand.share, 0.0);
    }

    /// Every season shows in what the wind has with it, whatever grows there.
    #[test]
    fn the_wind_has_the_seasons_colours() {
        let door = Doorway { at: [0.0; 3], out: [0.0, -1.0] };
        let of = |name, season| {
            blown([(&ground_of(name, [30, 130, 100, 255]), [0.0; 3])].into_iter(), &door, season)
        };
        for place in ["ki02ax", "michi02"] {
            let [spring, summer, autumn, winter] = Season::ALL.map(|s| of(place, s));
            assert!(
                spring.leaves.share > 0.0 && summer.leaves.share > 0.0 && autumn.leaves.share > 0.0,
                "{place}"
            );
            assert!(summer.tints.iter().all(|t| t[1] > 1.5 * t[0]), "{place}: summer is green");
            assert!(autumn.tints.iter().all(|t| t[0] > t[1]), "{place}: autumn isn't");
            assert!(spring.leaves.colour[1] > summer.leaves.colour[1] + 0.15, "{place}: spring is lighter");
            assert!(autumn.plenty > summer.plenty);
            assert_eq!((winter.leaves.share, winter.petals.share, winter.sand.share), (0.0, 0.0, 0.0));
            assert_eq!(winter.snow.share, SNOW_LEAST);
        }
        assert_eq!(of("sea_jimen", Season::Winter).sand.share, 0.0, "a beach has snow");
        assert!(of("kisetu_yuki", Season::Winter).snow.share > SNOW_LEAST, "more where it lies");
        let desert = of("sabaku01", Season::Winter);
        assert_eq!((desert.snow.share, desert.leaves.share, desert.sand.share), (0.0, 0.0, 0.5));
    }
}
