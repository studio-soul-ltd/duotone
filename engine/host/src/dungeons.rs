//! Dungeon wild battles (docs/BATTLE_ENGINE.md "Dungeon wild battles"): an area file with a
//! `wild` section (src/areas/*.json, pasted in by `build.rs`) makes its zone a dungeon, whose wild
//! Pokémon roll their rarity with src/party_tier.json's `dungeon_odds` ([`wild_odds`]: the one
//! place the host chooses wild odds). The section may also give its zone
//!
//! - `rarity`: its own odds rows for some party tiers (`{"gifted": [25, 30, 25, 15, 5]}`), each
//!   replacing that tier's `dungeon_odds` row there (a seam: no area uses it yet);
//! - `rustling_sets`: hand sets by species name (moves, held item, ability, nature, EVs;
//!   [`WildSet`]), given to **every strong wild Pokémon whose species has one**: the host gives
//!   them to the engine and has the emulator write them into the game's copies, so a caught one
//!   keeps its set (docs/BATTLE_ENGINE.md "Patch Pokémon with hand sets"). Written for the shaking
//!   grass / dust clouds (always strong), but the host only knows "strong" (relay `levelCap` bit
//!   14), not "from a patch"; so the build (src/events/zz_areas.py `check_hand_sets`) refuses a
//!   set for a species the area's ordinary lists can draw, and the sets stay the patches' in
//!   practice;
//! - `loot`: what a wild Pokémon defeated there drops: per rarity a number of `rolls`, each a
//!   `chance` in percent; each drop an item picked by `weight` among the `items` whose `min`
//!   rarity the Pokémon has. The translator says it ("The wild Bronzor dropped its Hard
//!   Stone!", our set message `loot_drop`) and the host has the relay put it in the bag.
//!
//! Strong wild Pokémon (docs/GAME_FACTS.md "Wild levels": the game makes them in a dungeon,
//! src/code/field/wild_levels.cpp, and says so through relay `levelCap` bit 14) roll their rarity
//! with src/party_tier.json's `strong_odds` (one row per party tier for every dungeon).
//!
//! (`doubles` and `everywhere` are the game's side: src/code/field/dungeon.cpp and areagen.)
//! The relay tells the host the battle's zone (mailbox `levelCap` bits 16-27, bit 13 =
//! [`crate::mailbox::LEVEL_CAP_ZONE`]).

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use duo_engine::affixes::Dice;
use duo_engine::party_tier::{self, Odds, Row, Tier};
use serde_json::Value;

use crate::tier_lists::{self, TierLists};

/// Every area file as one JSON array (written by build.rs).
const AREAS: &str = include_str!(concat!(env!("OUT_DIR"), "/areas.json"));

/// One dungeon's wild settings.
#[derive(Debug, Clone)]
pub struct Dungeon {
    pub zone: u16,
    pub name: String,
    /// The area's own odds rows by party tier ([`Tier::index`]; `None`: src/party_tier.json's
    /// `dungeon_odds` row for that tier).
    pub rarity: [Option<Odds>; 5],
    /// Hand sets for its strong wild Pokémon, by species name (battler's spelling: any case,
    /// spaces and dashes ignored): every strong one of that species gets it (the module's notes).
    pub rustling_sets: Vec<WildSet>,
    pub loot: Option<Loot>,
    /// Its tier finds and tier-only species (`wild.tier_finds` / `wild.tier_only`): only the
    /// screens read them here; the game draws them ([`crate::tier_lists`]).
    pub tier_lists: TierLists,
}

/// The game's nature names in its order (0 Hardy … 24 Quirky).
pub const NATURES: [&str; 25] = [
    "Hardy", "Lonely", "Brave", "Adamant", "Naughty", "Bold", "Docile", "Relaxed", "Impish", "Lax", "Timid",
    "Hasty", "Serious", "Jolly", "Naive", "Modest", "Mild", "Quiet", "Bashful", "Rash", "Calm", "Gentle",
    "Sassy", "Careful", "Quirky",
];

/// The EV names in the game's order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def).
pub const EV_NAMES: [&str; 6] = ["hp", "atk", "def", "spe", "spa", "spd"];

/// One hand set for a dungeon's strong wild Pokémon of one species (`wild.rustling_sets` in an
/// area file: written for its shaking grass / dust clouds, the module's notes). Names as the lead writes them; the host turns them into numbers
/// (`Host::apply_dungeon_sets`). IVs are always 31 (src/patches/max_ivs.json gives every wild
/// Pokémon that anyway).
#[derive(Debug, Clone, PartialEq)]
pub struct WildSet {
    /// The species it is for (every form of it).
    pub species: String,
    /// Up to four moves, in order.
    pub moves: Vec<String>,
    /// Held item (`None`: keep what the game gave it).
    pub item: Option<String>,
    /// Ability (`None`: keep the game's).
    pub ability: Option<String>,
    /// The nature's number (0 Hardy … 24 Quirky; `None`: keep the game's).
    pub nature: Option<u8>,
    /// EVs in the game's order, HP always 0: the game's own copy keeps its maximum HP (the
    /// battle's HP bars and the engine must agree), so HP EVs are refused.
    pub evs: [u8; 6],
}

impl WildSet {
    fn from_json(species: &str, v: &Value) -> Result<WildSet> {
        let moves: Vec<String> = match v.get("moves") {
            None => Vec::new(),
            Some(m) => m
                .as_array()
                .context("moves isn't a list")?
                .iter()
                .map(|x| x.as_str().map(str::to_owned).context("a move isn't a name"))
                .collect::<Result<_>>()?,
        };
        if moves.len() > 4 {
            bail!("{} moves (at most 4)", moves.len());
        }
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        let nature = match text("nature") {
            None => None,
            Some(n) => Some(
                NATURES
                    .iter()
                    .position(|x| x.eq_ignore_ascii_case(&n))
                    .with_context(|| format!("no nature {n:?}"))? as u8,
            ),
        };
        let mut evs = [0u8; 6];
        if let Some(o) = v.get("evs").and_then(Value::as_object) {
            for (k, val) in o.iter().filter(|(k, _)| !k.starts_with('_')) {
                let at = EV_NAMES
                    .iter()
                    .position(|e| e.eq_ignore_ascii_case(k))
                    .with_context(|| format!("no stat {k:?} (one of {EV_NAMES:?})"))?;
                if at == 0 {
                    bail!("HP EVs can't be given: the game's copy keeps its own maximum HP");
                }
                let n = val.as_u64().with_context(|| format!("evs.{k} isn't a number"))?;
                if n > 252 {
                    bail!("evs.{k} = {n} (at most 252)");
                }
                evs[at] = n as u8;
            }
        }
        let total: u32 = evs.iter().map(|&e| u32::from(e)).sum();
        if total > 510 {
            bail!("{total} EVs in all (at most 510)");
        }
        Ok(WildSet {
            species: species.to_owned(),
            moves,
            item: text("item"),
            ability: text("ability"),
            nature,
            evs,
        })
    }

    /// Is this the set for a species of this name (battler's spelling rules)?
    pub fn is_for(&self, name: &str) -> bool {
        let id = |s: &str| s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_lowercase();
        id(&self.species) == id(name)
    }
}

/// What its wild Pokémon drop.
#[derive(Debug, Clone)]
pub struct Loot {
    /// Per rarity (0 plain … 4 Legendary): (chance per roll in percent, rolls).
    pub drops: [(f64, u32); 5],
    pub items: Vec<LootItem>,
}

/// One item a dungeon's Pokémon may drop.
#[derive(Debug, Clone, PartialEq)]
pub struct LootItem {
    /// The game's name ("Hard Stone").
    pub item: String,
    pub weight: u32,
    /// The lowest rarity that may drop it (0 plain … 4 Legendary).
    pub min: u8,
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

impl Dungeon {
    /// Reads one area file's dungeon settings (`None`: no `wild` section, not a dungeon: the
    /// same test as the game's `IronWildZone`, codebuild's iron_dungeons.h).
    pub fn from_area(area: &Value) -> Result<Option<Dungeon>> {
        let name = area.get("name").and_then(Value::as_str).unwrap_or("?").to_owned();
        let Some(wild) = area.get("wild").filter(|w| w.is_object()) else { return Ok(None) };
        let zone =
            area.get("zone").and_then(Value::as_u64).with_context(|| format!("area {name}: no zone"))? as u16;
        let rarity = own_rows(wild).with_context(|| format!("area {name}: wild.rarity"))?;
        let mut rustling_sets = Vec::new();
        if let Some(o) = wild.get("rustling_sets").and_then(Value::as_object) {
            for (species, v) in o.iter().filter(|(k, _)| !k.starts_with('_')) {
                rustling_sets.push(
                    WildSet::from_json(species, v)
                        .with_context(|| format!("area {name}: wild.rustling_sets.{species}"))?,
                );
            }
        }
        let loot = match wild.get("loot") {
            None => None,
            Some(l) => Some(Loot::from_json(l).with_context(|| format!("area {name}: wild.loot"))?),
        };
        let tier_lists = TierLists::from_json(wild).with_context(|| format!("area {name}: wild"))?;
        Ok(Some(Dungeon { zone, name, rarity, rustling_sets, loot, tier_lists }))
    }
}

/// An area's own odds rows (`wild.rarity`: by party tier, each a src/party_tier.json row), if any.
fn own_rows(wild: &Value) -> Result<[Option<Odds>; 5]> {
    let mut rows = [None; 5];
    let Some(v) = wild.get("rarity") else { return Ok(rows) };
    let o = v.as_object().context("should be an object by party tier")?;
    for (k, row) in o.iter().filter(|(k, _)| !k.starts_with('_')) {
        let tier = Tier::from_key(k).with_context(|| format!("no party tier {k:?}"))?;
        rows[tier.index()] = Some(Odds::from_json(row).with_context(|| k.clone())?);
    }
    Ok(rows)
}

/// The odds a wild Pokémon rolls its rarity with ([`wild_odds`]), and where they come from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WildOdds {
    pub odds: &'static Odds,
    /// Which of src/party_tier.json's rows.
    pub row: Row,
    /// The dungeon's area file replaced that row (`wild.rarity`).
    pub own: bool,
}

impl WildOdds {
    /// For the log: "route odds 85 / 10 / 4 / 0.9 / 0.1" ("… (the area's own)").
    pub fn shown(&self) -> String {
        let own = if self.own { " (the area's own)" } else { "" };
        format!("{} {}{own}", self.row.words(), self.odds.shown())
    }
}

/// **The one place a wild Pokémon's odds are chosen** (the host's rolls, `Host::assign_affixes`;
/// the screens' [`wild_info_json`]; engine/core's `party_tier` module only
/// looks rows up): it picks src/party_tier.json's row (strong → `strong_odds`, a dungeon →
/// `dungeon_odds`, anywhere else → `route_odds`) at the party tier; in a dungeon whose area file
/// has its own row for that tier, that one (strong ones never: one strong table for every
/// dungeon).
pub fn wild_odds(dungeon: Option<&'static Dungeon>, strong: bool, tier: Tier) -> WildOdds {
    let row = match (strong, dungeon) {
        (true, _) => Row::Strong,
        (false, Some(_)) => Row::Dungeon,
        (false, None) => Row::Route,
    };
    if let Some(odds) = dungeon.filter(|_| row == Row::Dungeon).and_then(|d| d.rarity[tier.index()].as_ref())
    {
        return WildOdds { odds, row, own: true };
    }
    WildOdds { odds: party_tier::odds(row, tier), row, own: false }
}

impl Dungeon {
    /// The hand set for a shaking grass / dust cloud Pokémon of this species (battler's name).
    pub fn rustling_set(&self, species: &str) -> Option<&WildSet> {
        self.rustling_sets.iter().find(|s| s.is_for(species))
    }
}

impl Loot {
    fn from_json(l: &Value) -> Result<Loot> {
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
            items.push(LootItem { item, weight, min });
        }
        Ok(Loot { drops, items })
    }

    /// What one Pokémon of `rarity` drops (item names, maybe none), from `seed`.
    pub fn roll(&self, rarity: u8, seed: u64) -> Vec<&str> {
        self.roll_boosted(rarity, seed, (1, 1))
    }

    /// [`Loot::roll`] with each roll's chance multiplied by `boost` (a run's Treasure Sense, 3/2:
    /// crate::runs::loot_boost). A chance past 100 % drops one for sure and rolls the rest for a
    /// second, so the drops expected grow by exactly `boost`.
    pub fn roll_boosted(&self, rarity: u8, seed: u64, boost: (u32, u32)) -> Vec<&str> {
        let mut dice = Dice::new(seed);
        let (chance, rolls) = self.drops[usize::from(rarity.min(4))];
        let chance = chance * f64::from(boost.0) / f64::from(boost.1.max(1));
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
            let mut left = chance;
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

/// A battle's loot: the dungeon's table with its items as the game's numbers, and the battle's
/// seed (the same battle drops the same things: replays, Engine 11).
#[derive(Debug, Clone)]
pub struct LootRoller {
    pub loot: &'static Loot,
    pub ids: HashMap<String, u16>,
    pub seed: u64,
    /// Each roll's chance multiplied by this (a run's Treasure Sense; (1, 1) without).
    boost: (u32, u32),
}

impl LootRoller {
    /// The battle's loot from a dungeon (`None` when it has no loot), each roll's chance
    /// multiplied by `boost` (a run's Treasure Sense: crate::runs::loot_boost; (1, 1) without).
    /// Items the names don't know are left out (the build and a test check them).
    pub fn new(
        dungeon: &'static Dungeon,
        names: &duo_engine::names::Names,
        seed: u64,
        boost: (u32, u32),
    ) -> Option<LootRoller> {
        let loot = dungeon.loot.as_ref()?;
        let ids =
            loot.items.iter().filter_map(|i| Some((i.item.clone(), names.items.id(&i.item)?))).collect();
        Some(LootRoller { loot, ids, seed, boost })
    }

    /// The game's item numbers one defeated Pokémon (its ID in the battle, its rarity) drops.
    pub fn drops(&self, ident: u32, rarity: u8) -> Vec<u16> {
        let seed = self.seed ^ u64::from(ident + 1).wrapping_mul(0xD6E8_FEB8_6659_FD93);
        self.loot
            .roll_boosted(rarity, seed, self.boost)
            .into_iter()
            .filter_map(|n| self.ids.get(n).copied())
            .collect()
    }
}

/// Every dungeon of the area files (read once). A broken file is left out with its error in
/// [`errors`] (the build checks the same files: src/events/zz_areas.py).
pub fn all() -> &'static [Dungeon] {
    &loaded().0
}

/// What went wrong reading the area files (empty = nothing).
pub fn errors() -> &'static [String] {
    &loaded().1
}

fn loaded() -> &'static (Vec<Dungeon>, Vec<String>) {
    static LOADED: OnceLock<(Vec<Dungeon>, Vec<String>)> = OnceLock::new();
    LOADED.get_or_init(|| {
        let mut out = (Vec::new(), Vec::new());
        match serde_json::from_str::<Vec<Value>>(AREAS) {
            Ok(areas) => {
                for a in &areas {
                    match Dungeon::from_area(a) {
                        Ok(Some(d)) => out.0.push(d),
                        Ok(None) => {}
                        Err(e) => out.1.push(format!("{e:#}")),
                    }
                }
            }
            Err(e) => out.1.push(format!("the area files: {e}")),
        }
        out
    })
}

/// One dungeon of src/dungeons.json with its rooms: the engine's one table of the dungeons, read
/// once ([`registry`]). The id and key are `duo_engine::dungeons`' (the file's one reader on the
/// engine's side); the rooms come from the area files that name it (`"dungeon": "<key>"`).
#[derive(Debug)]
pub struct DungeonRooms {
    pub entry: &'static duo_engine::dungeons::Entry,
    /// Its rooms' zones. A run's effects apply in these (crate::runs).
    pub rooms: Vec<u16>,
}

/// Every dungeon of src/dungeons.json with its rooms (read once).
pub fn registry() -> &'static [DungeonRooms] {
    static REGISTRY: OnceLock<Vec<DungeonRooms>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        let areas = serde_json::from_str::<Vec<Value>>(AREAS).unwrap_or_default();
        duo_engine::dungeons::all()
            .iter()
            .map(|entry| DungeonRooms {
                entry,
                rooms: areas
                    .iter()
                    .filter(|a| a.get("dungeon").and_then(Value::as_str) == Some(entry.key.as_str()))
                    .filter_map(|a| a.get("zone").and_then(Value::as_u64).and_then(|z| u16::try_from(z).ok()))
                    .collect(),
            })
            .collect()
    })
}

/// The dungeon with this id (src/dungeons.json) and its rooms.
pub fn by_id(id: u16) -> Option<&'static DungeonRooms> {
    registry().iter().find(|d| d.entry.id == id)
}

/// The dungeon at this zone, if any.
pub fn for_zone(zone: u16) -> Option<&'static Dungeon> {
    all().iter().find(|d| d.zone == zone)
}

/// The keys only the screens read (the kind of place, doubles), straight from the zone's area file.
fn page_keys(zone: u16, out: &mut serde_json::Map<String, Value>) {
    let areas = serde_json::from_str::<Vec<Value>>(AREAS).unwrap_or_default();
    if let Some(wild) = areas
        .iter()
        .find(|a| a.get("zone").and_then(Value::as_u64) == Some(u64::from(zone)))
        .and_then(|a| a.get("wild"))
    {
        for k in ["habitat", "doubles"] {
            if let Some(v) = wild.get(k) {
                out.insert(k.into(), v.clone());
            }
        }
    }
}

/// The level a wild Pokémon written at `level` (an encounter file's slot, an area's tier-only
/// species) comes at in `zone` at a party tier: in a dungeon the level rule's `rest` step on top,
/// at most 100 (src/code/field/wild_levels.cpp `applyDungeonLevels`, src/party_tier.json
/// `dungeon_levels.rest`); anywhere else as written. Not a strong one's ([`strong_level_at`]). The screens ask this (capi `duo_wild_level`), never add the step
/// themselves.
pub fn level_at(zone: u16, tier: Tier, level: u8) -> u8 {
    match for_zone(zone) {
        Some(_) => level.saturating_add(party_tier::table().dungeon_levels[tier.index()].rest).min(100),
        None => level,
    }
}

/// The party's strongest as the game measures it for strong wild Pokémon (src/code/field/
/// wild_levels.cpp `strongestLevel`): the highest `(level, egg)` that isn't an Egg (fainted ones
/// count), at most the level cap (100 = none); 0 with nothing to measure.
pub fn strongest_level(party: impl IntoIterator<Item = (u8, bool)>, cap: u8) -> u8 {
    party.into_iter().filter(|&(_, egg)| !egg).map(|(level, _)| level).max().unwrap_or(0).min(cap)
}

/// The level a strong wild Pokémon written at `level` comes at in `zone` at a party tier, for a
/// party whose [`strongest_level`] is `strongest` (src/code/field/wild_levels.cpp `strongLevel`:
/// the strongest + the tier's `strong` step, at most 100, never below the written level). `None`
/// where no wild Pokémon is strong: outside the dungeons, or with no party to measure.
pub fn strong_level_at(zone: u16, tier: Tier, strongest: u8, level: u8) -> Option<u8> {
    for_zone(zone)?;
    let step = party_tier::table().dungeon_levels[tier.index()].strong;
    (strongest > 0).then(|| strongest.saturating_add(step).min(100).max(level))
}

/// The lowest and the highest level of a group of wild Pokémon.
pub type LevelRange = (u8, u8);

/// The levels a dungeon's encounter file writes, by what can be strong (src/wild_levels.json `chance`).
#[derive(Debug, Clone, Copy)]
pub struct WrittenLevels {
    /// Its grass / cave floor: some of them strong.
    pub ground: LevelRange,
    /// Its shaking grass / dust clouds: always strong.
    pub patches: Option<LevelRange>,
    /// Its other kinds (surf, fishing): never strong.
    pub others: Option<LevelRange>,
}

/// The levels a dungeon's wild Pokémon come at for one party ([`wild_levels`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WildLevels {
    /// Its ordinary ones, at the tier.
    pub ordinary: LevelRange,
    /// Its strong ones ([`strong_chance`] of the ordinary encounters, every shaking grass / dust
    /// cloud); `None` with no party to measure.
    pub strong: Option<LevelRange>,
}

/// The levels the wild Pokémon of the dungeon at `zone` come at for a party of this tier and
/// [`strongest_level`], from the levels its encounter file writes. The tier-only species the tier
/// reaches are counted in at their own levels. `None` outside the dungeons. The dungeon's title
/// card shows it (capi `duo_wild_levels`).
pub fn wild_levels(zone: u16, tier: Tier, strongest: u8, written: WrittenLevels) -> Option<WildLevels> {
    let dungeon = for_zone(zone)?;
    let span = |a: LevelRange, b: LevelRange| (a.0.min(b.0), a.1.max(b.1));
    let reached = dungeon.tier_lists.tier_only.iter().filter(|t| tier >= t.from);
    let ground = reached.filter_map(|t| t.levels).fold(written.ground, span);
    let any_ordinary = written.others.map_or(ground, |o| span(ground, o));
    let any_strong = written.patches.map_or(ground, |p| span(ground, p));
    let strong = |level| strong_level_at(zone, tier, strongest, level);
    Some(WildLevels {
        ordinary: (level_at(zone, tier, any_ordinary.0), level_at(zone, tier, any_ordinary.1)),
        strong: strong(any_strong.0).zip(strong(any_strong.1)),
    })
}

/// How often a dungeon's ordinary grass / cave floor encounter is strong (src/wild_levels.json
/// `chance.grass`: [times, out of]; the game decides it, src/code/field/wild_levels.cpp; the
/// screens say "1 in 3"). Shaking grass and dust clouds are always strong.
fn strong_chance() -> Option<(u64, u64)> {
    const WILD_LEVELS: &str = include_str!("../../../src/wild_levels.json");
    let v: Value = serde_json::from_str(WILD_LEVELS).ok()?;
    let c = v.get("chance")?.get("grass")?;
    Some((c.get(0)?.as_u64()?, c.get(1)?.as_u64()?))
}

/// What the screens show of a place's wild Pokémon at a party tier (docs/PARTY_TIER.md branch 6;
/// capi `duo_wild_info`, read by the route Pokédex), as JSON:
///
/// - every place: `"tier"`, `"tier_word"`, `"dungeon"`, `"odds"` (`{"plain": 55, …}`: its
///   ordinary wild Pokémon's), `"row"` (`"route_odds"` / `"dungeon_odds"`), and its tier lists
///   ([`TierLists::to_json`]: `"tier_finds"`, `"tier_only"` with `"reached"` and its levels already
///   at the tier, [`level_at`]) plus `"find_share"`
///   (the finds' share × this at the tier); a route's lists come by its encounter `file`
///   (src/party_tier.json `routes`), a dungeon's from its area file (`file` not needed);
/// - a dungeon adds `"strong_odds"` (its strong wild Pokémon's: 1 in `"strong_chance"` of its
///   ordinary encounters, every shaking grass / dust cloud), `"strong_chance": [1, 3]`,
///   `"strong_step"` (a strong one: the party's strongest, at most the cap, + this), `"own": true`
///   when its area file replaces the row, `"name"`, and `"habitat"` / `"doubles"` when the area
///   file has them.
///
/// The rows come from [`wild_odds`] and the levels from [`level_at`], as the rolls and the game's
/// levels do, so the page can't disagree with the battles.
pub fn wild_info_json(zone: u16, file: Option<u16>, tier: Tier) -> String {
    let d = for_zone(zone);
    let ordinary = wild_odds(d, false, tier);
    let table = party_tier::table();
    let mut out = serde_json::Map::new();
    out.insert("tier".into(), Value::from(tier.key()));
    out.insert("tier_word".into(), Value::from(tier.word()));
    out.insert("dungeon".into(), Value::from(d.is_some()));
    out.insert("odds".into(), ordinary.odds.to_json());
    out.insert("row".into(), Value::from(ordinary.row.key()));
    out.insert("find_share".into(), Value::from(table.find_share[tier.index()]));
    let lists = match d {
        Some(d) => Some(&d.tier_lists),
        None => file.and_then(tier_lists::for_route),
    };
    let none = TierLists::default();
    lists.unwrap_or(&none).to_json(tier, |lv| level_at(zone, tier, lv), &mut out);
    if let Some(d) = d {
        out.insert("own".into(), Value::from(ordinary.own));
        out.insert("strong_odds".into(), wild_odds(Some(d), true, tier).odds.to_json());
        if let Some((times, of)) = strong_chance() {
            out.insert("strong_chance".into(), serde_json::json!([times, of]));
        }
        out.insert("strong_step".into(), Value::from(table.dungeon_levels[tier.index()].strong));
        out.insert("name".into(), Value::from(d.name.clone()));
        page_keys(zone, &mut out);
    }
    Value::Object(out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wild_info_names_the_tier_and_its_rows() {
        let table = party_tier::table();
        for tier in Tier::ALL {
            let k = tier.index();
            let route: Value = serde_json::from_str(&wild_info_json(128, None, tier)).unwrap();
            assert_eq!((route["tier"].as_str(), route["dungeon"].as_bool()), (Some(tier.key()), Some(false)));
            assert_eq!(route["row"], "route_odds");
            assert_eq!(route["odds"]["legendary"].as_f64(), Some(table.route_odds[k].0[4]));
            assert!(route.get("strong_odds").is_none() && route.get("name").is_none());
            let grotto: Value = serde_json::from_str(&wild_info_json(221, None, tier)).unwrap();
            assert_eq!(
                (grotto["name"].as_str(), grotto["own"].as_bool()),
                (Some("Rift Grotto"), Some(false))
            );
            assert_eq!(grotto["odds"]["champion"].as_f64(), Some(table.dungeon_odds[k].0[3]));
            assert_eq!(grotto["strong_odds"]["gifted"].as_f64(), Some(table.strong_odds[k].0[2]));
            assert!(grotto["habitat"].as_str().unwrap().contains("cave"));
        }
        let v: Value = serde_json::from_str(&wild_info_json(128, None, Tier::Gifted)).unwrap();
        assert_eq!(v["tier_word"], "Gifted");
    }

    #[test]
    fn the_strongest_is_counted_as_the_game_does() {
        assert_eq!(strongest_level([(15, false), (17, false), (40, true)], 100), 17, "an Egg doesn't count");
        assert_eq!(strongest_level([(30, false), (12, false)], 17), 17, "at most the cap");
        assert_eq!(strongest_level([(40, true)], 17), 0);
        assert_eq!(strongest_level([], 17), 0);
    }

    /// What both dungeons' encounter files write.
    const BOTH: WrittenLevels = WrittenLevels { ground: (15, 18), patches: Some((17, 17)), others: None };

    /// What a player meets in both dungeons (written Lv 15-18, patches 17), for the parties of the
    /// title card's bug report (Playwright, 2026-12-22) and the edges of the rule.
    #[test]
    fn a_dungeons_levels_follow_the_party() {
        for zone in [220, 221] {
            let met = |tier, strongest| {
                let l = wild_levels(zone, tier, strongest, BOTH).expect("a dungeon");
                (l.ordinary, l.strong)
            };
            assert_eq!(met(Tier::None, 15), ((15, 18), Some((16, 18))), "a new player");
            assert_eq!(met(Tier::None, 17), ((15, 18), Some((18, 18))), "... at the cap");
            assert_eq!(met(Tier::Gifted, 17), ((17, 20), Some((20, 20))), "a Gifted party");
            assert_eq!(met(Tier::None, 24), ((15, 18), Some((25, 25))), "after Cheren");
            assert_eq!(
                met(Tier::Gifted, 5),
                ((17, 20), Some((15, 18))),
                "strong: never below the written level"
            );
            assert_eq!(met(Tier::Legendary, 98), ((21, 24), Some((100, 100))), "at most 100");
            assert_eq!(met(Tier::None, 0), ((15, 18), None), "no party to measure");
        }
        assert_eq!(wild_levels(128, Tier::None, 17, BOTH), None, "a route has no level rule");
        assert_eq!(strong_level_at(128, Tier::None, 17, 5), None);
    }

    /// A kind that is never strong (surf, fishing) widens the ordinary levels only.
    #[test]
    fn only_grass_and_patches_can_be_strong() {
        let written = WrittenLevels { others: Some((5, 40)), ..BOTH };
        let l = wild_levels(220, Tier::None, 24, written).expect("the Woods");
        assert_eq!((l.ordinary, l.strong), ((5, 40), Some((25, 25))));
    }

    /// A tier-only species written outside the ordinary list's levels widens them once reached.
    #[test]
    fn a_reached_tier_only_species_counts_in_a_dungeons_levels() {
        let levels = |tier| {
            wild_levels(220, tier, 1, WrittenLevels { ground: (17, 17), patches: None, others: None })
                .expect("the Woods")
                .ordinary
        };
        let rest = party_tier::table().dungeon_levels[Tier::Gifted.index()].rest;
        assert_eq!(levels(Tier::Trained), (17, 17));
        assert_eq!(levels(Tier::Gifted), (16 + rest, 17 + rest), "Anorith, written Lv 16-17");
    }

    #[test]
    fn the_wild_info_gives_a_dungeons_strong_row_steps_and_tier_lists() {
        let table = party_tier::table();
        let woods = for_zone(220).expect("Floccesy Woods");
        assert!(!woods.tier_lists.is_empty(), "the Woods have tier lists");
        for tier in Tier::ALL {
            let v: Value = serde_json::from_str(&wild_info_json(220, None, tier)).unwrap();
            let k = tier.index();
            assert_eq!(v["strong_chance"], serde_json::json!([1, 3]), "src/wild_levels.json chance.grass");
            let rest = table.dungeon_levels[k].rest;
            assert_eq!(level_at(220, tier, 17), 17 + rest, "the Woods' levels at the tier");
            assert_eq!(level_at(220, tier, 99), (99 + rest).min(100), "at most 100");
            assert_eq!(level_at(128, tier, 17), 17, "a route's as written");
            assert_eq!(v["strong_step"].as_u64(), Some(u64::from(table.dungeon_levels[k].strong)));
            assert_eq!(v["find_share"].as_f64(), Some(table.find_share[k]));
            assert_eq!(v["name"], "Floccesy Woods");
            let only = v["tier_only"].as_array().unwrap();
            assert_eq!(only.len(), woods.tier_lists.tier_only.len());
            for (o, t) in only.iter().zip(&woods.tier_lists.tier_only) {
                assert_eq!(o["species"].as_u64(), Some(u64::from(t.species.species)));
                assert_eq!(o["reached"].as_bool(), Some(tier >= t.from), "{} at {tier:?}", t.species.name);
                let (lo, hi) = t.levels.expect("a dungeon's are written");
                assert_eq!(o["levels"], serde_json::json!([lo + rest, hi + rest]), "at the tier");
            }
            assert_eq!(v["tier_finds"].as_array().unwrap().len(), woods.tier_lists.finds.len());
        }
        // a route has no strong row, steps or name; its lists come by its encounter file
        let route: Value = serde_json::from_str(&wild_info_json(128, Some(0xFFFF), Tier::Legendary)).unwrap();
        assert!(route.get("strong_odds").is_none() && route.get("strong_step").is_none());
        assert_eq!(route["tier_only"], serde_json::json!([]), "no lists for a file without any");
    }

    #[test]
    fn the_area_files_read() {
        assert!(errors().is_empty(), "{:?}", errors());
        let woods = for_zone(220).expect("Floccesy Woods");
        assert_eq!(woods.name, "Floccesy Woods");
        assert!(for_zone(221).is_some(), "the Rift Grotto");
        assert!(for_zone(128).is_none(), "Route 19 isn't a dungeon");
        // neither dungeon has rows of its own (the seam is for later ones)
        for d in all() {
            assert!(d.rarity.iter().all(Option::is_none), "{}", d.name);
        }
    }

    #[test]
    fn the_host_picks_the_odds_in_one_place() {
        let woods = for_zone(220);
        for tier in Tier::ALL {
            let t = tier.index();
            let table = party_tier::table();
            // a route (no dungeon): the route row; strong never happens off a dungeon
            let r = wild_odds(None, false, tier);
            assert_eq!((r.odds, r.row, r.own), (&table.route_odds[t], Row::Route, false));
            // a dungeon: its row, and the strong row for strong ones
            let d = wild_odds(woods, false, tier);
            assert_eq!((d.odds, d.row, d.own), (&table.dungeon_odds[t], Row::Dungeon, false));
            let s = wild_odds(woods, true, tier);
            assert_eq!((s.odds, s.row, s.own), (&table.strong_odds[t], Row::Strong, false));
        }
        // rarer things in a dungeon than on a route; strong ones never plain, and Champion and
        // Legendary likelier than a dungeon's ordinary ones at every party tier (Playwright,
        // 2026-12-16; kept when the strong rows were made rarer, 2026-12-20)
        let none = |strong, dungeon| wild_odds(dungeon, strong, Tier::None).odds;
        assert!(none(false, woods).percent(4) > none(false, None).percent(4));
        for tier in Tier::ALL {
            let (strong, plain) = (wild_odds(woods, true, tier).odds, wild_odds(woods, false, tier).odds);
            assert_eq!(strong.percent(0), 0.0, "{tier:?}: strong ones never plain");
            for rarity in [3, 4] {
                assert!(strong.percent(rarity) > plain.percent(rarity), "{tier:?}: rarity {rarity}");
            }
        }
    }

    #[test]
    fn an_areas_own_row_replaces_its_tiers_dungeon_row() {
        let area = serde_json::json!({
            "zone": 999, "name": "Test Cave",
            "wild": {"rarity": {"gifted": [10, 20, 30, 30, 10]}}
        });
        let d: &'static Dungeon = Box::leak(Box::new(Dungeon::from_area(&area).unwrap().unwrap()));
        let gifted = wild_odds(Some(d), false, Tier::Gifted);
        assert_eq!((gifted.odds.0, gifted.own), ([10.0, 20.0, 30.0, 30.0, 10.0], true));
        assert_eq!(gifted.shown(), "dungeon odds 10 / 20 / 30 / 30 / 10 (the area's own)");
        // the other tiers, and strong ones, keep src/party_tier.json's
        assert!(!wild_odds(Some(d), false, Tier::Champion).own);
        assert_eq!(wild_odds(Some(d), true, Tier::Gifted).row, Row::Strong);
        // a broken row stops the area (the build's check says the same: src/events/zz_areas.py)
        for bad in [
            serde_json::json!({"gifted": [10, 20, 30, 30]}),
            serde_json::json!({"gifted": [10, 20, 30, 30, 30]}),
            serde_json::json!({"mythic": [100, 0, 0, 0, 0]}),
        ] {
            let area = serde_json::json!({"zone": 999, "name": "Test Cave", "wild": {"rarity": bad}});
            assert!(Dungeon::from_area(&area).is_err(), "{area}");
        }
        // no wild section: not a dungeon
        assert!(Dungeon::from_area(&serde_json::json!({"zone": 5, "name": "Town"})).unwrap().is_none());
    }

    #[test]
    fn every_loot_item_is_an_item_the_engine_knows() {
        let names = duo_engine::names::Names::builtin().unwrap();
        for d in all() {
            for i in d.loot.iter().flat_map(|l| &l.items) {
                assert!(names.items.id(&i.item).is_some(), "{}: {:?} isn't an item", d.name, i.item);
            }
        }
    }

    #[test]
    fn rarer_pokemon_drop_more_and_better() {
        let loot = Loot::from_json(&serde_json::json!({
            "drops": {"plain": {"chance": 30, "rolls": 1}, "legendary": {"chance": 100, "rolls": 3}},
            "items": [{"item": "Potion", "weight": 5}, {"item": "PP Up", "weight": 5, "min": "legendary"}]
        }))
        .unwrap();
        let (mut plain, mut legendary, mut plain_ppup) = (0, 0, 0);
        for seed in 0..1000u64 {
            let p = loot.roll(0, seed);
            plain += p.len();
            plain_ppup += p.iter().filter(|i| **i == "PP Up").count();
            legendary += loot.roll(4, seed).len();
        }
        assert!((200..400).contains(&plain), "about 30 %: {plain}");
        assert_eq!(legendary, 3000, "three sure drops each");
        assert_eq!(plain_ppup, 0, "PP Up only from Legendary ones");
        assert_eq!(loot.roll(4, 7), loot.roll(4, 7), "the same seed, the same drops");
    }

    #[test]
    fn bad_settings_are_refused() {
        // (bad odds rows: an_areas_own_row_replaces_its_tiers_dungeon_row)
        // a wild section with only its lists is a dungeon all the same (the game's IronWildZone):
        // src/party_tier.json's dungeon rows, no loot
        let plain = serde_json::json!({"zone": 1, "name": "X", "wild": {"grass": []}});
        let d = Dungeon::from_area(&plain).unwrap().expect("a dungeon");
        assert!(d.rarity.iter().all(Option::is_none) && d.loot.is_none());
        for set in [
            serde_json::json!({"Lucario": {"evs": {"hp": 4}}}),
            serde_json::json!({"Lucario": {"evs": {"atk": 253}}}),
            serde_json::json!({"Lucario": {"evs": {"atk": 252, "spe": 252, "def": 8}}}),
            serde_json::json!({"Lucario": {"nature": "Grumpy"}}),
            serde_json::json!({"Lucario": {"moves": ["a", "b", "c", "d", "e"]}}),
        ] {
            let area = serde_json::json!({"zone": 1, "name": "X", "wild": {"rustling_sets": set}});
            assert!(Dungeon::from_area(&area).is_err(), "{set}");
        }
    }

    #[test]
    fn every_rustling_set_names_things_the_engine_knows_and_a_patch_pokemon() {
        let names = duo_engine::names::Names::builtin().unwrap();
        let areas: Vec<Value> = serde_json::from_str(AREAS).unwrap();
        for d in all() {
            let area = areas
                .iter()
                .find(|a| a.get("zone").and_then(Value::as_u64) == Some(u64::from(d.zone)))
                .unwrap();
            let slots: Vec<&str> = area["wild"]["rustling_grass"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s[0].as_str())
                .collect();
            for set in &d.rustling_sets {
                assert!(names.species_id(&set.species).is_some(), "{}: no species {:?}", d.name, set.species);
                assert!(
                    slots.iter().any(|s| set.is_for(s)),
                    "{}: {} isn't in its rustling_grass",
                    d.name,
                    set.species
                );
                for m in &set.moves {
                    assert!(names.moves.id(m).is_some(), "{}: {}: no move {m:?}", d.name, set.species);
                }
                if let Some(i) = &set.item {
                    assert!(names.items.id(i).is_some(), "{}: {}: no item {i:?}", d.name, set.species);
                }
                if let Some(a) = &set.ability {
                    assert!(names.abilities.id(a).is_some(), "{}: {}: no ability {a:?}", d.name, set.species);
                }
            }
            // every patch-only species has a set (the lead's "a real fight"); a species of the
            // area's ordinary lists has none (since 2026-12-20; src/events/zz_areas.py check_hand_sets)
            let ordinary: Vec<&str> = area["wild"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(k, _)| *k != "rustling_grass")
                .filter_map(|(_, v)| v.as_array())
                .flatten()
                .filter_map(|s| s.get(0).and_then(Value::as_str))
                .collect();
            for s in &slots {
                assert_eq!(
                    d.rustling_set(s).is_some(),
                    !ordinary.contains(s),
                    "{}: shaking-grass {s}: a set exactly when it's found only in the patches",
                    d.name
                );
            }
        }
    }
}
