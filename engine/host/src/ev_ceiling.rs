//! The EV ceiling (Pocket Dimension piece 7, Q24a / Q24c): one badge-paced number that caps
//! every Pokémon's EVs per stat, beside the level cap. It applies to battle EVs
//! (crate::rewards), the island's stat machines (the rules crate takes it in
//! `duo_pocket::Limits`), trainers' teams (each trainer carries EVs up to the ceiling of one
//! badge fewer than the player has when meeting them: src/vgc/ai_levels.json `badges`; 252 with the level
//! cap off), and, through the C API (`duo_ev_ceiling` / `duo_ev_room`), the app's stat training
//! games. The game's own vitamins stop at it too: src/code/field/ev_items.cpp, the same numbers.
//!
//! The rules that apply the number (252 a stat, 510 in all, nothing banked) are
//! `duo_pocket::growth`, shared with the island; the curve itself is `ev_ceiling` in
//! src/level_cap.json (compiled in), which codebuild gives to the game's code as well.

use std::sync::LazyLock;

use duo_engine::party::Stats;
use duo_pocket::growth;
use serde_json::Value;

/// src/level_cap.json: the level cap's file.
const LEVEL_CAP: &str = include_str!("../../../src/level_cap.json");

/// **The curve (open for Playwright):** the ceiling with 0, 1, … 8 badges. Q24a asked for
/// "about 30 at 0 badges up to 252 at 8"; these rise by 28 a badge (the last step 24), all
/// multiples of 4 (the stat formula counts EVs in fours, so a 4 more is never wasted).
///
/// - **0 badges (the MVP, everything before Cheren): 32.** At the levels met there (5–17) 32
///   EVs are +1 to +2 in a stat (EVs / 4 × level / 100): EV training is there and shows on the
///   summary, but can't decide the first Gym. 252 used to give +10 at level 17.
/// - **1 badge: 60** (Roxie's side, cap 18): about +3 in a stat.
/// - From 4 badges (116) two maxed stats and a third start to pass 510 in all; from 7 badges
///   the ceiling is the game's own 252 limit in all but name.
// Rust note: a `LazyLock` runs its closure the first time the value is used and keeps the answer.
static EV_CEILING_BY_BADGES: LazyLock<[u16; 9]> =
    LazyLock::new(|| curve(LEVEL_CAP).expect("src/level_cap.json: \"ev_ceiling\" is 9 numbers"));

/// The nine numbers in the file's text; `None` when they aren't there.
fn curve(text: &str) -> Option<[u16; 9]> {
    let file: Value = serde_json::from_str(text).ok()?;
    let numbers = file["ev_ceiling"].as_array()?.iter();
    let numbers: Vec<u16> = numbers.map(|n| n.as_u64()?.try_into().ok()).collect::<Option<_>>()?;
    numbers.try_into().ok()
}

/// The ceiling with `badges` badges (more than 8 count as 8). `None` = the game didn't say
/// (an older relay or app): no ceiling but the game's limits (252).
pub fn for_badges(badges: Option<u8>) -> u16 {
    match badges {
        Some(b) => EV_CEILING_BY_BADGES[usize::from(b.min(8))],
        None => growth::EV_STAT_MAX,
    }
}

/// **The player's** ceiling: [`for_badges`], except **none (252) when the level cap is off**
/// (Playwright, 2026-12-10: the new-game setting "level cap off" turns the EV ceiling off too,
/// as one switch). `level_cap_off` is that setting itself (the relay's `levelCap` bit 10, the
/// app's IRONSAVE `settings`), never "the cap reads 100", which is also true after the Champion.
pub fn for_player(level_cap_off: bool, badges: Option<u8>) -> u16 {
    if level_cap_off { growth::EV_STAT_MAX } else { for_badges(badges) }
}

/// How many badges behind the player the trainers' EVs are ([`for_trainer`]): Playwright,
/// 2026-12-10, after the balance re-run (32 EVs on Cheren's team cost the first Gym ~12–15
/// points).
pub const TRAINER_BADGES_BEHIND: u8 = 1;

/// **A trainer's** ceiling: **one step behind the player** ([`TRAINER_BADGES_BEHIND`]), the
/// ceiling of one badge fewer than the badges the player has when meeting them
/// (src/vgc/ai_levels.json `badges`): no EVs before the first Gym, 32 before the second, …, 228
/// with 8. Except **252 when the level cap is off** (Playwright, 2026-12-10: with the player's
/// limits lifted, the trainers carry full EVs too). In co-op the host's setting decides a shared
/// foe; each player's own setting decides their rewards.
pub fn for_trainer(badges: u8, level_cap_off: bool) -> u16 {
    if level_cap_off {
        return growth::EV_STAT_MAX;
    }
    // Rust note: `checked_sub` gives `None` instead of wrapping below 0: fewer badges than the
    // lag = no EVs at all.
    badges.checked_sub(TRAINER_BADGES_BEHIND).map_or(0, |b| for_badges(Some(b)))
}

/// The player's limits for the island's rules (`duo_pocket::Limits`): the same level cap and
/// EV ceiling the battles use ([`for_player`]: none with the level cap off). Known: the caller
/// has the player's numbers (engine/capi's `pocket_limits::limits` says when it hasn't).
pub fn pocket_limits(level_cap: u8, badges: u8, level_cap_off: bool) -> duo_pocket::Limits {
    duo_pocket::Limits { level_cap, ev_ceiling: for_player(level_cap_off, Some(badges)), badges, known: true }
}

/// A trainer's Pokémon's EVs at `ceiling` ([`for_trainer`]: one step behind the player).
///
/// Every stat but HP up to the ceiling while the 510 total allows, filled in this order: the
/// species' better attacking stat, Speed, Defense, Sp. Def, the other attacking stat (ties:
/// Attack). **HP gets none:** the game's `BattleMon` keeps the maximum HP it was made with (the
/// trainer data has no EVs), and the engine's must match it (host.rs `read_mon`); giving HP too
/// needs the game's party builder to set them (docs/POCKET_DIMENSION.md "For later").
pub fn trainer_evs(base: &Stats, ceiling: u16) -> Stats {
    let mut out = Stats::default();
    // Rust note: this pattern borrows five of `out`'s fields as separate `&mut u16`s at once
    // (`..` skips `hp`), so the loop below can write each through its own reference.
    let Stats { atk, def, spa, spd, spe, .. } = &mut out;
    let (best, other) = if base.spa > base.atk { (spa, atk) } else { (atk, spa) };
    let mut left = growth::EV_TOTAL_MAX;
    for stat in [best, spe, def, spd, other] {
        *stat = ceiling.min(growth::EV_STAT_MAX).min(left);
        left -= *stat;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_that_is_not_nine_numbers_is_none() {
        assert_eq!(curve(r#"{"ev_ceiling": [32, 60]}"#), None);
        assert_eq!(curve(r#"{"ev_ceiling": [1, 2, 3, 4, 5, 6, 7, 8, -9]}"#), None);
        assert_eq!(curve("{}"), None);
    }

    #[test]
    fn the_curve_rises_from_32_to_252() {
        assert_eq!(for_badges(Some(0)), 32);
        assert_eq!(for_badges(Some(1)), 60);
        assert_eq!(for_badges(Some(8)), 252);
        assert_eq!(for_badges(Some(200)), 252, "more than 8 count as 8");
        assert_eq!(for_badges(None), 252, "not known: the game's limit only");
        assert!(EV_CEILING_BY_BADGES.windows(2).all(|w| w[0] < w[1]));
        assert!(EV_CEILING_BY_BADGES.iter().all(|c| c % 4 == 0 && *c <= growth::EV_STAT_MAX));
    }

    #[test]
    fn the_island_gets_the_same_numbers() {
        let l = pocket_limits(17, 0, false);
        assert_eq!((l.level_cap, l.ev_ceiling, l.badges), (17, 32, 0));
        assert_eq!(pocket_limits(100, 0, true).ev_ceiling, 252, "the level cap off: no EV ceiling");
    }

    #[test]
    fn no_level_cap_no_ev_ceiling() {
        assert_eq!(for_player(false, Some(0)), 32);
        assert_eq!(for_player(false, Some(1)), 60);
        assert_eq!(for_player(true, Some(0)), 252, "the new-game setting turned the cap off");
        assert_eq!(for_player(false, None), 252, "not known: the game's limit only");
    }

    #[test]
    fn trainers_follow_the_same_switch() {
        assert_eq!(for_trainer(0, false), 0, "met at 0 badges (Cheren's side): none");
        assert_eq!(for_trainer(1, false), 32, "one step behind the player's 60");
        assert_eq!(for_trainer(4, false), 116);
        assert_eq!(for_trainer(8, false), 228);
        assert_eq!(for_trainer(0, true), 252, "the level cap off: full EVs for trainers too");
        assert_eq!(for_trainer(8, true), 252);
    }

    #[test]
    fn trainers_get_every_stat_but_hp_while_510_allows() {
        // Herdier (Attack 60, Sp. Atk 35) at 0 badges: 32 in the five
        let herdier = Stats { hp: 65, atk: 60, def: 65, spa: 35, spd: 65, spe: 60 };
        let e = trainer_evs(&herdier, 32);
        assert_eq!((e.hp, e.atk, e.def, e.spa, e.spd, e.spe), (0, 32, 32, 32, 32, 32));
        // at 252 the total runs out after the better attack, Speed and 6 in Defense
        let sylveon = Stats { hp: 95, atk: 65, def: 65, spa: 110, spd: 130, spe: 60 };
        let e = trainer_evs(&sylveon, 252);
        assert_eq!((e.hp, e.spa, e.spe, e.def, e.spd, e.atk), (0, 252, 252, 6, 0, 0));
        // 116 (4 badges): 116 × 4 = 464, then 46 of the fifth
        let e = trainer_evs(&herdier, 116);
        assert_eq!((e.atk, e.spe, e.def, e.spd, e.spa), (116, 116, 116, 116, 46));
    }
}
