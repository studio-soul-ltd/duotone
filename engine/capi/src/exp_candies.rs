//! The EXP candies for the app (`duo_exp_candy*`; docs/ITEMS.md "The EXP candies"): the host's rule
//! (`duo_engine_host::exp_candies`) over party records as the game keeps them in RAM, with each
//! species' growth from the open tables. The app shows what a candy would do; the game does it.
//!
//! ```c
//! if (duo_exp_candy(item))                                        // 0: not an EXP candy
//!     duo_exp_candy_gains(item, records, count, level_cap, gains);
//!     // gains[slot].exp more, gains[slot].level then; or 0 and .why = DUO_EXP_CANDY_*
//! ```

use std::ffi::c_int;

use duo_engine_host::exp_candies::{self, Gain, NotAble};
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

use crate::{duo_data_level_exp, party_records};

/// `DuoExpGain` in duo_engine.h: what an EXP candy does for one Pokémon.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuoExpGain {
    /// The EXP it gets (0: none, see `why`).
    pub exp: u32,
    /// Its level now.
    pub level: u8,
    /// ... and with that EXP.
    pub level_then: u8,
    /// `DUO_EXP_CANDY_*`: 0 = able.
    pub why: u8,
}

/// The EXP an EXP candy gives; 0 for any other item.
#[unsafe(no_mangle)]
pub extern "C" fn duo_exp_candy(item: u16) -> u32 {
    exp_candies::exp_of(item).unwrap_or(0)
}

/// What `amount` does for the Pokémon of this record; an empty slot or stale memory is no Pokémon.
fn one(record: &[u8; PARTY_SIZE], amount: u32, cap: u8) -> DuoExpGain {
    let none = |level, why: NotAble| DuoExpGain { exp: 0, level, level_then: level, why: why as u8 };
    let Some(p) = PartyBytes::decode(record).ok().filter(|p| p.species() != 0) else {
        return none(0, NotAble::NoPokemon);
    };
    let mon = p.to_mon(true);
    let level = mon.level;
    let exp_at = |level| duo_data_level_exp(p.species(), level);
    match exp_candies::gain(amount, mon.experience, level, p.is_egg(), cap, exp_at) {
        Ok(Gain { exp, level: level_then }) => DuoExpGain { exp, level, level_then, why: 0 },
        Err(why) => none(level, why),
    }
}

/// What the EXP candy `item` does for each of the party's Pokémon under the player's level cap
/// (1-100; 100 = none). Fills all six places of `gains` (past `count`: DUO_EXP_CANDY_NO_POKEMON).
/// 0 = answered, -1 = not an EXP candy or bad arguments (nothing written).
///
/// # Safety
/// `records` points to `count * 220` readable bytes (it may be null when `count` is 0); `gains` is
/// null or points at 6 writable `DuoExpGain`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_exp_candy_gains(
    item: u16,
    records: *const u8,
    count: c_int,
    cap: u8,
    gains: *mut DuoExpGain,
) -> c_int {
    // SAFETY: the caller's promises, passed on.
    let records = unsafe { party_records(records, count) };
    let (Some(amount), Some(records), false, 1..=100) =
        (exp_candies::exp_of(item), records, gains.is_null(), cap)
    else {
        return -1;
    };
    let mut out = [DuoExpGain { exp: 0, level: 0, level_then: 0, why: NotAble::NoPokemon as u8 }; 6];
    for (gain, record) in out.iter_mut().zip(records) {
        *gain = one(record, amount, cap);
    }
    // SAFETY: checked non-null above; the caller promises 6 writable places.
    unsafe { std::ptr::copy_nonoverlapping(out.as_ptr(), gains, out.len()) };
    0
}
