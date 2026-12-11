//! The floor under the zones' see-through water, in a flight with scenery.
//!
//! Water is drawn see-through (Route 19's pond `ike01`, alpha 0.39) and the game's blocks have
//! little or nothing under it, so a pond shows whatever lies past the hole: with scenery, the
//! forest below Route 19's plateau (looking down through the pond from the overlook, the forest
//! north of Route 19). The floor is the water's triangles copied a little below it and drawn as
//! a pond's deep: the water's own picture (the first named water material with one, `ike01`),
//! tinted deep blue-green, lit by the scene's light, and darker toward the middle (its corners'
//! colour from how far they are from the shore, the floor cut into 1-tile squares for that). The
//! water blends over it, so a pond reads as water by day and at sunset, from near and from high
//! up.
//!
//! The game itself fakes a pond's reflection: a picture of blue sky and clouds
//! ([`GAME_REFLECTION`], `mizu_sita2`) some 3 tiles under the water, seen through it. The floor
//! leaves out every square over that picture (Aspertia's south pond looks as in the game), and
//! where the zones have the picture at all, the floor elsewhere is that picture, plain, half a
//! tile down and chunkier ([`SKY_BELOW`], [`SKY_PIXEL`]: Route 19's pond reflects the sky too);
//! the tinted bed is for zones without it. The water's materials are named in the scenery file
//! ([`crate::scenery::Scenery::water`]); [`crate::scene::Scene::add_scenery`] adds the floor.

use crate::cut::{cut_poly, faces, push_poly};
use crate::model::{Cull, Material, Mesh, Model, TILE_UNITS};
use crate::scene::Block;

/// How far under its water a floor lies (world units; a tile = 16).
pub const FLOOR_BELOW: f32 = 1.0;

/// The game's own reflection under its ponds: a picture of blue sky and clouds some 3 tiles under
/// the see-through water (Aspertia's south pond: 2 triangles under all of it), which the game's
/// camera sees through the water as the sky reflected. The floor leaves out every square over
/// it, so a pond with one looks as it does in the game (Playwright, 2026-12-10: "similar to how
/// it does in the original game"); the floor only closes the holes the game leaves open.
pub const GAME_REFLECTION: &str = "mizu_sita2";

/// Where a pond has none of the game's reflection under it (Route 19's), the floor is that same
/// picture instead of the tinted bed, so every pond reflects the sky as the game's do: this far
/// under the water (half a tile; deeper, the forest under Route 19's plateau shows through)...
pub const SKY_BELOW: f32 = 8.0;
/// ... in squares of this many of its pixels (chunkier than the game's, Playwright's pick
/// 2026-12-10: "a bit more pixelated").
pub const SKY_PIXEL: usize = 2;

/// The floor's one material.
pub const FLOOR_MATERIAL: &str = "water_floor";

/// The floor's colour by the shore and in the deep (times the bed's picture).
pub const SHALLOW: [f32; 3] = [0.30, 0.55, 0.52];
/// See [`SHALLOW`].
pub const DEEP: [f32; 3] = [0.07, 0.22, 0.27];
/// The floor is deepest this far from the shore (tiles).
pub const DEEP_TILES: f32 = 3.0;

/// What the floor is drawn as: chosen once for the whole flight from its zones.
enum Bed {
    /// The game's sky picture ([`GAME_REFLECTION`]) as some zone of the flight draws it (Aspertia
    /// does): every pond of the flight shows it, plain and unlit, [`SKY_BELOW`] down, in
    /// [`SKY_PIXEL`] squares. So Route 19's pond reflects the sky because Aspertia is in the same
    /// flight: a flight of Route 19 alone would get the tinted bed.
    Sky(crate::model::Texture),
    /// No zone of the flight has the sky picture: the water's own picture (if any), lit, tinted
    /// from [`SHALLOW`] by the shore (`shore`: [`shore_edges`]) to [`DEEP`], [`FLOOR_BELOW`] down.
    Tinted { picture: Option<crate::model::Texture>, shore: Vec<([f32; 2], [f32; 2])> },
}

impl Bed {
    fn below(&self) -> f32 {
        match self {
            Bed::Sky(_) => SKY_BELOW,
            Bed::Tinted { .. } => FLOOR_BELOW,
        }
    }

    /// A corner's colour at (x, z).
    fn colour(&self, x: f32, z: f32) -> [f32; 4] {
        let Bed::Tinted { shore, .. } = self else { return [1.0; 4] };
        let d = shore.iter().map(|&(a, b)| to_segment([x, z], a, b)).fold(f32::MAX, f32::min);
        let k = (d / (DEEP_TILES * TILE_UNITS)).clamp(0.0, 1.0);
        let k = k * k * (3.0 - 2.0 * k);
        let mix = |s: f32, e: f32| s + (e - s) * k;
        [mix(SHALLOW[0], DEEP[0]), mix(SHALLOW[1], DEEP[1]), mix(SHALLOW[2], DEEP[2]), 1.0]
    }

    /// The floor's material and its pictures.
    fn material(self) -> (Material, Vec<crate::model::Texture>) {
        let (lit, picture) = match self {
            Bed::Sky(t) => (false, Some(t)),
            Bed::Tinted { picture, .. } => (true, picture),
        };
        let texture = picture.is_some().then_some(0);
        let mat =
            Material { name: FLOOR_MATERIAL.into(), texture, cull: Cull::None, lit, ..Default::default() };
        (mat, picture.into_iter().collect())
    }
}

/// The floor under every triangle the zones draw with one of the `water` materials, in the
/// world (origin 0), but not over the game's own reflection ([`GAME_REFLECTION`]), which shows
/// through the water as in the game. `None` when `water` is empty; a name no zone draws with is
/// an error (a typo would leave the pond showing the scenery).
pub fn floor(blocks: &[Block], water: &[String]) -> Result<Option<Model>, String> {
    if water.is_empty() {
        return Ok(None);
    }
    let tris = triangles(blocks, water)?;
    let reflection = drawn_with(blocks, GAME_REFLECTION);
    let bed = match picture_of(blocks, &[GAME_REFLECTION.to_string()]) {
        Some(sky) => Bed::Sky(blocky(&sky, SKY_PIXEL)),
        None => Bed::Tinted { picture: picture_of(blocks, water), shore: shore_edges(&tris) },
    };
    // the source mesh: the water's triangles lowered, its pictures' corners from x and z (a
    // repeat every 8 tiles), facing up
    let mut flat = Mesh::default();
    for t in &tris {
        for p in t {
            flat.indices.push(flat.positions.len() as u32);
            flat.positions.push([p[0], p[1] - bed.below(), p[2]]);
            flat.uvs.push([p[0] / 128.0, p[2] / 128.0]);
            flat.normals.push([0.0, 1.0, 0.0]);
            flat.colors.push([1.0; 4]);
        }
    }
    // cut into 1-tile squares (each corner coloured by the bed), none over the game's reflection
    let mut mesh = Mesh::default();
    for face in faces(&flat) {
        let (lo, hi) = face.iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), c| {
            ([lo[0].min(c.p[0]), lo[1].min(c.p[2])], [hi[0].max(c.p[0]), hi[1].max(c.p[2])])
        });
        for i in (lo[0] / TILE_UNITS).floor() as i32..(hi[0] / TILE_UNITS).ceil() as i32 {
            for j in (lo[1] / TILE_UNITS).floor() as i32..(hi[1] / TILE_UNITS).ceil() as i32 {
                let cell = [i as f32 * TILE_UNITS, j as f32 * TILE_UNITS];
                let Some(mut piece) = cut_poly(face.clone(), cell, TILE_UNITS) else { continue };
                let n = piece.len() as f32;
                let mid = piece.iter().fold([0.0; 2], |m, c| [m[0] + c.p[0] / n, m[1] + c.p[2] / n]);
                if reflection
                    .iter()
                    .any(|t| inside(mid, [t[0][0], t[0][2]], [t[1][0], t[1][2]], [t[2][0], t[2][2]]))
                {
                    continue;
                }
                for c in &mut piece {
                    c.c = bed.colour(c.p[0], c.p[2]);
                }
                push_poly(&mut mesh, &piece);
            }
        }
    }
    let (material, textures) = bed.material();
    Ok(Some(Model { meshes: vec![mesh], materials: vec![material], textures }))
}

/// The picture of the first of `water`'s materials that has one (blocks in order).
fn picture_of(blocks: &[Block], water: &[String]) -> Option<crate::model::Texture> {
    water.iter().find_map(|name| {
        blocks.iter().filter_map(|b| b.model.as_ref()).find_map(|m| {
            let mat = m.materials.iter().find(|x| &x.name == name)?;
            m.textures.get(mat.texture?).cloned()
        })
    })
}

/// `t` in squares of `n` × `n` of its pixels (each the colour of its top-left pixel), the same size.
fn blocky(t: &crate::model::Texture, n: usize) -> crate::model::Texture {
    let mut out = t.clone();
    for y in 0..t.height {
        for x in 0..t.width {
            let from = ((y / n * n) * t.width + x / n * n) * 4;
            let to = (y * t.width + x) * 4;
            out.rgba[to..to + 4].copy_from_slice(&t.rgba[from..from + 4]);
        }
    }
    out
}

/// The water's shore seen from above: every side of its triangles that no other triangle
/// shares (x, z pairs, world units).
fn shore_edges(tris: &[[[f32; 3]; 3]]) -> Vec<([f32; 2], [f32; 2])> {
    // Rust note: a side is known by its two ends rounded to a hundredth of a unit, smaller end
    // first, so the same side of two triangles gives the same key whichever way they run.
    let key = |a: [f32; 3], b: [f32; 3]| {
        let r = |p: [f32; 3]| [(p[0] * 100.0).round() as i64, (p[2] * 100.0).round() as i64];
        let (a, b) = (r(a), r(b));
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    };
    let sides: Vec<_> = tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).collect();
    let keys: Vec<_> = sides.iter().map(|&(a, b)| key(a, b)).collect();
    sides
        .iter()
        .zip(&keys)
        .filter(|(_, k)| keys.iter().filter(|x| x == k).count() == 1)
        .map(|(&(a, b), _)| ([a[0], a[2]], [b[0], b[2]]))
        .collect()
}

/// Every triangle the zones draw with one of the `water` materials, in the world (units,
/// origin 0). A name no zone draws with is an error.
pub fn triangles(blocks: &[Block], water: &[String]) -> Result<Vec<[[f32; 3]; 3]>, String> {
    let mut out = Vec::new();
    for name in water {
        let tris = drawn_with(blocks, name);
        if tris.is_empty() {
            return Err(format!("scenery: no zone draws the water material {name}"));
        }
        out.extend(tris);
    }
    Ok(out)
}

/// Every triangle the zones draw with the material `name`, in the world (units, origin 0).
fn drawn_with(blocks: &[Block], name: &str) -> Vec<[[f32; 3]; 3]> {
    let mut out = Vec::new();
    for b in blocks {
        let Some(m) = &b.model else { continue };
        let o = b.origin();
        for part in &m.meshes {
            if m.materials.get(part.material).is_none_or(|x| x.name != name) {
                continue;
            }
            let p = |i: u32| {
                let p = part.positions.get(i as usize).copied().unwrap_or_default();
                [p[0] + o[0], p[1] + o[1], p[2] + o[2]]
            };
            out.extend(part.indices.as_chunks::<3>().0.iter().map(|t| t.map(p)));
        }
    }
    out
}

/// Whether the point (x, z) (world units, seen from above) lies within `margin` units of one of
/// the water's triangles (in it, or near its shore).
pub fn near(water: &[[[f32; 3]; 3]], x: f32, z: f32, margin: f32) -> bool {
    water.iter().any(|t| {
        let [a, b, c] = t.map(|p| [p[0], p[2]]);
        inside([x, z], a, b, c)
            || [(a, b), (b, c), (c, a)].iter().any(|&(p, q)| to_segment([x, z], p, q) <= margin)
    })
}

/// Whether `p` lies in the triangle a b c (either winding), seen from above.
fn inside(p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    // which side of each edge p is on (the cross product's sign): all the same = inside
    let side = |u: [f32; 2], v: [f32; 2]| (v[0] - u[0]) * (p[1] - u[1]) - (v[1] - u[1]) * (p[0] - u[0]);
    let (s1, s2, s3) = (side(a, b), side(b, c), side(c, a));
    (s1 >= 0.0 && s2 >= 0.0 && s3 >= 0.0) || (s1 <= 0.0 && s2 <= 0.0 && s3 <= 0.0)
}

/// How far `p` is from the nearest point of the segment from `a` to `b`.
fn to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dz * dz;
    let k = if len2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / len2).clamp(0.0, 1.0) } else { 0.0 };
    ((p[0] - a[0] - k * dx).powi(2) + (p[1] - a[1] - k * dz).powi(2)).sqrt()
}

/// Whether a model is a water floor (its one material is [`FLOOR_MATERIAL`]).
pub fn is_floor(m: &Model) -> bool {
    m.materials.len() == 1 && m.materials[0].name == FLOOR_MATERIAL
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Material, TileGrid, TileKind};

    /// A block whose model has a wall ("wall") and a square pond 4 × 4 tiles ("ike01", two
    /// triangles at level 7), the pond with its picture when `pictured`.
    fn pond(pictured: bool) -> Block {
        let mesh = |p: Vec<[f32; 3]>, indices: Vec<u32>, material: usize| Mesh {
            positions: p,
            indices,
            material,
            ..Default::default()
        };
        let y = 112.0;
        let meshes = vec![
            mesh(vec![[0.0, 0.0, 0.0], [16.0, 0.0, 0.0], [0.0, 0.0, 16.0]], vec![0, 1, 2], 0),
            mesh(
                vec![[0.0, y, 0.0], [0.0, y, 64.0], [64.0, y, 64.0], [64.0, y, 0.0]],
                vec![0, 1, 2, 0, 2, 3],
                1,
            ),
        ];
        let mat = |name: &str, texture: Option<usize>| Material {
            name: name.into(),
            texture,
            ..Default::default()
        };
        let materials = vec![mat("wall", None), mat("ike01", pictured.then_some(0))];
        let mut textures = Vec::new();
        if pictured {
            textures.push(crate::model::Texture {
                name: "ike01".into(),
                width: 1,
                height: 1,
                rgba: vec![9, 9, 9, 255],
            });
        }
        Block {
            zone: 437,
            bx: 1,
            bz: 21,
            map_file: 281,
            tiles: TileGrid::filled(32, 32, TileKind::Grass.tile()),
            heights: vec![0.0; 1024],
            surface: None,
            model: Some(Model { meshes, materials, textures }),
        }
    }

    #[test]
    fn the_named_water_gets_a_pond_bed() {
        let b = pond(true);
        let f = floor(std::slice::from_ref(&b), &["ike01".into()]).unwrap().unwrap();
        assert!(is_floor(&f) && f.materials.len() == 1);
        let m = &f.meshes[0];
        // the pond's square, a unit under, in the world, cut into 1-tile squares (16 of them)
        assert_eq!(m.indices.len() / 3, 16 * 2, "not the wall");
        for p in &m.positions {
            assert_eq!(p[1], 111.0);
            assert!(p[0] >= 512.0 && p[0] <= 576.0 && p[2] >= 10752.0 && p[2] <= 10816.0, "{p:?}");
        }
        // the water's own picture, lit, deep blue-green and darker in the middle than by the shore
        assert_eq!(f.textures.len(), 1);
        assert_eq!(f.textures[0].name, "ike01");
        assert_eq!(f.materials[0].texture, Some(0));
        assert!(f.materials[0].lit);
        let colour_at = |x: f32, z: f32| {
            let k = m.positions.iter().position(|p| p[0] == x && p[2] == z).unwrap();
            m.colors[k]
        };
        let (edge, middle) = (colour_at(512.0, 10784.0), colour_at(544.0, 10784.0));
        assert_eq!(edge[..3], SHALLOW);
        assert!(middle[0] < edge[0] && middle[1] < edge[1] && middle[2] < edge[2], "{edge:?} {middle:?}");
        assert!(middle[2] > middle[0], "blue-green");
        // a water without a picture: the colours alone
        let f = floor(&[pond(false)], &["ike01".into()]).unwrap().unwrap();
        assert!(f.textures.is_empty() && f.materials[0].texture.is_none());
        assert!(floor(std::slice::from_ref(&b), &[]).unwrap().is_none(), "no water named, no floor");
        let e = floor(&[b], &["ike01".into(), "ike09".into()]).unwrap_err();
        assert_eq!(e, "scenery: no zone draws the water material ike09");
    }

    /// `pond(true)` with the game's sky picture (a 4 × 4 picture) 3 tiles under the pond's west
    /// half (block x 0 … 32).
    fn pond_with_sky() -> Block {
        let mut b = pond(true);
        let m = b.model.as_mut().unwrap();
        let y = 112.0 - 48.0;
        m.meshes.push(Mesh {
            positions: vec![[0.0, y, 0.0], [0.0, y, 64.0], [32.0, y, 64.0], [32.0, y, 0.0]],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: 2,
            ..Default::default()
        });
        m.materials.push(Material { name: GAME_REFLECTION.into(), texture: Some(1), ..Default::default() });
        let rgba = (0..16u8).flat_map(|i| [i, i, i, 255]).collect();
        m.textures.push(crate::model::Texture { name: GAME_REFLECTION.into(), width: 4, height: 4, rgba });
        b
    }

    #[test]
    fn with_the_games_sky_picture_the_floor_shows_it_and_leaves_its_own_place_open() {
        let f = floor(&[pond_with_sky()], &["ike01".into()]).unwrap().unwrap();
        let m = &f.meshes[0];
        // only the east half: the west half is over the game's picture (8 of the 16 squares)
        assert_eq!(m.indices.len() / 3, 8 * 2);
        for p in &m.positions {
            assert!(p[0] >= 544.0, "over the game's picture: {p:?}");
            assert_eq!(p[1], 112.0 - SKY_BELOW);
        }
        // the sky picture, plain and unlit, in 2 × 2 squares
        assert_eq!(f.textures[0].name, GAME_REFLECTION);
        assert!(!f.materials[0].lit);
        assert!(m.colors.iter().all(|c| *c == [1.0; 4]));
        let px = |x: usize, y: usize| f.textures[0].rgba[(y * 4 + x) * 4];
        assert_eq!((px(0, 0), px(1, 0), px(0, 1), px(1, 1)), (0, 0, 0, 0));
        assert_eq!((px(2, 2), px(3, 3)), (10, 10));
    }

    #[test]
    fn blocky_repeats_each_squares_top_left_pixel() {
        let t = crate::model::Texture {
            name: "t".into(),
            width: 3,
            height: 1,
            rgba: vec![1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3],
        };
        assert_eq!(blocky(&t, 2).rgba, vec![1, 1, 1, 1, 1, 1, 1, 1, 3, 3, 3, 3], "an odd edge keeps its own");
        assert_eq!(blocky(&t, 1), t);
    }

    #[test]
    fn near_the_water_is_in_it_or_by_its_shore() {
        let tris = triangles(&[pond(false)], &["ike01".into()]).unwrap();
        assert_eq!(tris.len(), 2);
        // the pond's square: x 512 … 576, z 10752 … 10816, world units
        assert!(near(&tris, 540.0, 10780.0, 0.0), "in it");
        assert!(near(&tris, 505.0, 10780.0, 8.0) && !near(&tris, 505.0, 10780.0, 6.0), "7 units west");
        assert!(!near(&tris, 590.0, 10830.0, 8.0), "past its corner");
    }
}
