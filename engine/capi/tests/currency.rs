//! The currency items' C API (`duo_currency_*`, docs/CURRENCY_ITEMS.md) over party records as the
//! app has them in RAM. Needs `make engine-setup`.

use std::ffi::CString;

use duo_engine::affixes::Affixes;
use duo_engine::currency::Job;
use duo_engine::party::{MoveSlot, PartyMon, Stats};
use duo_engine_c::*;
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

const ABLE: i32 = 0;
/// A save's trainer ID | secret ID << 16.
const TRAINER: u32 = 0x1234_5678;

fn number(job: Job) -> i32 {
    i32::from(job.number())
}

/// A Pokémon as a record in RAM (encrypted, its checksum valid).
fn record(species: u16, form: u8, affixes: Affixes) -> [u8; PARTY_SIZE] {
    let mon = PartyMon {
        species,
        form,
        level: 20,
        nickname: "Bacon".into(),
        moves: vec![MoveSlot { id: 33, pp: 35, pp_ups: 0 }],
        ivs: Stats::all(31),
        affixes,
        ..Default::default()
    };
    PartyBytes::from_party_mon(0x1234_5678, &mon, 50).encode()
}

/// An engine for one test, freed at its end.
///
/// Rust note: `Drop` runs when the value goes out of scope, also when a test stops at a failed
/// check.
struct Loaded(*mut DuoEngine);

impl Loaded {
    fn new() -> Self {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../third_party/battler/battle-data/data");
        let dir = CString::new(dir).unwrap();
        // SAFETY: a CString kept alive through the call.
        let engine = unsafe { duo_engine_load(dir.as_ptr()) };
        assert!(!engine.is_null(), "make engine-setup");
        Loaded(engine)
    }

    fn use_job(&self, job: Job, record: &[u8; PARTY_SIZE], off: i32, uses: u16) -> (i32, [u8; 9]) {
        let mut out = [0xEE; 9];
        // SAFETY: a live engine, a record of 220 bytes, 9 writable bytes.
        let code = unsafe {
            duo_currency_use(self.0, number(job), record.as_ptr(), off, TRAINER, uses, out.as_mut_ptr())
        };
        (code, out)
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        // SAFETY: it came from duo_engine_load and is freed only here.
        unsafe { duo_engine_free(self.0) };
    }
}

/// What the game does with the nine bytes: into the decrypted blocks, encrypted again.
fn written(record: &[u8; PARTY_SIZE], bytes: &[u8; 9]) -> [u8; PARTY_SIZE] {
    let mut p = PartyBytes::decode(record).unwrap();
    p.blocks[1][0x1B..0x20].copy_from_slice(&bytes[..5]);
    p.blocks[2][0x1C..0x20].copy_from_slice(&bytes[5..]);
    p.encode()
}

#[test]
fn a_record_used_and_written_back_is_still_a_pokemon() {
    let engine = Loaded::new();
    let before = record(498, 0, Affixes { rarity: 1, ids: vec![4], veteran_type: None });
    let was = PartyBytes::decode(&before).unwrap();
    let step = Job::StepGifted;
    for (job, rarities) in
        [(step, 2..=2), (Job::Chance, 2..=4), (Job::RerollAll, 1..=1), (Job::AddOne, 1..=1)]
    {
        for uses in 0..200 {
            let (code, bytes) = engine.use_job(job, &before, 0, uses);
            assert_eq!(code, ABLE);
            assert_eq!(engine.use_job(job, &before, 0, uses), (code, bytes), "the same use");
            // decode refuses a record whose checksum is wrong
            let now = PartyBytes::decode(&written(&before, &bytes)).unwrap();
            let a = now.affixes();
            assert!(rarities.contains(&a.rarity) && !a.ids.is_empty(), "{job:?}: {a:?}");
            assert_eq!(a.to_bytes(), bytes);
            // nothing else of the Pokémon changed
            let mut same = was.to_party_mon();
            same.affixes = a;
            assert_eq!(now.to_party_mon(), same);
            assert_eq!(now.stats, was.stats);
        }
    }
}

#[test]
fn the_veterans_type_is_the_forms_own() {
    let engine = Loaded::new();
    // Wash Rotom is Electric / Water, plain Rotom Electric / Ghost
    let mut seen = Vec::new();
    for (form, own) in [(0, ["Electric", "Ghost"]), (2, ["Electric", "Water"])] {
        let names = duo_engine::names::Names::builtin().unwrap();
        let before = record(479, form, Affixes { rarity: 4, ..Default::default() });
        for uses in 0..500 {
            let (code, bytes) = engine.use_job(Job::RerollAll, &before, 0, uses);
            assert_eq!(code, ABLE);
            let a = PartyBytes::decode(&written(&before, &bytes)).unwrap().affixes();
            if let Some(t) = a.veteran_type {
                let word = duo_engine::affixes::type_word(names.type_of(t).unwrap());
                assert!(own.contains(&word.as_str()), "form {form}: {word}");
                if !seen.contains(&word) {
                    seen.push(word);
                }
            }
        }
    }
    assert_eq!(seen.len(), 3, "{seen:?}");
}

#[test]
fn verdicts_for_a_whole_party() {
    let of = |rarity, ids: &[u8]| record(498, 0, Affixes { rarity, ids: ids.to_vec(), veteran_type: None });
    let mut egg = PartyBytes::decode(&of(1, &[4])).unwrap();
    egg.blocks[1][0x13] |= 0x40; // the IV word's bit 30
    let party = [of(0, &[]), of(1, &[4]), of(1, &[4, 5]), egg.encode(), [0; PARTY_SIZE]];
    let bytes = party.concat();
    let ask = |job, off| {
        let mut out = [0xEE; 6];
        // SAFETY: `bytes` holds `party.len()` records; 6 writable bytes.
        let answered = unsafe {
            duo_currency_verdicts(number(job), bytes.as_ptr(), party.len() as i32, off, out.as_mut_ptr())
        };
        assert_eq!(answered, 0);
        out
    };
    // (0 able, 1 no Pokémon, 2 Egg, 3 affixes off, 4 plain, 5 wrong rarity, 7 full, 8 at the fewest)
    assert_eq!(ask(Job::RerollOne, 0), [4, 0, 0, 2, 1, 1]);
    assert_eq!(ask(Job::AddOne, 0), [4, 0, 7, 2, 1, 1]);
    assert_eq!(ask(Job::RemoveOne, 0), [4, 8, 0, 2, 1, 1]);
    assert_eq!(ask(Job::StepTrained, 0), [0, 5, 5, 2, 1, 1]);
    assert_eq!(ask(Job::Chance, 1), [3, 3, 3, 3, 1, 1]);
}

#[test]
fn a_use_that_isnt_allowed_writes_nothing() {
    let engine = Loaded::new();
    let full = record(498, 0, Affixes { rarity: 1, ids: vec![4, 5], veteran_type: None });
    let untouched = [0xEE; 9];
    assert_eq!(engine.use_job(Job::AddOne, &full, 0, 1), (7, untouched), "full");
    assert_eq!(engine.use_job(Job::RerollOne, &full, 1, 1), (3, untouched), "affixes off");
    assert_eq!(engine.use_job(Job::RerollOne, &[0; PARTY_SIZE], 0, 1), (1, untouched), "an empty slot");
    let mut out = untouched;
    let (record, out_ptr) = (full.as_ptr(), out.as_mut_ptr());
    // SAFETY: each null or unknown number is refused before anything is read or written; the rest
    // are live.
    unsafe {
        assert_eq!(duo_currency_use(std::ptr::null(), 1, record, 0, TRAINER, 1, out_ptr), -1, "no engine");
        assert_eq!(duo_currency_use(engine.0, 1, std::ptr::null(), 0, TRAINER, 1, out_ptr), -1);
        assert_eq!(duo_currency_use(engine.0, 1, record, 0, TRAINER, 1, std::ptr::null_mut()), -1);
        for job in [0, 10, -1, 300] {
            assert_eq!(duo_currency_use(engine.0, job, record, 0, TRAINER, 1, out_ptr), -1, "job {job}");
            assert_eq!(duo_currency_verdicts(job, record, 1, 0, out_ptr), -1, "job {job}");
        }
        assert_eq!(duo_currency_verdicts(1, record, 7, 0, out_ptr), -1);
        assert_eq!(duo_currency_verdicts(1, std::ptr::null(), 1, 0, out_ptr), -1);
        assert_eq!(duo_currency_verdicts(1, record, 1, 0, std::ptr::null_mut()), -1);
    }
    assert_eq!(out, untouched);
    assert_eq!(duo_currency_job(1), 0, "a Master Ball has no job");
}

/// The header's numbers are the rules' own (the app compiles against the header).
#[test]
fn the_header_has_the_same_numbers() {
    use duo_engine::currency::NotAble;
    let header = include_str!("../include/duo_engine.h");
    let has = |name: &str, n: u8| {
        let line = format!("DUO_CURRENCY_{name} = {n}");
        let at = header.find(&line).unwrap_or_else(|| panic!("no {line}"));
        assert!(!header[at + line.len()..].starts_with(|c: char| c.is_ascii_digit()), "{line}");
    };
    for job in Job::ALL {
        has(&job.key().to_uppercase(), job.number());
    }
    has("ABLE", 0);
    for (name, why) in [
        ("NO_POKEMON", NotAble::NoPokemon),
        ("EGG", NotAble::Egg),
        ("AFFIXES_OFF", NotAble::AffixesOff),
        ("PLAIN", NotAble::Plain),
        ("WRONG_RARITY", NotAble::WrongRarity),
        ("NO_AFFIX", NotAble::NoAffix),
        ("FULL", NotAble::Full),
        ("AT_FEWEST", NotAble::AtFewest),
        ("BROKEN", NotAble::Broken),
    ] {
        has(name, why as u8);
    }
}
