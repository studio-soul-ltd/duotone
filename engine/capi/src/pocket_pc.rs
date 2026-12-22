//! The PC page's store (docs/POCKET_DIMENSION.md "Plan: piece 4", decisions 1–4; "Built: the
//! Store's page"): what each Place holds, and the changes the page makes.
//!
//! The PC page (the fork's MenuPC.cpp) shows the store in place of the game's boxes while the
//! Pocket link serves the live game. Every change that also touches the game (the party, the
//! Bag, the Battle Box) is the game's to carry out first, with its own functions, on a record the
//! page lends it (pc_screen.h's "hand"); the page then makes the store's half here, in the same
//! frame, on the emulator thread. The order never loses a Pokémon: at worst one is briefly in
//! both places, never in neither (MenuPC.cpp's "Store steps").
//!
//! Each change counts as unsaved for the game's save gate (crate::pocket_link `store_changed`).
//! The sorting is the page's (it reads names and levels with the game data reader); the store
//! only remembers the chosen order (duo_pocket::PcOrder).

use std::ffi::c_char;
use std::ptr;

use duo_pocket::catalog::Want;
use duo_pocket::store::{Member, STORE_MAX};
use duo_pocket::{Context, MemberId, MonBytes, PcOrder, PocketError, Spot, Stat, factory, mon::MON_BYTES};
use serde::{Deserialize, Serialize};

use crate::pocket::{DuoPocket, catalog, game_dex, land_plan};
use crate::reader::DuoGameMemory;
use crate::{DuoEngine, arg, set_error, to_c};

/// `duo_pocket_pc_head`'s JSON: whether the page shows the store, and whether to read it again.
#[derive(Serialize)]
struct Head {
    /// The Pocket link serves the live game: the PC page shows the store (else the game's boxes).
    serving: bool,
    /// The store may change (PocketLink::writable): else the page shows the game's boxes.
    writable: bool,
    /// Moves on whenever what the store holds may have changed (PocketLink::revision).
    revision: u32,
    /// The island is open (the Pocket Key): the PC shows it first (decision 1 of piece 4b).
    island: bool,
}

/// `duo_pocket_view`'s JSON.
#[derive(Serialize)]
struct View {
    #[serde(flatten)]
    head: Head,
    /// The most Pokémon the store can hold at all (a deposit's check before the game's half).
    members_max: usize,
    /// The chosen order's name (PcOrder::key).
    order: &'static str,
    places: Vec<PlaceView>,
    /// Every stored Pokémon, in the order they came (the "arrival" order).
    members: Vec<MemberView>,
}

#[derive(Serialize)]
struct PlaceView {
    kind: &'static str,
    capacity: u16,
    /// How many live there (more than `capacity` after an old PC moved across: Q10).
    count: usize,
}

#[derive(Serialize)]
struct MemberView {
    id: u32,
    place: u8,
    /// The game's boxed record, as hex (the page reads it with the game data reader).
    mon: String,
    /// Its level before the level-ups from work the player hasn't looked at yet (Q19d: the "!";
    /// the moves it learned on the way are those above it): absent when there are none.
    #[serde(skip_serializing_if = "Option::is_none")]
    unseen_from: Option<u8>,
}

/// One change, as the page asks it (`duo_pocket_pc`'s request, tagged by `do`).
///
/// Rust note: `#[serde(tag = "do")]` reads `{"do": "move", "id": 3, "place": 0}` as
/// `Change::Move { id: 3, place: 0 }`: the `do` field picks the variant, the rest are its fields.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Change {
    /// A record from the game (the party's, the Battle Box's) put in at `place` (refused when it
    /// has no room), standing at `spot` if it was dropped on the island ([`spot`]).
    Admit {
        place: u8,
        mon: String,
        #[serde(default)]
        spot: Option<[u16; 2]>,
    },
    /// A record the game has already let go (the page's deposit, after the game's half): in at
    /// `place`, over its capacity if need be, standing at `spot` if it was dropped on the island;
    /// refused only at the store's absolute limit.
    Receive {
        place: u8,
        mon: String,
        #[serde(default)]
        spot: Option<[u16; 2]>,
    },
    /// A stored Pokémon out of the store (into the party, the Battle Box, or released): its record.
    Take {
        id: u32,
    },
    /// A stored Pokémon swapped with one from the game: `mon` takes its place; the outgoing record.
    Swap {
        id: u32,
        mon: String,
    },
    /// A stored Pokémon to `place` (another needs room), standing at `spot`: within its own Place
    /// only where it stands changes (duo_pocket::Store::move_to).
    Move {
        id: u32,
        place: u8,
        #[serde(default)]
        spot: Option<[u16; 2]>,
    },
    /// The spots the island gave stored Pokémon that had none (its state's `auto`), all or
    /// nothing: each in the place the island saw it in (else `not_there`).
    Spots {
        spots: Vec<SpotOf>,
    },
    /// Two stored Pokémon of one Place trade spots (one dropped on the other), all or nothing:
    /// `not_there` when they live in different Places. `at_a` / `at_b` (optional): where the
    /// island showed each, for one with no spot stored yet.
    Trade {
        a: u32,
        b: u32,
        at_a: Option<[u16; 2]>,
        at_b: Option<[u16; 2]>,
    },
    /// A stored Pokémon's record after the game changed it (an item, markings): refused for a
    /// record that isn't the same Pokémon (`different_pokemon`).
    Set {
        id: u32,
        mon: String,
    },
    /// The order the page shows the Places in.
    Order {
        order: String,
    },
    /// The "isn't a good fit" heads-up was shown; `never`: "Don't tell me again" (D1;
    /// crate::pocket_fit's duo_pocket_fit_tip says whether it is due).
    FitTipSeen {
        never: bool,
    },
    /// The player looked at what a Pokémon's level-ups from work brought: its "!" goes (Q19d).
    Seen {
        id: u32,
    },
    /// The Pocket Key's first use at a PC (Q3, Q4): the island opens for good, its clock started
    /// from the app's two clocks (`wall`, `timer`: [`crate::pocket_land::duo_pocket_clock`]'s).
    /// Like every change it is kept by the next save and gone without one. Refused:
    /// island_open (it is already).
    OpenIsland {
        wall: i64,
        timer: u64,
    },
    /// A stored Pokémon to clear `tile` of the land (it leaves any other job): the tile's last
    /// worker, if any, in `id` (duo_pocket::Pocket::clear; refusals: nothing_to_clear,
    /// not_reached, locked, too_many, island_closed, not_ready).
    Clear {
        id: u32,
        tile: [u16; 2],
    },
    /// Stop clearing `tile` (its worker idle; the progress kept).
    StopClearing {
        tile: [u16; 2],
    },
    /// The factory (piece 4c-2: duo_pocket::Pocket's place_machine, move_machine, remove_machine,
    /// work_machine, stop_machine, add_route, remove_route): a machine of `kind` placed at `tile`
    /// turned `turn` (its id in `id`; refused: no_such_machine, locked, not_cleared, tile_taken,
    /// not_enough, too_many), moved, picked up (half its cost back); a Pokémon to work it, or
    /// none; a route carrying `want` (one number: a thing or a group, crate::pocket_things'
    /// `want`; `material` its old name) from an end to another by `carrier` (an end: "house", a
    /// machine's id, or `{"crate": id}`: the Crates at a crate, 4c-3b; its id in `id`; refused:
    /// bad_route, no_such_machine), taken away. A crate or a plant has no worker (`no_job`).
    PlaceMachine {
        kind: u16,
        tile: [u16; 2],
        #[serde(default)]
        turn: u8,
    },
    MoveMachine {
        id: u16,
        tile: [u16; 2],
        #[serde(default)]
        turn: u8,
    },
    RemoveMachine {
        id: u16,
    },
    WorkMachine {
        id: u16,
        member: u32,
    },
    StopMachine {
        id: u16,
    },
    AddRoute {
        from: EndJson,
        to: EndJson,
        #[serde(alias = "material")]
        want: u16,
        carrier: u32,
    },
    RemoveRoute {
        id: u16,
    },
    /// A building over a node (the ore piece, F10: duo_pocket::Pocket's build_on,
    /// upgrade_machine, remove_building): `kind` (the Mine) over node `id` (refused: no_building,
    /// already_built, locked, not_cleared, tile_taken, not_enough), its next upgrade (refused:
    /// no_more_steps, locked, not_enough), taken down (half its cost and its upgrades' back).
    BuildOn {
        id: u16,
        kind: u16,
    },
    UpgradeMachine {
        id: u16,
    },
    RemoveBuilding {
        id: u16,
    },
    /// The Crate Terminal's moves (4c-3b branch 2: duo_pocket's crate_moves; `want` a single
    /// thing, packed as routes'): up to `count` taken out of the Crates (a material into the
    /// player's Materials, an item for the game's Bag: `count` in the answer, what it took;
    /// refused: not_enough, no_room, nothing_given, no_such_thing), the items the Bag didn't take
    /// given back (never refused for room), things put in (a material from the Materials, an
    /// item the game has already taken out of the Bag: `left` in the answer, what didn't fit and
    /// stays in the Materials; an item's is always 0).
    TakeFromCrates {
        want: u16,
        count: u16,
    },
    ReturnToCrates {
        want: u16,
        count: u16,
    },
    PutIn {
        want: u16,
        count: u16,
    },
    /// A won dungeon run's loot the game couldn't place (Duotone's docs/DUNGEON_REVAMP.md Q7,
    /// "Built: run-loot"; duo_pocket's run_loot): `count` of one thing (`want` packed as above), a
    /// material into the player's Materials then the Crates, an item into the Crates as far as
    /// they have room. `materials` and `crates` in the answer say where they went (both 0: none
    /// taken, the line stays owed in the game's record); refused: nothing_given, no_such_thing.
    RunLoot {
        want: u16,
        count: u16,
    },
    /// The stations' changes (assign, unassign, plant, order_crafts, cancel_orders,
    /// craft_by_hand, collect, build_upgrade, speed_up): crate::pocket_stations, beside the
    /// stations' view, read by [`Change::read`] when the `do` is one of theirs. Rust note:
    /// `#[serde(skip)]` leaves the variant out of the derived reader (an untagged fallback here
    /// made every bad request say only "data did not match any variant", re-review N1).
    #[serde(skip)]
    Station(crate::pocket_stations::StationChange),
}

impl Change {
    /// A request read: the stations' `do`s ([`StationChange::DOES`]) as a station change, the
    /// others as the PC's, so a bad request names its missing field or unknown `do`.
    ///
    /// Rust note: `serde_json::Value` is JSON read without a type; `Deserialize::deserialize`
    /// then reads one into a type, as `from_str` would have.
    ///
    /// [`StationChange::DOES`]: crate::pocket_stations::StationChange::DOES
    fn read(request: &str) -> Result<Change, String> {
        use crate::pocket_stations::StationChange;
        let v: serde_json::Value = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let station =
            v.get("do").and_then(serde_json::Value::as_str).is_some_and(|d| StationChange::DOES.contains(&d));
        if station {
            return StationChange::deserialize(v).map(Change::Station).map_err(|e| e.to_string());
        }
        Change::deserialize(v).map_err(|e| {
            let e = e.to_string();
            if e.starts_with("unknown variant") {
                format!("{e}, or a station's: {}", StationChange::DOES.join(", "))
            } else {
                e
            }
        })
    }
}

/// A route's end in a change: "house", a machine's id, or `{"crate": id}` (the Crates at a
/// crate: 4c-3b).
#[derive(Deserialize, Clone, Copy)]
#[serde(untagged)]
enum EndJson {
    House(HouseWord),
    Machine(u16),
    Crate {
        #[serde(rename = "crate")]
        id: u16,
    },
}

/// The word "house" (and no other).
#[derive(Deserialize, Clone, Copy)]
enum HouseWord {
    #[serde(rename = "house")]
    House,
}

impl From<EndJson> for factory::End {
    fn from(e: EndJson) -> factory::End {
        match e {
            EndJson::House(HouseWord::House) => factory::End::HOUSE,
            EndJson::Machine(id) => factory::End::Machine(id),
            EndJson::Crate { id } => factory::End::Crates(duo_pocket::Holder::Crate(id)),
        }
    }
}

/// One automatic spot in [`Change::Spots`].
#[derive(Deserialize)]
struct SpotOf {
    id: u32,
    place: u8,
    spot: [u16; 2],
}

/// What a new island's first machine trains. The player's choice (Q24e), not asked yet: the island
/// draws the machine with its name, but nothing can be done with it until its card is built, which
/// brings the choice.
const FIRST_MACHINE: Stat = Stat::Speed;

/// A spot as the JSON says it (x, z), as the store keeps it.
fn spot([x, z]: [u16; 2]) -> Spot {
    Spot { x, z }
}

/// `duo_pocket_pc`'s answer.
#[derive(Serialize, Default)]
pub(crate) struct Answer {
    pub(crate) ok: bool,
    /// Why not (PocketError's name, or what was wrong with the request).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<String>,
    /// The new member's or thing's id (admit, swap, place_machine, add_route), or a job's last
    /// worker (clear, work_machine).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) id: Option<u32>,
    /// The member who left a seat (assign: its last worker; unassign: who was in it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) was: Option<u32>,
    /// The record that left the store (take, swap).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) mon: Option<String>,
    /// How many moved (take_from_crates, craft_by_hand, collect).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) count: Option<u16>,
    /// How many didn't fit (put_in).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) left: Option<u16>,
    /// Where run loot went (run_loot): into the player's Materials, into the Crates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) materials: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) crates: Option<u16>,
}

impl Answer {
    pub(crate) fn refused(why: impl Into<String>) -> Answer {
        Answer { ok: false, error: Some(why.into()), ..Answer::default() }
    }

    /// A plain yes.
    pub(crate) fn yes() -> Answer {
        Answer { ok: true, ..Answer::default() }
    }
}

/// A rules' refusal as the answer (its `PocketError::key`).
pub(crate) fn refused(e: PocketError) -> Answer {
    Answer::refused(e.key())
}

/// A change that answers nothing but yes or why not.
pub(crate) fn done(r: Result<(), PocketError>) -> Result<Answer, Answer> {
    r.map(|()| Answer::yes()).map_err(refused)
}

/// A packed `want` that names one thing (the Crate Terminal moves one thing at a time, never "any
/// of a group").
fn one_thing(want: u16) -> Result<duo_pocket::Thing, Answer> {
    match Want::unpack(want) {
        Want::One(thing) => Ok(thing),
        Want::Group(_) => Err(Answer::refused("no_such_thing")),
    }
}

fn to_hex(mon: &MonBytes) -> String {
    mon.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(text: &str) -> Option<MonBytes> {
    if text.len() != MON_BYTES * 2 {
        return None;
    }
    let mut mon = [0u8; MON_BYTES];
    for (i, b) in mon.iter_mut().enumerate() {
        *b = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    Some(mon)
}

fn view(p: &DuoPocket, mem: &DuoGameMemory) -> View {
    let pocket = p.keeper.pocket();
    let store = pocket.store();
    let places = store
        .places()
        .iter()
        .enumerate()
        .map(|(i, place)| PlaceView {
            kind: place.kind.key(),
            capacity: place.capacity,
            // places are numbered by a byte (the file keeps them so): `as` never cuts here
            count: store.living_in(i as u8).count(),
        })
        .collect();
    let members = store
        .members()
        .iter()
        .map(|m: &Member| MemberView {
            id: m.id.0,
            place: m.place,
            mon: to_hex(&m.mon),
            unseen_from: m.unseen_from,
        })
        .collect();
    View { head: head(p, mem), members_max: STORE_MAX, order: pocket.pc_order().key(), places, members }
}

fn head(p: &DuoPocket, mem: &DuoGameMemory) -> Head {
    Head {
        serving: p.link.serving(mem),
        writable: p.link.writable(&p.keeper),
        revision: p.link.revision(),
        island: p.keeper.pocket().island().is_some(),
    }
}

/// Carry out one change; the answer's `ok` = the store changed (and counts as unsaved). Nothing
/// changes while the store can't be written (`not_writable`).
fn apply(p: &mut DuoPocket, change: Change, ctx: &Context) -> Answer {
    if !p.link.writable(&p.keeper) {
        return Answer::refused("not_writable");
    }
    let pocket = p.keeper.pocket_mut();
    let mon_of = |hex: &str| from_hex(hex).ok_or_else(|| Answer::refused("mon is not 136 bytes of hex"));
    let result: Result<Answer, Answer> = match change {
        Change::Admit { place, mon, spot: at } => mon_of(&mon).and_then(|mon| {
            pocket
                .admit_at(mon, place, at.map(spot), ctx)
                .map(|id| Answer { ok: true, id: Some(id.0), ..Answer::default() })
                .map_err(refused)
        }),
        Change::Receive { place, mon, spot: at } => mon_of(&mon).and_then(|mon| {
            pocket
                .receive_at(mon, place, at.map(spot), ctx)
                .map(|id| Answer { ok: true, id: Some(id.0), ..Answer::default() })
                .map_err(refused)
        }),
        Change::Take { id } => pocket
            .take_out(MemberId(id), ctx)
            .map(|mon| Answer { ok: true, mon: Some(to_hex(&mon)), ..Answer::default() })
            .map_err(refused),
        Change::Swap { id, mon } => mon_of(&mon).and_then(|mon| {
            pocket
                .swap(MemberId(id), mon, ctx)
                .map(|(new, out)| Answer {
                    ok: true,
                    id: Some(new.0),
                    mon: Some(to_hex(&out)),
                    ..Answer::default()
                })
                .map_err(refused)
        }),
        Change::Move { id, place, spot: at } => done(pocket.move_to(MemberId(id), place, at.map(spot), ctx)),
        Change::Spots { spots } => {
            let all: Vec<_> = spots.iter().map(|s| (MemberId(s.id), s.place, spot(s.spot))).collect();
            done(pocket.set_spots(&all))
        }
        Change::Trade { a, b, at_a, at_b } => {
            done(pocket.trade_spots((MemberId(a), at_a.map(spot)), (MemberId(b), at_b.map(spot))))
        }
        Change::Set { id, mon } => {
            mon_of(&mon).and_then(|mon| done(pocket.set_record(MemberId(id), mon, ctx)))
        }
        Change::OpenIsland { wall, timer } => done(pocket.open_island(wall, timer, FIRST_MACHINE)),
        Change::Clear { id, tile } => pocket
            .clear(MemberId(id), (tile[0], tile[1]), ctx)
            .map(|last| Answer { ok: true, id: last.map(|m| m.0), ..Answer::default() })
            .map_err(refused),
        Change::StopClearing { tile } => done(pocket.stop_clearing((tile[0], tile[1]), ctx)),
        Change::PlaceMachine { kind, tile, turn } => pocket
            .place_machine(kind, (tile[0], tile[1]), turn, ctx)
            .map(|id| Answer { ok: true, id: Some(u32::from(id)), ..Answer::default() })
            .map_err(refused),
        Change::MoveMachine { id, tile, turn } => {
            done(pocket.move_machine(id, (tile[0], tile[1]), turn, ctx))
        }
        Change::RemoveMachine { id } => done(pocket.remove_machine(id, ctx)),
        Change::WorkMachine { id, member } => pocket
            .work_machine(id, MemberId(member), ctx)
            .map(|last| Answer { ok: true, id: last.map(|m| m.0), ..Answer::default() })
            .map_err(refused),
        Change::StopMachine { id } => done(pocket.stop_machine(id, ctx)),
        Change::AddRoute { from, to, want, carrier } => pocket
            .add_route(from.into(), to.into(), Want::unpack(want), MemberId(carrier), ctx)
            .map(|id| Answer { ok: true, id: Some(u32::from(id)), ..Answer::default() })
            .map_err(refused),
        Change::RemoveRoute { id } => done(pocket.remove_route(id, ctx)),
        Change::BuildOn { id, kind } => done(pocket.build_on(id, kind, ctx)),
        Change::UpgradeMachine { id } => done(pocket.upgrade_machine(id, ctx)),
        Change::RemoveBuilding { id } => done(pocket.remove_building(id, ctx)),
        Change::TakeFromCrates { want, count } => one_thing(want).and_then(|thing| {
            pocket
                .take_from_crates(thing, count, ctx)
                .map(|n| Answer { ok: true, count: Some(n), ..Answer::default() })
                .map_err(refused)
        }),
        Change::ReturnToCrates { want, count } => {
            one_thing(want).and_then(|thing| done(pocket.return_to_crates(thing, count, ctx)))
        }
        Change::PutIn { want, count } => one_thing(want).and_then(|thing| {
            pocket
                .put_in(thing, count, ctx)
                .map(|left| Answer { ok: true, left: Some(left), ..Answer::default() })
                .map_err(refused)
        }),
        Change::RunLoot { want, count } => one_thing(want).and_then(|thing| {
            pocket
                .receive_run_loot(thing, count, ctx)
                .map(|t| Answer {
                    ok: t.total() > 0,
                    materials: Some(t.materials),
                    crates: Some(t.crates),
                    ..Answer::default()
                })
                .map_err(refused)
        }),
        Change::Order { order } => match PcOrder::from_key(&order) {
            Some(o) => {
                pocket.set_pc_order(o);
                Ok(Answer::yes())
            }
            None => Err(Answer::refused(format!("no order called {order:?}"))),
        },
        Change::FitTipSeen { never } => {
            pocket.fit_tip_seen(never);
            Ok(Answer::yes())
        }
        Change::Seen { id } => pocket.seen(MemberId(id)).map(|()| Answer::yes()).map_err(refused),
        Change::Station(change) => crate::pocket_stations::apply(pocket, change, ctx),
    };
    let answer = result.unwrap_or_else(|refused| refused);
    if answer.ok {
        p.link.store_changed();
    }
    answer
}

/// What the store holds, for the PC page, as JSON: `{serving, writable, revision, island, members_max,
/// order, places [{kind, capacity, count}], members [{id, place, mon (hex), unseen_from (its level
/// before level-ups from work not looked at yet: absent when none)}]}` (members in the
/// order they came). `serving` = the
/// Pocket link serves the live game in `mem` (the page shows the store only then). NULL for a
/// null argument. Free with `duo_string_free`. Emulator thread only (as duo_pocket_frame).
///
/// # Safety
/// `pocket` is null or a live handle; `mem` is null or a DuoGameMemory whose `read` may be called
/// now with its `user`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_view(pocket: *const DuoPocket, mem: *const DuoGameMemory) -> *mut c_char {
    // SAFETY: the caller's promises.
    let (Some(p), Some(mem)) = (unsafe { pocket.as_ref() }, unsafe { mem.as_ref() }) else {
        set_error("pocket or mem is null");
        return ptr::null_mut();
    };
    match serde_json::to_string(&view(p, mem)) {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// Whether the PC page shows the store and whether to read it again, as JSON: `{serving,
/// writable, revision, island}` (cheap: the page asks often; duo_pocket_view only when `revision`
/// moved). NULL for a null argument. Free with `duo_string_free`. Emulator thread only.
///
/// # Safety
/// As [`duo_pocket_view`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_pc_head(
    pocket: *const DuoPocket,
    mem: *const DuoGameMemory,
) -> *mut c_char {
    // SAFETY: the caller's promises.
    let (Some(p), Some(mem)) = (unsafe { pocket.as_ref() }, unsafe { mem.as_ref() }) else {
        set_error("pocket or mem is null");
        return ptr::null_mut();
    };
    match serde_json::to_string(&head(p, mem)) {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// One change the PC page makes to the store, as JSON (tagged by `do`):
/// `{"do":"admit","place":P,"mon":HEX}` → `{ok, id}`; `{"do":"receive","place":P,"mon":HEX}` →
/// `{ok, id}` (over the Place's capacity if need be); `{"do":"take","id":N}` → `{ok, mon}`;
/// `{"do":"swap","id":N,"mon":HEX}` → `{ok, id, mon}` (the newcomer's id, the outgoing record);
/// `{"do":"move","id":N,"place":P}`; `{"do":"set","id":N,"mon":HEX}`; admit, receive and move
/// take an optional `"spot":[X,Z]` (where it stands on the island, 1/16 tiles from the Place's
/// north-west corner; a move within its own Place only changes that);
/// `{"do":"spots","spots":[{"id":N,"place":P,"spot":[X,Z]}]}` (the island's automatic spots
/// remembered, all or nothing: not_there for one that moved meanwhile; one placed meanwhile
/// keeps its spot); `{"do":"trade","a":N,"b":M}` (two of one Place trade spots, all or nothing:
/// not_there across Places; optional `"at_a"` / `"at_b"`: [X,Z] where each was shown, for one
/// with no spot stored yet);
/// `{"do":"order","order":"arrival"|"dex"|"level"|"type"|"name"}`;
/// the Crate Terminal's moves (4c-3b branch 2; `want` one packed thing, as routes'):
/// `{"do":"take_from_crates","want":W,"count":N}` → `{ok, count}`,
/// `{"do":"return_to_crates","want":W,"count":N}`, `{"do":"put_in","want":W,"count":N}` →
/// `{ok, left}` ([`Change::TakeFromCrates`]);
/// `{"do":"run_loot","want":W,"count":N}` → `{ok, materials, crates}` (a won run's loot the game
/// couldn't place: [`Change::RunLoot`]; `ok` false with both 0 when none was taken);
/// `{"do":"fit_tip_seen","never":B}` (the "isn't a good fit" heads-up shown, or "Don't tell me
/// again": duo_pocket_fit_tip says whether it is due); `{"do":"seen","id":N}` (the player looked
/// at what its level-ups from work brought: the view's `unseen_from` goes);
/// `{"do":"open_island","wall":W,"timer":T}` (the Pocket Key's first use at a PC: the island opens
/// for good, on duo_pocket_clock's two clocks; refused: island_open);
/// `{"do":"clear","id":N,"tile":[X,Z]}` → `{ok, id}` (to clear a tile of the land: the tile's last
/// worker in `id`, if any; refused: nothing_to_clear, not_reached, locked, too_many,
/// island_closed, not_ready); `{"do":"stop_clearing","tile":[X,Z]}` (not_ready too). A refusal is `{ok: false,
/// error}` and changes nothing (error: PocketError::key, e.g. store_full, no_such_member,
/// no_such_place, no_room, different_pokemon; not_writable while the store can't be written;
/// or what was wrong with the request). A change counts as unsaved for the game's save gate.
/// `engine` = the loaded engine or NULL (a newcomer's types). NULL for a null argument or a
/// request that isn't JSON. Free with `duo_string_free`. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle; `request` is null or a NUL-terminated string; `engine` is
/// null or a live engine, all for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_pc(
    pocket: *mut DuoPocket,
    request: *const c_char,
    engine: *const DuoEngine,
) -> *mut c_char {
    // SAFETY: the caller's promises.
    let Some(p) = (unsafe { pocket.as_mut() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    // SAFETY: the caller's promise.
    let Some(request) = (unsafe { arg(request, "request") }) else { return ptr::null_mut() };
    let change = match Change::read(request) {
        Ok(c) => c,
        Err(e) => {
            set_error(format!("request: {e}"));
            return ptr::null_mut();
        }
    };
    // SAFETY: the caller promises a live engine or null for the call.
    let dex = unsafe { game_dex(engine) };
    let ctx = Context { catalog: catalog(), dex: &dex, limits: p.limits(), plan: land_plan() };
    match serde_json::to_string(&apply(p, change, &ctx)) {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
