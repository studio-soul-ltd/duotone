//! The island's land as the view draws it (docs/POCKET_DIMENSION.md "Plan: piece 4c-1"): one
//! plate for the whole land (the grass and the earth sides round its outside edge), and what
//! covers it, drawn in **chunks** of [`CHUNK`] × [`CHUNK`] tiles so only the chunks in view are
//! drawn.
//!
//! **Which tile holds what** is the rules' ([`duo_pocket::Land::obstacle_at`], on the island's own
//! forest the layout carries: F19) less what the layout says is cleared, so the picture and the
//! rules can't disagree. The plan is the caller's
//! (the land file, read by `duo-pocket-data`: the same plan the C API hands the rules).

use duo_pocket::land::Rect;
use std::sync::Arc;

use duo_pocket::{Cleared, Forest, LandPlan, Obstacle, Tile};

use super::kit::Kit;
use super::layout::{LandLayout, MachineLayout, MachineState, SeenLayout};
use super::place::{hash01, Builder, GRASS_SHADE, RIM_BAND, SIDE_DEPTH, SIDE_SHADE};
use crate::model::{Mesh, Model, TILE_UNITS};
use crate::vec3::V3;

/// The middle of a machine's tiles on the ground, world units.
pub(super) fn machine_middle(m: &MachineLayout) -> V3 {
    let t = TILE_UNITS;
    [
        (f32::from(m.tile[0]) + f32::from(m.size[0]) / 2.0) * t,
        0.0,
        (f32::from(m.tile[1]) + f32::from(m.size[1]) / 2.0) * t,
    ]
}

/// Tiles each way in one chunk of obstacles.
pub const CHUNK: u16 = 16;

/// How far from the middle of the tile it clears a worker stands, tiles (in the open neighbour,
/// near the side they share).
pub const WORKER_OFF: f32 = 0.8;
/// How far from the middle of the tile it clears a worker stands when no neighbour is open,
/// tiles (on the tile's own edge).
pub const OWN_EDGE: f32 = 0.45;

/// Which side of a tile it clears a worker stands on ([`Land::worker_at`]).
///
/// The camera stands south-east (`camera::YAW_DEG`), so on the screen the north and west
/// neighbours are behind a tile, the south and east ones in front of it, and the south-west and
/// north-east diagonals beside it, at its own depth (screen left and right).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkSide {
    /// In front: what it clears is as tall as the worker or taller (a tree), so behind it the
    /// worker would be hidden.
    Front,
    /// Beside it, else behind it, in front only when nothing else is open: what it clears is
    /// lower than the worker (a boulder, a rock, a stump), so in front the worker would hide it
    /// and its card could hardly be tapped (card tozecm3z). Beside comes first because the open
    /// ground is usually the camera's side (a tile on a meadow's north edge has the meadow south
    /// of it and forest behind): its south-west diagonal is then open, where behind is not.
    Beside,
}

impl WorkSide {
    /// The side for a worker `worker_high` world units tall clearing something `cleared_high`
    /// tall (its kit part's height).
    pub fn for_heights(cleared_high: f32, worker_high: f32) -> WorkSide {
        if cleared_high < worker_high {
            WorkSide::Beside
        } else {
            WorkSide::Front
        }
    }

    /// The neighbours a worker tries, first to last ((dx, dz): x east, z south).
    fn order(self) -> &'static [(i32, i32)] {
        match self {
            // south, east, west, north
            WorkSide::Front => &[(0, 1), (1, 0), (-1, 0), (0, -1)],
            // south-west, north-east (beside); north, west (behind); east, south (in front)
            WorkSide::Beside => &[(-1, 1), (1, -1), (0, -1), (-1, 0), (1, 0), (0, 1)],
        }
    }
}

/// The side a worker `worker_high` world units tall stands on while clearing `tile`: by the
/// heights of what covers it (its kit part) and the worker ([`WorkSide::for_heights`]); what the
/// kit doesn't draw hides nothing, so in front, as a tree.
pub fn clearing_side(land: &Land, kit: &Kit, tile: [u16; 2], worker_high: f32) -> WorkSide {
    land.obstacle_at((tile[0], tile[1]))
        .and_then(|o| kit.obstacle(o))
        .map_or(WorkSide::Front, |part| WorkSide::for_heights(part.high, worker_high))
}
/// How far outside a machine's edge a carrier stops (tiles), and how far apart it and the
/// machine's worker stand at least.
pub const END_MARGIN: f32 = 0.15;
pub const APART: f32 = 0.6;

/// The land shown: its plan, the forest on it and what has been cleared.
#[derive(Clone, Debug)]
pub struct Land {
    plan: LandPlan,
    /// What stands on its tiles: the island's own (F19), else the plan's.
    forest: Arc<Forest>,
    cleared: Cleared,
    /// The machines standing on it (their ids and tiles: piece 4c-2).
    machines: Vec<(u16, Rect)>,
    /// The tiles of the nodes seen from afar, not found yet (the ore piece, F15): open ground to
    /// the rules, but a pillar stands there.
    seen: Vec<Tile>,
}

impl Land {
    /// `plan`'s land with the island's own `forest` (F19; `None`: the plan's) and `cleared`
    /// tiles cleared (the layout's: tiles off the land do nothing).
    pub fn new(plan: LandPlan, forest: Option<Arc<Forest>>, cleared: &[[u16; 2]]) -> Land {
        let forest = forest.unwrap_or_else(|| Arc::clone(plan.fresh_land().forest()));
        let mut c = Cleared::default();
        let rules = plan.with_forest(&forest);
        for &[x, z] in cleared {
            c.set(&rules, (x, z));
        }
        Land { plan, forest, cleared: c, machines: Vec::new(), seen: Vec::new() }
    }

    /// The rules' land: which tile holds what (duo_pocket::Land).
    pub fn rules(&self) -> duo_pocket::Land<'_> {
        self.plan.with_forest(&self.forest)
    }

    /// `tile` is on the land: the rules' answer (the plan has it and the island's forest has
    /// rolled it: re-review 2, R1), so the view never puts a ghost or a worker where the rules
    /// see no land.
    pub fn on_land(&self, tile: Tile) -> bool {
        self.rules().on_land(tile)
    }

    /// The same land with `machines` standing on it (their ids and tiles).
    pub fn with_machines(mut self, machines: &[MachineLayout]) -> Land {
        self.machines = machines
            .iter()
            .map(|m| (m.id, Rect { at: (m.tile[0], m.tile[1]), size: (m.size[0], m.size[1]) }))
            .collect();
        self
    }

    /// The same land with the nodes `seen` from afar standing on it (not found yet).
    pub fn with_seen(mut self, seen: &[SeenLayout]) -> Land {
        self.seen = seen.iter().map(|s| (s.tile[0], s.tile[1])).collect();
        self
    }

    /// A node seen from afar, not found yet, stands on `tile`.
    pub fn seen_at(&self, tile: Tile) -> bool {
        self.seen.contains(&tile)
    }

    /// The tiles of the nodes seen from afar, not found yet.
    pub fn seen(&self) -> &[Tile] {
        &self.seen
    }

    /// The machine standing on `tile` (its id), if any.
    pub fn machine_at(&self, tile: Tile) -> Option<u16> {
        self.machines.iter().find(|(_, r)| r.contains(tile)).map(|(id, _)| *id)
    }

    /// The machines and their tiles.
    pub fn machines(&self) -> &[(u16, Rect)] {
        &self.machines
    }

    /// Where a Pokémon working the machine on `r` stands (tiles, world): just outside the middle
    /// of its first open side of north, east, west and south. **Behind it first**, away from the
    /// camera (unlike a tile being cleared, [`Land::worker_at`]): a machine is low and is what
    /// the player taps, so it stays in front and its worker shows above it. `held` says a tile
    /// the places hold (the house, a station, a decoration: the land doesn't know them).
    pub fn beside(&self, r: Rect, held: &dyn Fn(Tile) -> bool) -> (f32, f32) {
        let (x0, z0) = (i32::from(r.at.0), i32::from(r.at.1));
        let (w, d) = (i32::from(r.size.0), i32::from(r.size.1));
        let (cx, cz) = (x0 as f32 + w as f32 / 2.0, z0 as f32 + d as f32 / 2.0);
        let half = WORKER_OFF / 2.0;
        let open = |tiles: Vec<(i32, i32)>| {
            tiles.into_iter().all(|(x, z)| {
                let Some(tile) = u16::try_from(x).ok().zip(u16::try_from(z).ok()) else { return false };
                self.on_land(tile)
                    && self.obstacle_at(tile).is_none()
                    && self.machine_at(tile).is_none()
                    && !self.seen_at(tile)
                    && !held(tile)
            })
        };
        let sides = [
            ((cx, z0 as f32 - half), open((x0..x0 + w).map(|x| (x, z0 - 1)).collect())),
            ((x0 as f32 + w as f32 + half, cz), open((z0..z0 + d).map(|z| (x0 + w, z)).collect())),
            ((x0 as f32 - half, cz), open((z0..z0 + d).map(|z| (x0 - 1, z)).collect())),
            ((cx, z0 as f32 + d as f32 + half), open((x0..x0 + w).map(|x| (x, z0 + d)).collect())),
        ];
        // (no side open, as for a node in the forest: on its own tiles' south edge, never inside
        // an obstacle: review S2)
        let own_edge = (cx, z0 as f32 + d as f32 - END_MARGIN);
        sides.into_iter().find(|&(_, ok)| ok).map_or(own_edge, |(at, _)| at)
    }

    /// Where a carrier stops at the end on `tile` (tiles, world), coming from `toward`: a
    /// machine's edge where its path meets it, [`END_MARGIN`] out (not inside it, so the machine
    /// stays to tap), moved along that edge off its worker's spot ([`Land::beside`], `held` as
    /// there); else the tile's middle (the house's door).
    pub fn end_at(&self, tile: [u16; 2], toward: (f32, f32), held: &dyn Fn(Tile) -> bool) -> (f32, f32) {
        let mid = (f32::from(tile[0]) + 0.5, f32::from(tile[1]) + 0.5);
        let Some(&(id, r)) =
            self.machine_at((tile[0], tile[1])).and_then(|id| self.machines.iter().find(|(m, _)| *m == id))
        else {
            return mid;
        };
        // (open: on the land, nothing covering it, not held, no machine but this one)
        let open = |(x, z): (f32, f32)| {
            self.tile_at((x, z)).is_some_and(|t| {
                self.obstacle_at(t).is_none() && self.machine_at(t).is_none_or(|m| m == id) && !held(t)
            })
        };
        let c =
            (f32::from(r.at.0) + f32::from(r.size.0) / 2.0, f32::from(r.at.1) + f32::from(r.size.1) / 2.0);
        let (dx, dz) = (toward.0 - c.0, toward.1 - c.1);
        // just outside its edge where the path meets it, or (that tile covered, as round a node in
        // the forest: review S2) just inside it
        let at_edge = |margin: f32| {
            let reach =
                |d: f32, half: f32| if d.abs() < 1e-4 { f32::INFINITY } else { (half + margin) / d.abs() };
            let (tx, tz) = (reach(dx, f32::from(r.size.0) / 2.0), reach(dz, f32::from(r.size.1) / 2.0));
            let t = tx.min(tz).min(1.0);
            ((c.0 + dx * t, c.1 + dz * t), tz <= tx)
        };
        let (outside, along_x) = at_edge(END_MARGIN);
        let stop = if open(outside) { outside } else { at_edge(-END_MARGIN).0 };
        let worker = self.beside(r, held);
        if (stop.0 - worker.0).hypot(stop.1 - worker.1) >= APART {
            return stop;
        }
        // along its edge (a north or south edge: x; an east or west one: z), away from the worker
        // by as much as it takes to stand APART, else the other way; on open land only
        let (along, across) = if along_x {
            (stop.0 - worker.0, stop.1 - worker.1)
        } else {
            (stop.1 - worker.1, stop.0 - worker.0)
        };
        let need = (APART * APART - across * across).max(0.0).sqrt() + 0.01;
        let away = if along >= 0.0 { 1.0 } else { -1.0 };
        [away, -away]
            .into_iter()
            .map(
                |dir| if along_x { (worker.0 + dir * need, stop.1) } else { (stop.0, worker.1 + dir * need) },
            )
            .find(|&at| open(at))
            .unwrap_or_else(|| {
                // (no room beside it either: the middle of an edge farthest from the worker, just
                // outside it when that is open land, else just inside, as at a node boxed in by
                // trees: reviews R1, R2-3)
                let (x0, z0) = (f32::from(r.at.0), f32::from(r.at.1));
                let (x1, z1) = (x0 + f32::from(r.size.0), z0 + f32::from(r.size.1));
                let far = |p: (f32, f32)| (p.0 - worker.0).hypot(p.1 - worker.1);
                let edges = |m: f32| [(c.0, z0 - m), (c.0, z1 + m), (x0 - m, c.1), (x1 + m, c.1)];
                let farther = |best: (f32, f32), p: (f32, f32)| if far(p) > far(best) { p } else { best };
                let inside = edges(-END_MARGIN);
                edges(END_MARGIN)
                    .into_iter()
                    .filter(|&p| open(p))
                    .reduce(farther)
                    .filter(|&p| far(p) >= APART)
                    .unwrap_or_else(|| inside.into_iter().fold(inside[0], farther))
            })
    }

    pub fn plan(&self) -> &LandPlan {
        &self.plan
    }

    /// What covers `tile` now (`None`: open ground, or off the land).
    pub fn obstacle_at(&self, tile: Tile) -> Option<Obstacle> {
        self.cleared.obstacle_at(&self.rules(), tile)
    }

    /// The land's tiles across and deep.
    pub fn size(&self) -> (u16, u16) {
        self.plan.size()
    }

    /// The land's rectangle, world units: (min x, min z), (max x, max z).
    pub fn area(&self) -> ([f32; 2], [f32; 2]) {
        let (w, d) = self.size();
        ([0.0, 0.0], [f32::from(w) * TILE_UNITS, f32::from(d) * TILE_UNITS])
    }

    /// The land's tile under a point (tiles, world), if on the land.
    pub fn tile_at(&self, (x, z): (f32, f32)) -> Option<Tile> {
        let (w, d) = self.size();
        (x >= 0.0 && z >= 0.0 && x < f32::from(w) && z < f32::from(d)).then_some((x as u16, z as u16))
    }

    /// Where a Pokémon clearing `tile` stands (tiles, world): on the first open neighbour in
    /// `side`'s order ([`WorkSide`]), [`WORKER_OFF`] from the tile's middle each way it lies (near
    /// the side or corner they share); with none open, on the tile's own edge toward the first.
    pub fn worker_at(&self, [x, z]: [u16; 2], side: WorkSide) -> (f32, f32) {
        let (mx, mz) = (f32::from(x) + 0.5, f32::from(z) + 0.5);
        let open = |&(dx, dz): &(i32, i32)| {
            let (nx, nz) = (i32::from(x) + dx, i32::from(z) + dz);
            let tile = (u16::try_from(nx).ok()?, u16::try_from(nz).ok()?);
            (self.on_land(tile) && self.obstacle_at(tile).is_none() && !self.seen_at(tile))
                .then_some((dx as f32, dz as f32))
        };
        let order = side.order();
        match order.iter().find_map(open) {
            Some((dx, dz)) => (mx + dx * WORKER_OFF, mz + dz * WORKER_OFF),
            None => (mx + order[0].0 as f32 * OWN_EDGE, mz + order[0].1 as f32 * OWN_EDGE),
        }
    }

    /// The machines and the nodes seen from afar as one model: each machine from the kit's
    /// `machines` by what it is doing ([`Kit::machine_look`]), on its tiles' middle, turned, its
    /// node's spread on the ground round the node's tile; each node seen, not found, its pillar
    /// and spread on its tile. A kind the kit lacks isn't drawn (its tiles are still taken).
    /// A machine whose model moves adds only its still part here: its moving pieces are
    /// [`super::animated`]'s.
    pub fn machines_model(&self, kit: &Kit, land: &LandLayout) -> Model {
        let mut b = Builder::default();
        let t = TILE_UNITS;
        let middle = |tile: [u16; 2]| [(f32::from(tile[0]) + 0.5) * t, 0.0, (f32::from(tile[1]) + 0.5) * t];
        let spread = |b: &mut Builder, key: &Option<String>, tile: [u16; 2]| {
            if let Some(part) = key.as_deref().and_then(|k| kit.machine(k)) {
                b.add_part("spread", part, middle(tile), 0);
            }
        };
        for m in &land.machines {
            if let Some(node) = m.node {
                spread(&mut b, &m.spread, node);
            }
            let Some(part) = kit.machine_look(&m.kind, m.state) else { continue };
            let name = format!("machine {}", m.kind);
            match &part.motion {
                Some(motion) => {
                    b.add_model(&format!("{name} still"), &motion.still, machine_middle(m), m.turn);
                }
                None => b.add_part(&name, part, machine_middle(m), m.turn),
            }
        }
        for s in &land.seen {
            spread(&mut b, &s.spread, s.tile);
            if let Some(part) = kit.machine_look(&s.kind, MachineState::Idle) {
                b.add_part(&format!("seen {}", s.kind), part, middle(s.tile), 0);
            }
        }
        b.model
    }

    /// The plate: the grass over the whole land and the earth sides round its edge.
    pub fn plate(&self, kit: &Kit) -> Model {
        let (w, d) = self.size();
        let mut b = Builder::default();
        b.add_own("grass", kit.grass.clone(), top((0.0, 0.0), (w, d)));
        let [rim, cliff] = sides((0.0, 0.0), (w, d));
        b.add_own("rim", kit.rim.clone(), rim);
        b.add_own("cliff", kit.cliff.clone(), cliff);
        b.model
    }

    /// The chunks of obstacles, row by row ([`CHUNK`] tiles each way; the last ones smaller).
    pub fn chunks(&self) -> Vec<Rect> {
        let (w, d) = self.size();
        let mut out = Vec::new();
        for z in (0..d).step_by(usize::from(CHUNK)) {
            for x in (0..w).step_by(usize::from(CHUNK)) {
                out.push(Rect { at: (x, z), size: (CHUNK.min(w - x), CHUNK.min(d - z)) });
            }
        }
        out
    }

    /// One chunk's obstacles as one model (each kind's triangles in one mesh): each stands in
    /// its tile's middle, turned a quarter turn or not by its tile (the same every time).
    pub fn chunk_model(&self, kit: &Kit, chunk: Rect) -> Model {
        let mut b = Builder::default();
        for z in chunk.at.1..chunk.at.1 + chunk.size.1 {
            for x in chunk.at.0..chunk.at.0 + chunk.size.0 {
                let Some(o) = self.obstacle_at((x, z)) else { continue };
                let Some(part) = kit.obstacle(o) else { continue };
                let at = [(f32::from(x) + 0.5) * TILE_UNITS, 0.0, (f32::from(z) + 0.5) * TILE_UNITS];
                let turn = (hash01(u32::from(x) << 16 | u32::from(z), 41) * 4.0) as u8 % 4;
                b.add_part(o.key(), part, at, turn);
            }
        }
        b.model
    }

    /// A chunk's box, world units (the tallest obstacle's height on top).
    pub fn chunk_bounds(&self, kit: &Kit, chunk: Rect) -> (V3, V3) {
        let high = Obstacle::ALL.iter().filter_map(|&o| kit.obstacle(o)).map(|p| p.high).fold(0.0, f32::max);
        let t = TILE_UNITS;
        (
            [f32::from(chunk.at.0) * t, -SIDE_DEPTH, f32::from(chunk.at.1) * t],
            [f32::from(chunk.at.0 + chunk.size.0) * t, high, f32::from(chunk.at.1 + chunk.size.1) * t],
        )
    }
}

/// The grass from `origin` (tiles) over `size` tiles: one quad, its picture repeating once a
/// tile (the grid's lines are in it).
fn top(origin: (f32, f32), size: (u16, u16)) -> Mesh {
    let t = TILE_UNITS;
    let (x0, z0) = (origin.0 * t, origin.1 * t);
    let (w, d) = (f32::from(size.0), f32::from(size.1));
    let (x1, z1) = (x0 + w * t, z0 + d * t);
    Mesh {
        positions: vec![[x0, 0.0, z1], [x1, 0.0, z1], [x1, 0.0, z0], [x0, 0.0, z0]],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        uvs: vec![[0.0, d], [w, d], [w, 0.0], [0.0, 0.0]],
        colors: vec![[GRASS_SHADE, GRASS_SHADE, GRASS_SHADE, 1.0]; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
        material: 0,
    }
}

/// The four sides of the rectangle from `origin` (tiles) over `size` tiles: the rim's band
/// along the top, then the earth below it; each side shaded by which way it faces
/// ([`SIDE_SHADE`]).
fn sides(origin: (f32, f32), size: (u16, u16)) -> [Mesh; 2] {
    let t = TILE_UNITS;
    let (x0, z0) = (origin.0 * t, origin.1 * t);
    let (x1, z1) = (x0 + f32::from(size.0) * t, z0 + f32::from(size.1) * t);
    // (from, to, outward normal, shade): south, east, north, west, each run left to right as
    // seen from outside
    let walls: [(V3, V3, V3, f32); 4] = [
        ([x0, 0.0, z1], [x1, 0.0, z1], [0.0, 0.0, 1.0], SIDE_SHADE[0]),
        ([x1, 0.0, z1], [x1, 0.0, z0], [1.0, 0.0, 0.0], SIDE_SHADE[1]),
        ([x1, 0.0, z0], [x0, 0.0, z0], [0.0, 0.0, -1.0], SIDE_SHADE[2]),
        ([x0, 0.0, z0], [x0, 0.0, z1], [-1.0, 0.0, 0.0], SIDE_SHADE[2]),
    ];
    let band = |top: f32, bottom: f32, v_per_unit: f32| {
        let mut m = Mesh::default();
        for (a, b, n, shade) in walls {
            let len = ((b[0] - a[0]).abs() + (b[2] - a[2]).abs()) / t;
            let base = m.positions.len() as u32;
            let v1 = (top - bottom) * v_per_unit;
            for (p, uv) in [
                ([a[0], bottom, a[2]], [0.0, v1]),
                ([b[0], bottom, b[2]], [len, v1]),
                ([b[0], top, b[2]], [len, 0.0]),
                ([a[0], top, a[2]], [0.0, 0.0]),
            ] {
                m.positions.push(p);
                m.normals.push(n);
                m.uvs.push(uv);
                m.colors.push([shade, shade, shade, 1.0]);
            }
            m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        m
    };
    [band(0.0, -RIM_BAND, 1.0 / RIM_BAND), band(-RIM_BAND, -SIDE_DEPTH, 1.0 / (2.0 * t))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleared_tiles_show_no_obstacle_and_chunks_cover_the_land() {
        let shape = duo_pocket::LandShape {
            density: vec![(Obstacle::Tree, 500)],
            ..duo_pocket::LandShape::open((104, 80))
        };
        let plan = LandPlan::new(shape).unwrap();
        let t = (0..80)
            .flat_map(|z| (0..104).map(move |x| (x, z)))
            .find(|&t| plan.fresh_land().obstacle_at(t).is_some())
            .unwrap();
        let land = Land::new(plan.clone(), None, &[[t.0, t.1], [500, 500]]);
        assert_eq!(land.obstacle_at(t), None);
        let chunks = land.chunks();
        assert_eq!(chunks.len(), 7 * 5, "104 / 16 → 7 across, 80 / 16 → 5 deep");
        let tiles: u32 = chunks.iter().map(|c| u32::from(c.size.0) * u32::from(c.size.1)).sum();
        assert_eq!(tiles, 104 * 80);
    }
}
