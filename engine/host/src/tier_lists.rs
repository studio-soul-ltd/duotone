//! A place's party tier lists, as the screens show them (docs/PARTY_TIER.md "Data format
//! changes"; the route Pokédex's tier-only cards, branch 6): its **tier finds** (species of its own
//! lists whose share grows with the tier) and its **tier-only species** (species that come only
//! from a party tier on). Read-only here: the game draws them (src/code/field/wild_levels.cpp, its
//! tables made by codebuild/src/wild_tier.rs); the host never rolls them. **Every rule of the
//! lists lives in wild_tier.rs** (percents and their total, the place's own lists, #721, level
//! order, duplicates), which refuses a broken list before any build: this module is a plain
//! reader that trusts it (codebuild is its own workspace, so the two can't share one reader).
//!
//! Two sources, one shape ([`TierLists`]):
//! - a dungeon: its area file's `wild.tier_finds` / `wild.tier_only` (src/areas/*.json; the
//!   written `levels`, then the dungeon's level rule), kept on [`crate::dungeons::Dungeon`];
//! - a route: src/party_tier.json `routes`, one entry per encounter file (`file`; no `levels`:
//!   they come at the party's level). [`for_route`].
//!
//! [`crate::dungeons::wild_info_json`] hands them to the screens with each species' number,
//! whether the party's tier reaches it and its levels at the tier ([`crate::dungeons::level_at`]).

use std::sync::OnceLock;

use anyhow::{Context, Result};
use duo_engine::names::Names;
use duo_engine::party_tier::{self, Tier};
use serde_json::Value;

/// One species of a place's lists, with the game's number for it (the screens' pictures).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Species {
    /// As the data file writes it ("Snubbull").
    pub name: String,
    pub species: u16,
    pub form: u8,
}

/// A species that comes only from a party tier on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierOnly {
    pub species: Species,
    /// The lowest party tier it comes at.
    pub from: Tier,
    /// Its share of the place's grass, dark grass and surf encounters, in percent.
    pub percent: u8,
    /// The levels it is written at (a dungeon; then the dungeon's level rule); `None` = at the
    /// party's level (a route).
    pub levels: Option<(u8, u8)>,
}

/// A place's tier finds and tier-only species (either may be empty).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TierLists {
    pub finds: Vec<Species>,
    pub tier_only: Vec<TierOnly>,
}

/// The names' table, read once (data/names.json: big, so not per call).
pub(crate) fn names() -> Option<&'static Names> {
    static NAMES: OnceLock<Option<Names>> = OnceLock::new();
    NAMES.get_or_init(|| Names::builtin().ok()).as_ref()
}

/// A species by its name, as the host names species everywhere (data/names.json,
/// `Names::species_id`), with the form the list writes (0 when it writes none, as codebuild reads it).
fn species_of(name: &str, form: u8) -> Result<Species> {
    let (species, _) =
        names().and_then(|n| n.species_id(name)).with_context(|| format!("no species {name:?}"))?;
    Ok(Species { name: name.to_owned(), species, form })
}

impl TierLists {
    /// From an object with `tier_finds` (names) and `tier_only` (`{"species", "form"?, "from",
    /// "percent", "levels"?}`), both optional: an area file's `wild` or a `routes` entry. **A plain
    /// reader that trusts the build**: every rule (percents, totals, the place's own lists, #721,
    /// level order, duplicates) is codebuild/src/wild_tier.rs's, which refuses a broken list before
    /// any ROM is built. The only errors here are the ones that leave nothing to build the struct
    /// from: a name that isn't a species, a `from` that isn't a tier, a number that isn't one.
    pub fn from_json(v: &Value) -> Result<TierLists> {
        let mut out = TierLists::default();
        for f in v.get("tier_finds").and_then(Value::as_array).into_iter().flatten() {
            let name = f.as_str().context("a tier find isn't a species name")?;
            out.finds.push(species_of(name, 0).context("tier_finds")?);
        }
        for t in v.get("tier_only").and_then(Value::as_array).into_iter().flatten() {
            let name =
                t.get("species").and_then(Value::as_str).context("tier_only: an entry without a species")?;
            let form = t.get("form").and_then(Value::as_u64).unwrap_or(0);
            let from = t.get("from").and_then(Value::as_str).and_then(Tier::from_key);
            let from = from.with_context(|| format!("tier_only {name}: `from` isn't a party tier"))?;
            let percent = t.get("percent").and_then(Value::as_u64);
            let percent = percent.with_context(|| format!("tier_only {name}: no percent"))?;
            // Rust note: `?` inside the closure passes a missing number on as `None`.
            let levels = match t.get("levels") {
                None => None,
                Some(l) => Some(
                    (|| {
                        Some((
                            u8::try_from(l.get(0)?.as_u64()?).ok()?,
                            u8::try_from(l.get(1)?.as_u64()?).ok()?,
                        ))
                    })()
                    .with_context(|| format!("tier_only {name}: levels [min, max]"))?,
                ),
            };
            out.tier_only.push(TierOnly {
                species: species_of(name, u8::try_from(form).unwrap_or(0)).context("tier_only")?,
                from,
                percent: u8::try_from(percent).unwrap_or(u8::MAX),
                levels,
            });
        }
        Ok(out)
    }

    /// Nothing listed.
    pub fn is_empty(&self) -> bool {
        self.finds.is_empty() && self.tier_only.is_empty()
    }

    /// As the screens read it, at a party tier: `"tier_finds": [{"species", "form", "name"}]` and
    /// `"tier_only": [{"species", "form", "name", "from", "from_word", "from_index", "percent",
    /// "levels": [min, max] or null, "reached"}]` (`reached`: the tier is at least `from`;
    /// `levels` as they come at this tier: `level_at` gives each written level's, the place's
    /// level rule; null = at the party's level).
    pub fn to_json(&self, tier: Tier, level_at: impl Fn(u8) -> u8, out: &mut serde_json::Map<String, Value>) {
        let sp = |s: &Species| serde_json::json!({"species": s.species, "form": s.form, "name": s.name});
        out.insert("tier_finds".into(), Value::Array(self.finds.iter().map(sp).collect()));
        let only = self
            .tier_only
            .iter()
            .map(|t| {
                let mut o = sp(&t.species);
                o["from"] = Value::from(t.from.key());
                o["from_word"] = Value::from(t.from.word());
                o["from_index"] = Value::from(t.from.index());
                o["percent"] = Value::from(t.percent);
                o["levels"] =
                    t.levels.map_or(Value::Null, |(lo, hi)| serde_json::json!([level_at(lo), level_at(hi)]));
                o["reached"] = Value::from(tier >= t.from);
                o
            })
            .collect();
        out.insert("tier_only".into(), Value::Array(only));
    }
}

/// The routes' lists by encounter file, and what went wrong reading them.
type Routes = (Vec<(u16, TierLists)>, Vec<String>);

/// The `routes` key of a src/party_tier.json text: (encounter file, its lists). A broken entry is
/// left out with its error (codebuild refuses it before any build).
fn parse_routes(text: &str) -> Routes {
    let mut out = (Vec::new(), Vec::new());
    let v: Value = serde_json::from_str(text).unwrap_or_default();
    for r in v.get("routes").and_then(Value::as_array).into_iter().flatten() {
        let file = r.get("file").and_then(Value::as_u64).and_then(|f| u16::try_from(f).ok());
        match file
            .context("a route without its encounter file")
            .and_then(|f| Ok((f, TierLists::from_json(r)?)))
        {
            Ok(entry) => out.0.push(entry),
            Err(e) => out.1.push(format!("src/party_tier.json routes: {e:#}")),
        }
    }
    out
}

/// src/party_tier.json's routes, read once.
fn routes() -> &'static Routes {
    static ROUTES: OnceLock<Routes> = OnceLock::new();
    ROUTES.get_or_init(|| parse_routes(party_tier::DATA))
}

/// The tier lists of the route whose encounter file is `file` (zone header field 10), if any.
pub fn for_route(file: u16) -> Option<&'static TierLists> {
    routes().0.iter().find(|(f, _)| *f == file).map(|(_, l)| l)
}

/// What went wrong reading src/party_tier.json's `routes` (empty = nothing).
pub fn route_errors() -> &'static [String] {
    &routes().1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_reads_with_numbers_and_refuses_only_what_it_cant_build() {
        let v: Value = serde_json::from_str(
            r#"{"tier_finds": ["Riolu"], "tier_only": [
                {"species": "Anorith", "from": "gifted", "percent": 5, "levels": [16, 17]},
                {"species": "Snubbull", "from": "champion", "percent": 5}]}"#,
        )
        .unwrap();
        let l = TierLists::from_json(&v).unwrap();
        assert_eq!((l.finds[0].species, l.finds[0].form), (447, 0));
        assert_eq!((l.tier_only[0].species.species, l.tier_only[0].levels), (347, Some((16, 17))));
        assert_eq!((l.tier_only[1].from, l.tier_only[1].levels), (Tier::Champion, None));
        let mut out = serde_json::Map::new();
        l.to_json(Tier::Gifted, |lv| lv + 2, &mut out);
        assert_eq!(out["tier_only"][0]["reached"], true);
        assert_eq!(out["tier_only"][0]["levels"], serde_json::json!([18, 19]), "at the tier");
        assert_eq!(out["tier_only"][1]["reached"], false);
        assert_eq!(out["tier_only"][1]["from_word"], "Champion");
        assert!(out["tier_only"][1]["levels"].is_null());
        // the rules are codebuild's: a percent over 50 reads (wild_tier.rs refuses it)
        let big = r#"{"tier_only": [{"species": "Anorith", "from": "gifted", "percent": 60}]}"#;
        assert!(TierLists::from_json(&serde_json::from_str(big).unwrap()).is_ok());
        for broken in [
            r#"{"tier_finds": ["Nobody"]}"#,
            r#"{"tier_only": [{"species": "Anorith", "from": "sometimes", "percent": 5}]}"#,
            r#"{"tier_only": [{"species": "Anorith", "from": "gifted"}]}"#,
            r#"{"tier_only": [{"species": "Anorith", "from": "gifted", "percent": 5, "levels": [16]}]}"#,
        ] {
            assert!(TierLists::from_json(&serde_json::from_str(broken).unwrap()).is_err(), "{broken}");
        }
    }

    #[test]
    fn a_routes_entry_reads_by_its_file() {
        // Route 19's entry as party tier branch 3 (work/tier-routes) writes it in src/party_tier.json
        let text = r#"{"routes": [
            {"file": 128, "place": "Route 19", "tier_finds": ["Litwick", "Makuhita"], "tier_only": [
                {"species": "Snubbull", "from": "gifted", "percent": 5},
                {"species": "Kangaskhan", "from": "champion", "percent": 5},
                {"species": "Chikorita", "from": "legendary", "percent": 5}]},
            {"place": "no file"}]}"#;
        let (routes, errors) = parse_routes(text);
        assert_eq!(errors.len(), 1, "the entry without a file");
        let (file, r19) = &routes[0];
        assert_eq!(*file, 128);
        assert_eq!(r19.finds.iter().map(|s| s.species).collect::<Vec<_>>(), [607, 296]);
        let only: Vec<_> = r19.tier_only.iter().map(|t| (t.species.species, t.from, t.levels)).collect();
        assert_eq!(
            only,
            [(209, Tier::Gifted, None), (115, Tier::Champion, None), (152, Tier::Legendary, None)]
        );
    }

    #[test]
    fn the_route_lists_read() {
        assert!(route_errors().is_empty(), "{:?}", route_errors());
        assert!(for_route(0xFFFF).is_none());
        // The real src/party_tier.json: Route 19 (encounter file 128) has its tier-only species.
        let r19 = for_route(128).expect("src/party_tier.json lists Route 19 (encounter file 128)");
        assert_eq!(r19.tier_only.len(), 3, "Route 19: Snubbull, Kangaskhan, Chikorita");
    }
}
