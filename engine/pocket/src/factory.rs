//! The island's factory (docs/POCKET_DIMENSION.md "Plan: piece 4c-2"; grill G1, G2, G6, G7, G9):
//! **machines** the player places on cleared land, each turning its inputs into its outputs
//! batch by batch, and **routes** along which a Pokémon carries one thing (or any of a group) from
//! one end to another: a machine's output box, the Crates (at the house or at a crate: 4c-3b, the
//! linked Crates, crate::crates), a machine's input box.
//!
//! What a machine is and does is the catalog's ([`crate::catalog::MachineDef`]); here are the
//! placed ones, their boxes and the routes. Time is crate::work's: a machine's batch and a
//! route's legs are jobs it runs with the stations and the clearings, so a minute live and a day
//! away give the same island.
//!
//! **Where things stand** is checked here only as far as the rules know the land: a machine
//! stands on cleared tiles of the land, never over another machine. Where the house, the stations
//! and the decorations stand is the view's (their footprints come from the game's models): the
//! app asks the island before it asks the store.

use std::collections::BTreeMap;

use crate::catalog::{Catalog, Group, MachineDef, MachineKind, MachineStep, Thing, Want, Works};
use crate::crates::Holder;
use crate::land::{Cleared, Land, NodeSize, Rect, Tile};
use crate::mon::MonFacts;
use crate::stars::stars;
use crate::store::MemberId;
use crate::types::Type;

/// A placed machine's number (never reused: routes and the file name it).
pub type MachineId = u16;
/// A route's number (never reused).
pub type RouteId = u16;

/// At most this many machines on the island built by the player (`place_machine` refuses more),
/// nodes found (`Island::room_for_node` guards clearing a node's tile; `LandPlan::new` refuses a
/// land hiding more; the built-in land hides 83), and routes (`add_route` refuses more). They bound
/// the file: its count of machines is one byte (128 + 127 = 255).
pub const MACHINES_MAX: usize = 128;
pub const NODES_MAX: usize = 127;
pub const ROUTES_MAX: usize = 128;

/// A machine standing on the land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Machine {
    pub id: MachineId,
    pub kind: MachineKind,
    /// Its north-west tile on the land.
    pub tile: Tile,
    /// Quarter turns (0–3): an odd turn swaps its tiles across and deep.
    pub turn: u8,
    /// What waits to be used (each input at most its kind's `holds`: a group's members counted
    /// together), and what it has made (each thing at most `holds`; a plant: its ripe fruit).
    pub input: BTreeMap<Thing, u16>,
    pub output: BTreeMap<Thing, u16>,
    /// How far its batch is (one-unit seconds: crate::work). A batch has taken its inputs when it
    /// started: `started` says one is under way.
    pub progress: u32,
    pub started: bool,
    /// What the batch under way took (4c-3b: which of a group's members), given back when the
    /// machine is picked up mid-batch; empty with no batch.
    pub took: BTreeMap<Thing, u16>,
    /// The Pokémon working it (`None`: it runs alone, slowly: G7).
    pub worker: Option<MemberId>,
    /// A node's size, kept from when it was found (the ore piece, F8: small for everything else).
    pub node_size: NodeSize,
    /// The building standing over this node, if any (the ore piece, F10: the Mine over an ore
    /// stone; the catalog's [`crate::catalog::Role::Building`]). How the two relate: **one
    /// machine, the node, with a building on it** (not a second machine wrapping it), so the stone's number,
    /// its boxes, its worker and its routes stay as they are when a Mine is built or picked up;
    /// the building only changes how the node runs ([`Working`]).
    pub building: Option<MachineKind>,
    /// How many of its upgrades are built ([`MachineDef::steps`] of what runs it: the building's
    /// when there is one; picking the building up starts it again at 0).
    pub step: u8,
}

impl Machine {
    /// A machine of `kind` with its north-west tile at `tile`, turned `turn`: empty boxes, no
    /// batch, nobody working it, small, nothing built over it.
    pub fn new(id: MachineId, kind: MachineKind, tile: Tile, turn: u8) -> Machine {
        Machine {
            id,
            kind,
            tile,
            turn,
            input: BTreeMap::new(),
            output: BTreeMap::new(),
            progress: 0,
            started: false,
            took: BTreeMap::new(),
            worker: None,
            node_size: NodeSize::Small,
            building: None,
            step: 0,
        }
    }

    /// The batch can start: it runs batches (not a crate), its inputs are here and its output box
    /// has room for what it makes.
    pub fn can_start(&self, w: &Working) -> bool {
        let has = |k: usize| u32::from(w.inputs()[k].1) <= self.held_for(w, k);
        // (only what has Works runs batches: a crate holds things, a plant ripens by itself)
        w.own.works().is_some() && (0..w.inputs().len()).all(has) && !self.output_full(w)
    }

    /// How many its input box holds for input `k` (a group's members together).
    pub fn held_for(&self, w: &Working, k: usize) -> u32 {
        let want = w.inputs()[k].0;
        self.input.iter().filter(|(t, _)| w.matches(want, **t)).map(|(_, &n)| u32::from(n)).sum()
    }

    /// Its output box has no room for another batch (G8: a full output stops it).
    pub fn output_full(&self, w: &Working) -> bool {
        !w.outputs().all(|(m, n)| self.output.get(&m).copied().unwrap_or(0).saturating_add(n) <= w.holds())
    }

    /// Takes a batch's inputs (call only when [`Machine::can_start`]): a group's members in the
    /// group's order.
    pub(crate) fn start(&mut self, w: &Working) {
        for &(want, n) in w.inputs() {
            let mut left = n;
            for thing in w.things(want) {
                let have = self.input.get(&thing).copied().unwrap_or(0);
                let took = have.min(left);
                take(&mut self.input, thing, took);
                if took > 0 {
                    *self.took.entry(thing).or_insert(0) += took;
                }
                left -= took;
            }
        }
        self.started = true;
    }

    /// The batch is done: its outputs into the output box.
    pub(crate) fn finish(&mut self, w: &Working) {
        for (m, n) in w.outputs() {
            *self.output.entry(m).or_insert(0) += n;
        }
        self.progress = 0;
        self.started = false;
        self.took.clear();
    }

    /// Room in its input box for `thing` (0: it doesn't take it): what the input taking it holds
    /// (a group's members together) under `holds`.
    pub fn room_for(&self, w: &Working, thing: Thing) -> u16 {
        let Some(k) = w.inputs().iter().position(|&(want, _)| w.matches(want, thing)) else { return 0 };
        (u32::from(w.holds()).saturating_sub(self.held_for(w, k))).min(u32::from(u16::MAX)) as u16
    }
}

/// How a placed machine works now, decided in one place (the ore piece): its own kind's numbers,
/// or, for a node with a building over it, the building's at the step its upgrades reached (its
/// speeds, its box, who works it best and its tiles), while what a batch takes and gives stays
/// the node's, times the node's size (F8).
///
/// Rust note: `'c` is the catalog's lifetime: a `Working` only borrows the catalog's machines.
#[derive(Debug, Clone, Copy)]
pub struct Working<'c> {
    /// The machine's own kind (the node, for one with a building over it).
    pub own: &'c MachineDef,
    /// The catalog's groups (an input "any Apricorn").
    groups: &'c [Group],
    /// The building over it, if any (one the catalog doesn't know is left out: the node runs).
    pub building: Option<&'c MachineDef>,
    /// The last upgrade built of what runs it (`None`: none).
    step: Option<&'c MachineStep>,
    size: NodeSize,
    tile: Tile,
    turn: u8,
}

impl<'c> Working<'c> {
    /// How `m` works with `catalog`'s machines (`None`: a kind the catalog doesn't know).
    pub fn of(m: &Machine, catalog: &'c Catalog) -> Option<Working<'c>> {
        let own = catalog.machine(m.kind)?;
        let building = m.building.and_then(|b| catalog.machine(b)).filter(|b| b.over() == Some(m.kind));
        let runs = building.unwrap_or(own);
        // (a step past the data's, from a later catalog: the last there is)
        let step =
            usize::from(m.step).checked_sub(1).and_then(|k| runs.steps().get(k).or(runs.steps().last()));
        Some(Working {
            own,
            groups: &catalog.groups,
            building,
            step,
            size: m.node_size,
            tile: m.tile,
            turn: m.turn,
        })
    }

    /// What runs it: the building, else its own kind.
    pub fn runs(&self) -> &'c MachineDef {
        self.building.unwrap_or(self.own)
    }

    /// The tiles it stands on: its own kind's from its tile, turned; a building's centred on the
    /// node's tile (`None`: it would go off the land's north or west edge).
    pub fn rect(&self) -> Option<Rect> {
        match self.building {
            None => Some(footprint(self.tile, self.own.size, self.turn)),
            Some(b) => centred(self.tile, b.size),
        }
    }

    /// How what runs it runs batches (`None`: a crate or a plant, which never run).
    fn works(&self) -> Option<&'c Works> {
        self.runs().works()
    }

    /// Island seconds a batch takes at speed 1 (0: it never runs).
    pub fn seconds(&self) -> u32 {
        self.works().map_or(0, |w| w.seconds)
    }

    /// Its speeds alone and worked (before stars: [`machine_rate`]).
    pub fn rate_alone(&self) -> u32 {
        self.step.map_or(self.works().map_or(0, |w| w.rate_alone), |s| s.rate_alone)
    }

    pub fn rate_worked(&self) -> u32 {
        self.step.map_or(self.works().map_or(0, |w| w.rate_worked), |s| s.rate_worked)
    }

    /// Its boxes hold this many of each material.
    pub fn holds(&self) -> u16 {
        self.step.map_or(self.works().map_or(0, |w| w.holds), |s| s.holds)
    }

    /// A worker can be set to it now: it takes one at all (never a crate or a plant: 4c-3b) and
    /// its own kind's badges are won ([`crate::Limits::unlocks`]; a building over a node doesn't
    /// change that). The one rule [`crate::Pocket::work_machine`] refuses by and the app's cards
    /// offer Pokémon by (a machine's [`crate::clearing::ClearTask::takes_workers`]).
    pub fn takes_workers(&self, limits: crate::Limits) -> bool {
        self.own.takes_a_worker() && limits.unlocks(self.own)
    }

    /// A node with no building over it: worked by hand, runs only while worked. The one rule the
    /// app's cards (Node, not Machine) and the Recommend panel (`"node"`) both go by.
    pub fn is_worked_by_hand(&self) -> bool {
        self.own.is_node() && self.building.is_none()
    }

    /// Who works it best, and the moves that help.
    pub fn fitting(&self) -> &'c [Type] {
        self.works().map_or(&[], |w| &w.fitting)
    }

    pub fn moves(&self) -> &'c [u16] {
        self.works().map_or(&[], |w| &w.moves)
    }

    /// A batch's inputs (its own kind's).
    pub fn inputs(&self) -> &'c [(Want, u16)] {
        self.own.inputs()
    }

    /// `thing` is what `want` asks for.
    pub fn matches(&self, want: Want, thing: Thing) -> bool {
        want.matches(thing, self.groups)
    }

    /// The things `want` may be, in order.
    pub fn things(&self, want: Want) -> Vec<Thing> {
        want.things(self.groups)
    }

    /// A batch's outputs: its own kind's, times a node's size.
    pub fn outputs(&self) -> impl Iterator<Item = (Thing, u16)> + 'c {
        self.own.batch(self.size)
    }

    /// A plant: it ripens by itself, free Pokémon pick it (crate::picking).
    pub fn is_plant(&self) -> bool {
        self.own.is_plant()
    }

    /// The badges it needs to be worked (its own kind's: a node found early waits).
    pub fn badges(&self) -> u8 {
        self.own.badges
    }

    /// The next upgrade of what runs it, if any is left.
    pub fn next_step(&self, built: u8) -> Option<&'c MachineStep> {
        self.runs().steps().get(usize::from(built))
    }
}

/// The tiles of something `size` big centred on `tile` (an odd size each way: a building over a
/// node). `None` when it would go off the land's north or west edge.
pub fn centred(tile: Tile, size: (u16, u16)) -> Option<Rect> {
    let at = (tile.0.checked_sub(size.0 / 2)?, tile.1.checked_sub(size.1 / 2)?);
    Some(Rect { at, size })
}

/// The tiles from `tile`, `size` turned `turn` quarter turns.
pub fn footprint(tile: Tile, size: (u16, u16), turn: u8) -> Rect {
    let size = if turn % 2 == 1 { (size.1, size.0) } else { size };
    Rect { at: tile, size }
}

/// Every tile of `r` is cleared land: on the land, nothing covering it.
pub fn on_cleared_land(r: Rect, land: &Land, cleared: &Cleared) -> bool {
    (r.at.1..r.at.1.saturating_add(r.size.1))
        .all(|z| (r.at.0..r.at.0.saturating_add(r.size.0)).all(|x| cleared.is_clear(land, (x, z))))
}

/// Takes `n` of `m` from a box (call only when it holds that many); an emptied line goes.
pub(crate) fn take(boxed: &mut BTreeMap<Thing, u16>, m: Thing, n: u16) {
    if let Some(have) = boxed.get_mut(&m) {
        *have -= n.min(*have);
        if *have == 0 {
            boxed.remove(&m);
        }
    }
}

/// How fast a machine runs (one-unit seconds a second): its `rate_alone` with nobody (1 for a
/// machine, G7; 0 for a node, G5; a building's over a node), `rate_worked + 2 × stars` with a
/// worker (a Pokémon that doesn't fit adds no stars).
pub fn machine_rate(w: &Working, worker: Option<&MonFacts>) -> u32 {
    match worker {
        None => w.rate_alone(),
        Some(f) => w.rate_worked() + 2 * u32::from(stars(f, w.fitting(), w.moves())),
    }
}

/// One end of a route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum End {
    /// The Crates (4c-3b; the pouch before), at one of their holders: linked, so a route to or
    /// from any holder puts into or takes from all of them; only the walk is to this one (the
    /// house's door, a crate's tile: 4c-3b, 3 and 4).
    Crates(Holder),
    /// A machine: its output box at a route's start, its input box at its end.
    Machine(MachineId),
}

impl End {
    /// The Crates at the house's door (every route's end before 4c-3b's crates).
    pub const HOUSE: End = End::Crates(Holder::House);
}

/// Where a route's carrier is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Leg {
    /// At the route's start, waiting for something to carry (and room at its end).
    #[default]
    AtStart,
    /// On its way to the end with its load.
    Going,
    /// On its way back.
    Returning,
}

/// Where a route's carrier is, as the player sees it: [`Leg`] with "arrived and waiting for room
/// at the end" told apart from "on its way" (review R2: decided here, once).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    AtStart,
    Going,
    /// At the end with its load, waiting for room there.
    AtEnd,
    Returning,
}

/// A route: a carrier takes what `want` asks (one thing, or any of a group: 4c-3b) from `from` to
/// `to`, and walks back (G2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub id: RouteId,
    pub from: End,
    pub to: End,
    pub want: Want,
    /// The Pokémon carrying (`None`: stopped; what it held went back to the Crates).
    pub carrier: Option<MemberId>,
    /// What it carries now, and how many (one thing a trip, even for a group: `held` is `None`
    /// while `hand` is 0).
    pub held: Option<Thing>,
    pub hand: u16,
    pub leg: Leg,
    /// How far along its leg (island seconds: a carrier walks at one tile a `walk_seconds`).
    pub progress: u32,
}

impl Route {
    /// Where its carrier is, a leg taking `need` seconds (`leg_seconds` for this carrier).
    pub fn stage(&self, need: u32) -> Stage {
        match self.leg {
            Leg::AtStart => Stage::AtStart,
            Leg::Going if self.progress >= need => Stage::AtEnd,
            Leg::Going => Stage::Going,
            Leg::Returning => Stage::Returning,
        }
    }
}

/// A carrier's load: the catalog's, plus one a star for carrying.
pub fn load(catalog: &Catalog, carrier: &MonFacts) -> u16 {
    catalog.carry.load + u16::from(stars(carrier, &catalog.carry.fitting, &catalog.carry.moves))
}

/// A carrier that flies along its routes (a Flying type: faster, [`leg_seconds`]).
pub fn flies(carrier: &MonFacts) -> bool {
    carrier.types.contains(&Type::FLYING)
}

/// Seconds a carrier takes to walk `tiles` tiles (one that [`flies`]: faster).
pub fn leg_seconds(catalog: &Catalog, carrier: &MonFacts, tiles: u32) -> u32 {
    let per = if flies(carrier) { catalog.carry.fly_seconds } else { catalog.carry.walk_seconds };
    (tiles.max(1)) * per
}

/// Where an end is on the land (the middle of its tiles; the house: its door, the plan's `home`),
/// `None` for a machine that isn't there.
pub fn end_tile(end: End, machines: &[Machine], catalog: &Catalog, land: &Land) -> Option<(u32, u32)> {
    match end {
        End::Crates(Holder::House) => Some((u32::from(land.home().0), u32::from(land.home().1))),
        End::Machine(id) | End::Crates(Holder::Crate(id)) => {
            let m = machines.iter().find(|m| m.id == id)?;
            let r = Working::of(m, catalog)?.rect()?;
            Some((u32::from(r.at.0) + u32::from(r.size.0) / 2, u32::from(r.at.1) + u32::from(r.size.1) / 2))
        }
    }
}

/// Tiles between two ends, along the grid (`None`: an end isn't there).
pub fn distance(a: End, b: End, machines: &[Machine], catalog: &Catalog, land: &Land) -> Option<u32> {
    let (ax, az) = end_tile(a, machines, catalog, land)?;
    let (bx, bz) = end_tile(b, machines, catalog, land)?;
    Some(ax.abs_diff(bx) + az.abs_diff(bz))
}

/// The Crates' ends a route to or from `end` may have, each with its walk from `end` in tiles
/// ([`distance`]): the house first, then each crate nearest first (by id among equals). The
/// "Bring it from where?" and "Send it where?" lists: the rules measure, the app only words it
/// (review of 4c-3b branch 1, finding 4c). Empty when `end` isn't there.
pub fn crate_ends(end: End, machines: &[Machine], catalog: &Catalog, land: &Land) -> Vec<(Holder, u32)> {
    let Some(house) = distance(end, End::HOUSE, machines, catalog, land) else { return Vec::new() };
    let mut crates: Vec<(Holder, u32)> = machines
        .iter()
        .filter(|m| catalog.machine(m.kind).is_some_and(|d| d.crate_kinds().is_some()))
        .filter_map(|m| {
            let holder = Holder::Crate(m.id);
            Some((holder, distance(end, End::Crates(holder), machines, catalog, land)?))
        })
        .collect();
    crates.sort_by_key(|&(h, tiles)| (tiles, h));
    std::iter::once((Holder::House, house)).chain(crates).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(tile: Tile, turn: u8) -> Machine {
        Machine::new(1, crate::catalog::SAWMILL, tile, turn)
    }

    #[test]
    fn a_turn_swaps_its_tiles() {
        assert_eq!(footprint((3, 4), (2, 3), 0), Rect { at: (3, 4), size: (2, 3) });
        assert_eq!(footprint((3, 4), (2, 3), 1), Rect { at: (3, 4), size: (3, 2) });
    }

    #[test]
    fn a_batch_needs_its_inputs_and_room_for_its_outputs() {
        let catalog = Catalog::stand_in();
        let mut m = machine((0, 0), 0);
        let def = Working::of(&m, &catalog).unwrap();
        assert!(!m.can_start(&def), "no wood");
        m.input.insert(Thing::Material(crate::catalog::WOOD), 2);
        assert!(m.can_start(&def));
        m.output.insert(Thing::Material(crate::catalog::PLANKS), def.holds());
        assert!(!m.can_start(&def), "its output box is full");
        m.output.clear();
        m.start(&def);
        assert!(m.input.is_empty() && m.started, "the wood taken at the start");
        m.finish(&def);
        assert_eq!(m.output.get(&Thing::Material(crate::catalog::PLANKS)), Some(&1));
        assert_eq!(m.room_for(&def, Thing::Material(crate::catalog::WOOD)), def.holds());
        assert_eq!(m.room_for(&def, Thing::Material(crate::catalog::STONE)), 0, "it takes no stone");
    }

    #[test]
    fn ends_are_measured_along_the_grid() {
        let plan = crate::LandPlan::stand_in();
        let land = plan.fresh_land();
        let catalog = Catalog::stand_in();
        let machines = vec![machine((20, 20), 0)];
        // the sawmill's middle (21, 21); home (12, 16)
        assert_eq!(distance(End::Machine(1), End::HOUSE, &machines, &catalog, &land), Some(9 + 5));
        assert_eq!(distance(End::Machine(2), End::HOUSE, &machines, &catalog, &land), None);
        // two crates: the nearer first, measured from the machines' middles as the walk is
        let mut with = machines.clone();
        with.push(Machine::new(5, crate::catalog::WOODEN_CRATE, (30, 21), 0));
        with.push(Machine::new(6, crate::catalog::WOODEN_CRATE, (23, 21), 0));
        assert_eq!(
            crate_ends(End::Machine(1), &with, &catalog, &land),
            vec![(Holder::House, 14), (Holder::Crate(6), 2), (Holder::Crate(5), 9)]
        );
        assert!(crate_ends(End::Machine(2), &with, &catalog, &land).is_empty());
    }

    #[test]
    fn a_building_runs_its_node_and_a_batch_gives_the_nodes_size() {
        use crate::catalog::{IRON_ORE, MINE, ORE_VEIN};
        let catalog = Catalog::stand_in();
        let mut stone = Machine { node_size: NodeSize::Large, ..Machine::new(1, ORE_VEIN, (10, 10), 0) };
        let bare = Working::of(&stone, &catalog).unwrap();
        assert_eq!((bare.rate_alone(), bare.rect()), (0, Some(Rect { at: (10, 10), size: (1, 1) })));
        assert_eq!(
            bare.outputs().collect::<Vec<_>>(),
            [(Thing::Material(IRON_ORE), 3)],
            "a large stone: three a batch"
        );
        stone.building = Some(MINE);
        let mine = Working::of(&stone, &catalog).unwrap();
        assert_eq!(mine.rect(), Some(Rect { at: (9, 9), size: (3, 3) }), "centred on the stone");
        assert_eq!((mine.rate_alone(), mine.rate_worked(), mine.holds()), (1, 3, 20));
        assert_eq!(mine.outputs().collect::<Vec<_>>(), [(Thing::Material(IRON_ORE), 3)], "the stone's batch");
        stone.step = 2;
        let up = Working::of(&stone, &catalog).unwrap();
        assert_eq!((up.rate_alone(), up.holds()), (2, 40));
        stone.step = 9;
        assert_eq!(Working::of(&stone, &catalog).unwrap().rate_alone(), 3, "past the data: the last step");
        // a building at the land's edge would go off it
        assert_eq!(centred((0, 5), (3, 3)), None);
        // one that doesn't stand on this kind is left out
        stone.building = Some(crate::catalog::SAWMILL);
        assert!(Working::of(&stone, &catalog).unwrap().building.is_none());
    }
}
