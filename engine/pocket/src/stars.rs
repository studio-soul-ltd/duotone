//! How good a Pokémon is at a task: 0 to 4 stars (docs/POCKET_DIMENSION.md section 3; grill G4;
//! the fit piece's D1c).
//!
//! - **0:** it doesn't fit the task (none of its types fit). It may still do it, slowly (F1, D1,
//!   D6): a machine or a node at its `rate_worked`, a clearing at half a one-star's speed;
//! - **1** for a fitting type;
//! - **+1** fully evolved (or a species that doesn't evolve);
//! - **+1** it knows one of the task's moves (Cut for trees, Rock Smash for rocks …);
//! - **+1** its rarity is Gifted or better.
//!
//! The stars are worked out from their [`Reasons`] ([`reasons`]), so what Recommend says about a
//! Pokémon and how fast it works can't drift apart.
//!
//! Level and IVs count for nothing: the island is where the Pokémon you *don't* battle with
//! matter. A clearing takes its seconds divided by the stars ([`seconds_for`]).

use crate::mon::MonFacts;
use crate::types::Type;

/// The most stars.
pub const STARS_MAX: u8 = 4;
/// Rarity from which a Pokémon earns its rarity star (the record's: 0 plain, 1 Trained, 2 Gifted,
/// 3 Champion, 4 Legendary).
pub const RARITY_STAR_FROM: u8 = 2;

/// Work units a clearing's one-star second is (F1): a Pokémon that doesn't fit does 1 a second,
/// half a one-star's 2, so whole numbers keep the half exact. A clearing needs its seconds × this
/// ([`clearing_units`]); a worker does [`clearing_rate`] a second.
pub const CLEARING_UNITS_PER_STAR: u32 = 2;

/// Why a Pokémon has its stars for a task (D1c: Recommend shows them). Each is counted whether
/// it fits or not, so the card can say "knows Cut, but isn't the right type"; only a Pokémon
/// that [`fits`](Reasons::fits) has stars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reasons {
    /// One of its types is one of the task's.
    pub fits: bool,
    /// Fully evolved (or a species that doesn't evolve).
    pub evolved: bool,
    /// The first of the task's moves (in the task's order) it knows (the game's move number), if
    /// any.
    pub knows: Option<u16>,
    /// Gifted or rarer.
    pub rare: bool,
}

impl Reasons {
    /// The stars they make: 0 when it doesn't fit, else 1 and one for each other reason.
    pub fn stars(self) -> u8 {
        if !self.fits {
            return 0;
        }
        1 + u8::from(self.evolved) + u8::from(self.knows.is_some()) + u8::from(self.rare)
    }
}

/// Why this Pokémon is good at a task whose types are `fitting` and whose helping moves are
/// `moves`.
pub fn reasons(facts: &MonFacts, fitting: &[Type], moves: &[u16]) -> Reasons {
    Reasons {
        fits: facts.types.iter().any(|t| fitting.contains(t)),
        evolved: facts.fully_evolved,
        knows: moves.iter().copied().find(|m| *m != 0 && facts.moves.contains(m)),
        rare: facts.rarity >= RARITY_STAR_FROM,
    }
}

/// A task's stars for this Pokémon: 0 when none of its types is in `fitting`.
pub fn stars(facts: &MonFacts, fitting: &[Type], moves: &[u16]) -> u8 {
    reasons(facts, fitting, moves).stars()
}

/// A clearing's work units a second with `stars` (F1): [`CLEARING_UNITS_PER_STAR`] a star, and
/// 1 for a Pokémon that doesn't fit (half a one-star's speed).
pub fn clearing_rate(stars: u8) -> u32 {
    match stars {
        0 => 1,
        s => CLEARING_UNITS_PER_STAR * u32::from(s.min(STARS_MAX)),
    }
}

/// The work units a clearing of `seconds` (a one-star Pokémon's time) needs.
pub fn clearing_units(seconds: u32) -> u32 {
    seconds.saturating_mul(CLEARING_UNITS_PER_STAR)
}

/// Island seconds a clearing of `seconds` (a one-star Pokémon's time) takes with `stars` (at
/// least 1 second): ÷ the stars, and twice a one-star's time for a Pokémon that doesn't fit (F1,
/// F3: a 15 s tree is 30, 15, 7.5, 5, 3.75 s rounded up).
pub fn seconds_for(seconds: u32, stars: u8) -> u32 {
    clearing_units(seconds).div_ceil(clearing_rate(stars)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(types: [Type; 2], moves: [u16; 4], fully_evolved: bool, rarity: u8) -> MonFacts {
        MonFacts {
            species: 1,
            form: 0,
            types,
            base_exp: 64,
            level: 10,
            exp: 1000,
            banked: 0,
            evs: [0; 6],
            moves,
            fully_evolved,
            rarity,
            ability: 0,
        }
    }

    const TREES: [Type; 2] = [Type::GRASS, Type::FIRE];

    #[test]
    fn stars_add_up_as_section_3_says() {
        let grass = [Type::GRASS, Type::GRASS];
        assert_eq!(
            stars(&mon([Type::WATER, Type::WATER], [15, 0, 0, 0], true, 4), &TREES, &[15]),
            0,
            "wrong type"
        );
        assert_eq!(stars(&mon(grass, [0; 4], false, 0), &TREES, &[15]), 1);
        assert_eq!(stars(&mon(grass, [0; 4], true, 0), &TREES, &[15]), 2, "fully evolved");
        assert_eq!(stars(&mon(grass, [33, 15, 0, 0], false, 0), &TREES, &[15]), 2, "knows Cut");
        assert_eq!(stars(&mon(grass, [0; 4], false, 1), &TREES, &[15]), 1, "Trained isn't enough");
        assert_eq!(stars(&mon(grass, [0; 4], false, 2), &TREES, &[15]), 2, "Gifted");
        assert_eq!(
            stars(&mon([Type::WATER, Type::FIRE], [15, 0, 0, 0], true, 3), &TREES, &[15]),
            4,
            "either type"
        );
    }

    #[test]
    fn an_empty_move_slot_never_counts() {
        assert_eq!(stars(&mon([Type::GRASS; 2], [0; 4], false, 0), &TREES, &[0]), 1);
    }

    #[test]
    fn more_stars_are_quicker_and_one_that_doesnt_fit_takes_twice_a_one_stars_time() {
        assert_eq!(seconds_for(15, 0), 30, "F1: half a one-star's speed");
        assert_eq!(seconds_for(15, 1), 15);
        assert_eq!(seconds_for(15, 2), 8, "7.5 rounded up");
        assert_eq!(seconds_for(15, 4), 4, "3.75 rounded up");
        assert_eq!(seconds_for(180, 4), 45);
        assert_eq!(seconds_for(1, 4), 1, "never 0");
    }

    #[test]
    fn the_reasons_make_the_stars() {
        let (grass, water) = ([Type::GRASS, Type::GRASS], [Type::WATER, Type::WATER]);
        let (cut, razor_leaf) = (15, 75);
        // water with every other reason: it doesn't fit, so none count
        let r = reasons(&mon(water, [cut, 0, 0, 0], true, 4), &TREES, &[cut]);
        assert_eq!(r, Reasons { fits: false, evolved: true, knows: Some(cut), rare: true });
        assert_eq!(r.stars(), 0);
        // grass and nothing else: one
        let r = reasons(&mon(grass, [33, 0, 0, 0], false, 1), &TREES, &[cut]);
        assert_eq!(r, Reasons { fits: true, evolved: false, knows: None, rare: false });
        assert_eq!(r.stars(), 1);
        // grass, fully evolved, knows Cut, Gifted: all four
        let r = reasons(&mon(grass, [cut, 0, 0, 0], true, 2), &TREES, &[cut]);
        assert_eq!(r, Reasons { fits: true, evolved: true, knows: Some(cut), rare: true });
        assert_eq!(r.stars(), 4);
        // two of the task's moves known: the task's first is named, whatever its own order
        let r = reasons(&mon(grass, [razor_leaf, cut, 0, 0], false, 0), &TREES, &[cut, razor_leaf]);
        assert_eq!(r.knows, Some(cut));
        assert_eq!(r.stars(), 2, "a move is one star however many it knows");
        assert_eq!(stars(&mon(grass, [razor_leaf, cut, 0, 0], false, 0), &TREES, &[cut, razor_leaf]), 2);
    }
}
