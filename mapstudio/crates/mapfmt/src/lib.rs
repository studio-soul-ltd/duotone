//! # mapfmt: Black 2's map data, read and written back byte for byte
//!
//! A place in Black 2 is a **zone** (a town, a route, one floor of a building). Four kinds of
//! file describe it, each in its own NARC archive of the ROM (read them with the `ndsfs` crate):
//!
//! | NARC | What | Here |
//! |---|---|---|
//! | `a/0/1/2` | zone headers: one file, 48 bytes per zone (which files the zone uses) | [`zone`] |
//! | `a/0/0/9` | map matrices: a grid of 32 x 32-tile map blocks | [`matrix`] |
//! | `a/0/0/8` | map files: one block's 3D model, its tiles (collision, grass, water) and buildings | [`map`] |
//! | `a/1/2/6` | zone events: furniture, characters (NPCs), doors (warps), trigger tiles | [`events`] |
//!
//! [`buildings`] reads the building packs (`a/2/2/5`, `a/2/2/6`) and the area table (`a/0/1/3`)
//! that say which 3D model each building of a map file is.
//!
//! [`terrain`] works out the ground's height on a tile (flat and sloped) the way the game does.
//!
//! Every format here keeps **every byte**: parsing then writing gives back exactly the bytes we
//! read, for every entry in the ROM (`tests/rom.rs` checks it, and `mapfmt-dump check` too).
//! Bytes whose meaning we don't know yet are kept as named `unknown_*` fields or raw byte lists,
//! never dropped. The facts and how they were found are in docs/MAP_STUDIO.md ("Formats").
//!
//! ```no_run
//! let rom = ndsfs::Rom::open(&ndsfs::default_rom_path().unwrap()).unwrap();
//! let zones = mapfmt::zone_headers(&rom.narc("a/0/1/2").unwrap().files[0]).unwrap();
//! let aspertia = &zones[427];
//! let matrix = mapfmt::Matrix::parse(&rom.narc("a/0/0/9").unwrap().files[aspertia.matrix() as usize]).unwrap();
//! println!("matrix {} is {} x {} blocks", aspertia.matrix(), matrix.width, matrix.height);
//! ```
//!
//! Rust note: `pub mod name;` declares a module whose code lives in `src/name.rs`; `pub use`
//! re-exports its items, so users can write `mapfmt::Matrix` instead of `mapfmt::matrix::Matrix`.

pub mod buildings;
pub mod events;
pub mod map;
pub mod matrix;
pub mod terrain;
pub mod terrain_writer;
pub mod zone;

mod bytes;

pub use buildings::{AreaData, BuildingPack, PackEntry};
pub use events::{Furniture, Npc, Trigger, Warp, ZoneEvents};
pub use map::{Building, MapFile, Tile, TileGrid};
pub use matrix::Matrix;
pub use terrain::{Plane, Shape, TerrainEntry, TerrainTables};
pub use zone::{zone_headers, zone_headers_to_bytes, ZoneHeader};

// Our errors are ndsfs's (bytes not laid out as expected = `Error::Format`), so one `?` works
// across both crates.
pub use ndsfs::{Error, Result};

/// The NARC paths of the four formats, as `ndsfs::Rom::narc` takes them.
pub mod paths {
    /// Zone headers (one file).
    pub const ZONE_HEADERS: &str = "a/0/1/2";
    /// Map matrices.
    pub const MATRICES: &str = "a/0/0/9";
    /// Map files.
    pub const MAPS: &str = "a/0/0/8";
    /// Zone events.
    pub const EVENTS: &str = "a/1/2/6";
    /// Map texture sets (NSBTX, "BTX0"), chosen by zone header field 1.
    pub const MAP_TEXTURES: &str = "a/0/1/4";
}
