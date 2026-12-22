//! The island's data: crops, recipes, materials, upgrades, clearing, machines and nodes
//! (docs/POCKET_DIMENSION.md 7.2 rows 4, 6 and 8; Q9.3, Q13, Q16; piece 4c; the ore piece).
//!
//! The rules take a [`Catalog`] rather than knowing the data: the game's is read from
//! `src/pocket/catalog.json` by duo-pocket-data (7.2 piece 6); [`Catalog::stand_in`] is the
//! tests' (the data file's first numbers). **Every id here is append-only:** the store's file
//! keeps them, and the catalog's lock (src/pocket/catalog.lock.json) keeps every id with its
//! key. A recipe's inputs may change later: a queued bench order keeps what was paid for it, so a cancel gives
//! back exactly that.

use crate::land::{Land, NodeSize, Obstacle, Tile};
use crate::types::Type;

mod stand_in;
mod thing;

pub use stand_in::*;
pub(crate) use thing::PACKED_ITEM;
pub use thing::{Group, PACKED_ID_END, Thing, Want};

/// An item in the game's bag (the game's item number).
pub type ItemId = u16;
/// A material (Q16: our own numbers, not items; the player's Materials record and the Crates hold
/// them: GLOSSARY.md **Material**).
pub type MaterialId = u16;
/// A group of things a recipe takes any of (4c-3b: "any Apricorn"; append-only, the file keeps it).
pub type GroupId = u16;
pub type CropId = u16;
pub type RecipeId = u16;
pub type UpgradeId = u16;
/// A kind of machine (piece 4c-2: append-only, the file keeps it).
pub type MachineKind = u16;

/// The longest a farm or mine cycle may take, in island seconds (Q9.3: 30 minutes).
pub const MAX_CYCLE_SECONDS: u32 = 30 * 60;
/// The longest a craft may take (Q9.3: instant to 5 minutes).
pub const MAX_CRAFT_SECONDS: u32 = 5 * 60;

/// What work makes: a bag item or a material, and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Goods {
    pub what: Thing,
    pub count: u16,
}

/// A crop the farm can grow: a berry (a bag item).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crop {
    pub id: CropId,
    pub item: ItemId,
    /// Berries one harvest gives.
    pub per_harvest: u16,
    /// Island seconds a harvest takes an off-type worker (a fitting one: half).
    pub seconds: u32,
}

/// A workbench recipe (two or three ingredients, §4 "Crafting").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    pub id: RecipeId,
    pub inputs: Vec<(MaterialId, u16)>,
    /// What it makes (a bag item: Q16, only finished crafts are items).
    pub item: ItemId,
    pub count: u16,
    /// Island seconds a craft takes an off-type worker (a fitting one: half).
    pub seconds: u32,
    /// The player can make it by hand at once, with nobody at the bench (§4).
    pub by_hand: bool,
}

/// What building an upgrade does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// The farms' bins hold this many more harvests.
    FarmBin(u8),
    /// Another stat machine; the player picks its stat (one machine a stat: Q24e).
    Machine,
    /// A machine gets a second seat: two Pokémon train at once (Q24e, later badges).
    MachineSeat,
    /// The first place holds this many more Pokémon.
    Space(u16),
}

/// An upgrade: fixed, paid in materials, done at once (Q9.1: not on a timer), offered once the
/// player has the badges (Q13: free order within each step).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    pub id: UpgradeId,
    /// Its word in the data file, unique (the app names an upgrade by it: catalog review
    /// finding 5).
    pub key: String,
    pub badges: u8,
    pub cost: Vec<(MaterialId, u16)>,
    pub effect: Effect,
}

/// One of the island's keepers (Q17: "characters plus one job each": Celebi, the Time Shard's
/// side, speeds things up; Gardevoir will guard the island), there once the player has `badges`
/// badges. A catalog without keepers has none (the rules' stand-in, so their tests' timings stay
/// put).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeeperDef {
    /// Its word in the data file (unique).
    pub key: String,
    /// Its name, as the player reads it.
    pub name: String,
    /// It comes once the player has this many badges.
    pub badges: u8,
    pub job: KeeperJob,
}

/// A keeper's one job (stations review finding 2: a new job is a new variant, with what the
/// island keeps for it beside the others').
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeeperJob {
    /// What it looks after (one station or placed machine, the player's pick: the island's
    /// [`crate::island::Island::sped_up`]) runs `times` as fast ([`SPEED_UP_TIMES`]).
    SpeedsUp { times: u32 },
}

impl KeeperJob {
    /// How many times as fast it makes what it looks after, if its job is that.
    pub fn speeds_up(self) -> Option<u32> {
        match self {
            KeeperJob::SpeedsUp { times } => Some(times),
        }
    }
}

/// A speed-up, at least and at most ([`Catalog::check`]): it never slows anything, and never so
/// fast that a farm's 30 minutes (Q9.3) passes in a few seconds.
pub const SPEED_UP_TIMES: std::ops::RangeInclusive<u32> = 2..=4;

/// How an obstacle is cleared (grill G4, G5): who can, from which badge, how long, and what it
/// leaves in the pouch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clearing {
    pub obstacle: Obstacle,
    /// Its name, as the player reads it.
    pub name: String,
    /// The types that clear it well (either of a Pokémon's types is enough for a star; any
    /// Pokémon may clear it, one that doesn't fit slowly: F1).
    pub fitting: Vec<Type>,
    /// Badges needed first (0: from the start).
    pub badges: u8,
    /// Island seconds it takes a one-star Pokémon (more stars: less; one that doesn't fit: twice
    /// as long, F1; crate::stars::seconds_for).
    pub seconds: u32,
    /// What it leaves in the pouch.
    pub drops: Vec<(MaterialId, u16)>,
    /// What some tiles leave on top (the ore piece, F14: an ore rock's 2–3 Iron Ore): 0 to that
    /// many more of each, rolled by the tile ([`Clearing::drops_at`]), the same every load.
    pub extra: Vec<(MaterialId, u16)>,
    /// Moves that make a Pokémon better at it (the game's move numbers: a star, crate::stars).
    pub moves: Vec<u16>,
}

impl Clearing {
    /// What a tile whose roll is `roll` ([`crate::Land::tile_roll`]) leaves: the drops, each
    /// extra's 0 to most added to the same material's (or listed after them). Each extra takes its
    /// own 16 bits of the roll.
    pub fn drops_at(&self, roll: u64) -> Vec<(MaterialId, u16)> {
        let mut out = self.drops.clone();
        for (k, &(material, most)) in self.extra.iter().enumerate() {
            let bits = roll.rotate_right(16 * (k as u32 % 4)) & 0xFFFF;
            let more = (bits % (u64::from(most) + 1)) as u16;
            match out.iter_mut().find(|(m, _)| *m == material) {
                Some((_, n)) => *n = n.saturating_add(more),
                None if more > 0 => out.push((material, more)),
                None => {}
            }
        }
        out
    }

    /// The least and the most of each material it can leave (the card's "2–3 Iron Ore").
    pub fn drop_range(&self) -> Vec<(MaterialId, u16, u16)> {
        let mut out: Vec<(MaterialId, u16, u16)> = self.drops.iter().map(|&(m, n)| (m, n, n)).collect();
        for &(material, most) in &self.extra {
            match out.iter_mut().find(|(m, _, _)| *m == material) {
                Some((_, _, hi)) => *hi = hi.saturating_add(most),
                None => out.push((material, 0, most)),
            }
        }
        out
    }
}

/// A kind of machine on the land (piece 4c-2; grill G1, G6, G7; review of 4c-3b branch 1, finding
/// 6): only what every kind shares (its names, size, cost and badges). What it does is its
/// [`Role`]'s: a machine's recipe, a node's batch, a building's upgrades, a crate's kinds, a
/// plant's fruit, each with only the numbers that role has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineDef {
    pub kind: MachineKind,
    /// Its name in data files and the view's kit ("sawmill"): never changes, whatever the
    /// player-facing `name` becomes (review S3).
    pub key: String,
    pub name: String,
    /// Tiles across and deep (unturned).
    pub size: (u16, u16),
    /// What building it takes (from the Crates first, then the player's Materials: 1d).
    pub cost: Vec<(MaterialId, u16)>,
    /// Badges needed first (0: from the start).
    pub badges: u8,
    /// What it is and does ([`Role`]).
    pub role: Role,
}

/// How a kind that runs batches runs them (a machine, a node, a building over a node): how long a
/// batch takes, how fast it runs alone and worked, its box, and who works it best.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Works {
    /// Island seconds a batch takes at speed 1 (a worker makes it faster: crate::factory).
    pub seconds: u32,
    /// The types that work it well, and the moves that make them better (crate::stars).
    pub fitting: Vec<Type>,
    pub moves: Vec<u16>,
    /// Its input and output boxes hold this many of each input and output (a full output stops
    /// it: G8).
    pub holds: u16,
    /// How fast it runs alone (one-unit seconds a second: 1 for a machine, G7; 0 for a node,
    /// which needs a worker, G5), and with a worker before its stars (each star adds 2:
    /// crate::factory::machine_rate). Data, so what a Pokémon that doesn't fit does at a node is
    /// one number (review S3): today 1, as at a machine; a node's `rate_worked: 0` would make a
    /// Pokémon that doesn't fit do nothing there and a fitting one run at 2 × stars.
    pub rate_alone: u32,
    pub rate_worked: u32,
}

/// A plant (4c-3b, 6-8; [`Role::Plant`]): what ripens on it, how fast, how many it holds, and who
/// picks it faster.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plant {
    /// Its fruit: one ripens each `seconds` alone (faster with Grow helpers: crate::picking).
    pub fruit: Thing,
    pub seconds: u32,
    /// The most fruit on it: a full plant stops ripening.
    pub most: u16,
    /// The types that pick it faster (crate::picking::picks_well).
    pub pickers: Vec<Type>,
    /// Seen from afar, as F15's ore stones (an Apricorn tree); else hidden under its tile's
    /// obstacle (a berry bush).
    pub seen: bool,
}

/// What a machine kind is (review of the ore piece, finding 1; of 4c-3b branch 1, finding 6): each
/// case carries only what fits it, so a mix that makes no sense (a seen machine, a building with
/// inputs, a crate with a box, a plant with a worker) can't be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Role {
    /// Placed, moved and picked up by the player (piece 4c-2). A batch takes `inputs` (a thing,
    /// or any of a group: 4c-3b) and gives `outputs` (materials or bag items).
    Machine { inputs: Vec<(Want, u16)>, outputs: Vec<(Thing, u16)>, works: Works },
    /// A node (piece 4c-3a; grill G5): the land places it ([`crate::Land::node_at`]);
    /// it can't be built, moved or picked up, takes nothing in, gives `outputs` a batch, runs
    /// only while a Pokémon works it (or a building over it runs it), and only once its `badges`
    /// are won.
    Node {
        outputs: Vec<(Thing, u16)>,
        works: Works,
        /// **Seen from afar** (the ore piece, F15): it stands in the open on its tile, seen over
        /// the forest, and is found once its tile is reached (`Island::find_reached_nodes`). Else
        /// hidden under its tile's obstacle and found when that is cleared.
        seen: bool,
        /// With a size (F8: small / medium / large, rolled by the land): a batch gives its outputs
        /// times the size ([`MachineDef::batch`]). Else always small.
        sized: bool,
    },
    /// A **building** over a node of kind `over` (the ore piece, F10: the Mine over an ore
    /// stone), centred on it, its `size` tiles round it. It isn't a machine of its own: it is
    /// built onto the node (`Pocket::build_on`) and runs it in the node's place (its `works`:
    /// speeds, box, types and moves; what a batch gives stays the node's), and taking it down
    /// leaves the node as it was.
    Building {
        over: MachineKind,
        works: Works,
        /// Its upgrades, in order (F10: "fixed steps"): each sets its speeds and box from then on
        /// ([`MachineStep`]); a built one keeps how many it has (`Machine::step`).
        steps: Vec<MachineStep>,
    },
    /// A crate (4c-3b, 9b; GLOSSARY.md **Crate**): built, moved and picked up by the player like
    /// a machine, never worked and never running. It holds `kinds` kinds of things, each up to
    /// [`Catalog::crate_stack`], in the linked Crates (crate::crates).
    Crate { kinds: u16 },
    /// An Apricorn tree or a berry bush (4c-3b, 6-8): a node of the land (found like one) that
    /// **ripens by itself** and is **picked by the free Pokémon of its Place**
    /// (crate::picking): no Worker, ever.
    Plant(Plant),
}

impl MachineDef {
    /// The player places, moves and picks it up ([`Role::Machine`], [`Role::Crate`]).
    pub fn placeable(&self) -> bool {
        matches!(self.role, Role::Machine { .. } | Role::Crate { .. })
    }

    /// The land places it ([`Role::Node`], and the plants: [`Role::Plant`]).
    pub fn is_node(&self) -> bool {
        matches!(self.role, Role::Node { .. } | Role::Plant(_))
    }

    /// A node seen from afar (an ore stone, an Apricorn tree).
    pub fn is_seen(&self) -> bool {
        match &self.role {
            Role::Node { seen, .. } => *seen,
            Role::Plant(p) => p.seen,
            _ => false,
        }
    }

    /// Its plant's numbers, if a plant ([`Role::Plant`]).
    pub fn plant(&self) -> Option<&Plant> {
        match &self.role {
            Role::Plant(p) => Some(p),
            _ => None,
        }
    }

    /// A plant: it ripens by itself and free Pokémon pick it ([`Role::Plant`]).
    pub fn is_plant(&self) -> bool {
        self.plant().is_some()
    }

    /// A crate's kinds ([`Role::Crate`]); `None` for anything else.
    pub fn crate_kinds(&self) -> Option<u16> {
        match self.role {
            Role::Crate { kinds } => Some(kinds),
            _ => None,
        }
    }

    /// How it runs batches: a machine's, a node's or a building's ([`Works`]); `None` for a crate
    /// or a plant, which never run.
    pub fn works(&self) -> Option<&Works> {
        match &self.role {
            Role::Machine { works, .. } | Role::Node { works, .. } | Role::Building { works, .. } => {
                Some(works)
            }
            Role::Crate { .. } | Role::Plant(_) => None,
        }
    }

    /// A Worker may be set to it, and it runs batches: what has [`Works`] (never a crate or a
    /// plant: 4c-3b).
    pub fn takes_a_worker(&self) -> bool {
        self.works().is_some()
    }

    /// What a batch takes (a machine's; nothing for anything else).
    pub fn inputs(&self) -> &[(Want, u16)] {
        match &self.role {
            Role::Machine { inputs, .. } => inputs,
            _ => &[],
        }
    }

    /// What a batch gives before a node's size (a machine's or a node's; nothing for anything
    /// else: a building gives its node's).
    pub fn outputs(&self) -> &[(Thing, u16)] {
        match &self.role {
            Role::Machine { outputs, .. } | Role::Node { outputs, .. } => outputs,
            _ => &[],
        }
    }

    /// A node with a size.
    pub fn is_sized(&self) -> bool {
        matches!(self.role, Role::Node { sized: true, .. })
    }

    /// The node kind it is built over, if a building.
    pub fn over(&self) -> Option<MachineKind> {
        match self.role {
            Role::Building { over, .. } => Some(over),
            _ => None,
        }
    }

    /// A building's upgrades (none for anything else).
    pub fn steps(&self) -> &[MachineStep] {
        match &self.role {
            Role::Building { steps, .. } => steps,
            _ => &[],
        }
    }

    /// What one batch gives at a node of `size`: its outputs, times the size for a sized node
    /// (review finding 2: the one place that rule is written).
    pub fn batch(&self, size: NodeSize) -> impl Iterator<Item = (Thing, u16)> + '_ {
        let times = if self.is_sized() { size.times() } else { 1 };
        self.outputs().iter().map(move |&(m, n)| (m, n.saturating_mul(times)))
    }

    /// The size a node of this kind gets on `tile` of `land`: the land's for a sized kind, else
    /// small.
    pub fn size_on(&self, land: &Land, tile: Tile) -> NodeSize {
        if self.is_sized() { land.node_size_at(tile) } else { NodeSize::Small }
    }
}

/// One upgrade of a machine or building (the ore piece, F10): what it costs and needs, and its
/// speeds and box once built (each step's own numbers, not added to the last's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineStep {
    pub badges: u8,
    pub cost: Vec<(MaterialId, u16)>,
    pub rate_alone: u32,
    pub rate_worked: u32,
    pub holds: u16,
}

/// How Pokémon carry along routes (piece 4c-2; grill G2): who carries more, and how fast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CarryRule {
    /// A carrier's load with no stars for carrying; each star adds one.
    pub load: u16,
    /// The types that carry well, and the moves that help (stars, crate::stars).
    pub fitting: Vec<Type>,
    pub moves: Vec<u16>,
    /// Island seconds a tile, walking; and flying (a Flying type).
    pub walk_seconds: u32,
    pub fly_seconds: u32,
}

/// The data the rules run on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Catalog {
    pub crops: Vec<Crop>,
    pub recipes: Vec<Recipe>,
    pub upgrades: Vec<Upgrade>,
    /// How each obstacle is cleared (one per obstacle kind; a kind without one can't be cleared).
    pub clearing: Vec<Clearing>,
    /// Each material's name, as the player reads it.
    pub materials: Vec<(MaterialId, String)>,
    /// The machines the player can place (piece 4c-2).
    pub machines: Vec<MachineDef>,
    /// How Pokémon carry along routes.
    pub carry: CarryRule,
    /// The groups recipes and routes may ask any of (4c-3b: "Apricorn").
    pub groups: Vec<Group>,
    /// The Crates (4c-3b, 9b): how many kinds of thing the house holds from the start, and how
    /// many of each kind a crate (or the house) holds.
    pub house_kinds: u16,
    pub crate_stack: u16,
    /// How free Pokémon pick the plants (4c-3b, 6) and who makes them ripen faster (8b).
    pub picking: PickRule,
    /// The island's keepers (Celebi), each with its job; none: no keepers.
    pub keepers: Vec<KeeperDef>,
}

/// How free Pokémon pick plants (4c-3b, 6-8b; crate::picking).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PickRule {
    /// Island seconds a pick takes (one of the plant's fitting types: half), before the walk to
    /// the nearest crate and back (the carry rule's pace).
    pub seconds: u32,
    /// The Grow job's list (8b): a free Pokémon of the plant's Place that knows one of `moves`
    /// or has one of `abilities` makes it ripen faster, `grow_quarters` quarters of its speed
    /// each, `grow_most` helpers at most.
    pub moves: Vec<u16>,
    pub abilities: Vec<u16>,
    pub grow_quarters: u32,
    pub grow_most: u32,
}

impl Default for CarryRule {
    fn default() -> CarryRule {
        CarryRule { load: 1, fitting: Vec::new(), moves: Vec::new(), walk_seconds: 2, fly_seconds: 1 }
    }
}

impl Catalog {
    /// The keeper that speeds things up (Celebi) and how many times as fast; `None`: no keeper
    /// does (at most one: [`Catalog::check`]).
    pub fn speeder(&self) -> Option<(&KeeperDef, u32)> {
        self.keepers.iter().find_map(|k| k.job.speeds_up().map(|times| (k, times)))
    }

    /// A material's name (`None`: not in the catalog).
    pub fn material_name(&self, id: MaterialId) -> Option<&str> {
        self.materials.iter().find(|(m, _)| *m == id).map(|(_, name)| name.as_str())
    }

    /// The group `id` (4c-3b: "Apricorn").
    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// A thing's name when the catalog names it: a material's (an item's is the game's text: the
    /// app names it, `None` here).
    pub fn thing_name(&self, thing: Thing) -> Option<&str> {
        match thing {
            Thing::Material(m) => self.material_name(m),
            Thing::Item(_) => None,
        }
    }

    /// A want's name when the catalog names it: a material's or a group's (an item's: `None`).
    pub fn want_name(&self, want: Want) -> Option<&str> {
        match want {
            Want::One(t) => self.thing_name(t),
            Want::Group(g) => self.group(g).map(|grp| grp.name.as_str()),
        }
    }

    /// `want` is something the catalog knows: a named material, an item (any number under
    /// 0x8000: the game's own and ours), or a group of such things.
    pub fn knows(&self, want: Want) -> bool {
        let thing_ok = |t: Thing| match t {
            Thing::Material(m) => m < PACKED_ID_END && self.material_name(m).is_some(),
            Thing::Item(i) => i < PACKED_ITEM,
        };
        match want {
            Want::One(t) => thing_ok(t),
            Want::Group(g) => {
                g < PACKED_ID_END
                    && self.group(g).is_some_and(|grp| {
                        !grp.members.is_empty() && grp.members.iter().all(|&t| thing_ok(t))
                    })
            }
        }
    }

    /// How many stat machines an island can come to have: the one it starts with, and one more
    /// for each upgrade that adds one (the view keeps their ground from the factory's machines).
    pub fn stat_machines_max(&self) -> usize {
        1 + self.upgrades.iter().filter(|u| matches!(u.effect, Effect::Machine)).count()
    }

    /// Machines of kind `kind` are nodes (the land places them: piece 4c-3a).
    pub fn is_node(&self, kind: MachineKind) -> bool {
        self.machine(kind).is_some_and(MachineDef::is_node)
    }

    /// The buildings that can stand over a node of kind `node` (the ore piece: the Mine over an
    /// ore stone).
    pub fn buildings_for(&self, node: MachineKind) -> impl Iterator<Item = &MachineDef> {
        self.machines.iter().filter(move |d| d.over() == Some(node))
    }

    /// The machine of kind `kind`.
    pub fn machine(&self, kind: MachineKind) -> Option<&MachineDef> {
        self.machines.iter().find(|m| m.kind == kind)
    }

    /// The machine whose [`MachineDef::key`] is `key`.
    pub fn machine_keyed(&self, key: &str) -> Option<&MachineDef> {
        self.machines.iter().find(|d| d.key == key)
    }

    /// How `obstacle` is cleared (`None`: it can't be).
    pub fn clearing(&self, obstacle: Obstacle) -> Option<&Clearing> {
        self.clearing.iter().find(|c| c.obstacle == obstacle)
    }

    pub fn crop(&self, id: CropId) -> Option<&Crop> {
        self.crops.iter().find(|c| c.id == id)
    }

    pub fn recipe(&self, id: RecipeId) -> Option<&Recipe> {
        self.recipes.iter().find(|r| r.id == id)
    }

    pub fn upgrade(&self, id: UpgradeId) -> Option<&Upgrade> {
        self.upgrades.iter().find(|u| u.id == id)
    }

    /// The design's limits on the data: every timer inside Q9.3's (and not 0), ids unique, every
    /// machine, node and building well formed. A list of what's wrong (empty = fine).
    ///
    /// duo-pocket-data refuses a data file that fails it (and its test reads the built-in one);
    /// the rules don't rely on it to stay safe.
    pub fn check(&self) -> Vec<String> {
        let mut wrong = Vec::new();
        for c in &self.crops {
            if c.seconds == 0 || c.seconds > MAX_CYCLE_SECONDS {
                wrong.push(format!("crop {}: {} s (1–{MAX_CYCLE_SECONDS})", c.id, c.seconds));
            }
        }
        for r in &self.recipes {
            if r.seconds == 0 || r.seconds > MAX_CRAFT_SECONDS {
                wrong.push(format!("recipe {}: {} s (1–{MAX_CRAFT_SECONDS})", r.id, r.seconds));
            }
        }
        let unique = |ids: Vec<u16>, what: &str, wrong: &mut Vec<String>| {
            let mut sorted = ids.clone();
            sorted.sort_unstable();
            sorted.dedup();
            if sorted.len() != ids.len() {
                wrong.push(format!("{what}: an id used twice"));
            }
        };
        unique(self.crops.iter().map(|c| c.id).collect(), "crops", &mut wrong);
        unique(self.recipes.iter().map(|r| r.id).collect(), "recipes", &mut wrong);
        unique(self.upgrades.iter().map(|u| u.id).collect(), "upgrades", &mut wrong);
        unique(self.clearing.iter().map(|c| u16::from(c.obstacle as u8)).collect(), "clearing", &mut wrong);
        unique(self.materials.iter().map(|(m, _)| *m).collect(), "materials", &mut wrong);
        unique(self.machines.iter().map(|m| m.kind).collect(), "machines", &mut wrong);
        // (data files name machines by key: machine_keyed takes the first, so each once)
        let mut keys = std::collections::BTreeSet::new();
        for m in &self.machines {
            if !keys.insert(m.key.as_str()) {
                wrong.push(format!("machines: the key {:?} twice", m.key));
            }
        }
        let mut keys = std::collections::BTreeSet::new();
        for u in &self.upgrades {
            if !keys.insert(u.key.as_str()) {
                wrong.push(format!("upgrades: the key {:?} twice", u.key));
            }
        }
        unique(self.groups.iter().map(|g| g.id).collect(), "groups", &mut wrong);
        // (the store's file packs a thing in a u16: materials under 0x4000, items and groups
        // under it too: Thing::pack)
        if self.materials.iter().any(|(m, _)| *m >= PACKED_ID_END)
            || self.groups.iter().any(|g| g.id >= PACKED_ID_END)
        {
            wrong.push(format!("materials and groups: ids under {PACKED_ID_END:#x}"));
        }
        if self.house_kinds == 0 || self.crate_stack == 0 || self.picking.seconds == 0 {
            wrong.push("the Crates: the house's kinds and a stack; picking: its seconds".into());
        }
        for m in &self.machines {
            wrong.extend(self.check_machine(m));
        }
        if self.carry.load == 0 || self.carry.walk_seconds == 0 || self.carry.fly_seconds == 0 {
            wrong.push("carrying: a load and the walking times".into());
        }
        for c in &self.clearing {
            for (m, _) in c.drops.iter().chain(&c.extra) {
                if self.material_name(*m).is_none() {
                    wrong.push(format!("clearing {}: material {m} has no name", c.obstacle.key()));
                }
            }
        }
        let mut keys = std::collections::BTreeSet::new();
        for k in &self.keepers {
            if !keys.insert(k.key.as_str()) {
                wrong.push(format!("keepers: the key {:?} twice", k.key));
            }
            if let Some(times) = k.job.speeds_up()
                && !SPEED_UP_TIMES.contains(&times)
            {
                wrong.push(format!(
                    "keeper {}: {times} times as fast ({}–{})",
                    k.key,
                    SPEED_UP_TIMES.start(),
                    SPEED_UP_TIMES.end()
                ));
            }
        }
        if self.keepers.iter().filter(|k| k.job.speeds_up().is_some()).count() > 1 {
            wrong.push("keepers: two speed things up (the island keeps one spot sped up)".into());
        }
        for c in &self.clearing {
            if c.seconds == 0 || c.seconds > MAX_CYCLE_SECONDS {
                wrong.push(format!("clearing {}: {} s (1–{MAX_CYCLE_SECONDS})", c.obstacle.key(), c.seconds));
            }
            if c.fitting.is_empty() {
                wrong.push(format!("clearing {}: nobody can clear it", c.obstacle.key()));
            }
        }
        wrong
    }

    /// What's wrong with machine kind `m`, by its [`Role`].
    fn check_machine(&self, m: &MachineDef) -> Vec<String> {
        let named_cost = m.cost.iter().all(|(id, _)| self.material_name(*id).is_some());
        match &m.role {
            Role::Building { over, works, steps } => self.check_building(m, *over, works, steps),
            Role::Crate { kinds } => {
                if *kinds == 0 || m.size != (1, 1) || !named_cost {
                    vec![format!("crate {}: some kinds, 1 x 1, a named cost", m.name)]
                } else {
                    Vec::new()
                }
            }
            Role::Plant(p) => {
                // (a plant ripens one fruit at a time, up to its most, within a cycle's limit)
                let mut wrong = Vec::new();
                if m.size != (1, 1) || !m.cost.is_empty() || !self.knows(Want::One(p.fruit)) || p.most == 0 {
                    wrong.push(format!("plant {}: 1 x 1, no cost, a known fruit, some on it", m.name));
                }
                if p.seconds == 0 || p.seconds > MAX_CYCLE_SECONDS {
                    wrong.push(format!("plant {}: {} s (1–{MAX_CYCLE_SECONDS})", m.name, p.seconds));
                }
                wrong
            }
            Role::Machine { inputs, works, .. } => self.check_works(m, false, inputs, works, named_cost),
            Role::Node { works, .. } => self.check_works(m, true, &[], works, named_cost),
        }
    }

    /// What's wrong with machine or node `m` (`node`) taking `inputs` and running by `works`: a
    /// node is worked like a farm (up to a cycle's limit, nothing taken in, one tile, free, never
    /// alone: G5); a machine crafts (up to a craft's limit, from its inputs, alone too, G7, never
    /// slower worked).
    fn check_works(
        &self,
        m: &MachineDef,
        node: bool,
        inputs: &[(Want, u16)],
        works: &Works,
        named_cost: bool,
    ) -> Vec<String> {
        let mut wrong = Vec::new();
        let most = if node { MAX_CYCLE_SECONDS } else { MAX_CRAFT_SECONDS };
        if works.seconds == 0 || works.seconds > most {
            wrong.push(format!("machine {}: {} s (1–{most})", m.name, works.seconds));
        }
        let shaped = if node { m.size == (1, 1) && m.cost.is_empty() } else { !inputs.is_empty() };
        if m.size.0 == 0 || m.size.1 == 0 || works.holds == 0 || m.outputs().is_empty() || !shaped {
            wrong.push(if node {
                format!("node {}: 1 x 1, no cost, a box, outputs", m.name)
            } else {
                format!("machine {}: a size, a box, inputs and outputs", m.name)
            });
        }
        // (a node's rate_worked may be 0: then only stars move it, review S3)
        let rates_ok = if node {
            works.rate_alone == 0
        } else {
            works.rate_alone > 0 && works.rate_worked >= works.rate_alone
        };
        if !rates_ok {
            wrong.push(format!(
                "machine {}: its rates (a node: none alone; a machine: some alone, no less worked)",
                m.name
            ));
        }
        let named = named_cost
            && inputs.iter().all(|&(w, _)| self.knows(w))
            && m.outputs().iter().all(|&(t, _)| self.knows(Want::One(t)));
        if !named {
            wrong.push(format!("machine {}: a material with no name, or an unknown group", m.name));
        }
        // (a sized node's batch is its outputs times the largest size)
        let too_big = |n: u16| n == 0 || n > works.holds;
        if inputs.iter().map(|&(_, n)| n).chain(m.batch(NodeSize::Large).map(|(_, n)| n)).any(too_big) {
            wrong.push(format!("machine {}: a batch bigger than its boxes", m.name));
        }
        wrong
    }

    /// What's wrong with building `b` ([`Role::Building`] over `over`, running by `works`, with
    /// `steps`): it stands over a node, centred (an odd size each way), runs alone at every step
    /// (G7) and never slower worked, and its box holds a batch of the largest node at every step.
    fn check_building(
        &self,
        b: &MachineDef,
        over: MachineKind,
        works: &Works,
        steps: &[MachineStep],
    ) -> Vec<String> {
        let mut wrong = Vec::new();
        let Some(node) = self.machine(over).filter(|n| matches!(n.role, Role::Node { .. })) else {
            return vec![format!("building {}: it must stand over a node", b.name)];
        };
        if b.size.0 % 2 == 0 || b.size.1 % 2 == 0 {
            wrong.push(format!("building {}: an odd size each way", b.name));
        }
        if works.seconds == 0 || works.seconds > MAX_CYCLE_SECONDS {
            wrong.push(format!("building {}: {} s (1–{MAX_CYCLE_SECONDS})", b.name, works.seconds));
        }
        let batch = node.batch(NodeSize::Large).map(|(_, n)| n).max().unwrap_or(0);
        let named = |list: &[(MaterialId, u16)]| list.iter().all(|(id, _)| self.material_name(*id).is_some());
        let levels = std::iter::once((works.rate_alone, works.rate_worked, works.holds, &b.cost))
            .chain(steps.iter().map(|s| (s.rate_alone, s.rate_worked, s.holds, &s.cost)));
        for (alone, worked, holds, cost) in levels {
            if alone == 0 || worked < alone || holds < batch || !named(cost) {
                wrong.push(format!(
                    "building {}: each step runs alone, no slower worked, holds a batch, costs named materials",
                    b.name
                ));
                break;
            }
        }
        wrong
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stand_in_keeps_the_design_limits() {
        assert_eq!(Catalog::stand_in().check(), Vec::<String>::new());
    }

    #[test]
    fn check_finds_long_timers() {
        let mut c = Catalog::stand_in();
        c.crops[0].seconds = 31 * 60;
        c.recipes[0].seconds = 6 * 60;
        assert_eq!(c.check().len(), 2);
    }

    #[test]
    fn the_first_badge_offers_q13s_set() {
        let c = Catalog::stand_in();
        let effects: Vec<Effect> = c.upgrades.iter().filter(|u| u.badges == 1).map(|u| u.effect).collect();
        assert_eq!(effects.len(), 3, "the mine's cart retired (F12)");
        assert!(effects.contains(&Effect::Machine));
        assert!(effects.iter().any(|e| matches!(e, Effect::Space(_))));
        assert!(effects.iter().any(|e| matches!(e, Effect::FarmBin(_))));
        assert!(c.upgrade(1).is_none(), "upgrade 1 retired, never reused");
    }

    #[test]
    fn an_ore_rock_leaves_two_or_three_ore_and_a_stone() {
        let c = Catalog::stand_in();
        let rule = c.clearing(Obstacle::OreRock).unwrap();
        let mut seen = std::collections::BTreeSet::new();
        for roll in 0..64u64 {
            let d = rule.drops_at(roll.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            assert_eq!(d.iter().find(|(m, _)| *m == STONE), Some(&(STONE, 1)));
            seen.insert(d.iter().find(|(m, _)| *m == IRON_ORE).map(|&(_, n)| n));
        }
        assert_eq!(seen, [Some(2), Some(3)].into(), "two or three, by the roll");
        assert_eq!(rule.drop_range(), vec![(IRON_ORE, 2, 3), (STONE, 1, 1)]);
    }

    #[test]
    fn a_crate_and_a_plant_are_checked() {
        let mut c = Catalog::stand_in();
        let k = |c: &Catalog, kind| c.machines.iter().position(|m| m.kind == kind).unwrap();
        let (crate_k, tree_k) = (k(&c, WOODEN_CRATE), k(&c, APRICORN_TREES[0]));
        c.machines[crate_k].role = Role::Crate { kinds: 0 };
        assert_eq!(c.check().len(), 1, "a crate holding no kinds");
        c.machines[crate_k].role = Role::Crate { kinds: 10 };
        let Role::Plant(plant) = &mut c.machines[tree_k].role else { unreachable!("a tree is a plant") };
        plant.most = 0;
        plant.seconds = 0;
        assert_eq!(c.check().len(), 2, "a plant holding none, ripening in no time");
    }

    #[test]
    fn a_building_is_checked() {
        let mut c = Catalog::stand_in();
        let k = c.machines.iter().position(|m| m.kind == MINE).unwrap();
        fn step(c: &mut Catalog, k: usize) -> &mut MachineStep {
            match &mut c.machines[k].role {
                Role::Building { steps, .. } => &mut steps[1],
                _ => unreachable!("the Mine is a building"),
            }
        }
        step(&mut c, k).rate_alone = 0;
        assert_eq!(c.check().len(), 1, "a step that doesn't run alone");
        step(&mut c, k).rate_alone = 2;
        c.machines[k].size = (2, 3);
        assert_eq!(c.check().len(), 1, "not centred on its node");
        c.machines[k].size = (3, 3);
        if let Role::Building { over, .. } = &mut c.machines[k].role {
            *over = SAWMILL;
        }
        assert_eq!(c.check().len(), 1, "over a machine that isn't a node");
    }
}
