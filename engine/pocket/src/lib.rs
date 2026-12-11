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
pub mod clock;
pub mod file;
pub mod gains;
pub mod growth;
pub mod island;
pub mod mon;
pub mod rng;
pub mod store;
pub mod types;
pub mod work;

use std::collections::{BTreeMap, BTreeSet};

pub use catalog::{Catalog, Goods, Thing};
pub use clock::{Clock, Play};
pub use file::FileError;
pub use island::{Island, StationId};
pub use mon::{Dex, MonBytes, MonFacts};
pub use store::{MemberId, PlaceId, Store};
pub use types::{Job, Stat, Type};
pub use work::JobDone;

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
}

impl Limits {
    /// The level cap as the rules use it (0 = none = 100: crate::gains::level_cap).
    pub fn cap(self) -> u8 {
        gains::level_cap(self.level_cap)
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
    /// The pouch doesn't hold enough.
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
    pub(crate) rng: Rng,
    /// The file's generation number: the app raises it at each save, and our save block keeps a
    /// copy, so a file that doesn't match its `.sav` is found at load (§6.0).
    pub generation: u32,
    /// Optional sections of the file this version doesn't know (a newer Duotone's), kept as they
    /// were and written back unchanged (crate::file).
    pub(crate) kept: Vec<(u16, Vec<u8>)>,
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
            kept: Vec::new(),
            rng: Rng(RNG_START),
            generation: 0,
            report: Report::default(),
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn island(&self) -> Option<&Island> {
        self.island.as_ref()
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
    pub fn settle(&mut self, ctx: &Context) {
        if let Some(island) = &mut self.island {
            work::settle(&mut self.store, island, &mut self.rng, &mut self.report, ctx);
        }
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

    /// Take a Pokémon in from an old save's PC, over the limit if need be (Q10).
    pub fn admit_from_old_pc(&mut self, mon: MonBytes, ctx: &Context) -> Result<MemberId, PocketError> {
        self.settle(ctx);
        let types = ctx.dex.read(&mon).map(|f| f.types);
        self.store.admit_from_old_pc(mon, types)
    }

    /// Take a Pokémon out of the store, to the party or to be released (Q7). If it was working,
    /// its seat is freed: what it earned up to now is in the record handed back, and the
    /// station keeps its bin and its progress for the next worker.
    pub fn take_out(&mut self, id: MemberId, ctx: &Context) -> Result<MonBytes, PocketError> {
        self.store.member(id).ok_or(PocketError::NoSuchMember)?;
        self.settle(ctx);
        if let Some(island) = &mut self.island {
            island.free(id);
        }
        let member = self.store.remove(id).ok_or(PocketError::NoSuchMember)?;
        Ok(member.mon)
    }

    /// Swap a stored Pokémon with one from the party (Q7): `incoming` takes its place (and
    /// never its job). Gives the newcomer's id and the outgoing record.
    pub fn swap(
        &mut self,
        id: MemberId,
        incoming: MonBytes,
        ctx: &Context,
    ) -> Result<(MemberId, MonBytes), PocketError> {
        let place = self.store.member(id).ok_or(PocketError::NoSuchMember)?.place;
        let out = self.take_out(id, ctx)?;
        Ok((self.store.push(incoming, place), out))
    }

    /// Move a stored Pokémon to another place with room (its job stays).
    pub fn move_to(&mut self, id: MemberId, place: PlaceId, ctx: &Context) -> Result<(), PocketError> {
        self.settle(ctx);
        self.store.move_to(id, place)
    }

    /// A stored Pokémon's record, to change it outside the rules (moves learned, evolution: the
    /// card after a level-up, Q19d). The island is run up to its clock first, so the past is
    /// worked with the Pokémon as it was and the change counts from now.
    pub fn mon_mut(&mut self, id: MemberId, ctx: &Context) -> Option<&mut MonBytes> {
        self.settle(ctx);
        self.store.member_mut(id).map(|m| &mut m.mon)
    }

    /// The player looked at the Pokémon's card: its "!" goes (Q19d).
    pub fn seen(&mut self, id: MemberId) {
        if let Some(m) = self.store.member_mut(id) {
            m.unseen_from = None;
        }
    }

    /// The Pokémon's bank is full at the cap: its card says "At the level cap" (Q19b).
    pub fn at_level_cap(&self, id: MemberId, ctx: &Context) -> bool {
        let Some(member) = self.store.member(id) else { return false };
        let facts = ctx.dex.read(&member.mon).map(|mut f| {
            f.banked += u32::from(member.bank_rest);
            f
        });
        facts.is_some_and(|f| gains::at_level_cap(ctx.dex, &f, ctx.limits.cap()))
    }

    // ---- the island ----

    /// The island, settled up to its clock, for a change.
    fn island_now(&mut self, ctx: &Context) -> Result<&mut Island, PocketError> {
        self.settle(ctx);
        self.island.as_mut().ok_or(PocketError::IslandClosed)
    }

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
        island.free(id);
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

    /// Plant a crop at a farm.
    pub fn plant(
        &mut self,
        station: StationId,
        crop: catalog::CropId,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        self.island_now(ctx)?.plant(station, crop, ctx.catalog)
    }

    /// Order `count` crafts at a bench (paid now from the pouch).
    pub fn order(
        &mut self,
        station: StationId,
        recipe: RecipeId,
        count: u16,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        self.island_now(ctx)?.order(station, recipe, count, ctx.catalog)
    }

    /// Cancel a bench's orders (the materials of crafts not made come back).
    pub fn cancel_orders(&mut self, station: StationId, ctx: &Context) -> Result<(), PocketError> {
        self.island_now(ctx)?.cancel_orders(station)
    }

    /// Make one of a basic recipe by hand, at once, with nobody at the bench (§4).
    pub fn craft_by_hand(&mut self, recipe: RecipeId, ctx: &Context) -> Result<Goods, PocketError> {
        let r = ctx.catalog.recipe(recipe).ok_or(PocketError::NoSuchRecipe)?;
        if !r.by_hand {
            return Err(PocketError::NotByHand);
        }
        self.island_now(ctx)?.pay(&r.inputs)?;
        Ok(Goods { what: Thing::Item(r.item), count: r.count })
    }

    /// Empty a farm's bin, a mine's cart or a bench's tray: materials go to the pouch, bag items
    /// are handed back for the bag.
    pub fn collect(&mut self, station: StationId, ctx: &Context) -> Result<Vec<Goods>, PocketError> {
        self.island_now(ctx)?.collect(station)
    }

    /// Put materials in the pouch (dungeon drops); gives back what didn't fit.
    pub fn add_material(&mut self, material: MaterialId, count: u16) -> Result<u16, PocketError> {
        Ok(self.island.as_mut().ok_or(PocketError::IslandClosed)?.add_material(material, count))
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

    /// Build an upgrade (paid from the pouch, done at once: Q9.1). A machine, or a machine's
    /// second seat, needs `stat`.
    pub fn build(
        &mut self,
        upgrade: UpgradeId,
        stat: Option<Stat>,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        let u = ctx.catalog.upgrade(upgrade).ok_or(PocketError::NoSuchUpgrade)?;
        let island = self.island_now(ctx)?;
        if island.built.contains(&upgrade) {
            return Err(PocketError::AlreadyBuilt);
        }
        if u.badges > ctx.limits.badges {
            return Err(PocketError::Locked);
        }
        if !island.can_pay(&u.cost) {
            return Err(PocketError::NotEnough);
        }
        island.apply(u.effect, stat)?;
        island.pay(&u.cost)?;
        island.built.insert(upgrade);
        if let catalog::Effect::Space(by) = u.effect {
            self.store.grow(by);
        }
        Ok(())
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

    pub(crate) fn from_parts(
        store: Store,
        island: Option<Island>,
        rng: Rng,
        generation: u32,
        kept: Vec<(u16, Vec<u8>)>,
    ) -> Pocket {
        Pocket { store, island, rng, generation, kept, report: Report::default() }
    }
}
