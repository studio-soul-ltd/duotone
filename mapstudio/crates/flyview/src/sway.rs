//! The map bending in the wind in a flight: a timeline's `sway` names materials (a tree's
//! upright sheet, its canopy layers) and how far their tops move. The vertex shader moves them
//! with the plan's `wind` (`duo_sway`, `duo_wind`: [`crate::model::Bend`]); only in the flight:
//! the ROM is never changed.
//!
//! An upright picture bends by its height (its top row moves the whole reach, its bottom row
//! stays put), so a tree leans from its trunk. A flat layer at one height (a canopy ring, the
//! tuft on top) moves all of it by one `share`: give it the share the upright sheet has at that
//! height, and the layers move with the sheet as one tree.

use crate::model::{Bend, Model, TILE_UNITS};
use serde::Deserialize;

/// One material that bends in the wind.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Sway {
    /// The material's name (`mapstudio --materials` lists them).
    pub material: String,
    /// How far its top moves, tiles.
    pub reach: f32,
    /// The whole material's share of `reach` (0..1); left out = by the picture's height.
    #[serde(default)]
    pub share: Option<f32>,
}

/// The refusals for a timeline's checks: a negative reach, a share outside 0..1.
pub fn problems(list: &[Sway]) -> Vec<String> {
    let mut out = Vec::new();
    for s in list {
        if s.reach.is_nan() || s.reach < 0.0 {
            out.push(format!("sway: {}: reach must be 0 or more", s.material));
        }
        if s.share.is_some_and(|k| !(0.0..=1.0).contains(&k)) {
            out.push(format!("sway: {}: share must be 0 to 1", s.material));
        }
    }
    out
}

/// `m` with the materials `list` names bending (the last entry for a name wins).
pub fn swaying(m: &Model, list: &[Sway]) -> Model {
    let mut out = m.clone();
    for mat in &mut out.materials {
        if let Some(s) = list.iter().rev().find(|s| s.material == mat.name) {
            mat.bend = Bend { reach: s.reach * TILE_UNITS, share: s.share };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Material;

    fn model(names: &[&str]) -> Model {
        Model {
            materials: names.iter().map(|n| Material { name: (*n).into(), ..Default::default() }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn only_the_named_materials_bend_by_tiles() {
        let list = [Sway { material: "ki03ax".into(), reach: 0.25, share: None }];
        let m = swaying(&model(&["ki03ax", "grass01ax"]), &list);
        assert_eq!(m.materials[0].bend, Bend { reach: 0.25 * TILE_UNITS, share: None });
        assert_eq!(m.materials[1].bend, Bend::default());
    }

    #[test]
    fn a_flat_layer_keeps_its_share() {
        let list = [Sway { material: "ki03bx".into(), reach: 0.2, share: Some(0.38) }];
        assert_eq!(swaying(&model(&["ki03bx"]), &list).materials[0].bend.share, Some(0.38));
    }

    #[test]
    fn bad_numbers_are_refused() {
        let list = [
            Sway { material: "a".into(), reach: -1.0, share: None },
            Sway { material: "b".into(), reach: 0.2, share: Some(1.5) },
            Sway { material: "c".into(), reach: 0.2, share: Some(0.5) },
        ];
        let p = problems(&list);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p[0].contains("a:") && p[1].contains("b:"));
    }
}
