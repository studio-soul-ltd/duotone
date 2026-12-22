//! Wavefront OBJ (+ its MTL materials): the oldest common model format, exported by nearly
//! everything.
//!
//! Read: `v` (with optional r g b after x y z), `vt`, `vn`, `f` (v, v/vt, v//vn, v/vt/vn,
//! negative = counted from the end), `usemtl`, `mtllib`; MTL `newmtl`, `Kd`, `d` / `Tr`,
//! `map_Kd` (a PNG beside the model). Faces of 3 or 4 corners stay as they are, bigger ones
//! become a fan of triangles. `o` / `g` / `s` and everything else are ignored. OBJ's texture v
//! runs bottom-up, so it is flipped to the DS's top-down.

use crate::{bad, pngread, Result, Scene, SrcMaterial, SrcMesh};
use std::collections::HashMap;
use std::path::Path;

/// Reads an `.obj` (its `.mtl` and textures are looked for beside it).
pub fn load(path: &Path) -> Result<Scene> {
    let text = std::fs::read_to_string(path)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    parse(&text, &|name| {
        if name.contains("..") || Path::new(name).is_absolute() {
            return bad(format!("{name}: only files beside the model are read"));
        }
        Ok(std::fs::read(dir.join(name))?)
    })
}

/// Reads OBJ text; `open` fetches a file the OBJ names (MTL, PNG) by its name.
///
/// Rust note: `&dyn Fn(&str) -> Result<Vec<u8>>` is "any function or closure with this
/// signature", so tests can hand in files from memory.
pub fn parse(text: &str, open: &dyn Fn(&str) -> Result<Vec<u8>>) -> Result<Scene> {
    let mut scene = Scene { unit_scale: 16.0, ..Default::default() };
    let mut pos: Vec<[f32; 3]> = Vec::new();
    let mut col: Vec<[f32; 4]> = Vec::new();
    let mut tex: Vec<[f32; 2]> = Vec::new();
    let mut nrm: Vec<[f32; 3]> = Vec::new();
    // Material name → index; meshes by material.
    let mut mat_index: HashMap<String, usize> = HashMap::new();
    let mut mesh_of: HashMap<usize, usize> = HashMap::new();
    // Rust note: a `HashMap` keyed by (position, uv, normal) indices, so a corner used by many
    // faces becomes one vertex of the mesh.
    let mut corner_of: Vec<HashMap<(usize, usize, usize), u32>> = Vec::new();
    let mut current: Option<usize> = None;
    let mut any_color = false;

    for (ln, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let mut it = line.split_whitespace();
        let Some(tag) = it.next() else { continue };
        let nums =
            |it: std::str::SplitWhitespace| -> Vec<f32> { it.filter_map(|t| t.parse().ok()).collect() };
        match tag {
            "v" => {
                let v = nums(it);
                if v.len() < 3 {
                    return bad(format!("line {}: vertex with fewer than 3 numbers", ln + 1));
                }
                pos.push([v[0], v[1], v[2]]);
                if v.len() >= 6 {
                    any_color = true;
                    col.push([v[3], v[4], v[5], 1.0]);
                } else {
                    col.push([1.0; 4]);
                }
            }
            "vt" => {
                let v = nums(it);
                tex.push([*v.first().unwrap_or(&0.0), 1.0 - *v.get(1).unwrap_or(&0.0)]);
            }
            "vn" => {
                let v = nums(it);
                if v.len() >= 3 {
                    nrm.push(crate::math::normalize([v[0], v[1], v[2]]));
                }
            }
            "mtllib" => {
                let name = line["mtllib".len()..].trim();
                match open(name) {
                    Ok(bytes) => {
                        read_mtl(&String::from_utf8_lossy(&bytes), open, &mut scene, &mut mat_index)?;
                    }
                    Err(e) => scene.note(format!("MTL file {name} not read: {e}")),
                }
            }
            "usemtl" => {
                let name = line["usemtl".len()..].trim().to_string();
                let idx = *mat_index.entry(name.clone()).or_insert_with(|| {
                    scene.materials.push(SrcMaterial::new(&name));
                    scene.materials.len() - 1
                });
                current = Some(idx);
            }
            "f" => {
                let mat = match current {
                    Some(m) => m,
                    None => {
                        let idx = *mat_index.entry("default".into()).or_insert_with(|| {
                            scene.materials.push(SrcMaterial::new("default"));
                            scene.materials.len() - 1
                        });
                        current = Some(idx);
                        idx
                    }
                };
                let mi = *mesh_of.entry(mat).or_insert_with(|| {
                    scene.meshes.push(SrcMesh { material: mat, ..Default::default() });
                    corner_of.push(HashMap::new());
                    scene.meshes.len() - 1
                });
                let mut face = Vec::new();
                for t in it {
                    // Rust note: a closure turning "3" / "-1" / "" into a 0-based index.
                    let resolve = |s: Option<&str>, len: usize| -> Result<usize> {
                        match s.filter(|s| !s.is_empty()) {
                            None => Ok(usize::MAX),
                            Some(s) => {
                                let v: i64 = s.parse().map_err(|_| {
                                    crate::Error::Format(format!("line {}: bad index {s:?}", ln + 1))
                                })?;
                                let i = if v < 0 { len as i64 + v } else { v - 1 };
                                if i < 0 || i as usize >= len {
                                    return bad(format!("line {}: index {v} out of range", ln + 1));
                                }
                                Ok(i as usize)
                            }
                        }
                    };
                    let mut parts = t.split('/');
                    let p = resolve(parts.next(), pos.len())?;
                    if p == usize::MAX {
                        return bad(format!("line {}: face corner without a position", ln + 1));
                    }
                    let uv = resolve(parts.next(), tex.len())?;
                    let n = resolve(parts.next(), nrm.len())?;
                    let mesh = &mut scene.meshes[mi];
                    let key = (p, uv, n);
                    let id = *corner_of[mi].entry(key).or_insert_with(|| {
                        mesh.positions.push(pos[p]);
                        mesh.colors.push(col[p]);
                        mesh.uvs.push(if uv == usize::MAX { [0.0, 0.0] } else { tex[uv] });
                        mesh.normals.push(if n == usize::MAX { [0.0; 3] } else { nrm[n] });
                        mesh.positions.len() as u32 - 1
                    });
                    face.push(id);
                }
                let mesh = &mut scene.meshes[mi];
                match face.len() {
                    0..=2 => {}
                    3 | 4 => mesh.polys.push(face),
                    _ => (2..face.len()).for_each(|k| mesh.polys.push(vec![face[0], face[k - 1], face[k]])),
                }
            }
            "l" | "p" => scene.note("OBJ lines / points (left out)"),
            _ => {}
        }
    }
    // Drop the lists nobody filled: no `vt` = no uvs, no `vn` = no normals (flat shading).
    for m in &mut scene.meshes {
        if tex.is_empty() {
            m.uvs.clear();
        }
        if nrm.is_empty() || m.normals.contains(&[0.0; 3]) {
            m.normals.clear();
        }
        if !any_color {
            m.colors.clear();
        }
    }
    Ok(scene)
}

/// Reads MTL text into `scene`'s materials.
fn read_mtl(
    text: &str,
    open: &dyn Fn(&str) -> Result<Vec<u8>>,
    scene: &mut Scene,
    index: &mut HashMap<String, usize>,
) -> Result<()> {
    let mut cur: Option<usize> = None;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        let mut it = line.split_whitespace();
        let Some(tag) = it.next() else { continue };
        let rest: Vec<&str> = it.collect();
        let nums: Vec<f32> = rest.iter().filter_map(|t| t.parse().ok()).collect();
        if tag == "newmtl" {
            let name = line["newmtl".len()..].trim().to_string();
            let idx = *index.entry(name.clone()).or_insert_with(|| {
                scene.materials.push(SrcMaterial::new(&name));
                scene.materials.len() - 1
            });
            cur = Some(idx);
            continue;
        }
        let Some(m) = cur else { continue };
        match tag {
            "Kd" if nums.len() >= 3 => {
                let a = scene.materials[m].color[3];
                scene.materials[m].color = [nums[0], nums[1], nums[2], a];
            }
            "d" if !nums.is_empty() => set_alpha(&mut scene.materials[m], nums[0]),
            "Tr" if !nums.is_empty() => set_alpha(&mut scene.materials[m], 1.0 - nums[0]),
            "map_Kd" => {
                // Options (-s, -o …) come first: the file name is the last word.
                let Some(file) = rest.last() else { continue };
                if rest.len() > 1 {
                    scene.note("MTL texture options (left out)");
                }
                let tex = pngread::decode(file, &open(file)?)?;
                scene.textures.push(tex);
                scene.materials[m].texture = Some(scene.textures.len() - 1);
            }
            "map_Bump" | "bump" | "map_Ks" | "map_d" | "norm" => scene.note(format!("MTL {tag} (left out)")),
            _ => {}
        }
    }
    Ok(())
}

fn set_alpha(m: &mut SrcMaterial, a: f32) {
    m.color[3] = a;
    m.blend = a < 0.999;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quad_and_fan() {
        let obj =
            "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv -1 1 0\nvt 0 0\nvt 1 1\nf 1/1 2/2 3/1 4/1\nf 1 2 3 4 5\n";
        let s = parse(obj, &|_| bad("no files")).unwrap();
        assert_eq!(s.meshes.len(), 1);
        let m = &s.meshes[0];
        assert_eq!(m.polys.len(), 1 + 3);
        assert_eq!(m.polys[0].len(), 4);
        // v flipped: vt 1 1 → (1, 0).
        assert_eq!(m.uvs[1], [1.0, 0.0]);
        assert!(m.normals.is_empty());
        assert!(parse("v 0 0 0\nf 1 2 3\n", &|_| bad("no files")).is_err());
    }
}
