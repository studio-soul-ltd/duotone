//! The Pocket Dimension's data files, read into the rules' types (`duo-pocket`): the rules read
//! no files and have no dependencies, so their data is read here, once, for every caller (the C
//! API hands it to the rules and to the island's view; islandview to its pictures).
//!
//! - [`catalog`]: the island's catalog (`src/pocket/catalog.json`): materials, machines, nodes,
//!   plants, crops, recipes, upgrades, clearing, carrying and picking (7.2 piece 6).
//! - [`land`]: the island's land (`src/pocket/island_land.json`): its size, the Places' areas,
//!   the scatter that covers it, the hand edits, the house's door.

pub mod catalog;
pub mod land;
