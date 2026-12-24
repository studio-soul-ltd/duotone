//! The **Foe AI**: what every trainer and wild Pokémon chooses on the engine
//! (docs/BATTLE_ENGINE.md "Engine 6: Foe AI (first levels)"; words in GLOSSARY.md).
//!
//! Each foe plays at an **AI level** ([`Level`]):
//!
//! | level  | how it plays |
//! |--------|--------------|
//! | Wild   | at random (the host keeps battler's `randomall`) |
//! | Route  | rules of thumb on what it can see: a strong move (expected damage), super effective first, no wasted turns (no status into a statused foe, no setting up when about to faint), the weaker / more dangerous foe as the target in doubles, never switches out |
//! | Gym    | plays one turn ahead: each of its joint choices against a few likely replies, on fair copies of the battle ([`view::fair_copy`]), scored the way its archetype wants ([`Archetype`]); so it uses its partner (Helping Hand, Follow Me, Protect + attack, spread moves that spare it) because those score well; Mega Evolves when it can |
//! | Leader | Gym + switching out of a bad matchup (until Foresight's 2-turn search takes over: docs/FORESIGHT.md) |
//!
//! **Fair:** the AI only ever reads a fair copy: the other side's unseen moves, item, ability,
//! EVs and nature are guesses there, its random numbers are new, and the host asks the AI
//! before it gives the engine the player's choice for the turn (`view.rs` explains each).
//!
//! **Time:** a Gym / Leader decision stops looking at more choices when its budget is used
//! ([`AiConfig::budget`]: 200 ms / 300 ms by default; a phone is about the Mac's speed, see
//! docs/BATTLE_ENGINE.md "On the phone") and plays the best found so far. The choices are
//! looked at best-first (by the Route rules), so a short budget still plays sensibly.

pub mod seen;
pub mod view;

use std::time::{Duration, Instant};

use anyhow::Result;
use battler::{MoveCategory, MoveTarget, Type};
use serde::{Deserialize, Serialize};

use crate::Battle;
use seen::Seen;
use view::{MonView, MoveInfo, State};

/// How well a foe plays (GLOSSARY.md "AI level").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Wild,
    Route,
    Gym,
    Leader,
}

impl Level {
    /// "wild", "route", "gym", "leader" (any case).
    pub fn parse(text: &str) -> Option<Level> {
        match text.to_ascii_lowercase().as_str() {
            "wild" => Some(Level::Wild),
            "route" => Some(Level::Route),
            "gym" => Some(Level::Gym),
            "leader" => Some(Level::Leader),
            _ => None,
        }
    }

    /// One level up (the game's Challenge Mode): Route → Gym → Leader. Wild stays wild.
    pub fn harder(self) -> Level {
        match self {
            Level::Wild => Level::Wild,
            Level::Route => Level::Gym,
            Level::Gym | Level::Leader => Level::Leader,
        }
    }
}

/// The team style a Gym plays (src/vgc/teams.json `archetypes`): it changes what a good turn
/// is worth ([`Weights`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Archetype {
    #[default]
    Balance,
    Setup,
    HyperOffense,
    Redirect,
    Stall,
    FakeOut,
    GoodStuff,
    Rain,
    Sun,
    Sand,
    Hail,
    TrickRoom,
    Tailwind,
}

impl Archetype {
    /// teams.json's name ("hyper_offense") → the archetype; unknown names = Balance.
    pub fn parse(text: &str) -> Archetype {
        serde_json::from_value(serde_json::Value::String(text.to_owned())).unwrap_or_default()
    }

    fn weights(self) -> Weights {
        let mut w = Weights::default();
        match self {
            Archetype::Balance | Archetype::GoodStuff => {}
            Archetype::Setup => w.boost = 2.2,
            Archetype::HyperOffense => {
                w.theirs = 1.3;
                w.ours = 0.8;
            }
            Archetype::Redirect => w.ours = 1.25,
            Archetype::Stall => {
                w.status = 2.0;
                w.ours = 1.3;
            }
            Archetype::FakeOut => w.theirs = 1.1,
            Archetype::Rain => w.weather = Some("rainweather"),
            Archetype::Sun => w.weather = Some("harshsunlight"),
            Archetype::Sand => w.weather = Some("sandstormweather"),
            Archetype::Hail => w.weather = Some("hailweather"),
            Archetype::TrickRoom => w.trick_room = 0.6,
            Archetype::Tailwind => w.tailwind = 0.5,
        }
        w
    }
}

/// What a battle position is worth to the AI ([`evaluate`]).
#[derive(Debug, Clone)]
struct Weights {
    /// The AI's own Pokémon's HP / staying alive.
    ours: f32,
    /// The other side's HP / fainting.
    theirs: f32,
    /// Stat stages.
    boost: f32,
    /// Status on the other side (and on ours).
    status: f32,
    /// The weather the team wants.
    weather: Option<&'static str>,
    trick_room: f32,
    tailwind: f32,
}

impl Default for Weights {
    fn default() -> Self {
        Weights {
            ours: 1.0,
            theirs: 1.0,
            boost: 1.0,
            status: 1.0,
            weather: None,
            trick_room: 0.0,
            tailwind: 0.2,
        }
    }
}

/// How one foe's AI is set up for a battle.
#[derive(Debug, Clone)]
pub struct AiConfig {
    pub level: Level,
    pub archetype: Archetype,
    /// The time a Gym / Leader decision may take (it plays the best found when it's up).
    pub budget: Duration,
    /// The AI's own random seed (its guesses, its random replies, its copies' dice).
    pub seed: u64,
    /// For repeatable runs away from the game (the difficulty check, `examples/difficulty.rs`):
    /// a Gym / Leader decision looks at this many joint choices and ignores the clock, so the
    /// same seed gives the same battle on any computer, however busy. `None` (the game) = stop
    /// when the budget is used.
    pub max_choices: Option<usize>,
    /// The Pokémon it always brings and leads with at Team preview, as its place in the party
    /// (0 = first), whatever the other side shows: a trainer whose plan hangs on it. `None` =
    /// choose freely. Only in a double battle ([`FoeAi::team_pick`]).
    pub leads_with: Option<usize>,
}

impl AiConfig {
    pub fn new(level: Level, archetype: Archetype, seed: u64) -> Self {
        let budget = match level {
            Level::Leader => Duration::from_millis(300),
            _ => Duration::from_millis(200),
        };
        AiConfig { level, archetype, budget, seed, max_choices: None, leads_with: None }
    }
}

/// Numbers for tests and the debug log: how long decisions took.
#[derive(Debug, Clone, Default)]
pub struct AiStats {
    pub decisions: u32,
    pub total: Duration,
    pub longest: Duration,
    /// Turns played ahead on copies.
    pub simulated: u64,
}

/// A small random number generator of our own (splitmix64): the AI's dice. Rust note: the
/// engine's own generator lives inside the battle; ours must never be the battle's.
#[derive(Debug, Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }
}

/// One thing one Pokémon could do this turn.
#[derive(Debug, Clone)]
struct Opt {
    /// battler's words for it ("move 1,2", "move 0,mega", "switch 3").
    text: String,
    /// The move's index in its move list, or `None` for a switch.
    mv: Option<usize>,
    /// The target number battler takes (foes 1, 2; allies −1, −2), if any.
    target: Option<i32>,
    /// The Route rules' value for it (also the order the Gym looks at choices in).
    value: f32,
}

/// One foe's AI for one battle. (Clone: the host hands a copy to a thread that decides while
/// the player chooses, host/think.rs.)
#[derive(Clone)]
pub struct FoeAi {
    /// Notes on each decision (the joint choices looked at and their scores) when `tracing`.
    pub trace: Vec<String>,
    pub tracing: bool,
    pub config: AiConfig,
    seen: Seen,
    rng: Rng,
    pub stats: AiStats,
    weights: Weights,
}

impl FoeAi {
    pub fn new(config: AiConfig) -> Self {
        let rng = Rng(config.seed ^ 0xD0E7_0AE5);
        let weights = config.archetype.weights();
        FoeAi {
            trace: Vec::new(),
            tracing: false,
            config,
            seen: Seen::new(),
            rng,
            stats: AiStats::default(),
            weights,
        }
    }

    /// Reads the battle's new log lines (everything the battle writes, in order): what the
    /// other side has shown. The AI only keeps what the player's own screen shows too.
    pub fn observe(&mut self, lines: &[String]) {
        self.seen.observe(lines);
    }

    /// What the AI has seen so far (for tests).
    pub fn seen(&self) -> &Seen {
        &self.seen
    }

    /// The AI's choice for `me` now (a turn, or the Pokémon to send in after a faint), in
    /// battler's words, or `None` for a wild Pokémon (battler's `randomall` is the wild level)
    /// or when nothing is asked of it. `other` = the other side's player id. Call it **before**
    /// the other side's choice for this turn is given to the battle.
    pub fn choose(&mut self, battle: &Battle, me: &str, other: &str) -> Result<Option<String>> {
        if self.config.level == Level::Wild {
            return Ok(None);
        }
        let started = Instant::now();
        let Some(request) = view::request(battle, me)? else { return Ok(None) };
        let seed = self.rng.next();
        let mut base = view::fair_copy(battle, other, &self.seen, seed)?;
        let state = view::read_state(&mut base, me, other, &self.seen)?;
        let choice = match request {
            battler::Request::Turn(turn) => Some(self.turn(&mut base, &state, &turn, me, other, started)?),
            battler::Request::Switch(sw) => Some(self.replacements(&mut base, &state, &sw.needs_switch)),
            battler::Request::LearnMove(_) => Some("learnmove 4".to_owned()),
            battler::Request::TeamPreview(tp) => Some(self.team_pick(&mut base, &state, tp.max_team_size)),
            _ => None,
        };
        let took = started.elapsed();
        self.stats.decisions += 1;
        self.stats.total += took;
        self.stats.longest = self.stats.longest.max(took);
        Ok(choice)
    }

    // --- a turn ---------------------------------------------------------------------------

    fn turn(
        &mut self,
        base: &mut Battle,
        state: &State,
        request: &battler::TurnRequest,
        me: &str,
        other: &str,
        started: Instant,
    ) -> Result<String> {
        let level = self.config.level;
        // every Pokémon's options, best first by the Route rules
        let mut per_mon: Vec<Vec<Opt>> = Vec::new();
        let mut mega_used = false;
        for (place, req) in request.active.iter().enumerate() {
            let Some(mon) = state.side(0).find(|m| m.team_position == req.team_position) else {
                per_mon.push(vec![Opt { text: "move 0".to_owned(), mv: Some(0), target: None, value: 0.0 }]);
                continue;
            };
            let place = mon.active.unwrap_or(place);
            let mut opts = options(base, state, 0, mon, place, req, level >= Level::Leader);
            if req.can_mega_evolve && !mega_used {
                mega_used = true;
                for o in opts.iter_mut().filter(|o| o.mv.is_some()) {
                    o.text += ",mega";
                }
            }
            opts.sort_by(|a, b| b.value.total_cmp(&a.value));
            per_mon.push(opts);
        }
        let choice = match level {
            Level::Wild | Level::Route => self.route_pick(state, &per_mon),
            Level::Gym | Level::Leader => self.search(base, state, &per_mon, me, other, started)?,
        };
        Ok(choice.join(";"))
    }

    /// Route: each Pokémon's best option by the rules of thumb; in doubles the second doesn't
    /// pile onto a foe the first is about to knock out; near-equal options are picked between
    /// at random (so it isn't predictable to the turn).
    fn route_pick(&mut self, state: &State, per_mon: &[Vec<Opt>]) -> Vec<String> {
        let mut out = Vec::new();
        let mut doomed: Vec<i32> = Vec::new();
        for opts in per_mon {
            let mut scored: Vec<(f32, &Opt)> = opts
                .iter()
                .map(|o| {
                    let pile = o.target.is_some_and(|t| doomed.contains(&t));
                    (if pile { o.value * 0.35 } else { o.value }, o)
                })
                .collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            let Some(best) = scored.first().map(|s| s.0) else {
                out.push("move 0".to_owned());
                continue;
            };
            // within 7% of the best; `best - |best| × 0.07`, not `best × 0.93`: when every option
            // is worth less than nothing (all wasted turns) the latter is above the best and left
            // nothing to pick (an index panic, found by the difficulty check)
            let floor = best - best.abs() * 0.07;
            let close: Vec<&Opt> = scored.iter().filter(|s| s.0 >= floor).map(|s| s.1).collect();
            let pick = close[self.rng.below(close.len())];
            // a likely knock-out: the partner looks elsewhere
            if pick.value >= 1.0
                && let Some(t) = pick.target
            {
                doomed.push(t);
            }
            out.push(pick.text.clone());
        }
        let _ = state;
        out
    }

    /// Gym / Leader: one turn ahead. Every joint choice (the best few options of each Pokémon)
    /// is played on fair copies against a few likely replies of the other side; the best
    /// average score wins.
    fn search(
        &mut self,
        base: &mut Battle,
        state: &State,
        per_mon: &[Vec<Opt>],
        me: &str,
        other: &str,
        started: Instant,
    ) -> Result<Vec<String>> {
        let width = if per_mon.len() > 1 { 4 } else { 6 };
        let tops: Vec<Vec<Opt>> = per_mon.iter().map(|o| o.iter().take(width).cloned().collect()).collect();
        // the joint choices, best-first by the sum of the Route values
        let mut joints: Vec<(f32, Vec<&Opt>)> = vec![(0.0, Vec::new())];
        for opts in &tops {
            let mut next = Vec::new();
            for (v, j) in &joints {
                for o in opts {
                    let mut j2 = j.clone();
                    j2.push(o);
                    next.push((v + o.value, j2));
                }
            }
            joints = next;
        }
        joints.sort_by(|a, b| b.0.total_cmp(&a.0));
        // the other side's likely replies
        let replies = self.replies(base, state, other)?;
        if self.tracing {
            self.trace.push(format!("turn {}: replies {replies:?}", state.turn));
        }
        let seeds: Vec<u64> = (0..replies.len()).map(|_| self.rng.next()).collect();
        let worst_share = if self.config.level >= Level::Leader { 0.3 } else { 0.15 };
        let mut best: Option<(f32, Vec<String>)> = None;
        for (looked, (_, joint)) in joints.iter().enumerate() {
            let done = match self.config.max_choices {
                Some(n) => looked >= n,
                None => started.elapsed() >= self.config.budget,
            };
            if best.is_some() && done {
                break;
            }
            let texts: Vec<String> = joint.iter().map(|o| o.text.clone()).collect();
            let mine = texts.join(";");
            let mut total = 0.0;
            let mut weight = 0.0;
            let mut worst = f32::INFINITY;
            for ((reply, w), seed) in replies.iter().zip(&seeds) {
                let Some(score) = self.play_ahead(base, me, other, &mine, reply, *seed)? else { continue };
                total += score * w;
                weight += w;
                worst = worst.min(score);
            }
            if weight == 0.0 {
                continue; // the engine refused this joint choice (two Pokémon switching to the same one)
            }
            let score = (total / weight) * (1.0 - worst_share) + worst * worst_share;
            if self.tracing {
                let route: f32 = joint.iter().map(|o| o.value).sum();
                self.trace.push(format!("  {mine}: {score:.3} (route {route:.2})"));
            }
            if best.as_ref().is_none_or(|(b, _)| score > *b) {
                best = Some((score, texts));
            }
        }
        Ok(match best {
            Some((_, texts)) => texts,
            None => self.route_pick(state, per_mon),
        })
    }

    /// A few likely replies of the other side, with how likely the AI thinks each is: its best
    /// move by the rules, its second best, and for a Leader something at random too.
    /// Built from the fair copy, so from its seen moves and guesses only.
    fn replies(&mut self, base: &mut Battle, state: &State, other: &str) -> Result<Vec<(String, f32)>> {
        let Some(battler::Request::Turn(turn)) = view::request(base, other)? else {
            return Ok(vec![("randomall".to_owned(), 1.0)]);
        };
        let mut per_mon = Vec::new();
        for (place, req) in turn.active.iter().enumerate() {
            let Some(mon) = state.side(1).find(|m| m.team_position == req.team_position) else { continue };
            let place = mon.active.unwrap_or(place);
            let mut opts = options(base, state, 1, mon, place, req, false);
            opts.sort_by(|a, b| b.value.total_cmp(&a.value));
            per_mon.push(opts);
        }
        if per_mon.is_empty() {
            return Ok(vec![("randomall".to_owned(), 1.0)]);
        }
        let pick = |k: usize| {
            per_mon.iter().map(|o| o[k.min(o.len() - 1)].text.clone()).collect::<Vec<_>>().join(";")
        };
        let random: String =
            per_mon.iter().map(|o| o[self.rng.below(o.len())].text.clone()).collect::<Vec<_>>().join(";");
        let mut out = vec![(pick(0), 0.65), (pick(1), 0.35)];
        if self.config.level >= Level::Leader {
            out.push((random, 0.2)); // a Leader also checks against a surprise
        }
        // the same reply twice counts once (with both weights)
        let mut merged: Vec<(String, f32)> = Vec::new();
        for (r, w) in out.drain(..) {
            match merged.iter_mut().find(|(m, _)| *m == r) {
                Some(m) => m.1 += w,
                None => merged.push((r, w)),
            }
        }
        Ok(merged)
    }

    /// Plays one turn on a copy of the fair copy (new dice) and scores the result, or `None`
    /// when the engine refuses one of the choices.
    fn play_ahead(
        &mut self,
        base: &Battle,
        me: &str,
        other: &str,
        mine: &str,
        theirs: &str,
        seed: u64,
    ) -> Result<Option<f32>> {
        let mut copy = base.try_clone()?;
        let _ = seed;
        view::likely_dice(&mut copy);
        if copy.choose(other, theirs).is_err() && copy.choose(other, "randomall").is_err() {
            return Ok(None);
        }
        if let Err(e) = copy.choose(me, mine) {
            if self.tracing {
                self.trace.push(format!("  refused {mine}: {e:#}"));
            }
            return Ok(None);
        }
        self.stats.simulated += 1;
        let after = view::read_state(&mut copy, me, other, &self.seen)?;
        // what each side could do on the next turn (a cheap look one turn further): the share of
        // the other side's remaining HP its Pokémon out could take
        let reach = |copy: &mut Battle, side: usize| -> f32 {
            after
                .active(side)
                .map(|m| {
                    after
                        .active(1 - side)
                        .filter(|t| t.seen)
                        .map(|t| {
                            (best_hit(copy, &after, m, t) * f32::from(t.max_hp) / f32::from(t.hp.max(1)))
                                .min(1.0)
                        })
                        .fold(0.0, f32::max)
                })
                .sum()
        };
        let next = reach(&mut copy, 0) - reach(&mut copy, 1);
        Ok(Some(evaluate(&after, &self.weights) + 0.3 * next))
    }

    // --- sending in a Pokémon after a faint ----------------------------------------------------

    /// The Pokémon to send in for each empty place: the one with the best matchup against the
    /// other side's Pokémon on the field (what it can do to them minus what they can do to it).
    /// **Pick four** at **Team preview** (GLOSSARY.md): which of its Pokémon to bring, the
    /// leads first, as battler's `team a b c d`. Fair: it is called on the fair copy, where the
    /// other side's Pokémon are only what the preview shows (species, level, so their types),
    /// with guessed moves, no item, the species' first ability; the player's picks aren't made
    /// yet (the host asks the AI first).
    ///
    /// Each of its Pokémon is scored against the other side's whole team: on average how hard its
    /// best move hits them (share of HP, at most 1) minus how hard theirs hit it, so a Pokémon
    /// the preview shows to be badly placed stays home. The best `max` come; the leads are the
    /// two (one in singles) with the best score plus a lead bonus for what works on turn one
    /// (Fake Out, Intimidate, Tailwind / Trick Room, Follow Me / Rage Powder, weather abilities).
    /// A little noise (≤ 0.04) keeps it from always bringing the same four.
    ///
    /// [`AiConfig::leads_with`] comes first of all, in a double battle; the rules above choose the
    /// others. In a single battle it stands for nothing: there's no partner to lead beside.
    fn team_pick(&mut self, base: &mut Battle, state: &State, max: Option<usize>) -> String {
        let mine: Vec<&MonView> = state.side(0).collect();
        let theirs: Vec<&MonView> = state.side(1).collect();
        let max = max.unwrap_or(mine.len()).min(mine.len());
        // Rust note: `collect` into a Vec of tuples; `as f32` turns a count into a decimal.
        let mut scored: Vec<(f32, f32, usize)> = Vec::new(); // (score, lead score, team position)
        for m in &mine {
            let mut sum = 0.0;
            for t in &theirs {
                let give = best_hit(base, state, m, t).min(1.0);
                let take = best_hit(base, state, t, m).min(1.0);
                sum += give - take;
            }
            let score = sum / theirs.len().max(1) as f32 + 0.04 * (self.rng.below(1000) as f32 / 1000.0);
            scored.push((score, score + lead_bonus(m), m.team_position));
        }
        let always = self.config.leads_with.filter(|_| state.places > 1);
        // the ones it brings: the one it always leads with, then the best by score
        // Rust note: tuples compare left to right and `false` sorts before `true`, so
        // "isn't the one" puts the one first.
        scored.sort_by(|a, b| (Some(a.2) != always).cmp(&(Some(b.2) != always)).then(b.0.total_cmp(&a.0)));
        scored.truncate(max);
        // the leads first (best lead score), then the rest by score
        let leads = state.places.min(scored.len());
        let mut by_lead = scored.clone();
        by_lead.sort_by(|a, b| (Some(a.2) != always).cmp(&(Some(b.2) != always)).then(b.1.total_cmp(&a.1)));
        let mut order: Vec<usize> = by_lead.iter().take(leads).map(|s| s.2).collect();
        for s in &scored {
            if !order.contains(&s.2) {
                order.push(s.2);
            }
        }
        let words: Vec<String> = order.iter().map(std::string::ToString::to_string).collect();
        format!("team {}", words.join(" "))
    }

    fn replacements(&mut self, base: &mut Battle, state: &State, needs: &[usize]) -> String {
        let mut taken: Vec<usize> = Vec::new();
        let mut out = Vec::new();
        for _ in needs {
            let bench: Vec<&MonView> = state
                .side(0)
                .filter(|m| m.active.is_none() && !m.fainted() && !taken.contains(&m.team_position))
                .collect();
            let best = bench
                .iter()
                .map(|m| (matchup(base, state, m), m.team_position))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            match best {
                Some((_, pos)) => {
                    taken.push(pos);
                    out.push(format!("switch {pos}"));
                }
                None => out.push("pass".to_owned()),
            }
        }
        out.join(";")
    }
}

// --- the rules of thumb (also the Gym's first guess at what's good) ------------------------------

/// What a Pokémon does well on the first turn out, for choosing leads at Team preview.
fn lead_bonus(mon: &MonView) -> f32 {
    let mut bonus = 0.0;
    for mv in &mon.moves {
        bonus += match mv.id.as_str() {
            "fakeout" => 0.3,
            "tailwind" | "trickroom" => 0.25,
            "followme" | "ragepowder" => 0.2,
            _ => 0.0,
        };
    }
    bonus
        + match mon.ability.as_str() {
            "intimidate" => 0.3,
            "drizzle" | "drought" | "sandstream" | "snowwarning" => 0.3,
            _ => 0.0,
        }
}

/// Stat stage → multiplier (+1 = 1.5×, −1 = 2/3×).
fn stage(n: i8) -> f32 {
    let n = n.clamp(-6, 6) as f32;
    if n >= 0.0 { (2.0 + n) / 2.0 } else { 2.0 / (2.0 - n) }
}

/// The ability immunities the AI knows (on the defender's ability as it sees it).
fn ability_blocks(ability: &str, typ: Type) -> bool {
    matches!(
        (ability, typ),
        ("levitate", Type::Ground)
            | ("flashfire", Type::Fire)
            | ("waterabsorb" | "stormdrain" | "dryskin", Type::Water)
            | ("voltabsorb" | "lightningrod" | "motordrive", Type::Electric)
            | ("sapsipper", Type::Grass)
    )
}

/// The damage `mv` from `att` is expected to do to `def` (HP), with `hits` targets at once:
/// Gen 5's damage formula with the average roll, STAB, the type chart, stat stages, burn,
/// weather, the accuracy. Cheap (no copy of the battle); abilities and items mostly left out.
fn damage(
    battle: &mut Battle,
    state: &State,
    att: &MonView,
    mv: &MoveInfo,
    def: &MonView,
    hits: usize,
) -> f32 {
    if !mv.damaging() || def.fainted() {
        return 0.0;
    }
    if ability_blocks(&def.ability, mv.typ) {
        return 0.0;
    }
    let eff = view::effectiveness(battle, mv.typ, &def.types);
    if eff == 0.0 {
        return 0.0;
    }
    if matches!(mv.id.as_str(), "seismictoss" | "nightshade") {
        return f32::from(att.level) * mv.accuracy;
    }
    if let Some(d) = mv.fixed_damage {
        return f32::from(d) * mv.accuracy;
    }
    let power = if mv.power == 0 { 60.0 } else { mv.power as f32 };
    let (a, d) = match mv.category {
        MoveCategory::Physical => (
            f32::from(att.stats.atk) * stage(att.boosts.atk),
            f32::from(def.stats.def) * stage(def.boosts.def),
        ),
        _ => (
            f32::from(att.stats.spa) * stage(att.boosts.spa),
            f32::from(def.stats.spd) * stage(def.boosts.spd),
        ),
    };
    let level = f32::from(att.level);
    let mut dmg = ((2.0 * level / 5.0 + 2.0) * power * a / d.max(1.0)) / 50.0 + 2.0;
    if att.types.contains(&mv.typ) {
        dmg *= if att.ability == "adaptability" { 2.0 } else { 1.5 };
    }
    dmg *= eff;
    match (state.weather.as_deref(), mv.typ) {
        (Some("rainweather"), Type::Water) | (Some("harshsunlight"), Type::Fire) => dmg *= 1.5,
        (Some("rainweather"), Type::Fire) | (Some("harshsunlight"), Type::Water) => dmg *= 0.5,
        _ => {}
    }
    if att.status.as_deref() == Some("brn") && mv.category == MoveCategory::Physical && att.ability != "guts"
    {
        dmg *= 0.5;
    }
    if hits > 1 {
        dmg *= 0.75;
    }
    dmg * 0.925 * mv.accuracy
}

/// Does the move hit several Pokémon at once? Which side's?
fn spread(target: MoveTarget) -> Option<(bool, bool)> {
    // (hits the other side, hits the user's partner)
    match target {
        MoveTarget::AllAdjacentFoes => Some((true, false)),
        MoveTarget::AllAdjacent => Some((true, true)),
        _ => None,
    }
}

/// The most damage (share of HP) any of `att`'s moves can do to `def`.
fn best_hit(battle: &mut Battle, state: &State, att: &MonView, def: &MonView) -> f32 {
    att.moves
        .iter()
        .filter(|m| m.pp > 0 && !m.disabled)
        .map(|m| damage(battle, state, att, m, def, 1) / f32::from(def.max_hp.max(1)))
        .fold(0.0, f32::max)
}

/// How good `mon` coming in now would be: its best hit on the other side's Pokémon out, minus
/// theirs on it, plus its HP.
fn matchup(battle: &mut Battle, state: &State, mon: &MonView) -> f32 {
    let foes: Vec<&MonView> = state.active(1 - mon.side).collect();
    let mut give: f32 = 0.0;
    let mut take: f32 = 0.0;
    for f in &foes {
        give = give.max(best_hit(battle, state, mon, f).min(1.0));
        take = take.max(best_hit(battle, state, f, mon).min(1.0));
    }
    give - take + 0.5 * mon.hp_frac()
}

/// The Route rules' value of one option of `mon` (on `side`) at `place`. About 1.0 = a
/// knock-out; damage counts as the share of the target's *remaining* HP it takes (so weaker
/// foes come first); status, set-up, healing and Protect each have their own rule.
fn move_value(
    battle: &mut Battle,
    state: &State,
    mon: &MonView,
    mv: &MoveInfo,
    target: Option<&MonView>,
) -> f32 {
    let foes: Vec<&MonView> = state.active(1 - mon.side).collect();
    let ally: Option<&MonView> = state.active(mon.side).find(|m| m.handle != mon.handle);
    if mv.damaging() {
        let hit = |battle: &mut Battle, def: &MonView, hits: usize| -> f32 {
            let d = damage(battle, state, mon, mv, def, hits);
            let left = f32::from(def.hp.max(1));
            let share = (d / left).min(1.0);
            // a knock-out is worth more than its HP; a bigger threat (it hits us harder) too
            let ko = if d >= left { 0.35 } else { 0.0 };
            let threat = 0.15 * foes_threat(battle, state, def);
            share + ko + threat
        };
        let mut v = match (spread(mv.target), target) {
            (Some((foes_too, ally_too)), _) => {
                let hits = foes.len() + usize::from(ally_too && ally.is_some());
                let mut v: f32 = if foes_too { foes.iter().map(|f| hit(battle, f, hits)).sum() } else { 0.0 };
                if ally_too && let Some(a) = ally {
                    // hitting the partner costs (unless it's immune, like Levitate under Earthquake)
                    v -= 1.3 * damage(battle, state, mon, mv, a, hits) / f32::from(a.max_hp.max(1));
                }
                v
            }
            (None, Some(t)) if t.side != mon.side => hit(battle, t, 1),
            (None, Some(_)) => -1.0, // never attack its own partner
            (None, None) => foes.first().map_or(0.0, |f| hit(battle, f, 1)),
        };
        if mv.id == "fakeout" {
            v = if mon.active_turns <= 1 { v + 0.45 } else { -1.0 };
        }
        if mv.priority > 0 {
            v += 0.05;
        }
        if mv.drain > 0.0 && mon.hp_frac() < 0.6 {
            v += 0.1;
        }
        return v;
    }
    // --- status moves ---
    let hp = mon.hp_frac();
    let threatened = foes.iter().map(|f| best_hit(battle, state, f, mon)).fold(0.0, f32::max) >= hp;
    match mv.id.as_str() {
        "protect" | "detect" | "kingsshield" | "spikyshield" | "banefulbunker" => {
            // Protect pays when something big is coming its way and it wasn't used last turn
            let used = mon.volatiles.iter().any(|v| v == "stall" || v == "protect");
            return if used {
                -0.5
            } else if threatened {
                0.4
            } else {
                0.05
            };
        }
        "followme" | "ragepowder" => {
            let partner_in_danger =
                ally.is_some_and(|a| foes.iter().any(|f| best_hit(battle, state, f, a) >= a.hp_frac()));
            return if ally.is_none() {
                -0.5
            } else if partner_in_danger {
                0.55
            } else {
                0.15
            };
        }
        "helpinghand" => return if ally.is_some() { 0.3 } else { -0.5 },
        _ => {}
    }
    if mv.heal > 0.0 {
        return if hp < 0.5 { 0.5 } else { 0.0 };
    }
    if let Some(field) = &mv.field {
        let ours_already = state.side_conditions[mon.side].contains(field)
            || state.pseudo_weather.contains(field)
            || state.weather.as_deref() == Some(field.as_str());
        return if ours_already { -0.5 } else { 0.35 };
    }
    if mv.self_boost > 0 {
        // no setting up when it's about to go down, or when it's already high
        let high = mon.boosts.atk.max(mon.boosts.spa) >= 2;
        return if threatened || hp < 0.5 || high { 0.0 } else { 0.25 + 0.05 * mv.self_boost as f32 };
    }
    if let Some(status) = &mv.status {
        let Some(t) = target.or_else(|| foes.first().copied()) else { return 0.0 };
        if t.side == mon.side || t.status.is_some() || status_immune(battle, status, t) {
            return -0.3; // a wasted turn
        }
        let v = match status.as_str() {
            "slp" => 0.55,
            "par" => 0.35,
            "brn" => {
                if t.stats.atk >= t.stats.spa {
                    0.4
                } else {
                    0.2
                }
            }
            "tox" | "psn" => 0.3,
            _ => 0.2,
        };
        return v * mv.accuracy;
    }
    if mv.target_boost < 0 {
        return 0.12;
    }
    if mv.volatile.as_deref() == Some("confusion") {
        let t = target.or_else(|| foes.first().copied());
        return if t.is_some_and(|t| t.volatiles.iter().any(|v| v == "confusion")) { -0.3 } else { 0.2 };
    }
    0.05
}

/// How much `def` (on the other side) threatens the AI's Pokémon out: its best hit on any.
fn foes_threat(battle: &mut Battle, state: &State, def: &MonView) -> f32 {
    state.active(1 - def.side).map(|m| best_hit(battle, state, def, m)).fold(0.0, f32::max).min(1.0)
}

/// Types that a status can't touch (a Fire type isn't burnt, …).
fn status_immune(battle: &mut Battle, status: &str, t: &MonView) -> bool {
    let has = |ty: Type| t.types.contains(&ty);
    let _ = battle;
    match status {
        "brn" => has(Type::Fire),
        "par" => has(Type::Electric),
        "psn" | "tox" => has(Type::Poison) || has(Type::Steel),
        "frz" => has(Type::Ice),
        "slp" => matches!(t.ability.as_str(), "insomnia" | "vitalspirit"),
        _ => false,
    }
}

/// Every option of one Pokémon (its moves at each sensible target, and switches when
/// `switches`), each with its Route value.
fn options(
    battle: &mut Battle,
    state: &State,
    side: usize,
    mon: &MonView,
    place: usize,
    req: &battler::MonMoveRequest,
    switches: bool,
) -> Vec<Opt> {
    let doubles = state.places > 1;
    let mut out = Vec::new();
    for (k, slot) in req.moves.iter().enumerate() {
        if slot.disabled || (slot.pp == 0 && !req.locked_into_move) {
            continue;
        }
        let info = mon.moves.iter().find(|m| m.id == slot.id.as_ref()).cloned();
        let Some(info) = info else {
            out.push(Opt { text: format!("move {k}"), mv: Some(k), target: None, value: 0.0 });
            continue;
        };
        let aimed = matches!(slot.target, MoveTarget::Normal | MoveTarget::Any | MoveTarget::AdjacentFoe);
        if doubles && aimed && !req.locked_into_move {
            for foe in state.active(1 - side) {
                let Some(p) = foe.active else { continue };
                let t = p as i32 + 1;
                let v = move_value(battle, state, mon, &info, Some(foe));
                out.push(Opt { text: format!("move {k},{t}"), mv: Some(k), target: Some(t), value: v });
            }
        } else if doubles && matches!(slot.target, MoveTarget::AdjacentAlly | MoveTarget::AdjacentAllyOrUser)
        {
            let ally = state.active(side).find(|m| m.handle != mon.handle);
            let (t, who) = match ally {
                Some(a) => (-(a.active.unwrap_or(0) as i32) - 1, Some(a)),
                None => (-(place as i32) - 1, Some(mon)),
            };
            let v = move_value(battle, state, mon, &info, who);
            out.push(Opt { text: format!("move {k},{t}"), mv: Some(k), target: Some(t), value: v });
        } else {
            let v = move_value(battle, state, mon, &info, None);
            out.push(Opt { text: format!("move {k}"), mv: Some(k), target: None, value: v });
        }
        if req.locked_into_move {
            break;
        }
    }
    if out.is_empty() {
        out.push(Opt { text: "move 0".to_owned(), mv: Some(0), target: None, value: 0.0 });
    }
    if switches && !req.trapped {
        // switch out only of a bad matchup, to the best one on the bench
        let here = matchup(battle, state, mon);
        let bench = state
            .side(side)
            .filter(|m| m.active.is_none() && !m.fainted())
            .map(|m| (matchup(battle, state, m), m.team_position))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((there, pos)) = bench
            && there > here + 0.35
        {
            out.push(Opt {
                text: format!("switch {pos}"),
                mv: None,
                target: None,
                value: (there - here) * 0.6,
            });
        }
    }
    out
}

/// What a position is worth to the AI (side 0): its Pokémon's HP and health against the other
/// side's (only the ones it has seen), stat stages, status, and the field its archetype wants.
fn evaluate(state: &State, w: &Weights) -> f32 {
    let side_value = |side: usize| -> f32 {
        let mut v = 0.0;
        for m in state.side(side).filter(|m| m.seen) {
            if m.fainted() {
                continue;
            }
            v += 0.35 + m.hp_frac();
            let status = match m.status.as_deref() {
                Some("slp") => 0.3,
                Some("frz") => 0.35,
                Some("par") => 0.18,
                Some("brn") => {
                    if m.stats.atk >= m.stats.spa {
                        0.25
                    } else {
                        0.1
                    }
                }
                Some("tox") => 0.2,
                Some("psn") => 0.12,
                _ => 0.0,
            };
            v -= status * w.status;
            if m.active.is_some() {
                let b = &m.boosts;
                let attack = b.atk.max(b.spa).clamp(-6, 6) as f32;
                let rest = (b.def + b.spd).clamp(-6, 6) as f32 * 0.5 + b.spe.clamp(-6, 6) as f32 * 0.7;
                v += 0.09 * (attack + rest) * w.boost;
            }
        }
        v
    };
    let mut score = side_value(0) * w.ours - side_value(1) * w.theirs;
    if let Some(want) = w.weather
        && state.weather.as_deref() == Some(want)
    {
        score += 0.3;
    }
    if state.pseudo_weather.iter().any(|p| p == "trickroom") {
        score += w.trick_room;
    }
    if state.side_conditions[0].iter().any(|c| c == "tailwind") {
        score += w.tailwind;
    }
    if state.side_conditions[1].iter().any(|c| c == "tailwind") {
        score -= w.tailwind;
    }
    for c in ["reflect", "lightscreen"] {
        if state.side_conditions[0].iter().any(|s| s == c) {
            score += 0.12;
        }
    }
    score
}
