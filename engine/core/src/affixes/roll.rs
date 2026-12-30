//! Rolling affixes: a wild Pokémon's set ([`roll_with`], [`roll_set`]) and what the currency
//! items do to a set a Pokémon has ([`Table::reroll_one`], [`Table::add_one`], [`Table::remove_one`],
//! [`Table::raise`], [`Table::raise_grade`], [`Table::put`];
//! [`crate::currency`] says when each may be used). The same dice, the same result.
//!
//! **Two things are rolled, each in one place:** which affix ([`pick`]) and its grade
//! ([`roll_grade`], by the rarity's odds). An affix that stays on a Pokémon keeps its grade; only
//! a new one gets a roll, at the odds of the rarity the Pokémon has afterwards. One job changes a grade
//! without a roll of it: [`Table::raise_grade`], one up.
//!
//! **The grades are rolled last**, after every affix and the Veteran's type, from the same dice.
//! So a seed gives the affixes it gave before grades existed, and then their grades: a save's next
//! currency item brings the affixes it would have brought in 0.2.x **from the same list**. A longer
//! list is a new draw: which affixes a seed gives changes with it, never how many or at what rarity.
//!
//! **The list is said, not taken for granted:** the rolling itself is [`Table`]'s ([`Table::roll_set`]
//! …), and the functions beside it ([`roll_set`] …) are it on the game's own list. So
//! tests/affixes_before.rs can hold today's code to the rolls of 0.2.6 on 0.2.6's 36 affixes.

use super::holder::Idle;
use super::{Affixes, Def, Holder, Kind, Param, Rarity, Table, has_veteran, table};
use crate::party_tier::Odds;

/// A small random number generator for rolling (SplitMix64): the same seed, the same roll.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Dice(seed)
    }

    pub fn roll(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0 ≤ n < `below`.
    pub fn below(&mut self, below: u64) -> u64 {
        if below == 0 { 0 } else { self.roll() % below }
    }

    /// 0.0 ≤ x < 100.0.
    pub fn percent(&mut self) -> f64 {
        (self.roll() >> 11) as f64 / (1u64 << 53) as f64 * 100.0
    }
}

/// One affix at random for a Pokémon of this rarity that has `ids` already: one the rarity may
/// roll, not retired, not `barred`, not taken, with room left on its side, and one this Pokémon can
/// have ([`Holder::can_have`]: a Prodigy must still evolve). By weight (the file's `weights`). `None`: nothing fits.
/// **Every affix a Pokémon gets at random is picked here.**
fn pick(
    t: &Table,
    rarity: &Rarity,
    ids: &[u8],
    barred: Option<u8>,
    holder: &Holder,
    dice: &mut Dice,
) -> Option<u8> {
    let taken = |kind: Kind| ids.iter().filter(|&&id| t.get(id).is_some_and(|d| d.kind == kind)).count();
    let full = |kind: Kind| taken(kind) >= usize::from(t.max_per_kind);
    let (no_prefix, no_suffix) = (full(Kind::Prefix), full(Kind::Suffix));
    // Rust note: `filter` keeps the entries a test passes; here every affix this Pokémon
    // may still get (allowed weight, not already taken, room left on its side).
    let pool: Vec<&Def> = t
        .affixes
        .iter()
        .filter(|d| !d.retired && rarity.allows.contains(&d.weight))
        .filter(|d| !ids.contains(&d.id) && barred != Some(d.id))
        .filter(|d| match d.kind {
            Kind::Prefix => !no_prefix,
            Kind::Suffix => !no_suffix,
        })
        .filter(|d| holder.can_have(d))
        .collect();
    let weight = |d: &Def| u64::from(t.weights.get(&d.weight).copied().unwrap_or(1));
    let total: u64 = pool.iter().map(|d| weight(d)).sum();
    if total == 0 {
        return None;
    }
    let mut x = dice.below(total);
    for d in &pool {
        let w = weight(d);
        if x < w {
            return Some(d.id);
        }
        x -= w;
    }
    None
}

/// The grade of an affix that is new on a Pokémon of this rarity: by the rarity's odds
/// (src/affixes.json `grades`). An affix with one grade has that one and costs no roll; odds for a
/// grade an affix hasn't got go to its highest. **Every grade a Pokémon gets at random is rolled
/// here.**
fn roll_grade(def: &Def, rarity: &Rarity, dice: &mut Dice) -> u8 {
    if def.grades == 1 {
        return 1;
    }
    let mut x = dice.percent();
    for (grade, odds) in (1..def.grades).zip(rarity.grades) {
        if x < odds {
            return grade;
        }
        x -= odds;
    }
    def.grades
}

/// The finished set at `rarity`: prefixes first, each side in id order, the Veteran's type, and
/// every affix's grade and the taught move. What was on the Pokémon before (`kept`) keeps its grade,
/// which is written out now if its record had none (its `was`); a new affix rolls one. A Veteran that
/// was there before keeps its type ([`Affixes::kept_type`]); a new one gets one of its own types. A
/// move Mew taught it stays too ([`Affixes::taught_move`]); a new one is rolled last of all
/// ([`Holder::teach`]).
fn settle(rarity: &Rarity, ids: Vec<u8>, kept: &Affixes, holder: &Holder, dice: &mut Dice) -> Affixes {
    // Rust note: `or_else` runs its closure only when there is no value yet, so a type that was
    // there before costs no roll; `get` gives `None` for an empty list instead of stopping.
    let types = holder.own_types;
    let veteran_type = if has_veteran(&ids) {
        kept.kept_type().or_else(|| types.get(dice.below(types.len() as u64) as usize).copied())
    } else {
        None
    };
    // (no grade yet: 0; the set's order first, so the grades are rolled in it)
    let mut set = Affixes::in_order(rarity.tier, ids.into_iter().map(|id| (id, 0)).collect(), veteran_type);
    let t = table();
    for (n, &id) in set.ids.iter().enumerate() {
        let Some(def) = t.get(id) else { continue };
        set.grades[n] = kept.grade(id).unwrap_or_else(|| roll_grade(def, rarity, dice));
    }
    let mew = set.graded().find(|(def, _)| def.param == Some(Param::TaughtMove));
    if let Some((_, grade)) = mew {
        set.taught = kept.taught_move().or_else(|| holder.teach(grade, dice));
    }
    set
}

/// Picks affixes until there are `want` (or nothing more fits).
fn fill_up(t: &Table, rarity: &Rarity, ids: &mut Vec<u8>, want: u8, holder: &Holder, dice: &mut Dice) {
    while ids.len() < usize::from(want) {
        let Some(id) = pick(t, rarity, ids, None, holder, dice) else { break };
        ids.push(id);
    }
}

/// The ids without a random one, and the one taken out (`None`: there are none).
fn without_one(a: &Affixes, dice: &mut Dice) -> Option<(Vec<u8>, u8)> {
    if a.ids.is_empty() {
        return None;
    }
    let mut ids = a.ids.clone();
    let old = ids.remove(dice.below(ids.len() as u64) as usize);
    Some((ids, old))
}

/// Rolling from this list (the functions of the same names below: from the game's own).
impl Table {
    /// A set of affixes for a Pokémon of this tier: as many as its rarity's `count` says, at random
    /// between the two.
    pub fn roll_set(&self, tier: u8, holder: &Holder, dice: &mut Dice) -> Affixes {
        let Some(rarity) = self.rarity(tier) else {
            return Affixes::default();
        };
        let [lo, hi] = rarity.count;
        let want = lo + dice.below(u64::from(hi.saturating_sub(lo)) + 1) as u8;
        let mut ids: Vec<u8> = Vec::new();
        fill_up(self, rarity, &mut ids, want, holder, dice);
        settle(rarity, ids, &Affixes::default(), holder, dice)
    }

    // (what the currency items do to a set a Pokémon has: crate::currency says when each may be used)

    /// It may get one more: fewer than its rarity's most (never when it is plain).
    pub fn has_room(&self, a: &Affixes) -> bool {
        self.rarity(a.rarity).is_some_and(|r| a.ids.len() < usize::from(r.count[1]))
    }

    /// It may lose one: more than its rarity's fewest (never when it is plain).
    pub fn can_lose(&self, a: &Affixes) -> bool {
        self.rarity(a.rarity).is_some_and(|r| a.ids.len() > usize::from(r.count[0]))
    }

    /// One random affix becomes another: any affix the Pokémon may have but the one it was (it may
    /// move from a prefix to a suffix, when that side has room), at a grade rolled anew. `None`: no
    /// affix, or nothing else fits.
    pub fn reroll_one(&self, a: &Affixes, holder: &Holder, dice: &mut Dice) -> Option<Affixes> {
        let rarity = self.rarity(a.rarity)?;
        let (mut ids, old) = without_one(a, dice)?;
        ids.push(pick(self, rarity, &ids, Some(old), holder, dice)?);
        Some(settle(rarity, ids, a, holder, dice))
    }

    /// One more random affix, at a rolled grade. `None`: it has no room ([`Table::has_room`]), or nothing
    /// else fits.
    pub fn add_one(&self, a: &Affixes, holder: &Holder, dice: &mut Dice) -> Option<Affixes> {
        let rarity = self.rarity(a.rarity)?;
        if !self.has_room(a) {
            return None;
        }
        let mut ids = a.ids.clone();
        ids.push(pick(self, rarity, &ids, None, holder, dice)?);
        Some(settle(rarity, ids, a, holder, dice))
    }

    /// One random affix off. `None`: it can't lose one ([`Table::can_lose`]).
    pub fn remove_one(&self, a: &Affixes, dice: &mut Dice) -> Option<Affixes> {
        let rarity = self.rarity(a.rarity)?;
        if !self.can_lose(a) {
            return None;
        }
        let (ids, _) = without_one(a, dice)?;
        // (no Pokémon needed: nothing new comes, and a Veteran that stays keeps its type)
        Some(settle(rarity, ids, a, &Holder::default(), dice))
    }

    /// The set at the higher rarity `to`: **it keeps its affixes and their grades** and gets random
    /// ones up to `to`'s fewest, their grades by `to`'s odds. A plain Pokémon has none to keep: it
    /// is rolled as a wild one's is ([`Table::roll_set`]), also when its record holds ids without a
    /// rarity (they are no set anybody rolled).
    ///
    /// This is the one place that says what a step item does to the affixes. Not confirmed by
    /// Playwright yet (docs/CURRENCY_ITEMS.md "Not confirmed yet"): to roll everything again instead,
    /// the body becomes `self.roll_set(to, holder, dice)`.
    pub fn raise(&self, a: &Affixes, to: u8, holder: &Holder, dice: &mut Dice) -> Affixes {
        let keeps = self.rarity(a.rarity).is_some() && !a.ids.is_empty();
        let Some(rarity) = self.rarity(to).filter(|_| keeps) else {
            return self.roll_set(to, holder, dice);
        };
        let mut ids = a.ids.clone();
        fill_up(self, rarity, &mut ids, rarity.count[0], holder, dice);
        settle(rarity, ids, a, holder, dice)
    }

    /// One random affix that can rise ([`can_rise`]) goes up one grade, each of them as likely; the
    /// others keep theirs and none comes or goes. `None`: none can.
    ///
    /// **"Taught by Mew" gets a move of its new grade** in place of the old one, since its grade is
    /// which moves it can give (Playwright, 2026-12-27; docs/CURRENCY_ITEMS.md "The Startled Heart").
    pub fn raise_grade(&self, a: &Affixes, holder: &Holder, dice: &mut Dice) -> Option<Affixes> {
        let rarity = self.rarity(a.rarity)?;
        let able: Vec<_> = rising(a, holder).collect();
        let &(risen, grade) = able.get(dice.below(able.len() as u64) as usize)?;
        // the set as `settle` keeps it, with the new grade already in it (0: none written, as before)
        let mut kept = a.clone();
        kept.grades.resize(a.ids.len(), 0);
        kept.grades[a.ids.iter().position(|&id| id == risen.id)?] = grade + 1;
        if risen.param == Some(Param::TaughtMove) {
            kept.taught = None;
        }
        let mut set = settle(rarity, a.ids.clone(), &kept, holder, dice);
        // (no move of that grade for this Pokémon, which a test rules out: it keeps the one it has)
        set.taught = set.taught.or(a.taught_move());
        Some(set)
    }

    /// Which of its affixes makes way for affix `id` ([`Table::put`]); `None`: there is room for it.
    /// **The one place that says so**, for the use and for the screen before it.
    pub fn makes_way(&self, a: &Affixes, id: u8) -> Option<MakesWay> {
        self.rarity(a.rarity)?;
        let kind = self.get(id)?.kind;
        let side = a.ids.iter().filter(|&&has| self.get(has).is_some_and(|d| d.kind == kind)).count();
        // (its own side first: an affix of the other one would leave no slot for it)
        if side >= usize::from(self.max_per_kind) {
            Some(MakesWay::OfKind(kind))
        } else {
            (!self.has_room(a)).then_some(MakesWay::Any)
        }
    }

    /// The set with this affix on it, at a rolled grade; the others keep theirs. With no room for it a
    /// random one makes way ([`Table::makes_way`]). A plain Pokémon becomes Trained with it alone, also
    /// when its record holds ids without a rarity (as [`Table::raise`]). **The rarity's `allows` isn't
    /// asked:** it says what a roll may bring, and no reader of a record checks it. `None`: the list
    /// doesn't know it, or the Pokémon has it.
    pub fn put(&self, a: &Affixes, id: u8, holder: &Holder, dice: &mut Dice) -> Option<Affixes> {
        self.get(id)?;
        let Some(rarity) = self.rarity(a.rarity) else {
            return Some(settle(self.rarity(1)?, vec![id], &Affixes::default(), holder, dice));
        };
        if a.ids.contains(&id) {
            return None;
        }
        let mut ids = a.ids.clone();
        if let Some(who) = self.makes_way(a, id) {
            // (places, not ids: `remove` takes the picked one out by its place)
            let places: Vec<usize> =
                (0..ids.len()).filter(|&n| self.get(ids[n]).is_some_and(|d| who.may_be(d))).collect();
            ids.remove(*places.get(dice.below(places.len() as u64) as usize)?);
        }
        ids.push(id);
        Some(settle(rarity, ids, a, holder, dice))
    }
}

/// Which affix makes way for one put on a Pokémon without room ([`Table::makes_way`]): one of these at
/// random.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MakesWay {
    /// Any: it has as many as its rarity may.
    Any,
    /// One of this kind: that side is full, whether or not its rarity has room.
    OfKind(Kind),
}

impl MakesWay {
    /// This affix may be the one that goes.
    pub fn may_be(self, def: &Def) -> bool {
        match self {
            MakesWay::Any => true,
            MakesWay::OfKind(kind) => def.kind == kind,
        }
    }
}

/// Its affixes that can go up a grade, each with the grade it has: below their top (one with a single
/// grade never is), and not idle for good on this Pokémon ([`Holder::idle`]: a Prodigy at its last
/// form), where a grade more would be nothing.
fn rising<'a>(a: &'a Affixes, holder: &'a Holder) -> impl Iterator<Item = (&'static Def, u8)> + 'a {
    a.graded()
        .filter(|(def, grade)| *grade < def.grades)
        .filter(|(def, _)| holder.idle(def, a) != Some(Idle::ForGood))
}

/// An affix of it can go up a grade.
pub fn can_rise(a: &Affixes, holder: &Holder) -> bool {
    rising(a, holder).next().is_some()
}

/// [`Table::has_room`] by the game's list.
pub fn has_room(a: &Affixes) -> bool {
    table().has_room(a)
}

/// [`Table::can_lose`] by the game's list.
pub fn can_lose(a: &Affixes) -> bool {
    table().can_lose(a)
}

/// [`Table::makes_way`] by the game's list.
pub fn makes_way(a: &Affixes, id: u8) -> Option<MakesWay> {
    table().makes_way(a, id)
}

/// [`Table::roll_set`] from the game's list.
pub fn roll_set(tier: u8, holder: &Holder, dice: &mut Dice) -> Affixes {
    table().roll_set(tier, holder, dice)
}

/// A whole wild roll at these odds: the rarity, then the set. The host chooses a wild
/// Pokémon's odds in one place (`engine/host/src/dungeons.rs` `wild_odds`); a test or the balance
/// sim names its row ([`crate::party_tier::odds`]).
pub fn roll_with(holder: &Holder, seed: u64, odds: &Odds) -> Affixes {
    let mut dice = Dice::new(seed);
    let tier = odds.roll(&mut dice);
    roll_set(tier, holder, &mut dice)
}
