//! A timeline's checks ([`Timeline::problems`], [`Timeline::leave_out_of`],
//! [`Timeline::ground_problems`]): what [`Timeline::parse`] and [`crate::opening::Opening::new`]
//! refuse. Moved out of [`crate::timeline`] (which keeps the format and the sampler); the
//! figures-on-one-tile checks are in [`crate::crossings`].
//!
//! Rust note: a type's methods can be written in several `impl` blocks, in different modules of
//! the same crate: this file adds the checks to [`Timeline`]. A method without `pub` here is
//! private to this module.

use crate::cards::Card;
use crate::ground::{walkable, Ground};
use crate::people::Person;
use crate::timeline::{after_move, Action, Kind, Move, Role, Timeline, FORMAT, RUN_SPEED};
use std::collections::HashSet;

/// The last species with a cry in the game's sound data (the base game's; #650 on are silent
/// until they get one: the emulator's IronMusic plays 1-649, card 7cmj6bli).
pub const LAST_CRY: u16 = 649;

impl Timeline {
    /// Everything wrong with it that can be seen without the town, as sentences (empty = fine):
    /// times in order and inside the flight, a prologue has a choice and an opener none, the
    /// choice has a boy and a girl to pick, cards never overlap each other or the choice.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut say = |s: String| out.push(s);
        if self.format != FORMAT {
            say(format!("format {} (this reads format {FORMAT})", self.format));
        }
        if self.duration <= 0.0 {
            say("duration must be above 0".into());
        }
        if self.zones.is_empty() {
            say("no zones".into());
        }
        if self.fade_out < 0.0 {
            say("fade_out must not be below 0".into());
        }
        if let Some(s) = self.skip {
            if s < 0.0 || s > self.duration {
                say("skip must be inside the flight".into());
            }
        }
        self.camera_problems(&mut say);
        self.actor_problems(&mut say);
        self.card_problems(&mut say);
        self.music_problems(&mut say);
        self.choice_problems(&mut say);
        self.extra_problems(&mut say);
        self.effects.problems().into_iter().for_each(&mut say);
        if let Some(sc) = &self.scenery {
            sc.problems().into_iter().for_each(&mut say);
        }
        if out.is_empty() {
            crate::crossings::problems(self, &mut |s| out.push(s));
        }
        out
    }

    /// The camera's keys: at least one, the first at 0, times going up inside the flight.
    fn camera_problems(&self, say: &mut impl FnMut(String)) {
        let keys = &self.camera.keys;
        if keys.is_empty() {
            say("the camera needs at least one key".into());
        }
        if keys.first().is_some_and(|k| k.t != 0.0) {
            say("the first camera key must be at 0".into());
        }
        if keys.windows(2).any(|w| w[1].t <= w[0].t) {
            say("the camera keys' times must go up".into());
        }
        if keys.iter().any(|k| k.t < 0.0 || k.t > self.duration) {
            say("a camera key is outside the flight (0 .. duration)".into());
        }
    }

    /// The actors: ids, their moves, one boy and one girl at most, every move done by the choice.
    fn actor_problems(&self, say: &mut impl FnMut(String)) {
        let mut ids = HashSet::new();
        let last = self.choice.as_ref().map_or(self.duration, |c| c.t);
        for a in &self.actors {
            if a.id.is_empty() || !ids.insert(a.id.as_str()) {
                say(format!("actor id \"{}\" is empty or used twice", a.id));
            }
            let (done, _) = say_moves(&a.id, a.at, &a.moves, say);
            if !(0.0..=last).contains(&a.appear) {
                say(format!("{}: appear must be inside the flight (by the choice)", a.id));
            }
            if a.moves.first().is_some_and(|m| m.t < a.appear) {
                say(format!("{}: a move starts before it appears", a.id));
            }
            if let Some(leave) = a.leave {
                if !(a.appear < leave && leave <= self.duration) {
                    say(format!("{}: leave must be after it appears and by the end", a.id));
                }
                if self.choice.is_some() {
                    say(format!("{}: an actor of a timeline with a choice can't leave", a.id));
                }
                if done > leave {
                    say(format!("{}: a move is still running when it leaves", a.id));
                }
            }
            if a.moves.iter().any(|m| m.t > self.duration) {
                say(format!("{}: a move starts after the flight ends", a.id));
            }
            if let Some(ch) = &self.choice {
                if done > ch.t {
                    say(format!("{}: a move is still running at the choice (put it in `after`)", a.id));
                }
            }
            if a.perch < 0.0 {
                say(format!("{}: perch must not be below 0", a.id));
            }
            let mut tails = self.choice.iter().flat_map(|c| c.after.boy.iter().chain(&c.after.girl));
            let walks = |m: &Move| matches!(m.action, Action::Walk { .. });
            if a.perch > 0.0 && (a.moves.iter().any(walks) || tails.any(|m| m.actor == a.id && walks(&m.mv)))
            {
                say(format!("{}: an actor on a perch doesn't walk", a.id));
            }
        }
        for role in [Role::Boy, Role::Girl] {
            if self.actors.iter().filter(|a| a.role == role).count() > 1 {
                say(format!("more than one {} actor", role.name()));
            }
        }
    }

    /// The extras: a path and a pace above 0, at most [`RUN_SPEED`].
    fn extra_problems(&self, say: &mut impl FnMut(String)) {
        for (i, e) in self.extras.iter().enumerate() {
            if e.path.is_empty() || e.speed <= 0.0 || e.speed > RUN_SPEED {
                say(format!("extra {i}: needs tiles and a speed above 0, at most {RUN_SPEED}"));
            }
        }
    }

    /// The cards: each one fine, inside the flight, never two at once.
    fn card_problems(&self, say: &mut impl FnMut(String)) {
        for c in &self.cards {
            for p in c.problems() {
                say(p);
            }
            if c.end() > self.duration {
                say(format!("the {} card ends after the flight", c.kind.name()));
            }
        }
        let mut cards: Vec<&Card> = self.cards.iter().collect();
        cards.sort_by(|a, b| a.t.total_cmp(&b.t));
        if cards.windows(2).any(|w| w[1].t < w[0].end()) {
            say("two cards show at the same time".into());
        }
    }

    /// The music: in time order, `SEQ_` names inside the flight.
    fn music_problems(&self, say: &mut impl FnMut(String)) {
        if self.music.windows(2).any(|w| w[1].t < w[0].t) {
            say("the music's times must go up".into());
        }
        for m in &self.music {
            if !m.seq.starts_with("SEQ_") || m.t < 0.0 || m.t > self.duration || m.fade_in < 0.0 {
                say(format!("music \"{}\" at {}: a SEQ_ name inside the flight", m.seq, m.t));
            }
        }
        for m in &self.music_out {
            if !(m.t >= 0.0 && m.t <= self.duration && m.length >= 0.0) {
                say(format!("music_out at {}: inside the flight, for 0 s or more", m.t));
            }
        }
        for c in &self.cries {
            if !(c.t >= 0.0 && c.t <= self.duration && (1..=LAST_CRY).contains(&c.species)) {
                say(format!("cry at {}: inside the flight, species 1-{LAST_CRY} (the ones with a cry)", c.t));
            }
        }
    }

    /// The choice: a prologue has one and an opener none; it starts inside the flight with a boy
    /// and a girl to pick, no card showing and the camera at rest; its tails name actors and
    /// fit (each from where the flight left the actor).
    fn choice_problems(&self, say: &mut impl FnMut(String)) {
        let ch = match (self.kind, &self.choice) {
            (Kind::Prologue, None) => return say("a prologue needs a choice".into()),
            (Kind::Opener, Some(_)) => return say("an opener has no choice".into()),
            (Kind::Opener, None) => return,
            (Kind::Prologue, Some(ch)) => ch,
        };
        if ch.t < 0.0 || ch.t > self.duration || ch.length < 0.0 {
            say("the choice must start inside the flight".into());
        }
        for role in [Role::Boy, Role::Girl] {
            if !self.actors.iter().any(|a| a.role == role) {
                say(format!("the choice needs a {} actor", role.name()));
            }
        }
        if let Some(c) = self.cards.iter().find(|c| c.end() > ch.t) {
            say(format!("the {} card still shows when the choice starts", c.kind.name()));
        }
        if self.camera.keys.last().is_some_and(|k| k.t > ch.t) {
            say("the camera must rest (its last key) by the choice".into());
        }
        for role in [Role::Boy, Role::Girl] {
            let tail = ch.tail(role);
            for m in tail {
                if !self.actors.iter().any(|a| a.id == m.actor) {
                    say(format!("after picking the {}: no actor \"{}\"", role.name(), m.actor));
                }
                if m.mv.t > ch.length {
                    say(format!("after picking the {}: a move starts after the tail ends", role.name()));
                }
            }
            for a in &self.actors {
                let moves: Vec<Move> =
                    tail.iter().filter(|m| m.actor == a.id).map(|m| m.mv.clone()).collect();
                let who = format!("{} after the {} pick", a.id, role.name());
                if !moves.is_empty() && a.moves.iter().any(|m| matches!(m.action, Action::Fly { .. })) {
                    say(format!("{who}: it has flown away by then (nothing follows a fly)"));
                }
                say_moves(&who, a.at_the_choice(), &moves, say);
            }
        }
    }

    /// Takes the people named in `leave_out` out of `people` (a scene's, [`crate::scene::Scene`]);
    /// refuses a zone and id that isn't among them (but for an `if_there`), or one named twice
    /// (a slip in the file).
    pub fn leave_out_of(&self, people: &mut Vec<Person>) -> Result<(), String> {
        let mut named = HashSet::new();
        for r in &self.leave_out {
            if !named.insert((r.zone, r.id)) {
                return Err(format!("leave_out: zone {} id {} is named twice", r.zone, r.id));
            }
            if !r.if_there && !people.iter().any(|p| p.zone == r.zone && p.id == r.id) {
                return Err(format!("leave_out: zone {} has no person with id {}", r.zone, r.id));
            }
        }
        people.retain(|p| !self.leave_out.iter().any(|r| r.zone == p.zone && r.id == p.id));
        Ok(())
    }

    /// Where the actors stand and walk that people can't (walls, water, off the map), as
    /// sentences: needs the town ([`crate::scene::Scene`] is a [`Ground`]).
    pub fn ground_problems(&self, ground: &dyn Ground) -> Vec<String> {
        let mut out = Vec::new();
        for a in &self.actors {
            let mut bad = |x: f32, z: f32, what: &str| {
                let (tx, tz) = (x.round() as i32, z.round() as i32);
                if !walkable(ground, tx, tz) {
                    out.push(format!("{}: {what} tile ({tx}, {tz}) can't be walked on", a.id));
                }
            };
            // (one on a perch stands on a railing or a roof, not on the tile: it never walks)
            if a.perch <= 0.0 {
                bad(a.at[0], a.at[1], "stands on");
            }
            self.walked(a, &mut |x, z| bad(x, z, "walks onto"));
        }
        out
    }
}

/// Checks one actor's moves (it starts at tile `at`): times not below 0, in order, each one done
/// before the next, a fly sound and last. Returns when the last one is done and the tile it ends on (as
/// [`crate::timeline::moves_end`]).
pub(crate) fn say_moves(
    who: &str,
    at: [f32; 2],
    moves: &[Move],
    say: &mut impl FnMut(String),
) -> (f32, [f32; 2]) {
    let mut done = (0.0, at);
    let mut flown = false;
    for m in moves {
        if flown {
            say(format!("{who}: the move at {} comes after a fly (it has gone)", m.t));
        }
        if m.t < done.0 {
            say(format!("{who}: the move at {} starts before the one before it is done", m.t));
        }
        match &m.action {
            Action::Walk { path, .. }
                if path.is_empty() || !m.action.pace().is_some_and(|p| p > 0.0 && p <= RUN_SPEED) =>
            {
                say(format!(
                    "{who}: the walk at {} needs tiles and a speed above 0, at most {RUN_SPEED}",
                    m.t
                ));
            }
            Action::StepInPlace { length } if *length <= 0.0 => {
                say(format!("{who}: the step at {} needs a length", m.t));
            }
            Action::Fly { height, speed, .. } => {
                flown = true;
                if height.is_some_and(|h| h < 0.0) || speed.is_some_and(|v| v <= 0.0) {
                    say(format!("{who}: the fly at {} needs a height not below 0 and a speed above 0", m.t));
                }
            }
            _ => {}
        }
        done = after_move(done, m);
    }
    done
}
