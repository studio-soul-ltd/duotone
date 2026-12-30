//! The outfit props of a dungeon's run, for the app (`duo_run_props`; docs/DRESS_UP_PLAN.md "Finding props
//! while playing"): the rules of [`duo_engine_host::prop_finds`] over the save's own bytes. The app writes the
//! answer into the game's mailbox; the game keeps it and gives the props (`src/code/dungeon/run.cpp` rule 18).

use std::ffi::c_int;

use duo_engine_host::follower::kept::{RECORD_SIZE, waiting_day_find};
use duo_engine_host::prop_finds::{self, RUN_RECORD_SIZE, Rules, RunRecord};

/// A copy of the save's record at `at`; `None`: null, the save has none.
///
/// # Safety
/// `at` is null or points at `N` readable bytes.
// Rust note: `N` is worked out from what the caller wants, so one function copies every record.
pub(crate) unsafe fn record_at<const N: usize>(at: *const u8) -> Option<[u8; N]> {
    // SAFETY: not null (checked first), and the caller promises N readable bytes; bytes need no alignment.
    (!at.is_null()).then(|| unsafe { at.cast::<[u8; N]>().read() })
}

/// The props of the run on: 1 and the boss's and the loot's in `out[0..2]`, as record 4 keeps them, when it
/// has none drawn yet; 0 = nothing to draw (`out` as it was); -1 = no wardrobe, run or `out`. `follower`: the
/// save's record 8, null = none.
///
/// # Safety
/// `wardrobe`, `run` and `follower` are each null or point at `DUO_WARDROBE`, `DUO_RUN_RECORD` and
/// `DUO_FOLLOWER_RECORD` readable bytes, `out` is null or points at two writable ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_run_props(
    wardrobe: *const u8,
    run: *const u8,
    follower: *const u8,
    out: *mut u8,
) -> c_int {
    // SAFETY: each null or that many readable bytes: the caller's promise.
    let (wardrobe, run, follower) = unsafe {
        (record_at(wardrobe), record_at::<RUN_RECORD_SIZE>(run), record_at::<RECORD_SIZE>(follower))
    };
    let (Some(wardrobe), Some(run), false) = (wardrobe, run, out.is_null()) else { return -1 };
    let day_find = follower.as_ref().map_or(0, waiting_day_find);
    let Some(props) = prop_finds::answer(&wardrobe, &RunRecord(run), day_find) else { return 0 };
    // SAFETY: not null (above), and the caller promises two writable bytes.
    unsafe { out.cast::<[u8; 2]>().write(props) };
    1
}

/// The chance in percent that a run's own prop turns up after a battle won in it.
#[unsafe(no_mangle)]
pub extern "C" fn duo_run_props_percent() -> c_int {
    Rules::built_in().map_or(0, |rules| rules.battle_percent.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_reader::wardrobe::BYTES;

    #[test]
    fn the_header_says_how_many_bytes() {
        let header = include_str!("../include/duo_engine.h");
        for (name, size) in [("WARDROBE", BYTES), ("RUN_RECORD", RUN_RECORD_SIZE)] {
            assert!(header.contains(&format!("#define DUO_{name} {size}\n")), "{name} {size}");
        }
    }

    #[test]
    fn a_run_without_props_gets_them_and_null_pointers_nothing() {
        let (wardrobe, mut run, mut out) = ([0u8; BYTES], [0u8; RUN_RECORD_SIZE], [0u8; 2]);
        // SAFETY: arrays of the sizes asked for, or null.
        let ask = |wardrobe: *const u8, run: &[u8; RUN_RECORD_SIZE], out: *mut u8| unsafe {
            duo_run_props(wardrobe, run.as_ptr(), std::ptr::null(), out)
        };
        assert_eq!(ask(wardrobe.as_ptr(), &run, out.as_mut_ptr()), 0, "no run is on");
        run[6] = 1; // (its state: running)
        assert_eq!(ask(std::ptr::null(), &run, out.as_mut_ptr()), -1);
        assert_eq!(ask(wardrobe.as_ptr(), &run, std::ptr::null_mut()), -1);
        assert_eq!(ask(wardrobe.as_ptr(), &run, out.as_mut_ptr()), 1);
        assert!((1..=100).contains(&out[0]) && out[1] != 0);
        assert!((1..=100).contains(&duo_run_props_percent()));
    }
}
