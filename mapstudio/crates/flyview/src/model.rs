//! The things a scene is made of: map tiles (8 bytes each, kept whole), and 3D models (meshes,
//! materials, pictures) in the shape the renderer ([`crate::gl`]) draws. Map Studio's editor uses
//! the same types (its `data.rs` re-exports them).
//!
//! Positions: tiles are counted across the whole matrix (block `bx` covers tiles `32 bx ..
//! 32 bx + 31`), `x` to the east and `z` to the south, like the game. In 3D a tile is 16 world
//! units and `y` is up.

// Rust note: `serde` turns Rust values into JSON and back. `#[derive(Serialize, Deserialize)]`
// writes that code for us, field by field.
use serde::{Deserialize, Serialize};

/// Tiles across and down one map block (every Black 2 map file is 32 × 32 tiles).
pub const BLOCK_TILES: usize = 32;

/// World units per tile in the 3D view (the game's own scale).
pub const TILE_UNITS: f32 = 16.0;

/// Common behaviour values (tile byte 4): mapfmt's, named for the view.
pub mod behaviour {
    use mapfmt::map as m;
    /// Nothing special.
    pub const NONE: u8 = m::BEHAVIOUR_NONE;
    /// Tall grass (wild Pokémon; collision 0x24). 31 with 0x80 is the game's plain ground.
    pub const GRASS: u8 = m::BEHAVIOUR_GRASS;
    /// Dark (very tall) grass (collision 0x24).
    pub const DARK_GRASS: u8 = m::BEHAVIOUR_DARK_GRASS;
    /// The behaviours that are grass.
    pub const GRASSES: [u8; 2] = m::GRASS_BEHAVIOURS;
    /// Surfable water.
    pub const WATER: u8 = m::BEHAVIOUR_WATER;
}

/// Common collision values (tile byte 6; bit 0 set = blocked): mapfmt's, named for the view.
pub mod collision {
    use mapfmt::map as m;
    /// Walkable floor.
    pub const FLOOR: u8 = m::COLLISION_FLOOR;
    /// Walkable floor (a second kind the game uses as much).
    pub const FLOOR2: u8 = m::COLLISION_FLOOR2;
    /// A wall, tree, rock: can't walk here.
    pub const BLOCKED: u8 = m::COLLISION_BLOCKED;
    /// A ledge tile (jump down it one way; the direction is in the behaviour, 0x72–0x75).
    pub const LEDGE: u8 = m::COLLISION_LEDGE;
    /// Water (blocked bit clear, but only Surf gets you on it).
    pub const WATER: u8 = m::COLLISION_WATER;
    /// Tall grass: bit 0x04 = a step rolls an encounter (docs/MAP_STUDIO.md "Dungeons").
    pub const GRASS: u8 = m::COLLISION_GRASS;
}

/// One tile of a map block: 8 bytes, kept whole so nothing we don't understand is lost.
///
/// Rust note: `#[derive(...)]` asks the compiler to write common code for us: `Clone`/`Copy`
/// (copy the value), `PartialEq`/`Eq` (compare with `==`), `Debug` (print with `{:?}`),
/// `Default` (all zeros).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Tile {
    /// The tile's 8 bytes as the map file stores them.
    pub raw: [u8; 8],
}

impl Tile {
    /// A tile with only a behaviour and a collision value set.
    pub fn new(behaviour: u8, collision: u8) -> Tile {
        let mut raw = [0u8; 8];
        raw[4] = behaviour;
        raw[6] = collision;
        Tile { raw }
    }

    /// Byte 4: what the tile does (4 grass, 63 water, ...).
    pub fn behaviour(&self) -> u8 {
        self.raw[4]
    }

    /// Byte 6: whether it can be walked on (bit 0 set = blocked).
    pub fn collision(&self) -> u8 {
        self.raw[6]
    }

    /// The broad kind of the tile, for colours and the 3D view.
    pub fn kind(&self) -> TileKind {
        TileKind::of(self.behaviour(), self.collision())
    }

    /// The 8 bytes as hex, `"0000000031008000"` (the edit file's way of writing a tile).
    pub fn to_hex(&self) -> String {
        // Rust note: iterators chain: `iter()` walks the bytes, `map` turns each into text,
        // `collect` gathers them into one `String`.
        self.raw.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Reads [`Tile::to_hex`]'s text back. `None` if it isn't 16 hex digits.
    pub fn from_hex(s: &str) -> Option<Tile> {
        if s.len() != 16 {
            return None;
        }
        let mut raw = [0u8; 8];
        for (i, b) in raw.iter_mut().enumerate() {
            // Rust note: `.ok()?` turns a failed parse into `None` and returns it at once.
            *b = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
        }
        Some(Tile { raw })
    }
}

/// What kind of ground a tile is, worked out from its two bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TileKind {
    /// Walkable.
    Floor,
    /// Walkable tall grass.
    Grass,
    /// Water.
    Water,
    /// A ledge.
    Ledge,
    /// Can't be walked on.
    Blocked,
}

impl TileKind {
    /// The kind of a tile with these behaviour and collision bytes.
    pub fn of(behaviour: u8, collision: u8) -> TileKind {
        // Rust note: `match` compares a value against patterns, top to bottom; `if` after a
        // pattern ("a guard") adds a condition. The first one that fits wins.
        match (behaviour, collision) {
            (0x72..=0x75, _) => TileKind::Ledge,
            (behaviour::WATER, _) | (_, collision::WATER) => TileKind::Water,
            (_, c) if c & 1 == 1 => TileKind::Blocked,
            (b, _) if behaviour::GRASSES.contains(&b) => TileKind::Grass,
            _ => TileKind::Floor,
        }
    }

    /// A typical tile of this kind (what the generator and the paint presets write).
    pub fn tile(self) -> Tile {
        match self {
            TileKind::Floor => Tile::new(behaviour::NONE, collision::FLOOR),
            TileKind::Grass => Tile::new(behaviour::GRASS, collision::GRASS),
            TileKind::Water => Tile::new(behaviour::WATER, collision::WATER),
            TileKind::Ledge => Tile::new(0x75, collision::LEDGE), // the common (horizontal) ledge
            TileKind::Blocked => Tile::new(behaviour::NONE, collision::BLOCKED),
        }
    }
}

/// A grid of tiles: one map block (32 × 32).
#[derive(Clone, PartialEq, Debug)]
pub struct TileGrid {
    /// Tiles across.
    pub width: usize,
    /// Tiles down.
    pub height: usize,
    /// Row by row: tile (x, z) is `tiles[z * width + x]`.
    pub tiles: Vec<Tile>,
}

impl TileGrid {
    /// A grid filled with one tile.
    pub fn filled(width: usize, height: usize, tile: Tile) -> TileGrid {
        TileGrid { width, height, tiles: vec![tile; width * height] }
    }

    /// The tile at (x, z), or `None` outside the grid.
    pub fn get(&self, x: usize, z: usize) -> Option<Tile> {
        if x < self.width && z < self.height {
            Some(self.tiles[z * self.width + x])
        } else {
            None
        }
    }

    /// Sets the tile at (x, z); does nothing outside the grid.
    pub fn set(&mut self, x: usize, z: usize, tile: Tile) {
        if x < self.width && z < self.height {
            self.tiles[z * self.width + x] = tile;
        }
    }
}

/// A piece of a 3D model: triangles that share one material.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Mesh {
    /// Corner positions in world units (a tile = 16).
    pub positions: Vec<[f32; 3]>,
    /// Corner normals (may be empty).
    pub normals: Vec<[f32; 3]>,
    /// Texture coordinates (0..1 across the texture; may go past 1 to repeat).
    pub uvs: Vec<[f32; 2]>,
    /// Corner colours, RGBA 0..1 (may be empty = white).
    pub colors: Vec<[f32; 4]>,
    /// Three corners per triangle.
    pub indices: Vec<u32>,
    /// Index into [`Model::materials`].
    pub material: usize,
}

/// Which faces of a material's triangles are hidden (the GL view uses it; the CPU painter draws
/// both sides).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Cull {
    /// Both sides are drawn (the default for made-up models).
    #[default]
    None,
    /// Back faces are hidden (counter-clockwise = front), as most DS map polygons are.
    Back,
    /// Front faces are hidden.
    Front,
    /// Nothing is drawn.
    Both,
}

/// How a mesh looks.
///
/// Rust note: `#[derive(Default)]` gives every field its "empty" value (`false`, 0, `None`), so
/// `Material { name, texture, ..Default::default() }` is a plain material: both sides drawn,
/// texture repeating, modulate mode, unlit.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Material {
    /// Its name in the model file.
    pub name: String,
    /// Index into [`Model::textures`], if it has a picture.
    pub texture: Option<usize>,
    /// Which faces are hidden.
    pub cull: Cull,
    /// The texture's edge texels stretch on across (s, `[0]`) / down (t, `[1]`) instead of repeating.
    pub clamp: [bool; 2],
    /// Every other repeat is mirrored across / down (only when it repeats).
    pub flip: [bool; 2],
    /// The DS polygon mode: 0 modulate (texture × colour), 1 decal, 2 toon / highlight, 3 shadow.
    pub polygon_mode: u8,
    /// The DS lights light it (else only its vertex colours count, as on most map models).
    pub lit: bool,
    /// How it bends in the wind (a flight's: [`crate::sway`]); the default stays still.
    pub bend: Bend,
}

/// How a material bends in the wind: its top moves up to `reach` world units downwind and back,
/// each part by its share. The vertex shader moves it (`duo_sway`, `duo_wind`); the model's
/// numbers never change.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Bend {
    /// How far its top moves, world units (0 = still).
    pub reach: f32,
    /// Each part's share of the reach: `None` = by the picture's height (its top row moves the
    /// whole reach, its bottom row stays: an upright picture, a tree's sheet or a grass blade);
    /// `Some(share)` = the whole material by one share (a flat layer at one height, a canopy).
    pub share: Option<f32>,
}

/// A picture, 8 bits per channel, row by row.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Texture {
    /// Its name in the model file.
    pub name: String,
    /// Pixels across.
    pub width: usize,
    /// Pixels down.
    pub height: usize,
    /// `width * height * 4` bytes: red, green, blue, alpha.
    pub rgba: Vec<u8>,
}

/// One map block's 3D model, in the block's own coordinates (0..512 across and down).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Model {
    /// Its triangles.
    pub meshes: Vec<Mesh>,
    /// Its materials.
    pub materials: Vec<Material>,
    /// Its pictures.
    pub textures: Vec<Texture>,
}

/// `mapmodel`'s model and textures in our shape: positions moved by +256 across and down (block
/// corner at 0), each material's alpha folded into its meshes' colours.
pub fn from_mapmodel(m: mapmodel::Model, textures: Vec<mapmodel::Texture>) -> Model {
    convert(m, textures, BLOCK_TILES as f32 * TILE_UNITS / 2.0)
}

/// A building's model in our shape, in its own units (its origin = where the map file's entry
/// stands), not moved to a block's corner as [`from_mapmodel`] does.
pub fn building_model(m: mapmodel::Model, textures: Vec<mapmodel::Texture>) -> Model {
    convert(m, textures, 0.0)
}

/// `mapmodel`'s model in our shape, its positions moved by `shift` across and down.
fn convert(m: mapmodel::Model, textures: Vec<mapmodel::Texture>, shift: f32) -> Model {
    let materials: Vec<Material> = m
        .materials
        .iter()
        .map(|x| Material {
            name: x.name.clone(),
            texture: x.texture,
            cull: match x.cull {
                mapmodel::Cull::None => Cull::None,
                mapmodel::Cull::Back => Cull::Back,
                mapmodel::Cull::Front => Cull::Front,
                mapmodel::Cull::Both => Cull::Both,
            },
            clamp: [!x.repeat_s, !x.repeat_t],
            flip: [x.flip_s, x.flip_t],
            polygon_mode: x.polygon_mode,
            lit: x.lights != 0,
            bend: Bend::default(),
        })
        .collect();
    let meshes = m
        .meshes
        .into_iter()
        .map(|mesh| {
            let alpha = m.materials.get(mesh.material).map_or(1.0, |x| x.alpha);
            Mesh {
                positions: mesh.positions.iter().map(|p| [p[0] + shift, p[1], p[2] + shift]).collect(),
                normals: mesh.normals,
                uvs: mesh.uvs,
                colors: mesh.colors.iter().map(|c| [c[0], c[1], c[2], c[3] * alpha]).collect(),
                indices: mesh.indices,
                material: mesh.material,
            }
        })
        .collect();
    let textures = textures.into_iter().map(picture).collect();
    Model { meshes, materials, textures }
}

/// `mapmodel`'s picture in our shape.
pub fn picture(t: mapmodel::Texture) -> Texture {
    Texture { name: t.name, width: t.width as usize, height: t.height as usize, rgba: t.rgba }
}

/// The corners' picture coordinates of a card (bottom-left, bottom-right, top-right, top-left).
pub const CARD_UV: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// A card's two triangles (corners as [`CARD_UV`]).
pub const CARD_INDICES: [u32; 6] = [0, 1, 2, 0, 2, 3];

/// Adds one quad to `mesh`: its `corners` in [`CARD_UV`]'s order (bottom-left, bottom-right,
/// top-right, top-left), each with `normal` and `colour`, the picture's `uvs` on them, and its
/// two triangles ([`CARD_INDICES`] after the mesh's corners so far). The one place a particle
/// effect, a battle picture or a Unown writes its camera-facing quad.
pub fn push_quad(
    mesh: &mut Mesh,
    corners: [[f32; 3]; 4],
    normal: [f32; 3],
    colour: [f32; 4],
    uvs: [[f32; 2]; 4],
) {
    let base = mesh.positions.len() as u32;
    mesh.positions.extend_from_slice(&corners);
    mesh.normals.extend_from_slice(&[normal; 4]);
    mesh.colors.extend_from_slice(&[colour; 4]);
    mesh.uvs.extend_from_slice(&uvs);
    mesh.indices.extend(CARD_INDICES.map(|i| base + i));
}

/// A shadow's eight triangles over its 3 × 3 grid of corners (row by row).
pub const SHADOW_INDICES: [u32; 24] =
    [0, 3, 4, 0, 4, 1, 1, 4, 5, 1, 5, 2, 3, 6, 7, 3, 7, 4, 4, 7, 8, 4, 8, 5];

/// A card drawn with one shared picture: a person's or a Pokémon's card, a shadow, a sign. What
/// [`crate::gl::GlScene::set_cards`] draws: the picture is uploaded to the GPU the first time it
/// is seen and kept there, so a frame sends only the corners (docs/MAP_STUDIO.md "The card
/// layer").
///
/// Rust note: `Arc<Texture>` is a shared picture: cloning the `Arc` copies a pointer, not the
/// pixels, and the renderer knows the picture again by that pointer. The shape is plain
/// fixed-size data, so a frame's cards need no allocation beyond their list.
#[derive(Clone, Debug)]
pub struct PictureMesh {
    /// The picture (drawn clamped at its edges, nearest texel, as sprites are).
    pub pic: std::sync::Arc<Texture>,
    /// Where it stands.
    pub shape: CardShape,
}

/// A card's corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardShape {
    /// Upright: four corners (as [`CARD_UV`]), one normal, one colour.
    Upright {
        /// Bottom-left, bottom-right, top-right, top-left.
        corners: [[f32; 3]; 4],
        /// Toward the eye's side.
        normal: [f32; 3],
        /// The tint (RGBA).
        color: [f32; 4],
    },
    /// Lying on the ground: a 3 × 3 grid of corners, row by row (picture coordinates 0, ½, 1
    /// each way), facing up, untinted.
    Shadow {
        /// The corners.
        grid: [[f32; 3]; 9],
    },
}

impl CardShape {
    /// Its corners.
    pub fn positions(&self) -> &[[f32; 3]] {
        match self {
            CardShape::Upright { corners, .. } => corners,
            CardShape::Shadow { grid } => grid,
        }
    }

    /// Its triangles (indices into [`CardShape::positions`]).
    pub fn indices(&self) -> &'static [u32] {
        match self {
            CardShape::Upright { .. } => &CARD_INDICES,
            CardShape::Shadow { .. } => &SHADOW_INDICES,
        }
    }

    /// Corner `k`'s normal, picture coordinates and colour.
    pub fn vertex(&self, k: usize) -> ([f32; 3], [f32; 2], [f32; 4]) {
        match self {
            CardShape::Upright { normal, color, .. } => (*normal, CARD_UV[k % 4], *color),
            CardShape::Shadow { .. } => {
                let (i, j) = (k % 3, k / 3);
                ([0.0, 1.0, 0.0], [i as f32 * 0.5, j as f32 * 0.5], [1.0; 4])
            }
        }
    }

    /// Its tint (the shadow's is white).
    pub fn color(&self) -> [f32; 4] {
        self.vertex(0).2
    }
}

/// A copy of `model` without the meshes whose material's name is in `hide` (a flythrough's
/// `hide`: e.g. a route's flat grey backdrop wall that only makes sense from the game's camera).
pub fn without_materials(model: &Model, hide: &[String]) -> Model {
    let mut out = model.clone();
    out.meshes.retain(|me| {
        let name = model.materials.get(me.material).map_or("", |m| m.name.as_str());
        !hide.iter().any(|h| h == name)
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_materials_lose_their_meshes() {
        let mut m = Model::default();
        for name in ["ground", "backdrop"] {
            m.materials.push(Material { name: name.into(), ..Default::default() });
        }
        for i in 0..2 {
            m.meshes.push(Mesh { material: i, ..Default::default() });
        }
        let kept = without_materials(&m, &["backdrop".to_string()]);
        assert_eq!(kept.meshes.len(), 1);
        assert_eq!(kept.meshes[0].material, 0);
    }

    #[test]
    fn tile_hex_round_trip() {
        let t = Tile { raw: [1, 2, 3, 4, 31, 0, 0x80, 0xff] };
        assert_eq!(t.to_hex(), "010203041f0080ff");
        assert_eq!(Tile::from_hex(&t.to_hex()), Some(t));
        assert_eq!(Tile::from_hex("zz"), None);
    }

    #[test]
    fn tile_kinds() {
        assert_eq!(Tile::new(behaviour::GRASS, collision::GRASS).kind(), TileKind::Grass);
        assert_eq!(TileKind::of(6, 0x24), TileKind::Grass); // dark grass
        assert_eq!(TileKind::of(31, 0x80), TileKind::Floor); // the game's plain ground
        assert_eq!(Tile::new(behaviour::NONE, collision::BLOCKED).kind(), TileKind::Blocked);
        assert_eq!(Tile::new(0x73, collision::LEDGE).kind(), TileKind::Ledge);
        assert_eq!(TileKind::of(0, 0x16), TileKind::Water);
        assert_eq!(TileKind::of(0, 0x88), TileKind::Floor);
        for k in [TileKind::Floor, TileKind::Grass, TileKind::Water, TileKind::Ledge, TileKind::Blocked] {
            assert_eq!(k.tile().kind(), k);
        }
    }
}
