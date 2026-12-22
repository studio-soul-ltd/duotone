//! Our save block's records in a `.sav`, for C: `duo_save_record` (docs/SAVE_BLOCK.md "Which
//! copy"). The reading is pocket-keep's `SaveBlock` (engine/pocket-keep/src/save.rs), so the app
//! has one reader of the block: the store's keeper uses it, and melonDS's save screen asks it for
//! record 2, the new-game settings (`NewGameSetup::SaveRecordSettings`).
//!
//! ```c
//! uint8_t bits[8]; uint16_t version;
//! int32_t n = duo_save_record(sav, len, 2, bits, sizeof bits, &version);   // -1: none
//! ```

use std::ffi::c_int;

use duo_pocket_keep::SaveBlock;

/// Record `id` of our save block in a save's bytes, from the copy the game would load (that
/// game's main save: the newer of the copies that hold a game). Its data's length is returned
/// and its first `min(length, cap)` bytes copied to `out`; `version` (may be NULL) gets its
/// version. -1: the save holds no game, has no usable copy of our block, or no record `id`.
/// The seal isn't checked (only the game has the key).
///
/// # Safety
/// `sav` is null or `len` readable bytes; `out` is null or `cap` writable bytes; `version` is
/// null or a writable u16.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_save_record(
    sav: *const u8,
    len: usize,
    id: u16,
    out: *mut u8,
    cap: usize,
    version: *mut u16,
) -> c_int {
    if sav.is_null() {
        return -1;
    }
    // SAFETY: not null, and the caller promises `len` readable bytes.
    let bytes = unsafe { std::slice::from_raw_parts(sav, len) };
    let Some(record) = SaveBlock::of(bytes).and_then(|s| s.record(id)) else { return -1 };
    let n = record.data.len().min(cap);
    if !out.is_null() && n > 0 {
        // SAFETY: `out` has `cap` writable bytes (the caller's promise) and n ≤ cap; the record
        // is in the caller's save bytes, which never overlap `out` for a well-behaved caller.
        unsafe { std::ptr::copy_nonoverlapping(record.data.as_ptr(), out, n) };
    }
    if !version.is_null() {
        // SAFETY: not null; the caller promises a writable u16.
        unsafe { version.write(record.version) };
    }
    c_int::try_from(record.data.len()).unwrap_or(c_int::MAX)
}
