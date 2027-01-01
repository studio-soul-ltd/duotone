//! Map Studio's flyover renderer as a small library: a town read straight from the ROM's bytes,
//! drawn with OpenGL along a camera path, with its people walking about. Map Studio uses it for
//! its 3D view and `mapstudio --flythrough`; the app will use it (through `engine/capi`) to draw
//! the opening scene (docs/OPENING_SCENE_PLAN.md).
//!
//! No window toolkit: whoever uses it makes the OpenGL context (OpenGL 3.3 core or newer, or
//! GLES 3 / WebGL2), makes it current and passes a `glow::Context` on it. The ROM is read in
//! place ([`ndsfs::Rom`] over borrowed bytes): nothing made from it is written anywhere.
//!
//! Reading order:
//!
//! - [`model`]: tiles and 3D models (meshes, materials, pictures), and the conversion from
//!   `mapmodel`'s.
//! - [`scene`]: zones of the ROM → blocks with their buildings, tiles, heights, people.
//! - [`scenery`]: far mountains in a ring and forest past the town's edges, drawn only in a
//!   flight; [`woods`]: the forest's trees scattered off the game's rows; [`water`]: the
//!   floor that keeps a pond showing the sky.
//! - [`ground`]: the ground's real slopes under people's feet.
//! - [`plan`]: the flythrough file: camera keys on a smooth curve, sky, fog, wind, extras.
//! - [`crowd`], [`people`]: how people move, and everyone at one moment as figures.
//! - [`billboard`]: people as pictures standing in the world (cards, facing, shadows).
//! - [`battlers`]: Pokémon's battle pictures read from the ROM in place (the island's);
//!   [`puppet`]: their battle animations, drawn frame by frame.
//! - [`sprites`]: the editor's 3D view's flat pictures turned to the camera.
//! - [`landmarks`]: the big models a place's own code stands in it (Drayden's stone dragon).
//! - [`meeting`]: the map round the player with the trainer they face, for the team preview.
//! - [`leaves`]: leaves blowing past the camera; [`gusts`]: the wind as pale wisps streaking past.
//! - [`dust`]: a cave's dust glinting in the air; [`drips`]: water dripping from its stalactites.
//! - [`battle_cards`]: Pokémon standing in a flight as their battle pictures (a boss's reveal).
//! - [`camera_fx`]: mist closing in over time and the camera's shakes.
//! - [`repaint`]: the map's pictures repainted for a flight (the trees' shadowed lower halves).
//! - [`sway`], [`grass`]: the map bending in the wind (trees), tall grass as blades.
//! - [`swarm`]: Unown streaming round a boss and its ruin; [`effects_file`]: the ROM's
//!   `duo/effects.bin` they come from (the game's own in-game effects file, read).
//! - [`flyover`]: a plan over a scene, played: each frame's sprites, camera and options.
//! - [`timeline`], [`cards`], [`opening`]: the opening's file (actors, title cards, music,
//!   the choice), its card words, and a timeline played over its town; [`ring`]: the ring on
//!   the floor round the character being chosen.
//! - [`checks`]: what a timeline file may not do (times, moves, cards, the choice, the ground).
//! - [`outlook`]: what lies behind a room's way out, as one picture (the place its door leads to).
//! - [`crossings`]: nobody in an opening walks through anybody.
//! - [`dressing`]: the dressing room (backstage at the Musical's theatre, from the game's parts).
//! - [`island`]: the Pocket Dimension's island (places, stations, Pokémon as battle pictures),
//!   its orbit camera and tap picking.
//! - [`vec3`]: 3D points and the sums on them.
//! - [`gl`]: the camera matrices, the renderer ([`gl::GlScene`]), the shared shaders, and
//!   drawing a frame off-screen ([`gl::Capture`]).
//!
//! ```no_run
//! # fn draw(gl: &glow::Context) -> Result<(), String> {
//! let bytes = std::fs::read("rom/base.nds").map_err(|e| e.to_string())?;
//! let rom = ndsfs::Rom::from_bytes(&bytes[..]).map_err(|e| e.to_string())?;
//! let scene = flyview::scene::Scene::read(&rom, &[427])?;
//! let mut gpu = flyview::gl::GlScene::default();
//! gpu.upload(gl, flyview::gl::Layer::Models, &scene.models(Default::default(), &[]));
//! // a whole flight: `flyview::flyover`'s example
//! # Ok(()) }
//! ```

// Rust note: `pub mod name;` declares a module whose code is in `src/name.rs` (or
// `src/name/mod.rs`); `pub` lets other crates use it as `flyview::name`.
pub mod battle_cards;
pub mod battle_place;
pub mod battlers;
pub mod billboard;
pub mod camera_fx;
pub mod cards;
pub mod checks;
pub mod clearings;
pub mod crossings;
pub mod crowd;
mod cut;
pub mod daytime;
pub mod door;
pub mod dressing;
pub mod drips;
pub mod dust;
pub mod effects;
pub mod effects_file;
pub mod flyover;
pub mod gl;
pub mod grass;
pub mod ground;
pub mod gusts;
pub mod hills;
pub mod island;
pub mod landmarks;
pub mod leaves;
pub mod meeting;
pub mod model;
pub mod opening;
pub mod outlook;
pub mod particles;
pub mod people;
pub mod plan;
pub mod puppet;
pub mod repaint;
pub mod ring;
pub mod roof;
pub mod scene;
pub mod scenery;
pub mod season;
mod seeded;
pub mod sprites;
pub mod swarm;
pub mod sway;
pub mod timeline;
pub mod town;
pub mod vec3;
pub mod water;
pub mod woods;

// glow, re-exported: callers make their `glow::Context` with the very version we draw with.
pub use glow;
