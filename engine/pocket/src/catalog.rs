//! The island's data: crops, the mine, recipes, materials and upgrades (docs/POCKET_DIMENSION.md
//! 7.2 rows 4, 6 and 8; Q9.3, Q13, Q16).
//!
//! The rules take a [`Catalog`] rather than knowing the data, so that 7.2 piece 6 (data and
//! stand-ins) can fill it from data files. [`Catalog::stand_in`] is a small one for the tests and
//! until that lands. **Every id here is append-only:** the store's file keeps them. A recipe's
//! inputs may change later: a queued bench order keeps what was paid for it, so a cancel gives
//! back exactly that.

/// An item in the game's bag (the game's item number).
pub type ItemId = u16;
/// A material in the pouch (Q16: our own numbers, not items).
pub type MaterialId = u16;
pub type CropId = u16;
pub type RecipeId = u16;
pub type UpgradeId = u16;

/// The longest a farm or mine cycle may take, in island seconds (Q9.3: 30 minutes).
pub const MAX_CYCLE_SECONDS: u32 = 30 * 60;
/// The longest a craft may take (Q9.3: instant to 5 minutes).
pub const MAX_CRAFT_SECONDS: u32 = 5 * 60;

/// What work makes: a bag item or a pouch material, and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Goods {
    pub what: Thing,
    pub count: u16,
}

/// A bag item or a pouch material.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Thing {
    Item(ItemId),
    Material(MaterialId),
}

/// A crop the farm can grow: a berry (a bag item).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crop {
    pub id: CropId,
    pub item: ItemId,
    /// Berries one harvest gives.
    pub per_harvest: u16,
    /// Island seconds a harvest takes an off-type worker (a fitting one: half).
    pub seconds: u32,
}

/// One thing the mine can bring up, and how likely it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ore {
    pub material: MaterialId,
    pub count: u16,
    /// Its share of the draws (the weights needn't add up to anything).
    pub weight: u32,
}

/// A workbench recipe (two or three ingredients, §4 "Crafting").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recipe {
    pub id: RecipeId,
    pub inputs: Vec<(MaterialId, u16)>,
    /// What it makes (a bag item: Q16, only finished crafts are items).
    pub item: ItemId,
    pub count: u16,
    /// Island seconds a craft takes an off-type worker (a fitting one: half).
    pub seconds: u32,
    /// The player can make it by hand at once, with nobody at the bench (§4).
    pub by_hand: bool,
}

/// What building an upgrade does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// The farms' bins hold this many more harvests.
    FarmBin(u8),
    /// The mines' carts hold this many more loads.
    MineCart(u8),
    /// Another stat machine; the player picks its stat (one machine a stat: Q24e).
    Machine,
    /// A machine gets a second seat: two Pokémon train at once (Q24e, later badges).
    MachineSeat,
    /// The first place holds this many more Pokémon.
    Space(u16),
}

/// An upgrade: fixed, paid in materials, done at once (Q9.1: not on a timer), offered once the
/// player has the badges (Q13: free order within each step).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upgrade {
    pub id: UpgradeId,
    pub badges: u8,
    pub cost: Vec<(MaterialId, u16)>,
    pub effect: Effect,
}

/// The data the rules run on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Catalog {
    pub crops: Vec<Crop>,
    pub ores: Vec<Ore>,
    /// Island seconds a mine load takes an off-type worker.
    pub mine_seconds: u32,
    pub recipes: Vec<Recipe>,
    pub upgrades: Vec<Upgrade>,
}

/// Stand-in materials (7.2 piece 6 names the real ~8).
pub const STONE: MaterialId = 0;
pub const IRON_ORE: MaterialId = 1;
pub const RIFT_CRYSTAL: MaterialId = 2;

/// Stand-in upgrades: the first badge's (7.2 row 8: a bigger bin, a second machine, more space).
pub const UP_FARM_BIN: UpgradeId = 0;
pub const UP_MINE_CART: UpgradeId = 1;
pub const UP_SECOND_MACHINE: UpgradeId = 2;
pub const UP_MORE_SPACE: UpgradeId = 3;
/// A stand-in for a later badge: a machine's second seat (Q24e).
pub const UP_MACHINE_SEAT: UpgradeId = 4;

impl Catalog {
    /// A small catalog for the tests and until piece 6's data: three berries (Oran 155, Pecha
    /// 151, Sitrus 158), a mine of stone / iron ore / rift crystal, a few recipes and the first
    /// badge's four upgrades. **Every number here is a stand-in, open for Playwright.**
    pub fn stand_in() -> Catalog {
        Catalog {
            crops: vec![
                Crop { id: 0, item: 155, per_harvest: 3, seconds: 6 * 60 },
                Crop { id: 1, item: 151, per_harvest: 3, seconds: 10 * 60 },
                Crop { id: 2, item: 158, per_harvest: 2, seconds: 30 * 60 },
            ],
            ores: vec![
                Ore { material: STONE, count: 3, weight: 6 },
                Ore { material: IRON_ORE, count: 2, weight: 3 },
                Ore { material: RIFT_CRYSTAL, count: 1, weight: 1 },
            ],
            mine_seconds: 20 * 60,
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
                Upgrade { id: UP_FARM_BIN, badges: 1, cost: vec![(STONE, 10)], effect: Effect::FarmBin(2) },
                Upgrade {
                    id: UP_MINE_CART,
                    badges: 1,
                    cost: vec![(STONE, 6), (IRON_ORE, 4)],
                    effect: Effect::MineCart(2),
                },
                Upgrade {
                    id: UP_SECOND_MACHINE,
                    badges: 1,
                    cost: vec![(IRON_ORE, 8), (RIFT_CRYSTAL, 2)],
                    effect: Effect::Machine,
                },
                Upgrade { id: UP_MORE_SPACE, badges: 1, cost: vec![(STONE, 12)], effect: Effect::Space(8) },
                Upgrade {
                    id: UP_MACHINE_SEAT,
                    badges: 2,
                    cost: vec![(RIFT_CRYSTAL, 3)],
                    effect: Effect::MachineSeat,
                },
            ],
        }
    }

    pub fn crop(&self, id: CropId) -> Option<&Crop> {
        self.crops.iter().find(|c| c.id == id)
    }

    pub fn recipe(&self, id: RecipeId) -> Option<&Recipe> {
        self.recipes.iter().find(|r| r.id == id)
    }

    pub fn upgrade(&self, id: UpgradeId) -> Option<&Upgrade> {
        self.upgrades.iter().find(|u| u.id == id)
    }

    /// The design's limits on the data: every timer inside Q9.3's (and not 0), ids unique, a
    /// mine with something to find. A list of what's wrong (empty = fine).
    ///
    /// The app checks the catalog it builds (piece 6: `debug_assert!(catalog.check().is_empty())`
    /// and a test over the data files); the rules don't rely on it to stay safe (a mine with
    /// nothing to find simply doesn't run).
    pub fn check(&self) -> Vec<String> {
        let mut wrong = Vec::new();
        for c in &self.crops {
            if c.seconds == 0 || c.seconds > MAX_CYCLE_SECONDS {
                wrong.push(format!("crop {}: {} s (1–{MAX_CYCLE_SECONDS})", c.id, c.seconds));
            }
        }
        if self.mine_seconds == 0 || self.mine_seconds > MAX_CYCLE_SECONDS {
            wrong.push(format!("mine: {} s (1–{MAX_CYCLE_SECONDS})", self.mine_seconds));
        }
        if self.ores.iter().map(|o| o.weight).sum::<u32>() == 0 {
            wrong.push("mine: nothing to find".into());
        }
        for r in &self.recipes {
            if r.seconds == 0 || r.seconds > MAX_CRAFT_SECONDS {
                wrong.push(format!("recipe {}: {} s (1–{MAX_CRAFT_SECONDS})", r.id, r.seconds));
            }
        }
        let unique = |ids: Vec<u16>, what: &str, wrong: &mut Vec<String>| {
            let mut sorted = ids.clone();
            sorted.sort_unstable();
            sorted.dedup();
            if sorted.len() != ids.len() {
                wrong.push(format!("{what}: an id used twice"));
            }
        };
        unique(self.crops.iter().map(|c| c.id).collect(), "crops", &mut wrong);
        unique(self.recipes.iter().map(|r| r.id).collect(), "recipes", &mut wrong);
        unique(self.upgrades.iter().map(|u| u.id).collect(), "upgrades", &mut wrong);
        wrong
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stand_in_keeps_the_design_limits() {
        assert_eq!(Catalog::stand_in().check(), Vec::<String>::new());
    }

    #[test]
    fn check_finds_long_timers() {
        let mut c = Catalog::stand_in();
        c.crops[0].seconds = 31 * 60;
        c.recipes[0].seconds = 6 * 60;
        assert_eq!(c.check().len(), 2);
    }

    #[test]
    fn the_first_badge_offers_q13s_set() {
        let c = Catalog::stand_in();
        let effects: Vec<Effect> = c.upgrades.iter().filter(|u| u.badges == 1).map(|u| u.effect).collect();
        assert_eq!(effects.len(), 4);
        assert!(effects.contains(&Effect::Machine));
        assert!(effects.iter().any(|e| matches!(e, Effect::Space(_))));
        assert!(effects.iter().any(|e| matches!(e, Effect::FarmBin(_) | Effect::MineCart(_))));
    }
}
