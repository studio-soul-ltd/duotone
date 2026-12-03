//! The battle engine's host: one game battle run on the engine, through the game's relay.
//!
//! The game's battle server is a relay when our emulator attaches an engine
//! (`src/code/engine/relay.cpp`, mailbox `IRONENGN`): it publishes the battle clients' answers
//! and waits for a request. This crate is everything the emulator needs between the two, so
//! the C++ glue stays thin (copy the mailbox in, the request out):
//!
//! - [`scq`]: the server command codec (the byte stream adapter command 8 carries);
//! - [`translate`]: the engine's log lines → server commands (the authoritative translator,
//!   ported from `tools/engine/translate.py`);
//! - [`lookup`]: the game's numbers the translator needs (moves' types, forms' stats);
//! - [`gamemon`]: the game's own Pokémon bytes (the encrypted 220-byte party Pokémon, the
//!   battle's `BattleMon`) into core's [`duo_engine::party::PartyMon`] and back;
//! - [`mailbox`]: the relay's mailbox bytes (`IRONENGN`) → a [`Snapshot`];
//! - [`ai_levels`]: each trainer's Foe AI level and archetype (src/vgc/ai_levels.json);
//! - [`rewards`]: what a battle gives (EXP with the level cap, banked EXP, EVs, the Amulet
//!   Coin), the game's way (Engine 3);
//! - [`host`]: the state machine ([`Host::step`]: a snapshot in, a request out); with
//!   [`Host::new_remote`] it also runs a **Battle together** / **VS battle** for the guest's game
//!   (Engine 5);
//! - [`guest`]: the guest's side of such a battle: its relay driven by the host's requests;
//! - [`wire`]: what travels between the two (the text the co-op relay carries).
//!
//! Why a crate of its own (not modules in `core`): `core` is our wrapper round battler and
//! knows nothing of the DS; everything here is about the game's side (its bytes, its numbers,
//! its relay). The C API (`capi`) builds on both. docs/BATTLE_ENGINE.md "Engine 2: the host".

pub mod ai_levels;
pub mod dungeons;
pub mod gamemon;
pub mod guest;
pub mod host;
pub mod lookup;
pub mod mailbox;
pub mod panel;
pub mod recorder;
pub mod rewards;
pub mod scq;
pub mod translate;
pub mod wire;

pub use guest::Guest;
pub use host::{
    Answer, EndMon, Host, HostData, HostSetup, MonBytes, RemoteKind, RemoteSetup, Request, Snapshot,
};
