//! A dungeon run's effects for C (`duo_run_*`; the link's `duo_link_set_run` is in link.rs; docs/DUNGEON_REVAMP.md, the
//! lists and the draw: duo_engine::run_effects, the host's side: duo_engine_host::runs).
//!
//! A Roll crosses the border as record 4's numbers: four `u16`s, each `list << 12 | id` (0 = an
//! empty slot), and a run's Rolls one after the other (up to twelve numbers), so the app copies
//! them between the game's record and the engine as they are.

use std::ffi::{c_char, c_int};

use crate::to_c;
use duo_engine::run_effects::{self, MAX_CODES, MAX_ROLLS, MAX_SLOTS, Roll};

/// The `count` numbers at `codes` (null or 0: none; more than twelve: the first twelve).
///
/// # Safety
/// `codes` is null or points at `count` `u16`s, readable and unchanged while the slice is used.
unsafe fn codes_at<'a>(codes: *const u16, count: usize) -> &'a [u16] {
    if codes.is_null() || count == 0 {
        return &[];
    }
    // SAFETY: the caller promises `count` readable u16s at `codes`, not null (checked above).
    unsafe { std::slice::from_raw_parts(codes, count.min(MAX_CODES)) }
}

/// ... as one roll: the effects of all the Rolls they are of.
///
/// # Safety
/// `codes` is null or points at `count` readable `u16`s.
pub(crate) unsafe fn roll_at(codes: *const u16, count: usize) -> Roll {
    // SAFETY: the caller's promise; the slice is read here only.
    Roll::from_codes(unsafe { codes_at(codes, count) })
}

/// **The draw** for dungeon `dungeon` (src/dungeons.json's id) from `seed`, the run's, and `index`,
/// which of the run's Rolls it is (0 to 2): writes the Roll into `out[0..4]` (record 4's numbers;
/// unused slots 0) and returns how many effects it holds. -1 when the dungeon has no run effects (no
/// entry in src/dungeon_effects.json), there is no such Roll, or `out` is null. The same seed and
/// index give the same Roll.
///
/// # Safety
/// `out` is null or points at four writable `u16`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_run_draw(dungeon: u16, seed: u64, index: u32, out: *mut u16) -> c_int {
    let Some(rules) = run_effects::rules_for(dungeon) else { return -1 };
    let Some(index) = usize::try_from(index).ok().filter(|&i| i < MAX_ROLLS && !out.is_null()) else {
        return -1;
    };
    let roll = run_effects::draw(rules, seed, index);
    // SAFETY: the caller promises four writable u16s at `out`, not null (checked above).
    let out = unsafe { std::slice::from_raw_parts_mut(out, MAX_SLOTS) };
    out.copy_from_slice(&roll.codes());
    c_int::try_from(roll.slots.len()).unwrap_or(0)
}

/// The card's words for a roll (`count` of record 4's numbers at `codes`; empty and unknown ones
/// left out): a JSON array of `{"list": "buff" | "debuff" | "neutral", "id", "code", "key", "name",
/// "text", "built_by"}` in the roll's order. Free with duo_string_free.
///
/// # Safety
/// `codes` is null or points at `count` readable `u16`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_run_card(codes: *const u16, count: usize) -> *mut c_char {
    // SAFETY: the caller's promise.
    to_c(run_effects::card_json(&unsafe { roll_at(codes, count) }))
}

/// What the app's run card and badge show (docs/DUNGEON_REVAMP.md "Built: run-roll"): JSON
/// `{"dungeon": name, "fixed": the first Roll is the dungeon's own fixed effects (Dialga's,
/// Palkia's), "effects": [as duo_run_card, each with "roll": which Roll brought it, from 0], "words":
/// {the run's words, src/dungeons.json "lines"}, "materials": {id: name}}` for dungeon `dungeon` (its
/// id; 0 = none) and its Rolls (`count` of record 4's numbers at `codes`, four a Roll). `materials` names every material of the Pocket's catalog, for
/// a run loot line of kind Material ("Built: run-loot"; an item's name is the game's text). Free
/// with duo_string_free.
///
/// # Safety
/// `codes` is null or points at `count` readable `u16`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_run_view(dungeon: u16, codes: *const u16, count: usize) -> *mut c_char {
    // SAFETY: the caller's promise.
    let mut v = run_effects::view(dungeon, unsafe { codes_at(codes, count) });
    let names: serde_json::Map<String, serde_json::Value> = crate::pocket::catalog()
        .materials
        .iter()
        .map(|(id, name)| (id.to_string(), serde_json::Value::from(name.as_str())))
        .collect();
    v["materials"] = serde_json::Value::Object(names);
    to_c(v.to_string())
}

/// The notice that a new badge opened dungeons again (duo_engine::dungeons::open_again): `reopened`
/// is the game's IRONRUNS `reopened`, bit id - 1 for each. Null when it names none. Free with
/// duo_string_free.
#[unsafe(no_mangle)]
pub extern "C" fn duo_run_open_again(reopened: u32) -> *mut c_char {
    duo_engine::dungeons::open_again(reopened).map_or(std::ptr::null_mut(), to_c)
}

/// Every effect of every list, retired ones too (as [`duo_run_card`]). Free with duo_string_free.
#[unsafe(no_mangle)]
pub extern "C" fn duo_run_effects() -> *mut c_char {
    to_c(run_effects::all_json())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn draws_and_names_a_roll() {
        let mut out = [9u16; 4];
        // SAFETY: four writable u16s.
        let n = unsafe { duo_run_draw(2, 7, 0, out.as_mut_ptr()) };
        // the Rift Grotto: its fixed High Tide (neutral 6)
        assert_eq!((n, out), (1, [0x3006, 0, 0, 0]));
        // SAFETY: four writable u16s.
        assert_eq!(unsafe { duo_run_draw(99, 7, 0, out.as_mut_ptr()) }, -1);
        // SAFETY: out is null, which it checks.
        assert_eq!(unsafe { duo_run_draw(2, 7, 0, std::ptr::null_mut()) }, -1);
        // SAFETY: four writable u16s.
        assert_eq!(unsafe { duo_run_draw(2, 7, 3, out.as_mut_ptr()) }, -1, "a run has three Rolls");
        // SAFETY: four readable u16s.
        let card = unsafe { duo_run_card(out.as_ptr(), 4) };
        // SAFETY: a string duo_run_card made.
        let text = unsafe { CStr::from_ptr(card) }.to_str().unwrap().to_owned();
        // SAFETY: made by to_c, freed once.
        unsafe { crate::duo_string_free(card) };
        assert!(text.contains("\"name\":\"High Tide\""), "{text}");
        // SAFETY: four readable u16s.
        let view = unsafe { duo_run_view(2, out.as_ptr(), 4) };
        // SAFETY: a string duo_run_view made.
        let text = unsafe { CStr::from_ptr(view) }.to_str().unwrap().to_owned();
        // SAFETY: made by to_c, freed once.
        unsafe { crate::duo_string_free(view) };
        assert!(text.contains("\"dungeon\":\"Rift Grotto\"") && text.contains("\"fixed\":true"), "{text}");
        // the materials' names for the run loot's Material lines (catalog id 4: Planks)
        assert!(text.contains("\"4\":\"Planks\""), "{text}");
    }
}
