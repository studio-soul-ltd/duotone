//! The run's effects as the host applies them (docs/DUNGEON_REVAMP.md "Plan" seam 6; the lists
//! and the draw: [`duo_engine::run_effects`]).
//!
//! The emulator hands the host the run that is on ([`RunOn`]: the dungeon and its Rolls, from the
//! game's record 4) before each battle (`Link::set_run` → [`crate::Host::set_run`]). The host then
//!
//! - **decides whether this battle is the run's** ([`RunOn::applies`]): its zone is one of the
//!   dungeon's rooms (the area files that name the dungeon: `"dungeon": "<key>"`), and it isn't a
//!   VS battle (two people: neither is in a run against the other). Wild, trainer, boss and a
//!   battle together alike;
//! - **gives the engine the roll** (`Setup::run_effects`): every effect built by the engine is a
//!   rule of that battle from its start;
//! - **does the host's own effects** (built_by `host` in src/dungeon_effects.json): **Second
//!   Wind** heals each Pokémon still standing after a won battle ([`second_wind`], in the end's HP
//!   writes), **Treasure Sense** makes the dungeon's wild Pokémon drop more ([`loot_boost`], the
//!   battle's loot), **No Medicine** refuses every Bag item but a Poké Ball (Q8: [`refuses_item`]).

use duo_engine::run_effects::Roll;

use crate::EndMon;
use crate::translate::Player;

/// The run that is on, as the emulator hands it to the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOn {
    /// The dungeon's id (src/dungeons.json, record 4's `dungeon`).
    pub dungeon: u16,
    /// What its Rolls put on the run so far, stacked (empty before the first Roll point).
    pub roll: Roll,
    /// The player's own run, not the co-op partner's they are beside without one: the partner's
    /// effects count in their battles too, but their finds are their own (the Bag, not held).
    pub own: bool,
}

impl RunOn {
    /// Is a battle in this zone the run's? (VS battles never are: the caller's.)
    pub fn applies(&self, zone: Option<u16>) -> bool {
        let Some(zone) = zone else { return false };
        crate::dungeons::by_id(self.dungeon).is_some_and(|d| d.rooms.contains(&zone))
    }
}

/// **Second Wind** (B1): after a battle the player won (or a catch: the battle ends well), each of
/// the player's Pokémon still standing heals its share of its maximum HP (the data's `heal`),
/// written with the end's HP. `player` = the translator's view of the same Pokémon (their maximum
/// HP). Returns a line for the log when it healed anyone.
pub fn second_wind(roll: &Roll, won: bool, mons: &mut [EndMon], player: &Player) -> Option<String> {
    let def = roll.get("second_wind").filter(|_| won)?;
    let (num, den) = def.fraction("heal")?;
    let mut healed = 0;
    for m in mons.iter_mut().filter(|m| m.hp > 0) {
        let Some(max) = player.mons.iter().find(|p| p.ident == u32::from(m.id)).map(|p| p.max_hp) else {
            continue;
        };
        let max = u16::try_from(max).unwrap_or(u16::MAX);
        let heal = u16::try_from(u32::from(max) * num / den).unwrap_or(u16::MAX).max(1);
        let hp = m.hp.saturating_add(heal).min(max);
        if hp > m.hp {
            healed += 1;
        }
        m.hp = hp;
    }
    (healed > 0).then(|| format!("run: Second Wind healed {healed} Pokémon"))
}

/// **Treasure Sense** (B6): the dungeon's loot rolls are worth this much more (the data's `loot`,
/// 3/2), or `None` without it.
pub fn loot_boost(roll: &Roll) -> Option<(u32, u32)> {
    roll.get("treasure_sense")?.fraction("loot")
}

/// **No Medicine** (X2, Q8): is this Bag item refused? Every one but a Poké Ball is: the card's
/// "healing or battle items" (Potions, status cures, Revives, X items, Ethers, a Poké Doll).
/// `ball` = battler's `Ball` flag (`Host::bag_item`). (Not by the item's target: a ball's is
/// `Foe`, an X item's `Active`, a Poké Doll's too.)
pub fn refuses_item(roll: &Roll, ball: bool) -> bool {
    roll.has("no_medicine") && !ball
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::translate::Mon;
    use duo_engine::run_effects;

    fn roll(keys: &[&str]) -> Roll {
        let t = run_effects::table();
        Roll { slots: keys.iter().map(|k| t.by_key(k).unwrap().0).collect() }
    }

    fn end_mon(id: u8, hp: u16) -> EndMon {
        EndMon { id, hp, ..Default::default() }
    }

    fn player() -> Player {
        let mon = |ident: u32, max_hp: u32| Mon { ident, max_hp, ..Default::default() };
        Player::new("me", 0, 0, vec![mon(0, 80), mon(1, 100), mon(2, 33)], vec![0], false)
    }

    #[test]
    fn second_wind_heals_an_eighth_after_a_win_only() {
        let mut mons = vec![end_mon(0, 40), end_mon(1, 0), end_mon(2, 30)];
        assert!(second_wind(&roll(&["second_wind"]), false, &mut mons, &player()).is_none());
        assert_eq!(mons[0].hp, 40, "a loss heals nothing");
        assert!(second_wind(&roll(&["keen_eye"]), true, &mut mons, &player()).is_none());
        let note = second_wind(&roll(&["second_wind", "worn_out"]), true, &mut mons, &player());
        assert_eq!(note.as_deref(), Some("run: Second Wind healed 2 Pokémon"));
        // 80 / 8 = 10; a fainted one stays down; 33 / 8 = 4, capped at the maximum
        assert_eq!([mons[0].hp, mons[1].hp, mons[2].hp], [50, 0, 33]);
    }

    #[test]
    fn no_medicine_refuses_everything_but_balls() {
        let r = roll(&["no_medicine"]);
        assert!(refuses_item(&r, false));
        assert!(!refuses_item(&r, true));
        assert!(!refuses_item(&roll(&["rally"]), false));
    }

    #[test]
    fn treasure_sense_and_the_rooms() {
        assert_eq!(loot_boost(&roll(&["treasure_sense"])), Some((3, 2)));
        assert_eq!(loot_boost(&roll(&["rally"])), None);
        // the Rift Grotto (dungeon 2) is zone 221, the woods 220
        let run = RunOn { dungeon: 2, roll: Roll::default(), own: true };
        assert!(run.applies(Some(221)));
        assert!(!run.applies(Some(220)) && !run.applies(None));
        assert!(!RunOn { dungeon: 99, roll: Roll::default(), own: true }.applies(Some(221)));
    }
}
