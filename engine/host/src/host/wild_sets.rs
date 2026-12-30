//! The wild Pokémon that battle with moves the game didn't give them, and how those moves reach the
//! game: a dungeon's hand sets ([`Host::apply_dungeon_sets`]) and the move of "Taught by Mew"
//! ([`Host::teach_wild_ones`]).
//!
//! Both work the same way. The game's `BattleMon` keeps the moves it was made with, so at every party
//! read they go on the engine's view again; the record in Game memory gets them once
//! ([`Host::take_set_writes`]); and a caught one's end values say "take the moves from the party
//! data" ([`super::END_MON_MOVES`]). [`WildSets`] remembers which Pokémon that is about.

use std::collections::{HashMap, HashSet};

use duo_engine::affixes::{Step, Whose};
use duo_engine::names::battler_id;
use duo_engine::party::{MoveSlot, Stats};
use duo_reader::mon::RecordSet;

use super::{Host, Read, game_order};

/// What Game memory's copies of a wild Pokémon still have to be given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetWrite {
    pub pid: u32,
    pub set: RecordSet,
    /// The move that made room for the one Mew taught it (`None`: a free slot took it, or this is
    /// a dungeon's hand set).
    pub made_room: Option<u16>,
}

/// The moves of a wild Pokémon Mew taught one.
#[derive(Debug, Clone, Default)]
pub(super) struct Taught {
    /// All of its moves, each with its full PP.
    pub moves: Vec<(u16, u8)>,
    pub made_room: Option<u16>,
}

/// This battle's wild Pokémon with moves of ours. The engine's sets go by battle ID (what a catch
/// names), the writes by PID (what Game memory knows).
#[derive(Default)]
pub(super) struct WildSets {
    writes: Vec<SetWrite>,
    /// Battle IDs with a dungeon's hand set, and the PIDs whose set was queued.
    hand_sets: HashSet<u32>,
    hand_written: HashSet<u32>,
    /// Battle IDs Mew taught a move, and what each PID was given.
    taught_mons: HashSet<u32>,
    taught: HashMap<u32, Taught>,
}

impl WildSets {
    pub(super) fn is_hand_set(&self, ident: u32) -> bool {
        self.hand_sets.contains(&ident)
    }

    pub(super) fn is_taught(&self, ident: u32) -> bool {
        self.taught_mons.contains(&ident)
    }

    /// What Mew's move did to the Pokémon with this PID (empty: it taught it none).
    pub(super) fn taught(&self, pid: u32) -> Taught {
        self.taught.get(&pid).cloned().unwrap_or_default()
    }
}

impl Host<'_> {
    /// A dungeon's battle with strong wild Pokémon (every shaking grass / dust cloud battle and 1
    /// in 3 ordinary ones: docs/BATTLE_ENGINE.md "Patch Pokémon with hand sets"; docs/GAME_FACTS.md
    /// "Wild levels"): each wild Pokémon whose species has a `wild.rustling_sets` entry (the build
    /// keeps those to species only the patches draw: [`crate::dungeons`]) battles with
    /// that set (moves with full PP, held item, ability, nature, IVs 31, EVs), and the set is
    /// queued for the emulator to write into the game's copies of it, so a caught one keeps it.
    /// Called at every party read.
    pub(super) fn apply_dungeon_sets(&mut self, parties: &mut [Vec<Read>]) {
        let Some(dungeon) = self.dungeon.filter(|_| self.strong_wild && self.wild() && self.remote.is_none())
        else {
            return;
        };
        let names = &self.data.names;
        let Ok(dex) = self.engine.dex() else { return };
        for (n, seat) in self.seats.iter().enumerate() {
            if seat.side != 1 {
                continue;
            }
            let Some(side) = parties.get_mut(n) else { continue };
            for r in side.iter_mut() {
                let Some(species) = names
                    .species(r.party.species, 0)
                    .or_else(|| names.species(r.party.species, r.party.form))
                else {
                    continue;
                };
                let Some(set) = dungeon.rustling_set(species) else { continue };
                // (the HP IV stays the game's, as the HP EVs: the game's BattleMon keeps its own
                // maximum HP, which the engine's must match; wild IVs are 31 anyway: max_ivs.json)
                let hp_iv = r.party.ivs.hp.min(31) as u8;
                let ivs = [hp_iv, 31, 31, 31, 31, 31];
                let mut rec = RecordSet {
                    ivs: Some(ivs),
                    evs: Some(set.evs),
                    nature: set.nature,
                    ..Default::default()
                };
                let mut problems = Vec::new();
                for m in &set.moves {
                    let Some(id) = names.moves.id(m) else {
                        problems.push(format!("no move {m:?}"));
                        continue;
                    };
                    let pp = names
                        .moves
                        .name(id)
                        .and_then(|b| dex.moves.get_by_id(&battler::Id::from(b)).ok())
                        .map_or(5, |d| d.data.pp);
                    rec.moves.push((id, pp));
                }
                rec.item = set.item.as_ref().and_then(|i| {
                    let id = names.items.id(i);
                    if id.is_none() {
                        problems.push(format!("no item {i:?}"));
                    }
                    id
                });
                if let Some(a) = &set.ability {
                    match names.abilities.id(a) {
                        Some(id) => {
                            rec.ability = Some(id);
                            let form_name = names.species(r.party.species, r.party.form).unwrap_or(species);
                            let hidden =
                                dex.species.get(form_name).ok().and_then(|d| d.data.hidden_ability.clone());
                            rec.hidden = hidden.is_some_and(|h| battler_id(&h) == battler_id(a));
                        }
                        None => problems.push(format!("no ability {a:?}")),
                    }
                }
                // into the engine's view of it ...
                let p = &mut r.party;
                if !rec.moves.is_empty() {
                    p.moves = rec.moves.iter().map(|&(id, pp)| MoveSlot { id, pp, pp_ups: 0 }).collect();
                }
                if let Some(item) = rec.item {
                    p.item = item;
                }
                if let Some(ability) = rec.ability {
                    p.ability = ability;
                }
                if let Some(nature) = rec.nature {
                    p.nature = nature;
                }
                p.ivs = Stats { hp: p.ivs.hp, ..Stats::all(31) };
                // (HP EVs stay the game's: its BattleMon keeps its own maximum HP)
                let e = set.evs;
                p.evs = Stats {
                    hp: p.evs.hp,
                    atk: e[1].into(),
                    def: e[2].into(),
                    spe: e[3].into(),
                    spa: e[4].into(),
                    spd: e[5].into(),
                };
                r.mon.moves = p.moves.iter().map(|m| m.id).collect();
                r.mon.ivs = game_order(&p.ivs);
                r.mon.evs = game_order(&p.evs);
                r.mon.nature = p.nature;
                self.wild_sets.hand_sets.insert(r.mon.ident);
                // ... and into the game's copies, once (PID 0: a test Pokémon, not written)
                if let Some(pid) = r.pid.filter(|&pid| pid != 0)
                    && self.wild_sets.hand_written.insert(pid)
                {
                    let moves: Vec<&str> = set.moves.iter().map(String::as_str).collect();
                    let item = set.item.as_deref().unwrap_or("its own item");
                    let nature =
                        rec.nature.map_or("its own nature", |k| crate::dungeons::NATURES[usize::from(k)]);
                    self.log.push(format!(
                        "dungeon set: {species} (PID {pid:08x}): {}, {item}, {}, {nature}, EVs {:?}{}",
                        moves.join(" / "),
                        set.ability.as_deref().unwrap_or("its own ability"),
                        set.evs,
                        if problems.is_empty() {
                            String::new()
                        } else {
                            format!(" ({})", problems.join("; "))
                        }
                    ));
                    self.wild_sets.writes.push(SetWrite { pid, set: rec, made_room: None });
                }
            }
        }
    }

    /// "Taught by Mew" on this battle's wild Pokémon, at every party read.
    pub(super) fn teach_wild_ones(&mut self, parties: &mut [Vec<Read>]) {
        if !self.wild() || self.versus() {
            return;
        }
        // Rust note: `zip` walks two lists side by side; the seats are copied out first (`collect`),
        // as `teach_wild` needs the whole host to itself.
        let foes: Vec<bool> = self.seats.iter().map(|seat| seat.side == 1).collect();
        for (side, _) in parties.iter_mut().zip(foes).filter(|(_, foe)| *foe) {
            for r in side {
                if let Some(pid) = r.pid {
                    self.teach_wild(r, pid);
                }
            }
        }
    }

    /// The move of a wild Pokémon's "Taught by Mew" put among its four: a free slot, else its oldest
    /// move's ([`Step`]), in the engine's view, and once into the game's copies of it.
    fn teach_wild(&mut self, r: &mut Read, pid: u32) {
        let Some(taught) = r.party.affixes.taught_move() else { return };
        let (names, dex) = (&self.data.names, self.engine.dex().ok());
        let data_of = |id: u16| {
            let id = battler::Id::from(names.moves.name(id)?);
            dex.as_ref()?.moves.get_by_id(&id).ok()
        };
        let is_attack = |id| data_of(id).is_some_and(|m| m.data.category != battler::MoveCategory::Status);
        let step = Step::of(&r.party.moves, None, Some(taught), &Whose::Wild(&is_attack));
        let Step::Put { learned, gone, .. } = step else { return };
        step.apply(&mut r.party.moves);
        r.mon.moves = r.party.moves.iter().map(|m| m.id).collect();
        self.wild_sets.taught_mons.insert(r.mon.ident);
        // (PID 0: a test Pokémon, not written)
        if pid == 0 || self.wild_sets.taught.contains_key(&pid) {
            return;
        }
        let full: Vec<(u16, u8)> =
            r.party.moves.iter().map(|m| (m.id, data_of(m.id).map_or(m.pp, |d| d.data.pp))).collect();
        let name = |id: u16| names.moves.name(id).unwrap_or("?").to_owned();
        self.log.push(format!(
            "taught by Mew: {} (PID {pid:08x}) knows {}{}",
            r.party.species,
            name(learned),
            gone.map_or_default(|id| format!(" in place of {}", name(id)))
        ));
        let set = RecordSet { moves: full.clone(), ..Default::default() };
        self.wild_sets.writes.push(SetWrite { pid, set, made_room: gone });
        self.wild_sets.taught.insert(pid, Taught { moves: full, made_room: gone });
    }

    /// Sets the emulator must still write into the game's copies of those Pokémon
    /// ([`duo_reader::mon::set_wild_set_in_record`]); taken once.
    pub fn take_set_writes(&mut self) -> Vec<SetWrite> {
        std::mem::take(&mut self.wild_sets.writes)
    }
}
