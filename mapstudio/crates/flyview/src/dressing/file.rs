//! The room's data file (`src/dressup/room.json`, built in as [`ROOM_JSON`]): which of the game's
//! models and pictures it is made of, where each stands, and how it is lit. Only numbers and
//! names: nothing made from the ROM (docs/DRESS_UP.md "The room").
//!
//! Units: the room's own, 1 = 1 of the game's map units at `scale` 1. x right, y up, z towards
//! the camera, (0, 0, 0) on the floor under the stage's middle.

use crate::vec3::V3;
use serde::Deserialize;
use std::collections::BTreeMap;

/// The data file built in.
pub const ROOM_JSON: &str = include_str!("../../../../../src/dressup/room.json");

/// The whole file.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomFile {
    /// Where the room is seen from.
    pub camera: CameraFile,
    /// Where the Pokémon stands.
    pub feet: V3,
    /// The mirror's glass, in the coordinates of the placement that is named `mirror`.
    pub glass: GlassFile,
    /// The light.
    pub light: LightFile,
    /// Pictures of the game's, by our name for them.
    pub pictures: BTreeMap<String, PictureFile>,
    /// Models of the game's, by our name for them.
    pub parts: BTreeMap<String, PartFile>,
    /// What stands where.
    pub place: Vec<PlaceFile>,
}

/// The camera: still, but for a small swing as the Pokémon turns round.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CameraFile {
    /// Where it looks from with the Pokémon's front shown…
    pub eye: V3,
    /// …and with its back shown.
    pub eye_back: V3,
    /// What it looks at.
    pub target: V3,
    /// Degrees across the height.
    pub fov: f32,
}

/// The mirror's glass: an upright rectangle in the mirror's placement.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlassFile {
    /// Which placement (its `name`) it hangs in.
    pub of: String,
    /// Left, bottom, right, top.
    pub rect: [f32; 4],
    /// How far in front of the placement's middle.
    pub z: f32,
    /// What it shows.
    pub shows: ShowsFile,
}

/// What the mirror shows: the things that are `mirrored`, with the light that falls on them, set up
/// again behind the glass. Not the true reflection (that is the room's open side, and the glass
/// hangs too high to show the stage) but what one expects to see: the Pokémon on its stage.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShowsFile {
    /// Only what lies in this box: x, y, z of one corner and of the other, in the room.
    pub inside: [f32; 6],
    /// Where the Pokémon's feet are behind the glass.
    pub at: V3,
    /// Turned round them so many degrees (counter-clockwise from above).
    pub turn: f32,
}

/// The light, worked out once when the room is built (`light.rs`).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightFile {
    /// What reaches everything (red, green, blue; 1 = the picture's own colour).
    pub ambient: V3,
    /// Lamps.
    pub lamps: Vec<LampFile>,
}

/// One lamp.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LampFile {
    /// Where it hangs.
    pub at: V3,
    /// Its colour and strength.
    pub colour: V3,
    /// Its light has halved this far away.
    pub reach: f32,
    /// A spotlight: what it points at.
    #[serde(default)]
    pub aim: Option<V3>,
    /// A spotlight's cone, degrees from its middle: full inside the first, none past the second.
    #[serde(default)]
    pub cone: [f32; 2],
    /// Things stand in its way.
    #[serde(default)]
    pub shadows: bool,
}

/// A material's picture.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PictureFile {
    /// The zone whose texture set draws it.
    pub zone: u32,
    /// The map file (`a/0/0/8`).
    pub map: u32,
    /// The material's name.
    pub material: String,
    /// Only this piece of it: x, y, width, height in pixels.
    #[serde(default)]
    pub crop: Option<[usize; 4]>,
    /// Other colours.
    #[serde(default)]
    pub paint: Paint,
}

/// A picture in other colours.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, default)]
pub struct Paint {
    /// Its hues turned so far round the wheel, degrees (green + 60 = blue).
    pub hue: f32,
    /// …only those within `near` degrees of this hue (none given: all).
    pub from: Option<f32>,
    /// See `from`.
    pub near: f32,
    /// Brighter (above 1) or darker.
    pub bright: Option<f32>,
    /// Paler, 0 to 1: a pure blue picture shows no pink light, a paler one does.
    pub pale: f32,
}

/// A model of the game's.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartFile {
    /// The zone whose texture set draws it.
    pub zone: u32,
    /// The map file (`a/0/0/8`) it is a piece of…
    #[serde(default)]
    pub map: Option<u32>,
    /// …or the building of the zone's pack it is.
    #[serde(default)]
    pub building: Option<u16>,
    /// Only the triangles of these materials (none given: all)…
    #[serde(default)]
    pub materials: Vec<String>,
    /// …and only what lies in this box, cut along its sides: x, y, z of one corner and of the
    /// other, in the model's own units (a map's middle is 0).
    #[serde(default)]
    pub inside: Option<[f32; 6]>,
    /// Which point of the model is the part's (0, 0, 0).
    #[serde(default)]
    pub origin: V3,
    /// Other colours, for these materials (`""`: for all).
    #[serde(default)]
    pub paint: BTreeMap<String, Paint>,
}

/// One thing standing in the room.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceFile {
    /// Its name, where another part of the file needs it.
    #[serde(default)]
    pub name: String,
    /// What.
    pub what: What,
    /// Where its (0, 0, 0) goes.
    #[serde(default)]
    pub at: V3,
    /// Further ones, moved this far from the first.
    #[serde(default)]
    pub also: Vec<V3>,
    /// Several of it round `at`, along the sides of a platform.
    #[serde(default)]
    pub round: Option<RoundFile>,
    /// Turned so many degrees (counter-clockwise from above).
    #[serde(default)]
    pub turn: f32,
    /// Grown (x, y, z; a negative x mirrors it).
    #[serde(default = "ones")]
    pub scale: V3,
    /// In another placement's coordinates (its `name`; it comes earlier in the list).
    #[serde(default)]
    pub on: String,
    /// It shines: the room's light doesn't matter to it, and it throws no shadow.
    #[serde(default)]
    pub shines: bool,
    /// The mirror shows it.
    #[serde(default)]
    pub mirrored: bool,
    /// Its colours times this.
    #[serde(default = "ones")]
    pub tint: V3,
    /// See-through: 1 = not.
    #[serde(default = "one")]
    pub alpha: f32,
}

/// Things standing along the sides of a [`What::Drum`]: evenly spaced, none on a corner.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoundFile {
    /// The platform's `sides`.
    pub sides: usize,
    /// How many on each side.
    pub each: usize,
    /// How far out: the `radius` of a platform whose sides they would stand on.
    pub radius: f32,
}

fn ones() -> V3 {
    [1.0; 3]
}

fn one() -> f32 {
    1.0
}

/// A part of the game's, or a plain shape of ours with a picture of the game's on it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum What {
    /// One of [`RoomFile::parts`].
    Part(String),
    /// A flat rectangle facing up, its picture `repeat` units across and down.
    Floor { picture: String, size: [f32; 2], repeat: [f32; 2] },
    /// Hanging cloth facing the camera, middle bottom at (0, 0, 0): `folds` folds, `deep` units deep.
    Cloth { picture: String, size: [f32; 2], folds: f32, deep: f32, repeat: [f32; 2] },
    /// A platform of so many flat sides, one of them to the front: its corners `radius` from the
    /// middle, its side `high`.
    Drum {
        top: String,
        side: String,
        sides: usize,
        radius: f32,
        high: f32,
        repeat: [f32; 2],
        side_repeat: [f32; 2],
    },
    /// A platform's rim, of as many sides: its corners from `inner` to `outer`, `high`.
    Ring { picture: String, sides: usize, inner: f32, outer: f32, high: f32 },
    /// An upright rectangle's frame: its outside `size`, `wide` and `deep` its bars.
    Frame { picture: String, size: [f32; 2], wide: f32, deep: f32 },
    /// A round glow facing the camera, bright in its middle.
    Halo { colour: V3, radius: f32 },
    /// A spotlight's beam, from `top` down to a round `radius` across at (0, 0, 0).
    Beam { colour: V3, top: V3, radius: f32 },
    /// A soft round shade lying on what is under it.
    Shade { size: [f32; 2], dark: f32 },
}

impl RoomFile {
    /// Reads a data file.
    pub fn parse(json: &str) -> Result<RoomFile, String> {
        serde_json::from_str(json).map_err(|e| format!("the dressing room's file: {e}"))
    }
}
