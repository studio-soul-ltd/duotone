//! Which crowd stands at a battle place (docs/BATTLE_PLACES.md "Who watches"): the season, the hour and
//! the weather give the name of a cast, and a place's file says who that is.
//!
//! The rule is here once, for two readers: `flyview` draws the crowd round a battle, and `codebuild`
//! writes it down as a table for the DS, where the same people stand on the map
//! (docs/OVERLOOK_TRAINERS.md).

/// A season (the game's numbers: spring 0 … winter 3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
// Rust note: `cfg_attr` adds the attribute only when the crate is built with its feature `serde`.
#[cfg_attr(feature = "serde", derive(serde::Deserialize), serde(rename_all = "lowercase"))]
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

/// The sky over a battle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Weather {
    /// Nothing falls.
    #[default]
    Fair,
    /// Rain.
    Rain,
    /// Snow.
    Snow,
    /// A sandstorm.
    Sand,
    /// Mist.
    Mist,
}

impl Weather {
    /// All of them, in the order the C API numbers them.
    pub const ALL: [Weather; 5] = [Weather::Fair, Weather::Rain, Weather::Snow, Weather::Sand, Weather::Mist];

    /// How many numbers the game's own weathers have (0-14).
    pub const GAME_NUMBERS: usize = 15;

    /// Whether one wants an umbrella.
    pub fn falls(self) -> bool {
        matches!(self, Weather::Rain | Weather::Snow)
    }

    /// What the game's weather `number` is here. The app sorts them the same way before it asks for a
    /// battle place (melonDS, from the mailbox IRONEFFX); an unknown one is fair.
    pub fn of_game(number: usize) -> Weather {
        match number {
            1 | 4 | 5 | 8 => Weather::Snow,
            2 | 6 | 7 => Weather::Rain,
            3 | 12 => Weather::Sand,
            9..=11 | 13 | 14 => Weather::Mist,
            _ => Weather::Fair,
        }
    }
}

/// What the hour does to the light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartOfDay {
    /// 6-16.
    Noon,
    /// 17-18: the low sun of the late afternoon.
    Gold,
    /// 19.
    Dusk,
    /// The rest.
    Night,
}

/// When a battle is fought.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// The season.
    pub season: Season,
    /// The DS clock's hour, 0-23.
    pub hour: u32,
    /// What falls or blows.
    pub weather: Weather,
}

impl Moment {
    /// The hour's part of the day.
    pub fn part_of_day(self) -> PartOfDay {
        match self.hour {
            6..=16 => PartOfDay::Noon,
            17..=18 => PartOfDay::Gold,
            19 => PartOfDay::Dusk,
            _ => PartOfDay::Night,
        }
    }

    /// Who is there: the watchers and the wild Pokémon go by it.
    pub fn cast(self) -> Cast {
        let part = self.part_of_day();
        let cold = self.season == Season::Winter || self.weather == Weather::Snow;
        if self.weather == Weather::Rain {
            return Cast::Rain;
        }
        if cold {
            return match part {
                PartOfDay::Noon => Cast::WinterDay,
                PartOfDay::Gold => Cast::WinterEvening,
                PartOfDay::Dusk | PartOfDay::Night => Cast::WinterNight,
            };
        }
        if matches!(part, PartOfDay::Dusk | PartOfDay::Night) {
            return Cast::Night;
        }
        // (no children out in a sandstorm or in mist either)
        let fine = part == PartOfDay::Noon && self.weather == Weather::Fair;
        match (self.season, fine) {
            (Season::Spring, true) => Cast::SpringFair,
            (Season::Spring, false) => Cast::SpringEvening,
            (Season::Summer, true) => Cast::SummerFair,
            (Season::Summer, false) => Cast::SummerEvening,
            (_, true) => Cast::AutumnFair,
            (_, false) => Cast::AutumnEvening,
        }
    }

    /// The round of daily battles it belongs to. By the hour, not by the crowd: mist at noon brings the
    /// evening's people out early, and they still come back in the evening.
    pub fn round(self) -> Round {
        match (self.weather, self.part_of_day()) {
            (Weather::Rain, _) => Round::Rain,
            (_, PartOfDay::Noon) => Round::Day,
            (_, PartOfDay::Gold) => Round::Evening,
            (_, PartOfDay::Dusk | PartOfDay::Night) => Round::Night,
        }
    }
}

/// A crowd. Its place in [`Cast::ALL`] is its number in the game's table and in the save.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[allow(missing_docs)] // (their names say it)
pub enum Cast {
    SpringFair,
    SummerFair,
    AutumnFair,
    WinterDay,
    SpringEvening,
    SummerEvening,
    AutumnEvening,
    WinterEvening,
    Night,
    WinterNight,
    Rain,
}

impl Cast {
    /// All of them, by number.
    pub const ALL: [Cast; 11] = [
        Cast::SpringFair,
        Cast::SummerFair,
        Cast::AutumnFair,
        Cast::WinterDay,
        Cast::SpringEvening,
        Cast::SummerEvening,
        Cast::AutumnEvening,
        Cast::WinterEvening,
        Cast::Night,
        Cast::WinterNight,
        Cast::Rain,
    ];

    /// Its number.
    pub fn index(self) -> usize {
        self as usize
    }

    /// Its name, as a place's file writes it.
    pub fn name(self) -> &'static str {
        match self {
            Cast::SpringFair => "spring fair",
            Cast::SummerFair => "summer fair",
            Cast::AutumnFair => "autumn fair",
            Cast::WinterDay => "winter day",
            Cast::SpringEvening => "spring evening",
            Cast::SummerEvening => "summer evening",
            Cast::AutumnEvening => "autumn evening",
            Cast::WinterEvening => "winter evening",
            Cast::Night => "night",
            Cast::WinterNight => "winter night",
            Cast::Rain => "rain",
        }
    }
}

/// A round of daily battles (docs/OVERLOOK_TRAINERS.md): three every day, and rain's. Everyone in the crowd
/// can be battled once a round. Its number is in the game's table and in the save.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[allow(missing_docs)]
pub enum Round {
    Day,
    Evening,
    Night,
    Rain,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn a_dry_day_has_three_rounds_with_one_crowd_each() {
        for season in Season::ALL {
            for weather in Weather::ALL {
                let day = (0..24).map(|hour| Moment { season, hour, weather });
                let met: BTreeSet<(Round, Cast)> = day.map(|m| (m.round(), m.cast())).collect();
                let rounds: Vec<Round> = met.iter().map(|m| m.0).collect();
                if weather == Weather::Rain {
                    assert_eq!(rounds, [Round::Rain], "{season:?}");
                } else {
                    assert_eq!(rounds, [Round::Day, Round::Evening, Round::Night], "{season:?}, {weather:?}");
                }
            }
        }
    }

    #[test]
    fn winter_and_snow_have_an_evening_of_their_own() {
        let at = |season, hour, weather| Moment { season, hour, weather }.cast();
        assert_eq!(
            [16, 17, 18, 19].map(|h| at(Season::Winter, h, Weather::Fair)),
            [Cast::WinterDay, Cast::WinterEvening, Cast::WinterEvening, Cast::WinterNight]
        );
        assert_eq!(at(Season::Spring, 17, Weather::Snow), Cast::WinterEvening);
        assert_eq!(at(Season::Winter, 17, Weather::Rain), Cast::Rain);
    }

    #[test]
    fn a_cast_has_its_own_number_and_name() {
        for (number, cast) in Cast::ALL.into_iter().enumerate() {
            assert_eq!(cast.index(), number);
        }
        let names: BTreeSet<&str> = Cast::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(names.len(), Cast::ALL.len());
    }
}
