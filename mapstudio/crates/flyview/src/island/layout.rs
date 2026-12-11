//! What the island shows, as plain data: the places with who lives in each, and the stations.
//! The app makes it from the Pocket Dimension's rules crate (`engine/pocket`, `duo-pocket`:
//! its `Store` places and members, its `Island` stations; `engine/capi`'s `island.rs` turns a
//! `Pocket` into one) and hands it over as JSON; the viewer reads one from a file. The renderer
//! needs nothing else from the rules: no records, no clock.
//!
//! ```json
//! { "places": [ { "kind": "meadow", "capacity": 16,
//!                 "members": [ { "id": 1, "species": 25 }, { "id": 2, "species": 133, "form": 0 } ],
//!                 "decorations": [ { "kind": "lamp", "tile": [3, 9] }, { "kind": "fence", "tile": [4, 9], "turn": 1 } ] } ],
//!   "stations": [ { "kind": "farm", "crop": 0 }, { "kind": "mine" }, { "kind": "bench" },
//!                 { "kind": "machine", "stat": "speed" } ] }
//! ```
//!
//! Unknown fields are refused (a misspelt one would silently do nothing).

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
    /// Finds in a cart.
    Mine,
    /// The workbench.
    Bench,
    /// A stat machine.
    Machine,
}

impl StationKind {
    /// Every kind.
    pub const ALL: [StationKind; 4] =
        [StationKind::Farm, StationKind::Mine, StationKind::Bench, StationKind::Machine];

    /// Its name in the JSON and the state.
    pub fn name(self) -> &'static str {
        match self {
            StationKind::Farm => "farm",
            StationKind::Mine => "mine",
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
            StationKind::Mine => "MINE".into(),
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
            r#"{ "places": [ { "kind": "meadow", "capacity": 1 } ], "stations": [ { "kind": "mine", "crop": 1 } ] }"#,
            r#"{ "places": [ { "kind": "desert", "capacity": 1 } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1, "decorations": [ { "kind": "lamp", "tile": [1, 1], "turn": 4 } ] } ] }"#,
            r#"{ "places": [ { "kind": "meadow", "capacity": 1, "decorations": [ { "kind": "", "tile": [1, 1] } ] } ] }"#,
        ] {
            assert!(Layout::parse(bad).is_err(), "{bad}");
        }
    }
}
