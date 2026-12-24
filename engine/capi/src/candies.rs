//! The candies for the app (`duo_candy_*`; docs/ITEMS.md "The candies"): the host's rule
//! (`duo_engine_host::candies`) over party records as the game keeps them in RAM. The app shows how
//! many EVs a Pokémon would get and has the game write them; it keeps no rule of its own.
//!
//! ```c
//! uint8_t stat, amount;
//! if (duo_candy(item, &stat, &amount))                            // 0: not a candy
//!     duo_candy_gains(item, records, count, duo_ev_ceiling(badges, cap_off), gains, why);
//!     // gains[slot] more EVs in `stat`, or 0 and why[slot] = DUO_CANDY_*
//! ```

use std::ffi::c_int;

use duo_engine_host::candies::{self, NotAble};
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

use crate::party_records;

/// The Pokémon's EVs, the game's order, and whether it is an Egg; an empty slot or stale memory is
/// no Pokémon.
fn pokemon(record: &[u8; PARTY_SIZE]) -> Result<([u16; 6], bool), NotAble> {
    let p = PartyBytes::decode(record).ok().filter(|p| p.species() != 0).ok_or(NotAble::NoPokemon)?;
    let e = p.evs();
    Ok(([e.hp, e.atk, e.def, e.spe, e.spa, e.spd], p.is_egg()))
}

/// What a candy gives: its stat (DUO_EV_*) and how many EVs. 1 = a candy, 0 = any other item (or a
/// null pointer; nothing written).
///
/// # Safety
/// `stat` and `amount` are each null or point at one writable byte.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_candy(item: u16, stat: *mut u8, amount: *mut u8) -> c_int {
    let (Some(candy), false) = (candies::candy_of(item), stat.is_null() || amount.is_null()) else {
        return 0;
    };
    // SAFETY: checked non-null above; the caller promises a writable byte each. (Both fit in a
    // byte: the rule refuses a stat past 5 and an amount past 252.)
    unsafe {
        *stat = candy.stat as u8;
        *amount = candy.amount as u8;
    }
    1
}

/// How many EVs the candy `item` gives each of the party's Pokémon under the player's `ceiling`
/// (`duo_ev_ceiling`). Fills all six places of both lists: `gains[i]` > 0 and `why[i]`
/// DUO_CANDY_ABLE, or 0 and why not (places past `count`: DUO_CANDY_NO_POKEMON). 0 = answered,
/// -1 = not a candy or bad arguments (nothing written).
///
/// # Safety
/// `records` points to `count * 220` readable bytes (it may be null when `count` is 0); `gains` and
/// `why` are each null or point at 6 writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_candy_gains(
    item: u16,
    records: *const u8,
    count: c_int,
    ceiling: u16,
    gains: *mut u8,
    why: *mut u8,
) -> c_int {
    // SAFETY: the caller's promises, passed on.
    let records = unsafe { party_records(records, count) };
    let (Some(candy), Some(records), false) =
        (candies::candy_of(item), records, gains.is_null() || why.is_null())
    else {
        return -1;
    };
    let (mut fits, mut reasons) = ([0u8; 6], [NotAble::NoPokemon as u8; 6]);
    // Rust note: `zip` walks the lists together and stops at the shortest one.
    for ((fit, reason), record) in fits.iter_mut().zip(&mut reasons).zip(records) {
        (*fit, *reason) =
            match pokemon(record).and_then(|(evs, egg)| candies::gain(candy, &evs, egg, ceiling)) {
                Ok(n) => (n as u8, 0),
                Err(not) => (0, not as u8),
            };
    }
    // SAFETY: both checked non-null above; the caller promises 6 writable bytes each.
    unsafe {
        std::ptr::copy_nonoverlapping(fits.as_ptr(), gains, fits.len());
        std::ptr::copy_nonoverlapping(reasons.as_ptr(), why, reasons.len());
    }
    0
}
