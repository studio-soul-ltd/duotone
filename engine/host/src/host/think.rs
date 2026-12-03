//! **Thinking ahead**: the Foe AI decides on another thread while the player chooses
//! (docs/BATTLE_ENGINE.md "Engine 13: the test pass to Cheren" → "Co-op and speed").
//!
//! The glue calls [`Host::step`] on the emulator's own thread, once a frame. A Gym / Leader
//! decision may take its whole budget (200 / 300 ms, `AiConfig::budget`), and done inside
//! `step` that froze the game for 12–18 frames every turn (sprites, the panel, everything).
//! So when the host asks the clients for their choices (command 3) or for replacements
//! (command 5 / 6), it starts each foe's decision at once on a thread of its own, with an
//! exact copy of the battle ([`Battle::try_clone`]) and a copy of the foe's AI:
//!
//! ```text
//!  send command 3 ──► thread: copy.choose(foe)  (the player picks meanwhile: seconds)
//!  answers come   ──► step: thread done?  no → answer nothing yet (the relay just waits a
//!                                              frame; the game keeps drawing)
//!                                         yes → its choice, its AI back into the host
//! ```
//!
//! Nothing changes in the battle between the two (the foe's choice is asked first, before the
//! player's goes in), so the choice is exactly the one the same AI would have made inside
//! `step`. A counter of every change to the battle ([`Host::changes`]) makes sure of it: a
//! decision started before a change is thrown away and made again the old way.
//!
//! Only a host whose engine lives for the whole program can do this (`Host<'static>`, the C
//! API's): a thread may not borrow anything shorter. [`Host::think_on_threads`] turns it on;
//! without it (the tests' hosts, by default) every decision is made inside `step` as before.
//!
//! Rust note: `std::thread::spawn` takes a closure that **moves** what it uses (`move ||`) and
//! must be `Send` (safe to hand to another thread) and `'static` (borrowing nothing that could
//! go away); it returns a `JoinHandle` whose `join()` waits for the thread and gives back what
//! the closure returned.

use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::Result;
use duo_engine::Battle;
use duo_engine::ai::FoeAi;

use super::Host;

/// What a decision thread gives back: the AI (its random numbers and notes moved on), its
/// choice, and how long it took.
pub(super) type Thought = (FoeAi, Result<Option<String>>, Duration);

/// A foe's decision being made: on a thread, or (no threads) already made.
pub(super) struct Thinking {
    pub foe: &'static str,
    /// [`Host::changes`] when it started: a different count now = made for another battle state.
    pub changes: u64,
    pub handle: Option<JoinHandle<Thought>>,
}

/// Starts one decision on a new thread. A plain function (not a closure) so that the host's
/// lifetime `'e` can be anything and only `Host<'static>` can store it ([`Host::think_on_threads`]).
///
/// Rust note: `fn(...) -> ...` is a function *pointer* type: it can hold any function with that
/// signature, and it is `Copy`, so storing one in a struct costs nothing.
pub(super) type Spawner<'e> = fn(Battle<'e>, FoeAi, &'static str) -> JoinHandle<Thought>;

fn spawn_static(copy: Battle<'static>, mut ai: FoeAi, foe: &'static str) -> JoinHandle<Thought> {
    std::thread::Builder::new()
        .name(format!("duo-ai-{foe}"))
        .spawn(move || {
            let started = Instant::now();
            // (the copy is the battle as it is now; "me" is the other side, as in foe_ai_choice)
            let choice = ai.choose(&copy, foe, "me");
            (ai, choice, started.elapsed())
        })
        // (a thread that can't be made: the program is out of resources; nothing to recover)
        .expect("a thread for the Foe AI")
}

/// Starts working out the battle panel's numbers (Engine 7, panel.rs) on a thread: the same
/// pattern as [`Spawner`]. A doubles turn takes tens of ms (every move played on copies), too
/// long for the emulator's frame, so the glue gets them a few frames after the choice starts.
pub(super) type PanelSpawner<'e> = fn(
    Battle<'e>,
    duo_engine::ai::seen::Seen,
    crate::panel::PanelAsk,
) -> JoinHandle<Result<crate::panel::PanelView>>;

fn spawn_panel(
    copy: Battle<'static>,
    seen: duo_engine::ai::seen::Seen,
    ask: crate::panel::PanelAsk,
) -> JoinHandle<Result<crate::panel::PanelView>> {
    std::thread::Builder::new()
        .name("duo-panel".to_owned())
        .spawn(move || crate::panel::PanelView::compute_for(&copy, &ask, &seen))
        .expect("a thread for the panel's numbers")
}

impl Host<'static> {
    /// Foe AI decisions (and the battle panel's numbers) on threads of their own from now on
    /// (the glue's hosts: see the module notes). Call before the battle starts.
    pub fn think_on_threads(&mut self) {
        self.spawner = Some(spawn_static);
        self.panel_spawner = Some(spawn_panel);
    }
}

impl<'e> Host<'e> {
    /// Called when the host asks the clients for choices or replacements: every foe with an AI
    /// that the engine waits for starts deciding now (only with threads on).
    pub(super) fn think_ahead(&mut self) {
        let Some(spawn) = self.spawner else { return };
        let Some(battle) = self.battle.as_ref() else { return };
        let waiting = battle.waiting_for();
        for (foe, ai) in &self.ai {
            if !waiting.iter().any(|w| w == foe) || ai.config.level == duo_engine::ai::Level::Wild {
                continue;
            }
            // a decision for an older state of the battle is of no use any more
            if let Some(n) = self.thinking.iter().position(|t| t.foe == *foe) {
                let old = self.thinking.swap_remove(n);
                if let Some(h) = old.handle {
                    let _ = h.join(); // (finished long ago in practice)
                }
            }
            let copy = match battle.try_clone() {
                Ok(c) => c,
                Err(e) => {
                    self.log.push(format!(
                        "{foe} AI: no copy of the battle to think on ({e:#}): it decides later"
                    ));
                    continue;
                }
            };
            let handle = spawn(copy, ai.clone(), foe);
            self.thinking.push(Thinking { foe, changes: self.changes, handle: Some(handle) });
        }
    }

    /// True while a decision the next answer needs is still being made: `step` then answers
    /// nothing this frame (the relay waits; the game keeps running).
    pub(super) fn still_thinking(&self) -> bool {
        self.thinking
            .iter()
            .any(|t| t.changes == self.changes && t.handle.as_ref().is_some_and(|h| !h.is_finished()))
    }

    /// The decision made ahead for `foe`, if one was made for the battle as it is now: its AI
    /// goes back into the host and its choice is returned (`Some(None)` = the AI chose nothing:
    /// random). `None` = no usable decision: make it now.
    pub(super) fn thought_for(&mut self, foe: &str) -> Option<Option<String>> {
        let n = self.thinking.iter().position(|t| t.foe == foe)?;
        let t = self.thinking.swap_remove(n);
        let (ai, choice, took) = t.handle?.join().ok()?;
        if t.changes != self.changes {
            return None; // made for another state: thrown away (the host's AI is unchanged)
        }
        let ms = took.as_secs_f64() * 1000.0;
        let level = ai.config.level;
        if let Some(slot) = self.ai.iter_mut().find(|(id, _)| *id == foe) {
            slot.1 = ai;
        }
        match choice {
            Ok(Some(c)) => {
                self.log.push(format!("{foe} AI ({level:?}): {c} ({ms:.0} ms, while the player chose)"));
                Some(Some(c))
            }
            Ok(None) => Some(None),
            Err(e) => {
                self.log.push(format!("foe AI failed ({e:#}): random"));
                Some(None)
            }
        }
    }

    /// Waits for every decision still being made (the host is going away: a thread must not
    /// outlive the battle data it reads).
    pub(super) fn stop_thinking(&mut self) {
        for t in self.thinking.drain(..) {
            if let Some(h) = t.handle {
                let _ = h.join();
            }
        }
        for slot in &mut self.panels {
            if let Some((_, job)) = slot.job.take() {
                let _ = job.join();
            }
        }
    }
}

/// How long the host's work took inside `step` (on the emulator's thread): the engine's turns,
/// the translation, the Foe AI when it isn't thinking ahead.
#[derive(Debug, Clone, Default)]
pub struct StepTimes {
    /// Calls of `step` that did any work (answered a request).
    pub answers: u32,
    pub total: Duration,
    pub longest: Duration,
    /// The turns played (command 3's answers).
    pub turns: u32,
    pub turn_total: Duration,
}

impl StepTimes {
    /// One line for the log at the battle's end.
    pub fn summary(&self) -> String {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        let per_turn = if self.turns > 0 { ms(self.turn_total) / f64::from(self.turns) } else { 0.0 };
        format!(
            "engine time: {} answers in {:.0} ms, longest {:.1} ms; {} turns, {:.1} ms a turn",
            self.answers,
            ms(self.total),
            ms(self.longest),
            self.turns,
            per_turn
        )
    }
}
