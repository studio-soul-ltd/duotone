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
//! first three, then the guest's first three; docs/BATTLE_ENGINE.md "Engine 5"). The
//! translators see two players on our side, `me` (the host's Pokémon) and `ally` (the guest's), because each log line's references to
//! `…,me` are rewritten by the Pokémon's name first ([`Host::remote_lines`]).
//! **VS:** battler's Doubles with Pick four, `me` = the host, `foe` = the guest (both trainers: no
//! EXP, no Bag); the guest's view flips the sides.
//!
//! Rust note: like pick.rs this is a child module of `host`, so it uses the host's private
//! fields and functions; `impl Host` blocks can be split across files.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use super::pick::pick_count;
use super::stream::{GuestRest, GuestStream};
use super::team_mega::TeamMega;
use super::{
    ACMD_CHANGE, ACMD_CHOOSE, ACMD_REPLACE, ACMD_SERVER_COMMANDS, ACMD_SETUP, ACTION_SWITCH, ARRANGE_CMD,
    BattleKind, CLIENTS_ALLY, CLIENTS_TWO, END_COPY_CLIENTS, END_MON_EXP, END_MON_FORM, END_MON_HP,
    END_MON_ITEM, END_MON_PP, END_MONEY_DOUBLE, END_REWARDS, EndMon, EndReward, Host, HostData, HostSetup,
    MONS_CMD, MONS_CMD_SINCE, Purpose, RESULT_CAUGHT, RESULT_LOST, RESULT_RAN, RESULT_WON, REWARD_BANK,
    REWARD_EVS, RULE_DOUBLE, Read, Request, SWITCH_NOBODY, Snapshot, actions, seats, unknown_picks,
};
use crate::level_sync::{LevelSync, PlayerCap, Rule};
use crate::rewards::Rewards;
use crate::scq::{self, Command};
use crate::translate::{Caught, Line, Mon, Player, Translator};
use crate::wire::{Body, GuestAnswer};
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

impl RemoteKind {
    /// How the guest's game numbers the host's game's client `c`: in a VS battle the two players
    /// swap (0 ↔ 1); in a battle together the host and the partner do (0 ↔ 2), the foe stays 1.
    pub fn client_on_guest(self, c: u8) -> u8 {
        match (self, c) {
            (RemoteKind::Versus, 0) => 1,
            (RemoteKind::Versus, _) => 0,
            (RemoteKind::Together, 0) => 2,
            (RemoteKind::Together, 2) => 0,
            (RemoteKind::Together, c) => c,
        }
    }
}

/// How the host's battle is shared with the guest's game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteSetup {
    pub kind: RemoteKind,
    /// VS: every Pokémon at level 50 (the default), else their own levels.
    pub level50: bool,
    /// A battle together: the guest's level cap as its app said it in its coop `engine` message
    /// (protocol 22), for level sync before command 1; `PlayerCap::default()` = not said (an
    /// older app or ROM: its Pokémon battle at their own levels).
    pub guest_cap: PlayerCap,
}

/// Each player brings at most this many to a battle together (battler's teams hold six).
pub const TOGETHER_TEAM: usize = 3;
/// A VS battle's level when `level50` is on.
pub const VS_LEVEL: u8 = 50;

/// Whose Pokémon one of `me`'s team is (a battle together).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Owner {
    Host,
    Guest,
}

/// The first battle ID of the partner's Pokémon on the guest's own game: the guest's six come before.
const GUEST_PARTNER_ID: u32 = 6;

/// An `affixes` piece as text, and whose numbers were left out of it to keep it within one message
/// (`None`: nobody's). First the partner's go: the guest's own are the ones it looks up. The names
/// and the tiers always stay.
fn affix_text(mut body: Body) -> (String, Option<&'static str>) {
    let mut text = body.to_text();
    let mut left_out = None;
    for (whose, from) in [("the partner's", GUEST_PARTNER_ID), ("anyone's", 0)] {
        if text.len() <= crate::wire::MAX_BODY {
            break;
        }
        // Rust note: only an `Affixes` body has a view; `let … else` leaves with any other kind.
        let Body::Affixes { view, .. } = &mut body else { break };
        view.iter_mut().filter(|mon| mon.id >= from).for_each(|mon| mon.numbers.clear());
        text = body.to_text();
        left_out = Some(whose);
    }
    (text, left_out)
}

/// The host's side of a shared battle.
pub(super) struct Remote {
    pub(super) kind: RemoteKind,
    pub(super) level50: bool,
    /// The requests for the guest's relay, and its answers.
    stream: GuestStream,
    /// Other pieces waiting to be sent (the team preview, who won).
    extra: Vec<Body>,
    /// Who won, as the guest is told before its end.
    result: Option<Body>,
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
    /// Together: who used the Bag item being read (its `useitem` line's owner).
    thrower: Option<Owner>,
    /// Together: who threw the ball of each catch, in the order of the catches (the host's
    /// `caught` and the guest's view's `guest_caught`): each catch goes to whoever threw it.
    catch_owners: Vec<Owner>,
    /// The guest's command 3 / replacement request this turn (`None` = not asked: away).
    choose_seq: Option<u32>,
    replace_seq: Option<u32>,
    /// The guest's chunk with a level-up's move screens.
    learn_seq: Option<u32>,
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
    /// The catches as the guest's view saw them (in order, as `catch_owners`).
    guest_caught: Vec<Caught>,
    /// VS: the guest's Pick four.
    guest_picks: Option<Vec<usize>>,
    /// Frames the host waited for the guest's game to play something it needn't answer.
    blocked_frames: u32,
    /// Level sync in a battle together (host/sync.rs): the guest's level cap as its app said it
    /// before the battle ([`RemoteSetup::guest_cap`]). (The rewards go by `guest_cap`, its relay's
    /// number in the set-up's answer: the same game's, later.)
    guest_cap_said: PlayerCap,
    /// The engine's winning side once decided (0 = the host's side, 1 = the other, -1 = a tie).
    pub(super) winner: Option<i32>,
    /// The guest's game takes battle panel numbers (coop protocol 16's `engine` `panel`): the
    /// host works them out for the guest's side too and sends them (Engine 7).
    panel_wanted: bool,
    /// The guest's panel Mega buttons as they are now (bit n = its own place n).
    guest_mega_live: u8,
    /// Together: whose the battle's one Mega Evolution is (`None` in a VS battle: each side has its own).
    mega: Option<TeamMega>,
    /// The guest's panel last sent, and whether it said our player has the Mega (each is sent once).
    panel_sent: Option<(super::PanelKey, bool)>,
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
            stream: GuestStream::default(),
            extra: Vec::new(),
            result: None,
            away: false,
            gone: false,
            abandoned: false,
            team: Vec::new(),
            tr: None,
            owners: HashMap::new(),
            item_users: VecDeque::new(),
            thrower: None,
            catch_owners: Vec::new(),
            choose_seq: None,
            replace_seq: None,
            learn_seq: None,
            guest_lines: Vec::new(),
            guest_ours: Vec::new(),
            guest_cap: 0,
            guest_ev_ceiling: duo_pocket::growth::EV_STAT_MAX,
            guest_engine_rewards: None,
            guest_caught: Vec::new(),
            guest_picks: None,
            blocked_frames: 0,
            guest_cap_said: setup.guest_cap,
            winner: None,
            panel_wanted: false,
            guest_mega_live: 0,
            mega: (setup.kind == RemoteKind::Together).then_some(TeamMega::Free),
            panel_sent: None,
            affixes_wanted: false,
            affixes_sent: None,
            host_ident: HashMap::new(),
        }
    }

    /// The guest's answer for this turn is in and Mega Evolves.
    fn guest_asks_mega(&self) -> bool {
        self.answer(self.choose_seq).is_some_and(|a| a.mega != 0)
    }

    /// Whether `who`'s Mega button counts: always in a VS battle (each side has its own).
    fn mega_allowed(&self, who: Owner) -> bool {
        self.mega.is_none_or(|mega| mega.is(who))
    }

    /// The battle's one Mega Evolution is this player's: the partner's button is off.
    fn mega_is(&self, who: Owner) -> bool {
        self.mega.is_some_and(|mega| mega.is(who))
    }

    /// The guest isn't there to answer (away or gone).
    fn absent(&self) -> bool {
        self.away || self.gone
    }

    /// The guest's end, with who won before it (`None` = nobody did).
    fn push_end(&mut self, result: Option<Body>, end: Request) {
        self.extra.extend(result.clone());
        self.result = result;
        self.stream.push(end, false);
    }

    fn answer(&self, seq: Option<u32>) -> Option<&GuestAnswer> {
        seq.and_then(|s| self.stream.answer(s))
    }

    /// One player's team slots in `me`, by their own numbers (`map[local]` = the slot).
    fn slots(&self, owner: Owner) -> Vec<usize> {
        self.team.iter().enumerate().filter(|(_, t)| t.0 == owner).map(|(slot, _)| slot).collect()
    }

    /// The guest's command 1 (its answer carries its Pokémon's IDs and its level cap).
    fn setup_seq(&self) -> Option<u32> {
        let requests = self.stream.requests();
        requests.iter().find(|q| matches!(q.request, Request::Send { cmd: ACMD_SETUP, .. })).map(|q| q.seq)
    }
}

impl<'e> Host<'e> {
    /// A host for a battle shared with the guest's game: a **Battle together** (clients
    /// [`CLIENTS_ALLY`], a double, wild or trainer; the ally's AI client's choices are ignored: the
    /// partner's own game chooses) or a **VS battle** (a trainer double, two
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
        let Some(kind) = BattleKind::from_setup(setup.battle_type) else {
            bail!("battle type {} isn't hosted", setup.battle_type);
        };
        match remote.kind {
            RemoteKind::Together => {
                if kind == BattleKind::Facility {
                    bail!("battle type {} isn't a battle together (wild 0, trainer 1)", setup.battle_type);
                }
                if setup.client_mask != CLIENTS_ALLY {
                    bail!(
                        "a battle together has clients 0b111 (us, the foe, our partner), not {:#b}",
                        setup.client_mask
                    );
                }
            }
            RemoteKind::Versus => {
                if kind != BattleKind::Trainer || setup.client_mask != CLIENTS_TWO {
                    bail!("a VS battle is a trainer double with two clients");
                }
                setup.pick_four = Some(true);
                setup.foe_trainer = None;
            }
        }
        // two engine players with a double's two places each. (Together, ours is the host's
        // place, position 0, and the guest's, position 2: the partner's client on the host's game)
        let places = seats(CLIENTS_TWO, RULE_DOUBLE).context("a double has places for two")?;
        let mut host = Host::build(engine, data, setup, kind, places);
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
                let this_turn = Some(a.seq) == r.choose_seq;
                r.stream.receive_answer(a);
                if this_turn
                    && r.guest_asks_mega()
                    && let Some(mega) = r.mega.as_mut()
                {
                    mega.pick(Owner::Guest);
                }
            }
            Body::Picks { picks } => r.guest_picks = Some(picks),
            Body::Mega { mask } => r.guest_mega_live = mask, // (its panel is worked out again)
            Body::Resume { next, answered } => {
                r.away = false;
                r.gone = false;
                r.stream.resume(next, answered);
                r.affixes_sent = None; // (its affix view again too, and its panel)
                r.panel_sent = None;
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
        out.extend(r.stream.take_unsent());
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
        if self.remote.as_ref()?.absent() {
            return None;
        }
        let (text, left_out) = self.guest_affix_text()?;
        let r = self.remote.as_mut()?;
        if r.affixes_sent.as_deref() == Some(text.as_str()) {
            return None;
        }
        r.affixes_sent = Some(text.clone());
        if let Some(whose) = left_out {
            self.log.push(format!("the guest's affix view is too big: sent without {whose} numbers"));
        }
        Some(text)
    }

    /// That piece as it is now, sent before or not (also for a guest that is away), and whose
    /// numbers were left out of it so that it fits in one message (`None`: nobody's). The names and
    /// the tiers always go: without its numbers an affix shows as it does to a game without them.
    fn guest_affix_text(&mut self) -> Option<(String, Option<&'static str>)> {
        let r = self.remote.as_ref()?;
        if !r.affixes_wanted {
            return None;
        }
        let view = match &r.tr {
            Some(tr) => {
                self.affix_view_of(tr, |g| r.host_ident.get(&g).and_then(|h| self.affix_who.get(h)).cloned())
            }
            None => Vec::new(), // (before the set-up: the guest's IDs aren't known yet)
        };
        let synced = self.guest_synced_marks();
        let mut writes: Vec<crate::wire::AffixWrite> = self
            .rolled
            .iter()
            .filter(|(pid, a)| **pid != 0 && !a.is_plain())
            .map(|(&pid, a)| {
                let taught = self.wild_sets.taught(pid);
                crate::wire::AffixWrite {
                    pid,
                    affixes: a.clone(),
                    moves: taught.moves,
                    made_room: taught.made_room,
                }
            })
            .collect();
        writes.sort_by_key(|w| w.pid); // (a HashMap's order changes: the same piece must read the same)
        if view.is_empty() && writes.is_empty() && synced.is_empty() {
            return None;
        }
        let (text, left_out) = affix_text(Body::Affixes { view, writes, synced });
        if text.len() > crate::wire::MAX_BODY {
            self.log.push(format!("the guest's affix view is too big to send ({} bytes)", text.len()));
            return None;
        }
        Some((text, left_out))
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
        let mega_taken = r.mega_is(Owner::Host);
        if at != key || r.panel_sent == Some((key, mega_taken)) {
            return None;
        }
        r.panel_sent = Some((key, mega_taken));
        let seq = r.choose_seq?;
        let mut panel: serde_json::Value = serde_json::from_str(&json).ok()?;
        if mega_taken {
            panel[crate::wire::MEGA_TAKEN] = true.into(); // (an older game doesn't read it)
        }
        let text = Body::Panel { seq, panel }.to_text();
        if text.len() > crate::wire::MAX_BODY {
            self.log.push(format!("the guest's panel is too big to send ({} bytes)", text.len()));
            return None;
        }
        Some(text)
    }

    /// Our player's Mega button at any place went out with a move (`on`) or was taken back.
    pub(super) fn remote_set_mega(&mut self, on: bool) {
        let Some(r) = self.remote.as_mut() else { return };
        let guest_asks = r.guest_asks_mega();
        let Some(mega) = r.mega.as_mut() else { return };
        if on {
            mega.pick(Owner::Host);
        } else {
            mega.unpick(Owner::Host);
            if guest_asks {
                mega.pick(Owner::Guest); // (its pick had come second)
            }
        }
    }

    /// The battle's one Mega Evolution is the partner's (a battle together): our button is off.
    pub fn mega_taken(&self) -> bool {
        self.remote.as_ref().is_some_and(|r| r.mega_is(Owner::Guest))
    }

    /// The guest's connection dropped (`away`: it may come back, and then asks to resume). While
    /// away the host goes on: the guest's Pokémon idle, its replacements are its first able ones.
    pub fn set_guest_away(&mut self, away: bool) {
        if let Some(r) = self.remote.as_mut() {
            if away && !r.away {
                self.log.push("the guest's connection dropped: its Pokémon idle".to_owned());
            }
            r.away = away;
        }
    }

    /// The guest is away and hasn't answered the set-up: the battle can't begin without it.
    pub fn waits_for_away_guest(&self) -> bool {
        self.remote
            .as_ref()
            .is_some_and(|r| r.away && r.answer(r.setup_seq()).is_none_or(|a| a.ids.is_none()))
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

    /// What a guest that hasn't ended this battle still needs of it, once our own game's end has gone
    /// out. `None` = it didn't come to an end (given up), or the guest is gone for good.
    pub fn into_guest_rest(mut self) -> Option<GuestRest> {
        let affixes = self.guest_affix_text().map(|(text, _)| text);
        let r = self.remote.take()?;
        if r.gone || !r.stream.ended() {
            return None;
        }
        let first = r.result.iter().map(Body::to_text).chain(affixes).collect();
        Some(GuestRest::new(r.stream, first))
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
        if opening || r.absent() {
            r.blocked_frames = 0;
            return (None, false);
        }
        // the oldest request not answered: a player's answer may take as long as it likes; a
        // command the guest's game only plays must come back within the time limit
        let Some(pending) = r.stream.unanswered() else {
            r.blocked_frames = 0;
            return (None, false);
        };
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
            r.stream.push(Request::Detach { reason: reason.to_owned() }, false);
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
                r.stream.push(Request::Send { cmd: ACMD_SETUP, data: Vec::new(), mask: 0 }, true);
            }
            ACMD_CHOOSE => {
                r.guest_mega_live = 0; // (a new choice: its Mega buttons start off)
                if let Some(mega) = r.mega.as_mut() {
                    mega.settle(false); // (a pick no choice was made with)
                }
                r.choose_seq = if r.absent() {
                    None // the guest's Pokémon idle this turn
                } else {
                    // only the guest's own client is asked (its AI clients would only be ignored)
                    Some(r.stream.push(Request::Send { cmd: ACMD_CHOOSE, data: Vec::new(), mask: 1 }, false))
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
                r.stream.push(
                    Request::Send { cmd: ACMD_SERVER_COMMANDS, data: std::mem::take(&mut chunk), mask: 0 },
                    false,
                );
            }
            chunk.extend(bytes);
        }
        if !chunk.is_empty() {
            r.stream.push(Request::Send { cmd: ACMD_SERVER_COMMANDS, data: chunk, mask: 0 }, false);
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
                r.stream.push(Request::TakeItem { item: run[0], count: run.len() as u32 }, false);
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
            } else if title == "catch" {
                // the ball's owner (its `useitem` came just before): the catch goes to them
                let o = r.thrower.unwrap_or(Owner::Host);
                r.catch_owners.push(o);
                o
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
        r.guest_caught.extend(out.caught.iter().copied());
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
        // level sync: both games' MonsCmd first (its places are the parties' as built)
        self.push_level_sync();
        let counts: Vec<usize> = (0..4).map(|c| snap.mons[c].len()).collect();
        if counts[0] > TOGETHER_TEAM || counts[2] > TOGETHER_TEAM {
            if snap.version < super::ARRANGE_CMD_SINCE {
                bail!(
                    "the relay (version {}) can't show three each: no battle together on the engine",
                    snap.version
                );
            }
            // the host's clients 0 and 2, each game by its own numbers (`on`: the guest's game
            // has them the other way round, RemoteKind::client_on_guest)
            let arrange = |on: &dyn Fn(u8) -> u8| {
                let mut data = vec![0u8; 32];
                for client in [0u8, 2] {
                    let n = counts[usize::from(client)];
                    if n > TOGETHER_TEAM {
                        let at = 8 * usize::from(on(client));
                        data[at] = TOGETHER_TEAM as u8;
                        for k in 0..n.min(6) {
                            data[at + 1 + k] = k as u8;
                        }
                    }
                }
                data
            };
            let host = arrange(&|c| c);
            let guest = arrange(&|c| RemoteKind::Together.client_on_guest(c));
            self.outbox
                .push_back((Request::Send { cmd: ARRANGE_CMD, data: host, mask: 0 }, Purpose::Arrange));
            if let Some(r) = self.remote.as_mut() {
                r.stream.push(Request::Send { cmd: ARRANGE_CMD, data: guest, mask: 0 }, false);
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

    /// Together: the place on the field where our side's team slot `slot` battles, its player's own
    /// (the host's 0, the guest's 1; [`Host::remote_turn`] and [`Host::remote_replaced`] read them
    /// so). The engine holds it to that place: the games can't show a Pokémon in the partner's.
    pub(super) fn remote_place(&self, slot: usize) -> Option<usize> {
        let r = self.remote.as_ref().filter(|r| r.kind == RemoteKind::Together)?;
        r.team.get(slot).map(|&(owner, _)| match owner {
            Owner::Host => 0,
            Owner::Guest => 1,
        })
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

    /// VS at the first wait: level 50 on the engine and on both games' screens (level sync's
    /// [`Rule::Versus`] plan; its relay v4 `MonsCmd`s go with [`Host::push_level_sync`] once the
    /// picks are in, before the arrange: places are the parties' order as the games built them).
    pub(super) fn remote_level50(&mut self, snap: &Snapshot) -> Result<()> {
        let Some(r) = self.remote.as_ref() else { return Ok(()) };
        if !r.level50 || self.level_sync.is_some() {
            return Ok(());
        }
        if snap.version < MONS_CMD_SINCE {
            self.log.push(format!(
                "VS: the relay (version {}) can't show level 50: their own levels",
                snap.version
            ));
            if let Some(r) = self.remote.as_mut() {
                r.level50 = false;
            }
            self.level_sync = Some(LevelSync::new(Rule::Versus));
            return Ok(());
        }
        let mut plan = LevelSync::new(Rule::Versus);
        for client in 0..2u8 {
            for (place, m) in snap.mons[usize::from(client)].iter().enumerate() {
                let read = self.read_mon(m)?;
                if read.party.egg {
                    continue;
                }
                plan.add(&self.data.lookup, &read.mon, client, place as u8, VS_LEVEL);
            }
        }
        self.level_sync = Some(plan);
        self.log.push(format!("VS: every Pokémon at level {VS_LEVEL}"));
        Ok(())
    }

    // --- level sync (host/sync.rs) ----------------------------------------------------------------

    /// A battle together's guest's level cap as its app said it (`None`: not a battle together).
    pub(super) fn remote_guest_cap(&self) -> Option<PlayerCap> {
        self.remote.as_ref().filter(|r| r.kind == RemoteKind::Together).map(|r| r.guest_cap_said)
    }

    /// The shared battle's kind (`None`: not shared, no guest).
    pub(super) fn remote_kind(&self) -> Option<RemoteKind> {
        self.remote.as_ref().map(|r| r.kind)
    }

    /// The guest's relay's `MonsCmd` (before its command 1, as ours).
    pub(super) fn remote_push_mons(&mut self, data: Vec<u8>) {
        if let Some(r) = self.remote.as_mut() {
            r.stream.push(Request::Send { cmd: MONS_CMD, data, mask: 0 }, false);
        }
    }

    /// The guest's "Synced" marks: the host's marked IDs as the guest's game numbers them
    /// (known once the guest's view exists, after the set-up's answer).
    fn guest_synced_marks(&self) -> Vec<u32> {
        let Some(r) = self.remote.as_ref() else { return Vec::new() };
        let marked = self.level_sync_marked();
        let mut out: Vec<u32> =
            r.host_ident.iter().filter(|(_, h)| marked.contains(h)).map(|(&g, _)| g).collect();
        out.sort_unstable(); // (a HashMap's order changes: the same piece must read the same)
        out
    }

    /// VS: the guest's team preview screen (its own team as `ours`, the host's as `theirs`).
    pub(super) fn remote_send_preview(&mut self) {
        if !self.versus() {
            return;
        }
        let Some(p) = self.pick.as_ref().filter(|p| p.previewing) else { return };
        let level50 = self.remote.as_ref().is_some_and(|r| r.level50);
        let shown = |r: &Read, own: bool| {
            let mon = super::PreviewMon::of(r, own);
            if level50 && !mon.egg { super::PreviewMon { level: VS_LEVEL, ..mon } } else { mon }
        };
        let preview = super::TeamPreview {
            waiting: true,
            pick: pick_count(&p.parties[1]),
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

    /// VS: the guest's picks as its screen sent them (`None` = none came), for seat 1. The outer
    /// `None`: not a VS battle.
    pub(super) fn remote_guest_picks(&self) -> Option<Option<Vec<usize>>> {
        let r = self.remote.as_ref().filter(|r| r.kind == RemoteKind::Versus)?;
        Some(r.guest_picks.clone())
    }

    /// VS: the guest's arrange (the same picks, its own client numbers: it is client 0).
    pub(super) fn remote_arrange(&mut self, picks: &[Vec<usize>], sizes: &[usize]) {
        if !self.versus() {
            return;
        }
        let mut data = vec![0u8; 32];
        for seat in 0..2u8 {
            let guest_client = usize::from(RemoteKind::Versus.client_on_guest(seat));
            let seat = usize::from(seat);
            let Some(p) = picks.get(seat) else { continue };
            let all = sizes.get(seat).copied().unwrap_or(0);
            let order: Vec<usize> = p.iter().copied().chain((0..all).filter(|k| !p.contains(k))).collect();
            data[8 * guest_client] = p.len() as u8;
            for (i, &k) in order.iter().take(6).enumerate() {
                data[8 * guest_client + 1 + i] = k as u8;
            }
        }
        if let Some(r) = self.remote.as_mut() {
            r.stream.push(Request::Send { cmd: ARRANGE_CMD, data, mask: 0 }, false);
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
        let mut ours = actions(&snap.answers[0].data);
        self.refuse_run_items(&mut ours)?;
        let r = self.remote.as_ref().context("not shared")?;
        let guest = r.answer(r.choose_seq).cloned();
        let guest_absent = guest.is_none();
        if guest_absent && let Some(seq) = r.choose_seq {
            // (the gate let us through: the guest went away meanwhile)
            self.remote.as_mut().expect("shared").stream.decide_without(seq);
        }
        let mut guest_acts = guest.as_ref().map_or_default(|a| actions(&a.data));
        // (the guest's Pokémon are on the player's side: the run's refusal is theirs too; a VS
        // battle never has a run)
        self.refuse_run_items(&mut guest_acts)?;
        let tr = self.tr.as_ref().context("no translator")?;
        let gtr = self.remote.as_ref().and_then(|r| r.tr.as_ref()).context("no guest view")?;
        let guest_name = if self.together() { "ally" } else { "foe" };
        let notes = [
            self.refuse_egg_items(tr, "me", &mut ours)?,
            self.refuse_egg_items(gtr, guest_name, &mut guest_acts)?,
        ];
        self.log.extend(notes.into_iter().flatten());
        let r = self.remote.as_ref().context("not shared")?;
        let guest_buttons =
            guest.as_ref().filter(|_| r.mega_allowed(Owner::Guest)).map_or_default(|a| a.mega);
        let guest_mega: Vec<bool> = (0..3).map(|n| guest_buttons & (1 << n) != 0).collect();
        let host_mega = if r.mega_allowed(Owner::Host) { self.mega } else { [false; 3] };
        self.mega = [false; 3];
        let tr = self.tr.as_ref().context("no translator")?;
        let gtr = self.remote.as_ref().and_then(|r| r.tr.as_ref()).context("no guest view")?;
        self.log.extend(unknown_picks(tr, "me", &ours));
        self.log.extend(unknown_picks(gtr, if self.together() { "ally" } else { "foe" }, &guest_acts));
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
                let taken = self.choose("me", &choice, true)?;
                if let Some(mega) = self.remote.as_mut().and_then(|r| r.mega.as_mut()) {
                    mega.settle(taken.contains(",mega"));
                }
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
        let seq = r.stream.push(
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
                r.push_end(won(1).map(|won| Body::Result { won }), nothing.clone());
            }
            self.outbox.push_back((nothing, Purpose::End));
            return Ok(());
        }
        let names = &self.data.names;
        let after: Vec<MonAfter> = self.battle.as_mut().context("no battle")?.party_after("me", names)?;
        let r = self.remote.as_ref().context("not shared")?;
        let (host_map, guest_map) = (r.slots(Owner::Host), r.slots(Owner::Guest));
        // each catch goes to whoever threw its ball (the host's catches as the host's view saw
        // them, the guest's as the guest's view saw the same lines)
        let caught = result == RESULT_CAUGHT;
        let owner = |k: usize| r.catch_owners.get(k).copied().unwrap_or(Owner::Host);
        let host_catches: Vec<Caught> = self
            .caught
            .iter()
            .enumerate()
            .filter(|&(k, _)| owner(k) == Owner::Host)
            .map(|(_, &c)| c)
            .collect();
        let guest_catches: Vec<(Caught, Option<Caught>)> = (0..self.caught.len())
            .filter(|&k| owner(k) == Owner::Guest)
            .filter_map(|k| r.guest_caught.get(k).map(|&g| (g, self.caught.get(k).copied())))
            .collect();
        // the host's end: its own Pokémon
        let tr = self.tr.as_ref().context("no translator")?;
        let host_starts: Vec<PartyMon> = host_map.iter().filter_map(|&s| self.ours.get(s).cloned()).collect();
        let (mut host_mons, mut notes) = self.end_mons(
            &after,
            &host_map,
            tr.player("me").context("no me")?,
            &host_starts,
            tr.rewards.as_ref(),
            None,
        );
        // the guest's: its Pokémon, named by the guest's own IDs
        let gtr = r.tr.as_ref().context("no guest view")?;
        let host_ally_ids: Vec<u32> =
            tr.player("ally").map_or_default(|p| p.mons.iter().map(|m| m.ident).collect());
        let (mut guest_mons, guest_notes) = self.end_mons(
            &after,
            &guest_map,
            gtr.player("ally").context("no ally view")?,
            &r.guest_ours,
            gtr.rewards.as_ref(),
            Some(&host_ally_ids),
        );
        notes.extend(guest_notes);
        // the run's Second Wind (a battle together in a dungeon run: D9, one roll for both)
        let won = matches!(result, RESULT_WON | RESULT_CAUGHT);
        notes.extend(crate::runs::second_wind(
            &self.run_roll,
            won,
            &mut host_mons,
            tr.player("me").context("no me")?,
        ));
        notes.extend(crate::runs::second_wind(
            &self.run_roll,
            won,
            &mut guest_mons,
            gtr.player("ally").context("no ally view")?,
        ));
        let (host_flags, host_rewards) = end_rewards(tr.rewards.as_ref());
        let (guest_flags, guest_rewards) = end_rewards(gtr.rewards.as_ref());
        let mut host_end_mons = host_mons;
        let mut host_flags = END_COPY_CLIENTS | host_flags;
        let mut host_pos = 6;
        let host_result = if caught && host_catches.is_empty() { RESULT_WON } else { result };
        if !host_catches.is_empty() {
            host_end_mons.extend(self.caught_mons(&host_catches));
            let (pos, flags) = super::caught_end(result, &host_catches);
            (host_pos, host_flags) = (pos, host_flags | flags);
        }
        // (one Mew taught a move: its game takes the moves from the party data too, with the engine's PP)
        let mut taught: Vec<Option<EndMon>> = Vec::new();
        for &(_, host_view) in &guest_catches {
            let end = host_view.filter(|hc| self.wild_sets.is_taught(hc.ident));
            taught.push(end.map(|hc| self.caught_mon(hc)).transpose()?);
        }
        let r = self.remote.as_ref().context("not shared")?;
        let mut guest_end_mons = guest_mons;
        let mut guest_flags = END_COPY_CLIENTS | guest_flags;
        let mut guest_pos = 6;
        let mut guest_result = if caught && guest_catches.is_empty() { RESULT_WON } else { result };
        if let Some(gtr) = r.tr.as_ref().filter(|_| !guest_catches.is_empty()) {
            for (&(c, host_view), taught) in guest_catches.iter().zip(taught) {
                // its HP as the host's view tracked it (the engine's), its ID the guest's
                let hp = host_view
                    .and_then(|hc| {
                        self.tr
                            .as_ref()
                            .and_then(|t| t.players.get(hc.player))
                            .and_then(|p| p.mons.get(hc.mon))
                    })
                    .map_or(1, |m| m.hp);
                let ident =
                    gtr.players.get(c.player).and_then(|p| p.mons.get(c.mon)).map_or(c.ident, |m| m.ident);
                let end = taught.unwrap_or(EndMon { flags: END_MON_HP, ..Default::default() });
                guest_end_mons.push(EndMon { id: ident as u8, hp: hp as u16, ..end });
            }
            let ours: Vec<Caught> = guest_catches.iter().map(|&(c, _)| c).collect();
            let (pos, flags) = super::caught_end(result, &ours);
            (guest_pos, guest_flags) = (pos, guest_flags | flags);
        } else if caught && !guest_catches.is_empty() {
            guest_result = RESULT_WON;
        }
        self.log.extend(notes);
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
            r.push_end(Some(Body::Result { won: winner.map(|w| w == 0) }), guest_end);
        }
        self.outbox.push_back((host_end, Purpose::End));
        Ok(())
    }
}

impl Host<'_> {
    /// One player's end values (as `Host::end`): HP (a synced Pokémon's on its real scale,
    /// [`Host::sync_end_hp`] by the host's game's ID), EXP (the level cap's way), PP, the held
    /// item, the form it came with; and the level sync's notes for the log. `slots[local]` = its
    /// team slots in the engine's `me`; `player` = its view's translator player (its own IDs);
    /// `starts` = its Pokémon as they came in; `host_ids` how the host's view names this player's
    /// Pokémon when that differs (the guest's: the used-up items and the level sync go by them).
    fn end_mons(
        &self,
        after: &[MonAfter],
        slots: &[usize],
        player: &Player,
        starts: &[PartyMon],
        rewards: Option<&Rewards>,
        host_ids: Option<&[u32]>,
    ) -> (Vec<EndMon>, Vec<String>) {
        let used_ids = &self.items_used;
        let mut mons = Vec::new();
        let mut notes = Vec::new();
        for a in after {
            let Some(k) = slots.iter().position(|&s| s == a.slot) else { continue };
            let (Some(mon), Some(start)) = (player.mons.get(k), starts.get(k)) else { continue };
            if start.egg {
                continue; // (as in `Host::end`)
            }
            let pp = a.end_pp(&start.moves);
            let used = host_ids.and_then(|ids| ids.get(k)).copied().unwrap_or(mon.ident);
            let item = match a.item {
                Some(item) => item,
                None if used_ids.contains(&used) => 0,
                None => a.item_at_start.unwrap_or(start.item),
            };
            let exp = rewards.and_then(|r| r.mon(mon.ident)).map_or(a.experience, |e| e.exp);
            let (hp, note) = self.sync_end_hp(used, a.hp);
            notes.extend(note);
            mons.push(EndMon {
                id: mon.ident as u8,
                flags: END_MON_HP | END_MON_EXP | END_MON_PP | END_MON_ITEM | END_MON_FORM,
                hp,
                exp,
                item,
                pp,
                form: start.form,
            });
        }
        (mons, notes)
    }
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
/// pair (private + public line) goes whole. The moves learned stay: they show nothing, and both
/// views keep the partner's moves (`04 SubtractPP` names a slot).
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
            "levelup" | "sethp" | "didnotlearnmove" if dropping.as_deref() == Some(this_mon.as_str()) => true,
            "learnedmove" if dropping.as_deref() == Some(this_mon.as_str()) => false,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{AffixNumbers, AffixShown};

    /// Pokémon 0-5 and 6-11, eight affixes each, with `detail` letters in every number's sentence.
    fn view(detail: usize) -> Vec<AffixShown> {
        let numbers =
            AffixNumbers { name: "the Swift III".into(), detail: "a".repeat(detail), ..Default::default() };
        (0..12)
            .map(|id| AffixShown {
                id,
                rarity: 4,
                affixes: vec!["the Swift".into(); 8],
                numbers: vec![numbers.clone(); 8],
                ..Default::default()
            })
            .collect()
    }

    /// The Pokémon that came with numbers, after checking that every name and tier did.
    fn numbered(text: &str) -> Vec<u32> {
        assert!(text.len() <= crate::wire::MAX_BODY, "{} bytes", text.len());
        let Body::Affixes { view, .. } = Body::from_text(text).unwrap() else { panic!("{text}") };
        assert_eq!(view.len(), 12);
        assert!(view.iter().all(|mon| mon.rarity == 4 && mon.affixes.len() == 8));
        view.iter().filter(|mon| !mon.numbers.is_empty()).map(|mon| mon.id).collect()
    }

    /// The partner's EXP and level-ups go from our view; the move it learned stays, and what comes
    /// after it still goes.
    #[test]
    fn the_partners_learned_moves_stay_without_its_exp() {
        let lines: Vec<String> = [
            "exp|mon:Pidgey,ally,1|exp:50",
            "levelup|mon:Pidgey,ally,1|level:9",
            "learnedmove|mon:Pidgey,ally,1|move:Gust",
            "levelup|mon:Pidgey,ally,1|level:10",
            "exp|mon:Tepig,me,1|exp:50",
        ]
        .map(String::from)
        .into();
        assert_eq!(drop_partner_exp(&lines, "ally"), [lines[2].clone(), lines[4].clone()]);
    }

    /// Affix numbers too many for one message: the partner's are left out first, then all; the
    /// names and the tiers always arrive.
    #[test]
    fn numbers_that_dont_fit_are_left_out_the_partners_first() {
        let sent =
            |detail| affix_text(Body::Affixes { view: view(detail), writes: Vec::new(), synced: Vec::new() });
        let (text, left_out) = sent(10);
        assert_eq!((numbered(&text), left_out), ((0..12).collect(), None), "all of it fits");
        let (text, left_out) = sent(120);
        assert_eq!((numbered(&text), left_out), ((0..6).collect(), Some("the partner's")));
        let (text, left_out) = sent(400);
        assert_eq!((numbered(&text), left_out), (Vec::new(), Some("anyone's")));
    }
}
