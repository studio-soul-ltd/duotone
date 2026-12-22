//! The island's catalog file (`src/pocket/catalog.json`: docs/POCKET_DIMENSION.md "Built: the
//! catalog", 7.2 piece 6), read into a [`duo_pocket::Catalog`].
//!
//! **What a save depends on:** the ids (materials, groups, crops, recipes, upgrades, machines),
//! which the store's file keeps; they are append-only. Everything else (names, times, costs,
//! badges, rates, who fits) is Playwright's to change in the file alone: a save holds none of it.
//!
//! The file names things by words, not numbers, so it reads as the player would: a material, a
//! group and a game item (from the file's own `items` list) are all *things*, named by their key;
//! moves and abilities by the file's `moves` / `abilities` lists; types by their English names.
//! A word that names nothing, or two kinds of thing sharing a word, is refused with what and where.
//!
//! Every id is locked ([`lock`], `src/pocket/catalog.lock.json`): an id names the same thing for
//! good, and a retired one is never given again.

use std::collections::BTreeMap;

use duo_pocket::Obstacle;
use duo_pocket::catalog::{
    CarryRule, Catalog, Clearing, Crop, Effect, Group, KeeperDef, KeeperJob, MachineDef, MachineStep,
    MaterialId, PickRule, Plant, Recipe, Role, Thing, Upgrade, Want, Works,
};
use duo_pocket::types::Type;
use serde::Deserialize;

pub mod lock;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod write_back;

/// The data file built in (`src/pocket/catalog.json`).
pub const CATALOG_JSON: &str = include_str!("../../../src/pocket/catalog.json");

/// A word and a count (`["wood", 3]`), in the order the file lists them.
type Pairs = Vec<(String, u16)>;

/// The data file as written (Rust note: `#[serde(deny_unknown_fields)]` refuses a field this
/// struct doesn't have, so a misspelt name in the file is an error, not a silent default).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
    #[serde(default, rename = "_doc")]
    _doc: Vec<String>,
    items: BTreeMap<String, u16>,
    moves: BTreeMap<String, u16>,
    abilities: BTreeMap<String, u16>,
    materials: Vec<MaterialFile>,
    groups: Vec<GroupFile>,
    crops: Vec<CropFile>,
    recipes: Vec<RecipeFile>,
    upgrades: Vec<UpgradeFile>,
    clearing: Vec<ClearingFile>,
    machines: Vec<MachineFile>,
    crates: CratesFile,
    picking: PickingFile,
    carry: CarryFile,
    /// The island's keepers (7.2 row 9: Celebi), each with its one job; none = no keepers.
    #[serde(default)]
    keepers: Vec<KeeperFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeeperFile {
    key: String,
    name: String,
    badges: u8,
    job: JobFile,
}

/// A keeper's job: `{"speeds_up": 2}` (what it looks after runs twice as fast).
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum JobFile {
    SpeedsUp(u32),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialFile {
    id: MaterialId,
    key: String,
    name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GroupFile {
    id: u16,
    key: String,
    name: String,
    members: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CropFile {
    id: u16,
    /// Its word (the lock keeps it with the id: [`lock`]).
    key: String,
    item: String,
    per_harvest: u16,
    seconds: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecipeFile {
    id: u16,
    /// Its word (the lock keeps it with the id: [`lock`]).
    key: String,
    inputs: Pairs,
    item: String,
    count: u16,
    seconds: u32,
    by_hand: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpgradeFile {
    id: u16,
    /// Its word (unique: `Catalog::check`); the app names the upgrade by it.
    key: String,
    badges: u8,
    cost: Pairs,
    effect: EffectFile,
}

/// An upgrade's effect: `"machine"`, `"machine_seat"`, `{"farm_bin": 2}`, `{"space": 8}`.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum EffectFile {
    FarmBin(u8),
    Machine,
    MachineSeat,
    Space(u16),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClearingFile {
    obstacle: String,
    name: String,
    badges: u8,
    seconds: u32,
    fitting: Vec<String>,
    #[serde(default)]
    moves: Vec<String>,
    drops: Pairs,
    #[serde(default)]
    extra: Pairs,
}

/// A machine kind: what every kind shares, and exactly one of its roles (`machine`, `node`,
/// `building`, `crate`, `plant`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MachineFile {
    id: u16,
    key: String,
    name: String,
    size: [u16; 2],
    #[serde(default)]
    cost: Pairs,
    badges: u8,
    machine: Option<MakerFile>,
    node: Option<NodeFile>,
    building: Option<BuildingFile>,
    #[serde(rename = "crate")]
    crate_: Option<CrateFile>,
    plant: Option<PlantFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorksFile {
    seconds: u32,
    fitting: Vec<String>,
    #[serde(default)]
    moves: Vec<String>,
    holds: u16,
    rate_alone: u32,
    rate_worked: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MakerFile {
    inputs: Pairs,
    outputs: Pairs,
    works: WorksFile,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeFile {
    outputs: Pairs,
    works: WorksFile,
    seen: bool,
    sized: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildingFile {
    over: String,
    works: WorksFile,
    #[serde(default)]
    steps: Vec<StepFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepFile {
    badges: u8,
    cost: Pairs,
    rate_alone: u32,
    rate_worked: u32,
    holds: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CrateFile {
    kinds: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlantFile {
    fruit: String,
    seconds: u32,
    most: u16,
    pickers: Vec<String>,
    seen: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CratesFile {
    house_kinds: u16,
    stack: u16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PickingFile {
    seconds: u32,
    moves: Vec<String>,
    abilities: Vec<String>,
    grow_quarters: u32,
    grow_most: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CarryFile {
    load: u16,
    fitting: Vec<String>,
    moves: Vec<String>,
    walk_seconds: u32,
    fly_seconds: u32,
}

/// The file's words, resolved: what each names. Built once from the file's lists, so every
/// lookup below says where a word that names nothing was used.
struct Words<'f> {
    file: &'f CatalogFile,
    /// Every thing's key (a material, a group, an item) to what it is.
    wants: BTreeMap<&'f str, Want>,
}

impl<'f> Words<'f> {
    fn of(file: &'f CatalogFile) -> Result<Words<'f>, String> {
        let mut wants = BTreeMap::new();
        let named = file
            .materials
            .iter()
            .map(|m| (m.key.as_str(), Want::material(m.id)))
            .chain(file.groups.iter().map(|g| (g.key.as_str(), Want::Group(g.id))))
            .chain(file.items.iter().map(|(k, &i)| (k.as_str(), Want::item(i))));
        for (key, want) in named {
            if wants.insert(key, want).is_some() {
                return Err(format!(
                    "the word {key:?} names two things (materials, groups and items share words)"
                ));
            }
        }
        Ok(Words { file, wants })
    }

    fn want(&self, word: &str, at: &str) -> Result<Want, String> {
        self.wants.get(word).copied().ok_or(format!("{at}: no material, group or item {word:?}"))
    }

    /// One thing (a material or an item; not a group).
    fn thing(&self, word: &str, at: &str) -> Result<Thing, String> {
        self.want(word, at)?.thing().ok_or(format!("{at}: {word:?} is a group, not one thing"))
    }

    fn material(&self, word: &str, at: &str) -> Result<MaterialId, String> {
        match self.thing(word, at)? {
            Thing::Material(m) => Ok(m),
            Thing::Item(_) => Err(format!("{at}: {word:?} is an item, not a material")),
        }
    }

    fn item(&self, word: &str, at: &str) -> Result<u16, String> {
        self.file.items.get(word).copied().ok_or(format!("{at}: no item {word:?} in `items`"))
    }

    fn materials(&self, pairs: &Pairs, at: &str) -> Result<Vec<(MaterialId, u16)>, String> {
        pairs.iter().map(|(w, n)| Ok((self.material(w, at)?, *n))).collect()
    }

    fn things(&self, pairs: &Pairs, at: &str) -> Result<Vec<(Thing, u16)>, String> {
        pairs.iter().map(|(w, n)| Ok((self.thing(w, at)?, *n))).collect()
    }

    fn wants_of(&self, pairs: &Pairs, at: &str) -> Result<Vec<(Want, u16)>, String> {
        pairs.iter().map(|(w, n)| Ok((self.want(w, at)?, *n))).collect()
    }

    fn numbers(
        list: &BTreeMap<String, u16>,
        what: &str,
        words: &[String],
        at: &str,
    ) -> Result<Vec<u16>, String> {
        words
            .iter()
            .map(|w| list.get(w).copied().ok_or(format!("{at}: no {what} {w:?} in `{what}s`")))
            .collect()
    }

    fn moves(&self, words: &[String], at: &str) -> Result<Vec<u16>, String> {
        Words::numbers(&self.file.moves, "move", words, at)
    }

    fn abilities(&self, words: &[String], at: &str) -> Result<Vec<u16>, String> {
        Words::numbers(&self.file.abilities, "ability", words, at)
    }

    fn types(words: &[String], at: &str) -> Result<Vec<Type>, String> {
        words.iter().map(|w| Type::from_name(w).ok_or(format!("{at}: no type {w:?}"))).collect()
    }

    fn works(&self, w: &WorksFile, at: &str) -> Result<Works, String> {
        Ok(Works {
            seconds: w.seconds,
            fitting: Words::types(&w.fitting, at)?,
            moves: self.moves(&w.moves, at)?,
            holds: w.holds,
            rate_alone: w.rate_alone,
            rate_worked: w.rate_worked,
        })
    }

    fn machine(&self, m: &MachineFile) -> Result<MachineDef, String> {
        let at = format!("machine {:?}", m.key);
        let at = at.as_str();
        // (Rust note: matching a tuple of `Option`s lists every allowed shape: exactly one role
        // is `Some`; `_` catches every other mix, so nothing is left unchecked)
        let role = match (&m.machine, &m.node, &m.building, &m.crate_, &m.plant) {
            (Some(r), None, None, None, None) => self.maker(r, at)?,
            (None, Some(r), None, None, None) => self.node(r, at)?,
            (None, None, Some(r), None, None) => self.building(r, at)?,
            (None, None, None, Some(r), None) => Role::Crate { kinds: r.kinds },
            (None, None, None, None, Some(r)) => self.plant(r, at)?,
            _ => return Err(format!("{at}: exactly one of machine, node, building, crate, plant")),
        };
        Ok(MachineDef {
            kind: m.id,
            key: m.key.clone(),
            name: m.name.clone(),
            size: (m.size[0], m.size[1]),
            cost: self.materials(&m.cost, at)?,
            badges: m.badges,
            role,
        })
    }

    fn maker(&self, r: &MakerFile, at: &str) -> Result<Role, String> {
        Ok(Role::Machine {
            inputs: self.wants_of(&r.inputs, at)?,
            outputs: self.things(&r.outputs, at)?,
            works: self.works(&r.works, at)?,
        })
    }

    fn node(&self, r: &NodeFile, at: &str) -> Result<Role, String> {
        Ok(Role::Node {
            outputs: self.things(&r.outputs, at)?,
            works: self.works(&r.works, at)?,
            seen: r.seen,
            sized: r.sized,
        })
    }

    fn building(&self, r: &BuildingFile, at: &str) -> Result<Role, String> {
        let over = self
            .file
            .machines
            .iter()
            .find(|o| o.key == r.over)
            .ok_or(format!("{at}: no machine {:?}", r.over))?;
        let steps = r
            .steps
            .iter()
            .map(|s| {
                Ok(MachineStep {
                    badges: s.badges,
                    cost: self.materials(&s.cost, at)?,
                    rate_alone: s.rate_alone,
                    rate_worked: s.rate_worked,
                    holds: s.holds,
                })
            })
            .collect::<Result<_, String>>()?;
        Ok(Role::Building { over: over.id, works: self.works(&r.works, at)?, steps })
    }

    fn plant(&self, p: &PlantFile, at: &str) -> Result<Role, String> {
        Ok(Role::Plant(Plant {
            fruit: self.thing(&p.fruit, at)?,
            seconds: p.seconds,
            most: p.most,
            pickers: Words::types(&p.pickers, at)?,
            seen: p.seen,
        }))
    }
}

/// Reads a catalog file (as [`CATALOG_JSON`]) and checks it: every word names something, and the
/// catalog keeps the design's limits ([`Catalog::check`]: timers, ids used once, machines well
/// formed). An error says what and where.
pub fn catalog_of(json: &str) -> Result<Catalog, String> {
    let f: CatalogFile = serde_json::from_str(json).map_err(|e| format!("the island's catalog: {e}"))?;
    let words = Words::of(&f).map_err(|e| format!("the island's catalog: {e}"))?;
    let catalog = read(&f, &words).map_err(|e| format!("the island's catalog: {e}"))?;
    let wrong = catalog.check();
    if !wrong.is_empty() {
        return Err(format!("the island's catalog: {}", wrong.join("; ")));
    }
    Ok(catalog)
}

fn read(f: &CatalogFile, words: &Words) -> Result<Catalog, String> {
    let groups = f
        .groups
        .iter()
        .map(|g| {
            let at = format!("group {:?}", g.key);
            let members = g.members.iter().map(|w| words.thing(w, &at)).collect::<Result<_, String>>()?;
            Ok(Group { id: g.id, key: g.key.clone(), name: g.name.clone(), members })
        })
        .collect::<Result<_, String>>()?;
    let crops = f
        .crops
        .iter()
        .map(|c| {
            let item = words.item(&c.item, &format!("crop {}", c.id))?;
            Ok(Crop { id: c.id, item, per_harvest: c.per_harvest, seconds: c.seconds })
        })
        .collect::<Result<_, String>>()?;
    let recipes = f
        .recipes
        .iter()
        .map(|r| {
            let at = format!("recipe {}", r.id);
            Ok(Recipe {
                id: r.id,
                inputs: words.materials(&r.inputs, &at)?,
                item: words.item(&r.item, &at)?,
                count: r.count,
                seconds: r.seconds,
                by_hand: r.by_hand,
            })
        })
        .collect::<Result<_, String>>()?;
    let upgrades = f
        .upgrades
        .iter()
        .map(|u| {
            let effect = match u.effect {
                EffectFile::FarmBin(n) => Effect::FarmBin(n),
                EffectFile::Machine => Effect::Machine,
                EffectFile::MachineSeat => Effect::MachineSeat,
                EffectFile::Space(n) => Effect::Space(n),
            };
            let cost = words.materials(&u.cost, &format!("upgrade {:?}", u.key))?;
            Ok(Upgrade { id: u.id, key: u.key.clone(), badges: u.badges, cost, effect })
        })
        .collect::<Result<_, String>>()?;
    let clearing = f
        .clearing
        .iter()
        .map(|c| {
            let at = format!("clearing {:?}", c.obstacle);
            Ok(Clearing {
                obstacle: Obstacle::from_key(&c.obstacle).ok_or(format!("{at}: no such obstacle"))?,
                name: c.name.clone(),
                fitting: Words::types(&c.fitting, &at)?,
                badges: c.badges,
                seconds: c.seconds,
                drops: words.materials(&c.drops, &at)?,
                extra: words.materials(&c.extra, &at)?,
                moves: words.moves(&c.moves, &at)?,
            })
        })
        .collect::<Result<_, String>>()?;
    let machines = f.machines.iter().map(|m| words.machine(m)).collect::<Result<_, String>>()?;
    let picking = PickRule {
        seconds: f.picking.seconds,
        moves: words.moves(&f.picking.moves, "picking")?,
        abilities: words.abilities(&f.picking.abilities, "picking")?,
        grow_quarters: f.picking.grow_quarters,
        grow_most: f.picking.grow_most,
    };
    let carry = CarryRule {
        load: f.carry.load,
        fitting: Words::types(&f.carry.fitting, "carry")?,
        moves: words.moves(&f.carry.moves, "carry")?,
        walk_seconds: f.carry.walk_seconds,
        fly_seconds: f.carry.fly_seconds,
    };
    Ok(Catalog {
        crops,
        recipes,
        upgrades,
        clearing,
        materials: f.materials.iter().map(|m| (m.id, m.name.clone())).collect(),
        machines,
        carry,
        groups,
        house_kinds: f.crates.house_kinds,
        crate_stack: f.crates.stack,
        picking,
        keepers: f
            .keepers
            .iter()
            .map(|k| KeeperDef {
                key: k.key.clone(),
                name: k.name.clone(),
                badges: k.badges,
                job: match k.job {
                    JobFile::SpeedsUp(times) => KeeperJob::SpeedsUp { times },
                },
            })
            .collect(),
    })
}

/// The built-in catalog ([`CATALOG_JSON`]; its test proves it reads), checked against its id lock
/// ([`lock::LOCK_JSON`]) as it is read, so a data-only edit can't ship with a stale lock: every
/// build that reads the catalog (the app, release builds) stops at once, as for a catalog that
/// doesn't read. (Microseconds, once: the app keeps the answer.)
pub fn built_in() -> Catalog {
    let catalog = catalog_of(CATALOG_JSON).expect("src/pocket/catalog.json reads");
    if let Err(e) = lock::check(CATALOG_JSON, lock::LOCK_JSON) {
        panic!("src/pocket/catalog.lock.json: {e}");
    }
    catalog
}
