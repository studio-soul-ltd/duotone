//! The island's JSON (the contract with the app: a test, `tests/island.rs`, pins every key):
//! `duo_island_info`, `duo_island_state` and `duo_island_pick`, written by serde.

use std::ffi::c_char;
use std::ptr;

use flyview::island::place::Taken;
use flyview::island::{Island, Pick};
use serde::Serialize;

use crate::{set_error, to_c};

/// `duo_island_info`: what was built (for logs and tests).
#[derive(Serialize)]
pub struct IslandInfo {
    /// Places, Pokémon, stations and decorations shown.
    pub places: usize,
    /// See `places`.
    pub members: usize,
    /// See `places`.
    pub stations: usize,
    /// See `places`.
    pub decorations: usize,
    /// Pokémon drawn as the grey stand-in (no picture read).
    pub without_picture: usize,
    /// Triangles in the places' models.
    pub triangles: usize,
    /// `rom` (the game's models and pictures) or `stand_ins` (no ROM given).
    pub kit: &'static str,
    /// The kit's parts drawn as stand-ins (flyview::island::kit::Part::stand_in: our own
    /// shapes where the game has nothing that fits, listed in docs/POCKET_DIMENSION.md; all of
    /// them with no ROM).
    pub stand_in_parts: Vec<String>,
    /// What of the kit couldn't be read from the ROM (drawn as stand-ins instead; for the log).
    pub kit_problems: Vec<String>,
    /// Decorations the layout gives that couldn't be laid (left out, the island shown without
    /// them: review S6; for the log).
    pub set_aside: Vec<String>,
}

impl IslandInfo {
    pub(super) fn of(island: &Island, no_rom: bool) -> IslandInfo {
        IslandInfo {
            places: island.places.len(),
            members: island.residents.len(),
            stations: island.layout.stations.len(),
            decorations: island.places.iter().map(|p| p.decorations.len()).sum(),
            without_picture: island.without_picture(),
            triangles: island.triangles(),
            kit: if no_rom { "stand_ins" } else { "rom" },
            stand_in_parts: island.kit.stand_in_parts().into_iter().map(String::from).collect(),
            kit_problems: island.kit.problems.clone(),
            set_aside: island.places.iter().flat_map(|p| p.set_aside.iter().cloned()).collect(),
        }
    }
}

/// `duo_island_state`: the camera, and who and what is on screen.
#[derive(Serialize)]
pub struct IslandState {
    /// The time asked for (seconds: the idle motion's clock).
    pub t: f32,
    /// Where it's seen from.
    pub camera: IslandCamera,
    /// The Pokémon on screen.
    pub members: Vec<IslandMember>,
    /// The stations on screen.
    pub stations: Vec<IslandStation>,
    /// The places on screen.
    pub places: Vec<IslandPlace>,
    /// The machines on screen (built or found on the land).
    pub machines: Vec<IslandMachine>,
    /// The members drawn outlined (`duo_island_select`'s set, as given: ids the island doesn't
    /// hold too), smallest first.
    pub selected: Vec<u32>,
    /// The members drawn with the blue outline (`duo_island_swap`'s set, as `selected`).
    pub swap: Vec<u32>,
    /// The ground marker as drawn (`duo_island_marker`), else null.
    pub marker: Option<IslandGround>,
    /// Every member standing on an automatic spot (the store gave it none), on screen or not:
    /// where it stands, for the app to remember (piece 4b-4).
    pub auto: Vec<IslandSpot>,
    /// The poofs playing (as of the last `duo_island_draw`).
    pub poofs: Vec<IslandPoof>,
}

/// A member's spot, in [`IslandState`]'s `auto`.
#[derive(Serialize)]
pub struct IslandSpot {
    /// Its member id.
    pub id: u32,
    /// Its place's number.
    pub place: usize,
    /// Where it stands, as the store's `Spot` says it (1/16 tiles from the place's north-west
    /// corner: x, z).
    pub spot: [u16; 2],
}

/// A point of a place's ground, as the store's `Spot` says it.
#[derive(Serialize)]
pub struct IslandGround {
    /// The place's number.
    pub place: usize,
    /// The point (1/16 tiles from the place's north-west corner: x, z).
    pub at: [u16; 2],
}

/// A poof playing, in [`IslandState`].
#[derive(Serialize)]
pub struct IslandPoof {
    /// The member it is for.
    pub id: u32,
    /// Seconds since it started, at the state's `t`.
    pub age: f32,
}

/// The camera in [`IslandState`].
#[derive(Serialize)]
pub struct IslandCamera {
    /// The ground point in the middle of the screen (world units: x, z).
    pub target: [f32; 2],
    /// Half the screen's height in world units (smaller = nearer).
    pub zoom: f32,
    /// The nearest it may come.
    pub zoom_min: f32,
    /// The farthest it may go (the whole island on screen).
    pub zoom_max: f32,
}

/// A Pokémon on screen.
#[derive(Serialize)]
pub struct IslandMember {
    /// Its member id (the store's).
    pub id: u32,
    /// Its place's number.
    pub place: usize,
    /// Where it stands (as [`IslandSpot`]'s `spot`).
    pub spot: [u16; 2],
    /// Its box in pixels from the picture's top-left: left, top, width, height.
    pub rect: [f32; 4],
    /// Where its feet are on the land now (tiles), whatever it is doing.
    pub foot: [f32; 2],
}

/// A place on screen (the app's controller drops a party Pokémon on it).
#[derive(Serialize)]
pub struct IslandPlace {
    /// Its number.
    pub place: usize,
    /// The box round its grass top, as `IslandMember::rect` (clamped to the picture).
    pub rect: [f32; 4],
    /// The box round its house (a tap there opens the Crate Terminal: 4c-3b), else null.
    pub house: Option<[f32; 4]>,
}

/// A machine on screen (tests tap its middle: it picks the machine, whatever covers the land in
/// front of it).
#[derive(Serialize)]
pub struct IslandMachine {
    /// Its id (the store's).
    pub id: u16,
    /// The box round the box a tap picks it by, as `IslandMember::rect` (clamped to the picture).
    pub rect: [f32; 4],
}

/// A station on screen.
#[derive(Serialize)]
pub struct IslandStation {
    /// Its number (the island's order).
    pub station: usize,
    /// `farm`, `bench`, `machine`.
    pub kind: &'static str,
    /// The words on its sign.
    pub label: String,
    /// The box round it and its sign, as `IslandMember::rect`.
    pub rect: [f32; 4],
    /// Its sign as drawn (a fixed size on screen), as `rect`; null when left out (it would
    /// overlap a sign in front) or off the picture.
    pub sign: Option<[f32; 4]>,
}

/// `duo_island_pick`: what a tap hit.
#[derive(Serialize)]
pub struct IslandPick {
    /// The member whose picture is under the tap, else null.
    pub member: Option<u32>,
    /// The tile of ground under it, else null (off the places).
    pub tile: Option<IslandTile>,
    /// The point of ground under it, whatever stands there, else null (off the places).
    pub ground: Option<IslandGround>,
    /// The carried member (`duo_island_pick`'s `moving`) is itself the nearest picture under
    /// it: let go on itself, no move (piece 4b-4).
    pub own: bool,
    /// What covers the land under it (a tree, a rock …), else null (piece 4c-1).
    pub obstacle: Option<IslandObstacle>,
    /// The machine under it (its id), else null (piece 4c-2).
    pub machine: Option<u16>,
    /// The tile of the node seen from afar, not found yet, under it (an ore stone's pillar:
    /// the ore piece), else null.
    pub node: Option<[u16; 2]>,
    /// The land's tile under it, whatever stands there (a machine's corner when placing), else
    /// null (off the land).
    pub land_tile: Option<[u16; 2]>,
}

/// The obstacle in [`IslandPick`].
#[derive(Serialize)]
pub struct IslandObstacle {
    /// Its tile on the land (x across, z deep from the land's north-west corner).
    pub tile: [u16; 2],
    /// `tree`, `rock`, `boulder`, `stump`, `ore_rock` (duo_pocket::Obstacle::key).
    pub kind: &'static str,
}

/// The tile in [`IslandPick`].
#[derive(Serialize)]
pub struct IslandTile {
    /// Its place's number.
    pub place: usize,
    /// The tile from the place's north-west corner (as a decoration's `tile`).
    pub tile: [u16; 2],
    /// What stands there, else null.
    pub taken: Option<IslandTaken>,
}

/// What stands on a picked tile, told apart by `what`.
///
/// Rust note: `#[serde(tag = "what")]` writes the variant's name into a `"what"` field beside
/// its own fields (`{"what":"station","station":0,"kind":"farm"}`).
#[derive(Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum IslandTaken {
    /// A building that isn't a station (`house`, `well`).
    Building {
        /// The kit's part.
        part: String,
    },
    /// A station.
    Station {
        /// Its number.
        station: usize,
        /// `farm`, `bench`, `machine`.
        kind: &'static str,
    },
    /// A decoration.
    Decoration {
        /// Its index in its place's `decorations` in the layout.
        index: usize,
        /// Its kind.
        kind: String,
    },
}

impl IslandPick {
    pub(super) fn of(island: &Island, pick: Pick) -> IslandPick {
        let tile = pick.tile.map(|hit| {
            let place = &island.places[hit.place];
            // (what covers the land is said once, by `obstacle`: the thing under the tap, review S2)
            let taken = hit.taken.and_then(|t| match t {
                Taken::Fixed(i) => {
                    let f = &place.fixed[i];
                    Some(match (f.station, f.kind) {
                        (Some(station), Some(kind)) => IslandTaken::Station { station, kind: kind.name() },
                        _ => IslandTaken::Building { part: f.part.clone() },
                    })
                }
                Taken::Decoration(index) => {
                    Some(IslandTaken::Decoration { index, kind: place.decorations[index].kind.clone() })
                }
                Taken::Obstacle(_) | Taken::Machine(_) => None,
            });
            IslandTile { place: hit.place, tile: hit.tile, taken }
        });
        let ground = pick.ground.map(|g| IslandGround { place: g.place, at: g.at });
        let obstacle = pick.obstacle.map(|o| IslandObstacle { tile: o.tile, kind: o.kind.key() });
        IslandPick {
            member: pick.member,
            tile,
            ground,
            own: pick.own,
            obstacle,
            machine: pick.machine,
            node: pick.node,
            land_tile: pick.land_tile,
        }
    }
}

/// serde's text of `value`, as a C string (null and the error on a failure).
pub(super) fn json_to_c(value: &impl Serialize) -> *mut c_char {
    match serde_json::to_string(value) {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}
