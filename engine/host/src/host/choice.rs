//! **A player's answer in the engine's words.** The game answers a turn with one number per place
//! (BattleActionParam); battler takes one line of text per player, a part per place
//! (`move 0,1;escape`). [`super::Host::engine_choice_in`] writes that line; here is what it needs and
//! needs nothing of the host for: which answer is whose, the words, and what to try when the
//! engine refuses the line.

use super::{ACTION_FIGHT, ACTION_NONE, ACTION_RUN};
use crate::translate::{Player, Translator};

/// The engine's words for a Run, and for a Pokémon that does nothing this turn.
pub(super) const ESCAPE: &str = "escape";
pub(super) const PASS: &str = "pass";

/// Does somebody run in this choice?
pub(super) fn runs_in(choice: &str) -> bool {
    choice.split(';').any(|part| part == ESCAPE)
}

/// The part of a choice that lets the engine pick for one Pokémon, a valid move or switch
/// (`randomall` does so for the whole choice).
const RANDOM: &str = "random";

/// What to try, in this order, instead of a choice the engine refused; no line comes twice.
///
/// 1. Each Pokémon's first moves instead of its own part (as play_battler.py did). One that runs or
///    does nothing keeps its part: another Pokémon's may be the refused one.
/// 2. The same with every Run as a pass: when the Run itself is what the engine refuses, that
///    Pokémon loses its turn, as with a run that fails.
/// 3. Those passes, and a random valid part for the others.
/// 4. `randomall`, so that a battle never stops. A Pokémon that runs doesn't get a move from it: a
///    wild battle takes every pass, so 3 is only refused where nothing random is valid either.
pub(super) fn fallbacks(choice: &str) -> Vec<String> {
    // Rust note: `&dyn Fn(&str) -> String` is a reference to any function or closure of that shape.
    let each_part = |choice: &str, change: &dyn Fn(&str) -> String| -> String {
        choice.split(';').map(change).collect::<Vec<_>>().join(";")
    };
    let instead = |choice: &str, alt: &str| {
        each_part(choice, &|part| if part == ESCAPE || part == PASS { part } else { alt }.to_owned())
    };
    let stays = each_part(choice, &|part| if part == ESCAPE { PASS } else { part }.to_owned());

    let mut lines = Vec::new();
    for base in [choice, &stays] {
        lines.push(base.to_owned());
        lines.extend(["move 0", "move 0,1", "move 0,2", "move 1", "move 1,1"].map(|alt| instead(base, alt)));
    }
    lines.push(instead(&stays, RANDOM));
    lines.push("randomall".to_owned());

    let mut tries: Vec<String> = Vec::new();
    for line in lines {
        if line != choice && !tries.contains(&line) {
            tries.push(line);
        }
    }
    tries
}

/// The answer for the Pokémon at place `epos`, the `n`-th of ours on the field: one answer per place
/// when every place has one (a fainted one's is 0).
pub(super) fn answer_at(me: &Player, acts: &[u32], n: usize, epos: u32) -> u32 {
    if acts.len() == me.positions.len() {
        acts.get(me.place(epos) as usize).copied()
    } else {
        acts.get(n.min(acts.len().saturating_sub(1))).copied()
    }
    .unwrap_or(ACTION_FIGHT)
}

/// A line for the log for each answer that isn't played as it reads, or nobody could tell from a
/// report that the pick was lost:
/// - a move the engine's Pokémon doesn't have: its first move is played
///   ([`super::Host::engine_choice_in`]). No move picked (0) is asked for on purpose
///   ([`super::Host::refuse_run_items`]);
/// - no action without a Run at a place before it. The game never answers that for a Pokémon that
///   can act, a companion's AI neither (docs/BATTLE_ENGINE.md "A failed run").
pub(super) fn odd_answers(tr: &Translator, who: &str, acts: &[u32]) -> Vec<String> {
    let Some(me) = tr.player(who) else { return Vec::new() };
    let mut lines = Vec::new();
    let mut ran = false; // (`active` goes from the first place to the last)
    for (n, (&epos, &index)) in me.active.iter().enumerate() {
        let act = answer_at(me, acts, n, epos);
        let (mv, moves) = (((act >> 7) & 0xFFFF) as u16, &me.mons[index].moves);
        match act & 15 {
            ACTION_RUN => ran = true,
            ACTION_FIGHT if mv != 0 && !moves.contains(&mv) => lines.push(format!(
                "{who} picked move number {mv}, which the engine doesn't have in {moves:?}: the first move is played"
            )),
            ACTION_NONE if !ran => lines.push(format!(
                "{who} answered no action for the Pokémon at place {}, with no Run before it",
                me.place(epos)
            )),
            _ => {}
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `each` with the five first-move tries in the place of `{}`.
    fn first_moves(each: &str) -> Vec<String> {
        ["move 0", "move 0,1", "move 0,2", "move 1", "move 1,1"].map(|m| each.replace("{}", m)).to_vec()
    }

    fn one(line: &str) -> Vec<String> {
        vec![line.to_owned()]
    }

    #[test]
    fn a_refused_choice_never_gives_the_pokemon_that_runs_a_move() {
        let all = || one("randomall");
        let table = [
            ("escape", [one("pass"), all()].concat()),
            ("escape;pass", [one("pass;pass"), all()].concat()),
            (
                "move 3;escape",
                [
                    first_moves("{};escape"),
                    one("move 3;pass"),
                    first_moves("{};pass"),
                    one("random;pass"),
                    all(),
                ]
                .concat(),
            ),
            (
                "escape;move 3",
                [
                    first_moves("escape;{}"),
                    one("pass;move 3"),
                    first_moves("pass;{}"),
                    one("pass;random"),
                    all(),
                ]
                .concat(),
            ),
            ("move 3;move 2", [first_moves("{};{}"), one("random;random"), all()].concat()),
        ];
        for (refused, expected) in table {
            assert_eq!(fallbacks(refused), expected, "{refused}");
        }
    }

    #[test]
    fn a_refused_first_move_is_not_tried_again() {
        assert!(!fallbacks("move 0;pass").contains(&"move 0;pass".to_owned()));
        assert_eq!(fallbacks("move 0")[0], "move 0,1");
    }
}
