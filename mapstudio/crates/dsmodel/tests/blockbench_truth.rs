//! Ground truth from Blockbench itself (review of work/pocket-models, finding 4 / L6): our
//! `.bbmodel` reader against Blockbench's own glTF export of the same model.
//!
//! The pair: `tests/fixtures/sawmill.bbmodel` (a copy of `art/pocket/machines/sawmill.bbmodel` as
//! it was on 2026-12-17) and `tests/fixtures/sawmill_blockbench.gltf`, which Playwright exported
//! from it with Blockbench 5.2.4 (File → Export → glTF, buffers and pictures embedded). Both are
//! our own art: nine 16 × 16 pictures of plain paint, no game data. The copy keeps the pair in
//! step: when the sawmill is changed, this test still checks the model the export was made from.
//! (To refresh: copy the new model here and export it again over the `.gltf`.)
//!
//! The glTF side is read with our own glTF reader ([`dsmodel::gltf`]). glTF is an open standard
//! with no conventions of its own to guess (its node transforms, quaternions and samplers are
//! spelled out), so what it gives is where Blockbench draws each corner.
//!
//! What is compared, element by element (a cube in Blockbench is a node of the same name in the
//! export), at rest:
//! - **faces**: the same number, each with the same four corners (world space);
//! - **UVs**: each corner's;
//! - **facing**: our corner order (counter-clockwise from the front) gives the normal Blockbench
//!   writes for that face;
//! - **pictures**: the face wears a picture with the same pixels;
//! - **the group tree**: each group (a bone) hangs from the group of the same name.
//!
//! And moving: for every clip (`idle`, `working`, `full`) at every time Blockbench sampled it,
//! each corner of each element is where Blockbench puts it. This pins the format-5.0 axis rule
//! (reading the sawmill as an older project puts the saw's blades elsewhere), the pivots, steps,
//! sizes and the Catmull-Rom curve (the `log`'s and `full`'s smooth keys) against Blockbench,
//! not against our reading of its source.
//!
//! Not covered, because the sawmill has none: turns round two axes at once (so the Euler
//! *order*; its turns are each round one axis), a face's UV `rotation`, box UV, mesh elements,
//! and keys with two data points. A second exported model with those would cover them.
//!
//! Where the export differs by **convention**, not by meaning, the test normalises it (named
//! where it happens); the tolerances stay tight:
//! 1. **Units**: glTF is in metres, one Blockbench pixel = 1/16 m. Our glTF reader keeps the
//!    file's numbers and says so in `Scene::unit_scale` (16), so glTF positions are multiplied
//!    by it. No axis is flipped: Blockbench and glTF are both +y up, and the export keeps +x and
//!    +z as they are.
//! 2. **Faces split into triangles**: Blockbench writes each face as four corners of its own and
//!    two triangles; we keep the quad. The triangles are joined back into faces by the corners
//!    they share, and faces are matched by their corner positions, not by their order in the file.
//! 3. **Corner order**: Blockbench starts each face at another corner, so corners are matched by
//!    position within a face.
//! 4. **Normals**: our bbmodel reader writes none (the converter works them out from the corner
//!    order); our face normal from the corner order is compared with Blockbench's.
//! 5. **Shared corner lists**: a cube wearing two pictures becomes one glTF primitive per
//!    picture, and every primitive carries all 24 of the cube's corners; only its triangles say
//!    which faces are its own. So a primitive's faces are built from the corners its triangles
//!    use.
//! 6. **Sampled animations**: Blockbench bakes its keys into glTF samples (24 a second, extra
//!    keys left out where a segment is straight), turns as quaternions, and moves and sizes as
//!    the node's whole value rather than its change. So poses are compared only *at* the
//!    sampled times, where a straight-line glTF segment is exactly Blockbench's own value. The
//!    end of a looping clip is left out: both readers play it from the start again there.
//!
//! Texture space needs no flip: glTF's UV (0, 0) is the picture's top-left, as ours.

use dsmodel::math;
use dsmodel::rig::Ease;
use dsmodel::{bbmodel, gltf, Scene, SrcMesh};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// How far apart two positions may be (in Blockbench pixels): float rounding only. A real
/// mistake (a flipped axis, a wrong pivot) is off by at least a fraction of a pixel.
const POS_TOL: f32 = 1e-3;
/// UVs (0..1 across the picture; a texel is 1/16).
const UV_TOL: f32 = 1e-5;
/// Normals (unit vectors): cos of about 0.1 degree.
const NORMAL_DOT: f32 = 0.999_998;

fn close3(a: [f32; 3], b: [f32; 3], tol: f32) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() <= tol)
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = math::sub(a, b);
    math::dot(d, d).sqrt()
}

/// One face as a list of corners, each its position (Blockbench pixels, rest pose), UV and
/// picture; plus the face's normal and which element mesh corner each came from.
#[derive(Debug)]
struct Face {
    corners: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    /// The face's normal: ours from the corner order, Blockbench's as written.
    normal: [f32; 3],
    /// The picture's pixels (RGBA8, its size first).
    picture: (u32, u32, Vec<u8>),
}

fn picture_of(scene: &Scene, m: &SrcMesh) -> (u32, u32, Vec<u8>) {
    let t = scene.materials[m.material].texture.expect("every sawmill face wears a picture");
    let tex = &scene.textures[t];
    (tex.width, tex.height, tex.rgba.clone())
}

/// Our faces: each polygon is one face, its normal from its corner order.
fn our_faces(scene: &Scene) -> Vec<Face> {
    let mut out = Vec::new();
    for m in &scene.meshes {
        for poly in &m.polys {
            let corners: Vec<[f32; 3]> = poly.iter().map(|&i| m.positions[i as usize]).collect();
            out.push(Face {
                normal: math::poly_normal(&corners),
                uvs: poly.iter().map(|&i| m.uvs[i as usize]).collect(),
                corners,
                picture: picture_of(scene, m),
            });
        }
    }
    out
}

/// Blockbench's faces from its triangles (convention 2): triangles sharing a corner index are
/// one face. Positions scaled to pixels (convention 1).
fn blockbench_faces(scene: &Scene, meshes: &[&SrcMesh]) -> Vec<Face> {
    let mut out = Vec::new();
    for m in meshes {
        // Rust note: a "union-find" in its simplest form: `group[i]` is the corner that stands
        // for i's face; `find` follows the chain to the top.
        let mut group: Vec<usize> = (0..m.positions.len()).collect();
        fn find(g: &mut [usize], mut i: usize) -> usize {
            while g[i] != i {
                i = g[i];
            }
            i
        }
        for tri in &m.polys {
            let a = find(&mut group, tri[0] as usize);
            for &k in &tri[1..] {
                let b = find(&mut group, k as usize);
                group[b] = a;
            }
        }
        let mut faces: Vec<Vec<usize>> = Vec::new();
        let mut face_of_root = std::collections::HashMap::new();
        // Only the corners its triangles use (convention 5).
        let used: BTreeSet<usize> = m.polys.iter().flatten().map(|&i| i as usize).collect();
        for i in used {
            let root = find(&mut group, i);
            let f = *face_of_root.entry(root).or_insert_with(|| {
                faces.push(Vec::new());
                faces.len() - 1
            });
            faces[f].push(i);
        }
        for corners in faces {
            let normal = math::normalize(corners.iter().fold([0.0; 3], |s, &i| {
                let n = m.normals[i];
                [s[0] + n[0], s[1] + n[1], s[2] + n[2]]
            }));
            // Every corner of one face carries the same normal (Blockbench's faces are flat).
            for &i in &corners {
                assert!(math::dot(m.normals[i], normal) > NORMAL_DOT, "a bent face in the export");
            }
            out.push(Face {
                corners: corners.iter().map(|&i| m.positions[i].map(|v| v * scene.unit_scale)).collect(),
                uvs: corners.iter().map(|&i| m.uvs[i]).collect(),
                normal,
                picture: picture_of(scene, m),
            });
        }
    }
    out
}

/// The sawmill's elements in file order: (name, uuid).
fn elements(project: &serde_json::Value) -> Vec<(String, String)> {
    project["elements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["name"].as_str().unwrap().to_string(), e["uuid"].as_str().unwrap().to_string()))
        .collect()
}

/// Our reading of the project with only element `uuid` in it (the others set not to export):
/// our reader keeps no element names, so this is how one element's faces are found. Read
/// rigged, so the faces say which group (bone) holds them.
fn only(project: &serde_json::Value, uuid: &str) -> Scene {
    let mut p = project.clone();
    for e in p["elements"].as_array_mut().unwrap() {
        if e["uuid"].as_str() != Some(uuid) {
            e["export"] = serde_json::Value::Bool(false);
        }
    }
    bbmodel::parse_rigged(&serde_json::to_vec(&p).unwrap(), None).unwrap()
}

/// The export's bone of the node named `name` that holds a mesh (a group and a cube may share a
/// name: the sawmill's `log`), and its meshes.
fn export_element<'s>(export: &'s Scene, name: &str) -> (usize, Vec<&'s SrcMesh>) {
    let rig = export.rig.as_ref().unwrap();
    let mut found = rig
        .bones()
        .iter()
        .enumerate()
        .filter(|(_, b)| b.name == name)
        .map(|(i, _)| (i, export.meshes.iter().filter(|m| m.bone == i).collect::<Vec<_>>()))
        .filter(|(_, ms)| !ms.is_empty());
    let one = found.next().unwrap_or_else(|| panic!("{name}: not in Blockbench's export"));
    assert!(found.next().is_none(), "{name}: two meshes of that name in the export");
    one
}

/// Pairs our faces with Blockbench's by their corners (convention 2) and checks each pair's
/// UVs, facing and picture. Returns, for each of our corners, Blockbench's corner at the same
/// place: (our mesh corner position, its partner), for the animation check.
fn compare_faces(name: &str, ours: &[Face], theirs: &[Face]) -> Vec<([f32; 3], [f32; 3])> {
    assert_eq!(ours.len(), theirs.len(), "{name}: face count");
    let mut used = vec![false; theirs.len()];
    let mut pairs = Vec::new();
    for (fi, f) in ours.iter().enumerate() {
        assert_eq!(f.corners.len(), 4, "{name}: our face {fi} isn't a quad");
        // the Blockbench face with the same corners, in any order (convention 3)
        let same = |g: &Face| {
            g.corners.len() == f.corners.len()
                && f.corners.iter().all(|&c| g.corners.iter().any(|&d| close3(c, d, POS_TOL)))
        };
        let k = (0..theirs.len())
            .find(|&k| !used[k] && same(&theirs[k]))
            .unwrap_or_else(|| panic!("{name}: our face {fi} {:?} isn't one of Blockbench's", f.corners));
        used[k] = true;
        let g = &theirs[k];
        for (ci, &c) in f.corners.iter().enumerate() {
            let d = g.corners.iter().position(|&d| close3(c, d, POS_TOL)).unwrap();
            let (a, b) = (f.uvs[ci], g.uvs[d]);
            assert!(
                (a[0] - b[0]).abs() <= UV_TOL && (a[1] - b[1]).abs() <= UV_TOL,
                "{name}: face at {:?}, corner {c:?}: UV ours {a:?}, Blockbench's {b:?}",
                f.corners
            );
            pairs.push((c, g.corners[d]));
        }
        assert!(
            math::dot(f.normal, g.normal) > NORMAL_DOT,
            "{name}: face at {:?} faces {:?}, Blockbench's {:?}",
            f.corners,
            f.normal,
            g.normal
        );
        assert!(f.picture == g.picture, "{name}: face at {:?} wears another picture", f.corners);
    }
    pairs
}

/// The times at which the export's pose of `bone` is exactly Blockbench's (convention 6): the
/// key times every straight-line track on it or a group it hangs from has in common. A track of
/// one key or of steps holds its exact value all the time, so it adds no limit; with no such
/// track at all, the bone stands still and the clip's start is enough.
fn sampled_times(rig: &dsmodel::rig::Rig, clip: &dsmodel::rig::Clip, bone: usize) -> Vec<f32> {
    let mut chain = vec![bone];
    while let Some(p) = rig.bones()[*chain.last().unwrap()].parent {
        chain.push(p);
    }
    let mut times: Option<Vec<f32>> = None;
    for track in &clip.tracks {
        let exact_always = track.keys.len() < 2 || track.keys.iter().all(|k| k.ease == Ease::Step);
        if !chain.contains(&track.bone) || exact_always {
            continue;
        }
        let mine: Vec<f32> = track.keys.iter().map(|k| k.time).collect();
        times = Some(match times {
            None => mine,
            Some(have) => have.into_iter().filter(|t| mine.contains(t)).collect(),
        });
    }
    times.unwrap_or(vec![0.0])
}

#[test]
fn sawmill_reads_as_blockbench_exports_it() {
    let bb_bytes = std::fs::read(fixture("sawmill.bbmodel")).unwrap();
    let project: serde_json::Value = serde_json::from_slice(&bb_bytes).unwrap();
    let export =
        gltf::parse_rigged(&std::fs::read(fixture("sawmill_blockbench.gltf")).unwrap(), None).unwrap();
    // (convention 1: the export's numbers are metres)
    assert_eq!(export.unit_scale, 16.0);
    let whole = bbmodel::parse_rigged(&bb_bytes, None).unwrap();
    assert_eq!(whole.unit_scale, 1.0);
    assert!(whole.unsupported.is_empty(), "{:?}", whole.unsupported);
    let rig = whole.rig.as_ref().unwrap();
    let theirs = export.rig.as_ref().unwrap();

    // The group tree: each of our groups hangs from the group of the same name in the export.
    let parent_name =
        |r: &dsmodel::rig::Rig, i: usize| r.bones()[i].parent.map_or_default(|p| r.bones()[p].name.clone());
    for (i, b) in rig.bones().iter().enumerate().skip(1) {
        // (the export's group node of that name: the one holding no mesh)
        let j = (0..theirs.bones().len())
            .find(|&j| theirs.bones()[j].name == b.name && !export.meshes.iter().any(|m| m.bone == j))
            .unwrap_or_else(|| panic!("group {}: not in the export", b.name));
        // (both readers' bone 0 is the model itself, named "": the top group hangs from it)
        assert_eq!(parent_name(rig, i), parent_name(theirs, j), "group {}: parent", b.name);
    }

    // Every element, at rest; each mesh-holding node of the export is one of them.
    let elements = elements(&project);
    let element_nodes =
        theirs.bones().iter().enumerate().filter(|(i, _)| export.meshes.iter().any(|m| m.bone == *i)).count();
    assert_eq!(elements.len(), element_nodes, "elements in the export");
    let mut total_faces = 0;
    let mut checked = Vec::new();
    for (name, uuid) in &elements {
        let mine = only(&project, uuid);
        let ours = our_faces(&mine);
        let bones: BTreeSet<usize> = mine.meshes.iter().map(|m| m.bone).collect();
        assert_eq!(bones.len(), 1, "{name}: faces in one group");
        let (their_bone, their_meshes) = export_element(&export, name);
        let pairs = compare_faces(name, &ours, &blockbench_faces(&export, &their_meshes));
        total_faces += ours.len();
        checked.push((name.clone(), *bones.first().unwrap(), their_bone, pairs));
    }
    assert_eq!(total_faces, whole.polygon_count(), "faces of all elements");
    assert_eq!(total_faces, 26 * 6, "the sawmill's 26 cubes, six faces each");

    // Moving: every clip of the export, each element at the times Blockbench sampled the
    // groups that move it (convention 6).
    let unit = export.unit_scale;
    let mut worst = 0.0f32;
    let mut poses = 0;
    for clip in theirs.clips() {
        let ours_clip = rig.clip(&clip.name).unwrap_or_else(|| panic!("clip {}: not ours", clip.name));
        let length = rig.clips()[ours_clip].length;
        for (name, our_bone, their_bone, pairs) in &checked {
            for t in sampled_times(theirs, clip, *their_bone) {
                if length > 0.0 && t >= length - 1e-4 {
                    continue;
                }
                let a = rig.pose(Some(ours_clip), t)[*our_bone];
                let b = theirs.pose(theirs.clip(&clip.name), t)[*their_bone];
                for &(p, q) in pairs {
                    let mine = a.point(p);
                    let blockbench = b.point(q.map(|v| v / unit)).map(|v| v * unit);
                    let d = dist(mine, blockbench);
                    worst = worst.max(d);
                    assert!(
                        d <= POS_TOL,
                        "{}: {name} at {t:.4} s, corner {p:?}: ours {mine:?}, Blockbench's {blockbench:?}",
                        clip.name
                    );
                }
                poses += 1;
            }
        }
    }
    assert!(poses > 40, "only {poses} poses compared");
    eprintln!("{poses} poses compared, worst corner {worst:.6} px apart");
}
