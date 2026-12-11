//! The EV ceiling for the app (Pocket piece 7: `duo_ev_*`): the same badge-paced number and the
//! same rule the battles and the island use (engine/host/src/ev_ceiling.rs,
//! duo_pocket::growth), so the app's stat training games ask the engine instead of keeping
//! numbers of their own (docs/POCKET_DIMENSION.md "Built: the EV ceiling", "For the fork").
//!
//! ```c
//! int badges = duo_reader_badges(&mem, save_base);           // -1 = not readable
//! int cap_off = (ironsave.settings & 0x0002) != 0;           // IRON_SETTING_NO_LEVEL_CAP
//! uint16_t ceiling = duo_ev_ceiling(badges, cap_off);        // -1 / cap off: no ceiling but 252
//! uint16_t room = duo_ev_room(evs, DUO_EV_ATK, ceiling);      // how many more Attack may take
//! ```

use std::ffi::c_int;

use duo_engine_host::ev_ceiling;
use duo_pocket::growth;

/// The most EVs one stat may hold (252), and all six (510): the game's limits everywhere.
#[unsafe(no_mangle)]
pub extern "C" fn duo_ev_stat_max() -> u16 {
    growth::EV_STAT_MAX
}

#[unsafe(no_mangle)]
pub extern "C" fn duo_ev_total_max() -> u16 {
    growth::EV_TOTAL_MAX
}

/// The player's EV ceiling with `badges` badges (0–8; more count as 8). A negative number (the
/// badges couldn't be read: `duo_reader_badges`'s -1) = no ceiling but 252. `level_cap_off`
/// non-zero = the save's new-game settings turned the level cap off (the IRONSAVE mailbox's
/// `settings` & IRON_SETTING_NO_LEVEL_CAP, 0x0002): no EV ceiling either (Playwright,
/// 2026-12-10: one switch), 252.
#[unsafe(no_mangle)]
pub extern "C" fn duo_ev_ceiling(badges: c_int, level_cap_off: c_int) -> u16 {
    // Rust note: `u8::try_from` fails for a negative number (and past 255), giving `None` here
    // through `.ok()`; past 255 is clamped first so it still counts as 8.
    let badges = u8::try_from(badges.min(255)).ok();
    ev_ceiling::for_player(level_cap_off != 0, badges)
}

/// How many more EVs stat `stat` (0–5 in the game's order: HP, Attack, Defense, Speed, Sp. Atk,
/// Sp. Def) may take: up to `ceiling` (never past 252) while all six stay within 510. 0 for a
/// stat past 5 or a null `evs`. EVs already over the ceiling are kept (the answer is then 0).
///
/// # Safety
/// `evs` is null or points at 6 readable bytes (the record's EVs, game order).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ev_room(evs: *const u8, stat: c_int, ceiling: u16) -> u16 {
    let Ok(stat) = usize::try_from(stat) else { return 0 };
    if evs.is_null() || stat >= 6 {
        return 0;
    }
    // SAFETY: checked non-null above; the caller promises 6 readable bytes.
    let evs = unsafe { std::slice::from_raw_parts(evs, 6) };
    let total: u16 = evs.iter().map(|&e| u16::from(e)).sum();
    growth::ev_room(u16::from(evs[stat]), total, ceiling)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_gets_the_hosts_numbers() {
        assert_eq!(duo_ev_ceiling(0, 0), 32);
        assert_eq!(duo_ev_ceiling(1, 0), 60);
        assert_eq!(duo_ev_ceiling(8, 0), 252);
        assert_eq!(duo_ev_ceiling(9000, 0), 252);
        assert_eq!(duo_ev_ceiling(-1, 0), 252, "badges not readable: the game's limit only");
        assert_eq!(duo_ev_ceiling(0, 1), 252, "the level cap off: no EV ceiling");
        assert_eq!((duo_ev_stat_max(), duo_ev_total_max()), (252, 510));
    }

    #[test]
    fn room_per_stat() {
        let evs = [0u8, 20, 0, 252, 0, 0];
        // SAFETY: `evs` is 6 readable bytes.
        unsafe {
            assert_eq!(duo_ev_room(evs.as_ptr(), 1, 32), 12);
            assert_eq!(duo_ev_room(evs.as_ptr(), 3, 32), 0, "over the ceiling: kept, no more");
            assert_eq!(duo_ev_room(evs.as_ptr(), 0, 252), 238, "510 − 272 left in all, 252 a stat");
            assert_eq!(duo_ev_room(evs.as_ptr(), 6, 252), 0);
            assert_eq!(duo_ev_room(std::ptr::null(), 0, 252), 0);
        }
    }
}
