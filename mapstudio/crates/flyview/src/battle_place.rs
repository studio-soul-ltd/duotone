//! A place of the game set up for a battle (docs/BATTLE_PLACES.md): a piece of a town from the
//! player's own ROM, enlarged until it surrounds the two sides, in the light of the hour, the
//! season and the weather. The app draws it behind the battle's Pokémon (`duo_battle_place_*`).
//!
//! A place is a file, `src/battle_places/<name>.json`: the zones it is cut from, and its *pieces*.
//! A piece takes the triangles whose middle lies in its box and whose material has one of its
//! names, and says where they go in the battle: the floor grows more than the benches on it, or
//! nobody could sit there. The first piece that fits takes a triangle.
//!
//! Battle units: the game's own (the fighters stand on y = 0; a Pokémon is about 3 high).

use std::sync::Arc;

use crowdrule::PartOfDay;
pub use crowdrule::{Moment, Weather};
use ndsfs::Rom;
use serde::Deserialize;

use crate::gl::{DrawOptions, ModelInstance, ObjectParams, SunView};
use crate::model::{Material, Mesh, Model};
use crate::plan::Plan;
use crate::scene::Scene;

mod branch;
mod cel;
mod clouds;
mod crowd;
mod dice;
mod falling;
mod idle;
mod puddles;
mod trees;
mod umbrella;
mod watchers;
mod wild;
use clouds::Clouds;
pub use crowd::{Crowd, Pose};
use trees::{Colours, Trees};
use watchers::Watchers;
use wild::Wild;

/// World units a tile (the models' own scale).
const TILE: f32 = 16.0;

/// The places there are: their names (the app's word for them) and their files. In the program
/// itself: a place is made of the player's ROM and numbers of ours, no file to ship.
const PLACES: &[(&str, &str)] = &[("overlook", include_str!("../../../../src/battle_places/overlook.json"))];
const LIGHTS: &str = include_str!("../../../../src/battle_places/light.json");

/// How a piece takes the light. The numbers are `duo_effect` in `shaders/battle_place_object.glsl`.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Surface {
    /// Left out: the battle place draws its own instead, or it would stand in the camera's way.
    None = -1,
    /// The ground outside.
    Land = 0,
    /// What the fighters stand on: wet in the rain.
    Floor = 1,
    /// The railing, benches, the bin.
    Furniture = 2,
    /// Far away: no light of its own, only the hour's mood.
    Mountains = 3,
    /// A lamp's post: dark once the lamp is lit.
    LampPost = 4,
    /// Its glass.
    LampGlass = 5,
    /// The game's own soft shadows on the ground.
    Decal = 6,
    /// The sky behind everything ([`sky`]), never a piece of the game's.
    Sky = 7,
    /// A tree's card ([`trees`]), never a piece of the game's.
    Tree = 8,
    /// A card with pictures of its own light ([`cel`]), never a piece of the game's.
    Watcher = 9,
    /// Clouds that drift ([`clouds`]), never a piece of the game's.
    Cloud = 10,
    /// Flakes that tumble on the wind ([`falling`]), never a piece of the game's; nor are the next.
    Falling = 11,
    /// Streaks of rain.
    Rain = 12,
    /// The rings its drops leave on the ground.
    Rings = 13,
    /// Soft lights: round a lamp, or fireflies.
    Glow = 14,
    /// The rain's puddles ([`puddles`]).
    Puddle = 15,
}

/// A place's file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceFile {
    #[serde(rename = "about")]
    _about: String,
    zones: Vec<u32>,
    fought_on: Ground,
    pieces: Vec<Piece>,
    /// Where its lamps' light comes from (battle units).
    lamps: Vec<[f32; 3]>,
    /// Where rain gathers on its floor.
    puddles: Vec<puddles::Pool>,
    trees: Trees,
    clouds: Clouds,
    watchers: Watchers,
    wild: Wild,
}

/// Where on the map a battle is fought in a place: the player stands in this zone, on one of these tiles.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ground {
    zone: u32,
    /// The first and the last column.
    x: [i32; 2],
    /// The first and the last row.
    z: [i32; 2],
}

impl Ground {
    fn holds(&self, zone: u32, x: i32, z: i32) -> bool {
        self.zone == zone && (self.x[0]..=self.x[1]).contains(&x) && (self.z[0]..=self.z[1]).contains(&z)
    }
}

/// Rust note: `#[serde(default = "path")]` calls that function for a field the file leaves out.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Piece {
    name: String,
    /// Parts of material names, one of which must be in the material's; `$` at the end: the name
    /// ends there. None: every material.
    #[serde(default)]
    names: Vec<String>,
    /// The box, in tiles.
    #[serde(default = "anywhere")]
    x: [f32; 2],
    #[serde(default = "anywhere")]
    y: [f32; 2],
    #[serde(default = "anywhere")]
    z: [f32; 2],
    surface: Surface,
    /// The spot (tiles) that goes to each of `at`.
    #[serde(default)]
    about: [f32; 3],
    /// Battle units a tile, along each axis.
    #[serde(default)]
    scale: [f32; 3],
    /// Where it stands in the battle: x, y, z, and how far it is turned about the upright axis
    /// (degrees). As many copies as places.
    #[serde(default)]
    at: Vec<[f32; 4]>,
}

fn anywhere() -> [f32; 2] {
    [f32::MIN, f32::MAX]
}

impl Piece {
    fn takes(&self, material: &str, middle: [f32; 3]) -> bool {
        let named = |n: &String| match n.strip_suffix('$') {
            Some(end) => material.ends_with(end),
            None => material.contains(n.as_str()),
        };
        let inside = |v: f32, r: [f32; 2]| v > r[0] && v < r[1];
        (self.names.is_empty() || self.names.iter().any(named))
            && inside(middle[0], self.x)
            && inside(middle[1], self.y)
            && inside(middle[2], self.z)
    }

    /// Where a point (tiles) goes in the copy standing at `to`.
    fn put(&self, p: [f32; 3], to: [f32; 4]) -> [f32; 3] {
        let [x, y, z] = [0, 1, 2].map(|k| (p[k] - self.about[k]) * self.scale[k]);
        let (s, c) = to[3].to_radians().sin_cos();
        [to[0] + x * c + z * s, to[1] + y, to[2] - x * s + z * c]
    }
}

/// The light at one moment. Colours as on the screen.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Light {
    sun: [f32; 3],
    strength: f32,
    from: [f32; 3],
    sky: [f32; 3],
    ground: [f32; 3],
    around: f32,
    fog: [f32; 3],
    zenith: [f32; 3],
    far: [f32; 2],
    mood: [f32; 3],
    rim: [f32; 3],
    /// How strongly the sun shines across the picture itself (0: not at all).
    beams: f32,
    lamps: f32,
    wet: f32,
    /// The clouds' tones, light to dark.
    clouds: [[f32; 3]; 4],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lights {
    #[serde(rename = "about")]
    _about: String,
    noon: Light,
    gold: Light,
    dusk: Light,
    night: Light,
    rain: Light,
    /// Snow by day.
    snow: Light,
    /// Snow at night takes the night's light, but its clouds have tones of their own.
    snow_night_clouds: [[f32; 3]; 4],
    /// A sandstorm and mist by day; later their haze is as dark as the hour.
    sand: Light,
    mist: Light,
}

impl Light {
    /// The light of a moment: each weather has one of its own by day; at night it is as dark as any
    /// night.
    fn of(moment: Moment) -> Result<Light, String> {
        let all: Lights = serde_json::from_str(LIGHTS).map_err(|e| format!("light.json: {e}"))?;
        let night = Light { wet: all.rain.wet, ..all.night };
        let part = moment.part_of_day();
        Ok(match (part, moment.weather) {
            (PartOfDay::Noon | PartOfDay::Gold, Weather::Rain) => all.rain,
            (PartOfDay::Dusk | PartOfDay::Night, Weather::Rain) => night,
            (PartOfDay::Noon | PartOfDay::Gold, Weather::Snow) => all.snow,
            (PartOfDay::Dusk | PartOfDay::Night, Weather::Snow) => {
                Light { clouds: all.snow_night_clouds, ..all.night }
            }
            (PartOfDay::Noon | PartOfDay::Gold, Weather::Sand) => all.sand,
            (PartOfDay::Dusk, Weather::Sand) => all.dusk.in_haze(&all.sand),
            (PartOfDay::Night, Weather::Sand) => all.night.in_haze(&all.sand),
            (PartOfDay::Noon | PartOfDay::Gold, Weather::Mist) => all.mist,
            (PartOfDay::Dusk, Weather::Mist) => all.dusk.in_haze(&all.mist),
            (PartOfDay::Night, Weather::Mist) => all.night.in_haze(&all.mist),
            (PartOfDay::Noon, _) => all.noon,
            (PartOfDay::Gold, _) => all.gold,
            (PartOfDay::Dusk, _) => all.dusk,
            (PartOfDay::Night, _) => all.night,
        })
    }

    /// This light in the haze of `day`, darkened to this hour.
    fn in_haze(self, day: &Light) -> Light {
        const DARK: f32 = 0.7;
        let late = |c: [f32; 3]| [0, 1, 2].map(|k| c[k] * self.mood[k] * DARK);
        Light {
            fog: late(day.fog),
            zenith: late(day.zenith),
            clouds: day.clouds.map(late),
            far: day.far,
            ..self
        }
    }
}

/// What the light does to what the app draws: the fighters standing in the place, and the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteLight {
    /// What its colours are multiplied by.
    pub tint: [f32; 3],
    /// The colour its edges catch on the sun's side.
    pub rim: [f32; 3],
    /// The sunlight that lies over the whole picture (linear colour).
    pub beams: [f32; 3],
    /// Where the sun stands (length 1).
    pub from: [f32; 3],
}

/// Where a fighter stands: x and z on the floor, half the width of its feet's soft shadow, and how
/// much of it is there (0..1).
pub type Feet = [f32; 4];

/// How many fighters have a soft shadow (three a side and two more: a change of Pokémon).
pub const FEET: usize = 8;

/// A place ready to be uploaded and drawn.
#[derive(Clone)]
pub struct BattlePlace {
    models: Vec<ModelInstance>,
    crowd: Crowd,
    light: Light,
    moment: Moment,
}

impl BattlePlace {
    /// Its object shader, in `shaders/`.
    pub const SHADER: &'static str = "battle_place_object";

    /// Whether there is a place called `name`.
    pub fn exists(name: &str) -> bool {
        PLACES.iter().any(|(n, _)| *n == name)
    }

    /// The name of the place for a battle fought on this tile of the map, where there is one.
    pub fn at(zone: u32, x: i32, z: i32) -> Option<&'static str> {
        let holds = |name: &str| file_of(name).is_ok_and(|f| f.fought_on.holds(zone, x, z));
        PLACES.iter().map(|(name, _)| *name).find(|name| holds(name))
    }

    /// Reads the place called `name` from the ROM, as it is at `moment`, for a battle of the
    /// trainers with these pictures (`fighting`, numbers of `a/0/7/1`). `reached` hears after each step how many
    /// percent are done; its `Err` ends the reading there.
    pub fn read<B: AsRef<[u8]>>(
        rom: &Rom<B>,
        name: &str,
        moment: Moment,
        fighting: &[u16],
        reached: &dyn Fn(u8) -> Result<(), String>,
    ) -> Result<BattlePlace, String> {
        let file = file_of(name)?;
        let plan = Plan { zones: file.zones.clone(), season: moment.season, ..Plan::default() };
        let scene = Scene::read_plan(rom, &plan)?;
        reached(40)?;
        let blocks = scene.blocks.iter().filter_map(|b| Some((b.model.as_ref()?, b.origin())));
        let mut models = cut(&file.pieces, blocks).map_err(|e| format!("{name}: {e}"))?;
        let of_the_game = |m: &Model| {
            let named = m.materials.iter().find(|m| m.name == file.trees.colours())?;
            m.textures.get(named.texture?).cloned()
        };
        let picture = scene.blocks.iter().filter_map(|b| of_the_game(b.model.as_ref()?)).next();
        let picture =
            picture.ok_or_else(|| format!("{name}: no {} in the game's map", file.trees.colours()))?;
        let here = |e: String| format!("{name}: {e}");
        let colours = Colours::of(&picture).map_err(here)?;
        models.push(file.trees.plant(&colours, moment.season).map_err(here)?);
        reached(60)?;
        let light = Light::of(moment)?;
        // (before all else that is blended: they are the farthest)
        models.push(file.clouds.gather(moment, &light));
        let mut crowd = file.watchers.seat(rom, moment, fighting, &light, &mut models).map_err(here)?;
        reached(80)?;
        file.wild.settle(rom, moment, &light, &colours, &mut crowd, &mut models).map_err(here)?;
        reached(95)?;
        models.push(sky());
        // (under all that falls and shines)
        models.extend(puddles::lie(moment, &file.puddles));
        models.extend(falling::gather(moment, &light, &file.lamps));
        Ok(BattlePlace { models, crowd, light, moment })
    }

    /// Its models, for [`crate::gl::GlScene::upload`] (once: what moves is
    /// moved by the shader and by [`BattlePlace::crowd`]).
    pub fn models(&self) -> &[ModelInstance] {
        &self.models
    }

    /// Everyone's movements, from their start: one for each upload of the models.
    pub fn crowd(&self) -> Crowd {
        self.crowd.clone()
    }

    /// The light on whoever fights here.
    pub fn sprite_light(&self) -> SpriteLight {
        let Light { mood, rim, from, sun, beams, .. } = self.light;
        SpriteLight {
            tint: mood,
            rim,
            beams: sun.map(|c| c.powf(2.2) * beams),
            from: crate::vec3::norm(from),
        }
    }

    /// How to draw it `seconds` in with the fighters at `feet` (the first [`FEET`] of them):
    /// `duo_extra` holds the light, in the order the shader names, then the feet.
    pub fn options(&self, seconds: f32, feet: &[Feet]) -> DrawOptions {
        let l = &self.light;
        let with = |c: [f32; 3], w: f32| [c[0], c[1], c[2], w];
        let light = [
            with(l.sun, l.strength),
            with(crate::vec3::norm(l.from), l.lamps),
            with(l.sky, l.around),
            with(l.ground, l.wet),
            with(l.mood, self.moment.season.index() as f32),
            with(l.zenith, 0.0),
        ];
        let mut extra = light.into_iter().chain(feet.iter().copied().take(FEET));
        DrawOptions {
            clear: with(l.fog, 1.0),
            time: seconds,
            fog: Some((l.fog, l.far[0], l.far[1])),
            extra: std::array::from_fn(|_| extra.next().unwrap_or_default()),
            // (the floor and all that stands on it)
            sun: Some(SunView::new(l.from, [0.0, 0.0, -6.0], 26.0)),
            // (drawn a second time only where there is water to see it in)
            mirror: (l.wet > 0.0).then_some(0.0),
            ..DrawOptions::default()
        }
    }
}

/// A box round the whole place, on which the shader paints the sky by the direction alone.
fn sky() -> ModelInstance {
    const FAR: f32 = 1200.0;
    let corner = |k: u32| [0, 1, 2].map(|axis| if k >> axis & 1 == 1 { FAR } else { -FAR });
    // (six sides, each two triangles; both of their faces are drawn)
    let sides = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
    let mesh = Mesh {
        positions: (0..8).map(corner).collect(),
        uvs: vec![[0.0; 2]; 8],
        colors: vec![[1.0; 4]; 8],
        indices: sides.iter().flat_map(|s| [s[0], s[1], s[2], s[0], s[2], s[3]]).collect(),
        ..Mesh::default()
    };
    let model = Model { meshes: vec![mesh], materials: vec![Material::default()], textures: vec![] };
    let params = ObjectParams { effect: Surface::Sky as i32, ..ObjectParams::default() };
    ModelInstance { model: Arc::new(model), origin: [0.0; 3], params }
}

fn file_of(name: &str) -> Result<PlaceFile, String> {
    let (_, text) =
        PLACES.iter().find(|(n, _)| *n == name).ok_or_else(|| format!("no battle place is called {name}"))?;
    serde_json::from_str(text).map_err(|e| format!("{name}.json: {e}"))
}

/// Cuts the pieces out of the blocks (each with its corner in the world) and puts them where the
/// battle wants them: one model for each piece and block, all its copies in it. A piece that has a
/// place but isn't in any block is an error: the town isn't the one the file was written for.
fn cut<'m>(
    pieces: &[Piece],
    blocks: impl Iterator<Item = (&'m Model, [f32; 3])>,
) -> Result<Vec<ModelInstance>, String> {
    let mut out = Vec::new();
    let mut missing: Vec<&Piece> = pieces.iter().filter(|p| !p.at.is_empty()).collect();
    for (model, origin) in blocks {
        let mut cuts: Vec<Vec<Mesh>> = pieces.iter().map(|_| Vec::new()).collect();
        for mesh in &model.meshes {
            cut_mesh(pieces, model, mesh, origin, &mut cuts);
        }
        for (piece, meshes) in pieces.iter().zip(cuts) {
            if meshes.is_empty() {
                continue;
            }
            missing.retain(|p| p.name != piece.name);
            let model =
                Model { meshes, materials: model.materials.clone(), textures: model.textures.clone() };
            // (the glass too: without it the lamp's cap has a shadow of its own, away from the post's)
            let casts = matches!(piece.surface, Surface::Furniture | Surface::LampPost | Surface::LampGlass);
            let params = ObjectParams { effect: piece.surface as i32, casts, ..ObjectParams::default() };
            out.push(ModelInstance { model: Arc::new(model), origin: [0.0; 3], params });
        }
    }
    match missing.first() {
        Some(p) => Err(format!("no {} in the game's map", p.name)),
        None => Ok(out),
    }
}

/// Shares one mesh's triangles out among the pieces (`cuts`: a list of meshes for each).
fn cut_mesh(pieces: &[Piece], model: &Model, mesh: &Mesh, origin: [f32; 3], cuts: &mut [Vec<Mesh>]) {
    let Some(material) = model.materials.get(mesh.material) else { return };
    let tile = |i: u32| {
        let p = mesh.positions[i as usize];
        [0, 1, 2].map(|k| (p[k] + origin[k]) / TILE)
    };
    let empty = || Mesh { material: mesh.material, ..Mesh::default() };
    let mut parts: Vec<Mesh> = pieces.iter().map(|_| empty()).collect();
    for corners in mesh.indices.as_chunks::<3>().0 {
        let at = [tile(corners[0]), tile(corners[1]), tile(corners[2])];
        let middle = [0, 1, 2].map(|k| (at[0][k] + at[1][k] + at[2][k]) / 3.0);
        let Some(n) = pieces.iter().position(|p| p.takes(&material.name, middle)) else { continue };
        for to in &pieces[n].at {
            for (corner, p) in corners.iter().zip(at) {
                let part = &mut parts[n];
                part.indices.push(part.positions.len() as u32);
                part.positions.push(pieces[n].put(p, *to));
                part.uvs.push(mesh.uvs.get(*corner as usize).copied().unwrap_or_default());
                // (no normals: the shader lights each face by the face's own, and the town's painted
                // shade in the corner colours belongs to another light)
                part.colors.push([1.0; 4]);
            }
        }
    }
    for (cut, part) in cuts.iter_mut().zip(parts) {
        if !part.indices.is_empty() {
            cut.push(part);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::season::Season;

    pub(super) fn moments() -> impl Iterator<Item = Moment> {
        Season::ALL.into_iter().flat_map(move |season| {
            (0..24).flat_map(move |hour| Weather::ALL.map(|weather| Moment { season, hour, weather }))
        })
    }

    /// (Of the species near the first Gyms: #10-15, 46-49, 123, 127, 165-168, 193, 204, 205, 212,
    /// 213, 214, 540-545, 557, 558, 588, 589, 595, 596, 616, 617, 632, 636, 637.)
    pub(super) fn is_bug(n: u16) -> bool {
        const BUGS: [std::ops::RangeInclusive<u16>; 14] = [
            10..=15,
            46..=49,
            123..=123,
            127..=127,
            165..=168,
            193..=193,
            204..=205,
            212..=214,
            540..=545,
            557..=558,
            588..=589,
            595..=596,
            616..=617,
            632..=637,
        ];
        BUGS.iter().any(|r| r.contains(&n))
    }

    fn day(hour: u32, weather: Weather) -> Moment {
        Moment { season: Season::Spring, hour, weather }
    }

    #[test]
    fn every_place_reads_and_puts_each_piece_somewhere() {
        for (name, _) in PLACES {
            let file = file_of(name).unwrap();
            for p in &file.pieces {
                assert_eq!(p.at.is_empty(), p.surface == Surface::None, "{name}: {}", p.name);
                assert!(p.at.is_empty() || p.scale.iter().all(|s| *s > 0.0), "{name}: {}", p.name);
            }
        }
        assert!(file_of("nowhere").unwrap_err().contains("nowhere"));
    }

    #[test]
    fn a_battle_on_the_overlook_is_fought_in_it_and_one_in_the_streets_below_is_not() {
        const ASPERTIA: u32 = 427;
        assert_eq!(BattlePlace::at(ASPERTIA, 36, 712), Some("overlook"));
        assert_eq!(BattlePlace::at(ASPERTIA, 47, 762), None);
        assert_eq!(BattlePlace::at(437, 36, 712), None);
    }

    /// What stands on the floor (y = 0) touches it: one a little above it has a shadow that starts
    /// away from its foot. The lamp's crest stands in the lamp's cap instead.
    #[test]
    #[ignore = "needs DUOTONE_ROM (a ROM's path), and --include-ignored"]
    fn nothing_floats_over_the_floor() {
        let path = std::env::var_os("DUOTONE_ROM").expect("DUOTONE_ROM: a ROM's path");
        let rom = Rom::open(std::path::Path::new(&path)).unwrap();
        for (name, _) in PLACES {
            let place = BattlePlace::read(&rom, name, day(12, Weather::Fair), &[], &|_| Ok(())).unwrap();
            for surface in [Surface::Furniture, Surface::LampPost] {
                let standing: Vec<_> =
                    place.models.iter().filter(|m| m.params.effect == surface as i32).collect();
                assert!(!standing.is_empty(), "{name}: no {surface:?}");
                let feet_and_tops = standing.iter().map(|m| {
                    let heights = m.model.meshes.iter().flat_map(|mesh| &mesh.positions).map(|p| p[1]);
                    heights
                        .fold((f32::INFINITY, f32::NEG_INFINITY), |(foot, top), y| (foot.min(y), top.max(y)))
                });
                let feet_and_tops: Vec<(f32, f32)> = feet_and_tops.collect();
                for (m, &(foot, _)) in standing.iter().zip(&feet_and_tops) {
                    let in_the_cap = surface == Surface::LampPost
                        && feet_and_tops.iter().any(|&(under, top)| under < 0.02 && foot + 0.1 < top);
                    let what = &m.model.materials[m.model.meshes[0].material].name;
                    assert!(foot < 0.02 || in_the_cap, "{name}: {what} is {foot} over the floor");
                }
            }
        }
    }

    /// Whoever waits for the reading to end waits for one step of it at most.
    #[test]
    #[ignore = "needs DUOTONE_ROM (a ROM's path), and --include-ignored"]
    fn the_reading_ends_at_the_step_it_is_told_to() {
        let path = std::env::var_os("DUOTONE_ROM").expect("DUOTONE_ROM: a ROM's path");
        let rom = Rom::open(std::path::Path::new(&path)).unwrap();
        for last in [40, 60, 80, 95] {
            let heard = std::cell::Cell::new(0);
            let read = BattlePlace::read(&rom, "overlook", day(12, Weather::Fair), &[], &|percent| {
                heard.set(percent);
                if percent == last {
                    Err("enough".into())
                } else {
                    Ok(())
                }
            });
            assert_eq!((read.err().as_deref(), heard.get()), (Some("enough"), last));
        }
    }

    #[test]
    fn the_light_follows_the_hour_and_the_weather() {
        let of = |hour, weather| Light::of(day(hour, weather)).unwrap();
        assert_ne!(of(12, Weather::Fair), of(17, Weather::Fair));
        assert_eq!(of(23, Weather::Fair), of(3, Weather::Fair));
        assert!(of(12, Weather::Rain).wet > 0.0 && of(12, Weather::Snow).wet == 0.0);
        assert!(of(23, Weather::Rain).wet > 0.0 && of(23, Weather::Rain).lamps > 0.0);
        for haze in [Weather::Sand, Weather::Mist] {
            let (day, night) = (of(12, haze), of(23, haze));
            assert!(day.far[1] < of(12, Weather::Rain).far[1] && night.far == day.far);
            assert!((0..3).all(|k| night.fog[k] < day.fog[k]) && night.lamps > 0.0);
        }
    }

    /// Two triangles of one mesh, a floor's and one out of the box: each to its own piece, the
    /// first copied to both its places and turned.
    #[test]
    fn a_triangle_goes_to_the_first_piece_that_fits() {
        let piece = |surface, x, at| Piece {
            name: String::new(),
            names: vec!["tile$".into()],
            x,
            y: anywhere(),
            z: anywhere(),
            surface,
            about: [1.0, 0.0, 0.0],
            scale: [2.0, 1.0, 2.0],
            at,
        };
        let pieces = [
            piece(Surface::Floor, [0.0, 2.0], vec![[0.0; 4], [10.0, 0.0, 0.0, 90.0]]),
            piece(Surface::Land, anywhere(), vec![[0.0; 4]]),
        ];
        let corner = |x: f32, z: f32| [x * TILE, 0.0, z * TILE];
        let mesh = Mesh {
            positions: vec![corner(1.0, 0.0), corner(1.5, 0.0), corner(1.0, 0.5), corner(9.0, 0.0)],
            indices: vec![0, 1, 2, 1, 3, 3],
            ..Mesh::default()
        };
        let material = Material { name: "C12_tile".into(), ..Material::default() };
        let model = Model { meshes: vec![mesh], materials: vec![material], textures: vec![] };
        let cuts = cut(&pieces, [(&model, [0.0; 3])].into_iter()).unwrap();
        let effects: Vec<i32> = cuts.iter().map(|m| m.params.effect).collect();
        assert_eq!(effects, [Surface::Floor as i32, Surface::Land as i32]);
        let floor = &cuts[0].model.meshes[0].positions;
        assert_eq!(floor.len(), 6);
        assert_eq!(floor[1], [1.0, 0.0, 0.0]);
        let turned = floor[4];
        assert!((turned[0] - 10.0).abs() < 1e-5 && (turned[2] + 1.0).abs() < 1e-5, "{turned:?}");
    }
}
