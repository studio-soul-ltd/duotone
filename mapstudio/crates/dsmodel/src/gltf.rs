//! glTF 2.0 (`.gltf` JSON with its buffers, or a binary `.glb`): the main way in from Blender
//! and others (Blockbench exports it too).
//!
//! Read: the default scene's node tree (matrix or translation / rotation / scale), every mesh
//! primitive drawn as triangles, strips or fans (`POSITION`, `NORMAL`, `TEXCOORD_0`,
//! `COLOR_0`, indices), materials' base colour factor and texture, alpha mode, double-sided,
//! sampler wrap modes; buffers and PNG images from `data:` URIs, files next to the model or the
//! GLB's binary chunk; with [`parse_rigged`], the nodes as bones and their animations
//! (translation / rotation / scale; [`crate::rig`]). Noted as unsupported (left out): skins,
//! morph targets, animations in a still model ([`parse`]), cameras, points / lines, sparse
//! accessors, a second texture coordinate set, texture transforms and the other PBR maps (the
//! DS has one texture per polygon).
//!
//! A small hand reader over `serde_json` rather than the `gltf` crate: we need a fraction of it.

use crate::math::Mat4;
use crate::rig::{Bone, Channel, Clip, Ease, Key, Rest, Rig, Track};
use crate::{b64, bad, pngread, Result, Scene, SrcMaterial, SrcMesh, Wrap};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

/// Reads a `.gltf` or `.glb` file (relative buffer / image files are looked for beside it).
pub fn load(path: &Path) -> Result<Scene> {
    let bytes = std::fs::read(path)?;
    let dir = path.parent().unwrap_or(Path::new("."));
    parse(&bytes, Some(dir))
}

/// Reads glTF from memory: JSON text, or a GLB. `dir` = where relative URIs point (`None` =
/// only embedded data allowed). A still model: animations are left out.
pub fn parse(bytes: &[u8], dir: Option<&Path>) -> Result<Scene> {
    read(bytes, dir, false)
}

/// Reads glTF with its nodes as bones and its animations as clips ([`Scene::rig`];
/// [`crate::rig`]): each mesh hangs from its node's bone. Bone 0 is the model itself.
/// Every clip loops.
pub fn parse_rigged(bytes: &[u8], dir: Option<&Path>) -> Result<Scene> {
    read(bytes, dir, true)
}

fn read(bytes: &[u8], dir: Option<&Path>, rigged: bool) -> Result<Scene> {
    let (json, bin) =
        if bytes.get(0..4) == Some(b"glTF") { split_glb(bytes)? } else { (bytes.to_vec(), None) };
    let doc: Value =
        serde_json::from_slice(&json).map_err(|e| crate::Error::Format(format!("glTF JSON: {e}")))?;
    let version = doc["asset"]["version"].as_str().unwrap_or("");
    if !version.starts_with('2') {
        return bad(format!("glTF version {version:?}: only 2.0 is read"));
    }
    Reader::new(&doc, bin, dir, rigged)?.read()
}

/// A GLB's JSON chunk and binary chunk.
fn split_glb(b: &[u8]) -> Result<(Vec<u8>, Option<Vec<u8>>)> {
    let u32_at = |at: usize| -> Result<u32> {
        b.get(at..at + 4)
            .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
            .ok_or_else(|| crate::Error::Format("GLB cut short".into()))
    };
    if u32_at(4)? != 2 {
        return bad("GLB version isn't 2");
    }
    let total = (u32_at(8)? as usize).min(b.len());
    let (mut at, mut json, mut bin) = (12, None, None);
    while at + 8 <= total {
        let len = u32_at(at)? as usize;
        let kind = u32_at(at + 4)?;
        let data = b
            .get(at + 8..at + 8 + len)
            .ok_or_else(|| crate::Error::Format("GLB chunk cut short".into()))?
            .to_vec();
        match kind {
            0x4E4F_534A => json = Some(data), // "JSON"
            0x004E_4942 => bin = Some(data),  // "BIN\0"
            _ => {}
        }
        at += 8 + len.div_ceil(4) * 4;
    }
    Ok((json.ok_or_else(|| crate::Error::Format("GLB has no JSON chunk".into()))?, bin))
}

struct Reader<'a> {
    doc: &'a Value,
    buffers: Vec<Vec<u8>>,
    dir: Option<&'a Path>,
    scene: Scene,
    /// glTF texture index → our texture index (decoded once).
    tex_map: Vec<Option<usize>>,
    /// Nodes become bones ([`parse_rigged`]); else everything is bone 0.
    rigged: bool,
    /// The bones so far (bone 0: the model itself).
    bones: Vec<Bone>,
    /// Node → its bone.
    bone_of_node: HashMap<usize, usize>,
}

/// `v[key]` as an array (empty when missing).
fn arr<'v>(v: &'v Value, key: &str) -> &'v [Value] {
    v[key].as_array().map_or(&[][..], std::vec::Vec::as_slice)
}

fn floats(v: &Value) -> Option<Vec<f32>> {
    v.as_array()?.iter().map(|x| x.as_f64().map(|f| f as f32)).collect()
}

impl<'a> Reader<'a> {
    fn new(doc: &'a Value, bin: Option<Vec<u8>>, dir: Option<&'a Path>, rigged: bool) -> Result<Reader<'a>> {
        let mut buffers = Vec::new();
        let mut bin = bin;
        for (i, b) in arr(doc, "buffers").iter().enumerate() {
            let data = match b["uri"].as_str() {
                None => bin.take().ok_or_else(|| {
                    crate::Error::Format(format!("buffer {i} has no URI and there's no GLB binary chunk"))
                })?,
                Some(uri) => read_uri(uri, dir)?,
            };
            buffers.push(data);
        }
        let mut scene = Scene { unit_scale: 16.0, ..Default::default() };
        for (key, what) in [("animations", "animations"), ("skins", "skinning"), ("cameras", "cameras")] {
            if !arr(doc, key).is_empty() && !(rigged && key == "animations") {
                scene.note(format!("glTF {what} (left out)"));
            }
        }
        let n_tex = arr(doc, "textures").len();
        let model = Bone { name: String::new(), parent: None, rest: Rest::Fixed(Mat4::IDENTITY) };
        Ok(Reader {
            doc,
            buffers,
            dir,
            scene,
            tex_map: vec![None; n_tex],
            rigged,
            bones: vec![model],
            bone_of_node: HashMap::new(),
        })
    }

    fn read(mut self) -> Result<Scene> {
        let doc = self.doc;
        // Materials first (mesh primitives point at them); one extra plain material at the end
        // for primitives without one.
        for (i, m) in arr(doc, "materials").iter().enumerate() {
            let mat = self.material(i, m)?;
            self.scene.materials.push(mat);
        }
        let default_mat = self.scene.materials.len();
        self.scene.materials.push(SrcMaterial::new("default"));

        // The scene's root nodes: `scenes[scene]`, else every node no other node holds.
        let roots: Vec<usize> = match doc["scenes"].get(doc["scene"].as_u64().unwrap_or(0) as usize) {
            Some(s) => {
                arr(s, "nodes").iter().filter_map(serde_json::Value::as_u64).map(|n| n as usize).collect()
            }
            None => {
                let nodes = arr(doc, "nodes");
                let held: Vec<usize> = nodes
                    .iter()
                    .flat_map(|n| {
                        arr(n, "children").iter().filter_map(serde_json::Value::as_u64).map(|c| c as usize)
                    })
                    .collect();
                (0..nodes.len()).filter(|i| !held.contains(i)).collect()
            }
        };
        for r in roots {
            self.node(r, &Mat4::IDENTITY, 0, default_mat, 0)?;
        }
        // Drop the extra material when nobody used it (keeps the converted model tidy).
        if !self.scene.meshes.iter().any(|m| m.material == default_mat) {
            self.scene.materials.pop();
        }
        if self.rigged {
            let mut clips = Vec::new();
            for (i, a) in arr(doc, "animations").iter().enumerate() {
                clips.push(self.clip(i, a)?);
            }
            let bones = std::mem::take(&mut self.bones);
            self.scene.rig = Some(Rig::new(bones, clips));
        }
        Ok(self.scene)
    }

    /// Animation `i`: each channel on a node of the scene a track (`weights`: morphs, left out).
    /// A cubic spline's keys are its values (its tangents left out): read as straight lines.
    fn clip(&mut self, i: usize, a: &Value) -> Result<Clip> {
        let name = a["name"].as_str().map(String::from).unwrap_or(format!("animation{i}"));
        let mut tracks = Vec::new();
        for ch in arr(a, "channels") {
            let target = &ch["target"];
            let channel = match target["path"].as_str() {
                Some("translation") => Channel::Move,
                Some("rotation") => Channel::Turn,
                Some("scale") => Channel::Grow,
                _ => {
                    self.scene.note("glTF morph weights animations (left out)");
                    continue;
                }
            };
            let node = target["node"].as_u64().map(|n| n as usize);
            let Some(&bone) = node.and_then(|n| self.bone_of_node.get(&n)) else {
                self.scene.note(format!("animation {name}: a node outside the scene (left out)"));
                continue;
            };
            // (glTF forbids animating a node given as a matrix: noted rather than read)
            if matches!(self.bones.get(bone).map(|b| b.rest), Some(Rest::Fixed(_))) {
                self.scene.note(format!("animation {name}: keys on a node given as a matrix (left out)"));
                continue;
            }
            let sampler =
                ch["sampler"].as_u64().and_then(|s| a["samplers"].get(s as usize)).ok_or_else(|| {
                    crate::Error::Format(format!("animation {name}: a channel without a sampler"))
                })?;
            let (Some(input), Some(output)) = (sampler["input"].as_u64(), sampler["output"].as_u64()) else {
                return bad(format!("animation {name}: a sampler without input or output"));
            };
            let times = self.accessor(input as usize, 1)?;
            let width = if channel == Channel::Turn { 4 } else { 3 };
            let values = self.accessor(output as usize, width)?;
            let (ease, per_key) = match sampler["interpolation"].as_str() {
                Some("STEP") => (Ease::Step, 1),
                Some("CUBICSPLINE") => {
                    self.scene.note("glTF cubic spline animations (read as straight lines)");
                    (Ease::Linear, 3)
                }
                _ => (Ease::Linear, 1),
            };
            let mut keys = Vec::with_capacity(times.len());
            for (k, t) in times.iter().enumerate() {
                // (a cubic spline's key k is in-tangent, value, out-tangent: the value is the middle)
                let at = k * per_key + per_key / 2;
                let v = values.get(at).ok_or_else(|| {
                    crate::Error::Format(format!("animation {name}: fewer values than keys"))
                })?;
                let mut value = [0.0; 4];
                value[..width].copy_from_slice(&v[..width]);
                keys.push(Key { time: t[0], before: value, after: value, ease, split: false });
            }
            tracks.push(Track { bone, channel, keys });
        }
        let length = tracks.iter().flat_map(|t| &t.keys).map(|k| k.time).fold(0.0, f32::max);
        Ok(Clip { name, length, looped: true, tracks })
    }

    /// Node `i` under `parent` (its transform) and `bone` (its parent's bone).
    fn node(&mut self, i: usize, parent: &Mat4, bone: usize, default_mat: usize, depth: usize) -> Result<()> {
        if depth > 64 {
            return bad("glTF node tree is too deep (a loop?)");
        }
        let doc = self.doc;
        let n = doc["nodes"].get(i).ok_or_else(|| crate::Error::Format(format!("no node {i}")))?;
        let (rest, local) = if let Some(m) = floats(&n["matrix"]).filter(|m| m.len() == 16) {
            let m = Mat4::from_cols(&m);
            (Rest::Fixed(m), m)
        } else {
            let t = floats(&n["translation"]).filter(|v| v.len() == 3).unwrap_or(vec![0.0; 3]);
            let r = floats(&n["rotation"]).filter(|v| v.len() == 4).unwrap_or(vec![0.0, 0.0, 0.0, 1.0]);
            let s = floats(&n["scale"]).filter(|v| v.len() == 3).unwrap_or(vec![1.0; 3]);
            let (t, r, s) = ([t[0], t[1], t[2]], [r[0], r[1], r[2], r[3]], [s[0], s[1], s[2]]);
            (Rest::Trs { t, r, s }, Mat4::translate(t).mul(&Mat4::quat(r)).mul(&Mat4::scale(s)))
        };
        let world = parent.mul(&local);
        let mut bone = bone;
        if self.rigged {
            let name = n["name"].as_str().map(String::from).unwrap_or(format!("node{i}"));
            self.bones.push(Bone { name, parent: Some(bone), rest });
            bone = self.bones.len() - 1;
            self.bone_of_node.insert(i, bone);
        }
        if n.get("skin").is_some() {
            self.scene.note("glTF skinning (drawn in its rest pose)");
        }
        if let Some(m) = n["mesh"].as_u64() {
            self.mesh(m as usize, &world, bone, default_mat)?;
        }
        for c in arr(n, "children").iter().filter_map(serde_json::Value::as_u64) {
            self.node(c as usize, &world, bone, default_mat, depth + 1)?;
        }
        Ok(())
    }

    fn mesh(&mut self, i: usize, world: &Mat4, bone: usize, default_mat: usize) -> Result<()> {
        let doc = self.doc;
        let m = doc["meshes"].get(i).ok_or_else(|| crate::Error::Format(format!("no mesh {i}")))?;
        for (pi, p) in arr(m, "primitives").iter().enumerate() {
            let mode = p["mode"].as_u64().unwrap_or(4);
            if mode < 4 {
                self.scene.note("glTF points / lines (left out)");
                continue;
            }
            let at = &p["attributes"];
            let Some(pos_acc) = at["POSITION"].as_u64() else { continue };
            if at.get("JOINTS_0").is_some() {
                self.scene.note("glTF skinning (drawn in its rest pose)");
            }
            if !arr(p, "targets").is_empty() {
                self.scene.note("glTF morph targets (left out)");
            }
            if at.get("TEXCOORD_1").is_some() {
                self.scene.note("glTF second texture coordinate set (left out)");
            }
            let positions: Vec<[f32; 3]> = self
                .accessor(pos_acc as usize, 3)?
                .into_iter()
                .map(|v| world.point([v[0], v[1], v[2]]))
                .collect();
            let normals: Vec<[f32; 3]> = match at["NORMAL"].as_u64() {
                Some(a) => self
                    .accessor(a as usize, 3)?
                    .into_iter()
                    .map(|v| world.normal([v[0], v[1], v[2]]))
                    .collect(),
                None => Vec::new(),
            };
            let uvs: Vec<[f32; 2]> = match at["TEXCOORD_0"].as_u64() {
                Some(a) => self.accessor(a as usize, 2)?.into_iter().map(|v| [v[0], v[1]]).collect(),
                None => Vec::new(),
            };
            let colors: Vec<[f32; 4]> = match at["COLOR_0"].as_u64() {
                Some(a) => {
                    let width = self.accessor_width(a as usize);
                    self.accessor(a as usize, width)?
                        .into_iter()
                        .map(|v| [v[0], v[1], v[2], if width == 4 { v[3] } else { 1.0 }])
                        .collect()
                }
                None => Vec::new(),
            };
            let n = positions.len() as u32;
            let idx: Vec<u32> = match p["indices"].as_u64() {
                Some(a) => self.accessor(a as usize, 1)?.into_iter().map(|v| v[0] as u32).collect(),
                None => (0..n).collect(),
            };
            if idx.iter().any(|&k| k >= n) {
                return bad(format!("mesh {i} primitive {pi}: an index points past the vertices"));
            }
            let mirror = world.det3() < 0.0;
            let mut polys = Vec::new();
            let mut tri = |a: u32, b: u32, c: u32| {
                if a != b && b != c && a != c {
                    polys.push(if mirror { vec![a, c, b] } else { vec![a, b, c] });
                }
            };
            match mode {
                4 => idx.as_chunks::<3>().0.iter().for_each(|t| tri(t[0], t[1], t[2])),
                5 => (2..idx.len()).for_each(|k| {
                    if k % 2 == 0 {
                        tri(idx[k - 2], idx[k - 1], idx[k]);
                    } else {
                        tri(idx[k - 1], idx[k - 2], idx[k]);
                    }
                }),
                6 => (2..idx.len()).for_each(|k| tri(idx[0], idx[k - 1], idx[k])),
                _ => {}
            }
            let material = p["material"]
                .as_u64()
                .map(|m| m as usize)
                .filter(|&m| m < default_mat)
                .unwrap_or(default_mat);
            self.scene.meshes.push(SrcMesh { material, positions, normals, uvs, colors, polys, bone });
        }
        Ok(())
    }

    fn material(&mut self, i: usize, m: &Value) -> Result<SrcMaterial> {
        let name = m["name"].as_str().map(String::from).unwrap_or(format!("material{i}"));
        let mut mat = SrcMaterial::new(&name);
        let pbr = &m["pbrMetallicRoughness"];
        if let Some(c) = floats(&pbr["baseColorFactor"]).filter(|c| c.len() == 4) {
            mat.color = [c[0], c[1], c[2], c[3]];
        }
        mat.double_sided = m["doubleSided"].as_bool().unwrap_or(false);
        mat.blend = m["alphaMode"].as_str() == Some("BLEND");
        for key in ["normalTexture", "occlusionTexture", "emissiveTexture"] {
            if m.get(key).is_some() {
                self.scene.note(format!("glTF {key} (the DS has one texture per polygon: left out)"));
            }
        }
        let tinfo = &pbr["baseColorTexture"];
        if let Some(t) = tinfo["index"].as_u64() {
            if tinfo["texCoord"].as_u64().unwrap_or(0) != 0 {
                self.scene.note("glTF texture on a second coordinate set (uses the first)");
            }
            if tinfo["extensions"].get("KHR_texture_transform").is_some() {
                self.scene.note("glTF texture transform (left out)");
            }
            let (tex, wrap) = self.texture(t as usize)?;
            mat.texture = tex;
            mat.wrap = wrap;
        }
        Ok(mat)
    }

    /// Our texture for glTF texture `t` (decoded once) and its sampler's wrap modes.
    fn texture(&mut self, t: usize) -> Result<(Option<usize>, [Wrap; 2])> {
        let doc = self.doc;
        let tv = doc["textures"].get(t).ok_or_else(|| crate::Error::Format(format!("no texture {t}")))?;
        let wrap_of = |code: Option<u64>| match code {
            Some(33071) => Wrap::Clamp,
            Some(33648) => Wrap::Mirror,
            _ => Wrap::Repeat,
        };
        let sampler = tv["sampler"].as_u64().and_then(|s| doc["samplers"].get(s as usize));
        let wrap = match sampler {
            Some(s) => [wrap_of(s["wrapS"].as_u64()), wrap_of(s["wrapT"].as_u64())],
            None => [Wrap::Repeat; 2],
        };
        if let Some(have) = self.tex_map.get(t).copied().flatten() {
            return Ok((Some(have), wrap));
        }
        let Some(src) = tv["source"].as_u64() else {
            self.scene.note("glTF texture without a PNG source (left out)");
            return Ok((None, wrap));
        };
        let img =
            doc["images"].get(src as usize).ok_or_else(|| crate::Error::Format(format!("no image {src}")))?;
        let bytes = if let Some(uri) = img["uri"].as_str() {
            read_uri(uri, self.dir)?
        } else if let Some(view) = img["bufferView"].as_u64() {
            self.view_bytes(view as usize)?.to_vec()
        } else {
            return bad(format!("image {src} has neither a URI nor a buffer view"));
        };
        let name = img["name"].as_str().map(String::from).unwrap_or(format!("image{src}"));
        let tex = pngread::decode(&name, &bytes)?;
        self.scene.textures.push(tex);
        let ours = self.scene.textures.len() - 1;
        self.tex_map[t] = Some(ours);
        Ok((Some(ours), wrap))
    }

    fn view_bytes(&self, v: usize) -> Result<&[u8]> {
        let view = self.doc["bufferViews"]
            .get(v)
            .ok_or_else(|| crate::Error::Format(format!("no buffer view {v}")))?;
        let buf = self
            .buffers
            .get(view["buffer"].as_u64().unwrap_or(0) as usize)
            .ok_or_else(|| crate::Error::Format("no such buffer".into()))?;
        let off = view["byteOffset"].as_u64().unwrap_or(0) as usize;
        let len = view["byteLength"].as_u64().unwrap_or(0) as usize;
        buf.get(off..off + len)
            .ok_or_else(|| crate::Error::Format(format!("buffer view {v} reaches past its buffer")))
    }

    /// How many numbers each element of accessor `a` has (SCALAR 1 … VEC4 4).
    fn accessor_width(&self, a: usize) -> usize {
        match self.doc["accessors"][a]["type"].as_str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT4") => 16,
            _ => 0,
        }
    }

    /// Accessor `a`'s elements as floats (normalised integers become 0..1 / −1..1; plain
    /// integers keep their values, for indices). `want` = the element width expected.
    fn accessor(&mut self, a: usize, want: usize) -> Result<Vec<Vec<f32>>> {
        let doc = self.doc;
        let acc = doc["accessors"].get(a).ok_or_else(|| crate::Error::Format(format!("no accessor {a}")))?;
        let width = self.accessor_width(a);
        if width != want {
            return bad(format!("accessor {a} has {width} numbers per element, expected {want}"));
        }
        if acc.get("sparse").is_some() {
            self.scene.note("glTF sparse accessors (their base values are used)");
        }
        let count = acc["count"].as_u64().unwrap_or(0) as usize;
        let ctype = acc["componentType"].as_u64().unwrap_or(5126);
        let normalized = acc["normalized"].as_bool().unwrap_or(false);
        let size = match ctype {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return bad(format!("accessor {a}: component type {ctype}")),
        };
        let Some(v) = acc["bufferView"].as_u64() else { return Ok(vec![vec![0.0; width]; count]) };
        let stride_given = doc["bufferViews"][v as usize]["byteStride"].as_u64().unwrap_or(0) as usize;
        let stride = if stride_given > 0 { stride_given } else { size * width };
        let off = acc["byteOffset"].as_u64().unwrap_or(0) as usize;
        let bytes = self.view_bytes(v as usize)?;
        let mut out = Vec::with_capacity(count);
        for e in 0..count {
            let mut el = Vec::with_capacity(width);
            for k in 0..width {
                let at = off + e * stride + k * size;
                let s = bytes
                    .get(at..at + size)
                    .ok_or_else(|| crate::Error::Format(format!("accessor {a} reaches past its view")))?;
                let x = match ctype {
                    5120 => {
                        let v = s[0] as i8 as f32;
                        if normalized {
                            (v / 127.0).max(-1.0)
                        } else {
                            v
                        }
                    }
                    5121 => {
                        let v = s[0] as f32;
                        if normalized {
                            v / 255.0
                        } else {
                            v
                        }
                    }
                    5122 => {
                        let v = i16::from_le_bytes([s[0], s[1]]) as f32;
                        if normalized {
                            (v / 32767.0).max(-1.0)
                        } else {
                            v
                        }
                    }
                    5123 => {
                        let v = u16::from_le_bytes([s[0], s[1]]) as f32;
                        if normalized {
                            v / 65535.0
                        } else {
                            v
                        }
                    }
                    5125 => u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as f32,
                    _ => f32::from_le_bytes([s[0], s[1], s[2], s[3]]),
                };
                el.push(x);
            }
            out.push(el);
        }
        Ok(out)
    }
}

/// The bytes a URI names: a `data:` URI, or a file relative to `dir` (`%20` etc. decoded).
fn read_uri(uri: &str, dir: Option<&Path>) -> Result<Vec<u8>> {
    if let Some(d) = b64::data_uri(uri) {
        return d;
    }
    let Some(dir) = dir else { return bad(format!("{uri}: external files need the model's folder")) };
    if uri.contains("://") || uri.starts_with('/') || uri.split(['/', '\\']).any(|p| p == "..") {
        return bad(format!("{uri}: only files beside the model are read"));
    }
    Ok(std::fs::read(dir.join(percent_decode(uri)))?)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent() {
        assert_eq!(percent_decode("my%20tex.png"), "my tex.png");
        assert_eq!(percent_decode("a%2"), "a%2");
    }

    #[test]
    fn minimal_triangle() {
        // One triangle, positions only, in an embedded buffer: 3 × VEC3 floats.
        let mut buf = Vec::new();
        for v in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, -1.0] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        let uri = format!("data:application/octet-stream;base64,{}", crate::b64::encode(&buf));
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"translation":[0,1,0]}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],
            "bufferViews":[{{"buffer":0,"byteLength":36}}],"buffers":[{{"byteLength":36,"uri":"{uri}"}}]}}"#
        );
        let s = parse(json.as_bytes(), None).unwrap();
        assert_eq!(s.meshes.len(), 1);
        assert_eq!(s.meshes[0].polys, vec![vec![0, 1, 2]]);
        assert_eq!(s.meshes[0].positions[1], [1.0, 1.0, 0.0]);
        assert_eq!(s.materials.len(), 1); // the default one
    }
}

#[cfg(test)]
mod rig_tests {
    use super::*;

    /// One triangle on node "blade" (moved 0, 10, 0) under node "base", and an animation turning
    /// the blade a quarter turn round y in a second.
    fn blade() -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0] {
            bin.extend(f.to_le_bytes()); // positions (36 bytes)
        }
        for f in [0.0f32, 1.0] {
            bin.extend(f.to_le_bytes()); // times (8 bytes)
        }
        let h = (0.5f32).sqrt();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, h, 0.0, h] {
            bin.extend(f.to_le_bytes()); // rotations (32 bytes)
        }
        let json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
            "nodes":[{{"name":"base","children":[1]}},{{"name":"blade","mesh":0,"translation":[0,10,0]}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "buffers":[{{"byteLength":76,"uri":"data:application/octet-stream;base64,{}"}}],
            "bufferViews":[{{"buffer":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":8}},
              {{"buffer":0,"byteOffset":44,"byteLength":32}}],
            "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
              {{"bufferView":1,"componentType":5126,"count":2,"type":"SCALAR"}},
              {{"bufferView":2,"componentType":5126,"count":2,"type":"VEC4"}}],
            "animations":[{{"name":"working","channels":[{{"sampler":0,"target":{{"node":1,"path":"rotation"}}}}],
              "samplers":[{{"input":1,"output":2}}]}}]}}"#,
            crate::b64::encode(&bin)
        );
        json.into_bytes()
    }

    #[test]
    fn nodes_are_bones_and_animations_clips() {
        let s = parse_rigged(&blade(), None).unwrap();
        let rig = s.rig.as_ref().unwrap();
        assert_eq!(rig.bones().iter().map(|b| b.name.as_str()).collect::<Vec<_>>(), ["", "base", "blade"]);
        assert_eq!(s.meshes[0].bone, 2);
        // the triangle rests at y = 10 (in metres: the model's own units)
        assert!(s.meshes[0].positions.iter().all(|p| (p[1] - 10.0).abs() < 1e-5));
        let clip = rig.clip("working");
        assert_eq!(rig.clips()[0].length, 1.0);
        // at the end of the clip (held just before it loops): +x turned a quarter round y is −z
        let p = rig.pose(clip, 0.999)[2].point([1.0, 10.0, 0.0]);
        assert!((p[2] + 1.0).abs() < 1e-2 && p[0].abs() < 1e-2, "{p:?}");
        assert!(s.unsupported.is_empty(), "{:?}", s.unsupported);
        assert!(parse(&blade(), None).unwrap().rig.is_none());
    }

    /// A glTF file of one triangle (corners (0,0,0), (1,0,0), (0,0,1)) on node 1 (`nodes`' JSON),
    /// with `channels` and `samplers` reading accessors 1.. from `data` (each its type and
    /// numbers; accessor 0 is the triangle).
    fn gltf(nodes: &str, channels: &str, samplers: &str, data: &[(&str, &[f32])]) -> Vec<u8> {
        let mut bin: Vec<u8> = Vec::new();
        let mut views = Vec::new();
        let mut accessors = Vec::new();
        let tri: &[f32] = &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        for (kind, numbers) in std::iter::once(&("VEC3", tri)).chain(data) {
            let width = match *kind {
                "SCALAR" => 1,
                "VEC3" => 3,
                _ => 4,
            };
            views.push(format!(
                r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
                bin.len(),
                numbers.len() * 4
            ));
            accessors.push(format!(
                r#"{{"bufferView":{},"componentType":5126,"count":{},"type":"{kind}"}}"#,
                views.len() - 1,
                numbers.len() / width
            ));
            for f in *numbers {
                bin.extend(f.to_le_bytes());
            }
        }
        format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":{nodes},
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "buffers":[{{"byteLength":{},"uri":"data:application/octet-stream;base64,{}"}}],
            "bufferViews":[{}],"accessors":[{}],
            "animations":[{{"name":"a","channels":{channels},"samplers":{samplers}}}]}}"#,
            bin.len(),
            crate::b64::encode(&bin),
            views.join(","),
            accessors.join(",")
        )
        .into_bytes()
    }

    const ARM: &str = r#"[{"name":"base","children":[1]},{"name":"arm","mesh":0,"translation":[0,10,0]}]"#;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    /// A stepped move and a straight-line scale, each replacing the node's own.
    #[test]
    fn step_moves_and_scales_replace_the_nodes_own() {
        let bytes = gltf(
            ARM,
            r#"[{"sampler":0,"target":{"node":1,"path":"translation"}},{"sampler":1,"target":{"node":1,"path":"scale"}}]"#,
            r#"[{"input":1,"output":2,"interpolation":"STEP"},{"input":3,"output":4}]"#,
            &[
                ("SCALAR", &[0.0, 1.0]),
                ("VEC3", &[0.0, 10.0, 0.0, 5.0, 10.0, 0.0]),
                ("SCALAR", &[0.0, 2.0]),
                ("VEC3", &[1.0, 1.0, 1.0, 3.0, 1.0, 1.0]),
            ],
        );
        let s = parse_rigged(&bytes, None).unwrap();
        let rig = s.rig.unwrap();
        assert_eq!(rig.clips()[0].length, 2.0);
        // the corner (1, 0, 0) rests at (1, 10, 0); at ½ s: not moved yet (a step), 1½ × wide
        let p = |t: f32| rig.pose(Some(0), t)[2].point([1.0, 10.0, 0.0]);
        assert!(close(p(0.5), [1.5, 10.0, 0.0]), "{:?}", p(0.5));
        // at 1½ s: moved to (5, 10, 0), 2½ × wide
        assert!(close(p(1.5), [7.5, 10.0, 0.0]), "{:?}", p(1.5));
    }

    /// A cubic spline's keys are (in-tangent, value, out-tangent): the values are read, the
    /// tangents left out (noted), the turn blended as a straight line between them.
    #[test]
    fn cubic_splines_read_their_values() {
        let h = (0.5f32).sqrt();
        let junk = [9.0f32; 4];
        let mut out = Vec::new();
        for q in [[0.0, 0.0, 0.0, 1.0], [0.0, h, 0.0, h]] {
            out.extend(junk);
            out.extend(q);
            out.extend(junk);
        }
        let bytes = gltf(
            ARM,
            r#"[{"sampler":0,"target":{"node":1,"path":"rotation"}}]"#,
            r#"[{"input":1,"output":2,"interpolation":"CUBICSPLINE"}]"#,
            &[("SCALAR", &[0.0, 1.0]), ("VEC4", &out)],
        );
        let s = parse_rigged(&bytes, None).unwrap();
        assert!(s.unsupported.iter().any(|u| u.contains("cubic")), "{:?}", s.unsupported);
        let rig = s.rig.unwrap();
        let key = rig.clips()[0].tracks[0].keys[1];
        assert!((key.before[1] - h).abs() < 1e-6 && (key.before[3] - h).abs() < 1e-6);
        // at the end: +x a quarter turn round y is −z
        let p = rig.pose(Some(0), 0.999)[2].point([1.0, 10.0, 0.0]);
        assert!(p[0].abs() < 1e-2 && (p[1] - 10.0).abs() < 1e-3 && (p[2] + 1.0).abs() < 1e-3, "{p:?}");
    }

    /// Keys on a node given as a matrix (which glTF forbids) are left out and noted.
    #[test]
    fn a_matrix_node_never_moves() {
        let nodes = r#"[{"name":"base","children":[1]},
            {"name":"arm","mesh":0,"matrix":[1,0,0,0, 0,1,0,0, 0,0,1,0, 0,10,0,1]}]"#;
        let bytes = gltf(
            nodes,
            r#"[{"sampler":0,"target":{"node":1,"path":"translation"}}]"#,
            r#"[{"input":1,"output":2}]"#,
            &[("SCALAR", &[0.0, 1.0]), ("VEC3", &[0.0, 0.0, 0.0, 9.0, 9.0, 9.0])],
        );
        let s = parse_rigged(&bytes, None).unwrap();
        assert!(s.unsupported.iter().any(|u| u.contains("matrix")), "{:?}", s.unsupported);
        let rig = s.rig.unwrap();
        assert!(rig.clips()[0].tracks.is_empty());
        assert!(close(rig.pose(Some(0), 0.5)[2].point([1.0, 10.0, 0.0]), [1.0, 10.0, 0.0]));
    }
}
