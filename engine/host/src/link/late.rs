//! The late Guest: a shared battle that is over on our game, the Host's, but maybe not on the Guest's.
//!
//! Its or our connection dropped and our game ended the battle alone (2026-12-02: the Guest waited for
//! ever), or only the last piece, the Guest's end, was lost with the connection (card yi7kasmd: its
//! battle ended as ran away: not won, no catch, no effort values). So the last shared battle we hosted to
//! its end is kept as a [`LateGuest`], and a Guest that asks to resume gets everything it missed, its
//! end last.

use super::{LINGER_MS, Link};
use crate::host::{GuestRest, Host};
use crate::wire::Body;

/// The last shared battle we hosted to its end, for a Guest that may still ask for the rest of it.
///
/// **How long it is kept** (nothing else lets it go): until nothing was heard from its Guest for
/// [`LINGER_MS`], counted from our end or from the Guest's last piece; until the next shared battle we
/// host is over; or until its number means another battle. It is kept through the closing, the map and
/// our next battle. The co-op session isn't told of it: for the session it is over once we are on the map.
pub(super) struct LateGuest {
    battle: u32,
    rest: GuestRest,
    /// The clock at our end, then at the Guest's last piece.
    heard_ms: u64,
}

impl Link<'_> {
    /// Our game's end of the shared battle `running` has gone out: what its Guest may still need is
    /// kept, in the place of an older battle's.
    pub(super) fn keep_for_late_guest(&mut self, host: Host<'_>) {
        self.late = host.into_guest_rest().map(|rest| LateGuest {
            battle: self.running,
            rest,
            heard_ms: self.last_ms,
        });
    }

    /// A piece from the Guest of the battle that is over here. False = it isn't one.
    pub(super) fn receive_late(&mut self, battle: u32, piece: &str) -> bool {
        let Some(late) = self.late.as_mut().filter(|l| l.battle == battle) else { return false };
        // (each game counts its own battles, so the partner may host one under this number: what its
        // Host sends isn't ours to take)
        let Ok(body) = Body::from_text(piece) else { return false };
        if !body.from_guest() {
            return false;
        }
        late.heard_ms = self.last_ms;
        let resumed = matches!(body, Body::Resume { .. });
        let pieces = late.rest.receive(body);
        self.send(battle, pieces);
        if resumed {
            self.notes.push(format!(
                "[engine] shared battle #{battle}: over here; its guest is back and gets the rest of it"
            ));
        }
        true
    }

    /// Once a frame: nothing heard from its Guest for [`LINGER_MS`] lets the battle go.
    pub(super) fn forget_late_guest(&mut self, now_ms: u64) {
        // Rust note: `take_if` empties the `Option` when the closure says yes.
        self.late.take_if(|l| now_ms.saturating_sub(l.heard_ms) >= LINGER_MS);
    }

    /// Battle number `battle` means a new battle from now on (they begin again at 1 on every map).
    pub(super) fn forget_number(&mut self, battle: u32) {
        self.late.take_if(|l| l.battle == battle);
    }
}
