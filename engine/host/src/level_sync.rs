//! **Level sync** (GLOSSARY.md; docs/PARTY_TIER.md "Built: branch 4"): a Pokémon battling at a
//! level that isn't its own.
//!
//! Two rules use it, both through the relay's `MonsCmd` (relay v4: before command 1, each listed
//! Pokémon's level, maximum HP, HP and five stats on the game's battle **clients** only, what the
//! screens show; the server's copies, which the game writes the party back from, stay real):
//!
//! - [`Rule::Cap`]: in every battle a player fights on the engine but VS (wild, trainer, dungeon,
//!   together), each of the player's own Pokémon above **their own** level cap battles at the cap
//!   (in a battle together each player's cap is their own). Its real level, moves, EXP and stats
//!   stay its own: the battle's EXP all banks (rewards.rs: at the cap battler gets EXP 1 and the
//!   game no EVs), and at the end its HP goes back on its real scale ([`real_hp`]). The battle
//!   screen's HP box shows a "Synced" mark ([`LevelSync::marked`]).
//! - [`Rule::Versus`]: a VS battle at level 50 (Engine 5): every Pokémon on both sides at 50, up
//!   or down. A VS battle ends as "ran" with nothing written back, so no HP goes back; no mark.
//!
//! The numbers are the game's own formula ([`at_level`]; battler's is the same), so the engine's
//! team, the game's HP boxes and its in-battle party screen (relay.cpp's `g_syncedIds` hooks) agree.
//! An HP's **share** is kept both ways, and alive stays alive; the same rule is in the relay
//! (`src/code/include/level_sync.h`, the fallback when a battle ends without the engine's HP)
//! and both run the case file `engine/host/tests/data/level_sync_hp_cases.json`.

use crate::lookup::Lookup;
use crate::translate::Mon;

/// Why a battle's Pokémon are at another level.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Rule {
    /// Above its player's level cap: battles at the cap (the "Synced" mark).
    #[default]
    Cap,
    /// A VS battle at level 50.
    Versus,
}

/// A Pokémon's numbers at a level (what `MonsCmd` writes and the engine's team uses).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AtLevel {
    pub level: u8,
    pub max_hp: u16,
    /// Its HP now, its share of the maximum kept ([`synced_hp`]).
    pub hp: u16,
    /// Attack, Defense, Sp. Atk, Sp. Def, Speed (the BattleMon's order).
    pub stats: [u32; 5],
}

/// One Pokémon of a battle at another level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncedMon {
    /// Its Pokémon ID in the host's game's battle.
    pub ident: u32,
    /// Its client and party place in the host's game (the place as the game built the party,
    /// before any arrange: `MonsCmd` names it so).
    pub client: u8,
    pub place: u8,
    /// Its own level, maximum HP and HP as the battle began.
    pub real_level: u8,
    pub real_max_hp: u16,
    pub real_hp: u16,
    /// What it battles with.
    pub at: AtLevel,
}

/// The battle's Pokémon at another level, decided once at the first wait (before command 1:
/// the screens show them so from the send-out on). Empty = nobody.
#[derive(Debug, Clone, Default)]
pub struct LevelSync {
    pub rule: Rule,
    mons: Vec<SyncedMon>,
    /// The `MonsCmd`s went to the relays (each battle sends them once).
    pub sent: bool,
}

/// A player's level cap as their game says it: the relay's `levelCap` (`IronLevelCap()`; 0 = not
/// known, 100 = none) and the new-game setting "level cap off". The host's own comes in every
/// snapshot; a battle together's guest says its own before the battle, in its coop `engine`
/// message (coop protocol 22; docs/COOP.md "The partner's level cap").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlayerCap {
    pub level_cap: u32,
    pub off: bool,
}

impl PlayerCap {
    /// The game said its cap (an older app or ROM says nothing: 0).
    pub fn known(&self) -> bool {
        self.level_cap != 0
    }
}

/// The level a Pokémon of level `level` battles at under a level cap of `cap` (the relay's
/// `levelCap`: 0 = not known), with the player's "level cap off" setting `cap_off`: `None` =
/// its own (at or below the cap, no cap known, the cap off, or none after the Champion: 100).
pub fn cap_level(level: u8, cap: u32, cap_off: bool) -> Option<u8> {
    let cap = u8::try_from(cap).ok().filter(|&c| c != 0 && c < 100 && !cap_off)?;
    (level > cap).then_some(cap)
}

/// `mon`'s numbers at `level`, by the game's formula; its HP's share kept ([`synced_hp`]).
/// A species the look-up doesn't know keeps its own numbers (and stats 0: nothing to scale by).
pub fn at_level(lookup: &Lookup, mon: &Mon, level: u8) -> AtLevel {
    let Some(data) = lookup.form_of(mon.species, mon.form) else {
        return AtLevel { level: mon.level, max_hp: mon.max_hp as u16, hp: mon.hp as u16, stats: [0; 5] };
    };
    let l = u32::from(level);
    let max = if data.base.hp == 1 {
        1 // Shedinja
    } else {
        (2 * u32::from(data.base.hp) + u32::from(mon.ivs[0]) + u32::from(mon.evs[0]) / 4) * l / 100 + l + 10
    };
    let max = max.min(u32::from(u16::MAX)) as u16;
    let hp =
        synced_hp(mon.hp.min(u32::from(u16::MAX)) as u16, mon.max_hp.min(u32::from(u16::MAX)) as u16, max);
    let stats = Mon { level, ..mon.clone() }.stats_as(&data.base);
    AtLevel { level, max_hp: max, hp, stats }
}

/// An HP on a maximum of `from_max` as the same share of `to_max`: 0 stays 0, anything alive
/// at least 1, rounded up (full stays full), never above `to_max`. A maximum of 0 (not known)
/// counts as 1.
pub fn synced_hp(hp: u16, from_max: u16, to_max: u16) -> u16 {
    if hp == 0 || to_max == 0 {
        return 0;
    }
    let scaled = (u32::from(hp) * u32::from(to_max)).div_ceil(u32::from(from_max.max(1)));
    scaled.clamp(1, u32::from(to_max)) as u16
}

/// A synced Pokémon's HP after the battle on its real scale: `hp` is the engine's (the synced
/// scale). Unchanged = exactly the HP it came with (the share rounds up, so mapping it there
/// and back could heal it by a point); otherwise the same share of its real maximum
/// ([`synced_hp`]: fainted stays fainted, alive stays alive).
pub fn real_hp(hp: u16, m: &SyncedMon) -> u16 {
    if hp == m.at.hp {
        return m.real_hp;
    }
    synced_hp(hp, m.at.max_hp, m.real_max_hp)
}

impl LevelSync {
    /// Nobody synced yet, for `rule`.
    pub fn new(rule: Rule) -> Self {
        LevelSync { rule, mons: Vec::new(), sent: false }
    }

    /// `mon` (ID `mon.ident` on the host's game, `client`'s party place `place`) battles at `level`.
    pub fn add(&mut self, lookup: &Lookup, mon: &Mon, client: u8, place: u8, level: u8) {
        self.mons.retain(|m| m.ident != mon.ident);
        self.mons.push(SyncedMon {
            ident: mon.ident,
            client,
            place,
            real_level: mon.level,
            real_max_hp: mon.max_hp.min(u32::from(u16::MAX)) as u16,
            real_hp: mon.hp.min(u32::from(u16::MAX)) as u16,
            at: at_level(lookup, mon, level),
        });
    }

    pub fn is_empty(&self) -> bool {
        self.mons.is_empty()
    }

    pub fn mons(&self) -> &[SyncedMon] {
        &self.mons
    }

    /// The Pokémon with this ID on the host's game, when it is at another level.
    pub fn get(&self, ident: u32) -> Option<&SyncedMon> {
        self.mons.iter().find(|m| m.ident == ident)
    }

    /// The IDs on the host's game whose HP box shows the "Synced" mark (the cap rule only: VS's
    /// level 50 is the battle's own rule, not a sync).
    pub fn marked(&self) -> Vec<u32> {
        if self.rule != Rule::Cap {
            return Vec::new();
        }
        self.mons.iter().map(|m| m.ident).collect()
    }

    /// The relay's `MonsCmd` data for one game: a count, 3 bytes of padding, then one 20-byte
    /// `MonsEntry` per Pokémon (src/mailboxes/IRONENGN.json: client, place, level, pad, max HP,
    /// HP, five stats as u16). `client_on` gives a host's client number on that game (the guest's
    /// game numbers the clients its own way). `None` = nobody to send.
    pub fn mons_cmd(&self, client_on: impl Fn(u8) -> u8) -> Option<Vec<u8>> {
        if self.mons.is_empty() {
            return None;
        }
        let mut d = vec![self.mons.len() as u8, 0, 0, 0];
        for m in &self.mons {
            let mut e = [0u8; 20];
            e[0] = client_on(m.client);
            e[1] = m.place;
            e[2] = m.at.level;
            e[4..6].copy_from_slice(&m.at.max_hp.to_le_bytes());
            e[6..8].copy_from_slice(&m.at.hp.to_le_bytes());
            for (s, v) in m.at.stats.iter().enumerate() {
                let v = (*v).min(u32::from(u16::MAX)) as u16;
                e[8 + 2 * s..10 + 2 * s].copy_from_slice(&v.to_le_bytes());
            }
            d.extend(e);
        }
        Some(d)
    }

    /// The cap rule: `mon` (read from the game, its own numbers or, after `MonsCmd`, the
    /// synced ones) as the synced battle has it: level, HP and maximum HP at the cap. The VS rule
    /// leaves reads alone (its engine team is changed instead, in host/sync.rs `sync_engine_mon`).
    pub fn apply(&self, mon: &mut Mon) -> Option<AtLevel> {
        if self.rule != Rule::Cap {
            return None;
        }
        let m = self.get(mon.ident)?;
        mon.level = m.at.level;
        mon.hp = u32::from(m.at.hp);
        mon.max_hp = u32::from(m.at.max_hp);
        Some(m.at)
    }
}
