//! The rules' own catalog for their tests: its ids, materials, machines and clearing rules.
//! **The one source of every test's numbers** (catalog review finding 3): the game runs on the
//! data file (`src/pocket/catalog.json`, read by duo-pocket-data: 7.2 piece 6), which started as
//! exactly this; Playwright's numbers go there, not here, so the tests' numbers stay put.
//!
//! It stays Rust, not a parsed copy of a data file: the rules' own unit tests use it, and
//! duo-pocket-data (which reads files) depends on this crate, so this crate can't use it without
//! a dependency cycle that would split the rules' types in two. duo-pocket-data's reader test
//! writes it as a file and reads it back (`the_reader_reads_every_field`), so no second copy is
//! kept by hand.
//!
//! The ids below are the data file's too, and append-only (the store's file keeps them; the
//! catalog's lock, src/pocket/catalog.lock.json, keeps every id with its key, and a test in
//! duo-pocket-data checks each id here still names the same thing). Moved out of catalog.rs
//! (review of 4c-3b branch 1, finding 5).

use super::{
    CarryRule, Catalog, Clearing, Crop, Effect, Group, GroupId, ItemId, MachineDef, MachineKind, MachineStep,
    MaterialId, PickRule, Plant, Recipe, Role, Thing, Upgrade, UpgradeId, Want, Works,
};
use crate::land::Obstacle;
use crate::types::Type;

/// Materials (the data file's ids).
pub const STONE: MaterialId = 0;
pub const IRON_ORE: MaterialId = 1;
/// From the dungeons only (the ore piece, F12: the station mine that also found it is retired).
pub const RIFT_CRYSTAL: MaterialId = 2;
/// From a cleared tree or stump (4c-1).
pub const WOOD: MaterialId = 3;
/// Made by the sawmill and the stonecutter (4c-2).
pub const PLANKS: MaterialId = 4;
pub const BRICKS: MaterialId = 5;
/// Dug from a clay pit (4c-3a).
pub const CLAY: MaterialId = 6;

/// Machines (4c-2).
pub const SAWMILL: MachineKind = 0;
pub const STONECUTTER: MachineKind = 1;
/// Nodes (4c-3a). The ore vein is the ore piece's big **ore stone** (F7, F15: seen from
/// afar, sized); its key stays `ore_vein` (keys never change).
pub const ORE_VEIN: MachineKind = 2;
pub const CLAY_PIT: MachineKind = 3;
/// The Mine (the ore piece, F10): a building over an ore stone.
pub const MINE: MachineKind = 4;
/// The crates (4c-3b, 9b).
pub const WOODEN_CRATE: MachineKind = 5;
pub const BRICK_CRATE: MachineKind = 6;
pub const IRON_CRATE: MachineKind = 7;
/// The Apricorn trees, one kind a colour (4c-3b, 7; D5's colours, in this order), and the berry
/// bush (8).
pub const APRICORN_TREES: [MachineKind; 7] = [8, 9, 10, 11, 12, 13, 14];
pub const BERRY_BUSH: MachineKind = 15;
/// The machines that make bag items (4c-3b, 9a).
pub const BALL_WORKSHOP: MachineKind = 16;
pub const STILL: MachineKind = 17;

/// The Apricorns (materials: Black 2 has no Apricorn item, D5), one a colour in
/// [`APRICORN_TREES`]' order: red, blue, black, white, yellow, green, pink.
pub const APRICORNS: [MaterialId; 7] = [7, 8, 9, 10, 11, 12, 13];
/// "Any Apricorn" (the Ball Workshop's input).
pub const APRICORN: GroupId = 0;
const APRICORN_COLOURS: [(&str, &str); 7] = [
    ("red", "Red"),
    ("blue", "Blue"),
    ("black", "Black"),
    ("white", "White"),
    ("yellow", "Yellow"),
    ("green", "Green"),
    ("pink", "Pink"),
];

/// Bag items the island makes (the game's item numbers).
pub const POKE_BALL: ItemId = 4;
pub const POTION: ItemId = 17;
pub const ORAN_BERRY: ItemId = 155;

/// The Grow job's moves and abilities (8b; the game's numbers).
pub const MOVE_GROWTH: u16 = 74;
pub const MOVE_SWEET_SCENT: u16 = 230;
pub const ABILITY_CHLOROPHYLL: u16 = 34;
pub const ABILITY_HONEY_GATHER: u16 = 118;
pub const ABILITY_HARVEST: u16 = 139;

/// Moves that help clear (the game's numbers).
pub const MOVE_CUT: u16 = 15;
pub const MOVE_HEADBUTT: u16 = 29;
pub const MOVE_STRENGTH: u16 = 70;
pub const MOVE_RAZOR_LEAF: u16 = 75;
pub const MOVE_DIG: u16 = 91;
pub const MOVE_ROCK_SMASH: u16 = 249;

/// Upgrades: the first badge's (7.2 row 8: a bigger bin, a second machine, more space).
/// **Upgrade 1 is retired** (the station mine's bigger cart, gone with the station mine: the ore
/// piece, F12): an old save may still list it as built (nothing reads it); never reuse its number.
/// **The game's catalog has only More space** (Playwright, 2026-12-20: badge upgrades dropped
/// except More space, buildings' own steps instead): 0, 2 and 4 are retired there too, so a save
/// may list them as built the same way. Their rules stay, tested on this catalog (the stat
/// machine may come back as a building).
pub const UP_FARM_BIN: UpgradeId = 0;
pub const UP_SECOND_MACHINE: UpgradeId = 2;
pub const UP_MORE_SPACE: UpgradeId = 3;
/// A stand-in for a later badge: a machine's second seat (Q24e).
pub const UP_MACHINE_SEAT: UpgradeId = 4;

impl Catalog {
    /// The tests' catalog (the data file's first numbers: `src/pocket/catalog.json` is the
    /// game's): three berries (Oran 155, Pecha 151, Sitrus 158), a few recipes and the first
    /// badge's three upgrades. The 4c times are D7's and F4's (2026-12-14: "much
    /// smaller"): a tree 15 s, a rock 25, a boulder 50, a stump 75 (a one-star Pokémon's), the
    /// Sawmill 5 s a batch, the Stonecutter 8, the ore stone 50, the clay pit 40 (alone or with a
    /// Pokémon that doesn't fit); the farms and the recipes keep Q9's. Pay doesn't follow them
    /// (F2: by time worked). The ore piece's (F10, F14): an ore rock 45 s, 2–3 Iron Ore and a
    /// Stone; the Mine 3 badges, 50 s a batch alone, three steps.
    pub fn stand_in() -> Catalog {
        Catalog {
            crops: vec![
                Crop { id: 0, item: 155, per_harvest: 3, seconds: 6 * 60 },
                Crop { id: 1, item: 151, per_harvest: 3, seconds: 10 * 60 },
                Crop { id: 2, item: 158, per_harvest: 2, seconds: 30 * 60 },
            ],
            recipes: vec![
                // Poké Ball (4), Potion (17), Antidote (18), Super Potion (26)
                Recipe {
                    id: 0,
                    inputs: vec![(STONE, 2), (IRON_ORE, 1)],
                    item: 4,
                    count: 1,
                    seconds: 60,
                    by_hand: true,
                },
                Recipe {
                    id: 1,
                    inputs: vec![(STONE, 1), (RIFT_CRYSTAL, 1)],
                    item: 17,
                    count: 1,
                    seconds: 90,
                    by_hand: true,
                },
                Recipe { id: 2, inputs: vec![(STONE, 2)], item: 18, count: 1, seconds: 60, by_hand: true },
                Recipe {
                    id: 3,
                    inputs: vec![(IRON_ORE, 2), (RIFT_CRYSTAL, 1)],
                    item: 26,
                    count: 1,
                    seconds: 5 * 60,
                    by_hand: false,
                },
            ],
            upgrades: vec![
                Upgrade {
                    id: UP_FARM_BIN,
                    key: "bigger_bin".into(),
                    badges: 1,
                    cost: vec![(STONE, 10)],
                    effect: Effect::FarmBin(2),
                },
                Upgrade {
                    id: UP_SECOND_MACHINE,
                    key: "second_machine".into(),
                    badges: 1,
                    cost: vec![(IRON_ORE, 8), (RIFT_CRYSTAL, 2)],
                    effect: Effect::Machine,
                },
                Upgrade {
                    id: UP_MORE_SPACE,
                    key: "more_space".into(),
                    badges: 1,
                    cost: vec![(STONE, 12)],
                    effect: Effect::Space(8),
                },
                Upgrade {
                    id: UP_MACHINE_SEAT,
                    key: "machine_seat".into(),
                    badges: 2,
                    cost: vec![(RIFT_CRYSTAL, 3)],
                    effect: Effect::MachineSeat,
                },
            ],
            materials: vec![
                (STONE, "Stone".into()),
                (IRON_ORE, "Iron Ore".into()),
                (RIFT_CRYSTAL, "Rift Crystal".into()),
                (WOOD, "Wood".into()),
                (PLANKS, "Planks".into()),
                (BRICKS, "Bricks".into()),
                (CLAY, "Clay".into()),
                (APRICORNS[0], "Red Apricorn".into()),
                (APRICORNS[1], "Blue Apricorn".into()),
                (APRICORNS[2], "Black Apricorn".into()),
                (APRICORNS[3], "White Apricorn".into()),
                (APRICORNS[4], "Yellow Apricorn".into()),
                (APRICORNS[5], "Green Apricorn".into()),
                (APRICORNS[6], "Pink Apricorn".into()),
            ],
            machines: stand_in_machines(),
            groups: vec![Group {
                id: APRICORN,
                key: "apricorn".into(),
                name: "Apricorn".into(),
                members: APRICORNS.iter().map(|&m| Thing::Material(m)).collect(),
            }],
            house_kinds: 10,
            crate_stack: 99,
            picking: PickRule {
                seconds: 6,
                moves: vec![MOVE_GROWTH, MOVE_SWEET_SCENT],
                abilities: vec![ABILITY_HARVEST, ABILITY_CHLOROPHYLL, ABILITY_HONEY_GATHER],
                grow_quarters: 1,
                grow_most: 4,
            },
            carry: CarryRule {
                load: 2,
                fitting: vec![Type::FIGHTING, Type::STEEL, Type::NORMAL],
                moves: vec![MOVE_STRENGTH],
                walk_seconds: 2,
                fly_seconds: 1,
            },
            clearing: stand_in_clearing(),
            keepers: Vec::new(),
        }
    }
}

/// The stand-in machines (4c-2 to 4c-3b): the Sawmill and Stonecutter, the ore stone and clay pit,
/// the Mine, the three crates (9b), the seven Apricorn trees and the berry bush (6-8), the Ball
/// Workshop and the Still (9a). The game's numbers are the data file's.
fn stand_in_machines() -> Vec<MachineDef> {
    let mut all = vec![
        MachineDef {
            kind: SAWMILL,
            key: "sawmill".into(),
            name: "Sawmill".into(),
            size: (2, 2),
            cost: vec![(WOOD, 10)],
            badges: 0,
            role: Role::Machine {
                inputs: vec![(Want::material(WOOD), 2)],
                outputs: vec![(Thing::Material(PLANKS), 1)],
                works: Works {
                    seconds: 5,
                    fitting: vec![Type::FIGHTING, Type::NORMAL, Type::STEEL],
                    moves: vec![MOVE_CUT, MOVE_STRENGTH],
                    holds: 10,
                    rate_alone: 1,
                    rate_worked: 1,
                },
            },
        },
        MachineDef {
            kind: STONECUTTER,
            key: "stonecutter".into(),
            name: "Stonecutter".into(),
            size: (2, 2),
            cost: vec![(PLANKS, 6)],
            badges: 0,
            role: Role::Machine {
                inputs: vec![(Want::material(STONE), 2)],
                outputs: vec![(Thing::Material(BRICKS), 1)],
                works: Works {
                    seconds: 8,
                    fitting: vec![Type::ROCK, Type::GROUND, Type::STEEL],
                    moves: vec![MOVE_ROCK_SMASH, MOVE_STRENGTH],
                    holds: 10,
                    rate_alone: 1,
                    rate_worked: 1,
                },
            },
        },
        MachineDef {
            kind: ORE_VEIN,
            key: "ore_vein".into(),
            name: "Ore Stone".into(),
            size: (1, 1),
            cost: Vec::new(),
            badges: 1,
            role: Role::Node {
                outputs: vec![(Thing::Material(IRON_ORE), 1)],
                works: Works {
                    seconds: 50,
                    fitting: vec![Type::ROCK, Type::STEEL, Type::GROUND, Type::DARK],
                    moves: vec![MOVE_ROCK_SMASH, MOVE_DIG],
                    holds: 10,
                    rate_alone: 0,
                    rate_worked: 1,
                },
                seen: true,
                sized: true,
            },
        },
        MachineDef {
            kind: CLAY_PIT,
            key: "clay_pit".into(),
            name: "Clay Pit".into(),
            size: (1, 1),
            cost: Vec::new(),
            // no badge: clay makes the bottles every heal needs, so a new player can
            // make heals before the first Gym (Playwright, 2026-12-17)
            badges: 0,
            role: Role::Node {
                outputs: vec![(Thing::Material(CLAY), 2)],
                works: Works {
                    seconds: 40,
                    fitting: vec![Type::GROUND, Type::WATER],
                    moves: vec![MOVE_DIG],
                    holds: 10,
                    rate_alone: 0,
                    rate_worked: 1,
                },
                seen: false,
                sized: false,
            },
        },
        MachineDef {
            kind: MINE,
            key: "mine".into(),
            name: "Mine".into(),
            size: (3, 3),
            cost: vec![(STONE, 20), (PLANKS, 10)],
            badges: 3,
            role: Role::Building {
                over: ORE_VEIN,
                works: Works {
                    seconds: 50,
                    fitting: vec![Type::ROCK, Type::STEEL, Type::GROUND, Type::DARK],
                    moves: vec![MOVE_ROCK_SMASH, MOVE_DIG],
                    holds: 20,
                    rate_alone: 1,
                    rate_worked: 3,
                },
                steps: vec![
                    MachineStep {
                        badges: 4,
                        cost: vec![(BRICKS, 10), (IRON_ORE, 10)],
                        rate_alone: 2,
                        rate_worked: 6,
                        holds: 20,
                    },
                    MachineStep {
                        badges: 5,
                        cost: vec![(BRICKS, 15), (PLANKS, 15)],
                        rate_alone: 2,
                        rate_worked: 6,
                        holds: 40,
                    },
                    MachineStep {
                        badges: 6,
                        cost: vec![(BRICKS, 20), (IRON_ORE, 30)],
                        rate_alone: 3,
                        rate_worked: 9,
                        holds: 40,
                    },
                ],
            },
        },
    ];
    let crate_def = |kind, key: &str, name: &str, cost: Vec<(MaterialId, u16)>, badges, kinds| MachineDef {
        kind,
        key: key.into(),
        name: name.into(),
        size: (1, 1),
        cost,
        badges,
        role: Role::Crate { kinds },
    };
    all.push(crate_def(WOODEN_CRATE, "wooden_crate", "Wooden Crate", vec![(PLANKS, 8)], 0, 10));
    all.push(crate_def(BRICK_CRATE, "brick_crate", "Brick Crate", vec![(BRICKS, 12)], 3, 20));
    all.push(crate_def(IRON_CRATE, "iron_crate", "Iron Crate", vec![(IRON_ORE, 10), (BRICKS, 6)], 5, 40));
    const TREE_KEYS: [&str; 7] = [
        "apricorn_red",
        "apricorn_blue",
        "apricorn_black",
        "apricorn_white",
        "apricorn_yellow",
        "apricorn_green",
        "apricorn_pink",
    ];
    let plant = |kind, key: &str, name: String, plant: Plant| MachineDef {
        kind,
        key: key.into(),
        name,
        size: (1, 1),
        cost: Vec::new(),
        badges: 0,
        role: Role::Plant(plant),
    };
    for k in 0..7 {
        let name = format!("{} Apricorn Tree", APRICORN_COLOURS[k].1);
        all.push(plant(
            APRICORN_TREES[k],
            TREE_KEYS[k],
            name,
            Plant {
                fruit: Thing::Material(APRICORNS[k]),
                seconds: 15 * 60,
                most: 6,
                pickers: vec![Type::GRASS, Type::BUG, Type::FLYING],
                seen: true,
            },
        ));
    }
    all.push(plant(
        BERRY_BUSH,
        "berry_bush",
        "Berry Bush".into(),
        Plant {
            fruit: Thing::Item(ORAN_BERRY),
            seconds: 10 * 60,
            most: 6,
            pickers: vec![Type::GRASS, Type::BUG],
            seen: false,
        },
    ));
    let maker = |kind, key: &str, name: &str, cost, inputs, outputs, fitting| MachineDef {
        kind,
        key: key.into(),
        name: name.into(),
        size: (2, 2),
        cost,
        badges: 0,
        role: Role::Machine {
            inputs,
            outputs,
            works: Works {
                seconds: 20,
                fitting,
                moves: Vec::new(),
                holds: 10,
                rate_alone: 1,
                rate_worked: 1,
            },
        },
    };
    all.push(maker(
        BALL_WORKSHOP,
        "ball_workshop",
        "Ball Workshop",
        vec![(PLANKS, 8)],
        vec![(Want::Group(APRICORN), 1), (Want::material(IRON_ORE), 1)],
        vec![(Thing::Item(POKE_BALL), 1)],
        vec![Type::STEEL, Type::ELECTRIC, Type::PSYCHIC],
    ));
    all.push(maker(
        STILL,
        "still",
        "Still",
        vec![(PLANKS, 6), (BRICKS, 4)],
        vec![(Want::item(ORAN_BERRY), 2)],
        vec![(Thing::Item(POTION), 1)],
        vec![Type::WATER, Type::POISON, Type::FIRE],
    ));
    all
}

/// How each obstacle is cleared (stand-ins: D7's and F4's times, the ore piece's ore rock).
fn stand_in_clearing() -> Vec<Clearing> {
    vec![
        Clearing {
            obstacle: Obstacle::Tree,
            name: "Tree".into(),
            fitting: vec![Type::GRASS, Type::BUG, Type::FIRE, Type::FIGHTING],
            badges: 0,
            seconds: 15,
            drops: vec![(WOOD, 3)],
            extra: Vec::new(),
            moves: vec![MOVE_CUT, MOVE_RAZOR_LEAF, MOVE_HEADBUTT],
        },
        Clearing {
            obstacle: Obstacle::Rock,
            name: "Rock".into(),
            fitting: vec![Type::ROCK, Type::GROUND, Type::FIGHTING, Type::STEEL],
            badges: 0,
            seconds: 25,
            drops: vec![(STONE, 2)],
            extra: Vec::new(),
            moves: vec![MOVE_ROCK_SMASH, MOVE_STRENGTH, MOVE_DIG],
        },
        Clearing {
            obstacle: Obstacle::Boulder,
            name: "Boulder".into(),
            fitting: vec![Type::ROCK, Type::GROUND, Type::FIGHTING, Type::STEEL],
            badges: 1,
            seconds: 50,
            drops: vec![(STONE, 5)],
            extra: Vec::new(),
            moves: vec![MOVE_STRENGTH, MOVE_ROCK_SMASH],
        },
        Clearing {
            obstacle: Obstacle::Stump,
            name: "Old stump".into(),
            fitting: vec![Type::GRASS, Type::BUG, Type::FIRE, Type::FIGHTING],
            badges: 3,
            seconds: 75,
            drops: vec![(WOOD, 6)],
            extra: Vec::new(),
            moves: vec![MOVE_CUT, MOVE_STRENGTH],
        },
        Clearing {
            obstacle: Obstacle::OreRock,
            name: "Ore rock".into(),
            fitting: vec![Type::ROCK, Type::GROUND, Type::FIGHTING, Type::STEEL],
            badges: 0,
            seconds: 45,
            drops: vec![(IRON_ORE, 2), (STONE, 1)],
            extra: vec![(IRON_ORE, 1)],
            moves: vec![MOVE_ROCK_SMASH],
        },
    ]
}
