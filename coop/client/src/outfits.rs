//! # What the players' Pokemon wear
//!
//! Each game shows the other player's dressed Pokemon in the battles they share (docs/DRESS_UP.md "In
//! co-op"). Told and kept as the followers are ([`crate::news`]); what an outfit is: the protocol's
//! [`coop_protocol::Outfit`].

use crate::news::{News, Shared};
use coop_protocol::{Outfit, MAX_OUTFITS};
use std::time::Duration;

/// The outfits of a player's party; none = nobody in it is dressed.
pub type Outfits = Vec<Outfit>;

/// The outfits of the players on one connection.
pub type SharedOutfits = Shared<Outfits>;

/// Twice a second at most: a player who is dressing a Pokemon moves a prop many times.
impl News for Outfits {
    const EVERY: Duration = Duration::from_millis(500);

    fn checked(self) -> Self {
        if self.len() > MAX_OUTFITS {
            vec![]
        } else {
            self
        }
    }
}
