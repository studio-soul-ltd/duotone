//! The **Pretend game**: a stand-in for the game at the Battle link, with no emulator running.
//!
//! ```text
//! solo   one DS's relay and battle clients for a battle the engine hosts (snapshots in,
//!        requests carried out)
//! pair   the same for one DS of a Battle together / VS battle
//! shared two `pair` games in one shared battle: the host, the guest and the network between them
//! ds     the DS round either of them: Game memory with the relay's mailbox, the battle's set-up,
//!        the clients' PokeCon and Pokémon in it, the relay's own steps (Ask, the 16-frame wait,
//!        hostSeq, the end), and a clock the test controls. With it a test stands in for all four
//!        of the app's jobs: reading memory, writing memory, carrying co-op messages, and one
//!        call a frame with the time.
//! ```
//!
//! Rust note: every file in `tests/` is its own little program, so each one that says
//! `mod pretend;` compiles this module again and uses only part of it. `allow(dead_code)` keeps
//! the unused part from warning in each.
#![allow(dead_code)]

pub mod ds;
pub mod pair;
pub mod shared;
pub mod solo;
