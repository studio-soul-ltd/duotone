//! The four seasons, as the game draws a town in each (an opening's `season`:
//! [`crate::timeline`]). Two things change with the season:
//!
//! - **The area.** Outdoors, a zone's area (header field 1) is the first of four in a row, one
//!   per season; the game adds the season to it. Each names its own texture set, building pack
//!   and light (Aspertia: areas 210-213, texture sets 210-213, lights 0x8C-0x8F). Indoors there
//!   is one area.
//! - **Some blocks.** The map replace table (`a/0/1/0` file 0, 16-byte entries: u16 matrix, u8
//!   kind, u8 condition, u16 ids[5], u16 0xFFFF) swaps block `ids[0]` for `ids[season]` in a
//!   matrix when kind 0 (one block) has condition 0 (the season); ids[0] is spring's own
//!   (`tools/data/zones.py` `MapReplace`; matrix 0 has 13, e.g. 64 → 194 in winter).
//!
//! The game's season is the month's: January spring, February summer, March autumn, April
//! winter, then round again ([`Season::of_month`]).

use mapfmt::buildings::PackKey;
use mapfmt::AreaData;
use serde::Deserialize;

/// The map replace table's archive (file 0 is the table).
pub const MAP_REPLACE: &str = "a/0/1/0";

/// A season (the game's numbers: spring 0 … winter 3).
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum Season {
    /// 0 (the default: what the editor shows).
    #[default]
    Spring,
    /// 1.
    Summer,
    /// 2.
    Autumn,
    /// 3: snow on the ground.
    Winter,
}

impl Season {
    /// All four, in the game's order.
    pub const ALL: [Season; 4] = [Season::Spring, Season::Summer, Season::Autumn, Season::Winter];

    /// The game's number, 0-3.
    pub fn index(self) -> usize {
        self as usize
    }

    /// Its name, as the files write it.
    pub fn name(self) -> &'static str {
        ["spring", "summer", "autumn", "winter"][self.index()]
    }

    /// The season called `name` (`None`: no such season).
    pub fn from_name(name: &str) -> Option<Season> {
        Season::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The game's season in month `month` (1-12): the months take the seasons in turn.
    pub fn of_month(month: u32) -> Season {
        Season::ALL[(month.max(1) as usize - 1) % 4]
    }
}

/// The area a zone whose header names `area` uses in `season`: outdoors the season's of its
/// four, indoors (or past the table's end) its own.
pub fn area_in(areas: &[AreaData], area: usize, season: Season) -> usize {
    let outdoors = areas.get(area).is_some_and(AreaData::outdoors);
    let seasonal = area + season.index();
    if outdoors && seasonal < areas.len() {
        seasonal
    } else {
        area
    }
}

/// The area zone header `h` uses in `season` (its field 1 through [`area_in`]): it names the
/// texture set (the same number) and the building pack.
pub fn zone_area(areas: &[AreaData], h: &mapfmt::ZoneHeader, season: Season) -> usize {
    area_in(areas, h.texture_set() as usize, season)
}

/// The building pack zone header `h` uses in `season` (`None`: its area isn't in the table).
pub fn zone_pack(areas: &[AreaData], h: &mapfmt::ZoneHeader, season: Season) -> Option<PackKey> {
    let a = areas.get(zone_area(areas, h, season))?;
    Some(PackKey { outdoors: a.outdoors(), pack: a.building_pack() })
}

/// One season entry of the map replace table: in `matrix`, block `ids[0]` is `ids[season]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeasonSwap {
    /// The matrix it applies in.
    pub matrix: u16,
    /// The block's map file in each season (spring's first: the matrix's own).
    pub ids: [u16; 4],
}

/// The season entries of the map replace table's bytes (other entries are left out; a short
/// tail is ignored).
pub fn season_swaps(table: &[u8]) -> Vec<SeasonSwap> {
    let u16_at = |c: &[u8], o: usize| u16::from_le_bytes([c[o], c[o + 1]]);
    table
        .as_chunks::<16>()
        .0
        .iter()
        .filter(|c| c[2] == 0 && c[3] == 0)
        .map(|c| SeasonSwap { matrix: u16_at(c, 0), ids: std::array::from_fn(|k| u16_at(c, 4 + 2 * k)) })
        .collect()
}

/// Map file `map` of `matrix` as `season` has it.
pub fn map_in(swaps: &[SeasonSwap], matrix: u16, map: u32, season: Season) -> u32 {
    swaps
        .iter()
        .find(|s| s.matrix == matrix && u32::from(s.ids[0]) == map)
        .map_or(map, |s| u32::from(s.ids[season.index()]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(outdoors: bool, set: u16) -> AreaData {
        let mut raw = [0u8; 10];
        raw[2..4].copy_from_slice(&set.to_le_bytes());
        raw[6] = u8::from(outdoors);
        AreaData { raw }
    }

    #[test]
    fn outdoors_the_season_picks_one_of_four_areas() {
        let areas = [area(false, 0), area(true, 10), area(true, 11), area(true, 12), area(true, 13)];
        assert_eq!(area_in(&areas, 1, Season::Autumn), 3);
        assert_eq!(area_in(&areas, 1, Season::Spring), 1);
        assert_eq!(area_in(&areas, 0, Season::Winter), 0, "indoors: its own");
        assert_eq!(area_in(&areas, 3, Season::Winter), 3, "past the table: its own");
    }

    #[test]
    fn the_map_replace_table_swaps_blocks_by_season() {
        // matrix 0 block 64 is 194 in winter; an event entry (condition 3) is left out
        let mut t = Vec::new();
        for (cond, ids) in [(0u8, [64u16, 64, 64, 194, 0]), (3, [64, 500, 0, 0, 0])] {
            t.extend_from_slice(&0u16.to_le_bytes());
            t.extend_from_slice(&[0, cond]);
            ids.iter().for_each(|i| t.extend_from_slice(&i.to_le_bytes()));
            t.extend_from_slice(&0xFFFFu16.to_le_bytes());
        }
        let swaps = season_swaps(&t);
        assert_eq!(swaps, [SeasonSwap { matrix: 0, ids: [64, 64, 64, 194] }]);
        assert_eq!(map_in(&swaps, 0, 64, Season::Winter), 194);
        assert_eq!(map_in(&swaps, 0, 64, Season::Autumn), 64);
        assert_eq!(map_in(&swaps, 1, 64, Season::Winter), 64, "another matrix");
        assert_eq!(map_in(&swaps, 0, 65, Season::Winter), 65, "no entry");
    }

    #[test]
    fn names_and_months() {
        assert_eq!(Season::from_name("autumn"), Some(Season::Autumn));
        assert_eq!(Season::from_name("fall"), None);
        let months: Vec<_> = (1..=12).map(|m| Season::of_month(m).index()).collect();
        assert_eq!(months, [0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3]);
    }
}
