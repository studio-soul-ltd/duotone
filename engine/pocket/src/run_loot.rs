//! A dungeon run's loot paid into the store (Duotone's docs/DUNGEON_REVAMP.md seam 3, Q7, "Built:
//! run-loot"). A part of [`Pocket`]'s methods in a file of their own, as crate::crate_moves.
//!
//! The game owns the run loot (record 4 of its save block): when a run is won, the game pays its
//! items into the Bag itself. What the game can't place it offers to the store through the app:
//! every Material (the game has no Materials: they are the store's, 1c), and every item the Bag
//! had no room for (Q7: "what doesn't fit goes to the Pocket's Crates"). The app hands each line
//! here and tells the game how many were taken; the rest stays owed in the record and is offered
//! again later (never lost).
//!
//! - **A material** goes into the player's Materials (the Bag's Materials tab; no island needed)
//!   up to [`MATERIALS_MAX`]; what doesn't fit there goes into the Crates, while the island is
//!   open and has room.
//! - **An item** goes into the Crates, while the island is open, as far as they have room (never
//!   past it: what doesn't fit stays owed in the game's record, which is no loss). Which items
//!   the Crates take at all (no Mail, no key items) is the app's to ask before
//!   (the game's `crateItem` rule, the fork's `GameBag::CratesTake`): the rules only know the
//!   catalog.
//!
//! [`MATERIALS_MAX`]: crate::crates::MATERIALS_MAX

use crate::catalog::Thing;
use crate::crate_moves::check_thing;
use crate::{Context, Pocket, PocketError};

/// Where a line of run loot went: how many into the player's Materials, how many into the
/// Crates. The rest of the line wasn't taken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunLootTaken {
    pub materials: u16,
    pub crates: u16,
}

impl RunLootTaken {
    /// How many were taken in all.
    pub fn total(self) -> u16 {
        self.materials + self.crates
    }
}

impl Pocket {
    /// `n` of `thing` from a won run's loot (see the module's top): a material into the
    /// Materials, then the Crates; an item into the Crates. Takes what fits and says where it went;
    /// a closed (or not yet ready) island only means nothing goes to the Crates.
    ///
    /// Refused (nothing changed): `NoSuchThing` for a thing the catalog doesn't know (it would be
    /// saved as another), `NothingGiven` for a count of 0.
    pub fn receive_run_loot(
        &mut self,
        thing: Thing,
        n: u16,
        ctx: &Context,
    ) -> Result<RunLootTaken, PocketError> {
        check_thing(thing, n, ctx)?;
        let mut taken = RunLootTaken::default();
        if let Thing::Material(m) = thing {
            taken.materials = n - self.materials.add(m, n);
        }
        let rest = n - taken.materials;
        if rest > 0
            && let Ok(island) = self.island_now(ctx)
        {
            let space = island.crate_space(ctx.catalog);
            taken.crates = rest - island.crates.put(thing, rest, &space);
        }
        Ok(taken)
    }
}
