//! # Who may go into a dungeon (protocol 18; joining a run since the dungeon runs)
//!
//! The lead's rule (2026-12-02): "When players are in co-op, they need to split up and only one
//! player can visit a dungeon at a time. Two players can't enter. A solo player can do whichever in
//! whatever order." A dungeon is a generated area marked `"dungeon": true` in `src/areas/` (Floccesy
//! Woods first); the game asks before letting the player walk in (docs/COOP.md "Dungeons: one player
//! at a time"). This file decides the answer: a [`Gate`] per connection, fed once a frame by the
//! emulator ([`Gate::frame`]) and by the other players' `busy` messages ([`Gate::heard`]).
//!
//! ## Claims
//!
//! Every game tells the others its *claim* ([`DungeonClaim`]): the dungeon it holds (inside it,
//! or standing at its way in after being let in or coming out) or is asking for, and 0 for none.
//! Each change gets a new number (`seq`), and every game repeats the newest number it has heard
//! from the other (`seen`). So a game knows when the other has *seen* its claim.
//!
//! ## Asking (race-free)
//!
//! To go in, a game:
//! 1. refuses at once if the other already claims that dungeon;
//! 2. else claims it (`asking`) and waits until the other's `seen` reaches that claim;
//! 3. then, if the other claims it too, both asked at the same moment: the **leader** (the lower
//!    player number: the room's host is 0) goes in and the other is refused; if the other holds it
//!    (not asking), it's refused; else it goes in.
//!
//! Why both can never get in: messages from one game arrive in the order they were sent. If the
//! other game claimed before it saw our claim, its claim reaches us before its "seen", so at step 3
//! we see it and both games apply the same leader rule. If it claimed after seeing ours, its own
//! step 1 refused it. (The tests at the end walk through both orders.)
//!
//! ## Without an answer
//!
//! - nobody else in the room (or they're away: their connection dropped): go in (the lead's rule:
//!   a player who's gone leaves the dungeon open);
//! - the other game never said anything about dungeons (protocol 15-17, or a relay that drops the
//!   field): it's judged by the zone it's on (in the dungeon = refused);
//! - it said, but hasn't seen our claim within [`ASK_TIMEOUT`]: we give up ([`Answer::NoAnswer`]):
//!   the player is told to try again, never let in unchecked.
//!
//! ## Joining the partner's run
//!
//! When both games have dungeon runs (`run.rs`), a dungeon with the partner in it isn't closed: the
//! game is told [`Answer::Join`] instead of refused, its script asks the player, and a yes asks
//! again with [`JOIN_ASK`] added to the zone. That second ask needs no race rule, because both may
//! be inside now. It goes in while the partner's run is on, waits a moment if they are only just
//! walking in, and becomes a plain ask if they have left meanwhile. The question is only a question:
//! which run ours becomes is worked out in `run.rs` from where both players are ([`Gate::place`]).
//! Whoever comes out and turns round on the spot still holds the dungeon, is asked nothing, and
//! joins all the same.
//!
//! A partner inside *without* a run has cleared the dungeon. We may go in then, on a run of our own
//! (Playwright, 2026-12-23: "let them back in"), and they can fight beside us. A run starts a moment
//! after its player walks in, so they count as having none only after [`NO_RUN_MS`] inside.

use coop_protocol::DungeonClaim;
use std::collections::HashMap;

/// How long an ask waits for the other game to see it before giving up (ms).
pub const ASK_TIMEOUT_MS: u64 = 5000;
/// [`ASK_TIMEOUT_MS`] as a `Duration`, for the docs.
pub const ASK_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(ASK_TIMEOUT_MS);

/// How long a partner must have been inside without saying they have a run on, to count as having
/// none (ms). Their game says it with its first field step inside, a few frames after "inside".
pub const NO_RUN_MS: u64 = 1000;

/// The answer to an ask, as the game's script reads it (story variable DungeonAnswer, see
/// src/code/coop/dungeon.cpp). The numbers are written into the game: never change them.
///
/// Rust note: `#[repr(u16)]` stores the enum as a plain 16-bit number, and `as u16` gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Answer {
    /// Still waiting (or nothing asked).
    Wait = 0,
    /// Go in.
    Go = 1,
    /// The other player is inside (or got there first).
    Refused = 2,
    /// The other game didn't answer in time: try again.
    NoAnswer = 3,
    /// The partner is inside (or got there first) and their run can be joined: ask the player.
    Join = 4,
}

/// Added to the zone of an ask whose player said yes to joining the partner's run (the way-in
/// script, src/events/zz_areas.py; the game has far fewer zones).
pub const JOIN_ASK: u16 = 0x8000;

/// What we know about another player (from their `busy` messages and their position).
#[derive(Debug, Clone, Default)]
struct Other {
    /// Their newest claim, once they've sent one (`None`: they never said anything about dungeons).
    claim: Option<DungeonClaim>,
    /// The dungeon they are inside, and since when (ms on the caller's clock).
    inside: Option<(u16, u64)>,
}

/// One ask in progress.
#[derive(Debug, Clone, Copy)]
struct Ask {
    zone: u16,
    id: u32,
    /// The player said yes to joining the partner's run.
    join: bool,
    /// When it started (ms on the caller's clock).
    started: u64,
    /// Our claim number that announced it (0 = not claimed yet).
    claim_seq: u32,
    /// The answer, once there is one (kept until the game asks something else).
    answer: Answer,
}

/// What our own game says this frame.
#[derive(Debug, Clone, Copy, Default)]
pub struct Here {
    /// The dungeon (zone) our game holds: inside it, or at its way in after being let in or
    /// coming out. 0 = none.
    pub held: u16,
    /// True while we're inside it.
    pub inside: bool,
    /// The dungeon the game's script asks to go into now (0 = nothing; [`JOIN_ASK`] added = to
    /// join the run there), and that ask's number (a new number = a new ask).
    pub ask_zone: u16,
    pub ask_id: u32,
}

/// What one frame needs to know about another player.
#[derive(Debug, Clone, Copy)]
pub struct OtherNow {
    /// Their player number.
    pub id: u8,
    /// The zone their position says they're on (0 = not known yet).
    pub zone: u16,
    /// Their game and ours both have dungeon runs, so one may join the other's.
    pub shares: bool,
    /// They have a run on.
    pub has_run: bool,
}

/// Where we stand with a dungeon this frame, for the shared run (`run.rs`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Place {
    /// We hold a dungeon: let in, inside, or just outside after coming out.
    pub held: bool,
    /// We are inside it.
    pub inside: bool,
    /// The other player who is inside it.
    pub partner: Option<u8>,
}

/// The dungeon gate of one game's connection (see the module notes).
#[derive(Debug, Clone, Default)]
pub struct Gate {
    /// Our claim as last sent (its `seen` is filled in when sending).
    mine: DungeonClaim,
    /// Our claim number counter.
    seq: u32,
    /// Everyone else, by player number.
    others: HashMap<u8, Other>,
    /// The ask in progress, if any.
    ask: Option<Ask>,
    /// True when our claim must be (re)sent: it changed, someone needs our "seen", or someone new
    /// joined.
    dirty: bool,
}

impl Gate {
    pub fn new() -> Gate {
        Gate::default()
    }

    /// A `busy` message from player `from` carried this claim.
    pub fn heard(&mut self, from: u8, claim: DungeonClaim) {
        let other = self.others.entry(from).or_default();
        // a new claim number from them: answer with our "seen"
        if other.claim.map(|c| c.seq) != Some(claim.seq) {
            self.dirty = true;
        }
        other.claim = Some(claim);
    }

    /// Player `id` joined (or came back): forget what we knew and tell them our claim.
    pub fn joined(&mut self, id: u8) {
        self.others.insert(id, Other::default());
        self.dirty = true;
    }

    /// Player `id` left (or is away): their claim no longer counts.
    pub fn left(&mut self, id: u8) {
        self.others.remove(&id);
    }

    /// Our current claim, with what we've seen of everyone else's claims (for sending). Rooms
    /// have two players, so one `seen` is enough: the other player's newest claim number.
    pub fn claim(&self) -> DungeonClaim {
        let seen = self.others.values().filter_map(|o| o.claim.map(|c| c.seq)).max().unwrap_or(0);
        DungeonClaim { seen, ..self.mine }
    }

    /// One frame. `here` = what our game says ([`Here`]), `me` = our player number, `others` = who else is in the room now (and on which zone), `now` = ms on any
    /// clock that never goes back. Returns the answer to the ask (`Wait` when nothing's asked) and
    /// the claim to send, when one must go out.
    pub fn frame(
        &mut self,
        here: Here,
        me: u8,
        others: &[OtherNow],
        now: u64,
    ) -> (Answer, Option<DungeonClaim>) {
        // Rust note: a `let` with a struct pattern takes the fields out into variables of the same names.
        let Here { held, inside, ask_zone, ask_id } = here;
        // anyone we know about who isn't in the room any more doesn't count
        // Rust note: `retain` keeps only the entries the test says yes to.
        self.others.retain(|id, _| others.iter().any(|o| o.id == *id));
        for o in others {
            if !self.others.contains_key(&o.id) {
                self.joined(o.id);
            }
        }
        for o in self.others.values_mut() {
            let zone = o.claim.filter(|c| c.inside).map(|c| c.zone);
            if o.inside.map(|(z, _)| z) != zone {
                o.inside = zone.map(|z| (z, now));
            }
        }

        // a new ask (or a different one) starts afresh; no ask ends the old one
        let (ask_zone, join) = (ask_zone & !JOIN_ASK, ask_zone & JOIN_ASK != 0);
        if ask_zone == 0 {
            self.ask = None;
        } else if self.ask.map(|a| (a.zone, a.id, a.join)) != Some((ask_zone, ask_id, join)) {
            self.ask = Some(Ask {
                zone: ask_zone,
                id: ask_id,
                join,
                started: now,
                claim_seq: 0,
                answer: Answer::Wait,
            });
        }
        let answer = match self.ask {
            Some(a) if a.answer == Answer::Wait => {
                let answer = self.decide(a, held, me, others, now);
                if let Some(ask) = self.ask.as_mut() {
                    ask.answer = answer;
                }
                answer
            }
            Some(a) => a.answer,
            None => Answer::Wait,
        };

        // our claim: the ask while it waits (or once it may go in, until the game holds it),
        // else what the game holds
        let want = match self.ask {
            Some(a) if a.claim_seq != 0 && a.answer == Answer::Wait => {
                DungeonClaim { zone: a.zone, asking: true, inside: false, ..self.mine }
            }
            Some(a) if a.answer == Answer::Go && held != a.zone => {
                DungeonClaim { zone: a.zone, asking: false, inside: false, ..self.mine }
            }
            _ => DungeonClaim { zone: held, asking: false, inside: held != 0 && inside, ..self.mine },
        };
        self.set_claim(want);
        let send = if self.dirty {
            self.dirty = false;
            Some(self.claim())
        } else {
            None
        };
        (answer, send)
    }

    /// Where we stand with the dungeon we hold, and who else is inside it.
    pub fn place(&self) -> Place {
        let DungeonClaim { zone, asking, inside, .. } = self.mine;
        if zone == 0 || asking {
            return Place::default();
        }
        let there = |o: &Other| o.claim.is_some_and(|c| c.zone == zone && c.inside);
        let partner = self.others.iter().find(|(_, o)| there(o)).map(|(id, _)| *id);
        Place { held: true, inside, partner }
    }

    /// Changes our claim; a different dungeon or asking state is a new claim number.
    fn set_claim(&mut self, want: DungeonClaim) {
        if (want.zone, want.asking) != (self.mine.zone, self.mine.asking) {
            self.seq += 1;
            self.mine = DungeonClaim { seq: self.seq, ..want };
            self.dirty = true;
        } else if want.inside != self.mine.inside {
            self.mine.inside = want.inside; // news, not a new claim
            self.dirty = true;
        }
    }

    /// The answer to ask `a` this frame (Wait = not yet).
    fn decide(&mut self, a: Ask, held: u16, me: u8, others: &[OtherNow], now: u64) -> Answer {
        // nobody else here (or they're away): go
        if others.is_empty() {
            return Answer::Go;
        }
        // we already hold it (stepping between the tiles at its way in, or just came out)
        if held == a.zone {
            return Answer::Go;
        }
        // a game that never said anything about dungeons (not yet, or its ROM has none): judged by its zone
        if others.iter().any(|o| self.others.get(&o.id).is_none_or(|x| x.claim.is_none()) && o.zone == a.zone)
        {
            return Answer::Refused;
        }
        let said: Vec<DungeonClaim> = self.others.values().filter_map(|o| o.claim).collect();
        if said.is_empty() {
            return Answer::Go;
        }
        if a.claim_seq == 0 {
            // step 1: someone already claims it
            if said.iter().any(|c| c.zone == a.zone) {
                return self.taken(a, others, now);
            }
            // step 2: claim it and wait until everyone has seen that
            self.seq += 1;
            self.mine = DungeonClaim { zone: a.zone, asking: true, inside: false, seq: self.seq, seen: 0 };
            self.dirty = true;
            if let Some(ask) = self.ask.as_mut() {
                ask.claim_seq = self.seq;
                ask.started = now; // (a join may have waited for a partner who then left)
            }
            return Answer::Wait;
        }
        if said.iter().all(|c| c.seen >= a.claim_seq) {
            // step 3: everyone saw our claim
            let rivals: Vec<u8> = self
                .others
                .iter()
                .filter(|(_, o)| o.claim.is_some_and(|c| c.zone == a.zone))
                .map(|(id, _)| *id)
                .collect();
            if rivals.is_empty() {
                return Answer::Go;
            }
            let holder = self.others.values().any(|o| o.claim.is_some_and(|c| c.zone == a.zone && !c.asking));
            let leader = rivals.iter().all(|id| me < *id);
            return if !holder && leader { Answer::Go } else { self.taken(a, others, now) };
        }
        if now.saturating_sub(a.started) > ASK_TIMEOUT_MS {
            return Answer::NoAnswer;
        }
        Answer::Wait
    }

    /// The answer to ask `a` when another player has the dungeon: refused, unless both games have
    /// runs (module notes).
    fn taken(&mut self, a: Ask, others: &[OtherNow], now: u64) -> Answer {
        let holder = others.iter().find_map(|o| {
            let known = self.others.get(&o.id)?;
            Some((o, known.claim.filter(|c| c.zone == a.zone)?, known.inside))
        });
        let Some((there, claim, inside)) = holder.filter(|(o, ..)| o.shares) else {
            return Answer::Refused;
        };
        let cleared = inside.is_some_and(|(_, since)| now.saturating_sub(since) >= NO_RUN_MS);
        if there.has_run {
            return if a.join { Answer::Go } else { Answer::Join };
        }
        if cleared {
            return Answer::Go; // on a run of our own
        }
        if a.join {
            // they are still walking in: their run starts with their first step inside
            let late = now.saturating_sub(a.started) > ASK_TIMEOUT_MS;
            return if late { Answer::NoAnswer } else { Answer::Wait };
        }
        if inside.is_some() {
            Answer::Wait
        } else if claim.asking {
            Answer::Join // they asked at the same moment and are the one who goes in
        } else {
            Answer::Refused
        }
    }
}

// Tests: two gates talking through a "wire" that delivers messages in order, as TCP and the relay do.
#[cfg(test)]
mod tests {
    use super::*;

    const WOODS: u16 = 220;
    const GROTTO: u16 = 221;

    /// Another player on `zone`, whose game has no dungeon runs.
    fn there(id: u8, zone: u16) -> OtherNow {
        OtherNow { id, zone, shares: false, has_run: false }
    }

    /// Two games, 0 (the leader) and 1, with their gates and the messages on the way.
    struct Pair {
        gates: [Gate; 2],
        /// Messages on their way to game i: (claim, frames until it arrives).
        wire: [Vec<(DungeonClaim, u32)>; 2],
        /// What each game holds / asks.
        held: [u16; 2],
        ask: [(u16, u32); 2],
        zone: [u16; 2],
        now: u64,
        delay: u32,
    }

    impl Pair {
        fn new(delay: u32) -> Pair {
            Pair {
                gates: [Gate::new(), Gate::new()],
                wire: [Vec::new(), Vec::new()],
                held: [0; 2],
                ask: [(0, 0); 2],
                zone: [445; 2],
                now: 0,
                delay,
            }
        }

        /// One frame on both games; returns their answers.
        fn step(&mut self) -> [Answer; 2] {
            self.now += 16;
            let mut out = [Answer::Wait; 2];
            for (i, slot) in out.iter_mut().enumerate() {
                // deliver what has arrived (in order)
                for m in self.wire[i].iter_mut() {
                    m.1 = m.1.saturating_sub(1);
                }
                while self.wire[i].first().is_some_and(|m| m.1 == 0) {
                    let (claim, _) = self.wire[i].remove(0);
                    self.gates[i].heard(1 - i as u8, claim);
                }
                let other = [there(1 - i as u8, self.zone[1 - i])];
                let (answer, send) = self.gates[i].frame(
                    Here {
                        held: self.held[i],
                        inside: self.zone[i] == self.held[i],
                        ask_zone: self.ask[i].0,
                        ask_id: self.ask[i].1,
                    },
                    i as u8,
                    &other,
                    self.now,
                );
                if let Some(c) = send {
                    let delay = self.delay;
                    self.wire[1 - i].push((c, delay));
                }
                // the game: a "go" makes it hold the dungeon (as dungeon.cpp does)
                if answer == Answer::Go {
                    self.held[i] = self.ask[i].0;
                }
                *slot = answer;
            }
            out
        }

        fn run_until_answered(&mut self) -> [Answer; 2] {
            let mut got = [Answer::Wait; 2];
            for _ in 0..1000 {
                let a = self.step();
                for i in 0..2 {
                    if got[i] == Answer::Wait {
                        got[i] = a[i];
                    }
                }
                if got.iter().zip(self.ask.iter()).all(|(g, ask)| ask.0 == 0 || *g != Answer::Wait) {
                    break;
                }
            }
            got
        }

        fn settle(&mut self) {
            for _ in 0..50 {
                self.step();
            }
        }
    }

    #[test]
    fn alone_you_always_go_in() {
        let mut g = Gate::new();
        assert_eq!(
            g.frame(Here { held: 0, inside: false, ask_zone: WOODS, ask_id: 1 }, 0, &[], 0).0,
            Answer::Go
        );
    }

    #[test]
    fn a_partner_inside_keeps_you_out_until_they_leave() {
        let mut p = Pair::new(3);
        p.settle();
        // game 1 goes in
        p.ask[1] = (WOODS, 1);
        assert_eq!(p.run_until_answered()[1], Answer::Go);
        p.ask[1] = (0, 0);
        p.zone[1] = WOODS;
        p.settle();
        // game 0 (even the leader) is refused
        p.ask[0] = (WOODS, 2);
        assert_eq!(p.run_until_answered()[0], Answer::Refused);
        p.ask[0] = (0, 0);
        // another dungeon is fine
        p.ask[0] = (GROTTO, 3);
        assert_eq!(p.run_until_answered()[0], Answer::Go);
        p.ask[0] = (0, 0);
        p.held[0] = 0;
        // game 1 comes out and walks away: open again
        p.held[1] = 0;
        p.zone[1] = 445;
        p.settle();
        p.ask[0] = (WOODS, 4);
        assert_eq!(p.run_until_answered()[0], Answer::Go);
    }

    #[test]
    fn asking_at_the_same_moment_lets_exactly_one_in_whatever_the_delay() {
        for delay in [1, 2, 5, 13] {
            for head_start in 0..8u32 {
                for first in 0..2usize {
                    let mut p = Pair::new(delay);
                    p.settle();
                    p.ask[first] = (WOODS, 7);
                    for _ in 0..head_start {
                        p.step();
                    }
                    p.ask[1 - first] = (WOODS, 9);
                    let got = p.run_until_answered();
                    let ins = got.iter().filter(|a| **a == Answer::Go).count();
                    assert_eq!(ins, 1, "delay {delay}, head start {head_start}, first {first}: {got:?}");
                    // a true tie goes to the leader (game 0)
                    if head_start == 0 && first == 0 {
                        assert_eq!(got[0], Answer::Go);
                    }
                }
            }
        }
    }

    #[test]
    fn an_older_game_is_judged_by_its_zone() {
        let mut g = Gate::new();
        let other = [there(1, WOODS)];
        assert_eq!(
            g.frame(Here { held: 0, inside: false, ask_zone: WOODS, ask_id: 1 }, 0, &other, 0).0,
            Answer::Refused
        );
        let other = [there(1, 445)];
        assert_eq!(
            g.frame(Here { held: 0, inside: false, ask_zone: WOODS, ask_id: 2 }, 0, &other, 16).0,
            Answer::Go
        );
    }

    #[test]
    fn a_partner_who_never_answers_gives_no_answer_not_a_way_in() {
        let mut g = Gate::new();
        let other = [there(1, 445)];
        g.frame(Here { held: 0, inside: false, ask_zone: 0, ask_id: 0 }, 0, &other, 0);
        g.heard(1, DungeonClaim { seq: 1, ..Default::default() });
        let mut t = 16;
        let mut answer = Answer::Wait;
        while answer == Answer::Wait && t < 20_000 {
            answer = g.frame(Here { held: 0, inside: false, ask_zone: WOODS, ask_id: 1 }, 0, &other, t).0;
            t += 16;
        }
        assert_eq!(answer, Answer::NoAnswer);
        assert!(t > ASK_TIMEOUT_MS);
        // and our claim goes back to nothing
        g.frame(Here { held: 0, inside: false, ask_zone: 0, ask_id: 0 }, 0, &other, t);
        assert_eq!(g.claim().zone, 0);
    }

    #[test]
    fn a_partner_who_leaves_frees_the_dungeon() {
        let mut g = Gate::new();
        let other = [there(1, WOODS)];
        g.frame(Here { held: 0, inside: false, ask_zone: 0, ask_id: 0 }, 0, &other, 0);
        g.heard(1, DungeonClaim { zone: WOODS, inside: true, seq: 1, ..Default::default() });
        assert_eq!(
            g.frame(Here { held: 0, inside: false, ask_zone: WOODS, ask_id: 1 }, 0, &other, 16).0,
            Answer::Refused
        );
        // they're gone (left, or away): open
        assert_eq!(
            g.frame(Here { held: 0, inside: false, ask_zone: WOODS, ask_id: 2 }, 0, &[], 32).0,
            Answer::Go
        );
    }

    #[test]
    fn holding_it_already_needs_no_asking() {
        let mut g = Gate::new();
        let other = [there(1, 445)];
        g.frame(Here { held: WOODS, inside: false, ask_zone: 0, ask_id: 0 }, 1, &other, 0);
        g.heard(1, DungeonClaim { seq: 1, ..Default::default() });
        assert_eq!(
            g.frame(Here { held: WOODS, inside: false, ask_zone: WOODS, ask_id: 5 }, 1, &other, 16).0,
            Answer::Go
        );
    }

    #[test]
    fn the_claim_tells_what_we_hold_and_sees_theirs() {
        let mut g = Gate::new();
        let other = [there(1, 445)];
        let (_, sent) = g.frame(Here { held: WOODS, inside: true, ask_zone: 0, ask_id: 0 }, 0, &other, 0);
        let c = sent.expect("a new player hears our claim");
        assert_eq!((c.zone, c.inside, c.asking), (WOODS, true, false));
        g.heard(1, DungeonClaim { seq: 4, ..Default::default() });
        let (_, sent) = g.frame(Here { held: WOODS, inside: true, ask_zone: 0, ask_id: 0 }, 0, &other, 16);
        assert_eq!(sent.expect("their new claim is answered").seen, 4);
        // nothing new: nothing sent
        assert!(g
            .frame(Here { held: WOODS, inside: true, ask_zone: 0, ask_id: 0 }, 0, &other, 32)
            .1
            .is_none());
    }
}
