//! "Taught by Mew": one move its species can't learn. **Which move, and what happens to the four
//! move slots when the affix comes or goes, is decided here** and nowhere else.
//!
//! - The moves and their grades: `src/taught_moves.json` (Playwright's list). What each species can learn
//!   anyway: `engine/core/data/species_lines.json` (tools/engine/species_lines.py makes it).
//! - The pick is rolled once, with the affix ([`Holder::teach`]), and its number is kept in the
//!   Pokémon's record beside the affixes ([`super::bytes`]). So a reload, a trade, an evolution or a
//!   longer list never changes it.
//! - [`Step`] is what the change does to the moves: **at most one slot changes, and no move of the
//!   player's own ever goes** without their choice. An affix item gives the move only into a free
//!   slot (or the old Mew move's); with four moves it waits on the Moves page. A wild Pokémon was
//!   nobody's yet: its oldest move makes room, one the Moves page can give back.

use super::holder::{Line, file};
use super::{Affixes, Def, Dice, Holder, Param};
use crate::party::MoveSlot;

use serde::Deserialize;

/// What a move of the list does with the user's stats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MoveKind {
    Physical,
    Special,
    Status,
}

/// One move of the list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TaughtMove {
    /// The game's number.
    pub id: u16,
    pub name: String,
    /// The affix's grade that gives it (1–3).
    pub grade: u8,
    pub kind: MoveKind,
    /// Its full PP, with no PP Ups.
    pub pp: u8,
}

/// The list, in the file's order.
pub fn moves() -> &'static [TaughtMove] {
    &file().moves
}

/// A move of the list by its number (`None`: it isn't in it, or was taken off it).
pub fn move_of(id: u16) -> Option<&'static TaughtMove> {
    moves().iter().find(|m| m.id == id)
}

/// How many moves a Pokémon can know.
const SLOTS: usize = 4;

/// What a gained or lost affix does to a Pokémon's moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The four moves stay as they are.
    Keep,
    /// `learned` goes into `slot` with its full PP; `gone` is the move that was there.
    Put { slot: u8, learned: u16, gone: Option<u16> },
    /// The move in `slot` goes; the ones after it move up.
    Forget { slot: u8, gone: u16 },
    /// It has four moves already: `learned` waits on the Moves page.
    Wait { learned: u16 },
}

/// Whose moves are changed ([`Step::of`]).
pub enum Whose<'a> {
    /// The player's Pokémon, an affix item: no move of its own goes.
    Players,
    /// A wild one's roll. The question says whether a move is an attack: its only one stays.
    Wild(&'a dyn Fn(u16) -> bool),
}

impl Step {
    /// What happens to `known` when the taught move goes from `before` to `after` (`None`: no such
    /// affix).
    pub fn of(known: &[MoveSlot], before: Option<u16>, after: Option<u16>, whose: &Whose) -> Step {
        let place = |id: u16| known.iter().position(|m| m.id == id).map(|n| n as u8);
        let old = before.filter(|_| before != after).and_then(|id| Some((place(id)?, id)));
        match (after.filter(|&id| place(id).is_none()), old) {
            (None, None) => Step::Keep,
            (None, Some((slot, gone))) => Step::Forget { slot, gone },
            (Some(learned), Some((slot, gone))) => Step::Put { slot, learned, gone: Some(gone) },
            // (the same affix, its move put away by the player: that is theirs to decide)
            (Some(_), None) if before == after => Step::Keep,
            (Some(learned), None) if known.len() < SLOTS => {
                Step::Put { slot: known.len() as u8, learned, gone: None }
            }
            (Some(learned), None) => match whose {
                Whose::Players => Step::Wait { learned },
                Whose::Wild(is_attack) => {
                    let attacks = known.iter().filter(|m| is_attack(m.id)).count();
                    // (the oldest: a wild Pokémon's moves are in the order it learned them)
                    let oldest = known.iter().position(|m| attacks != 1 || !is_attack(m.id)).unwrap_or(0);
                    Step::Put { slot: oldest as u8, learned, gone: Some(known[oldest].id) }
                }
            },
        }
    }

    /// `known` after it.
    pub fn apply(self, known: &mut Vec<MoveSlot>) {
        match self {
            Step::Keep | Step::Wait { .. } => {}
            Step::Forget { slot, .. } => {
                known.remove(usize::from(slot));
            }
            Step::Put { slot, learned, .. } => {
                let new = MoveSlot { id: learned, pp: move_of(learned).map_or(5, |m| m.pp), pp_ups: 0 };
                match known.get_mut(usize::from(slot)) {
                    Some(at) => *at = new,
                    None => known.push(new),
                }
            }
        }
    }
}

/// Its better attacking stat ([`Holder::attacks_with`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attacks {
    Physically,
    Specially,
    /// Both stats are the same: moves of both kinds.
    Either,
}

impl Attacks {
    fn of(base: [u8; 6], nature: u8) -> Attacks {
        // a nature raises one of Attack, Defense, Speed, Sp. Atk, Sp. Def by a tenth and lowers one
        // (`nature / 5`, `nature % 5`; the same one: neither)
        let (up, down) = (nature / 5 % 5, nature % 5);
        let with_nature = |base: u8, stat: u8| {
            let tenths = 10 + u16::from(up == stat) - u16::from(down == stat);
            u16::from(base) * tenths
        };
        match with_nature(base[1], 0).cmp(&with_nature(base[4], 3)) {
            std::cmp::Ordering::Greater => Attacks::Physically,
            std::cmp::Ordering::Less => Attacks::Specially,
            std::cmp::Ordering::Equal => Attacks::Either,
        }
    }

    fn fits(self, kind: MoveKind) -> bool {
        match kind {
            MoveKind::Status => true,
            MoveKind::Physical => self != Attacks::Specially,
            MoveKind::Special => self != Attacks::Physically,
        }
    }
}

impl Holder<'_> {
    /// The attacking stat it is better with, its nature counted: at the last forms it can reach
    /// when they agree (a Ralts that grows into a Gardevoir), else as it is now.
    fn attacks_with(&self, line: &Line) -> Attacks {
        let mut last = self.ways().filter_map(|way| {
            let base = file().species.get(&way.to)?.base_of(self.form)?;
            Some(Attacks::of(base, self.nature))
        });
        let now = || line.base_of(self.form).map_or(Attacks::Either, |base| Attacks::of(base, self.nature));
        match last.next() {
            Some(first) if last.all(|other| other == first) => first,
            _ => now(),
        }
    }

    /// The moves a grade can teach it: of the list, for its better attacking stat or a status
    /// move, none its species can learn anyway, none it knows.
    fn teachable(&self, grade: u8) -> Vec<&'static TaughtMove> {
        let Some(line) = self.line() else { return Vec::new() };
        let attacks = self.attacks_with(line);
        moves()
            .iter()
            .filter(|m| m.grade == grade && attacks.fits(m.kind))
            .filter(|m| !line.learns.contains(&m.id) && !self.moves.contains(&m.id))
            .collect()
    }

    /// Every grade has a move for it, so whichever is rolled can be given.
    pub(super) fn can_be_taught(&self, def: &Def) -> bool {
        !self.own_set && (1..=def.grades).all(|grade| !self.teachable(grade).is_empty())
    }

    /// **The one place a taught move is picked.**
    pub(super) fn teach(&self, grade: u8, dice: &mut Dice) -> Option<u16> {
        let pool = self.teachable(grade);
        pool.get(dice.below(pool.len() as u64) as usize).map(|m| m.id)
    }

    /// The taught move is one of the four it knows (else it waits on the Moves page).
    pub(super) fn knows_taught(&self, on: &Affixes) -> bool {
        on.taught.is_none_or(|id| self.moves.contains(&id))
    }
}

impl Affixes {
    /// The move "Taught by Mew" gave it, while it has the affix (`None`: no such affix; or a set
    /// made by hand that names no move).
    pub fn taught_move(&self) -> Option<u16> {
        self.taught.filter(|_| self.graded().any(|(def, _)| def.param == Some(Param::TaughtMove)))
    }

    /// Its name for the affix's words.
    pub(super) fn taught_name(&self) -> &'static str {
        // (a move taken off the list keeps its Pokémon: only its name isn't known here)
        self.taught.and_then(move_of).map_or("Mew's move", |m| &m.name)
    }
}
