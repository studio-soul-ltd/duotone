//! # One dungeon run for two players
//!
//! Lead's decision Q1 (docs/DUNGEON_REVAMP.md; the plan: docs/RUN_COOP_PLAN.md): a player may join the
//! run their partner has on in a dungeon. What the two then share is the run's name and its **Rolls**,
//! nothing else: each game owns its own run (its save's record 4: the flags to put back, the loot
//! held), and every end is one's own. Whoever beats the boss wins alone, whoever blacks out goes out
//! alone (Playwright, 2026-12-23), and whoever went out may come back in. This file only decides what
//! the two runs mean for each other: a [`SharedRun`] per connection, fed once a frame with what our
//! game says ([`SharedRun::frame`]) and with every `run_sync` that arrives ([`SharedRun::heard`]).
//! `dungeon.rs` beside it decides who may go in.
//!
//! ## Say what is, not what happened
//!
//! A [`RunSync`] says the run that is on, or none. It is sent when that changes and again to a partner
//! who joins or comes back, so somebody who was away catches up by hearing the present. Nothing
//! depends on a message having been seen at the right moment, and one said twice does no harm.
//!
//! ## Which runs are the same
//!
//! A run is named by its first player: their game's trainer number and the run's number there
//! ([`RunId`]). Who joins keeps that name. Equal names are not enough, though: two saves copied from
//! one another have the same trainer number and may both be at run 5. So at least one of the two
//! must have `joined`.
//!
//! ## The same Rolls for everybody in a dungeon
//!
//! Whoever comes in while the partner has a run on joins it, also after having left it (a blackout, a
//! walk out): nobody draws new Rolls while the other still plays by the old ones. A joined run has as
//! many Rolls as its first player's milestones gave. Which run that is
//! isn't remembered from the way in's question: it is worked out every frame from where the two are
//! (we hold the dungeon, have no run on, and the partner is inside it with one). Two different runs
//! side by side can still happen (both were inside before they met, one went in again while the
//! connection was cut, or both came out and stepped back in at the same moment). Those two fight
//! apart ([`SharedRun::apart`]), so no battle ever has two Rolls.

use crate::dungeon::Place;
use coop_protocol::{Roll, Rolls, RunId, RunOn, RunSync};
use std::collections::HashMap;

/// A partner's run to join.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Join {
    pub dungeon: u16,
    pub run: RunId,
    /// How many Rolls it has in all (0: its game doesn't say).
    pub roll_count: u8,
}

/// What our game and engine should do about the partner's run. Worked out afresh every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Orders {
    /// The next run our game starts in this dungeon is this one, joined.
    pub join: Option<Join>,
    /// For the run we have on: its Rolls that the partner's game has and ours doesn't.
    pub rolls: Rolls,
    /// We have no run (we cleared this dungeon before) but stand in it with a partner who has one:
    /// that dungeon and its Rolls so far, for the battles our engine hosts.
    pub helping: Option<(u16, Rolls)>,
}

/// The shared run of one game's connection (see the module notes).
#[derive(Debug, Clone, Default)]
pub struct SharedRun {
    /// What our game says; `None` = it has no dungeon runs (an older ROM), so we don't either.
    mine: Option<RunSync>,
    /// The partners who read `run_sync`, with the latest from each.
    others: HashMap<u8, RunSync>,
    /// True when ours must be sent: it changed, or somebody new reads it.
    dirty: bool,
    /// The run to join, as last worked out: it stands while the connection is cut.
    joining: Option<Join>,
}

/// Two runs that are on are one.
fn same(a: &RunOn, b: &RunOn) -> bool {
    a.run == b.run && (a.joined || b.joined)
}

impl SharedRun {
    /// Whether our game has dungeon runs (what our `engine` message says as `runs`).
    pub fn active(&self) -> bool {
        self.mine.is_some()
    }

    /// Player `id` reads `run_sync` (`reads`), or doesn't: they hear ours.
    pub fn reads(&mut self, id: u8, reads: bool) {
        if reads {
            // (also when they only say it again, as when their level cap changes: harmless)
            self.others.entry(id).or_default();
            self.dirty = true;
        } else {
            self.others.remove(&id);
        }
    }

    /// Player `id` left, is away, or came back on a new connection.
    pub fn left(&mut self, id: u8) {
        self.others.remove(&id);
    }

    /// Our own connection dropped: nobody is here until the relay says so again.
    pub fn alone(&mut self) {
        self.others.clear();
    }

    /// Player `from` says what their run is.
    pub fn heard(&mut self, from: u8, sync: RunSync) {
        self.others.insert(from, sync);
    }

    /// Whether player `id` and we both know about runs.
    pub fn both_know(&self, id: u8) -> bool {
        self.active() && self.others.contains_key(&id)
    }

    /// Whether player `id` has a run on, for the gate.
    pub fn has_run(&self, id: u8) -> bool {
        self.others.get(&id).is_some_and(|o| o.on.is_some())
    }

    /// Player `id` and we have two different runs on, so our battles stay apart.
    pub fn apart(&self, id: u8) -> bool {
        let ours = self.mine.and_then(|m| m.on);
        let theirs = self.others.get(&id).and_then(|o| o.on);
        ours.zip(theirs).is_some_and(|(a, b)| a.dungeon == b.dungeon && !same(&a, &b))
    }

    /// One frame. `mine` = what our game says (`None`: it has no runs), `me` = our player number,
    /// `place` = where we stand with a dungeon, and who is inside it ([`crate::dungeon::Gate::place`]).
    /// Returns what to do, and what to send when something must go out.
    pub fn frame(&mut self, mine: Option<RunSync>, me: u8, place: Place) -> (Orders, Option<RunSync>) {
        if mine != self.mine {
            self.mine = mine;
            self.dirty = true;
        }
        let on = mine.and_then(|m| m.on);
        let theirs = place.partner.and_then(|id| self.others.get(&id)).and_then(|o| o.on);
        if !place.held || mine.is_none() || on.is_some() {
            self.joining = None;
        } else if !self.others.is_empty() {
            self.joining = theirs.map(|t| Join { dungeon: t.dungeon, run: t.run, roll_count: t.roll_count });
        }

        let mut orders = Orders { join: self.joining, ..Orders::default() };
        if let Some(on) = on {
            orders.rolls = std::array::from_fn(|i| {
                self.others.iter().find_map(|(id, o)| roll_from(i, &on, me, o.on.as_ref()?, *id))
            });
        } else if let Some(theirs) = theirs.filter(|_| place.inside && mine.is_some()) {
            orders.helping = Some((theirs.dungeon, theirs.rolls));
        }

        let send = if self.dirty && !self.others.is_empty() { mine } else { None };
        if send.is_some() {
            self.dirty = false;
        }
        (orders, send)
    }
}

/// Roll `i` to take from player `id`'s side of our run `on`: theirs when we have none. If both have
/// one and they differ (two versions of the app), the run's first player's counts.
fn roll_from(i: usize, on: &RunOn, me: u8, theirs: &RunOn, id: u8) -> Option<Roll> {
    if !same(on, theirs) {
        return None;
    }
    let roll = theirs.rolls[i]?;
    // the first player didn't join; when both did (the first walked out and came back), the leader
    let they_lead = if on.joined == theirs.joined { id < me } else { on.joined };
    match on.rolls[i] {
        None => Some(roll),
        Some(ours) if ours != roll && they_lead => Some(roll),
        Some(_) => None,
    }
}

// Tests: two games with their gates and shared runs, talking through a "wire" that delivers
// messages in order and some frames late, as TCP and the relay do.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::dungeon::{Answer, Gate, Here, OtherNow, JOIN_ASK};
    use coop_protocol::{DungeonClaim, MAX_ROLLS};

    const WOODS_ZONE: u16 = 220;
    const WOODS: u16 = 1;
    /// How late messages arrive in these tests, in frames.
    const DELAYS: [u32; 5] = [1, 2, 3, 7, 13];

    enum OnTheWire {
        Claim(DungeonClaim),
        Run(RunSync),
    }

    /// A run in the game model below: what record 4 keeps of it.
    #[derive(Clone, Copy, Debug)]
    struct Record {
        run: RunId,
        joined: bool,
        roll_count: u8,
        rolls: Rolls,
    }

    /// One game: its dungeon script and run, as src/code/coop/dungeon.cpp and
    /// src/code/dungeon/run.cpp have them, cut down to what the two players do to each other.
    #[derive(Default)]
    struct Game {
        owner: u32,
        number: u32,
        inside: bool,
        /// Standing where they came out: the game still holds the dungeon there.
        at_way_in: bool,
        held: bool,
        /// 0 nothing, 1 asking to go in, 2 asking to join.
        asking: u8,
        ask_id: u32,
        on: Option<Record>,
        /// In a battle or a menu: no field steps, so the run stands still.
        busy: bool,
        boss_beaten: bool,
        /// The Roll points reached.
        reached: [bool; MAX_ROLLS],
        /// How many Rolls this player's milestones give.
        milestones: u8,
        /// A game from before the runs: its app says nothing about them.
        old: bool,
        /// Every end, in order: "cleared", "blackout", "walked out".
        ends: Vec<&'static str>,
        orders: Orders,
    }

    impl Game {
        fn sync(&self) -> RunSync {
            let on = self.on.map(|r| RunOn {
                dungeon: WOODS,
                run: r.run,
                joined: r.joined,
                roll_count: r.roll_count,
                rolls: r.rolls,
            });
            RunSync { on }
        }

        fn end(&mut self, what: &'static str) {
            if self.on.take().is_some() {
                self.ends.push(what);
            }
        }

        /// Out through the way in, as fleeing the boss is too: they stand on its own tiles.
        fn walk_out(&mut self) {
            (self.inside, self.at_way_in) = (false, true);
        }

        fn black_out(&mut self) {
            self.busy = false;
            self.end("blackout");
            self.inside = false;
        }

        fn field_step(&mut self) {
            if self.busy {
                return;
            }
            if self.on.is_some() {
                if self.boss_beaten {
                    self.end("cleared");
                } else if !self.inside {
                    self.end("walked out");
                }
            }
            if self.inside && self.on.is_none() && !self.boss_beaten {
                self.number += 1;
                let own = RunId { owner: self.owner, number: self.number };
                let join = self.orders.join;
                self.on = Some(Record {
                    run: join.map_or(own, |j| j.run),
                    joined: join.is_some(),
                    roll_count: join.map_or(self.milestones, |j| j.roll_count),
                    rolls: Rolls::default(),
                });
            }
            if let Some(r) = self.on.as_mut() {
                for (i, roll) in r.rolls.iter_mut().enumerate() {
                    if self.orders.rolls[i].is_some() {
                        *roll = self.orders.rolls[i];
                    } else if self.reached[i] && roll.is_none() {
                        // (the engine's draw: the same seed gives the same Roll)
                        *roll = Some([r.run.owner as u16, r.run.number as u16, i as u16, 0]);
                    }
                }
            }
        }
    }

    struct Pair {
        games: [Game; 2],
        gates: [Gate; 2],
        runs: [SharedRun; 2],
        wire: [Vec<(OnTheWire, u32)>; 2],
        delay: u32,
        now: u64,
        connected: bool,
    }

    impl Pair {
        fn new(delay: u32) -> Pair {
            let game = |owner| Game { owner, number: 4, milestones: (owner / 100) as u8, ..Game::default() };
            let mut p = Pair {
                games: [game(100), game(200)],
                gates: Default::default(),
                runs: Default::default(),
                wire: Default::default(),
                delay,
                now: 0,
                connected: false,
            };
            p.connect();
            p.settle();
            p
        }

        fn connect(&mut self) {
            self.connected = true;
            for i in 0..2 {
                self.runs[i].reads(1 - i as u8, !self.games[1 - i].old);
            }
        }

        fn disconnect(&mut self) {
            self.connected = false;
            self.wire = Default::default();
            for run in &mut self.runs {
                run.alone();
            }
        }

        /// One frame on both games: the app's part, then the game's. Returns the gates' answers.
        fn step(&mut self) -> [Answer; 2] {
            self.now += 16;
            let mut answers = [Answer::Wait; 2];
            for i in 0..2 {
                let other = 1 - i as u8;
                for m in self.wire[i].iter_mut() {
                    m.1 = m.1.saturating_sub(1);
                }
                while self.wire[i].first().is_some_and(|m| m.1 == 0) {
                    match self.wire[i].remove(0).0 {
                        OnTheWire::Claim(c) => self.gates[i].heard(other, c),
                        OnTheWire::Run(r) => self.runs[i].heard(other, r),
                    }
                }
                let g = &self.games[i];
                let zone = if g.held { WOODS_ZONE } else { 0 };
                let here = Here {
                    held: zone,
                    inside: g.inside,
                    ask_zone: [0, WOODS_ZONE, WOODS_ZONE | JOIN_ASK][g.asking as usize],
                    ask_id: g.ask_id,
                };
                let there = OtherNow {
                    id: other,
                    zone: 445,
                    shares: self.runs[i].both_know(other),
                    has_run: self.runs[i].has_run(other),
                };
                let others: &[OtherNow] = if self.connected { &[there] } else { &[] };
                let (answer, claim) = self.gates[i].frame(here, i as u8, others, self.now);
                let (orders, run) =
                    self.runs[i].frame((!g.old).then(|| g.sync()), i as u8, self.gates[i].place());
                let delay = self.delay;
                if self.connected {
                    self.wire[other as usize].extend(claim.map(|c| (OnTheWire::Claim(c), delay)));
                    self.wire[other as usize].extend(run.map(|r| (OnTheWire::Run(r), delay)));
                }
                let g = &mut self.games[i];
                g.orders = orders;
                if g.asking != 0 && answer != Answer::Wait {
                    g.asking = 0;
                    if answer == Answer::Go {
                        (g.held, g.inside, g.at_way_in) = (true, true, false);
                    }
                }
                g.field_step();
                g.held = g.inside || (g.held && g.at_way_in);
                answers[i] = answer;
            }
            answers
        }

        fn steps(&mut self, n: u32) {
            for _ in 0..n {
                self.step();
            }
        }

        fn settle(&mut self) {
            self.steps(3 * self.delay + 5);
        }

        /// Game `i` asks at the way in (1 plain, 2 to join), and its answer.
        fn ask(&mut self, i: usize, how: u8) -> Answer {
            self.games[i].asking = how;
            self.games[i].ask_id += 1;
            for _ in 0..1000 {
                let a = self.step()[i];
                if a != Answer::Wait {
                    return a;
                }
            }
            Answer::Wait
        }

        /// Both inside one run: game `first` went in, the other joined.
        fn sharing(delay: u32, first: usize) -> Pair {
            let mut p = Pair::new(delay);
            assert_eq!(p.ask(first, 1), Answer::Go);
            p.settle();
            assert_eq!(p.ask(1 - first, 1), Answer::Join);
            assert_eq!(p.ask(1 - first, 2), Answer::Go);
            p.settle();
            p.assert_one_run();
            p
        }

        fn assert_one_run(&self) {
            let [a, b] = [self.games[0].on.unwrap(), self.games[1].on.unwrap()];
            assert_eq!(a.run, b.run);
            assert!(a.joined || b.joined);
            assert_eq!((a.rolls, a.roll_count), (b.rolls, b.roll_count));
        }
    }

    #[test]
    fn joining_gives_both_the_first_players_run_and_one_roll() {
        for delay in DELAYS {
            for first in 0..2 {
                for reaches in 0..2 {
                    let mut p = Pair::sharing(delay, first);
                    assert_eq!(
                        p.games[1 - first].on.unwrap().run,
                        RunId { owner: [100, 200][first], number: 5 }
                    );
                    // one of them reaches the roll point: both have the roll
                    p.games[reaches].reached[0] = true;
                    p.settle();
                    p.assert_one_run();
                    assert!(p.games[0].on.unwrap().rolls[0].is_some());
                }
                // both at once
                let mut p = Pair::sharing(delay, first);
                p.games[0].reached[0] = true;
                p.games[1].reached[0] = true;
                p.settle();
                p.assert_one_run();
            }
        }
    }

    #[test]
    fn every_roll_is_one_whoever_reaches_its_point_first() {
        for delay in DELAYS {
            for first in 0..2 {
                // the first player draws the first Roll, the other the third and then the second
                let mut p = Pair::sharing(delay, first);
                assert_eq!(p.games[1 - first].on.unwrap().roll_count, p.games[first].milestones);
                for (who, i) in [(first, 0), (1 - first, 2), (1 - first, 1)] {
                    p.games[who].reached[i] = true;
                    p.settle();
                    p.assert_one_run();
                    assert!(p.games[1 - who].on.unwrap().rolls[i].is_some(), "Roll {i}, delay {delay}");
                }
                // each reaches another point at once
                let mut p = Pair::sharing(delay, first);
                p.games[0].reached[0] = true;
                p.games[1].reached[1] = true;
                p.settle();
                p.assert_one_run();
                assert_eq!(p.games[0].on.unwrap().rolls.map(|r| r.is_some()), [true, true, false]);
            }
        }
    }

    #[test]
    fn asking_at_once_lets_the_leader_in_and_the_other_join() {
        for delay in DELAYS {
            let mut p = Pair::new(delay);
            for g in &mut p.games {
                (g.asking, g.ask_id) = (1, 1);
            }
            let mut got = [Answer::Wait; 2];
            for _ in 0..200 {
                let a = p.step();
                for i in 0..2 {
                    if got[i] == Answer::Wait {
                        got[i] = a[i];
                    }
                }
            }
            assert_eq!(got, [Answer::Go, Answer::Join], "delay {delay}");
            assert_eq!(p.ask(1, 2), Answer::Go);
            p.settle();
            p.assert_one_run();
        }
    }

    #[test]
    fn a_blackout_ends_only_ones_own_run_and_the_way_back_leads_into_the_same_roll() {
        for delay in DELAYS {
            for first in 0..2 {
                for loser in 0..2 {
                    for rolled in [true, false] {
                        let mut p = Pair::sharing(delay, first);
                        p.games[first].reached[0] = rolled;
                        p.settle();
                        let other = p.games[1 - loser].on.unwrap();
                        p.games[loser].black_out();
                        p.settle();
                        assert_eq!(p.games[loser].ends, ["blackout"]);
                        let still = &p.games[1 - loser];
                        assert!(still.ends.is_empty() && still.inside);
                        assert_eq!(
                            (still.on.unwrap().run, still.on.unwrap().rolls),
                            (other.run, other.rolls)
                        );
                        // back in while they are inside: a new run of one's own, by the same roll
                        assert_eq!(p.ask(loser, 1), Answer::Join);
                        assert_eq!(p.ask(loser, 2), Answer::Go);
                        p.settle();
                        p.assert_one_run();
                        assert_eq!(p.games[loser].on.unwrap().run, other.run);
                        // and with them gone, one with a roll of its own
                        p.games[loser].black_out();
                        p.games[1 - loser].inside = false;
                        p.settle();
                        assert_eq!(p.ask(loser, 1), Answer::Go);
                        p.settle();
                        assert!(p.games[loser].on.is_some_and(|r| r.run != other.run && !r.joined));
                    }
                }
            }
        }
    }

    #[test]
    fn a_battle_lost_together_ends_each_run_once() {
        for delay in DELAYS {
            for apart in 0..15 {
                let mut p = Pair::sharing(delay, 0);
                p.games[1].busy = true;
                p.games[0].black_out();
                p.steps(apart);
                p.games[1].black_out();
                p.settle();
                assert_eq!(p.games[0].ends, ["blackout"]);
                assert_eq!(p.games[1].ends, ["blackout"]);
            }
        }
    }

    #[test]
    fn each_player_wins_on_their_own() {
        for delay in DELAYS {
            for winner in 0..2 {
                for goes in ["stays", "walks out", "is cut off"] {
                    let mut p = Pair::sharing(delay, 0);
                    p.games[0].reached[0] = true;
                    p.settle();
                    let run = p.games[1 - winner].on.unwrap();
                    p.games[winner].boss_beaten = true;
                    p.settle();
                    match goes {
                        "walks out" => p.games[winner].inside = false,
                        "is cut off" => p.disconnect(),
                        _ => {}
                    }
                    p.settle();
                    assert_eq!(p.games[winner].ends, ["cleared"]);
                    // the other's run goes on, under its name and with its roll
                    let other = &p.games[1 - winner];
                    assert!(other.ends.is_empty() && other.inside);
                    assert_eq!((other.on.unwrap().run, other.on.unwrap().rolls), (run.run, run.rolls));
                    // the winner may go back in, to fight beside them
                    if goes == "walks out" {
                        assert_eq!(p.ask(winner, 1), Answer::Join);
                        assert_eq!(p.ask(winner, 2), Answer::Go);
                        p.settle();
                    }
                    let helps = (goes != "is cut off").then_some((WOODS, run.rolls));
                    assert_eq!(p.games[winner].orders.helping, helps);
                    // and the other wins too
                    p.games[1 - winner].boss_beaten = true;
                    p.settle();
                    assert_eq!(p.games[1 - winner].ends, ["cleared"]);
                    assert_eq!(p.games[winner].ends, ["cleared"]);
                }
            }
        }
    }

    #[test]
    fn whoever_lost_goes_in_again_on_their_own_run_beside_the_winner() {
        for delay in DELAYS {
            for winner in 0..2 {
                let loser = 1 - winner;
                let mut p = Pair::sharing(delay, 0);
                let first = p.games[loser].on.unwrap().run;
                p.games[winner].boss_beaten = true;
                p.settle();
                p.games[loser].black_out();
                p.settle();
                assert_eq!(p.ask(loser, 1), Answer::Go, "delay {delay}, winner {winner}");
                p.settle();
                let on = p.games[loser].on.expect("a run of their own");
                assert!(!on.joined && on.run != first);
                assert_eq!(p.games[winner].orders.helping, Some((WOODS, Rolls::default())));
                // walking out of that one, and back in: another new one
                p.games[loser].inside = false;
                p.settle();
                assert_eq!(p.ask(loser, 1), Answer::Go);
                p.settle();
                assert_ne!(p.games[loser].on.unwrap().run, on.run);
                p.games[loser].boss_beaten = true;
                p.settle();
                assert_eq!(p.games[loser].ends, ["blackout", "walked out", "cleared"]);
                assert_eq!(p.games[winner].ends, ["cleared"]);
            }
        }
    }

    #[test]
    fn a_leader_who_cleared_it_earlier_does_not_keep_the_other_waiting() {
        // both ask at once; the leader goes in without a run, and the other said yes to joining it
        for delay in DELAYS {
            let mut p = Pair::new(delay);
            p.games[0].boss_beaten = true;
            for g in &mut p.games {
                (g.asking, g.ask_id) = (1, 1);
            }
            p.steps(delay + 1);
            let first = p.ask(1, 1);
            if first == Answer::Join {
                assert_eq!(p.ask(1, 2), Answer::Go, "delay {delay}");
            } else {
                assert_eq!(first, Answer::Go, "delay {delay}");
            }
            p.settle();
            assert!(!p.games[1].on.expect("a run of their own").joined);
        }
    }

    #[test]
    fn a_partner_just_walked_in_is_waited_for_not_passed_by() {
        // their game says "inside" some frames before its run is on (a fade, a scene at the door)
        for late in [0, 1, 10, 40] {
            let mut p = Pair::new(3);
            p.games[0].busy = true;
            assert_eq!(p.ask(0, 1), Answer::Go);
            p.settle();
            (p.games[1].asking, p.games[1].ask_id) = (1, 9);
            p.steps(late);
            assert!(!p.games[1].inside);
            p.games[0].busy = false;
            let mut got = Answer::Wait;
            for _ in 0..50 {
                if got == Answer::Wait {
                    got = p.step()[1];
                }
            }
            assert_eq!(got, Answer::Join, "late {late}");
        }
    }

    #[test]
    fn a_win_and_a_blackout_leave_each_their_own_end() {
        for delay in DELAYS {
            for apart in 0..20 {
                for winner in 0..2 {
                    // won first: the other can still lose, and the winner isn't put out by it
                    let mut p = Pair::sharing(delay, 0);
                    p.games[winner].boss_beaten = true;
                    p.steps(apart + 1);
                    p.games[1 - winner].black_out();
                    p.settle();
                    assert_eq!(p.games[winner].ends, ["cleared"]);
                    assert!(p.games[winner].inside);
                    assert_eq!(p.games[1 - winner].ends, ["blackout"]);
                    // the other way round: beaten while the news of the blackout is on its way
                    let mut p = Pair::sharing(delay, 0);
                    p.games[winner].busy = true;
                    p.games[1 - winner].black_out();
                    p.steps(apart);
                    p.games[winner].boss_beaten = true;
                    p.games[winner].busy = false;
                    p.settle();
                    assert_eq!(p.games[winner].ends, ["cleared"]);
                    assert_eq!(p.games[1 - winner].ends, ["blackout"]);
                }
            }
        }
    }

    #[test]
    fn joining_while_the_partner_blacks_out() {
        for delay in DELAYS {
            for apart in 0..40 {
                let mut p = Pair::new(delay);
                p.ask(0, 1);
                p.settle();
                assert_eq!(p.ask(1, 1), Answer::Join);
                (p.games[1].asking, p.games[1].ask_id) = (2, 9);
                p.steps(apart);
                p.games[0].black_out();
                p.steps(200);
                // in time: the run they were asked about. Too late: one of their own
                let g = &p.games[1];
                assert!(g.on.is_some() && g.ends.is_empty(), "delay {delay}, apart {apart}: {:?}", g.ends);
            }
        }
    }

    #[test]
    fn walking_out_ends_only_ones_own_part_and_the_way_back_leads_into_the_same_run() {
        for delay in DELAYS {
            for walker in 0..2 {
                let mut p = Pair::sharing(delay, 0);
                p.games[0].reached[0] = true;
                p.settle();
                let run = p.games[1 - walker].on.unwrap();
                p.games[walker].inside = false;
                p.settle();
                assert_eq!(p.games[walker].ends, ["walked out"]);
                assert!(p.games[1 - walker].ends.is_empty());
                assert_eq!(p.ask(walker, 1), Answer::Join);
                assert_eq!(p.ask(walker, 2), Answer::Go);
                p.settle();
                p.assert_one_run();
                assert_eq!(p.games[walker].on.unwrap().run, run.run);
                assert_eq!(p.games[walker].on.unwrap().rolls, run.rolls);
            }
        }
    }

    #[test]
    fn stepping_straight_back_in_joins_the_partners_run_without_a_question() {
        for delay in DELAYS {
            for walker in 0..2 {
                for stands in [0, 1, 200] {
                    for rolled in [true, false] {
                        let mut p = Pair::sharing(delay, 0);
                        p.games[0].reached[0] = rolled;
                        p.settle();
                        let run = p.games[1 - walker].on.unwrap();
                        p.games[walker].walk_out();
                        p.steps(1 + stands);
                        assert_eq!(p.games[walker].ends, ["walked out"]);
                        assert_eq!(p.ask(walker, 1), Answer::Go);
                        p.settle();
                        p.assert_one_run();
                        let on = p.games[walker].on.unwrap();
                        assert_eq!((on.run, on.joined, on.rolls), (run.run, true, run.rolls));
                        assert!(!p.runs[0].apart(1) && !p.runs[1].apart(0));
                    }
                }
            }
        }
    }

    #[test]
    fn stepping_straight_back_in_after_the_partners_run_ended_is_a_new_run() {
        for delay in DELAYS {
            for ended in ["won", "walked off", "blacked out"] {
                let mut p = Pair::sharing(delay, 0);
                let first = p.games[1].on.unwrap().run;
                p.games[1].walk_out();
                p.settle();
                match ended {
                    "won" => p.games[0].boss_beaten = true,
                    "walked off" => p.games[0].inside = false,
                    _ => p.games[0].black_out(),
                }
                p.settle();
                assert_eq!(p.ask(1, 1), Answer::Go);
                p.settle();
                let on = p.games[1].on.expect("a run of their own");
                assert!(!on.joined && on.run != first, "delay {delay}, {ended}");
            }
        }
    }

    #[test]
    fn a_cut_between_the_yes_and_the_first_step_inside_keeps_the_join() {
        let mut p = Pair::new(3);
        assert_eq!(p.ask(0, 1), Answer::Go);
        p.settle();
        assert_eq!(p.ask(1, 1), Answer::Join);
        p.games[1].busy = true; // the fade: no field step yet
        assert_eq!(p.ask(1, 2), Answer::Go);
        p.disconnect();
        p.settle();
        p.games[1].busy = false;
        p.settle();
        p.connect();
        p.settle();
        p.assert_one_run();
    }

    #[test]
    fn a_partner_who_comes_back_catches_up() {
        for gone in 0..2 {
            // in the same run: nothing happens, and the roll drawn meanwhile arrives
            let mut p = Pair::sharing(3, 0);
            p.disconnect();
            p.games[gone].reached[0] = true;
            p.settle();
            p.connect();
            p.settle();
            p.assert_one_run();
            assert!(p.games[1 - gone].on.unwrap().rolls[0].is_some());
            assert!(!p.runs[0].apart(1) && !p.runs[1].apart(0));
            // one blacks out and goes in again meanwhile, on a new run: two runs side by side, each
            // keeps its own, and they fight apart
            p.disconnect();
            p.games[1 - gone].black_out();
            p.games[1 - gone].inside = true;
            p.settle();
            p.connect();
            p.settle();
            assert_ne!(p.games[0].on.unwrap().run, p.games[1].on.unwrap().run);
            assert!(p.runs[0].apart(1) && p.runs[1].apart(0));
            assert!(p.games[gone].ends.is_empty());
            // until one leaves and joins the other
            p.games[gone].inside = false;
            p.settle();
            assert_eq!(p.ask(gone, 1), Answer::Join);
            assert_eq!(p.ask(gone, 2), Answer::Go);
            p.settle();
            p.assert_one_run();
            assert!(!p.runs[0].apart(1) && !p.runs[1].apart(0));
        }
    }

    #[test]
    fn copied_saves_do_not_share_by_accident() {
        // the same trainer number and run number, both inside when the room meets
        let mut p = Pair::new(3);
        p.games[1].owner = 100;
        p.disconnect();
        p.games[0].inside = true;
        p.games[1].inside = true;
        p.settle();
        p.connect();
        p.settle();
        assert_eq!(p.games[0].on.unwrap().run, p.games[1].on.unwrap().run);
        assert!(p.runs[0].apart(1) && p.runs[1].apart(0));
    }

    #[test]
    fn a_run_begun_after_a_lost_record_is_not_the_partners_old_one() {
        // the first player's record is lost with the partner still inside. Their next run starts
        // where they stand, and the game goes on counting from its own save (run.cpp rule 10):
        // counted from 1 again it would be named as the run the partner is still in
        for delay in DELAYS {
            let mut p = Pair::sharing(delay, 0);
            p.disconnect();
            p.games[0].on = None;
            p.runs[0] = SharedRun::default();
            p.settle();
            p.connect();
            p.settle();
            assert_ne!(p.games[0].on.unwrap().run, p.games[1].on.unwrap().run);
            assert!(p.runs[0].apart(1), "delay {delay}");
        }
    }

    #[test]
    fn a_helper_gets_the_partners_roll_for_their_battles() {
        let mut p = Pair::new(3);
        p.games[1].boss_beaten = true; // cleared it earlier: no run of their own
        p.ask(0, 1);
        p.settle();
        assert_eq!(p.ask(1, 1), Answer::Join);
        assert_eq!(p.ask(1, 2), Answer::Go);
        p.settle();
        assert_eq!(p.games[1].orders.helping, Some((WOODS, Rolls::default())));
        p.games[0].reached[0] = true;
        p.settle();
        assert_eq!(p.games[1].orders.helping, Some((WOODS, p.games[0].on.unwrap().rolls)));
        assert!(p.games[1].on.is_none());
        // the partner leaves: nothing to help with
        p.games[0].inside = false;
        p.settle();
        assert_eq!(p.games[1].orders.helping, None);
    }

    #[test]
    fn a_partner_without_runs_is_kept_out_as_before() {
        for old in 0..2 {
            let mut p = Pair::new(3);
            p.disconnect();
            p.games[old].old = true;
            p.connect();
            p.ask(old, 1);
            p.settle();
            assert_eq!(p.ask(1 - old, 1), Answer::Refused);
            p.games[old].inside = false;
            p.settle();
            assert_eq!(p.ask(1 - old, 1), Answer::Go);
            p.settle();
            assert_eq!(p.ask(old, 1), Answer::Refused);
            // and the old game never got a message it doesn't know
            for _ in 0..100 {
                p.step();
                assert!(!p.wire[old].iter().any(|(m, _)| matches!(m, OnTheWire::Run(_))));
            }
        }
    }

    #[test]
    fn two_rolls_that_differ_settle_on_the_first_players() {
        for first in 0..2 {
            let mut p = Pair::sharing(3, first);
            p.games[first].on.as_mut().unwrap().rolls[1] = Some([1, 0, 0, 0]);
            p.games[1 - first].on.as_mut().unwrap().rolls[1] = Some([2, 0, 0, 0]);
            p.settle();
            for g in &p.games {
                assert_eq!(g.on.unwrap().rolls, [None, Some([1, 0, 0, 0]), None]);
            }
        }
    }
}
