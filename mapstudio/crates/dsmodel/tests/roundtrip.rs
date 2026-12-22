//! Every fixture (our own art, made by tests/fixtures/make_fixtures.py): read → convert →
//! nsbmdw writes the NSBMD → it parses back byte for byte → mapmodel reads it, finds every
//! texture and draws the same silhouette as the source.

use dsmodel::convert::{convert, Light, Options};
use dsmodel::preview;
use mapmodel::render::{render, Options as RenderOptions};
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

const FIXTURES: [&str; 4] = ["pillar.bbmodel", "crate.gltf", "crate.glb", "lamp.obj"];

/// Pixels that aren't the background.
fn coverage(img: &mapmodel::render::Image, bg: [u8; 4]) -> Vec<bool> {
    img.rgba.chunks(4).map(|p| p[0..3] != bg[0..3]).collect()
}

#[test]
fn every_fixture_round_trips() {
    for name in FIXTURES {
        let scene = dsmodel::load(&fixture(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        for light in [Light::Baked, Light::Normals] {
            let ds = convert(&scene, &Options { light, name: "test".into(), ..Default::default() });
            let r = &ds.report;
            assert_eq!(r.errors(), 0, "{name}: {r}");
            assert_eq!(r.warnings(), 0, "{name}: {r}");

            // nsbmdw reads its own output back to the same bytes.
            let bytes = dsmodel::nsbmd::write(&ds, true).unwrap();
            let bmd = nsbmdw::model::Bmd::parse(&bytes).unwrap();
            assert_eq!(bmd.to_bytes().unwrap(), bytes, "{name}");
            let info = &bmd.model().unwrap().info;
            assert_eq!(info.polygons as usize, r.polygons, "{name}");

            // mapmodel reads it, with every texture found in the NSBMD's own TEX0.
            let (model, textures, res) = mapmodel::load_map_model_report(&bytes, None).unwrap();
            assert!(res.missing.is_empty(), "{name}: {:?}", res.missing);
            assert_eq!(textures.len(), ds.textures.len(), "{name}");
            assert_eq!(model.triangle_count(), r.triangles + 2 * r.quads, "{name}");

            // Same place and size as the source, to fx16 precision.
            let (src, _) = preview::source_model(&scene, r.scale);
            let (lo_s, hi_s) = src.bounds();
            let (lo_c, hi_c) = model.bounds();
            let tol = r.pos_scale / 4096.0 * 2.0;
            for a in 0..3 {
                assert!(
                    (lo_s[a] - lo_c[a]).abs() <= tol && (hi_s[a] - hi_c[a]).abs() <= tol,
                    "{name}: {lo_s:?} {hi_s:?} vs {lo_c:?} {hi_c:?}"
                );
            }

            // The two renders cover nearly the same pixels.
            let (sm, st) = preview::source_model(&scene, r.scale);
            let opts = RenderOptions::default();
            let a = coverage(&render(&sm, &st, preview::DEFAULT_VIEW, 128, 128, opts), opts.background);
            let b =
                coverage(&render(&model, &textures, preview::DEFAULT_VIEW, 128, 128, opts), opts.background);
            let both = a.iter().zip(&b).filter(|(x, y)| **x && **y).count();
            let either = a.iter().zip(&b).filter(|(x, y)| **x || **y).count();
            assert!(either > 300, "{name}: drew almost nothing ({either} px)");
            assert!(both as f32 / either as f32 > 0.95, "{name}: silhouettes differ ({both} / {either})");
        }
    }
}

#[test]
fn gltf_and_glb_give_the_same_model() {
    let opts = Options::default();
    let a = convert(&dsmodel::load(&fixture("crate.gltf")).unwrap(), &opts);
    let b = convert(&dsmodel::load(&fixture("crate.glb")).unwrap(), &opts);
    assert_eq!(dsmodel::nsbmd::write(&a, true).unwrap(), dsmodel::nsbmd::write(&b, true).unwrap());
}

#[test]
fn conversion_is_deterministic() {
    for name in FIXTURES {
        let scene = dsmodel::load(&fixture(name)).unwrap();
        let one = dsmodel::nsbmd::write(&convert(&scene, &Options::default()), true).unwrap();
        let two = dsmodel::nsbmd::write(&convert(&scene, &Options::default()), true).unwrap();
        assert_eq!(one, two, "{name}");
    }
}

#[test]
fn separate_texture_file_binds_by_name() {
    // The Phase 4b path: the model without textures, bound by name to a texture set.
    let scene = dsmodel::load(&fixture("pillar.bbmodel")).unwrap();
    let ds = convert(&scene, &Options::default());
    let model = dsmodel::nsbmd::write(&ds, false).unwrap();
    let set = dsmodel::nsbmd::write_nsbtx(&ds).unwrap().unwrap();
    let (_, textures, res) = mapmodel::load_map_model_report(&model, Some(&set)).unwrap();
    assert!(res.missing.is_empty(), "{:?}", res.missing);
    assert_eq!(textures.len(), 1);
    let (_, none, res) = mapmodel::load_map_model_report(&model, None).unwrap();
    assert!(none.is_empty() && !res.missing.is_empty());
}

#[test]
fn blockbench_pillar_shape() {
    let s = dsmodel::load(&fixture("pillar.bbmodel")).unwrap();
    // 3 cubes × 6 faces + a pyramid of 4 triangles and a square bottom.
    assert_eq!(s.polygon_count(), 18 + 5);
    let ds = convert(&s, &Options::default());
    // 16 px wide base = one tile; the whole pillar is 40 px = 2.5 tiles high.
    let (lo, hi) = ds.report.bounds;
    assert!((hi[1] - lo[1] - 40.0).abs() < 0.01);
    assert!((hi[0] - lo[0] - 16.97).abs() < 0.05, "the cap turned 45° reaches past the base: {lo:?} {hi:?}");
    // The cube faces stay quads; the pyramid's sides are triangles.
    assert_eq!((ds.report.quads, ds.report.triangles), (19, 4));
}

#[test]
fn budgets_warn() {
    // A big texture and many polygons: a 32 × 32 grid of quads with a 512 × 512 noisy picture.
    let mut m = dsmodel::SrcMesh::default();
    for z in 0..=32 {
        for x in 0..=32 {
            m.positions.push([x as f32, 0.0, z as f32]);
            m.uvs.push([x as f32 / 32.0, z as f32 / 32.0]);
        }
    }
    for z in 0..32u32 {
        for x in 0..32u32 {
            let i = z * 33 + x;
            m.polys.push(vec![i, i + 33, i + 34, i + 1]);
        }
    }
    let mut rgba = Vec::new();
    for i in 0..512u32 * 512 {
        let v = i.wrapping_mul(2_654_435_761);
        rgba.extend([(v >> 8) as u8, (v >> 16) as u8, (v >> 24) as u8, 255]);
    }
    let mut mat = dsmodel::SrcMaterial::new("noise");
    mat.texture = Some(0);
    let scene = dsmodel::Scene {
        meshes: vec![m],
        materials: vec![mat],
        textures: vec![dsmodel::SrcTexture { name: "noise".into(), width: 512, height: 512, rgba }],
        unit_scale: 4.0,
        unsupported: vec!["glTF animations (left out)".into()],
        rig: None,
    };
    let ds = convert(&scene, &Options::default());
    let text = ds.report.to_string();
    assert!(text.contains("1024 polygons: heavy"), "{text}");
    assert!(text.contains("never go past 256"), "{text}");
    assert!(text.contains("colours quantised"), "{text}");
    // 256 KB is under the 270 KB measured safe in game (TEX_BYTES_ERROR): a warning, not an error
    assert!(text.contains("256 KB of textures (warn past 64 KB"), "{text}");
    assert!(text.contains("not carried over: glTF animations"), "{text}");
}
