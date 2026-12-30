//! The daily Rifts for the app (`duo_rift_*`; docs/RIFTS_PLAN.md "Built: the day"): the draw of `duo_rift`, over
//! the bytes the game keeps (`src/mailboxes/IRONRIFT.json`). The app says which day it is and carries the answer; whether
//! the player may still go in is the game's to decide (`src/code/rift/day.cpp`).

use std::ffi::{c_char, c_int};

use duo_rift::rules::by_id;
use duo_rift::{KEPT_SIZE, PLAYER_SIZE, RECORD_SIZE, Rules};

use crate::to_c;

/// The Rift of day `day` (days since 1970-01-01 on the device's own calendar) for the player the game asks for:
/// 1 and its bytes in `out`, or 0 when they have none that day (or a null pointer; nothing written). `player` is the
/// mailbox's `RiftPlayer`, `record` the save's `RiftRecord`; `out` gets a `RiftDay`.
///
/// # Safety
/// `player` and `record` are each null or point at that many readable bytes (`DUO_RIFT_PLAYER`,
/// `DUO_RIFT_RECORD`), `out` is null or points at `DUO_RIFT_DAY` writable ones.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_rift_offer(
    day: u32,
    player: *const u8,
    record: *const u8,
    out: *mut u8,
) -> c_int {
    if player.is_null() || record.is_null() || out.is_null() {
        return 0;
    }
    // Rust note: a pointer to an array type reads all its bytes at once, as a copy of our own.
    // SAFETY: not null (above), and the caller promises that many readable bytes; bytes need no alignment.
    let (player, record) =
        unsafe { (player.cast::<[u8; PLAYER_SIZE]>().read(), record.cast::<[u8; RECORD_SIZE]>().read()) };
    let Ok(rift) = Rules::built_in().offer(day, &player, &record) else { return 0 };
    // SAFETY: not null (above), and the caller promises KEPT_SIZE writable bytes.
    unsafe { out.cast::<[u8; KEPT_SIZE]>().write(rift.kept()) };
    1
}

/// Where the tear of spot `spot` (`RiftDay.spot`) is: JSON `{"key", "name", "zone", "x", "z"}`, or null for a spot
/// these lists don't have. Free with duo_string_free.
#[unsafe(no_mangle)]
pub extern "C" fn duo_rift_spot(spot: u8) -> *mut c_char {
    by_id(&Rules::built_in().spots, spot).map_or(std::ptr::null_mut(), |s| {
        to_c(
            serde_json::json!({"key": s.key, "name": s.name, "zone": s.zone, "x": s.x, "z": s.z}).to_string(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    /// The header's numbers (`DUO_RIFT_*`) are the layouts'.
    #[test]
    fn the_header_says_how_many_bytes() {
        let header = include_str!("../include/duo_engine.h");
        for (name, size) in [("PLAYER", PLAYER_SIZE), ("RECORD", RECORD_SIZE), ("DAY", KEPT_SIZE)] {
            assert!(header.contains(&format!("#define DUO_RIFT_{name} {size}\n")), "{name} {size}");
        }
    }

    #[test]
    fn a_player_with_a_badge_gets_a_rift_at_a_place_with_a_name() {
        let record = [0; RECORD_SIZE];
        let mut out = [9; KEPT_SIZE];
        let offer = |badges: u8, out: *mut u8| {
            let mut player = [0; PLAYER_SIZE];
            player[..3].copy_from_slice(&[badges, 24, 1]);
            // SAFETY: arrays of the sizes asked for, and `out` is one too or null.
            unsafe { duo_rift_offer(20_810, player.as_ptr(), record.as_ptr(), out) }
        };
        assert_eq!((offer(0, out.as_mut_ptr()), out), (0, [9; KEPT_SIZE]));
        assert_eq!(offer(1, std::ptr::null_mut()), 0);
        assert_eq!(offer(1, out.as_mut_ptr()), 1);
        assert_eq!(out[..4], 20_810_u32.to_le_bytes());
        let spot = duo_rift_spot(out[6]);
        assert!(!spot.is_null());
        // SAFETY: a string duo_rift_spot made, freed once, after its last use.
        let place: serde_json::Value = unsafe {
            let place = serde_json::from_str(CStr::from_ptr(spot).to_str().unwrap()).unwrap();
            crate::duo_string_free(spot);
            place
        };
        assert!(place["zone"].is_u64() && place["name"].is_string(), "{place}");
        assert!(duo_rift_spot(0).is_null() && duo_rift_spot(200).is_null());
    }
}
