//! One of the game's Pokémon as plain data, and the way to and from battler.
//!
//! The translator (Engine 2) reads each party Pokémon out of the game's RAM into a [`PartyMon`]
//! (numbers only, as the game keeps them), turns it into battler's team member with
//! [`PartyMon::to_battler`], and after the battle reads each Pokémon's state back with
//! [`crate::Battle::party_after`] ([`MonAfter`]) and writes it into the game with
//! [`MonAfter::apply_to`].
//!
//! What battler carries from one battle to the next (its `MonPersistentBattleData`): current HP,
//! each move's PP and the major status (sleep, poison, …). Level, EXP, friendship, EVs, IVs,
//! nature, gender, shiny, the ball and the "caught by someone else" flag go in as the Pokémon's
//! own data. Sleep's turns left go in and come back as the status's counter (`status_time`, our
//! battler fork: [`Status::battler_time`]); the game's party itself keeps no turns (Gen 5:
//! [`Status::from_game`]), so a sleeper from the party gets its turns rolled anew
//! ([`Status::roll_sleep`]) and only "asleep" or "awake" goes back. Things battler does *not* keep: whether an item was
//! used up or only taken (Knock Off): see [`MonAfter::item`].

use anyhow::{Context, Result};
use battler::{MonBattleData, MonData, MonPersistentBattleData, StatTable, TeamData};
use serde::{Deserialize, Serialize};

use crate::affixes::{Holder, holder};
use crate::names::Names;

/// Six stats with names, so the game's order (HP, Atk, Def, Spe, SpA, SpD) can't get mixed up
/// with battler's (HP, Atk, Def, SpA, SpD, Spe): fill it by name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    pub hp: u16,
    pub atk: u16,
    pub def: u16,
    pub spa: u16,
    pub spd: u16,
    pub spe: u16,
}

impl Stats {
    /// The same value in all six (IVs of 31).
    pub fn all(value: u16) -> Self {
        Stats { hp: value, atk: value, def: value, spa: value, spd: value, spe: value }
    }
}

// Rust note: `impl From<A> for B` teaches Rust one conversion; then `B::from(a)` and `a.into()`
// both work. These two go between our `Stats` and battler's `StatTable` (same fields).
impl From<Stats> for StatTable {
    fn from(s: Stats) -> Self {
        StatTable { hp: s.hp, atk: s.atk, def: s.def, spa: s.spa, spd: s.spd, spe: s.spe }
    }
}

impl From<&StatTable> for Stats {
    fn from(s: &StatTable) -> Self {
        Stats { hp: s.hp, atk: s.atk, def: s.def, spa: s.spa, spd: s.spd, spe: s.spe }
    }
}

/// A major status condition (one at a time; the game keeps it outside battles too).
///
/// Rust note: `Sleep(u8)` is a variant that carries a value: the turns left to sleep.
///
/// The game's party keeps only *which* status (Gen 5: see [`Status::from_game`]), never sleep's
/// turns, so a sleeper read from the party is `Sleep(0)` = "asleep, turns not known" until
/// [`Status::roll_sleep`] gives it its turns for the battle, as the game does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    #[default]
    None,
    Sleep(u8),
    Poison,
    /// Bad poison (Toxic): worse each turn.
    Toxic,
    Burn,
    Freeze,
    Paralysis,
}

impl Status {
    /// From the game's status word (party data +0x88, PkmField 0x9D, Black 2): the battle's own
    /// numbering, **not** Gen 4's bit field: 0 none, 1 paralysis, 2 sleep, 3 freeze, 4 burn,
    /// 5 poison. Found 2026-12-02 (card lu7g2i4h) in the code: `BattleMon_UpdateData` (ov167
    /// 0x21BC384) writes the index of the BattleMon's first condition slot in use (0x21BBAA8)
    /// through `PokeParty_SetParam(0x9D)`, stored as it is at +0x88 (ARM9 0x201E3DC); the party
    /// screen's status icon (ARM9 0x202D8C0) compares it with 1–5; a BattleMon made from the party
    /// (ov167 0x21BA674) uses it as the condition slot and rolls sleep anew (0x21BD52C: 2–4 tries
    /// to move = 1–3 turns). So the party never keeps sleep's turns (Gen 5: a sleeper's counter
    /// starts again in every battle) nor bad poison (it is plain poison after the battle). Before
    /// this every status read as sleep here (paralysis 1 = asleep one turn, burn 4 = four turns).
    pub fn from_game(word: u32) -> Self {
        match word {
            1 => Status::Paralysis,
            2 => Status::Sleep(0),
            3 => Status::Freeze,
            4 => Status::Burn,
            5 => Status::Poison,
            _ => Status::None,
        }
    }

    /// The game's status word for this status ([`Status::from_game`]'s numbers; bad poison is
    /// plain poison outside battles, sleep's turns aren't kept).
    pub fn to_game(self) -> u32 {
        match self {
            Status::None => 0,
            Status::Paralysis => 1,
            Status::Sleep(_) => 2,
            Status::Freeze => 3,
            Status::Burn => 4,
            Status::Poison | Status::Toxic => 5,
        }
    }

    /// A sleeper whose turns aren't known (`Sleep(0)`, read from the party) gets 1–3 turns from
    /// `roll`, as the game rolls them when a battle starts (0x21BD52C: 2–4 tries to move, the
    /// waking one included); anything else is returned as it is.
    pub fn roll_sleep(self, roll: u64) -> Self {
        match self {
            Status::Sleep(0) => Status::Sleep(1 + (roll % 3) as u8),
            other => other,
        }
    }

    /// battler's condition id ("slp", "psn", …), `None` for no status.
    pub fn to_battler(self) -> Option<&'static str> {
        match self {
            Status::None => None,
            Status::Sleep(_) => Some("slp"),
            Status::Poison => Some("psn"),
            Status::Toxic => Some("tox"),
            Status::Burn => Some("brn"),
            Status::Freeze => Some("frz"),
            Status::Paralysis => Some("par"),
        }
    }

    /// The counter battler's condition keeps (its effect state's `time`), if this status has one.
    ///
    /// Sleep: the game's bits 0–2 = turns it still sleeps (N); battler's `time` = tries to move
    /// left, the waking one included (it counts down before each move and wakes at 0, then acts,
    /// as in Gen 5), so `time` = N + 1: it sleeps N turns and wakes on the next. battler rolls
    /// `time` 2–4 for sleep it starts (1–3 turns), the same scale.
    ///
    /// Without it a Pokémon that came in asleep had no counter: battler's Sleep did
    /// `time - 1` on undefined every turn ("cannot subtract Undefined") and it acted anyway.
    ///
    /// `Sleep(0)` (turns not rolled: [`Status::roll_sleep`]) counts as 2 turns, the middle of the
    /// game's roll, so a sleeper always has a counter.
    pub fn battler_time(self) -> Option<u8> {
        match self {
            Status::Sleep(0) => Some(3),
            Status::Sleep(turns) => Some(turns.min(7) + 1),
            _ => None,
        }
    }

    /// From battler's condition id and counter ([`Status::battler_time`]). A sleeping Pokémon
    /// with a counter of 1 or less wakes at its next try, so it leaves the battle awake; with no
    /// counter (an older battler) it keeps `Sleep(sleep_turns)`: the turns it went in with.
    pub fn from_battler(id: Option<&str>, time: Option<u8>, sleep_turns: u8) -> Self {
        match id {
            Some("slp") => match time {
                Some(time) if time <= 1 => Status::None,
                Some(time) => Status::Sleep((time - 1).min(7)),
                None => Status::Sleep(sleep_turns.max(1)),
            },
            Some("psn") => Status::Poison,
            Some("tox") => Status::Toxic,
            Some("brn") => Status::Burn,
            Some("frz") => Status::Freeze,
            Some("par") => Status::Paralysis,
            _ => Status::None,
        }
    }
}

/// One move slot: the game's move number, PP left, PP Ups used (0–3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveSlot {
    pub id: u16,
    pub pp: u8,
    pub pp_ups: u8,
}

/// One of the game's Pokémon, as the translator reads it from the game's party data.
/// Every field is a number in the game's own meaning (names come from [`Names`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyMon {
    pub species: u16,
    /// The form number (Pokémon data `PF_Form`; the place in the species file's `forms`, +1).
    pub form: u8,
    pub level: u8,
    /// The nickname; empty = the species' name.
    pub nickname: String,
    /// 0 male, 1 female, 2 none.
    pub gender: u8,
    /// 0 Hardy … 24 Quirky.
    pub nature: u8,
    pub ability: u16,
    /// Held item number, 0 = none.
    pub item: u16,
    /// Up to four moves (empty slots left out).
    pub moves: Vec<MoveSlot>,
    pub ivs: Stats,
    pub evs: Stats,
    pub hp: u16,
    pub status: Status,
    pub friendship: u8,
    pub experience: u32,
    /// The ball it's in, as an item number (see [`ball_item`] for the game's ball byte), 0 = none.
    pub ball: u16,
    /// Worked out by the translator from the PID and the trainer's IDs.
    pub shiny: bool,
    /// Caught by another trainer (traded): it may disobey above the badge level.
    pub traded: bool,
    /// EXP earned past Duotone's level cap and kept for later (the record keeps it in two spare
    /// bytes as 16 bits in units of 32 EXP, Engine 12: docs/SAVE_BLOCK.md "Banked EXP"; paid out
    /// in the Pokémon's first EXP gain after the cap rises: docs/BATTLE_ENGINE.md "Engine 3: rewards").
    #[serde(default)]
    pub banked_exp: u32,
    /// The Pokérus byte (block D +0x1A; non-zero doubles the EVs it gets in battle, Gen 5).
    #[serde(default)]
    pub pokerus: u8,
    /// Its rarity and affixes (Engine 9; kept in unused bytes of its own data:
    /// [`crate::affixes::Affixes`]).
    #[serde(default)]
    pub affixes: crate::affixes::Affixes,
    /// Its Pokémon ID, for what an affix derives from it (`Holder::last_form`). 0 = not known (a
    /// battle recorded before 0.3.0).
    #[serde(default)]
    pub pid: u32,
    /// An Egg: it is in the party but never battles (the host gives it no HP).
    #[serde(default)]
    pub egg: bool,
}

/// Whose a Pokémon is. Only one rule asks: **a player's EVs make its affixes stronger**
/// ([`crate::affixes::strength`]); a trainer's and a wild Pokémon's never do (a trainer's EVs are
/// the badge ceiling's, given by the host, and would make every trainer's affixes grow with the
/// badges).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainedBy {
    /// A person playing: the player, a co-op partner, a VS opponent.
    Player,
    /// A trainer of the game, or nobody (a wild Pokémon).
    Game,
}

/// The item number of the game's ball byte (Pokémon data block D): balls 1–16 are the items of
/// the same number, 17–24 the Apricorn balls (items 492–499), 25 the Dream Ball (576).
pub fn ball_item(ball: u8) -> u16 {
    match ball {
        1..=16 => u16::from(ball),
        17..=24 => 492 + u16::from(ball - 17),
        25 => 576,
        _ => 4, // anything else shows as a Poké Ball, as the game does
    }
}

impl PartyMon {
    /// The Pokémon as the affix rules see it. `own_types`: its types' game numbers, when the caller has
    /// them (only a roll asks: `&[]` everywhere else).
    pub fn holder<'a>(&self, own_types: &'a [u8]) -> Holder<'a> {
        let &PartyMon { species, form, gender, pid, nature, .. } = self;
        let mut moves = [0; 4];
        for (to, slot) in moves.iter_mut().zip(&self.moves) {
            *to = slot.id;
        }
        Holder { species, form, gender, pid, nature, moves, own_set: false, own_types }
    }

    /// battler's team member for this Pokémon. Fails on a number the name table doesn't know.
    /// `trained_by`: whose it is, for the one rule that asks ([`TrainedBy`]).
    pub fn to_battler(&self, names: &Names, trained_by: TrainedBy) -> Result<MonData> {
        let species = names
            .species(self.species, self.form)
            .with_context(|| format!("species {} form {}", self.species, self.form))?;
        let ability =
            names.abilities.name(self.ability).with_context(|| format!("ability {}", self.ability))?;
        let item = names.held_item(self.item)?;
        // Rust note: `then` on a `bool` gives `Some(..)` when it's true and `None` when not;
        // `transpose` turns `Option<Result<..>>` into `Result<Option<..>>` so `?` can be used.
        let ball = (self.ball != 0)
            .then(|| names.items.name(self.ball).with_context(|| format!("ball {}", self.ball)))
            .transpose()?;
        let mut moves = Vec::new();
        for slot in self.moves.iter().filter(|m| m.id != 0) {
            let name = names.moves.name(slot.id).with_context(|| format!("move {}", slot.id))?;
            moves.push(name.to_owned());
        }
        let slots = self.moves.iter().filter(|m| m.id != 0);
        Ok(MonData {
            name: if self.nickname.is_empty() { species.to_owned() } else { self.nickname.clone() },
            species: species.to_owned(),
            ability: ability.to_owned(),
            moves,
            item: item.map(str::to_owned),
            pp_boosts: slots.clone().map(|m| m.pp_ups.min(3)).collect(),
            nature: names.nature(self.nature).with_context(|| format!("nature {}", self.nature))?,
            gender: names.gender(self.gender).with_context(|| format!("gender {}", self.gender))?,
            evs: self.evs.into(),
            ivs: self.ivs.into(),
            level: self.level,
            experience: self.experience,
            shiny: self.shiny,
            friendship: self.friendship,
            ball: ball.map(str::to_owned),
            different_original_trainer: self.traded,
            persistent_battle_data: MonPersistentBattleData {
                hp: Some(self.hp),
                move_pp: slots.map(|m| m.pp).collect(),
                status: self.status.to_battler().map(str::to_owned),
                status_time: self.status.battler_time(),
            },
            affixes: self.affixes.to_battler(names, (trained_by == TrainedBy::Player).then_some(&self.evs)),
            base_stats: self
                .affixes
                .base_stats(&self.holder(&[]))
                .map(|(_, base)| holder::named(base).into()),
            // Rust note: `..Default::default()` fills every field not named above with its
            // default (no Tera type, no Dynamax, …).
            ..Default::default()
        })
    }
}

/// A whole party as battler's team.
pub fn team(party: &[PartyMon], names: &Names, trained_by: TrainedBy) -> Result<TeamData> {
    let members = party
        .iter()
        .enumerate()
        .map(|(i, mon)| mon.to_battler(names, trained_by).with_context(|| format!("party slot {i}")))
        .collect::<Result<Vec<_>>>()?;
    Ok(TeamData { members, ..Default::default() })
}

/// One Pokémon's state at the end of a battle, in the game's numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonAfter {
    /// Its place in the team as it was given (party slot).
    pub slot: usize,
    /// Species and form out of battle (a Mega Evolution is undone; battler doesn't evolve
    /// Pokémon: the game does that after the battle, from the level).
    pub species: u16,
    pub form: u8,
    pub level: u8,
    pub experience: u32,
    pub hp: u16,
    /// battler's status id ("slp", …) as it ended; [`MonAfter::apply_to`] turns it into the
    /// game's word.
    pub status: Option<String>,
    /// The status's counter as it ended (Sleep: battler's `time`, see [`Status::battler_time`]).
    #[serde(default)]
    pub status_time: Option<u8>,
    /// PP left in each move slot, in order.
    pub pp: Vec<u8>,
    pub friendship: u8,
    pub evs: Stats,
    /// The item it holds at the end (`None` = nothing: used up, flung, knocked off or stolen).
    pub item: Option<u16>,
    /// The item it went in with. In Gen 5 an item taken by Knock Off, Thief or Trick comes back
    /// after the battle but a used-up one (a Berry, a Gem) doesn't; battler doesn't say which
    /// happened, so the translator decides from the log (`itemend|…|eat` and similar).
    pub item_at_start: Option<u16>,
}

impl MonAfter {
    /// Reads one Pokémon of battler's player data back into game numbers.
    pub fn from_battler(mon: &MonBattleData, names: &Names) -> Result<Self> {
        let summary = &mon.summary;
        let (species, form) = names
            .species_id(&summary.species)
            .with_context(|| format!("battler species {:?}", summary.species))?;
        let item = |name: &Option<String>| -> Result<Option<u16>> {
            name.as_deref()
                .map(|n| names.items.id(n).with_context(|| format!("battler item {n:?}")))
                .transpose()
        };
        Ok(MonAfter {
            slot: mon.player_team_position,
            species,
            form,
            level: summary.level,
            experience: summary.experience,
            hp: summary.hp,
            status: summary.status.clone(),
            status_time: summary.status_time,
            pp: summary.moves.iter().map(|m| m.pp).collect(),
            friendship: summary.friendship,
            evs: Stats::from(&summary.evs),
            item: item(&mon.item)?,
            item_at_start: item(&summary.item)?,
        })
    }

    /// Writes the result into the Pokémon it came from: HP, PP, status, level, EXP, friendship,
    /// EVs, species / form. The held item is left to the translator (see [`MonAfter::item`]).
    /// The PP the end request writes: all four slots, the engine's PP where it has a move there,
    /// else what the slot started with (`start`), else 0. The relay keeps the game's own PP in a
    /// slot whose move changed in the battle (relay.cpp `finish`): a move learned there has the
    /// game's full PP. Filling only the slots it started with gave a move learned into a free
    /// slot 0 PP (the lead's report, 2026-12-09).
    pub fn end_pp(&self, start: &[MoveSlot]) -> [u8; 4] {
        let mut pp = [0u8; 4];
        for (k, out) in pp.iter_mut().enumerate() {
            *out = self.pp.get(k).copied().or_else(|| start.get(k).map(|s| s.pp)).unwrap_or(0);
        }
        pp
    }

    pub fn apply_to(&self, mon: &mut PartyMon) {
        mon.species = self.species;
        mon.form = self.form;
        mon.level = self.level;
        mon.experience = self.experience;
        mon.hp = self.hp;
        let turns = match mon.status {
            Status::Sleep(t) => t,
            _ => 2,
        };
        mon.status = Status::from_battler(self.status.as_deref(), self.status_time, turns);
        // Rust note: `zip` walks two lists side by side and stops at the shorter one.
        for (slot, pp) in mon.moves.iter_mut().filter(|m| m.id != 0).zip(&self.pp) {
            slot.pp = *pp;
        }
        mon.friendship = self.friendship;
        mon.evs = self.evs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One Pokémon as the engine leaves it, with the PP of its moves.
    fn after_with_pp(pp: &[u8]) -> MonAfter {
        MonAfter {
            slot: 0,
            species: 498,
            form: 0,
            level: 12,
            experience: 0,
            hp: 30,
            status: None,
            status_time: None,
            pp: pp.to_vec(),
            friendship: 70,
            evs: Stats::default(),
            item: None,
            item_at_start: None,
        }
    }

    fn slots(moves: &[(u16, u8)]) -> Vec<MoveSlot> {
        moves.iter().map(|&(id, pp)| MoveSlot { id, pp, pp_ups: 0 }).collect()
    }

    #[test]
    fn end_pp_fills_a_move_learned_into_a_free_slot() {
        // three moves at the start, a fourth learned in the battle (battler: full PP): the old
        // end filled only the three and wrote 0 over the fourth
        let pp = after_with_pp(&[30, 20, 14, 20]).end_pp(&slots(&[(33, 35), (52, 25), (422, 15)]));
        assert_eq!(pp, [30, 20, 14, 20]);
    }

    #[test]
    fn end_pp_slots_the_engine_lacks_keep_what_they_started_with() {
        assert_eq!(after_with_pp(&[30]).end_pp(&slots(&[(33, 35), (52, 25)])), [30, 25, 0, 0]);
    }

    #[test]
    fn status_words_round_trip() {
        for status in
            [Status::None, Status::Sleep(0), Status::Poison, Status::Burn, Status::Freeze, Status::Paralysis]
        {
            assert_eq!(Status::from_game(status.to_game()), status);
        }
        // the game's numbers (party +0x88): no sleep turns, no bad poison outside battles
        let words: Vec<u32> = [
            Status::Paralysis,
            Status::Sleep(3),
            Status::Freeze,
            Status::Burn,
            Status::Poison,
            Status::Toxic,
        ]
        .iter()
        .map(|s| s.to_game())
        .collect();
        assert_eq!(words, [1, 2, 3, 4, 5, 5]);
        assert_eq!(Status::from_game(2), Status::Sleep(0), "asleep, turns not kept");
        assert_eq!(Status::from_game(0x10), Status::None, "not a status number");
    }

    #[test]
    fn a_sleeper_from_the_party_rolls_one_to_three_turns() {
        let rolled: Vec<Status> = (0..3).map(|r| Status::Sleep(0).roll_sleep(r)).collect();
        assert_eq!(rolled, [Status::Sleep(1), Status::Sleep(2), Status::Sleep(3)]);
        assert_eq!(Status::Sleep(2).roll_sleep(7), Status::Sleep(2), "known turns stay");
        assert_eq!(Status::Burn.roll_sleep(7), Status::Burn);
        assert_eq!(Status::Sleep(0).battler_time(), Some(3), "unrolled: 2 turns");
    }

    #[test]
    fn balls_are_items() {
        assert_eq!(ball_item(4), 4); // Poké Ball
        assert_eq!(ball_item(17), 492); // Fast Ball
        assert_eq!(ball_item(25), 576); // Dream Ball
    }
}
