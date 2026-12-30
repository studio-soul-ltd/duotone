//! # The follower Pokemon of two players
//!
//! Each game shows the other player's follower too (docs/FOLLOWERS_PLAN.md "Built: co-op"). When ours is
//! told, and what the others said of theirs: [`crate::news`]. The Pokemon may do several things in a tenth of
//! a second: the ones in between are never sent.

use crate::news::{News, Shared};
use coop_protocol::Follower;
use std::time::Duration;

/// What our game says of its follower: `None` = the game has no followers at all, `Some(None)` = it is in
/// its ball.
pub type Said = Option<Option<Follower>>;

/// The followers of the players on one connection.
pub type SharedFollower = Shared<Option<Follower>>;

/// `None`: in its ball. Ten a second at most.
impl News for Option<Follower> {
    const EVERY: Duration = Duration::from_millis(100);

    fn checked(self) -> Self {
        self.and_then(Follower::checked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doing(list: u8) -> Said {
        Some(Some(Follower { species: 25, list, acts: vec![10], ..Follower::default() }))
    }

    #[test]
    fn it_is_told_when_it_changes_and_to_whoever_comes() {
        let mut ours = SharedFollower::default();
        assert_eq!(ours.frame(&doing(1), 0), None, "nobody reads it");
        ours.reads(1, true);
        assert_eq!(Some(ours.frame(&doing(1), 0)), Some(doing(1)));
        assert_eq!(ours.frame(&doing(1), 5000), None, "nothing new");
        ours.reads(1, true);
        assert_eq!(ours.frame(&doing(1), 6000), doing(1), "they came back");
        assert_eq!(ours.frame(&Some(None), 7000), Some(None), "into its ball");
        assert_eq!(ours.frame(&None, 8000), None, "another game, without followers");
        assert!(!ours.active());
    }

    #[test]
    fn many_changes_at_once_are_one_message_with_the_newest() {
        let mut ours = SharedFollower::default();
        ours.reads(1, true);
        // (a frame every 16 ms, something new in each)
        let sent: Vec<Said> =
            (0..60u8).map(|i| ours.frame(&doing(i), u64::from(i) * 16)).filter(Said::is_some).collect();
        assert!(sent.len() <= 10, "{} in a second", sent.len());
        assert_eq!(ours.frame(&doing(59), 2000), doing(59), "the last one is never lost");
    }

    #[test]
    fn theirs_goes_with_them() {
        let mut ours = SharedFollower::default();
        ours.frame(&Some(None), 0);
        ours.reads(1, true);
        ours.heard(1, doing(3).flatten());
        assert_eq!(ours.of(1).cloned().flatten().map(|f| f.list), Some(3));
        ours.heard(1, Some(Follower { species: 0, ..Follower::default() }));
        assert_eq!(ours.of(1), Some(&None), "one that can't be: nobody");
        ours.heard(1, doing(4).flatten());
        ours.left(1);
        assert_eq!(ours.of(1), None);
        ours.reads(1, true);
        ours.heard(1, doing(5).flatten());
        ours.alone();
        assert_eq!(ours.of(1), None);
        ours.heard(1, doing(6).flatten());
        ours.frame(&None, 10);
        assert_eq!(ours.of(1), None, "our game has no followers to show it with");
    }
}
