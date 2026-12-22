//! Blockbench projects (`.bbmodel`, JSON), so the lead can save straight from Blockbench.
//!
//! Read:
//! - **cubes**: `from` / `to` (pixels; `inflate` grows them), `origin` + `rotation` (degrees,
//!   three.js order "ZYX"; the old `{angle, axis, origin}` form too), six `faces`
//!   (`north` −z, `south` +z, `east` +x, `west` −x, `up`, `down`) each with `uv` [u1, v1, u2, v2],
//!   `texture` (index into `textures`; `null` = no face) and `rotation` (0 / 90 / 180 / 270);
//!   box-UV projects (`meta.box_uv` or the cube's `box_uv`) get their faces' UVs from
//!   `uv_offset` and the cube's size, as Minecraft lays them out (`mirror_uv` too);
//! - **meshes**: `vertices` {key: [x, y, z]} relative to `origin`, `faces` {key: {vertices,
//!   uv {key: [u, v]}, texture}} of 3 or 4 corners (no texture = drawn plain), `rotation`
//!   (degrees, three.js order "XYZ": z first, then y, then x);
//! - **groups** (the outliner's folders): their `origin` + `rotation` turn what's inside (the
//!   `groups` list of Blockbench 4.9+ or the objects inside `outliner`);
//! - **textures**: embedded `source` data URIs (PNG), else a `relative_path` / `path` file
//!   beside the project; UVs are in `uv_width` × `uv_height` (else the project's
//!   `resolution`) units.
//!
//! - **animations** ([`parse_rigged`] only: groups become bones, [`crate::rig`]): each
//!   animation's `animators` (by group uuid) with `rotation` / `position` / `scale` keyframes,
//!   `linear`, `catmullrom` or `step` (others read as straight lines), numbers only (a Molang
//!   expression is read as 0 and noted), `loop: "loop"` playing again, one or two data points
//!   (a jump). Projects saved before format 5.0 (`meta.format_version`) store the x turn, the
//!   y turn and the x move the other way round; Blockbench 5 turns them round when it opens one
//!   (`processCompatibility` in its `js/formats/bbmodel.js`), and so does this reader. An
//!   animator's "quaternion interpolation" and "global rotation" are noted and read as plain
//!   turns.
//!
//! Elements with `"export": false` or `"visibility": false` are left out. Other element types
//! (locators, null objects, texture meshes) are noted and left out, and so are animations when
//! read as a still model ([`parse`]).

use crate::math::{self, Mat4};
use crate::rig::{Bone, Channel, Clip, Ease, Key, Rest, Rig, Track};
use crate::{b64, bad, pngread, Result, Scene, SrcMaterial, SrcMesh, Wrap};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// Reads a `.bbmodel` (texture files it names are looked for beside it).
pub fn load(path: &Path) -> Result<Scene> {
    let text = std::fs::read(path)?;
    parse(&text, path.parent())
}

fn floats(v: &Value, n: usize) -> Option<Vec<f32>> {
    let a: Vec<f32> = v.as_array()?.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect();
    (a.len() >= n).then_some(a)
}
fn vec3(v: &Value, default: [f32; 3]) -> [f32; 3] {
    floats(v, 3).map_or(default, |a| [a[0], a[1], a[2]])
}

/// A rotation as Blockbench stores it, as Euler degrees ("ZYX"): `[x, y, z]`, or the old
/// single-axis object (one turn round one axis is the same Euler turn).
fn euler(e: &Value) -> [f32; 3] {
    let r = &e["rotation"];
    if let Some(a) = floats(r, 3) {
        return [a[0], a[1], a[2]];
    }
    let mut out = [0.0; 3];
    if r.is_object() {
        let axis = match r["axis"].as_str() {
            Some("x") => 0,
            Some("z") => 2,
            _ => 1,
        };
        out[axis] = r["angle"].as_f64().unwrap_or(0.0) as f32;
    }
    out
}

/// [`euler`]'s rotation.
fn rotation(e: &Value) -> Mat4 {
    Mat4::euler_zyx(euler(e))
}

/// The pivot of a rotation (new form: `origin`; old: `rotation.origin`).
fn pivot(e: &Value) -> [f32; 3] {
    if e["rotation"].is_object() {
        return vec3(&e["rotation"]["origin"], [0.0; 3]);
    }
    vec3(&e["origin"], [0.0; 3])
}

/// Reads a Blockbench project from its JSON bytes; `dir` = where texture files are looked for.
/// A still model: groups place what they hold, animations are left out.
pub fn parse(bytes: &[u8], dir: Option<&Path>) -> Result<Scene> {
    read(bytes, dir, false)
}

/// Reads a Blockbench project with its groups as bones and its animations as clips
/// ([`Scene::rig`]; [`crate::rig`]): each mesh holds one group's faces of one texture. Bone 0 is
/// the model itself (what no group holds).
pub fn parse_rigged(bytes: &[u8], dir: Option<&Path>) -> Result<Scene> {
    read(bytes, dir, true)
}

fn read(bytes: &[u8], dir: Option<&Path>, rigged: bool) -> Result<Scene> {
    let doc: Value =
        serde_json::from_slice(bytes).map_err(|e| crate::Error::Format(format!("bbmodel JSON: {e}")))?;
    if doc.get("elements").is_none() {
        return bad("not a Blockbench project (no elements)");
    }
    let mut scene = Scene { unit_scale: 1.0, ..Default::default() };
    let res_w = doc["resolution"]["width"].as_f64().unwrap_or(16.0) as f32;
    let res_h = doc["resolution"]["height"].as_f64().unwrap_or(16.0) as f32;
    let project_box_uv = doc["meta"]["box_uv"].as_bool().unwrap_or(false);
    if !rigged && !doc["animations"].as_array().is_none_or(std::vec::Vec::is_empty) {
        scene.note("Blockbench animations (left out)");
    }

    // Textures: one material per texture (Blockbench has no materials of its own), plus a
    // plain one for faces without a texture when there are any.
    let mut uv_size = Vec::new();
    for (i, t) in doc["textures"].as_array().map_or(&[][..], std::vec::Vec::as_slice).iter().enumerate() {
        let name = t["name"]
            .as_str()
            .map(|n| n.trim_end_matches(".png").to_string())
            .unwrap_or(format!("texture{i}"));
        let bytes = match t["source"].as_str().and_then(b64::data_uri) {
            Some(b) => b?,
            None => {
                let file = t["relative_path"].as_str().or(t["path"].as_str()).unwrap_or("");
                let Some(d) = dir else { return bad(format!("texture {name} isn't embedded")) };
                let p = Path::new(file);
                let fname = p.file_name().ok_or_else(|| {
                    crate::Error::Format(format!("texture {name} isn't embedded and has no file"))
                })?;
                // Only the file's name, beside the project (never a path from someone's computer).
                std::fs::read(d.join(fname))?
            }
        };
        let tex = pngread::decode(&name, &bytes)?;
        let (uw, uh) = (
            t["uv_width"].as_f64().map_or(res_w, |v| v as f32),
            t["uv_height"].as_f64().map_or(res_h, |v| v as f32),
        );
        uv_size.push((uw, uh));
        scene.textures.push(tex);
        let mut m = SrcMaterial::new(&name);
        m.texture = Some(i);
        // Blockbench UVs stay inside the picture; clamping avoids the opposite edge's texels
        // bleeding in at exact borders.
        m.wrap = [Wrap::Clamp; 2];
        scene.materials.push(m);
    }

    // Each element's group transform (outliner folders) and bone, keyed by element uuid.
    let groups: HashMap<String, Value> = doc["groups"].as_array().map_or_default(|a| {
        a.iter().filter_map(|g| Some((g["uuid"].as_str()?.to_string(), g.clone()))).collect()
    });
    let mut walk = Outline {
        groups: &groups,
        placed: HashMap::new(),
        bones: vec![Bone {
            name: String::new(),
            parent: None,
            rest: Rest::Pivot { pivot: [0.0; 3], euler: [0.0; 3] },
        }],
        bone_of_group: HashMap::new(),
        rigged,
    };
    if let Some(list) = doc["outliner"].as_array() {
        for node in list {
            walk.node(node, &Mat4::IDENTITY, 0, 0);
        }
    }

    // Faces collected per bone and material (texture), then one mesh each: bone b's meshes
    // are `meshes[b * per_bone ..][.. per_bone]`, the last of each the untextured faces'.
    let n_tex = scene.textures.len();
    let per_bone = n_tex + 1;
    let mut meshes: Vec<SrcMesh> = (0..walk.bones.len() * per_bone)
        .map(|k| SrcMesh { material: k % per_bone, bone: k / per_bone, ..Default::default() })
        .collect();
    for (ei, e) in doc["elements"].as_array().unwrap_or(&vec![]).iter().enumerate() {
        if e["export"].as_bool() == Some(false) || e["visibility"].as_bool() == Some(false) {
            continue;
        }
        let (group, bone) =
            e["uuid"].as_str().and_then(|u| walk.placed.get(u)).copied().unwrap_or((Mat4::IDENTITY, 0));
        let mine = &mut meshes[bone * per_bone..(bone + 1) * per_bone];
        let kind = e["type"].as_str().unwrap_or("cube");
        match kind {
            "cube" => cube(e, ei, &group, project_box_uv, &uv_size, (res_w, res_h), mine, &mut scene)?,
            "mesh" => mesh(e, ei, &group, &uv_size, (res_w, res_h), mine)?,
            other => scene.note(format!("Blockbench {other} elements (left out)")),
        }
    }
    if meshes.iter().any(|m| m.material == n_tex && !m.polys.is_empty()) {
        scene.materials.push(SrcMaterial::new("untextured"));
    }
    scene.meshes = meshes.into_iter().filter(|m| !m.polys.is_empty()).collect();
    if rigged {
        let clips = doc["animations"]
            .as_array()
            .map_or(&[][..], std::vec::Vec::as_slice)
            .iter()
            .map(|a| clip(a, &walk.bone_of_group, legacy_axes(&doc), &mut scene))
            .collect();
        scene.rig = Some(Rig::new(walk.bones, clips));
    }
    Ok(scene)
}

/// What walking the outliner finds: each element's group transform and bone, and the bones.
struct Outline<'g> {
    /// The project's `groups` list (Blockbench 4.9+), by uuid.
    groups: &'g HashMap<String, Value>,
    /// Element uuid → (its groups' transform, its bone).
    placed: HashMap<String, (Mat4, usize)>,
    /// Bone 0 is the model itself; a group is a bone when rigged.
    bones: Vec<Bone>,
    /// Group uuid → its bone (what the animations name).
    bone_of_group: HashMap<String, usize>,
    /// Groups become bones (else everything is bone 0, as a still model).
    rigged: bool,
}

/// The project was saved before Blockbench's format 5.0, whose keys hold the x turn, the y turn
/// and the x move the other way round (`meta.format_version`; an old project without one is
/// such a project too).
fn legacy_axes(doc: &Value) -> bool {
    let meta = &doc["meta"];
    let version = meta["format_version"].as_str().or(meta["format"].as_str()).unwrap_or("0");
    let mut parts = version.split('.').map(|p| p.trim().parse::<u32>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    (major, minor) < (5, 0)
}

/// One animation of the project: its keyframes per group (`animators`), each channel a track.
/// `legacy_axes` ([`legacy_axes`]): the x and y turns and the x move are turned round here, so
/// every number means what Blockbench shows.
fn clip(a: &Value, bone_of_group: &HashMap<String, usize>, legacy_axes: bool, scene: &mut Scene) -> Clip {
    let name = a["name"].as_str().unwrap_or("").to_string();
    let mut tracks: Vec<Track> = Vec::new();
    for (uuid, animator) in a["animators"].as_object().into_iter().flatten() {
        if animator["type"].as_str().is_some_and(|t| t != "bone") {
            continue;
        }
        let Some(&bone) = bone_of_group.get(uuid) else {
            scene.note(format!("animation {name}: keys for a group that isn't in the model (left out)"));
            continue;
        };
        if animator["quaternion_interpolation"].as_bool() == Some(true) {
            scene.note(format!("animation {name}: quaternion interpolation (read as plain turns)"));
        }
        if animator["rotation_global"].as_bool() == Some(true) {
            scene.note(format!("animation {name}: global rotation (read as the group's own)"));
        }
        for k in animator["keyframes"].as_array().map_or(&[][..], std::vec::Vec::as_slice) {
            let (channel, legacy_flip) = match k["channel"].as_str() {
                Some("rotation") => (Channel::Turn, [-1.0, -1.0, 1.0]),
                Some("position") => (Channel::Move, [-1.0, 1.0, 1.0]),
                Some("scale") => (Channel::Grow, [1.0; 3]),
                _ => continue,
            };
            let flip = if legacy_axes { legacy_flip } else { [1.0; 3] };
            let points = k["data_points"].as_array().map_or(&[][..], std::vec::Vec::as_slice);
            let value = |p: Option<&Value>| -> [f32; 4] {
                let axis = |i: usize, a: &str| {
                    let v = p.map_or(&Value::Null, |p| &p[a]);
                    let n = v
                        .as_f64()
                        .map(|f| f as f32)
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()));
                    n.unwrap_or(if channel == Channel::Grow { 1.0 } else { 0.0 }) * flip[i]
                };
                [axis(0, "x"), axis(1, "y"), axis(2, "z"), 0.0]
            };
            let all_numbers = points.iter().all(|p| {
                ["x", "y", "z"].iter().all(|a| {
                    p[*a].is_number()
                        || p[*a]
                            .as_str()
                            .is_some_and(|s| s.trim().is_empty() || s.trim().parse::<f32>().is_ok())
                })
            });
            if !all_numbers {
                scene.note(format!("animation {name}: a Molang expression in a key (read as 0)"));
            }
            let ease = match k["interpolation"].as_str() {
                Some("step") => Ease::Step,
                Some("catmullrom") => Ease::Smooth,
                Some("linear") | None => Ease::Linear,
                Some(other) => {
                    scene.note(format!("animation {name}: {other} keys (read as straight lines)"));
                    Ease::Linear
                }
            };
            let key = Key {
                time: k["time"].as_f64().unwrap_or(0.0) as f32,
                before: value(points.first()),
                after: value(points.last()),
                ease,
                split: points.len() > 1,
            };
            match tracks.iter_mut().find(|t| t.bone == bone && t.channel == channel) {
                Some(t) => t.keys.push(key),
                None => tracks.push(Track { bone, channel, keys: vec![key] }),
            }
        }
    }
    for t in &mut tracks {
        t.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    }
    let last_key = tracks.iter().flat_map(|t| &t.keys).map(|k| k.time).fold(0.0, f32::max);
    Clip {
        name,
        length: a["length"].as_f64().map_or(last_key, |l| l as f32),
        // ("loop" plays again; "once" and "hold" end on their last pose)
        looped: a["loop"].as_str() == Some("loop"),
        tracks,
    }
}

impl Outline<'_> {
    /// Walks one outliner entry: a uuid string (an element) or a group (object or uuid of one
    /// in `groups`) with children; `bone` is the bone of the group holding it.
    fn node(&mut self, node: &Value, parent: &Mat4, bone: usize, depth: usize) {
        if depth > 64 {
            return;
        }
        if let Some(uuid) = node.as_str() {
            self.placed.insert(uuid.to_string(), (*parent, bone));
            return;
        }
        // A group: its settings are on the object itself (older files) or in `groups` (4.9+).
        let settings = node["uuid"].as_str().and_then(|u| self.groups.get(u)).unwrap_or(node);
        let pivot = vec3(&settings["origin"], [0.0; 3]);
        let here = parent.mul(&Mat4::about(pivot, &rotation(settings)));
        let mut mine = bone;
        if self.rigged {
            self.bones.push(Bone {
                name: settings["name"].as_str().unwrap_or("").to_string(),
                parent: Some(bone),
                rest: Rest::Pivot { pivot, euler: euler(settings) },
            });
            mine = self.bones.len() - 1;
            if let Some(u) = node["uuid"].as_str() {
                self.bone_of_group.insert(u.to_string(), mine);
            }
        }
        for c in node["children"].as_array().map_or(&[][..], std::vec::Vec::as_slice) {
            self.node(c, &here, mine, depth + 1);
        }
    }
}

/// Which material a face's `texture` index means (the last mesh = untextured).
fn material_of(face: &Value, n_tex: usize) -> Option<usize> {
    match &face["texture"] {
        Value::Null => None,
        v => Some(v.as_u64().map(|t| t as usize).filter(|&t| t < n_tex).unwrap_or(n_tex)),
    }
}

#[allow(clippy::too_many_arguments)]
fn cube(
    e: &Value,
    ei: usize,
    group: &Mat4,
    project_box_uv: bool,
    uv_size: &[(f32, f32)],
    res: (f32, f32),
    meshes: &mut [SrcMesh],
    scene: &mut Scene,
) -> Result<()> {
    let (Some(from), Some(to)) = (floats(&e["from"], 3), floats(&e["to"], 3)) else {
        return bad(format!("element {ei}: cube without from / to"));
    };
    let inflate = e["inflate"].as_f64().unwrap_or(0.0) as f32;
    let lo = [0, 1, 2].map(|i| from[i].min(to[i]) - inflate);
    let hi = [0, 1, 2].map(|i| from[i].max(to[i]) + inflate);
    let xf = group.mul(&Mat4::about(pivot(e), &rotation(e)));
    let box_uv = e["box_uv"].as_bool().unwrap_or(project_box_uv);
    let size = [0, 1, 2].map(|i| (to[i] - from[i]).abs());
    let n_tex = uv_size.len();
    if box_uv && e.get("uv_offset").is_none() && e["faces"].as_object().is_none_or(serde_json::Map::is_empty)
    {
        scene.note("Blockbench box-UV cube without uv_offset (UVs from 0, 0)");
    }
    let off = floats(&e["uv_offset"], 2).unwrap_or(vec![0.0, 0.0]);
    let mirror = e["mirror_uv"].as_bool().unwrap_or(false);
    let (x0, y0, z0, x1, y1, z1) = (lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]);
    // Each face's corners seen from outside: top-left, top-right, bottom-right, bottom-left
    // (the order the face's UV rectangle maps onto).
    let faces: [(&str, [[f32; 3]; 4]); 6] = [
        ("north", [[x1, y1, z0], [x0, y1, z0], [x0, y0, z0], [x1, y0, z0]]),
        ("south", [[x0, y1, z1], [x1, y1, z1], [x1, y0, z1], [x0, y0, z1]]),
        ("east", [[x1, y1, z1], [x1, y1, z0], [x1, y0, z0], [x1, y0, z1]]),
        ("west", [[x0, y1, z0], [x0, y1, z1], [x0, y0, z1], [x0, y0, z0]]),
        ("up", [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]]),
        ("down", [[x0, y0, z1], [x1, y0, z1], [x1, y0, z0], [x0, y0, z0]]),
    ];
    for (name, corners) in faces {
        let face = &e["faces"][name];
        if face.is_null() {
            continue;
        }
        let Some(mat) = material_of(face, n_tex) else { continue };
        let (uw, uh) = uv_size.get(mat).copied().unwrap_or(res);
        let uv = if box_uv {
            box_face_uv(name, size, [off[0], off[1]], mirror)
        } else {
            floats(&face["uv"], 4).unwrap_or(vec![0.0; 4])
        };
        let (u1, v1, u2, v2) = (uv[0] / uw, uv[1] / uh, uv[2] / uw, uv[3] / uh);
        let mut uvs = [[u1, v1], [u2, v1], [u2, v2], [u1, v2]];
        // Face rotation: the picture turns clockwise by 90° steps, so each corner takes the UV
        // of the corner before it.
        let steps = ((face["rotation"].as_f64().unwrap_or(0.0) / 90.0).round() as i64).rem_euclid(4) as usize;
        uvs.rotate_right(steps);
        // Degenerate faces (a flat cube's sides) are skipped.
        let pts = corners.map(|c| xf.point(c));
        let area = math::cross(math::sub(pts[1], pts[0]), math::sub(pts[3], pts[0]));
        if math::dot(area, area) < 1e-9 {
            continue;
        }
        let m = &mut meshes[mat];
        let base = m.positions.len() as u32;
        // Counter-clockwise from outside: top-left, bottom-left, bottom-right, top-right.
        for k in [0, 3, 2, 1] {
            m.positions.push(pts[k]);
            m.uvs.push(uvs[k]);
        }
        m.polys.push(vec![base, base + 1, base + 2, base + 3]);
    }
    Ok(())
}

/// A box-UV cube face's rectangle [u1, v1, u2, v2] from the cube's size and `uv_offset`,
/// laid out as Minecraft's entity models do (sizes rounded down to whole pixels).
fn box_face_uv(face: &str, size: [f32; 3], off: [f32; 2], mirror: bool) -> Vec<f32> {
    let [w, h, d] = size.map(f32::floor);
    let [u, v] = off;
    let mut r = match face {
        "up" => [u + d, v, u + d + w, v + d],
        "down" => [u + d + w, v + d, u + d + 2.0 * w, v],
        "east" => [u, v + d, u + d, v + d + h],
        "north" => [u + d, v + d, u + d + w, v + d + h],
        "west" => [u + d + w, v + d, u + 2.0 * d + w, v + d + h],
        _ => [u + 2.0 * d + w, v + d, u + 2.0 * d + 2.0 * w, v + d + h],
    };
    if mirror {
        r.swap(0, 2);
    }
    r.to_vec()
}

fn mesh(
    e: &Value,
    ei: usize,
    group: &Mat4,
    uv_size: &[(f32, f32)],
    res: (f32, f32),
    meshes: &mut [SrcMesh],
) -> Result<()> {
    let origin = vec3(&e["origin"], [0.0; 3]);
    // Meshes turn in three.js's default order "XYZ", unlike cubes ("ZYX"): a mesh turned
    // [90, -62.5, 0] only sits where Blockbench shows it this way (the grotto pillar's arch).
    let turn = floats(&e["rotation"], 3).map_or(Mat4::IDENTITY, |a| Mat4::euler_xyz([a[0], a[1], a[2]]));
    let xf = group.mul(&Mat4::translate(origin)).mul(&turn);
    let Some(verts) = e["vertices"].as_object() else {
        return bad(format!("element {ei}: mesh without vertices"));
    };
    let n_tex = uv_size.len();
    for (fkey, face) in e["faces"].as_object().into_iter().flatten() {
        // A mesh face with no texture is still drawn, plain (only a cube's face can be "off").
        let mat = material_of(face, n_tex).unwrap_or(n_tex);
        let (uw, uh) = uv_size.get(mat).copied().unwrap_or(res);
        let keys: Vec<&str> =
            face["vertices"].as_array().map_or_default(|a| a.iter().filter_map(|k| k.as_str()).collect());
        if keys.len() < 3 {
            continue;
        }
        if keys.len() > 4 {
            return bad(format!(
                "element {ei} face {fkey}: {} corners (Blockbench makes 3 or 4)",
                keys.len()
            ));
        }
        let mut pts = Vec::new();
        let mut uvs = Vec::new();
        for k in &keys {
            let p = verts.get(*k).and_then(|v| floats(v, 3)).ok_or_else(|| {
                crate::Error::Format(format!("element {ei}: face {fkey} names a missing vertex {k}"))
            })?;
            pts.push(xf.point([p[0], p[1], p[2]]));
            let uv = floats(&face["uv"][*k], 2).unwrap_or(vec![0.0, 0.0]);
            uvs.push([uv[0] / uw, uv[1] / uh]);
        }
        // Blockbench stores a quad's corners in no particular order: put them round the edge.
        let order: Vec<usize> = if pts.len() == 4 { quad_order(&pts) } else { vec![0, 1, 2] };
        let m = &mut meshes[mat];
        let base = m.positions.len() as u32;
        for &k in &order {
            m.positions.push(pts[k]);
            m.uvs.push(uvs[k]);
        }
        m.polys.push((0..order.len() as u32).map(|k| base + k).collect());
    }
    Ok(())
}

/// The corner order (starting at corner 0) that goes round a quad without crossing itself,
/// keeping the facing Blockbench's first three corners give.
fn quad_order(p: &[[f32; 3]]) -> Vec<usize> {
    let facing = math::cross(math::sub(p[1], p[0]), math::sub(p[2], p[0]));
    for cand in [[0, 1, 2, 3], [0, 1, 3, 2], [0, 2, 1, 3]] {
        // Round the edge = every turn bends the same way as the quad faces.
        let ok = (0..4).all(|i| {
            let (a, b, c) = (p[cand[i]], p[cand[(i + 1) % 4]], p[cand[(i + 2) % 4]]);
            math::dot(math::cross(math::sub(b, a), math::sub(c, b)), facing) >= -1e-6
        });
        if ok {
            return cand.to_vec();
        }
    }
    vec![0, 1, 2, 3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_faces_point_outward() {
        let json = r#"{"meta":{"format_version":"4.10"},"resolution":{"width":16,"height":16},
            "elements":[{"type":"cube","from":[0,0,0],"to":[16,16,16],"origin":[8,8,8],
            "faces":{"north":{"uv":[0,0,16,16],"texture":null},"south":{"uv":[0,0,16,16],"texture":0},
            "east":{"uv":[0,0,16,16],"texture":0},"west":{"uv":[0,0,16,16],"texture":0},
            "up":{"uv":[0,0,16,16],"texture":0},"down":{"uv":[0,0,16,16],"texture":0}}}],
            "textures":[]}"#;
        let s = parse(json.as_bytes(), None).unwrap();
        // No textures, so faces naming texture 0 go to the untextured material; north is off.
        assert_eq!(s.polygon_count(), 5);
        let m = &s.meshes[0];
        for poly in &m.polys {
            let pts: Vec<[f32; 3]> = poly.iter().map(|&i| m.positions[i as usize]).collect();
            let n = math::poly_normal(&pts);
            let centre = [0, 1, 2].map(|a| pts.iter().map(|p| p[a]).sum::<f32>() / 4.0 - 8.0);
            assert!(math::dot(n, centre) > 0.0, "face facing inward: {pts:?}");
        }
    }

    #[test]
    fn quad_corners_reordered() {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
        let o = quad_order(&p);
        // Whatever order came out, the quad no longer crosses itself.
        let q: Vec<[f32; 3]> = o.iter().map(|&k| p[k]).collect();
        let n = math::poly_normal(&q);
        assert!(n[1].abs() > 0.99);
    }
}

#[cfg(test)]
mod box_uv_tests {
    use super::*;

    #[test]
    fn box_uv_layout_and_old_rotation() {
        // A 4 × 8 × 2 box-UV cube at uv_offset (0, 0) on a 16 × 16 texture, turned 90° round y
        // with the old single-axis rotation form.
        let png = crate::pngread::encode(16, 16, &[200u8; 16 * 16 * 4]);
        let json = format!(
            r#"{{"meta":{{"box_uv":true}},"resolution":{{"width":16,"height":16}},
            "elements":[{{"from":[0,0,0],"to":[4,8,2],"uv_offset":[0,0],
              "rotation":{{"angle":90,"axis":"y","origin":[0,0,0]}},
              "faces":{{"north":{{"texture":0}},"south":{{"texture":0}},"east":{{"texture":0}},
                "west":{{"texture":0}},"up":{{"texture":0}},"down":{{"texture":0}}}}}}],
            "textures":[{{"name":"t","source":"data:image/png;base64,{}"}}]}}"#,
            crate::b64::encode(&png)
        );
        let s = parse(json.as_bytes(), None).unwrap();
        assert_eq!(s.polygon_count(), 6);
        assert_eq!(box_face_uv("north", [4.0, 8.0, 2.0], [0.0, 0.0], false), vec![2.0, 2.0, 6.0, 10.0]);
        assert_eq!(box_face_uv("up", [4.0, 8.0, 2.0], [0.0, 0.0], false), vec![2.0, 0.0, 6.0, 2.0]);
        // Turned 90° round y: x 0..4 becomes z −4..0.
        let m = &s.meshes[0];
        let zmin = m.positions.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        assert!((zmin + 4.0).abs() < 1e-4, "{zmin}");
    }

    /// A mesh turned [90, 90, 0] (z first, then y, then x: three.js "XYZ") and a face with no
    /// texture (drawn plain): the corner (1, 0, 0) goes to (0, 1, 0) round the origin.
    #[test]
    fn mesh_turns_xyz_and_keeps_untextured_faces() {
        let json = r#"{"elements":[{"type":"mesh","origin":[0,0,0],"rotation":[90,90,0],
            "vertices":{"a":[1,0,0],"b":[2,0,0],"c":[1,0,1]},
            "faces":{"f":{"vertices":["a","b","c"],"uv":{}}}}],"textures":[]}"#;
        let s = parse(json.as_bytes(), None).unwrap();
        assert_eq!(s.polygon_count(), 1);
        let p = s.meshes[0].positions.iter().find(|p| (p[1] - 1.0).abs() < 1e-4 && p[0].abs() < 1e-4);
        assert!(p.is_some(), "{:?}", s.meshes[0].positions);
    }
}

#[cfg(test)]
mod rig_tests {
    use super::*;

    /// A post with a wheel in a group "wheel" (pivot 0, 10, 0) and a "working" animation turning
    /// it 90 degrees round z in a second, and x by Blockbench's 90 (shown the other way round).
    const WHEEL: &str = r#"{"meta":{"format_version":"4.10"},"resolution":{"width":16,"height":16},
        "elements":[
          {"uuid":"post","from":[-1,0,-1],"to":[1,10,1],"faces":{"up":{"uv":[0,0,1,1],"texture":0},
            "north":{"uv":[0,0,1,1],"texture":0},"south":{"uv":[0,0,1,1],"texture":0}}},
          {"uuid":"rim","from":[9,9,-1],"to":[11,11,1],"faces":{"north":{"uv":[0,0,1,1],"texture":0}}}],
        "outliner":[{"name":"root","uuid":"g0","origin":[0,0,0],"children":["post",
          {"name":"wheel","uuid":"g1","origin":[0,10,0],"children":["rim"]}]}],
        "textures":[],
        "animations":[{"name":"working","loop":"loop","length":1,"animators":{
          "g1":{"name":"wheel","type":"bone","keyframes":[
            {"channel":"rotation","data_points":[{"x":"0","y":"0","z":"0"}],"time":0,"interpolation":"linear"},
            {"channel":"rotation","data_points":[{"x":"0","y":"0","z":"90"}],"time":1,"interpolation":"linear"}]}}},
          {"name":"tip","loop":"hold","length":1,"animators":{
          "g1":{"name":"wheel","type":"bone","keyframes":[
            {"channel":"rotation","data_points":[{"x":90,"y":0,"z":0}],"time":0,"interpolation":"step"},
            {"channel":"position","data_points":[{"x":"2","y":"1","z":"0"}],"time":0,"interpolation":"step"}]}}}]}"#;

    #[test]
    fn groups_are_bones_and_animations_clips() {
        let s = parse_rigged(WHEEL.as_bytes(), None).unwrap();
        let rig = s.rig.as_ref().unwrap();
        let names: Vec<&str> = rig.bones().iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["", "root", "wheel"]);
        assert_eq!(rig.bones()[2].parent, Some(1));
        // the rim's face hangs from the wheel, the post's from root
        assert!(s.meshes.iter().any(|m| m.bone == 2 && m.polys.len() == 1));
        assert!(s.meshes.iter().any(|m| m.bone == 1 && m.polys.len() == 3));
        assert_eq!(rig.moving(), vec![false, false, true]);
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3);
        // half a second: 45 degrees round the hub
        let p = rig.pose(rig.clip("working"), 0.5)[2].point([10.0, 10.0, 0.0]);
        let e = 10.0 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(close(p, [e, 10.0 + e, 0.0]), "{p:?}");
        // Blockbench's x = 90 is shown as −90 round x, and its x move as −x
        let p = rig.pose(rig.clip("tip"), 0.0)[2].point([0.0, 20.0, 0.0]);
        assert!(close(p, [-2.0, 11.0, -10.0]), "{p:?}");
        assert!(!rig.clips()[1].looped);
        // the still reader keeps one mesh per texture and no rig
        let still = parse(WHEEL.as_bytes(), None).unwrap();
        assert!(still.rig.is_none() && still.meshes.len() == 1);
        assert!(still.unsupported.iter().any(|u| u.contains("animations")));
    }

    /// The same wheel saved by Blockbench 5 (format 5.0): its keys hold what Blockbench shows,
    /// so nothing is turned round.
    #[test]
    fn format_5_keys_are_read_as_shown() {
        let five = WHEEL.replace(r#""format_version":"4.10""#, r#""format_version":"5.0""#);
        let rig = parse_rigged(five.as_bytes(), None).unwrap().rig.unwrap();
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3);
        // x = 90 is +90 round x at the hub (0, 10, 0), and the x move is +2
        let p = rig.pose(rig.clip("tip"), 0.0)[2].point([0.0, 20.0, 0.0]);
        assert!(close(p, [2.0, 11.0, 10.0]), "{p:?}");
        assert!(legacy_axes(&serde_json::json!({"meta": {"format_version": "4.10"}})));
        assert!(legacy_axes(&serde_json::json!({"meta": {}})));
        assert!(!legacy_axes(&serde_json::json!({"meta": {"format_version": "5.0"}})));
        assert!(!legacy_axes(&serde_json::json!({"meta": {"format_version": "5.2"}})));
    }

    /// A key with two data points (a jump), a Molang expression and an animator blending turns
    /// as quaternions: the jump's two values kept, the others read and noted.
    #[test]
    fn two_data_points_molang_and_notes() {
        let json = r#"{"meta":{"format_version":"5.0"},"elements":[
            {"uuid":"rim","from":[9,9,-1],"to":[11,11,1],"faces":{"north":{"uv":[0,0,1,1],"texture":0}}}],
          "outliner":[{"name":"wheel","uuid":"g1","origin":[0,10,0],"children":["rim"]}],
          "textures":[],
          "animations":[{"name":"a","loop":"loop","length":2,"animators":{
            "g1":{"name":"wheel","type":"bone","quaternion_interpolation":true,"keyframes":[
              {"channel":"position","data_points":[{"x":"1","y":"0","z":"0"},{"x":"4","y":"0","z":"0"}],"time":1,"interpolation":"linear"},
              {"channel":"position","data_points":[{"x":"0","y":"math.sin(q.anim_time)","z":"0"}],"time":0,"interpolation":"linear"}]}}}]}"#;
        let s = parse_rigged(json.as_bytes(), None).unwrap();
        let rig = s.rig.as_ref().unwrap();
        let track = &rig.clips()[0].tracks[0];
        // sorted by time; the jump's arriving and leaving values
        assert_eq!(track.keys[0].time, 0.0);
        let jump = track.keys[1];
        assert!(jump.split && jump.before[0] == 1.0 && jump.after[0] == 4.0);
        assert!(!track.keys[0].split);
        // the Molang y is read as 0
        assert_eq!(track.keys[0].before[1], 0.0);
        let notes = s.unsupported.join("; ");
        assert!(notes.contains("Molang") && notes.contains("quaternion"), "{notes}");
    }
}
