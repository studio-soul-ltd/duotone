//! Affix grades in the Pokémon's record and in the roll (docs/SAVE_BLOCK.md "Affixes in the
//! Pokémon's own data", docs/BATTLE_ENGINE.md "Affix grades"): **no save is damaged and no caught
//! Pokémon changes.** Every id with every grade, and every taught move, goes through the record's bytes
//! unchanged and touches no other bit; a Pokémon from before grades reads as it fought; any byte at all
//! reads without stopping; an older build's records still read; grades are rolled by the rarity's odds.
//! No battle here: tests/affix_grades.rs fights them.

use duo_engine::affixes::bytes::{BITS_TAUGHT, BYTE_TAUGHT, BYTE_TAUGHT_HIGH, pack, slots, unpack};
use duo_engine::affixes::{
    self, Affixes, BYTE_RARITY, BYTES_IDS, BattlerId, Dice, EvStat, FULL_EVS, Holder, Kind, MAX_GRADE,
    MAX_ID, Table,
};
use duo_engine::names::Names;
use duo_engine::party::Stats;

/// A Fire and Fighting Pokémon as a roll sees it (nothing else known of it).
const PLAIN_FIRE: Holder = Holder {
    species: 0,
    form: 0,
    gender: 0,
    pid: 0,
    nature: 0,
    moves: [0; 4],
    own_set: false,
    own_types: &[9, 1],
};

/// Three blocks (B, C, D) full of bytes that are nobody's (a record's other fields), from a seed.
fn noise(seed: u64) -> ([u8; 32], [u8; 32], [u8; 32]) {
    let mut dice = Dice::new(seed);
    let mut block = || std::array::from_fn(|_| dice.below(256) as u8);
    (block(), block(), block())
}

/// The nine affix bytes' places in a block: (in block B, in block C).
fn is_affix_byte(at: usize) -> (bool, bool) {
    let ids = (BYTES_IDS..BYTES_IDS + 4).contains(&at);
    (at == BYTE_RARITY || ids, ids)
}

#[test]
fn every_id_with_every_grade_goes_through_the_record_unchanged() {
    let t = affixes::table();
    let mut seed = 0;
    for def in &t.affixes {
        for grade in 0..=MAX_GRADE {
            for slot in 0..4usize {
                // the affix in this slot of its side, after `slot` others of its kind, each with
                // another grade
                let mut graded: Vec<(u8, u8)> = t
                    .affixes
                    .iter()
                    .filter(|d| d.kind == def.kind && d.id != def.id)
                    .take(slot)
                    .enumerate()
                    .map(|(n, d)| (d.id, (grade + n as u8 + 1) % 4))
                    .collect();
                graded.push((def.id, grade));
                let veteran_type =
                    graded.iter().any(|&(id, _)| t.get(id).unwrap().wants_own_type()).then_some(9);
                // (with each of the 1023 numbers a move can have, one after the other, and none)
                let taught = Some((seed % 1024) as u16).filter(|&id| id != 0);
                let set = Affixes { taught, ..Affixes::in_order(3, graded, veteran_type) };

                seed += 1;
                let (before_b, before_c, before_d) = noise(seed);
                let (mut b, mut c, mut d) = (before_b, before_c, before_d);
                set.write_blocks(&mut b, &mut c, &mut d);
                // no other byte of the record changed
                for at in 0..32 {
                    let (in_b, in_c) = is_affix_byte(at);
                    let mine = if at == BYTE_TAUGHT_HIGH { BITS_TAUGHT } else { 0 };
                    assert!(in_b || (b[at] ^ before_b[at]) & !mine == 0, "block B +{at:#x} changed");
                    assert!(at == BYTE_TAUGHT || d[at] == before_d[at], "block D +{at:#x} changed");
                    assert!(in_c || c[at] == before_c[at], "block C +{at:#x} changed");
                }
                // the id never passes 63, the grade is beside it
                let n = set.ids.iter().position(|&id| id == def.id).unwrap();
                let side = if def.kind == Kind::Prefix { &b } else { &c };
                let place = set.ids[..n].iter().filter(|&&id| t.get(id).unwrap().kind == def.kind).count();
                let byte = side[BYTES_IDS + place];
                assert_eq!((byte & MAX_ID, byte >> 6), (def.id, grade), "{} at grade {grade}", def.key);
                // read back: the same set, each grade as written (0 stays 0)
                let read = Affixes::from_blocks(&b, &c, &d);
                assert_eq!(read, set);
                assert_eq!(read.grade_written(n), grade);
                // and written again: the same bytes (reading a Pokémon and saving it changes
                // nothing)
                let (mut again_b, mut again_c, mut again_d) = (before_b, before_c, before_d);
                read.write_blocks(&mut again_b, &mut again_c, &mut again_d);
                assert_eq!((again_b, again_c, again_d), (b, c, d));
                let nine = read.to_bytes();
                assert_eq!(
                    (nine[0], &nine[1..5], &nine[5..]),
                    (b[BYTE_RARITY], &b[BYTES_IDS..], &c[BYTES_IDS..])
                );
            }
        }
    }
}

#[test]
fn a_byte_is_an_id_up_to_63_and_a_grade() {
    for byte in 0..=u8::MAX {
        let (id, grade) = unpack(byte);
        assert!(id <= MAX_ID && grade <= MAX_GRADE);
        assert_eq!(pack(id, grade), byte, "every byte is one id and one grade");
    }
    for id in 0..=MAX_ID {
        // without a grade the byte is the id itself: what a build before grades wrote and reads
        assert_eq!(pack(id, 0), id);
        for grade in 1..=MAX_GRADE {
            // with one it is above every id: a build before grades doesn't know it and leaves the
            // affix out (it never takes it for another affix)
            assert!(pack(id, grade) > MAX_ID);
        }
    }
    // an id above 63 can't be in the list at all
    let text =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/affixes.json")).unwrap();
    assert!(Table::parse(&text).is_ok());
    let too_high = text.replacen("\"id\": 36,", "\"id\": 64,", 1);
    assert_ne!(too_high, text);
    assert!(Table::parse(&too_high).is_err(), "id 64 has no room beside a grade");
}

#[test]
fn a_pokemon_from_before_grades_has_the_grade_it_fought_at() {
    let names = Names::builtin().unwrap();
    let t = affixes::table();
    for def in &t.affixes {
        // as 0.2.x wrote it: the id alone
        let (mut b, mut c) = ([0u8; 32], [0u8; 32]);
        let side = if def.kind == Kind::Prefix { &mut b } else { &mut c };
        side[BYTES_IDS] = def.id;
        b[BYTE_RARITY] = 2 | if def.wants_own_type() { (9 + 1) << 3 } else { 0 };
        let read = Affixes::from_blocks(&b, &c, &[0; 32]);
        assert_eq!((read.ids.as_slice(), read.grade_written(0)), (&[def.id][..], 0));
        assert_eq!(read.grade(def.id), Some(def.was), "{}", def.key);
        // battler is told the name 0.2.x told it (tests/affixes_before.rs: that name's rule and
        // battles are the old ones), whoever trains it, as long as no EVs count
        let old_name =
            if def.wants_own_type() { format!("affix{}:fire", def.key) } else { format!("affix{}", def.key) };
        assert_eq!(read.to_battler(&names, None), std::slice::from_ref(&old_name), "{}", def.key);
        assert_eq!(read.to_battler(&names, Some(&Stats::default())), std::slice::from_ref(&old_name));
        // and the `was` grade written out is the same affix (what a currency item writes for one
        // that stays)
        side_of(&mut b, &mut c, def.kind)[BYTES_IDS] = pack(def.id, def.was);
        let written = Affixes::from_blocks(&b, &c, &[0; 32]);
        assert_eq!(written.grade(def.id), Some(def.was));
        assert_eq!(written.to_battler(&names, None), [old_name]);
        // its numbers at that grade without EVs are the file's own `was` numbers
        let strength = def.strength(def.was, None);
        assert_eq!((strength.grade, strength.evs), (def.was, 0));
    }
}

fn side_of<'a>(b: &'a mut [u8; 32], c: &'a mut [u8; 32], kind: Kind) -> &'a mut [u8; 32] {
    if kind == Kind::Prefix { b } else { c }
}

#[test]
fn a_grade_an_affix_has_not_got_reads_as_its_highest() {
    for key in ["jirachi", "unshaken"] {
        let def = affixes::table().by_key(key).unwrap();
        for stored in 0..=MAX_GRADE {
            assert_eq!(def.grade_read(stored), 1, "{key} has one grade");
        }
    }
    let swift = affixes::table().by_key("swift").unwrap();
    assert_eq!([0, 1, 2, 3].map(|g| swift.grade_read(g)), [swift.was, 1, 2, 3]);
}

#[test]
fn any_byte_reads_and_nothing_is_written_back() {
    let t = affixes::table();
    // every value in every one of the nine bytes, the others noise
    for at in 0..9usize {
        for value in 0..=u8::MAX {
            let (mut b, mut c, d) = noise(u64::from(value) << 8 | at as u64);
            match at {
                0 => b[BYTE_RARITY] = value,
                1..=4 => b[BYTES_IDS + at - 1] = value,
                _ => c[BYTES_IDS + at - 5] = value,
            }
            let (kept_b, kept_c) = (b, c);
            // Rust note: `from_blocks` takes `&`: it can't write to the record, the compiler says so.
            let read = Affixes::from_blocks(&b, &c, &d);
            assert_eq!((b, c), (kept_b, kept_c));
            // only affixes the list knows come out, each at a grade it has
            assert!(read.ids.len() <= 8 && read.rarity <= 7);
            for (n, &id) in read.ids.iter().enumerate() {
                let def = t.get(id).unwrap_or_else(|| panic!("unknown id {id} came out"));
                let grade = read.grade(id).unwrap();
                assert!((1..=def.grades).contains(&grade));
                assert!(read.grade_written(n) <= MAX_GRADE);
            }
            // and whatever came out can go to battler and to the screens without stopping
            let names = Names::builtin().unwrap();
            let ids = read.to_battler(&names, Some(&Stats::all(255)));
            assert_eq!(ids.len(), read.ids.len());
            for id in &ids {
                let name = id.split(':').next().unwrap();
                assert!(affixes::condition(name).unwrap().is_some(), "{id} is no condition");
            }
            assert_eq!(read.strengths(&Holder::default(), None).len(), read.ids.len());
        }
    }
    // an id this build doesn't know (a newer build's, a damaged record) is passed over, the ones
    // beside it stay
    let unknown = (1..=MAX_ID).find(|&id| t.get(id).is_none()).unwrap();
    let known: Vec<u8> = t.affixes.iter().filter(|d| d.kind == Kind::Prefix).map(|d| d.id).take(2).collect();
    let bytes = [pack(known[0], 2), pack(unknown, 3), unknown, pack(known[1], 0)];
    assert_eq!(slots(&bytes).collect::<Vec<_>>(), [(known[0], 2), (known[1], 0)]);
}

#[test]
fn an_older_builds_record_reads_and_one_without_grades_is_written_as_before() {
    // what 0.2.x sends for a partner's Pokémon: no `grades`
    let old = r#"{"rarity":2,"ids":[27,29],"veteran_type":null}"#;
    let read: Affixes = serde_json::from_str(old).unwrap();
    // (in memory every id has its entry, "none written": only the JSON is without the list)
    assert_eq!(read.grades, [0, 0]);
    let odd: Affixes = serde_json::from_str(r#"{"rarity":2,"ids":[27,29],"grades":[3,1,2,2]}"#).unwrap();
    assert_eq!((odd.grades.as_slice(), odd.veteran_type), (&[3, 1][..], None), "a longer list is cut");
    assert_eq!((read.ids.as_slice(), read.grade_written(0), read.grade_written(1)), (&[27, 29][..], 0, 0));
    let t = affixes::table();
    assert_eq!(read.grade(27), Some(t.get(27).unwrap().was));
    // and a set without grades is written exactly so: an older build reads it as it always did
    assert_eq!(serde_json::to_string(&read).unwrap(), old);
    assert_eq!(
        serde_json::to_string(&Affixes::default()).unwrap(),
        r#"{"rarity":0,"ids":[],"veteran_type":null}"#
    );
    // with grades they travel along
    let graded = Affixes {
        rarity: 2,
        ids: vec![27, 29],
        grades: vec![3, 1],
        veteran_type: None,
        ..Default::default()
    };
    let text = serde_json::to_string(&graded).unwrap();
    assert_eq!(text, r#"{"rarity":2,"ids":[27,29],"grades":[3,1],"veteran_type":null}"#);
    assert_eq!(serde_json::from_str::<Affixes>(&text).unwrap(), graded);
    // a short list of grades and one filled with "none" are the same set
    let short = Affixes { grades: vec![3], ..graded.clone() };
    assert_eq!(short, Affixes { grades: vec![3, 0], ..graded.clone() });
    assert_ne!(short, graded);
}

#[test]
fn the_name_for_battler_says_the_grade_and_the_evs_and_reads_back() {
    let t = affixes::table();
    for def in &t.affixes {
        for grade in 1..=def.grades {
            for evs in [0, 1, 126, FULL_EVS] {
                let evs = if def.evs.is_empty() { 0 } else { evs };
                let name = BattlerId::of(def, grade, evs).to_string();
                let read = BattlerId::parse(&name).unwrap_or_else(|| panic!("{name} doesn't read"));
                assert_eq!(read.key, def.key);
                assert_eq!((read.grade.unwrap_or(def.was), read.evs), (grade, evs), "{name}");
                // only the grade it always had, without EVs, has the old name
                assert_eq!(name == format!("affix{}", def.key), grade == def.was && evs == 0, "{name}");
            }
        }
    }
    assert_eq!(BattlerId::of(t.by_key("swift").unwrap(), 3, 126).to_string(), "affixswiftg3e126");
    for not_one in
        ["swift", "affix", "burn", "affixswiftg", "affixswifte5", "affixswiftg2e", "affixswiftg2e999"]
    {
        let read = BattlerId::parse(not_one);
        assert!(read.is_none_or(|id| t.by_key(id.key).is_none()), "{not_one} read as an affix");
    }
}

#[test]
fn evs_count_for_the_affixs_own_stat_the_higher_of_two_and_up_to_252() {
    let names = Names::builtin().unwrap();
    let t = affixes::table();
    let id_of = |key: &str| t.by_key(key).unwrap().id;
    let one = |key: &str, grade: u8, evs: Option<&Stats>| {
        let set = Affixes {
            rarity: 1,
            ids: vec![id_of(key)],
            grades: vec![grade],
            veteran_type: None,
            ..Default::default()
        };
        set.to_battler(&names, evs).remove(0)
    };
    let evs = Stats { hp: 4, atk: 100, def: 0, spa: 60, spd: 255, spe: 126 };
    // the Swift counts Speed
    assert_eq!(one("swift", 3, Some(&evs)), "affixswiftg3e126");
    // the Brawler counts Attack, Blessed by Palkia nothing
    assert_eq!(one("brawler", 1, Some(&evs)), "affixbrawlerg1e100");
    assert_eq!(one("palkia", 2, Some(&evs)), "affixpalkiag2");
    // the Stout counts the higher of Defense and Sp. Def, and never more than 252
    assert_eq!(one("stout", 2, Some(&evs)), "affixstoutg2e252");
    // nobody's EVs (a trainer's, a wild Pokémon's): the grade alone
    assert_eq!(one("swift", 3, None), "affixswiftg3");
    assert_eq!(one("stout", 3, None), "affixstoutg3");
    // (the grade it always had, without EVs, keeps the old name)
    assert_eq!(one("stout", 2, None), "affixstout");
    // of its two stats the screens name the one that counts, and both while they have as many
    // (more than 252 counts as 252)
    let stout = |def_evs: u16, spd_evs: u16| {
        let evs = Stats { def: def_evs, spd: spd_evs, spe: 200, ..Default::default() };
        t.affixes.iter().find(|def| def.key == "stout").unwrap().strength(2, Some(&evs)).ev_stats
    };
    assert_eq!(stout(100, 20), [EvStat::Def]);
    assert_eq!(stout(20, 100), [EvStat::Spd]);
    assert_eq!(stout(0, 0), [EvStat::Def, EvStat::Spd]);
    assert_eq!(stout(252, 255), [EvStat::Def, EvStat::Spd]);
    // every affix's EV stats are ones the screens can name, and the numbers say what moves
    for def in &t.affixes {
        let strength = def.strength(def.grades, Some(&Stats::all(u16::from(FULL_EVS))));
        assert_eq!(strength.ev_stats.len(), def.evs.len());
        if def.evs.is_empty() {
            assert!(strength.numbers.iter().all(|part| part.grade == part.now), "{}", def.key);
        } else {
            assert!(
                strength.numbers.iter().any(|part| part.grade != part.now),
                "{}: EVs move nothing",
                def.key
            );
            assert!(
                strength.numbers.iter().all(|part| part.now == part.most),
                "{}: full EVs are the most",
                def.key
            );
        }
    }
}

/// How many of `rolls` wild sets' affixes (those with three grades) came at each grade.
fn grades_rolled(tier: u8, rolls: u64) -> [u64; 3] {
    let t = affixes::table();
    let mut seen = [0u64; 3];
    for seed in 0..rolls {
        let set = affixes::roll_set(tier, &PLAIN_FIRE, &mut Dice::new(seed));
        assert_eq!(
            set,
            affixes::roll_set(tier, &PLAIN_FIRE, &mut Dice::new(seed)),
            "the same seed, the same set"
        );
        assert_eq!(set.grades.len(), set.ids.len());
        for (n, &id) in set.ids.iter().enumerate() {
            let (def, grade) = (t.get(id).unwrap(), set.grade_written(n));
            assert!((1..=def.grades).contains(&grade), "{} rolled grade {grade}", def.key);
            if def.grades == 3 {
                seen[usize::from(grade) - 1] += 1;
            }
        }
    }
    seen
}

#[test]
fn grades_are_rolled_by_the_raritys_odds() {
    // docs/handover/2026-12-23-affix-update-plan.md section 4, approved 2026-12-26
    let approved =
        [(1, [75.0, 22.0, 3.0]), (2, [55.0, 35.0, 10.0]), (3, [35.0, 45.0, 20.0]), (4, [15.0, 45.0, 40.0])];
    for (tier, odds) in approved {
        assert_eq!(affixes::table().rarity(tier).unwrap().grades, odds, "the file's odds for rarity {tier}");
        let seen = grades_rolled(tier, 20_000);
        let all: u64 = seen.iter().sum();
        assert!(all >= 20_000);
        for (grade, (&got, want)) in seen.iter().zip(odds).enumerate() {
            let percent = got as f64 * 100.0 / all as f64;
            // (20,000 rolls or more: one percent is far outside chance)
            assert!(
                (percent - want).abs() < 1.0,
                "rarity {tier}, grade {}: {percent:.2} %, want {want} %",
                grade + 1
            );
        }
    }
    // plain: nothing to roll
    assert!(affixes::roll_set(0, &PLAIN_FIRE, &mut Dice::new(1)).is_plain());
}

/// A hand-made set (a trainer's in src/vgc/teams.json, a Star's in src/rifts.json) may name a
/// grade: `swift@3`. Without one it is the set it always was.
#[test]
fn a_hand_made_set_may_name_a_grade() {
    let names = Names::builtin().unwrap();
    let keys = |list: &[&str]| list.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
    let set = affixes::from_keys("gifted", &keys(&["swift@3", "veteran:Fire@1", "dialga"]), &names).unwrap();
    let t = affixes::table();
    let id_of = |key: &str| t.by_key(key).unwrap().id;
    assert_eq!(set.grade(id_of("swift")), Some(3));
    assert_eq!(set.grade(id_of("veteran")), Some(1));
    assert_eq!(set.grade(id_of("dialga")), Some(t.by_key("dialga").unwrap().was), "none named: as it was");
    assert_eq!(set.veteran_type, Some(9));
    let mut for_battler = set.to_battler(&names, None);
    for_battler.sort();
    assert_eq!(for_battler, ["affixdialga", "affixswiftg3", "affixveterang1:fire"]);
    assert_eq!(affixes::battler_id_of("swift@3").unwrap(), "affixswiftg3");
    assert_eq!(affixes::battler_id_of("veteran:Fire@3").unwrap(), "affixveterang3:fire");
    assert_eq!(affixes::battler_id_of("swift").unwrap(), "affixswift");
    // a set without grades is written as before grades: no `grades` at all
    let plain = affixes::from_keys("trained", &keys(&["swift"]), &names).unwrap();
    assert!(!serde_json::to_string(&plain).unwrap().contains("grades"));
    // a grade the affix hasn't got is refused, with the affix named
    for wrong in ["swift@4", "swift@0", "swift@", "swift@x", "jirachi@2", "nobody@1"] {
        let why = affixes::from_keys("trained", &keys(&[wrong]), &names).unwrap_err().to_string();
        assert!(why.contains(wrong.split('@').next().unwrap()), "{wrong}: {why}");
        assert!(affixes::battler_id_of(wrong).is_err(), "{wrong}");
    }
}
