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
