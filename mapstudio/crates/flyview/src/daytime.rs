//! The time of day, as the game reckons it from the DS clock: the season and the hour give one of
//! five parts of the day (morning, day, evening, night, late night), each drawn in its own light.
//! An opening whose `light` is `"clock"` ([`crate::timeline`]) is drawn in the part of the day
//! the game is in (the app passes the DS clock's month and hour), so the flight to Mom matches
//! the field it hands over to.
//!
//! The table is the game's (IREO ARM9 0x0208FF98, 4 × 24 bytes: one row per season, one byte per
//! hour, 0 morning … 4 late night), copied as numbers: in winter, for instance, late night until
//! 7, morning until 11, day until 17, evening until 19, then night.

use crate::season::Season;

/// A part of the day (the game's numbers: morning 0 … late night 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Daytime {
    /// 0.
    Morning,
    /// 1.
    Day,
    /// 2.
    Evening,
    /// 3.
    Night,
    /// 4: after midnight, before the morning.
    LateNight,
}

/// The game's table: [season][hour] → part of the day.
const TABLE: [[u8; 24]; 4] = [
    [4, 4, 4, 4, 4, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3],
    [4, 4, 4, 4, 0, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2, 2, 3, 3, 3],
    [4, 4, 4, 4, 4, 4, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3],
    [4, 4, 4, 4, 4, 4, 4, 0, 0, 0, 0, 1, 1, 1, 1, 1, 1, 2, 2, 3, 3, 3, 3, 3],
];

impl Daytime {
    /// All five, in the game's order.
    pub const ALL: [Daytime; 5] =
        [Daytime::Morning, Daytime::Day, Daytime::Evening, Daytime::Night, Daytime::LateNight];

    /// The part of the day at `hour` (0-23; later hours count round the clock) in `season`.
    pub fn of(season: Season, hour: u32) -> Daytime {
        Daytime::ALL[TABLE[season.index()][(hour % 24) as usize] as usize]
    }

    /// The light it is drawn in (a `light` name: [`crate::plan::light_number`]).
    pub fn light(self) -> &'static str {
        ["morning", "day", "evening", "night", "late_night"][self as usize]
    }

    /// What it multiplies the colours by that the DS's lights shine on (red, green, blue; midday
    /// is 1), measured from the game's field: the numbers of `sky_grade` in
    /// `shaders/flyover_sky.glsl`. People and lamps, which the lights don't reach, keep theirs.
    pub fn on_the_lit(self) -> [f32; 3] {
        [[0.77, 0.77, 1.0], [1.0; 3], [0.89, 0.67, 0.52], [0.48, 0.53, 1.0], [0.46, 0.52, 1.0]][self as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sky_shader_has_the_same_light() {
        let glsl = include_str!("../../../../shaders/flyover_sky.glsl");
        for part in Daytime::ALL.into_iter().filter(|&p| p != Daytime::Day) {
            let [r, g, b] = part.on_the_lit();
            let number = crate::plan::light_number(part.light());
            let line = format!("if (e == {number}) return vec3({r:.2}, {g:.2}, {b:.2});");
            assert!(glsl.contains(&line), "{line}");
        }
        assert_eq!(Daytime::Day.on_the_lit(), [1.0; 3]);
    }

    #[test]
    fn the_games_hours() {
        // winter: late night until 7, morning 7-10, day 11-16, evening 17-18, night 19-23
        let winter: Vec<_> = (0..24).map(|h| Daytime::of(Season::Winter, h)).collect();
        assert_eq!(winter[6], Daytime::LateNight);
        assert_eq!(winter[7], Daytime::Morning);
        assert_eq!(winter[11], Daytime::Day);
        assert_eq!(winter[17], Daytime::Evening);
        assert_eq!(winter[19], Daytime::Night);
        // summer mornings start at 4, its days last until 19
        assert_eq!(Daytime::of(Season::Summer, 4), Daytime::Morning);
        assert_eq!(Daytime::of(Season::Summer, 18), Daytime::Day);
        // every part comes in every season, and in order through the day
        for s in Season::ALL {
            let row: Vec<_> = (0..24).map(|h| Daytime::of(s, h) as u8).collect();
            let from_morning: Vec<_> = row.iter().copied().skip_while(|&p| p != 0).collect();
            assert!(from_morning.windows(2).all(|w| w[0] <= w[1]), "{s:?}: {row:?}");
            assert_eq!(*row.iter().max().unwrap(), 4);
        }
        assert_eq!(Daytime::of(Season::Spring, 36), Daytime::of(Season::Spring, 12));
    }
}
