//! apicula (github.com/scurest/apicula, 0BSD, commit 3d4e91e1), trimmed for Duotone: reads
//! Nitro models / textures / animations (NSBMD, NSBTX, NSBCA, NSBTA, NSBTP, NSBMA) and writes
//! glTF, in memory. Used by `duo-ondevice` to make the save screen's Black Kyurem on the
//! player's device from their own ROM (docs/ON_DEVICE_FILES.md).
//!
//! What changed from upstream (everything else is upstream's code as it was):
//! - no command line, viewer, COLLADA, GLB, `extract` or `info` (and so no glium / termcolor /
//!   time / wild dependencies);
//! - `Database::from_buffers` takes the files' bytes instead of paths;
//! - `convert::to_gltf_files` returns the files instead of writing a folder;
//! - the animation time buffer is laid out in rate order (a BTreeMap): upstream used a HashMap,
//!   so the same input gave differently ordered (equivalent) .bin / .gltf files run to run;
//! - the maths / examples in doc comments are fenced as ```text (rustdoc ran them as doc tests).

#![recursion_limit = "128"]
// Upstream's code, kept as it is: not held to our clippy / warning rules.
#![allow(clippy::all, dead_code, unused_imports, unused_variables, unused_mut, unused_macros, warnings)]

#[macro_use]
extern crate log;
#[macro_use]
extern crate json;

#[macro_use]
mod errors;
#[macro_use]
mod util;
mod connection;
pub mod convert;
mod db;
mod nds;
mod nitro;
mod primitives;
mod skeleton;

pub use convert::to_gltf_files;
