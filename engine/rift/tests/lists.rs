//! `src/rifts.json`: the ids saves will keep, the names it shares with other files, and the broken
//! files it must refuse.

use std::collections::BTreeSet;
use std::path::Path;

use duo_rift::Rules;
use serde_json::{Value, json};

fn repository_file(path: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    serde_json::from_str(
        &std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
    )
    .unwrap()
}

/// Saves keep these numbers: an entry is only ever added at the end (and pinned here in the same
/// commit), or taken out of use with "retired": true. Until the Rifts are on for players the lists may still
/// change freely.
#[test]
fn ids_are_append_only() {
    let rules = Rules::built_in();
    let keys = |list: Vec<&String>| list.into_iter().map(String::as_str).collect::<Vec<_>>().join(" ");
    let pinned = [
        (
            keys(rules.rooms.iter().map(|r| &r.key).collect()),
            "crossroads pillars ledge_hall still_pool rubble long_gallery mossy_hollow root_chamber dust_hall \
             overgrown_ruin fairy_ring lily_pond tall_meadow old_grove paved_court twin_ponds orchard \
             hedge_maze flower_rows thicket reed_bank rest_cave rest_forest",
        ),
        (keys(rules.looks.iter().map(|l| &l.key).collect()), "cave forest"),
        (
            keys(rules.archetypes.iter().map(|a| &a.key).collect()),
            "balance setup hyper_offense stall good_stuff trick_room tailwind fake_out redirect rain sun sand hail",
        ),
        (
            keys(rules.spots.iter().map(|s| &s.key).collect()),
            "route_19 route_20 floccesy_ranch virbank_complex route_4 desert_resort route_5 route_6 \
             chargestone_cave route_7 route_13 route_9 route_21",
        ),
        (
            keys(rules.boss.leaders.iter().map(|l| &l.key).collect()),
            "cheren roxie burgh elesa clay skyla drayden marlon",
        ),
        (
            keys(rules.boss.legendaries.iter().map(|l| &l.key).collect()),
            "articuno zapdos moltres raikou entei suicune cobalion terrakion virizion cresselia heatran mewtwo \
             rayquaza xerneas yveltal",
        ),
        (
            keys(rules.boss.stars.iter().map(|s| &s.key).collect()),
            "garchomp scizor breloom gengar excadrill talonflame dragonite volcarona",
        ),
    ];
    for (now, shipped) in pinned {
        assert_eq!(now, shipped);
    }
}

#[test]
fn names_are_the_other_files_names() {
    let rules = Rules::built_in();
    let teams = repository_file("src/vgc/teams.json");
    for style in &rules.archetypes {
        assert!(teams["archetypes"].get(&style.key).is_some(), "teams.json has no archetype {}", style.key);
    }
    let names = repository_file("engine/core/data/names.json");
    for find in &rules.finds {
        let item = names["items"].as_array().unwrap().iter().find(|i| i["id"] == json!(find.item));
        // (an item of ours battler doesn't have is there by our name only)
        let name = item.map(|i| if i["battler"].is_null() { &i["game"] } else { &i["battler"] });
        assert_eq!(name, Some(&json!(find.name)), "item {}", find.item);
    }
    let species = rules
        .looks
        .iter()
        .flat_map(|look| &look.wild)
        .flat_map(|list| list.species.iter().map(|s| (s.species, &s.name)))
        .chain(rules.boss.legendaries.iter().chain(&rules.boss.stars).map(|b| (b.species, &b.name)));
    for (number, name) in species {
        assert!(number <= 721, "{name}: wild Pokémon are Gen 6 at most");
        let file = format!("src/species/{number:04}-{}.json", name.to_lowercase());
        assert_eq!(repository_file(&file)["name"], json!(name), "{file}");
    }
}

/// Item 14: no legendary that a Handmade dungeon uses, or is planned to (docs/DUNGEON_REVAMP.md,
/// docs/RIFTS.md item 4).
#[test]
fn no_legendary_of_a_handmade_dungeon() {
    let mut taken: BTreeSet<String> = ["Kyogre", "Groudon", "Lugia", "Ho-Oh"].map(String::from).into();
    for dungeon in repository_file("src/dungeons.json")["dungeons"].as_array().unwrap() {
        for area in dungeon["areas"].as_array().unwrap() {
            let area = repository_file(&format!("src/areas/{}.json", area.as_str().unwrap()));
            taken.extend(area["boss"]["species"].as_str().map(String::from));
        }
    }
    assert!(taken.contains("Dialga") && taken.contains("Palkia"), "{taken:?}");
    for legendary in Rules::built_in().boss.legendaries.iter().filter(|l| !l.retired) {
        assert!(!taken.contains(&legendary.name), "{} has a dungeon of its own", legendary.name);
    }
}

/// A Star is of Legendary rarity: as many affixes as that has, all real, at most so many a kind.
/// One may name its grade (`swift@3`, docs/BATTLE_ENGINE.md "Affix grades"): a grade that affix has.
#[test]
fn a_stars_affixes_make_a_legendary() {
    let file = repository_file("src/affixes.json");
    let count = &file["rarities"]["legendary"]["count"];
    let affix_of = |key: &str| {
        let affix = file["affixes"].as_array().unwrap().iter().find(|a| a["key"] == json!(key));
        affix.unwrap_or_else(|| panic!("no affix {key}")).clone()
    };
    for star in &Rules::built_in().boss.stars {
        // Rust note: `split_once` cuts at the first `@`: ("swift", "3"); `None` when there is none.
        let keys: Vec<&str> =
            star.affixes.iter().map(|a| a.split_once('@').map_or(a.as_str(), |(key, _)| key)).collect();
        let different: BTreeSet<_> = keys.iter().collect();
        assert_eq!(different.len(), keys.len(), "{}: an affix twice", star.key);
        let n = keys.len() as u64;
        assert!((count[0].as_u64().unwrap()..=count[1].as_u64().unwrap()).contains(&n), "{}: {n}", star.key);
        for kind in ["prefix", "suffix"] {
            let of_kind = keys.iter().filter(|key| affix_of(key)["kind"] == json!(kind)).count() as u64;
            assert!(of_kind <= file["max_per_kind"].as_u64().unwrap(), "{}: {of_kind} x {kind}", star.key);
        }
        for affix in &star.affixes {
            let Some((key, grade)) = affix.split_once('@') else { continue };
            let grades = affix_of(key)["grades"].as_u64().unwrap_or(3);
            let grade: u64 = grade.parse().unwrap_or_else(|_| panic!("{}: {affix}: no grade", star.key));
            assert!((1..=grades).contains(&grade), "{}: {key} has grades 1-{grades}, not {grade}", star.key);
        }
    }
}

/// A file that could give a broken Rift on some day is refused as it is read.
#[test]
fn broken_files_are_refused() {
    let refused = |what: &str, change: &dyn Fn(&mut Value)| {
        let mut file = repository_file("src/rifts.json");
        change(&mut file);
        let error = Rules::from_json(&file.to_string()).expect_err(what);
        let error = format!("{error:#}");
        assert!(error.contains(what), "wanted {what:?}, got {error:?}");
    };
    assert!(Rules::from_json(&repository_file("src/rifts.json").to_string()).is_ok());
    // a misspelt field, at any depth, is not a note
    refused("unknown field `retird`", &|f| f["boss"]["legendaries"][0]["retird"] = json!(true));
    refused("unknown field `falg`", &|f| f["spots"][0]["falg"] = json!(300));
    refused("unknown field `sizes`", &|f| f["sizes"] = json!({}));
    refused("should have id 1", &|f| f["rooms"][0]["id"] = json!(2));
    refused("which isn't one", &|f| f["rooms"][0]["look"] = json!("swamp"));
    refused("a key twice", &|f| f["spots"][1]["key"] = json!("route_19"));
    refused("too few with grass", &|f| {
        for room in 6..9 {
            f["rooms"][room]["retired"] = json!(true);
        }
    });
    refused("too few without grass", &|f| {
        for room in 0..3 {
            f["rooms"][room]["retired"] = json!(true);
        }
    });
    refused("size.trainers: up to 9", &|f| f["size"]["trainers"] = json!([5, 9]));
    refused("find_count from cap 41: from above to", &|f| f["find_count"][1]["count"] = json!([5, 3]));
    refused("find_count: up to 6", &|f| f["find_count"][2]["count"] = json!([5, 6]));
    refused("size.trainers: 11, and the save", &|f| f["size"]["trainers"] = json!([5, 11]));
    refused("size.wild_species: 7, and the save", &|f| f["size"]["wild_species"] = json!(7));
    refused("levels.foe: apart: 2, and the save", &|f| f["levels"]["foe"] = json!([0, 2]));
    refused("weights are 1 to 255", &|f| f["looks"][0]["wild"][0]["species"][0]["weight"] = json!(300));
    refused("3 Rolls need 3 rooms", &|f| f["size"]["rooms"] = json!([2, 6]));
    refused("boss.weights: all 0", &|f| {
        f["boss"]["weights"] = json!({"leader": 0, "legendary": 0, "star": 0});
    });
    refused("must start at cap 0", &|f| f["looks"][0]["wild"][0]["from_cap"] = json!(5));
    refused("the caps must rise", &|f| f["looks"][0]["wild"][1]["from_cap"] = json!(41));
    refused("too few species", &|f| {
        f["looks"][0]["wild"][1]["species"].as_array_mut().unwrap().truncate(4);
    });
    refused("nothing at cap 1", &|f| {
        for find in f["finds"].as_array_mut().unwrap() {
            find["from_cap"] = json!(2);
        }
    });
}

#[test]
fn a_retired_entry_is_never_drawn_but_still_known() {
    use duo_rift::{BossId, Caught, Player};
    let mut rules = Rules::built_in().clone();
    let player = Player { badges: 0xFF, cap: 75, rolls: 1, flags: &[], caught: Caught::default() };
    let held =
        (0..).map(|day| rules.open(day, &player).unwrap()).find(|t| t.boss == BossId::Legendary(1)).unwrap();
    rules.boss.legendaries[0].retired = true;
    rules.spots[0].retired = true;
    rules.rooms[0].retired = true;
    for day in 0..5_000 {
        let ticket = rules.open(day, &player).unwrap();
        assert!(ticket.boss != BossId::Legendary(1) && ticket.spot != 1);
        assert!(rules.describe(&ticket).unwrap().rooms.iter().all(|r| r.id != 1));
    }
    assert!(rules.describe(&held).is_ok());
}

/// Each spot is a place of its own: the game knows a tear by its zone (src/code/rift), and what the game sends
/// about a player has no story flags (`Rules::offer`).
#[test]
fn a_spot_is_the_only_one_in_its_zone_and_asks_no_flag() {
    let rules = Rules::built_in();
    let zones: BTreeSet<u16> = rules.spots.iter().map(|spot| spot.zone).collect();
    assert_eq!(zones.len(), rules.spots.len());
    assert!(rules.flags_asked().is_empty());
}
