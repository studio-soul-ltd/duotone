//! The Pocket Dimension's [`Dex`] for real Pokémon: what the store's rules ask about a stored
//! record, answered from the record itself (decoded by the game data reader) and the engine's
//! species data ([`Lookup`]: types, base EXP, growth curves). docs/POCKET_DIMENSION.md "Built:
//! the game side".
//!
//! The rules (`duo-pocket`) keep each Pokémon as the game's 136-byte boxed record and never
//! decode it themselves (engine/pocket/src/mon.rs); this is the one place that does, so the
//! store, the island's work and the app's screens all read a record the same way.
//!
//! A boxed record has no level of its own (the game works it out from the EXP when the Pokémon
//! goes back to a party), so `read` gives the level the EXP reaches and `write` stores only the
//! EXP, the bank and the EVs.

use std::sync::Arc;

use duo_pocket::mon::{Dex, MON_BYTES, MonBytes, MonFacts};
use duo_pocket::types::Type;
use duo_reader::mon::{BANK_UNIT, PartyBytes, whole_bank_units};

use crate::lookup::Lookup;

// The block of a decoded record (duo_reader::mon::PartyBytes::blocks) and the fields read here.
const A: usize = 0;
/// Block A +0x08: the EXP (u32).
const EXP: usize = 0x08;
/// Block A +0x10: the six EVs, in the game's order.
const EVS: usize = 0x10;
/// Block B: the four moves (u16 each) at +0.
const B: usize = 1;

/// The real Pokédex: records decoded by the game data reader, species data from the engine.
///
/// `lookup` is `None` while the engine's data is still loading (the app loads it in the
/// background at start): a record then doesn't read (`read` gives `None`), which the rules
/// treat as "don't know": a newcomer still goes into the store, into any place with room.
#[derive(Debug, Clone, Default)]
pub struct GameDex {
    lookup: Option<Arc<Lookup>>,
}

impl GameDex {
    pub fn new(lookup: Option<Arc<Lookup>>) -> GameDex {
        GameDex { lookup }
    }
}

impl Dex for GameDex {
    fn read(&self, mon: &MonBytes) -> Option<MonFacts> {
        let lookup = self.lookup.as_ref()?;
        let (p, _) = PartyBytes::decode_record(mon).ok()?;
        let species = p.species();
        if species == 0 {
            return None;
        }
        let form = p.form();
        let data = lookup.form_of(species, form)?;
        let exp = u32::from_le_bytes(p.blocks[A][EXP..EXP + 4].try_into().ok()?);
        let mut evs = [0u8; 6];
        evs.copy_from_slice(&p.blocks[A][EVS..EVS + 6]);
        Some(MonFacts {
            species,
            form,
            types: [Type(data.types[0]), Type(data.types[1])],
            base_exp: data.base_exp,
            level: lookup.level_from_exp(species, form, exp),
            exp,
            banked: p.banked_exp(),
            evs,
            moves: std::array::from_fn(|k| u16::from_le_bytes([p.blocks[B][2 * k], p.blocks[B][2 * k + 1]])),
            fully_evolved: data.fully_evolved,
            rarity: p.affixes().rarity,
            ability: p.ability(),
        })
    }

    fn write(&self, mon: &mut MonBytes, facts: &MonFacts) {
        // Rust note: `let ... else` leaves early when the pattern doesn't match: a record that
        // doesn't decode is left exactly as it was.
        let Ok((mut p, _)) = PartyBytes::decode_record(mon) else { return };
        p.blocks[A][EXP..EXP + 4].copy_from_slice(&facts.exp.to_le_bytes());
        p.blocks[A][EVS..EVS + 6].copy_from_slice(&facts.evs);
        // whole units: the store keeps the rest (duo_pocket's `bank_rest`), so rounding up
        // would pay it twice
        p.set_bank_units(whole_bank_units(facts.banked));
        mon.copy_from_slice(&p.encode()[..MON_BYTES]);
    }

    fn exp_at(&self, species: u16, form: u8, level: u8) -> u32 {
        match &self.lookup {
            Some(l) => l.exp_at(species, form, level),
            None => u32::from(level.min(100)).pow(3), // Medium Fast, as Lookup's own fallback
        }
    }

    fn bank_unit(&self) -> u32 {
        BANK_UNIT
    }

    fn ready(&self) -> bool {
        self.lookup.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lookup::FormData;
    use duo_engine::affixes::Affixes;
    use duo_engine::party::{MoveSlot, PartyMon, Stats};

    /// A lookup that knows one species (Pikachu, Electric, base EXP 112, Medium Fast).
    fn lookup() -> Arc<Lookup> {
        let mut l = Lookup::default();
        l.form_data.insert((25, 0), FormData { types: [12, 12], base_exp: 112, ..Default::default() });
        l.form_data.insert(
            (26, 0),
            FormData { types: [12, 12], base_exp: 218, fully_evolved: true, ..Default::default() },
        );
        Arc::new(l)
    }

    /// A boxed record of a level-`level` Pikachu (Medium Fast: level³ EXP).
    fn pikachu(level: u8) -> MonBytes {
        let mon = PartyMon {
            species: 25,
            level,
            experience: u32::from(level).pow(3),
            evs: Stats { hp: 4, atk: 0, def: 0, spe: 252, spa: 0, spd: 0 },
            ..Default::default()
        };
        let full = PartyBytes::from_party_mon(0x1234_5678, &mon, 30).encode();
        let mut out = [0u8; MON_BYTES];
        out.copy_from_slice(&full[..MON_BYTES]);
        out
    }

    #[test]
    fn a_record_reads_with_its_species_data() {
        let dex = GameDex::new(Some(lookup()));
        let f = dex.read(&pikachu(20)).unwrap();
        assert_eq!((f.species, f.form, f.types, f.base_exp), (25, 0, [Type::ELECTRIC; 2], 112));
        assert_eq!((f.level, f.exp, f.banked), (20, 8000, 0));
        assert_eq!(f.evs, [4, 0, 0, 252, 0, 0]);
    }

    #[test]
    fn moves_evolution_and_rarity_read_for_the_islands_stars() {
        let dex = GameDex::new(Some(lookup()));
        let f = dex.read(&pikachu(20)).unwrap();
        assert_eq!((f.moves, f.fully_evolved, f.rarity), ([0; 4], false, 0));
        let mon = PartyMon {
            species: 26,
            level: 30,
            experience: 27_000,
            moves: vec![MoveSlot { id: 85, pp: 15, pp_ups: 0 }, MoveSlot { id: 249, pp: 15, pp_ups: 0 }],
            affixes: Affixes { rarity: 2, ..Default::default() },
            ..Default::default()
        };
        let full = PartyBytes::from_party_mon(0x1234_5678, &mon, 30).encode();
        let mut raichu = [0u8; MON_BYTES];
        raichu.copy_from_slice(&full[..MON_BYTES]);
        let f = dex.read(&raichu).unwrap();
        assert_eq!((f.moves, f.fully_evolved, f.rarity), ([85, 249, 0, 0], true, 2));
    }

    #[test]
    fn written_work_reads_back_and_keeps_the_record_whole() {
        let dex = GameDex::new(Some(lookup()));
        let mut mon = pikachu(20);
        let mut f = dex.read(&mon).unwrap();
        f.exp = 9261; // level 21
        f.banked = 640;
        f.evs[2] = 8;
        dex.write(&mut mon, &f);
        let back = dex.read(&mon).unwrap();
        assert_eq!((back.level, back.exp, back.banked, back.evs[2]), (21, 9261, 640, 8));
        assert!(PartyBytes::decode_record(&mon).is_ok(), "the checksum is right again");
    }

    #[test]
    fn the_bank_is_written_in_whole_units_so_the_stores_rest_is_never_paid_twice() {
        // the store keeps `banked % 32` beside the record and adds it back on the next read
        // (duo_pocket's work.rs write_back): a write that rounded up would grow the bank by 32
        // each time
        let dex = GameDex::new(Some(lookup()));
        for rest in [15, 16, 20, 31] {
            let mut mon = pikachu(20);
            for _ in 0..3 {
                let mut f = dex.read(&mon).unwrap();
                f.banked = 640.max(f.banked) + rest;
                dex.write(&mut mon, &f);
                assert_eq!(dex.read(&mon).unwrap().banked, 640, "rest {rest}");
            }
        }
    }

    #[test]
    fn without_the_engines_data_nothing_reads_and_nothing_breaks() {
        let dex = GameDex::new(None);
        assert_eq!(dex.read(&pikachu(5)), None);
        assert_eq!(dex.exp_at(25, 0, 10), 1000);
        // a record that isn't a Pokémon: not read, never written
        let dex = GameDex::new(Some(lookup()));
        let mut junk = [0xAB; MON_BYTES];
        assert_eq!(dex.read(&junk), None);
        dex.write(&mut junk, &dex.read(&pikachu(5)).unwrap());
        assert_eq!(junk, [0xAB; MON_BYTES]);
    }
}
