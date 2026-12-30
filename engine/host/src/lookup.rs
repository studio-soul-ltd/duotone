//! The game's numbers for the engine's names, as the translator needs them.
//!
//! The translator reads battler's log ("name:Ember", "species:Charizard-Mega-X",
//! "from:item:Leftovers") and writes the game's numbers (move 52, form 1, item 234). Besides
//! the name table (core's `Names`) it needs each move's type (command 0x2D and 0x18 carry it)
//! and, for a form change such as Mega Evolution, the new form's types, base stats and ability
//! (commands 0x16, 0x13, 0x1D). Those come from battler's own data (`Lookup::from_engine`):
//! docs/BATTLE_ENGINE.md "Engine 1" checked that its base stats and types are ours for all 721
//! Pokémon and every Mega form. Tests build a small `Lookup` by hand (`Lookup::default()` and
//! the `add_*` functions), like the Python tests' `Names(...)`.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use anyhow::Result;
use battler::{MoveCategory, MoveFlag, MoveTarget};
use duo_engine::Engine;
use duo_engine::affixes::{Affixes, Needs};
use duo_engine::names::{Names, battler_id};

/// What a species / form is in battle: its two types (the same twice for one type), its base
/// stats and its abilities (game numbers; the first one is the one a form change gives), the
/// EVs beating it gives, and its growth curve (Engine 3's rewards: the EXP a level needs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormData {
    pub types: [u8; 2],
    pub base: duo_engine::party::Stats,
    pub abilities: Vec<u16>,
    pub ev_yield: duo_engine::party::Stats,
    /// Index into [`Lookup::curves`] (`None` = not known: Medium Fast, level³, is used).
    pub curve: Option<usize>,
    /// Its base EXP yield (battler's `base_exp_yield`: what beating one gives; the Pocket
    /// Dimension's work EXP, Q19a, through crate::pocket_dex).
    pub base_exp: u16,
    /// It doesn't evolve any further (battler's `evos` is empty): the Pocket Dimension's star
    /// (crate::pocket_dex, duo_pocket::stars).
    pub fully_evolved: bool,
}

impl FormData {
    /// Its types, each once (one or two): what the Veteran affix picks from
    /// (`duo_engine::affixes`).
    pub fn own_types(&self) -> Vec<u8> {
        if self.types[0] == self.types[1] { vec![self.types[0]] } else { self.types.to_vec() }
    }
}

/// Names (by battler's id rule: "Will-O-Wisp" = "willowisp") → game numbers.
#[derive(Debug, Clone, Default)]
pub struct Lookup {
    moves: HashMap<String, u16>,
    abilities: HashMap<String, u16>,
    items: HashMap<String, u16>,
    /// A species' own name (form 0) → its number.
    species: HashMap<String, u16>,
    /// Any species or form name → (species, form).
    forms: HashMap<String, (u16, u8)>,
    /// Each move's type (game numbers).
    pub move_types: HashMap<u16, u8>,
    /// The attacks an affix may need to do anything (`duo_engine::affixes::Needs`): the ones that hit every foe
    /// next to the user, and the sound ones.
    pub spread_attacks: HashSet<u16>,
    pub sound_attacks: HashSet<u16>,
    /// Each (species, form)'s types, base stats, abilities.
    pub form_data: HashMap<(u16, u8), FormData>,
    /// The growth curves in use: the EXP each level 0–100 needs (`curves[k][level]`). battler's
    /// six (Erratic, Fast, Medium Fast, Medium Slow, Slow, Fluctuating) are the game's.
    pub curves: Vec<Vec<u32>>,
}

impl Lookup {
    /// These legendaries' affixes on a Pokémon with these moves, the one whose aura shows first
    /// ([`Affixes::auras`]).
    pub fn auras(&self, affixes: &Affixes, moves: &[u16]) -> Vec<u8> {
        affixes.auras(|needs| {
            let attacks = match needs {
                Needs::Spread => &self.spread_attacks,
                Needs::Sound => &self.sound_attacks,
            };
            moves.iter().any(|m| attacks.contains(m))
        })
    }

    pub fn add_move(&mut self, name: &str, id: u16, typ: Option<u8>) {
        self.moves.insert(battler_id(name), id);
        if let Some(t) = typ {
            self.move_types.insert(id, t);
        }
    }

    pub fn add_ability(&mut self, name: &str, id: u16) {
        self.abilities.insert(battler_id(name), id);
    }

    pub fn add_item(&mut self, name: &str, id: u16) {
        self.items.insert(battler_id(name), id);
    }

    pub fn add_species(&mut self, name: &str, species: u16, form: u8) {
        if form == 0 {
            self.species.entry(battler_id(name)).or_insert(species);
        }
        self.forms.entry(battler_id(name)).or_insert((species, form));
    }

    /// A move's number (0 = unknown). A move the game has no number for but Metronome can call
    /// gets the number Engine 8 gave it past ours (622+, `StandIns`): its name and "X used Y!"
    /// texts are in the game there, nothing else is (see [`state_move`]).
    pub fn move_id(&self, name: &str) -> u16 {
        let id = battler_id(name);
        if let Some(&n) = self.moves.get(&id) {
            return n;
        }
        stand_ins().by_name.get(&id).map_or(0, |s| s.number)
    }

    pub fn ability(&self, name: &str) -> u16 {
        self.abilities.get(&battler_id(name)).copied().unwrap_or(0)
    }

    pub fn item(&self, name: &str) -> u16 {
        self.items.get(&battler_id(name)).copied().unwrap_or(0)
    }

    /// A species' own number by its name, form names not included (0 = unknown).
    pub fn species(&self, name: &str) -> u16 {
        self.species.get(&battler_id(name)).copied().unwrap_or(0)
    }

    /// (species, form) for the engine's species name ("Charizard-Mega-X" → (6, 1)); (0, 0)
    /// when unknown.
    pub fn form(&self, name: &str) -> (u16, u8) {
        if let Some(&f) = self.forms.get(&battler_id(name)) {
            return f;
        }
        (self.species(name), 0)
    }

    /// The least EXP a Pokémon of this species / form has at `level` (the game's
    /// `PML_UtilGetPkmLvExp`). A form without data of its own uses its species' curve.
    pub fn exp_at(&self, species: u16, form: u8, level: u8) -> u32 {
        let level = level.min(100);
        match self.curve(species, form) {
            Some(curve) => curve[usize::from(level)],
            None => u32::from(level).pow(3), // Medium Fast
        }
    }

    /// The level a Pokémon of this species / form is at with `exp` EXP (1–100).
    pub fn level_from_exp(&self, species: u16, form: u8, exp: u32) -> u8 {
        // Rust note: `(1..=100u8).rev()` counts down from 100; `find` stops at the first level
        // whose EXP is reached.
        (1..=100u8).rev().find(|&l| self.exp_at(species, form, l) <= exp).unwrap_or(1)
    }

    /// A form's data: (species, form)'s own, else the species' base form's (forms our data
    /// doesn't list battle with the base form's numbers).
    pub fn form_of(&self, species: u16, form: u8) -> Option<&FormData> {
        self.form_data.get(&(species, form)).or_else(|| self.form_data.get(&(species, 0)))
    }

    fn curve(&self, species: u16, form: u8) -> Option<&Vec<u32>> {
        let data = self.form_data.get(&(species, form)).filter(|d| d.curve.is_some());
        let data = data.or_else(|| self.form_data.get(&(species, 0)))?;
        self.curves.get(data.curve?)
    }

    /// The whole table from our name table and battler's data (about 0.1 s: once per engine).
    pub fn from_engine(engine: &Engine, names: &Names) -> Result<Self> {
        let dex = engine.dex()?;
        let mut out = Lookup::default();
        for id in names.moves.ids() {
            let Some(name) = names.moves.name(id) else { continue };
            // Rust note: `.ok()` turns a `Result` into an `Option` (an error becomes `None`):
            // a move battler doesn't know simply has no type here.
            let data = dex.moves.get(name).ok();
            out.add_move(name, id, data.as_ref().and_then(|m| names.type_id(m.data.primary_type)));
            if let Some(m) = data.filter(|m| m.data.category != MoveCategory::Status) {
                if matches!(m.data.target, MoveTarget::AllAdjacentFoes | MoveTarget::AllAdjacent) {
                    out.spread_attacks.insert(id);
                }
                if m.data.flags.contains(&MoveFlag::Sound) {
                    out.sound_attacks.insert(id);
                }
            }
        }
        // Engine 8: the moves only Metronome can call have numbers past ours (their type for `2D`)
        for (id, st) in &stand_ins().by_name {
            if st.number == 0 {
                continue;
            }
            if let Some(t) = dex.moves.get(id).ok().and_then(|m| names.type_id(m.data.primary_type)) {
                out.move_types.insert(st.number, t);
            }
        }
        for id in names.abilities.ids() {
            if let Some(name) = names.abilities.name(id) {
                out.add_ability(name, id);
            }
        }
        for id in names.items.ids() {
            if let Some(name) = names.items.name(id) {
                out.add_item(name, id);
            }
        }
        for (species, form) in names.species_forms() {
            let Some(name) = names.species(species, form) else { continue };
            out.add_species(name, species, form);
            let Ok(data) = dex.species.get(name) else { continue };
            let d = &data.data;
            let first = names.type_id(d.primary_type).unwrap_or(0);
            let second = d.secondary_type.and_then(|t| names.type_id(t)).unwrap_or(first);
            let abilities = d.abilities.iter().map(|a| names.abilities.id(a).unwrap_or(0)).collect();
            // the growth curve as a table of 101 levels; the same table is kept once
            let table: Vec<u32> = (0..=100u8).map(|l| d.leveling_rate.exp_at_level(l.max(1))).collect();
            let curve = match out.curves.iter().position(|c| *c == table) {
                Some(k) => k,
                None => {
                    out.curves.push(table);
                    out.curves.len() - 1
                }
            };
            out.form_data.insert(
                (species, form),
                FormData {
                    types: [first, second],
                    base: (&d.base_stats).into(),
                    abilities,
                    ev_yield: (&d.ev_yield).into(),
                    curve: Some(curve),
                    base_exp: d.base_exp_yield,
                    fully_evolved: d.evos.is_empty(),
                },
            );
        }
        Ok(out)
    }
}

// --- Engine 8: stand-in animations (docs/BATTLE_ENGINE.md "Engine 8") ----------------------------

/// The table tools/engine/move_stand_ins.py writes: for each move the game can't animate (ours
/// 560-621, battler's moves past them) the Gen 5 move whose animation it borrows.
///
/// Rust note: `include_str!` pastes the JSON into the program when it's compiled, so the table
/// needs no file at run time (like core's names.json).
const STAND_INS: &str = include_str!("../../core/data/move_stand_ins.json");

/// One move without an animation of its own.
#[derive(Debug, Clone, Copy, Default)]
pub struct StandIn {
    /// The number its name / "used" texts have in the game (ours, or 622+ for a move only
    /// Metronome can call; 0 = none: it can't come up).
    pub number: u16,
    /// The Gen 5 move (1-559) whose animation it plays, and whose number the clients' state
    /// gets when the move has no data in the game.
    pub stand_in: u16,
}

/// The stand-in table, parsed once.
#[derive(Debug, Default)]
pub struct StandIns {
    /// The last move with an animation of its own (559).
    pub last_animated: u16,
    pub by_number: HashMap<u16, StandIn>,
    /// battler id -> the move (its `number` past ours, or 0).
    pub by_name: HashMap<String, StandIn>,
}

/// The table (parsed the first time it's asked for).
///
/// Rust note: `OnceLock` holds a value made the first time `get_or_init` runs; every later call
/// gets the same one. It's safe to share between threads (the engine's panel thread uses it too).
pub fn stand_ins() -> &'static StandIns {
    static TABLE: OnceLock<StandIns> = OnceLock::new();
    TABLE.get_or_init(|| {
        let v: serde_json::Value = serde_json::from_str(STAND_INS).expect("move_stand_ins.json");
        let num =
            |v: &serde_json::Value, k: &str| v.get(k).and_then(serde_json::Value::as_u64).unwrap_or(0) as u16;
        let mut t = StandIns { last_animated: num(&v, "last_animated"), ..Default::default() };
        if let Some(map) = v["by_number"].as_object() {
            for (k, e) in map {
                if let Ok(n) = k.parse::<u16>() {
                    t.by_number.insert(n, StandIn { number: n, stand_in: num(e, "stand_in") });
                }
            }
        }
        if let Some(map) = v["by_name"].as_object() {
            for (k, e) in map {
                t.by_name
                    .insert(k.clone(), StandIn { number: num(e, "number"), stand_in: num(e, "stand_in") });
            }
        }
        t
    })
}

/// The animation to play for a move: its own (1-559), else its stand-in's; `mv` 0 (a move the
/// game doesn't know, by name) = the stand-in found by name, Pound (1) when there is none.
pub fn anim_move(mv: u16, name: &str) -> u16 {
    let t = stand_ins();
    if mv != 0 && mv <= t.last_animated {
        return mv;
    }
    if let Some(s) = t.by_number.get(&mv) {
        return s.stand_in;
    }
    t.by_name.get(&battler_id(name)).map_or(1, |s| s.stand_in)
}

/// The number the clients' state gets for a move (`18`, `33`, `2D`, the move conditions): ours
/// (1-621, the game has its data), else the stand-in's (622+ have names only).
pub fn state_move(mv: u16) -> u16 {
    if (1..=GAME_LAST_MOVE).contains(&mv) {
        return mv;
    }
    let t = stand_ins();
    t.by_name.values().find(|s| s.number == mv && mv != 0).map_or(mv, |s| s.stand_in)
}

/// Our last move number: moves 1-621 have data in the game (src/moves).
pub const GAME_LAST_MOVE: u16 = 621;
