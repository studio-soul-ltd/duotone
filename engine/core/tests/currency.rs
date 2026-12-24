//! The currency items' rules (src/currency.rs, docs/CURRENCY_ITEMS.md): each job rolled 20,000
//! times keeps every affix rule, and every reason a job can't be used. No battle, no battle data.

use duo_engine::affixes::{self, Affixes, Dice, Kind};
use duo_engine::currency::{self, Job, NotAble, Target};
use duo_engine::names::Names;
use duo_engine::party_tier::Tier;

/// Fire and Fighting: the types of the Pokémon in these tests (the game's numbers).
const TYPES: [u8; 2] = [9, 1];
const ROLLS: u64 = 20_000;

fn target(affixes: &Affixes) -> Target<'_> {
    Target { affixes, egg: false, affixes_off: false }
}

fn verdict(job: Job, a: &Affixes) -> Result<(), NotAble> {
    currency::verdict(job, target(a))
}

fn apply(job: Job, a: &Affixes, seed: u64) -> Affixes {
    currency::apply(job, target(a), &TYPES, &mut Dice::new(seed)).unwrap_or_else(|why| {
        panic!("{job:?} on {a:?}: {why:?}");
    })
}

/// A set as a wild Pokémon of this rarity has it (0 plain … 4 Legendary).
fn wild(rarity: u8, seed: u64) -> Affixes {
    affixes::roll_set(rarity, &TYPES, &mut Dice::new(seed ^ 0xA5A5_0000))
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
        assert!(!def.retired && rarity.allows.contains(&def.weight), "{what}: {} on {a:?}", def.key);
        assert!(!a.ids[..at].contains(&id), "{what}: twice the same: {a:?}");
    }
    let veteran = a.ids.iter().any(|&id| t.get(id).unwrap().wants_own_type());
    match a.veteran_type {
        Some(typ) => assert!(veteran && TYPES.contains(&typ), "{what}: the Veteran's type: {a:?}"),
        None => assert!(!veteran, "{what}: a Veteran without a type: {a:?}"),
    }
    // what the record holds is what was made
    let (mut b, mut c) = ([0u8; 32], [0u8; 32]);
    a.write_blocks(&mut b, &mut c);
    assert_eq!(&Affixes::from_blocks(&b, &c), a, "{what}: through the record's bytes");
    let bytes = a.to_bytes();
    assert_eq!((bytes[0], &bytes[1..5], &bytes[5..]), (b[0x1B], &b[0x1C..], &c[0x1C..]), "{what}");
}

/// Uses `job` on 20,000 different sets of `rarity` (those it may be used on), checks every result
/// by the rules, then by `also` (before, after).
fn over_many(job: Job, rarity: u8, also: impl Fn(&Affixes, &Affixes)) {
    let mut used = 0;
    for seed in 0..ROLLS {
        let before = wild(rarity, seed);
        if verdict(job, &before).is_err() {
            continue;
        }
        used += 1;
        let after = apply(job, &before, seed);
        check(&after, job.key());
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
        let a = currency::apply(Job::RerollAll, target(&water), &[], &mut Dice::new(seed)).unwrap();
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
    // a Water type in the record, but no Veteran (Water isn't one of TYPES: `check` would see it)
    let water = affixes::from_keys("plain", &["veteran:Water".into()], &Names::builtin().unwrap()).unwrap();
    for job in [Job::RerollOne, Job::AddOne, Job::StepGifted] {
        let mut veterans = 0;
        for seed in 0..3_000 {
            let odd = Affixes { rarity: 1, ids: vec![4], veteran_type: water.veteran_type };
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
    }
    // a plain Pokémon, and a rarity byte that means nothing
    for rarity in [0, 5, 7] {
        let plain = Affixes { rarity, ..Default::default() };
        for job in [Job::RerollOne, Job::RerollAll, Job::AddOne, Job::RemoveOne] {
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
            let used = currency::apply(job, off, &TYPES, &mut Dice::new(1));
            assert_eq!(used, Err(NotAble::AffixesOff));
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
            // (the Veteran left out: a Pokémon whose types aren't known can't get it)
            let may = |d: &&affixes::Def| {
                d.kind == kind && !d.retired && r.allows.contains(&d.weight) && !d.wants_own_type()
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
    assert_eq!((Job::from_number(0), Job::from_number(10)), (None, None));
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
    currency::apply(job, target(a), &[9], &mut currency::luck(trainer, job, uses)).unwrap()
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
