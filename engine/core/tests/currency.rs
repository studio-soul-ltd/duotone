//! The currency items' rules (src/currency.rs, docs/CURRENCY_ITEMS.md): each job rolled 20,000
//! times keeps every affix rule, and every reason a job can't be used. No battle, no battle data.

use duo_engine::affixes::{self, Affixes, Dice, Holder, Kind, MakesWay};
use duo_engine::currency::{self, Job, NotAble, Target};
use duo_engine::names::Names;
use duo_engine::party_tier::Tier;

/// The Pokémon in these tests: a Tepig (it can still evolve) with both of Emboar's types, so that no affix is barred to it.
const TEPIG: Holder = Holder {
    species: 498,
    form: 0,
    gender: 0,
    pid: 0x1234_5678,
    nature: 0,
    moves: [33, 0, 0, 0],
    own_set: false,
    own_types: &[9, 1],
};
const ROLLS: u64 = 20_000;

fn target(affixes: &Affixes) -> Target<'_> {
    Target { affixes, egg: false, affixes_off: false, holder: TEPIG }
}

fn verdict(job: Job, a: &Affixes) -> Result<(), NotAble> {
    currency::verdict(job, target(a))
}

fn apply(job: Job, a: &Affixes, seed: u64) -> Affixes {
    currency::apply(job, target(a), &mut Dice::new(seed)).unwrap_or_else(|why| {
        panic!("{job:?} on {a:?}: {why:?}");
    })
}

/// A set as a wild Pokémon of this rarity has it (0 plain … 4 Legendary).
fn wild(rarity: u8, seed: u64) -> Affixes {
    affixes::roll_set(rarity, &TEPIG, &mut Dice::new(seed ^ 0xA5A5_0000))
}

/// The fewest and the most affixes of a rarity.
fn counts(rarity: u8) -> (usize, usize) {
    let [fewest, most] = affixes::table().rarity(rarity).unwrap().count;
    (usize::from(fewest), usize::from(most))
}

/// A set of this rarity with exactly `n` affixes.
fn wild_with(rarity: u8, n: usize) -> Affixes {
    (0..).map(|seed| wild(rarity, seed)).find(|a| a.ids.len() == n).unwrap()
}

/// How many affixes of `a` aren't in `b`.
fn not_in(a: &Affixes, b: &Affixes) -> usize {
    a.ids.iter().filter(|id| !b.ids.contains(id)).count()
}

/// Every rule a set must keep, whatever made it.
fn check(a: &Affixes, what: &str) {
    check_put(a, what, &[]);
}

/// ... but for the affixes in `put`: a Fragment puts its own also on a rarity that never rolls it.
fn check_put(a: &Affixes, what: &str, put: &[u8]) {
    let t = affixes::table();
    let rarity = t.rarity(a.rarity).unwrap_or_else(|| panic!("{what}: no rarity: {a:?}"));
    let (fewest, most) = counts(a.rarity);
    assert!((fewest..=most).contains(&a.ids.len()), "{what}: how many: {a:?}");
    for kind in [Kind::Prefix, Kind::Suffix] {
        let side = a.ids.iter().filter(|&&id| t.get(id).unwrap().kind == kind).count();
        assert!(side <= usize::from(t.max_per_kind), "{what}: a side too full: {a:?}");
    }
    for (at, &id) in a.ids.iter().enumerate() {
        let def = t.get(id).unwrap();
        let may = rarity.allows.contains(&def.weight) || put.contains(&id);
        assert!(!def.retired && may, "{what}: {} on {a:?}", def.key);
        assert!(!a.ids[..at].contains(&id), "{what}: twice the same: {a:?}");
        // every affix a roll or an item leaves has its grade written out
        assert!((1..=def.grades).contains(&a.grade_written(at)), "{what}: {}'s grade: {a:?}", def.key);
    }
    let veteran = a.ids.iter().any(|&id| t.get(id).unwrap().wants_own_type());
    match a.veteran_type {
        Some(typ) => assert!(veteran && TEPIG.own_types.contains(&typ), "{what}: the Veteran's type: {a:?}"),
        None => assert!(!veteran, "{what}: a Veteran without a type: {a:?}"),
    }
    assert_eq!(a.taught.is_some(), a.ids.contains(&50), "{what}: a taught move with its affix: {a:?}");
    // what the record holds is what was made
    let (mut b, mut c, mut d) = ([0u8; 32], [0u8; 32], [0u8; 32]);
    a.write_blocks(&mut b, &mut c, &mut d);
    assert_eq!(&Affixes::from_blocks(&b, &c, &d), a, "{what}: through the record's bytes");
    let bytes = a.to_bytes();
    assert_eq!((bytes[0], &bytes[1..5], &bytes[5..]), (b[0x1B], &b[0x1C..], &c[0x1C..]), "{what}");
}

/// An affix that stayed has the grade it had (docs/BATTLE_ENGINE.md "Affix grades").
fn grades_kept(before: &Affixes, after: &Affixes) {
    for &id in before.ids.iter().filter(|id| after.ids.contains(id)) {
        assert_eq!(after.grade(id), before.grade(id), "{id}'s grade: {before:?} -> {after:?}");
    }
}

/// Uses `job` on 20,000 different sets of `rarity` (those it may be used on), checks every result
/// by the rules, then by `also` (before, after).
fn over_many(job: Job, rarity: u8, mut also: impl FnMut(&Affixes, &Affixes)) {
    let mut used = 0;
    for seed in 0..ROLLS {
        let before = wild(rarity, seed);
        if verdict(job, &before).is_err() {
            continue;
        }
        used += 1;
        let after = apply(job, &before, seed);
        check(&after, job.key());
        if ![Job::RerollAll, Job::Chance, Job::RaiseGrade].contains(&job) {
            grades_kept(&before, &after);
        }
        also(&before, &after);
        assert_eq!(apply(job, &before, seed), after, "the same seed, the same result");
    }
    assert!(used > ROLLS / 10, "{job:?} on rarity {rarity}: only {used} could use it");
}

#[test]
fn reroll_one_changes_one_affix() {
    for rarity in 1..=4 {
        over_many(Job::RerollOne, rarity, |before, after| {
            assert_eq!(after.rarity, before.rarity);
            assert_eq!(after.ids.len(), before.ids.len());
            assert_eq!((not_in(before, after), not_in(after, before)), (1, 1), "{before:?} {after:?}");
        });
    }
}

#[test]
fn reroll_all_rolls_as_a_wild_pokemon_does() {
    for rarity in 1..=4 {
        over_many(Job::RerollAll, rarity, |before, after| assert_eq!(after.rarity, before.rarity));
        // every count the rarity may have comes up, not only the one it had
        let one = wild(rarity, 1);
        let (fewest, most) = counts(rarity);
        for n in fewest..=most {
            assert!((0..200).any(|seed| apply(Job::RerollAll, &one, seed).ids.len() == n), "{rarity}: {n}");
        }
    }
}

#[test]
fn add_one_and_remove_one_keep_the_rest() {
    for rarity in 1..=4 {
        over_many(Job::AddOne, rarity, |before, after| {
            assert_eq!(after.rarity, before.rarity);
            assert_eq!((not_in(before, after), not_in(after, before)), (0, 1), "{before:?} {after:?}");
        });
        over_many(Job::RemoveOne, rarity, |before, after| {
            assert_eq!(after.rarity, before.rarity);
            assert_eq!((not_in(before, after), not_in(after, before)), (1, 0), "{before:?} {after:?}");
        });
    }
}

/// Not confirmed by Playwright yet (docs/CURRENCY_ITEMS.md): a step keeps the affixes.
#[test]
fn a_step_keeps_the_affixes_and_fills_up_to_the_new_fewest() {
    let steps = [
        (Job::StepGifted, Tier::Gifted),
        (Job::StepChampion, Tier::Champion),
        (Job::StepLegendary, Tier::Legendary),
    ];
    for (step, to) in steps {
        let (fewest, _) = counts(to as u8);
        over_many(step, to as u8 - 1, |before, after| {
            assert_eq!(after.rarity, to as u8);
            assert_eq!(not_in(before, after), 0, "all kept: {before:?} {after:?}");
            assert_eq!(after.ids.len(), before.ids.len().max(fewest), "{before:?} {after:?}");
        });
    }
}

#[test]
fn the_first_step_rolls_a_plain_pokemon_a_trained_set() {
    let plain = Affixes::default();
    let mut how_many = [0u32; 3];
    for seed in 0..ROLLS {
        let after = apply(Job::StepTrained, &plain, seed);
        check(&after, "step_trained");
        assert_eq!(after.rarity, 1);
        how_many[after.ids.len()] += 1;
    }
    assert!(how_many[1] > 9_000 && how_many[2] > 9_000, "one or two, as often: {how_many:?}");
}

#[test]
fn the_chance_item_raises_with_its_odds() {
    let mut to = [0u32; 5];
    over_many(Job::Chance, 1, |_, after| assert!(after.rarity >= 2, "{after:?}"));
    let trained = wild(1, 3);
    for seed in 0..ROLLS {
        to[usize::from(apply(Job::Chance, &trained, seed).rarity)] += 1;
    }
    // 80 / 18 / 2 % of 20,000: 16,000 / 3,600 / 400, each ± about 4 standard deviations
    assert_eq!((to[0], to[1]), (0, 0), "{to:?}");
    assert!((15_770..16_230).contains(&to[2]), "{to:?}");
    assert!((3_380..3_820).contains(&to[3]), "{to:?}");
    assert!((320..480).contains(&to[4]), "{to:?}");
}

#[test]
fn a_veteran_that_stays_keeps_its_type() {
    let names = Names::builtin().unwrap();
    // a Water Veteran on a Fire / Fighting Pokémon (its type changed since: an evolution)
    let water = affixes::from_keys("trained", &["veteran:Water".into(), "swift".into()], &names).unwrap();
    let kept = apply(Job::StepChampion, &Affixes { rarity: 2, ..water.clone() }, 5);
    assert_eq!(kept.veteran_type, water.veteran_type);
    let veteran = affixes::table().by_key("veteran").unwrap().id;
    let (mut left, mut stayed) = (0, 0);
    for seed in 0..100 {
        let after = apply(Job::RemoveOne, &water, seed);
        let has = after.ids.contains(&veteran);
        assert_eq!(after.veteran_type, if has { water.veteran_type } else { None }, "{after:?}");
        if has { stayed += 1 } else { left += 1 }
    }
    assert!(left > 20 && stayed > 20, "either may go: {left} / {stayed}");
    // no known type: never a Veteran
    for seed in 0..2_000 {
        let a = currency::apply(
            Job::RerollAll,
            Target { holder: Holder::default(), ..target(&water) },
            &mut Dice::new(seed),
        )
        .unwrap();
        assert!(!a.ids.contains(&veteran) && a.veteran_type.is_none(), "{a:?}");
    }
}

/// Records whose bytes don't agree (none of our code makes one): what comes out keeps the rules.
#[test]
fn a_step_on_ids_without_a_rarity_rolls_a_fresh_set() {
    let names = Names::builtin().unwrap();
    let keys = ["dialga", "palkia", "giratina", "veteran:Water"].map(str::to_owned);
    let ids = affixes::from_keys("plain", &keys, &names).unwrap();
    for rarity in [0, 6] {
        let odd = Affixes { rarity, ..ids.clone() };
        for seed in 0..500 {
            // (`check`: one or two, none rare, and a Veteran only of the Pokémon's own types)
            let after = apply(Job::StepTrained, &odd, seed);
            check(&after, "ids without a rarity");
            assert_eq!(after, apply(Job::StepTrained, &Affixes::default(), seed), "as a plain one");
        }
    }
}

#[test]
fn a_new_veteran_never_takes_a_leftover_type() {
    // a Water type in the record, but no Veteran (Water isn't one of TEPIG.own_types: `check` would see it)
    let water = affixes::from_keys("plain", &["veteran:Water".into()], &Names::builtin().unwrap()).unwrap();
    for job in [Job::RerollOne, Job::AddOne, Job::StepGifted] {
        let mut veterans = 0;
        for seed in 0..3_000 {
            let odd = Affixes {
                rarity: 1,
                ids: vec![4],
                grades: Vec::new(),
                veteran_type: water.veteran_type,
                ..Default::default()
            };
            let after = apply(job, &odd, seed);
            check(&after, job.key());
            veterans += u32::from(after.veteran_type.is_some());
        }
        assert!(veterans > 20, "{job:?}: only {veterans} Veterans");
    }
}

#[test]
fn every_reason_a_job_cant_be_used() {
    // each step with the one rarity it works on
    let steps =
        [(Job::StepTrained, 0), (Job::StepGifted, 1), (Job::StepChampion, 2), (Job::StepLegendary, 3)];
    for rarity in 0..=4u8 {
        let a = wild(rarity, 9);
        // a step works on the rarity just below its own, the chance item on Trained
        for (step, from) in steps {
            let want = if from == rarity { Ok(()) } else { Err(NotAble::WrongRarity) };
            assert_eq!(verdict(step, &a), want, "{step:?} on {rarity}");
        }
        let want = if rarity == 1 { Ok(()) } else { Err(NotAble::WrongRarity) };
        assert_eq!(verdict(Job::Chance, &a), want, "chance on {rarity}");
    }
    for rarity in 1..=4u8 {
        let (fewest, most) = counts(rarity);
        assert_eq!(verdict(Job::AddOne, &wild_with(rarity, most)), Err(NotAble::Full));
        assert_eq!(verdict(Job::AddOne, &wild_with(rarity, most - 1)), Ok(()));
        assert_eq!(verdict(Job::RemoveOne, &wild_with(rarity, fewest)), Err(NotAble::AtFewest));
        assert_eq!(verdict(Job::RemoveOne, &wild_with(rarity, fewest + 1)), Ok(()));
        let none = Affixes { rarity, ..Default::default() };
        assert_eq!(verdict(Job::RerollOne, &none), Err(NotAble::NoAffix));
        assert_eq!(verdict(Job::RerollAll, &none), Ok(()));
        assert_eq!(verdict(Job::RaiseGrade, &none), Err(NotAble::NoAffix));
    }
    // a plain Pokémon, and a rarity byte that means nothing
    for rarity in [0, 5, 7] {
        let plain = Affixes { rarity, ..Default::default() };
        for job in [Job::RerollOne, Job::RerollAll, Job::AddOne, Job::RemoveOne, Job::RaiseGrade] {
            assert_eq!(verdict(job, &plain), Err(NotAble::Plain), "{job:?} on {rarity}");
        }
        assert_eq!(verdict(Job::StepTrained, &plain), Ok(()));
    }
    // an Egg and a save without affixes: nothing works, whatever the rarity
    for job in Job::ALL {
        for rarity in 0..=4u8 {
            let a = wild(rarity, 9);
            assert_eq!(currency::verdict(job, Target { egg: true, ..target(&a) }), Err(NotAble::Egg));
            let off = Target { affixes_off: true, ..target(&a) };
            assert_eq!(currency::verdict(job, off), Err(NotAble::AffixesOff));
            // and a job that isn't allowed changes nothing
            let used = currency::apply(job, off, &mut Dice::new(1));
            assert_eq!(used, Err(NotAble::AffixesOff));
        }
    }
}

/// The screen asks for a verdict without the Pokémon's types (the C API has no engine there).
#[test]
fn a_verdict_asks_for_no_types() {
    for job in Job::ALL {
        for (rarity, seed) in (0..=4).flat_map(|rarity| (0..200).map(move |seed| (rarity, seed))) {
            let a = wild(rarity, seed);
            let without = Target { holder: Holder { own_types: &[], ..TEPIG }, ..target(&a) };
            assert_eq!(currency::verdict(job, without), verdict(job, &a), "{job:?} on {a:?}");
        }
    }
}

/// `apply` may say no after `verdict` said yes only if the affix list ran dry: every rarity can
/// fill both its sides, with one affix to spare on each (Reroll one's old one is barred).
#[test]
fn the_affix_list_never_runs_dry() {
    let t = affixes::table();
    for tier in 1..=4 {
        let r = t.rarity(tier).unwrap();
        assert!(r.count[1] <= 2 * t.max_per_kind, "{}", r.name);
        for kind in [Kind::Prefix, Kind::Suffix] {
            // (those left out that not every Pokémon can have: the Veteran, the Prodigy)
            let may = |d: &&affixes::Def| {
                d.kind == kind && !d.retired && r.allows.contains(&d.weight) && d.param.is_none()
            };
            let n = t.affixes.iter().filter(may).count();
            assert!(n > usize::from(t.max_per_kind), "{}: {n} {kind:?}", r.name);
        }
    }
}

#[test]
fn jobs_have_words_and_numbers() {
    for (at, job) in Job::ALL.into_iter().enumerate() {
        assert_eq!(Job::from_key(job.key()), Some(job));
        assert_eq!(usize::from(job.number()), at + 1);
        assert_eq!(Job::from_number(job.number()), Some(job));
    }
    assert_eq!((Job::from_number(0), Job::from_number(13)), (None, None));
    assert_eq!((Job::from_key(""), Job::from_key("step_none")), (None, None));
}

#[test]
fn an_items_job_is_read_from_its_entry() {
    let read = currency::parse_items(
        r#"{"first_id": 639, "items": [{"name": "A stone"}, {"name": "A tooth", "currency": "reroll_one"},
            {"name": "An eye", "currency": "step_gifted"}]}"#,
    )
    .unwrap();
    let got: Vec<_> = read.into_iter().collect();
    assert_eq!(got, [(640, Job::RerollOne), (641, Job::StepGifted)]);
    for wrong in [r#""reroll"#, r#""reroll_two""#, "true"] {
        let text = format!(r#"{{"first_id": 639, "items": [{{"name": "A tooth", "currency": {wrong}}}]}}"#);
        assert!(currency::parse_items(&text).is_err(), "{wrong}");
    }
    // the real files read (an app must not find a broken one), and a normal item has no job
    assert_eq!(currency::job_of(1), None);
    assert!(currency::jobs().is_some(), "src/items.json reads");
    assert_eq!(currency::chance_odds().expect("src/currency.json reads").percent(4), 2.0);
}

#[test]
fn chance_odds_that_dont_always_raise_are_refused() {
    assert!(currency::parse_chance(r#"{"chance": [0, 0, 80, 18, 2]}"#).is_ok());
    for wrong in ["[1, 0, 79, 18, 2]", "[0, 1, 79, 18, 2]", "[0, 0, 80, 18, 3]", "[80, 18, 2]"] {
        assert!(currency::parse_chance(&format!(r#"{{"chance": {wrong}}}"#)).is_err(), "{wrong}");
    }
    assert!(currency::parse_chance("{}").is_err());
}

/// What a save's next use of `job` makes of `a`.
fn next_use(trainer: u32, job: Job, uses: u16, a: &Affixes) -> Affixes {
    currency::apply(job, target(a), &mut currency::luck(trainer, job, uses)).unwrap()
}

#[test]
fn the_next_use_is_fixed_by_the_save_and_moves_on() {
    let a = wild(4, 7);
    let run = |trainer| -> Vec<_> { (0..50).map(|n| next_use(trainer, Job::RerollAll, n, &a)).collect() };
    assert_eq!(run(0x1234_5678), run(0x1234_5678), "loaded again: the same");
    assert_ne!(run(0x1234_5678), run(0x1234_5679), "another save");
    // (never twice the same in a row; a Legendary set is one of very many)
    assert!(run(0x1234_5678).windows(2).all(|w| w[0] != w[1]));
}

#[test]
fn another_pokemon_is_no_new_try_and_each_job_has_its_own_luck() {
    for uses in 0..200 {
        let to = |seed| next_use(99, Job::Chance, uses, &wild(1, seed));
        assert_eq!(to(1), to(2), "use {uses}: the same luck whoever takes the chance item");
    }
    // the same count of two jobs isn't the same luck
    let mut same = 0;
    for uses in 0..200 {
        same += u32::from(
            currency::luck(99, Job::RerollOne, uses).roll()
                == currency::luck(99, Job::RerollAll, uses).roll(),
        );
    }
    assert_eq!(same, 0);
}

#[test]
fn the_chance_item_keeps_its_odds_over_a_saves_uses() {
    // one save's uses in a row, and the first use of many saves (made-up IDs)
    let to = |trainer, uses| next_use(trainer, Job::Chance, uses, &wild(1, 1)).rarity;
    for (what, all) in [
        ("one save", (0..20_000).map(|n| to(0xBEEF_0001, n)).collect::<Vec<_>>()),
        ("first uses", (0..20_000).map(|n| to(n * 65_537, 0)).collect()),
    ] {
        let share = |r: u8| all.iter().filter(|&&x| x == r).count() as f64 / all.len() as f64 * 100.0;
        assert!(
            (share(2) - 80.0).abs() < 1.5 && (share(4) - 2.0).abs() < 0.5,
            "{what}: {} {}",
            share(2),
            share(4)
        );
    }
}

/// The luck of a save must stay what it is in every later version: these numbers never change.
#[test]
fn the_formula_is_pinned() {
    let first = |trainer, job, uses| currency::luck(trainer, job, uses).roll();
    assert_eq!(
        [first(0x1234_5678, Job::RerollOne, 0), first(0x1234_5678, Job::StepLegendary, 65_535)],
        [9_955_046_935_987_046_321, 3_913_759_267_710_635_646]
    );
}

/// The grades of the affixes that are new in `after`, counted (those with three grades).
fn count_new_grades(before: &Affixes, after: &Affixes, seen: &mut [u32; 3]) {
    let t = affixes::table();
    for &id in after.ids.iter().filter(|id| !before.ids.contains(id)) {
        if t.get(id).unwrap().grades == 3 {
            seen[usize::from(after.grade(id).unwrap()) - 1] += 1;
        }
    }
}

/// `seen` is by these odds (percent), within 1.5 points.
fn by_odds(seen: [u32; 3], odds: [f64; 3], what: &str) {
    let all: u32 = seen.iter().sum();
    assert!(all > 5_000, "{what}: only {all} new affixes");
    for (got, want) in seen.iter().zip(odds) {
        let percent = f64::from(*got) * 100.0 / f64::from(all);
        assert!((percent - want).abs() < 1.5, "{what}: {seen:?} of {all}, want {odds:?}");
    }
}

#[test]
fn a_new_affix_gets_a_grade_by_the_raritys_odds() {
    let t = affixes::table();
    for rarity in 1..=4u8 {
        let odds = t.rarity(rarity).unwrap().grades;
        for job in [Job::AddOne, Job::RerollOne] {
            let mut seen = [0; 3];
            over_many(job, rarity, |before, after| count_new_grades(before, after, &mut seen));
            by_odds(seen, odds, &format!("{job:?} at rarity {rarity}"));
        }
    }
    // a step: the new ones by the rarity it rises to (the ones that stay keep theirs: `over_many`)
    for (step, to) in [(Job::StepGifted, 2u8), (Job::StepChampion, 3), (Job::StepLegendary, 4)] {
        let mut seen = [0; 3];
        over_many(step, to - 1, |before, after| count_new_grades(before, after, &mut seen));
        by_odds(seen, t.rarity(to).unwrap().grades, &format!("{step:?}"));
    }
    // Reroll all and the chance item roll every grade anew, by the rarity the set ends at
    let mut seen = [0; 3];
    over_many(Job::RerollAll, 3, |_, after| count_new_grades(&Affixes::default(), after, &mut seen));
    by_odds(seen, t.rarity(3).unwrap().grades, "RerollAll at rarity 3");
}

/// A Pokémon caught before grades: an item that keeps an affix keeps it at the grade it always
/// fought at, now written out, and gives only the new one a rolled grade.
#[test]
fn an_item_on_a_pokemon_from_before_grades_writes_the_grade_it_had() {
    let t = affixes::table();
    for rarity in 1..=4u8 {
        for seed in 0..2_000 {
            let old = Affixes { grades: vec![], ..wild(rarity, seed) };
            for job in [
                Job::AddOne,
                Job::RemoveOne,
                Job::RerollOne,
                Job::StepGifted,
                Job::StepChampion,
                Job::StepLegendary,
            ] {
                if verdict(job, &old).is_err() {
                    continue;
                }
                let after = apply(job, &old, seed);
                check(&after, job.key());
                for &id in old.ids.iter().filter(|id| after.ids.contains(id)) {
                    let n = after.ids.iter().position(|&i| i == id).unwrap();
                    assert_eq!(
                        after.grade_written(n),
                        t.get(id).unwrap().was,
                        "{job:?}: {old:?} -> {after:?}"
                    );
                }
            }
        }
    }
}

/// A set of this rarity: (id, grade written; 0 = none).
fn set(rarity: u8, affixes: &[(u8, u8)]) -> Affixes {
    let (ids, grades) = affixes.iter().copied().unzip();
    Affixes { rarity, ids, grades, ..Default::default() }
}

/// The affixes whose grade isn't the one it was: (id, grade before, grade after).
fn risen(before: &Affixes, after: &Affixes) -> Vec<(u8, u8, u8)> {
    let grades = before.ids.iter().map(|&id| (id, before.grade(id).unwrap(), after.grade(id).unwrap()));
    grades.filter(|(_, was, now)| was != now).collect()
}

#[test]
fn raise_grade_raises_one_affix_by_one_grade() {
    for rarity in 1..=4 {
        over_many(Job::RaiseGrade, rarity, |before, after| {
            assert_eq!((after.rarity, &after.ids), (before.rarity, &before.ids), "none comes or goes");
            assert_eq!(after.veteran_type, before.veteran_type);
            let risen = risen(before, after);
            assert!(matches!(risen[..], [(_, was, now)] if now == was + 1), "{before:?} -> {after:?}");
            // a move of Mew's is another one only when its own grade rose
            let mews = risen[0].0 == 50;
            assert_eq!(after.taught != before.taught, mews, "{before:?} -> {after:?}");
        });
    }
}

/// Used again and again a set ends with every affix at its own top, one use for each grade missing;
/// then the item can't be used, so it isn't spent.
#[test]
fn raise_grade_ends_at_the_top() {
    let t = affixes::table();
    for seed in 0..500 {
        let mut a = wild(4, seed);
        let missing: u8 = a.graded().map(|(def, grade)| def.grades - grade).sum();
        for n in 0..missing {
            assert_eq!(verdict(Job::RaiseGrade, &a), Ok(()), "{n} of {missing}: {a:?}");
            a = apply(Job::RaiseGrade, &a, seed + u64::from(n));
            check(&a, "raise_grade");
        }
        assert!(a.ids.iter().all(|&id| a.grade(id) == Some(t.get(id).unwrap().grades)), "{a:?}");
        assert_eq!(verdict(Job::RaiseGrade, &a), Err(NotAble::AtTop));
        let used = currency::apply(Job::RaiseGrade, target(&a), &mut Dice::new(seed));
        assert_eq!(used, Err(NotAble::AtTop));
    }
}

#[test]
fn an_affix_with_one_grade_never_rises() {
    // Wished by Jirachi and the Unshaken have one grade, whatever the record says of it
    let one_grade: Vec<u8> =
        affixes::table().affixes.iter().filter(|d| d.grades == 1).map(|d| d.id).collect();
    assert_eq!(one_grade, [14, 26]);
    for grade in 0..=1 {
        let both = set(2, &[(14, grade), (26, grade)]);
        assert_eq!(verdict(Job::RaiseGrade, &both), Err(NotAble::AtTop));
    }
    // beside them the Swift is the only one that can: it rises every time
    for seed in 0..200 {
        let a = set(2, &[(14, 1), (26, 1), (27, 1)]);
        assert_eq!(risen(&a, &apply(Job::RaiseGrade, &a, seed)), [(27, 1, 2)]);
    }
}

/// A Pokémon from before grades rises from the grade it always fought at.
#[test]
fn raise_grade_counts_a_grade_that_isnt_written() {
    // (the Swift's was is 2, the Dialga's 3, its top)
    let after = apply(Job::RaiseGrade, &set(1, &[(1, 0), (27, 0)]), 5);
    assert_eq!((after.grade_written(0), after.grade_written(1)), (3, 3), "both written out now");
    assert_eq!(verdict(Job::RaiseGrade, &set(1, &[(1, 0)])), Err(NotAble::AtTop));
}

#[test]
fn every_affix_that_can_rise_is_as_likely() {
    // four that can (grades 1, 2, none written, 1), three that can't
    let a = set(4, &[(4, 1), (7, 2), (10, 0), (1, 3), (14, 1), (27, 1), (28, 3)]);
    let mut seen = std::collections::BTreeMap::new();
    for uses in 0..20_000 {
        let [(id, ..)] = risen(&a, &next_use(0xBEEF_0001, Job::RaiseGrade, uses, &a))[..] else { panic!() };
        *seen.entry(id).or_insert(0u32) += 1;
    }
    assert_eq!(seen.keys().copied().collect::<Vec<_>>(), [4, 7, 10, 27]);
    // 5,000 each, ± about 4 standard deviations
    assert!(seen.values().all(|n| (4_755..5_245).contains(n)), "{seen:?}");
}

#[test]
fn the_next_raise_is_fixed_by_the_save_and_moves_on() {
    let a = set(4, &[(4, 1), (5, 1), (6, 1), (7, 1), (27, 1), (28, 1), (29, 1), (30, 1)]);
    let run = |trainer| -> Vec<_> { (0..50).map(|n| next_use(trainer, Job::RaiseGrade, n, &a)).collect() };
    assert_eq!(run(0x1234_5678), run(0x1234_5678), "loaded again: the same");
    assert_ne!(run(0x1234_5678), run(0x1234_5679), "another save");
    let kinds: std::collections::BTreeSet<_> =
        run(0x1234_5678).iter().map(|after| risen(&a, after)[0].0).collect();
    assert!(kinds.len() > 5, "the next use is other luck: {kinds:?}");
}

// --- the Fragments (docs/CURRENCY_ITEMS.md "The Fragments") ------------------------------------

/// Both jobs, each with the affix it puts on ("Touched by Dialga", "Blessed by Palkia").
const FRAGMENTS: [(Job, u8); 2] = [(Job::PutTime, 1), (Job::PutSpace, 2)];

/// How many of its affixes are prefixes.
fn prefixes(a: &Affixes) -> usize {
    a.ids.iter().filter(|&&id| affixes::table().get(id).unwrap().kind == Kind::Prefix).count()
}

/// On every rarity: it goes on, the others stay as they are, and one of them makes way only without room
/// (a prefix when that side is full), as the screen was told before.
#[test]
fn a_fragment_puts_its_affix_on_every_rarity() {
    for (job, id) in FRAGMENTS {
        for rarity in 1..=4 {
            let (mut added, mut any, mut kind) = (0, 0, 0);
            for seed in 0..ROLLS {
                let before = wild(rarity, seed);
                if before.ids.contains(&id) {
                    assert_eq!(verdict(job, &before), Err(NotAble::HasIt));
                    continue;
                }
                assert_eq!(verdict(job, &before), Ok(()));
                let after = apply(job, &before, seed);
                check_put(&after, job.key(), &[id]);
                grades_kept(&before, &after);
                assert_eq!((after.rarity, not_in(&after, &before)), (rarity, 1), "{before:?} {after:?}");
                assert!(after.ids.contains(&id));
                let gone = not_in(&before, &after);
                match currency::makes_way(job, &before) {
                    None => {
                        assert_eq!(gone, 0, "{before:?} {after:?}");
                        added += 1;
                    }
                    Some(MakesWay::Any) => {
                        assert_eq!((gone, before.ids.len()), (1, counts(rarity).1), "{before:?}");
                        any += 1;
                    }
                    Some(MakesWay::OfKind(Kind::Prefix)) => {
                        assert_eq!((gone, prefixes(&before), prefixes(&after)), (1, 4, 4), "{before:?}");
                        kind += 1;
                    }
                    Some(MakesWay::OfKind(Kind::Suffix)) => panic!("both are prefixes"),
                }
            }
            // (a full Legendary has four of each side: there it's always one of the prefixes)
            assert!(added > 500 && (any > 500) == (rarity < 4), "rarity {rarity}: {added} {any} {kind}");
            assert_eq!(kind > 100, rarity >= 2, "rarity {rarity}: four prefixes ({kind})");
        }
    }
}

/// Which one makes way is luck: each of all of them, or with four prefixes each of those, as likely.
#[test]
fn whichever_makes_way_is_as_likely() {
    let gone = |before: &Affixes| {
        let mut seen = std::collections::BTreeMap::new();
        for seed in 0..12_000 {
            let after = apply(Job::PutTime, before, seed);
            let one = *before.ids.iter().find(|id| !after.ids.contains(id)).unwrap();
            *seen.entry(one).or_insert(0u32) += 1;
        }
        seen
    };
    // a full Champion with three prefixes: any of the six; the other Fragment's affix is no exception
    let six = gone(&set(3, &[(2, 3), (4, 1), (5, 1), (27, 1), (28, 1), (29, 1)]));
    assert_eq!(six.keys().copied().collect::<Vec<_>>(), [2, 4, 5, 27, 28, 29]);
    assert!(six.values().all(|n| (1_830..2_170).contains(n)), "{six:?}");
    // four prefixes, with room on the rarity (a Legendary with six) and without (a full Champion)
    for rarity in [4, 3] {
        let four = gone(&set(rarity, &[(4, 1), (5, 1), (6, 1), (7, 1), (27, 1), (28, 1)]));
        assert_eq!(four.keys().copied().collect::<Vec<_>>(), [4, 5, 6, 7]);
        assert!(four.values().all(|n| (2_800..3_200).contains(n)), "{four:?}");
    }
}

/// A plain Pokémon becomes Trained with that one affix, whatever is left in its record.
#[test]
fn a_fragment_makes_a_plain_pokemon_trained() {
    let odd = Affixes { rarity: 6, taught: Some(585), ..set(0, &[(1, 3), (50, 1), (27, 2)]) };
    for (job, id) in FRAGMENTS {
        let mut seen = [0u32; 3];
        for plain in [Affixes::default(), Affixes { rarity: 0, ..odd.clone() }, odd.clone()] {
            assert_eq!((verdict(job, &plain), currency::makes_way(job, &plain)), (Ok(()), None));
            for seed in 0..ROLLS {
                let after = apply(job, &plain, seed);
                check_put(&after, job.key(), &[id]);
                assert_eq!((after.rarity, &after.ids[..]), (1, &[id][..]));
                seen[usize::from(after.grades[0]) - 1] += 1;
            }
        }
        by_odds(seen, affixes::table().rarity(1).unwrap().grades, "a plain one, at Trained's odds");
    }
}

/// The grade is rolled at the Pokémon's rarity's odds.
#[test]
fn a_fragments_grade_goes_by_the_rarity() {
    for (job, id) in FRAGMENTS {
        for rarity in 1..=4 {
            let mut seen = [0u32; 3];
            let before = set(rarity, &[(27, 1)]);
            for seed in 0..ROLLS {
                seen[usize::from(apply(job, &before, seed).grade(id).unwrap()) - 1] += 1;
            }
            by_odds(seen, affixes::table().rarity(rarity).unwrap().grades, "by its rarity");
        }
    }
}

/// The affix it has already, at any grade: refused, also when it is full; the other Fragment still works.
#[test]
fn a_fragment_never_puts_on_what_is_there() {
    for (job, id) in FRAGMENTS {
        for grade in 0..=3 {
            for has in [set(1, &[(id, grade)]), set(1, &[(id, grade), (27, 1)])] {
                assert_eq!(verdict(job, &has), Err(NotAble::HasIt));
                let used = currency::apply(job, target(&has), &mut Dice::new(1));
                assert_eq!(used, Err(NotAble::HasIt));
            }
        }
    }
    let both = apply(Job::PutSpace, &apply(Job::PutTime, &Affixes::default(), 1), 2);
    assert_eq!((both.rarity, &both.ids[..]), (1, &[1, 2][..]), "two rare ones on a Trained");
    check_put(&both, "both", &[1, 2]);
}

/// Mew's affix is among those that may make way: never on a Pokémon that knows only its move.
#[test]
fn a_fragment_never_takes_the_only_move() {
    let mews = |ids: &[(u8, u8)]| Affixes { taught: Some(585), ..set(1, ids) };
    let (full, room) = (mews(&[(50, 1), (27, 1)]), mews(&[(50, 1)]));
    for (job, _) in FRAGMENTS {
        let on = |a, second| {
            let holder = Holder { moves: [585, second, 0, 0], ..TEPIG };
            currency::verdict(job, Target { holder, ..target(a) })
        };
        assert_eq!((on(&full, 0), on(&full, 33)), (Err(NotAble::OnlyMove), Ok(())));
        assert_eq!(on(&room, 0), Ok(()), "with room none goes");
        let takes = |seed| apply(job, &full, seed).taught;
        let kept = (0..1_000).filter(|&seed| takes(seed) == Some(585)).count();
        let gone = (0..1_000).filter(|&seed| takes(seed).is_none()).count();
        assert!(kept > 400 && kept + gone == 1_000, "its move goes with it: {kept} {gone}");
    }
}

/// Loaded again the next use is the same, each Fragment by its own count; a save from before them counts
/// from 0 (its record reads 0 there).
#[test]
fn a_fragments_luck_is_the_saves() {
    let full = set(3, &[(4, 1), (5, 1), (6, 1), (27, 1), (28, 1), (29, 1)]);
    for (job, _) in FRAGMENTS {
        let run = |trainer| -> Vec<_> { (0..50).map(|n| next_use(trainer, job, n, &full)).collect() };
        assert_eq!(run(0x1234_5678), run(0x1234_5678));
        assert_ne!(run(0x1234_5678), run(0x1234_5679));
        let first = run(0x1234_5678);
        assert!(first.iter().any(|a| *a != first[0]), "the next use is other luck");
    }
}

/// What the rarity never rolls lives on: the other items keep it on a Trained and go on as before.
#[test]
fn the_other_items_take_a_put_affix_as_it_is() {
    let trained = apply(Job::PutTime, &Affixes::default(), 3);
    for job in [Job::AddOne, Job::StepGifted, Job::RaiseGrade] {
        for seed in 0..500 {
            if verdict(job, &trained).is_ok() {
                let after = apply(job, &trained, seed);
                check_put(&after, job.key(), &[1]);
                assert!(after.ids.contains(&1), "{job:?}: {after:?}");
            }
        }
    }
    // rolled again it is gone, and its rarity never rolls it
    for seed in 0..500 {
        check(&apply(Job::RerollOne, &trained, seed), "reroll_one");
        check(&apply(Job::RerollAll, &trained, seed), "reroll_all");
    }
}

#[test]
fn which_affix_a_fragment_puts_on_is_data() {
    for (job, id) in FRAGMENTS {
        assert_eq!(currency::puts(job), Some(id));
    }
    assert!(Job::ALL.iter().filter(|job| currency::puts(**job).is_some()).count() == 2);
    let read = |puts: &str| currency::parse_puts(&format!(r#"{{"puts": {puts}}}"#));
    assert_eq!(read(r#"{"put_time": 3, "put_space": 27}"#).unwrap(), [(11, 3), (12, 27)].into());
    for (puts, why) in [
        ("{}", "none"),
        (r#"{"put_time": 1}"#, "one missing"),
        (r#"{"put_time": 1, "put_space": 99}"#, "no such affix"),
        (r#"{"put_time": 1, "put_space": 257}"#, "no such affix (not 1)"),
        (r#"{"put_time": 1, "put_space": 50}"#, "Mew's needs a move"),
        (r#"{"put_time": 1, "put_space": 2, "add_one": 3}"#, "another job"),
    ] {
        assert!(read(puts).is_err(), "{why}");
    }
}
