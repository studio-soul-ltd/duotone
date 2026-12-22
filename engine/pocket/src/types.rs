//! Types, stats and which jobs and places each type fits (docs/POCKET_DIMENSION.md Q6, Q24, Q24d).
//!
//! **Any Pokémon can do any job** (Q24); a fitting type is better at it: faster at the ordinary
//! jobs ([`FIT_SPEED`]), more EVs at a stat machine ([`FIT_EV_FACTOR`]). A two-type Pokémon fits
//! if either of its types does.

/// A fitting worker does an ordinary job (farm, mine, bench) this many times as fast.
/// **Open for Playwright** (Q24 says "much better"; ×2 matches the machines' ×2 EVs).
pub const FIT_SPEED: u32 = 2;
/// A fitting worker gains this many times the EVs at a stat machine (Q24b).
pub const FIT_EV_FACTOR: u16 = 2;

/// A Pokémon type, by the game's number (`src/types.json`: Normal 0 … Dark 16, Fairy 17).
///
/// Rust note: a *tuple struct* (`struct Type(pub u8)`) wraps one value in a name of its own, so a
/// type can't be passed where, say, a level is wanted. `#[derive(...)]` asks the compiler to
/// write the everyday abilities for us: copy it, compare it, print it with `{:?}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Type(pub u8);

impl Type {
    pub const NORMAL: Type = Type(0);
    pub const FIGHTING: Type = Type(1);
    pub const FLYING: Type = Type(2);
    pub const POISON: Type = Type(3);
    pub const GROUND: Type = Type(4);
    pub const ROCK: Type = Type(5);
    pub const BUG: Type = Type(6);
    pub const GHOST: Type = Type(7);
    pub const STEEL: Type = Type(8);
    pub const FIRE: Type = Type(9);
    pub const WATER: Type = Type(10);
    pub const GRASS: Type = Type(11);
    pub const ELECTRIC: Type = Type(12);
    pub const PSYCHIC: Type = Type(13);
    pub const ICE: Type = Type(14);
    pub const DRAGON: Type = Type(15);
    pub const DARK: Type = Type(16);
    pub const FAIRY: Type = Type(17);
    /// How many types there are.
    pub const COUNT: u8 = 18;

    /// Every type's English name, by its number (`src/types.json`'s order: duo-pocket-data's
    /// test checks the two agree). The one list of them on the island's side (catalog review
    /// finding 6); the battle data's 17 (engine/ondevice, the game's own T lines, no Fairy) are
    /// the game's text, not ours.
    pub const NAMES: [&'static str; Type::COUNT as usize] = [
        "Normal", "Fighting", "Flying", "Poison", "Ground", "Rock", "Bug", "Ghost", "Steel", "Fire", "Water",
        "Grass", "Electric", "Psychic", "Ice", "Dragon", "Dark", "Fairy",
    ];

    /// The type with this English name ([`Type::NAMES`]), if there is one.
    pub fn from_name(name: &str) -> Option<Type> {
        Type::NAMES.iter().position(|&n| n == name).map(|i| Type(i as u8))
    }
}

/// One of the six stats, in the game's EV order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def):
/// [`Stat::index`] is the place in a Pokémon's `evs`.
///
/// Rust note: an `enum` lists every value a thing can have; `#[repr(u8)]` stores each as a byte
/// with the number written after `=`, which is the number the store's file keeps (never change
/// them).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Stat {
    Hp = 0,
    Attack = 1,
    Defense = 2,
    Speed = 3,
    SpAtk = 4,
    SpDef = 5,
}

impl Stat {
    pub const ALL: [Stat; 6] = [Stat::Hp, Stat::Attack, Stat::Defense, Stat::Speed, Stat::SpAtk, Stat::SpDef];

    /// Its place in the game's EV order.
    pub fn index(self) -> usize {
        self as usize
    }

    /// The stat stored as this number (the file's byte).
    pub fn from_id(id: u8) -> Option<Stat> {
        Stat::ALL.get(usize::from(id)).copied()
    }

    /// The two types that fit this stat's machine (Q24d; each type fits one machine at most).
    pub fn fitting(self) -> &'static [Type] {
        // Rust note: `&[A, B]` written from constants lives for the whole program (`'static`),
        // so a function can hand back a borrowed list without keeping it anywhere.
        match self {
            Stat::Hp => &[Type::NORMAL, Type::WATER],
            Stat::Attack => &[Type::FIGHTING, Type::DRAGON],
            Stat::Defense => &[Type::STEEL, Type::ROCK],
            Stat::SpAtk => &[Type::PSYCHIC, Type::FIRE],
            Stat::SpDef => &[Type::FAIRY, Type::GHOST],
            Stat::Speed => &[Type::ELECTRIC, Type::FLYING],
        }
    }
}

/// The ordinary jobs of the first update (7.2 row 4) and the stat machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Job {
    Farm,
    Bench,
    Machine(Stat),
}

impl Job {
    /// The types that fit this job. The ordinary jobs follow §3's table (Grow + Water → the
    /// farm, Build / Smelt / Brew → the bench). The station mine (Dig, and Dark so that every
    /// type was best somewhere: Q24d) is retired (the ore piece, F12): Ground, Rock, Steel and
    /// Dark (F17, Playwright) work the ore stones and the Mine now.
    pub fn fitting(self) -> &'static [Type] {
        match self {
            Job::Farm => &[Type::GRASS, Type::BUG, Type::FAIRY, Type::WATER, Type::ICE],
            Job::Bench => &[
                Type::FIGHTING,
                Type::NORMAL,
                Type::FIRE,
                Type::DRAGON,
                Type::POISON,
                Type::PSYCHIC,
                Type::GHOST,
            ],
            Job::Machine(stat) => stat.fitting(),
        }
    }

    /// A Pokémon with these types fits the job (either type is enough).
    pub fn fits(self, types: [Type; 2]) -> bool {
        // Rust note: `iter().any(|t| …)` asks "is this true of at least one?"; `|t| …` is a
        // *closure*, a small unnamed function.
        types.iter().any(|t| self.fitting().contains(t))
    }
}

/// What kind of place a box is (Q5). Only the meadow is in the first update; the number is the
/// file's byte (append-only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PlaceKind {
    Meadow = 0,
}

impl PlaceKind {
    pub fn from_id(id: u8) -> Option<PlaceKind> {
        match id {
            0 => Some(PlaceKind::Meadow),
            _ => None,
        }
    }

    /// The name the C API uses (`duo_pocket_view`'s places; the app shows its own words).
    pub fn key(self) -> &'static str {
        match self {
            PlaceKind::Meadow => "meadow",
        }
    }

    /// The types at home here: they grow happier living in it (Q6). **Open for Playwright.**
    pub fn fitting(self) -> &'static [Type] {
        match self {
            PlaceKind::Meadow => &[Type::NORMAL, Type::GRASS, Type::BUG, Type::FAIRY],
        }
    }

    pub fn fits(self, types: [Type; 2]) -> bool {
        types.iter().any(|t| self.fitting().contains(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_type_fits_one_machine_at_most() {
        for t in 0..Type::COUNT {
            let machines = Stat::ALL.iter().filter(|s| s.fitting().contains(&Type(t))).count();
            assert!(machines <= 1, "type {t} fits {machines} machines");
        }
    }

    #[test]
    fn every_type_is_best_somewhere() {
        // (the stations, and the land's and the factory's work: Dark at the ore stones and the
        // Mine since the station mine retired, F12, F17)
        let c = crate::Catalog::stand_in();
        let jobs = [Job::Farm, Job::Bench];
        for t in 0..Type::COUNT {
            let ty = Type(t);
            let somewhere = jobs.iter().any(|j| j.fits([ty, ty]))
                || Stat::ALL.iter().any(|s| s.fitting().contains(&ty))
                || c.machines.iter().any(|m| {
                    m.works().is_some_and(|w| w.fitting.contains(&ty))
                        || m.plant().is_some_and(|p| p.pickers.contains(&ty))
                })
                || c.clearing.iter().any(|r| r.fitting.contains(&ty))
                || c.carry.fitting.contains(&ty);
            assert!(somewhere, "type {t} fits nothing");
        }
    }

    #[test]
    fn the_six_with_no_machine_are_q24ds() {
        let none: Vec<u8> =
            (0..Type::COUNT).filter(|&t| !Stat::ALL.iter().any(|s| s.fitting().contains(&Type(t)))).collect();
        let q24d = [Type::GRASS, Type::BUG, Type::ICE, Type::POISON, Type::GROUND, Type::DARK];
        let mut want: Vec<u8> = q24d.iter().map(|t| t.0).collect();
        want.sort_unstable();
        assert_eq!(none, want);
    }

    #[test]
    fn either_type_is_enough() {
        assert!(Job::Farm.fits([Type::FLYING, Type::GRASS]));
        assert!(!Job::Farm.fits([Type::FLYING, Type::NORMAL]));
    }
}
