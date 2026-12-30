//! **Level sync** in one battle (crate::level_sync has the rule and the numbers; docs/PARTY_TIER.md
//! "Built: branch 4"; GLOSSARY.md "Level sync").
//!
//! ```text
//!   first wait (before command 1)        the battle                      the end
//!   who is above their cap? ─► plan ─► MonsCmd to each game's relay      HP back on the real
//!   (a battle together: the guest's      (the screens: Lv 17, "Synced")  scale (EndMon), EXP
//!    cap from its coop `engine` message)  reads / engine team at the cap  banked (rewards.rs)
//! ```
//!
//! - **When:** every battle on the engine but VS (Q5: VS has its own level-50 rule, decided with
//!   Pick four: `remote_level50`, the same plan with [`Rule::Versus`]). Nothing with the cap off,
//!   none known, or after the Champion (cap 100); nothing from a relay older than
//!   [`LEVEL_SYNC_SINCE`] (its `MonsCmd` meant VS only: its end would copy the synced numbers back).
//! - **A facility** (`BattleKind::Facility`) may put everyone at its own level (the Subway's 50),
//!   which the cap must not undo: its foes' highest level counts as the cap when it is higher.
//! - **Whose:** our own Pokémon (client 0) against our cap; in a battle together also the guest's
//!   (client 2 on the host's game) against **the guest's own** cap. The screens must show the
//!   levels from command 1's send-out, so the guest's cap has to be known before any answer of
//!   its game: its app says it in its coop `engine` message (protocol 22, with the game's own
//!   cap from IRONCOOP v12), which comes with the shared battle ([`RemoteSetup::guest_cap`]).
//!   Not said (an older app or ROM): its Pokémon battle at their own levels, with a note
//!   (docs/PARTY_TIER.md decision 4).
//! - **Where it applies:** every read of a synced Pokémon ([`Host::sync_read`], so the engine's
//!   team, the translator, the team preview and the rewards see the synced numbers whether read
//!   before `MonsCmd` or after); the end's HP ([`Host::sync_end_hp`]); the HP box's mark
//!   ([`Host::level_sync_marked`]).
//!
//! Rust note: like pick.rs and remote.rs this is a child module of `host`, so it may use the
//! host's private fields; it only adds `impl Host` functions.

use super::{Host, LEVEL_SYNC_SINCE, MONS_CMD, Purpose, Read, Request, Snapshot};
use crate::level_sync::{self, LevelSync, PlayerCap, Rule};
use duo_engine::party::PartyMon;

#[cfg(doc)]
use super::RemoteSetup;

impl Host<'_> {
    /// At the first wait, before anything reads the parties for the engine: decides who battles
    /// at another level (once; everything it needs is known by then).
    pub(super) fn decide_level_sync(&mut self, snap: &Snapshot) {
        if self.level_sync.is_some() || self.versus() {
            return; // (VS: decided with Pick four, `remote_level50`)
        }
        let mut plan = LevelSync::new(Rule::Cap);
        if snap.version < LEVEL_SYNC_SINCE {
            self.log.push(format!(
                "level sync: the relay (version {}) can't battle at the cap: everyone at their own level",
                snap.version
            ));
            self.level_sync = Some(plan);
            return;
        }
        let mut ours = PlayerCap { level_cap: snap.level_cap, off: snap.level_cap_off };
        if self.facility() && ours.level_cap != 0 {
            ours.level_cap = ours.level_cap.max(self.top_level(snap, 1));
        }
        self.sync_client(&mut plan, snap, 0, ours, "our");
        match self.remote_guest_cap() {
            None => {} // (not a battle together)
            // No check of the guest's relay version here: a guest that says its cap has a ROM with
            // IRONCOOP v12, and that ROM's relay is version 7 or later (both come in one build), so
            // its synced Pokémon reach a relay that copies the real numbers back (docs/COOP.md
            // "The partner's level cap").
            Some(cap) if cap.known() => self.sync_client(&mut plan, snap, 2, cap, "the partner's"),
            Some(_) => self.log.push(
                "level sync: the partner's game didn't say its level cap (an older app or ROM): its Pokémon at their own levels"
                    .to_owned(),
            ),
        }
        self.level_sync = Some(plan);
    }

    /// The highest level in `client`'s party (0 = none could be read).
    fn top_level(&self, snap: &Snapshot, client: usize) -> u32 {
        let levels = snap.mons[client].iter().filter_map(|b| self.read_mon(b).ok()).filter(|r| !r.party.egg);
        levels.map(|r| u32::from(r.mon.level)).max().unwrap_or(0)
    }

    /// Adds `client`'s Pokémon above `cap` (its player's) to `plan`, each at the cap.
    fn sync_client(
        &mut self,
        plan: &mut LevelSync,
        snap: &Snapshot,
        client: u8,
        cap: PlayerCap,
        whose: &str,
    ) {
        let mut notes = Vec::new();
        for (place, bytes) in snap.mons[usize::from(client)].iter().enumerate() {
            let read = match self.read_mon(bytes) {
                Ok(r) => r,
                Err(e) => {
                    notes.push(format!(
                        "level sync: client {client} place {place} not read ({e:#}): its own level"
                    ));
                    continue;
                }
            };
            if read.party.egg {
                continue;
            }
            let Some(level) = level_sync::cap_level(read.mon.level, cap.level_cap, cap.off) else { continue };
            plan.add(&self.data.lookup, &read.mon, client, place as u8, level);
            if let Some(m) = plan.get(read.mon.ident) {
                notes.push(format!(
                    "level sync: {} (ID {}) Lv {} battles at Lv {} ({whose} level cap): HP {}/{} -> {}/{}",
                    self.species_name(&read),
                    m.ident,
                    m.real_level,
                    m.at.level,
                    m.real_hp,
                    m.real_max_hp,
                    m.at.hp,
                    m.at.max_hp
                ));
            }
        }
        self.log.extend(notes);
    }

    fn species_name(&self, r: &Read) -> String {
        let names = &self.data.names;
        names
            .species(r.party.species, r.party.form)
            .or_else(|| names.species(r.party.species, 0))
            .unwrap_or("?")
            .to_owned()
    }

    /// The `MonsCmd`s for our relay and the guest's (once, before command 1; nothing when nobody
    /// is at another level). Our own goes first in the outbox: before an arrange, whose places it
    /// names as the games built the parties.
    pub(super) fn push_level_sync(&mut self) {
        let guest = self.remote_kind();
        let Some(plan) = self.level_sync.as_mut().filter(|p| !p.sent) else { return };
        plan.sent = true;
        let ours = plan.mons_cmd(|c| c);
        let theirs = guest.and_then(|kind| plan.mons_cmd(|c| kind.client_on_guest(c)));
        if let Some(data) = ours {
            self.outbox.push_back((Request::Send { cmd: MONS_CMD, data, mask: 0 }, Purpose::Arrange));
        }
        if let Some(data) = theirs {
            self.remote_push_mons(data);
        }
    }

    /// A read Pokémon as the battle has it: a synced one's level, HP and maximum HP at the cap
    /// (the same numbers whether the game's copy was read before `MonsCmd` or after).
    pub(super) fn sync_read(&self, r: &mut Read) {
        if let Some(at) = self.level_sync.as_ref().and_then(|p| p.apply(&mut r.mon)) {
            r.party.level = at.level;
            r.party.hp = at.hp;
        }
    }

    /// VS at level 50: the engine's team member at 50 (its reads stay its own: the team preview
    /// shows the real HP). EXP 0 = "the level's least" to battler.
    pub(super) fn sync_engine_mon(&self, r: &Read, pm: &mut PartyMon) {
        let Some(plan) = self.level_sync.as_ref().filter(|p| p.rule == Rule::Versus) else { return };
        if let Some(m) = plan.get(r.mon.ident) {
            pm.level = m.at.level;
            pm.hp = m.at.hp;
            pm.experience = 0;
        }
    }

    /// The HP to write back for our Pokémon `ident` (the host's game's ID) that the engine leaves
    /// at `hp`: a synced one's on its real scale (`level_sync::real_hp`), with a note for the log.
    pub(super) fn sync_end_hp(&self, ident: u32, hp: u16) -> (u16, Option<String>) {
        let Some(m) = self.level_sync.as_ref().filter(|p| p.rule == Rule::Cap).and_then(|p| p.get(ident))
        else {
            return (hp, None);
        };
        let real = level_sync::real_hp(hp, m);
        let note = format!(
            "level sync: ID {ident} ends at HP {hp}/{} -> {real}/{} on its real scale (Lv {})",
            m.at.max_hp, m.real_max_hp, m.real_level
        );
        (real, Some(note))
    }

    /// The Pokémon IDs (this game's) whose HP box shows the "Synced" mark: our own and, in a
    /// battle together, the partner's (VS's level 50 has none).
    pub fn level_sync_marked(&self) -> Vec<u32> {
        self.level_sync.as_ref().map_or_else(Vec::new, LevelSync::marked)
    }
}
