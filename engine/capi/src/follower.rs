//! The follower Pokémon's finds for the app (`duo_follower_next`; docs/FOLLOWERS_PLAN.md "Built: the
//! finds"): the rules of [`duo_engine_host::follower`] over the bytes the game keeps
//! (`src/mailboxes/IRONFIND.json`). The app says which day it is and carries the answer; the game keeps the
//! finds and gives them to the player (`src/code/follower/finds.cpp`).

use std::ffi::c_int;

use crate::prop_finds::record_at;
use duo_engine_host::follower::Rules;
use duo_engine_host::follower::kept::{ANSWER_SIZE, BOX_SIZE, RECORD_SIZE};
use duo_engine_host::prop_finds::RunRecord;

/// What the follower does now: 1 and the mailbox's `answer` in `out`, or 0 for a null pointer (nothing
/// written). `game` is the mailbox, `record` the save's `FollowerRecord`; `today` in days since 1970-01-01
/// on the device's own calendar, 0 = not known. `at_once` (a developer's tool) not 0: it runs off now, to a
/// find if there is one to collect. `wardrobe` and `run`: the save's records 7 and 4, null = it has none:
/// without a wardrobe it finds no outfit props.
///
/// # Safety
/// `game` and `record` are each null or point at that many readable bytes (`DUO_FOLLOWER_BOX`,
/// `DUO_FOLLOWER_RECORD`), so are `wardrobe` and `run` (`DUO_WARDROBE`, `DUO_RUN_RECORD`), `out` is null
/// or points at `DUO_FOLLOWER_ANSWER` writable ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_follower_next(
    game: *const u8,
    record: *const u8,
    wardrobe: *const u8,
    run: *const u8,
    today: u32,
    at_once: c_int,
    out: *mut u8,
) -> c_int {
    if game.is_null() || record.is_null() || out.is_null() {
        return 0;
    }
    let Some(rules) = Rules::built_in() else { return 0 };
    // Rust note: a pointer to an array type reads all its bytes at once, as a copy of our own.
    // SAFETY: not null (above), and the caller promises that many readable bytes; bytes need no alignment.
    let (game, record) =
        unsafe { (game.cast::<[u8; BOX_SIZE]>().read(), record.cast::<[u8; RECORD_SIZE]>().read()) };
    // SAFETY: each null or that many readable bytes: the caller's promise.
    let (wardrobe, run) = unsafe { (record_at(wardrobe), record_at(run).map(RunRecord)) };
    let answer = rules.answer(&game, &record, wardrobe.as_ref(), run.as_ref(), today, at_once != 0);
    // SAFETY: not null (above), and the caller promises ANSWER_SIZE writable bytes.
    unsafe { out.cast::<[u8; ANSWER_SIZE]>().write(answer) };
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The header's numbers (`DUO_FOLLOWER_*`) are the layouts'.
    #[test]
    fn the_header_says_how_many_bytes() {
        let header = include_str!("../include/duo_engine.h");
        for (name, size) in [("BOX", BOX_SIZE), ("RECORD", RECORD_SIZE), ("ANSWER", ANSWER_SIZE)] {
            assert!(header.contains(&format!("#define DUO_FOLLOWER_{name} {size}\n")), "{name} {size}");
        }
    }

    #[test]
    fn a_day_is_answered_and_a_null_pointer_isnt() {
        let (game, record, mut out) = ([0; BOX_SIZE], [0; RECORD_SIZE], [9; ANSWER_SIZE]);
        // SAFETY: arrays of the sizes asked for, or null.
        let next = |game: *const u8, out: *mut u8| unsafe {
            duo_follower_next(game, record.as_ptr(), std::ptr::null(), std::ptr::null(), 20_810, 0, out)
        };
        assert_eq!(next(std::ptr::null(), out.as_mut_ptr()), 0);
        assert_eq!(next(game.as_ptr(), std::ptr::null_mut()), 0);
        assert_eq!(out, [9; ANSWER_SIZE]);
        assert_eq!(next(game.as_ptr(), out.as_mut_ptr()), 1);
        assert_eq!(out[..4], 20_810_u32.to_le_bytes());
    }
}
