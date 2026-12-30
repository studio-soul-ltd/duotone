//! Which legendary's **aura** a Pokémon shows in battle (docs/BATTLE_ENGINE.md "Affix effects"): one
//! at a time, so of several the one that does the most for it.
//!
//! How much an affix does is `worth` in src/affixes.json: the points of win rate it was worth to a
//! whole team that had it, per grade, measured with the balance simulator (2026-12-26, 2,600 battles a
//! side for each; each number is good to about one point). An affix that needs a kind of move
//! ([`Needs`]) is worth nothing to a Pokémon without one. One that does nothing in battle (Taught by
//! Mew: its move is all of it) has no `worth`, and no aura.

use serde::{Deserialize, Serialize};

use super::{Affixes, Def, Kind, table};

/// Two affixes this close in worth can't be told apart by the measurement: the rarer one shows.
const TOLD_APART: f64 = 1.0;

/// The kind of attack an affix does nothing without.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Needs {
    /// One that hits every foe next to the user (Blessed by Palkia).
    Spread,
    /// A sound move (Sung by Meloetta).
    Sound,
}

impl Affixes {
    /// The legendaries among these affixes (the prefixes), by id: the one whose aura shows first, then
    /// the one that would without it, and so on. `has`: the Pokémon has such an attack.
    pub fn auras(&self, has: impl Fn(Needs) -> bool) -> Vec<u8> {
        let worth = |def: &Def, grade: u8| {
            if def.needs.is_some_and(|needs| !has(needs)) {
                return 0.0;
            }
            def.worth.get(usize::from(grade).saturating_sub(1)).copied().unwrap_or(0.0)
        };
        let mut left: Vec<(&Def, f64)> = self
            .ids
            .iter()
            .filter_map(|&id| table().get(id))
            .filter(|def| def.kind == Kind::Prefix && !def.worth.is_empty())
            .map(|def| (def, worth(def, self.grade(def.id).unwrap_or(def.was))))
            .collect();
        let mut out = Vec::new();
        while let Some(top) = left.iter().map(|&(_, w)| w).reduce(f64::max) {
            // Rust note: a tuple compares its parts in order, so this is "the rarest, then the
            // strongest, then the oldest"; `total_cmp` orders floats, which `max_by_key` can't.
            let best = (0..left.len())
                .filter(|&n| top - left[n].1 <= TOLD_APART)
                .max_by(|&a, &b| {
                    let ((x, worth_x), (y, worth_y)) = (left[a], left[b]);
                    x.weight.cmp(&y.weight).then(worth_x.total_cmp(&worth_y)).then(y.id.cmp(&x.id))
                })
                .expect("the strongest is within reach of itself");
            out.push(left.remove(best).0.id);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::rules;
    use super::*;

    fn auras(set: &[(&str, u8)], moves: &[Needs]) -> Vec<&'static str> {
        let ids: Vec<u8> = set.iter().map(|(key, _)| table().by_key(key).unwrap().id).collect();
        let grades = set.iter().map(|&(_, grade)| grade).collect();
        let affixes = Affixes { rarity: 4, ids, grades, ..Default::default() };
        affixes
            .auras(|n| moves.contains(&n))
            .iter()
            .map(|&id| table().get(id).unwrap().key.as_str())
            .collect()
    }

    #[test]
    fn the_strongest_shows_first_and_of_two_alike_the_rarer() {
        assert_eq!(auras(&[("reshiram", 3), ("thundurus", 1)], &[]), ["thundurus", "reshiram"]);
        // 6.2 and 6.0: Dialga is rare, Thundurus uncommon
        assert_eq!(auras(&[("thundurus", 1), ("dialga", 1)], &[])[0], "dialga");
        // a grade is what the Pokémon's is
        assert_eq!(auras(&[("victini", 3), ("cobalion", 3)], &[])[0], "victini");
        assert_eq!(auras(&[("victini", 1), ("cobalion", 3)], &[])[0], "cobalion");
    }

    #[test]
    fn one_that_needs_a_move_comes_last_without_it() {
        let set = [("palkia", 3), ("cobalion", 1)];
        assert_eq!(auras(&set, &[Needs::Spread])[0], "palkia");
        assert_eq!(auras(&set, &[Needs::Sound])[0], "cobalion");
        assert_eq!(auras(&[("meloetta", 3), ("cobalion", 1)], &[Needs::Sound])[0], "meloetta");
    }

    #[test]
    fn only_the_legendaries_that_act_have_one_and_each_has_a_worth_per_grade() {
        assert_eq!(auras(&[("mew", 3), ("landorus", 1), ("swift", 3)], &[]), ["landorus"]);
        for def in &table().affixes {
            let acts = def.kind == Kind::Prefix && rules::acts(def);
            let wanted = if acts { 3 } else { 0 };
            assert_eq!(def.worth.len(), wanted, "{}", def.key);
        }
    }
}
