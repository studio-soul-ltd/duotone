//! The currency items' C API (`duo_currency_*`, docs/CURRENCY_ITEMS.md) over party records as the
//! app has them in RAM. Needs `make engine-setup`.

use std::ffi::CString;

use duo_engine::affixes::Affixes;
use duo_engine::currency::Job;
use duo_engine::party::{MoveSlot, PartyMon, Stats};
use duo_engine_c::*;
use duo_reader::mon::{PARTY_SIZE, PartyBytes};

const ABLE: i32 = 0;
/// What nothing was written into.
const UNTOUCHED: DuoCurrencyUse =
    DuoCurrencyUse { affixes: [0xEE; 9], step: 0xEE, slot: 0xEE, taught: 0xEE, learned: 0xEE, gone: 0xEE };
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

    fn use_job(&self, job: Job, record: &[u8; PARTY_SIZE], off: i32, uses: u16) -> (i32, DuoCurrencyUse) {
        let mut out = UNTOUCHED;
        // SAFETY: a live engine, a record of 220 bytes, a DuoCurrencyUse.
        let code =
            unsafe { duo_currency_use(self.0, number(job), record.as_ptr(), off, TRAINER, uses, &mut out) };
        (code, out)
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        // SAFETY: it came from duo_engine_load and is freed only here.
        unsafe { duo_engine_free(self.0) };
    }
}

/// What the game does with it (src/code/include/mon_affixes.h): into the decrypted blocks, the moves
/// too, encrypted again.
fn written(record: &[u8; PARTY_SIZE], change: &DuoCurrencyUse) -> [u8; PARTY_SIZE] {
    let mut p = PartyBytes::decode(record).unwrap();
    p.blocks[1][0x1B..0x20].copy_from_slice(&change.affixes[..5]);
    p.blocks[2][0x1C..0x20].copy_from_slice(&change.affixes[5..]);
    let [low, high] = change.taught.to_le_bytes();
    p.blocks[3][0x1D] = low;
    p.blocks[1][0x1A] = p.blocks[1][0x1A] & !0x30 | high << 4;
    // the moves: a u16 each from 0, then PP from 8 and PP Ups from 12, a byte each
    let (b, slot) = (&mut p.blocks[1], usize::from(change.slot));
    match change.step {
        1 => {
            b[2 * slot..2 * slot + 2].copy_from_slice(&change.learned.to_le_bytes());
            b[8 + slot] = duo_engine::affixes::taught::move_of(change.learned).unwrap().pp;
            b[12 + slot] = 0;
        }
        2 => {
            for k in slot..4 {
                let next = if k < 3 { [b[2 * k + 2], b[2 * k + 3], b[9 + k], b[13 + k]] } else { [0; 4] };
                [b[2 * k], b[2 * k + 1], b[8 + k], b[12 + k]] = next;
            }
        }
        _ => {}
    }
    p.encode()
}

#[test]
fn a_record_used_and_written_back_is_still_a_pokemon() {
    let engine = Loaded::new();
    let before = record(
        498,
        0,
        Affixes { rarity: 1, ids: vec![4], grades: Vec::new(), veteran_type: None, ..Default::default() },
    );
    let was = PartyBytes::decode(&before).unwrap();
    let step = Job::StepGifted;
    let mut taught = 0;
    for (job, rarities) in
        [(step, 2..=2), (Job::Chance, 2..=4), (Job::RerollAll, 1..=1), (Job::AddOne, 1..=1)]
    {
        for uses in 0..200 {
            let (code, change) = engine.use_job(job, &before, 0, uses);
            assert_eq!(code, ABLE);
            assert_eq!(engine.use_job(job, &before, 0, uses), (code, change), "the same use");
            // decode refuses a record whose checksum is wrong
            let now = PartyBytes::decode(&written(&before, &change)).unwrap();
            let a = now.affixes();
            assert!(rarities.contains(&a.rarity) && !a.ids.is_empty(), "{job:?}: {a:?}");
            assert_eq!(a.to_bytes(), change.affixes);
            // nothing else of the Pokémon changed: one move more when Mew taught it one
            let mut same = was.to_party_mon();
            if let Some(id) = a.taught_move() {
                let pp = duo_engine::affixes::taught::move_of(id).unwrap().pp;
                same.moves.push(MoveSlot { id, pp, pp_ups: 0 });
                taught += 1;
            }
            same.affixes = a;
            assert_eq!(now.to_party_mon(), same);
            assert_eq!(now.stats, was.stats);
        }
    }
    assert!(taught > 10, "{taught} uses brought Taught by Mew");
}

/// The move Mew taught comes, waits, changes and goes through real records, by the app's own calls.
#[test]
fn a_taught_move_comes_and_goes_with_its_affix() {
    const MOONBLAST: u16 = 585;
    let engine = Loaded::new();
    let slot = |id, pp| MoveSlot { id, pp, pp_ups: 0 };
    let with = |affixes: Affixes, moves: &[MoveSlot]| {
        let mon = PartyMon { species: 498, level: 20, moves: moves.to_vec(), affixes, ..Default::default() };
        PartyBytes::from_party_mon(0x1234_5678, &mon, 50).encode()
    };
    let read = |r: &[u8; PARTY_SIZE]| PartyBytes::decode(r).unwrap().to_party_mon();
    let mew = |rarity| Affixes {
        rarity,
        ids: vec![50, 27],
        grades: vec![2, 1],
        taught: Some(MOONBLAST),
        ..Default::default()
    };
    // (some PP used)
    let three = [slot(33, 30), slot(MOONBLAST, 3), slot(52, 20)];
    let four = [slot(33, 30), slot(39, 30), slot(52, 20), slot(111, 40)];
    let mut seen = [0; 4];
    for uses in 0..300 {
        // one affix off: the move goes with it, and only then
        let before = with(mew(1), &three);
        let (code, change) = engine.use_job(Job::RemoveOne, &before, 0, uses);
        assert_eq!(code, ABLE);
        let now = read(&written(&before, &change));
        if now.affixes.taught_move() == Some(MOONBLAST) {
            assert_eq!((change.step, now.moves), (0, three.to_vec()));
        } else {
            assert_eq!((change.step, change.slot, change.gone), (2, 1, MOONBLAST));
            assert_eq!(now.moves, [three[0], three[2]], "the others keep their PP");
            assert_eq!(now.affixes.taught, None, "nothing is left of it");
        }
        // all rolled again: with four moves of its own a new one waits, and none of them is touched
        let before = with(Affixes { rarity: 3, ids: vec![4], ..Default::default() }, &four);
        let (code, change) = engine.use_job(Job::RerollAll, &before, 0, uses);
        assert_eq!(code, ABLE);
        assert_eq!(read(&written(&before, &change)).moves, four);
        assert_eq!(change.step, if change.taught == 0 { 0 } else { 3 });
        assert_eq!(change.learned, change.taught, "the app can say what waits");
        // from one move of Mew's to another: in its place
        let before = with(mew(4), &[three[0], three[1], three[2], four[3]]);
        let (_, change) = engine.use_job(Job::RerollAll, &before, 0, uses);
        seen[usize::from(change.step)] += 1;
        if change.step == 1 {
            assert_eq!((change.slot, change.gone, change.learned), (1, MOONBLAST, change.taught));
            assert_ne!(change.learned, MOONBLAST, "never the move it knew");
        }
    }
    assert!(seen[1] > 10 && seen[2] > 10 && seen[0] == 0 && seen[3] == 0, "{seen:?}");
    // its only move: no job that could take it
    let only = with(mew(1), &[slot(MOONBLAST, 15)]);
    for job in [Job::RerollOne, Job::RerollAll, Job::RemoveOne, Job::Chance] {
        assert_eq!(engine.use_job(job, &only, 0, 1), (10, UNTOUCHED), "{job:?}");
    }
    assert_eq!(engine.use_job(Job::StepGifted, &only, 0, 1).0, ABLE, "a step only adds");
}

/// The Startled Heart through real records: one grade up in the affix's byte, the save's luck, and
/// refused (nothing written) at the top.
#[test]
fn a_raised_grade_is_written_into_its_affixs_byte() {
    let engine = Loaded::new();
    let with = |grades: &[u8]| {
        let ids = vec![4, 14, 27];
        record(498, 0, Affixes { rarity: 2, ids, grades: grades.to_vec(), ..Default::default() })
    };
    let before = with(&[1, 1, 2]);
    let mut seen = [0; 2];
    for uses in 0..100 {
        let (code, change) = engine.use_job(Job::RaiseGrade, &before, 0, uses);
        assert_eq!(code, ABLE);
        assert_eq!(engine.use_job(Job::RaiseGrade, &before, 0, uses), (code, change), "the same use");
        assert_eq!((change.step, change.taught), (0, 0), "no move comes or goes");
        // Reshiram's grade 1 -> 2 or the Swift's 2 -> 3; Jirachi's one grade stays
        let grades = PartyBytes::decode(&written(&before, &change)).unwrap().affixes().grades;
        let which = [vec![2, 1, 2], vec![1, 1, 3]].iter().position(|g| *g == grades);
        seen[which.unwrap_or_else(|| panic!("{grades:?}"))] += 1;
    }
    assert!(seen.iter().all(|&n| n > 25), "{seen:?}");
    assert_eq!(engine.use_job(Job::RaiseGrade, &with(&[3, 1, 3]), 0, 0), (11, UNTOUCHED), "all at the top");
    // every item with the job, and it is one item
    let items: Vec<u16> = (0..1024).filter(|&i| duo_currency_job(i) == number(Job::RaiseGrade)).collect();
    assert_eq!(items, [722], "the Startled Heart (saves keep the number)");
}

/// The Fragments through real records: the affix in its byte (a rare one on a Trained reads back as it was
/// written, also through a trade's record), what makes way said before the use, and refused when it is there.
#[test]
fn a_fragments_affix_is_written_and_read_back() {
    let engine = Loaded::new();
    let of = |rarity, ids: &[u8]| {
        let grades = vec![1; ids.len()];
        record(498, 0, Affixes { rarity, ids: ids.to_vec(), grades, ..Default::default() })
    };
    // SAFETY: a record of 220 bytes.
    let way = |job, r: &[u8; PARTY_SIZE]| unsafe { duo_currency_makes_way(number(job), r.as_ptr()) };
    for (job, id, item) in [(Job::PutTime, 1, 688), (Job::PutSpace, 2, 689)] {
        let items: Vec<u16> = (0..1024).filter(|&i| duo_currency_job(i) == number(job)).collect();
        assert_eq!(items, [item], "the shards' numbers (saves keep them)");
        assert_eq!(duo_currency_puts(number(job)), i32::from(id), "the affix the screen names");
        // plain; Trained with room; Trained full; four prefixes: a Legendary with room, a full Champion
        let four = [4, 5, 6, 7, 27, 28];
        let party = [of(0, &[]), of(1, &[27]), of(1, &[4, 27]), of(4, &four), of(3, &four)];
        assert_eq!(party.each_ref().map(|r| way(job, r)), [0, 0, 1, 2, 2]);
        for (before, many) in party.iter().zip([1, 2, 2, 6, 6]) {
            for uses in 0..50 {
                let (code, change) = engine.use_job(job, before, 0, uses);
                assert_eq!(code, ABLE);
                assert_eq!(engine.use_job(job, before, 0, uses), (code, change), "loaded again: the same");
                let after = written(before, &change);
                let a = PartyBytes::decode(&after).unwrap().affixes();
                assert!(a.ids.contains(&id) && a.ids.len() == many && a.rarity > 0, "{a:?}");
                assert_eq!(a.to_bytes(), change.affixes);
                assert_eq!(engine.use_job(job, &after, 0, uses + 1), (12, UNTOUCHED), "it has it now");
            }
        }
        // no other job's affixes make way, and nothing is read past a bad argument
        assert_eq!((way(Job::RerollOne, &party[2]), way(job, &[0; PARTY_SIZE])), (0, 0));
    }
    assert_eq!([number(Job::RerollOne), 0, 99].map(duo_currency_puts), [0; 3], "no Fragment's");
    // SAFETY: null is allowed.
    assert_eq!(unsafe { duo_currency_makes_way(11, std::ptr::null()) }, 0);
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
            let (code, change) = engine.use_job(Job::RerollAll, &before, 0, uses);
            assert_eq!(code, ABLE);
            let a = PartyBytes::decode(&written(&before, &change)).unwrap().affixes();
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

/// The Prodigy in real records: the party screen's verdict and the use agree, by species and gender.
#[test]
fn a_prodigy_that_cant_evolve_is_never_raised() {
    let engine = Loaded::new();
    let prodigy = duo_engine::affixes::table().affixes.iter().find(|a| a.key == "prodigy").unwrap().id;
    let of = |species, ids: &[u8]| {
        let grades = vec![1; ids.len()];
        record(species, 0, Affixes { rarity: 1, ids: ids.to_vec(), grades, ..Default::default() })
    };
    // a Tepig, an Emboar, a male Combee, and an Emboar with the Swift beside it
    let party = [of(498, &[prodigy]), of(500, &[prodigy]), of(415, &[prodigy]), of(500, &[prodigy, 27])];
    let mut out = [0xEE; 6];
    let (bytes, job) = (party.concat(), number(Job::RaiseGrade));
    // SAFETY: `bytes` holds 4 records; 6 writable bytes.
    let answered = unsafe { duo_currency_verdicts(job, bytes.as_ptr(), 4, 0, out.as_mut_ptr()) };
    assert_eq!((answered, out), (0, [0, 11, 11, 0, 1, 1]));
    for uses in 0..50 {
        let used = |n: usize| engine.use_job(Job::RaiseGrade, &party[n], 0, uses);
        assert_eq!(used(0).0, ABLE);
        assert_eq!((used(1), used(2)), ((11, UNTOUCHED), (11, UNTOUCHED)));
        let after = PartyBytes::decode(&written(&party[3], &used(3).1)).unwrap().affixes();
        assert_eq!((after.grade(prodigy), after.grade(27)), (Some(1), Some(2)), "only the Swift rises");
    }
}

#[test]
fn verdicts_for_a_whole_party() {
    let of = |rarity, ids: &[u8]| {
        record(
            498,
            0,
            Affixes {
                rarity,
                ids: ids.to_vec(),
                grades: Vec::new(),
                veteran_type: None,
                ..Default::default()
            },
        )
    };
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
    // (0 able, 1 no Pokémon, 2 Egg, 3 affixes off, 4 plain, 5 wrong rarity, 7 full, 8 at the fewest;
    // the two affixes, at the grade they had before grades, can both rise)
    assert_eq!(ask(Job::RerollOne, 0), [4, 0, 0, 2, 1, 1]);
    assert_eq!(ask(Job::AddOne, 0), [4, 0, 7, 2, 1, 1]);
    assert_eq!(ask(Job::RemoveOne, 0), [4, 8, 0, 2, 1, 1]);
    assert_eq!(ask(Job::StepTrained, 0), [0, 5, 5, 2, 1, 1]);
    assert_eq!(ask(Job::Chance, 1), [3, 3, 3, 3, 1, 1]);
    assert_eq!(ask(Job::RaiseGrade, 0), [4, 0, 0, 2, 1, 1]);
}

#[test]
fn a_use_that_isnt_allowed_writes_nothing() {
    let engine = Loaded::new();
    let full = record(
        498,
        0,
        Affixes { rarity: 1, ids: vec![4, 5], grades: Vec::new(), veteran_type: None, ..Default::default() },
    );
    assert_eq!(engine.use_job(Job::AddOne, &full, 0, 1), (7, UNTOUCHED), "full");
    assert_eq!(engine.use_job(Job::RerollOne, &full, 1, 1), (3, UNTOUCHED), "affixes off");
    assert_eq!(engine.use_job(Job::RerollOne, &[0; PARTY_SIZE], 0, 1), (1, UNTOUCHED), "an empty slot");
    let (mut out, mut able) = (UNTOUCHED, [0xEE; 6]);
    let (record, out_ptr, able_ptr) = (full.as_ptr(), &raw mut out, able.as_mut_ptr());
    // SAFETY: each null or unknown number is refused before anything is read or written; the rest
    // are live.
    unsafe {
        assert_eq!(duo_currency_use(std::ptr::null(), 1, record, 0, TRAINER, 1, out_ptr), -1, "no engine");
        assert_eq!(duo_currency_use(engine.0, 1, std::ptr::null(), 0, TRAINER, 1, out_ptr), -1);
        assert_eq!(duo_currency_use(engine.0, 1, record, 0, TRAINER, 1, std::ptr::null_mut()), -1);
        for job in [0, 13, -1, 300] {
            assert_eq!(duo_currency_use(engine.0, job, record, 0, TRAINER, 1, out_ptr), -1, "job {job}");
            assert_eq!(duo_currency_verdicts(job, record, 1, 0, able_ptr), -1, "job {job}");
        }
        assert_eq!(duo_currency_verdicts(1, record, 7, 0, able_ptr), -1);
        assert_eq!(duo_currency_verdicts(1, std::ptr::null(), 1, 0, able_ptr), -1);
        assert_eq!(duo_currency_verdicts(1, record, 1, 0, std::ptr::null_mut()), -1);
    }
    assert_eq!((out, able), (UNTOUCHED, [0xEE; 6]));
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
        ("ONLY_MOVE", NotAble::OnlyMove),
        ("AT_TOP", NotAble::AtTop),
    ] {
        has(name, why as u8);
    }
}
