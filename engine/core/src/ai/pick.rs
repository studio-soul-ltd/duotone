//! **Pick four** at **Team preview** (GLOSSARY.md): which of its Pokémon the Foe AI brings, the leads first.

use anyhow::Result;

use super::view::{self, MonView, State};
use super::{FoeAi, best_hit};
use crate::Battle;

/// What a trainer has to do at a Pick four, whatever the scores say ([`FoeAi::team_pick`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PickRules {
    /// The Pokémon it always brings and leads with, as its place in the party (0 = first): a
    /// trainer whose plan hangs on it. `None` = choose freely. Only in a double battle: in a single
    /// one there's no partner to lead beside.
    pub leads_with: Option<usize>,
    /// It always brings a Pokémon that can Mega Evolve, if it has one: the scores see only the form
    /// before it. One is enough, as only one may evolve in a battle.
    pub brings_mega: bool,
}

/// One of its Pokémon at the preview.
struct Candidate {
    team_position: usize,
    /// How well it stands against the other side's whole team.
    score: f32,
    /// The same with what it does well on turn one ([`lead_bonus`]).
    lead_score: f32,
    /// [`PickRules::leads_with`] names it.
    always_leads: bool,
    can_mega: bool,
}

impl FoeAi {
    /// The pick, as battler's `team a b c d`. Fair: it is called on the fair copy, where the
    /// other side's Pokémon are only what the preview shows (species, level, so their types),
    /// with guessed moves, no item, the species' first ability; the player's picks aren't made
    /// yet (the host asks the AI first).
    ///
    /// Each of its Pokémon is scored against the other side's whole team: on average how hard its
    /// best move hits them (share of HP, at most 1) minus how hard theirs hit it, so a Pokémon
    /// the preview shows to be badly placed stays home. The best `max` come; the leads are the
    /// two (one in singles) with the best score plus a lead bonus for what works on turn one
    /// (Fake Out, Intimidate, Tailwind / Trick Room, Follow Me / Rage Powder, weather abilities).
    /// A little noise (≤ 0.04) keeps it from always bringing the same four. [`PickRules`] go
    /// before the scores.
    pub(super) fn team_pick(
        &mut self,
        base: &mut Battle,
        state: &State,
        max: Option<usize>,
    ) -> Result<String> {
        let rules = self.config.pick;
        let theirs: Vec<&MonView> = state.side(1).collect();
        let mut picked: Vec<Candidate> = Vec::new();
        for m in state.side(0) {
            let mut sum = 0.0;
            for t in &theirs {
                let give = best_hit(base, state, m, t).min(1.0);
                let take = best_hit(base, state, t, m).min(1.0);
                sum += give - take;
            }
            // Rust note: `as f32` turns a count into a decimal.
            let score = sum / theirs.len().max(1) as f32 + 0.04 * (self.rng.below(1000) as f32 / 1000.0);
            picked.push(Candidate {
                team_position: m.team_position,
                score,
                lead_score: score + lead_bonus(m),
                always_leads: state.places > 1 && rules.leads_with == Some(m.team_position),
                can_mega: rules.brings_mega && view::could_mega_evolve(base, m.handle)?,
            });
        }
        let max = max.unwrap_or(picked.len()).min(picked.len());
        // the ones it brings: the one it always leads with, then the best by score
        // Rust note: `false` sorts before `true`, so comparing b with a puts the `true` one first.
        picked.sort_by(|a, b| b.always_leads.cmp(&a.always_leads).then(b.score.total_cmp(&a.score)));
        // no Mega among them: the best one there is takes the last place
        if let Some(k) = picked.iter().position(|p| p.can_mega)
            && k >= max
        {
            picked.swap(max - 1, k);
        }
        picked.truncate(max);
        // the leads first (best lead score), then the rest by score
        let leads = state.places.min(picked.len());
        let mut by_lead: Vec<&Candidate> = picked.iter().collect();
        by_lead
            .sort_by(|a, b| b.always_leads.cmp(&a.always_leads).then(b.lead_score.total_cmp(&a.lead_score)));
        let mut order: Vec<usize> = by_lead.iter().take(leads).map(|p| p.team_position).collect();
        for p in &picked {
            if !order.contains(&p.team_position) {
                order.push(p.team_position);
            }
        }
        let words: Vec<String> = order.iter().map(std::string::ToString::to_string).collect();
        Ok(format!("team {}", words.join(" ")))
    }
}

/// What a Pokémon does well on the first turn out, for choosing leads.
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
