//! The factory's orders (crate::factory, piece 4c-2; the ore piece's buildings, F10; 4c-3b's
//! crates): machines placed, moved and picked up, buildings over nodes, workers, routes. What
//! they cost is paid from the Crates first, then the player's Materials (1d); what comes back
//! goes into the Crates. A part of [`Pocket`]'s
//! methods in a file of their own (the review of the ore piece, finding 3: lib.rs past 1,000
//! lines).
//!
//! Rust note: a type's methods may be split over several `impl` blocks, in several files of the
//! crate; this module is a child of the crate's root, so it may call the root's private
//! `Pocket::island_now`.

use crate::catalog::Want;
use crate::crates::Holder;
use crate::island::Island;
use crate::store::MemberId;
use crate::{Context, Pocket, PocketError, Tile, catalog, factory, land};

impl Pocket {
    /// A machine of `kind` placed at `tile` turned `turn` (a crate too: 4c-3b), paid from the
    /// Crates, then the Materials (refused: an
    /// unknown kind or turn, `NotPlaceable` for a node or a building (built onto its node:
    /// [`Pocket::build_on`]), `Locked` before its badges, `NotCleared` when a tile isn't cleared
    /// land, `TileTaken` over another machine or a node's tile, `NotEnough` in the Crates and
    /// the Materials together, `TooMany`). Where the house, the stations and the decorations stand is the view's to check
    /// first.
    pub fn place_machine(
        &mut self,
        kind: catalog::MachineKind,
        tile: Tile,
        turn: u8,
        ctx: &Context,
    ) -> Result<factory::MachineId, PocketError> {
        let def = ctx.catalog.machine(kind).ok_or(PocketError::NoSuchMachine)?;
        let (island, materials) = self.island_paying(ctx)?;
        if turn > 3 {
            return Err(PocketError::BadTurn);
        }
        if !def.placeable() {
            return Err(PocketError::NotPlaceable);
        }
        if !ctx.limits.unlocks(def) {
            return Err(PocketError::Locked);
        }
        // (the next number can't wrap: a 0 would make the file refuse to load, review S5)
        let Some(next) = island.next_machine.checked_add(1) else { return Err(PocketError::TooMany) };
        if island.built_machines(ctx.catalog) >= factory::MACHINES_MAX {
            return Err(PocketError::TooMany);
        }
        Pocket::check_ground(island, ctx, factory::footprint(tile, def.size, turn), None)?;
        island.pay(materials, &def.cost, ctx.catalog)?;
        let id = island.next_machine;
        island.next_machine = next;
        island.machines.push(factory::Machine::new(id, kind, tile, turn));
        Ok(id)
    }

    /// A machine moved to `tile` turned `turn` (its boxes, batch, worker and routes go with it).
    pub fn move_machine(
        &mut self,
        id: factory::MachineId,
        tile: Tile,
        turn: u8,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        let island = self.island_now(ctx)?;
        let m = island.placed_machine(id).ok_or(PocketError::NoSuchMachine)?;
        let def = ctx.catalog.machine(m.kind).ok_or(PocketError::NoSuchMachine)?;
        if turn > 3 {
            return Err(PocketError::BadTurn);
        }
        if !def.placeable() {
            return Err(PocketError::NotPlaceable);
        }
        Pocket::check_ground(island, ctx, factory::footprint(tile, def.size, turn), Some(id))?;
        if let Some(m) = island.machines.iter_mut().find(|m| m.id == id) {
            (m.tile, m.turn) = (tile, turn);
        }
        Ok(())
    }

    /// A machine picked up (never a node: `NotPlaceable`): its boxes, a batch under way's inputs
    /// and half its cost (rounded down) back into the Crates, its worker idle, its routes gone
    /// (their carriers idle, what they held into the Crates), the picks carrying to it turned to
    /// the house. A crate first empties into the other crates and the house (4c-3b, pick):
    /// refused (`NoRoom`, nothing changed) when they can't take all it holds. The order is
    /// crate::island::Island::take_away's.
    pub fn remove_machine(&mut self, id: factory::MachineId, ctx: &Context) -> Result<(), PocketError> {
        let island = self.island_now(ctx)?;
        let k = island.machines.iter().position(|m| m.id == id).ok_or(PocketError::NoSuchMachine)?;
        let Some(def) = ctx.catalog.machine(island.machines[k].kind).filter(|d| d.placeable()) else {
            return Err(PocketError::NotPlaceable);
        };
        let m = island.take_away(k, ctx.catalog)?;
        island.give_back_half(def, m.step, ctx.catalog);
        Ok(())
    }

    /// Build `kind` (a building: [`catalog::Role::Building`]) over the node `id`, centred
    /// on it (the ore piece, F10: the Mine over an ore stone), paid from the Crates, then the
    /// Materials. The node keeps
    /// its number, boxes, worker and routes; from now on the building runs it
    /// ([`factory::Working`]). Refused: `NoSuchMachine`; `NoBuilding` when `kind` doesn't stand
    /// over that node's kind; `AlreadyBuilt` when something stands over it; `Locked` before the
    /// building's badges; `NotCleared` when a tile round it isn't cleared land (or is off the
    /// land); `TileTaken` over another machine or another node's tile; `NotEnough`.
    pub fn build_on(
        &mut self,
        id: factory::MachineId,
        kind: catalog::MachineKind,
        ctx: &Context,
    ) -> Result<(), PocketError> {
        let def = ctx.catalog.machine(kind).ok_or(PocketError::NoSuchMachine)?;
        let (island, materials) = self.island_paying(ctx)?;
        let node = island.placed_machine(id).ok_or(PocketError::NoSuchMachine)?;
        if def.over() != Some(node.kind) {
            return Err(PocketError::NoBuilding);
        }
        if node.building.is_some() {
            return Err(PocketError::AlreadyBuilt);
        }
        if !ctx.limits.unlocks(def) {
            return Err(PocketError::Locked);
        }
        let rect = factory::centred(node.tile, def.size).ok_or(PocketError::NotCleared)?;
        Pocket::check_ground(island, ctx, rect, Some(id))?;
        island.pay(materials, &def.cost, ctx.catalog)?;
        if let Some(m) = island.machines.iter_mut().find(|m| m.id == id) {
            (m.building, m.step) = (Some(kind), 0);
        }
        Ok(())
    }

    /// The next upgrade of the building over node `id`, paid from the Crates, then the
    /// Materials, at once (F10: fixed steps; only a building has steps:
    /// [`catalog::Role::Building`]). Refused: `NoSuchMachine`, `NoBuilding` when nothing stands
    /// over it (or it isn't a node), `NoMoreSteps` when every one is built, `Locked` before its
    /// badges, `NotEnough`.
    pub fn upgrade_machine(&mut self, id: factory::MachineId, ctx: &Context) -> Result<(), PocketError> {
        let (island, materials) = self.island_paying(ctx)?;
        let m = island.placed_machine(id).ok_or(PocketError::NoSuchMachine)?;
        let building =
            factory::Working::of(m, ctx.catalog).and_then(|w| w.building).ok_or(PocketError::NoBuilding)?;
        let step = building.steps().get(usize::from(m.step)).ok_or(PocketError::NoMoreSteps)?;
        if ctx.limits.badges < step.badges {
            return Err(PocketError::Locked);
        }
        island.pay(materials, &step.cost, ctx.catalog)?;
        if let Some(m) = island.machines.iter_mut().find(|m| m.id == id) {
            m.step += 1;
        }
        Ok(())
    }

    /// Pick up the building over node `id` (F10): half of what it and its upgrades cost comes
    /// back; the node is as it was (its boxes, worker and routes kept; its upgrades start again).
    /// What its bigger box holds stays in the node's box, past what the node holds (it is carried
    /// out, never lost; the node waits until there is room). Refused: `NoSuchMachine`,
    /// `NoBuilding` when nothing stands over it.
    pub fn remove_building(&mut self, id: factory::MachineId, ctx: &Context) -> Result<(), PocketError> {
        let island = self.island_now(ctx)?;
        let m = island.placed_machine(id).ok_or(PocketError::NoSuchMachine)?;
        let def =
            factory::Working::of(m, ctx.catalog).and_then(|w| w.building).ok_or(PocketError::NoBuilding)?;
        let step = m.step;
        island.give_back_half(def, step, ctx.catalog);
        if let Some(m) = island.machines.iter_mut().find(|m| m.id == id) {
            (m.building, m.step) = (None, 0);
        }
        Ok(())
    }

    /// A stored Pokémon to work a machine (it leaves any other job: one at a time); the machine's
    /// last worker, if any, is handed back idle. Any Pokémon may; one that fits makes it faster.
    /// A node found before its badges is refused (`Locked`: piece 4c-3a); a crate or a plant
    /// (`NoJob`: 4c-3b, nobody works those; a plant is picked by the free Pokémon of its Place).
    pub fn work_machine(
        &mut self,
        id: factory::MachineId,
        member: MemberId,
        ctx: &Context,
    ) -> Result<Option<MemberId>, PocketError> {
        self.store.member(member).ok_or(PocketError::NoSuchMember)?;
        let island = self.island_now(ctx)?;
        let m = island.placed_machine(id).ok_or(PocketError::NoSuchMachine)?;
        if let Some(w) = factory::Working::of(m, ctx.catalog) {
            if !w.runs().takes_a_worker() {
                return Err(PocketError::NoJob);
            }
            if !w.takes_workers(ctx.limits) {
                return Err(PocketError::Locked);
            }
        }
        island.free(member, ctx.catalog);
        let m = island.machines.iter_mut().find(|m| m.id == id).ok_or(PocketError::NoSuchMachine)?;
        Ok(m.worker.replace(member))
    }

    /// A machine's worker sent away (the machine runs on alone).
    pub fn stop_machine(&mut self, id: factory::MachineId, ctx: &Context) -> Result<(), PocketError> {
        let island = self.island_now(ctx)?;
        let m = island.machines.iter_mut().find(|m| m.id == id).ok_or(PocketError::NoSuchMachine)?;
        m.worker = None;
        Ok(())
    }

    /// A route carrying what `want` asks (one thing, or any of a group: 4c-3b) from `from` to
    /// `to` by `carrier` (it leaves any other job). The Crates are an end at the house or at any
    /// crate (4c-3b, 3 and 4: linked, so only the walk differs). Refused (`BadRoute`): one end
    /// twice, the Crates at both ends, a crate end that isn't a crate (or a machine end that is
    /// one), a start that doesn't give it (a machine that makes none of it) or an end that doesn't
    /// take it (a machine that uses none of it), or a thing the catalog doesn't know;
    /// `NoSuchMachine` for an end that isn't there.
    pub fn add_route(
        &mut self,
        from: factory::End,
        to: factory::End,
        want: Want,
        carrier: MemberId,
        ctx: &Context,
    ) -> Result<factory::RouteId, PocketError> {
        self.store.member(carrier).ok_or(PocketError::NoSuchMember)?;
        let island = self.island_now(ctx)?;
        let both_crates = matches!((from, to), (factory::End::Crates(_), factory::End::Crates(_)));
        if from == to || both_crates || !ctx.catalog.knows(want) {
            return Err(PocketError::BadRoute);
        }
        // (a machine end's kind, to check what it gives or takes; `None`: the Crates, which give
        // and take anything)
        let def_of = |end: factory::End| -> Result<Option<&catalog::MachineDef>, PocketError> {
            let (id, is_crate) = match end {
                factory::End::Crates(Holder::House) => return Ok(None),
                factory::End::Crates(Holder::Crate(id)) => (id, true),
                factory::End::Machine(id) => (id, false),
            };
            let m = island.placed_machine(id).ok_or(PocketError::NoSuchMachine)?;
            let def = ctx.catalog.machine(m.kind).ok_or(PocketError::NoSuchMachine)?;
            if def.crate_kinds().is_some() != is_crate {
                return Err(PocketError::BadRoute);
            }
            Ok((!is_crate).then_some(def))
        };
        let groups = &ctx.catalog.groups;
        let things = want.things(groups);
        // (a batch's outputs and inputs: a plant gives none, its fruit is picked: crate::picking)
        let gives = def_of(from)?.is_none_or(|d| d.outputs().iter().any(|(t, _)| things.contains(t)));
        let takes = def_of(to)?
            .is_none_or(|d| d.inputs().iter().any(|&(w, _)| things.iter().any(|&t| w.matches(t, groups))));
        if !gives || !takes {
            return Err(PocketError::BadRoute);
        }
        let Some(next) = island.next_route.checked_add(1) else { return Err(PocketError::TooMany) };
        if island.routes.len() >= factory::ROUTES_MAX {
            return Err(PocketError::TooMany);
        }
        island.free(carrier, ctx.catalog);
        let id = island.next_route;
        island.next_route = next;
        island.routes.push(factory::Route {
            id,
            from,
            to,
            want,
            carrier: Some(carrier),
            held: None,
            hand: 0,
            leg: factory::Leg::AtStart,
            progress: 0,
        });
        Ok(id)
    }

    /// A route taken away: its carrier idle, what it held into the Crates.
    pub fn remove_route(&mut self, id: factory::RouteId, ctx: &Context) -> Result<(), PocketError> {
        let island = self.island_now(ctx)?;
        let k = island.routes.iter().position(|r| r.id == id).ok_or(PocketError::NoSuchRoute)?;
        island.stop_route(k, ctx.catalog);
        island.routes.remove(k);
        Ok(())
    }

    /// `rect` is cleared land, no machine's but `own`'s (the one moved, or the node built over),
    /// and no tile of it holds a node of the land but `own`'s (one seen from afar stands on open
    /// ground before it is found: F15).
    fn check_ground(
        island: &Island,
        ctx: &Context,
        rect: land::Rect,
        own: Option<factory::MachineId>,
    ) -> Result<(), PocketError> {
        let land = island.land(ctx.plan);
        if !factory::on_cleared_land(rect, &land, &island.cleared) {
            return Err(PocketError::NotCleared);
        }
        let over = island.machines.iter().filter(|m| Some(m.id) != own).any(|m| {
            factory::Working::of(m, ctx.catalog).and_then(|w| w.rect()).is_some_and(|r| !r.apart(&rect))
        });
        let own_tile = own.and_then(|id| island.placed_machine(id)).map(|m| m.tile);
        let tiles = (rect.at.1..rect.at.1 + rect.size.1)
            .flat_map(|z| (rect.at.0..rect.at.0 + rect.size.0).map(move |x| (x, z)));
        let node = tiles.filter(|&t| Some(t) != own_tile).any(|t| land.node_at(t).is_some());
        if over || node {
            return Err(PocketError::TileTaken);
        }
        Ok(())
    }
}
