//! The affixes' rules for battler (`engine/core/data/affix_effects.json`, fxlang, by key), with
//! the numbers of a grade and a Pokémon's EVs put in, and the stats a screen shows.
//!
//! **One rule per affix, one condition per strength.** battler's rule language can read a
//! Pokémon's stats but not its EVs, and an affix's effect state takes one word from the team (the
//! Veteran's type). So the strength is in the condition's *name* ([`BattlerId`]:
//! `affixswiftg3e126`), and the condition for a name is built from the affix's one rule with that
//! strength's numbers written in ([`Def::numbers_at`]). battler asks the data store for a
//! condition by name ([`crate::data`]), which asks [`condition`]: nothing in battler changes, and a
//! number is exact for every Pokémon.
//!
//! What a rule may say (docs/BATTLE_ENGINE.md "Engine 9: affixes"): `%name%` = one of the affix's
//! numbers (`%name_num%` / `%name_den%` its parts, `%name_inv%` one over it); `%id%` = this
//! condition's own name; a statement `"%reveal%"` = name the affix, once; `"%acts%"` = it does
//! something the player can see here ([`ACTS`]); a callback written as `{"grades": [1], "program": […]}`
//! exists at those grades only.

use std::collections::HashMap;
use std::sync::OnceLock;

use anyhow::{Context, Result, bail};
use battler_data::{ConditionData, Id};
use serde_json::{Map, Value};

use super::{Affixes, BattlerId, Def, Holder, Ratio, condition_name, holder, table};
use crate::stats::stats_for;

/// The rules (fxlang), compiled in.
const EFFECTS: &str = include_str!("../../data/affix_effects.json");

/// The rules by affix key, read once.
fn effects() -> &'static Map<String, Value> {
    static E: OnceLock<Map<String, Value>> = OnceLock::new();
    E.get_or_init(|| serde_json::from_str(EFFECTS).expect("engine/core/data/affix_effects.json is valid"))
}

/// Whether an affix has a rule for battle at all (Taught by Mew's is empty).
#[cfg(test)]
pub(super) fn acts(def: &super::Def) -> bool {
    effects()[&def.key]["callbacks"].as_object().is_some_and(|c| !c.is_empty())
}

/// Puts the numbers into one fxlang statement (`%chance%` → `1/10`, `%chance_num%` → `1`,
/// `%chance_den%` → `10`, `%chance_inv%` → `10`: one over it, `10/3` for `3/10`).
fn fill(line: &str, numbers: &Map<String, Value>) -> Result<String> {
    let mut out = line.to_owned();
    for (name, value) in numbers {
        // a word (`%id%`, a run effect's text) goes in as it stands; a number also by its parts
        let text = value.as_str().map_or_else(|| value.to_string(), str::to_owned);
        if let Some(ratio) = Ratio::read(value) {
            out = out
                .replace(&format!("%{name}_num%"), &ratio.num.to_string())
                .replace(&format!("%{name}_den%"), &ratio.den.to_string())
                .replace(&format!("%{name}_inv%"), &ratio.inverse());
        }
        out = out.replace(&format!("%{name}%"), &text);
    }
    if let Some(at) = out.find('%') {
        bail!("an unknown number in {:?} (at {at})", line);
    }
    Ok(out)
}

/// `"%acts%"`: the affix acts (`acts|mon:X,me,1|condition:Affix palkia`), said once a turn. Only for the
/// battle screen's effects (docs/BATTLE_ENGINE.md "Affix effects"): the game shows nothing of the line
/// itself. A rule whose own lines name the affix (`heal|…|from:condition:Affix cresselia`) needs none.
const ACTS: [&str; 2] =
    ["$effect_state.acted = $battle.turn", "log_custom_effect: acts $effect_state.target with_target"];
const ACTS_IF: &str = "if !$effect_state.acted.is_defined or $effect_state.acted != $battle.turn:";

/// Walks one callback's program: numbers filled in, `"%reveal%"` and `"%acts%"` expanded (also the
/// run effects' rules: crate::run_effects).
pub(crate) fn program(v: &Value, numbers: &Map<String, Value>) -> Result<Value> {
    Ok(match v {
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                if item.as_str() == Some("%reveal%") {
                    out.push(Value::from("if !$effect_state.shown:"));
                    out.push(serde_json::json!([
                        "$effect_state.shown = true",
                        "log_activate: $effect_state.target with_target"
                    ]));
                } else if item.as_str() == Some("%acts%") {
                    out.push(Value::from(ACTS_IF));
                    out.push(serde_json::json!(ACTS));
                } else {
                    out.push(program(item, numbers)?);
                }
            }
            Value::Array(out)
        }
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, item) in map {
                out.insert(k.clone(), program(item, numbers)?);
            }
            Value::Object(out)
        }
        Value::String(s) => Value::String(fill(s, numbers)?),
        other => other.clone(),
    })
}

/// An affix's rule as it stands at `grade`: a callback marked `"grades": […]` is left out at
/// every other grade, and at its own is the plain program it would be without the mark.
fn rule_at(def: &Def, grade: u8) -> Result<Value> {
    let rule = effects()
        .get(&def.key)
        .with_context(|| format!("affix {} ({}) has no rule in affix_effects.json", def.id, def.key))?;
    at_grade(def, rule.clone(), grade)
}

/// [`rule_at`] for a rule in hand.
fn at_grade(def: &Def, mut rule: Value, grade: u8) -> Result<Value> {
    let Some(callbacks) = rule.get_mut("callbacks").and_then(Value::as_object_mut) else { return Ok(rule) };
    let mut kept = Map::new();
    for (event, mut callback) in std::mem::take(callbacks) {
        if let Some(only) = callback.as_object_mut().and_then(|c| c.remove("grades")) {
            // a slip here (`"grades": 2` for `[2]`, a grade the affix hasn't got) would quietly
            // take the callback away: it stops the load instead
            let grades: Vec<u64> = only.as_array().into_iter().flatten().filter_map(Value::as_u64).collect();
            let listed = only.as_array().is_some_and(|list| list.len() == grades.len() && !list.is_empty());
            if !listed || grades.iter().any(|g| !(1..=u64::from(def.grades)).contains(g)) {
                bail!(
                    "{}: {event}'s \"grades\" must be a list of its grades (1 to {}), not {only}",
                    def.key,
                    def.grades
                );
            }
            if !grades.contains(&u64::from(grade)) {
                continue;
            }
            // (nothing but its program left: the program itself, as an unmarked callback is)
            if let Value::Object(rest) = &mut callback
                && rest.len() == 1
                && let Some(program) = rest.remove("program")
            {
                callback = program;
            }
        }
        kept.insert(event, callback);
    }
    *callbacks = kept;
    Ok(rule)
}

/// The condition for one affix at one strength, under the name `id` says.
fn build(def: &Def, id: BattlerId) -> Result<ConditionData> {
    let grade = id.grade.unwrap_or(def.was);
    let mut numbers = def.numbers_at(grade, id.evs);
    numbers.insert("id".to_owned(), Value::String(id.to_string()));
    let condition = program(&rule_at(def, grade)?, &numbers)?;
    let data = serde_json::json!({
        "name": condition_name(&def.key),
        "condition_type": "Condition",
        "no_copy": true,
        "condition": condition,
    });
    Ok(serde_json::from_value(data)?)
}

/// Every affix as a battler condition for the data store, at every grade without EVs: the name
/// without a grade (`affixswift`: the `was` grade) and each grade's own (`affixswiftg1` …).
///
/// **What this table is for**, beside [`condition`], which could build any of these too: it is
/// made when the engine loads, so a rule that doesn't build at one of its grades stops the load
/// (and every test) instead of a battle; and it holds all a trainer's or a wild Pokémon's affix
/// can be, so those battles (and the Foe AI's copies of any battle) never leave the table.
/// [`condition`] is for what can't be listed beforehand: a player's affix with EVs counted.
pub fn conditions() -> Result<HashMap<Id, ConditionData>> {
    let mut out = HashMap::new();
    for def in &table().affixes {
        let grades = (1..=def.grades).map(Some);
        for grade in std::iter::once(None).chain(grades) {
            let id = BattlerId { key: &def.key, grade, evs: 0 };
            let data = build(def, id).with_context(|| format!("affix {id}"))?;
            out.insert(Id::from(id.to_string()), data);
        }
    }
    Ok(out)
}

/// The condition battler asks for by the name `id` (`affixswiftg3e126`), built now: the way to a
/// strength with EVs, which [`conditions`] doesn't hold (the data store keeps what this gives:
/// `Data::affix_with_evs`). `None`: not the name of an affix at a strength it can have.
pub fn condition(id: &str) -> Result<Option<ConditionData>> {
    let Some(id) = BattlerId::parse(id) else { return Ok(None) };
    let Some(def) = table().by_key(id.key) else { return Ok(None) };
    let known_grade = id.grade.is_none_or(|g| g <= def.grades);
    let evs_fit = id.evs == 0 || !def.evs.is_empty();
    if !known_grade || !evs_fit {
        return Ok(None);
    }
    build(def, id).with_context(|| format!("affix {id}")).map(Some)
}

/// The callbacks that change a stat, with that stat's place in the game's order (HP, Attack,
/// Defense, Speed, Sp. Atk, Sp. Def).
const STAT_CALLBACKS: [(&str, &str, usize); 5] = [
    ("on_modify_atk", "atk", 1),
    ("on_modify_def", "def", 2),
    ("on_modify_spe", "spe", 3),
    ("on_modify_spa", "spa", 4),
    ("on_modify_spd", "spd", 5),
];

/// One affix's lasting change of one stat: times its number called `number`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StatBoost {
    affix: u8,
    stat: usize,
    number: String,
}

/// Every lasting stat change of the affixes, read from their rules: a stat callback that is the
/// one line `return $spe * %factor%`, with no condition. One that depends on the battle (the
/// Survivor's, below half its HP) isn't lasting. So a new affix written that way counts by itself.
fn lasting_boosts() -> &'static [StatBoost] {
    static B: OnceLock<Vec<StatBoost>> = OnceLock::new();
    B.get_or_init(|| {
        let mut out = Vec::new();
        for def in &table().affixes {
            let Some(callbacks) = effects().get(&def.key).and_then(|e| e.get("callbacks")) else { continue };
            for (callback, stat_name, stat) in STAT_CALLBACKS {
                let Some([line]) = callbacks.get(callback).and_then(|c| c.as_array()).map(Vec::as_slice)
                else {
                    continue;
                };
                // Rust note: `and_then` goes on only while there is a value: any step that finds
                // something else ends in `None`, and the callback is passed over.
                let number = line
                    .as_str()
                    .and_then(|l| l.strip_prefix(&format!("return ${stat_name} * %")))
                    .and_then(|l| l.strip_suffix('%'))
                    .filter(|name| def.numbers.contains_key(*name));
                if let Some(number) = number {
                    out.push(StatBoost { affix: def.id, stat, number: number.to_owned() });
                }
            }
        }
        out
    })
}

/// A Pokémon's stats with its affixes' lasting changes in, for the screens outside battle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AffixStats {
    /// Max HP, Attack, Defense, Speed, Sp. Atk, Sp. Def, as the battle uses them.
    pub stats: [u16; 6],
    /// The affix that changes each (0 = none, also when a low stat rounds back to what it was; the
    /// first when several do).
    pub by: [u8; 6],
}

/// A Pokémon as a screen works out its stats: what it is and how it was raised. Lists are in the
/// game's order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def).
#[derive(Debug, Clone, Copy, Default)]
pub struct Body<'a> {
    pub holder: Holder<'a>,
    pub level: u8,
    /// 0 Hardy … 24 Quirky.
    pub nature: u8,
    pub ivs: [u8; 6],
    pub evs: [u8; 6],
    /// The game's own numbers (they don't know about affixes).
    pub stats: [u16; 6],
}

/// The game's own stats of a Pokémon with the lasting changes of its affixes at their grades in, as
/// the battle has them: first the base stats an affix gives ([`Affixes::base_stats`]), then every
/// factor, rounded down as battler does. `evs_count`: it is a player's Pokémon, whose EVs make its
/// affixes stronger, as for [`Affixes::to_battler`] (a screen shows the player's own).
pub fn lasting_stats(set: &Affixes, body: &Body, evs_count: bool) -> AffixStats {
    let evs = evs_count.then(|| holder::named(body.evs));
    let mut out = AffixStats { stats: body.stats, by: [0; 6] };
    let with_base = |base| stats_for(body.holder.species, base, body.ivs, body.evs, body.nature, body.level);
    // the stats an affix's own base stats make, beside those the species' make
    // Rust note: `zip` on two `Option`s gives both values, or `None` when either is missing.
    let given = set.base_stats(&body.holder).zip(body.holder.own_base());
    let given = given.map(|((def, base), own)| (def, with_base(base), with_base(own)));
    for (stat, stored) in body.stats.into_iter().enumerate() {
        // (only a stat that changes: HP and a base stat left alone stay the game's own number)
        let raised = given.filter(|(_, stats, own)| stats[stat] != own[stat]);
        let from = raised.map_or(stored, |(_, stats, _)| stats[stat]);
        // every factor first, then rounded down once
        let (mut num, mut den) = (u128::from(from), 1u128);
        let mut first = raised.map_or(0, |(def, ..)| def.id);
        for (def, grade) in set.graded() {
            let counted = evs.as_ref().map_or(0, |evs| def.evs_counted(evs));
            for boost in lasting_boosts().iter().filter(|b| b.stat == stat && b.affix == def.id) {
                let Some(factor) = def.number(&boost.number, grade, counted) else { continue };
                num *= u128::from(factor.num);
                den *= u128::from(factor.den);
                if first == 0 {
                    first = def.id;
                }
            }
        }
        let now = u16::try_from(num / den).unwrap_or(u16::MAX);
        if first != 0 && now != stored {
            out.stats[stat] = now;
            out.by[stat] = first;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A callback marked with grades is there at those grades only, as the plain program; a mark
    /// that isn't a list of the affix's own grades stops the load.
    #[test]
    fn a_callback_marked_with_grades() {
        let swift = table().by_key("swift").unwrap();
        let rule = |grades: Value| {
            serde_json::json!({"callbacks": {
                "on_modify_spe": ["return $spe * 2"],
                "on_modify_atk": {"grades": grades, "program": ["return $atk * 2"]}
            }})
        };
        let marked = rule(serde_json::json!([2, 3]));
        let at = |grade: u8| at_grade(swift, marked.clone(), grade).unwrap()["callbacks"].clone();
        assert_eq!(at(1), serde_json::json!({"on_modify_spe": ["return $spe * 2"]}));
        for grade in [2, 3] {
            assert_eq!(at(grade)["on_modify_atk"], serde_json::json!(["return $atk * 2"]), "grade {grade}");
        }
        // a slip: not a list, an empty one, a grade it hasn't got, not a grade at all
        for wrong in
            [serde_json::json!(2), serde_json::json!([]), serde_json::json!([2, 4]), serde_json::json!(["2"])]
        {
            let why = at_grade(swift, rule(wrong.clone()), 1).unwrap_err().to_string();
            assert!(why.contains("swift") && why.contains("on_modify_atk"), "{wrong}: {why}");
        }
        // one-grade affixes take only [1]
        let jirachi = table().by_key("jirachi").unwrap();
        assert!(at_grade(jirachi, rule(serde_json::json!([1])), 1).is_ok());
        assert!(at_grade(jirachi, rule(serde_json::json!([2])), 1).is_err());
    }

    #[test]
    fn a_number_goes_into_a_rule_whole_and_by_its_parts() {
        let numbers: Map<String, Value> = serde_json::from_value(
            serde_json::json!({"x": "3/10", "y": 7, "z": "1/16", "id": "affixswiftg2"}),
        )
        .unwrap();
        let line = "%x% %x_num% %x_den% %x_inv% | %y% %y_inv% | %z_inv% | %id%";
        assert_eq!(fill(line, &numbers).unwrap(), "3/10 3 10 10/3 | 7 1/7 | 16 | affixswiftg2");
        assert!(fill("%nobody%", &numbers).is_err());
        assert!(fill("%id_num%", &numbers).is_err(), "a word has no parts");
    }
}
