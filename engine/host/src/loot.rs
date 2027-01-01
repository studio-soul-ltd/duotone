//! What a wild Pokémon drops when it is **knocked out** (never when it is caught or gets away): a
//! battle has a list of [`Table`]s, each rolled on its own for every wild Pokémon that faints.
//!
//! - **The place's loot** (`wild.loot` of a dungeon's area file, src/areas/*.json:
//!   crate::dungeons), said with our set message `loot_drop`.
//! - **The affix items** ([`WildDrops`]: `wild_drops` in src/currency.json, docs/CURRENCY_ITEMS.md
//!   "Drops"), everywhere there are wild Pokémon, said with `currency_drop`. The party tier and a
//!   strong wild Pokémon multiply their chance.
//! - **The Mega Stones** ([`MegaStones`]: src/mega_stone_drops.json, docs/ITEMS.md), everywhere too:
//!   one chance, the same for every wild Pokémon, said with `loot_drop`.
//! - **The EXP candies** ([`ExpCandies`]: src/exp_candy_drops.json, docs/ITEMS.md "The EXP
//!   candies"), in dungeons, beside the place's loot: one chance for every rarity, and one to three
//!   of the same size at a time, said with `loot_drop`, or `loot_drop_several` with how many.
//! - **The valuables** ([`Valuables`]: src/valuable_drops.json, docs/CURRENCY_ITEMS.md "Drops"), in
//!   wild battles with two Pokémon a side, everywhere: things to sell, said with `loot_drop`.
//!
//! All have the same shape ([`Loot`]): per rarity a number of `rolls`, each a `chance` in
//! percent; each drop is an item picked by `weight` among the `items` whose `min` rarity the
//! Pokémon has and whose caps (`from_cap` – `to_cap`, as src/rifts.json's finds; left out: no
//! limit) the player's level cap is within. The host (host/loot.rs) chooses the tables at the
//! battle's start, the translator (translate.rs `on_faint`) rolls and says them, and the host has
//! the relay put them in the Bag, or holds them for the dungeon run. The dice come from the
//! battle's recorded seed, so the same battle (a debug report's) drops the same things.
//!
//! In a dungeon run each stack that drops is the player's at once or held for the boss
//! ([`LootRoller::kept`]; docs/DUNGEON_REVAMP.md "Built: run-share"): a [`RunFind`].

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail, ensure};
use duo_engine::affixes::Dice;
use duo_engine::names::Names;
use duo_engine::own_items;
use duo_engine::party_tier::{self, Tier};
use duo_pocket::growth;
use serde_json::Value;

/// What one table's Pokémon drop.
#[derive(Debug, Clone)]
pub struct Loot {
    /// Per rarity (0 plain … 4 Legendary): (chance per roll in percent, rolls).
    pub drops: [(f64, u32); 5],
    pub items: Vec<LootItem>,
}

/// One item of a table.
#[derive(Debug, Clone, PartialEq)]
pub struct LootItem {
    /// The game's name ("Hard Stone").
    pub item: String,
    pub weight: u32,
    /// The lowest rarity that may drop it (0 plain … 4 Legendary).
    pub min: u8,
    /// The level caps it drops at.
    pub caps: RangeInclusive<u8>,
}

/// A rarity's number (0 plain … 4 Legendary) from its name (`party_tier::RARITIES`, any case).
pub(crate) fn rarity_of(name: &str) -> Result<u8> {
    // Rust note: `position` gives the index of the first match, as an `Option`.
    party_tier::RARITIES
        .iter()
        .position(|r| *r == name.to_lowercase())
        .map(|r| r as u8)
        .with_context(|| format!("no rarity {name:?} (one of {:?})", party_tier::RARITIES))
}

impl Loot {
    /// A table from its JSON (`drops`, `items`).
    pub fn from_json(l: &Value) -> Result<Loot> {
        let mut drops = [(0.0, 0); 5];
        if let Some(o) = l.get("drops").and_then(Value::as_object) {
            for (k, v) in o.iter().filter(|(k, _)| !k.starts_with('_')) {
                let chance = v.get("chance").and_then(Value::as_f64).unwrap_or(100.0);
                let rolls = v.get("rolls").and_then(Value::as_u64).unwrap_or(1) as u32;
                drops[rarity_of(k)? as usize] = (chance, rolls.min(4));
            }
        }
        let mut items = Vec::new();
        for it in l.get("items").and_then(Value::as_array).context("no items list")? {
            let item = it.get("item").and_then(Value::as_str).context("an item without a name")?.to_owned();
            let weight = it.get("weight").and_then(Value::as_u64).unwrap_or(1) as u32;
            let min = match it.get("min").and_then(Value::as_str) {
                Some(m) => rarity_of(m)?,
                None => 0,
            };
            // Rust note: a closure used twice; `transpose` turns "maybe a Result" into "a Result of
            // maybe", so `?` can hand on a number that doesn't fit.
            let cap = |key: &str| it.get(key).map(|v| serde_json::from_value::<u8>(v.clone())).transpose();
            let caps = cap("from_cap")?.unwrap_or(0)..=cap("to_cap")?.unwrap_or(u8::MAX);
            ensure!(!caps.is_empty(), "{item}: from_cap is above to_cap");
            items.push(LootItem { item, weight, min, caps });
        }
        Ok(Loot { drops, items })
    }

    /// The table and its boost for one battle. `forced` (tests): every rarity that may drop anything
    /// drops at this many percent instead, whatever the boost.
    fn rolled_at(&'static self, boost: f64, forced: Option<f64>) -> (Cow<'static, Loot>, f64) {
        // Rust note: a `Cow` ("clone on write") is either borrowed or its own copy: only a test
        // that changes the chances pays for one.
        let Some(percent) = forced else { return (Cow::Borrowed(self), boost) };
        let mut own = self.clone();
        own.drops.iter_mut().filter(|d| d.0 > 0.0).for_each(|d| d.0 = percent);
        (Cow::Owned(own), 1.0)
    }

    /// What there is of it at this level cap (0 = not known: no cap, 100).
    pub fn at_cap(&self, level_cap: u32) -> Loot {
        let cap = growth::level_cap(u8::try_from(level_cap).unwrap_or(growth::NO_CAP));
        let items = self.items.iter().filter(|i| i.caps.contains(&cap)).cloned().collect();
        Loot { drops: self.drops, items }
    }

    /// One of its items by weight, among those `rarity` may drop; `None`: there is none.
    pub fn pick(&self, rarity: u8, dice: &mut Dice) -> Option<&str> {
        // Rust note: a closure that makes a fresh iterator each time, because an iterator can be
        // walked only once; `filter` keeps the items this rarity may drop.
        let pool = || self.items.iter().filter(|i| i.min <= rarity && i.weight > 0);
        let total: u64 = pool().map(|i| u64::from(i.weight)).sum();
        if total == 0 {
            return None;
        }
        let mut at = dice.below(total);
        for i in pool() {
            if at < u64::from(i.weight) {
                return Some(&i.item);
            }
            at -= u64::from(i.weight);
        }
        None
    }

    /// What one Pokémon of `rarity` drops (item names, maybe none), from `seed`, each roll's
    /// chance multiplied by `boost` (1 = as written). A chance past 100 % drops one for sure and
    /// rolls the rest for a second, so the drops expected grow by exactly `boost`.
    pub fn roll(&self, rarity: u8, seed: u64, boost: f64) -> Vec<&str> {
        let mut dice = Dice::new(seed);
        let (chance, rolls) = self.drops[usize::from(rarity.min(4))];
        let mut out = Vec::new();
        for _ in 0..rolls {
            // (a chance of 150 %: one sure drop, then a roll at 50 % for another; each try draws
            // its percent, so without a boost the dice fall as they always did)
            let mut left = chance * boost;
            while dice.percent() < left {
                left -= 100.0;
                out.extend(self.pick(rarity, &mut dice));
                if left <= 0.0 {
                    break;
                }
            }
        }
        out
    }
}

/// The affix items' drops (src/currency.json `wild_drops`): the table, and what makes them
/// likelier.
#[derive(Debug, Clone)]
pub struct WildDrops {
    pub loot: Loot,
    /// The chance is multiplied by this at each party tier ([`Tier::index`]).
    tier_boost: [f64; 5],
    /// … and by this for a strong wild Pokémon (docs/GAME_FACTS.md "Wild levels").
    strong_boost: f64,
}

impl WildDrops {
    /// From src/currency.json's text. A party tier it doesn't name is an error.
    pub fn parse(text: &str) -> Result<WildDrops> {
        let v: Value = serde_json::from_str(text)?;
        let w = v.get("wild_drops").context("no wild_drops")?;
        let loot = Loot::from_json(w).context("wild_drops")?;
        let mut tier_boost = [0.0; 5];
        for (boost, tier) in tier_boost.iter_mut().zip(Tier::ALL) {
            *boost = factor(&w["tier_boost"][tier.key()])
                .with_context(|| format!("wild_drops.tier_boost.{}", tier.key()))?;
        }
        let strong_boost = factor(&w["strong_boost"]).context("wild_drops.strong_boost")?;
        Ok(WildDrops { loot, tier_boost, strong_boost })
    }

    /// The compiled-in file, read once. `None`: it doesn't read (codebuild checks it before every
    /// build and a test here reads it, so a player never meets this); nothing drops then.
    pub fn builtin() -> Option<&'static WildDrops> {
        static DROPS: OnceLock<Option<WildDrops>> = OnceLock::new();
        DROPS.get_or_init(|| WildDrops::parse(duo_engine::currency::DATA).ok()).as_ref()
    }

    /// What the chance is multiplied by for this party tier, and for strong wild Pokémon.
    pub fn boost(&self, tier: Tier, strong: bool) -> f64 {
        self.tier_boost[tier.index()] * if strong { self.strong_boost } else { 1.0 }
    }

    /// The table for one battle, with this boost ([`WildDrops::boost`], a run's Treasure Sense).
    /// `forced`: [`Loot::rolled_at`].
    pub fn table(&'static self, boost: f64, forced: Option<f64>) -> Table {
        let (loot, boost) = self.loot.rolled_at(boost, forced);
        Table { loot, boost, salt: CURRENCY_SALT, said: CURRENCY_DROP, count: ONE, waits: false }
    }
}

/// The Mega Stones' drops: every stone of src/items.json, each as likely, at one chance for every
/// rarity. Nothing multiplies it.
#[derive(Debug, Clone)]
pub struct MegaStones(Loot);

impl MegaStones {
    /// From the texts of src/mega_stone_drops.json (the chance) and src/items.json (the stones).
    pub fn parse(drops: &str, items: &str) -> Result<MegaStones> {
        let v: Value = serde_json::from_str(drops)?;
        let chance = v["chance"].as_f64().context("no chance")?;
        ensure!((0.0..=100.0).contains(&chance), "the chance {chance} isn't 0-100 percent");
        let mut stones = Vec::new();
        for (id, item) in own_items::rows(items)? {
            if item.get("mega").is_some() {
                let name = item["name"].as_str().with_context(|| format!("item {id} has no name"))?;
                stones.push(LootItem { item: name.to_owned(), weight: 1, min: 0, caps: 0..=u8::MAX });
            }
        }
        ensure!(!stones.is_empty(), "no item has a mega");
        Ok(MegaStones(Loot { drops: [(chance, 1); 5], items: stones }))
    }

    /// The compiled-in files, read once (`None`: as [`WildDrops::builtin`]).
    pub fn builtin() -> Option<&'static MegaStones> {
        static STONES: OnceLock<Option<MegaStones>> = OnceLock::new();
        let text = include_str!("../../../src/mega_stone_drops.json");
        STONES.get_or_init(|| MegaStones::parse(text, own_items::DATA).ok()).as_ref()
    }

    /// The table for one battle. `forced`: [`Loot::rolled_at`].
    pub fn table(&'static self, forced: Option<f64>) -> Table {
        let (loot, boost) = self.0.rolled_at(1.0, forced);
        Table { loot, boost, salt: MEGA_STONE_SALT, said: LOOT_DROP, count: ONE, waits: true }
    }
}

/// The EXP candies' drops: one chance for every rarity, the sizes by the player's level cap, and how
/// many at a time.
#[derive(Debug, Clone)]
pub struct ExpCandies {
    loot: Loot,
    count: RangeInclusive<u8>,
}

impl ExpCandies {
    /// From src/exp_candy_drops.json's text.
    pub fn parse(text: &str) -> Result<ExpCandies> {
        let v: Value = serde_json::from_str(text)?;
        let chance = v["chance"].as_f64().context("no chance")?;
        ensure!((0.0..=100.0).contains(&chance), "the chance {chance} isn't 0-100 percent");
        let number = |key: &str| serde_json::from_value::<u8>(v[key].clone()).with_context(|| key.to_owned());
        let (lowest, highest) = (number("lowest")?, number("highest")?);
        ensure!((1..=highest).contains(&lowest), "lowest {lowest}, highest {highest}: 1 or more, in order");
        let items = Loot::from_json(&v)?.items;
        Ok(ExpCandies { loot: Loot { drops: [(chance, 1); 5], items }, count: lowest..=highest })
    }

    /// The compiled-in file, read once (`None`: as [`WildDrops::builtin`]).
    pub fn builtin() -> Option<&'static ExpCandies> {
        static CANDIES: OnceLock<Option<ExpCandies>> = OnceLock::new();
        let text = include_str!("../../../src/exp_candy_drops.json");
        CANDIES.get_or_init(|| ExpCandies::parse(text).ok()).as_ref()
    }

    /// The table for one battle, with this boost (a run's Treasure Sense; 1 without). `forced`:
    /// [`Loot::rolled_at`].
    pub fn table(&'static self, boost: f64, forced: Option<f64>) -> Table {
        let (loot, boost) = self.loot.rolled_at(boost, forced);
        Table { loot, boost, salt: EXP_CANDY_SALT, said: LOOT_DROP, count: self.count.clone(), waits: false }
    }
}

/// The valuables' drops: things to sell, from the Pokémon of wild battles with two a side.
#[derive(Debug, Clone)]
pub struct Valuables(Loot);

impl Valuables {
    /// From src/valuable_drops.json's text.
    pub fn parse(text: &str) -> Result<Valuables> {
        let loot = Loot::from_json(&serde_json::from_str(text)?)?;
        ensure!(loot.drops.iter().any(|d| d.0 > 0.0), "no rarity drops any");
        Ok(Valuables(loot))
    }

    /// The compiled-in file, read once (`None`: as [`WildDrops::builtin`]).
    pub fn builtin() -> Option<&'static Valuables> {
        static VALUABLES: OnceLock<Option<Valuables>> = OnceLock::new();
        let text = include_str!("../../../src/valuable_drops.json");
        VALUABLES.get_or_init(|| Valuables::parse(text).ok()).as_ref()
    }

    /// The table for one battle, with this boost (a run's Treasure Sense; 1 without). `forced`:
    /// [`Loot::rolled_at`].
    pub fn table(&'static self, boost: f64, forced: Option<f64>) -> Table {
        let (loot, boost) = self.0.rolled_at(boost, forced);
        Table { loot, boost, salt: VALUABLE_SALT, said: LOOT_DROP, count: ONE, waits: false }
    }
}

/// One stack a run's battle dropped, for the game (its run loot, or its Bag).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunFind {
    pub item: u16,
    pub count: u32,
    /// The player's at once ([`LootRoller::kept`]); else held until the boss is beaten.
    pub kept: bool,
}

/// One item a drop: every table's but the EXP candies'.
const ONE: RangeInclusive<u8> = 1..=1;

/// A number the chance is multiplied by: 0 or more.
fn factor(v: &Value) -> Result<f64> {
    let n = v.as_f64().context("not a number")?;
    if n < 0.0 {
        bail!("{n} is below 0");
    }
    Ok(n)
}

/// Mixed into the battle's seed for the affix items, so that they don't fall together with the
/// place's loot (whose dice use the seed as it is, as before there were two tables).
const CURRENCY_SALT: u64 = 0x5A17_ED0B_9C3F_26E1;
/// The same for the Mega Stones: a roll of their own.
const MEGA_STONE_SALT: u64 = 0xC2B2_AE3D_27D4_EB4F;
/// ... and for the EXP candies.
const EXP_CANDY_SALT: u64 = 0x9FB2_1C65_1E98_DF25;
/// ... for the valuables.
const VALUABLE_SALT: u64 = 0xA24B_AED4_963E_E407;
/// ... and [`LootRoller::kept`]'s.
const KEPT_SALT: u64 = 0xD1B5_4A32_D192_ED03;
/// Mixed in besides for how many of an item drop, so that no table's other dice move.
const COUNT_SALT: u64 = 0x3C79_AC49_2BA7_B653;

/// Our set messages that say a drop, one per kind of table (src/text/battle.json "set"); each
/// takes the Pokémon, then the item. [`SEVERAL`] says a drop of more than one, whichever the table:
/// it takes how many besides.
pub(crate) const LOOT_DROP: &str = "loot_drop";
pub(crate) const SEVERAL: &str = "loot_drop_several";
const CURRENCY_DROP: &str = "currency_drop";
/// All that say one item.
pub(crate) const SAID: [&str; 2] = [LOOT_DROP, CURRENCY_DROP];

/// One of a battle's loot tables.
#[derive(Debug, Clone)]
pub struct Table {
    loot: Cow<'static, Loot>,
    /// Each roll's chance is multiplied by this.
    boost: f64,
    salt: u64,
    /// Our set message that says its drops (one of [`SAID`]).
    said: &'static str,
    /// How many of the item one drop is, each number as likely.
    count: RangeInclusive<u8>,
    /// In a dungeon run always held for the boss ([`LootRoller::kept`]).
    waits: bool,
}

impl Table {
    /// The place's own loot, with this boost (a run's Treasure Sense; 1 without).
    pub fn of_the_place(loot: &'static Loot, boost: f64) -> Table {
        Table { loot: Cow::Borrowed(loot), boost, salt: 0, said: LOOT_DROP, count: ONE, waits: false }
    }

    /// The table with these items left out; the others' weights stay.
    pub fn without(mut self, names: &[String]) -> Table {
        self.loot.to_mut().items.retain(|i| !names.contains(&i.item));
        self
    }

    /// One thing of it for sure, whatever its chances (what a follower finds: crate::follower): an
    /// item a Pokémon of `rarity` may drop at the player's `level_cap`, and how many. `None`: the
    /// table has none.
    pub fn one(&self, rarity: u8, level_cap: u32, dice: &mut Dice) -> Option<(String, u8)> {
        let item = self.loot.at_cap(level_cap).pick(rarity, dice)?.to_owned();
        Some((item, self.how_many(dice)))
    }

    fn how_many(&self, dice: &mut Dice) -> u8 {
        self.count.start() + dice.below(u64::from(self.count.end() - self.count.start()) + 1) as u8
    }
}

/// One drop: the item (the game's number), how many of it, and the set message that says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    pub item: u16,
    pub count: u8,
    pub said: &'static str,
}

/// A battle's loot: its tables, their items as the game's numbers, and the battle's seed.
#[derive(Debug, Clone)]
pub struct LootRoller {
    tables: Vec<Table>,
    ids: HashMap<String, u16>,
    seed: u64,
}

impl LootRoller {
    /// The tables at the player's `level_cap` ([`Loot::at_cap`]). Items the names don't know are left
    /// out (the build and the tests check that there are none).
    pub fn new(mut tables: Vec<Table>, level_cap: u32, names: &Names, seed: u64) -> LootRoller {
        for t in &mut tables {
            t.loot = Cow::Owned(t.loot.at_cap(level_cap));
        }
        let items = tables.iter().flat_map(|t| &t.loot.items);
        let ids = items.filter_map(|i| Some((i.item.clone(), names.items.id(&i.item)?))).collect();
        LootRoller { tables, ids, seed }
    }

    /// May a drop of this item be more than one? (its table's count: [`ExpCandies`])
    pub fn may_be_several(&self, item: u16) -> bool {
        self.tables.iter().any(|t| *t.count.end() > 1 && self.has(t, item))
    }

    /// In a dungeon run: is the battle's `nth` stack, of this item, the player's at once, `percent`
    /// times in a hundred? Else the run holds it, as it always does a Mega Stone.
    pub fn kept(&self, item: u16, nth: usize, percent: u32) -> bool {
        if self.tables.iter().any(|t| t.waits && self.has(t, item)) {
            return false;
        }
        let nth = (nth as u64 + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        Dice::new(self.seed ^ KEPT_SALT ^ nth).below(100) < u64::from(percent)
    }

    fn has(&self, table: &Table, item: u16) -> bool {
        table.loot.items.iter().any(|i| self.ids.get(&i.item) == Some(&item))
    }

    /// What one defeated Pokémon (its ID in the battle, its rarity) drops.
    pub fn drops(&self, ident: u32, rarity: u8) -> Vec<Dropped> {
        let seed = self.seed ^ u64::from(ident + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        let mut out = Vec::new();
        for t in &self.tables {
            let mut counts = Dice::new(seed ^ t.salt ^ COUNT_SALT);
            for name in t.loot.roll(rarity, seed ^ t.salt, t.boost) {
                let Some(&item) = self.ids.get(name) else { continue };
                let count = t.how_many(&mut counts);
                out.push(Dropped { item, count, said: if count > 1 { SEVERAL } else { t.said } });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rarer_pokemon_drop_more_and_better() {
        let loot = Loot::from_json(&serde_json::json!({
            "drops": {"plain": {"chance": 30, "rolls": 1}, "legendary": {"chance": 100, "rolls": 3}},
            "items": [{"item": "Potion", "weight": 5}, {"item": "PP Up", "weight": 5, "min": "legendary"}]
        }))
        .unwrap();
        let (mut plain, mut legendary, mut plain_ppup) = (0, 0, 0);
        for seed in 0..1000u64 {
            let p = loot.roll(0, seed, 1.0);
            plain += p.len();
            plain_ppup += p.iter().filter(|i| **i == "PP Up").count();
            legendary += loot.roll(4, seed, 1.0).len();
        }
        assert!((200..400).contains(&plain), "about 30 %: {plain}");
        assert_eq!(legendary, 3000, "three sure drops each");
        assert_eq!(plain_ppup, 0, "PP Up only from Legendary ones");
        assert_eq!(loot.roll(4, 7, 1.0), loot.roll(4, 7, 1.0), "the same seed, the same drops");
    }

    #[test]
    fn some_items_drop_only_at_their_level_caps() {
        let loot = |caps: serde_json::Value| {
            let mut item = serde_json::json!({"item": "Potion"});
            item.as_object_mut().unwrap().extend(caps.as_object().unwrap().clone());
            Loot::from_json(&serde_json::json!({"items": [item]}))
        };
        let drops = |loot: &Loot, cap| !loot.at_cap(cap).items.is_empty();
        let band = loot(serde_json::json!({"from_cap": 25, "to_cap": 41})).unwrap();
        assert_eq!([17, 25, 41, 48].map(|cap| drops(&band, cap)), [false, true, true, false]);
        let late = loot(serde_json::json!({"from_cap": 41})).unwrap();
        assert_eq!([17, 41, 100, 0].map(|cap| drops(&late, cap)), [false, true, true, true], "0 = no cap");
        assert!(drops(&loot(serde_json::json!({})).unwrap(), 17));
        assert!(loot(serde_json::json!({"from_cap": 41, "to_cap": 25})).is_err());
        assert!(loot(serde_json::json!({"from_cap": 300})).is_err());
    }

    #[test]
    fn a_battle_rolls_its_tables_at_the_players_cap() {
        let loot = Loot::from_json(&serde_json::json!({
            "drops": {"plain": {"chance": 100, "rolls": 1}},
            "items": [{"item": "Potion", "to_cap": 35}, {"item": "PP Up", "from_cap": 36}]
        }))
        .unwrap();
        let names = Names::builtin().unwrap();
        for (cap, item) in [(17, "Potion"), (41, "PP Up"), (0, "PP Up")] {
            let table = Table {
                loot: Cow::Owned(loot.clone()),
                boost: 1.0,
                salt: 0,
                said: LOOT_DROP,
                count: ONE,
                waits: false,
            };
            let roller = LootRoller::new(vec![table], cap, &names, 7);
            let dropped: Vec<_> = roller.drops(12, 0).iter().map(|d| d.item).collect();
            assert_eq!(dropped, [names.items.id(item).unwrap()], "cap {cap}");
        }
    }

    #[test]
    fn a_mega_stone_is_two_in_a_hundred_whatever_the_rarity_and_every_stone_comes() {
        let stones = MegaStones::builtin().expect("src/mega_stone_drops.json reads");
        let names = Names::builtin().unwrap();
        let ours: Vec<u16> =
            stones.0.items.iter().map(|i| names.items.id(&i.item).expect("a known item")).collect();
        assert_eq!(ours.len(), 47);
        for rarity in [0, 4] {
            let mut seen = std::collections::BTreeMap::new();
            for seed in 0..50_000u64 {
                let roller = LootRoller::new(vec![stones.table(None)], 17, &names, seed);
                for d in roller.drops(12, rarity) {
                    assert_eq!(d.said, LOOT_DROP);
                    *seen.entry(d.item).or_insert(0) += 1;
                }
            }
            let total: i32 = seen.values().sum();
            assert!((900..1100).contains(&total), "about 1,000 of 50,000: {total}");
            assert!(ours.iter().all(|i| seen.contains_key(i)), "every stone: {} of 47", seen.len());
        }
    }

    /// What the EXP candies' table drops at this level cap over many Pokémon: (the EXP of one, how
    /// many) -> how often.
    fn exp_drops(cap: u32, pokemon: u64) -> std::collections::BTreeMap<(u32, u8), u32> {
        let names = Names::builtin().unwrap();
        let table = ExpCandies::builtin().expect("src/exp_candy_drops.json reads").table(1.0, None);
        let mut seen = std::collections::BTreeMap::new();
        for seed in 0..pokemon {
            for d in LootRoller::new(vec![table.clone()], cap, &names, seed).drops(12, 0) {
                assert_eq!(d.said, if d.count > 1 { SEVERAL } else { LOOT_DROP });
                let exp = crate::exp_candies::exp_of(d.item).expect("an EXP candy");
                *seen.entry((exp, d.count)).or_insert(0) += 1;
            }
        }
        seen
    }

    #[test]
    fn the_level_cap_chooses_the_exp_candies() {
        // the sizes in src/items.json's order; two at every cap, 100 = none
        let sizes: Vec<u32> = crate::exp_candies::parse(own_items::DATA).unwrap().into_values().collect();
        let bands = [(&[17][..], 0), (&[24, 30], 1), (&[36, 41, 46], 2), (&[53, 60, 100], 3)];
        for (caps, smallest) in bands {
            for &cap in caps {
                let mut got: Vec<u32> = exp_drops(cap, 2000).into_keys().map(|(exp, _)| exp).collect();
                got.dedup();
                assert_eq!(got, sizes[smallest..smallest + 2], "level cap {cap}");
            }
        }
    }

    #[test]
    fn one_in_four_drops_one_to_three_exp_candies_each_as_likely() {
        let seen = exp_drops(17, 24_000);
        let of = |count: u8| seen.iter().filter(|((_, c), _)| *c == count).map(|(_, n)| n).sum::<u32>();
        let all: u32 = seen.values().sum();
        assert!((5700..6300).contains(&all), "about 6,000 of 24,000: {all}");
        assert_eq!(of(1) + of(2) + of(3), all, "never none, never more than three: {seen:?}");
        for count in 1..=3 {
            assert!((1850..2150).contains(&of(count)), "{count} at a time, about 2,000: {}", of(count));
        }
    }

    #[test]
    fn every_valuable_drops_and_rarer_pokemon_drop_them_more_often() {
        let table = Valuables::builtin().expect("src/valuable_drops.json reads").table(1.0, None);
        let names = Names::builtin().unwrap();
        let of = |cap: u32, rarity: u8| {
            let mut seen = std::collections::BTreeMap::new();
            for seed in 0..20_000u64 {
                for d in LootRoller::new(vec![table.clone()], cap, &names, seed).drops(12, rarity) {
                    assert_eq!((d.said, d.count), (LOOT_DROP, 1));
                    *seen.entry(d.item).or_insert(0u32) += 1;
                }
            }
            seen
        };
        let loot = &Valuables::builtin().unwrap().0;
        assert_eq!(of(100, 4).len(), loot.items.len(), "each of them, known by its name");
        let total = |rarity| of(100, rarity).values().sum::<u32>();
        let totals: Vec<u32> = (0..5).map(total).collect();
        assert!(totals.is_sorted_by(|a, b| a < b), "{totals:?}");
        let star_piece = names.items.id("Star Piece").unwrap();
        assert!(!of(17, 4).contains_key(&star_piece), "the dear ones come later");
        assert!(Valuables::parse(r#"{"items": [{"item": "Pearl"}]}"#).is_err(), "no chance at all");
    }

    #[test]
    fn a_run_lets_the_player_keep_seven_finds_in_ten_but_never_a_mega_stone() {
        let names = Names::builtin().unwrap();
        let tables = || {
            vec![Valuables::builtin().unwrap().table(1.0, None), MegaStones::builtin().unwrap().table(None)]
        };
        let pearl = names.items.id("Pearl").unwrap();
        let stone = names.items.id(&MegaStones::builtin().unwrap().0.items[0].item).unwrap();
        let rollers: Vec<LootRoller> =
            (0..2000u64).map(|seed| LootRoller::new(tables(), 100, &names, seed)).collect();
        for nth in [0, 5] {
            let kept = rollers.iter().filter(|r| r.kept(pearl, nth, 70)).count();
            assert!((1300..1500).contains(&kept), "about 1,400 of 2,000: {kept}");
        }
        assert!(rollers.iter().all(|r| !r.kept(stone, 0, 70)), "always waits for the boss");
        assert!(rollers.iter().any(|r| r.kept(pearl, 0, 70) != r.kept(pearl, 1, 70)), "each on its own");
        assert!(rollers.iter().all(|r| r.kept(pearl, 0, 100) && !r.kept(pearl, 0, 0)));
    }

    #[test]
    fn a_broken_exp_candy_file_is_an_error() {
        let good: Value = serde_json::from_str(include_str!("../../../src/exp_candy_drops.json")).unwrap();
        for (key, bad) in [
            ("chance", serde_json::json!(101)),
            ("chance", Value::Null),
            ("lowest", serde_json::json!(0)),
            ("lowest", serde_json::json!(4)),
            ("highest", serde_json::json!(256)),
            ("items", Value::Null),
        ] {
            let mut v = good.clone();
            v[key] = bad;
            assert!(ExpCandies::parse(&v.to_string()).is_err(), "{key}: {v}");
        }
    }

    #[test]
    fn a_broken_mega_stone_file_is_an_error() {
        for bad in ["{}", r#"{"chance": -1}"#, r#"{"chance": 101}"#] {
            assert!(MegaStones::parse(bad, own_items::DATA).is_err(), "{bad}");
        }
    }

    #[test]
    fn every_affix_item_that_drops_is_one_the_engine_knows() {
        let drops = WildDrops::builtin().expect("src/currency.json wild_drops reads");
        let names = Names::builtin().unwrap();
        for i in &drops.loot.items {
            let id = names.items.id(&i.item).unwrap_or_else(|| panic!("{:?} isn't an item", i.item));
            assert!(duo_engine::currency::job_of(id).is_some(), "{:?} has no job on a Pokémon", i.item);
        }
    }

    /// Where the Startled Heart comes from (Playwright, 2026-12-26); how often is a draft.
    #[test]
    fn only_champion_and_legendary_pokemon_drop_a_startled_heart() {
        let drops = WildDrops::builtin().unwrap();
        let hearts = |rarity| {
            let all: Vec<_> = (0..40_000u64).flat_map(|seed| drops.loot.roll(rarity, seed, 1.0)).collect();
            (all.iter().filter(|item| **item == "Startled Heart").count(), all.len())
        };
        for rarity in 0..=2 {
            assert_eq!(hearts(rarity).0, 0, "rarity {rarity}");
        }
        let items = &drops.loot.items;
        let heart = items.iter().find(|i| i.item == "Startled Heart").unwrap();
        let want = f64::from(heart.weight) / items.iter().map(|i| f64::from(i.weight)).sum::<f64>();
        for rarity in 3..=4 {
            let (n, all) = hearts(rarity);
            let share = n as f64 / all as f64;
            assert!((share / want - 1.0).abs() < 0.2, "rarity {rarity}: {n} of {all}, want {want}");
        }
    }

    #[test]
    fn the_party_tier_and_a_strong_pokemon_make_drops_likelier() {
        let drops = WildDrops::builtin().unwrap();
        let boosts = Tier::ALL.map(|t| drops.boost(t, false));
        assert_eq!(boosts[0], 1.0, "no party tier: the chances as written");
        assert!(boosts.is_sorted(), "a higher tier never drops less: {boosts:?}");
        assert!(drops.boost(Tier::Gifted, true) > drops.boost(Tier::Gifted, false));
        // counted: a boost of 1.5 gives 1.5 times the drops
        let count = |boost: f64| (0..20_000u64).map(|s| drops.loot.roll(2, s, boost).len()).sum::<usize>();
        let (plain, boosted) = (count(1.0) as f64, count(1.5) as f64);
        assert!((1.4..1.6).contains(&(boosted / plain)), "{boosted} against {plain}");
    }

    #[test]
    fn a_chance_past_100_percent_gives_a_second_item() {
        let drops = WildDrops::builtin().unwrap();
        let count = |boost: f64| (0..2000u64).map(move |s| drops.loot.roll(4, s, boost).len());
        assert!(count(1.0).all(|n| n == 1), "a Legendary's 100 %: always one");
        assert!(count(2.0).all(|n| n == 2), "200 %: always two");
        assert!(count(1.5).all(|n| n == 1 || n == 2), "150 %: one for sure");
        let second = count(1.5).filter(|&n| n == 2).count();
        assert!((900..1100).contains(&second), "... and a second half the time: {second} of 2000");
    }

    #[test]
    fn no_two_tables_drop_together() {
        // the same content each time, so only their salts tell the tables apart
        let affix_items = WildDrops::builtin().unwrap().table(1.0, Some(50.0));
        let place = Table { salt: 0, ..affix_items.clone() };
        let stones = Table { salt: MegaStones::builtin().unwrap().table(None).salt, ..affix_items.clone() };
        let candies = ExpCandies::builtin().unwrap().table(1.0, None);
        let candies = Table { salt: candies.salt, ..affix_items.clone() };
        let valuables = Valuables::builtin().unwrap().table(1.0, None);
        let valuables = Table { salt: valuables.salt, ..affix_items.clone() };
        let names = Names::builtin().unwrap();
        for (what, pair) in [
            ("place, affix items", [&place, &affix_items]),
            ("place, Mega Stones", [&place, &stones]),
            ("affix items, Mega Stones", [&affix_items, &stones]),
            ("place, EXP candies", [&place, &candies]),
            ("affix items, EXP candies", [&affix_items, &candies]),
            ("Mega Stones, EXP candies", [&stones, &candies]),
            ("place, valuables", [&place, &valuables]),
            ("affix items, valuables", [&affix_items, &valuables]),
            ("Mega Stones, valuables", [&stones, &valuables]),
            ("EXP candies, valuables", [&candies, &valuables]),
        ] {
            let tables = pair.map(Table::clone).to_vec();
            let one_alone = (0..200u64)
                .filter(|&seed| LootRoller::new(tables.clone(), 0, &names, seed).drops(12, 4).len() == 1);
            let alone = one_alone.count();
            assert!((60..140).contains(&alone), "{what}: half the time one alone, {alone} of 200");
        }
    }

    #[test]
    fn broken_drops_are_refused() {
        let good: Value = serde_json::from_str(duo_engine::currency::DATA).unwrap();
        assert!(WildDrops::parse(&good.to_string()).is_ok());
        for (why, path, bad) in [
            ("a rarity that isn't one", "/wild_drops/drops", serde_json::json!({"mythic": {"chance": 5}})),
            ("no items", "/wild_drops/items", Value::Null),
            ("a tier without a boost", "/wild_drops/tier_boost", serde_json::json!({"none": 1})),
            ("a boost below 0", "/wild_drops/strong_boost", serde_json::json!(-1)),
        ] {
            let mut v = good.clone();
            *v.pointer_mut(path).unwrap() = bad;
            assert!(WildDrops::parse(&v.to_string()).is_err(), "{why}");
        }
        assert!(WildDrops::parse("{}").is_err(), "no wild_drops");
    }
}
