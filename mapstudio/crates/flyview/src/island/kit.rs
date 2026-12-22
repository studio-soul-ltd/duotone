//! The island's parts, from the game: the ground's pictures (grass, path, cliff) and the models
//! of its buildings, stations, trees and decorations, read from the player's ROM at run time
//! as the opening's scenery is (docs/POCKET_DIMENSION.md section 10, Q1 "The world is built from
//! the game's own assets"). Nothing ROM-made is written or committed: the data file
//! (`src/pocket/island_kit.json`, [`KIT_JSON`]) holds only numbers and names.
//!
//! # In the file
//!
//! ```json
//! { "ground": { "grass": { "zone": 427, "map": 280, "material": "grass01ax" },
//!               "cliff": …, "rim": … },
//!   "buildings": { "house": { "from": "building", "zone": 445, "id": 311 }, … },
//!   "decorations": { "lamp": { "from": "piece", "zone": 427, "map": 280,
//!                              "materials": ["C12_ight"], "tiles": [0.5, 4.5, 2.5, 6.5] }, … } }
//! ```
//!
//! - A **picture** is a map material's: map file `map` (`a/0/0/8`) drawn with `zone`'s texture
//!   set, its material `material` (`islandview parts` lists them).
//! - `buildings` are the fixed things: `house`, `well`, `tree` and one per station kind (`farm`,
//!   `bench`, `machine`); all are needed.
//! - `decorations` are the kinds a player places freely (Q1 "Free placing"); the layout names
//!   them by these keys, so a new kind is a new entry here, no code.
//! - Where a part comes from (`from`):
//!   - `building`: building `id` of `zone`'s pack (`a/2/2/5` / `a/2/2/6`), as a map file
//!     places it;
//!   - `piece`: the triangles of `materials` (all, when empty) of map file `map`'s model whose
//!     middles lie in the tile box `tiles` (x0, z0, x1, z1 on that block): one lamp of a town;
//!   - `tree`: one tree cut from a map file's model ([`crate::woods::cut_tree`]);
//!   - **our own shapes with the game's pictures** (the game has nothing that fits as a
//!     whole): `panel` (a fence panel along the tile), `bed` (a raised flower bed: `side` and
//!     `top`), `mound` (a rocky mound with a dark mouth: the Mine), `tile` (a flat tile: a path),
//!     `rock` (a rough dome, with coloured `streaks` through it: the ore rock), `pillar` (a tall
//!     rock that shows over the forest: the ore stone), `spread` (flat cracks and streaks on the
//!     ground round a node, `radius` tiles: its size shown).
//! - **Hooks for models to come** (the ore piece: Playwright's Blockbench models, D4b): a
//!   machine's part may have looks by what it is doing, `{kind}_{state}` (`mine_working`,
//!   `mine_full`: [`Kit::machine_look`]), and a node's size its own ground part
//!   (`ore_vein_spread_small` … `_large`); a key the kit lacks falls back to the plain one.
//!   - `scale` (default 1) grows it; `turn` (degrees, default 0) turns it counter-clockwise
//!     from above.
//!
//! Every part is moved so its footprint's middle is at x = z = 0 and its lowest point just above
//! the grass ([`LIFT`]);
//! its **footprint** is the whole tiles it covers. [`Kit::stand_ins`] is the same kit made of
//! plain shapes (no ROM: tests, and the phone's timing).

use crate::model::{Mesh, Model, Texture, TILE_UNITS};
use crate::scene::Parts;
use crate::vec3::V3;
use duo_pocket::Obstacle;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use super::models::Motion;

use super::shapes::{
    bed, block, bush, flat_tile, mound, panel, pillar, plain_box, rock_dome, spread, stump, with_fruit,
    with_streaks,
};

/// The data file built in (`src/pocket/island_kit.json`).
pub const KIT_JSON: &str = include_str!("../../../../../src/pocket/island_kit.json");

/// The fixed things every kit has (besides one per station kind).
pub const FIXED: [&str; 2] = ["house", "well"];

/// A map material's picture.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct PictureRef {
    /// Whose texture set draws it.
    pub zone: u32,
    /// The map file (`a/0/0/8`).
    pub map: u32,
    /// The material's name.
    pub material: String,
}

/// The ground's pictures.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GroundFile {
    /// The grass on top (one repeat a tile; the grid is drawn on it).
    pub grass: PictureRef,
    /// The plate's earth sides.
    pub cliff: PictureRef,
    /// The band of grass and earth along the top of the sides.
    pub rim: PictureRef,
}

/// Where a part comes from.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "from", rename_all = "snake_case", deny_unknown_fields)]
pub enum PartFile {
    /// A building of a zone's pack.
    Building {
        /// Whose pack.
        zone: u32,
        /// The building's id.
        id: u16,
        /// Grows it.
        #[serde(default = "one")]
        scale: f32,
        /// Turns it, degrees.
        #[serde(default)]
        turn: f32,
    },
    /// Some of a map model's triangles.
    Piece {
        /// Whose texture set.
        zone: u32,
        /// The map file.
        map: u32,
        /// The materials kept (empty: all).
        #[serde(default)]
        materials: Vec<String>,
        /// The box on the block, tiles: x0, z0, x1, z1.
        tiles: [f32; 4],
        /// Grows it.
        #[serde(default = "one")]
        scale: f32,
        /// Turns it, degrees.
        #[serde(default)]
        turn: f32,
    },
    /// One tree of a map model.
    Tree {
        /// Whose texture set.
        zone: u32,
        /// The map file.
        map: u32,
        /// Grows it.
        #[serde(default = "one")]
        scale: f32,
        /// Fruit of this colour (red, green, blue) hanging in its crown (an Apricorn tree:
        /// 4c-3b), if any.
        #[serde(default)]
        fruit: Option<[u8; 3]>,
    },
    /// A fence panel: one tile long, `high` tiles high, standing along x through the tile's
    /// middle, its picture across it.
    Panel {
        /// The picture.
        picture: PictureRef,
        /// Tiles high.
        #[serde(default = "panel_high")]
        high: f32,
    },
    /// A raised flower bed filling most of a tile.
    Bed {
        /// The sides' picture.
        side: PictureRef,
        /// The top's picture (the flowers).
        top: PictureRef,
    },
    /// A rocky mound with a dark mouth, `size` tiles square.
    Mound {
        /// The rock's picture.
        rock: PictureRef,
        /// Tiles across and deep.
        #[serde(default = "mound_size")]
        size: u16,
    },
    /// A rock: a rough dome `size` tiles across, `high` times as tall as it is wide (the land's
    /// rocks and boulders: the game has only flat pictures of rocks).
    Rock {
        /// The rock's picture.
        rock: PictureRef,
        /// Tiles across.
        size: f32,
        /// Height over width.
        #[serde(default = "rock_high")]
        high: f32,
        /// Streaks of this colour (red, green, blue) across it (the ore rock), if any.
        #[serde(default)]
        streaks: Option<[u8; 3]>,
    },
    /// A tall rock, a tile across and `high` tiles tall (an ore stone: seen over the forest),
    /// with streaks of `streaks`' colour.
    Pillar {
        /// The rock's picture.
        rock: PictureRef,
        /// Tiles high.
        high: f32,
        #[serde(default)]
        streaks: Option<[u8; 3]>,
    },
    /// Flat cracks and streaks lying on the ground, `radius` tiles round the middle of a tile
    /// (a node's size: the ore piece, F8). Plain colours, no picture.
    Spread {
        /// Tiles out from the tile's middle.
        radius: f32,
        /// The cracks' colour and the streaks'.
        crack: [u8; 3],
        streak: [u8; 3],
    },
    /// An old stump: a short cut trunk with its rings on top (the game has none), its bark in
    /// `bark`'s picture, browned.
    Stump {
        /// The bark's picture.
        bark: PictureRef,
    },
    /// A flat tile lying on the ground.
    Tile {
        /// Its picture.
        picture: PictureRef,
    },
    /// A leafy bush: a low dome `size` tiles across in `leaves`' picture, with berries of
    /// `fruit`'s colour (a berry bush: 4c-3b).
    Bush { leaves: PictureRef, size: f32, fruit: [u8; 3] },
    /// A block `size` tiles across and deep, `high` tiles high, its sides and top in `picture`
    /// tinted `tint`, with a band of `band`'s colour round its top if any (a crate, the Ball
    /// Workshop, the Still: 4c-3b, until their Blockbench models).
    Block {
        picture: PictureRef,
        size: [f32; 2],
        high: f32,
        #[serde(default = "white")]
        tint: [u8; 3],
        #[serde(default)]
        band: Option<[u8; 3]>,
    },
    /// Our own model (`art/pocket/machines/`, built in: [`super::models`]), a Blockbench project
    /// or glTF, with its animations `idle`, `working` and `full` played by the machine's state.
    /// Its shape is ours; its pictures may be the game's (`pictures`), so it matches the island
    /// round it: with a ROM each named picture is the game's, without one our own (the model's).
    Model {
        /// The file's name (`sawmill.bbmodel`).
        file: String,
        /// Grows it.
        #[serde(default = "one")]
        scale: f32,
        /// Turns it, degrees.
        #[serde(default)]
        turn: f32,
        /// Pictures of the model multiplied by a colour, by the picture's name (one model in
        /// several colours: the Apricorn trees' `fruit`), whichever picture is drawn.
        #[serde(default, deserialize_with = "unique_keys")]
        tint: BTreeMap<String, [u8; 3]>,
        /// The game's picture drawn for each of the model's pictures, by the model's picture's
        /// name (`"wood"`: the model names its pictures by what they are). Read from the
        /// player's ROM, never stored: a model keeps its own pictures for when there is none.
        #[serde(default, deserialize_with = "unique_keys")]
        pictures: BTreeMap<String, GamePicture>,
    },
}

/// A game picture standing in for one of our model's own ([`PartFile::Model`]'s `pictures`):
/// a map file's material, as [`PictureRef`], multiplied by `tint` (one game picture as dark and
/// light wood).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct GamePicture {
    pub zone: u32,
    pub map: u32,
    pub material: String,
    #[serde(default)]
    pub tint: Option<[u8; 3]>,
}

impl GamePicture {
    /// Where it is in the ROM.
    pub fn picture(&self) -> PictureRef {
        PictureRef { zone: self.zone, map: self.map, material: self.material.clone() }
    }
}

impl PartFile {
    /// Our own shape (the game has no model that fits): only its pictures are the game's.
    pub fn own_shape(&self) -> bool {
        matches!(
            self,
            PartFile::Panel { .. }
                | PartFile::Bed { .. }
                | PartFile::Mound { .. }
                | PartFile::Rock { .. }
                | PartFile::Pillar { .. }
                | PartFile::Spread { .. }
                | PartFile::Stump { .. }
                | PartFile::Tile { .. }
                | PartFile::Bush { .. }
                | PartFile::Block { .. }
        )
    }
}

fn one() -> f32 {
    1.0
}
fn white() -> [u8; 3] {
    [255, 255, 255]
}
fn panel_high() -> f32 {
    0.9
}
fn mound_size() -> u16 {
    3
}
fn rock_high() -> f32 {
    0.6
}

/// The data file.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct KitFile {
    /// What the file is (ignored).
    #[serde(default, rename = "_doc")]
    pub doc: String,
    /// The ground's pictures.
    pub ground: GroundFile,
    /// The fixed things, by name ([`FIXED`] and the station kinds).
    #[serde(deserialize_with = "unique_keys")]
    pub buildings: BTreeMap<String, PartFile>,
    /// The kinds of decoration, by name.
    #[serde(deserialize_with = "unique_keys")]
    pub decorations: BTreeMap<String, PartFile>,
    /// What covers the land, by obstacle name (`duo_pocket::Obstacle::key`: every kind).
    #[serde(deserialize_with = "unique_keys")]
    pub obstacles: BTreeMap<String, PartFile>,
    /// The machines (piece 4c-2), the nodes and the buildings over them, by their kind's key
    /// (`sawmill`, `ore_vein`, `mine`, …), and their looks ([`Kit::machine_look`]) and ground
    /// spreads: one the kit lacks isn't drawn ([`KitFile::check_machines`] refuses that for a
    /// kind).
    #[serde(default, deserialize_with = "unique_keys")]
    pub machines: BTreeMap<String, PartFile>,
}

/// Reads a JSON object into a map, refusing a name it has already read. JSON allows a name
/// twice and serde keeps the last, so two branches that each add a `"kiln"` line would merge
/// cleanly and one would silently win; the kit says so instead.
fn unique_keys<'de, D, V>(d: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    // Rust note: serde reads a map through a "visitor": `deserialize_map` hands each name and
    // value to `visit_map` in the file's order, so a name seen twice can be caught. The
    // `PhantomData<V>` only tells the compiler which value type the visitor reads (it holds
    // nothing).
    struct Unique<V>(std::marker::PhantomData<V>);
    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for Unique<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object naming each thing once")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((name, value)) = map.next_entry::<String, V>()? {
                if out.contains_key(&name) {
                    return Err(serde::de::Error::custom(format!("{name:?} is named twice")));
                }
                out.insert(name, value);
            }
            Ok(out)
        }
    }
    d.deserialize_map(Unique(std::marker::PhantomData))
}

impl KitFile {
    /// Every machine `keys` names (the rules' catalog, as the caller has it: review R4) has a
    /// part: a missing one would draw nothing while its tiles stay taken (review S3).
    pub fn check_machines<'k>(&self, keys: impl IntoIterator<Item = &'k str>) -> Result<(), String> {
        match keys.into_iter().find(|k| !self.machines.contains_key(*k)) {
            Some(k) => Err(format!("the island's kit has no machine {k:?}")),
            None => Ok(()),
        }
    }

    /// Reads and checks a data file: every fixed thing named, sizes and scales in range.
    pub fn parse(json: &str) -> Result<KitFile, String> {
        let f: KitFile = serde_json::from_str(json).map_err(|e| format!("the island's kit: {e}"))?;
        let stations = super::layout::StationKind::ALL.map(super::layout::StationKind::name);
        for name in FIXED.iter().chain(&stations) {
            if !f.buildings.contains_key(*name) {
                return Err(format!("the island's kit has no {name:?}"));
            }
        }
        for o in Obstacle::ALL {
            if !f.obstacles.contains_key(o.key()) {
                return Err(format!("the island's kit has no obstacle {:?}", o.key()));
            }
        }
        for (name, p) in f.buildings.iter().chain(&f.decorations).chain(&f.obstacles).chain(&f.machines) {
            let scale = match p {
                PartFile::Building { scale, .. }
                | PartFile::Piece { scale, .. }
                | PartFile::Tree { scale, .. }
                | PartFile::Model { scale, .. } => *scale,
                PartFile::Mound { size, .. } => *size as f32,
                PartFile::Rock { size, .. } => *size,
                PartFile::Pillar { high, .. } => *high,
                PartFile::Spread { radius, .. } => *radius,
                PartFile::Panel { high, .. } => *high,
                _ => 1.0,
            };
            if !(0.1..=8.0).contains(&scale) {
                return Err(format!("the island's kit: {name}'s size {scale} is out of range"));
            }
        }
        Ok(f)
    }
}

/// One part, ready to place: its footprint's middle at x = z = 0, its lowest point at [`LIFT`].
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// Its model.
    pub model: Model,
    /// The whole tiles it covers (across, deep).
    pub footprint: (u16, u16),
    /// How tall it is, world units.
    pub high: f32,
    /// A stand-in: our own shape, because the game has no model that fits (a [`PartFile`]
    /// panel, bed, mound or tile: only its pictures are the game's), or the whole kit is
    /// [`Kit::stand_ins`] (no ROM).
    pub stand_in: bool,
    /// How our own model moves by its machine's state ([`PartFile::Model`] with animations):
    /// `model` is then its whole look standing still (idle's first moment), for whatever draws
    /// it still. Rust note: an `Arc` shares the one copy between the kit's clones.
    pub motion: Option<Arc<Motion>>,
}

/// The ground's pictures and every part.
#[derive(Clone, Debug)]
pub struct Kit {
    /// The grass, one tile a repeat, with the grid's lines drawn on it.
    pub grass: Texture,
    /// The plate's sides.
    pub cliff: Texture,
    /// The band along the top of the sides.
    pub rim: Texture,
    /// The fixed things, by name.
    pub buildings: BTreeMap<String, Part>,
    /// The decoration kinds, by name.
    pub decorations: BTreeMap<String, Part>,
    /// What covers the land, by obstacle name ([`Kit::obstacle`]).
    pub obstacles: BTreeMap<String, Part>,
    /// The machines, by name ([`Kit::machine`]).
    pub machines: BTreeMap<String, Part>,
    /// What couldn't be read from the ROM (a wrong number in the kit file, a broken model), one
    /// line each: those parts and pictures are drawn as their stand-ins ([`Kit::stand_ins`]).
    pub problems: Vec<String>,
}

/// How much darker the grid's lines are than the grass (0..1).
pub const GRID_DARK: f32 = 0.78;

impl Kit {
    /// Reads the kit `file` names from the ROM (map models and building packs, in place). A part
    /// or picture that can't be read is its stand-in instead, with the reason in
    /// [`Kit::problems`]: one wrong number in the kit file doesn't cost the player the island.
    /// (`Err` only when the ROM has no map models or building packs at all.)
    pub fn read<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>, file: &KitFile) -> Result<Kit, String> {
        let parts = Parts::open(rom)?;
        // each map model read once (Rust note: a `RefCell` lets the two closures below both use
        // the cache, each borrowing it only while it looks or adds)
        let maps: std::cell::RefCell<HashMap<(u32, u32), Model>> = Default::default();
        let map = |zone: u32, m: u32| -> Result<Model, String> {
            if let Some(x) = maps.borrow().get(&(zone, m)) {
                return Ok(x.clone());
            }
            let model = parts.map_model(m, zone)?.ok_or(format!("map file {m} has no model"))?;
            maps.borrow_mut().insert((zone, m), model.clone());
            Ok(model)
        };
        let pic = |r: &PictureRef| -> Result<Texture, String> {
            let m = map(r.zone, r.map)?;
            let mat = m.materials.iter().find(|x| x.name == r.material);
            mat.and_then(|x| x.texture)
                .and_then(|t| m.textures.get(t))
                .cloned()
                .ok_or(format!("map file {} (zone {}) has no picture {:?}", r.map, r.zone, r.material))
        };
        let mut problems = Vec::new();
        let g = &file.ground;
        let (mut ground, standing_in) = (Vec::new(), stand_in_ground());
        for (name, r, stand_in) in [
            ("grass", &g.grass, standing_in.0),
            ("cliff", &g.cliff, standing_in.1),
            ("rim", &g.rim, standing_in.2),
        ] {
            ground.push(pic(r).unwrap_or_else(|e| {
                problems.push(format!("the {name}: {e}"));
                stand_in
            }));
        }
        let [grass, cliff, rim]: [Texture; 3] = ground.try_into().map_err(|_| "three ground pictures")?;
        // (`notes`: what went wrong without making the part a stand-in: a game picture not
        // found for our model, drawn with its own)
        let read_part = |name: &str, p: &PartFile, notes: &mut Vec<String>| -> Result<Part, String> {
            let model = match p {
                PartFile::Building { zone, id, scale, turn } => {
                    let m = parts
                        .building(*zone, *id)?
                        .ok_or(format!("{name}: zone {zone}'s pack has no building {id}"))?;
                    transformed(&m, *scale, *turn)
                }
                PartFile::Piece { zone, map: m, materials, tiles, scale, turn } => {
                    let cut = cut_piece(&map(*zone, *m)?, materials, *tiles);
                    if cut.meshes.is_empty() {
                        return Err(format!("{name}: nothing of map file {m} in tiles {tiles:?}"));
                    }
                    transformed(&cut, *scale, *turn)
                }
                PartFile::Tree { zone, map: m, scale, fruit } => {
                    let tree =
                        crate::woods::cut_tree(&map(*zone, *m)?).map_err(|e| format!("{name}: {e}"))?;
                    with_fruit(transformed(&lone_tree(&tree), *scale, 0.0), *fruit)
                }
                PartFile::Panel { picture, high } => panel(pic(picture)?, *high),
                PartFile::Bed { side, top } => bed(pic(side)?, pic(top)?),
                PartFile::Mound { rock, size } => mound(pic(rock)?, *size),
                PartFile::Rock { rock, size, high, streaks } => {
                    with_streaks(rock_dome(pic(rock)?, *size, *high), *streaks)
                }
                PartFile::Pillar { rock, high, streaks } => with_streaks(pillar(pic(rock)?, *high), *streaks),
                PartFile::Spread { radius, crack, streak } => spread(*radius, *crack, *streak),
                PartFile::Stump { bark } => stump(pic(bark)?),
                PartFile::Tile { picture } => flat_tile(pic(picture)?),
                PartFile::Bush { leaves, size, fruit } => with_fruit(bush(pic(leaves)?, *size), Some(*fruit)),
                PartFile::Block { picture, size, high, tint, band } => {
                    block(pic(picture)?, *size, *high, *tint, *band)
                }
                // our own model stands as its file says (not moved by its box as the ROM's are)
                PartFile::Model { file, scale, turn, tint, pictures } => {
                    let mut own = BTreeMap::new();
                    for (slot, g) in pictures {
                        match pic(&g.picture()) {
                            Ok(t) => {
                                let t = match g.tint {
                                    Some(c) => super::models::tinted(&t, c),
                                    None => t,
                                };
                                own.insert(slot.clone(), t);
                            }
                            Err(e) => notes.push(format!("{name}'s {slot}: {e} (its own picture drawn)")),
                        }
                    }
                    return model_part(name, file, *scale, *turn, tint, &own);
                }
            };
            if model.meshes.is_empty() {
                return Err(format!("{name}: no triangles"));
            }
            Ok(settle(model, p.own_shape()))
        };
        let mut part = |name: &String, p: &PartFile| {
            let mut notes = Vec::new();
            let read = read_part(name, p, &mut notes);
            problems.append(&mut notes);
            read.unwrap_or_else(|e| {
                problems.push(e);
                stand_in_part(name)
            })
        };
        let buildings = file.buildings.iter().map(|(name, p)| (name.clone(), part(name, p))).collect();
        let decorations = file.decorations.iter().map(|(name, p)| (name.clone(), part(name, p))).collect();
        let obstacles = file.obstacles.iter().map(|(name, p)| (name.clone(), part(name, p))).collect();
        let machines = file.machines.iter().map(|(name, p)| (name.clone(), part(name, p))).collect();
        Ok(Kit {
            grass: with_grid(&grass),
            cliff,
            rim,
            buildings,
            decorations,
            obstacles,
            machines,
            problems,
        })
    }

    /// The built-in data file read from the ROM.
    pub fn read_default<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>) -> Result<Kit, String> {
        Kit::read(rom, &KitFile::parse(KIT_JSON)?)
    }

    /// The same kit made of plain shapes and colours (no ROM): the kinds of [`KIT_JSON`], each
    /// a box of about the game part's size.
    pub fn stand_ins() -> Kit {
        let file = KitFile::parse(KIT_JSON).expect("the built-in kit reads");
        // Our own models need no ROM: they are drawn with their own pictures. They are built in,
        // so one that doesn't read is a mistake in the repository (a misnamed file, a model that
        // stopped reading): it stops here, loudly, rather than turning into a grey box that every
        // test without a ROM would pass (review M1; `kit_tests` reads every model line).
        let parts = |names: &BTreeMap<String, PartFile>| -> BTreeMap<String, Part> {
            let part = |name: &String, p: &PartFile| match p {
                PartFile::Model { file, scale, turn, tint, .. } => {
                    model_part(name, file, *scale, *turn, tint, &BTreeMap::new())
                        .unwrap_or_else(|e| panic!("the built-in kit's model {name}: {e}"))
                }
                _ => stand_in_part(name),
            };
            names.iter().map(|(name, p)| (name.clone(), part(name, p))).collect()
        };
        let (grass, cliff, rim) = stand_in_ground();
        Kit {
            grass: with_grid(&grass),
            cliff,
            rim,
            buildings: parts(&file.buildings),
            decorations: parts(&file.decorations),
            obstacles: parts(&file.obstacles),
            machines: parts(&file.machines),
            problems: Vec::new(),
        }
    }

    /// The fixed thing `name`.
    pub fn building(&self, name: &str) -> Option<&Part> {
        self.buildings.get(name)
    }

    /// The decoration kind `name`.
    pub fn decoration(&self, name: &str) -> Option<&Part> {
        self.decorations.get(name)
    }

    /// The part drawn for `obstacle` (every kind has one: [`KitFile::parse`]).
    pub fn obstacle(&self, obstacle: Obstacle) -> Option<&Part> {
        self.obstacles.get(obstacle.key())
    }

    /// The machine `name` (a kind's key; `None`: the kit has none: not drawn).
    pub fn machine(&self, name: &str) -> Option<&Part> {
        self.machines.get(name)
    }

    /// Machine `name`'s look while `state` (its `{name}_{state}` part: a hook for models to
    /// come), else its plain part.
    pub fn machine_look(&self, name: &str, state: super::layout::MachineState) -> Option<&Part> {
        self.machines.get(&format!("{name}_{}", state.name())).or_else(|| self.machine(name))
    }

    /// True when every part is a plain stand-in shape.
    pub fn is_stand_in(&self) -> bool {
        self.buildings
            .values()
            .chain(self.decorations.values())
            .chain(self.obstacles.values())
            .all(|p| p.stand_in)
    }

    /// The names of the parts drawn as stand-ins ([`Part::stand_in`]), buildings, decorations,
    /// obstacles, then machines (what waits for a model of its own).
    pub fn stand_in_parts(&self) -> Vec<&str> {
        let all = self.buildings.iter().chain(&self.decorations).chain(&self.obstacles).chain(&self.machines);
        all.filter(|(_, p)| p.stand_in).map(|(name, _)| name.as_str()).collect()
    }
}

/// A cut tree's own pieces span its whole cell (2 tiles) across: its crowns are whole-cell
/// squares and its trunk two crossed planes through the middle. The lattice's neighbouring
/// trees leave smaller bits in the cell (a quarter of a crown, a plane along the cell's edge).
/// A triangle is the tree's when it spans at least this much of the cell (world units)…
pub const TREE_SPAN: f32 = 28.0;
/// …and, when it stands upright, lies within this of the middle.
pub const TREE_MIDDLE: f32 = 4.0;

/// A tree cut from a forest block ([`crate::woods::cut_tree`]: its 2 × 2-tile cell, middle at
/// 0) without the neighbours' bits that fall in its cell ([`TREE_SPAN`]): one tree, alone.
pub fn lone_tree(m: &Model) -> Model {
    let mut out = m.clone();
    for mesh in &mut out.meshes {
        let keep: Vec<u32> = mesh
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|tri| {
                // a triangle with a corner past the end is dropped (a broken model)
                let Some(ps) =
                    tri.iter().map(|&k| mesh.positions.get(k as usize).copied()).collect::<Option<Vec<V3>>>()
                else {
                    return false;
                };
                let span = |a: usize| {
                    let (lo, hi) =
                        ps.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p[a]), hi.max(p[a])));
                    (lo, hi, hi - lo)
                };
                let ((x0, x1, sx), (z0, z1, sz)) = (span(0), span(2));
                let near = |lo: f32, hi: f32| lo.abs().max(hi.abs()) <= TREE_MIDDLE;
                // lying (a crown or the shadow), upright along z through the middle, along x
                (sx >= TREE_SPAN && sz >= TREE_SPAN)
                    || (sz >= TREE_SPAN && near(x0, x1))
                    || (sx >= TREE_SPAN && near(z0, z1))
            })
            .flatten()
            .copied()
            .collect();
        mesh.indices = keep;
    }
    out.meshes.retain(|x| !x.indices.is_empty());
    out
}

/// `m` turned `turn` degrees (counter-clockwise from above) and grown `scale` times.
fn transformed(m: &Model, scale: f32, turn: f32) -> Model {
    let (s, c) = turn.to_radians().sin_cos();
    let mut out = m.clone();
    for mesh in &mut out.meshes {
        for p in &mut mesh.positions {
            *p = [scale * (c * p[0] + s * p[2]), scale * p[1], scale * (-s * p[0] + c * p[2])];
        }
        for n in &mut mesh.normals {
            *n = [c * n[0] + s * n[2], n[1], -s * n[0] + c * n[2]];
        }
    }
    out
}

/// The stand-in for part `name`: a plain box of about the game part's size and colour.
fn stand_in_part(name: &str) -> Part {
    let (w, d, h, colour): (f32, f32, f32, [u8; 3]) = match name {
        "house" => (5.0, 5.0, 60.0, [196, 120, 96]),
        "well" => (3.0, 3.0, 22.0, [150, 160, 176]),
        "tree" => (1.6, 1.6, 52.0, [52, 120, 70]),
        "rock" => (0.8, 0.8, 9.0, [128, 124, 118]),
        "ore_rock" => (0.8, 0.8, 9.0, [150, 110, 80]),
        "boulder" => (1.6, 1.6, 22.0, [112, 108, 104]),
        "stump" => (0.7, 0.7, 8.0, [120, 86, 54]),
        "sawmill" => (2.0, 2.0, 26.0, [150, 104, 66]),
        "stonecutter" => (2.0, 2.0, 22.0, [128, 128, 136]),
        "ore_vein" => (1.0, 1.0, 64.0, [96, 92, 104]),
        "ore_vein_spread_small" => (3.0, 3.0, 0.3, [110, 110, 116]),
        "ore_vein_spread_medium" => (5.0, 5.0, 0.3, [110, 110, 116]),
        "ore_vein_spread_large" => (7.0, 7.0, 0.3, [110, 110, 116]),
        "clay_pit" => (1.0, 1.0, 0.5, [176, 120, 84]),
        "berry_bush" => (0.9, 0.9, 12.0, [60, 140, 70]),
        "wooden_crate" => (0.8, 0.8, 10.0, [168, 120, 72]),
        "brick_crate" => (0.8, 0.8, 10.0, [176, 84, 64]),
        "iron_crate" => (0.8, 0.8, 10.0, [120, 124, 132]),
        "ball_workshop" => (1.8, 1.8, 24.0, [200, 70, 64]),
        "still" => (1.6, 1.6, 30.0, [184, 120, 70]),
        // (an Apricorn tree a third taller than the forest's: its crown shows over it, as the kit's)
        tree if tree.starts_with("apricorn_") => (1.6, 1.6, 70.0, [52, 120, 70]),
        "farm" => (4.0, 5.0, 4.0, [120, 84, 56]),
        "mine" => (3.0, 3.0, 30.0, [120, 104, 92]),
        "bench" => (2.0, 2.0, 16.0, [170, 130, 90]),
        "machine" => (2.0, 1.0, 38.0, [196, 70, 64]),
        "fence" => (1.0, 0.15, 14.0, [236, 236, 236]),
        "lamp" => (0.3, 0.3, 40.0, [60, 90, 70]),
        "flowers" => (0.8, 0.8, 5.0, [230, 120, 160]),
        "path" => (1.0, 1.0, 0.5, [222, 196, 140]),
        _ => (1.0, 1.0, 12.0, [180, 180, 180]),
    };
    settle(plain_box(name, w * TILE_UNITS, d * TILE_UNITS, h, colour), true)
}

/// The stand-in ground pictures: grass (without the grid), the sides, the rim band.
fn stand_in_ground() -> (Texture, Texture, Texture) {
    let grass = super::place::picture("grass", 32, 32, |x, y| {
        let n = super::place::hash01((x * 32 + y) as u32, 7);
        let k = ((n - 0.5) * 16.0) as i32;
        [(86 + k) as u8, (150 + k) as u8, (78 + k / 2) as u8, 255]
    });
    let earth = |name: &str, top: bool| {
        super::place::picture(name, 16, 16, move |x, y| {
            let k = ((super::place::hash01((x * 16 + y) as u32, 3) - 0.5) * 20.0) as i32;
            if top && y < 5 {
                [(80 + k) as u8, (140 + k) as u8, 70, 255]
            } else {
                [(112 + k) as u8, (86 + k) as u8, (70 + k) as u8, 255]
            }
        })
    };
    (grass, earth("cliff", false), earth("rim", true))
}

/// The box round a model's corners (min, max), `None` when it has none.
pub fn extent(m: &Model) -> Option<(V3, V3)> {
    let mut it = m.meshes.iter().flat_map(|x| &x.positions).peekable();
    it.peek()?;
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in it {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    Some((lo, hi))
}

/// How far above the grass a part's lowest point stands, world units: flat things (a path, a
/// plot's soil, a building's shadow) would flicker against the grass at the same height.
pub const LIFT: f32 = 0.6;

/// A part from a model: moved so its footprint's middle is at x = z = 0 and its lowest point at
/// y = [`LIFT`], its footprint the whole tiles it covers (at least one).
fn settle(mut m: Model, stand_in: bool) -> Part {
    let Some((lo, hi)) = extent(&m) else {
        return Part { model: m, footprint: (1, 1), high: 0.0, stand_in, motion: None };
    };
    let mid = [(lo[0] + hi[0]) / 2.0, lo[1] - LIFT, (lo[2] + hi[2]) / 2.0];
    for mesh in &mut m.meshes {
        for p in &mut mesh.positions {
            *p = [p[0] - mid[0], p[1] - mid[1], p[2] - mid[2]];
        }
    }
    // a hair under a whole tile still counts as that tile (a 2-tile tree is 2.0 + rounding)
    let tiles = |a: f32| (((a / TILE_UNITS) - 0.05).ceil().max(1.0)) as u16;
    Part {
        footprint: (tiles(hi[0] - lo[0]), tiles(hi[2] - lo[2])),
        high: hi[1] - lo[1],
        model: m,
        stand_in,
        motion: None,
    }
}

/// Our own model `file` ([`PartFile::Model`]'s fields) as part `name`: standing where its file
/// puts it (its origin the footprint's middle, its feet on the grass), its footprint the whole
/// tiles round the origin that hold it; `pictures`: the game's pictures drawn for its own, by
/// name (empty without a ROM).
pub(super) fn model_part(
    name: &str,
    file: &str,
    scale: f32,
    turn: f32,
    tint: &BTreeMap<String, [u8; 3]>,
    pictures: &BTreeMap<String, Texture>,
) -> Result<Part, String> {
    let bytes = super::models::file(file).ok_or(format!("{name}: no model {file:?} built in"))?;
    let loaded = super::models::load(name, bytes, scale, turn, tint, pictures)?;
    let (lo, hi) = extent(&loaded.model).ok_or(format!("{name}: no triangles"))?;
    let tiles = |a: f32, b: f32| (((2.0 * a.abs().max(b.abs()) / TILE_UNITS) - 0.05).ceil().max(1.0)) as u16;
    Ok(Part {
        footprint: (tiles(lo[0], hi[0]), tiles(lo[2], hi[2])),
        high: hi[1] - lo[1],
        model: loaded.model,
        stand_in: false,
        motion: loaded.motion.map(Arc::new),
    })
}

/// The triangles of `materials` (all when empty) of a block model whose middles lie in the tile
/// box (x0, z0, x1, z1), with only the materials and pictures they use.
pub fn cut_piece(m: &Model, materials: &[String], tiles: [f32; 4]) -> Model {
    let t = TILE_UNITS;
    let inside =
        |p: V3| p[0] >= tiles[0] * t && p[0] <= tiles[2] * t && p[2] >= tiles[1] * t && p[2] <= tiles[3] * t;
    let mut out = Model::default();
    let mut material_of: HashMap<usize, usize> = HashMap::new();
    let mut texture_of: HashMap<usize, usize> = HashMap::new();
    for mesh in &m.meshes {
        let Some(mat) = m.materials.get(mesh.material) else { continue };
        if !materials.is_empty() && !materials.contains(&mat.name) {
            continue;
        }
        let mut cut = Mesh { material: 0, ..Default::default() };
        let mut index_of: HashMap<u32, u32> = HashMap::new();
        for tri in mesh.indices.as_chunks::<3>().0 {
            // a triangle with a corner past the end is left out (a broken model)
            let Some(ps) =
                tri.iter().map(|&i| mesh.positions.get(i as usize).copied()).collect::<Option<Vec<V3>>>()
            else {
                continue;
            };
            let middle =
                [(ps[0][0] + ps[1][0] + ps[2][0]) / 3.0, 0.0, (ps[0][2] + ps[1][2] + ps[2][2]) / 3.0];
            if !inside(middle) {
                continue;
            }
            for &i in tri {
                let next = index_of.len() as u32;
                let k = *index_of.entry(i).or_insert_with(|| {
                    let i = i as usize;
                    cut.positions.push(mesh.positions[i]);
                    if let Some(n) = mesh.normals.get(i) {
                        cut.normals.push(*n);
                    }
                    if let Some(uv) = mesh.uvs.get(i) {
                        cut.uvs.push(*uv);
                    }
                    if let Some(c) = mesh.colors.get(i) {
                        cut.colors.push(*c);
                    }
                    next
                });
                cut.indices.push(k);
            }
        }
        if cut.indices.is_empty() {
            continue;
        }
        let next = out.materials.len();
        cut.material = *material_of.entry(mesh.material).or_insert_with(|| {
            let mut mat = mat.clone();
            // (a picture number past the model's pictures: drawn untextured)
            mat.texture = mat.texture.and_then(|tex| {
                let picture = m.textures.get(tex)?;
                let n = out.textures.len();
                Some(*texture_of.entry(tex).or_insert_with(|| {
                    out.textures.push(picture.clone());
                    n
                }))
            });
            out.materials.push(mat);
            next
        });
        out.meshes.push(cut);
    }
    out
}

/// A copy of a picture scaled to 32 × 32 with the grid's lines (its left and top edges a little
/// darker): one repeat a tile, so the tiles show.
fn with_grid(t: &Texture) -> Texture {
    let n = 32;
    super::place::picture(&format!("{} grid", t.name), n, n, |x, y| {
        let (sx, sy) = (x * t.width.max(1) / n, y * t.height.max(1) / n);
        let i = (sy * t.width + sx) * 4;
        let px = t.rgba.get(i..i + 4).map_or([0, 0, 0, 255], |p| [p[0], p[1], p[2], 255]);
        let k = if x == 0 || y == 0 { GRID_DARK } else { 1.0 };
        [(px[0] as f32 * k) as u8, (px[1] as f32 * k) as u8, (px[2] as f32 * k) as u8, 255]
    })
}

#[cfg(test)]
#[path = "kit_tests.rs"]
mod tests;
