//! The forest (F19): what stands on every tile of a land, **rolled** once from a plan's seed and
//! numbers ([`LandPlan::new`]) and then **kept** by an island for good (the store file's
//! `0x0019 forest`), so a plan whose numbers change later never reshuffles a player's uncleared
//! land. The roll's rules (the scatter, the nodes, their sizes) live here and run only to make a
//! forest; every question about a tile reads one, through [`super::Land`].

use std::collections::BTreeMap;

use super::{AreaShort, Cleared, LAND_MAX, LandPlan, NodeSize, Obstacle, Tile};
use crate::catalog::MachineKind;

/// What stands on one tile (F19): the obstacle covering it, and the node there (its kind and the
/// size the land gives it), if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cover {
    pub obstacle: Option<Obstacle>,
    pub node: Option<(MachineKind, NodeSize)>,
}

/// What stands on every tile of a land (F19), row by row, `size.0` tiles a row. A tile may be
/// **not rolled** (`None`): one a land grown to the forest's size never had (a land made narrower
/// one way while bigger the other: re-review N1). It is off the land ([`super::Land::on_land`])
/// until a plan that has it rolls it ([`Forest::grown_for`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forest {
    size: (u16, u16),
    /// The seed it was rolled with: what a tile gives when cleared is rolled from it
    /// ([`Forest::tile_roll`]), so that doesn't change with the plan either.
    seed: u64,
    tiles: Vec<Option<Cover>>,
    /// The tiles that hold a node, row by row (worked out once, when it is made or read: review
    /// F4, so counting the nodes or finding the seen ones never scans every tile).
    nodes: Vec<Tile>,
    /// How many tiles aren't rolled (worked out once with `nodes`: a forest with none grows only
    /// when a plan is bigger, so [`Forest::grown_for`] needn't look at every tile each run).
    unrolled: usize,
}

impl Forest {
    /// A forest of `size` with `tiles` row by row (crate::file reads one; a tile `None`: not
    /// rolled): `None` when the tiles don't fill it or the size is off (0, or past [`LAND_MAX`]).
    pub fn new(size: (u16, u16), seed: u64, tiles: Vec<Option<Cover>>) -> Option<Forest> {
        let sound = size.0 > 0 && size.1 > 0 && size.0 <= LAND_MAX && size.1 <= LAND_MAX;
        (sound && tiles.len() == usize::from(size.0) * usize::from(size.1))
            .then(|| Forest::of(size, seed, tiles))
    }

    /// `new` without the checks, for the forests made here (a plan's size is checked already).
    pub(super) fn of(size: (u16, u16), seed: u64, tiles: Vec<Option<Cover>>) -> Forest {
        let width = usize::from(size.0);
        let nodes = tiles
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_some_and(|c| c.node.is_some()))
            .map(|(i, _)| ((i % width) as u16, (i / width) as u16))
            .collect();
        let unrolled = tiles.iter().filter(|c| c.is_none()).count();
        Forest { size, seed, tiles, nodes, unrolled }
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// What `tile` holds: `None` off the forest or not rolled.
    pub fn get(&self, (x, z): Tile) -> Option<Cover> {
        if x >= self.size.0 || z >= self.size.1 {
            return None;
        }
        self.tiles[usize::from(z) * usize::from(self.size.0) + usize::from(x)]
    }

    /// Every tile's cover, row by row (`None`: not rolled).
    pub fn tiles(&self) -> &[Option<Cover>] {
        &self.tiles
    }

    /// The tiles that hold a node, row by row.
    pub fn nodes(&self) -> &[Tile] {
        &self.nodes
    }

    /// A number of `tile`'s own, the same on every load (for what a tile gives when cleared:
    /// crate::catalog::Clearing::drops_at).
    pub fn tile_roll(&self, tile: Tile) -> u64 {
        tile_hash(self.seed ^ DROP_SALT, tile)
    }

    /// This forest with every tile of `plan`'s land it hasn't rolled yet rolled (a later update
    /// made the land bigger: review F1, re-review N1), `None` when it has rolled them all. It
    /// grows to the larger size each way: a rolled tile stays as it is, a tile the plan has and
    /// the forest hadn't rolled is the plan's own roll (its node left out once the forest holds
    /// [`crate::factory::NODES_MAX`]: an island can't hold more), and a tile neither has stays
    /// not rolled. The island keeps it from then on (crate::Island::keep_forest), so each tile
    /// is written down once, at its first run, and a plan changed again later moves nothing.
    pub(crate) fn grown_for(&self, plan: &LandPlan) -> Option<Forest> {
        let (pw, ph) = plan.size();
        let fits = pw <= self.size.0 && ph <= self.size.1;
        // (a tile of the plan not rolled: past the forest's edge, or one it holds unrolled)
        if fits && (self.unrolled == 0 || (0..ph).all(|z| (0..pw).all(|x| self.get((x, z)).is_some()))) {
            return None;
        }
        let size = (pw.max(self.size.0), ph.max(self.size.1));
        let mut nodes = self.nodes.len();
        let tiles = (0..size.1)
            .flat_map(|z| (0..size.0).map(move |x| (x, z)))
            .map(|t| {
                if let Some(kept) = self.get(t) {
                    return Some(kept);
                }
                let mut cover = plan.fresh.get(t)?;
                if cover.node.is_some() {
                    if nodes < crate::factory::NODES_MAX {
                        nodes += 1;
                    } else {
                        cover.node = None;
                    }
                }
                Some(cover)
            })
            .collect();
        Some(Forest::of(size, self.seed, tiles))
    }
}

/// Mixed into the seed for the nodes' scatter, so it doesn't follow the obstacles' own.
const NODE_SALT: u64 = 0x4E0D_E5CA_77E2_0001;
/// Mixed into the seed for what a tile gives when cleared.
const DROP_SALT: u64 = 0xD209_E5CA_77E2_0003;
/// Mixed into the seed (with the kind) for where an area's nodes stand.
const AREA_SALT: u64 = 0xA4EA_E5CA_77E2_0004;

/// The roll: what a plan's numbers put on each tile. Only [`LandPlan::new`] runs it.
impl LandPlan {
    /// What its seed and numbers put on every tile: the forest a new island keeps (F19).
    pub(super) fn roll(&self) -> Forest {
        let (w, h) = self.size;
        let tiles = (0..h)
            .flat_map(|z| (0..w).map(move |x| (x, z)))
            .map(|t| {
                Some(Cover {
                    obstacle: self.rolled_obstacle_at(t),
                    node: self.rolled_node_at(t).map(|kind| (kind, self.rolled_size_at(t))),
                })
            })
            .collect();
        Forest::of(self.size, self.seed, tiles)
    }

    /// The node the plan's numbers put on `tile`, if any: placed by hand
    /// ([`super::LandShape::node_edits`]), else one an area holds
    /// ([`super::LandShape::area_nodes`]), else by a scatter of its own (the obstacles' roll
    /// salted) over the tiles the obstacles' scatter covers, so the same plan always holds the
    /// same nodes. Never in the start. A hidden kind only under a covered tile (an edit on open
    /// ground places none); one seen from afar on the tile it was rolled on, or any tile an edit
    /// names.
    fn rolled_node_at(&self, tile: Tile) -> Option<MachineKind> {
        let covered = self.covered_at(tile).is_some();
        if let Some(&edit) = self.node_edits.get(&tile) {
            let in_start = self.start.iter().any(|r| r.contains(tile));
            return edit.filter(|k| !in_start && self.has_tile(tile) && (covered || self.seen.contains(k)));
        }
        if let Some(&kind) = self.in_areas.get(&tile) {
            return Some(kind);
        }
        if !covered {
            return None;
        }
        pick(tile_hash(self.seed ^ NODE_SALT, tile), &self.nodes)
    }

    /// The size the plan's numbers give a node on `tile` (the ore piece, F8; F18): set by hand
    /// ([`super::LandShape::size_edits`]), else by how far it stands from home
    /// ([`super::LandShape::size_from_home`]; small when none).
    fn rolled_size_at(&self, tile: Tile) -> NodeSize {
        if let Some(&size) = self.size_edits.get(&tile) {
            return size;
        }
        let d = |a: u16, b: u16| u32::from(a.abs_diff(b));
        let far = d(tile.0, self.home.0).pow(2) + d(tile.1, self.home.1).pow(2);
        self.size_from_home
            .iter()
            .filter(|&&(_, from)| far >= u32::from(from).pow(2))
            .map(|&(size, _)| size)
            .max()
            .unwrap_or_default()
    }

    /// What the plan's numbers put over `tile`: nothing in a start rectangle, nothing where a
    /// node seen from afar stands (F15: so in a forest, a node on open ground **is** a seen
    /// one, review F3), else the hand edit, else the scatter.
    fn rolled_obstacle_at(&self, tile: Tile) -> Option<Obstacle> {
        let covered = self.covered_at(tile)?;
        let seen = !self.seen.is_empty() && self.rolled_node_at(tile).is_some_and(|k| self.seen.contains(&k));
        (!seen).then_some(covered)
    }

    /// What the edits and the scatter put on `tile` (nothing in a start rectangle), before a node
    /// seen from afar takes its place.
    fn covered_at(&self, tile: Tile) -> Option<Obstacle> {
        if !self.has_tile(tile) || self.start.iter().any(|r| r.contains(tile)) {
            return None;
        }
        if let Some(&edit) = self.edits.get(&tile) {
            return edit;
        }
        pick(tile_hash(self.seed, tile), &self.density)
    }

    /// [`super::LandShape::area_nodes`] placed (in [`LandPlan::new`], before the last roll): in
    /// each area, kind by kind in the kinds' order (a kind added later moves no earlier one), up
    /// to its count less those of the kind placed there by hand, on a covered tile its own
    /// scatter picks (64 tries each) that holds no node yet and that a new island's reach doesn't
    /// touch. An area that ends with fewer than asked while a free tile was left (the tries
    /// missed it) is noted in [`LandPlan::areas_short`]: the rule stays as it is (so a land never
    /// moves a stone by being read again), and whoever reads the land says so (the ore piece's
    /// re-review N3).
    pub(super) fn place_in_areas(&mut self) {
        // (a new island's reach, on the forest rolled before the area nodes are placed: sound,
        // because a stone placed here never has or touches it, so placing one changes nothing it
        // would say)
        let reach = crate::reach::Reach::of(&self.fresh_land(), &Cleared::default());
        // (a tile an area's node may take: covered, no node yet, not edited, out of reach)
        let free = |plan: &LandPlan, placed: &BTreeMap<Tile, MachineKind>, t: Tile| {
            plan.covered_at(t).is_some()
                && !placed.contains_key(&t)
                && !plan.node_edits.contains_key(&t)
                && plan.rolled_node_at(t).is_none()
                && !reach.touches(t)
                && !reach.has(t)
        };
        let mut placed = BTreeMap::new();
        let mut short = Vec::new();
        for (i, area) in self.areas.iter().enumerate() {
            let r = area.rect;
            for &(kind, count) in &self.area_nodes {
                let by_hand = self
                    .node_edits
                    .iter()
                    .filter(|&(&t, &k)| k == Some(kind) && r.contains(t) && self.rolled_node_at(t).is_some())
                    .count();
                let mut left = usize::from(count).saturating_sub(by_hand);
                for k in 0..u16::from(count) * 64 {
                    if left == 0 {
                        break;
                    }
                    let h = tile_hash(self.seed ^ AREA_SALT ^ (u64::from(kind) << 40), (i as u16, k));
                    let t = (
                        r.at.0 + (h % u64::from(r.size.0)) as u16,
                        r.at.1 + ((h >> 32) % u64::from(r.size.1)) as u16,
                    );
                    if free(self, &placed, t) {
                        placed.insert(t, kind);
                        left -= 1;
                    }
                }
                // (fewer than asked: short only if a free tile was left, not in an area the
                // start or a new island's reach fills, which holds none by design)
                let tiles = (r.at.1..r.at.1 + r.size.1)
                    .flat_map(|z| (r.at.0..r.at.0 + r.size.0).map(move |x| (x, z)));
                if left > 0 && tiles.clone().any(|t| free(self, &placed, t)) {
                    short.push(AreaShort { area: i, kind, asked: count, missing: left as u8 });
                }
            }
        }
        self.in_areas = placed;
        self.short = short;
    }
}

/// The scatter: one number in 0–999 from a tile's `hash`, the shares laid end to end; what it
/// lands in, if any (the rest is none). Rust note: `K: Copy` lets one function serve the
/// obstacles and the nodes (any kind of thing that can be copied).
fn pick<K: Copy>(hash: u64, shares: &[(K, u16)]) -> Option<K> {
    let mut roll = (hash % 1000) as u16;
    for &(kind, share) in shares {
        if roll < share {
            return Some(kind);
        }
        roll -= share;
    }
    None
}

/// A tile's number from the seed (SplitMix64's mix of the seed and the tile): the same on every
/// machine.
fn tile_hash(seed: u64, (x, z): Tile) -> u64 {
    let mut z64 = seed ^ (u64::from(x) << 32 | u64::from(z)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z64 = (z64 ^ (z64 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z64 = (z64 ^ (z64 >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z64 ^ (z64 >> 31)
}
