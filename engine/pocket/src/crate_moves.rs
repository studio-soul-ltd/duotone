//! The Crate Terminal's moves (docs/POCKET_DIMENSION.md "Plan: 4c-3b branch 2"; Answers 1c, 10,
//! 12): things taken out of the Crates (an item for the game's Bag, a material into the player's
//! Materials), what the Bag didn't take given back, and things put in. A part of [`Pocket`]'s
//! methods in a file of their own, as crate::factory_orders.
//!
//! **Nothing doubled or lost.** An item moves between the Crates (the store, in the app) and the
//! game's Bag (in the game's memory), one side at a time, and the island's runner may change the
//! Crates between two calls (it settles at every change). So each direction takes from its source
//! first:
//! - **out to the Bag:** [`Pocket::take_from_crates`] takes the items out (held by the app's move,
//!   in neither place), the game adds what fits, then [`Pocket::return_to_crates`] gets back
//!   what it didn't take;
//! - **in from the Bag:** the game takes them out of the Bag first, then [`Pocket::put_in`] puts
//!   all of them in (past the Crates' room if they filled meanwhile: nothing is lost).
//!
//! Materials are the store's alone (1c: the player's own record, not the game's items), so their
//! moves are one call each.

use crate::catalog::{Thing, Want};
use crate::crates::MATERIALS_MAX;
use crate::{Context, Pocket, PocketError};

impl Pocket {
    /// Takes up to `n` of `thing` out of the Crates (the house first, then the crates by id):
    /// a material into the player's Materials (only what fits under [`MATERIALS_MAX`]: the rest
    /// stays in the Crates), an item for the game's Bag (the caller now holds them: what the Bag
    /// doesn't take comes back through [`Pocket::return_to_crates`]). How many it moved.
    ///
    /// Refused (nothing changed): `NoSuchThing` (a thing the catalog doesn't know),
    /// `NothingGiven` (a count of 0), `NotEnough` (the Crates hold none of it), `NoRoom` (the
    /// Materials hold [`MATERIALS_MAX`] of it already).
    pub fn take_from_crates(&mut self, thing: Thing, n: u16, ctx: &Context) -> Result<u16, PocketError> {
        check_thing(thing, n, ctx)?;
        let (island, materials) = self.island_paying(ctx)?;
        if island.crates.count(thing) == 0 {
            return Err(PocketError::NotEnough);
        }
        let n = match thing {
            Thing::Material(m) => n.min(MATERIALS_MAX.saturating_sub(materials.count(m))),
            Thing::Item(_) => n,
        };
        if n == 0 {
            return Err(PocketError::NoRoom);
        }
        let took: u16 = island.crates.take(Want::One(thing), n, ctx.catalog).iter().map(|&(_, k)| k).sum();
        if let Thing::Material(m) = thing {
            // (it fits: capped above)
            materials.add(m, took);
        }
        Ok(took)
    }

    /// Items [`Pocket::take_from_crates`] took that the Bag didn't take, back into the Crates:
    /// where they were first (the holders already holding them), past the room if need be
    /// (crate::crates::Crates::put_over: nothing is lost).
    ///
    /// Refused: `NoSuchThing` for a material (materials never leave for the game) or an unknown
    /// item, `NothingGiven` for 0.
    pub fn return_to_crates(&mut self, thing: Thing, n: u16, ctx: &Context) -> Result<(), PocketError> {
        check_thing(thing, n, ctx)?;
        if matches!(thing, Thing::Material(_)) {
            return Err(PocketError::NoSuchThing);
        }
        let island = self.island_now(ctx)?;
        let space = island.crate_space(ctx.catalog);
        island.crates.put_over(thing, n, &space);
        Ok(())
    }

    /// Put `n` of `thing` into the Crates (the Crate Terminal's "Put in"; the tests' way to stock
    /// them). Gives back how many didn't fit.
    /// - A material comes from the player's Materials (refused `NotEnough` when they hold
    ///   fewer); what doesn't fit stays there.
    /// - An item comes from the game's Bag, which has already let it go: all of it goes in, past
    ///   the Crates' room if they filled since the caller read it ([`crate::crates::Crates::rooms`]:
    ///   `put_over`, nothing lost); 0 left.
    ///
    /// Refused (nothing changed): `NoSuchThing` for a thing the catalog doesn't know (it would
    /// be saved as another: [`Thing::pack`]), `NothingGiven` for a count of 0, `NotEnough`.
    pub fn put_in(&mut self, thing: Thing, n: u16, ctx: &Context) -> Result<u16, PocketError> {
        check_thing(thing, n, ctx)?;
        let (island, materials) = self.island_paying(ctx)?;
        let space = island.crate_space(ctx.catalog);
        match thing {
            Thing::Material(m) => {
                if materials.count(m) < n {
                    return Err(PocketError::NotEnough);
                }
                let left = island.crates.put(thing, n, &space);
                materials.take(m, n - left);
                Ok(left)
            }
            Thing::Item(_) => {
                island.crates.put_over(thing, n, &space);
                Ok(0)
            }
        }
    }
}

/// A thing the catalog knows (an item number past the file's packing, or an unnamed material,
/// would be saved as another) and a count that isn't 0.
pub(crate) fn check_thing(thing: Thing, n: u16, ctx: &Context) -> Result<(), PocketError> {
    if !ctx.catalog.knows(Want::One(thing)) {
        return Err(PocketError::NoSuchThing);
    }
    if n == 0 {
        return Err(PocketError::NothingGiven);
    }
    Ok(())
}
