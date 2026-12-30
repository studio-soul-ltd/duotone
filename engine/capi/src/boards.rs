//! The gates' live lines for the app (`duo_boards_*`; docs/GATE_BOARDS.md "Live lines"): `duo_boards` with the
//! letters of the player's own ROM.

use std::ffi::c_int;

use duo_boards::{Feed, GATE_SIZE, LINES_SIZE, Letter, written};
use duo_ondevice::screen_art::Face;

use crate::screen_art::DuoScreenArt;

/// The boards set their letters one pixel apart (overlay 104 0x21EFEF2).
const APART: u32 = 1;

/// Rust note: `'a` is the caller's to choose, so only code that knows how long the bytes stay may use this.
///
/// # Safety
/// `bytes` is null (read as nothing) or points at `len` readable bytes that stay as they are for `'a`.
unsafe fn slice<'a>(bytes: *const u8, len: usize) -> &'a [u8] {
    if bytes.is_null() {
        return &[];
    }
    // SAFETY: not null, and our caller's promise.
    unsafe { std::slice::from_raw_parts(bytes, len) }
}

/// 1 = a feed this app can take, 0 = not one, or one for a newer app.
///
/// # Safety
/// `feed` is null or points at `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_boards_takes(feed: *const u8, len: usize) -> c_int {
    // SAFETY: our caller's promise; the bytes are only used in this call.
    Feed::read(unsafe { slice(feed, len) }).is_some().into()
}

/// The feed's lines that are on at `now` (Unix seconds), as the mailbox `IRONBORD` keeps them: how many, and all of
/// its `lines` in `out`. -1 = nothing written: `feed` isn't one, or `art` or `out` is null. A line with a letter
/// `art`'s dialogue font hasn't got is left out (so all of them are when the font is missing).
///
/// # Safety
/// `art` is null or came from `duo_screen_art_open`; `feed` is null or points at `len` readable bytes, `gates` (the
/// mailbox's table) is null or points at `gate_count` times `DUO_BOARDS_GATE`; `out` is null or points at
/// `DUO_BOARDS_LINES` writable ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_boards_lines(
    art: *const DuoScreenArt,
    feed: *const u8,
    len: usize,
    now: i64,
    gates: *const u8,
    gate_count: usize,
    out: *mut u8,
) -> c_int {
    // SAFETY: our caller's promises; none of it is kept after this call.
    let (art, feed, gates) =
        unsafe { (art.as_ref(), slice(feed, len), slice(gates, gate_count * GATE_SIZE)) };
    let (Some(art), Some(feed), false) = (art, Feed::read(feed), out.is_null()) else { return -1 };
    let lines = feed.live(now, gates, |letter| {
        let (code, advance) = art.0.game_letter(Face::Words, letter)?;
        Some(Letter { code, width: u32::from(advance) + APART })
    });
    // SAFETY: not null (above), and our caller promises that many writable bytes.
    unsafe { out.cast::<[u8; LINES_SIZE]>().write(written(&lines)) };
    lines.len() as c_int
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_ondevice::screen_art::toy;
    use std::ptr::{null, null_mut};

    #[test]
    fn the_header_says_how_many_bytes() {
        let header = include_str!("../include/duo_engine.h");
        for (name, size) in [("GATE", GATE_SIZE), ("LINES", LINES_SIZE)] {
            assert!(header.contains(&format!("#define DUO_BOARDS_{name} {size}\n")), "{name} {size}");
        }
    }

    /// The toy font has only A and ?: no line of words can be written with it, and no diamond.
    #[test]
    fn only_what_the_games_font_has_is_written() {
        let art = DuoScreenArt(toy::art("capi-boards"));
        let feed = r#"{"format": 1, "lines": [{"gates": ["*"], "text": "◇ A", "from": 0, "until": null}]}"#;
        let mut out = [9; LINES_SIZE];
        let lines = |art: *const DuoScreenArt, feed: &str, out: *mut u8| {
            // SAFETY: the feed's own length, no gates, `out` null or an array of the size asked for.
            unsafe { duo_boards_lines(art, feed.as_ptr(), feed.len(), 1, null(), 0, out) }
        };
        assert_eq!(lines(null(), feed, out.as_mut_ptr()), -1);
        assert_eq!(lines(&raw const art, feed, null_mut()), -1);
        assert_eq!(lines(&raw const art, "<html>", out.as_mut_ptr()), -1);
        assert_eq!(out, [9; LINES_SIZE]);
        assert_eq!(lines(&raw const art, feed, out.as_mut_ptr()), 0);
        assert_eq!(out, [0; LINES_SIZE]);
        // SAFETY: the feed's own length; null.
        let takes = unsafe { (duo_boards_takes(feed.as_ptr(), feed.len()), duo_boards_takes(null(), 4)) };
        assert_eq!(takes, (1, 0));
    }
}
