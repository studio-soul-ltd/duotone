//! The island's land file (`src/pocket/island_land.json`, edited in Map Studio), read into a
//! [`duo_pocket::LandPlan`] (docs/POCKET_DIMENSION.md "Plan: piece 4c-1").
//!
//! **What a save depends on.** A save keeps the tiles its Pokémon cleared by their x and z, so a
//! change to the file moves no cleared tile. Which tile holds what is decided by the `seed`, the
//! `density` of each kind (laid end to end in the kinds' fixed order, `Obstacle::ALL`: a new kind
//! added at the end re-rolls only tiles that were open ground) and the `edits`: changing one of
//! those changes the land under every save (a cleared tile stays clear; an open one may be
//! covered). The `size` cuts or extends the land without moving anything. The `nodes` (how many
//! covered tiles in 1000 hide each, by the machine's key: piece 4c-3a) roll on a scatter of
//! their own: changing them changes which covered tiles hide one, never a node already found.
//! The `area_nodes` (how many of a kind each area holds: F18, about one ore stone per area) are
//! placed by a scatter of their own on covered tiles a new island's reach doesn't touch.
//! A node the catalog marks **seen from afar** (the ore stone: the ore piece, F15) stands in the
//! open on its tile instead, found when reached. A sized node's size follows its distance from
//! `home` (`size_from_home`: each size from that many tiles on; the ore piece, F8, F18); a found
//! node keeps the size it was found with (the save stores it), so changing them changes only
//! nodes not found yet. A node edit may name a size: "ore_vein:large".

use std::collections::BTreeMap;
use std::fmt::Write as _;

use duo_pocket::catalog::Catalog;
use duo_pocket::land::{Area, Rect};
use duo_pocket::types::PlaceKind;
use duo_pocket::{LandPlan, LandShape, NodeSize, Obstacle, Tile};
use serde::Deserialize;

/// The data file built in (`src/pocket/island_land.json`).
pub const LAND_JSON: &str = include_str!("../../../src/pocket/island_land.json");

/// The land file, read: what it says, its painted parts typed (the seed, the densities, the
/// hand edits: what Map Studio's paint panel changes), the rest as written. Read with
/// [`LandFile::parse`], written with [`LandFile::to_text`] (the file's one layout), checked into
/// the rules' plan with [`LandFile::plan`]. Node keys are checked by the plan (they are the
/// catalog's).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LandFile {
    /// What the file is (its `_doc`).
    pub doc: String,
    /// Tiles across and deep.
    pub size: [u16; 2],
    /// One per Place, in Place order.
    pub areas: Vec<AreaFile>,
    /// Open ground from the start: [x, z, w, d] each.
    pub start: Vec<[u16; 4]>,
    /// The house's door.
    pub home: [u16; 2],
    /// The scatter's seed.
    pub seed: u64,
    /// How many tiles in 1000 each obstacle covers (missing: none).
    pub density: BTreeMap<Obstacle, u16>,
    /// How many covered tiles in 1000 hide each node, by the machine's key ("clay_pit").
    pub nodes: BTreeMap<String, u16>,
    /// How many of each node every area holds, by the machine's key ("ore_vein": 1).
    pub area_nodes: BTreeMap<String, u8>,
    /// From how many tiles from `home` a sized node is each size (nearer: small).
    pub size_from_home: BTreeMap<NodeSize, u16>,
    /// Nodes placed by hand.
    pub node_edits: BTreeMap<Tile, NodeEdit>,
    /// Tiles drawn by hand.
    pub edits: BTreeMap<Tile, Edit>,
}

/// One area as written: its kind of Place and its rectangle [x, z, w, d].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AreaFile {
    pub kind: String,
    pub rect: [u16; 4],
}

/// A tile drawn by hand: open ground ("clear") or an obstacle (its key).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Clear,
    Obstacle(Obstacle),
}

impl Edit {
    pub fn to_text(self) -> &'static str {
        match self {
            Edit::Clear => "clear",
            Edit::Obstacle(o) => o.key(),
        }
    }

    pub fn parse(text: &str) -> Result<Edit, String> {
        if text == "clear" {
            return Ok(Edit::Clear);
        }
        obstacle_named(text).map(Edit::Obstacle)
    }
}

/// A node placed by hand: none here ("none": the scatter's taken away), or a node by its
/// machine's key with a size or not ("ore_vein:large", "clay_pit").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeEdit {
    None,
    Node { key: String, size: Option<NodeSize> },
}

impl NodeEdit {
    pub fn to_text(&self) -> String {
        match self {
            NodeEdit::None => "none".into(),
            NodeEdit::Node { key, size: None } => key.clone(),
            NodeEdit::Node { key, size: Some(s) } => format!("{key}:{}", s.key()),
        }
    }

    pub fn parse(text: &str) -> Result<NodeEdit, String> {
        if text == "none" {
            return Ok(NodeEdit::None);
        }
        Ok(match text.split_once(':') {
            Some((key, name)) => NodeEdit::Node { key: key.into(), size: Some(size_named(name)?) },
            None => NodeEdit::Node { key: text.into(), size: None },
        })
    }
}

/// A tile as the file names it: "x,z".
pub fn tile_key((x, z): Tile) -> String {
    format!("{x},{z}")
}

/// "x,z" as a tile.
pub fn parse_tile(at: &str) -> Option<Tile> {
    let (x, z) = at.split_once(',')?;
    Some((x.trim().parse().ok()?, z.trim().parse().ok()?))
}

fn obstacle_named(name: &str) -> Result<Obstacle, String> {
    Obstacle::from_key(name).ok_or(format!("the island's land: no obstacle {name:?}"))
}

fn size_named(name: &str) -> Result<NodeSize, String> {
    NodeSize::from_key(name).ok_or(format!("the island's land: no node size {name:?}"))
}

/// The file as JSON has it (the text's own shape; [`LandFile`] is it typed).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default, rename = "_doc")]
    doc: String,
    size: [u16; 2],
    areas: Vec<AreaFile>,
    #[serde(default)]
    start: Vec<[u16; 4]>,
    seed: u64,
    density: BTreeMap<String, u16>,
    #[serde(default)]
    edits: BTreeMap<String, String>,
    home: [u16; 2],
    #[serde(default)]
    nodes: BTreeMap<String, u16>,
    #[serde(default)]
    area_nodes: BTreeMap<String, u8>,
    #[serde(default)]
    node_edits: BTreeMap<String, String>,
    #[serde(default)]
    size_from_home: BTreeMap<String, u16>,
}

/// The widest line a written list of tiles makes (characters).
const LINE_MAX: usize = 100;

impl LandFile {
    /// Reads a land file's text: errors name what is wrong (a bad tile, an unknown obstacle or
    /// size). Node keys are checked by [`LandFile::plan`].
    pub fn parse(json: &str) -> Result<LandFile, String> {
        let f: RawFile = serde_json::from_str(json).map_err(|e| format!("the island's land: {e}"))?;
        let tile = |at: &str| {
            parse_tile(at).ok_or(format!("the island's land: an edit's tile {at:?} isn't \"x,z\""))
        };
        let density = f
            .density
            .iter()
            .map(|(name, &d)| Ok((obstacle_named(name)?, d)))
            .collect::<Result<_, String>>()?;
        let edits = f
            .edits
            .iter()
            .map(|(at, what)| Ok((tile(at)?, Edit::parse(what)?)))
            .collect::<Result<_, String>>()?;
        let node_edits = f
            .node_edits
            .iter()
            .map(|(at, what)| Ok((tile(at)?, NodeEdit::parse(what)?)))
            .collect::<Result<_, String>>()?;
        let size_from_home = f
            .size_from_home
            .iter()
            .map(|(name, &d)| Ok((size_named(name)?, d)))
            .collect::<Result<_, String>>()?;
        Ok(LandFile {
            doc: f.doc,
            size: f.size,
            areas: f.areas,
            start: f.start,
            home: f.home,
            seed: f.seed,
            density,
            nodes: f.nodes,
            area_nodes: f.area_nodes,
            size_from_home,
            node_edits,
            edits,
        })
    }

    /// The file's text, in its one layout: `_doc` first, an area a line, counts on one line, the
    /// tile lists wrapped before 100 characters under their first entry; lists sorted (the
    /// obstacles and sizes in their own order, tiles by x then z), an empty optional list left
    /// out. A file written by it reads back to the same [`LandFile`] and the same text.
    pub fn to_text(&self) -> String {
        let q = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| format!("\"{s}\""));
        let counts = |items: Vec<(String, String)>| {
            let parts: Vec<String> = items.iter().map(|(k, n)| format!("{}: {n}", q(k))).collect();
            format!("{{ {} }}", parts.join(", "))
        };
        let mut out = String::from("{\n");
        // (a `write!` into a String never fails)
        let mut line = |key: &str, value: String| {
            let _ = writeln!(out, "  {}: {value},", q(key));
        };
        if !self.doc.is_empty() {
            line("_doc", q(&self.doc));
        }
        line("size", format!("[{}, {}]", self.size[0], self.size[1]));
        let areas: Vec<String> = self
            .areas
            .iter()
            .map(|a| {
                let [x, z, w, d] = a.rect;
                format!("    {{ \"kind\": {}, \"rect\": [{x}, {z}, {w}, {d}] }}", q(&a.kind))
            })
            .collect();
        line("areas", if areas.is_empty() { "[]".into() } else { format!("[\n{}\n  ]", areas.join(",\n")) });
        if !self.start.is_empty() {
            let rects: Vec<String> =
                self.start.iter().map(|[x, z, w, d]| format!("[{x}, {z}, {w}, {d}]")).collect();
            line("start", format!("[{}]", rects.join(", ")));
        }
        line("home", format!("[{}, {}]", self.home[0], self.home[1]));
        line("seed", self.seed.to_string());
        line(
            "density",
            counts(self.density.iter().map(|(o, n)| (o.key().to_string(), n.to_string())).collect()),
        );
        if !self.nodes.is_empty() {
            line("nodes", counts(self.nodes.iter().map(|(k, n)| (k.clone(), n.to_string())).collect()));
        }
        if !self.area_nodes.is_empty() {
            line(
                "area_nodes",
                counts(self.area_nodes.iter().map(|(k, n)| (k.clone(), n.to_string())).collect()),
            );
        }
        if !self.size_from_home.is_empty() {
            let items =
                self.size_from_home.iter().map(|(s, n)| (s.key().to_string(), n.to_string())).collect();
            line("size_from_home", counts(items));
        }
        if !self.node_edits.is_empty() {
            let items = self.node_edits.iter().map(|(&t, e)| (tile_key(t), e.to_text())).collect();
            line("node_edits", tiles_text(items, "  \"node_edits\": ".len(), &q));
        }
        if !self.edits.is_empty() {
            let items = self.edits.iter().map(|(&t, e)| (tile_key(t), e.to_text().to_string())).collect();
            line("edits", tiles_text(items, "  \"edits\": ".len(), &q));
        }
        // (the last line has no comma)
        out.truncate(out.len() - 2);
        out.push_str("\n}\n");
        out
    }

    /// Checks the file into the rules' plan (its nodes by `catalog`'s machine keys): every name
    /// known, every rectangle on the land, the areas apart, the nodes it hides at most an
    /// island's (duo_pocket::LandPlan::new).
    pub fn plan(&self, catalog: &Catalog) -> Result<LandPlan, String> {
        let rect = |[x, z, w, d]: [u16; 4]| Rect { at: (x, z), size: (w, d) };
        let kind = |k: &str| match k {
            "meadow" => Ok(PlaceKind::Meadow),
            other => Err(format!("the island's land: no kind of place {other:?}")),
        };
        let areas = self
            .areas
            .iter()
            .map(|a| Ok(Area { kind: kind(&a.kind)?, rect: rect(a.rect) }))
            .collect::<Result<_, String>>()?;
        let node = |key: &str| match catalog.machine_keyed(key) {
            Some(def) if def.is_node() => Ok(def.kind),
            _ => Err(format!("the island's land: no node {key:?}")),
        };
        let nodes = self.nodes.iter().map(|(key, &d)| Ok((node(key)?, d))).collect::<Result<_, String>>()?;
        let area_nodes =
            self.area_nodes.iter().map(|(key, &n)| Ok((node(key)?, n))).collect::<Result<_, String>>()?;
        let (mut node_edits, mut size_edits) = (BTreeMap::new(), BTreeMap::new());
        for (&at, what) in &self.node_edits {
            match what {
                NodeEdit::None => {
                    node_edits.insert(at, None);
                }
                NodeEdit::Node { key, size } => {
                    node_edits.insert(at, Some(node(key)?));
                    if let Some(size) = size {
                        size_edits.insert(at, *size);
                    }
                }
            }
        }
        let edits = self
            .edits
            .iter()
            .map(|(&at, e)| {
                let what = match e {
                    Edit::Clear => None,
                    Edit::Obstacle(o) => Some(*o),
                };
                (at, what)
            })
            .collect();
        let shape = LandShape {
            size: (self.size[0], self.size[1]),
            areas,
            start: self.start.iter().copied().map(rect).collect(),
            seed: self.seed,
            density: self.density.iter().map(|(&o, &d)| (o, d)).collect(),
            edits,
            home: (self.home[0], self.home[1]),
            nodes,
            area_nodes,
            node_edits,
            seen: LandShape::seen_from(catalog),
            size_from_home: self.size_from_home.iter().map(|(&s, &d)| (s, d)).collect(),
            size_edits,
        };
        LandPlan::new(shape).map_err(|e| format!("the island's land: {e:?}"))
    }
}

/// A tile list as the file writes it: `{ "29,41": "tree", "28,40": "tree",` and on, each line
/// broken before [`LINE_MAX`] and the next lined up under the first entry (the `{` stands at
/// column `col`).
fn tiles_text(items: Vec<(String, String)>, col: usize, q: &dyn Fn(&str) -> String) -> String {
    let indent = " ".repeat(col + 2);
    let mut out = String::from("{ ");
    let mut width = col + 2;
    let n = items.len();
    for (i, (at, what)) in items.into_iter().enumerate() {
        let entry = format!("{}: {}{}", q(&at), q(&what), if i + 1 == n { " }" } else { "," });
        if i > 0 {
            if width + 1 + entry.len() > LINE_MAX {
                out.push('\n');
                out.push_str(&indent);
                width = indent.len();
            } else {
                out.push(' ');
                width += 1;
            }
        }
        out.push_str(&entry);
        width += entry.len();
    }
    out
}

/// Reads and checks a land file (as [`LAND_JSON`]): [`LandFile::parse`], then [`LandFile::plan`].
pub fn plan_of(json: &str, catalog: &Catalog) -> Result<LandPlan, String> {
    LandFile::parse(json)?.plan(catalog)
}

/// The built-in plan ([`LAND_JSON`]), its nodes named by `catalog`'s machines (the caller's:
/// the app keeps the one it reads; its test proves it reads).
pub fn built_in(catalog: &Catalog) -> LandPlan {
    plan_of(LAND_JSON, catalog).expect("src/pocket/island_land.json reads")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The land file reads on the game's catalog too (src/pocket/catalog.json: every node key it
    /// names is there; catalog review finding 1), and every area holds its nodes.
    #[test]
    fn the_built_in_land_reads_on_the_games_catalog() {
        let plan = plan_of(LAND_JSON, &crate::catalog::built_in()).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(plan.areas_short().len(), 0);
    }

    #[test]
    fn the_built_in_land_reads() {
        let plan = plan_of(LAND_JSON, &Catalog::stand_in()).expect("the built-in land reads");
        let land = plan.fresh_land();
        // the first ore stone a player finds: seen from the meadow's west edge, one tree away
        // (the tree at 29,41: cleared, it reaches the stone; the ore piece, F15)
        let reach = duo_pocket::Reach::of(&land, &duo_pocket::Cleared::default());
        assert_eq!(land.obstacle_at((29, 41)), Some(Obstacle::Tree));
        assert!(reach.touches((29, 41)));
        assert_eq!(land.node_at((28, 41)), Some(duo_pocket::catalog::ORE_VEIN));
        assert_eq!(land.obstacle_at((28, 41)), None, "a stone stands in the open");
        assert!(!reach.touches((28, 41)), "not reached till the tree is cleared");
        assert!(land.seen_tiles().any(|t| t == (28, 41)));
        // and no stone is reached before it: a new island finds none at once
        assert!(land.seen_tiles().all(|t| !reach.touches(t)), "a stone next to the meadow");
        // an ore rock on the meadow's north edge, to break at once
        assert_eq!(land.obstacle_at((40, 29)), Some(Obstacle::OreRock));
        assert!(reach.touches((40, 29)));
        // how many nodes it holds (a density changed past what an island holds fails here, and
        // LandPlan::new refuses it: review B1)
        // the ore stones (F18): one per area but the meadow's, and the first by hand: 12
        let ore = Some(duo_pocket::catalog::ORE_VEIN);
        let stones: Vec<duo_pocket::Tile> = land.seen_tiles().filter(|&t| land.node_at(t) == ore).collect();
        assert_eq!(stones.len(), 12, "{stones:?}");
        // the Apricorn trees (4c-3b): nine by hand, seen from afar; the first a red one behind the
        // tree at 29,35 on the meadow's west edge
        let trees: Vec<duo_pocket::Tile> = land.seen_tiles().filter(|&t| land.node_at(t) != ore).collect();
        assert_eq!(trees.len(), 9, "{trees:?}");
        assert!(
            trees
                .iter()
                .all(|&t| land.node_at(t).is_some_and(|k| duo_pocket::catalog::APRICORN_TREES.contains(&k)))
        );
        assert_eq!(land.node_at((28, 35)), Some(duo_pocket::catalog::APRICORN_TREES[0]));
        assert_eq!(land.obstacle_at((29, 35)), Some(Obstacle::Tree));
        assert!(reach.touches((29, 35)) && !reach.touches((28, 35)), "one tree to clear to reach it");
        // every area holds what area_nodes asks (a land edited so an area's tries miss its free
        // tiles fails here, naming the area: the re-review's N3)
        assert_eq!(plan.areas_short(), &[], "areas left short of their nodes");
        for (i, a) in plan.areas().iter().enumerate().skip(1) {
            assert_eq!(stones.iter().filter(|&&t| a.rect.contains(t)).count(), 1, "area {i}");
        }
        // small near the meadow, large far out
        let size = |t| land.node_size_at(t);
        assert_eq!(size((28, 41)), NodeSize::Small, "the first");
        let near = plan.areas()[4].rect; // (west of the meadow)
        let far = plan.areas()[11].rect; // (the south-east corner)
        let in_rect = |r: duo_pocket::land::Rect| *stones.iter().find(|&&t| r.contains(t)).unwrap();
        assert_eq!(size(in_rect(near)), NodeSize::Small);
        assert_eq!(size(in_rect(far)), NodeSize::Large);
        let sizes: Vec<_> = stones.iter().map(|&t| size(t)).collect();
        assert!(NodeSize::ALL.iter().all(|s| sizes.contains(s)), "{sizes:?}");
        // the clay pits stay hidden, about as many as before; the berry bushes hidden as they are
        // (4c-3b: 10), the trees seen
        assert_eq!(land.node_count(), 56 + 9 + 10);
        assert_eq!(plan.size(), (104, 80));
        // what an island keeps of it (F19: the store file's forest): 104 × 80 obstacles two a
        // byte, 75 nodes at 7 bytes, 14 bytes of size, seed and count
        let kept = duo_pocket::file::forest_hex(land.forest()).len() / 2;
        assert_eq!(kept, 104 * 80 / 2 + 75 * 7 + 14, "{kept} bytes");
        assert_eq!(plan.areas().len(), 12);
        // the first Place's area is the start: open ground
        let a = plan.areas()[0].rect;
        for z in a.at.1..a.at.1 + a.size.1 {
            for x in a.at.0..a.at.0 + a.size.0 {
                assert_eq!(land.obstacle_at((x, z)), None);
            }
        }
    }

    #[test]
    fn the_file_is_written_in_its_one_layout() {
        // the built-in file is in the writer's layout: read and written back, the same bytes (so a
        // file Map Studio saves changes only what was painted)
        let f = LandFile::parse(LAND_JSON).unwrap();
        assert_eq!(f.to_text(), LAND_JSON);
        // a change reads back as made, and the plan sees it
        let mut g = f.clone();
        g.seed = 7;
        g.density.insert(Obstacle::Rock, 120);
        g.edits.insert((44, 29), Edit::Obstacle(Obstacle::Boulder));
        g.edits.remove(&(29, 41));
        g.node_edits.insert((60, 60), NodeEdit::Node { key: "ore_vein".into(), size: Some(NodeSize::Large) });
        let text = g.to_text();
        assert_eq!(LandFile::parse(&text).unwrap(), g);
        let plan = plan_of(&text, &Catalog::stand_in()).unwrap();
        assert_eq!((plan.seed(), plan.edits().get(&(44, 29))), (7, Some(&Some(Obstacle::Boulder))));
        // long lists break under their first entry, no line past 100 but the _doc's
        assert!(text.lines().filter(|l| !l.contains("\"_doc\"")).all(|l| l.len() <= LINE_MAX), "{text}");
    }

    #[test]
    fn the_entries_read_back_as_written() {
        for e in [Edit::Clear, Edit::Obstacle(Obstacle::OreRock)] {
            assert_eq!(Edit::parse(e.to_text()), Ok(e));
        }
        let sized = NodeEdit::Node { key: "ore_vein".into(), size: Some(NodeSize::Medium) };
        for e in [NodeEdit::None, NodeEdit::Node { key: "clay_pit".into(), size: None }, sized] {
            assert_eq!(NodeEdit::parse(&e.to_text()), Ok(e.clone()));
        }
        assert_eq!((tile_key((3, 14)), parse_tile(" 3, 14")), ("3,14".to_string(), Some((3, 14))));
        assert!(Edit::parse("tower").is_err() && NodeEdit::parse("ore_vein:huge").is_err());
        assert_eq!(parse_tile("1;2"), None);
    }

    #[test]
    fn a_bad_file_is_refused_with_its_reason() {
        let bad = |json: &str| plan_of(json, &Catalog::stand_in()).unwrap_err();
        let base = r#""size": [8, 8], "seed": 1, "home": [0, 0], "density": {}"#;
        assert!(
            bad(&format!(r#"{{ {base}, "areas": [{{"kind": "volcano", "rect": [0,0,2,2]}}] }}"#))
                .contains("volcano")
        );
        assert!(bad(&format!(r#"{{ {base}, "areas": [], "edits": {{"1,2": "tower"}} }}"#)).contains("tower"));
        assert!(bad(&format!(r#"{{ {base}, "areas": [], "edits": {{"1;2": "tree"}} }}"#)).contains("1;2"));
        assert!(
            bad(&format!(r#"{{ {base}, "areas": [{{"kind": "meadow", "rect": [6,6,4,4]}}] }}"#))
                .contains("Area")
        );
    }

    #[test]
    fn an_edit_in_the_file_is_the_plans() {
        let json = r#"{ "size": [8, 8], "seed": 1, "home": [0, 0], "density": {"tree": 1000}, "areas": [],
                        "edits": {"2,3": "clear", "4,4": "boulder"} }"#;
        let plan = plan_of(json, &Catalog::stand_in()).unwrap();
        let land = plan.fresh_land();
        assert_eq!(land.obstacle_at((2, 3)), None);
        assert_eq!(land.obstacle_at((4, 4)), Some(Obstacle::Boulder));
        assert_eq!(land.obstacle_at((0, 0)), Some(Obstacle::Tree));
    }

    #[test]
    fn a_node_edit_may_name_its_size_and_far_from_home_is_larger() {
        use duo_pocket::catalog::{CLAY_PIT, ORE_VEIN};
        let json = r#"{ "size": [8, 8], "seed": 1, "home": [0, 0], "density": {"tree": 1000}, "areas": [],
                        "size_from_home": {"medium": 3, "large": 5},
                        "node_edits": {"2,3": "ore_vein:medium", "4,4": "ore_vein", "5,5": "clay_pit",
                                       "1,2": "ore_vein", "3,0": "ore_vein"} }"#;
        let plan = plan_of(json, &Catalog::stand_in()).unwrap();
        let land = plan.fresh_land();
        assert_eq!((land.node_at((2, 3)), land.node_size_at((2, 3))), (Some(ORE_VEIN), NodeSize::Medium));
        assert_eq!(land.node_size_at((4, 4)), NodeSize::Large, "5.6 tiles from home");
        assert_eq!(land.node_size_at((1, 2)), NodeSize::Small, "near home");
        assert_eq!(land.node_size_at((3, 0)), NodeSize::Medium);
        // the ore stone is seen from afar (the catalog says): in the open; the clay pit hidden
        assert_eq!((land.obstacle_at((4, 4)), land.obstacle_at((5, 5))), (None, Some(Obstacle::Tree)));
        assert_eq!(land.node_at((5, 5)), Some(CLAY_PIT));
        let bad = |edit: &str| {
            let json = json.replace("ore_vein:medium", edit);
            plan_of(&json, &Catalog::stand_in()).unwrap_err()
        };
        assert!(bad("ore_vein:huge").contains("huge"));
        assert!(bad("gold:large").contains("gold"));
    }
}
