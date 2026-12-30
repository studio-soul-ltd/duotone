//! The big models a place's own code stands in it: no map file names them, so a zone read from
//! its map files alone lacks them. Drayden's Gym is the one we draw: the stone dragon whose head he
//! stands on (docs/MAP_STUDIO.md, the module table).

use crate::model::{building_model, Model};
use ndsfs::Rom;
use std::ops::Range;
use std::sync::Arc;

/// Some models of one archive that stand together in a zone.
struct Landmark {
    zone: u32,
    archive: &'static str,
    /// The archive's files, each a model, all with the same origin.
    files: Range<usize>,
    /// Where that origin stands (world units).
    at: [f32; 3],
}

/// Every landmark we know.
const LANDMARKS: [Landmark; 1] = [
    // The dragon in four pieces, foot to head. The place is the Gym's own (overlay 99, 0x21EFC40:
    // fx32 0x100000, 0, 0x100000 for each piece). They stand as they rest: their animations (files
    // 4-7) play as the player rides up, and start and end within a unit or so of it.
    Landmark { zone: 121, archive: "a/1/6/0", files: 0..4, at: [256.0, 0.0, 256.0] },
];

/// Whether any of `zones` has a landmark (a reader without the ROM at hand asks before it opens
/// it).
pub fn any(zones: &[u32]) -> bool {
    LANDMARKS.iter().any(|l| zones.contains(&l.zone))
}

/// The landmarks of `zones`, placed in the world (as [`crate::scene::Scene::scenery`] holds
/// models).
pub fn read<B: AsRef<[u8]>>(rom: &Rom<B>, zones: &[u32]) -> Result<Vec<Arc<Model>>, String> {
    let mut models = Vec::new();
    for l in LANDMARKS.iter().filter(|l| zones.contains(&l.zone)) {
        let narc = rom.narc_view(l.archive).map_err(|e| format!("{}: {e}", l.archive))?;
        for i in l.files.clone() {
            let file = narc.file(i).ok_or(format!("{} has no file {i}", l.archive))?;
            let (model, textures) =
                mapmodel::load_map_model(file, None).map_err(|e| format!("{} file {i}: {e}", l.archive))?;
            let mut model = building_model(model, textures);
            for p in model.meshes.iter_mut().flat_map(|m| &mut m.positions) {
                *p = crate::vec3::add(*p, l.at);
            }
            models.push(Arc::new(model));
        }
    }
    Ok(models)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TILE_UNITS;

    #[test]
    fn only_a_place_with_one_opens_the_rom_for_it() {
        assert!(any(&[5, 121]));
        assert!(!any(&[502]));
    }

    /// With a ROM: Drayden (tile 15, 13) stands on the dragon's head, 59 tiles up.
    #[test]
    fn draydens_dragon_is_under_his_feet() {
        let Some(path) = ndsfs::default_rom_path() else { return eprintln!("no ROM: skipped") };
        let rom = Rom::open(&path).unwrap();
        let plan = crate::plan::Plan { zones: vec![121], ..Default::default() };
        let scene = crate::scene::Scene::read_plan(&rom, &plan).unwrap();
        assert_eq!(scene.scenery.len(), 4);
        let (x, z) = (15.5 * TILE_UNITS, 13.5 * TILE_UNITS);
        let head: Vec<[f32; 3]> = scene.scenery[3].meshes.iter().flat_map(|m| m.positions.clone()).collect();
        let near = |p: &&[f32; 3]| (p[0] - x).hypot(p[2] - z) < 3.0 * TILE_UNITS;
        let top = head.iter().filter(near).map(|p| p[1] / TILE_UNITS).fold(0.0, f32::max);
        assert!((58.0..62.0).contains(&top), "the head's top is at {top}");
    }
}
