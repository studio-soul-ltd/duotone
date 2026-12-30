//! Real saves from before affix grades (0.2.x): every Pokémon in them with affixes has them at the
//! strength it had. A save is somebody's game, so none is in the repository: run it with a folder of
//! them,
//! `DUOTONE_OLD_SAVES=<folder> cargo test -p duo-reader --test old_saves -- --ignored --nocapture`.
//! (That "the strength it had" is that strength is core/tests/affixes_before.rs's proof.)

use std::path::{Path, PathBuf};

use duo_engine::affixes::BattlerId;
use duo_engine::party::PartyMon;
use duo_reader::mon::{BOX_SIZE, PARTY_SIZE, PartyBytes};

/// Every `.sav` file in the folder and the folders in it.
fn saves(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap_or_else(|e| panic!("{}: {e}", folder.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            saves(&path, out);
        } else if path.extension().is_some_and(|x| x == "sav") {
            out.push(path);
        }
    }
}

/// The Pokémon in a save's 24 boxes (0x1000 bytes each from 0x400, 30 records) and its party.
fn pokemon(save: &[u8]) -> Vec<PartyMon> {
    let boxes = (0..24).flat_map(|b| (0..30).map(move |k| (0x400 + b * 0x1000 + k * BOX_SIZE, BOX_SIZE)));
    let party = (0..6).map(|k| (0x18E08 + k * PARTY_SIZE, PARTY_SIZE));
    boxes
        .chain(party)
        .filter_map(|(at, len)| PartyBytes::decode_record(save.get(at..at + len)?).ok())
        .map(|(record, _)| record.to_party_mon())
        .filter(|mon| mon.species != 0)
        .collect()
}

#[test]
#[ignore = "needs DUOTONE_OLD_SAVES, a folder of 0.2.x saves (never in the repository)"]
fn a_save_from_before_grades_reads_at_the_strength_it_had() {
    let folder = std::env::var("DUOTONE_OLD_SAVES").expect("DUOTONE_OLD_SAVES=<folder of 0.2.x saves>");
    let mut files = Vec::new();
    saves(Path::new(&folder), &mut files);
    let mut checked = 0;
    for file in &files {
        for mon in pokemon(&std::fs::read(file).unwrap()) {
            let (affixes, evs) = (&mon.affixes, mon.evs);
            assert!(affixes.grades.iter().all(|&g| g == 0), "{}: a grade in an old save", file.display());
            for (def, grade) in affixes.graded() {
                assert_eq!(grade, def.was, "{}", def.key);
                // battler is told the name 0.2.x told it: the rule the proof holds to 0.2.6's
                assert_eq!(BattlerId::of(def, grade, 0).to_string(), format!("affix{}", def.key));
                // and its own EVs only add to that
                for number in def.strength(grade, Some(&evs)).numbers {
                    let (own, now, most) = (number.grade.as_f64(), number.now.as_f64(), number.most.as_f64());
                    assert!((now - own) * (most - own) >= 0.0, "{} got weaker: {own} -> {now}", def.key);
                }
                checked += 1;
            }
        }
    }
    println!("{} saves, {checked} affixes read at the strength they had", files.len());
    assert!(checked > 0, "no Pokémon with affixes in {folder}");
}
