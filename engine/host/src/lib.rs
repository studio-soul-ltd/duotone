//! The battle engine's host: one game battle run on the engine, through the game's relay.
//!
//! The game's battle server is a relay when our emulator attaches an engine
//! (`src/code/engine/relay.cpp`, mailbox `IRONENGN`): it publishes the battle clients' answers
//! and waits for a request. This crate is everything the emulator needs between the two, so
//! the C++ glue stays thin (copy the mailbox in, the request out):
//!
//! - [`scq`]: the server command codec (the byte stream adapter command 8 carries);
//! - [`translate`]: the engine's log lines → server commands (the translator, first
//!   ported from the Python `tools/engine/translate.py`, now removed);
//! - [`lookup`]: the game's numbers the translator needs (moves' types, forms' stats);
//! - the game's own Pokémon bytes (the encrypted 220-byte party Pokémon, the battle's
//!   `BattleMon`) come from the game data reader ([`duo_reader::mon`], [`duo_reader::battle`]),
//!   shared with the app's screens;
//! - [`mailbox`]: the relay's mailbox bytes (`IRONENGN`) → a [`Snapshot`];
//! - [`ai_levels`]: each trainer's Foe AI level and archetype (src/vgc/ai_levels.json);
//! - [`rewards`]: what a battle gives (EXP with the level cap, banked EXP, EVs, the Amulet
//!   Coin), the game's way (Engine 3);
//! - [`ev_ceiling`]: the badge-paced EV ceiling (Pocket piece 7) for battles, trainers' teams,
//!   the island and the app's stat training;
//! - [`ev_change`]: how far a player may lower and raise a Pokémon's EVs by hand;
//! - [`level_sync`]: a Pokémon battling at another level (above its player's level cap: at the
//!   cap; VS: at 50), its numbers by the game's formula and its HP's share both ways;
//! - [`host`]: the state machine ([`Host::step`]: a snapshot in, a request out); with
//!   [`Host::new_remote`] it also runs a **Battle together** / **VS battle** for the guest's game
//!   (Engine 5);
//! - [`follower`]: when the follower Pokémon runs off and what it finds (docs/FOLLOWERS_PLAN.md);
//! - [`guest`]: the guest's side of such a battle: its relay driven by the host's requests;
//! - [`link`]: a battle on the engine as the app holds it ([`Link`]): the whole Battle link of one
//!   game (finds the mailbox, answers the game, reads and writes Game memory, runs the Host or
//!   the Guest), given only "read and write Game memory" and one call a frame;
//! - [`pocket_dex`]: the Pocket Dimension's `Dex` for real Pokémon (a stored record decoded by
//!   the reader, its species' types, base EXP and curve from [`lookup`]);
//! - [`prop_finds`]: outfit props found in the runs and by the follower: which one, and how often
//!   (docs/DRESS_UP_PLAN.md);
//! - [`runs`]: a dungeon run's effects in its battles (the roll handed in, the host's own effects:
//!   docs/DUNGEON_REVAMP.md);
//! - [`wire`]: what travels between the two (the text the co-op relay carries).
//!
//! Why a crate of its own (not modules in `core`): `core` is our wrapper round battler and
//! knows nothing of the DS; everything here is about the game's side (its bytes, its numbers,
//! its relay). The C API (`capi`) builds on both. docs/BATTLE_ENGINE.md "Engine 2: the host".

pub mod ai_levels;
pub mod candies;
pub mod dungeons;
pub mod ev_ceiling;
pub mod ev_change;
pub mod exp_candies;
pub mod follower;
pub mod guest;
pub mod host;
pub mod level_sync;
pub mod link;
pub mod lookup;
pub mod loot;
pub mod mailbox;
pub mod panel;
pub mod pocket_dex;
pub mod prop_finds;
pub mod recorder;
pub mod rewards;
pub mod runs;
pub mod scq;
pub mod tier_lists;
pub mod translate;
pub mod wire;

pub use guest::Guest;
pub use host::{
    Answer, EndMon, Host, HostData, HostSetup, MonBytes, RemoteKind, RemoteSetup, Request, Snapshot,
};
pub use link::Link;
