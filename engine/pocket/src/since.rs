//! What happened on the island since the player last looked: the **"While you were away"** card
//! (docs/POCKET_DIMENSION.md "Plan: 4c-3b branch 3", Answer 12, D5, G8).
//!
//! The runner (crate::work) counts each thing as it happens, at the one place it happens: a tile
//! cleared, a fruit picked into the Crates, a machine's batch. It also notes when a load had to
//! wait at the Crates for room ("Your Crates are full"). The app tells the store whenever the
//! player is looking at the island ([`crate::Pocket::away_seen`]): what the player watches isn't
//! news, so the counts start again from there. On opening the island, the card shows when
//! [`Away::due`]: ten minutes or more and something to say.
//!
//! The counts are news, not the island's goods: the store file keeps them in an optional
//! section (crate::file, `0x8005 since`) that never refuses the file.

use std::collections::BTreeMap;

use crate::catalog::{MachineKind, Thing};
use crate::land::Obstacle;

/// The card shows only after this many island seconds away (D5: 10 minutes).
pub const SHOW_AFTER: u64 = 10 * 60;

/// One line of the card: what it counts. The number in the file is [`Line::kind`]
/// (append-only: a saved line's kind never changes meaning).
///
/// Rust note: deriving `Ord` sorts the variants in the order written, then by what they hold, so
/// the card's lines come out grouped (all the cleared, then the picked, then the batches).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Line {
    /// Tiles cleared of this obstacle.
    Cleared(Obstacle),
    /// This fruit picked and put into the Crates.
    Picked(Thing),
    /// Batches made by machines of this kind (a node's too; a plant's ripening isn't one).
    Batches(MachineKind),
}

impl Line {
    /// The file's kind byte and `u16` (crate::file's `0x8005 since`).
    pub fn to_file(self) -> (u8, u16) {
        match self {
            Line::Cleared(o) => (0, u16::from(o as u8)),
            Line::Picked(t) => (1, t.pack()),
            Line::Batches(k) => (2, k),
        }
    }

    /// The line a file's kind byte and `u16` mean (`None`: a kind this version doesn't know, an
    /// obstacle that isn't one, or a thing that doesn't unpack).
    pub fn from_file(kind: u8, what: u16) -> Option<Line> {
        match kind {
            0 => Obstacle::from_id(u8::try_from(what).ok()?).map(Line::Cleared),
            1 => Thing::unpack(what).map(Line::Picked),
            2 => Some(Line::Batches(what)),
            _ => None,
        }
    }
}

/// The counts since the player last looked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Since {
    /// The island time (seconds) the counts started at: the last look, or the island's opening.
    pub(crate) from: u64,
    pub(crate) lines: BTreeMap<Line, u32>,
    /// A load waited at the Crates for room since then.
    pub(crate) crates_full: bool,
}

impl Since {
    /// Counts starting at island time `from`, nothing counted yet.
    pub fn starting(from: u64) -> Since {
        Since { from, ..Since::default() }
    }

    pub fn from(&self) -> u64 {
        self.from
    }

    /// The lines, in the card's order, each with its count (never 0).
    pub fn lines(&self) -> &BTreeMap<Line, u32> {
        &self.lines
    }

    pub fn crates_full(&self) -> bool {
        self.crates_full
    }

    /// Something to say: a line, or the Crates were full.
    pub fn anything(&self) -> bool {
        !self.lines.is_empty() || self.crates_full
    }

    /// `n` more of `line` (saturating: a count never wraps round).
    pub(crate) fn add(&mut self, line: Line, n: u32) {
        if n == 0 {
            return;
        }
        let count = self.lines.entry(line).or_insert(0);
        *count = count.saturating_add(n);
    }
}

/// The card's facts now: how long the player has been away, and what was counted.
#[derive(Debug, Clone, Copy)]
pub struct Away<'a> {
    /// Island seconds run since the counts started.
    pub seconds: u64,
    pub since: &'a Since,
}

impl Away<'_> {
    /// Whether opening the island shows the card: ten minutes or more, and something to say.
    pub fn due(&self) -> bool {
        self.seconds >= SHOW_AFTER && self.since.anything()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_goes_to_the_file_and_back() {
        for line in [
            Line::Cleared(Obstacle::OreRock),
            Line::Picked(Thing::Item(155)),
            Line::Picked(Thing::Material(7)),
            Line::Batches(16),
        ] {
            let (kind, what) = line.to_file();
            assert_eq!(Line::from_file(kind, what), Some(line));
        }
        assert_eq!(Line::from_file(3, 0), None, "a kind from a later version");
        assert_eq!(Line::from_file(0, 99), None, "no such obstacle");
    }

    #[test]
    fn due_after_ten_minutes_with_something_to_say() {
        let mut s = Since::starting(100);
        assert!(!Away { seconds: 3600, since: &s }.due(), "nothing happened");
        s.add(Line::Batches(1), 2);
        assert!(!Away { seconds: SHOW_AFTER - 1, since: &s }.due());
        assert!(Away { seconds: SHOW_AFTER, since: &s }.due());
        let full = Since { crates_full: true, ..Since::starting(0) };
        assert!(Away { seconds: SHOW_AFTER, since: &full }.due(), "full Crates are news too");
    }

    #[test]
    fn counts_saturate_and_none_is_nothing() {
        let mut s = Since::default();
        s.add(Line::Batches(1), 0);
        assert!(!s.anything());
        s.add(Line::Batches(1), u32::MAX);
        s.add(Line::Batches(1), 5);
        assert_eq!(s.lines()[&Line::Batches(1)], u32::MAX);
    }
}
