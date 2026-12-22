//! The Pocket Dimension's rules (docs/POCKET_DIMENSION.md, 7.2 piece 1).
//!
//! One [`Pocket`] per save: **the store** (where every Pokémon outside the party lives, in
//! places on the island: Q2, Q5, Q14) and, once the player has the Pocket Key, **the island**
//! (its clock, stations, bins, the material pouch and the upgrades built: Q3, Q9, Q13, Q24).
//! [`Pocket::save`] / [`Pocket::load`] are the store's own file beside the `.sav` (Q25,
//! crate::file).
//!
//! The rules are plain Rust: no files, no clock, no battle engine. The app passes the time in
//! ([`Pocket::resume`], [`Pocket::tick`], [`Pocket::play`]) and a [`Context`] with what the
//! rules ask the outside world: the island's data ([`Catalog`]), the Pokémon's facts from their
//! records ([`Dex`]), and the [`Limits`] (level cap, EV ceiling and badges, from the engine host,
//! so the island and the battles can't disagree).
//!
//! Every change runs the island up to its clock first ([`Pocket::settle`]), so a change at
//! island time *t* never changes what happened before *t*: a worker taken out keeps what it
//! earned, a bin keeps its harvests.
//!
//! Rust note: `pub mod` makes a file of this crate (src/clock.rs …) a part others can use;
//! `pub use` lets them write `duo_pocket::Clock` instead of `duo_pocket::clock::Clock`.

pub mod catalog;
pub mod clearing;
pub mod clock;
mod crate_moves;
pub mod crates;
pub mod decor;
pub mod factory;
mod factory_orders;
pub mod file;
pub mod gains;
pub mod growth;
pub mod island;
pub mod land;
pub mod mon;
pub mod order;
pub mod picking;
pub mod reach;
pub mod rng;
mod run_loot;
pub mod since;
pub mod stars;
pub mod store;
pub mod types;
pub mod work;

use std::collections::{BTreeMap, BTreeSet};

pub use catalog::{Catalog, Goods, Thing};
pub use clearing::ClearTask;
pub use clock::{Clock, Play};
pub use crates::{Crates, Holder, Materials};
pub use decor::Decoration;
pub use file::FileError;
pub use island::{ClearJob, Island, KeeperSpot, StationId};
pub use land::{Cleared, Cover, Forest, Land, LandPlan, LandShape, NodeSize, Obstacle, Tile};
pub use mon::{Dex, MonBytes, MonFacts};
pub use order::PcOrder;
pub use reach::Reach;
pub use run_loot::RunLootTaken;
pub use since::{Away, Line, Since};
pub use stars::Reasons;
pub use store::{MemberId, PlaceId, Spot, Store};
pub use types::{Job, Stat, Type};
pub use work::{JobDone, Site};

use catalog::{MaterialId, RecipeId, UpgradeId};
use rng::Rng;

/// What the rules ask the outside world, passed to every change.
///
/// Rust note: `<'a>` says the context only borrows the catalog and the dex (for as long as
/// `'a`); `&'a dyn Dex` is a borrowed "anything that is a Dex" (src/mon.rs).
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub catalog: &'a Catalog,
    pub dex: &'a dyn Dex,
    pub limits: Limits,
    /// The land's plan (crate::land: the app reads its file): its layout, and the forest a new
    /// island gets. A tile is read on the island's own land ([`Island::land`]: F19), the only
    /// thing that answers tile questions ([`Land`]). Never `plan.fresh_land()` in a rule: that is a
    /// new island's land, not this one's (re-review N3; `make quality` looks for it).
    pub plan: &'a LandPlan,
}

impl Context<'_> {
    /// The island can be run now: the dex can read Pokémon ([`Dex::ready`]) and the player's
    /// limits are known ([`Limits::known`]). While not, [`Pocket::settle`] waits (the clock keeps
    /// the time: it is run once both are) and island changes are refused (`NotReady`).
    ///
    /// Rust note: `Context<'_>` is "a Context with any borrow": the method doesn't care how long
    /// the catalog and the dex are borrowed for, so the lifetime needs no name here.
    pub fn ready(&self) -> bool {
        self.dex.ready() && self.limits.known
    }
}

/// The player's limits now, from the engine host (the same numbers the battles use).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The level cap (1–100; 0 counts as none). Read it through [`Limits::cap`].
    pub level_cap: u8,
    /// The EV ceiling for this many badges (Q24a, Q24c: the engine host's, beside the cap).
    pub ev_ceiling: u16,
    /// Badges won: which upgrades are offered (Q13).
    pub badges: u8,
    /// The numbers are the player's: the game has said them (piece 5: its first free field step
    /// after a load publishes them). While not, the island isn't run and island changes wait
    /// ([`Context::ready`]): the time away waits to be run with the real cap and badges, rather
    /// than paying EXP past a cap nobody has said yet or passing with badge-locked work stopped
    /// (docs/handover/2026-12-15-work-pocket-badges-review.md, B1).
    pub known: bool,
}

impl Limits {
    /// The level cap as the rules use it (0 = none = 100: crate::gains::level_cap).
    pub fn cap(self) -> u8 {
        gains::level_cap(self.level_cap)
    }

    /// The machine `def` is unlocked: its badges are won (one rule for building one and for
    /// working one: badges only grow, so a machine that was built stays unlocked; a node found
    /// early waits: review S1).
    pub fn unlocks(self, def: &catalog::MachineDef) -> bool {
        self.badges >= def.badges
    }
}

/// Why a change was refused. Nothing is changed when one is returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PocketError {
    /// The store holds as many as its space (or more, after an old PC moved across: Q10).
    StoreFull,
    NoSuchMember,
    NoSuchPlace,
    /// The place has no room.
    NoRoom,
    /// The island isn't open yet (no Pocket Key), or is open already.
    IslandClosed,
    IslandOpen,
    NoSuchStation,
    NoSuchSeat,
    /// That station doesn't do this (planting at a mine …).
    WrongStation,
    NoSuchCrop,
    NoSuchRecipe,
    /// The recipe needs a worker at the bench.
    NotByHand,
    /// The Crates and the Materials together don't hold enough (1d).
    NotEnough,
    /// An order for no crafts.
    NothingOrdered,
    NoSuchUpgrade,
    /// Not offered yet (more badges needed).
    Locked,
    AlreadyBuilt,
    /// A machine upgrade needs the player's choice of stat.
    NeedsStat,
    /// There is a machine for that stat already (one a stat).
    StatTaken,
    NoSuchDecoration,
    /// A decoration without a kind, with a kind name past [`decor::KIND_MAX`] bytes, or a turn
    /// past 3.
    BadDecoration,
    /// Another decoration stands on that tile of the place.
    TileTaken,
    /// A record for a stored Pokémon that isn't it (another PID, or empty): never written over it.
    DifferentPokemon,
    /// A spot for a stored Pokémon that lives in another place by now (a stale answer).
    NotThere,
    /// Nothing to clear on that tile (open ground, already cleared, or off the land).
    NothingToClear,
    /// A covered tile none of whose four neighbours is reached ground (crate::reach, D3): clear a
    /// way to it first.
    NotReached,
    /// The island can't be changed yet ([`Context::ready`]): the Pokémon's facts can't be read
    /// (the app's species data still loading: [`Dex::ready`]), or the game hasn't said the
    /// player's limits yet ([`Limits::known`]).
    NotReady,
    /// As many tiles are being cleared as can be ([`island::CLEARING_MAX`]), or as many
    /// machines or routes as the island holds ([`factory::MACHINES_MAX`], [`factory::ROUTES_MAX`]).
    TooMany,
    NoSuchMachine,
    NoSuchRoute,
    /// A node (piece 4c-3a): the land places it; it can't be built, moved or picked up.
    NotPlaceable,
    /// A machine's turn past 3 (quarter turns: 0–3).
    BadTurn,
    /// A machine's tiles aren't all cleared land (something covers one, or it's off the land).
    NotCleared,
    /// A route that can't carry that: an end that doesn't give or take the material, or one end
    /// twice.
    BadRoute,
    /// A building that doesn't stand over that machine (the Mine over anything but an ore stone),
    /// or nothing built over it to pick up (the ore piece).
    NoBuilding,
    /// Every upgrade of it is built already (the ore piece, F10).
    NoMoreSteps,
    /// Nobody works that: a crate or a plant (4c-3b: plants are picked by the free Pokémon of
    /// their Place, crate::picking).
    NoJob,
    /// A thing the catalog doesn't know (an unnamed material, an item number past the file's
    /// packing: [`Thing::pack`]).
    NoSuchThing,
    /// None of it: a count of 0 put in.
    NothingGiven,
    /// Nothing to speed up with (no keeper in the catalog speeds things up: 7.2 row 9), or that
    /// can't be sped up (a crate, or no such station or machine).
    CantSpeedUp,
}

impl PocketError {
    /// The error's name in the C API's answers (snake_case, stable: the app and tests match it).
    pub fn key(self) -> &'static str {
        match self {
            PocketError::StoreFull => "store_full",
            PocketError::NoSuchMember => "no_such_member",
            PocketError::NoSuchPlace => "no_such_place",
            PocketError::NoRoom => "no_room",
            PocketError::IslandClosed => "island_closed",
            PocketError::IslandOpen => "island_open",
            PocketError::NoSuchStation => "no_such_station",
            PocketError::NoSuchSeat => "no_such_seat",
            PocketError::WrongStation => "wrong_station",
            PocketError::NoSuchCrop => "no_such_crop",
            PocketError::NoSuchRecipe => "no_such_recipe",
            PocketError::NotByHand => "not_by_hand",
            PocketError::NotEnough => "not_enough",
            PocketError::NothingOrdered => "nothing_ordered",
            PocketError::NoSuchUpgrade => "no_such_upgrade",
            PocketError::Locked => "locked",
            PocketError::AlreadyBuilt => "already_built",
            PocketError::NeedsStat => "needs_stat",
            PocketError::StatTaken => "stat_taken",
            PocketError::NoSuchDecoration => "no_such_decoration",
            PocketError::BadDecoration => "bad_decoration",
            PocketError::TileTaken => "tile_taken",
            PocketError::DifferentPokemon => "different_pokemon",
            PocketError::NotThere => "not_there",
            PocketError::NothingToClear => "nothing_to_clear",
            PocketError::NotReached => "not_reached",
            PocketError::NotReady => "not_ready",
            PocketError::TooMany => "too_many",
            PocketError::NoSuchMachine => "no_such_machine",
            PocketError::NoSuchRoute => "no_such_route",
            PocketError::BadTurn => "bad_turn",
            PocketError::NotCleared => "not_cleared",
            PocketError::BadRoute => "bad_route",
            PocketError::NotPlaceable => "not_placeable",
            PocketError::NoBuilding => "no_building",
            PocketError::NoMoreSteps => "no_more_steps",
            PocketError::NoJob => "no_job",
            PocketError::NoSuchThing => "no_such_thing",
            PocketError::NothingGiven => "nothing_given",
            PocketError::CantSpeedUp => "cant_speed_up",
        }
    }
}

/// What happened since the app last asked (Q19c): every finished job (the newest
/// [`work::REPORT_JOBS_MAX`]), who levelled up (from, to), whose bank is now full.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub jobs: Vec<JobDone>,
    pub levelled: BTreeMap<MemberId, (u8, u8)>,
    pub at_cap: BTreeSet<MemberId>,
}

/// One save's Pocket Dimension: the store and, once open, the island.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pocket {
    pub(crate) store: Store,
    pub(crate) island: Option<Island>,
    /// The player's Materials (4c-3b, 1c: the pouch until then, moved out of the island: it is
    /// the player's, and stands without one).
    pub(crate) materials: Materials,
    pub(crate) rng: Rng,
    /// What the player placed on the island (crate::decor), in the order placed.
    pub(crate) decorations: Vec<Decoration>,
    /// The file's generation number: raised each time the file is written for a game save
    /// (the app's keeper, engine/pocket-keep), and kept in our save block's record 3 with the
    /// file's hash, so a file that doesn't match its `.sav` is found at load (section 6.0).
    pub generation: u32,
    /// Whose game this store belongs to: the save's trainer + secret ID (save +0x19414, one
    /// u32), set when the file is written; 0 = never written. The keeper uses it when the save
    /// has no record to compare with (a power cut lost our save block's copy; a new game in a
    /// slot that held another).
    pub trainer: u32,
    /// Optional sections of the file this version doesn't know (a newer Duotone's), kept as they
    /// were and written back unchanged (crate::file).
    pub(crate) kept: Vec<(u16, Vec<u8>)>,
    /// The file's view section as it was read (crate::file::TAG_VIEW: the PC page's order, then
    /// whatever a later version adds), kept whole; None until the player first picks an order.
    pub(crate) view: Option<Vec<u8>>,
    report: Report,
}

/// The dice's first number for a new save (any number works; fixed, so new saves are alike).
const RNG_START: u64 = 0x00D0_7070_9E0C_4E7D;

impl Default for Pocket {
    fn default() -> Self {
        Pocket::new()
    }
}

impl Pocket {
    /// A new save's Pocket Dimension: the store (one place for 16), no island yet.
    pub fn new() -> Pocket {
        Pocket {
            store: Store::new(),
            island: None,
            materials: Materials::default(),
            decorations: Vec::new(),
            kept: Vec::new(),
            rng: Rng(RNG_START),
            generation: 0,
            trainer: 0,
            view: None,
            report: Report::default(),
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn island(&self) -> Option<&Island> {
        self.island.as_ref()
    }

    /// The player's Materials (1c).
    pub fn materials(&self) -> &Materials {
        &self.materials
    }

    /// Open the island (the Pocket Key at the PC: Q3, Q4) at device time `wall`, the app's timer
    /// at `timer`, with its first machine training `stat` (the player's choice: Q24e).
    pub fn open_island(&mut self, wall: i64, timer: u64, stat: Stat) -> Result<(), PocketError> {
        if self.island.is_some() {
            return Err(PocketError::IslandOpen);
        }
        self.island = Some(Island::open(wall, timer, stat));
        Ok(())
    }

    // ---- time ----

    /// The app started or came back (crate::clock::Clock::resume). Nothing before the island.
    pub fn resume(&mut self, wall: i64, timer: u64) {
        if let Some(island) = &mut self.island {
            island.clock.resume(wall, timer);
        }
    }

    /// The running app's regular reading (crate::clock::Clock::tick).
    pub fn tick(&mut self, wall: i64, timer: u64) {
        if let Some(island) = &mut self.island {
            island.clock.tick(wall, timer);
        }
    }

    /// The player won a battle, went through a dungeon room, won a Gym (Q9.5, Q20).
    pub fn play(&mut self, play: Play) {
        if let Some(island) = &mut self.island {
            island.clock.play(play);
        }
    }

    /// Run the island up to its clock (live on the island each frame, and on arrival). What
    /// happened is added to the report ([`Pocket::take_report`]).
    ///
    /// While the context isn't ready ([`Context::ready`]: the app's species data still loading,
    /// or the game hasn't said the player's level cap and badges yet) this does nothing: the time
    /// waits to be run once it is, rather than passing with nobody able to work or under limits
    /// that aren't the player's.
    pub fn settle(&mut self, ctx: &Context) {
        if let Some(island) = &mut self.island {
            island.keep_forest(ctx.plan);
        }
        if !ctx.ready() {
            return;
        }
        if let Some(island) = &mut self.island {
            work::settle(&mut self.store, island, &mut self.rng, &mut self.report, ctx);
        }
    }

    /// The player has looked at the island (4c-3b branch 3: the app says so while the island is
    /// on screen and no "While you were away" card is up): the counts start again from the time
    /// the island has been run up to. No settle (it needs no context: time not run yet is counted
    /// once it runs). False when there was nothing to start again (the same start, nothing
    /// counted) or no island.
    pub fn away_seen(&mut self) -> bool {
        let Some(island) = &mut self.island else { return false };
        let fresh = Since::starting(island.settled_at);
        if island.since == fresh {
            return false;
        }
        island.since = fresh;
        true
    }

    /// What happened since the last call (and forget it).
    pub fn take_report(&mut self) -> Report {
        std::mem::take(&mut self.report)
    }

    // ---- the store ----

    /// Take a Pokémon into the store (a catch with a full party, a gift, a trade: Q2).
    pub fn admit(&mut self, mon: MonBytes, ctx: &Context) -> Result<MemberId, PocketError> {
        self.settle(ctx);
        let types = ctx.dex.read(&mon).map(|f| f.types);
        self.store.admit(mon, types)
    }

    /// Take a Pokémon in at the place the player chose on the PC page (one put down from the
    /// party or the Battle Box). Refused when that place has no room: never into a place at or
    /// over its capacity (docs/POCKET_DIMENSION.md "Plan: piece 4", decision 3).
    pub fn admit_at(
        &mut self,
        mon: MonBytes,
        place: PlaceId,
        spot: Option<Spot>,
        ctx: &Context,
    ) -> Result<MemberId, PocketError> {
        self.settle(ctx);
        self.store.admit_at(mon, place, spot)
    }

    /// Take in a Pokémon the game has already let go, at `place`, over its capacity if need be
    /// (crate::store::Store::receive_at: the PC page checked for room before the game's half).
    pub fn receive_at(
        &mut self,
        mon: MonBytes,
        place: PlaceId,
        spot: Option<Spot>,
        ctx: &Context,
    ) -> Result<MemberId, PocketError> {
        self.settle(ctx);
        self.store.receive_at(mon, place, spot)
    }

    /// A stored Pokémon's record after the game changed it (an item, markings on the PC page):
    /// only the same Pokémon (its PID, the record's first 4 bytes, never encrypted) is written.
    pub fn set_record(&mut self, id: MemberId, mon: MonBytes, ctx: &Context) -> Result<(), PocketError> {
        self.settled_for(id, ctx)?;
        let member = self.store.member_mut(id).ok_or(PocketError::NoSuchMember)?;
        if mon[..4] != member.mon[..4] || mon.iter().all(|b| *b == 0) {
            return Err(PocketError::DifferentPokemon);
        }
        member.mon = mon;
        Ok(())
    }

    /// The order the PC page shows a Place's Pokémon in (crate::order).
    pub fn pc_order(&self) -> PcOrder {
        self.view.as_ref().and_then(|v| v.first()).and_then(|n| PcOrder::from_number(*n)).unwrap_or_default()
    }

    /// The player chose another order (it never moves anyone: crate::order).
    pub fn set_pc_order(&mut self, order: PcOrder) {
        if self.view.is_none() && order == PcOrder::Arrival {
            return; // (never sorted: the file stays as it was)
        }
        let view = self.view.get_or_insert_with(Vec::new);
        if view.is_empty() {
            view.push(0);
        }
        view[0] = order as u8;
    }

    /// Take a Pokémon in from an old save's PC, over the limit if need be (Q10).
    pub fn admit_from_old_pc(&mut self, mon: MonBytes, ctx: &Context) -> Result<MemberId, PocketError> {
        self.settle(ctx);
        let types = ctx.dex.read(&mon).map(|f| f.types);
        self.store.admit_from_old_pc(mon, types)
    }

    /// Take a Pokémon out of the store, to the party or to be released (Q7). If it was working,
    /// its seat is freed: what it earned up to now is in the record handed back (the whole pays
    /// of its time not paid yet too: crate::work::pay_out), and the station keeps its bin and its
    /// progress for the next worker. Refused (`NotReady`) while the context isn't ready
    /// ([`Context::ready`]) and it works or is owed a pay (a pay needs the dex and the level cap).
    pub fn take_out(&mut self, id: MemberId, ctx: &Context) -> Result<MonBytes, PocketError> {
        let member = self.store.member(id).ok_or(PocketError::NoSuchMember)?;
        if member.worked >= gains::PAY_SECONDS && !ctx.ready() {
            return Err(PocketError::NotReady);
        }
        self.settled_for(id, ctx)?;
        if let Some(island) = &mut self.island {
            island.free(id, ctx.catalog);
        }
        let mut member = self.store.remove(id).ok_or(PocketError::NoSuchMember)?;
        work::pay_out(&mut member, ctx);
        Ok(member.mon)
    }

    /// Swap a stored Pokémon with one from the party (Q7): `incoming` takes its place and the spot
    /// it stood on (never its job). Gives the newcomer's id and the outgoing record.
    pub fn swap(
        &mut self,
        id: MemberId,
        incoming: MonBytes,
        ctx: &Context,
    ) -> Result<(MemberId, MonBytes), PocketError> {
        let member = self.store.member(id).ok_or(PocketError::NoSuchMember)?;
        let (place, spot) = (member.place, member.spot);
        let out = self.take_out(id, ctx)?;
        Ok((self.store.push(incoming, place, spot), out))
    }

    /// Move a stored Pokémon to `place` (another needs room), standing at `spot`
    /// (crate::store::Store::move_to). Its job stays.
    pub fn move_to(
        &mut self,
        id: MemberId,
        place: PlaceId,
        spot: Option<Spot>,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        self.settle(ctx);
        self.store.move_to(id, place, spot)
    }

    /// Remember the spots the island gave stored Pokémon that had none (crate::store::Store::set_spots).
    pub fn set_spots(&mut self, spots: &[(MemberId, PlaceId, Spot)]) -> Result<(), PocketError> {
        self.store.set_spots(spots)
    }

    /// Two stored Pokémon of one place trade spots, each with where the island showed it (for one
    /// with no spot stored yet: crate::store::Store::trade_spots).
    pub fn trade_spots(
        &mut self,
        a: (MemberId, Option<Spot>),
        b: (MemberId, Option<Spot>),
    ) -> Result<(), PocketError> {
        self.store.trade_spots(a, b)
    }

    /// A stored Pokémon's record, to change it outside the rules (moves learned, evolution: the
    /// card after a level-up, Q19d). The island is run up to its clock first, so the past is
    /// worked with the Pokémon as it was and the change counts from now.
    /// Refused while the context isn't ready and the Pokémon has a job ([`Pocket::settled_for`]).
    pub fn mon_mut(&mut self, id: MemberId, ctx: &Context) -> Result<&mut MonBytes, PocketError> {
        self.settled_for(id, ctx)?;
        self.store.member_mut(id).map(|m| &mut m.mon).ok_or(PocketError::NoSuchMember)
    }

    /// The island run up to its clock before a change to `id`'s record or its jobs: refused
    /// (`NotReady`) while the context isn't ready ([`Context::ready`]) and `id` works on the island ([`Island::has_job`]:
    /// its work since the island was last run would be lost, and the EXP it earned with it:
    /// re-review R1). A Pokémon with no job goes ahead: what it changes then is only its
    /// island happiness while the engine's data loads (a moved or evolved Pokémon's living-place
    /// marks counted with its new place or types; one admitted meanwhile counted from before it
    /// came): a point at most per 10 minutes of a load that takes seconds, accepted (re-review 2,
    /// R2-2).
    fn settled_for(&mut self, id: MemberId, ctx: &Context) -> Result<(), PocketError> {
        let works = self.island.as_ref().is_some_and(|i| i.has_job(id));
        if works && !ctx.ready() {
            return Err(PocketError::NotReady);
        }
        self.settle(ctx);
        Ok(())
    }

    /// The player looked at what the Pokémon's level-ups brought (its card, its new moves): its
    /// "!" goes (Q19d). Refused for a Pokémon the store doesn't hold.
    pub fn seen(&mut self, id: MemberId) -> Result<(), PocketError> {
        self.store.member_mut(id).ok_or(PocketError::NoSuchMember)?.unseen_from = None;
        Ok(())
    }

    /// The Pokémon's bank is full at the cap: its card says "At the level cap" (Q19b).
    pub fn at_level_cap(&self, id: MemberId, ctx: &Context) -> bool {
        let Some(member) = self.store.member(id) else { return false };
        work::read_facts(member, ctx).is_some_and(|f| gains::at_level_cap(ctx.dex, &f, ctx.limits.cap()))
    }

    // ---- the island ----

    /// The island, settled up to its clock, for a change.
    /// Refused while the context isn't ready (`NotReady`: [`Context::ready`]): a change can't be
    /// put at the clock's time before the island has been run up to it.
    fn island_now(&mut self, ctx: &Context) -> Result<&mut Island, PocketError> {
        if self.island.is_none() {
            return Err(PocketError::IslandClosed);
        }
        if !ctx.ready() {
            return Err(PocketError::NotReady);
        }
        self.settle(ctx);
        self.island.as_mut().ok_or(PocketError::IslandClosed)
    }

    /// [`Pocket::island_now`] with the player's Materials beside it: for a change that pays (the
    /// Crates first, then the Materials: 1d).
    ///
    /// Rust note: two fields of `self` may be borrowed mutably at once when each is named on its
    /// own (`&mut self.island`, `&mut self.materials`); a method borrowing all of `self` couldn't.
    fn island_paying(&mut self, ctx: &Context) -> Result<(&mut Island, &mut Materials), PocketError> {
        self.island_now(ctx)?;
        let island = self.island.as_mut().ok_or(PocketError::IslandClosed)?;
        Ok((island, &mut self.materials))
    }

    // ---- clearing the land: crate::clearing ----

    /// Put a stored Pokémon to work at a station's seat (any Pokémon, any job: Q24). It leaves
    /// any other job (one at a time); the seat's last worker, if any, is handed back idle.
    pub fn assign(
        &mut self,
        id: MemberId,
        station: StationId,
        seat: usize,
        ctx: &Context,
    ) -> Result<Option<MemberId>, PocketError> {
        self.store.member(id).ok_or(PocketError::NoSuchMember)?;
        let island = self.island_now(ctx)?;
        let st = island.stations.get(usize::from(station)).ok_or(PocketError::NoSuchStation)?;
        if seat >= st.seats.len() {
            return Err(PocketError::NoSuchSeat);
        }
        island.free(id, ctx.catalog);
        let s = &mut island.station_mut(station)?.seats[seat];
        Ok(s.worker.replace(id))
    }

    /// Free a seat; gives who was in it.
    pub fn unassign(
        &mut self,
        station: StationId,
        seat: usize,
        ctx: &Context,
    ) -> Result<Option<MemberId>, PocketError> {
        let island = self.island_now(ctx)?;
        let s = island.station_mut(station)?.seats.get_mut(seat).ok_or(PocketError::NoSuchSeat)?;
        Ok(s.worker.take())
    }

    /// The speeding-up keeper (Celebi, 7.2 row 9) looks after `spot` from now on, or nothing
    /// (`None`): what it looked after before runs at its own speed again (the time until now was
    /// run first, at the old speeds). Refused: `CantSpeedUp` (no keeper in the catalog speeds
    /// things up, or a spot that can't be: no such station or machine, a crate), `Locked` (fewer
    /// badges than it comes with).
    pub fn speed_up(&mut self, spot: Option<KeeperSpot>, ctx: &Context) -> Result<(), PocketError> {
        let (keeper, _) = ctx.catalog.speeder().ok_or(PocketError::CantSpeedUp)?;
        if keeper.badges > ctx.limits.badges {
            return Err(PocketError::Locked);
        }
        let island = self.island_now(ctx)?;
        if spot.is_some_and(|s| !island.can_speed_up(s, ctx.catalog)) {
            return Err(PocketError::CantSpeedUp);
        }
        island.sped_up = spot;
        Ok(())
    }

    /// Plant a crop at a farm.
    pub fn plant(
        &mut self,
        station: StationId,
        crop: catalog::CropId,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        self.island_now(ctx)?.plant(station, crop, ctx.catalog)
    }

    /// Order `count` crafts at a bench (paid now: the Crates first, then the Materials).
    pub fn order(
        &mut self,
        station: StationId,
        recipe: RecipeId,
        count: u16,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        let (island, materials) = self.island_paying(ctx)?;
        island.order(station, recipe, count, ctx.catalog, materials)
    }

    /// Cancel a bench's orders (the materials of crafts not made come back).
    pub fn cancel_orders(&mut self, station: StationId, ctx: &Context) -> Result<(), PocketError> {
        self.island_now(ctx)?.cancel_orders(station, ctx.catalog)
    }

    /// Make one of a basic recipe by hand, at once, with nobody at the bench (§4), paid from the
    /// Crates, then the Materials; what it makes goes into the Crates (4c-3b, section 3 and Answer
    /// 5: one way into the Bag for the whole island). Gives what went in. Refused (nothing
    /// changed): `NoSuchRecipe`, `NotByHand`, `NoRoom` when the Crates have no room for it,
    /// `NotEnough`.
    pub fn craft_by_hand(&mut self, recipe: RecipeId, ctx: &Context) -> Result<Goods, PocketError> {
        let r = ctx.catalog.recipe(recipe).ok_or(PocketError::NoSuchRecipe)?;
        if !r.by_hand {
            return Err(PocketError::NotByHand);
        }
        let made = Goods { what: Thing::Item(r.item), count: r.count };
        let (island, materials) = self.island_paying(ctx)?;
        // (room asked before paying: what paying takes out of the Crates only makes more)
        if island.crates.room(made.what, &island.crate_space(ctx.catalog)) < made.count {
            return Err(PocketError::NoRoom);
        }
        island.pay(materials, &r.inputs, ctx.catalog)?;
        let left = island.crates.put(made.what, made.count, &island.crate_space(ctx.catalog));
        debug_assert_eq!(left, 0, "room was asked first");
        Ok(made)
    }

    /// Empty a farm's bin or a bench's tray into the Crates (4c-3b, 5: what doesn't fit stays).
    /// Gives what went in.
    pub fn collect(&mut self, station: StationId, ctx: &Context) -> Result<Vec<Goods>, PocketError> {
        self.island_now(ctx)?.collect(station, ctx.catalog)
    }

    /// The "isn't a good fit" heads-up was shown (D1); `never`: "Don't tell me again"
    /// ([`Store::fit_tip`] says whether it shows).
    pub fn fit_tip_seen(&mut self, never: bool) {
        self.store.fit_tip_seen(never);
    }

    /// Put materials in the player's Materials (dungeon drops, the Bag: 1c); gives back what
    /// didn't fit. No island needed: the Materials are the player's.
    pub fn add_material(&mut self, material: MaterialId, count: u16) -> u16 {
        self.materials.add(material, count)
    }

    /// Where each material of `cost` would come from (1d's build card: the Crates first, then
    /// the Materials; before the island opens, the Materials only): the rules' one split, which
    /// paying uses too.
    pub fn cost_from(&self, cost: &[(MaterialId, u16)]) -> Vec<crates::CostLine> {
        let none = Crates::default();
        let held = self.island.as_ref().map_or(&none, |i| &i.crates);
        crates::cost_from(held, &self.materials, cost)
    }

    /// The upgrades on offer now: enough badges, not built (Q13: any order within a step).
    pub fn offered<'c>(&self, ctx: &Context<'c>) -> Vec<&'c catalog::Upgrade> {
        let built = self.island.as_ref().map(|i| &i.built);
        ctx.catalog
            .upgrades
            .iter()
            .filter(|u| u.badges <= ctx.limits.badges && built.is_some_and(|b| !b.contains(&u.id)))
            .collect()
    }

    /// Build an upgrade (paid from the Crates, then the Materials; done at once: Q9.1). A machine, or a machine's
    /// second seat, needs `stat`.
    pub fn build(
        &mut self,
        upgrade: UpgradeId,
        stat: Option<Stat>,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        let u = ctx.catalog.upgrade(upgrade).ok_or(PocketError::NoSuchUpgrade)?;
        let (island, materials) = self.island_paying(ctx)?;
        if island.built.contains(&upgrade) {
            return Err(PocketError::AlreadyBuilt);
        }
        if u.badges > ctx.limits.badges {
            return Err(PocketError::Locked);
        }
        if !island.can_pay(materials, &u.cost) {
            return Err(PocketError::NotEnough);
        }
        island.apply(u.effect, stat)?;
        island.pay(materials, &u.cost, ctx.catalog)?;
        island.built.insert(upgrade);
        if let catalog::Effect::Space(by) = u.effect {
            self.store.grow(by);
        }
        Ok(())
    }

    // ---- decorations ----

    /// Everything placed on the island, in the order placed (an index here names one).
    pub fn decorations(&self) -> &[Decoration] {
        &self.decorations
    }

    /// Place a decoration (crate::decor's checks); its index in [`Pocket::decorations`].
    pub fn place_decoration(&mut self, d: Decoration) -> Result<usize, PocketError> {
        decor::check_new(&self.decorations, &d, self.store.places.len())?;
        self.decorations.push(d);
        Ok(self.decorations.len() - 1)
    }

    /// Pick decoration `index` up again (the later ones move down one).
    pub fn remove_decoration(&mut self, index: usize) -> Result<Decoration, PocketError> {
        if index >= self.decorations.len() {
            return Err(PocketError::NoSuchDecoration);
        }
        Ok(self.decorations.remove(index))
    }

    // ---- the file ----

    /// The store's own file (crate::file).
    pub fn save(&self) -> Vec<u8> {
        file::encode(self)
    }

    /// Read the store's file (crate::file); the island's clock then waits for
    /// [`Pocket::resume`].
    pub fn load(bytes: &[u8]) -> Result<Pocket, FileError> {
        file::decode(bytes)
    }

    pub(crate) fn from_parts(parts: file::Parts) -> Pocket {
        let file::Parts { store, island, materials, decorations, rng, generation, trainer, kept, view } =
            parts;
        Pocket {
            store,
            island,
            materials,
            decorations,
            rng,
            generation,
            trainer,
            kept,
            view,
            report: Report::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dex that reads nothing (the numbering needs no Pokémon).
    pub(crate) struct Blank;
    impl Dex for Blank {
        fn read(&self, _: &MonBytes) -> Option<MonFacts> {
            None
        }
        fn write(&self, _: &mut MonBytes, _: &MonFacts) {}
        fn exp_at(&self, _: u16, _: u8, _: u8) -> u32 {
            0
        }
        fn bank_unit(&self) -> u32 {
            1
        }
    }

    #[test]
    fn the_next_machine_number_never_wraps() {
        let (catalog, land) = (Catalog::stand_in(), LandPlan::stand_in());
        let limits = Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true };
        let ctx = Context { catalog: &catalog, dex: &Blank, limits, plan: &land };
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        p.add_material(catalog::WOOD, 30);
        let island = p.island.as_mut().unwrap();
        island.next_machine = u16::MAX;
        assert_eq!(p.place_machine(catalog::SAWMILL, (12, 12), 0, &ctx), Err(PocketError::TooMany));
        p.island.as_mut().unwrap().next_machine = u16::MAX - 1;
        assert_eq!(p.place_machine(catalog::SAWMILL, (12, 12), 0, &ctx), Ok(u16::MAX - 1));
        assert_eq!(p.island().unwrap().next_machine, u16::MAX, "and the next is the last");
    }
}
