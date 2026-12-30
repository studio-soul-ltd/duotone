//! The currency items for the app (`duo_currency_*`; docs/CURRENCY_ITEMS.md): the engine's rules
//! (`duo_engine::currency`) over party records as the game keeps them in RAM. The app shows ABLE /
//! NOT ABLE and hands the new bytes to the game; it keeps no rule of its own.
//!
//! ```c
//! int job = duo_currency_job(item);                               // 0: not a currency item
//! uint8_t able[6];
//! duo_currency_verdicts(job, records, count, affixes_off, able);  // DUO_CURRENCY_ABLE or why not
//! DuoCurrencyUse use;                                             // on the pick:
//! if (duo_currency_use(engine, job, record, affixes_off, trainer, uses, &use) == DUO_CURRENCY_ABLE)
//!     …                                                           // send it to the game
//! ```

use std::ffi::c_int;

use duo_engine::affixes::{Affixes, MakesWay, RECORD_BYTES, Step, Whose};
use duo_engine::currency::{self, Job, NotAble, Target};
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

use crate::{DuoEngine, party_records};

/// DUO_CURRENCY_ABLE; every other answer is a [`NotAble`]'s number.
const ABLE: u8 = 0;

/// What a use changes in the record ([`duo_currency_use`]).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DuoCurrencyUse {
    /// The nine affix bytes: the rarity byte 0x43, the prefixes 0x44–0x47, the suffixes 0x64–0x67.
    pub affixes: [u8; RECORD_BYTES],
    /// What a move of Mew's that came or went does to the four moves (DUO_TAUGHT_*), and where.
    pub step: u8,
    pub slot: u8,
    /// The move Mew taught it from now on, kept in the record (0: none).
    pub taught: u16,
    /// The move that comes (or waits), and the one that goes; 0: none.
    pub learned: u16,
    pub gone: u16,
}

impl DuoCurrencyUse {
    fn of(new: &Affixes, step: Step) -> Self {
        let (step, slot, learned, gone) = match step {
            Step::Keep => (0, 0, 0, 0),
            Step::Put { slot, learned, gone } => (1, slot, learned, gone.unwrap_or(0)),
            Step::Forget { slot, gone } => (2, slot, 0, gone),
            Step::Wait { learned } => (3, 0, learned, 0),
        };
        let taught = new.taught_move().unwrap_or(0);
        DuoCurrencyUse { affixes: new.to_bytes(), step, slot, taught, learned, gone }
    }
}

/// The answer as the app gets it (DUO_CURRENCY_*).
fn code(answer: Result<(), NotAble>) -> u8 {
    answer.map_or_else(|why| why as u8, |()| ABLE)
}

/// The Pokémon in a record; an empty slot or stale memory is no Pokémon.
fn pokemon(record: &[u8; PARTY_SIZE]) -> Result<PartyBytes, NotAble> {
    PartyBytes::decode(record).ok().filter(|p| p.species() != 0).ok_or(NotAble::NoPokemon)
}

fn job(number: c_int) -> Option<Job> {
    Job::from_number(u8::try_from(number).ok()?)
}

/// The job of an item (its number in the Bag), for the two functions below; 0 = it isn't a
/// currency item.
#[unsafe(no_mangle)]
pub extern "C" fn duo_currency_job(item: u16) -> c_int {
    currency::job_of(item).map_or(0, |j| c_int::from(j.number()))
}

/// The affix (its id in src/affixes.json) a Fragment puts on, for the screen to name it; 0 = every other
/// job ([`currency::puts`]).
#[unsafe(no_mangle)]
pub extern "C" fn duo_currency_puts(job_number: c_int) -> c_int {
    job(job_number).and_then(currency::puts).map_or(0, c_int::from)
}

/// May this job be used on each of the party's Pokémon? Fills all six places of `out`:
/// DUO_CURRENCY_ABLE or why not (places past `count`: DUO_CURRENCY_NO_POKEMON). `affixes_off`: the
/// new-game setting. 0 = answered, -1 = bad arguments (`out` untouched).
///
/// # Safety
/// `records` points to `count * 220` readable bytes (it may be null when `count` is 0); `out` is
/// null or points at 6 writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_currency_verdicts(
    job_number: c_int,
    records: *const u8,
    count: c_int,
    affixes_off: c_int,
    out: *mut u8,
) -> c_int {
    // SAFETY: the caller's promises, passed on.
    let records = unsafe { party_records(records, count) };
    let (Some(job), Some(records), false) = (job(job_number), records, out.is_null()) else { return -1 };
    let mut answers = [NotAble::NoPokemon as u8; 6];
    // Rust note: `zip` walks two lists together and stops at the shorter one.
    for (answer, record) in answers.iter_mut().zip(records) {
        *answer = code(pokemon(record).and_then(|p| {
            let (affixes, mon) = (p.affixes(), p.to_party_mon());
            // (no types: a verdict doesn't ask for them, engine/core/tests/currency.rs `a_verdict_asks_for_no_types`)
            let holder = mon.holder(&[]);
            let on = Target { affixes: &affixes, egg: p.is_egg(), affixes_off: affixes_off != 0, holder };
            currency::verdict(job, on)
        }));
    }
    // SAFETY: checked non-null above; the caller promises 6 writable bytes.
    unsafe { std::ptr::copy_nonoverlapping(answers.as_ptr(), out, answers.len()) };
    0
}

/// Does one of this Pokémon's affixes make way when the job is used on it ([`currency::makes_way`])? For
/// the screen to say **before** the use: 0 no (or bad arguments),
/// DUO_CURRENCY_WAY_FULL any of them (it has as many as its rarity may), DUO_CURRENCY_WAY_SIDE_FULL one of
/// its prefixes (that side is full, whether or not its rarity has room).
///
/// # Safety
/// `record` is null or points at 220 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_currency_makes_way(job_number: c_int, record: *const u8) -> c_int {
    // SAFETY: the caller promises 220 readable bytes (null is refused by the call).
    let records = unsafe { party_records(record, 1) };
    let (Some(job), Some([record])) = (job(job_number), records) else { return 0 };
    let Ok(affixes) = pokemon(record).map(|p| p.affixes()) else { return 0 };
    match currency::makes_way(job, &affixes) {
        None => 0,
        Some(MakesWay::Any) => 1,
        Some(MakesWay::OfKind(_)) => 2,
    }
}

/// Uses a job on one party record: `out` gets what changes in it ([`DuoCurrencyUse`]). The record
/// itself isn't changed: the game writes its own Pokémon. The luck is the save's ([`currency::luck`]):
/// `trainer` = its trainer ID | secret ID << 16, `uses` = how often it has used this job (record 6 of
/// our save block). The engine is needed for the Pokémon's types (the Veteran's), read as a wild
/// Pokémon's roll reads them.
///
/// DUO_CURRENCY_ABLE = done; another DUO_CURRENCY_* = not able; -1 = bad arguments (the engine not
/// loaded yet among them). `out` is written only when done.
///
/// # Safety
/// `engine` is null or came from [`crate::duo_engine_load`] and wasn't freed; `record` is null or
/// points at 220 readable bytes; `out` is null or points at a DuoCurrencyUse.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_currency_use(
    engine: *const DuoEngine,
    job_number: c_int,
    record: *const u8,
    affixes_off: c_int,
    trainer: u32,
    uses: u16,
    out: *mut DuoCurrencyUse,
) -> c_int {
    // SAFETY: null or a live engine, as the caller promises.
    let engine = unsafe { engine.as_ref() };
    // SAFETY: the caller promises 220 readable bytes (null is refused by the call).
    let records = unsafe { party_records(record, 1) };
    let (Some(engine), Some(job), Some([record]), false) = (engine, job(job_number), records, out.is_null())
    else {
        return -1;
    };
    let used = pokemon(record).and_then(|p| {
        let (before, mon) = (p.affixes(), p.to_party_mon());
        let form = engine.host_data.lookup.form_of(p.species(), p.form());
        let own_types = form.map_or_default(duo_engine_host::lookup::FormData::own_types);
        let holder = mon.holder(&own_types);
        let on = Target { affixes: &before, egg: p.is_egg(), affixes_off: affixes_off != 0, holder };
        let new = currency::apply(job, on, &mut currency::luck(trainer, job, uses))?;
        let step = Step::of(&mon.moves, before.taught_move(), new.taught_move(), &Whose::Players);
        Ok(DuoCurrencyUse::of(&new, step))
    });
    match used {
        Ok(change) => {
            // SAFETY: checked non-null above; the caller promises a DuoCurrencyUse there.
            unsafe { out.write(change) };
            c_int::from(ABLE)
        }
        Err(why) => c_int::from(why as u8),
    }
}
