//! What a screen says about an affix a Pokémon has while Shift is held (without Shift it shows
//! [`Def::name`] and [`Def::text`], which have no numbers): its name with its grade
//! ("the Swift II"), what it does in this Pokémon's own numbers, and how those split into the
//! grade's part and the EVs'. docs/BATTLE_ENGINE.md "Affix grades" → "For the screens".
//!
//! The sentences are in src/affixes.json (`detail`); a number stands in them as `{name:how}`:
//!
//! | written | reads |
//! |---|---|
//! | `{uses}` | `2` |
//! | `{heal:share}` | `6.3%` (a share, a chance) |
//! | `{factor:more}` / `{factor:less}` | `15%` (what a factor adds / takes off) |
//! | `{stages:stages}` | `1 stage`, `2 stages` |
//! | `{hits:first}` | `first time`, `first 2 times` |
//!
//! Percentages are to a tenth. [`super::Table::check`] writes every sentence at every grade when
//! the engine loads, so a slip in the file stops there and never reaches a player.

use anyhow::{Context, Result, bail};
use serde::Deserialize;

use super::{Def, EvStat, Ratio};

/// An affix's sentence with numbers: the same at every grade, or one per grade.
// Rust note: `untagged` lets the JSON be either a string or a list; serde tries them in turn.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Detail {
    Same(String),
    PerGrade(Vec<String>),
}

impl EvStat {
    /// The stat's name on the game's screens.
    fn word(self) -> &'static str {
        match self {
            EvStat::Hp => "HP",
            EvStat::Atk => "Attack",
            EvStat::Def => "Defense",
            EvStat::Spe => "Speed",
            EvStat::Spa => "Sp. Atk",
            EvStat::Spd => "Sp. Def",
        }
    }
}

/// A number as tenths of a percent, the way `how` reads it. `None`: `how` isn't a percentage, or
/// the number has none of that kind (a factor below 1 adds nothing).
fn tenths(how: &str, x: Ratio) -> Option<u64> {
    let part = match how {
        "share" => x.num,
        "more" => x.num.checked_sub(x.den)?,
        "less" => x.den.checked_sub(x.num)?,
        _ => return None,
    };
    // (to the nearest: half the divisor first)
    Some((part * 1000 + x.den / 2) / x.den)
}

/// `150` → `15%`, `63` → `6.3%`.
fn percent(tenths: u64) -> String {
    match (tenths / 10, tenths % 10) {
        (whole, 0) => format!("{whole}%"),
        (whole, tenth) => format!("{whole}.{tenth}%"),
    }
}

/// A number as its sentence says it.
fn say(how: &str, x: Ratio) -> Result<String> {
    if let Some(tenths) = tenths(how, x) {
        return Ok(percent(tenths));
    }
    let count = x.text();
    Ok(match (how, count.as_str()) {
        ("", _) => count,
        ("stages", "1") => "1 stage".to_owned(),
        ("stages", _) => format!("{count} stages"),
        ("first", "1") => "first time".to_owned(),
        ("first", _) => format!("first {count} times"),
        _ => bail!("{count} can't be read as {how:?}"),
    })
}

impl Def {
    /// Its name with its grade as a numeral ("the Swift II"); an affix with one grade has none.
    pub(super) fn graded_name(&self, grade: u8) -> String {
        match (self.grades, grade) {
            (1, _) => self.name.clone(),
            (_, grade) => format!("{} {}", self.name, "I".repeat(usize::from(grade))),
        }
    }

    /// The sentence at `grade`, its numbers still as `{name:how}`.
    fn sentence(&self, grade: u8) -> Result<&str> {
        match &self.detail {
            None => Ok(&self.text),
            Some(Detail::Same(one)) => Ok(one),
            Some(Detail::PerGrade(list)) => {
                anyhow::ensure!(list.len() == usize::from(self.grades), "`detail`: one, or one per grade");
                list.get(usize::from(grade) - 1).map(String::as_str).context("`detail`: no such grade")
            }
        }
    }

    /// What it does at `grade` with `evs` counted, in numbers, and how the numbers EVs move split
    /// ("15% + 2.5% from Speed EVs"; empty when no EVs count). `%type%` stays for the screen to
    /// fill, as in the name.
    fn write(&self, grade: u8, evs: u8, stat: Option<EvStat>) -> Result<(String, String)> {
        let mut out = String::new();
        let mut parts = Vec::new();
        let mut rest = self.sentence(grade)?;
        while let Some((before, after)) = rest.split_once('{') {
            let (slot, after) = after.split_once('}').context("`detail`: a { without its }")?;
            let (name, how) = slot.split_once(':').unwrap_or((slot, ""));
            let number =
                |evs| self.number(name, grade, evs).with_context(|| format!("`detail`: no number {name:?}"));
            let now = number(evs)?;
            out += before;
            out += &say(how, now)?;
            // (the EVs' part is what is left of the rounded whole, so the two always add up)
            if let (Some(now), Some(own)) = (tenths(how, now), tenths(how, number(0)?))
                && now > own
            {
                parts.push(format!("{} + {}", percent(own), percent(now - own)));
            }
            rest = after;
        }
        out += rest;
        let split = match stat {
            Some(stat) if !parts.is_empty() => format!("{} from {} EVs", parts.join(" and "), stat.word()),
            _ => String::new(),
        };
        Ok((out, split))
    }

    /// The numbers EVs move, at `grade` with `evs` counted, as its sentence says them: `17.5%`
    /// (the Veteran's and the Hoarder's two: `17.5% and 12.5%`). Empty: EVs move none.
    pub(super) fn amount(&self, grade: u8, evs: u8) -> String {
        let mut parts = Vec::new();
        let mut rest = self.sentence(grade).unwrap_or_default();
        // Rust note: each round takes what is between the next { and } and goes on after it.
        while let Some((slot, after)) = rest.split_once('{').and_then(|(_, r)| r.split_once('}')) {
            let (name, how) = slot.split_once(':').unwrap_or((slot, ""));
            let at = |evs| self.number(name, grade, evs);
            if at(0) != at(super::FULL_EVS)
                && let Some(tenths) = at(evs).and_then(|x| tenths(how, x))
            {
                parts.push(percent(tenths));
            }
            rest = after;
        }
        parts.join(" and ")
    }

    /// [`Def::write`] for a screen. The table's check has written them all, so the plain text here
    /// is only what a slip would show instead of nothing.
    pub(super) fn words(&self, grade: u8, evs: u8, stat: Option<EvStat>) -> (String, String) {
        self.write(grade, evs, stat).unwrap_or_else(|_| (self.text.clone(), String::new()))
    }

    /// What [`super::Table::check`] asks of the words: the plain text holds no number, and the
    /// sentence of every grade can be written, with and without EVs.
    pub(super) fn check_words(&self) -> Result<()> {
        anyhow::ensure!(
            !self.text.is_empty() && !self.text.contains(['{', '%']),
            "`text` is plain words: no numbers to fill in"
        );
        // (what `Holder::fill_in` puts in: the names a Pokémon has for them)
        let idle = self.idle.as_deref().unwrap_or("-").replace("%move%", "-");
        anyhow::ensure!(
            !idle.is_empty() && !idle.contains(['{', '%']),
            "`idle` is plain words, `%move%` at most"
        );
        for grade in 1..=self.grades {
            for evs in [0, super::FULL_EVS] {
                self.write(grade, evs, self.evs.first().copied())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::strength::Strength;
    use super::*;
    use crate::party::Stats;

    /// An affix with these numbers at grade 2, with half the EVs in Sp. Def. It passes the table's own
    /// checks first.
    fn at_grade_2(detail: &str, evs: &[&str], numbers: serde_json::Value) -> Strength {
        let def: Def = serde_json::from_value(serde_json::json!({
            "id": 1, "key": "test", "kind": "prefix", "name": "the Test", "weight": "rare",
            "text": "It does something.", "detail": detail, "evs": evs, "numbers": numbers
        }))
        .unwrap();
        def.check_numbers().unwrap();
        def.check_words().unwrap();
        def.strength(2, Some(&Stats { spd: 126, ..Stats::default() }))
    }

    #[test]
    fn of_three_numbers_only_the_one_evs_move_is_split() {
        let s = at_grade_2(
            "Heals {low:share}, or {high:share}. {chance:share} chance to be cured.",
            &["spd"],
            serde_json::json!({"chance": ["1/4", "2/5", "11/20", "7/10"], "low": ["1/32", "1/24", "1/16"],
                               "high": ["1/16", "1/12", "1/8"]}),
        );
        assert_eq!(s.detail, "Heals 4.2%, or 8.3%. 47.5% chance to be cured.");
        assert_eq!(s.split, "40% + 7.5% from Sp. Def EVs");
        assert_eq!((s.now.as_str(), s.most.as_str()), ("47.5%", "55%"));
    }

    #[test]
    fn a_line_break_stays_where_it_was_written() {
        let s = at_grade_2(
            "A title\nIgnores {ignored:share} of it.",
            &[],
            serde_json::json!({"ignored": ["1/20", "1/10", "3/20"]}),
        );
        assert_eq!(s.detail, "A title\nIgnores 10% of it.");
    }

    #[test]
    fn numbers_of_the_grades_alone_have_no_split_and_name_no_stat() {
        let s = at_grade_2(
            "Ignores {ignored:share} of it. {through:share} damage through a shield.",
            &[],
            serde_json::json!({"ignored": ["1/20", "1/10", "3/20"], "through": ["1/4", "1/3", "1/2"], "parts": [1, 2, 3]}),
        );
        assert_eq!(s.detail, "Ignores 10% of it. 33.3% damage through a shield.");
        assert_eq!((s.split.as_str(), s.now.as_str(), s.most.as_str()), ("", "", ""));
        assert!(s.ev_stats.is_empty());
    }

    #[test]
    fn one_value_for_every_grade_beside_one_evs_move_changes_nothing() {
        let s = at_grade_2(
            "{factor:more} stronger at half HP.",
            &["spd"],
            serde_json::json!({"factor": ["6/5", "13/10", "7/5", "3/2"], "below": 2}),
        );
        assert_eq!(
            (s.detail.as_str(), s.split.as_str()),
            ("35% stronger at half HP.", "30% + 5% from Sp. Def EVs")
        );
    }
}
