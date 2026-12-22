//! Lists our own island models (`art/pocket/machines/*.bbmodel`, `.gltf`, `.glb`: Blockbench
//! projects and glTF, docs/POCKET_DIMENSION.md "Built: the machines' own models") so they are
//! built into the library (`crate::island::models`): the app has no repository on the phone.
//! A file whose name ends in `_template` (the artist's starting point) is left out.
//!
//! Rust note: a build script runs before the crate compiles; what it writes to `OUT_DIR` the
//! crate pulls in with `include!`. `rerun-if-changed` on the folder makes Cargo run it again when
//! a file is added or removed, and on each file when one changes.

use std::fmt::Write as _;
use std::path::Path;

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../art/pocket/machines");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    if let Ok(list) = std::fs::read_dir(&dir) {
        for entry in list.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            if matches!(ext, "bbmodel" | "gltf" | "glb") && !stem.ends_with("_template") {
                println!("cargo:rerun-if-changed={}", path.display());
                files.push((name, path));
            }
        }
    }
    files.sort();
    let mut out = String::from("/// Our island models built in: (file name, bytes), by name.\n");
    out.push_str("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (name, path) in &files {
        let full = path.canonicalize().unwrap_or_else(|_| path.clone());
        writeln!(out, "    ({name:?}, include_bytes!({:?})),", full.display().to_string())
            .expect("writing to a String");
    }
    out.push_str("];\n");
    let target = Path::new(&std::env::var("OUT_DIR").expect("Cargo sets OUT_DIR")).join("machine_models.rs");
    std::fs::write(target, out).expect("writing the model list");
}
