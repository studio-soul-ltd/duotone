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

use duo_engine_host::{ev_ceiling, ev_change};
use duo_pocket::growth;
use duo_reader::mon::PartyBytes;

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

/// One stat of a Pokémon and where the player may set its EVs (`DuoEvRow`;
/// docs/ITEMS.md "Changing EVs").
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoEvRow {
    pub now: u8,
    /// The most it ever had.
    pub reached: u8,
    /// The most it may be set to now; 0 is always the least.
    pub most: u8,
    /// One press less and one press more (`now` itself at the end).
    pub less: u8,
    pub more: u8,
    /// What holds `most`: DUO_EV_STOP_*.
    pub stop: u8,
}

/// The six stats (game order) of the Pokémon in a record (220 or 136 bytes, as in RAM) under the
/// player's `ceiling` ([`duo_ev_ceiling`]). 1 = `out` is filled; 0 = no Pokémon, an Egg or bad
/// arguments (nothing written).
///
/// # Safety
/// `record` is null or points at `len` readable bytes; `out` is null or points at 6 writable
/// `DuoEvRow`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ev_rows(
    record: *const u8,
    len: usize,
    ceiling: u16,
    out: *mut DuoEvRow,
) -> c_int {
    if record.is_null() || out.is_null() {
        return 0;
    }
    // SAFETY: checked non-null above; the caller promises `len` readable bytes.
    let record = unsafe { std::slice::from_raw_parts(record, len) };
    let Ok((p, _)) = PartyBytes::decode_record(record) else { return 0 };
    if p.species() == 0 || p.is_egg() {
        return 0;
    }
    let e = p.evs();
    let rows =
        ev_change::rows([e.hp, e.atk, e.def, e.spe, e.spa, e.spd], p.evs_reached().map(u16::from), ceiling);
    // (every number is one stat's EVs: a record holds them in a byte)
    let rows = rows.map(|r| DuoEvRow {
        now: r.now as u8,
        reached: r.reached as u8,
        most: r.most as u8,
        less: r.less as u8,
        more: r.more as u8,
        stop: r.stop as u8,
    });
    // SAFETY: checked non-null above; the caller promises room for 6 rows.
    unsafe { std::ptr::copy_nonoverlapping(rows.as_ptr(), out, rows.len()) };
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_engine::party::{PartyMon, Stats};
    use duo_reader::ev_memory;

    #[test]
    fn a_records_rows() {
        let evs = Stats { hp: 40, atk: 0, ..Stats::default() };
        let mon = PartyMon { species: 495, evs, ..PartyMon::default() };
        let mut p = PartyBytes::from_party_mon(7, &mon, 30);
        p.blocks[0][0x16..0x1B].copy_from_slice(&ev_memory::pack([0, 252, 0, 0, 0, 0]));
        let record = p.encode();
        let mut rows = [DuoEvRow::default(); 6];
        // SAFETY: the record is `record.len()` readable bytes, `rows` six writable rows.
        let ask = |record: &[u8], rows: &mut [DuoEvRow; 6]| unsafe {
            duo_ev_rows(record.as_ptr(), record.len(), 60, rows.as_mut_ptr())
        };
        assert_eq!(ask(&record, &mut rows), 1);
        assert_eq!(rows[0], DuoEvRow { now: 40, reached: 40, most: 40, less: 36, more: 40, stop: 0 });
        assert_eq!(rows[1], DuoEvRow { now: 0, reached: 252, most: 60, less: 0, more: 4, stop: 1 });
        assert_eq!(ask(&record[..100], &mut rows), 0, "not a record");
        p.blocks[1][0x13] |= 0x40;
        assert_eq!(ask(&p.encode(), &mut rows), 0, "an Egg");
        // SAFETY: null pointers are allowed.
        assert_eq!(unsafe { duo_ev_rows(std::ptr::null(), 220, 60, rows.as_mut_ptr()) }, 0);
    }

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
