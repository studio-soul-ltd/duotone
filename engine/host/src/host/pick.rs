//! **Pick four** at **Team preview** (GLOSSARY.md; docs/BATTLE_ENGINE.md "Engine 14: Pick four").
//!
//! Gym Leaders, the Elite Four and the Champion (the Leader entries of `src/vgc/ai_levels.json`)
//! battle this way: both sides bring their whole team, see each other's at the team preview,
//! and pick four to battle with; the first picked lead. With four or fewer you bring them all
//! (and when nobody has more than four there is no preview at all).
//!
//! **Only those that can battle are picked** ([`Read::can_battle`]: not a fainted one, not an
//! Egg), so with fewer than four of them the player picks those. The game and the engine still get
//! four of a bigger party ([`brought`] adds fainted ones, then Eggs): a fainted one that came along
//! can be revived. An Egg is shown as an Egg, without its species ([`PreviewMon::of`]).
//!
//! The game knows nothing of this, so it happens before the game's battle shows anything:
//!
//! ```text
//!  wait 1  ── the parties are read (the glue hands them in at once: round 1), the engine's
//!             battle starts with Team preview, the foe's AI picks its four from what the
//!             preview shows; the player's four come from the team preview screen (the glue
//!             said it has one: `set_preview_wait`) or are the first four
//!          ── request: ARRANGE_CMD (the relay puts both parties in pick order, shows four)
//!  wait 2  ── adapter command 1 (the clients load and send out the first picked)
//!  wait 3  ── (the four are read again: round 2) command 8: the opening … as every battle
//! ```
//!
//! The two that sat out never reach the engine: they get no EXP and nothing of theirs is in the
//! end request, and the relay shows all six again at the end, so the game writes them back to
//! the party unchanged (`relay.cpp` `restoreTeams`).
//!
//! Rust note: this file is a child module of `host` (`mod pick;` in host.rs), so it may use
//! the host's private fields and functions; `impl Host` blocks can be split across files.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use super::{ARRANGE_CMD, ARRANGE_CMD_SINCE, BattleKind, Host, PICK_FOUR, Purpose, Read, Request, Snapshot};

/// The team preview's state, from the battle's first wait until the set-up's answers.
pub(super) struct PickState {
    /// Per seat, every Pokémon as read at the first wait (party order).
    pub(super) parties: Vec<Vec<Read>>,
    /// Per seat, the engine's name of each (party order).
    names: Vec<Vec<String>>,
    /// Per seat, the party places picked, leads first (empty until chosen).
    pub(super) picks: Vec<Vec<usize>>,
    /// The engine's battle runs with Team preview (false: nobody has more than four, or the
    /// relay can't arrange: everyone brings everything, as in any battle).
    pub(super) previewing: bool,
}

impl PickState {
    /// Per seat, the engine's names of the picked ones (pick order = their team order now).
    pub(super) fn picked_names(&self) -> Vec<Vec<String>> {
        self.picks
            .iter()
            .zip(&self.names)
            .map(|(p, names)| p.iter().map(|&k| names[k].clone()).collect())
            .collect()
    }
}

/// One Pokémon on the team preview screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewMon {
    pub species: u16,
    pub form: u8,
    pub level: u8,
    /// 0 male, 1 female, 2 none (the game's numbers).
    pub gender: u8,
    /// The held item: ours only (the foe's isn't shown at a team preview: 0).
    pub item: u16,
    /// HP now / max: ours only (0 / 0 for the foe's).
    pub hp: u16,
    pub max_hp: u16,
    /// An Egg: every other field is 0 (its species is a secret, on both sides). An older host's
    /// message doesn't say.
    #[serde(default)]
    pub egg: bool,
}

impl PreviewMon {
    /// `r` as the preview shows it: `own` = to its own player, else to the other side.
    pub(super) fn of(r: &Read, own: bool) -> Self {
        if r.party.egg {
            return PreviewMon { egg: true, ..Default::default() };
        }
        let shown = PreviewMon {
            species: r.party.species,
            form: r.party.form,
            level: r.party.level,
            gender: r.party.gender,
            ..Default::default()
        };
        if own {
            PreviewMon { item: r.party.item, hp: r.party.hp, max_hp: r.mon.max_hp as u16, ..shown }
        } else {
            shown
        }
    }

    /// Its own player may pick it (the other side's HP isn't known here).
    fn can_battle(&self) -> bool {
        !self.egg && self.hp > 0
    }
}

/// What the team preview screen shows and whether it is waiting for the player.
/// (A VS battle's guest gets its own from the host: wire.rs.)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamPreview {
    /// The host waits for [`Host::set_team_preview`] (the screen is up).
    pub waiting: bool,
    /// How many the player picks (4, or all that can battle when they have fewer).
    pub pick: usize,
    /// Our team, party order.
    pub ours: Vec<PreviewMon>,
    /// The foe's team, party order (species, form, level, gender only).
    pub theirs: Vec<PreviewMon>,
    /// Our picks once made (party places, leads first).
    pub picked: Vec<usize>,
}

impl TeamPreview {
    /// Whether these picks may go: as many as `pick`, each once, each able to battle.
    fn check(&self, picks: &[usize]) -> Result<()> {
        if picks.len() != self.pick {
            bail!("pick {}, got {}", self.pick, picks.len());
        }
        for &k in picks {
            match self.ours.get(k) {
                None => bail!("party place out of range: {picks:?}"),
                Some(m) if m.egg => bail!("an Egg can't battle: {picks:?}"),
                Some(m) if !m.can_battle() => bail!("a fainted Pokémon can't battle: {picks:?}"),
                Some(_) => {}
            }
        }
        check_once(picks)
    }

    /// The guest's preview as its screen shows it: never more to pick than can battle (an older
    /// host counts the fainted ones too).
    pub(crate) fn for_the_guest(mut self) -> Self {
        self.pick = self.pick.min(self.ours.iter().filter(|m| m.can_battle()).count());
        self
    }

    /// The guest's picks for the host, if they may go: as many as the host asked for (`wanted`; an
    /// older one's count is filled up with the others, which can't battle).
    pub(crate) fn guest_picks(&self, picks: &[usize], wanted: usize) -> Result<Vec<usize>> {
        self.check(picks)?;
        let others = (0..self.ours.len()).filter(|k| !picks.contains(k));
        Ok(picks.iter().copied().chain(others).take(wanted).collect())
    }
}

impl Read {
    /// It can be sent out: not fainted, and not an Egg (`read_mon` gives an Egg no HP).
    fn can_battle(&self) -> bool {
        self.party.hp > 0
    }
}

/// How many of `party` its player picks: four, or all that can battle when they are fewer.
pub(super) fn pick_count(party: &[Read]) -> usize {
    party.iter().filter(|r| r.can_battle()).count().min(PICK_FOUR)
}

/// The places `party` brings into the battle: `picks` (those that fit), then as many others as make
/// four: first any that can battle, then fainted ones, Eggs last.
fn brought(picks: &[usize], party: &[Read]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for &k in picks {
        if party.get(k).is_some_and(Read::can_battle) && !out.contains(&k) {
            out.push(k);
        }
    }
    let mut rest: Vec<usize> = (0..party.len()).filter(|k| !out.contains(k)).collect();
    // Rust note: `false` sorts before `true`, and `sort_by_key` keeps equal ones in their order
    rest.sort_by_key(|&k| (!party[k].can_battle(), party[k].party.egg));
    out.extend(rest);
    out.truncate(PICK_FOUR);
    out
}

fn check_once(picks: &[usize]) -> Result<()> {
    let mut seen = picks.to_vec();
    seen.sort_unstable();
    seen.dedup();
    if seen.len() != picks.len() || picks.is_empty() {
        bail!("each Pokémon only once: {picks:?}");
    }
    Ok(())
}

impl Host<'_> {
    /// Pick four for this battle: a trainer battle against one trainer (single or double) whose
    /// table entry is a Leader (Gym Leaders, the Elite Four, the Champion), or forced with
    /// [`Host::set_pick_four`]. The table's level, not Challenge Mode's (a Gym trainer one level
    /// up plays like a Leader but doesn't pick four).
    pub fn pick_four(&self) -> bool {
        let shape = self.kind == BattleKind::Trainer && self.seats.len() == 2 && self.setup.rule <= 1;
        let leader = self
            .table_trainer()
            .is_some_and(|t| crate::ai_levels::for_trainer(t).0 == duo_engine::ai::Level::Leader);
        shape && self.setup.pick_four.unwrap_or(leader)
    }

    /// Forces Pick four on or off (`None` = from the table). Before the battle starts.
    pub fn set_pick_four(&mut self, on: Option<bool>) {
        self.setup.pick_four = on;
    }

    /// The glue shows a team preview screen: the host waits at the first wait until
    /// [`Host::set_team_preview`]. Off (the default), the player brings their first four.
    pub fn set_preview_wait(&mut self, on: bool) {
        self.wait_for_picks = on;
    }

    /// The player's picks: party places, leads first, as many as [`TeamPreview::pick`]. Refused
    /// (and nothing changes) when a place is out of range, picked twice or can't battle, or the count
    /// is wrong.
    pub fn set_team_preview(&mut self, picks: &[usize]) -> Result<()> {
        match self.team_preview() {
            Some(preview) => preview.check(picks)?,
            None => check_once(picks)?, // (before the first wait: `brought` leaves out what doesn't fit)
        }
        self.player_picks = Some(picks.to_vec());
        Ok(())
    }

    /// The team preview screen's contents, while there is a preview (from the first wait until
    /// the set-up's answers); `None` otherwise.
    pub fn team_preview(&self) -> Option<TeamPreview> {
        let p = self.pick.as_ref().filter(|p| p.previewing)?;
        let ours = &p.parties[0];
        Some(TeamPreview {
            waiting: self.wait_for_picks && self.player_picks.is_none(),
            pick: pick_count(ours),
            ours: ours.iter().map(|r| PreviewMon::of(r, true)).collect(),
            theirs: p.parties[1].iter().map(|r| PreviewMon::of(r, false)).collect(),
            picked: p.picks[0].clone(),
        })
    }

    /// At the first wait of a Pick four battle: the team preview. `Ok(true)` = go on (the
    /// requests are in the outbox, or this isn't a Pick four battle), `Ok(false)` = still
    /// waiting for the player's picks.
    pub(super) fn pick_four_start(&mut self, snap: &Snapshot) -> Result<bool> {
        if !self.pick_four() {
            return Ok(true);
        }
        if self.pick.is_none() {
            // the set-up's Pokémon come as round 2 (round 1 was this wait's), so do level-ups'
            self.setup_round = 2;
            self.mons_round = 2;
            self.remote_level50(snap)?; // a VS battle at level 50 (before the arrange)
            self.begin_preview(snap)?;
            self.remote_send_preview(); // a VS battle: the guest's own team preview screen
        }
        let ours_waiting = self.pick.as_ref().is_some_and(|p| p.previewing)
            && self.wait_for_picks
            && self.player_picks.is_none();
        let waiting = ours_waiting || self.remote_waits_for_picks();
        if waiting {
            return Ok(false);
        }
        self.finish_preview()?;
        Ok(true)
    }

    /// Reads both teams and, when someone has more than four, starts the engine's battle with
    /// Team preview and lets the foe's AI pick (before the player's pick exists).
    fn begin_preview(&mut self, snap: &Snapshot) -> Result<()> {
        let everything = |host: &mut Host, why: &str| {
            host.log.push(format!("Pick four: {why}: everyone brings everything"));
            host.pick = Some(PickState {
                parties: Vec::new(),
                names: Vec::new(),
                picks: Vec::new(),
                previewing: false,
            });
            Ok(())
        };
        if snap.version < ARRANGE_CMD_SINCE {
            return everything(
                self,
                &format!("the relay (version {}) can't arrange the parties", snap.version),
            );
        }
        if self.seats.iter().any(|s| snap.mons[s.client as usize].is_empty()) {
            return everything(
                self,
                "no Pokémon at the first wait (a glue that hands them in at the set-up only)",
            );
        }
        let mut parties = self.read_parties(snap)?;
        self.assign_affixes(&mut parties);
        if parties.iter().all(|p| p.len() <= PICK_FOUR) {
            return everything(self, "nobody has more than four");
        }
        if parties.iter().any(|p| pick_count(p) == 0) {
            return everything(self, "a side has nobody that can battle");
        }
        let rewards = self.rewards_for(&parties[0], snap.level_cap, snap.ev_ceiling());
        let (battle, names) = self.start_engine(&parties, &rewards, Some(PICK_FOUR))?;
        self.battle = Some(battle);
        self.make_ai();
        let lines = self.battle_mut()?.new_log();
        self.note_lines(&lines);
        // the foe picks now, from what the preview shows; ours isn't made yet
        let mut picks = vec![Vec::new(); self.seats.len()];
        for (n, seat) in self
            .seats
            .iter()
            .enumerate()
            .filter(|(_, s)| s.side == 1)
            .map(|(n, s)| (n, s.ident))
            .collect::<Vec<_>>()
        {
            let count = parties[n].len().min(PICK_FOUR);
            let ai = self.foe_ai_choice(seat).and_then(|c| parse_team(&c, parties[n].len()));
            picks[n] = match ai {
                Some(p) if p.len() == count => p,
                _ => (0..count).collect(),
            };
        }
        let sizes: Vec<String> = parties.iter().map(|p| p.len().to_string()).collect();
        self.log.push(format!("Pick four: team preview ({} Pokémon a side)", sizes.join(" vs ")));
        self.pick = Some(PickState { parties, names, picks, previewing: true });
        Ok(())
    }

    /// The picks go to the engine (its battle then sends out the leads), and the requests for
    /// the game: the relay's arrange, then command 1.
    fn finish_preview(&mut self) -> Result<()> {
        self.push_level_sync(); // level sync (VS at level 50; ours above the cap): before the arrange
        let Some(p) = self.pick.as_ref() else { bail!("no team preview") };
        if !p.previewing {
            self.send(super::ACMD_SETUP, Vec::new(), Purpose::Setup);
            return Ok(());
        }
        let mut picks = p.picks.clone();
        let mut notes = Vec::new();
        let mut take = |whose: &str, sent: Option<Vec<usize>>, party: &[Read]| {
            let four = brought(sent.as_deref().unwrap_or_default(), party);
            match sent {
                None => notes.push(format!("Pick four: {whose}: the first {}", four.len())),
                Some(sent) if !four.starts_with(&sent) => {
                    notes.push(format!("Pick four: {whose} {sent:?} don't fit: {four:?}"));
                }
                Some(_) => {}
            }
            four
        };
        picks[0] = match self.player_picks.clone() {
            None => take("no team preview screen", None, &p.parties[0]),
            sent => take("the screen's picks", sent, &p.parties[0]),
        };
        // a VS battle: the foe is the guest, who picked on its own screen
        if let Some(sent) = self.remote_guest_picks() {
            let whose = if sent.is_some() { "the guest's picks" } else { "no picks from the guest" };
            picks[1] = take(whose, sent, &p.parties[1]);
        }
        let sizes: Vec<usize> = p.parties.iter().map(Vec::len).collect();
        self.log.extend(notes);
        // the engine: each seat's `team a b c d` (the foe's refused = the first ones)
        for (n, seat) in self.seats.clone().iter().enumerate() {
            let words: Vec<String> = picks[n].iter().map(std::string::ToString::to_string).collect();
            let choice = format!("team {}", words.join(" "));
            if self.choose(seat.ident, &choice, false).is_err() {
                self.choose(seat.ident, "team", false)?;
                picks[n] = (0..self.pick.as_ref().map_or(0, |p| p.parties[n].len().min(PICK_FOUR))).collect();
            }
        }
        // the relay: per client, how many it shows and the order (picked first, then the rest)
        let mut data = vec![0u8; 32];
        for (n, seat) in self.seats.iter().enumerate() {
            let all = self.pick.as_ref().map_or(0, |p| p.parties[n].len());
            let order: Vec<usize> =
                picks[n].iter().copied().chain((0..all).filter(|k| !picks[n].contains(k))).collect();
            let at = 8 * seat.client as usize;
            data[at] = picks[n].len() as u8;
            for (i, &k) in order.iter().take(6).enumerate() {
                data[at + 1 + i] = k as u8;
            }
        }
        let shown: Vec<String> = picks.iter().map(|p| format!("{p:?}")).collect();
        self.log.push(format!("Pick four: picked {}", shown.join(" vs ")));
        if let Some(p) = self.pick.as_mut() {
            p.picks = picks;
        }
        self.outbox.push_back((Request::Send { cmd: ARRANGE_CMD, data, mask: 0 }, Purpose::Arrange));
        if let Some(p) = self.pick.as_ref() {
            let picks = p.picks.clone();
            self.remote_arrange(&picks, &sizes); // the guest's game: the same, its client numbers
        }
        self.send(super::ACMD_SETUP, Vec::new(), Purpose::Setup);
        Ok(())
    }

    /// At the set-up's answers of a Pick four battle: each seat's picked Pokémon, in pick order.
    /// The clients' copies (round 2: the relay shows only those, in that order) when they are
    /// the ones expected, else as read at the preview (and noted).
    pub(super) fn picked_parties(&mut self, p: &PickState, snap: &Snapshot) -> Result<Vec<Vec<Read>>> {
        let mut out = Vec::new();
        for (n, seat) in self.seats.iter().enumerate() {
            let expected: Vec<Read> = p.picks[n].iter().map(|&k| p.parties[n][k].clone()).collect();
            let now: Vec<Read> =
                snap.mons[seat.client as usize].iter().filter_map(|m| self.read_mon(m).ok()).collect();
            let same = now.len() == expected.len()
                && now.iter().zip(&expected).all(|(a, b)| a.mon.ident == b.mon.ident);
            if !same {
                let idents: Vec<u32> = now.iter().map(|r| r.mon.ident).collect();
                self.log.push(format!(
                    "Pick four: client {} shows IDs {idents:?}, not the picked ones: as read at the preview",
                    seat.client
                ));
            }
            out.push(if same { now } else { expected });
        }
        Ok(out)
    }
}

/// battler's `team 3 0 5 1` as party places (`None` = not that shape or out of range).
fn parse_team(choice: &str, len: usize) -> Option<Vec<usize>> {
    let rest = choice.strip_prefix("team")?;
    let picks: Vec<usize> = rest.split_whitespace().map(|w| w.parse().ok()).collect::<Option<_>>()?;
    (picks.iter().all(|&k| k < len)).then_some(picks)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An older host counts the fainted ones too: the guest's screen asks for fewer, and the
    /// message is filled up to the host's count.
    #[test]
    fn an_older_hosts_count_is_filled_up() {
        let mon = |hp| PreviewMon { species: 1, hp, max_hp: 20, ..Default::default() };
        let sent = TeamPreview {
            waiting: true,
            pick: 4,
            ours: vec![mon(0), mon(20), mon(0), mon(20), mon(0)],
            theirs: Vec::new(),
            picked: Vec::new(),
        };
        let wanted = sent.pick;
        let shown = sent.for_the_guest();
        assert_eq!(shown.pick, 2);
        assert_eq!(shown.guest_picks(&[3, 1], wanted).unwrap(), [3, 1, 0, 2]);
        assert!(shown.guest_picks(&[3, 0], wanted).is_err(), "a fainted one");
    }
}
