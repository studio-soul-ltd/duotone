//! **What kind of battle** the game set up (BtlSetup +0, the game's "competitor"), and what
//! follows from it. The host asks this module's questions by name instead of comparing numbers.
//!
//! ```text
//!   0 wild      1 trainer      2 facility                    3 link       4 catching demo
//!   ─────── played here ──────────────────────────────       ── not the engine's ──
//! ```
//!
//! A **facility** battle (docs/BATTLE_ENGINE.md "Facility battles") is one the game plays on copies:
//! the Battle Subway and the Pokémon World Tournament, the story's Driftveil tournament included.
//! The player's entered team is copied into the battle and nothing of it comes back: no EXP, no
//! EVs, no money, no HP or PP lost, no Bag; Run asks "give up?" and yes loses. The facility's own
//! script reads the result and decides what happens next, healing included (each round starts from
//! fresh copies).

use super::{ACTION_RUN, Host, Level, Seat};
use duo_engine::ai::Archetype;
use duo_engine::party::TrainedBy;

/// BtlSetup +0 as the game writes it. (The battles the engine doesn't play: 3 link, 4 the
/// catching demo.)
pub const SETUP_WILD: u32 = 0;
pub const SETUP_TRAINER: u32 = 1;
pub const SETUP_FACILITY: u32 = 2;

/// The kinds of battle the engine plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BattleKind {
    Wild,
    Trainer,
    Facility,
}

impl BattleKind {
    /// The kind of a BtlSetup's +0; `None` = one the engine doesn't play.
    pub fn from_setup(battle_type: u32) -> Option<Self> {
        match battle_type {
            SETUP_WILD => Some(BattleKind::Wild),
            SETUP_TRAINER => Some(BattleKind::Trainer),
            SETUP_FACILITY => Some(BattleKind::Facility),
            _ => None,
        }
    }
}

impl Host<'_> {
    pub(super) fn wild(&self) -> bool {
        self.kind == BattleKind::Wild
    }

    pub(super) fn facility(&self) -> bool {
        self.kind == BattleKind::Facility
    }

    /// Whose Pokémon a seat's are, for the EVs that make affixes stronger (docs/BATTLE_ENGINE.md
    /// "Affix grades"): a player's are ours (a battle together puts both players' Pokémon on our
    /// seat) and a VS opponent's. Everybody else is the game's: a trainer, a wild Pokémon, and the
    /// partner the story gives us in a multi battle.
    pub(super) fn trained_by(&self, seat: &Seat) -> TrainedBy {
        if seat.ident == "me" || self.versus() { TrainedBy::Player } else { TrainedBy::Game }
    }

    /// Nothing is won or spent in this battle: no EXP, no EVs, no money, no Bag (a VS battle, a
    /// facility's).
    pub(super) fn for_nothing(&self) -> bool {
        self.versus() || self.facility()
    }

    /// The foe's number in the game's trainer table, which our own tables go by (AI level,
    /// affixes, EVs, Pick four). A facility numbers its trainers its own way (the tournament's from
    /// 0x800, the Subway's from 0), so there it names nobody.
    pub(super) fn table_trainer(&self) -> Option<u32> {
        self.setup.foe_trainer.filter(|_| self.kind == BattleKind::Trainer)
    }

    /// The player said yes to "give up?" (Run in a facility battle): the battle is lost there and
    /// then, whoever else still stands. Nobody runs from any other trainer.
    pub(super) fn gave_up(&self, acts: &[u32]) -> bool {
        self.facility() && acts.iter().any(|act| act & 15 == ACTION_RUN)
    }

    /// How the foe plays: wild Pokémon always Wild; a facility's trainers all at one level
    /// (ai_levels.rs), any other trainer as the table says, or the override; one up in Challenge Mode.
    pub(super) fn foe_level(&self) -> (Level, Archetype) {
        let (level, archetype) = match (self.kind, self.table_trainer()) {
            (BattleKind::Wild, _) => return (Level::Wild, Archetype::default()),
            (BattleKind::Facility, _) => (crate::ai_levels::facility(), Archetype::default()),
            (BattleKind::Trainer, Some(t)) => crate::ai_levels::for_trainer(t),
            (BattleKind::Trainer, None) => (Level::Route, Archetype::default()),
        };
        let level = match self.setup.ai_level {
            Some(level) => level,
            None if self.setup.challenge => level.harder(),
            None => level,
        };
        (level, archetype)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_battles_and_the_demo_are_not_the_engines() {
        assert_eq!(BattleKind::from_setup(2), Some(BattleKind::Facility));
        for other in [3, 4, 7] {
            assert_eq!(BattleKind::from_setup(other), None, "type {other}");
        }
    }
}
