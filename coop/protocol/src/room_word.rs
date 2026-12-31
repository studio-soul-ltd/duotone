//! # Words for the room that an older relay carries too
//!
//! A relay reads every message and writes it again. So a relay that doesn't know a new field drops it, and one
//! that doesn't know a new message hangs up: something new to say needs a new relay and a new
//! [`crate::PROTOCOL_VERSION`], and until everyone has both, players of two versions can't meet.
//!
//! One message passes through unread: `engine_battle`, whose text is only for the two battle engines. Every
//! version 24 relay hands it on, from either player. Battle number 0 is "no battle" to every game, so a game
//! that doesn't know these words drops the text without showing or answering anything. That is where a
//! [`RoomWord`] travels: **for small things about the room, said rarely** (an older game keeps each one for 15
//! seconds before it drops it). The next version of the protocol can give them messages of their own.

use crate::Message;
use serde::{Deserialize, Serialize};

/// The battle number that means "for the room": no battle has it.
const NO_BATTLE: u32 = 0;

/// Something one game says to the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "room", rename_all = "snake_case")]
pub enum RoomWord {
    /// The host's: how fast fast forward is. (Whether it is on is in the room's settings.)
    FastForward(FastForward),
}

/// How fast the room's fast forward is.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FastForward {
    /// Frames a second; 1000 = as fast as it can.
    pub fps: u16,
}

impl RoomWord {
    /// As the relay carries it.
    pub fn message(&self, player_id: u8) -> Message {
        // Rust note: `expect` stops the program with this text on an error. Plain numbers always become JSON.
        let body = serde_json::to_string(self).expect("a room word is plain JSON");
        Message::EngineBattle { player_id, battle: NO_BATTLE, body }
    }

    /// Whether an `engine_battle` with this number is one of these rather than a piece of a battle.
    pub fn is_for(battle: u32) -> bool {
        battle == NO_BATTLE
    }

    /// The word in such a message; `None` = one of a later version, or nonsense.
    pub fn read(body: &str) -> Option<RoomWord> {
        serde_json::from_str(body).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_travels_as_a_piece_of_no_battle() {
        let word = RoomWord::FastForward(FastForward { fps: 240 });
        let Message::EngineBattle { player_id: 0, battle, body } = word.message(0) else {
            panic!("another message")
        };
        assert!(RoomWord::is_for(battle));
        assert_eq!(body, r#"{"room":"fast_forward","fps":240}"#);
        assert_eq!(RoomWord::read(&body), Some(word));
    }

    #[test]
    fn what_a_later_version_says_is_no_word() {
        assert_eq!(RoomWord::read(r#"{"room":"weather","rain":true}"#), None);
        assert_eq!(RoomWord::read(r#"{"room":"fast_forward","on":true}"#), None);
        assert_eq!(RoomWord::read("hello"), None);
        // (a field more is fine)
        assert!(RoomWord::read(r#"{"room":"fast_forward","fps":120,"why":2}"#).is_some());
        assert!(!RoomWord::is_for(1));
    }
}
