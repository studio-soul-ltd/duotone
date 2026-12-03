//! # Battles together: on the engine, or not at all (Engine 12)
//!
//! Since Engine 12 (2026-12-01, the user's decision) every player battle runs on the battle
//! engine. A battle together or a VS battle is played on the engine of one of the two games
//! (docs/BATTLE_ENGINE.md "Engine 5"), so **both** games need battles on the engine. When one
//! of them doesn't (an older game, or a developer build with `IRON_ENGINE_BATTLES=0`), the
//! battle is refused and the players are told to update: there is no link battle on the
//! game's own code ("Game rules") any more, except behind a developer switch.
//!
//! [`together_route`] makes that choice from what both games said; the emulator asks it before
//! it lets the game start a battle together (IronCoop.cpp) and before a VS challenge.

use crate::Peer;

/// How a battle together (or a VS battle) with the partner can run now.
///
/// Rust note: `#[repr(i32)]` gives each variant a fixed number, so the C side
/// (`coop_together_route` in `ffi.rs`) can read it as a plain `int`. `as i32` turns a variant
/// into its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum TogetherRoute {
    /// Nobody to battle with (no partner in the room).
    NoPartner = 0,
    /// Both games have the engine: the battle runs on it.
    Engine = 1,
    /// The partner's game hasn't said yet whether it has the engine (it has just joined):
    /// wait, don't start anything yet.
    Waiting = 2,
    /// Our own game has no engine battles: refused ("update your game").
    RefusedOurs = 3,
    /// The partner's game has no engine battles: refused ("they need to update their game").
    RefusedTheirs = 4,
    /// A developer switch allows the old link battle on the game's own code.
    Link = 5,
}

impl TogetherRoute {
    /// True when a battle together may start now (on the engine, or the developer's link).
    pub fn can_battle(self) -> bool {
        matches!(self, TogetherRoute::Engine | TogetherRoute::Link)
    }

    /// What to tell the player when a battle is refused (`None` when it isn't), with
    /// `partner` = the other player's name.
    pub fn message(self, partner: &str) -> Option<String> {
        match self {
            TogetherRoute::RefusedOurs => {
                Some("Battles together need the battle engine: please update your game.".to_owned())
            }
            TogetherRoute::RefusedTheirs => {
                Some(format!("{partner}'s game can't battle together: they need to update their game."))
            }
            _ => None,
        }
    }
}

/// Decides how a battle together with `partner` runs. `ours` = our game has battles on the
/// engine (and the engine is ready); `allow_link` = the developer switch that keeps the old
/// link battle (`IRON_COOP_LINK_BATTLES=1`) when the engine isn't on both games.
///
/// Rust note: `Option<&Peer>` is "maybe a borrowed peer": `None` when nobody is there. A
/// `match` on a tuple looks at several values at once; the first arm that fits wins, and `_`
/// fits anything.
pub fn together_route(ours: bool, partner: Option<&Peer>, allow_link: bool) -> TogetherRoute {
    let Some(p) = partner else { return TogetherRoute::NoPartner };
    match (ours, p.engine_said, p.engine) {
        (true, _, true) => TogetherRoute::Engine,
        _ if allow_link => TogetherRoute::Link,
        (false, _, _) => TogetherRoute::RefusedOurs,
        (true, false, _) => TogetherRoute::Waiting,
        (true, true, false) => TogetherRoute::RefusedTheirs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(said: bool, engine: bool) -> Peer {
        Peer {
            id: 2,
            name: "Rosa".into(),
            state: None,
            party: Vec::new(),
            busy: false,
            engine,
            engine_said: said,
            engine_panel: engine,
            engine_affixes: engine,
        }
    }

    #[test]
    fn both_on_the_engine_battle_on_it() {
        assert_eq!(together_route(true, Some(&peer(true, true)), false), TogetherRoute::Engine);
        // (the developer switch changes nothing then: the engine wins)
        assert_eq!(together_route(true, Some(&peer(true, true)), true), TogetherRoute::Engine);
        assert!(TogetherRoute::Engine.can_battle());
    }

    #[test]
    fn a_partner_without_the_engine_is_refused_with_a_message() {
        let r = together_route(true, Some(&peer(true, false)), false);
        assert_eq!(r, TogetherRoute::RefusedTheirs);
        assert!(!r.can_battle());
        assert_eq!(
            r.message("Rosa").unwrap(),
            "Rosa's game can't battle together: they need to update their game."
        );
    }

    #[test]
    fn our_game_without_the_engine_is_refused_too() {
        for said in [false, true] {
            for theirs in [false, true] {
                let r = together_route(false, Some(&peer(said, theirs)), false);
                assert_eq!(r, TogetherRoute::RefusedOurs);
                assert!(r.message("Rosa").unwrap().contains("update your game"));
            }
        }
    }

    #[test]
    fn a_partner_that_hasnt_said_yet_is_waited_for() {
        let r = together_route(true, Some(&peer(false, false)), false);
        assert_eq!(r, TogetherRoute::Waiting);
        assert!(!r.can_battle());
        assert_eq!(r.message("Rosa"), None, "nothing to tell yet");
    }

    #[test]
    fn the_developer_switch_keeps_the_link_battle() {
        assert_eq!(together_route(false, Some(&peer(true, false)), true), TogetherRoute::Link);
        assert_eq!(together_route(true, Some(&peer(true, false)), true), TogetherRoute::Link);
        assert!(TogetherRoute::Link.can_battle());
    }

    #[test]
    fn nobody_there() {
        assert_eq!(together_route(true, None, false), TogetherRoute::NoPartner);
        assert!(!TogetherRoute::NoPartner.can_battle());
    }

    #[test]
    fn the_numbers_c_reads() {
        let all = [
            (TogetherRoute::NoPartner, 0),
            (TogetherRoute::Engine, 1),
            (TogetherRoute::Waiting, 2),
            (TogetherRoute::RefusedOurs, 3),
            (TogetherRoute::RefusedTheirs, 4),
            (TogetherRoute::Link, 5),
        ];
        for (route, n) in all {
            assert_eq!(route as i32, n);
        }
    }
}
