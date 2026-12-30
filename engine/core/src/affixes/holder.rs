//! What an affix may ask about the Pokémon it is on ([`Holder`]): what it is, what it can still
//! become and what it can learn (`engine/core/data/species_lines.json`, made by tools/engine/species_lines.py), who may
//! have which affix ([`Holder::can_have`]), and **the base stats an affix gives in place of the
//! species' own** ([`Affixes::base_stats`], the Prodigy).
//!
//! The Prodigy keeps nothing but its affix byte. Which last form a Pokémon grows towards and what
//! its base stats are come out of its species, form, gender and Pokémon ID each time they are
//! asked for, so a reload, a trade, a box or a co-op partner's game can't change them.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use super::taught::TaughtMove;
use super::{Affixes, Def, Dice, Param, Ratio, Strength};
use crate::party::Stats;

/// The species' lines and the taught moves, compiled in.
const LINES: &str = include_str!("../../data/species_lines.json");

/// A Pokémon as the affix rules see it. The default (species 0) is a Pokémon nothing is known
/// about: it can't evolve and has no type.
// Rust note: `<'a>` ties the borrowed list to whoever owns it; `Copy` works because every field is a
// number or a borrow, so a Holder is handed around like a number.
#[derive(Debug, Clone, Copy, Default)]
pub struct Holder<'a> {
    pub species: u16,
    pub form: u8,
    /// 0 male, 1 female, 2 none.
    pub gender: u8,
    /// The Pokémon ID: the same for its whole life.
    pub pid: u32,
    /// The game's number of its nature.
    pub nature: u8,
    /// The moves it knows (the game's numbers; 0: an empty slot).
    pub moves: [u16; 4],
    /// Its moves were chosen by hand (a dungeon's strong wild Pokémon): Mew teaches it none.
    pub own_set: bool,
    /// The game's numbers of its types, each once.
    pub own_types: &'a [u8],
}

/// One species of the file.
#[derive(Debug, Deserialize)]
pub(super) struct Line {
    name: String,
    /// Base stats per form in the game's order; one entry when all its forms have the same.
    base: Vec<[u8; 6]>,
    /// The last forms it can reach; empty when it is one.
    #[serde(default)]
    last: Vec<Way>,
    /// Which of the moves "Taught by Mew" can give it could learn anyway ([`super::taught`]).
    pub(super) learns: Vec<u16>,
}

/// A last form a species can reach, with what decides it when the Pokémon can't choose.
#[derive(Debug, Deserialize)]
pub(super) struct Way {
    pub(super) to: u16,
    /// Only this gender becomes it.
    #[serde(default)]
    gender: Option<u8>,
    /// Wurmple: only a Pokémon whose ID the game reads as low (or not) becomes it.
    #[serde(default)]
    pid_low: Option<bool>,
}

/// The whole file.
#[derive(Deserialize)]
pub(super) struct File {
    pub(super) species: HashMap<u16, Line>,
    pub(super) moves: Vec<TaughtMove>,
}

pub(super) fn file() -> &'static File {
    static LIST: OnceLock<File> = OnceLock::new();
    LIST.get_or_init(|| serde_json::from_str(LINES).expect("engine/core/data/species_lines.json is valid"))
}

impl Line {
    /// The base stats of a form (a form without its own entry has the plain form's).
    pub(super) fn base_of(&self, form: u8) -> Option<[u8; 6]> {
        self.base.get(usize::from(form)).or_else(|| self.base.first()).copied()
    }
}

/// The last form a Pokémon grows towards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastForm {
    pub species: u16,
    /// The game's name of the species.
    pub name: &'static str,
    /// Its base stats in the game's order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def): of the
    /// form with this Pokémon's own form number where it has one (a cloak, a size).
    pub base: [u8; 6],
}

/// The game's rule for which cocoon a Wurmple becomes: `true` = Silcoon.
fn pid_is_low(pid: u32) -> bool {
    (pid >> 16) % 10 < 5
}

/// The base stat `part` of the way from `own` to `last`, rounded down. **The one place that says the
/// Prodigy only ever raises a stat** (Playwright, 2026-12-27): one that is lower at the last form stays as
/// it is, so a Scyther keeps its Speed 105, not a Scizor's 65.
pub fn towards(own: u8, last: u8, part: Ratio) -> u8 {
    if last <= own {
        return own;
    }
    let (own, last) = (u64::from(own), u64::from(last));
    // (one fraction of both, so it is rounded once: own × (1 − part) + last × part)
    let value = (own * part.den.saturating_sub(part.num) + last * part.num) / part.den;
    u8::try_from(value).unwrap_or(u8::MAX)
}

/// An affix that does nothing on its Pokémon ([`Holder::idle`]), and whether that can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Idle {
    /// Mew's move waits on the Moves page: the player can put it back.
    ForNow,
    /// A Prodigy that can't evolve any more, or never could (a male Combee).
    ForGood,
}

impl Holder<'_> {
    pub(super) fn line(&self) -> Option<&'static Line> {
        file().species.get(&self.species)
    }

    /// The last forms this Pokémon can still reach (its gender or its ID rules some out).
    pub(super) fn ways(&self) -> impl Iterator<Item = &'static Way> {
        let (gender, low) = (self.gender, pid_is_low(self.pid));
        let last = self.line().map_or(&[][..], |line| &line.last);
        last.iter()
            .filter(move |way| way.gender.is_none_or(|g| g == gender))
            .filter(move |way| way.pid_low.is_none_or(|l| l == low))
    }

    /// Its species' own base stats in its form (game's order). `None`: no species
    /// we know.
    pub fn own_base(&self) -> Option<[u8; 6]> {
        self.line()?.base_of(self.form)
    }

    /// The last form this Pokémon grows towards; `None` when it can't evolve (any more). Several it
    /// could reach (an Eevee): its Pokémon ID picks one, the same at every stage on the way.
    /// **Never change the pick:** it would be another last form for every Pokémon that has one.
    pub fn last_form(&self) -> Option<LastForm> {
        let open: Vec<&Way> = self.ways().collect();
        let pick = Dice::new(u64::from(self.pid)).below(open.len() as u64);
        let to = open.get(pick as usize)?.to;
        let line = file().species.get(&to)?;
        Some(LastForm { species: to, name: &line.name, base: line.base_of(self.form)? })
    }

    /// The affix can do something on this Pokémon: what it takes from it is there. A roll gives no
    /// other; one that is on a Pokémon already (it has reached its last form) says it is idle.
    pub fn can_have(&self, def: &Def) -> bool {
        match def.param {
            None => true,
            Some(Param::OwnType) => !self.own_types.is_empty(),
            Some(Param::LastForm) => self.last_form().is_some(),
            Some(Param::TaughtMove) => self.can_be_taught(def),
        }
    }

    /// Does an affix that is on this Pokémon do nothing? **The one place that says so:** its words
    /// ([`Holder::fill_in`]) and the Startled Heart, which raises none that is idle for good
    /// ([`super::can_rise`]). The other affixes never are: at most they wait for their moment in a battle.
    pub(super) fn idle(&self, def: &Def, on: &Affixes) -> Option<Idle> {
        // Rust note: `then_some` gives `Some(value)` when the condition is true, else `None`.
        match def.param? {
            Param::TaughtMove => (!self.knows_taught(on)).then_some(Idle::ForNow),
            Param::LastForm => self.last_form().is_none().then_some(Idle::ForGood),
            Param::OwnType => None,
        }
    }

    /// The affix's words for this Pokémon: the last form's name put in, or that it does nothing
    /// here; the taught move's name, or that it waits.
    pub(super) fn fill_in(&self, def: &Def, on: &Affixes, mut words: Strength) -> Strength {
        let Some(idle) = &def.idle else { return words };
        let acts = self.idle(def, on).is_none();
        let (word, name) = match def.param {
            Some(Param::TaughtMove) => ("%move%", on.taught_name()),
            _ => ("%last%", self.last_form().map_or("", |last| last.name)),
        };
        if acts {
            words.detail = words.detail.replace(word, name);
        } else {
            words.detail = idle.replace(word, name);
        }
        words.taught = on.taught.filter(|_| def.param == Some(Param::TaughtMove));
        // (a move's name is no number: the plain words have it too)
        if !acts || words.taught.is_some() {
            words.text = Some(words.detail.clone());
        }
        words
    }
}

impl Affixes {
    /// The affix that gives this Pokémon other base stats than its species', and those (game's
    /// order; HP is always the species' own). `None`: it has its species' own. **Every place that
    /// works out a Pokémon's stats asks here:** the battle ([`crate::party::PartyMon::to_battler`])
    /// and the screens ([`super::lasting_stats`]).
    pub fn base_stats(&self, holder: &Holder) -> Option<(&'static Def, [u8; 6])> {
        let (def, grade) = self.graded().find(|(def, _)| def.param == Some(Param::LastForm))?;
        let last = holder.last_form()?;
        let mut base = holder.own_base()?;
        let part = def.number("part", grade, 0)?;
        for (own, last) in base.iter_mut().zip(last.base).skip(1) {
            *own = towards(*own, last, part);
        }
        Some((def, base))
    }
}

/// Six base stats in the game's order as the engine's named ones.
pub(crate) fn named([hp, atk, def, spe, spa, spd]: [u8; 6]) -> Stats {
    let [hp, atk, def, spe, spa, spd] = [hp, atk, def, spe, spa, spd].map(u16::from);
    Stats { hp, atk, def, spa, spd, spe }
}
