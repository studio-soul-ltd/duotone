//! The name table covers the game both ways (needs `make engine-setup` for battler's data).
//!
//! - every species / form, move and ability in our data files (src/species, src/moves,
//!   src/abilities) has a battler name, and battler knows that name;
//! - every item battler has a name for is one battler knows;
//! - the other way: every Pokémon battler lists in Generations 1–6 maps back to one of ours
//!   (the forms that don't, such as Gigantamax and regional forms, are printed).

use std::collections::BTreeSet;
use std::path::PathBuf;

use duo_engine::Engine;
use duo_engine::names::{Names, battler_id};
use serde_json::Value;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Every JSON file in one of our data folders.
fn our_files(folder: &str) -> Vec<Value> {
    let mut paths: Vec<_> = std::fs::read_dir(repo().join("src").join(folder))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    paths.sort();
    paths.iter().map(|p| serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()).collect()
}

/// battler's entries in one data folder's files whose names start with a prefix ("gen1" …).
fn battler_files(folder: &str, prefixes: &[&str]) -> serde_json::Map<String, Value> {
    let dir = repo().join("third_party/battler/battle-data/data").join(folder);
    let mut all = serde_json::Map::new();
    for p in prefixes {
        let text = std::fs::read_to_string(dir.join(format!("{p}.json"))).unwrap();
        let Value::Object(map) = serde_json::from_str(&text).unwrap() else { panic!() };
        all.extend(map);
    }
    all
}

#[test]
fn every_game_number_has_a_name_battler_knows() {
    let names = Names::builtin().unwrap();
    let engine = Engine::load_default().unwrap();
    let dex = engine.dex().unwrap();

    // Species and forms: form 0 is the species, form n the n-th entry of `forms`.
    let mut count = 0;
    for file in our_files("species") {
        let n = file["number"].as_u64().unwrap() as u16;
        let forms = file["forms"].as_array().map_or(0, Vec::len);
        for form in 0..=forms {
            let name =
                names.species(n, form as u8).unwrap_or_else(|| panic!("species {n} form {form} has no name"));
            assert!(dex.species.get(name).is_ok(), "battler doesn't know {name}");
            count += 1;
        }
    }
    assert_eq!(count, names.species_forms().len(), "the table has species we don't");
    assert!(count >= 721);

    // Abilities battler doesn't have yet (tools/engine/names.py ABILITIES_BATTLER_LACKS) aren't in
    // the table: no Pokémon of ours has one.
    let lacks = ["Aura Guard"];
    for (folder, table) in [("moves", &names.moves), ("abilities", &names.abilities)] {
        let files: Vec<_> = our_files(folder)
            .into_iter()
            .filter(|f| folder != "abilities" || !lacks.contains(&f["name"].as_str().unwrap()))
            .collect();
        for file in &files {
            let id = file["number"].as_u64().unwrap() as u16;
            let name = table.name(id).unwrap_or_else(|| panic!("{folder} {id} has no name"));
            let known =
                if folder == "moves" { dex.moves.get(name).is_ok() } else { dex.abilities.get(name).is_ok() };
            assert!(known, "battler doesn't know {folder} {name}");
        }
        assert_eq!(files.len(), table.len(), "{folder}");
    }
    assert_eq!(names.moves.len(), 621);
    assert_eq!(names.abilities.len(), 316); // 1-319 less 314 / 317 (no data) and Aura Guard

    for id in names.items.ids() {
        let name = names.items.name(id).unwrap();
        assert!(dex.items.get(name).is_ok(), "battler doesn't know item {id} {name}");
    }
    // Items 1-638 (vanilla Black 2); the game's empty slots ("???") aren't in the table.
    let empty: BTreeSet<u16> = [113, 114, 115, 426, 427, 622].into_iter().chain(120..=133).collect();
    for id in 1..=638u16 {
        let known = names.items.name(id).is_some() || names.items_not_in_battler.contains(&id);
        assert_eq!(known, !empty.contains(&id), "item {id}");
    }
    println!("items battler lacks: {:?}", names.items_not_in_battler);
}

#[test]
fn every_battler_pokemon_of_our_generations_maps_back() {
    let names = Names::builtin().unwrap();
    let mons = battler_files("mons", &["gen1", "gen2", "gen3", "gen4", "gen5", "gen6"]);
    let mut unmapped = Vec::new();
    for (id, mon) in &mons {
        let name = mon["name"].as_str().unwrap();
        let is_forme = mon.get("forme").is_some_and(|f| !f.is_null());
        match names.species_id(name) {
            Some(_) => {}
            // Every base species of Generations 1-6 must be ours.
            None if !is_forme => panic!("battler's {name} ({id}) has no game number"),
            None => unmapped.push(name.to_owned()),
        }
    }
    println!("{} battler forms of Gen 1-6 Pokémon with no game form:", unmapped.len());
    println!("{}", unmapped.join(", "));

    // Moves of Generations 1-6: report any battler has that we don't.
    let moves = battler_files("moves", &["gen1", "gen2", "gen3", "gen4", "gen5", "gen6"]);
    let missing: Vec<&str> =
        moves.values().map(|m| m["name"].as_str().unwrap()).filter(|n| names.moves.id(n).is_none()).collect();
    println!("{} battler moves of Gen 1-6 with no game number: {}", missing.len(), missing.join(", "));

    // Abilities: battler files some newer ones (the newest Mega forms' abilities) under Gen 6.
    let abilities = battler_files("abilities", &["gen3", "gen4", "gen5", "gen6"]);
    let missing: Vec<&str> = abilities
        .values()
        .map(|a| a["name"].as_str().unwrap())
        .filter(|n| names.abilities.id(n).is_none())
        .collect();
    println!(
        "{} battler abilities filed under Gen 3-6 with no game number: {}",
        missing.len(),
        missing.join(", ")
    );
}

#[test]
fn names_back_to_numbers_ignore_spelling() {
    let names = Names::builtin().unwrap();
    assert_eq!(names.species_id("Charizard-Mega-X"), Some((6, 1)));
    assert_eq!(names.species_id(&battler_id("Mega Charizard X")), None, "word order matters");
    assert_eq!(names.species_id("Unown-B"), Some((201, 1)));
    assert_eq!(names.species_id("Arceus-Fairy"), Some((493, 17)));
    assert_eq!(names.species_id("Nidoran-M"), Some((32, 0)));
    assert_eq!(names.items.id("King's Rock"), Some(221));
    assert_eq!(names.items.game_name(221), Some("King’s Rock"));
}

#[test]
fn no_effect_of_a_move_is_out_of_place() {
    // battler's reader skips a key it doesn't know: an effect one level too deep is lost (Whirlwind
    // pushed nobody out) and a chance there means "always" (Signal Beam). Ours are laid over it.
    const HIT: &[&str] = &[
        "boosts",
        "force_switch",
        "heal_percent",
        "pseudo_weather",
        "side_condition",
        "slot_condition",
        "status",
        "terrain",
        "volatile_status",
        "weather",
    ];
    const SECONDARY: &[&str] = &["apply_once", "chance", "effect", "source_effect", "target", "user"];
    let read =
        |path: PathBuf| -> Value { serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap() };
    let ours = read(repo().join("engine/core/data/moves.json"));
    let mut wrong = Vec::new();
    let mut check = |name: &str, effect: &Value, known: &[&str]| {
        for key in effect.as_object().into_iter().flat_map(|e| e.keys()) {
            if !known.contains(&key.as_str()) {
                wrong.push(format!("{name}: {key}"));
            }
        }
    };
    for file in std::fs::read_dir(repo().join("third_party/battler/battle-data/data/moves")).unwrap() {
        for (name, theirs) in read(file.unwrap().path()).as_object().unwrap() {
            // (Lumina Crash, Gen 9: no Pokémon of ours has it)
            if name == "luminacrash" {
                continue;
            }
            let part = |key: &str| ours[name].get(key).unwrap_or(&theirs[key]).clone();
            check(name, &part("hit_effect"), HIT);
            check(name, &part("user_effect"), HIT);
            for secondary in part("secondary_effects").as_array().into_iter().flatten() {
                check(name, secondary, SECONDARY);
                check(name, &secondary["target"], HIT);
                check(name, &secondary["user"], HIT);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// One stat change of a move: whose, which stat, how many stages, how often (%).
type Change = (&'static str, String, i64, u64);

/// What src/moves says a move does to stats. Its damaging moves say whose by the game's own category (6
/// the target's, 7 the user's); a status move's isn't told apart here.
fn our_changes(ours: &Value) -> BTreeSet<Change> {
    let whose = match ours["effect"]["effect_category"].as_u64() {
        Some(6) => "target",
        Some(7) => "user",
        _ => "",
    };
    let mut out = BTreeSet::new();
    for change in ours["stat_changes"].as_array().unwrap() {
        let chance = change["chance"].as_u64().filter(|&c| c > 0).unwrap_or(100);
        let stat = change["stat"].as_str().unwrap();
        let stat = if ["accuracy", "evasion"].contains(&stat) { &stat[..3] } else { stat }; // battler's names
        let stats = if stat == "all" { vec!["atk", "def", "spa", "spd", "spe"] } else { vec![stat] };
        out.extend(
            stats.iter().map(|s| (whose, (*s).to_owned(), change["stages"].as_i64().unwrap(), chance)),
        );
    }
    out
}

/// battler writes a chance back as "10%" or as a fraction ("1/10").
fn percent(chance: &str) -> u64 {
    let number = |text: &str| -> u64 { text.trim_end_matches('%').parse().unwrap() };
    chance.split_once('/').map_or_else(|| number(chance), |(n, of)| number(n) * 100 / number(of))
}

/// The same from the engine's data for the move.
fn engine_changes(theirs: &Value, status: bool) -> BTreeSet<Change> {
    let mut out = BTreeSet::new();
    let mut add = |whose: &'static str, effect: &Value, chance: u64| {
        for (stat, stages) in effect["boosts"].as_object().into_iter().flatten() {
            let whose = if status { "" } else { whose };
            if let Some(stages) = stages.as_i64().filter(|&n| n != 0) {
                out.insert((whose, stat.clone(), stages, chance));
            }
        }
    };
    add("target", &theirs["hit_effect"], 100);
    add("user", &theirs["user_effect"], 100);
    for second in theirs["secondary_effects"].as_array().into_iter().flatten() {
        let chance = second["chance"].as_str().map_or(100, percent);
        add("target", &second["target"], chance);
        add("user", &second["user"], chance);
    }
    out
}

#[test]
fn moves_change_the_stats_ours_do() {
    // the engine as it plays: battler's moves with ours laid over them
    let engine = Engine::load_default().unwrap();
    let dex = engine.dex().unwrap();
    let names = Names::builtin().unwrap();
    let mut wrong = Vec::new();
    for ours in our_files("moves") {
        let want = our_changes(&ours);
        let name = names.moves.name(ours["number"].as_u64().unwrap() as u16);
        let Some(name) = name else { continue };
        let theirs = dex.moves.get_by_id(&battler::Id::from(name)).unwrap();
        let theirs = serde_json::to_value(&theirs.data).unwrap();
        let got = engine_changes(&theirs, ours["category"] == "status");
        // (the game does these three with a program of their own, which src/moves only names by number)
        if got != want && !["Memento", "Defog", "Shell Smash"].contains(&name) {
            wrong.push(format!("{name}: ours {want:?}, the engine's {got:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn every_species_learns_by_level_what_ours_does() {
    // battler's learnsets are the newest games'; the engine's levels are src/species' (the build's own
    // few extra moves are only ever more: tests/test_level_moves.py)
    let engine = Engine::load_default().unwrap();
    let dex = engine.dex().unwrap();
    let names = Names::builtin().unwrap();
    let numbers: std::collections::HashMap<String, u16> = our_files("moves")
        .iter()
        .map(|m| (m["name"].as_str().unwrap().to_owned(), m["number"].as_u64().unwrap() as u16))
        .collect();
    let mut wrong = Vec::new();
    for ours in our_files("species") {
        let number = ours["number"].as_u64().unwrap() as u16;
        if [173, 559, 619].contains(&number) {
            continue; // the first partners: the build changes theirs (src/events/partner_moves.py)
        }
        let name = names.species(number, 0).unwrap();
        let species = dex.species.get_by_id(&battler::Id::from(name)).unwrap();
        for pair in ours["level_up"].as_array().unwrap() {
            let (level, mv) = (pair[0].as_u64().unwrap() as u8, pair[1].as_str().unwrap());
            let id = battler_id(names.moves.name(numbers[mv]).unwrap());
            let ways = species.data.learnset.get(&id);
            if !ways.is_some_and(|w| w.contains(&battler_data::MoveSource::Level(level))) {
                wrong.push(format!("{name} {mv} Lv. {level}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
    // and nothing of battler's own is left (its Charmander learns Flame Burst at Lv. 28, ours at none)
    let charmander = dex.species.get_by_id(&battler::Id::from("Charmander")).unwrap();
    let flame_burst = charmander.data.learnset.get("flameburst");
    assert!(!flame_burst.is_some_and(|w| w.contains(&battler_data::MoveSource::Level(28))));
}
