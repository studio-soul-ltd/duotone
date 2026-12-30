//! **The one Mega Evolution of a battle together** (docs/BATTLE_ENGINE.md "One Mega Evolution in a
//! battle together"): both players' teams are one engine player, which gets one, and battler
//! refuses the *whole* choice (both players' moves) when it holds two. The first of the two to
//! pick it has it; the other's move goes on without it.

use super::remote::Owner;

/// Whose it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TeamMega {
    Free,
    /// Picked this turn: free again if the turn's choice goes out without it.
    Picked(Owner),
    /// Mega Evolved: this player's to the battle's end.
    Used(Owner),
}

impl TeamMega {
    pub(super) fn is(self, who: Owner) -> bool {
        matches!(self, TeamMega::Picked(owner) | TeamMega::Used(owner) if owner == who)
    }

    /// `who` picked it with their move: theirs if they are the first.
    pub(super) fn pick(&mut self, who: Owner) {
        if *self == TeamMega::Free {
            *self = TeamMega::Picked(who);
        }
    }

    /// `who` took their pick back.
    pub(super) fn unpick(&mut self, who: Owner) {
        if *self == TeamMega::Picked(who) {
            *self = TeamMega::Free;
        }
    }

    /// The turn's choice is made: a pick that is in it (`went_out`) is used, one that isn't is free.
    pub(super) fn settle(&mut self, went_out: bool) {
        if let TeamMega::Picked(who) = *self {
            *self = if went_out { TeamMega::Used(who) } else { TeamMega::Free };
        }
    }
}
