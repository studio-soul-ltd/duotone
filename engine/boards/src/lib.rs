//! The live lines on the gates' electric boards: from the feed's bytes (docs/BOARDS_FEED.md) to the bytes of
//! the game's mailbox `IRONBORD` (`src/mailboxes/IRONBORD.json`).
//!
//! The service promises a good feed; this checks every promise again, because the lines go into the game's
//! memory. A bad line is dropped alone, a file that isn't a feed is refused whole ([`Feed::read`]).
//!
//! ```
//! let feed = duo_boards::Feed::read(
//!     r#"{"format": 1, "lines": [{"gates": ["*"], "text": "◇ Hi.", "from": 100, "until": null}]}"#.as_bytes(),
//! )
//! .unwrap();
//! let six_wide = |letter: char| Some(duo_boards::Letter { code: letter as u16, width: 6 });
//! assert_eq!(feed.live(99, &[], six_wide).len(), 0); // it starts at 100
//! assert_eq!(feed.live(100, &[], six_wide).len(), 1);
//! ```

use serde::Deserialize;

// Rust note: `include!` puts another file's text here. This one is made by codebuild from the
// mailbox's description; it lists every field, and we use only some.
#[allow(dead_code)]
mod mailbox {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONBORD.rs"));
}
use mailbox::{board_gate, board_line};

/// The mailbox's room for lines, in bytes, and one gate of the game's table.
pub const LINES_SIZE: usize = mailbox::LINES_COUNT * board_line::SIZE;
pub const GATE_SIZE: usize = board_gate::SIZE;

/// The feed's limits (docs/BOARDS_FEED.md "Order and limits").
const FORMAT: u32 = 1;
const MOST_BYTES: usize = 64 * 1024;
const MOST_IN_FILE: usize = 32;
const MOST_LIVE: usize = mailbox::LINES_COUNT;
const MOST_AT_A_GATE: usize = 3;
const EVERY_GATE: &str = "*";
const BEGINS: &str = "◇ ";
/// How wide a board's line may be, in pixels (docs/GATE_BOARDS.md).
const MOST_WIDE: u32 = 912;
const ENDS: u16 = 0xFFFF;
/// The game reads what follows this one as a command.
const GAME_CONTROL: char = '\u{F000}';

/// A letter as the game's font has it: its number there, and how far the next one is on a board.
#[derive(Debug, Clone, Copy)]
pub struct Letter {
    pub code: u16,
    pub width: u32,
}

/// A feed that can be taken.
#[derive(Debug, Deserialize)]
pub struct Feed {
    format: u32,
    #[serde(default)]
    off: bool,
    // Rust note: `Value` is any JSON. Each line is read on its own, so one that is wrong spoils only itself.
    #[serde(default)]
    lines: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct Entry {
    gates: Vec<String>,
    text: String,
    from: i64,
    until: Option<i64>,
}

/// A line that is on now, as the mailbox keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// bit n: gate n of the game's table; bit `EVERY_OTHER_GATE`: the gates that aren't in it
    gates: u64,
    text: Vec<u16>,
}

impl Feed {
    /// `None`: not a feed, or one for a newer client.
    pub fn read(bytes: &[u8]) -> Option<Feed> {
        if bytes.len() > MOST_BYTES {
            return None;
        }
        serde_json::from_slice(bytes).ok().filter(|feed: &Feed| feed.format == FORMAT)
    }

    /// The lines that are on at `now` (Unix seconds) in the feed's order. `gates`: the game's table, whole
    /// ([`GATE_SIZE`] bytes each). `letter`: a letter of the game's font, `None` for one it hasn't got.
    pub fn live(&self, now: i64, gates: &[u8], letter: impl Fn(char) -> Option<Letter>) -> Vec<Line> {
        if self.off {
            return Vec::new();
        }
        let gates: Vec<&[u8]> = gates.as_chunks::<GATE_SIZE>().0.iter().map(|gate| id_of(gate)).collect();
        let mut at_gate = [0; u64::BITS as usize];
        let mut live = Vec::new();
        for entry in self.lines.iter().take(MOST_IN_FILE) {
            let Ok(entry) = Entry::deserialize(entry) else { continue };
            if now < entry.from || entry.until.is_some_and(|until| now >= until) {
                continue;
            }
            let Some(line) = entry.line(&gates, &letter) else { continue };
            let its_gates = || (0..at_gate.len()).filter(|gate| line.gates >> gate & 1 == 1);
            if live.len() == MOST_LIVE || its_gates().any(|gate| at_gate[gate] == MOST_AT_A_GATE) {
                continue;
            }
            for gate in its_gates().collect::<Vec<_>>() {
                at_gate[gate] += 1;
            }
            live.push(line);
        }
        live
    }
}

/// The id in an entry of the game's table: up to the first 0.
fn id_of(gate: &[u8]) -> &[u8] {
    let id = &gate[board_gate::OFF_ID..];
    id.split(|byte| *byte == 0).next().unwrap_or(id)
}

impl Entry {
    /// `None` when a board can't show it, or none of its gates is in this game.
    fn line(&self, gates: &[&[u8]], letter: impl Fn(char) -> Option<Letter>) -> Option<Line> {
        let on = if self.gates == [EVERY_GATE] {
            u64::MAX
        } else {
            let known = gates.iter().take(mailbox::EVERY_OTHER_GATE as usize).enumerate();
            known
                .filter(|(_, id)| self.gates.iter().any(|gate| gate.as_bytes() == **id))
                .fold(0, |on, (n, _)| on | 1 << n)
        };
        if on == 0
            || !self.text.starts_with(BEGINS)
            || self.text.contains(|c: char| c.is_control() || c == GAME_CONTROL)
        {
            return None;
        }
        // Rust note: collecting Options gives None if any one of them is None.
        let letters: Vec<Letter> = self.text.chars().map(letter).collect::<Option<_>>()?;
        let wide: u32 = letters.iter().map(|letter| letter.width).sum();
        // (one place is for ENDS)
        if wide > MOST_WIDE || letters.len() >= board_line::TEXT_COUNT {
            return None;
        }
        Some(Line { gates: on, text: letters.iter().map(|letter| letter.code).collect() })
    }
}

/// The mailbox's `lines`, all of them: these, then empty ones.
pub fn written(lines: &[Line]) -> [u8; LINES_SIZE] {
    let mut out = [0; LINES_SIZE];
    for (line, room) in lines.iter().zip(out.as_chunks_mut::<{ board_line::SIZE }>().0) {
        room[board_line::OFF_GATES..][..8].copy_from_slice(&line.gates.to_le_bytes());
        let text = room[board_line::OFF_TEXT..].as_chunks_mut::<2>().0;
        for (letter, place) in line.text.iter().chain([&ENDS]).zip(text) {
            *place = letter.to_le_bytes();
        }
    }
    out
}

#[cfg(test)]
mod tests;
