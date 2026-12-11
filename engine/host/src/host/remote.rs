//! **Battles together** and **VS battles** on the host's engine (GLOSSARY.md;
//! docs/BATTLE_ENGINE.md "Engine 5").
//!
//! Both players' games run a battle of their own with the relay attached; only the **Host**'s
//! game has an engine. This file is the host's extra work: besides its own relay's requests it
//! makes every request for the **Guest**'s relay (numbered, sent as [`wire::Body::Request`]s), and
//! it waits for the guest's answers (its choices, its party screen) before going on, so both games
//! show each turn together ("lockstep").
//!
//! ```text
//!                      the engine's log
//!                     /                \
//!   host view: translate (me = client 0)   guest view: translate (the guest = client 0)
//!        host relay ◄─ requests              requests ─► guest relay (over the co-op relay)
//!        host answers ─► one engine choice ◄─ guest answers
//! ```
//!
//! **Together:** battler's Doubles, our side ONE engine player `me` holding both teams (the host's
//! first three, then the guest's first three: battler's Multi gives every player one place, so a
//! lone trainer with two Pokémon out has no Multi shape). The translators see two players on our
//! side, `me` (the host's Pokémon) and `ally` (the guest's), because each log line's references to
//! `…,me` are rewritten by the Pokémon's name first ([`Host::remote_lines`]).
//! **VS:** battler's Doubles with Pick four, `me` = the host, `foe` = the guest (both trainers: no
//! EXP, no Bag); the guest's view flips the sides.
//!
//! Rust note: like pick.rs this is a child module of `host`, so it uses the host's private
//! fields and functions; `impl Host` blocks can be split across files.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use super::{
    ACMD_CHANGE, ACMD_CHOOSE, ACMD_REPLACE, ACMD_SERVER_COMMANDS, ACMD_SETUP, ACTION_SWITCH, ARRANGE_CMD,
    CLIENTS_TWO, END_CAUGHT, END_COPY_CLIENTS, END_MON_EXP, END_MON_FORM, END_MON_HP, END_MON_ITEM,
    END_MON_PP, END_MONEY_DOUBLE, END_REWARDS, EndMon, EndReward, Host, HostData, HostSetup, MONS_CMD,
    MONS_CMD_SINCE, PICK_FOUR, Purpose, RESULT_CAUGHT, RESULT_LOST, RESULT_RAN, RESULT_WON, REWARD_BANK,
    REWARD_EVS, RULE_DOUBLE, Read, Request, SETUP_TRAINER, SETUP_WILD, SWITCH_NOBODY, Seat, Snapshot,
    actions,
};
use crate::rewards::Rewards;
use crate::scq::{self, Command};
use crate::translate::{Caught, Line, Mon, Player, Translator};
use crate::wire::{Body, GuestAnswer, GuestRequest};
use anyhow::{Context, Result, bail};
use duo_engine::Engine;
use duo_engine::party::{MonAfter, PartyMon};

/// What kind of battle the two players fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteKind {
    /// A **Battle together**: side by side against wild Pokémon or one trainer.
    Together,
    /// A **VS battle**: against each other.
    Versus,
}

/// How the host's battle is shared with the guest's game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteSetup {
    pub kind: RemoteKind,
    /// VS: every Pokémon at level 50 (the default), else their own levels.
    pub level50: bool,
}

/// The clients of a battle together on each game: us 0, the foe 1 (two places), our partner 2
/// (an ally trainer whose AI client's choices are ignored: the partner's own game chooses).
pub const CLIENTS_TOGETHER: u32 = 0b111;
/// Each player brings at most this many to a battle together (battler's teams hold six).
pub const TOGETHER_TEAM: usize = 3;
/// A VS battle's level when `level50` is on.
pub const VS_LEVEL: u8 = 50;

/// Whose Pokémon one of `me`'s team is (a battle together).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Owner {
    Host,
    Guest,
}

/// The host's side of a shared battle.
pub(super) struct Remote {
    pub(super) kind: RemoteKind,
    pub(super) level50: bool,
    /// Every request made for the guest's relay (`seq` = index + 1).
    stream: Vec<GuestRequest>,
    /// How many of them were handed out to be sent.
    handed: usize,
    /// Other pieces waiting to be sent (the team preview, who won).
    extra: Vec<Body>,
    /// The guest's answers by request number.
    answers: BTreeMap<u32, GuestAnswer>,
    /// Every request up to this number is answered (or no longer waited for).
    acked: u32,
    /// The guest's connection dropped (it may come back) / it is gone for good.
    away: bool,
    gone: bool,
    /// Our own game left the room: the battle ends as "ran away".
    abandoned: bool,
    /// Together: whose each of `me`'s team slots is, and its number in that player's own team.
    /// The leads come first (slot 0 the host's, 1 the guest's: battler sends out the first two),
    /// then the rest taking turns.
    team: Vec<(Owner, usize)>,
    /// The guest's view of the battle (its client numbers, positions and Pokémon IDs).
    tr: Option<Translator>,
    /// Together: the engine's name of each of `me`'s Pokémon → whose it is.
    owners: HashMap<String, Owner>,
    /// Together: who chose a Bag item this turn, in place order (battler's `useitem` lines don't
    /// say which of `me`'s places used it).
    item_users: VecDeque<Owner>,
    /// Together: who threw the Poké Ball that caught (the catch goes to them).
    thrower: Option<Owner>,
    /// The guest's command 3 / replacement request this turn (`None` = not asked: away).
    choose_seq: Option<u32>,
    replace_seq: Option<u32>,
    /// The guest's chunk with a level-up's move screens.
    learn_seq: Option<u32>,
    /// Requests the host decided without the guest (it was away): sent again only to be skipped.
    decided_without: HashSet<u32>,
    /// The guest's view's lines for the chunk being translated.
    guest_lines: Vec<String>,
    /// The guest's Pokémon as they came in (together; for its end request).
    guest_ours: Vec<PartyMon>,
    /// The guest's own level cap (from its first answer).
    guest_cap: u32,
    /// The guest's own EV ceiling (from its first answer: its badges and its own level cap
    /// setting, ev_ceiling::for_player; an older guest: 252).
    guest_ev_ceiling: u16,
    /// The guest's rewards keyed by the host's IDs (only for the EXP the engine starts with).
    guest_engine_rewards: Option<Rewards>,
    /// The Poké Ball's catch as the guest's view saw it.
    guest_caught: Option<Caught>,
    /// VS: the guest's Pick four.
    guest_picks: Option<Vec<usize>>,
    /// Frames the host waited for the guest's game to play something it needn't answer.
    blocked_frames: u32,
    /// VS level 50: the relay's MonsCmd made (or not possible), and its data for the host's and
    /// the guest's relay until it is sent.
    level50_done: bool,
    level50_mons: Option<(Vec<u8>, Vec<u8>)>,
    /// The engine's winning side once decided (0 = the host's side, 1 = the other, -1 = a tie).
    pub(super) winner: Option<i32>,
    /// The guest's game takes battle panel numbers (coop protocol 16's `engine` `panel`): the
    /// host works them out for the guest's side too and sends them (Engine 7).
    panel_wanted: bool,
    /// The guest's panel Mega buttons as they are now (bit n = its own place n).
    guest_mega_live: u8,
    /// The guest's panel last sent (so each is sent once).
    panel_sent: Option<super::PanelKey>,
    /// The guest's game takes the affix view and the wild rolls (coop protocol 17's `engine`
    /// `affixes`: Engine 9).
    affixes_wanted: bool,
    /// The last `affixes` piece sent (sent again only when it changes, or after a rejoin).
    affixes_sent: Option<String>,
    /// The guest's battle IDs → the host's (to name the guest view's Pokémon).
    host_ident: HashMap<u32, u32>,
}

impl Remote {
    fn new(setup: RemoteSetup) -> Self {
        Remote {
            kind: setup.kind,
            level50: setup.level50 && setup.kind == RemoteKind::Versus,
            stream: Vec::new(),
            handed: 0,
            extra: Vec::new(),
            answers: BTreeMap::new(),
            acked: 0,
            away: false,
            gone: false,
            abandoned: false,
            team: Vec::new(),
            tr: None,
            owners: HashMap::new(),
            item_users: VecDeque::new(),
            thrower: None,
            choose_seq: None,
            replace_seq: None,
            learn_seq: None,
            decided_without: HashSet::new(),
            guest_lines: Vec::new(),
            guest_ours: Vec::new(),
            guest_cap: 0,
            guest_ev_ceiling: duo_pocket::growth::EV_STAT_MAX,
            guest_engine_rewards: None,
            guest_caught: None,
            guest_picks: None,
            blocked_frames: 0,
            level50_done: false,
            level50_mons: None,
            winner: None,
            panel_wanted: false,
            guest_mega_live: 0,
            panel_sent: None,
            affixes_wanted: false,
            affixes_sent: None,
            host_ident: HashMap::new(),
        }
    }

    /// The guest isn't there to answer (away or gone).
    fn absent(&self) -> bool {
        self.away || self.gone
    }

    /// Adds a request for the guest's relay; returns its number.
    fn push(&mut self, request: Request, mons: bool) -> u32 {
        let seq = self.stream.len() as u32 + 1;
        self.stream.push(GuestRequest { seq, request, mons, skip: false });
        seq
    }

    fn answer(&self, seq: Option<u32>) -> Option<&GuestAnswer> {
        seq.and_then(|s| self.answers.get(&s))
    }

    /// One player's team slots in `me`, by their own numbers (`map[local]` = the slot).
    fn slots(&self, owner: Owner) -> Vec<usize> {
        self.team.iter().enumerate().filter(|(_, t)| t.0 == owner).map(|(slot, _)| slot).collect()
    }

    /// The guest's command 1 (its answer carries its Pokémon's IDs and its level cap).
    fn setup_seq(&self) -> Option<u32> {
        self.stream.iter().find(|q| matches!(q.request, Request::Send { cmd: ACMD_SETUP, .. })).map(|q| q.seq)
    }
}

impl<'e> Host<'e> {
    /// A host for a battle shared with the guest's game: a **Battle together** (clients
    /// [`CLIENTS_TOGETHER`], a double: wild or trainer) or a **VS battle** (a trainer double, two
    /// clients). Its requests for the guest's relay come out of [`Host::take_outgoing`]; the
    /// guest's answers go into [`Host::receive`].
    pub fn new_remote(
        engine: &'e Engine,
        data: &'e HostData,
        mut setup: HostSetup,
        remote: RemoteSetup,
    ) -> Result<Self> {
        if setup.rule != RULE_DOUBLE {
            bail!("a shared battle is a double (rule {} isn't)", setup.rule);
        }
        let seat = |ident, client, side, positions, base| Seat { ident, client, side, positions, base };
        let seats = match remote.kind {
            RemoteKind::Together => {
                if setup.battle_type != SETUP_WILD && setup.battle_type != SETUP_TRAINER {
                    bail!("battle type {} isn't a battle together (wild 0, trainer 1)", setup.battle_type);
                }
                if setup.client_mask != CLIENTS_TOGETHER {
                    bail!(
                        "a battle together has clients 0b111 (us, the foe, our partner), not {:#b}",
                        setup.client_mask
                    );
                }
                // our side is ONE engine player: the host's place (position 0) and the guest's
                // (position 2, the partner's client on the host's game)
                vec![seat("me", 0, 0, vec![0, 2], 0), seat("foe", 1, 1, vec![1, 3], 0)]
            }
            RemoteKind::Versus => {
                if setup.battle_type != SETUP_TRAINER || setup.client_mask != CLIENTS_TWO {
                    bail!("a VS battle is a trainer double with two clients");
                }
                setup.pick_four = Some(true);
                setup.foe_trainer = None;
                vec![seat("me", 0, 0, vec![0, 2], 0), seat("foe", 1, 1, vec![1, 3], 0)]
            }
        };
        let mut host = Host::build(engine, data, setup, seats);
        if remote.kind == RemoteKind::Together {
            // the parties are read at the first wait too (round 1): the set-up's come as round 2
            host.setup_round = 2;
            host.mons_round = 2;
        }
        host.remote = Some(Remote::new(remote));
        Ok(host)
    }

    /// A piece from the guest's game (the text of a coop `engine_battle` message).
    pub fn receive(&mut self, text: &str) -> Result<()> {
        let body = Body::from_text(text)?;
        let Some(r) = self.remote.as_mut() else { bail!("not a shared battle") };
        match body {
            Body::Answer(a) => {
                if r.decided_without.contains(&a.seq) {
                    // too late: the host chose for the guest's idle Pokémon meanwhile
                } else {
                    r.answers.insert(a.seq, a);
                }
                while r.answers.contains_key(&(r.acked + 1)) || r.decided_without.contains(&(r.acked + 1)) {
                    r.acked += 1;
                }
            }
            Body::Picks { picks } => r.guest_picks = Some(picks),
            Body::Mega { mask } => r.guest_mega_live = mask, // (its panel is worked out again)
            Body::Resume { next, answered } => {
                // the guest is back: everything from `next` again; what it answered while its
                // connection was down was decided without it
                r.away = false;
                r.gone = false;
                r.acked = r.acked.max(answered);
                for s in r.acked + 1..next {
                    if !r.answers.contains_key(&s) && s < next.saturating_sub(1) {
                        r.decided_without.insert(s);
                    }
                }
                while r.answers.contains_key(&(r.acked + 1)) || r.decided_without.contains(&(r.acked + 1)) {
                    r.acked += 1;
                }
                r.handed = (next.max(1) - 1) as usize;
                r.affixes_sent = None; // (its affix view again too)
                self.log.push(format!("the guest is back: requests from {next} again"));
            }
            other => bail!("a host doesn't take {other:?}"),
        }
        Ok(())
    }

    /// Pieces for the guest's game, oldest first (each handed out once; again after a rejoin).
    pub fn take_outgoing(&mut self) -> Vec<String> {
        let panel = self.guest_panel_piece();
        let affixes = self.guest_affix_piece();
        let Some(r) = self.remote.as_mut() else { return Vec::new() };
        let mut out: Vec<String> = r.extra.drain(..).map(|b| b.to_text()).collect();
        // (before the requests: command 1's send-out messages already name the tiers)
        out.extend(affixes);
        while r.handed < r.stream.len() {
            let mut q = r.stream[r.handed].clone();
            q.skip = r.decided_without.contains(&q.seq);
            out.push(Body::Request(q).to_text());
            r.handed += 1;
        }
        // (after the requests: the guest keeps a panel only for the choice it was asked last)
        out.extend(panel);
        out
    }

    /// The guest's game takes battle panel numbers (its `engine` message said `panel`): from now
    /// on they are worked out for its side at every choice and sent with it (Engine 7).
    pub fn set_guest_panel(&mut self, on: bool) {
        if let Some(r) = self.remote.as_mut() {
            r.panel_wanted = on;
        }
    }

    /// The guest's game takes the affix view and wild rolls (its `engine` message said `affixes`:
    /// coop protocol 17): from now on they are sent to it whenever they change (Engine 9).
    pub fn set_guest_affixes(&mut self, on: bool) {
        if let Some(r) = self.remote.as_mut() {
            r.affixes_wanted = on;
        }
    }

    /// The guest's affix view (its own battle IDs, its own side shown in full, the other side's
    /// affixes once the guest's view saw them revealed) and every wild roll with a PID, as an
    /// `affixes` piece; `None` when not wanted, nothing to say, or the same as last sent.
    fn guest_affix_piece(&mut self) -> Option<String> {
        let r = self.remote.as_ref()?;
        if !r.affixes_wanted || r.absent() {
            return None;
        }
        let view = match &r.tr {
            Some(tr) => {
                self.affix_view_of(tr, |g| r.host_ident.get(&g).and_then(|h| self.affix_who.get(h)).cloned())
            }
            None => Vec::new(), // (before the set-up: the guest's IDs aren't known yet)
        };
        let mut writes: Vec<crate::wire::AffixWrite> = self
            .rolled
            .iter()
            .filter(|(pid, a)| **pid != 0 && !a.is_plain())
            .map(|(&pid, a)| crate::wire::AffixWrite { pid, affixes: a.clone() })
            .collect();
        writes.sort_by_key(|w| w.pid); // (a HashMap's order changes: the same piece must read the same)
        if view.is_empty() && writes.is_empty() {
            return None;
        }
        let text = Body::Affixes { view, writes }.to_text();
        if r.affixes_sent.as_deref() == Some(text.as_str()) {
            return None;
        }
        if text.len() > crate::wire::MAX_BODY {
            self.log.push(format!("the guest's affix view is too big to send ({} bytes)", text.len()));
            return None;
        }
        if let Some(r) = self.remote.as_mut() {
            r.affixes_sent = Some(text.clone());
        }
        Some(text)
    }

    /// What the guest's panel is for now: its own side, its Mega buttons; `None` = no panel
    /// (not wanted, the guest isn't being asked, or it is away).
    pub(super) fn remote_panel_ask(&self) -> Option<crate::panel::PanelAsk> {
        let r = self.remote.as_ref()?;
        if !r.panel_wanted || r.absent() || r.choose_seq.is_none() {
            return None;
        }
        Some(match r.kind {
            // `me` is both teams: the guest's Pokémon is at place 1 (the leads: host's, guest's),
            // which is battle position 0 on the guest's own game
            RemoteKind::Together => crate::panel::PanelAsk {
                me: "me".to_owned(),
                allies: Vec::new(),
                foes: self.seats.iter().filter(|s| s.side == 1).map(|s| s.ident.to_owned()).collect(),
                mega: (r.guest_mega_live & 1) << 1,
                places: 0b10,
                swap_ours: true,
            },
            // the guest is the engine's `foe`: the host's side is the one it can't see into
            RemoteKind::Versus => crate::panel::PanelAsk {
                me: "foe".to_owned(),
                allies: Vec::new(),
                foes: vec!["me".to_owned()],
                mega: r.guest_mega_live,
                places: 0,
                swap_ours: false,
            },
        })
    }

    /// The guest's panel for this choice, once worked out and not sent yet (a `panel` piece).
    fn guest_panel_piece(&mut self) -> Option<String> {
        self.poll_panel(1);
        self.refresh_panel(1);
        let ask = self.remote_panel_ask()?;
        let key: super::PanelKey = (self.changes, ask.mega);
        let (at, json) = self.panels[1].cache.clone()?;
        let r = self.remote.as_mut()?;
        if at != key || r.panel_sent == Some(key) {
            return None;
        }
        r.panel_sent = Some(key);
        let seq = r.choose_seq?;
        let panel: serde_json::Value = serde_json::from_str(&json).ok()?;
        let text = Body::Panel { seq, panel }.to_text();
        if text.len() > crate::wire::MAX_BODY {
            self.log.push(format!("the guest's panel is too big to send ({} bytes)", text.len()));
            return None;
        }
        Some(text)
    }

    /// The guest's connection dropped (`away`: it may come back within 120 s) or came back. While
    /// away the host goes on: the guest's Pokémon idle, its replacements are its first able ones.
    pub fn set_guest_away(&mut self, away: bool) {
        if let Some(r) = self.remote.as_mut() {
            if away && !r.away {
                self.log.push("the guest's connection dropped: its Pokémon idle".to_owned());
            }
            r.away = away;
        }
    }

    /// The guest has gone for good (it left, or didn't come back within 120 s): the battle goes on
    /// to its end with the guest's Pokémon idle.
    pub fn set_guest_gone(&mut self) {
        if let Some(r) = self.remote.as_mut() {
            r.gone = true;
            self.log.push("the guest is gone: its Pokémon idle to the end".to_owned());
        }
    }

    /// Our own game left the room (or lost its connection) in a shared battle: the battle ends as
    /// "ran away" here (the next step is a detach) and on the guest's game.
    pub fn abandon(&mut self) {
        if let Some(r) = self.remote.as_mut() {
            r.abandoned = true;
        }
    }

    /// The engine's winner once decided: `Some(0)` the host's side, `Some(1)` the other, `Some(-1)`
    /// a tie (a VS battle ends as "ran" on both games: the panel shows this).
    pub fn winner(&self) -> Option<i32> {
        self.remote.as_ref().and_then(|r| r.winner)
    }

    /// A shared battle whose guest hasn't caught up yet: it is away, or it hasn't answered every
    /// request before its end (2026-12-02: the host's own connection dropped, its battle went on
    /// to the end without the guest, and the guest's resume came after the host had freed its
    /// engine: the guest waited for ever). The glue keeps a finished host while this is true, so
    /// a late resume still gets everything up to the guest's end.
    pub fn guest_behind(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| {
            // (the guest never answers its end / a detach: everything before it is enough)
            let before_end = r
                .stream
                .iter()
                .take_while(|q| !matches!(q.request, Request::End { .. } | Request::Detach { .. }))
                .count();
            !r.gone && (r.away || (r.acked as usize) < before_end || r.handed < r.stream.len())
        })
    }

    /// A shared battle (together or VS).
    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }

    pub(super) fn versus(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.kind == RemoteKind::Versus)
    }

    pub(super) fn together(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.kind == RemoteKind::Together)
    }

    // --- the step's gate --------------------------------------------------------------------

    /// At a new wait of the host's relay: `Some(request)` to hand out at once (we left: detach),
    /// `Some(None)`… is never returned; `None` = go on as usual. `true` in the second value = wait
    /// (the guest hasn't played everything it was sent).
    pub(super) fn remote_gate(&mut self) -> (Option<Request>, bool) {
        let waiting = self.waiting; // (the last request we handed our own relay)
        let opening = !self.clients_sent(); // (our own command 1 not handed out yet)
        let Some(r) = self.remote.as_mut() else { return (None, false) };
        if r.abandoned {
            return (Some(self.give_up("we left the room: the battle ends as ran away".to_owned())), false);
        }
        // Away before the guest's answer to the set-up arrived (its Pokémon's IDs: the battle can't
        // be built without them): wait for it to come back (its rejoin sends that answer again)
        // rather than give the battle up. Gone for good: the battle ends (remote_players).
        let setup_missing =
            r.setup_seq().is_some_and(|s| r.answer(Some(s)).and_then(|a| a.ids.as_ref()).is_none());
        if r.away && !r.gone && setup_missing {
            r.blocked_frames = 0;
            return (None, true);
        }
        // The opening: until our own command 1 (it ends the white and starts the intro) has gone
        // to our relay, nothing the guest still has to *play* holds ours, so both games load the
        // battle at once. (An away guest and `abandoned` still do: both are handled above.) The
        // guest's answer to its command 1 is waited for at our next wait, after our intro. Card
        // qh15p4et.
        if opening || r.absent() || r.acked as usize >= r.stream.len() {
            r.blocked_frames = 0;
            return (None, false);
        }
        // the oldest request not answered: a player's answer may take as long as it likes; a
        // command the guest's game only plays must come back within the time limit
        let pending = &r.stream[r.acked as usize];
        // the guest's end (or a detach) is never answered: its relay's battle is over. Waiting for
        // it held the host's own end back until the time limit (2 min; seen in game 2026-11-30)
        if matches!(pending.request, Request::End { .. } | Request::Detach { .. }) {
            r.blocked_frames = 0;
            return (None, false);
        }
        // The rule while the guest chooses (its command 3 went out with ours, host.rs `send`):
        // nothing of ours waits except our own choice's answer. So our menu opens now too and
        // both players choose at once; anything else of ours (e.g. leftover command 8 chunks: the
        // two games split them separately) goes out too. Our answer waits for theirs (the
        // engine's choice is both, `remote_turn`): once ours is handed out, `waiting` is Choose
        // and `waits_for_player` holds it. Before 2026-12-06 everything of ours waited here until
        // the guest had chosen (cards 0puck7wn, 4jh754cm). (A replace can be the guest's alone:
        // it waits.)
        let guest_choosing = r.choose_seq == Some(pending.seq);
        if guest_choosing && waiting != Purpose::Choose {
            r.blocked_frames = 0;
            return (None, false);
        }
        let waits_for_player = guest_choosing
            || r.replace_seq == Some(pending.seq)
            || r.learn_seq == Some(pending.seq)
            || pending.seq == 1
            || matches!(pending.request, Request::Send { cmd: ACMD_SETUP, .. })
            // (EXP in it: the guest's level-up screens wait for its player, as the host's do)
            || matches!(&pending.request, Request::Send { cmd: ACMD_SERVER_COMMANDS, data, .. }
                if scq::decode(data).is_ok_and(|c| c.iter().any(|x| x.0 == scq::id::EXPERIENCE)));
        if !waits_for_player && self.setup.timeout_frames != 0 {
            r.blocked_frames += 1;
            if r.blocked_frames > self.setup.timeout_frames {
                self.log.push(format!(
                    "the guest's game never finished request {}: going on without it",
                    pending.seq
                ));
                r.away = true;
                return (None, false);
            }
        }
        (None, true)
    }

    /// A refused / failed battle ends on the guest's game too.
    pub(super) fn remote_detach(&mut self, reason: &str) {
        if let Some(r) = self.remote.as_mut() {
            r.push(Request::Detach { reason: reason.to_owned() }, false);
        }
    }

    // --- requests mirrored for the guest ------------------------------------------------------

    /// The guest's copy of a request the host just made for its own relay (commands 1 and 3; the
    /// others have their own data per game and are made where they are decided).
    pub(super) fn remote_mirror(&mut self, cmd: u32) {
        let Some(r) = self.remote.as_mut() else { return };
        match cmd {
            ACMD_SETUP => {
                // the guest's clients load the battle: answer with every client's Pokémon IDs
                r.push(Request::Send { cmd: ACMD_SETUP, data: Vec::new(), mask: 0 }, true);
            }
            ACMD_CHOOSE => {
                r.guest_mega_live = 0; // (a new choice: its Mega buttons start off)
                r.choose_seq = if r.absent() {
                    None // the guest's Pokémon idle this turn
                } else {
                    // only the guest's own client is asked (its AI clients would only be ignored)
                    Some(r.push(Request::Send { cmd: ACMD_CHOOSE, data: Vec::new(), mask: 1 }, false))
                };
            }
            _ => {}
        }
    }

    /// Server commands for the guest's relay as command 8 chunks (the guest's view).
    fn guest_play(&mut self, commands: &[Command]) -> Result<()> {
        let max = self.data_max;
        let Some(r) = self.remote.as_mut() else { return Ok(()) };
        let mut chunk = Vec::new();
        for cmd in commands {
            let bytes = scq::encode(std::slice::from_ref(cmd))?;
            if !chunk.is_empty() && chunk.len() + bytes.len() > max {
                r.push(
                    Request::Send { cmd: ACMD_SERVER_COMMANDS, data: std::mem::take(&mut chunk), mask: 0 },
                    false,
                );
            }
            chunk.extend(bytes);
        }
        if !chunk.is_empty() {
            r.push(Request::Send { cmd: ACMD_SERVER_COMMANDS, data: chunk, mask: 0 }, false);
        }
        Ok(())
    }

    /// Bag items the guest used come out of the guest's bag (take-item requests for its relay).
    fn guest_take_items(&mut self, items: &[u16]) {
        if !self.take_items {
            return;
        }
        let Some(r) = self.remote.as_mut() else { return };
        for run in items.chunk_by(|a, b| a == b) {
            if run[0] != 0 {
                r.push(Request::TakeItem { item: run[0], count: run.len() as u32 }, false);
            }
        }
    }

    // --- the log as each view's translator knows the players -------------------------------

    /// The engine's lines for the host's translator; the guest's view's are kept for
    /// [`Host::remote_translate_guest`]. Not a shared battle: the lines as they are.
    pub(super) fn remote_lines(&mut self, lines: &[String]) -> Vec<String> {
        let Some(kind) = self.remote.as_ref().map(|r| r.kind) else { return lines.to_vec() };
        match kind {
            RemoteKind::Together => {
                let shared: Vec<String> = lines.iter().map(|l| self.together_line(l)).collect();
                let host = drop_partner_exp(&shared, "ally");
                let guest = drop_partner_exp(&shared, "me");
                if let Some(r) = self.remote.as_mut() {
                    r.guest_lines = guest;
                }
                host
            }
            RemoteKind::Versus => {
                if let Some(r) = self.remote.as_mut() {
                    r.guest_lines = lines.iter().map(|l| flip_sides(l)).collect();
                }
                lines.to_vec()
            }
        }
    }

    /// One line with `me`'s Pokémon named by whose they are: `X,me,2` → `X,ally,2` for the
    /// guest's; `player:me` by the Pokémon the line is about (a Bag item: who chose one).
    fn together_line(&mut self, line: &str) -> String {
        let Some(r) = self.remote.as_mut() else { return line.to_owned() };
        let owner_of = |name: &str| r.owners.get(name).copied().unwrap_or(Owner::Host);
        let ident = |o: Owner| if o == Owner::Host { "me" } else { "ally" };
        let parts: Vec<&str> = line.split('|').collect();
        let title = parts.first().copied().unwrap_or("");
        let mut first_owner = None;
        let mut out: Vec<String> = Vec::with_capacity(parts.len());
        for (i, part) in parts.iter().enumerate() {
            if i == 0 {
                out.push((*part).to_owned());
                continue;
            }
            let Some((key, value)) = part.split_once(':') else {
                out.push((*part).to_owned());
                continue;
            };
            let bits: Vec<&str> = value.split(',').collect();
            let n = bits.len();
            let player_at =
                if n >= 3 && bits[n - 2] == "me" && bits[n - 1].chars().all(|c| c.is_ascii_digit()) {
                    Some(n - 2)
                } else if n >= 2 && bits[n - 1] == "me" {
                    Some(n - 1)
                } else {
                    None
                };
            match player_at {
                Some(at) => {
                    let name = bits[..at].join(",");
                    let o = owner_of(&name);
                    first_owner.get_or_insert(o);
                    let mut new_bits: Vec<String> = bits.iter().map(|b| (*b).to_owned()).collect();
                    new_bits[at] = ident(o).to_owned();
                    out.push(format!("{key}:{}", new_bits.join(",")));
                }
                None => out.push((*part).to_owned()),
            }
        }
        // `player:me`: whose line it is
        let has_player_me = parts.contains(&"player:me");
        if has_player_me {
            let named = parts.iter().find_map(|p| p.strip_prefix("name:"));
            let o = if title == "useitem" {
                r.item_users.pop_front().unwrap_or(Owner::Host)
            } else if let (true, Some(name)) = (
                matches!(
                    title,
                    "switch"
                        | "drag"
                        | "appear"
                        | "replace"
                        | "specieschange"
                        | "formechange"
                        | "detailschange"
                ),
                named,
            ) {
                owner_of(name)
            } else {
                first_owner.unwrap_or(Owner::Host)
            };
            if title == "useitem" {
                r.thrower = Some(o); // a Poké Ball that catches is in this item's lines
            }
            for p in out.iter_mut() {
                if p == "player:me" {
                    *p = format!("player:{}", ident(o));
                }
            }
        }
        out.join("|")
    }

    /// The guest's view of the lines kept by [`Host::remote_lines`]: translated, then played as
    /// command 8 chunks for the guest's relay (and the guest's Bag items taken out of its bag).
    /// `opening`: the battle's start (the send-out is the game's own; SwitchIns registered).
    pub(super) fn remote_translate_guest(&mut self, opening: bool) -> Result<()> {
        let Some(r) = self.remote.as_mut() else { return Ok(()) };
        let lines = std::mem::take(&mut r.guest_lines);
        let Some(tr) = r.tr.as_mut() else { return Ok(()) };
        tr.quiet_switches = opening;
        let out = tr.translate(&lines, true);
        tr.quiet_switches = false;
        let mut commands = Vec::new();
        if opening {
            for p in &tr.players {
                for (&epos, &index) in &p.active {
                    let member = p.order.iter().position(|&m| m == index).unwrap_or(index) as u32;
                    commands.push((scq::id::SET_ILLUSION, vec![p.client]));
                    commands.push((scq::id::SWITCH_IN, vec![p.client, p.place(epos), member, 0]));
                }
            }
        }
        commands.extend(out.commands.iter().cloned());
        if out.caught.is_some() {
            r.guest_caught = out.caught;
        }
        for (line, why) in &out.unmapped {
            self.log.push(format!("  ?? (guest) {line} ({why})"));
        }
        self.guest_take_items(&out.bag_items);
        self.guest_play(&commands)
    }

    // --- the start ----------------------------------------------------------------------------

    /// Together, at the first wait: each player brings their first three (the relay shows only
    /// those, on both games), then command 1.
    pub(super) fn remote_start(&mut self, snap: &Snapshot) -> Result<()> {
        if !self.together() {
            self.send(ACMD_SETUP, Vec::new(), Purpose::Setup);
            return Ok(());
        }
        let counts: Vec<usize> = (0..4).map(|c| snap.mons[c].len()).collect();
        if counts[0] > TOGETHER_TEAM || counts[2] > TOGETHER_TEAM {
            if snap.version < super::ARRANGE_CMD_SINCE {
                bail!(
                    "the relay (version {}) can't show three each: no battle together on the engine",
                    snap.version
                );
            }
            let arrange = |ours: usize, partner: usize| {
                let mut data = vec![0u8; 32];
                for (client, n) in [(0usize, ours), (2usize, partner)] {
                    if n > TOGETHER_TEAM {
                        data[8 * client] = TOGETHER_TEAM as u8;
                        for k in 0..n.min(6) {
                            data[8 * client + 1 + k] = k as u8;
                        }
                    }
                }
                data
            };
            // on the host's game the host is client 0 and the guest 2; on the guest's, the other way
            let host = arrange(counts[0], counts[2]);
            let guest = arrange(counts[2], counts[0]);
            self.outbox
                .push_back((Request::Send { cmd: ARRANGE_CMD, data: host, mask: 0 }, Purpose::Arrange));
            if let Some(r) = self.remote.as_mut() {
                r.push(Request::Send { cmd: ARRANGE_CMD, data: guest, mask: 0 }, false);
            }
            self.log.push(format!(
                "battle together: the first {TOGETHER_TEAM} each ({} and {} in the parties)",
                counts[0], counts[2]
            ));
        }
        self.send(ACMD_SETUP, Vec::new(), Purpose::Setup);
        Ok(())
    }

    /// Together, at the set-up's answers: our side's engine team = the host's Pokémon (client 0)
    /// then the guest's (client 2, its party as the host's game got it), and the foe.
    pub(super) fn remote_parties(&mut self, snap: &Snapshot) -> Result<Vec<Vec<Read>>> {
        let read = |host: &Host, client: usize| -> Result<Vec<Read>> {
            let mons: Vec<Read> = snap.mons[client]
                .iter()
                .map(|m| host.read_mon(m))
                .collect::<Result<_>>()
                .with_context(|| format!("client {client}'s Pokémon"))?;
            if mons.is_empty() {
                bail!("client {client} has no Pokémon in the snapshot");
            }
            Ok(mons)
        };
        let host_part: Vec<Read> = read(self, 0)?.into_iter().take(TOGETHER_TEAM).collect();
        let guest_part: Vec<Read> = read(self, 2)?.into_iter().take(TOGETHER_TEAM).collect();
        let foe = read(self, 1)?;
        let setup = self.remote.as_ref().and_then(|r| r.answer(r.setup_seq()));
        let guest_cap = setup.map_or(0, |a| a.level_cap);
        // the guest's own setting and badges decide its rewards (the host's decide a shared foe)
        let guest_ev_ceiling = setup.map_or(duo_pocket::growth::EV_STAT_MAX, |a| {
            crate::ev_ceiling::for_player(a.level_cap_off, a.badges)
        });
        let guest_rewards = self.rewards_for(&guest_part, guest_cap, guest_ev_ceiling);
        // the engine's team: the two leads first (battler sends out slots 0 and 1), then the rest
        // taking turns
        let mut team = Vec::new();
        let mut ours = Vec::new();
        for k in 0..TOGETHER_TEAM {
            for (owner, part) in [(Owner::Host, &host_part), (Owner::Guest, &guest_part)] {
                if let Some(r) = part.get(k) {
                    team.push((owner, k));
                    ours.push(r.clone());
                }
            }
        }
        if let Some(r) = self.remote.as_mut() {
            r.team = team;
            r.guest_ours = guest_part.iter().map(|g| g.party.clone()).collect();
            r.guest_cap = guest_cap;
            r.guest_ev_ceiling = guest_ev_ceiling;
            r.guest_engine_rewards = Some(guest_rewards);
        }
        Ok(vec![ours, foe])
    }

    /// The host's own Pokémon of our side's team (a battle together: not the guest's).
    pub(super) fn remote_host_reads(&self, ours: &[Read]) -> Vec<Read> {
        match self.remote.as_ref().filter(|r| r.kind == RemoteKind::Together) {
            Some(r) => r.slots(Owner::Host).iter().filter_map(|&s| ours.get(s).cloned()).collect(),
            None => ours.to_vec(),
        }
    }

    /// The EXP a guest's Pokémon starts the engine's battle with (its own level cap and bank).
    pub(super) fn remote_engine_exp(&self, ident: u32) -> Option<u32> {
        let rewards = self.remote.as_ref()?.guest_engine_rewards.as_ref()?;
        rewards.mon(ident).map(|e| rewards.engine_exp(e))
    }

    /// The translators' players. Together: our side's one engine player split into the host's
    /// (`me`, client 0) and the guest's (`ally`, client 2, side position 2). Also builds the guest's
    /// view (its own client numbers and Pokémon IDs, from its answer to command 1).
    pub(super) fn remote_players(
        &mut self,
        players: Vec<Player>,
        team_names: &[Vec<String>],
    ) -> Result<Vec<Player>> {
        let Some(kind) = self.remote.as_ref().map(|r| r.kind) else { return Ok(players) };
        let ids = self.remote.as_ref().and_then(|r| r.answer(r.setup_seq())).and_then(|a| a.ids.clone());
        let ids = match ids {
            Some(ids) => ids,
            None if self.remote.as_ref().is_some_and(Remote::absent) => {
                bail!("the guest left before the battle started")
            }
            None => bail!("the guest's game didn't say its Pokémon's IDs"),
        };
        let id_of = |client: usize, k: usize, fallback: u32| -> u32 {
            ids.get(client).and_then(|c| c.get(k)).map_or(fallback, |&id| u32::from(id))
        };
        let with_ids = |p: &Player, client: usize| -> Vec<Mon> {
            p.mons
                .iter()
                .enumerate()
                .map(|(k, m)| Mon { ident: id_of(client, k, m.ident), ..m.clone() })
                .collect()
        };
        let (host_players, guest_players) = match kind {
            RemoteKind::Together => {
                let r = self.remote.as_ref().context("not shared")?;
                let (host_slots, guest_slots) = (r.slots(Owner::Host), r.slots(Owner::Guest));
                let mut it = players.into_iter();
                let me = it.next().context("no player me")?;
                let foe = it.next().context("no foe")?;
                let pick = |slots: &[usize]| {
                    slots.iter().filter_map(|&s| me.mons.get(s).cloned()).collect::<Vec<_>>()
                };
                let mut host_me = Player::new("me", 0, 0, pick(&host_slots), vec![0], false);
                host_me.base = 0;
                let mut host_ally = Player::new("ally", 2, 0, pick(&guest_slots), vec![2], false);
                host_ally.base = 1;
                // the guest's game: the guest is client 0 (position 0), the host its partner (2)
                let mut g_ally = Player::new("ally", 0, 0, with_ids(&host_ally, 0), vec![0], false);
                g_ally.base = 1;
                let mut g_me = Player::new("me", 2, 0, with_ids(&host_me, 2), vec![2], false);
                g_me.base = 0;
                let g_foe = Player::new("foe", 1, 1, with_ids(&foe, 1), vec![1, 3], foe.wild);
                let names = team_names.first().cloned().unwrap_or_default();
                if let Some(r) = self.remote.as_mut() {
                    let team = r.team.clone();
                    r.owners = names.iter().zip(&team).map(|(n, t)| (n.clone(), t.0)).collect();
                }
                (vec![host_me, foe, host_ally], vec![g_ally, g_foe, g_me])
            }
            RemoteKind::Versus => {
                // the guest's game: the guest (the engine's `foe`) is client 0 on side 0
                let mut guest = Vec::new();
                for p in &players {
                    let (client, side, positions) =
                        if p.ident == "me" { (1, 1, vec![1, 3]) } else { (0, 0, vec![0, 2]) };
                    guest.push(Player::new(
                        &p.ident,
                        client,
                        side,
                        with_ids(p, client as usize),
                        positions,
                        false,
                    ));
                }
                (players, guest)
            }
        };
        // the guest's IDs → the host's, for the guest's affix view's names (every guest player is
        // one of the host's with its IDs changed, Pokémon in the same order)
        let mut host_ident = HashMap::new();
        for g in &guest_players {
            if let Some(h) = host_players.iter().find(|h| h.ident == g.ident && h.mons.len() == g.mons.len())
            {
                host_ident.extend(g.mons.iter().zip(&h.mons).map(|(gm, hm)| (gm.ident, hm.ident)));
            }
        }
        let mut guest_tr = Translator::new(Arc::clone(&self.data.lookup), guest_players);
        if kind == RemoteKind::Together {
            // the guest's EXP: its own level cap, its own EVs (its own EV ceiling) and bank
            let (cap, ceiling) = self
                .remote
                .as_ref()
                .map_or((0, duo_pocket::growth::EV_STAT_MAX), |r| (r.guest_cap, r.guest_ev_ceiling));
            let rewards = self.guest_view_rewards(&guest_tr, cap, ceiling);
            guest_tr.rewards = Some(rewards);
        }
        if let Some(r) = self.remote.as_mut() {
            r.tr = Some(guest_tr);
            r.host_ident = host_ident;
        }
        Ok(host_players)
    }

    /// The guest's rewards keyed by the guest's own Pokémon IDs (its view's translator).
    fn guest_view_rewards(&self, guest_tr: &Translator, cap: u32, ev_ceiling: u16) -> Rewards {
        let cap = u8::try_from(cap).unwrap_or(crate::rewards::NO_CAP);
        let mut rewards = Rewards::new(Arc::clone(&self.data.lookup), cap, ev_ceiling);
        let Some(r) = self.remote.as_ref() else { return rewards };
        if let Some(own) = guest_tr.players.iter().find(|p| p.client == 0) {
            for (m, p) in own.mons.iter().zip(&r.guest_ours) {
                rewards.add(crate::rewards::Earner {
                    ident: m.ident,
                    species: p.species,
                    form: p.form,
                    level: p.level,
                    exp: p.experience,
                    banked: p.banked_exp,
                    evs: crate::host::game_order(&p.evs),
                    item: p.item,
                    pokerus: p.pokerus,
                    appeared: false,
                });
            }
        }
        rewards
    }

    // --- VS: Pick four and level 50 -------------------------------------------------------------

    /// VS at the first wait: level 50 on the engine and on both games' screens (relay v4
    /// `MonsCmd`, before the arrange: places are the parties' order as the games built them).
    pub(super) fn remote_level50(&mut self, snap: &Snapshot) -> Result<()> {
        let Some(r) = self.remote.as_ref() else { return Ok(()) };
        if !r.level50 || r.level50_done {
            return Ok(());
        }
        if snap.version < MONS_CMD_SINCE {
            self.log.push(format!(
                "VS: the relay (version {}) can't show level 50: their own levels",
                snap.version
            ));
            if let Some(r) = self.remote.as_mut() {
                r.level50 = false;
                r.level50_done = true;
            }
            return Ok(());
        }
        let mut entries: Vec<(u8, u8, [u8; 20])> = Vec::new();
        for client in 0..2u8 {
            for (place, m) in snap.mons[client as usize].iter().enumerate() {
                let read = self.read_mon(m)?;
                let (level, max, hp, stats) = self.at_level(&read, VS_LEVEL);
                let mut e = [0u8; 20];
                e[2] = level;
                e[4..6].copy_from_slice(&max.to_le_bytes());
                e[6..8].copy_from_slice(&hp.to_le_bytes());
                for (s, v) in stats.iter().enumerate() {
                    e[8 + 2 * s..10 + 2 * s].copy_from_slice(&(*v as u16).to_le_bytes());
                }
                entries.push((client, place as u8, e));
            }
        }
        // on the guest's game the two parties are the other way round
        let data = |swap: bool| {
            let mut d = vec![entries.len() as u8, 0, 0, 0];
            for (client, place, e) in &entries {
                let mut e = *e;
                e[0] = if swap { 1 - client } else { *client };
                e[1] = *place;
                d.extend(e);
            }
            d
        };
        let (host, guest) = (data(false), data(true));
        if let Some(r) = self.remote.as_mut() {
            r.level50_mons = Some((host, guest));
            r.level50_done = true;
        }
        self.log.push(format!("VS: every Pokémon at level {VS_LEVEL}"));
        Ok(())
    }

    /// VS at level 50: the relay's MonsCmd for both games, once the picks are in (before the
    /// arrange, which comes next).
    pub(super) fn remote_push_level50(&mut self) {
        let Some((host, guest)) = self.remote.as_mut().and_then(|r| r.level50_mons.take()) else { return };
        self.outbox.push_back((Request::Send { cmd: MONS_CMD, data: host, mask: 0 }, Purpose::Arrange));
        if let Some(r) = self.remote.as_mut() {
            r.push(Request::Send { cmd: MONS_CMD, data: guest, mask: 0 }, false);
        }
    }

    /// A Pokémon's level, max HP, HP (its share kept, alive stays alive) and stats (Atk, Def,
    /// SpA, SpD, Spe) at `level`, by the game's formula (battler's is the same).
    pub(super) fn at_level(&self, r: &Read, level: u8) -> (u8, u16, u16, [u32; 5]) {
        let lookup = &self.data.lookup;
        let data = lookup.form_of(r.party.species, r.party.form);
        let Some(data) = data else {
            return (r.mon.level, r.mon.max_hp as u16, r.mon.hp as u16, [0; 5]);
        };
        let l = u32::from(level);
        let max = if data.base.hp == 1 {
            1 // Shedinja
        } else {
            (2 * u32::from(data.base.hp) + u32::from(r.party.ivs.hp) + u32::from(r.party.evs.hp) / 4) * l
                / 100
                + l
                + 10
        };
        let old_max = r.mon.max_hp.max(1);
        let hp = if r.mon.hp == 0 { 0 } else { (r.mon.hp * max).div_ceil(old_max).clamp(1, max) };
        let stats = Mon { level, ..r.mon.clone() }.stats_as(&data.base);
        (level, max as u16, hp as u16, stats)
    }

    /// VS: the level-50 values the engine's team uses (as `at_level`, matching what the relay shows).
    pub(super) fn remote_vs_level(&self, r: &Read, pm: &mut PartyMon) {
        if self.remote.as_ref().is_some_and(|x| x.kind == RemoteKind::Versus && x.level50) {
            let (level, _, hp, _) = self.at_level(r, VS_LEVEL);
            pm.level = level;
            pm.hp = hp;
            pm.experience = 0; // "the level's least" to battler
        }
    }

    /// VS: the guest's team preview screen (its own team as `ours`, the host's as `theirs`).
    pub(super) fn remote_send_preview(&mut self) {
        if !self.versus() {
            return;
        }
        let Some(p) = self.pick.as_ref().filter(|p| p.previewing) else { return };
        let shown = |r: &Read, own: bool| super::PreviewMon {
            species: r.party.species,
            form: r.party.form,
            level: if self.remote.as_ref().is_some_and(|x| x.level50) { VS_LEVEL } else { r.party.level },
            gender: r.party.gender,
            item: if own { r.party.item } else { 0 },
            hp: if own { r.party.hp } else { 0 },
            max_hp: if own { r.mon.max_hp as u16 } else { 0 },
        };
        let preview = super::TeamPreview {
            waiting: true,
            pick: p.parties[1].len().min(PICK_FOUR),
            ours: p.parties[1].iter().map(|r| shown(r, true)).collect(),
            theirs: p.parties[0].iter().map(|r| shown(r, false)).collect(),
            picked: Vec::new(),
        };
        if let Some(r) = self.remote.as_mut() {
            r.extra.push(Body::Preview(preview));
        }
    }

    /// VS: still waiting for the guest's picks.
    pub(super) fn remote_waits_for_picks(&self) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|r| r.kind == RemoteKind::Versus && r.guest_picks.is_none() && !r.absent())
            && self.pick.as_ref().is_some_and(|p| p.previewing)
    }

    /// VS: the guest's picks when they fit (else the first ones), for seat 1.
    pub(super) fn remote_guest_picks(&mut self, count: usize, len: usize) -> Option<Vec<usize>> {
        let r = self.remote.as_ref().filter(|r| r.kind == RemoteKind::Versus)?;
        match r.guest_picks.clone() {
            Some(p) if p.len() == count && p.iter().all(|&k| k < len) => Some(p),
            Some(p) => {
                self.log.push(format!("VS: the guest's picks {p:?} don't fit: the first {count}"));
                Some((0..count).collect())
            }
            None => {
                self.log.push(format!("VS: no picks from the guest: the first {count}"));
                Some((0..count).collect())
            }
        }
    }

    /// VS: the guest's arrange (the same picks, its own client numbers: it is client 0).
    pub(super) fn remote_arrange(&mut self, picks: &[Vec<usize>], sizes: &[usize]) {
        if !self.versus() {
            return;
        }
        let mut data = vec![0u8; 32];
        for (seat, guest_client) in [(0usize, 1usize), (1, 0)] {
            let Some(p) = picks.get(seat) else { continue };
            let all = sizes.get(seat).copied().unwrap_or(0);
            let order: Vec<usize> = p.iter().copied().chain((0..all).filter(|k| !p.contains(k))).collect();
            data[8 * guest_client] = p.len() as u8;
            for (i, &k) in order.iter().take(6).enumerate() {
                data[8 * guest_client + 1 + i] = k as u8;
            }
        }
        if let Some(r) = self.remote.as_mut() {
            r.push(Request::Send { cmd: ARRANGE_CMD, data, mask: 0 }, false);
        }
    }

    // --- turns ------------------------------------------------------------------------------

    /// The answers to command 3 (ours, and the guest's from its game) → the engine's choices.
    pub(super) fn remote_turn(&mut self, snap: &Snapshot) -> Result<()> {
        let waiting = self.battle.as_ref().map_or_default(duo_engine::Battle::waiting_for);
        let foe_ai = if self.together() && waiting.iter().any(|w| w == "foe") {
            self.foe_ai_choice("foe")
        } else {
            None
        };
        let ours = actions(&snap.answers[0].data);
        let r = self.remote.as_ref().context("not shared")?;
        let guest = r.answer(r.choose_seq).cloned();
        let guest_absent = guest.is_none();
        if guest_absent && let Some(seq) = r.choose_seq {
            // (the gate let us through: the guest went away meanwhile)
            self.remote.as_mut().expect("shared").decided_without.insert(seq);
        }
        let guest_acts = guest.as_ref().map_or_default(|a| actions(&a.data));
        let guest_mega: Vec<bool> =
            (0..3).map(|n| guest.as_ref().is_some_and(|a| a.mega & (1 << n) != 0)).collect();
        let host_mega = self.mega.to_vec();
        self.mega = [false; 3];
        let tr = self.tr.as_ref().context("no translator")?;
        let gtr = self.remote.as_ref().and_then(|r| r.tr.as_ref()).context("no guest view")?;
        if self.together() {
            let request = self.request("me");
            let host_active = tr.player("me").map_or(0, |p| p.active.len());
            let mut parts = Vec::new();
            let mut users = VecDeque::new();
            if host_active > 0 {
                let map = self.remote.as_ref().map_or_default(|r| r.slots(Owner::Host));
                parts.push(self.engine_choice_in(tr, "me", &ours, request.as_ref(), &host_mega, 0, &map)?);
                if ours.first().is_some_and(|a| a & 15 == super::ACTION_ITEM) {
                    users.push_back(Owner::Host);
                }
            }
            let guest_active = gtr.player("ally").map_or(0, |p| p.active.len());
            if guest_active > 0 {
                let map = self.remote.as_ref().map_or_default(|r| r.slots(Owner::Guest));
                if guest_absent {
                    parts.push(vec!["pass"; guest_active].join(";"));
                } else {
                    parts.push(self.engine_choice_in(
                        gtr,
                        "ally",
                        &guest_acts,
                        request.as_ref(),
                        &guest_mega,
                        host_active,
                        &map,
                    )?);
                    if guest_acts.first().is_some_and(|a| a & 15 == super::ACTION_ITEM) {
                        users.push_back(Owner::Guest);
                    }
                }
            }
            if let Some(r) = self.remote.as_mut() {
                r.item_users = users;
            }
            let choice = parts.join(";");
            if guest_absent {
                self.log.push("the guest is away: its Pokémon pass".to_owned());
            }
            if waiting.iter().any(|w| w == "me") && !choice.is_empty() {
                self.choose("me", &choice, true)?;
            }
            if waiting.iter().any(|w| w == "foe") {
                self.choose_foe("foe", foe_ai)?;
            }
        } else {
            // VS: each player chooses for their own side
            let request = self.request("me");
            let mine = self.engine_choice_in(tr, "me", &ours, request.as_ref(), &host_mega, 0, &[])?;
            let theirs = if guest_absent {
                let n = gtr.player("foe").map_or(1, |p| p.active.len().max(1));
                vec!["pass"; n].join(";")
            } else {
                let request = self.request("foe");
                self.engine_choice_in(gtr, "foe", &guest_acts, request.as_ref(), &guest_mega, 0, &[])?
            };
            self.choose("me", &mine, true)?;
            if waiting.iter().any(|w| w == "foe") {
                self.choose("foe", &theirs, true)?;
            }
        }
        self.advance()
    }

    /// Command 5 / 6 for the guest's game: the same empty places, at its own battle positions.
    pub(super) fn remote_ask_replacements(&mut self, mid_turn: bool) {
        let versus = self.versus();
        let mut places = Vec::new();
        for (n, seat) in self.seats.iter().enumerate() {
            // the guest's battle positions of each seat's places
            let positions: Vec<u32> = match (versus, seat.ident) {
                (false, "me") => vec![2, 0],
                (true, "me") => vec![1, 3],
                (true, _) => vec![0, 2],
                _ => vec![1, 3],
            };
            places.extend(self.pending[n].iter().map(|&k| positions[k as usize % positions.len()] as u8));
        }
        let guest_pending = if versus { !self.pending[1].is_empty() } else { self.pending[0].contains(&1) };
        let Some(r) = self.remote.as_mut() else { return };
        r.replace_seq = None;
        if r.absent() {
            return; // decided for the guest (its first able one)
        }
        let seq = r.push(
            Request::Send { cmd: if mid_turn { ACMD_CHANGE } else { ACMD_REPLACE }, data: places, mask: 0 },
            false,
        );
        if guest_pending {
            r.replace_seq = Some(seq);
        }
    }

    /// The party screens' answers: ours, the guest's (from its game), the foe's AI.
    pub(super) fn remote_replaced(&mut self, snap: &Snapshot) -> Result<()> {
        let versus = self.versus();
        let foe_ai = if !versus && !self.pending[1].is_empty() { self.foe_ai_choice("foe") } else { None };
        let ours = actions(&snap.answers[0].data);
        let r = self.remote.as_ref().context("not shared")?;
        let guest = r.answer(r.replace_seq).map(|a| actions(&a.data));
        let (host_map, guest_map) = (r.slots(Owner::Host), r.slots(Owner::Guest));
        let tr = self.tr.as_ref().context("no translator")?;
        let gtr = r.tr.as_ref().context("no guest view")?;
        let mut picks: Vec<(&'static str, String)> = Vec::new();
        if versus {
            if !self.pending[0].is_empty() {
                let me = tr.player("me").context("no me")?;
                picks.push(("me", Self::switch_part(me, &ours, self.pending[0].len(), &[])));
            }
            if !self.pending[1].is_empty() {
                let foe = gtr.player("foe").context("no foe view")?;
                let choice = match &guest {
                    Some(acts) => Self::switch_part(foe, acts, self.pending[1].len(), &[]),
                    None => first_able(foe, self.pending[1].len(), &[]),
                };
                picks.push(("foe", choice));
            }
        } else {
            if !self.pending[0].is_empty() {
                let mut parts = Vec::new();
                for &place in &self.pending[0] {
                    if place == 0 {
                        let me = tr.player("me").context("no me")?;
                        parts.push(Self::switch_part(me, &ours, 1, &host_map));
                    } else {
                        let ally = gtr.player("ally").context("no ally view")?;
                        parts.push(match &guest {
                            Some(acts) => Self::switch_part(ally, acts, 1, &guest_map),
                            None => first_able(ally, 1, &guest_map),
                        });
                    }
                }
                picks.push(("me", parts.join(";")));
            }
            if !self.pending[1].is_empty() {
                let foe = tr.player("foe").context("no foe")?;
                let acts = actions(&snap.answers[1].data);
                picks.push(("foe", Self::switch_part(foe, &acts, self.pending[1].len(), &[])));
            }
        }
        for p in &mut self.pending {
            p.clear();
        }
        for (who, choice) in picks {
            if who == "me" || versus {
                self.choose(who, &choice, true)?;
            } else {
                let taken = foe_ai.as_ref().is_some_and(|c| self.choose(who, c, false).is_ok());
                if !taken && self.choose(who, &choice, false).is_err() {
                    self.choose(who, "randomall", false)?;
                }
            }
        }
        self.advance()
    }

    /// A party screen's answer as the engine's switch choice (`map` = the engine's team slot of
    /// each of this player's Pokémon; empty = the same numbers).
    fn switch_part(player: &Player, acts: &[u32], places: usize, map: &[usize]) -> String {
        let mut parts = Vec::new();
        for n in 0..places {
            let act = acts.get(n).copied().unwrap_or(SWITCH_NOBODY | ACTION_SWITCH);
            if act & SWITCH_NOBODY != 0 || act & 15 != ACTION_SWITCH {
                parts.push("pass".to_owned());
            } else {
                let member = ((act >> 7) & 7) as usize;
                parts.push(format!(
                    "switch {}",
                    super::team_slot(map, player.order.get(member).copied().unwrap_or(member))
                ));
            }
        }
        parts.join(";")
    }

    // --- level-up move learning ---------------------------------------------------------------

    /// Together: a level-up's move screens are in the guest's last chunk too: ask for its moves.
    pub(super) fn remote_learn_mark(&mut self) {
        let Some(r) = self.remote.as_mut() else { return };
        if let Some(last) = r.stream.last_mut()
            && matches!(last.request, Request::Send { cmd: ACMD_SERVER_COMMANDS, .. })
        {
            last.mons = true;
            r.learn_seq = Some(last.seq);
        }
    }

    /// Together: the guest's moves (from its answer to the level-up chunk) as the host's view
    /// names its Pokémon, for the engine's `learnmove` answer.
    pub(super) fn remote_learned_view(&mut self) {
        let Some(r) = self.remote.as_ref() else { return };
        let Some(moves) = r.answer(r.learn_seq).and_then(|a| a.moves.clone()) else { return };
        let (Some(tr), Some(gtr)) = (self.tr.as_ref(), r.tr.as_ref()) else { return };
        let (Some(host_ally), Some(guest_own)) = (tr.player("ally"), gtr.player("ally")) else { return };
        for (gm, hm) in guest_own.mons.iter().zip(&host_ally.mons) {
            if let Some((_, list)) = moves.iter().find(|(id, _)| u32::from(*id) == gm.ident) {
                self.learned_view.retain(|(id, _)| *id != hm.ident);
                self.learned_view.push((hm.ident, list.clone()));
            }
        }
    }

    /// Which translator player and Pokémon a `me` team index is (together: the guest's after
    /// its own number).
    pub(super) fn remote_learn_target(&self, index: usize) -> (&'static str, usize) {
        match self.remote.as_ref().filter(|r| r.kind == RemoteKind::Together).and_then(|r| r.team.get(index))
        {
            Some((Owner::Guest, local)) => ("ally", *local),
            Some((Owner::Host, local)) => ("me", *local),
            None => ("me", index),
        }
    }

    /// The guest's view learns the same move in the same slot.
    pub(super) fn remote_learned(&mut self, who: &str, index: usize, slot: usize, mv: u16) {
        let Some(gtr) = self.remote.as_mut().and_then(|r| r.tr.as_mut()) else { return };
        if let Some(mon) = gtr.players.iter_mut().find(|p| p.ident == who).and_then(|p| p.mons.get_mut(index))
        {
            if slot < mon.moves.len() {
                mon.moves[slot] = mv;
            } else {
                mon.moves.push(mv);
            }
        }
    }

    // --- the end ------------------------------------------------------------------------------

    /// Both games' end requests: each its own Pokémon and rewards; the catch to whoever threw.
    /// VS: "ran" on both with nothing written back (nothing used up, no rewards).
    pub(super) fn remote_end(&mut self, result: u32) -> Result<()> {
        let winner = match result {
            RESULT_WON | RESULT_CAUGHT => Some(0),
            RESULT_LOST => Some(1),
            super::RESULT_DRAW => Some(-1),
            _ => None,
        };
        if let Some(r) = self.remote.as_mut() {
            r.winner = winner;
        }
        if self.versus() {
            let won = |side: i32| winner.map(|w| if w < 0 { None } else { Some(w == side) });
            let words = ["the host won", "the guest won", "a draw"];
            self.log.push(format!(
                "VS: {} (both end as ran: nothing written back)",
                winner.map_or("nobody won", |w| words[w.clamp(-1, 1).rem_euclid(3) as usize])
            ));
            let nothing = Request::End {
                result: RESULT_RAN,
                flags: 0,
                caught_pos: 6,
                mons: Vec::new(),
                rewards: Vec::new(),
            };
            if let Some(r) = self.remote.as_mut() {
                if let Some(w) = won(1) {
                    r.extra.push(Body::Result { won: w });
                }
                r.push(nothing.clone(), false);
            }
            self.outbox.push_back((nothing, Purpose::End));
            return Ok(());
        }
        let names = &self.data.names;
        let after: Vec<MonAfter> = self.battle.as_mut().context("no battle")?.party_after("me", names)?;
        let r = self.remote.as_ref().context("not shared")?;
        let (host_map, guest_map, thrower) = (r.slots(Owner::Host), r.slots(Owner::Guest), r.thrower);
        let caught = result == RESULT_CAUGHT;
        let host_caught = caught && thrower != Some(Owner::Guest);
        let guest_caught = caught && thrower == Some(Owner::Guest);
        // the host's end: its own Pokémon
        let tr = self.tr.as_ref().context("no translator")?;
        let host_starts: Vec<PartyMon> = host_map.iter().filter_map(|&s| self.ours.get(s).cloned()).collect();
        let host_mons = end_mons(
            &after,
            &host_map,
            tr.player("me").context("no me")?,
            &host_starts,
            &self.items_used,
            tr.rewards.as_ref(),
            None,
        );
        // the guest's: its Pokémon, named by the guest's own IDs
        let gtr = r.tr.as_ref().context("no guest view")?;
        let host_ally_ids: Vec<u32> =
            tr.player("ally").map_or_default(|p| p.mons.iter().map(|m| m.ident).collect());
        let guest_mons = end_mons(
            &after,
            &guest_map,
            gtr.player("ally").context("no ally view")?,
            &r.guest_ours,
            &self.items_used,
            gtr.rewards.as_ref(),
            Some(&host_ally_ids),
        );
        let (host_flags, host_rewards) = end_rewards(tr.rewards.as_ref());
        let (guest_flags, guest_rewards) = end_rewards(gtr.rewards.as_ref());
        let mut host_end_mons = host_mons;
        let mut host_flags = END_COPY_CLIENTS | host_flags;
        let mut host_pos = 6;
        let mut host_result = if caught && !host_caught { RESULT_WON } else { result };
        if host_caught {
            match self.caught.map(|c| self.caught_mon(c)) {
                Some(Ok(m)) => {
                    host_end_mons.push(m);
                    host_flags |= END_CAUGHT;
                    host_pos = self.caught.map_or(6, |c| c.member);
                }
                _ => host_result = RESULT_WON,
            }
        }
        let r = self.remote.as_ref().context("not shared")?;
        let mut guest_end_mons = guest_mons;
        let mut guest_flags = END_COPY_CLIENTS | guest_flags;
        let mut guest_pos = 6;
        let mut guest_result = if caught && !guest_caught { RESULT_WON } else { result };
        if guest_caught {
            match (r.guest_caught, r.tr.as_ref()) {
                (Some(c), Some(gtr)) => {
                    let hp = self
                        .caught
                        .and_then(|hc| {
                            self.tr
                                .as_ref()
                                .and_then(|t| t.players.get(hc.player))
                                .and_then(|p| p.mons.get(hc.mon))
                        })
                        .map_or(1, |m| m.hp);
                    let ident = gtr
                        .players
                        .get(c.player)
                        .and_then(|p| p.mons.get(c.mon))
                        .map_or(c.ident, |m| m.ident);
                    guest_end_mons.push(EndMon {
                        id: ident as u8,
                        flags: END_MON_HP,
                        hp: hp as u16,
                        ..Default::default()
                    });
                    guest_flags |= END_CAUGHT;
                    guest_pos = c.member;
                }
                _ => guest_result = RESULT_WON,
            }
        }
        let words = ["lost", "won", "a draw", "fled", "the foe fled", "caught"];
        let word = |n: u32| words.get(n as usize).copied().unwrap_or("?");
        self.log.push(format!(
            "the end: host {} (result {host_result}), guest {} (result {guest_result})",
            word(host_result),
            word(guest_result)
        ));
        let guest_end = Request::End {
            result: guest_result,
            flags: guest_flags,
            caught_pos: guest_pos,
            mons: guest_end_mons,
            rewards: guest_rewards,
        };
        let host_end = Request::End {
            result: host_result,
            flags: host_flags,
            caught_pos: host_pos,
            mons: host_end_mons,
            rewards: host_rewards,
        };
        if let Some(r) = self.remote.as_mut() {
            r.extra.push(Body::Result { won: winner.map(|w| w == 0) });
            r.push(guest_end, false);
        }
        self.outbox.push_back((host_end, Purpose::End));
        Ok(())
    }
}

/// One player's end values (as `Host::end`): HP, EXP (the level cap's way), PP, the held item,
/// the form it came with. `slots[local]` = its team slots in the engine's `me`; `player` = its view's
/// translator player (its own IDs); `starts` = its Pokémon as they came in; `used_ids` = the host
/// view's IDs whose items were used up, and `host_ids` how the host's view names this player's
/// Pokémon when that differs (the guest's).
fn end_mons(
    after: &[MonAfter],
    slots: &[usize],
    player: &Player,
    starts: &[PartyMon],
    used_ids: &[u32],
    rewards: Option<&Rewards>,
    host_ids: Option<&[u32]>,
) -> Vec<EndMon> {
    let mut mons = Vec::new();
    for a in after {
        let Some(k) = slots.iter().position(|&s| s == a.slot) else { continue };
        let (Some(mon), Some(start)) = (player.mons.get(k), starts.get(k)) else { continue };
        let pp = a.end_pp(&start.moves);
        let used = host_ids.and_then(|ids| ids.get(k)).copied().unwrap_or(mon.ident);
        let item = match a.item {
            Some(item) => item,
            None if used_ids.contains(&used) => 0,
            None => a.item_at_start.unwrap_or(start.item),
        };
        let exp = rewards.and_then(|r| r.mon(mon.ident)).map_or(a.experience, |e| e.exp);
        mons.push(EndMon {
            id: mon.ident as u8,
            flags: END_MON_HP | END_MON_EXP | END_MON_PP | END_MON_ITEM | END_MON_FORM,
            hp: a.hp,
            exp,
            item,
            pp,
            form: start.form,
        });
    }
    mons
}

/// The end flags and rewards (EVs, bank, the money doubled) from one view's rewards.
fn end_rewards(rewards: Option<&Rewards>) -> (u32, Vec<EndReward>) {
    let Some(r) = rewards else { return (0, Vec::new()) };
    let mut flags = END_REWARDS;
    let list = r
        .mons
        .iter()
        .map(|e| EndReward {
            id: e.ident as u8,
            flags: REWARD_EVS | REWARD_BANK,
            evs: e.evs.map(|v| v.min(255) as u8),
            banked: e.banked,
        })
        .collect();
    if r.money_doubled() {
        flags |= END_MONEY_DOUBLE;
    }
    (flags, list)
}

/// The engine's switch choice for an absent player's empty places: its first able Pokémon on the
/// bench (else `pass`).
fn first_able(player: &Player, places: usize, map: &[usize]) -> String {
    let out: Vec<usize> = player.active.values().copied().collect();
    let mut bench = player
        .order
        .iter()
        .copied()
        .filter(|k| !out.contains(k) && player.mons.get(*k).is_some_and(|m| m.hp > 0));
    (0..places)
        .map(|_| bench.next().map_or("pass".to_owned(), |k| format!("switch {}", super::team_slot(map, k))))
        .collect::<Vec<_>>()
        .join(";")
}

/// Lines without the EXP of the other game's Pokémon (`player` = the translator name of the
/// partner's): the partner's own game shows its level-ups; on ours its client is an ally AI,
/// which the game's own server never gives EXP. The level-ups that follow go too, and a `split`
/// pair (private + public line) goes whole.
fn drop_partner_exp(lines: &[String], player: &str) -> Vec<String> {
    // `Name,player` or `Name,player,2`: the player is the last part, or the one before a number
    let mine = |l: &Line| {
        let bits: Vec<&str> = l.get("mon").split(',').collect();
        let n = bits.len();
        let numbered = n >= 3 && bits[n - 1].chars().all(|c| c.is_ascii_digit());
        n >= 2 && bits[if numbered { n - 2 } else { n - 1 }] == player
    };
    let mut out = Vec::new();
    let mut dropping: Option<String> = None;
    let mut k = 0;
    while k < lines.len() {
        let line = Line::parse(&lines[k]);
        let (whole, probe) = if line.title == "split" && k + 1 < lines.len() {
            (3.min(lines.len() - k), Line::parse(&lines[k + 1]))
        } else {
            (1, line)
        };
        let this_mon = probe.get("mon").to_owned();
        let drop = match probe.title.as_str() {
            "exp" if mine(&probe) => {
                dropping = Some(this_mon.clone());
                true
            }
            "levelup" | "sethp" | "learnedmove" | "didnotlearnmove"
                if dropping.as_deref() == Some(this_mon.as_str()) =>
            {
                true
            }
            _ => {
                dropping = None;
                false
            }
        };
        if !drop {
            out.extend(lines[k..k + whole].iter().cloned());
        }
        k += whole;
    }
    out
}

/// A line with side 0 and 1 the other way round (the guest's view of a VS battle).
fn flip_sides(line: &str) -> String {
    line.split('|')
        .map(|p| match p {
            "side:0" => "side:1".to_owned(),
            "side:1" => "side:0".to_owned(),
            _ => p.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("|")
}
