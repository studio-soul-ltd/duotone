//! The catalog reader's tests. Tests that check the reader run on the rules' stand-in written as
//! a file ([`write_back::file_of`]), never on `src/pocket/catalog.json`'s text, so Playwright's
//! changes to the data file break none of them; the data file's own tests check only what must
//! hold whatever its numbers (it reads, it keeps the limits, its ids are locked, its words are
//! the game's).

use super::write_back::file_of;
use super::*;
use duo_pocket::catalog as c;
use serde_json::Value;

/// The stand-in written as a file, to change one thing in.
fn stand_in_file() -> Value {
    serde_json::from_str(&file_of(&Catalog::stand_in())).unwrap()
}

fn read(file: &Value) -> Result<Catalog, String> {
    catalog_of(&file.to_string())
}

#[test]
fn the_built_in_catalog_reads_and_keeps_the_limits() {
    let catalog = catalog_of(CATALOG_JSON).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(catalog.check(), Vec::<String>::new());
}

/// The reader reads every field the rules have: the stand-in, written as a file and read back,
/// is the stand-in again.
#[test]
fn the_reader_reads_every_field() {
    assert_eq!(catalog_of(&file_of(&Catalog::stand_in())), Ok(Catalog::stand_in()));
}

/// The rules' tests and the land file name a few ids by number (duo_pocket::catalog's
/// constants, the stand-in's): each still names the same thing in the game's catalog. (Every
/// id's lasting meaning is the lock's job: [`lock`].)
#[test]
fn the_rules_ids_name_the_same_things_in_the_data() {
    let data = built_in();
    let stand_in = Catalog::stand_in();
    for m in &stand_in.machines {
        assert_eq!(data.machine(m.kind).map(|d| d.key.as_str()), Some(m.key.as_str()), "machine {}", m.kind);
    }
    for (id, name) in &stand_in.materials {
        assert_eq!(data.material_name(*id), Some(name.as_str()), "material {id}");
    }
    assert_eq!(data.group(c::APRICORN).map(|g| g.key.as_str()), Some("apricorn"));
    // (an upgrade by the lock: the game's catalog dropped all but More space, Playwright
    // 2026-12-20, and their ids stay retired there; the stand-in keeps them for the rules' tests)
    for u in &stand_in.upgrades {
        assert_eq!(super::lock::upgrade_ever(u.id).as_deref(), Some(u.key.as_str()), "upgrade {}", u.id);
    }
    for r in &stand_in.crops {
        assert_eq!(data.crop(r.id).map(|d| d.item), Some(r.item), "crop {}", r.id);
    }
}

#[test]
fn the_types_are_the_games() {
    let types: Value = serde_json::from_str(include_str!("../../../../src/types.json")).unwrap();
    let names: Vec<&str> =
        types["types"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(&names[..Type::NAMES.len()], &Type::NAMES[..]);
}

/// The file's `items`, `moves` and `abilities` give the game's numbers: each word is the game's
/// name for its number (engine/core/data/names.json, the battle engine's table), written as a
/// word (`poke_ball` for "Poké Ball"), so a mistyped number shows.
#[test]
fn the_files_numbers_are_the_games() {
    let names: Value = serde_json::from_str(include_str!("../../../core/data/names.json")).unwrap();
    let word = |name: &str| -> String {
        name.to_lowercase()
            .replace('é', "e")
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
            .collect()
    };
    let file: Value = serde_json::from_str(CATALOG_JSON).unwrap();
    for list in ["items", "moves", "abilities"] {
        let table = names[list].as_array().unwrap();
        for (key, number) in file[list].as_object().unwrap() {
            let entry = table.iter().find(|e| e["id"] == *number);
            let name = entry.and_then(|e| e["game"].as_str().or(e["battler"].as_str())).unwrap_or("");
            assert_eq!(&word(name), key, "{list}: {number} is {name:?}");
        }
    }
}

#[test]
fn a_word_that_names_nothing_is_refused_with_where() {
    let mut file = stand_in_file();
    file["machines"][0]["cost"][0][0] = "wod".into();
    let e = read(&file).unwrap_err();
    assert!(e.contains("sawmill") && e.contains("wod"), "{e}");
    let mut file = stand_in_file();
    file["machines"][0]["machine"]["works"]["fitting"][0] = "Metal".into();
    assert!(read(&file).unwrap_err().contains("Metal"));
    let mut file = stand_in_file();
    file["machines"][0]["machine"]["works"]["moves"] = serde_json::json!(["slash"]);
    assert!(read(&file).unwrap_err().contains("slash"));
}

#[test]
fn a_number_past_the_designs_limits_is_refused() {
    let mut file = stand_in_file();
    file["crops"][2]["seconds"] = (c::MAX_CYCLE_SECONDS + 1).into();
    assert!(read(&file).unwrap_err().contains("crop 2"));
    let mut file = stand_in_file();
    file["materials"][1]["id"] = file["materials"][0]["id"].clone();
    assert!(read(&file).unwrap_err().contains("materials: an id used twice"));
    let mut file = stand_in_file();
    file["upgrades"][1]["key"] = file["upgrades"][0]["key"].clone();
    assert!(read(&file).unwrap_err().contains("upgrades: the key"));
}

#[test]
fn a_shared_word_and_two_roles_are_refused() {
    let mut file = stand_in_file();
    let a_material = file["materials"][0]["key"].clone();
    let an_item = file["items"].as_object().unwrap().keys().next().unwrap().clone();
    let number = file["items"][&an_item].clone();
    file["items"].as_object_mut().unwrap().insert(a_material.as_str().unwrap().into(), number);
    assert!(read(&file).unwrap_err().contains("names two things"));
    let mut file = stand_in_file();
    let crate_ =
        file["machines"].as_array_mut().unwrap().iter_mut().find(|m| m.get("crate").is_some()).unwrap();
    crate_["plant"] =
        serde_json::json!({ "fruit": an_item, "seconds": 1, "most": 1, "pickers": [], "seen": false });
    assert!(read(&file).unwrap_err().contains("exactly one of"));
}

/// A keeper is read with its job, and a speed-up outside its limits is refused (whatever the
/// data file's numbers: written stand-in plus a keeper).
#[test]
fn a_keeper_is_read_and_kept_within_its_speeds() {
    let with = Catalog {
        keepers: vec![c::KeeperDef {
            key: "celebi".into(),
            name: "Celebi".into(),
            badges: 1,
            job: c::KeeperJob::SpeedsUp { times: 3 },
        }],
        ..Catalog::stand_in()
    };
    let mut file: Value = serde_json::from_str(&file_of(&with)).unwrap();
    assert_eq!(read(&file), Ok(with));
    file["keepers"][0]["job"]["speeds_up"] = (c::SPEED_UP_TIMES.end() + 1).into();
    assert!(read(&file).unwrap_err().contains("keeper celebi"));
}
