//! Clearing the land (piece 4c-1; the fit piece's D3 and F1): which covered tile can be given to
//! a worker now ([`ClearTask`]), setting a stored Pokémon to clear one ([`Pocket::clear`]), and
//! stopping ([`Pocket::stop_clearing`]).
//!
//! [`Pocket::clearing_task`] is the one rule for "can this tile be given to a worker now": the
//! change takes its refusals from it, and the app's cards (the C API's obstacle card and
//! Recommend) read it, so a card never offers Pokémon the rules would refuse.
//!
//! Rust note: a second `impl Pocket { … }` block in another file of the same crate adds methods
//! to the same type; it may use the type's private fields and methods, as lib.rs's own block can.

use crate::catalog::Clearing;
use crate::island::{self, ClearJob, Island};
use crate::land::Tile;
use crate::stars;
use crate::store::MemberId;
use crate::{Context, Pocket, PocketError};

/// A covered tile as a task: its rule (from the catalog), whether its badges are still to be won,
/// whether it is reached, and its job if one was given.
///
/// Rust note: `<'c>` says the task borrows its rule from the context's catalog (for as long as
/// `'c`), so it can't outlive the catalog it points into.
#[derive(Debug, Clone, Copy)]
pub struct ClearTask<'c> {
    pub rule: &'c Clearing,
    /// The badges it needs (`rule.badges`) aren't won yet.
    pub locked: bool,
    /// One of its four neighbours is reached ground (crate::reach, D3), or it is being cleared
    /// already: a job given keeps going (reach only grows, and a job given before reach existed
    /// goes on), and its next worker may take it over.
    pub reached: bool,
    /// The tile's job, if one was given (its worker `None`: stopped, its progress kept).
    pub job: Option<ClearJob>,
}

impl ClearTask<'_> {
    /// A worker can be set to it now: reached, and its badges won.
    pub fn takes_workers(&self) -> bool {
        self.reached && !self.locked
    }

    /// How far its job is, 0 to 1 (0 with no job): its work units (crate::stars::clearing_units)
    /// over what the rule needs.
    pub fn progress(&self) -> f32 {
        let need = stars::clearing_units(self.rule.seconds).max(1);
        self.job.map_or(0.0, |j| j.progress as f32 / need as f32)
    }
}

impl Island {
    /// `tile` as a clearing task on the island's land ([`Island::land`]). `NothingToClear`: open
    /// ground, already cleared, off the land, or an obstacle the catalog has no rule for.
    pub fn clearing_task<'c>(&self, tile: Tile, ctx: &Context<'c>) -> Result<ClearTask<'c>, PocketError> {
        let land = self.land(ctx.plan);
        let obstacle = self.cleared.obstacle_at(&land, tile).ok_or(PocketError::NothingToClear)?;
        let rule = ctx.catalog.clearing(obstacle).ok_or(PocketError::NothingToClear)?;
        let job = self.clearing.iter().find(|j| j.tile == tile).copied();
        Ok(ClearTask {
            rule,
            locked: ctx.limits.badges < rule.badges,
            reached: job.is_some() || self.can_clear(&land, tile),
            job,
        })
    }
}

impl Pocket {
    /// `tile` as a clearing task, as of the island's last run (a read: the cards ask it through
    /// a shared handle). `IslandClosed` before the Pocket Key; else [`Island::clearing_task`].
    pub fn clearing_task<'c>(&self, tile: Tile, ctx: &Context<'c>) -> Result<ClearTask<'c>, PocketError> {
        self.island.as_ref().ok_or(PocketError::IslandClosed)?.clearing_task(tile, ctx)
    }

    /// Set a stored Pokémon to clear `tile` of the land (piece 4c-1; grill G4). It leaves any
    /// other job (one at a time, as [`Pocket::assign`]); a tile already being cleared changes
    /// hands and keeps its progress. Gives the tile's last worker, if any.
    ///
    /// Any Pokémon may clear (F1): one that doesn't fit takes twice a one-star's time
    /// (crate::stars::seconds_for) and is paid by its time as any worker.
    ///
    /// Refused as [`Pocket::clearing_task`] says: nothing to clear there (`NothingToClear`), not
    /// reached (`NotReached`, D3), the badges it needs not won yet (`Locked`); or
    /// [`island::CLEARING_MAX`] tiles already being cleared, or no room for the node it hides
    /// (`TooMany`).
    pub fn clear(
        &mut self,
        id: MemberId,
        tile: Tile,
        ctx: &Context,
    ) -> Result<Option<MemberId>, PocketError> {
        self.store.member(id).ok_or(PocketError::NoSuchMember)?;
        let island = self.island_now(ctx)?;
        let task = island.clearing_task(tile, ctx)?;
        if !task.reached {
            return Err(PocketError::NotReached);
        }
        if task.locked {
            return Err(PocketError::Locked);
        }
        // (a tile hiding a node needs a machine number for it: else "not yet", never a lost node)
        if island.land(ctx.plan).node_at(tile).is_some() && !island.room_for_node(ctx.catalog) {
            return Err(PocketError::TooMany);
        }
        // (its own job not yet begun goes when it takes this one: that makes room)
        let leaving = island.clearing.iter().any(|j| j.worker == Some(id) && j.progress == 0);
        if task.job.is_none() && island.clearing.len() - usize::from(leaving) >= island::CLEARING_MAX {
            return Err(PocketError::TooMany);
        }
        island.free(id, ctx.catalog);
        match island.clearing.iter_mut().find(|j| j.tile == tile) {
            Some(job) => Ok(job.worker.replace(id)),
            None => {
                island.clearing.push(ClearJob { tile, worker: Some(id), progress: 0 });
                Ok(None)
            }
        }
    }

    /// Stop clearing `tile`: its worker goes idle; the progress stays for the next one.
    pub fn stop_clearing(&mut self, tile: Tile, ctx: &Context) -> Result<(), PocketError> {
        let island = self.island_now(ctx)?;
        let worker = island.clearing.iter().find(|j| j.tile == tile).and_then(|j| j.worker);
        if let Some(w) = worker {
            island.free(w, ctx.catalog);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::catalog::{self, Catalog};
    use crate::land::{Cleared, LandPlan, LandShape, Obstacle};
    use crate::tests::Blank;
    use crate::{Context, Limits, Pocket, PocketError, Reach, Stat, factory};

    #[test]
    fn a_tile_hiding_a_node_isnt_cleared_without_a_number_for_it() {
        let stand_in = LandPlan::stand_in();
        let fresh = stand_in.fresh_land();
        let reach = Reach::of(&fresh, &Cleared::default());
        let tree = (0..48)
            .flat_map(|z| (0..64).map(move |x| (x, z)))
            .find(|&t| fresh.obstacle_at(t) == Some(Obstacle::Tree) && reach.touches(t))
            .unwrap();
        let edits = std::collections::BTreeMap::from([(tree, Some(catalog::CLAY_PIT))]);
        let land = LandPlan::new(LandShape { node_edits: edits, ..stand_in.shape() }).unwrap();
        let catalog = Catalog::stand_in();
        let limits = Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true };
        let ctx = Context { catalog: &catalog, dex: &Blank, limits, plan: &land };
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        let g = p.admit([0u8; 136], &ctx).unwrap();
        p.island.as_mut().unwrap().next_machine = u16::MAX;
        assert_eq!(p.clear(g, tree, &ctx), Err(PocketError::TooMany), "not yet: never a lost node");
        // nor with as many nodes found as an island holds (a save from an older land: review R2)
        let island = p.island.as_mut().unwrap();
        island.next_machine = 1;
        for n in 0..factory::NODES_MAX {
            let tile = (n as u16 % 64, 47);
            island.found_node(catalog::CLAY_PIT, tile, &catalog, &land.fresh_land());
        }
        assert!(!p.island().unwrap().room_for_node(&catalog));
        assert_eq!(p.clear(g, tree, &ctx), Err(PocketError::TooMany), "no room: the tile stays covered");
    }
}
