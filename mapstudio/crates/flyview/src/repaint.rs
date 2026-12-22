//! A map's pictures repainted for a flight: the game draws its trees for a camera looking down,
//! so the lower half of a tree's picture (hidden behind the next row from above) is one flat dark
//! teal shadow that looks wrong from the ground. A timeline's `repaint` copies rows of a
//! material's picture (the leafy middle of the canopy) over others (the shadowed lower half),
//! only where both are drawn, so the outline stays; only in the flight: the ROM is never changed.

use crate::model::Model;
use serde::Deserialize;

/// Rows of one material's picture painted over with others.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Repaint {
    /// The material's name (`mapstudio --materials` lists them).
    pub material: String,
    /// The rows painted over, first and last (pixels from the top).
    pub rows: [usize; 2],
    /// The rows copied there, first and last, repeated as often as the painted rows need.
    pub from: [usize; 2],
}

/// The refusals for a timeline's checks: ranges the wrong way round.
pub fn problems(list: &[Repaint]) -> Vec<String> {
    list.iter()
        .filter(|r| r.rows[0] > r.rows[1] || r.from[0] > r.from[1])
        .map(|r| format!("repaint: {}: rows and from must be [first, last]", r.material))
        .collect()
}

/// `m` with `list`'s rows repainted in the pictures of the materials they name (a picture that
/// several materials share changes for all of them). Rows past the picture's height are left.
pub fn repainted(m: &Model, list: &[Repaint]) -> Model {
    let mut out = m.clone();
    for r in list {
        for mat in m.materials.iter().filter(|mat| mat.name == r.material) {
            let Some(t) = mat.texture.and_then(|i| out.textures.get_mut(i)) else { continue };
            let (w, h) = (t.width, t.height);
            let period = r.from[1] - r.from[0] + 1;
            let src = t.rgba.clone();
            for y in r.rows[0]..=r.rows[1].min(h.saturating_sub(1)) {
                let sy = r.from[0] + (y - r.rows[0]) % period;
                if sy >= h {
                    continue;
                }
                for x in 0..w {
                    let (d, s) = ((y * w + x) * 4, (sy * w + x) * 4);
                    // only where both are drawn: the tree's outline stays its own
                    if src[d + 3] > 0 && src[s + 3] > 0 {
                        t.rgba[d..d + 3].copy_from_slice(&src[s..s + 3]);
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Material, Texture};

    /// A 2 × 4 picture: rows 0-1 leafy (10, 20), row 2 shadow (99), row 3 see-through.
    fn model() -> Model {
        let px = |v: u8, a: u8| [v, v, v, a];
        let rows = [
            px(10, 255),
            px(10, 255),
            px(20, 255),
            px(20, 0),
            px(99, 255),
            px(99, 255),
            px(99, 0),
            px(99, 0),
        ];
        Model {
            textures: vec![Texture { name: "tree".into(), width: 2, height: 4, rgba: rows.concat() }],
            materials: vec![Material { name: "ki03ax".into(), texture: Some(0), ..Default::default() }],
            ..Default::default()
        }
    }

    #[test]
    fn the_shadow_rows_take_the_leafy_rows_where_both_are_drawn() {
        let r = [Repaint { material: "ki03ax".into(), rows: [2, 3], from: [0, 1] }];
        let t = &repainted(&model(), &r).textures[0].rgba;
        assert_eq!(&t[16..24], &[10, 10, 10, 255, 10, 10, 10, 255], "row 2 from row 0");
        assert_eq!(&t[24..32], &[99, 99, 99, 0, 99, 99, 99, 0], "row 3 isn't drawn: kept");
        assert_eq!(&t[0..16], &model().textures[0].rgba[0..16], "the leafy rows are kept");
        // a see-through pixel in the copied row leaves the one under it as it was
        let r = [Repaint { material: "ki03ax".into(), rows: [2, 2], from: [1, 1] }];
        let t = &repainted(&model(), &r).textures[0].rgba;
        assert_eq!(&t[16..24], &[20, 20, 20, 255, 99, 99, 99, 255]);
    }

    #[test]
    fn other_materials_and_bad_ranges() {
        let r = [Repaint { material: "grass".into(), rows: [2, 3], from: [0, 1] }];
        assert_eq!(repainted(&model(), &r).textures, model().textures);
        let bad = [Repaint { material: "x".into(), rows: [5, 2], from: [0, 1] }];
        assert_eq!(problems(&bad).len(), 1);
    }
}
