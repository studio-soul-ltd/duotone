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
//!
//! All have the same shape ([`Loot`]): per rarity a number of `rolls`, each a `chance` in
//! percent; each drop is an item picked by `weight` among the `items` whose `min` rarity the
//! Pokémon has and whose caps (`from_cap` – `to_cap`, as src/rifts.json's finds; left out: no
//! limit) the player's level cap is within. The host (host/loot.rs) chooses the tables at the
//! battle's start, the translator (translate.rs `on_faint`) rolls and says them, and the host has
//! the relay put them in the Bag, or holds them for the dungeon run. The dice come from the
//! battle's recorded seed, so the same battle (a debug report's) drops the same things.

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
fn rarity_of(name: &str) -> Result<u8> {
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

    /// What there is of it at this level cap (0 = not known: no cap, 100).
    pub fn at_cap(&self, level_cap: u32) -> Loot {
        let cap = growth::level_cap(u8::try_from(level_cap).unwrap_or(growth::NO_CAP));
        let items = self.items.iter().filter(|i| i.caps.contains(&cap)).cloned().collect();
        Loot { drops: self.drops, items }
    }

    /// What one Pokémon of `rarity` drops (item names, maybe none), from `seed`, each roll's
    /// chance multiplied by `boost` (1 = as written). A chance past 100 % drops one for sure and
    /// rolls the rest for a second, so the drops expected grow by exactly `boost`.
    pub fn roll(&self, rarity: u8, seed: u64, boost: f64) -> Vec<&str> {
        let mut dice = Dice::new(seed);
        let (chance, rolls) = self.drops[usize::from(rarity.min(4))];
        // Rust note: `filter` keeps the items this rarity may drop.
        let pool: Vec<&LootItem> = self.items.iter().filter(|i| i.min <= rarity && i.weight > 0).collect();
        let total: u64 = pool.iter().map(|i| u64::from(i.weight)).sum();
        let mut out = Vec::new();
        for _ in 0..rolls {
            if total == 0 {
                continue;
            }
            // (a chance of 150 %: one sure drop, then a roll at 50 % for another; each try draws
            // its percent, so without a boost the dice fall as they always did)
            let mut left = chance * boost;
            while dice.percent() < left {
                left -= 100.0;
                let mut x = dice.below(total);
                for i in &pool {
                    if x < u64::from(i.weight) {
                        out.push(i.item.as_str());
                        break;
                    }
                    x -= u64::from(i.weight);
                }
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
    /// `forced` (tests): every rarity that may drop anything drops at this many percent instead.
    pub fn table(&'static self, boost: f64, forced: Option<f64>) -> Table {
        // Rust note: a `Cow` ("clone on write") is either borrowed or its own copy: only a test
        // that changes the chances pays for one.
        let (loot, boost) = match forced {
            None => (Cow::Borrowed(&self.loot), boost),
            Some(percent) => {
                let mut own = self.loot.clone();
                own.drops.iter_mut().filter(|d| d.0 > 0.0).for_each(|d| d.0 = percent);
                (Cow::Owned(own), 1.0)
            }
        };
        Table { loot, boost, salt: CURRENCY_SALT, said: CURRENCY_DROP }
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

    /// The table for one battle. `forced` (tests): this many percent instead.
    pub fn table(&'static self, forced: Option<f64>) -> Table {
        let loot = match forced {
            None => Cow::Borrowed(&self.0),
            Some(percent) => Cow::Owned(Loot { drops: [(percent, 1); 5], items: self.0.items.clone() }),
        };
        Table { loot, boost: 1.0, salt: MEGA_STONE_SALT, said: LOOT_DROP }
    }
}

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

/// Our set messages that say a drop, one per kind of table (src/text/battle.json "set"); each
/// takes the Pokémon, then the item.
const LOOT_DROP: &str = "loot_drop";
const CURRENCY_DROP: &str = "currency_drop";
/// All of them.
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
}

impl Table {
    /// The place's own loot, with this boost (a run's Treasure Sense; 1 without).
    pub fn of_the_place(loot: &'static Loot, boost: f64) -> Table {
        Table { loot: Cow::Borrowed(loot), boost, salt: 0, said: LOOT_DROP }
    }
}

/// One item dropped: the game's number, and the set message that says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dropped {
    pub item: u16,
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

    /// What one defeated Pokémon (its ID in the battle, its rarity) drops.
    pub fn drops(&self, ident: u32, rarity: u8) -> Vec<Dropped> {
        let seed = self.seed ^ u64::from(ident + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        let mut out = Vec::new();
        for t in &self.tables {
            let items = t.loot.roll(rarity, seed ^ t.salt, t.boost);
            out.extend(
                items.into_iter().filter_map(|n| Some(Dropped { item: *self.ids.get(n)?, said: t.said })),
            );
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
            let table = Table { loot: Cow::Owned(loot.clone()), boost: 1.0, salt: 0, said: LOOT_DROP };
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
        let names = Names::builtin().unwrap();
        for (what, pair) in [
            ("place, affix items", [&place, &affix_items]),
            ("place, Mega Stones", [&place, &stones]),
            ("affix items, Mega Stones", [&affix_items, &stones]),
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
