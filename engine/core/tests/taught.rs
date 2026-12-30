//! "Taught by Mew" (docs/BATTLE_ENGINE.md "Taught by Mew"): which move a Pokémon gets, and what
//! happens to its four when the affix comes or goes. No species is ever given a move it can learn;
//! nobody loses a move of their own to an item; a reload or a trade keeps the move.

use std::collections::BTreeSet;

use duo_engine::affixes::taught::{MoveKind, move_of, moves};
use duo_engine::affixes::{self, Affixes, Dice, Holder, Step, Whose};
use duo_engine::currency::{self, Job, NotAble, Target};
use duo_engine::names::Names;
use duo_engine::party::{MoveSlot, PartyMon, Stats, TrainedBy};
use duo_engine::party_tier::{self, Row, Tier};

const MEW: u8 = 50;
const LEGENDARY: u8 = 4;
/// A move of grade II that none of the species below can learn.
const MOONBLAST: u16 = 585;
/// Natures by the game's number: neither, Attack up and Sp. Atk down, the other way round.
const HARDY: u8 = 0;
const ADAMANT: u8 = 3;
const MODEST: u8 = 15;
const SPECIES: std::ops::RangeInclusive<u16> = 1..=721;

fn slot(id: u16) -> MoveSlot {
    MoveSlot { id, pp: 7, pp_ups: 1 }
}

/// The game's data files, as the build and the game have them (the test's own way to what a species
/// learns, not the list the engine compiled in).
fn data(folder: &str) -> Vec<serde_json::Value> {
    let dir = format!("{}/../../src/{folder}", env!("CARGO_MANIFEST_DIR"));
    let files = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
    let json = files.filter(|path| path.extension().is_some_and(|e| e == "json"));
    json.map(|path| serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()).collect()
}

/// Every set with the affix among `seeds` rolls of Legendary ones (each species' own dice: from the same
/// ones each would get the move at the same place of its list).
fn rolls(holder: &Holder, seeds: u64) -> Vec<(u8, u16)> {
    let first = u64::from(holder.species) << 32;
    (first..first + seeds)
        .map(|seed| affixes::roll_set(LEGENDARY, holder, &mut Dice::new(seed)))
        .filter_map(|set| Some((set.grade(MEW)?, set.taught.expect("the affix has its move"))))
        .collect()
}

#[test]
fn the_list_is_the_moves_the_game_has() {
    let files = data("moves");
    assert_eq!(moves().len(), 124);
    for m in moves() {
        let file = files.iter().find(|f| f["number"] == m.id).unwrap();
        assert_eq!((file["name"].as_str(), file["pp"].as_u64()), (Some(&*m.name), Some(m.pp.into())));
        let kind = match m.kind {
            MoveKind::Physical => "physical",
            MoveKind::Special => "special",
            MoveKind::Status => "status",
        };
        assert_eq!(file["category"], kind, "{}", m.name);
        assert!((1..=3).contains(&m.grade) && m.id < 1024, "{}: ten bits hold it", m.name);
    }
    let numbers: BTreeSet<u16> = moves().iter().map(|m| m.id).collect();
    assert_eq!(numbers.len(), 124, "each once");
}

#[test]
fn no_species_is_given_a_move_it_can_learn() {
    let species = data("species");
    let find = |name: &str| species.iter().find(|s| s["name"] == name).unwrap();
    let learns = |s: &serde_json::Value| {
        let mut found: BTreeSet<String> = BTreeSet::new();
        let forms = s["forms"].as_array().unwrap();
        for form in std::iter::once(s).chain(forms) {
            for list in ["tms", "tutors", "egg_moves"] {
                let names = form[list].as_array().into_iter().flatten();
                found.extend(names.map(|m| m.as_str().unwrap().to_owned()));
            }
            let level_up = form["level_up"].as_array().into_iter().flatten();
            found.extend(level_up.map(|m| m[1].as_str().unwrap().to_owned()));
        }
        found
    };
    let (mut given, mut without) = (BTreeSet::new(), Vec::new());
    for number in SPECIES {
        let me = species.iter().find(|s| s["number"] == number).unwrap();
        let mut can = learns(me);
        // what it can become, and that can
        let mut line = vec![me];
        while let Some(at) = line.pop() {
            for way in at["evolutions"].as_array().unwrap() {
                let into = find(way["into"].as_str().unwrap());
                can.extend(learns(into));
                line.push(into);
            }
        }
        // what it was
        let mut name = me["name"].clone();
        while let Some(before) =
            species.iter().find(|s| s["evolutions"].as_array().unwrap().iter().any(|way| way["into"] == name))
        {
            can.extend(learns(before));
            name = before["name"].clone();
        }
        let got = [HARDY, ADAMANT, MODEST].map(|nature| {
            let moves = [33, 45, 0, 0];
            rolls(&Holder { species: number, nature, moves, ..Default::default() }, 60)
        });
        if got.iter().all(Vec::is_empty) {
            without.push(me["name"].as_str().unwrap().to_owned());
        }
        for (grade, id) in got.concat() {
            let taught = move_of(id).unwrap();
            assert_eq!(taught.grade, grade);
            assert!(!can.contains(&taught.name), "{} can learn {}", me["name"], taught.name);
            given.insert(id);
        }
    }
    assert_eq!(without, ["Smeargle"], "(it sketches any move)");
    assert_eq!(given.len(), 124, "every move of the list comes");
}

/// What the build and the game add to a species that its file doesn't have.
#[test]
fn moves_from_events_count_as_learned() {
    for (species, id, what) in [
        (495, 341, "Snivy: Mud Shot"),
        (497, 341, "Serperior, that was a Snivy"),
        (501, 196, "Oshawott: Icy Wind"),
        (559, 252, "Scraggy: Fake Out"),
        (173, 266, "Cleffa: Follow Me"),
        (26, 344, "Raichu: Volt Tackle, from the egg"),
        (479, 437, "Rotom: Leaf Storm, in the mower"),
        (479, 403, "Rotom: Air Slash, in the fan"),
    ] {
        for nature in [HARDY, ADAMANT, MODEST] {
            let got = rolls(&Holder { species, nature, ..Default::default() }, 3_000);
            assert!(got.len() > 100 && got.iter().all(|&(_, given)| given != id), "{what}");
        }
    }
}

#[test]
fn its_better_attacking_stat_decides() {
    let kinds = |species: u16, nature: u8, gender: u8| {
        let got = rolls(&Holder { species, nature, gender, ..Default::default() }, 2_000);
        let has = |kind| got.iter().any(|&(_, id)| move_of(id).unwrap().kind == kind);
        assert!(has(MoveKind::Status), "species {species}: status moves too");
        (has(MoveKind::Physical), has(MoveKind::Special))
    };
    const PHYSICAL: (bool, bool) = (true, false);
    const SPECIAL: (bool, bool) = (false, true);
    assert_eq!(kinds(68, HARDY, 0), PHYSICAL, "Machamp");
    assert_eq!(kinds(65, HARDY, 0), SPECIAL, "Alakazam");
    assert_eq!(kinds(500, HARDY, 0), PHYSICAL, "Emboar: 123 against 100");
    assert_eq!(kinds(151, HARDY, 2), (true, true), "Mew: 100 and 100");
    assert_eq!(kinds(151, MODEST, 2), SPECIAL, "a Modest one");
    assert_eq!(kinds(151, ADAMANT, 2), PHYSICAL, "an Adamant one");
    // as its last form: a Magikarp's own Sp. Atk is the better one, a Gyarados attacks
    assert_eq!(kinds(129, HARDY, 0), PHYSICAL, "Magikarp grows into a Gyarados");
    // a female Ralts can only be a Gardevoir; a male may be a Gallade too, so it goes by its own
    assert_eq!(kinds(280, HARDY, 1), SPECIAL, "Ralts");
    assert_eq!(kinds(133, HARDY, 0), PHYSICAL, "Eevee: its forms differ, its own 55 against 45");
}

/// The same place in the world gives the same Pokémon the same move, and what it knows is barred.
#[test]
fn a_reload_changes_nothing_and_a_known_move_never_comes() {
    let odds = party_tier::odds(Row::Route, Tier::Legendary);
    let holder = Holder { species: 504, pid: 77, moves: [33, 43, 0, 0], ..Default::default() };
    let mut came = 0;
    for seed in 0..4_000 {
        let first = affixes::roll_with(&holder, seed, odds);
        assert_eq!(affixes::roll_with(&holder, seed, odds), first);
        if let Some(id) = first.taught {
            came += 1;
            let knows = Holder { moves: [33, id, 0, 0], ..holder };
            assert_ne!(affixes::roll_with(&knows, seed, odds).taught, Some(id));
        }
    }
    assert!(came > 50, "{came}");
}

#[test]
fn a_hand_made_set_is_taught_nothing() {
    let holder = Holder { species: 504, own_set: true, ..Default::default() };
    assert!(rolls(&holder, 3_000).is_empty());
}

#[test]
fn a_wild_ones_oldest_move_makes_room() {
    // (1000 and up: status moves)
    let attack = |id: u16| id < 1000;
    let wild = Whose::Wild(&attack);
    let of = |ids: &[u16]| -> Vec<MoveSlot> { ids.iter().map(|&id| slot(id)).collect() };
    let after = |ids: &[u16]| {
        let mut known = of(ids);
        let step = Step::of(&known, None, Some(MOONBLAST), &wild);
        step.apply(&mut known);
        // asked again (each time the game hands the party over): nothing more
        assert_eq!(Step::of(&known, None, Some(MOONBLAST), &wild), Step::Keep);
        let new = known.iter().find(|m| m.id == MOONBLAST).unwrap();
        assert_eq!((new.pp, new.pp_ups), (15, 0), "full PP");
        assert!(
            known.iter().filter(|m| m.id != MOONBLAST).all(|&m| m == slot(m.id)),
            "the others as they were"
        );
        (step, known.iter().map(|m| m.id).collect::<Vec<_>>())
    };
    let put = |slot, gone| Step::Put { slot, learned: MOONBLAST, gone };
    assert_eq!(after(&[1]), (put(1, None), vec![1, MOONBLAST]));
    assert_eq!(after(&[1, 2, 3]), (put(3, None), vec![1, 2, 3, MOONBLAST]));
    assert_eq!(after(&[1, 2, 3, 4]), (put(0, Some(1)), vec![MOONBLAST, 2, 3, 4]));
    // its only attack stays
    assert_eq!(after(&[1, 1000, 1001, 1002]), (put(1, Some(1000)), vec![1, MOONBLAST, 1001, 1002]));
    assert_eq!(after(&[1000, 1, 1001, 1002]), (put(0, Some(1000)), vec![MOONBLAST, 1, 1001, 1002]));
    assert_eq!(after(&[1000, 1001, 1002, 1003]), (put(0, Some(1000)), vec![MOONBLAST, 1001, 1002, 1003]));
}

/// Every way an item can change the move, from every state of the four slots: **a move of the
/// player's own never goes**, and there are never more than four or the same twice.
#[test]
fn an_item_never_takes_a_move_of_the_players_own() {
    let ice = 58;
    let mut steps = BTreeSet::new();
    for count in 1..=4usize {
        // Mew's old move in each place, or put away by the player (4: nowhere)
        for old_at in 0..=4usize {
            let own: Vec<u16> = (101..).take(count - usize::from(old_at < count)).collect();
            let mut before: Vec<MoveSlot> = own.iter().map(|&id| slot(id)).collect();
            if old_at < count {
                before.insert(old_at, slot(MOONBLAST));
            }
            for (was, now) in [
                (Some(MOONBLAST), None),
                (Some(MOONBLAST), Some(MOONBLAST)),
                (Some(MOONBLAST), Some(ice)),
                (None, Some(ice)),
            ] {
                if was.is_none() && old_at < count {
                    continue;
                }
                let mut after = before.clone();
                let step = Step::of(&before, was, now, &Whose::Players);
                step.apply(&mut after);
                let kept: Vec<MoveSlot> =
                    after.iter().copied().filter(|m| m.id != MOONBLAST && m.id != ice).collect();
                let mine: Vec<MoveSlot> = own.iter().map(|&id| slot(id)).collect();
                assert_eq!(kept, mine, "{step:?} on {before:?}: its own moves, their order, PP and PP Ups");
                assert!(after.len() <= 4);
                assert_eq!(after.iter().any(|m| m.id == MOONBLAST), old_at < count && now == Some(MOONBLAST));
                let waits = step == Step::Wait { learned: ice };
                assert_eq!(after.iter().any(|m| m.id == ice), now == Some(ice) && !waits);
                assert_eq!(waits, now == Some(ice) && count == 4 && old_at == 4, "{before:?}");
                steps.insert(format!("{step:?}").split([' ', '{']).next().unwrap().to_owned());
            }
        }
    }
    assert_eq!(steps.len(), 4, "every step came: {steps:?}");
}

/// The items over the affix: one that adds or raises keeps the move, one that takes the affix takes the
/// move's number out of the record, one that brings the affix brings a move.
#[test]
fn the_items_keep_bring_and_take_the_move() {
    let holder = Holder { species: 504, pid: 5, own_types: &[0], ..Default::default() };
    let moves = [33, MOONBLAST, 0, 0];
    let only_mews = [MOONBLAST, 0, 0, 0];
    let mew =
        Affixes { rarity: 1, ids: vec![MEW], grades: vec![2], taught: Some(MOONBLAST), ..Default::default() };
    let two = Affixes { ids: vec![MEW, 27], grades: vec![2, 1], ..mew.clone() };
    let (mut gone, mut kept, mut brought) = (0, 0, 0);
    for seed in 0..500 {
        let apply = |job, a: &Affixes, moves: [u16; 4]| {
            let on =
                Target { affixes: a, egg: false, affixes_off: false, holder: Holder { moves, ..holder } };
            currency::apply(job, on, &mut Dice::new(seed))
        };
        assert_eq!(apply(Job::AddOne, &mew, moves).unwrap().taught, Some(MOONBLAST));
        assert_eq!(apply(Job::StepGifted, &two, moves).unwrap().taught, Some(MOONBLAST));
        let less = apply(Job::RemoveOne, &two, moves).unwrap();
        assert_eq!(less.taught, less.ids.contains(&MEW).then_some(MOONBLAST));
        if less.taught.is_none() {
            gone += 1;
        } else {
            kept += 1;
        }
        let plain = Affixes { rarity: 1, ids: vec![4], grades: vec![1], ..Default::default() };
        let more = apply(Job::RerollOne, &plain, moves).unwrap();
        assert_eq!(more.taught.is_some(), more.ids.contains(&MEW));
        brought += u32::from(more.taught.is_some());
        // its only move is Mew's: no item that could take it, whatever the dice would say
        for job in [Job::RerollOne, Job::RerollAll, Job::RemoveOne, Job::Chance] {
            assert_eq!(apply(job, &two, only_mews), Err(NotAble::OnlyMove), "{job:?}");
        }
        assert!(apply(Job::StepGifted, &two, only_mews).is_ok());
    }
    assert!(gone > 100 && kept > 100 && brought > 5, "{gone} {kept} {brought}");
}

/// A grade more is a move of that grade, in the old one's place, for every species that can have the affix:
/// also when it is the only move it knows, or the player put it away.
#[test]
fn a_raised_grade_brings_a_move_of_that_grade() {
    for species in SPECIES.filter(|&n| n != 235) {
        for nature in [HARDY, ADAMANT, MODEST] {
            for grade in 1..=2 {
                let old = moves().iter().find(|m| m.grade == grade).unwrap().id;
                let mew = Affixes {
                    rarity: 1,
                    ids: vec![MEW],
                    grades: vec![grade],
                    taught: Some(old),
                    ..Default::default()
                };
                let holder = Holder { species, nature, moves: [old, 0, 0, 0], ..Default::default() };
                let on = Target { affixes: &mew, egg: false, affixes_off: false, holder };
                let mut dice = Dice::new(u64::from(species));
                let after = currency::apply(Job::RaiseGrade, on, &mut dice).unwrap();
                let new = after.taught_move().unwrap();
                assert_eq!((after.grade(MEW), move_of(new).unwrap().grade), (Some(grade + 1), grade + 1));
                let step = |known: &[MoveSlot]| Step::of(known, Some(old), Some(new), &Whose::Players);
                assert_eq!(step(&[slot(old)]), Step::Put { slot: 0, learned: new, gone: Some(old) });
                let own = [1, 2, 3, 4].map(slot);
                assert_eq!(step(&own), Step::Wait { learned: new }, "its own four stay");
            }
        }
    }
}

/// A move that waits on the Moves page is idle only for now: the heart raises its affix all the same.
#[test]
fn the_heart_raises_the_affix_while_its_move_waits() {
    let mew =
        Affixes { rarity: 1, ids: vec![MEW], grades: vec![2], taught: Some(MOONBLAST), ..Default::default() };
    let holder = Holder { species: 504, moves: [33, 1, 2, 3], ..Default::default() };
    assert_eq!(mew.strengths(&holder, None)[0].detail, "Moonblast waits on its Moves page.");
    let on = Target { affixes: &mew, egg: false, affixes_off: false, holder };
    assert_eq!(currency::verdict(Job::RaiseGrade, on), Ok(()));
    let after = currency::apply(Job::RaiseGrade, on, &mut Dice::new(1)).unwrap();
    let new = after.taught_move().unwrap();
    assert_eq!((after.grade(MEW), move_of(new).unwrap().grade), (Some(3), 3));
}

#[test]
fn the_words_name_the_move_or_say_that_it_waits() {
    let mew =
        Affixes { rarity: 1, ids: vec![MEW], grades: vec![2], taught: Some(MOONBLAST), ..Default::default() };
    let said = |moves: [u16; 4]| {
        let strengths = mew.strengths(&Holder { species: 504, moves, ..Default::default() }, None);
        (strengths[0].name.clone(), strengths[0].text.clone(), strengths[0].detail.clone())
    };
    let name = format!("{} II", affixes::table().get(MEW).unwrap().name);
    assert_eq!(
        said([33, MOONBLAST, 0, 0]),
        (
            name.clone(),
            Some("It knows Moonblast, a move its species can't learn.".into()),
            "It knows Moonblast, a move its species can't learn.".into()
        )
    );
    let waits = "Moonblast waits on its Moves page.";
    assert_eq!(said([33, 1, 2, 3]), (name, Some(waits.into()), waits.into()));
}

/// Written by hand (a test's forced set; a trainer's, later): the move is named, or it is refused.
#[test]
fn a_set_by_hand_names_its_move() {
    let names = Names::builtin().unwrap();
    let from = |key: &str| affixes::from_keys("gifted", &[key.to_owned(), "swift".to_owned()], &names);
    let set = from("mew:Moonblast@2").unwrap();
    assert_eq!((set.taught_move(), set.grade(MEW)), (Some(MOONBLAST), Some(2)));
    assert!(from("mew@2").is_err() && from("mew:Nonsense").is_err());
    assert_eq!(set.to_battler(&names, None), ["affixmewg2", "affixswift"], "the battle has no rule for it");
}

/// In a battle it is a move like any other.
#[test]
fn the_battle_has_the_move() {
    let names = Names::builtin().unwrap();
    let mon = PartyMon {
        species: 504,
        level: 20,
        ability: 50,
        hp: 40,
        moves: vec![slot(33), MoveSlot { id: MOONBLAST, pp: 15, pp_ups: 0 }],
        ivs: Stats::all(31),
        affixes: Affixes {
            rarity: 1,
            ids: vec![MEW],
            grades: vec![1],
            taught: Some(MOONBLAST),
            ..Default::default()
        },
        ..Default::default()
    };
    let data = mon.to_battler(&names, TrainedBy::Player).unwrap();
    assert_eq!(data.moves, ["Tackle", "Moonblast"]);
}
