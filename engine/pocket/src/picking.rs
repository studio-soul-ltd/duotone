//! The plants and who picks them (docs/POCKET_DIMENSION.md "Plan: 4c-3b branch 1", section 4;
//! Answers 6-8b).
//!
//! An Apricorn tree or a berry bush ([`crate::catalog::Role::Plant`]) is a node of the land that
//! **ripens by itself**: one fruit every `seconds` into its box, up to `holds`, faster with each
//! **Grow helper** of its Place (8b: a free Pokémon that knows Growth or Sweet Scent, or has
//! Harvest, Chlorophyll or Honey Gather; +25 % each, at most double). Nobody is seated there
//! (6: no Worker). Instead **the free Pokémon of its Place pick it** (6b, 6c): a Pokémon living in
//! the plant's Place with no job walks over, picks one fruit (a fitting type faster), carries it
//! to the nearest crate (the house until a crate is built), puts it into the Crates (waiting
//! there while they are full), walks back and is free again: a [`Pick`], with a route's legs. One
//! picker a plant at a time **(pick)**. Picking pays **happiness only**
//! (6d): +1 for every [`PAY_SECONDS`] mark of the clock passed while picking, no EXP.
//!
//! **A plant's Place (pick):** the Place whose area holds it, else the existing Place whose area
//! is nearest ([`LandPlan::place_near`]). A store has one Place today, so the meadow's Pokémon
//! pick every plant; once more Places exist each picks its own.
//!
//! The runner (crate::work) runs it with every other job, so a minute live and a day away give
//! the same island.

use crate::catalog::{Catalog, Plant, Thing};
use crate::crates::Holder;
use crate::factory::{self, End, Leg, MachineId, Stage};
use crate::gains::PAY_SECONDS;
use crate::island::Island;
use crate::land::{Land, LandPlan, Tile};
use crate::mon::MonFacts;
use crate::stars::stars;
use crate::store::{MemberId, PlaceId, Store};
use crate::types::Type;
use crate::{Context, Pocket};

/// A plant ripens in quarters of a second: alone 4 a second, each Grow helper adding
/// [`crate::catalog::PickRule::grow_quarters`] ([`Ripening`]: the one place it is used).
const RIPEN_QUARTERS: u32 = 4;

/// A plant being picked: who picks it, the fruit taken off it, the holder it is carried to (the
/// nearest when the pick began; the house once that crate is picked up), and where its picker is
/// on its trip (review of 4c-3b branch 1, finding 3: a pick is a one-way route that starts at the
/// plant, so it has a route's legs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    pub plant: MachineId,
    pub picker: MemberId,
    pub thing: Thing,
    pub to: Holder,
    /// Picking at the plant (`AtStart`), carrying the fruit to its holder (`Going`; arrived, it
    /// waits there while the Crates are full), walking back (`Returning`: the fruit is in).
    pub leg: Leg,
    /// How far along its leg (island seconds).
    pub progress: u32,
}

impl Pick {
    /// A pick beginning: `picker` at `plant`, about to pick `thing` off it for `to`.
    pub fn new(plant: MachineId, picker: MemberId, thing: Thing, to: Holder) -> Pick {
        Pick { plant, picker, thing, to, leg: Leg::AtStart, progress: 0 }
    }

    /// Its picker still holds the fruit (picking, or on its way: walking back, it has put it in).
    pub fn holds_fruit(&self) -> bool {
        self.leg != Leg::Returning
    }

    /// Island seconds its leg takes on `trip`.
    pub fn need(&self, trip: &Trip) -> u32 {
        match self.leg {
            Leg::AtStart => trip.pick,
            Leg::Going | Leg::Returning => trip.walk,
        }
    }

    /// Where its picker is, as the player sees it: picking at the plant, on its way, at the
    /// holder (arrived, waiting for room in the Crates), on its way back.
    pub fn stage(&self, trip: &Trip) -> Stage {
        match self.leg {
            Leg::AtStart => Stage::AtStart,
            Leg::Going if self.progress >= trip.walk => Stage::AtEnd,
            Leg::Going => Stage::Going,
            Leg::Returning => Stage::Returning,
        }
    }
}

/// A pick's trip for its picker: where it walks (from the plant's tile to its holder's) and how
/// long its legs take (island seconds: the pick, and one way of the walk at the carry rule's
/// pace).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trip {
    pub from: (u32, u32),
    pub to: (u32, u32),
    pub pick: u32,
    pub walk: u32,
}

impl Trip {
    /// Pick `p`'s trip for a picker with `facts` (`None`: its plant is gone, or a kind the
    /// catalog doesn't know). The pick takes the catalog's seconds (half, rounded up, for one of
    /// the plant's fitting types); the walk is [`factory::leg_seconds`] over the tiles between.
    pub fn of(
        p: &Pick,
        machines: &[factory::Machine],
        catalog: &Catalog,
        land: &Land,
        facts: &MonFacts,
    ) -> Option<Trip> {
        let plant = machines.iter().find(|m| m.id == p.plant)?;
        let kind = catalog.machine(plant.kind)?.plant()?;
        let from = (u32::from(plant.tile.0), u32::from(plant.tile.1));
        let to = holder_tile(p.to, machines, catalog, land)?;
        let tiles = to.0.abs_diff(from.0) + to.1.abs_diff(from.1);
        let rule = &catalog.picking;
        let pick = if picks_well(facts, kind) { rule.seconds.div_ceil(2) } else { rule.seconds };
        Some(Trip { from, to, pick: pick.max(1), walk: factory::leg_seconds(catalog, facts, tiles) })
    }
}

/// How fast a plant ripens with `helpers` Grow helpers: work units a fruit and units a second (4
/// alone, each helper adding the catalog's quarters, up to `grow_most` helpers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ripening {
    pub need: u32,
    pub rate: u32,
}

impl Ripening {
    pub fn of(plant: &Plant, catalog: &Catalog, helpers: u32) -> Ripening {
        let rule = &catalog.picking;
        Ripening {
            need: plant.seconds.max(1) * RIPEN_QUARTERS,
            rate: RIPEN_QUARTERS + helpers.min(rule.grow_most) * rule.grow_quarters,
        }
    }

    /// Island seconds a fruit takes at this speed.
    pub fn seconds(&self) -> u32 {
        self.need.div_ceil(self.rate.max(1))
    }

    /// How far the next fruit is (0-1), the plant's `progress` being `units`.
    pub fn along(&self, units: u32) -> f32 {
        (units as f32 / self.need.max(1) as f32).min(1.0)
    }
}

/// `facts` make a Pokémon a Grow helper (8b): one of the list's moves or abilities.
pub fn helps_grow(facts: &MonFacts, catalog: &Catalog) -> bool {
    let rule = &catalog.picking;
    facts.moves.iter().any(|m| *m != 0 && rule.moves.contains(m)) || rule.abilities.contains(&facts.ability)
}

/// `facts` pick `plant` faster: one of its pickers' types (6d, 8: Grass, Bug, Flying for a tree).
pub fn picks_well(facts: &MonFacts, plant: &Plant) -> bool {
    stars(facts, &plant.pickers, &[]) > 0
}

/// The free Pokémon of `place` (6b): living there, with no job on the island (picking isn't
/// one). Who picks its plants and who may help them grow.
pub fn free_of(store: &Store, island: &Island, place: PlaceId) -> Vec<MemberId> {
    store.living_in(place).map(|m| m.id).filter(|&id| !island.has_job(id)).collect()
}

/// How many of `free` are Grow helpers (8b), `facts` reading each one's record (`None`: it
/// doesn't read, so it doesn't help). The runner's count and the card's (crate::Pocket::plant_now).
pub fn grow_helpers(
    free: &[MemberId],
    catalog: &Catalog,
    mut facts: impl FnMut(MemberId) -> Option<MonFacts>,
) -> u32 {
    free.iter().filter(|&&id| facts(id).is_some_and(|f| helps_grow(&f, catalog))).count() as u32
}

/// Where a pick carrying to `to` goes on the land: its holder's tile (a crate's middle, the
/// house's door). A crate the catalog no longer knows has no tile there: the house's instead, so
/// the fruit still arrives (a crate picked up turns its picks to the house:
/// crate::island::Island::take_away).
pub fn holder_tile(
    to: Holder,
    machines: &[factory::Machine],
    catalog: &Catalog,
    land: &Land,
) -> Option<(u32, u32)> {
    factory::end_tile(End::Crates(to), machines, catalog, land)
        .or_else(|| factory::end_tile(End::HOUSE, machines, catalog, land))
}

/// The holder nearest the plant on `tile` (along the grid; the house first among equals), and how
/// many tiles away: where its fruit is carried.
pub fn nearest_holder(
    tile: Tile,
    machines: &[factory::Machine],
    catalog: &Catalog,
    land: &Land,
) -> (Holder, u32) {
    let from = (u32::from(tile.0), u32::from(tile.1));
    let away = |end: End| {
        factory::end_tile(end, machines, catalog, land).map(|(x, z)| x.abs_diff(from.0) + z.abs_diff(from.1))
    };
    let mut best = (Holder::House, away(End::HOUSE).unwrap_or(u32::MAX));
    for m in machines {
        if catalog.machine(m.kind).is_some_and(|d| d.crate_kinds().is_some())
            && let Some(d) = away(End::Crates(Holder::Crate(m.id)))
            && d < best.1
        {
            best = (Holder::Crate(m.id), d);
        }
    }
    best
}

/// A plant as its card shows it ([`Pocket::plant_now`]): the rules' answer, so the card never works
/// out a rule of its own (review of 4c-3b branch 1, finding 4a).
#[derive(Debug, Clone, Copy, PartialEq)]
///
/// Rust note: `<'c>` says `pickers` only borrows from the catalog (as long as `'c`), so the struct
/// is still `Copy`: a shared reference is `Copy`.
pub struct PlantNow<'c> {
    /// Its ripe fruit, and the most it holds.
    pub ripe: u16,
    pub holds: u16,
    /// The Place whose free Pokémon pick it (`None`: no Place yet), and its Grow helpers now.
    pub place: Option<PlaceId>,
    pub helpers: u32,
    /// Island seconds a fruit takes alone, and now with its helpers.
    pub seconds: u32,
    pub seconds_now: u32,
    /// How far the next fruit is (0-1).
    pub along: f32,
    /// Who is picking it now.
    pub picker: Option<MemberId>,
    /// The types that pick it faster (its catalog entry's: so the card needn't look it up again).
    pub pickers: &'c [Type],
}

impl Pocket {
    /// Plant `id` as it is now (`None`: no island, no such machine, or not a plant): its fruit,
    /// its Place, its Grow helpers (the free Pokémon of its Place whose record `ctx.dex` reads
    /// and that know the list's move or have its ability: the runner's count), how fast it
    /// ripens and how far, who picks it.
    pub fn plant_now<'c>(&self, id: MachineId, ctx: &Context<'c>) -> Option<PlantNow<'c>> {
        let island = self.island()?;
        let m = island.placed_machine(id)?;
        let plant = ctx.catalog.machine(m.kind)?.plant()?;
        let place = ctx.plan.place_near(m.tile, self.store().places().len());
        let helpers = place.map_or(0, |place| {
            let free = free_of(self.store(), island, place);
            grow_helpers(&free, ctx.catalog, |x| self.store().member(x).and_then(|x| ctx.dex.read(&x.mon)))
        });
        let ripening = Ripening::of(plant, ctx.catalog, helpers);
        Some(PlantNow {
            ripe: m.output.values().sum(),
            holds: plant.most,
            place,
            helpers,
            seconds: plant.seconds,
            seconds_now: ripening.seconds(),
            along: ripening.along(m.progress),
            picker: island.picks().iter().find(|p| p.plant == id).map(|p| p.picker),
            pickers: &plant.pickers,
        })
    }
}

/// Happiness marks the clock passes between `from` and `to` (one each [`PAY_SECONDS`]): a
/// picker's, while picking (the same over any split of the time: live = away).
pub fn marks(from: u64, to: u64) -> u64 {
    to / u64::from(PAY_SECONDS) - from / u64::from(PAY_SECONDS)
}

impl LandPlan {
    /// The Place a plant on `tile` belongs to (4c-3b, 6c, pick): the area holding it, if its Place
    /// exists, else the existing Place (the first `places`) whose area is nearest. `None` only
    /// without any.
    pub fn place_near(&self, tile: Tile, places: usize) -> Option<PlaceId> {
        let areas = &self.areas()[..places.min(self.areas().len())];
        let gap = |a: u16, lo: u16, len: u16| {
            let hi = lo.saturating_add(len).saturating_sub(1);
            u32::from(if a < lo { lo - a } else { a.saturating_sub(hi) })
        };
        areas
            .iter()
            .enumerate()
            .min_by_key(|(k, a)| {
                (gap(tile.0, a.rect.at.0, a.rect.size.0) + gap(tile.1, a.rect.at.1, a.rect.size.1), *k)
            })
            .and_then(|(k, _)| PlaceId::try_from(k).ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{APRICORN_TREES, BERRY_BUSH, MachineDef};

    #[test]
    fn helpers_speed_ripening_up_to_double() {
        let c = Catalog::stand_in();
        let tree = c.machine(APRICORN_TREES[0]).and_then(MachineDef::plant).unwrap();
        assert_eq!(Ripening::of(tree, &c, 0), Ripening { need: 15 * 60 * 4, rate: 4 });
        assert_eq!(Ripening::of(tree, &c, 1).seconds(), 12 * 60, "+25 %");
        assert_eq!(Ripening::of(tree, &c, 9).seconds(), 15 * 60 / 2, "double at most");
        assert!(c.machine(BERRY_BUSH).unwrap().is_plant());
    }

    #[test]
    fn a_plant_belongs_to_the_nearest_place_that_exists() {
        let plan = LandPlan::stand_in();
        // the stand-in's areas: (4, 4) 28 × 28 and (34, 4) 26 × 28
        assert_eq!(plan.place_near((40, 10), 2), Some(1), "inside the second area");
        assert_eq!(plan.place_near((40, 10), 1), Some(0), "only the first exists");
        assert_eq!(plan.place_near((32, 10), 2), Some(0), "in the gap, nearer the first");
        assert_eq!(plan.place_near((40, 10), 0), None);
        assert_eq!(marks(170, 190), 1);
        assert_eq!(marks(0, 179), 0);
    }
}
