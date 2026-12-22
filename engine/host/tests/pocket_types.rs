//! The store's type numbers (duo-pocket's `Type`) against the engine's real species data, read
//! through the store's own Pokédex (`GameDex`): review 2b-1, N6. Both sides use the game's order
//! (Normal 0 … Dark 16, then Fairy 17); a test that wrote 12 on both sides couldn't show a shift.
//! Needs `make engine-setup` (the battle data).

use std::sync::Arc;

use duo_engine::Engine;
use duo_engine::party::PartyMon;
use duo_engine_host::host::HostData;
use duo_engine_host::pocket_dex::GameDex;
use duo_pocket::mon::{Dex, MON_BYTES, MonBytes};
use duo_pocket::types::Type;
use duo_reader::mon::PartyBytes;

/// A boxed record of `species` (form 0, level 20).
fn record(species: u16) -> MonBytes {
    let mon = PartyMon { species, level: 20, experience: 8000, ..Default::default() };
    let full = PartyBytes::from_party_mon(0x1234_5678, &mon, 30).encode();
    let mut out = [0u8; MON_BYTES];
    out.copy_from_slice(&full[..MON_BYTES]);
    out
}

#[test]
fn every_type_reads_as_the_store_numbers_it() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let dex = GameDex::new(Some(Arc::clone(&data.lookup)));
    // species whose two types together cover all 18 (one type: both slots the same)
    let cases = [
        (25, [Type::ELECTRIC, Type::ELECTRIC]), // Pikachu
        (1, [Type::GRASS, Type::POISON]),       // Bulbasaur
        (6, [Type::FIRE, Type::FLYING]),        // Charizard
        (94, [Type::GHOST, Type::POISON]),      // Gengar
        (208, [Type::STEEL, Type::GROUND]),     // Steelix
        (248, [Type::ROCK, Type::DARK]),        // Tyranitar
        (149, [Type::DRAGON, Type::FLYING]),    // Dragonite
        (448, [Type::FIGHTING, Type::STEEL]),   // Lucario
        (124, [Type::ICE, Type::PSYCHIC]),      // Jynx
        (131, [Type::WATER, Type::ICE]),        // Lapras
        (519, [Type::NORMAL, Type::FLYING]),    // Pidove
        (49, [Type::BUG, Type::POISON]),        // Venomoth
        (700, [Type::FAIRY, Type::FAIRY]),      // Sylveon
    ];
    let mut seen = [false; Type::COUNT as usize];
    for (species, want) in cases {
        let facts = dex.read(&record(species)).unwrap_or_else(|| panic!("species {species} doesn't read"));
        assert_eq!(facts.types, want, "species {species}");
        for t in want {
            seen[t.0 as usize] = true;
        }
    }
    assert!(seen.iter().all(|&s| s), "every type checked once: {seen:?}");
}
