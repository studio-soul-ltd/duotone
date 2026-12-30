//! How strong an affix is: its **grade**'s numbers, and what a player's **EVs** add
//! (GLOSSARY.md "Affix grade"; docs/BATTLE_ENGINE.md "Affix grades").
//!
//! A number of an affix (src/affixes.json `numbers`) is written in one of three ways:
//!
//! - `"below": 2`: one value, the same at every grade;
//! - `"stages": [1, 2, 3]`: one per grade. EVs don't move it (a step can't be split);
//! - `"factor": ["11/10", "23/20", "6/5", "5/4"]`: one per grade, and then **the most**: what
//!   grade 3 is with full EVs. EVs move this one.
//!
//! **The EV rule:** the Pokémon's EVs in the affix's stat (`evs`; where two are named, the higher
//! of the two counts), always out of [`FULL_EVS`] and never out of the badges' EV ceiling. With 0
//! the number is the grade's own; with 252 it is the next grade's (grade 3: the most); in between
//! in proportion, as an exact fraction. So EVs add at most one grade's worth, and never take away.
//!
//! Only a player's EVs count: who decides that is [`super::Affixes::to_battler`]'s caller.

use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::Value;

use super::{Def, EvStat};
use crate::party::Stats;

/// Full EVs in one stat. A stat can hold up to 255, which counts as this.
pub const FULL_EVS: u8 = 252;

/// A number as an exact fraction (battler's rules take `23/20`, not 1.15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Ratio {
    pub num: u64,
    pub den: u64,
}

impl Ratio {
    /// Reads `7`, `"7"` or `"23/20"`. `None`: not a number, or a denominator of 0. **The one
    /// reader of a number of the file** (the rules' `%name_num%` and the like ask it too).
    pub(super) fn read(value: &Value) -> Option<Ratio> {
        let text = text_of(value);
        let (num, den) = text.split_once('/').unwrap_or((text.as_str(), "1"));
        let den = den.trim().parse().ok().filter(|&d: &u64| d > 0)?;
        Some(Ratio { num: num.trim().parse().ok()?, den })
    }

    /// The point `evs` / 252 of the way from `self` to `to`, in lowest terms.
    fn towards(self, to: Ratio, evs: u8) -> Ratio {
        let near = u64::from(evs);
        let far = u64::from(FULL_EVS) - near;
        // self * far/252 + to * near/252, over one denominator (the file's numbers are small:
        // nothing here comes near what a u64 holds)
        let num = self.num * to.den * far + to.num * self.den * near;
        let den = self.den * to.den * u64::from(FULL_EVS);
        let shared = gcd(num, den);
        Ratio { num: num / shared, den: den / shared }
    }

    /// As battler's rules read it: `23/20`, or `2` for a whole number.
    pub(super) fn text(self) -> String {
        if self.den == 1 { self.num.to_string() } else { format!("{}/{}", self.num, self.den) }
    }

    /// One over it, as battler's rules read it: `10` for 1/10, `10/3` for 3/10.
    pub(super) fn inverse(self) -> String {
        Ratio { num: self.den, den: self.num }.text()
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }
}

/// The greatest common divisor (Euclid's way); 1 when both are 0, so it is safe to divide by.
fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

/// A number of the file as the rules' text: a string as it stands, anything else as JSON writes it.
fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// One number's values in the file: one for every grade, or one per grade, then perhaps the most.
enum Steps<'a> {
    Same(&'a Value),
    PerGrade(&'a [Value]),
    /// The last one is the most (grade 3 with full EVs): EVs move this number.
    WithEvs(&'a [Value]),
}

impl Def {
    /// How one of its numbers is written. `None`: neither a value nor a list of the right length.
    fn steps<'a>(&self, value: &'a Value) -> Option<Steps<'a>> {
        let Some(list) = value.as_array() else { return Some(Steps::Same(value)) };
        let grades = usize::from(self.grades);
        match list.len() {
            n if n == grades => Some(Steps::PerGrade(list)),
            n if n == grades + 1 => Some(Steps::WithEvs(list)),
            _ => None,
        }
    }

    /// The file's own value of a number at `grade` (one of its own grades) before EVs, and the
    /// value EVs take it towards (`None`: EVs don't move it).
    fn at_grade<'a>(&self, value: &'a Value, grade: u8) -> Option<(&'a Value, Option<&'a Value>)> {
        let at = usize::from(grade.clamp(1, self.grades)) - 1;
        Some(match self.steps(value)? {
            Steps::Same(v) => (v, None),
            Steps::PerGrade(list) => (&list[at], None),
            Steps::WithEvs(list) => (&list[at], Some(&list[at + 1])),
        })
    }

    /// What [`super::Table::check`] asks of the numbers: each is written in one of the three ways,
    /// a number in a list reads as a fraction, and "the most" is there exactly when EVs count.
    pub(super) fn check_numbers(&self) -> Result<()> {
        let mut moved_by_evs = false;
        for (name, value) in &self.numbers {
            let steps = self.steps(value).with_context(|| {
                format!("{name}: one value, one per grade ({}), or those and the most", self.grades)
            })?;
            let list = match steps {
                Steps::Same(_) => continue,
                Steps::PerGrade(list) => list,
                Steps::WithEvs(list) => {
                    moved_by_evs = true;
                    list
                }
            };
            ensure!(list.iter().all(|v| Ratio::read(v).is_some()), "{name}: not all numbers");
        }
        ensure!(
            moved_by_evs != self.evs.is_empty(),
            "`evs` names a stat exactly when a number has its most after the grades"
        );
        Ok(())
    }

    /// The stat whose EVs count for this affix (of two, the one with more; the first when they have
    /// as many). `None`: EVs don't change it.
    fn ev_stat(&self, evs: &Stats) -> Option<EvStat> {
        // Rust note: `max_by_key` keeps the last of equals, so the list is walked from its end.
        self.evs.iter().copied().rev().max_by_key(|stat| stat.of(evs))
    }

    /// The stats whose EVs would make it stronger as it is now: of two, only the one that counts
    /// ([`Def::ev_stat`]), both while they have as many. `None` (EVs don't count): all it names.
    fn ev_stats_now(&self, evs: Option<&Stats>) -> Vec<EvStat> {
        let counted = |stat: &EvStat, evs: &Stats| stat.of(evs).min(u16::from(FULL_EVS));
        let Some(evs) = evs else { return self.evs.clone() };
        let most = self.evs.iter().map(|stat| counted(stat, evs)).max();
        self.evs.iter().copied().filter(|stat| Some(counted(stat, evs)) == most).collect()
    }

    /// The EVs that count for this affix: those in its stat ([`Def::ev_stat`]), at most
    /// [`FULL_EVS`]; 0 for an affix EVs don't change.
    pub fn evs_counted(&self, evs: &Stats) -> u8 {
        let most = self.ev_stat(evs).map_or(0, |stat| stat.of(evs));
        u8::try_from(most).unwrap_or(u8::MAX).min(FULL_EVS)
    }

    /// One number of the file (`value`) as its rule gets it at `grade` with `evs` counted
    /// ([`Def::evs_counted`]). **Without EVs it is the file's own text**, so a grade's rule is the
    /// very text the file spells; with EVs, the exact fraction between this grade's value and the
    /// next. `None`: the number isn't written in one of the three ways (the table's check
    /// refuses such a file).
    fn number_at(&self, value: &Value, grade: u8, evs: u8) -> Option<Value> {
        let (own, next) = self.at_grade(value, grade)?;
        // Rust note: `?` inside the closure leaves it with `None` at the first missing piece.
        let moved = || Some(Ratio::read(own)?.towards(Ratio::read(next?)?, evs));
        Some(match moved().filter(|_| evs > 0) {
            Some(ratio) => Value::String(ratio.text()),
            None => own.clone(),
        })
    }

    /// Every number as its rule gets it at `grade` with `evs` counted, by name ([`Def::number_at`]).
    pub(super) fn numbers_at(&self, grade: u8, evs: u8) -> serde_json::Map<String, Value> {
        let at = |(name, value): (&String, &Value)| Some((name.clone(), self.number_at(value, grade, evs)?));
        self.numbers.iter().filter_map(at).collect()
    }

    /// One of its numbers at `grade` with `evs` counted, as a fraction (`None`: no such number).
    pub fn number(&self, name: &str, grade: u8, evs: u8) -> Option<Ratio> {
        Ratio::read(&self.number_at(self.numbers.get(name)?, grade, evs)?)
    }

    /// What it does at `grade` with a player's `evs` (`None`: they don't count), for the screens:
    /// each number that changes with the grade, as the grade alone makes it, as it is now, and the
    /// most EVs can make it; and all of it in words.
    pub fn strength(&self, grade: u8, evs: Option<&Stats>) -> Strength {
        let grade = grade.clamp(1, self.grades);
        let ev_stat = evs.and_then(|evs| self.ev_stat(evs));
        let ev_stats = self.ev_stats_now(evs);
        let evs = evs.map_or(0, |evs| self.evs_counted(evs));
        let numbers = self
            .numbers
            .iter()
            .filter(|(_, value)| value.is_array())
            .filter_map(|(name, _)| {
                Some(Part {
                    name: name.clone(),
                    grade: self.number(name, grade, 0)?,
                    now: self.number(name, grade, evs)?,
                    most: self.number(name, grade, FULL_EVS)?,
                })
            })
            .collect();
        let (detail, split) = self.words(grade, evs, ev_stat);
        Strength {
            id: self.id,
            name: self.graded_name(grade),
            text: None,
            taught: None,
            detail,
            split,
            now: self.amount(grade, evs),
            most: self.amount(grade, FULL_EVS),
            grade,
            grades: self.grades,
            ev_stats,
            evs,
            numbers,
        }
    }
}

/// One affix of one Pokémon in numbers and in words, for a screen (the summary while Shift is
/// held, the EVs page: docs/BATTLE_ENGINE.md "Affix grades" → "For the screens").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Strength {
    pub id: u8,
    /// "the Swift II": its name with its grade ("%type%" for the Veteran's type, as in the name).
    pub name: String,
    /// What it does in plain words, when that isn't the file's `text`: it does nothing on this
    /// Pokémon now (`Def::idle`), or it is about a move of this one's ("Taught by Mew" names it).
    // Rust note: left out of the JSON while there is none, so the screens' other affixes read as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The move Mew taught it, on that affix only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taught: Option<u16>,
    /// What it does in this Pokémon's numbers: "Its Speed is 17.5% higher." ("%type%" as above.)
    pub detail: String,
    /// How those numbers split: "15% + 2.5% from Speed EVs". Empty when no EVs count.
    pub split: String,
    /// The numbers EVs move, as they are now: "17.5%". Empty: EVs change nothing.
    pub now: String,
    /// The same with full EVs in its stat: "20%".
    pub most: String,
    /// Its grade, 1 to `grades`.
    pub grade: u8,
    /// How many grades the affix has (1: nothing to show as a grade).
    pub grades: u8,
    /// The stats whose EVs make it stronger as it is now: of two, the one with more (both while
    /// they have as many); empty: EVs change nothing.
    pub ev_stats: Vec<EvStat>,
    /// The EVs counted, 0 to 252 (0 when they don't count: a trainer's Pokémon, a wild one).
    pub evs: u8,
    /// Its numbers that change with the grade, by name (the file's `numbers`).
    pub numbers: Vec<Part>,
}

/// One number of an affix, split: `now` − `grade` is what the EVs add (for a "takes less" factor
/// they lower it), `most` what full EVs would make it. All three are the same for a number EVs
/// don't move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    pub name: String,
    /// What the grade alone makes it.
    pub grade: Ratio,
    /// What it is with the EVs counted.
    pub now: Ratio,
    /// What it is with full EVs.
    pub most: Ratio,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ratio(num: u64, den: u64) -> Ratio {
        Ratio { num, den }
    }

    #[test]
    fn evs_go_in_proportion_from_a_grade_to_the_next() {
        let (from, to) = (ratio(23, 20), ratio(6, 5));
        assert_eq!(from.towards(to, 0), from);
        assert_eq!(from.towards(to, 252), to);
        // half way between 1.15 and 1.20
        assert_eq!(from.towards(to, 126), ratio(47, 40));
        // a factor that falls ("takes less") goes down
        assert_eq!(ratio(3, 4).towards(ratio(13, 20), 126), ratio(7, 10));
    }

    #[test]
    fn a_number_reads_as_a_fraction() {
        assert_eq!(Ratio::read(&serde_json::json!("23/20")), Some(ratio(23, 20)));
        assert_eq!(Ratio::read(&serde_json::json!(2)), Some(ratio(2, 1)));
        assert_eq!(Ratio::read(&serde_json::json!("1/0")), None);
        assert_eq!(Ratio::read(&serde_json::json!("fast")), None);
        assert_eq!(ratio(2, 1).text(), "2");
        assert_eq!(ratio(47, 40).text(), "47/40");
    }
}
