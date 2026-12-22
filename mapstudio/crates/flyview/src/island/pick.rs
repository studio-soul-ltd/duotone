//! Picking: what is under a tap or a drop on the island (the Pokémon, the tile and what stands
//! on it, the ground's point), and the nearest free ground for a drop (piece 4b-4).

use super::camera::IsoCamera;
use super::place::{self, Taken};
use super::ray::{hit_box, hit_card, hit_part, opaque_at};
use super::{kit, Island};
use crate::model::TILE_UNITS;
use crate::vec3::{add, mul, V3};

/// What a tap hit: the Pokémon whose picture is under it, the tile of ground under it, and the
/// point of ground under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Pick {
    /// The member hit, if any.
    pub member: Option<u32>,
    /// The tile under the tap, if it's on a place.
    pub tile: Option<TileHit>,
    /// The ground under the tap, if it's on a place, whatever stands there (a drop's point:
    /// piece 4b-4).
    pub ground: Option<GroundHit>,
    /// [`Island::pick_past`]: the member looked past is itself the picture [`Island::pick`] would
    /// choose under the point, its card's clear part included (a carried one let go on itself:
    /// no move).
    pub own: bool,
    /// What covers the land under the tap, if the ray meets one before any building or other
    /// standing thing (piece 4c-1): a tree, a rock … (a Pokémon in front is still `member`).
    pub obstacle: Option<ObstacleHit>,
    /// The machine under the tap (its id), if the ray meets one before any building or
    /// decoration (piece 4c-2; a Pokémon in front is still `member`). What covers the land never
    /// hides a machine ([`Island::pick`]).
    pub machine: Option<u16>,
    /// The tile of the node seen from afar, not found yet, under the tap (its pillar met before
    /// anything else standing: the ore piece, F15).
    pub node: Option<[u16; 2]>,
    /// The land's tile under the tap's ground point, whatever stands there (where a machine
    /// placed there would have its corner: piece 4c-2), if on the land.
    pub land_tile: Option<[u16; 2]>,
}

/// An obstacle of the land under a tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObstacleHit {
    /// Its tile (the land's: x across, z deep from its north-west corner).
    pub tile: [u16; 2],
    pub kind: duo_pocket::Obstacle,
}

/// A point of a place's ground.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroundHit {
    /// The place's number.
    pub place: usize,
    /// The point, as a remembered spot says it (1/[`place::SPOT_PER_TILE`] tiles from the
    /// place's north-west corner).
    pub at: [u16; 2],
}

/// A tile of a place under a tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileHit {
    /// The place's number.
    pub place: usize,
    /// The tile, from the place's north-west corner (as a decoration's `tile`).
    pub tile: [u16; 2],
    /// What stands there, if anything.
    pub taken: Option<Taken>,
}

/// The nearest standing thing along a tap's ray, of the three kinds picking tells apart.
enum Front {
    Thing(ThingHit),
    Machine(f32, u16),
    Obstacle(f32, ObstacleHit),
    Node(f32, [u16; 2]),
}

impl Front {
    fn distance(&self) -> f32 {
        match self {
            Front::Thing(t) => t.d,
            Front::Machine(d, _) | Front::Obstacle(d, _) | Front::Node(d, _) => *d,
        }
    }
}

/// A standing thing a ray met ([`Island::thing_hit`]).
#[derive(Clone, Copy)]
struct ThingHit {
    /// How far along the ray.
    d: f32,
    place: usize,
    taken: Taken,
    /// The point met.
    at: V3,
    /// Its north-west tile and tiles across and deep.
    tile: (u16, u16),
    size: (u16, u16),
}

impl Island {
    /// The nearest machine whose box (its tiles, as tall as its part) the ray from `from` along
    /// `dir` enters: (distance, its id).
    pub(super) fn machine_hit(&self, from: V3, dir: V3) -> Option<(f32, u16)> {
        self.layout
            .land
            .machines
            .iter()
            .filter_map(|m| {
                let (lo, hi) = self.machine_box(m);
                Some((hit_box(from, dir, lo, hi)?, m.id))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The box a tap picks machine `m` by (its tiles, as tall as its part): its low and high
    /// corners, world units. ([`Island::on_screen`] says where it is on the picture.)
    pub(super) fn machine_box(&self, m: &super::layout::MachineLayout) -> (V3, V3) {
        let t = TILE_UNITS;
        let high = self.kit.machine(&m.kind).map_or(t, |p| p.high + kit::LIFT);
        let lo = [f32::from(m.tile[0]) * t, 0.0, f32::from(m.tile[1]) * t];
        let hi = [lo[0] + f32::from(m.size[0]) * t, high, lo[2] + f32::from(m.size[1]) * t];
        (lo, hi)
    }

    /// The nearest node seen from afar, not found yet, whose box (its tile, as tall as its
    /// pillar) the ray enters: (distance, its tile).
    fn node_hit(&self, from: V3, dir: V3) -> Option<(f32, [u16; 2])> {
        let t = TILE_UNITS;
        self.layout
            .land
            .seen
            .iter()
            .filter_map(|s| {
                let high = self.kit.machine(&s.kind).map_or(t, |p| p.high + kit::LIFT);
                let lo = [f32::from(s.tile[0]) * t, 0.0, f32::from(s.tile[1]) * t];
                let hi = [lo[0] + t, high, lo[2] + t];
                Some((hit_box(from, dir, lo, hi)?, s.tile))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// Whether a machine `size` tiles big may stand at `tile` of the land (the ghost's answer:
    /// piece 4c-2): `Err` says why not. The view's part of the check, what only it knows (the
    /// house, the stations, the decorations), with the land's (covered, off the land, another
    /// machine, `except` left out: the one being moved); the store checks the land again, and
    /// the pouch.
    pub fn can_place(&self, tile: [u16; 2], size: [u16; 2], except: Option<u16>) -> Result<(), &'static str> {
        for z in tile[1]..tile[1].saturating_add(size[1]) {
            for x in tile[0]..tile[0].saturating_add(size[0]) {
                if !self.land.on_land((x, z)) {
                    return Err("off_land");
                }
                if self.land.obstacle_at((x, z)).is_some() {
                    return Err("covered");
                }
                // (a node seen, not found yet, takes its tile as a machine does)
                if self.land.machine_at((x, z)).is_some_and(|id| Some(id) != except)
                    || self.land.seen_at((x, z))
                {
                    return Err("machine");
                }
                let (fx, fz) = (f32::from(x) + 0.5, f32::from(z) + 0.5);
                let place = self.places.iter().find(|p| p.contains(fx, fz));
                let taken = place.and_then(|p| p.taken((fx - p.origin.0) as u16, (fz - p.origin.1) as u16));
                // (and the rows kept for stations to come: review S6)
                let kept = place.is_some_and(|p| (fz - p.origin.1) < f32::from(p.kept));
                if kept || matches!(taken, Some(Taken::Fixed(_) | Taken::Decoration(_))) {
                    return Err("building");
                }
            }
        }
        Ok(())
    }

    /// The nearest obstacle of the land in view whose box (its tile, as tall as its part) the ray
    /// from `from` along `dir` enters: (distance, what). Boxes, not triangles: a tap anywhere
    /// over a tree's tile and crown picks it (a forest is too dense to tap between the leaves).
    pub(super) fn obstacle_hit(
        &self,
        cam: &crate::gl::GlCamera,
        from: V3,
        dir: V3,
    ) -> Option<(f32, ObstacleHit)> {
        let t = TILE_UNITS;
        let mut best: Option<(f32, ObstacleHit)> = None;
        for (chunk, (lo, hi)) in &self.chunks {
            if !super::camera::in_view(cam, *lo, *hi) || hit_box(from, dir, *lo, *hi).is_none() {
                continue;
            }
            for z in chunk.at.1..chunk.at.1 + chunk.size.1 {
                for x in chunk.at.0..chunk.at.0 + chunk.size.0 {
                    let Some(kind) = self.land.obstacle_at((x, z)) else { continue };
                    let high = self.kit.obstacle(kind).map_or(t, |p| p.high + kit::LIFT);
                    let lo = [f32::from(x) * t, 0.0, f32::from(z) * t];
                    let hi = [lo[0] + t, high, lo[2] + t];
                    let Some(d) = hit_box(from, dir, lo, hi) else { continue };
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, ObstacleHit { tile: [x, z], kind }));
                    }
                }
            }
        }
        best
    }

    /// What is under pixel (x, y) (from the top-left) of a `size` picture at `t`, seen from
    /// `cam`, taking the nearest thing the tap's ray meets:
    /// - what stands nearest along the ray: a building or decoration, a machine, what covers the
    ///   land, or a node seen from afar ([`Pick::node`]); **what covers the land never hides a
    ///   machine** (card 1pkhupwm): a machine low in the forest (a found clay pit, 14 units under
    ///   trees 52 high) has the forest in front of it for about three tiles at the camera's 35°,
    ///   so a tap anywhere on it met a tree first. The machine is what the player built or found
    ///   and taps for its card; the tree in front is still picked over the rest of its crown, so
    ///   a tree standing over a machine is cleared by a tap on its crown where the machine isn't
    ///   (over a tall one, a Kiln: its upper crown). A Pokémon behind the tree stays hidden by it;
    /// - the member whose picture it hits (on its drawn, not see-through, pixels, else on its
    ///   card at all: a tap between the ears still counts), unless a building, station, tree or
    ///   decoration stands in front of it;
    /// - the tile: of the thing it meets first (a roof gives the building's own tile), else of the
    ///   ground under the tap, with what stands there (for placing and picking up decorations,
    ///   picking stations: piece 4).
    pub fn pick(&self, t: f32, cam: &IsoCamera, size: (u32, u32), x: f32, y: f32) -> Pick {
        self.pick_past(t, cam, size, x, y, None)
    }

    /// [`Island::pick`], looking past member `past` (a carried Pokémon's: its own picture,
    /// still standing under the finger, is never what it is dropped on: piece 4b-4). When its
    /// own card is what [`Island::pick`] would choose under the point (its clear part too),
    /// [`Pick::own`] says so (and `member` is the one behind it, if any).
    pub fn pick_past(
        &self,
        t: f32,
        cam: &IsoCamera,
        size: (u32, u32),
        x: f32,
        y: f32,
        past: Option<u32>,
    ) -> Pick {
        let (from, dir) = cam.ray(size, x, y);
        let gl = cam.camera(size);
        let shown = self.shown(&gl);
        // the nearest standing thing along the ray, of four kinds: a building or decoration, a
        // machine, what covers the land, a node seen from afar; only that one counts (it hides
        // the others behind it)
        let machine_met = self.machine_hit(from, dir).map(|(d, id)| Front::Machine(d, id));
        let cover = self.obstacle_hit(&gl, from, dir);
        // (what covers the land races only when no machine is met: it never hides one)
        let obstacle_met = match machine_met {
            Some(_) => None,
            None => cover.map(|(d, o)| Front::Obstacle(d, o)),
        };
        let front = [
            self.thing_hit(&shown, from, dir).map(Front::Thing),
            machine_met,
            obstacle_met,
            self.node_hit(from, dir).map(|(d, tile)| Front::Node(d, tile)),
        ]
        .into_iter()
        .flatten()
        .min_by(|a, b| a.distance().total_cmp(&b.distance()));
        // (a Pokémon behind what covers the land stays hidden by it, a machine behind both or not)
        let in_front =
            front.as_ref().map_or(f32::MAX, Front::distance).min(cover.map_or(f32::MAX, |(d, _)| d));
        let thing = match front {
            Some(Front::Thing(t)) => Some(t),
            _ => None,
        };
        let machine = match front {
            Some(Front::Machine(_, id)) => Some(id),
            _ => None,
        };
        let obstacle = match front {
            Some(Front::Obstacle(_, o)) => Some(o),
            _ => None,
        };
        let node = match front {
            Some(Front::Node(_, tile)) => Some(tile),
            _ => None,
        };
        // (distance, member id) of the nearest hit so far: on drawn pixels, and on the card at all
        // (the member looked past is ranked in the same race, apart: its own card counts as any
        // other's, its clear part too, so "own" is what a plain pick would have picked)
        let mut solid: Option<(f32, u32)> = None;
        let mut any: Option<(f32, u32)> = None;
        let (mut own_solid, mut own_any): (Option<f32>, Option<f32>) = (None, None);
        for r in self.residents.iter().filter(|r| self.resident_shown(r, &shown, &gl)) {
            let (c, _) = self.member_card(r, t, cam);
            let Some((d, u, v)) = hit_card(from, dir, &c) else { continue };
            if d >= in_front {
                continue;
            }
            let opaque = opaque_at(&r.pic, u, v);
            if Some(r.id) == past {
                own_any = Some(d);
                own_solid = opaque.then_some(d);
                continue;
            }
            let nearer = |best: Option<(f32, u32)>| best.is_none_or(|(bd, _)| d < bd);
            if nearer(any) {
                any = Some((d, r.id));
            }
            if opaque && nearer(solid) {
                solid = Some((d, r.id));
            }
        }
        let ground = cam.ground_under(size, x, y);
        let (gx, gz) = (ground[0] / TILE_UNITS, ground[2] / TILE_UNITS);
        let under = self.places.iter().find(|p| p.contains(gx, gz));
        let tile = match thing {
            Some(ThingHit { place, taken, at, tile, size, .. }) => {
                let p = &self.places[place];
                // the point's tile, inside the thing's footprint (a point on its far edge counts)
                let within = |a: f32, o: f32, lo: u16, n: u16| {
                    ((a / TILE_UNITS - o).floor().max(0.0) as u16).clamp(lo, lo + n.max(1) - 1)
                };
                let tx = within(at[0], p.origin.0, tile.0, size.0);
                let tz = within(at[2], p.origin.1, tile.1, size.1);
                Some(TileHit { place, tile: [tx, tz], taken: Some(taken) })
            }
            None => under.map(|p| {
                let tx = ((gx - p.origin.0).floor() as u16).min(p.size.0 - 1);
                let tz = ((gz - p.origin.1).floor() as u16).min(p.size.1 - 1);
                TileHit { place: p.index, tile: [tx, tz], taken: p.taken(tx, tz) }
            }),
        };
        let ground = under.map(|p| GroundHit { place: p.index, at: p.spot_of((gx, gz)) });
        let member = solid.or(any);
        // its own picture wins as a plain pick's would: drawn pixels before cards, then the nearest
        let own = match (own_solid, solid) {
            (Some(d), Some((sd, _))) => d <= sd,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => own_any.is_some_and(|d| any.is_none_or(|(ad, _)| d <= ad)),
        };
        let land_tile = self.land.tile_at((gx, gz)).map(|(x, z)| [x, z]);
        Pick { member: member.map(|(_, id)| id), tile, ground, own, obstacle, machine, node, land_tile }
    }

    /// The nearest free ground to `at` on place `place` (both as [`GroundHit`] says them) where a
    /// Pokémon may stand, the others standing where they are and `moving` (the one being put
    /// there, if it is on the island) left out ([`Place::free_spot`]). `None`: no such place.
    pub fn free_spot(&self, place: usize, at: [u16; 2], moving: Option<u32>) -> Option<[u16; 2]> {
        let p = self.places.get(place)?;
        let mut crowd = place::Crowd::new(p);
        for r in self.residents.iter().filter(|r| r.place == place && Some(r.id) != moving) {
            crowd.add(p.world_of(r.spot));
        }
        // (no free ground left: where it was let go, on the plate)
        let want = p.world_of(at);
        Some(p.spot_of(p.free_spot(want, &crowd).unwrap_or_else(|| p.on_plate(want))))
    }

    /// The nearest standing thing (building, station, decoration) of the places shown whose
    /// model the ray from `from` along `dir` meets. Each thing's box (its footprint, as tall as
    /// its part) is tried first; only a ray through the box is tried against the part's own
    /// triangles, so a tap over a fence still reaches what stands behind.
    fn thing_hit(&self, shown: &[bool], from: V3, dir: V3) -> Option<ThingHit> {
        let mut best: Option<ThingHit> = None;
        for p in self.places.iter().filter(|p| shown[p.index]) {
            let fixed = (0..p.fixed.len()).map(Taken::Fixed);
            let decorations = (0..p.decorations.len()).map(Taken::Decoration);
            for taken in fixed.chain(decorations) {
                let (part, turn) = match taken {
                    Taken::Fixed(i) => (self.kit.building(&p.fixed[i].part), 0),
                    Taken::Decoration(i) => {
                        let d = &p.decorations[i];
                        (self.kit.decoration(&d.kind), d.turn)
                    }
                    // (the land's: Island::obstacle_hit; the machines': Island::machine_hit)
                    Taken::Obstacle(_) | Taken::Machine(_) => continue,
                };
                let Some(part) = part else { continue };
                let Some((tile, size)) = p.footprint(taken, &self.kit) else { continue };
                let mid = p.at(tile, size);
                let (hx, hz) = (size.0 as f32 * TILE_UNITS / 2.0, size.1 as f32 * TILE_UNITS / 2.0);
                let top = part.high + kit::LIFT;
                let (lo, hi) = ([mid[0] - hx, 0.0, mid[2] - hz], [mid[0] + hx, top, mid[2] + hz]);
                let Some(enter) = hit_box(from, dir, lo, hi) else { continue };
                if best.is_some_and(|b| b.d <= enter) {
                    continue;
                }
                let Some(d) = hit_part(&part.model, mid, turn, from, dir) else { continue };
                if best.is_none_or(|b| d < b.d) {
                    best =
                        Some(ThingHit { d, place: p.index, taken, at: add(from, mul(dir, d)), tile, size });
                }
            }
        }
        best
    }
}
