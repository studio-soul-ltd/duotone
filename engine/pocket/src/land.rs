//! The island's land (docs/POCKET_DIMENSION.md "Plan: piece 4c-1"; grill G3, G4): one tile grid
//! the size of the whole island, each Place an **area** of it, and most of it under **obstacles**
//! (trees, rocks, boulders, stumps) that Pokémon clear before anything stands there.
//!
//! Three things, kept apart:
//! - The **plan** ([`LandPlan`]): the land's layout (size, areas, start, home) and the recipe
//!   (seed, densities, edits, nodes) that rolls a forest. It answers no question about a tile.
//! - The **forest** ([`Forest`], `land/forest.rs`): what stands on every tile, rolled once from a
//!   plan ([`LandPlan::new`]).
//! - The **land** ([`Land`]): a plan with a forest. **Which tile holds what** is decided there and
//!   nowhere else ([`Land::obstacle_at`], [`Land::node_at`], [`Land::node_size_at`]), for the
//!   rules and the island's view alike, so they can't disagree.
//!
//! **Each island keeps its own forest** (F19): the forest an island was first run with is
//! written into its store file (crate::file's `0x0019 forest`), and its land is always the plan
//! with that forest (`Island::land`), so a change to the plan's numbers changes only islands made
//! after it. A new island's land is [`LandPlan::fresh_land`]. What has been cleared is the
//! island's own ([`Cleared`], kept in the store's file).
//!
//! The plan is data (`src/pocket/island_land.json`, edited in Map Studio): the app parses it
//! (`duo-pocket-data`'s land) and passes it in [`crate::Context`]; this crate reads no files.

mod forest;

pub use forest::{Cover, Forest};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::catalog::MachineKind;
use crate::types::PlaceKind;

/// A tile of the land: x across, z deep, from its north-west corner.
pub type Tile = (u16, u16);

/// What covers a tile (G4). The number is the file's and the plan's (append-only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Obstacle {
    Tree = 0,
    Rock = 1,
    /// A big rock: a badge first.
    Boulder = 2,
    /// An old stump: a later badge first.
    Stump = 3,
    /// A small ore rock (the ore piece, F14): broken once for a little ore and stone.
    OreRock = 4,
}

impl Obstacle {
    pub const ALL: [Obstacle; 5] =
        [Obstacle::Tree, Obstacle::Rock, Obstacle::Boulder, Obstacle::Stump, Obstacle::OreRock];

    pub fn from_id(id: u8) -> Option<Obstacle> {
        Obstacle::ALL.get(usize::from(id)).copied()
    }

    /// Its name in the plan's file and the C API.
    pub fn key(self) -> &'static str {
        match self {
            Obstacle::Tree => "tree",
            Obstacle::Rock => "rock",
            Obstacle::Boulder => "boulder",
            Obstacle::Stump => "stump",
            Obstacle::OreRock => "ore_rock",
        }
    }

    pub fn from_key(key: &str) -> Option<Obstacle> {
        Obstacle::ALL.into_iter().find(|o| o.key() == key)
    }
}

/// How big a node is (the ore piece, F8): what a batch gives is its kind's outputs times
/// [`NodeSize::times`] (1 / 2 / 3), and the view spreads its look over that many tiles round it.
/// The land rolls it ([`Land::node_size_at`]); a found node keeps the size it was found with
/// (crate::factory::Machine::node_size, in the file), so a land changed later never changes it.
/// A kind without sizes (not [`crate::catalog::MachineDef::is_sized`]) is always small. The
/// number is the file's (append-only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum NodeSize {
    #[default]
    Small = 1,
    Medium = 2,
    Large = 3,
}

impl NodeSize {
    pub const ALL: [NodeSize; 3] = [NodeSize::Small, NodeSize::Medium, NodeSize::Large];

    /// What a batch's outputs are multiplied by, and its look's spread in tiles: 1, 2 or 3.
    pub fn times(self) -> u16 {
        self as u16
    }

    pub fn from_number(n: u8) -> Option<NodeSize> {
        NodeSize::ALL.into_iter().find(|s| *s as u8 == n)
    }

    /// Its name in the land file and the C API.
    pub fn key(self) -> &'static str {
        match self {
            NodeSize::Small => "small",
            NodeSize::Medium => "medium",
            NodeSize::Large => "large",
        }
    }

    pub fn from_key(key: &str) -> Option<NodeSize> {
        NodeSize::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// A rectangle of tiles: its north-west tile and its size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub at: Tile,
    pub size: (u16, u16),
}

impl Rect {
    pub fn contains(&self, (x, z): Tile) -> bool {
        x >= self.at.0 && z >= self.at.1 && x - self.at.0 < self.size.0 && z - self.at.1 < self.size.1
    }

    /// No tile in both.
    pub fn apart(&self, o: &Rect) -> bool {
        self.at.0 >= o.at.0 + o.size.0
            || o.at.0 >= self.at.0 + self.size.0
            || self.at.1 >= o.at.1 + o.size.1
            || o.at.1 >= self.at.1 + self.size.1
    }
}

/// One Place's area of the land: its kind and its rectangle. A Place's own tiles (its Pokémon's
/// spots, its decorations) count from the rectangle's north-west corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub kind: PlaceKind,
    pub rect: Rect,
}

/// An area that holds fewer nodes of `kind` than [`LandShape::area_nodes`] asks (`asked`, short
/// by `missing`), though a tile was free for one ([`LandPlan::areas_short`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaShort {
    /// Its index in the land's areas.
    pub area: usize,
    pub kind: MachineKind,
    pub asked: u8,
    pub missing: u8,
}

/// The land's shape as written (the plan's file): checked into a [`LandPlan`] by
/// [`LandPlan::new`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LandShape {
    /// Tiles across and deep.
    pub size: (u16, u16),
    /// One per Place, in Place order.
    pub areas: Vec<Area>,
    /// Open ground from the start (where the first Pokémon stand): no obstacle there, whatever the
    /// scatter or an edit says.
    pub start: Vec<Rect>,
    pub seed: u64,
    /// How many tiles in 1000 each obstacle covers, where the scatter decides (summed: at most
    /// 1000; the rest is open ground).
    pub density: Vec<(Obstacle, u16)>,
    /// Tiles drawn by hand (Map Studio): an obstacle, or `None` for open ground.
    pub edits: BTreeMap<Tile, Option<Obstacle>>,
    /// The house's door: where carriers bring things to the pouch and take them from it (piece
    /// 4c-2's routes; the view stands the house there).
    pub home: Tile,
    /// How many covered tiles in 1000 hide each kind of node (piece 4c-3a: a node is a machine
    /// the land places, found when its tile is cleared; [`Land::node_at`]). Summed: at most 1000.
    pub nodes: Vec<(MachineKind, u16)>,
    /// How many nodes of each kind every area holds (F18: about one ore stone per area), on
    /// covered tiles of the area picked by a scatter of their own, never one a new island's
    /// reach touches (so none is found at once) nor one the `nodes` scatter or an edit gives a
    /// node; a node of that kind placed by hand in the area counts toward it. An area all start
    /// (the first Place's) holds none.
    pub area_nodes: Vec<(MachineKind, u8)>,
    /// Nodes placed by hand (Map Studio), over the scatter: a kind, or `None` for no node. A
    /// hidden kind only under a covered tile; a kind in `seen` on any tile outside the start.
    pub node_edits: BTreeMap<Tile, Option<MachineKind>>,
    /// The node kinds **seen from afar** (the ore piece, F15; the catalog's
    /// [`crate::catalog::Role::Node`] `seen`, filled by [`LandShape::seen_from`]): such a node
    /// stands in the open on its own tile (nothing covers it, whatever the scatter rolled there),
    /// is seen over the forest, and is found once a neighbour of its tile
    /// is reached ground ([`crate::Island::find_reached_nodes`]). Every other kind is hidden under
    /// its tile's obstacle and found when that is cleared.
    pub seen: BTreeSet<MachineKind>,
    /// A sized node's size by how far it stands from `home` (F18: small near the meadow, large
    /// far out): each size from this many tiles on (straight-line distance); nearer than all of
    /// them, small. Empty: every node small.
    pub size_from_home: Vec<(NodeSize, u16)>,
    /// Sizes set by hand (Map Studio), over the distance rule.
    pub size_edits: BTreeMap<Tile, NodeSize>,
}

impl LandShape {
    /// `size` tiles of open ground: no areas, no obstacles, home in the corner (tests fill in
    /// what they need: `LandShape { areas, ..LandShape::open(size) }`).
    pub fn open(size: (u16, u16)) -> LandShape {
        LandShape { size, ..LandShape::default() }
    }

    /// The node kinds `catalog` marks seen from afar (for [`LandShape::seen`]: the land doesn't
    /// know the catalog, whoever reads it with one fills it in from here: review finding 11).
    pub fn seen_from(catalog: &crate::catalog::Catalog) -> BTreeSet<MachineKind> {
        catalog.machines.iter().filter(|d| d.is_seen()).map(|d| d.kind).collect()
    }
}

/// The land's shape, checked ([`LandPlan::new`]): its layout and the recipe its forest is rolled
/// from. What stands on a tile is a [`Land`]'s question, never the plan's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandPlan {
    size: (u16, u16),
    areas: Vec<Area>,
    start: Vec<Rect>,
    seed: u64,
    density: Vec<(Obstacle, u16)>,
    edits: BTreeMap<Tile, Option<Obstacle>>,
    home: Tile,
    nodes: Vec<(MachineKind, u16)>,
    area_nodes: Vec<(MachineKind, u8)>,
    node_edits: BTreeMap<Tile, Option<MachineKind>>,
    seen: BTreeSet<MachineKind>,
    size_from_home: Vec<(NodeSize, u16)>,
    size_edits: BTreeMap<Tile, NodeSize>,
    /// Where `area_nodes` put each (worked out once by [`LandPlan::new`]).
    in_areas: BTreeMap<Tile, MachineKind>,
    /// The areas `area_nodes` left short ([`LandPlan::areas_short`]).
    short: Vec<AreaShort>,
    /// The forest its numbers roll, rolled once by [`LandPlan::new`]: a new island's
    /// ([`LandPlan::fresh_land`]), and the one it keeps at its first run (F19).
    ///
    /// Rust note: `Arc` is a shared, counted pointer: every land made from it shares the forest
    /// (a few KB) instead of copying it.
    fresh: Arc<Forest>,
}

/// The largest land, tiles each way (a file's cleared tiles and tile numbers stay under it).
pub const LAND_MAX: u16 = 512;

/// Why a plan was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanError {
    Size,
    /// An area (its index) goes off the land, or overlaps an earlier one.
    Area(usize),
    /// A start rectangle (its index) goes off the land.
    Start(usize),
    /// The densities add up to more than 1000.
    Density,
    /// An edit off the land.
    Edit(Tile),
    /// The home tile is off the land.
    Home,
    /// It hides more nodes than an island can hold ([`crate::factory::NODES_MAX`]): how many
    /// (review B1: a node past the cap would be lost when found).
    Nodes(usize),
}

impl LandPlan {
    /// A plan, checked: every area and start rectangle on the land, the areas apart, the
    /// densities at most 1000 in all, every edit and the home on the land, the nodes it hides at
    /// most NODES_MAX.
    pub fn new(shape: LandShape) -> Result<LandPlan, PlanError> {
        let LandShape {
            size,
            areas,
            start,
            seed,
            density,
            edits,
            home,
            nodes,
            area_nodes,
            node_edits,
            seen,
            size_from_home,
            size_edits,
        } = shape;
        if size.0 == 0 || size.1 == 0 || size.0 > LAND_MAX || size.1 > LAND_MAX {
            return Err(PlanError::Size);
        }
        let on = |r: &Rect| {
            r.size.0 > 0
                && r.size.1 > 0
                && u32::from(r.at.0) + u32::from(r.size.0) <= u32::from(size.0)
                && u32::from(r.at.1) + u32::from(r.size.1) <= u32::from(size.1)
        };
        for (i, a) in areas.iter().enumerate() {
            if !on(&a.rect) || !areas[..i].iter().all(|b| a.rect.apart(&b.rect)) {
                return Err(PlanError::Area(i));
            }
        }
        if let Some(i) = start.iter().position(|r| !on(r)) {
            return Err(PlanError::Start(i));
        }
        let over = |shares: &mut dyn Iterator<Item = u16>| shares.map(u32::from).sum::<u32>() > 1000;
        if over(&mut density.iter().map(|&(_, d)| d)) || over(&mut nodes.iter().map(|&(_, d)| d)) {
            return Err(PlanError::Density);
        }
        let edited = edits.keys().chain(node_edits.keys()).chain(size_edits.keys());
        if let Some(&t) = edited.into_iter().find(|&&t| t.0 >= size.0 || t.1 >= size.1) {
            return Err(PlanError::Edit(t));
        }
        if home.0 >= size.0 || home.1 >= size.1 {
            return Err(PlanError::Home);
        }
        // (laid end to end in the kinds' own order, not the file's: a kind added later re-rolls
        // only tiles that were open ground)
        let (mut density, mut nodes, mut area_nodes, mut size_from_home) =
            (density, nodes, area_nodes, size_from_home);
        density.sort_by_key(|&(o, _)| o);
        nodes.sort_by_key(|&(k, _)| k);
        area_nodes.sort_by_key(|&(k, _)| k);
        size_from_home.sort_by_key(|&(s, _)| s);
        let mut plan = LandPlan {
            size,
            areas,
            start,
            seed,
            density,
            edits,
            home,
            nodes,
            area_nodes,
            node_edits,
            seen,
            size_from_home,
            size_edits,
            in_areas: BTreeMap::new(),
            short: Vec::new(),
            fresh: Arc::new(Forest::of(size, seed, Vec::new())), // (rolled below)
        };
        // (rolled twice: the area nodes are placed out of a new island's reach on the land
        // without them, then rolled in)
        plan.fresh = Arc::new(plan.roll());
        if !plan.area_nodes.is_empty() {
            plan.place_in_areas();
            plan.fresh = Arc::new(plan.roll());
        }
        let count = plan.fresh.nodes().len();
        if count > crate::factory::NODES_MAX {
            return Err(PlanError::Nodes(count));
        }
        Ok(plan)
    }

    /// A new island's land: this plan with the forest it rolls.
    pub fn fresh_land(&self) -> Land<'_> {
        Land { plan: self, forest: Arc::clone(&self.fresh) }
    }

    /// This plan with an island's own `forest` (F19: the one it keeps; the store file holds it):
    /// its areas, start and home are the plan's, what stands on each tile the forest's. Only
    /// the plan's tiles are given: a forest bigger than the plan (a land made smaller since)
    /// keeps its other tiles but shows them not. Nothing is rolled or copied (the forest is
    /// shared): a forest is grown to a land made bigger once, when the island keeps it
    /// (crate::Island::keep_forest, review F1).
    pub fn with_forest(&self, forest: &Arc<Forest>) -> Land<'_> {
        Land { plan: self, forest: Arc::clone(forest) }
    }

    /// The areas that hold fewer nodes than [`LandShape::area_nodes`] asks while a free tile was
    /// left (empty for a sound land: the built-in land's test checks it, the app warns in a
    /// developer's build).
    pub fn areas_short(&self) -> &[AreaShort] {
        &self.short
    }

    /// A small land for the tests and until the plan's file is read: 64 × 48 tiles, two areas,
    /// the first one's middle clear; the stand-in catalog's nodes seen from afar.
    pub fn stand_in() -> LandPlan {
        let areas = vec![
            Area { kind: PlaceKind::Meadow, rect: Rect { at: (4, 4), size: (28, 28) } },
            Area { kind: PlaceKind::Meadow, rect: Rect { at: (34, 4), size: (26, 28) } },
        ];
        let start = vec![Rect { at: (10, 10), size: (16, 16) }];
        let density = vec![
            (Obstacle::Tree, 420),
            (Obstacle::Rock, 160),
            (Obstacle::Boulder, 40),
            (Obstacle::Stump, 20),
        ];
        LandPlan::new(LandShape {
            size: (64, 48),
            areas,
            start,
            seed: 0x5EED_1A4D,
            density,
            edits: BTreeMap::new(),
            home: (12, 16),
            nodes: Vec::new(),
            area_nodes: Vec::new(),
            node_edits: BTreeMap::new(),
            seen: LandShape::seen_from(&crate::catalog::Catalog::stand_in()),
            size_from_home: Vec::new(),
            size_edits: BTreeMap::new(),
        })
        .expect("a sound stand-in")
    }

    /// The shape it was made from (to change one thing: `LandShape { edits, ..plan.shape() }`).
    pub fn shape(&self) -> LandShape {
        LandShape {
            size: self.size,
            areas: self.areas.clone(),
            start: self.start.clone(),
            seed: self.seed,
            density: self.density.clone(),
            edits: self.edits.clone(),
            home: self.home,
            nodes: self.nodes.clone(),
            area_nodes: self.area_nodes.clone(),
            node_edits: self.node_edits.clone(),
            seen: self.seen.clone(),
            size_from_home: self.size_from_home.clone(),
            size_edits: self.size_edits.clone(),
        }
    }

    /// The house's door (where carriers meet the pouch).
    pub fn home(&self) -> Tile {
        self.home
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn areas(&self) -> &[Area] {
        &self.areas
    }

    pub fn start(&self) -> &[Rect] {
        &self.start
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn density(&self) -> &[(Obstacle, u16)] {
        &self.density
    }

    pub fn edits(&self) -> &BTreeMap<Tile, Option<Obstacle>> {
        &self.edits
    }

    pub fn nodes(&self) -> &[(MachineKind, u16)] {
        &self.nodes
    }

    /// `tile` is inside the plan's size. Not "on the land": that is [`Land::on_land`], which
    /// also needs the island's forest to have rolled the tile (re-review 2, R1).
    pub fn has_tile(&self, (x, z): Tile) -> bool {
        x < self.size.0 && z < self.size.1
    }

    /// The area (Place) `tile` is in, if any.
    pub fn area_of(&self, tile: Tile) -> Option<usize> {
        self.areas.iter().position(|a| a.rect.contains(tile))
    }
}

/// An island's land (F19): a plan's layout with a forest (the island's own, or a new island's:
/// [`LandPlan::fresh_land`]). Every question about what stands on a tile is asked here, so the
/// rules can't read one off the bare plan (review F2). A tile is on the land where the plan has it
/// and the forest has rolled it ([`Land::on_land`]): tiles off the plan are off the land even
/// where the forest is bigger, and so are tiles the forest hasn't rolled yet.
///
/// Cheap to make (a borrowed plan and a shared forest); the rules make one a call.
///
/// Rust note: `'a` ties it to the plan it borrows: a land can't outlive its plan.
#[derive(Debug, Clone)]
pub struct Land<'a> {
    plan: &'a LandPlan,
    forest: Arc<Forest>,
}

impl<'a> Land<'a> {
    /// Its layout (areas, start, home, size).
    pub fn plan(&self) -> &'a LandPlan {
        self.plan
    }

    /// What stands on its tiles (the island keeps it: crate::file).
    pub fn forest(&self) -> &Arc<Forest> {
        &self.forest
    }

    pub fn size(&self) -> (u16, u16) {
        self.plan.size
    }

    /// The house's door (where carriers meet the pouch).
    pub fn home(&self) -> Tile {
        self.plan.home
    }

    /// The plan has `tile` and the forest has rolled it (re-review N2: a tile of a grown plan
    /// that the forest hasn't rolled yet is off the land, not open ground, until the island's
    /// next run rolls it: crate::Island::keep_forest).
    pub fn on_land(&self, tile: Tile) -> bool {
        self.cover(tile).is_some()
    }

    /// What stands on `tile`: `None` off the land. The one place that decides it (re-review 2,
    /// R2), so a tile not rolled is never read as open ground.
    fn cover(&self, tile: Tile) -> Option<Cover> {
        self.plan.has_tile(tile).then(|| self.forest.get(tile)).flatten()
    }

    /// What covers `tile` before anything is cleared. `None`: open ground (or off the land).
    pub fn obstacle_at(&self, tile: Tile) -> Option<Obstacle> {
        self.cover(tile)?.obstacle
    }

    /// The node on `tile`, if any. A **hidden** kind (piece 4c-3a) lies under its tile's
    /// obstacle; one **seen from afar** (F15) stands in the open on its tile.
    pub fn node_at(&self, tile: Tile) -> Option<MachineKind> {
        self.cover(tile)?.node.map(|(kind, _)| kind)
    }

    /// The size the land gives a node on `tile` (the ore piece, F8; F18): what a node found there
    /// gets and keeps for good (the file). Small where no node stands (or off the land).
    pub fn node_size_at(&self, tile: Tile) -> NodeSize {
        self.cover(tile).and_then(|c| c.node).map_or(NodeSize::Small, |(_, size)| size)
    }

    /// A number of `tile`'s own, the same on every load (what a tile gives when cleared:
    /// crate::catalog::Clearing::drops_at): the forest's, so a changed plan doesn't change it.
    pub fn tile_roll(&self, tile: Tile) -> u64 {
        self.forest.tile_roll(tile)
    }

    /// The tiles that hold a node, row by row.
    pub fn nodes(&self) -> impl Iterator<Item = Tile> + '_ {
        self.forest.nodes().iter().copied().filter(|&t| self.on_land(t))
    }

    /// How many nodes it holds, hidden or seen.
    pub fn node_count(&self) -> usize {
        self.nodes().count()
    }

    /// Where the nodes **seen from afar** stand, row by row: those on open ground. The forest
    /// decides, not the plan's seen kinds (review F3): the roll leaves a tile open only for a
    /// seen node, so a kind the catalog changes later never hides a node nobody can find.
    pub fn seen_tiles(&self) -> impl Iterator<Item = Tile> + '_ {
        self.nodes().filter(|&t| self.cover(t).is_some_and(|c| c.obstacle.is_none()))
    }
}

/// The tiles Pokémon have cleared, by their x and z (so a land made bigger or smaller moves
/// none: review B3). A new island's is empty: the plan's start is open ground already. A tile is
/// clear when it had nothing on it, or its obstacle was cleared ([`Cleared::is_clear`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cleared {
    /// Keyed (z, x): in rows, as the file's runs and [`Cleared::tiles`] give them.
    rows: BTreeSet<(u16, u16)>,
}

impl Cleared {
    /// Cleared by a Pokémon (a tile off the land is never kept).
    pub fn set(&mut self, land: &Land, (x, z): Tile) {
        if land.on_land((x, z)) {
            self.rows.insert((z, x));
        }
    }

    /// A Pokémon cleared it.
    pub fn has(&self, (x, z): Tile) -> bool {
        self.rows.contains(&(z, x))
    }

    /// What covers `tile` now: the land's obstacle, unless cleared.
    pub fn obstacle_at(&self, land: &Land, tile: Tile) -> Option<Obstacle> {
        land.obstacle_at(tile).filter(|_| !self.has(tile))
    }

    /// Nothing covers `tile` (and it is on the land): a Pokémon or a machine can stand there.
    pub fn is_clear(&self, land: &Land, tile: Tile) -> bool {
        land.on_land(tile) && self.obstacle_at(land, tile).is_none()
    }

    /// The cleared tiles on `land`, row by row (one cleared on a bigger land that the plan has
    /// since made smaller is kept, and not given).
    pub fn tiles<'a>(&'a self, land: &'a Land) -> impl Iterator<Item = Tile> + 'a {
        self.rows.iter().map(|&(z, x)| (x, z)).filter(|&t| land.on_land(t))
    }

    /// Nothing cleared (nothing for the file).
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// How many of `land`'s tiles are cleared.
    pub fn count(&self, land: &Land) -> u32 {
        self.tiles(land).count() as u32
    }

    /// Every tile kept, for the file, in x-runs along each row: (x, z, length) (crate::file).
    pub(crate) fn runs(&self) -> Vec<(u16, u16, u16)> {
        let mut out: Vec<(u16, u16, u16)> = Vec::new();
        for &(z, x) in &self.rows {
            match out.last_mut() {
                // (a run never reaches u16::MAX: the land is at most LAND_MAX across)
                Some((rx, rz, n)) if *rz == z && *rx + *n == x => *n += 1,
                _ => out.push((x, z, 1)),
            }
        }
        out
    }

    /// The tiles of `runs` (as [`Cleared::runs`] writes them).
    pub(crate) fn from_runs(runs: &[(u16, u16, u16)]) -> Cleared {
        let rows = runs.iter().flat_map(|&(x, z, n)| (x..x.saturating_add(n)).map(move |x| (z, x))).collect();
        Cleared { rows }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_plan_gives_the_same_land() {
        let (a, b) = (LandPlan::stand_in(), LandPlan::stand_in());
        let (a, b) = (a.fresh_land(), b.fresh_land());
        for z in 0..48 {
            for x in 0..64 {
                assert_eq!(a.obstacle_at((x, z)), b.obstacle_at((x, z)));
            }
        }
    }

    #[test]
    fn the_scatter_follows_the_densities() {
        let plan = LandPlan::stand_in();
        let p = plan.fresh_land();
        let mut n = BTreeMap::new();
        let mut all = 0;
        // (outside the start, which is open ground whatever the scatter says)
        for t in (0..48).flat_map(|z| (0..64).map(move |x| (x, z))).filter(|&t| !plan.start()[0].contains(t))
        {
            *n.entry(p.obstacle_at(t)).or_insert(0u32) += 1;
            all += 1;
        }
        let share = |o: Option<Obstacle>| n.get(&o).copied().unwrap_or(0) * 1000 / all;
        // (each within a few percent of its density)
        assert!((share(Some(Obstacle::Tree)) as i32 - 420).abs() < 40, "{n:?}");
        assert!((share(Some(Obstacle::Rock)) as i32 - 160).abs() < 30, "{n:?}");
        assert!((share(None) as i32 - 360).abs() < 40, "{n:?}");
    }

    #[test]
    fn an_edit_wins_and_moves_nothing_else() {
        let p = LandPlan::stand_in();
        let mut edits = BTreeMap::new();
        edits.insert((3, 3), Some(Obstacle::Boulder));
        edits.insert((5, 3), None);
        let q = LandPlan::new(LandShape { edits, ..p.shape() }).unwrap();
        let (p, q) = (p.fresh_land(), q.fresh_land());
        assert_eq!(q.obstacle_at((3, 3)), Some(Obstacle::Boulder));
        assert_eq!(q.obstacle_at((5, 3)), None);
        for z in 0..48 {
            for x in 0..64 {
                if (x, z) != (3, 3) && (x, z) != (5, 3) {
                    assert_eq!(p.obstacle_at((x, z)), q.obstacle_at((x, z)));
                }
            }
        }
    }

    #[test]
    fn a_bad_plan_is_refused() {
        let p = LandPlan::stand_in();
        let new = |size, areas: Vec<Area>, start: Vec<Rect>, density: Vec<(Obstacle, u16)>, edits| {
            LandPlan::new(LandShape { areas, start, density, edits, ..LandShape::open(size) })
        };
        assert_eq!(new((0, 5), vec![], vec![], vec![], BTreeMap::new()), Err(PlanError::Size));
        let area = |at, size| Area { kind: PlaceKind::Meadow, rect: Rect { at, size } };
        let off = area((60, 0), (8, 8));
        assert_eq!(new(p.size, vec![off], vec![], vec![], BTreeMap::new()), Err(PlanError::Area(0)));
        let (a, over) = (area((0, 0), (8, 8)), area((7, 7), (8, 8)));
        assert_eq!(new(p.size, vec![a, over], vec![], vec![], BTreeMap::new()), Err(PlanError::Area(1)));
        let start = Rect { at: (60, 40), size: (8, 8) };
        assert_eq!(new(p.size, vec![a], vec![start], vec![], BTreeMap::new()), Err(PlanError::Start(0)));
        let much = vec![(Obstacle::Tree, 700), (Obstacle::Rock, 301)];
        assert_eq!(new(p.size, vec![a], vec![], much, BTreeMap::new()), Err(PlanError::Density));
        let mut edits = BTreeMap::new();
        edits.insert((64, 0), None);
        assert_eq!(new(p.size, vec![a], vec![], vec![], edits), Err(PlanError::Edit((64, 0))));
        assert_eq!(
            LandPlan::new(LandShape { home: (64, 0), ..LandShape::open(p.size) }),
            Err(PlanError::Home)
        );
    }

    #[test]
    fn the_start_is_open_ground_whatever_the_scatter_or_an_edit() {
        let p = LandPlan::stand_in();
        let mut edits = BTreeMap::new();
        edits.insert((12, 12), Some(Obstacle::Boulder));
        let q = LandPlan::new(LandShape { edits, ..p.shape() }).unwrap();
        let q = q.fresh_land();
        let c = Cleared::default();
        for z in 10..26 {
            for x in 10..26 {
                assert!(c.is_clear(&q, (x, z)), "{x},{z}");
            }
        }
        assert!((0..48).any(|z| (0..64).any(|x| !c.is_clear(&q, (x, z)))), "the rest is covered");
        assert!(!c.is_clear(&q, (64, 0)), "off the land is never clear");
    }

    #[test]
    fn a_cleared_obstacle_is_gone() {
        let plan = LandPlan::stand_in();
        let p = plan.fresh_land();
        let t =
            (0..48).flat_map(|z| (0..64).map(move |x| (x, z))).find(|&t| p.obstacle_at(t).is_some()).unwrap();
        let mut c = Cleared::default();
        assert!(!c.is_clear(&p, t));
        c.set(&p, t);
        assert!(c.is_clear(&p, t) && c.obstacle_at(&p, t).is_none() && c.count(&p) == 1);
    }

    #[test]
    fn cleared_bits_round_trip() {
        let plan = LandPlan::stand_in();
        let p = plan.fresh_land();
        let mut c = Cleared::default();
        c.set(&p, (63, 47));
        c.set(&p, (0, 1));
        c.set(&p, (1, 1));
        c.set(&p, (2, 1));
        c.set(&p, (5, 1));
        assert_eq!(c.runs(), vec![(0, 1, 3), (5, 1, 1), (63, 47, 1)], "x-runs, row by row");
        let back = Cleared::from_runs(&c.runs());
        assert_eq!(back, c);
        assert!(back.has((63, 47)));
        assert_eq!(c.tiles(&p).collect::<Vec<_>>(), vec![(0, 1), (1, 1), (2, 1), (5, 1), (63, 47)]);
        // a land made smaller keeps the far tile but doesn't give it
        let areas = vec![plan.areas()[0]];
        let small = LandPlan::new(LandShape { size: (32, 32), areas, ..plan.shape() }).unwrap();
        let small = small.fresh_land();
        assert_eq!(back.count(&small), 4);
        assert_eq!(back.tiles(&small).count(), 4);
        // and no cleared tile moves when the land is made wider
        let wide = LandPlan::new(LandShape { size: (128, 48), ..plan.shape() }).unwrap();
        let wide = wide.fresh_land();
        assert!(back.has((63, 47)) && back.is_clear(&wide, (63, 47)));
    }
}
