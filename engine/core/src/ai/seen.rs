//! What the Foe AI has *seen* of the other side: only what the battle showed in public.
//!
//! The AI reads the battle's log as the player's screen shows it: a move someone used, an item
//! that showed itself (a Sitrus Berry eaten, Leftovers healing, Rocky Helmet), an ability that
//! announced itself (Intimidate, Levitate making a Ground move miss), which Pokémon came out.
//! Everything else about the other side (its other moves, its item, its ability, its EVs, its
//! bench) stays a guess (`view.rs` puts the guesses into the AI's copy of the battle).
//!
//! The log has private lines: after `split|side:N` comes the line only side N sees (exact HP),
//! then the public one. The tracker skips every private line, so it never matters which side
//! the AI is on.

use std::collections::{HashMap, HashSet};

/// What is known about one Pokémon of the other side.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Known {
    /// It has been out on the field (or named in the log): the AI knows it exists.
    pub appeared: bool,
    /// Moves it has used, as battler ids ("thunderbolt").
    pub moves: HashSet<String>,
    /// Its item showed itself (id), or was seen gone (`Some(None)`).
    pub item: Option<Option<String>>,
    /// Its ability showed itself (id).
    pub ability: Option<String>,
    /// Engine 9: its affixes that showed themselves (keys: "dialga", "veteran").
    pub affixes: HashSet<String>,
}

/// Everything seen so far, per (player id, the Pokémon's name in the log).
#[derive(Debug, Clone, Default)]
pub struct Seen {
    mons: HashMap<(String, String), Known>,
    /// The next log line is a private one (it came after `split`).
    skip_next: bool,
}

/// battler's id for a name: lower case, letters and digits only ("Sitrus Berry" → "sitrusberry").
pub fn to_id(name: &str) -> String {
    name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

/// A log line's fields: `kind|key:value|flag|…` → ("kind", [(key, value)]).
fn fields(line: &str) -> (&str, Vec<(&str, &str)>) {
    let mut parts = line.split('|');
    let kind = parts.next().unwrap_or("");
    // Rust note: `split_once` cuts at the first ':' only, so "from:item:Leftovers" becomes
    // ("from", "item:Leftovers").
    let kv = parts.map(|p| p.split_once(':').unwrap_or((p, ""))).collect();
    (kind, kv)
}

/// "Charizard,me,1" (a Pokémon's position details) → (player "me", name "Charizard").
fn who(details: &str) -> Option<(String, String)> {
    let mut parts = details.split(',');
    let name = parts.next()?.to_owned();
    let player = parts.next()?.to_owned();
    Some((player, name))
}

impl Seen {
    pub fn new() -> Self {
        Self::default()
    }

    /// What is known about one Pokémon (an empty record if nothing).
    pub fn get(&self, player: &str, name: &str) -> Known {
        self.mons.get(&(player.to_owned(), name.to_owned())).cloned().unwrap_or_default()
    }

    fn entry(&mut self, key: (String, String)) -> &mut Known {
        let known = self.mons.entry(key).or_default();
        known.appeared = true;
        known
    }

    /// Reads new log lines (call it with every line the battle writes, in order).
    pub fn observe(&mut self, lines: &[String]) {
        for line in lines {
            if self.skip_next {
                self.skip_next = false;
                continue;
            }
            let (kind, kv) = fields(line);
            if kind == "split" {
                self.skip_next = true;
                continue;
            }
            let get = |k: &str| kv.iter().find(|(key, _)| *key == k).map(|(_, v)| *v);
            let mon = get("mon").and_then(who);
            let of = get("of").and_then(who);
            // a switch in names the Pokémon by player + name
            if matches!(kind, "switch" | "drag" | "appear")
                && let (Some(player), Some(name)) = (get("player"), get("name"))
            {
                self.entry((player.to_owned(), name.to_owned()));
            }
            if let Some(m) = &mon {
                self.entry(m.clone());
            }
            if kind == "move"
                && let (Some(m), Some(name)) = (&mon, get("name"))
                && get("from").is_none()
            {
                // a move called by another (Metronome) isn't one of its own
                self.entry(m.clone()).moves.insert(to_id(name));
            }
            if matches!(kind, "item" | "itemend" | "itemstart")
                && let (Some(m), Some(item)) = (&mon, get("item"))
            {
                let gone = kind == "itemend";
                self.entry(m.clone()).item = Some(if gone { None } else { Some(to_id(item)) });
            }
            if matches!(kind, "ability" | "abilitystart")
                && let (Some(m), Some(ability)) = (&mon, get("ability"))
            {
                self.entry(m.clone()).ability = Some(to_id(ability));
            }
            // Engine 9: an affix acting (`activate|mon:X|condition:Affix dialga`), or a line it
            // caused (`heal|…|from:condition:Affix cresselia`: counted for `mon` and `of`; only an
            // affix the Pokémon really has is ever used, so naming one too many does no harm)
            if kind == "activate"
                && let (Some(m), Some(key)) = (&mon, get("condition").and_then(crate::affixes::key_in_log))
            {
                self.entry(m.clone()).affixes.insert(key.to_owned());
            }
            if let Some(key) = get("from").and_then(crate::affixes::key_in_log) {
                for owner in [&mon, &of].into_iter().flatten() {
                    self.entry(owner.clone()).affixes.insert(key.to_owned());
                }
            }
            // "from:item:Leftovers" / "from:ability:Rough Skin" belong to `of` (else `mon`)
            if let Some(from) = get("from") {
                let owner = of.clone().or_else(|| mon.clone());
                if let Some(owner) = owner {
                    if let Some(item) = from.strip_prefix("item:") {
                        let known = self.entry(owner.clone());
                        if known.item.is_none() {
                            known.item = Some(Some(to_id(item)));
                        }
                    } else if let Some(ability) = from.strip_prefix("ability:") {
                        self.entry(owner).ability = Some(to_id(ability));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_moves_items_and_abilities_but_not_private_lines() {
        let mut seen = Seen::new();
        let lines: Vec<String> = [
            "switch|player:me|position:1|name:Tepig|health:20/20",
            "split|side:0",
            "damage|mon:Tepig,me,1|health:13/20",
            "damage|mon:Tepig,me,1|health:65/100",
            "move|mon:Tepig,me,1|name:Ember|target:Patrat,foe,1",
            "move|mon:Tepig,me,1|name:Tackle|from:move:Metronome",
            "item|mon:Tepig,me,1|item:Sitrus Berry",
            "damage|mon:Patrat,foe,1|from:item:Rocky Helmet|of:Tepig,me,1",
            "ability|mon:Tepig,me,1|ability:Blaze",
        ]
        .iter()
        .map(std::string::ToString::to_string)
        .collect();
        seen.observe(&lines);
        let tepig = seen.get("me", "Tepig");
        assert!(tepig.appeared);
        assert_eq!(tepig.moves, HashSet::from(["ember".to_owned()]));
        assert_eq!(tepig.item, Some(Some("sitrusberry".to_owned())));
        assert_eq!(tepig.ability.as_deref(), Some("blaze"));
        assert!(seen.get("foe", "Patrat").appeared);
        assert!(!seen.get("me", "Snivy").appeared);
    }

    #[test]
    fn reads_affixes_that_showed_themselves() {
        let mut seen = Seen::new();
        let lines: Vec<String> = [
            "activate|mon:Lillipup,foe,1|condition:Affix dialga",
            "heal|mon:Patrat,foe,2|from:condition:Affix cresselia|health:10/20",
        ]
        .iter()
        .map(std::string::ToString::to_string)
        .collect();
        seen.observe(&lines);
        assert_eq!(seen.get("foe", "Lillipup").affixes, HashSet::from(["dialga".to_owned()]));
        assert!(seen.get("foe", "Patrat").affixes.contains("cresselia"));
    }
}
