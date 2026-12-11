//! People as flat pictures in 3D: each overworld sprite is a quad standing on its tile, turned
//! square on to the camera, as the game draws its people.
//!
//! Size and place, as in the game: a 32 × 32 sprite is 32 world units (two tiles) wide and high,
//! centred across its tile, its bottom row on the tile's ground at the tile's middle. A 64 × 64
//! one (big Pokémon) is twice that.
//!
//! The pictures come from the ROM (`mapmodel::overworld`: the model table `a/0/4/7` and the BTX0
//! texture sets in `a/0/4/8`). Map Studio reads them through its map source (with the project's
//! own sprites); the app, which has only the ROM's bytes, through [`RomSprites`].

use crate::model::{Material, Mesh, Model, Texture};
use crate::vec3::{add, cross, mul, sub, V3};
use mapmodel::overworld::{load_sprite, OverworldSprite, OverworldTable, SPRITES_NARC, TABLE_NARC};
use ndsfs::{NarcView, Rom};
use std::sync::Arc;

/// The overworld sprites of a ROM, read in place: the model table, and the sprite archive
/// `a/0/4/8` as a view on the ROM's bytes (nothing is copied until a model is asked for).
/// [`RomSprites::frames`] is the `frames_of` that [`crate::flyover::Flyover::new`] and
/// [`crate::opening::Opening::new`] take.
///
/// Rust note: `'a` ties it to the ROM's bytes: it can't outlive the [`Rom`] it was read from.
pub struct RomSprites<'a> {
    /// The model table (`a/0/4/7` file 0): which file of `files` each model is, and its kind.
    table: OverworldTable,
    /// `a/0/4/8`, in place.
    files: NarcView<'a>,
}

impl<'a> RomSprites<'a> {
    /// Reads the model table and opens the sprite archive of `rom`.
    pub fn read<B: AsRef<[u8]>>(rom: &'a Rom<B>) -> Result<RomSprites<'a>, String> {
        let narc = |p: &str| rom.narc_view(p).map_err(|e| format!("{p}: {e}"));
        let table = narc(TABLE_NARC)?;
        let table = table.file(0).ok_or(format!("{TABLE_NARC} is empty"))?;
        let table = OverworldTable::parse(table).map_err(|e| format!("{TABLE_NARC}: {e}"))?;
        Ok(RomSprites { table, files: narc(SPRITES_NARC)? })
    }

    /// Model `model`'s frames, decoded (`None`: no such model, a 3D model, or a file that
    /// doesn't read).
    pub fn frames(&self, model: u16) -> Option<OverworldSprite> {
        load_sprite(&self.table, model, |i| self.files.file(i as usize)).ok().flatten()
    }
}

/// World units per sprite pixel (a 32-pixel sprite = two 16-unit tiles).
pub const UNITS_PER_PIXEL: f32 = 1.0;

/// Texture coordinates for [`sprite_corners`]' order (v grows downward, as the DS has it).
pub const SPRITE_UV: [[f32; 2]; 4] = crate::model::CARD_UV;

/// One person drawn as its overworld sprite this frame.
#[derive(Clone, Debug)]
pub struct SpriteDraw {
    /// Who it is, in the caller's numbering (the editor: its index in the open map's events).
    pub id: usize,
    /// (model, facing): names the material, so a picture's material is stable across frames.
    pub key: (u16, u16),
    /// The picture (the frame for its facing).
    pub pic: Arc<Texture>,
    /// The bottom middle of the sprite: the middle of its tile, on the ground.
    pub foot: V3,
}

/// A sprite's corners standing on `foot`: upright, square on to the camera's `right` (which is
/// level), in the order bottom-left, bottom-right, top-right, top-left.
pub fn sprite_corners(foot: V3, right: V3, pic: &Texture) -> [V3; 4] {
    let w = pic.width as f32 * UNITS_PER_PIXEL;
    let h = pic.height as f32 * UNITS_PER_PIXEL;
    let half = mul(right, w * 0.5);
    let up = [0.0, h, 0.0];
    let bl = sub(foot, half);
    let br = add(foot, half);
    [bl, br, add(br, up), add(bl, up)]
}

/// The sprites as one model for the GPU: a mesh and a texture per sprite (alpha-cut by the
/// shaders' opaque pass: see-through texels are dropped, so nothing behind a sprite is hidden).
pub fn sprite_model(sprites: &[SpriteDraw], right: V3) -> Model {
    let mut m = Model::default();
    for s in sprites {
        let c = sprite_corners(s.foot, right, &s.pic);
        let t = m.textures.len();
        m.textures.push((*s.pic).clone());
        m.materials.push(Material {
            name: format!("sprite {} {}", s.key.0, s.key.1),
            texture: Some(t),
            clamp: [true, true],
            ..Default::default()
        });
        // facing the camera: the normal points back at it (right × up)
        let n = cross(right, [0.0, 1.0, 0.0]);
        m.meshes.push(Mesh {
            positions: c.to_vec(),
            normals: vec![n; 4],
            uvs: SPRITE_UV.to_vec(),
            colors: vec![[1.0; 4]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: t,
        });
    }
    m
}

/// Whether the pixel at (u, v) (0..1 across, 0..1 down) of `t` is drawn (not see-through).
pub fn opaque_at(t: &Texture, u: f32, v: f32) -> bool {
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return false;
    }
    let (x, y) = ((u * t.width as f32) as usize, (v * t.height as f32) as usize);
    t.rgba.get((y * t.width + x) * 4 + 3).is_some_and(|&a| a > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pic() -> Arc<Texture> {
        Arc::new(Texture {
            name: "s".into(),
            width: 2,
            height: 2,
            rgba: vec![0, 0, 0, 0, 9, 9, 9, 255, 0, 0, 0, 0, 0, 0, 0, 0],
        })
    }

    #[test]
    fn opaque_pixels() {
        let t = pic();
        assert!(!opaque_at(&t, 0.1, 0.1));
        assert!(opaque_at(&t, 0.9, 0.1));
        assert!(!opaque_at(&t, 0.9, 0.9));
        assert!(!opaque_at(&t, 1.5, 0.1));
    }

    #[test]
    fn a_sprite_stands_on_its_foot() {
        let s = SpriteDraw { id: 0, key: (9, 1), pic: pic(), foot: [8.0, 4.0, 8.0] };
        let c = sprite_corners(s.foot, [1.0, 0.0, 0.0], &s.pic);
        assert_eq!(c[0], [7.0, 4.0, 8.0]);
        assert_eq!(c[2], [9.0, 6.0, 8.0]);
        let m = sprite_model(&[s], [1.0, 0.0, 0.0]);
        assert_eq!((m.meshes.len(), m.textures.len()), (1, 1));
        assert_eq!(m.materials[0].name, "sprite 9 1");
    }

    /// The heroes and a walking Pokémon from the user's ROM, read in place
    /// (docs/OPENING_SCENE_SPIKE.md e). Skipped without a ROM.
    #[test]
    fn reads_the_heroes_from_the_rom() {
        use mapmodel::overworld::{HERO_FRAMES, HERO_KIND};
        let Some(path) = ndsfs::default_rom_path() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let rom = Rom::from_bytes(&bytes[..]).unwrap();
        let sprites = RomSprites::read(&rom).unwrap();
        for hero in [231, 240] {
            let s = sprites.frames(hero).unwrap();
            assert_eq!((s.kind, s.frames.len()), (HERO_KIND, HERO_FRAMES), "model {hero}");
            assert_eq!((s.frames[0].width, s.frames[0].height), (32, 32));
        }
        // the first walking Pokémon (0x1000 + n)
        assert!(sprites.frames(4096).is_some_and(|s| !s.frames.is_empty()));
        // an id the table doesn't have
        assert!(sprites.frames(60_000).is_none());
    }
}
