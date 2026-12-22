//! Making new map geometry: a flat grid of textured quads, and whole models written from
//! scratch (one node, one material, one shape) in the shape of a real map model.
//!
//! What a map model needs (found by reading all 1,065 in the ROM; see docs/MAP_STUDIO.md):
//!
//! - one node (a transform; map models' is the identity: flags 0xF807, then 1.0 as fx16);
//! - render commands `26 00 00 00 00` (node 0's matrix, kept in stack slot 0), `02 00 01`
//!   (node 0 visible), `0B` (scale vertices up by `pos_scale`), then `04 m 05 s` per shape (bind
//!   material m, draw shape s), `2B` (scale back down), `01` (end), padded with zeros to 4 bytes;
//! - materials that name their texture and palette through the texture / palette dictionaries:
//!   the game binds them by name to the map's texture set (`a/0/1/4`), so a material can only
//!   use textures that set has;
//! - the info block's counts and bounding box, which are exactly (checked on every model):
//!   vertices / polygons / triangles / quads summed over the display lists (`DisplayList::counts`),
//!   and the box = the vertices' bounds × `pos_scale` / `box_scale`.

use crate::dict::Name;
use crate::gpu::{self, DisplayList};
use crate::model::{Binding, Material, Model, Shape};
use crate::{Error, Result};

/// One map tile in fx16 model units (16 world units / pos_scale 64 × 4096).
pub const TILE: i32 = 1024;

/// A flat grid of quads, `cells` × `cells`, each `cell_tiles` map tiles wide, centred on the
/// model's origin (a map block is 32 tiles: −16..16), at height `y` (fx16). Every quad shows
/// the whole texture (`tex_w` × `tex_h` texels) once, facing up.
pub fn flat_grid(cells: i32, cell_tiles: i32, y: i32, tex_w: i32, tex_h: i32) -> Result<DisplayList> {
    let size = cell_tiles * TILE;
    let half = cells * size / 2;
    if half > 0x7FFF || y.abs() > 0x7FFF {
        return Err(Error::Format("grid doesn't fit in the fx16 vertex range".into()));
    }
    let (s1, t1) = ((tex_w * 16) as i16, (tex_h * 16) as i16);
    let mut cmds = vec![gpu::begin(1), gpu::normal(0.0, 1.0, 0.0)];
    for row in 0..cells {
        for col in 0..cells {
            let x0 = -half + col * size;
            let z0 = -half + row * size;
            let (x1, z1) = (x0 + size, z0 + size);
            // Counter-clockwise seen from above (the side the materials draw: front faces).
            for (x, z, s, t) in [(x0, z0, 0, 0), (x0, z1, 0, t1), (x1, z1, s1, t1), (x1, z0, s1, 0)] {
                cmds.push(gpu::texcoord(s, t));
                cmds.push(gpu::vtx16(x as i16, y as i16, z as i16));
            }
        }
    }
    cmds.push(gpu::end());
    Ok(DisplayList::pack(cmds))
}

/// The render commands for drawing `pairs` of (material, shape) with node 0, as map models do.
pub fn map_sbc(pairs: &[(u8, u8)]) -> Vec<u8> {
    let mut sbc = vec![0x26, 0, 0, 0, 0, 0x02, 0, 1, 0x0B];
    for &(m, s) in pairs {
        sbc.extend_from_slice(&[0x04, m, 0x05, s]);
    }
    sbc.extend_from_slice(&[0x2B, 0x01]);
    while !sbc.len().is_multiple_of(4) {
        sbc.push(0);
    }
    sbc
}

/// The length of a single-node map model's head: `26 00 00 00 00` or `06 00 00 00` (node 0's
/// description, the second without matrix-stack bits), then `02 00 01` (node 0 visible) and
/// `0B` (scale up).
pub fn map_sbc_head(sbc: &[u8]) -> Option<usize> {
    for head in [&[0x26u8, 0, 0, 0, 0, 0x02, 0, 1, 0x0B][..], &[0x06, 0, 0, 0, 0x02, 0, 1, 0x0B][..]] {
        if sbc.starts_with(head) {
            return Some(head.len());
        }
    }
    None
}

/// A single-node map model's render commands, split around the draw commands: the head
/// (see [`map_sbc_head`]), the middle (material `04` / `24` /
/// `44` m and shape `05` s commands only), then `2B 01` (scale down, end) and padding. `None`
/// for anything else: 1,046 of the game's 1,065 map models take extra shapes this way; the
/// other 19 have several nodes or other commands (`dsmodel/tests/bake_rom.rs` lists them).
pub fn map_sbc_middle(sbc: &[u8]) -> Option<&[u8]> {
    let rest = sbc.get(map_sbc_head(sbc)?..)?;
    let mut i = 0;
    while let Some(&op) = rest.get(i) {
        match op {
            0x04 | 0x24 | 0x44 | 0x05 => i += 2,
            0x2B => break,
            _ => return None,
        }
    }
    let tail = rest.get(i..)?;
    if tail.len() < 2 || tail[0] != 0x2B || tail[1] != 0x01 || tail[2..].iter().any(|&b| b != 0) {
        return None;
    }
    rest.get(..i)
}

/// The (material, shape) pairs of a plain map model's render commands (`map_sbc`'s form).
pub fn map_sbc_pairs(sbc: &[u8]) -> Option<Vec<(u8, u8)>> {
    let mid = map_sbc_middle(sbc)?;
    let pairs: Vec<(u8, u8)> = mid
        .chunks(4)
        .filter(|c| c.len() == 4 && c[0] == 0x04 && c[2] == 0x05)
        .map(|c| (c[1], c[3]))
        .collect();
    (map_sbc(&pairs) == sbc).then_some(pairs)
}

/// `sbc` with `pairs` of (material, shape) drawn after everything it draws already.
pub fn sbc_with(sbc: &[u8], pairs: &[(u8, u8)]) -> Option<Vec<u8>> {
    let mid = map_sbc_middle(sbc)?;
    let mut out = sbc[..map_sbc_head(sbc)?].to_vec();
    out.extend_from_slice(mid);
    for &(m, s) in pairs {
        out.extend_from_slice(&[0x04, m, 0x05, s]);
    }
    out.extend_from_slice(&[0x2B, 0x01]);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
    Some(out)
}

/// Sets the info block's counts and bounding box from the shapes (as Nintendo's converter does).
pub fn refresh_info(m: &mut Model) -> Result<()> {
    let (mut sum, mut lo, mut hi) = ((0, 0, 0, 0), [i32::MAX; 3], [i32::MIN; 3]);
    for s in &m.shapes {
        let dl = DisplayList::parse(&s.dl)?;
        let c = dl.counts();
        sum = (sum.0 + c.0, sum.1 + c.1, sum.2 + c.2, sum.3 + c.3);
        for v in dl.vertices() {
            for a in 0..3 {
                lo[a] = lo[a].min(v[a]);
                hi[a] = hi[a].max(v[a]);
            }
        }
    }
    let i = &mut m.info;
    i.nodes = m.nodes.len() as u8;
    i.materials = m.materials.len() as u8;
    i.shapes = m.shapes.len() as u8;
    (i.vertices, i.polygons, i.triangles, i.quads) = (sum.0 as u16, sum.1 as u16, sum.2 as u16, sum.3 as u16);
    if lo[0] <= hi[0] {
        let t = m.nodes.first().map_or([0; 3], |(_, d)| node_translation(d));
        i.bbox = fit_box_scale(i, lo, hi, t)?;
    }
    Ok(())
}

/// The bounding box of vertices from `lo` to `hi` (fx16) under a node moved by `t` (fx32), in
/// the info block's numbers. When it doesn't fit their 16 bits, the box's scale (`box_scale`,
/// fx32) is doubled until it does, its inverse (`inv_box_scale` = 2^24 / `box_scale`) kept in
/// step: a model that grew (more shapes, moved copies) keeps a box the game can read. A box that
/// already fits leaves both as they were (the game's own models come back unchanged).
pub fn fit_box_scale(
    i: &mut crate::model::Info,
    lo: [i32; 3],
    hi: [i32; 3],
    t: [i32; 3],
) -> Result<[i16; 6]> {
    // In world units a vertex is v / 4096 × pos_scale / 4096 + the node's translation
    // t / 4096, and a box value b stands for b / 4096 × box_scale / 4096, so
    // b = (v × pos_scale + t × 4096) / box_scale.
    let ps = i.pos_scale as i64;
    let at = |a: usize| lo[a] as i64 * ps + t[a] as i64 * 4096;
    let size = |a: usize| (hi[a] - lo[a]) as i64 * ps;
    let wanted = [at(0), at(1), at(2), size(0), size(1), size(2)];
    loop {
        let bs = i.box_scale as i64;
        if bs <= 0 {
            return Err(Error::Format(format!("box_scale {bs} isn't above 0")));
        }
        // Rust note: `collect` into `Option<Vec<_>>` gives `None` as soon as one item is `None`.
        let fit: Option<Vec<i16>> = wanted.iter().map(|&v| i16::try_from(v / bs).ok()).collect();
        if let Some(b) = fit {
            return Ok([b[0], b[1], b[2], b[3], b[4], b[5]]);
        }
        i.box_scale = i.box_scale.checked_mul(2).ok_or_else(|| {
            Error::Format("the bounding box doesn't fit even at the largest box_scale".into())
        })?;
        i.inv_box_scale = ((1i64 << 24) / i64::from(i.box_scale)) as i32;
    }
}

/// A node's translation (fx32 x, y, z), or zeros when its flags (bit 0) say it has none.
pub fn node_translation(d: &[u8]) -> [i32; 3] {
    let flags = u16::from_le_bytes([d[0], d[1]]);
    if flags & 1 != 0 || d.len() < 16 {
        return [0; 3];
    }
    let w = |at: usize| i32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
    [w(4), w(8), w(12)]
}

/// Every vertex of every shape moved by `d` (fx16), info refreshed.
pub fn translate_model(m: &mut Model, d: [i32; 3]) -> Result<()> {
    for s in &mut m.shapes {
        let mut dl = DisplayList::parse(&s.dl)?;
        dl.translate(d)?;
        s.dl = dl.to_bytes();
    }
    refresh_info(m)
}

/// A new model written from scratch with one node, one material and one shape: the material's
/// GPU state copied from `like` (the block's real model), bound to the same texture and palette
/// by name, and `like`'s node (the identity). Nothing else of `like` is kept.
pub fn minimal_model(like: &Model, material: usize, shape: DisplayList) -> Result<Model> {
    let mat = like.materials.get(material).ok_or_else(|| Error::Format("no such material".into()))?;
    // Rust note: a closure (an inline function) that can use `material` and `mat` from here.
    let find = |list: &[Binding]| -> Result<Name> {
        list.iter()
            .find(|b| b.materials.contains(&(material as u8)))
            .map(|b| b.name)
            .ok_or_else(|| Error::Format(format!("material {:?} has no texture / palette", mat.name)))
    };
    let tex = find(&like.textures)?;
    let pal = find(&like.palettes)?;
    let node = like.nodes.first().cloned().ok_or_else(|| Error::Format("model has no node".into()))?;
    let mut m = Model {
        info: like.info.clone(),
        nodes: vec![node],
        sbc: map_sbc(&[(0, 0)]),
        materials: vec![Material { name: mat.name, data: mat.data.clone() }],
        textures: vec![Binding { name: tex, materials: vec![0], flag: 0 }],
        palettes: vec![Binding { name: pal, materials: vec![0], flag: 0 }],
        shapes: vec![Shape { name: Name::new("polygon0"), tag: 0, flags: 0x5, dl: shape.to_bytes() }],
        evp: vec![],
    };
    refresh_info(&mut m)?;
    Ok(m)
}

/// A heightfield terrain for one map block: `heights` are the 33 × 33 tile corners (fx16, row
/// by row, north to south), `kinds` the 32 × 32 tiles' material numbers (indexes into
/// `materials`, each with its texture size in texels). Each tile is one quad showing its
/// material's texture once, lit by the quad's slope. One display list per material that's used,
/// so the model binds each material once (as Nintendo's models do).
pub fn terrain(heights: &[i32], kinds: &[u8], tex_sizes: &[(i32, i32)]) -> Result<Vec<(u8, DisplayList)>> {
    if heights.len() != 33 * 33 || kinds.len() != 32 * 32 {
        return Err(Error::Format("terrain needs 33 × 33 heights and 32 × 32 tiles".into()));
    }
    let h = |x: usize, z: usize| heights[z * 33 + x];
    let mut out = Vec::new();
    for (k, &(tw, th)) in tex_sizes.iter().enumerate() {
        let mut cmds = vec![gpu::begin(1)];
        let (s1, t1) = ((tw * 16) as i16, (th * 16) as i16);
        for tz in 0..32 {
            for tx in 0..32 {
                if kinds[tz * 32 + tx] as usize != k {
                    continue;
                }
                // The quad's normal from its two diagonals' slopes (cross product), normalised.
                let (dx, dz) = (
                    ((h(tx + 1, tz) + h(tx + 1, tz + 1)) - (h(tx, tz) + h(tx, tz + 1))) as f32 / 2.0,
                    ((h(tx, tz + 1) + h(tx + 1, tz + 1)) - (h(tx, tz) + h(tx + 1, tz))) as f32 / 2.0,
                );
                let t = TILE as f32;
                let (nx, ny, nz) = (-dx * t, t * t, -dz * t);
                let len = (nx * nx + ny * ny + nz * nz).sqrt();
                cmds.push(gpu::normal(nx / len, ny / len, nz / len));
                let x0 = (tx as i32 - 16) * TILE;
                let z0 = (tz as i32 - 16) * TILE;
                for (cx, cz, s, tt) in [(0, 0, 0, 0), (0, 1, 0, t1), (1, 1, s1, t1), (1, 0, s1, 0)] {
                    cmds.push(gpu::texcoord(s, tt));
                    let y = h(tx + cx, tz + cz);
                    cmds.push(gpu::vtx16(
                        (x0 + cx as i32 * TILE) as i16,
                        y as i16,
                        (z0 + cz as i32 * TILE) as i16,
                    ));
                }
            }
        }
        if cmds.len() > 1 {
            cmds.push(gpu::end());
            out.push((k as u8, DisplayList::pack(cmds)));
        }
    }
    Ok(out)
}

/// A new model from scratch with several shapes: `parts` = (material number in `like`, display
/// list). Materials are copied from `like` and bound to their textures / palettes by name; one
/// shape per part, drawn with its material.
pub fn model_from_parts(like: &Model, parts: &[(usize, DisplayList)]) -> Result<Model> {
    let node = like.nodes.first().cloned().ok_or_else(|| Error::Format("model has no node".into()))?;
    let mut m = Model {
        info: like.info.clone(),
        nodes: vec![node],
        sbc: Vec::new(),
        materials: Vec::new(),
        textures: Vec::new(),
        palettes: Vec::new(),
        shapes: Vec::new(),
        evp: vec![],
    };
    let mut pairs = Vec::new();
    for (i, (material, dl)) in parts.iter().enumerate() {
        let mat = like.materials.get(*material).ok_or_else(|| Error::Format("no such material".into()))?;
        // reuse a material already copied
        let idx = match m.materials.iter().position(|x| x.name == mat.name) {
            Some(j) => j,
            None => {
                m.materials.push(mat.clone());
                let j = m.materials.len() - 1;
                for (from, to) in [(&like.textures, &mut m.textures), (&like.palettes, &mut m.palettes)] {
                    let name = from
                        .iter()
                        .find(|b| b.materials.contains(&(*material as u8)))
                        .map(|b| b.name)
                        .ok_or_else(|| {
                            Error::Format(format!("material {:?} has no texture / palette", mat.name))
                        })?;
                    match to.iter_mut().find(|b| b.name == name) {
                        Some(b) => b.materials.push(j as u8),
                        None => to.push(Binding { name, materials: vec![j as u8], flag: 0 }),
                    }
                }
                j
            }
        };
        m.shapes.push(Shape {
            name: Name::new(&format!("polygon{i}")),
            tag: 0,
            flags: 0x5,
            dl: dl.to_bytes(),
        });
        pairs.push((idx as u8, i as u8));
    }
    m.sbc = map_sbc(&pairs);
    refresh_info(&mut m)?;
    Ok(m)
}

/// `POLYGON_ATTR` bit 14: "depth test equal" (draw where the depth matches what's there, ±0x200
/// in the Z-buffer) instead of "less".
pub const DEPTH_EQUAL: u32 = 1 << 14;

/// Makes a material a **decal**: its polygons use the depth test "equal" (material +0x0C
/// `POLYGON_ATTR` bit 14; the mask at +0x10 lets the material's bit through, it's set too).
///
/// Why: the DS's Z-buffer keeps a vertex's depth only to 1/16384 of z/w (melonDS `GPU3D.cpp`:
/// `((z * 0x4000 / w) + 0x3FFF) * 0x200`), and the field camera's near plane is 1 world unit, so
/// a layer a fraction of a unit above the ground (a leaf path at +0.5) is sometimes in front of
/// it, sometimes behind, changing as the camera moves: it flashes (Floccesy Woods, 2026-11-28).
/// A decal drawn over **exactly the same vertices** as the ground under it gets exactly the
/// same depths, so "equal" always passes, whichever is drawn first.
pub fn set_depth_equal(m: &mut Material) {
    for at in [0x0C, 0x10] {
        let mut w = u32::from_le_bytes([m.data[at], m.data[at + 1], m.data[at + 2], m.data[at + 3]]);
        w |= DEPTH_EQUAL;
        m.data[at..at + 4].copy_from_slice(&w.to_le_bytes());
    }
}

/// A material's original texture size in texels (material +0x20 / +0x22).
pub fn material_size(m: &Material) -> (i32, i32) {
    let w = u16::from_le_bytes([m.data[0x20], m.data[0x21]]) as i32;
    let h = u16::from_le_bytes([m.data[0x22], m.data[0x23]]) as i32;
    (w, h)
}

/// Sets a material's original texture size (material +0x20 / +0x22): the size the texture it
/// binds really has, when that is another than the one it was made with.
pub fn set_material_size(m: &mut Material, w: u16, h: u16) {
    m.data[0x20..0x22].copy_from_slice(&w.to_le_bytes());
    m.data[0x22..0x24].copy_from_slice(&h.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_material_takes_a_new_texture_size() {
        let mut m = Material { name: Name::new("stone"), data: vec![0; 0x2C] };
        set_material_size(&mut m, 64, 32);
        assert_eq!(material_size(&m), (64, 32));
        assert!(m.data[..0x20].iter().all(|&b| b == 0), "only the size changes");
    }

    #[test]
    fn sbc_pairs_round_trip() {
        let pairs = vec![(0u8, 0u8), (1, 1), (0, 2)];
        assert_eq!(map_sbc_pairs(&map_sbc(&pairs)), Some(pairs));
        assert_eq!(map_sbc_pairs(&[0x26, 0, 0]), None);
        // 0x24 / 0x44 material commands are kept, ours go last
        let odd = [0x26, 0, 0, 0, 0, 0x02, 0, 1, 0x0B, 0x24, 3, 0x05, 0, 0x2B, 0x01, 0];
        assert_eq!(map_sbc_pairs(&odd), None);
        let more = sbc_with(&odd, &[(4, 1)]).unwrap();
        assert_eq!(
            more,
            [0x26, 0, 0, 0, 0, 0x02, 0, 1, 0x0B, 0x24, 3, 0x05, 0, 0x04, 4, 0x05, 1, 0x2B, 0x01, 0]
        );
    }

    #[test]
    fn grid_counts() {
        let dl = flat_grid(4, 2, 0, 32, 32).unwrap();
        assert_eq!(dl.counts(), (64, 16, 0, 16));
        assert_eq!(map_sbc(&[(0, 0)]), vec![0x26, 0, 0, 0, 0, 2, 0, 1, 0x0B, 4, 0, 5, 0, 0x2B, 1, 0]);
    }
}

#[cfg(test)]
mod terrain_tests {
    use super::*;

    #[test]
    fn terrain_splits_by_material() {
        let heights = vec![0; 33 * 33];
        let mut kinds = vec![0u8; 32 * 32];
        kinds[0] = 1;
        let parts = terrain(&heights, &kinds, &[(32, 32), (16, 16)]).unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].1.counts().3, 1023);
        assert_eq!(parts[1].1.counts().3, 1);
    }
}
