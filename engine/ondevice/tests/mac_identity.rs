//! Does the library make what the Mac's tools make? Runs on a developer's Mac only: it reads the
//! built ROM (build/Duotone.nds) and compares with the Python tools' outputs in build/
//! (tools/gen_battle_data.py: battle_data.tsv, icons/, item_icons/, type_icons/;
//! tools/kyurem_model.py: kyurem/gltf/). Without them (CI, a fresh clone) it says so and passes.
//!
//!   DUO_ROM=<built ROM>   DUO_REF=<folder with the Python outputs>   (default: the repo's build/)
//!   DUO_OUT=<scratch folder>   (default build/ondevice-test/; ROM-made: never committed)
//!
//! What "the same" means:
//! - battle_data.tsv: byte for byte, without the F / P lines (the Mac's developer-only
//!   "Test battles" list, made from the git-ignored artwork/ folder);
//! - icons: the same files, pixel for pixel (PNG compression may differ);
//! - Kyurem: textures and cry.wav byte for byte; each .gltf the same JSON and every accessor the
//!   same values, apart from where each piece sits in the .bin (upstream apicula laid the
//!   animation times out in hash order, differently every run).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use duo_ondevice::{Progress, make_all, png};
use serde_json::Value;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn env_path(key: &str, default: PathBuf) -> PathBuf {
    std::env::var_os(key).map(PathBuf::from).unwrap_or(default)
}

fn files(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

fn same_pixels(dir: &str, ours: &Path, theirs: &Path) -> usize {
    let (a, b) = (files(ours), files(theirs));
    assert_eq!(a, b, "{dir}: different files");
    for f in &a {
        let x = png::decode(&std::fs::read(ours.join(f)).unwrap())
            .unwrap_or_else(|| panic!("{dir}/{f}: ours unreadable"));
        let y = png::decode(&std::fs::read(theirs.join(f)).unwrap())
            .unwrap_or_else(|| panic!("{dir}/{f}: Mac's unreadable"));
        assert!(x == y, "{dir}/{f}: different pixels");
    }
    a.len()
}

/// One accessor's values (its elements' bytes, whatever the stride or offset).
fn accessor(g: &Value, bin: &[u8], i: usize) -> Vec<u8> {
    let a = &g["accessors"][i];
    let comp = match a["componentType"].as_u64().unwrap() {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        _ => 4,
    };
    let n = match a["type"].as_str().unwrap() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        t => panic!("accessor type {t}"),
    };
    let Some(view) = a["bufferView"].as_u64() else { return vec![] };
    let v = &g["bufferViews"][view as usize];
    let start =
        v["byteOffset"].as_u64().unwrap_or(0) as usize + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let size = comp * n;
    let stride = v["byteStride"].as_u64().map_or(size, |s| s as usize);
    (0..a["count"].as_u64().unwrap() as usize)
        .flat_map(|k| bin[start + k * stride..start + k * stride + size].to_vec())
        .collect()
}

/// The JSON with the parts that only say where things sit in the .bin taken out.
fn layout_free(mut g: Value) -> Value {
    let o = g.as_object_mut().unwrap();
    o.remove("bufferViews");
    for a in o.get_mut("accessors").and_then(Value::as_array_mut).into_iter().flatten() {
        let a = a.as_object_mut().unwrap();
        a.remove("bufferView");
        a.remove("byteOffset");
    }
    g
}

fn same_gltf(name: &str, ours: &Path, theirs: &Path) {
    let read = |dir: &Path| -> (Value, Vec<u8>) {
        let g: Value = serde_json::from_slice(&std::fs::read(dir.join(name)).unwrap()).unwrap();
        let bin =
            g["buffers"][0]["uri"].as_str().map(|u| std::fs::read(dir.join(u)).unwrap()).unwrap_or_default();
        (g, bin)
    };
    let ((g1, b1), (g2, b2)) = (read(ours), read(theirs));
    assert_eq!(b1.len(), b2.len(), "{name}: .bin sizes differ");
    let count = g1["accessors"].as_array().map_or(0, |a| a.len());
    for i in 0..count {
        assert!(accessor(&g1, &b1, i) == accessor(&g2, &b2, i), "{name}: accessor {i} differs");
    }
    assert!(layout_free(g1) == layout_free(g2), "{name}: the JSON differs");
}

#[test]
fn same_as_the_mac_tools() {
    let rom = env_path("DUO_ROM", repo().join("build/Duotone.nds"));
    let reference = env_path("DUO_REF", repo().join("build"));
    if !rom.exists() || !reference.join("battle_data.tsv").exists() {
        eprintln!("skipped: no built ROM / Python outputs ({} , {})", rom.display(), reference.display());
        return;
    }
    let out = env_path("DUO_OUT", repo().join("build/ondevice-test"));
    std::fs::create_dir_all(&out).unwrap();
    let progress = Progress::default();
    let t = std::time::Instant::now();
    let summary = make_all(&rom, &out, &progress).expect("make_all");
    eprintln!("made in {:.1} s: {summary:?}", t.elapsed().as_secs_f32());
    assert_eq!(progress.percent(), 100);

    // battle_data.tsv
    let ours = std::fs::read_to_string(out.join("battle_data.tsv")).unwrap();
    let mac: String = std::fs::read_to_string(reference.join("battle_data.tsv"))
        .unwrap()
        .lines()
        .filter(|l| !l.starts_with("F\t") && !l.starts_with("P\t"))
        .map(|l| format!("{l}\n"))
        .collect();
    if ours != mac {
        let (a, b): (Vec<_>, Vec<_>) = (ours.lines().collect(), mac.lines().collect());
        let k = a.iter().zip(&b).position(|(x, y)| x != y).unwrap_or(a.len().min(b.len()));
        panic!(
            "battle_data.tsv differs at line {} (ours {} lines, Mac {}):\n ours {:?}\n  mac {:?}",
            k + 1,
            a.len(),
            b.len(),
            a.get(k),
            b.get(k)
        );
    }

    // icons
    for dir in ["icons", "item_icons", "type_icons"] {
        let n = same_pixels(dir, &out.join(dir), &reference.join(dir));
        eprintln!("{dir}: {n} pictures the same");
    }

    // Kyurem
    let (ours, mac) = (out.join("kyurem/gltf"), reference.join("kyurem/gltf"));
    if mac.exists() {
        assert_eq!(files(&ours), files(&mac), "kyurem/gltf: different files");
        for f in files(&mac) {
            if f.ends_with(".gltf") {
                same_gltf(&f, &ours, &mac);
            } else if f.ends_with(".png") || f.ends_with(".wav") {
                assert!(
                    std::fs::read(ours.join(&f)).unwrap() == std::fs::read(mac.join(&f)).unwrap(),
                    "kyurem/gltf/{f} differs"
                );
            }
        }
        eprintln!("kyurem/gltf: {} files the same", files(&mac).len());
    }
}
