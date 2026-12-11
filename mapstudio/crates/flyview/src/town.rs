//! The town seen from above, for the flight's scenery: where the zones' blocks stand and how far
//! what they draw reaches. The hills start level with it, the clearings keep off it, and no
//! terrace wall faces it ([`crate::hills`], [`crate::clearings`]).

use crate::model::{BLOCK_TILES, TILE_UNITS};
use crate::scene::Block;

/// The town's footprint: one box (tiles x0, z0, x1, z1) round what each of the zones' blocks
/// draws (the flight's hidden materials left out), so the trees and cliffs a block draws past its
/// edges count as the town (a block without a model is its own square); and the blocks' squares
/// themselves (their top-left tiles).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Town {
    /// The boxes, one a block.
    pub boxes: Vec<[f32; 4]>,
    /// The blocks' squares: their top-left tiles (each [`BLOCK_TILES`] across).
    pub squares: Vec<(i32, i32)>,
}

impl Town {
    /// The footprint of `blocks` (the zones'), `hide` = the flight's hidden materials.
    pub fn of(blocks: &[Block], hide: &[String]) -> Town {
        let n = BLOCK_TILES as f32;
        let boxes = blocks
            .iter()
            .map(|b| {
                let square =
                    [(b.bx as f32) * n, (b.bz as f32) * n, (b.bx as f32 + 1.0) * n, (b.bz as f32 + 1.0) * n];
                let Some(m) = &b.model else { return square };
                let o = b.origin();
                let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                let shown = m
                    .meshes
                    .iter()
                    .filter(|x| m.materials.get(x.material).is_none_or(|mat| !hide.contains(&mat.name)));
                for p in shown.flat_map(|x| &x.positions) {
                    let (x, z) = ((p[0] + o[0]) / TILE_UNITS, (p[2] + o[2]) / TILE_UNITS);
                    r = [r[0].min(x), r[1].min(z), r[2].max(x), r[3].max(z)];
                }
                if r[0] > r[2] {
                    square
                } else {
                    r
                }
            })
            .collect();
        let k = BLOCK_TILES as i32;
        let squares = blocks.iter().map(|b| (b.bx as i32 * k, b.bz as i32 * k)).collect();
        Town { boxes, squares }
    }

    /// How far (x, z) is from the footprint (tiles; 0 on it, very far when there is no town).
    pub fn distance(&self, x: f32, z: f32) -> f32 {
        self.boxes
            .iter()
            .map(|b| {
                let dx = (b[0] - x).max(x - b[2]).max(0.0);
                let dz = (b[1] - z).max(z - b[3]).max(0.0);
                (dx * dx + dz * dz).sqrt()
            })
            .fold(f32::MAX, f32::min)
    }

    /// Whether the tile (x, z) lies on one of the zones' blocks.
    pub fn on_block(&self, x: f32, z: f32) -> bool {
        let n = BLOCK_TILES as f32;
        self.squares.iter().any(|&(bx, bz)| {
            let (bx, bz) = (bx as f32, bz as f32);
            x >= bx && x < bx + n && z >= bz && z < bz + n
        })
    }

    /// The middle of the box round the whole footprint (tiles), `None` without a town.
    pub fn middle(&self) -> Option<[f32; 2]> {
        let first = self.boxes.first()?;
        let r = self
            .boxes
            .iter()
            .fold(*first, |a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        Some([(r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TileGrid, TileKind};

    #[test]
    fn a_block_without_a_model_is_its_own_square() {
        let b = Block {
            zone: 427,
            bx: 1,
            bz: 22,
            map_file: 280,
            tiles: TileGrid::filled(32, 32, TileKind::Grass.tile()),
            heights: vec![0.0; 1024],
            surface: None,
            model: None,
        };
        let t = Town::of(&[b], &[]);
        assert_eq!(t.boxes, [[32.0, 704.0, 64.0, 736.0]]);
        assert_eq!(t.squares, [(32, 704)]);
        assert!(t.on_block(32.0, 704.0) && t.on_block(63.9, 735.9) && !t.on_block(64.0, 720.0));
        assert_eq!(t.distance(30.0, 720.0), 2.0);
        assert_eq!(t.middle(), Some([48.0, 720.0]));
    }
}
