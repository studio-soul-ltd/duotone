//! The ground's real shape under people's feet: each tile's one or two sloped triangles, as the
//! game works them out (`mapfmt::terrain`), so a person mid-step between a flat tile and a
//! slope, on stairs or on the overlook's terrace stands exactly on the ground, never floating or
//! sunk (docs/OPENING_SCENE_PLAN.md branch 2, "People in the world").
//!
//! A [`Surface`] is made once per map block ([`Surface::of`]) and answers the height anywhere
//! inside it ([`Surface::height`]). Where a block has none (a generated map, ground edited in the
//! editor), [`centre_blend`] gives a smooth guess from the tiles' middle heights.

use crate::model::{Tile, TileKind};
use mapfmt::terrain::{TerrainTables, TILE_FX, UNIT_FX};
use mapfmt::MapFile;

/// The map people stand on: its tiles and the ground's height.
///
/// Rust note: a *trait* is a set of methods a type promises to have, like an interface. Code
/// written for `&dyn Ground` works with any type that implements it. A method with a body here
/// (`ground_at`) is a *default*: a type gets it for free and may write its own instead (a
/// [`crate::scene::Scene`] does, with the real slopes).
pub trait Ground {
    /// The tile at (x, z) (tiles across the whole matrix), `None` where there is no map.
    fn tile(&self, x: i32, z: i32) -> Option<Tile>;
    /// The ground's height at the middle of tile (x, z) in world units, `None` where there is
    /// no map.
    fn height(&self, x: i32, z: i32) -> Option<f32>;
    /// The ground's height under any spot (x, z): tiles with fractions, tile 3 covering
    /// 3.0..4.0 (so a person on tile 3 stands at 3.5). By default blended from the tiles'
    /// middles ([`centre_blend`]).
    fn ground_at(&self, x: f32, z: f32) -> Option<f32> {
        centre_blend(self, x, z)
    }
}

/// True when people can stand on (x, z): floor or grass (not a wall, fence or water).
pub fn walkable(ground: &dyn Ground, x: i32, z: i32) -> bool {
    ground.tile(x, z).is_some_and(|t| matches!(t.kind(), TileKind::Floor | TileKind::Grass))
}

/// One flat sheet over a tile: its height at the tile's north-west corner and how much it
/// rises per tile going east (`gx`) and south (`gz`), in world units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Slope {
    /// Height at the north-west corner (world units).
    pub h: f32,
    /// Rise per tile to the east.
    pub gx: f32,
    /// Rise per tile to the south.
    pub gz: f32,
}

impl Slope {
    /// The height at (fx, fz) inside the tile (0..1 each, fz growing south).
    pub fn at(&self, fx: f32, fz: f32) -> f32 {
        self.h + self.gx * fx + self.gz * fz
    }
}

/// A tile's ground: two triangles cut corner to corner (the same sheet twice for a plain tile).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TilePlanes {
    /// The first triangle's sheet.
    pub first: Slope,
    /// The second triangle's sheet.
    pub second: Slope,
    /// The first triangle is the north-east half (`fx > fz`); else the north-west one
    /// (`fx + fz < 1`). The game's bit 31 of the tile's second word.
    pub north_east: bool,
}

impl TilePlanes {
    /// The height at (fx, fz) inside the tile (0..1 each).
    pub fn at(&self, fx: f32, fz: f32) -> f32 {
        let first = if self.north_east { fx > fz } else { fx + fz < 1.0 };
        if first {
            self.first.at(fx, fz)
        } else {
            self.second.at(fx, fz)
        }
    }

    /// The height at the tile's middle (what the game stands a person on).
    pub fn centre(&self) -> f32 {
        self.at(0.5, 0.5)
    }
}

/// The ground of one map block, tile by tile (row by row, like its tiles).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Surface {
    /// Tiles across.
    pub width: usize,
    /// Tiles down.
    pub height: usize,
    /// Each tile's planes.
    pub tiles: Vec<TilePlanes>,
}

impl Surface {
    /// A map file's ground, exactly as the game works it out (`None` for a map without tiles or
    /// without the game's lists; see [`crate::scene::heights`]). A tile whose planes can't be
    /// read is level at 0, as the editor's heights have it.
    pub fn of(m: &MapFile, tables: Option<&TerrainTables>) -> Option<Surface> {
        let g = &m.permissions;
        if g.tiles.is_empty() || (tables.is_none() && g.wide.is_empty()) {
            return None;
        }
        let half = g.width as i32 * TILE_FX / 2;
        let mut tiles = Vec::with_capacity(g.tiles.len());
        for tz in 0..g.height {
            for tx in 0..g.width {
                // the tile's north-west corner, fx32 from the block's middle (the game's frame)
                let (x0, z0) = (tx as i32 * TILE_FX - half, tz as i32 * TILE_FX - half);
                let north_east = g.get(tx, tz).is_some_and(|t| t.raw[7] & 0x80 != 0);
                // a point well inside each triangle picks its plane
                let (a, b) =
                    if north_east { ((0.75, 0.25), (0.25, 0.75)) } else { ((0.25, 0.25), (0.75, 0.75)) };
                let sheet = |(fx, fz): (f32, f32)| -> Slope {
                    let at = |x: i32, z: i32| (x0 + x, z0 + z);
                    let (px, pz) = at((fx * TILE_FX as f32) as i32, (fz * TILE_FX as f32) as i32);
                    let Some(plane) = g.plane_at(tables, px, pz) else { return Slope::default() };
                    let h = |x: i32, z: i32| {
                        plane.height(x0 + x, z0 + z).map_or(0.0, |v| v as f32 / UNIT_FX as f32)
                    };
                    let corner = h(0, 0);
                    Slope { h: corner, gx: h(TILE_FX, 0) - corner, gz: h(0, TILE_FX) - corner }
                };
                tiles.push(TilePlanes { first: sheet(a), second: sheet(b), north_east });
            }
        }
        Some(Surface { width: g.width, height: g.height, tiles })
    }

    /// The height at (x, z) in the block's own tiles with fractions (tile 3 covers 3.0..4.0),
    /// `None` outside the block.
    pub fn height(&self, x: f32, z: f32) -> Option<f32> {
        if x < 0.0 || z < 0.0 {
            return None;
        }
        let (tx, tz) = (x.floor() as usize, z.floor() as usize);
        if tx >= self.width || tz >= self.height {
            return None;
        }
        Some(self.tiles[tz * self.width + tx].at(x - tx as f32, z - tz as f32))
    }

    /// True when this ground has the tile-middle `heights` a block shows (within 1/16 unit):
    /// a block whose ground was edited since keeps its own heights and drops the surface.
    pub fn agrees_with(&self, heights: &[f32]) -> bool {
        heights.len() == self.tiles.len()
            && self.tiles.iter().zip(heights).all(|(t, h)| (t.centre() - h).abs() <= 1.0 / 16.0)
    }
}

/// The ground's height at (x, z) (tiles across the whole matrix, with fractions: tile 3 covers
/// 3.0..4.0) from the tiles' middle heights only, blended between the four nearest middles. Exact
/// on level ground and on even slopes; at a crease it cuts the corner a little. Used where no
/// [`Surface`] is known.
///
/// Rust note: `impl Ground + ?Sized` takes any ground, including a `dyn Ground` (whose size
/// isn't known when compiling: `?Sized` allows that), so the trait's default method can pass
/// `self` here.
pub fn centre_blend(ground: &(impl Ground + ?Sized), x: f32, z: f32) -> Option<f32> {
    let (u, v) = (x - 0.5, z - 0.5);
    let (i, j) = (u.floor() as i32, v.floor() as i32);
    let (fu, fv) = (u - i as f32, v - j as f32);
    let corners = [
        (ground.height(i, j), (1.0 - fu) * (1.0 - fv)),
        (ground.height(i + 1, j), fu * (1.0 - fv)),
        (ground.height(i, j + 1), (1.0 - fu) * fv),
        (ground.height(i + 1, j + 1), fu * fv),
    ];
    let (mut sum, mut weight) = (0.0, 0.0);
    for (h, w) in corners {
        if let Some(h) = h {
            sum += h * w;
            weight += w;
        }
    }
    // the tile itself always counts, even when its weight is tiny (the map's edge)
    if weight < 1e-4 {
        return ground.height(x.floor() as i32, z.floor() as i32);
    }
    Some(sum / weight)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::collision;

    fn flat(h: f32) -> Slope {
        Slope { h, gx: 0.0, gz: 0.0 }
    }

    #[test]
    fn a_split_tile_uses_the_right_half() {
        // north-west half level at 0, south-east half a ramp rising 16 to the south-east
        let t = TilePlanes {
            first: flat(0.0),
            second: Slope { h: -16.0, gx: 16.0, gz: 16.0 },
            north_east: false,
        };
        assert_eq!(t.at(0.1, 0.1), 0.0);
        assert!((t.at(0.9, 0.9) - 12.8).abs() < 1e-4);
        // on the cut the two agree
        assert!((t.at(0.5, 0.5) - 0.0).abs() < 1e-4);
        let ne = TilePlanes { north_east: true, ..t };
        assert_eq!(ne.at(0.9, 0.1), 0.0, "fx > fz: the first");
    }

    #[test]
    fn surface_heights_and_agreement() {
        // two tiles: level at 8, then a ramp from 8 up to 24 going east
        let s = Surface {
            width: 2,
            height: 1,
            tiles: vec![
                TilePlanes { first: flat(8.0), second: flat(8.0), north_east: false },
                TilePlanes {
                    first: Slope { h: 8.0, gx: 16.0, gz: 0.0 },
                    second: Slope { h: 8.0, gx: 16.0, gz: 0.0 },
                    north_east: false,
                },
            ],
        };
        assert_eq!(s.height(0.5, 0.5), Some(8.0));
        // mid-step from the level tile onto the ramp: exactly the ground, no corner cut
        assert_eq!(s.height(1.0, 0.5), Some(8.0));
        assert_eq!(s.height(1.25, 0.5), Some(12.0));
        assert_eq!(s.height(2.5, 0.5), None);
        assert!(s.agrees_with(&[8.0, 16.0]));
        assert!(!s.agrees_with(&[8.0, 20.0]));
    }

    /// A row of tiles whose middles rise 4 a tile.
    struct Ramp;
    impl Ground for Ramp {
        fn tile(&self, x: i32, z: i32) -> Option<Tile> {
            ((0..10).contains(&x) && z == 0).then(|| Tile::new(0, collision::FLOOR))
        }
        fn height(&self, x: i32, z: i32) -> Option<f32> {
            self.tile(x, z).map(|_| x as f32 * 4.0)
        }
    }

    #[test]
    fn centre_blend_follows_an_even_slope() {
        // between the middles of tiles 2 and 3: halfway between 8 and 12
        assert!((centre_blend(&Ramp, 3.0, 0.5).unwrap() - 10.0).abs() < 1e-4);
        assert!((centre_blend(&Ramp, 2.5, 0.5).unwrap() - 8.0).abs() < 1e-4);
        // off the map's row: the nearest middles still count
        assert!(centre_blend(&Ramp, 2.5, 0.9).is_some());
        assert_eq!(centre_blend(&Ramp, 50.0, 50.0), None);
    }
}
