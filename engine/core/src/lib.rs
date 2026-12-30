//! Duotone's battle engine: the rules of every battle, run by our emulator rather than by the
//! game (docs/BATTLE_ENGINE.md; the decision: docs/adr/0001-battles-on-the-battle-engine.md).
//!
//! We build on `battler`, a Rust Pokémon battle engine (MIT): it knows every move, ability and
//! item through Gen 9, Mega Evolution included. This crate is our side of it:
//!
//! - [`Engine`] loads the battle data once (about 2 s), then starts any number of battles;
//! - [`Battle`] is one battle: send each player's choice, read the log of what happened;
//! - [`Setup`] describes a battle in our words (singles / doubles / triples, who is on each
//!   side, Mega Evolution on or off) and turns it into battler's options.
//!
//! The game side (the translator, Engine 2) will turn the game's battle setup into a [`Setup`],
//! and the engine's log lines into what the game's battle screens show.

pub mod affixes;
pub mod ai;
pub mod currency;
pub mod data;
pub mod dungeons;
pub mod names;
pub mod own_items;
pub mod party;
pub mod party_tier;
pub mod record;
pub mod run_effects;
pub mod stats;

use std::path::Path;

use anyhow::{Context, Result};
use battler::{
    BattleType, CoreBattleEngineOptions, CoreBattleOptions, DataStore, ExperienceOptions, FieldData,
    FormatData, PlayerData, PlayerDex, PlayerOptions, PlayerType, PublicCoreBattle, SideData, TeamData,
    WildPlayerOptions,
};
use serde::{Deserialize, Serialize};

/// Where [`Engine::load_default`] looks without `DUO_ENGINE_DATA`: the folder `make engine-setup`
/// fetched, on this machine.
#[cfg(not(feature = "release"))]
fn default_data_dir() -> String {
    // Rust note: `env!` reads a variable when this crate is *compiled*: Cargo sets
    // CARGO_MANIFEST_DIR to this crate's folder (engine/core).
    format!("{}/../../third_party/battler/battle-data/data", env!("CARGO_MANIFEST_DIR"))
}

/// The player build: no build machine path in the program (`--remap-path-prefix` can't reach an
/// `env!` string); the app always passes its own folder to [`Engine::load`] anyway.
#[cfg(feature = "release")]
fn default_data_dir() -> String {
    String::from("engine-data")
}

/// The battle data (Pokémon, moves, abilities, items, the type chart), loaded once.
pub struct Engine {
    data: data::Data,
}

impl Engine {
    /// Loads the data folder (battler's `battle-data/data`).
    pub fn load(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref();
        let data =
            data::Data::load(dir).with_context(|| format!("loading battle data from {}", dir.display()))?;
        Ok(Self { data })
    }

    /// The data folder fetched by `make engine-setup`, or `DUO_ENGINE_DATA` if it's set.
    /// (For tests and tools on this machine; the app passes its own folder to [`Engine::load`].)
    pub fn load_default() -> Result<Self> {
        let dir = std::env::var("DUO_ENGINE_DATA").unwrap_or_else(|_| default_data_dir());
        Self::load(dir)
    }

    /// Starts a battle (the Pokémon are sent out; the first choices are then asked for).
    ///
    /// Rust note: `'_` ties the battle's lifetime to `&self`: a [`Battle`] borrows the engine's
    /// data, so the engine must outlive every battle made from it. The compiler checks that.
    pub fn start(&self, setup: &Setup) -> Result<Battle<'_>> {
        self.start_inner(setup, None)
    }

    /// Starts a battle with **Team preview** and **Pick four** (GLOSSARY.md): every player sees
    /// the other side's whole team, then picks `pick` of their own to battle with (battler's
    /// rules "Team Preview" and "Picked Team Size"). The battle then waits for each player's
    /// `team 0 3 1 2` choice (party slots, the first ones lead); a player with `pick` or fewer
    /// Pokémon brings them all. After the last pick the Pokémon are sent out as in
    /// [`Engine::start`], and each player's team is only the picked ones, in the order picked
    /// (docs/BATTLE_ENGINE.md "Engine 14: Pick four").
    pub fn start_picking(&self, setup: &Setup, pick: usize) -> Result<Battle<'_>> {
        self.start_inner(setup, Some(pick))
    }

    /// Starts a battle with these extras: `pick` = Team preview and Pick four
    /// ([`Engine::start_picking`]), `allow_pass` = a player may answer `pass` for a Pokémon that
    /// could still act (it then does nothing that turn). A **Battle together** needs it: when the
    /// guest's connection drops, the host carries on with the guest's Pokémon idle
    /// (docs/BATTLE_ENGINE.md "Engine 5").
    pub fn start_with(&self, setup: &Setup, pick: Option<usize>, allow_pass: bool) -> Result<Battle<'_>> {
        self.start_options(setup, pick, allow_pass)
    }

    fn start_inner(&self, setup: &Setup, pick: Option<usize>) -> Result<Battle<'_>> {
        self.start_options(setup, pick, false)
    }

    fn start_options(&self, setup: &Setup, pick: Option<usize>, allow_pass: bool) -> Result<Battle<'_>> {
        // Engine 11: a battle always has a seed (one is made when none is given), so its record
        // can be played again (record.rs)
        let mut setup = setup.clone();
        let seed = *setup.seed.get_or_insert_with(record::fresh_seed);
        let (mut options, teams) = setup.to_battler()?;
        options.seed = Some(seed);
        if let Some(pick) = pick {
            options.format.rules.push("Team Preview".to_owned());
            options.format.rules.push(format!("Picked Team Size = {pick}"));
        }
        let engine_options = CoreBattleEngineOptions {
            log_time: false,
            allow_pass_for_unfainted_mon: allow_pass,
            ..Default::default()
        };
        let data: &dyn DataStore = &self.data;
        let mut inner = PublicCoreBattle::new(options, data, engine_options)?;
        for (player, team) in teams {
            inner.update_team(&player, team)?;
        }
        inner.start()?;
        let rec = record::Recording { setup, pick, allow_pass, choices: Vec::new() };
        Ok(Battle { inner, rec: Some(Box::new(rec)) })
    }

    /// battler's look-up of the data by name (species, moves, abilities, items), for checks
    /// such as "does battler know every name in our table" (tests/names.rs).
    pub fn dex(&self) -> Result<battler::Dex<'_>> {
        battler::Dex::new(&self.data)
    }
}

/// How many Pokémon each side has out at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Singles,
    Doubles,
    Triples,
}

/// Who a player is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The person playing (gets EXP, can catch, has a bag).
    Player,
    /// A trainer the player battles.
    Trainer,
    /// A wild Pokémon (can be caught, can flee).
    Wild,
}

/// One player in a battle and their team (battler's team format: species, ability, moves,
/// item, level, …).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Player {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub team: TeamData,
}

/// A battle described in our words.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setup {
    pub format: Format,
    /// The random seed: the same seed and the same choices give the same battle.
    pub seed: Option<u64>,
    /// Mega Evolution allowed (a Pokémon holding its Mega Stone, once per battle and player).
    #[serde(default)]
    pub mega: bool,
    /// The two sides; two players on a side = a multi battle (a [`Format::Doubles`]): they have a
    /// place each, and a player alone on the other side has both of its places.
    pub sides: [Vec<Player>; 2],
    /// The run's effects in this battle (docs/DUNGEON_REVAMP.md, [`run_effects`]): buffs and
    /// debuffs on side 0 (the player's), neutral ones on the field, from the battle's start.
    /// Empty outside a dungeon run (and in every VS battle).
    #[serde(default)]
    pub run_effects: run_effects::Roll,
}

impl Setup {
    /// battler's options for this battle, and each player's team.
    fn to_battler(&self) -> Result<(CoreBattleOptions, Vec<(String, TeamData)>)> {
        let multi = self.sides.iter().any(|s| s.len() > 1);
        let battle_type = match (self.format, multi) {
            (Format::Singles, false) => BattleType::Singles,
            (Format::Doubles, false) => BattleType::Doubles,
            (Format::Triples, false) => BattleType::Triples,
            (Format::Doubles, true) => BattleType::Multi,
            (f, true) => anyhow::bail!("{f:?} with two players on one side isn't a battle type"),
        };
        let mut rules = Vec::new();
        if self.mega {
            rules.push("Mega Evolution".to_owned());
        }
        if self.sides.iter().flatten().any(|p| p.kind == Kind::Player) {
            // the person playing may use items from their bag (Potions, X items, Poké Balls):
            // battler's choice `item potion,-1` (docs/BATTLE_ENGINE.md "Engine 2: catching and
            // bag items")
            rules.push("Bag Items".to_owned());
        }
        // the run's effects: a format rule each puts it on at the battle's start; an endless
        // weather is also the field's default (it comes back whenever another one ends)
        let (run_rules, run_weather) = self.run_effects.battle_rules();
        rules.extend(run_rules);
        let mut teams = Vec::new();
        // Rust note: a closure (`|side| …`) is a small unnamed function; this one also pushes
        // into `teams`, which it borrows from the code around it.
        let mut side = |players: &Vec<Player>, name: &str| SideData {
            name: name.to_owned(),
            players: players
                .iter()
                .map(|p| {
                    teams.push((p.id.clone(), p.team.clone()));
                    PlayerData {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        player_type: match p.kind {
                            Kind::Player => PlayerType::Protagonist,
                            Kind::Trainer => PlayerType::Trainer,
                            Kind::Wild => PlayerType::Wild(WildPlayerOptions::default()),
                        },
                        player_options: PlayerOptions {
                            // battler's own bag stays empty: the game's Bag screen offers only
                            // what the player has, and the game takes the item out (through our
                            // relay), so battler takes any item it is told to use
                            has_strict_bag: false,
                            // Black 2's experience: a held Exp. Share takes half (split among
                            // the holders, benched or not), the participants split the rest, a
                            // trainer's Pokémon gives ×1.5, no friendship bonus (our battler
                            // fork's `gen5`; docs/BATTLE_ENGINE.md "Engine 3: rewards")
                            experience: ExperienceOptions { gen5: true, ..Default::default() },
                            // a multi battle's player alone on its side (our battler fork's
                            // `active_positions`; docs/BATTLE_ENGINE.md "Engine 4: battle types")
                            active_positions: (multi && players.len() == 1).then_some(2),
                            ..Default::default()
                        },
                        team: TeamData::default(),
                        dex: PlayerDex::default(),
                    }
                })
                .collect(),
        };
        let side_1 = side(&self.sides[0], "Side 1");
        let side_2 = side(&self.sides[1], "Side 2");
        let options = CoreBattleOptions {
            seed: self.seed,
            format: FormatData { battle_type, rules },
            field: FieldData { weather: run_weather, ..FieldData::default() },
            side_1,
            side_2,
        };
        Ok((options, teams))
    }
}

/// One battle in progress.
pub struct Battle<'d> {
    inner: PublicCoreBattle<'d>,
    /// Engine 11: the setup and every choice, for a replay (record.rs). `None` in a copy: the
    /// Foe AI and the panel make many copies a turn and need none.
    ///
    /// Rust note: `Box` puts the value on the heap, so a `Battle` stays small to move around.
    rec: Option<Box<record::Recording>>,
}

impl<'d> Battle<'d> {
    /// An exact copy of the battle as it is now, for looking ahead (the Foe AI, Engine 6): given
    /// the same choices, the copy plays out exactly like the original, random rolls included
    /// (the random number generator is copied in its current state). Every Pokémon, move,
    /// effect, the queue and the log are copied; the copy still borrows the same engine data.
    /// ~0.05 ms. It comes from our fork of battler (`PublicCoreBattle::try_clone`,
    /// docs/BATTLE_ENGINE.md "Engine 1").
    ///
    /// To keep the copy from knowing the real battle's coming rolls, the AI should reseed it
    /// before it plays ahead (not done here: the copy is exact on purpose).
    pub fn try_clone(&self) -> Result<Battle<'d>> {
        Ok(Battle { inner: self.inner.try_clone()?, rec: None })
    }

    /// The players the engine is waiting on (each must send a choice before the turn runs).
    pub fn waiting_for(&self) -> Vec<String> {
        self.inner.active_requests().map(|(player, _)| player).collect()
    }

    /// What a player can choose now, as battler's request (JSON): their Pokémon, moves, PP,
    /// targets, whether they can Mega Evolve, switch, …
    pub fn request(&self, player: &str) -> Result<Option<serde_json::Value>> {
        Ok(match self.inner.request_for_player(player)? {
            Some(request) => Some(serde_json::to_value(request)?),
            None => None,
        })
    }

    /// Sends a player's choice, in battler's words: `move 0,2` (first move at target 2),
    /// `move 0,mega` (Mega Evolve and use it), `switch 3`, `pass`, …; several Pokémon are
    /// separated by `;`. An invalid choice is an error and changes nothing.
    pub fn choose(&mut self, player: &str, choice: &str) -> Result<()> {
        // (the log length and turn before it, for the record: a copy has no record and pays nothing)
        let before = self.rec.as_ref().map(|_| (self.inner.full_log().count(), self.inner.turn()));
        let result = self.inner.set_player_choice(player, choice);
        if let (Some(rec), Some((log_at, turn))) = (self.rec.as_mut(), before) {
            rec.choices.push(record::Choice {
                player: player.to_owned(),
                choice: choice.to_owned(),
                turn,
                log_at,
                refused: result.as_ref().err().map(|e| format!("{e:#}")),
            });
        }
        result
    }

    /// The log lines written since the last call (`move|mon:…|name:…`, `damage|…`,
    /// `mega|mon:…|species:…`, `turn|turn:2`, …).
    pub fn new_log(&mut self) -> Vec<String> {
        self.inner.new_log_entries().map(str::to_owned).collect()
    }

    /// Every log line since the start.
    pub fn full_log(&self) -> Vec<String> {
        self.inner.full_log().map(str::to_owned).collect()
    }

    pub fn turn(&self) -> u64 {
        self.inner.turn()
    }

    pub fn ended(&self) -> bool {
        self.inner.ended()
    }

    /// Each of a player's Pokémon as it is now (after the battle: as it leaves it), in the
    /// game's numbers, in party order (party.rs: what battler keeps and what it doesn't).
    pub fn party_after(&mut self, player: &str, names: &names::Names) -> Result<Vec<party::MonAfter>> {
        let data = self.inner.player_data(player)?;
        let mut mons = data
            .mons
            .iter()
            .map(|mon| party::MonAfter::from_battler(mon, names))
            .collect::<Result<Vec<_>>>()?;
        mons.sort_by_key(|m| m.slot);
        Ok(mons)
    }
}
