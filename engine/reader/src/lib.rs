//! # duo-reader: the game data reader
//!
//! The one part of the Duotone app that finds the game's Pokémon and battle data in its memory
//! and decodes them, for every screen that shows them (GLOSSARY.md "Game data reader";
//! docs/GAME_DATA_READER.md). The battle engine's host uses the same decoder for the Pokémon it
//! reads and writes back.
//!
//! ```text
//! memory   GameMemory: "read the game's memory" (adapters: Ram, a slice of main RAM; RamDump, a
//!          saved dump; the app's C++ gives a read function through engine/capi)
//! mon      a Pokémon's record: PartyBytes (decrypt / encrypt, the engine's write-back fields,
//!          affixes, banked EXP) and Mon (everything a screen shows)
//! battle   the battle's own copy of a Pokémon (BattleMon)
//! save     where the Pokémon are: a party, the save's data in RAM (boxes, badges, Pokédex)
//! shared_party  the party as co-op sends it, and which version of it that is
//! heap     the game's heap blocks, found by name (its screens, the battle's set-up)
//! mailbox  a module's mailbox found in main RAM (every live copy; the links' one finder)
//! growth   a box Pokémon's level and stats (Gen 5's formulas)
//! edit     changes to one party record's bytes (EVs, level, moves): never the game's memory
//! tables   battle_data.tsv: names, moves, items, zones … read once
//! wardrobe the dressed Pokémon and the player's props (record 7 of our save block): its bytes
//! dressing the rules of the dressing room, over the wardrobe
//! store    the tables for every screen, hot-reloaded when the file or the icon folders change
//! ```
//!
//! Reading order: [`memory`], [`mon`], [`save`], [`tables`], [`store`]; the rest as needed.

pub mod battle;
pub mod bytes;
pub mod dressing;
pub mod edit;
pub mod ev_memory;
pub mod growth;
pub mod heap;
pub mod mailbox;
pub mod memory;
pub mod mon;
pub mod save;
pub mod shared_party;
pub mod store;
pub mod tables;
pub mod wardrobe;
