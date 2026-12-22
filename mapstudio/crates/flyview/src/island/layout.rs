//! What the island shows, as plain data: the places with who lives in each, and the stations.
//! The app makes it from the Pocket Dimension's rules crate (`engine/pocket`, `duo-pocket`:
//! its `Store` places and members, its `Island` stations; `engine/capi`'s `island.rs` turns a
//! `Pocket` into one) and hands it over as JSON; the viewer reads one from a file. The renderer
//! needs nothing else from the rules: no records, no clock.
//!
//! ```json
//! { "places": [ { "kind": "meadow", "capacity": 16,
//!                 "members": [ { "id": 1, "species": 25, "spot": [88, 144] }, { "id": 2, "species": 133, "form": 0 } ],
//!                 "decorations": [ { "kind": "lamp", "tile": [3, 9] }, { "kind": "fence", "tile": [4, 9], "turn": 1 } ] } ],
//!   "stations": [ { "kind": "farm", "crop": 0 }, { "kind": "bench" },
//!                 { "kind": "machine", "stat": "speed" } ] }
//! ```
//!
//! Unknown fields are refused (a misspelt one would silently do nothing).

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// The most members a place shows (the store's places hold 16 at first; an old PC moved across
/// may put more in one: Q10).
pub const MEMBERS_MAX: usize = 64;

/// The most a place may hold (its `capacity`): as many as it may show. A place's depth and its
/// spots are laid out for its capacity, so an unchecked number (65,535) would make a place 32,000
/// tiles deep and its spots take hours to pick.
pub const CAPACITY_MAX: u16 = MEMBERS_MAX as u16;

/// The most decorations in one place (more than its tiles).
pub const DECORATIONS_MAX: usize = 1024;

/// The most tiles being cleared at once (`duo-pocket`'s `island::CLEARING_MAX`).
pub const CLEARING_MAX: usize = duo_pocket::island::CLEARING_MAX;
/// The most machines and routes (`duo-pocket`'s `factory`).
pub const MACHINES_MAX: usize = duo_pocket::factory::MACHINES_MAX;
pub const ROUTES_MAX: usize = duo_pocket::factory::ROUTES_MAX;

/// The most places (the store's limit: 720 Pokémon over places of 16 and more).
pub const PLACES_MAX: usize = 45;

/// The island to draw.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layout {
    /// The places, in the store's order (a place's number is its index: `duo-pocket`'s
    /// `PlaceId`).
    pub places: Vec<PlaceLayout>,
    /// The stations (all in the first place for now), in the island's order (a station's
    /// number is its index: `duo-pocket`'s `StationId`). Empty before the Pocket Key.
    #[serde(default)]
    pub stations: Vec<StationLayout>,
    /// Every station the island can come to have (the rules' catalog, as the C API reads it:
    /// review R4): where the fixed things would go then is kept from machines
    /// ([`super::place::Place::keep_for`]). Empty: only the stations laid now.
    #[serde(default)]
    pub stations_to_come: Vec<StationKind>,
    /// The land: what has been cleared and who is clearing (piece 4c-1).
    #[serde(default)]
    pub land: LandLayout,
}

/// The land's state (`duo-pocket`'s `Island::cleared` and `clearing`; the land's shape is the
/// plan file's: crate::island::land).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandLayout {
    /// The tiles Pokémon have cleared (x across, z deep from the land's north-west corner).
    #[serde(default)]
    pub cleared: Vec<[u16; 2]>,
    /// The tiles being cleared, with their worker.
    #[serde(default)]
    pub clearing: Vec<ClearingLayout>,
    /// The machines placed (piece 4c-2).
    #[serde(default)]
    pub machines: Vec<MachineLayout>,
    /// The routes carried along.
    #[serde(default)]
    pub routes: Vec<RouteLayout>,
    /// The nodes **seen from afar** not found yet (the ore piece, F15: an ore stone stands over
    /// the forest before a Pokémon reaches it); a found one is a machine.
    #[serde(default)]
    pub seen: Vec<SeenLayout>,
    /// What stands on every tile of this island's land, as the island keeps it (F19): the view
    /// draws that forest, not the plan's own. Absent: the plan's (an island not run yet, Map
    /// Studio, the tests). In the JSON, the text `duo_pocket::file::forest_hex` writes, read once
    /// when the layout is (review F9: [`forest_text`]).
    #[serde(default, with = "forest_text")]
    pub forest: Option<Arc<duo_pocket::Forest>>,
}

/// A forest as the layout's JSON holds it: `duo_pocket::file`'s hex text, read and checked as
/// the store file's section is.
///
/// Rust note: `#[serde(with = "forest_text")]` has serde call this module's `serialize` and
/// `deserialize` for the field instead of its type's own.
mod forest_text {
    use std::sync::Arc;

    use duo_pocket::Forest;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(forest: &Option<Arc<Forest>>, s: S) -> Result<S::Ok, S::Error> {
        match forest {
            Some(f) => s.serialize_some(&duo_pocket::file::forest_hex(f)),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Arc<Forest>>, D::Error> {
        let Some(text) = Option::<String>::deserialize(d)? else { return Ok(None) };
        let forest = duo_pocket::file::read_forest_hex(&text)
            .map_err(|e| serde::de::Error::custom(format!("land.forest: {e}")))?;
        Ok(Some(Arc::new(forest)))
    }
}

/// A node seen from afar, not found yet (`duo-pocket`'s `Land::seen_tiles`, less the found).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenLayout {
    /// Its tile on the land.
    pub tile: [u16; 2],
    /// Its kit part (the kit's `machines`: `ore_vein`).
    pub kind: String,
    /// The kit part drawn flat on the ground round it ([`MachineLayout::spread`]).
    #[serde(default)]
    pub spread: Option<String>,
}

/// A placed machine (`duo-pocket`'s `factory::Machine`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineLayout {
    /// Its number (what a tap on it returns).
    pub id: u16,
    /// Its kit part (the kit's `machines`: `sawmill`, `stonecutter`, …).
    pub kind: String,
    /// Its north-west tile on the land, and its tiles across and deep as turned.
    pub tile: [u16; 2],
    pub size: [u16; 2],
    /// Quarter turns (0–3).
    #[serde(default)]
    pub turn: u8,
    /// Who works it (a member's id): it stands beside it.
    #[serde(default)]
    pub worker: Option<u32>,
    /// What it is doing (the kit's `{kind}_{state}` part when there is one: [`super::kit::Kit::machine_look`]).
    #[serde(default)]
    pub state: MachineState,
    /// The kit part drawn flat on the ground round its node's tile (a node's size shown: the ore
    /// piece, F8 `ore_vein_spread_large`), centred on [`MachineLayout::node`]. `None`: nothing.
    #[serde(default)]
    pub spread: Option<String>,
    /// The node's own tile, for one that stands on a node (a Mine over an ore stone: the stone's
    /// tile, in the middle of its 3 × 3).
    #[serde(default)]
    pub node: Option<[u16; 2]>,
}

/// What a machine is doing, for its look (hooks for its models: the ore piece, F10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MachineState {
    /// Waiting: nothing to make, or stopped.
    #[default]
    Idle,
    /// Making a batch.
    Working,
    /// Its output box is full.
    Full,
}

impl MachineState {
    /// Its name in the JSON and in a kit part's key (`mine_working`).
    pub fn name(self) -> &'static str {
        match self {
            MachineState::Idle => "idle",
            MachineState::Working => "working",
            MachineState::Full => "full",
        }
    }
}

/// A route (`duo-pocket`'s `factory::Route`): its carrier walks from `from` to `to` and back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteLayout {
    pub id: u16,
    /// Its ends on the land (a machine's middle tile, the house's door).
    pub from: [u16; 2],
    pub to: [u16; 2],
    /// Its carrier (a member's id; `None`: stopped).
    #[serde(default)]
    pub carrier: Option<u32>,
}

/// Where a route's carrier is now (the C API's `duo_pocket_island_walks`, given to the view
/// about once a second as the island's clock steps: review B1). The layout says only a route's
/// ends and carrier, so carriers walking never change it (review R1): a new island's carriers
/// wait at their start till the first walks reach it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RouteWalk {
    pub id: u16,
    pub leg: super::walk::Leg,
    /// How far along that leg (0–1), and seconds one leg takes (a positive number).
    pub along: f32,
    pub leg_seconds: f32,
}

impl RouteWalk {
    /// Its numbers make sense (a leg's seconds positive and finite, how far along 0–1).
    pub fn sound(&self) -> bool {
        sound(self.leg_seconds, self.along)
    }
}

fn sound(leg_seconds: f32, along: f32) -> bool {
    leg_seconds.is_finite() && leg_seconds > 0.0 && (0.0..=1.0).contains(&along)
}

/// A free Pokémon picking a plant (4c-3b: `duo-pocket`'s `picking::Pick`), as the walks say it:
/// it picks at the plant (`at_start`), walks to the crate it carries the fruit to (`going`),
/// puts it in (or waits there while the Crates are full: `at_end`) and walks back (`returning`);
/// then it is home again (no pick in the next walks). Its ends are tiles of the land, as a
/// route's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickWalk {
    pub member: u32,
    pub from: [u16; 2],
    pub to: [u16; 2],
    pub leg: super::walk::Leg,
    pub along: f32,
    pub leg_seconds: f32,
}

impl PickWalk {
    /// Its numbers make sense (as [`RouteWalk::sound`]).
    pub fn sound(&self) -> bool {
        sound(self.leg_seconds, self.along)
    }
}

/// Where everyone walking is now (the C API's `duo_pocket_island_walks`): the routes' carriers
/// and the pickers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Walks {
    #[serde(default)]
    pub routes: Vec<RouteWalk>,
    #[serde(default)]
    pub picks: Vec<PickWalk>,
}

/// A tile being cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClearingLayout {
    /// The tile (the land's).
    pub tile: [u16; 2],
    /// Its worker (a member's id), standing beside it; `None`: stopped.
    #[serde(default)]
    pub member: Option<u32>,
}

/// One place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceLayout {
    /// Its kind (`duo-pocket`'s `PlaceKind`): only the meadow so far.
    pub kind: PlaceKind,
    /// How many it holds (its spots are laid out for this many).
    pub capacity: u16,
    /// Who lives there.
    #[serde(default)]
    pub members: Vec<Resident>,
    /// What the player placed there (Q1 "Free placing: decorations only").
    #[serde(default)]
    pub decorations: Vec<Decoration>,
}

/// One placed decoration: a kind from the kit's data file (`fence`, `lamp`, `flowers`, `path`,
/// …: crate::island::kit, so a new kind needs no code), the tile it stands on and its turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decoration {
    /// Its kind (a key of the kit's `decorations`).
    pub kind: String,
    /// Its tile (x across, z deep) from the place's north-west corner.
    pub tile: [u16; 2],
    /// Quarter turns counter-clockwise from above (0–3).
    #[serde(default)]
    pub turn: u8,
}

/// A place's kind (`duo-pocket`'s `PlaceKind`, by name).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// Grass on a tile grid.
    Meadow,
}

/// One Pokémon living in a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resident {
    /// Its number in the store (`duo-pocket`'s `MemberId`): what a tap returns.
    pub id: u32,
    /// Its species (its battle picture).
    pub species: u16,
    /// Its form (not drawn yet: crate::battlers).
    #[serde(default)]
    pub form: u8,
    /// Where it stands, remembered by the store (`duo-pocket`'s `Spot`: x across, z deep from the
    /// place's north-west corner, in [`super::place::SPOT_PER_TILE`]ths of a tile). It stands on
    /// the nearest free ground there ([`super::place::Place::free_spot`]). `None`: not placed yet,
    /// so it gets an automatic spot, reported as `auto` for the app to remember (piece 4b-4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spot: Option<[u16; 2]>,
}

/// One station.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StationLayout {
    /// What it is (`duo-pocket`'s `Work`).
    pub kind: StationKind,
    /// A farm's crop (the catalog's crop number; null: nothing planted).
    #[serde(default)]
    pub crop: Option<u16>,
    /// A machine's stat (`hp`, `attack`, `defense`, `speed`, `sp_atk`, `sp_def`).
    #[serde(default)]
    pub stat: Option<String>,
}

/// A station's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StationKind {
    /// Berries in a plot.
    Farm,
    /// The workbench.
    Bench,
    /// A stat machine.
    Machine,
}

impl StationKind {
    /// Every kind (the station mine retired: the ore piece, F12).
    pub const ALL: [StationKind; 3] = [StationKind::Farm, StationKind::Bench, StationKind::Machine];

    /// Its name in the JSON and the state.
    pub fn name(self) -> &'static str {
        match self {
            StationKind::Farm => "farm",
            StationKind::Bench => "bench",
            StationKind::Machine => "machine",
        }
    }
}

/// A stat's name on a machine's sign.
fn stat_word(stat: &str) -> Option<&'static str> {
    Some(match stat {
        "hp" => "HP",
        "attack" => "ATTACK",
        "defense" => "DEFENSE",
        "speed" => "SPEED",
        "sp_atk" => "SP. ATK",
        "sp_def" => "SP. DEF",
        _ => return None,
    })
}

impl StationLayout {
    /// The words on its sign (the stand-in label: Q23).
    pub fn label(&self) -> String {
        match self.kind {
            StationKind::Farm => "FARM".into(),
            StationKind::Bench => "BENCH".into(),
            StationKind::Machine => match self.stat.as_deref().and_then(stat_word) {
                Some(s) => format!("{s} MACHINE"),
                None => "MACHINE".into(),
            },
        }
    }
}

impl Layout {
    /// Reads a layout from JSON, checked ([`Layout::problems`]).
    pub fn parse(json: &str) -> Result<Layout, String> {
        let layout: Layout = serde_json::from_str(json).map_err(|e| format!("the island's layout: {e}"))?;
        let problems = layout.problems();
        if problems.is_empty() {
            Ok(layout)
        } else {
            Err(problems.join("; "))
        }
    }

    /// What's wrong with it (empty = fine): no place, too many, a member id given twice or 0,
    /// a machine's stat that isn't one, a crop on something not a farm, a decoration without a
    /// kind or turned more than 3 quarters. (Whether a decoration's kind and tile fit is the
    /// island's check: crate::island::Island::new, with the kit and the places' sizes.)
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.places.is_empty() {
            out.push("no places".to_string());
        }
        if self.places.len() > PLACES_MAX {
            out.push(format!("{} places (at most {PLACES_MAX})", self.places.len()));
        }
        let mut seen = std::collections::BTreeSet::new();
        for (i, p) in self.places.iter().enumerate() {
            if p.capacity > CAPACITY_MAX {
                out.push(format!("place {i}: capacity {} (at most {CAPACITY_MAX})", p.capacity));
            }
            if p.members.len() > MEMBERS_MAX {
                out.push(format!("place {i}: {} members (at most {MEMBERS_MAX})", p.members.len()));
            }
            for m in &p.members {
                if m.id == 0 || !seen.insert(m.id) {
                    out.push(format!("place {i}: member id {} is 0 or given twice", m.id));
                }
            }
            if p.decorations.len() > DECORATIONS_MAX {
                out.push(format!(
                    "place {i}: {} decorations (at most {DECORATIONS_MAX})",
                    p.decorations.len()
                ));
            }
            for d in &p.decorations {
                if d.turn > 3 || d.kind.is_empty() {
                    out.push(format!(
                        "place {i}: decoration {:?} turn {} (a kind, and 0–3 quarter turns)",
                        d.kind, d.turn
                    ));
                }
            }
        }
        for (i, s) in self.stations.iter().enumerate() {
            match (s.kind, &s.stat) {
                (StationKind::Machine, Some(stat)) if stat_word(stat).is_none() => {
                    out.push(format!("station {i}: no stat {stat:?}"));
                }
                (StationKind::Machine, _) | (_, None) => {}
                (_, Some(_)) => out.push(format!("station {i}: only a machine has a stat")),
            }
            if s.crop.is_some() && s.kind != StationKind::Farm {
                out.push(format!("station {i}: only a farm has a crop"));
            }
        }
        if self.land.clearing.len() > CLEARING_MAX {
            out.push(format!("{} tiles being cleared (at most {CLEARING_MAX})", self.land.clearing.len()));
        }
        let (mut tiles, mut workers) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
        if self.land.machines.len() > MACHINES_MAX || self.land.routes.len() > ROUTES_MAX {
            out.push("too many machines or routes".to_string());
        }
        for m in &self.land.machines {
            if m.size[0] == 0 || m.size[1] == 0 || m.turn > 3 {
                out.push(format!("machine {}: a size and a turn 0–3", m.id));
            }
        }
        if self.land.seen.len() > duo_pocket::factory::NODES_MAX {
            out.push(format!(
                "{} nodes seen (at most {})",
                self.land.seen.len(),
                duo_pocket::factory::NODES_MAX
            ));
        }
        for c in &self.land.clearing {
            if !tiles.insert(c.tile) {
                out.push(format!("tile {:?} is being cleared twice", c.tile));
            }
            if c.member.is_some_and(|m| !seen.contains(&m) || !workers.insert(m)) {
                out.push(format!("member {:?} clears a tile but isn't stored, or clears two", c.member));
            }
        }
        out
    }

    /// Every member, with its place's number.
    pub fn residents(&self) -> impl Iterator<Item = (usize, &Resident)> {
        self.places.iter().enumerate().flat_map(|(i, p)| p.members.iter().map(move |m| (i, m)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_reads_and_is_checked() {
        let l = Layout::parse(
            r#"{ "places": [ { "kind": "meadow", "capacity": 16,
                 "members": [ { "id": 1, "species": 25 }, { "id": 2, "species": 133, "form": 1 } ],
                 "decorations": [ { "kind": "lamp", "tile": [3, 9] }, { "kind": "fence", "tile": [4, 9], "turn": 1 } ] } ],
                 "stations": [ { "kind": "farm", "crop": 2 }, { "kind": "machine", "stat": "speed" } ] }"#,
        )
        .unwrap();
        assert_eq!(l.residents().count(), 2);
        assert_eq!(l.places[0].decorations[1], Decoration { kind: "fence".into(), tile: [4, 9], turn: 1 });
        assert_eq!(l.stations[1].label(), "SPEED MACHINE");
        assert_eq!(l.stations[0].label(), "FARM");
        // refused: unknown fields, no places, ids twice or 0, a stat on a farm, a bad stat
        for bad in [
            r#"{ "places": [], "stations": [] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 65535 } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1, "speed": 2 } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 2, "members": [ { "id": 1, "species": 1 }, { "id": 1, "species": 4 } ] } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1, "members": [ { "id": 0, "species": 1 } ] } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1 } ], "stations": [ { "kind": "farm", "stat": "hp" } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1 } ], "stations": [ { "kind": "machine", "stat": "luck" } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1 } ], "stations": [ { "kind": "bench", "crop": 1 } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1 } ], "stations": [ { "kind": "mine" } ] }"#,
            r#"{ "places": [ { "kind": "desert", "capacity": 1 } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1, "decorations": [ { "kind": "lamp", "tile": [1, 1], "turn": 4 } ] } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1, "decorations": [ { "kind": "", "tile": [1, 1] } ] } ] }"#,
        ] {
            assert!(Layout::parse(bad).is_err(), "{bad}");
        }
    }
}
