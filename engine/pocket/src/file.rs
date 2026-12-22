//! The store's own file (docs/POCKET_DIMENSION.md Q25, section 6.0 "The store's own file").
//!
//! One file per save slot beside the `.sav`. Saves will keep it for ever, so once players have
//! one, version 1 never changes. **Until the 7.2 update ships, version 1 is a draft**: its
//! layout, and the fixture `tests/fixtures/pocket_v1.bin`, may still be remade. The release
//! commit freezes both. This module is the file's *content* (bytes in, bytes out); keeping it on
//! disk (the write-then-rename, the backup, which file matches the save) is engine/pocket-keep's.
//!
//! **Room to grow without a new version:** after the header, the file is a list of *sections*,
//! each `u16 tag, u32 length, body`, in rising tag order, each tag at most once. A later field
//! that an older Duotone may ignore goes in a new section; one it must understand needs a new
//! version. The rule for a tag this code doesn't know:
//! - **0x0000–0x7FFF, required:** the file is refused ([`FileError::UnknownSection`]): it needs a
//!   newer Duotone.
//! - **0x8000–0xFFFF, optional:** the section is kept as it is and written back unchanged, so an
//!   older Duotone never loses a newer one's data.
//!
//! **A new version** (only when a version-1 section's own layout must change; adding a section
//! never needs one):
//! 1. [`VERSION`] becomes 2, and the writer writes only version 2.
//! 2. The reader keeps reading version 1: `decode` matches on the version and reads a version-1
//!    file into the same [`Pocket`] (the changed section through its old reader, the rest as
//!    now), so an old file loads and is written back as version 2 at the next save.
//! 3. `tests/fixtures/pocket_v1.bin` stays and must still load (into the same facts its test
//!    checks); a `pocket_v2.bin` fixture joins it and must write back byte for byte.
//! 4. The keeper needs nothing: it hashes whatever bytes the file has, so a version-1 file
//!    still matches its save's record until the next save rewrites both.
//!
//! An older Duotone refuses a version-2 file ([`FileError::NewerVersion`]); the keeper then
//! leaves the files alone and refuses to write over them (engine/pocket-keep).
//!
//! Version 1's sections (all numbers little-endian):
//!
//! ```text
//! "DUOPOCKT"  u16 version = 1   u32 length of all the sections (a cut file never reads as
//!                                  one with fewer sections)
//! 0x0001 header   u32 generation   u64 dice   u32 trainer (the game's trainer + secret ID,
//!                                                          0 = never written)
//! 0x0002 places   u16 places  { u8 kind, u16 capacity }
//! 0x0003 members  u32 next member id
//!                 u16 members { u32 id, u8 place, u8 happiness, u8 unseen-from level (0 = none),
//!                               u8 banked EXP under one record unit,
//!                               136 bytes: the game's boxed record }
//! 0x0004 decorations u16 { u8 place, u16 tile x, u16 tile z, u8 turn (0–3),
//!                          u8 kind length (1–32), the kind's name (UTF-8) }
//! the island: either all three of 0x0010, 0x0011, 0x0013 or none (not open yet)
//! 0x0010 clock    u64 island now, i64 device time last seen, u64 settled up to
//! 0x0011 stations u8 stations { u8 kind (0 farm, 1 mine: retired, 2 bench, 3 machine),
//!                               u8 seats { u32 worker (0 = none), u32 progress },
//!                               farm:    u16 crop (0xFFFF = none), bin
//!                               mine:    bin (the ore piece, F12: never written now; an old
//!                                        file's mine is read and dropped, its cart's materials
//!                                        added to the Materials, its worker freed)
//!                               bench:   u16 orders { u16 recipe, u16 left,
//!                                                     u8 paid { u16 material, u16 count } },
//!                                        goods (the tray)
//!                               machine: u8 stat (game EV order) }
//! 0x0012 materials u16 { u16 material, u16 count (1–999) } the player's Materials (4c-3b,
//!                 1c: the pouch until then, the same layout; the player's, not the island's, so
//!                 it may stand without one). Written only when not empty (a file from before
//!                 4c-3b has it with every island)
//! 0x0013 built    u16 { u16 upgrade }
//! the land (piece 4c-1), with the island, each written only when it holds something (absent =
//! nothing cleared, nothing being cleared: a file from before 4c-1 is such an island):
//! 0x0014 cleared  u32 runs { u16 x, u16 z, u16 length } the cleared tiles by their x and z
//!                 (crate::land::Cleared: a land made bigger or smaller moves none), in rows:
//!                 rising (z, x), apart, each at least 1 long and inside LAND_MAX
//! 0x0015 clearing u8 jobs { u16 tile x, u16 tile z, u32 worker (0 = stopped), u32 progress }
//!                 (crate::island::ClearJob: at most CLEARING_MAX, each tile once, a worker once;
//!                 progress in work units, two a one-star second since the fit piece, F1)
//! the factory (piece 4c-2), with the island, each written once it has held something:
//! 0x0016 machines u16 next id, u8 machines { u16 id, u16 kind, u16 tile x, u16 tile z, u8 turn,
//!                 u32 progress, u8 started, u32 worker (0 = none), box (input), box (output) }
//! 0x0017 routes   u16 next id, u8 routes { u16 id, end (from), end (to), u16 material,
//!                 u32 carrier (0 = stopped), u16 hand, u8 leg (0 at the start, 1 going,
//!                 2 returning), u32 progress }
//! 0x0018 machines' more (the ore piece), with the island, written only when a machine has one:
//!                 u8 machines { u16 machine id, u8 node size (1 small, 2 medium, 3 large),
//!                 u16 building (its kind; 0xFFFF none), u8 upgrade steps built } for each machine
//!                 that isn't small, bare and unupgraded (crate::factory::Machine::node_size,
//!                 building, step: a found node's size kept for good, F8; the Mine over a stone,
//!                 F10). Each id once and a machine of 0x0016; absent = all small and bare (a file
//!                 from before the ore piece). Required: an older Duotone can't run a Mine
//! 0x0019 forest   (F19), with the island, written once the island has run: what stood on every
//!                 tile when it first ran (crate::land::Forest), which its land is built from for
//!                 good. u16 width, u16 depth (each 1..=LAND_MAX), u64 seed (what a cleared tile
//!                 gives is rolled from it), then width × depth tiles row by row, two to a byte,
//!                 the first in the low nibble (an Obstacle's number, at most 13: the list stops
//!                 at 14 kinds; 0xF no obstacle; 0xE a tile not rolled, one a grown land never
//!                 had, off the land until a plan that has it rolls it; an odd count's last high
//!                 nibble 0xF), then u16 nodes { u16 x, u16 z, u16 kind, u8 size (1 small, 2
//!                 medium, 3 large) } in rising (z, x), each on a rolled tile of the forest, at
//!                 most NODES_MAX. About 4.6 KB for the built-in 104 × 80 land. A plan with tiles
//!                 it hasn't rolled grows it once, at the next run (crate::Island::keep_forest).
//!                 Absent = a file from before F19, or an island not run yet: its land is the
//!                 plan's as it is now, written down at its first run. Required: an older Duotone
//!                 would show the plan's forest instead
//! 4c-3b's things (crate::file::items), with the island, each written only when it holds
//! something (absent = a file from before 4c-3b, or nothing of it); required: an older Duotone
//! would lose what the Crates hold
//! 0x001A crates   u16 holders { u16 holder (0 the house, else a crate's machine id: a machine
//!                 of 0x0016), u16 things { u16 thing, u16 count (≥ 1) } } what the Crates hold,
//!                 holder by holder (crate::crates::Crates; the house may hold past its room:
//!                 things given back)
//! 0x001B picks    u8 picks { u16 plant (once), u32 picker (once), u16 thing (never a group),
//!                 u16 holder carried to, u8 leg (as a route's), u32 progress (island seconds
//!                 along the leg) } (crate::picking::Pick). A pick whose plant isn't a machine of
//!                 0x0016, whose picker isn't stored or whose holder isn't there is dropped as it
//!                 is read (its fruit back on its plant), never refusing the file
//! 0x001C things more  u8 routes { u16 route id, u16 thing } what a route carrying a group holds
//!                 (its hand > 0; a one-thing route's is its own thing), then u8 machines
//!                 { u16 machine id, box } what each batch under way took (crate::factory::
//!                 Machine::took: given back if it is picked up; a file from before 4c-3b has
//!                 none: its single inputs are given back)
//! thing = u16: a material's number (under 0x4000; all a file from before 4c-3b has), an item
//! 0x8000 | id (crate::catalog::Thing::pack); a route's u16 "material" is a want: a thing, or a
//! group 0x4000 | id (Want::pack)
//! box = u8 count { u16 thing, u16 count }; end = u8 (0 the house, 1 a machine, 2 a crate: the
//! Crates at it, 4c-3b), u16 machine id
//! (crate::factory: ids under their next id and each once; machines at most MACHINES_MAX +
//! NODES_MAX in all, routes at most ROUTES_MAX: the reader has no catalog to tell built machines
//! from nodes, so each cap is the rules' own, at placing and in Island::room_for_node; a Pokémon has one
//! job: a worker or carrier is stored and has no seat, tile or other job; a route's machines are
//! there)
//! optional (an older Duotone keeps them unchanged):
//! 0x8001 view     u8 the PC page's order (crate::order::PcOrder; a number this version doesn't
//!                 know shows as Arrival), then anything a later version adds: the body is kept
//!                 byte for byte and written back (only its first byte changes, when the player
//!                 picks an order). Absent until the player first picks one, so a store whose
//!                 player never sorted is byte for byte what it was before the section existed
//! 0x8002 spots    u16 { u32 member, u8 place, u16 x, u16 z } where stored Pokémon stand on
//!                 the island (crate::store::Spot, piece 4b-4: 1/16 tiles from the place's
//!                 north-west corner). Absent while nobody has one. Optional, so an older
//!                 Duotone keeps it unchanged while it moves Pokémon about: a spot whose member is
//!                 gone or lives in another place than the one written is dropped when read, and
//!                 a member's second entry too (the section is cosmetic: it never refuses the
//!                 file). Its body is read whole at this length: the layout is frozen, and
//!                 anything more goes in a new section of its own
//! 0x8003 tips     u8 how many times the "isn't a good fit" heads-up has shown (crate::store::
//!                 Store::fit_tips, D1: 3 = never again; a bigger number reads as 3). Absent
//!                 while 0. Frozen at this length, as spots
//! 0x8004 pay      u16 { u32 member, u32 seconds } each stored Pokémon's work not paid yet
//!                 (crate::store::Member::worked, F2: a job's pay every 3 minutes worked, paid as
//!                 its jobs finish). Absent while nobody has any. Optional: an older Duotone that
//!                 keeps it unchanged while its island runs pays by its own rule, so an entry may
//!                 be stale by under one job's pay; an entry whose member is gone and a member's
//!                 second one are dropped when read, one past a day (gains::WORKED_MAX) reads as
//!                 a day (it never refuses the file). Frozen at this length, as spots
//! 0x8005 since    u64 from (the island time the counts start at), u8 flags (bit 0: a load
//!                 waited at the Crates for room), u16 lines { u8 kind (0 tiles cleared: what =
//!                 the obstacle; 1 picked: what = the fruit, a thing; 2 batches: what = the
//!                 machine kind), u16 what, u32 count (≥ 1) } what happened since the player last
//!                 looked at the island (crate::since, 4c-3b branch 3: the "While you were away"
//!                 card). With the island; absent while the counts are an island's first (from 0,
//!                 nothing counted). Optional, as it is news, not goods (an older Duotone keeping
//!                 it unchanged only misses counting its own time). Never refuses the file: a
//!                 body that doesn't read whole is dropped, and so is a line of an unknown kind,
//!                 with a count of 0 or read twice; without the island it is dropped. Frozen at
//!                 this length, as spots
//! 0x8006 sped_up  u8 kind (0 a station, 1 a placed machine), u16 its number (a station's index,
//!                 a machine's id) what the speeding-up keeper looks after (crate::island::
//!                 KeeperSpot, 7.2 row 9: Celebi). With the island; absent while it looks after
//!                 nothing. Optional (an older Duotone keeping it unchanged only runs that one
//!                 thing at its own speed). Never refuses the file: a body that doesn't read whole,
//!                 an unknown kind, a station or machine the island doesn't have is dropped.
//!                 Frozen at this length, as spots
//! bin   = u8 size, goods
//! goods = u16 count { u8 kind (0 item, 1 material), u16 id, u16 count }
//! ```

use std::collections::{BTreeMap, BTreeSet};

use crate::Pocket;
use crate::catalog::{Goods, MaterialId, Thing};
use crate::crates::{MATERIALS_MAX, Materials};
use crate::decor::{self, Decoration};
use crate::gains::{HAPPINESS_MAX, WORKED_MAX};
use crate::island::{Bin, Island, Work};
use crate::mon::MON_BYTES;
use crate::rng::Rng;
use crate::store::{FIT_TIPS_MAX, Member, MemberId, Place, STORE_MAX, Spot, Store};
use crate::types::PlaceKind;

// Rust note: `mod land;` inside file.rs is the file `file/land.rs`; a child module may use its
// parent's private items (the Writer, the Reader), so they needn't be public.
mod island;
mod items;
mod land;
mod since;
mod sped_up;
use items::{crates, picks, things_more};
use land::{cleared, clearing, forest, machines, machines_more, routes};
pub use land::{forest_hex, read_forest_hex};

/// The file's first bytes.
pub const MAGIC: &[u8; 8] = b"DUOPOCKT";
/// The version this code writes (a draft until the 7.2 update ships: see above).
pub const VERSION: u16 = 1;

/// Version 1's sections.
pub const TAG_HEADER: u16 = 0x0001;
pub const TAG_PLACES: u16 = 0x0002;
pub const TAG_MEMBERS: u16 = 0x0003;
pub const TAG_DECORATIONS: u16 = 0x0004;
pub const TAG_CLOCK: u16 = 0x0010;
pub const TAG_STATIONS: u16 = 0x0011;
/// The player's Materials (the pouch until 4c-3b): written only when not empty.
pub const TAG_MATERIALS: u16 = 0x0012;
pub const TAG_BUILT: u16 = 0x0013;
/// The land (piece 4c-1): with the island, written only when not empty.
pub const TAG_CLEARED: u16 = 0x0014;
pub const TAG_CLEARING: u16 = 0x0015;
/// The factory (piece 4c-2): with the island, written once it has held something.
pub const TAG_MACHINES: u16 = 0x0016;
pub const TAG_ROUTES: u16 = 0x0017;
/// The machines' sizes, buildings and upgrades (the ore piece): with the island, written only
/// when a machine has one.
pub const TAG_MACHINES_MORE: u16 = 0x0018;
/// What stands on every tile of the island's land (F19): with the island, written once it has
/// run.
pub const TAG_FOREST: u16 = 0x0019;
/// 4c-3b's things (crate::file::items): with the island, each written only when not empty.
pub const TAG_CRATES: u16 = 0x001A;
pub const TAG_PICKS: u16 = 0x001B;
pub const TAG_THINGS_MORE: u16 = 0x001C;
/// Tags from here up are optional: kept and written back when not known.
pub const FIRST_OPTIONAL_TAG: u16 = 0x8000;
/// Optional: the PC page's order (crate::order).
pub const TAG_VIEW: u16 = 0x8001;
/// Optional: where stored Pokémon stand on the island (crate::store::Spot).
pub const TAG_SPOTS: u16 = 0x8002;
/// Optional: the heads-ups' counts (the fit piece's D1).
pub const TAG_TIPS: u16 = 0x8003;
/// Optional: each worker's work not paid yet (F2).
pub const TAG_PAY: u16 = 0x8004;
/// What happened since the player last looked (4c-3b branch 3: crate::since).
pub const TAG_SINCE: u16 = 0x8005;
/// What the speeding-up keeper looks after (7.2 row 9: crate::island::KeeperSpot).
pub const TAG_SPED_UP: u16 = 0x8006;

/// Island and device times past this (seconds, about 8.9 million years) can't be real: a file
/// that has one is damaged (and the clock's sums can't overflow).
pub const TIME_LIMIT: u64 = 1 << 48;

/// Why a file didn't load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// Not a store file.
    BadMagic,
    /// Written by a newer Duotone.
    NewerVersion(u16),
    /// A required section this version doesn't know: written by a newer Duotone.
    UnknownSection(u16),
    /// It ends too soon.
    Truncated,
    /// It reads, but what it says can't be (a worker who isn't stored …).
    Invalid(&'static str),
    /// Bytes left over after the end.
    TrailingBytes,
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::BadMagic => write!(f, "not a Pocket Dimension file"),
            FileError::NewerVersion(v) => write!(f, "written by a newer Duotone (version {v})"),
            FileError::UnknownSection(t) => write!(f, "written by a newer Duotone (section {t:#06x})"),
            FileError::Truncated => write!(f, "the file ends too soon"),
            FileError::Invalid(what) => write!(f, "the file is damaged: {what}"),
            FileError::TrailingBytes => write!(f, "the file has bytes past its end"),
        }
    }
}

// Rust note: implementing `std::error::Error` lets this error travel with others (`?` into
// anyhow in the app's code).
impl std::error::Error for FileError {}

const STATION_FARM: u8 = 0;
const STATION_MINE: u8 = 1;
const STATION_BENCH: u8 = 2;
const STATION_MACHINE: u8 = 3;
const NO_CROP: u16 = 0xFFFF;

// ---- writing ----

/// The file's bytes for `pocket`.
pub fn encode(pocket: &Pocket) -> Vec<u8> {
    let mut sections: Vec<(u16, Vec<u8>)> = vec![
        (TAG_HEADER, header(pocket)),
        (TAG_PLACES, places(&pocket.store)),
        (TAG_MEMBERS, members(&pocket.store)),
        (TAG_DECORATIONS, decorations(&pocket.decorations)),
    ];
    if let Some(island) = &pocket.island {
        sections.push((TAG_CLOCK, clock(island)));
        sections.push((TAG_STATIONS, stations(island)));
        sections.push((TAG_BUILT, built(island)));
        if !island.cleared.is_empty() {
            sections.push((TAG_CLEARED, cleared(island)));
        }
        if !island.clearing.is_empty() {
            sections.push((TAG_CLEARING, clearing(island)));
        }
        if !island.machines.is_empty() || island.next_machine != 1 {
            sections.push((TAG_MACHINES, machines(island)));
        }
        if !island.routes.is_empty() || island.next_route != 1 {
            sections.push((TAG_ROUTES, routes(island)));
        }
        if let Some(body) = machines_more(island) {
            sections.push((TAG_MACHINES_MORE, body));
        }
        if let Some(kept) = &island.forest {
            sections.push((TAG_FOREST, forest(kept)));
        }
        let more = [
            (TAG_CRATES, crates(island)),
            (TAG_PICKS, picks(island)),
            (TAG_THINGS_MORE, things_more(island)),
        ];
        sections.extend(more.into_iter().filter_map(|(tag, body)| Some((tag, body?))));
        if let Some(body) = since::since(&island.since) {
            sections.push((TAG_SINCE, body));
        }
        if let Some(body) = sped_up::sped_up(island) {
            sections.push((TAG_SPED_UP, body));
        }
    }
    if !pocket.materials.is_empty() {
        sections.push((TAG_MATERIALS, materials(&pocket.materials)));
    }
    if let Some(view) = &pocket.view {
        sections.push((TAG_VIEW, view.clone()));
    }
    if pocket.store.members.iter().any(|m| m.spot.is_some()) {
        sections.push((TAG_SPOTS, spots(&pocket.store)));
    }
    if pocket.store.fit_tips != 0 {
        sections.push((TAG_TIPS, vec![pocket.store.fit_tips]));
    }
    if pocket.store.members.iter().any(|m| m.worked > 0) {
        sections.push((TAG_PAY, pay(&pocket.store)));
    }
    // the kept optional sections (a newer Duotone's) may have tags on either side of ours
    sections.extend(pocket.kept.iter().cloned());
    sections.sort_by_key(|(tag, _)| *tag);
    let mut all = Vec::new();
    for (tag, body) in sections {
        all.extend_from_slice(&tag.to_le_bytes());
        all.extend_from_slice(&(body.len() as u32).to_le_bytes());
        all.extend_from_slice(&body);
    }
    let mut out = Vec::with_capacity(all.len() + 14);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(all.len() as u32).to_le_bytes());
    out.extend_from_slice(&all);
    out
}

fn header(pocket: &Pocket) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(pocket.generation);
    w.u64(pocket.rng.0);
    w.u32(pocket.trainer);
    w.0
}

fn places(store: &Store) -> Vec<u8> {
    let mut w = Writer::default();
    w.len16(store.places.len());
    for p in &store.places {
        w.u8(p.kind as u8);
        w.u16(p.capacity);
    }
    w.0
}

fn members(store: &Store) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(store.next_id);
    w.len16(store.members.len());
    for m in &store.members {
        w.u32(m.id.0);
        w.u8(m.place);
        w.u8(m.happiness);
        w.u8(m.unseen_from.unwrap_or(0));
        w.u8(m.bank_rest);
        w.0.extend_from_slice(&m.mon);
    }
    w.0
}

fn spots(store: &Store) -> Vec<u8> {
    let placed: Vec<(&Member, Spot)> = store.members.iter().filter_map(|m| Some((m, m.spot?))).collect();
    let mut w = Writer::default();
    w.len16(placed.len());
    for (m, spot) in placed {
        w.u32(m.id.0);
        w.u8(m.place);
        w.u16(spot.x);
        w.u16(spot.z);
    }
    w.0
}

fn pay(store: &Store) -> Vec<u8> {
    let working: Vec<&Member> = store.members.iter().filter(|m| m.worked > 0).collect();
    let mut w = Writer::default();
    w.len16(working.len());
    for m in working {
        w.u32(m.id.0);
        w.u32(m.worked);
    }
    w.0
}

fn decorations(all: &[Decoration]) -> Vec<u8> {
    let mut w = Writer::default();
    w.len16(all.len());
    for d in all {
        w.u8(d.place);
        w.u16(d.tile[0]);
        w.u16(d.tile[1]);
        w.u8(d.turn);
        w.u8(d.kind.len() as u8);
        w.0.extend_from_slice(d.kind.as_bytes());
    }
    w.0
}

fn clock(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.u64(island.clock.now());
    w.i64(island.clock.seen_wall());
    w.u64(island.settled_at);
    w.0
}

fn stations(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(island.stations.len() as u8);
    for st in &island.stations {
        w.u8(match st.work {
            Work::Farm { .. } => STATION_FARM,
            Work::Bench { .. } => STATION_BENCH,
            Work::Machine { .. } => STATION_MACHINE,
        });
        w.u8(st.seats.len() as u8);
        for seat in &st.seats {
            w.u32(seat.worker.map_or(0, |id| id.0));
            w.u32(seat.progress);
        }
        match &st.work {
            Work::Farm { crop, bin } => {
                w.u16(crop.unwrap_or(NO_CROP));
                w.bin(bin);
            }
            Work::Bench { orders, tray } => {
                w.len16(orders.len());
                for o in orders {
                    w.u16(o.recipe);
                    w.u16(o.left);
                    w.u8(o.paid.len() as u8);
                    w.pairs(&o.paid);
                }
                w.goods(tray);
            }
            Work::Machine { stat } => w.u8(*stat as u8),
        }
    }
    w.0
}

fn materials(materials: &Materials) -> Vec<u8> {
    let mut w = Writer::default();
    let pairs: Vec<(MaterialId, u16)> = materials.all().iter().map(|(&m, &n)| (m, n)).collect();
    w.len16(pairs.len());
    w.pairs(&pairs);
    w.0
}

fn built(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.len16(island.built.len());
    for &u in &island.built {
        w.u16(u);
    }
    w.0
}

// ---- reading ----

/// Read a file's bytes.
pub fn decode(bytes: &[u8]) -> Result<Pocket, FileError> {
    let mut r = Reader { bytes, at: 0 };
    if r.take(MAGIC.len()).map_err(|_| FileError::BadMagic)? != MAGIC {
        return Err(FileError::BadMagic);
    }
    match r.u16()? {
        1 => {}
        0 => return Err(FileError::Invalid("version 0")),
        v => return Err(FileError::NewerVersion(v)),
    }
    let length = r.u32()? as usize;
    let end = r.at.checked_add(length).ok_or(FileError::Truncated)?;
    if end > bytes.len() {
        return Err(FileError::Truncated);
    }
    if end < bytes.len() {
        return Err(FileError::TrailingBytes);
    }
    // every section's body by tag, checked for order; unknown optional ones kept
    let mut known: BTreeMap<u16, &[u8]> = BTreeMap::new();
    let mut kept = Vec::new();
    let mut last: Option<u16> = None;
    while r.at < bytes.len() {
        let tag = r.u16()?;
        let len = r.u32()? as usize;
        let body = r.take(len)?;
        if last.is_some_and(|l| tag <= l) {
            return Err(FileError::Invalid("sections out of order"));
        }
        last = Some(tag);
        match tag {
            TAG_HEADER | TAG_PLACES | TAG_MEMBERS | TAG_DECORATIONS | TAG_CLOCK | TAG_STATIONS
            | TAG_MATERIALS | TAG_BUILT | TAG_CLEARED | TAG_CLEARING | TAG_MACHINES | TAG_ROUTES
            | TAG_MACHINES_MORE | TAG_FOREST | TAG_CRATES | TAG_PICKS | TAG_THINGS_MORE | TAG_VIEW
            | TAG_SPOTS | TAG_TIPS | TAG_PAY | TAG_SINCE | TAG_SPED_UP => {
                known.insert(tag, body);
            }
            t if t >= FIRST_OPTIONAL_TAG => kept.push((t, body.to_vec())),
            t => return Err(FileError::UnknownSection(t)),
        }
    }
    let section = |tag: u16| known.get(&tag).copied();
    let need = |tag: u16, what: &'static str| section(tag).ok_or(FileError::Invalid(what));
    let (generation, rng, trainer) =
        read_whole(need(TAG_HEADER, "no header")?, |r| Ok((r.u32()?, Rng(r.u64()?), r.u32()?)))?;
    let places = read_whole(need(TAG_PLACES, "no places")?, read_places)?;
    let mut store = read_whole(need(TAG_MEMBERS, "no members")?, |r| read_members(r, places))?;
    if let Some(body) = section(TAG_SPOTS) {
        read_whole(body, |r| read_spots(r, &mut store))?;
    }
    if let Some(body) = section(TAG_TIPS) {
        store.fit_tips = read_whole(body, Reader::u8)?.min(FIT_TIPS_MAX);
    }
    if let Some(body) = section(TAG_PAY) {
        read_whole(body, |r| read_pay(r, &mut store))?;
    }
    let decorations =
        read_whole(need(TAG_DECORATIONS, "no decorations")?, |r| read_decorations(r, store.places.len()))?;
    let mut materials = match section(TAG_MATERIALS) {
        Some(body) => read_whole(body, read_materials)?,
        None => Materials::default(),
    };
    let island = island::read(&section, &store, &mut materials)?;
    // (kept whole, whatever its length: crate::Pocket::pc_order reads its first byte)
    let view = section(TAG_VIEW).map(<[u8]>::to_vec);
    Ok(Pocket::from_parts(Parts {
        store,
        island,
        materials,
        decorations,
        rng,
        generation,
        trainer,
        kept,
        view,
    }))
}

/// What a file holds, read and checked, for [`Pocket::from_parts`].
pub(crate) struct Parts {
    pub store: Store,
    pub island: Option<Island>,
    pub materials: Materials,
    pub decorations: Vec<Decoration>,
    pub rng: Rng,
    pub generation: u32,
    pub trainer: u32,
    pub kept: Vec<(u16, Vec<u8>)>,
    pub view: Option<Vec<u8>>,
}

/// Read one section's body with `read`, which must use all of it.
///
/// Rust note: `impl FnOnce(…) -> …` takes any function or closure with that shape, so each
/// section passes its own small reader.
fn read_whole<'a, T>(
    body: &'a [u8],
    read: impl FnOnce(&mut Reader<'a>) -> Result<T, FileError>,
) -> Result<T, FileError> {
    let mut r = Reader { bytes: body, at: 0 };
    let value = read(&mut r)?;
    if r.at != body.len() {
        return Err(FileError::Invalid("a section longer than what it holds"));
    }
    Ok(value)
}

fn read_places(r: &mut Reader) -> Result<Vec<Place>, FileError> {
    let mut places = Vec::new();
    for _ in 0..r.u16()? {
        let kind = PlaceKind::from_id(r.u8()?).ok_or(FileError::Invalid("place kind"))?;
        places.push(Place { kind, capacity: r.u16()? });
    }
    if places.is_empty() || places.len() > usize::from(u8::MAX) + 1 {
        return Err(FileError::Invalid("places"));
    }
    Ok(places)
}

fn read_members(r: &mut Reader, places: Vec<Place>) -> Result<Store, FileError> {
    let next_id = r.u32()?;
    if next_id == 0 || next_id == u32::MAX {
        return Err(FileError::Invalid("next member id"));
    }
    let count = r.u16()?;
    if usize::from(count) > STORE_MAX {
        return Err(FileError::Invalid("more than 720 Pokémon"));
    }
    let mut members: Vec<Member> = Vec::new();
    for _ in 0..count {
        let id = MemberId(r.u32()?);
        let place = r.u8()?;
        let happiness = r.u8()?;
        let unseen = r.u8()?;
        let bank_rest = r.u8()?;
        let mon = r.array::<MON_BYTES>()?;
        if id.0 == 0 || id.0 >= next_id || members.iter().any(|m| m.id == id) {
            return Err(FileError::Invalid("member id"));
        }
        if usize::from(place) >= places.len() {
            return Err(FileError::Invalid("member's place"));
        }
        if happiness > HAPPINESS_MAX {
            return Err(FileError::Invalid("happiness"));
        }
        if unseen > 100 {
            return Err(FileError::Invalid("unseen level"));
        }
        let unseen_from = (unseen != 0).then_some(unseen);
        members.push(Member { id, place, mon, happiness, unseen_from, bank_rest, spot: None, worked: 0 });
    }
    Ok(Store { places, members, next_id, fit_tips: 0 })
}

/// The spots, onto their members: one whose member is gone or lives in another place by now (an
/// older Duotone moved it) is dropped, and that member gets a new spot from the island; a
/// member's second entry is dropped (its first stands).
fn read_spots(r: &mut Reader, store: &mut Store) -> Result<(), FileError> {
    let mut seen = BTreeSet::new();
    for _ in 0..r.u16()? {
        let (id, place) = (MemberId(r.u32()?), r.u8()?);
        let spot = Spot { x: r.u16()?, z: r.u16()? };
        if !seen.insert(id) {
            continue;
        }
        if let Some(m) = store.members.iter_mut().find(|m| m.id == id && m.place == place) {
            m.spot = Some(spot);
        }
    }
    Ok(())
}

/// Each worker's unpaid work, onto its member: one whose member is gone and a member's second
/// entry are dropped, one past [`WORKED_MAX`] reads as it (the section never refuses the file).
fn read_pay(r: &mut Reader, store: &mut Store) -> Result<(), FileError> {
    let mut seen = BTreeSet::new();
    for _ in 0..r.u16()? {
        let (id, worked) = (MemberId(r.u32()?), r.u32()?);
        if !seen.insert(id) {
            continue;
        }
        if let Some(m) = store.members.iter_mut().find(|m| m.id == id) {
            m.worked = worked.min(WORKED_MAX);
        }
    }
    Ok(())
}

fn read_decorations(r: &mut Reader, places: usize) -> Result<Vec<Decoration>, FileError> {
    // the same rules as placing one (crate::decor), kept with sets: a file may hold thousands
    let mut all: Vec<Decoration> = Vec::new();
    let mut tiles = BTreeSet::new();
    let mut per_place: BTreeMap<u8, usize> = BTreeMap::new();
    for _ in 0..r.u16()? {
        let place = r.u8()?;
        let tile = [r.u16()?, r.u16()?];
        let turn = r.u8()?;
        let len = r.u8()?;
        let kind = std::str::from_utf8(r.take(usize::from(len))?)
            .map_err(|_| FileError::Invalid("a decoration's kind isn't UTF-8"))?
            .to_string();
        let d = Decoration { place, kind, tile, turn };
        let count = per_place.entry(place).or_default();
        *count += 1;
        if usize::from(place) >= places || !d.well_formed() || *count > decor::PER_PLACE_MAX {
            return Err(FileError::Invalid("decoration"));
        }
        if !tiles.insert((place, tile)) {
            return Err(FileError::Invalid("two decorations on one tile"));
        }
        all.push(d);
    }
    Ok(all)
}

/// Section 0x0012: each material once, 1–[`MATERIALS_MAX`] of it.
fn read_materials(r: &mut Reader) -> Result<Materials, FileError> {
    let mut materials = Materials::default();
    for _ in 0..r.u16()? {
        let (m, n) = (r.u16()?, r.u16()?);
        if n == 0 || n > MATERIALS_MAX || materials.count(m) > 0 {
            return Err(FileError::Invalid("materials"));
        }
        materials.add(m, n);
    }
    Ok(materials)
}

// ---- bytes ----

/// Little-endian numbers onto a byte list.
#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    /// A list's length as a u16 (every list is capped below it by the rules: decorations by
    /// `decor::TOTAL_MAX`, the others far shorter).
    fn len16(&mut self, n: usize) {
        debug_assert!(n <= usize::from(u16::MAX), "a list past the file's u16 count: {n}");
        self.u16(n as u16);
    }
    /// (material, count) pairs, without their number (the caller writes it first).
    fn pairs(&mut self, pairs: &[(MaterialId, u16)]) {
        for &(m, n) in pairs {
            self.u16(m);
            self.u16(n);
        }
    }
    fn goods(&mut self, goods: &[Goods]) {
        self.len16(goods.len());
        for g in goods {
            let (kind, id) = match g.what {
                Thing::Item(id) => (0, id),
                Thing::Material(id) => (1, id),
            };
            self.u8(kind);
            self.u16(id);
            self.u16(g.count);
        }
    }
    fn bin(&mut self, bin: &Bin) {
        self.u8(bin.size);
        self.goods(&bin.loads);
    }
}

/// Little-endian numbers off a byte slice, refusing to read past its end.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FileError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or(FileError::Truncated)?;
        let part = &self.bytes[self.at..end];
        self.at = end;
        Ok(part)
    }
    /// The next `N` bytes as an array.
    ///
    /// Rust note: `const N: usize` is a *const generic*: one function for arrays of any fixed
    /// size, the size chosen where it's called (`self.array::<4>()`, or worked out from use).
    fn array<const N: usize>(&mut self) -> Result<[u8; N], FileError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    fn u8(&mut self) -> Result<u8, FileError> {
        Ok(self.array::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, FileError> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    fn u32(&mut self) -> Result<u32, FileError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, FileError> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn i64(&mut self) -> Result<i64, FileError> {
        Ok(i64::from_le_bytes(self.array()?))
    }
    fn pairs(&mut self, n: usize) -> Result<Vec<(MaterialId, u16)>, FileError> {
        (0..n).map(|_| Ok((self.u16()?, self.u16()?))).collect()
    }
    fn goods(&mut self) -> Result<Vec<Goods>, FileError> {
        let mut out = Vec::new();
        for _ in 0..self.u16()? {
            let kind = self.u8()?;
            let id = self.u16()?;
            let what = match kind {
                0 => Thing::Item(id),
                1 => Thing::Material(id),
                _ => return Err(FileError::Invalid("goods kind")),
            };
            out.push(Goods { what, count: self.u16()? });
        }
        Ok(out)
    }
    fn bin(&mut self) -> Result<Bin, FileError> {
        let size = self.u8()?;
        let loads = self.goods()?;
        if loads.len() > usize::from(size) {
            return Err(FileError::Invalid("a bin over its size"));
        }
        Ok(Bin { size, loads })
    }
}
