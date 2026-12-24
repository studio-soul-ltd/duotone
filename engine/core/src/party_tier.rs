//! The party tier (docs/PARTY_TIER.md; GLOSSARY.md "Party tier"): how rare the player's party
//! is, and every number that changes with it, from `src/party_tier.json` (compiled in: a phone
//! can't read the repository).
//!
//! - [`Tier`]: none, Trained, Gifted, Champion, Legendary (the rarities' order: a tier is the
//!   rarity enough of the party reach). [`party_tier`] is **the rule**; the game has its own copy
//!   in C++ (`src/code/include/party_tier.h` `PartyTierRule`), and both are tested against one
//!   case file, `engine/core/tests/data/party_tier_cases.json`.
//! - [`Odds`]: one odds row, percent per rarity; [`Odds::roll`] is the wild roll's first step
//!   (the rarity), [`crate::affixes::roll_set`] the second (the affixes).
//! - [`Table`] / [`table`]: the file. [`odds`] looks up one row ([`Row`]) at a party tier; it
//!   doesn't choose. **The one place a wild Pokémon's odds are chosen** is the host's
//!   `engine/host/src/dungeons.rs` `wild_odds`: it picks the row (strong, a dungeon, else a route)
//!   and applies an area file's own row; every roll and screen asks it.
//!
//! The game reads the same file through codebuild (`iron_party_tier.h`, `iron_wild_levels.h`).
//!
//! **Who knows the tier.** The game does (it owns "this encounter's tier": the draw and the
//! battle relay both ask `PartyTier(gameData)`, and the relay sends it to the host in IRONENGN
//! v6 `partyTier`); the app reads it for its screens with this module, its own party from the
//! reader and the partner's from co-op, and writes the partner's into story variable
//! [`PARTNER_TIER_VAR`] for the game.

use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::affixes::Dice;

/// src/party_tier.json, compiled in (public for the parts the engine itself doesn't use: the
/// routes' tier lists the screens show, `duo_engine_host::tier_lists`).
pub const DATA: &str = include_str!("../../../src/party_tier.json");

/// Story variable PartnerTier (src/events_vars.json): the co-op partner's party tier (0 none … 4
/// Legendary; 0 with no partner), written by the app, read by the game's `PartyTier`. The same
/// number is in src/code/include/party_tier.h (`IRON_PARTNER_TIER_VAR`; a test checks the three
/// agree).
pub const PARTNER_TIER_VAR: u16 = 0x408B;

/// How rare a party is. The number is the rarity it stands for (0 none … 4 Legendary).
// Rust note: `PartialOrd` / `Ord` on an enum compare in the order the variants are written, so
// `Tier::Gifted > Tier::Trained`; `#[default]` marks what `Tier::default()` gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Tier {
    #[default]
    None = 0,
    Trained = 1,
    Gifted = 2,
    Champion = 3,
    Legendary = 4,
}

impl Tier {
    /// Every tier, lowest first.
    pub const ALL: [Tier; 5] = [Tier::None, Tier::Trained, Tier::Gifted, Tier::Champion, Tier::Legendary];

    /// The tier of this number (0 none … 4 Legendary); `None` above 4.
    pub fn from_index(n: u8) -> Option<Tier> {
        Tier::ALL.get(usize::from(n)).copied()
    }

    /// The tier of a number read from the game (a story variable, a mailbox byte): above 4 is none.
    pub fn from_game(n: u32) -> Tier {
        u8::try_from(n).ok().and_then(Tier::from_index).unwrap_or_default()
    }

    /// Its place in [`Tier::ALL`] (= the rarity it stands for).
    pub fn index(self) -> usize {
        self as usize
    }

    /// The name src/party_tier.json and the case file use ("none", "gifted").
    pub fn key(self) -> &'static str {
        ["none", "trained", "gifted", "champion", "legendary"][self.index()]
    }

    /// The tier of a name ([`Tier::key`]'s spelling, any case).
    pub fn from_key(key: &str) -> Option<Tier> {
        Tier::ALL.into_iter().find(|t| t.key().eq_ignore_ascii_case(key))
    }

    /// The word a player reads ("Gifted"; "none").
    pub fn word(self) -> &'static str {
        ["none", "Trained", "Gifted", "Champion", "Legendary"][self.index()]
    }
}

/// One party Pokémon as the rule sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Member {
    /// Its rarity byte (record 0x43 bits 0-2: 0 plain … 4 Legendary; 5-7 mean nothing: plain).
    pub rarity: u8,
    /// An Egg counts as plain, whatever its bytes say.
    pub egg: bool,
}

/// **The rule**: the party's tier = the highest rarity (1 Trained … 4 Legendary) that at least
/// `min_count` of `members` reach (Eggs and rarity bytes above 4 count as plain; fainted ones
/// count: the caller passes every party Pokémon); none below that. With a co-op partner the higher
/// of the two (`partner`: theirs, [`Tier::None`] with none). With affixes off (the new-game
/// setting) always none. ([`progress_of`]'s `tier`: the one rule, with the count to the next.)
pub fn tier_of(members: &[Member], min_count: u8, partner: Tier, affixes_off: bool) -> Tier {
    progress_of(members, min_count, partner, affixes_off).tier
}

/// Where a party stands on the tiers (what the party screen shows: "Gifted", "1 / 6 Champion").
/// [`progress_of`] makes it; the screens only show it (they never count a party themselves).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// The tier that counts ([`tier_of`]): the higher of the party's own and the partner's.
    pub tier: Tier,
    /// The party's own tier (without the partner).
    pub own: Tier,
    /// The partner's tier as given ([`Tier::None`] with none).
    pub partner: Tier,
    /// The tier above [`Progress::tier`]; `None` at Legendary and with affixes off (nothing to reach).
    pub next: Option<Tier>,
    /// How many of the party's own Pokémon reach `next`'s rarity already (0 with no `next`).
    pub reach: u8,
    /// How many must (src/party_tier.json's `min_count`).
    pub min_count: u8,
    /// Affixes are off (the new-game setting): no tier at all, and the screens show none.
    pub affixes_off: bool,
}

impl Progress {
    /// As the screens read it (capi `duo_party_tier_json`): `{"tier": "gifted", "tier_word":
    /// "Gifted", "tier_index": 2, "own": "gifted", "partner": "none", "next": "champion",
    /// "next_word": "Champion", "own_index": 2, "partner_index": 0, "next_index": 3, "reach": 1,
    /// "min_count": 6, "affixes_off": false}` (`next` / `next_word` / `next_index` null at
    /// Legendary or with affixes off; the `_index` numbers are the tiers' 0 none … 4 Legendary).
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "tier": self.tier.key(),
            "tier_word": self.tier.word(),
            "tier_index": self.tier.index(),
            "own": self.own.key(),
            "partner": self.partner.key(),
            "next": self.next.map(Tier::key),
            "next_word": self.next.map(Tier::word),
            "own_index": self.own.index(),
            "partner_index": self.partner.index(),
            "next_index": self.next.map(Tier::index),
            "reach": self.reach,
            "min_count": self.min_count,
            "affixes_off": self.affixes_off,
        })
    }
}

/// How many `members` count for a rarity `r` (1-4): not an Egg, a known rarity byte, at least `r`.
fn reaching(members: &[Member], r: Tier) -> usize {
    members.iter().filter(|m| !m.egg && m.rarity <= 4 && m.rarity >= r as u8).count()
}

/// The rule with its count to the next tier ([`Progress`]). The next tier is the one above the
/// tier that counts (a partner's higher tier moves it up too), and `reach` counts only the party's
/// own Pokémon: a partner's party can't be counted towards it.
pub fn progress_of(members: &[Member], min_count: u8, partner: Tier, affixes_off: bool) -> Progress {
    if affixes_off {
        return Progress {
            tier: Tier::None,
            own: Tier::None,
            partner,
            next: None,
            reach: 0,
            min_count,
            affixes_off,
        };
    }
    // Rust note: `rev()` walks the tiers from Legendary down, so the first one reached is the
    // highest; `find` stops there.
    let own = Tier::ALL[1..]
        .iter()
        .rev()
        .copied()
        .find(|t| reaching(members, *t) >= usize::from(min_count))
        .unwrap_or_default();
    let tier = own.max(partner);
    let next = Tier::from_index(tier as u8 + 1);
    // Rust note: `map_or` gives the default (0) for `None`, else runs the closure on the value.
    let reach = next.map_or(0, |n| reaching(members, n).min(usize::from(u8::MAX)) as u8);
    Progress { tier, own, partner, next, reach, min_count, affixes_off: false }
}

/// [`progress_of`] with src/party_tier.json's `min_count`.
pub fn progress(members: &[Member], partner: Tier, affixes_off: bool) -> Progress {
    progress_of(members, table().min_count, partner, affixes_off)
}

/// [`tier_of`] with src/party_tier.json's `min_count`.
pub fn party_tier(members: &[Member], partner: Tier, affixes_off: bool) -> Tier {
    tier_of(members, table().min_count, partner, affixes_off)
}

/// The rarity names in tier order (0 plain … 4 Legendary), as src/affixes.json names them.
pub const RARITIES: [&str; 5] = ["plain", "trained", "gifted", "champion", "legendary"];

/// One odds row: percent per rarity (0 plain … 4 Legendary), adding up to 100.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Odds(pub [f64; 5]);

impl Odds {
    /// From a row of src/party_tier.json: five numbers, each 0-100, adding up to 100.
    pub fn from_json(v: &Value) -> Result<Odds> {
        let a = v.as_array().context("an odds row should be a list of 5 numbers")?;
        if a.len() != 5 {
            bail!("an odds row has 5 numbers (plain, trained, gifted, champion, legendary), not {}", a.len());
        }
        let mut row = [0.0; 5];
        for (k, x) in a.iter().enumerate() {
            let p = x.as_f64().with_context(|| format!("{} isn't a number", RARITIES[k]))?;
            if !(0.0..=100.0).contains(&p) {
                bail!("{} {p} isn't a percent", RARITIES[k]);
            }
            row[k] = p;
        }
        let total: f64 = row.iter().sum();
        if (total - 100.0).abs() > 1e-6 {
            bail!("the row adds up to {total}, not 100");
        }
        Ok(Odds(row))
    }

    /// Percent for this rarity (0 plain … 4 Legendary; 0 above).
    pub fn percent(&self, rarity: u8) -> f64 {
        self.0.get(usize::from(rarity)).copied().unwrap_or(0.0)
    }

    /// A rarity drawn with these odds (0 plain … 4 Legendary): Legendary's share of 0-100 first,
    /// then Champion's, …; what is left is plain.
    pub fn roll(&self, dice: &mut Dice) -> u8 {
        let mut x = dice.percent();
        for tier in (1..=4u8).rev() {
            let p = self.percent(tier);
            if x < p {
                return tier;
            }
            x -= p;
        }
        0
    }

    /// As a JSON object by rarity name (`{"plain": 85.0, "trained": 10.0, …}`): what the screens
    /// read.
    pub fn to_json(&self) -> Value {
        Value::Object(RARITIES.iter().zip(self.0).map(|(k, p)| ((*k).to_owned(), Value::from(p))).collect())
    }

    /// "85 / 10 / 4 / 0.9 / 0.1" (the log's and the docs' way of writing a row).
    pub fn shown(&self) -> String {
        self.0.iter().map(f64::to_string).collect::<Vec<_>>().join(" / ")
    }
}

/// Which of src/party_tier.json's odds rows ([`odds`]); the host's `dungeons::wild_odds` picks
/// one for each wild Pokémon, and its log and the screens name it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// `route_odds`: anywhere but a dungeon (routes, caves, a route's shaking grass).
    Route,
    /// `dungeon_odds`: a dungeon's wild Pokémon (a zone whose area file has a `wild` section).
    Dungeon,
    /// `strong_odds`: a dungeon's strong wild Pokémon (never plain).
    Strong,
}

impl Row {
    /// The file's name for the row ("route_odds").
    pub fn key(self) -> &'static str {
        match self {
            Row::Route => "route_odds",
            Row::Dungeon => "dungeon_odds",
            Row::Strong => "strong_odds",
        }
    }

    /// The log's words ("route odds").
    pub fn words(self) -> &'static str {
        match self {
            Row::Route => "route odds",
            Row::Dungeon => "dungeon odds",
            Row::Strong => "strong odds",
        }
    }
}

/// Levels in a dungeon at one tier (`dungeon_levels`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Levels {
    /// A strong wild Pokémon: the party's strongest (at most the cap) + this.
    pub strong: u8,
    /// The dungeon's other wild Pokémon: the area file's levels + this.
    pub rest: u8,
}

/// The whole of src/party_tier.json.
#[derive(Debug, Clone, PartialEq)]
pub struct Table {
    /// How many of the party must reach a rarity for the party to have that tier.
    pub min_count: u8,
    /// Per tier ([`Tier::index`]).
    pub route_odds: [Odds; 5],
    pub dungeon_odds: [Odds; 5],
    pub strong_odds: [Odds; 5],
    pub dungeon_levels: [Levels; 5],
    /// A dungeon's tier finds' share of its encounters is multiplied by this.
    pub find_share: [f64; 5],
}

/// One value per tier from `{"none": …, "trained": …, …}` (every tier named, nothing else).
fn per_tier<T>(v: &Value, what: &str, read: impl Fn(&Value) -> Result<T>) -> Result<[T; 5]> {
    let o = v.as_object().with_context(|| format!("{what} should be an object by tier"))?;
    if let Some(k) = o.keys().find(|k| !k.starts_with('_') && Tier::from_key(k).is_none()) {
        bail!("{what}: no tier {k:?} (none, trained, gifted, champion, legendary)");
    }
    // Rust note: `try_from` turns the `Vec` of 5 into an array of 5; it can't fail here (five
    // tiers were read), so the error arm only keeps the types happy.
    let rows = Tier::ALL
        .iter()
        .map(|t| {
            let x = o.get(t.key()).with_context(|| format!("{what}: no {} row", t.key()))?;
            read(x).with_context(|| format!("{what}.{}", t.key()))
        })
        .collect::<Result<Vec<T>>>()?;
    rows.try_into().map_err(|_| anyhow::anyhow!("{what}: not 5 tiers"))
}

impl Table {
    /// Reads the file's text (every number checked: a broken file never half-loads).
    pub fn parse(text: &str) -> Result<Table> {
        let v: Value = serde_json::from_str(text)?;
        let field = |k: &str| v.get(k).with_context(|| format!("no {k}"));
        let min_count = field("min_count")?.as_u64().context("min_count isn't a whole number")?;
        if !(1..=6).contains(&min_count) {
            bail!("min_count {min_count} should be 1-6 (a party has 6)");
        }
        let odds = |k: &str| per_tier(field(k)?, k, Odds::from_json);
        let level = |x: &Value| -> Result<u8> {
            let n = x.as_u64().context("a level step isn't a whole number")?;
            if n > 99 {
                bail!("{n} levels (at most 99)");
            }
            Ok(n as u8)
        };
        let levels = field("dungeon_levels")?;
        let strong = per_tier(levels.get("strong").context("dungeon_levels: no strong")?, "strong", level)?;
        let rest = per_tier(levels.get("rest").context("dungeon_levels: no rest")?, "rest", level)?;
        let find_share = per_tier(field("find_share")?, "find_share", |x| {
            let m = x.as_f64().context("not a number")?;
            if !(1.0..=10.0).contains(&m) {
                bail!("{m} should be 1-10 (a tier never makes a find rarer)");
            }
            Ok(m)
        })?;
        let mut dungeon_levels = [Levels { strong: 0, rest: 0 }; 5];
        for t in 0..5 {
            dungeon_levels[t] = Levels { strong: strong[t], rest: rest[t] };
        }
        let table = Table {
            min_count: min_count as u8,
            route_odds: odds("route_odds")?,
            dungeon_odds: odds("dungeon_odds")?,
            strong_odds: odds("strong_odds")?,
            dungeon_levels,
            find_share,
        };
        if table.strong_odds.iter().any(|o| o.percent(0) != 0.0) {
            bail!("strong_odds: a strong wild Pokémon is never plain (plain 0 in every row)");
        }
        Ok(table)
    }

    /// The `row` at a party tier.
    pub fn odds(&self, row: Row, tier: Tier) -> &Odds {
        let rows = match row {
            Row::Route => &self.route_odds,
            Row::Dungeon => &self.dungeon_odds,
            Row::Strong => &self.strong_odds,
        };
        &rows[tier.index()]
    }
}

/// The table, read once. A broken src/party_tier.json never gets this far: codebuild checks the
/// whole file by the same rules before every build (codebuild/src/party_tier.rs `read`: every odds
/// row of the three kinds and `find_share`; its test `a_broken_odds_row_or_share_stops_the_build`),
/// and this crate's tests read it (`the_table_reads_and_refuses_broken_rows`). So `expect` here
/// only fires on an app built from a file no ROM build accepted.
pub fn table() -> &'static Table {
    // Rust note: `OnceLock` builds the value the first time it's asked for and then hands out
    // the same one (safe across threads).
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| Table::parse(DATA).expect("src/party_tier.json is valid"))
}

/// The compiled-in table's [`Table::odds`]. Which row a wild Pokémon gets is the host's
/// `dungeons::wild_odds` (the module's notes); a caller that means one row names it here.
pub fn odds(row: Row, tier: Tier) -> &'static Odds {
    table().odds(row, tier)
}
