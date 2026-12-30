//! # What each player's game says of its own
//!
//! Some things of a player are simply shown by the other's game: their follower Pokemon (`follower.rs`),
//! what their Pokemon wear (`outfits.rs`). A [`Shared`] per connection and per kind decides when ours is
//! told and keeps what the others said: fed with what our game says ([`Shared::frame`]) and with every
//! message of its kind that arrives ([`Shared::heard`]).
//!
//! As in `run.rs`, a message says **what is**, not what happened. So only the newest counts: when it
//! changes several times in a moment, the ones in between are never sent, and somebody who joins or comes
//! back catches up with the next message.

use std::collections::HashMap;
use std::time::Duration;

/// A kind of thing that is shared like this. Its `Default` is "nothing to show".
///
/// Rust note: a trait can ask for constants too (`EVERY`), and for other traits (`Clone`...): what follows
/// the `:`. [`Shared`] then works for any type that has all of it.
pub trait News: Clone + PartialEq + Default {
    /// At least this long between two messages (the relay lets through a few more).
    const EVERY: Duration;
    /// As it may be shown: what can't be (a broken or hostile sender) is nothing.
    fn checked(self) -> Self;
}

/// The players' things of one kind on one connection (see the module notes).
#[derive(Debug, Clone)]
pub struct Shared<T> {
    /// Ours. `None` = our game doesn't have such things at all.
    mine: Option<T>,
    /// The players who read them, with the latest from each (nothing: not heard yet).
    others: HashMap<u8, T>,
    /// True when ours must be sent: it changed, or somebody new reads it.
    dirty: bool,
    /// When we last sent it, on our own clock (ms since we connected).
    sent_at: Option<u64>,
}

// Rust note: `#[derive(Default)]` would work here only for a `T` with a default; written out, it needs none.
impl<T> Default for Shared<T> {
    fn default() -> Self {
        Shared { mine: None, others: HashMap::new(), dirty: false, sent_at: None }
    }
}

impl<T: News> Shared<T> {
    /// Whether our game has such things (what our `engine` message says).
    pub fn active(&self) -> bool {
        self.mine.is_some()
    }

    /// Player `id` reads them (`reads`), or doesn't: they hear ours.
    pub fn reads(&mut self, id: u8, reads: bool) {
        if reads {
            // (also when they only say it again, as when their level cap changes: harmless)
            self.others.entry(id).or_default();
            self.dirty = true;
        } else {
            self.others.remove(&id);
        }
    }

    /// Player `id` left, is away, or came back on a new connection: theirs is gone.
    pub fn left(&mut self, id: u8) {
        self.others.remove(&id);
    }

    /// Our own connection dropped: nobody is here until the relay says so again.
    pub fn alone(&mut self) {
        self.others.clear();
    }

    /// Player `from` says what theirs is now.
    pub fn heard(&mut self, from: u8, theirs: T) {
        self.others.insert(from, theirs.checked());
    }

    /// Player `id`'s, if they said it and our game can show it.
    pub fn of(&self, id: u8) -> Option<&T> {
        self.others.get(&id).filter(|_| self.active())
    }

    /// One frame, at `now` (ms on our own clock): what our game says, and what to send when something must
    /// go out.
    ///
    /// Rust note: `mine` is borrowed, as most frames change nothing: it is copied only when it is new.
    pub fn frame(&mut self, mine: &Option<T>, now: u64) -> Option<T> {
        if *mine != self.mine {
            self.mine.clone_from(mine);
            self.dirty = true;
        }
        // Rust note: `is_some_and` is false for `None`: nothing sent yet, so nothing to wait for.
        let too_soon = self.sent_at.is_some_and(|at| now < at + T::EVERY.as_millis() as u64);
        if !self.dirty || self.others.is_empty() || too_soon {
            return None;
        }
        let said = self.mine.clone()?;
        self.dirty = false;
        self.sent_at = Some(now);
        Some(said)
    }
}
