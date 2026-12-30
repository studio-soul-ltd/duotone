//! When an affix acts **on the screen**: the notes in the server command queue ([`AffixAct`]), each
//! reported once the game's client has read past it.
//!
//! The engine plays a turn at once; the game then shows it for many seconds, command by command. The
//! notes lie in the queue at their places among the commands (translate/engine9.rs writes them, the
//! game skips them), and the client says how much of its copy of the queue it has read
//! ([`super::game::client_queue`]). So the battle screen's effects start with what they belong to,
//! at any speed, on the Host's game and on a Guest's.

use std::collections::VecDeque;

use super::popups;
use crate::scq::{self, AffixAct};

/// The client's copy of the queue: its size, and how much of it has been read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClientQueue {
    pub size: u32,
    pub read: u32,
}

/// The acts of the queue the game plays now, and the ones it has reached.
#[derive(Debug, Default)]
pub struct Notes {
    /// Not reached yet: the place in the queue right after each one's note.
    ahead: VecDeque<(u32, AffixAct)>,
    /// The client's queue when ours was handed over: the last one, read to its end, until it takes
    /// ours. `None`: it has.
    last: Option<ClientQueue>,
    reached: Vec<AffixAct>,
}

/// The most acts kept for the battle screen (a program that doesn't ask for them: the newest stay).
const KEPT: usize = 32;

impl Notes {
    /// `queue` is handed to the game, whose client still has the one before (`client`).
    pub fn sent(&mut self, queue: &[u8], client: ClientQueue) {
        self.reach(u32::MAX); // (it was played to its end)
        self.last = Some(client);
        popups::walk(queue, |cmd, bytes, next| {
            if cmd == usize::from(scq::SKIP)
                && let Some(act) = AffixAct::read(bytes)
            {
                self.ahead.push_back((next as u32, act));
            }
        });
    }

    /// Every frame.
    pub fn frame(&mut self, client: ClientQueue) {
        if self.last.is_some_and(|last| last == client) {
            return;
        }
        self.last = None;
        self.reach(client.read);
    }

    fn reach(&mut self, read: u32) {
        while self.ahead.front().is_some_and(|&(at, _)| at <= read) {
            self.reached.extend(self.ahead.pop_front().map(|(_, act)| act));
        }
        let extra = self.reached.len().saturating_sub(KEPT);
        self.reached.drain(..extra);
    }

    /// The acts reached since the last call, in order.
    pub fn take(&mut self) -> Vec<AffixAct> {
        std::mem::take(&mut self.reached)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEALED: AffixAct = AffixAct { pokemon: 3, affix: 7, changed: 1 << 3, spent: false };
    const BURNED: AffixAct = AffixAct { pokemon: 12, affix: 4, changed: 1, spent: true };

    /// A message, a note, a message, a note at the very end.
    fn queue() -> Vec<u8> {
        let message = || (0x5B, vec![27, 3]);
        scq::encode(&[message(), HEALED.command(), message(), BURNED.command()]).unwrap()
    }

    #[test]
    fn each_act_comes_when_the_client_has_read_past_it() {
        let queue = queue();
        let size = queue.len() as u32;
        let last = ClientQueue { size, read: size };
        let mut notes = Notes::default();
        notes.sent(&queue, last);
        // the client still has the turn before, as long as this one and read to its end
        notes.frame(last);
        assert_eq!(notes.take(), []);
        notes.frame(ClientQueue { size, read: 0 });
        notes.frame(ClientQueue { size, read: 12 });
        assert_eq!(notes.take(), [], "the first message only");
        // the note and the message after it are read together: the act comes with that message
        notes.frame(ClientQueue { size, read: 30 });
        assert_eq!(notes.take(), [HEALED]);
        assert_eq!(notes.take(), [], "each once");
        notes.frame(ClientQueue { size, read: size });
        assert_eq!(notes.take(), [BURNED]);
    }

    #[test]
    fn a_queue_played_between_two_looks_loses_nothing() {
        let mut notes = Notes::default();
        notes.sent(&queue(), ClientQueue::default());
        notes.sent(&[], ClientQueue::default());
        assert_eq!(notes.take(), [HEALED, BURNED]);
    }
}
