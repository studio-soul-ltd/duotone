//! The player's limits for the island's rules (Pocket piece 5, docs/POCKET_DIMENSION.md "Plan:
//! piece 5"): what the game publishes in its IRONPOCK mailbox (`levelCap`, `badges`, `settings`:
//! src/code/pocket/pocket.cpp, 7 at the top) and the test windows' badge switch, made into the
//! rules' `duo_pocket::Limits` in one place ([`limits`]).
//!
//! ```text
//! the game's free field step  ->  IRONPOCK levelCap / badges / settings
//! PocketLink::frame           ->  GameLimits (kept: PocketLink::game_limits)
//! DuoPocket::limits           ->  limits(game, test badges)  ->  duo_pocket::Limits
//! ```

use duo_engine_host::ev_ceiling;
use serde::Serialize;

use crate::pocket_link::mb;

/// The badges a save can hold (the eight Unova badges).
const BADGES_MAX: u8 = 8;
/// What the rules count as "no level cap" (the game's `IronLevelCap()` says 100 then too).
const NO_CAP: u8 = 100;

/// What the game said about its player: the same numbers the battles use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameLimits {
    /// `IronLevelCap()`: 1–100 (100 = none: a Champion beaten, or the setting off).
    pub level_cap: u8,
    /// Badges won, 0–8.
    pub badges: u8,
    /// The new-game setting "level cap off" (it turns the EV ceiling off too: piece 7).
    pub level_cap_off: bool,
}

impl GameLimits {
    /// From the mailbox's three words. `None` while the game hasn't written them (`levelCap` 0,
    /// the module's file image) or when they can't be the game's (a cap past 100, more than 8
    /// badges: memory that isn't a live mailbox's).
    pub fn from_words(level_cap: u32, badges: u32, settings: u32) -> Option<GameLimits> {
        let level_cap = u8::try_from(level_cap).ok().filter(|c| (1..=NO_CAP).contains(c))?;
        let badges = u8::try_from(badges).ok().filter(|&b| b <= BADGES_MAX)?;
        Some(GameLimits { level_cap, badges, level_cap_off: settings & mb::SETTING_NO_LEVEL_CAP != 0 })
    }
}

/// Where the limits the rules use came from (`duo_pocket_info`'s `limits.from`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitsFrom {
    /// The game's mailbox.
    Game,
    /// A test window's badge switch (`duo_pocket_test_badges`), over the game's other numbers.
    Test,
    /// Nothing yet (no game, or it hasn't reached a free field step since the load): not known,
    /// so the island waits ([`duo_pocket::Limits::known`]).
    None,
}

/// The rules' limits and where they came from: [`limits`]' answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerLimits {
    /// What the rules count (`known` false while nothing was said).
    pub rules: duo_pocket::Limits,
    pub from: LimitsFrom,
}

/// The rules' limits from what the game said (`game`) and a test window's badge count
/// (`test_badges`, which replaces only the badges).
///
/// With neither, the limits aren't known (`known` false): the island isn't run and its changes
/// wait (`duo_pocket::Context::ready`) until the game's first free field step after a load says
/// them. The island's clock runs from the app's first frame, on the title screen, so its time
/// away would otherwise be settled with no cap and no badges (review B1). The numbers then are
/// 0 badges and no cap, which is what the page's views (a layout, the info) show meanwhile.
///
/// A test window's switch counts as said (a developer set it), over the game's cap if any.
pub fn limits(game: Option<GameLimits>, test_badges: Option<u8>) -> PlayerLimits {
    let from = match (test_badges, game) {
        (Some(_), _) => LimitsFrom::Test,
        (None, Some(_)) => LimitsFrom::Game,
        (None, None) => LimitsFrom::None,
    };
    let (level_cap, level_cap_off) = game.map_or((NO_CAP, false), |g| (g.level_cap, g.level_cap_off));
    let badges = test_badges.or(game.map(|g| g.badges)).unwrap_or(0);
    let said = ev_ceiling::pocket_limits(level_cap, badges, level_cap_off);
    // Rust note: `Limits { known: .., ..said }` is "said, with `known` replaced": the struct
    // update syntax copies every field not named.
    PlayerLimits { rules: duo_pocket::Limits { known: from != LimitsFrom::None, ..said }, from }
}

/// Known limits before the first badge (no cap, 0 badges), for tests of the rules there. Tests
/// only: the player build has no limits nobody said (review N1).
#[cfg(test)]
pub(crate) fn no_badges() -> duo_pocket::Limits {
    ev_ceiling::pocket_limits(NO_CAP, 0, false)
}

/// `duo_pocket_info`'s `limits`: what the island's rules count now.
#[derive(Debug, Serialize)]
pub struct LimitsInfo {
    pub level_cap: u8,
    pub badges: u8,
    pub ev_ceiling: u16,
    pub from: LimitsFrom,
}

impl LimitsInfo {
    pub fn of(l: PlayerLimits) -> LimitsInfo {
        let r = l.rules;
        LimitsInfo { level_cap: r.level_cap, badges: r.badges, ev_ceiling: r.ev_ceiling, from: l.from }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_written_is_none() {
        assert_eq!(GameLimits::from_words(0, 0, 0), None, "levelCap 0: the file image's");
        assert_eq!(GameLimits::from_words(101, 1, 0), None, "a cap past 100 isn't the game's");
        assert_eq!(GameLimits::from_words(18, 9, 0), None, "nine badges aren't the game's");
        assert_eq!(GameLimits::from_words(0x1_0012, 1, 0), None, "nor a word past a byte");
    }

    #[test]
    fn the_games_numbers() {
        let g = GameLimits::from_words(18, 1, 0).unwrap();
        assert_eq!(g, GameLimits { level_cap: 18, badges: 1, level_cap_off: false });
        let PlayerLimits { rules: l, from } = limits(Some(g), None);
        assert_eq!(from, LimitsFrom::Game);
        assert!(l.known);
        assert_eq!((l.level_cap, l.badges, l.ev_ceiling), (18, 1, 60), "1 badge: the ceiling 60");
    }

    #[test]
    fn the_setting_turns_the_ceiling_off() {
        let g = GameLimits::from_words(100, 2, 0x0002 | 0x8000).unwrap();
        assert!(g.level_cap_off);
        let l = limits(Some(g), None).rules;
        assert_eq!((l.level_cap, l.badges, l.ev_ceiling), (100, 2, 252));
    }

    #[test]
    fn the_test_switch_replaces_only_the_badges() {
        let g = GameLimits::from_words(18, 1, 0).unwrap();
        let PlayerLimits { rules: l, from } = limits(Some(g), Some(4));
        assert_eq!(from, LimitsFrom::Test);
        assert_eq!((l.level_cap, l.badges, l.known), (18, 4, true), "the game's cap, the test's badges");
        let PlayerLimits { rules: l, from } = limits(None, Some(3));
        assert_eq!((from, l.level_cap, l.badges, l.known), (LimitsFrom::Test, 100, 3, true));
    }

    #[test]
    fn nothing_said_is_not_known() {
        let PlayerLimits { rules: l, from } = limits(None, None);
        assert_eq!(from, LimitsFrom::None);
        assert!(!l.known, "nothing said: the island waits");
        assert_eq!(l, duo_pocket::Limits { known: false, ..ev_ceiling::pocket_limits(100, 0, false) });
    }
}
