//! battle_data.tsv: the overlays' names, text and numbers (the battle panel, shop / bag, route
//! Pokédex, summary, stat training, team preview), line for line what the Mac's
//! tools/gen_battle_data.py `write` makes from the same built ROM.
//!
//! Most lines come from the ROM (Nintendo's text and data, so they may only be made on the
//! player's device); a few come from Duotone's own files, compiled into this library
//! (`include_str!`): the type chart (src/types.json), the Mega Stones (src/items.json), the
//! affixes (src/affixes.json), the level cap (src/level_cap.json) and the sprite layout
//! (src/species.json). Line kinds and their columns are listed in gen_battle_data.py's docstring.
//!
//! Not made here: `F` and `P` lines (the developer's "Test battles" list, made from the
//! git-ignored artwork/ folder on the Mac). The app works without them (the list is empty).

use serde_json::Value;

use crate::Error;
use crate::nds::{Narc, Rom, le16};
use crate::text::{self, has_text, squash, squash_lines};

pub(crate) const TYPES_JSON: &str = include_str!("../../../src/types.json");
pub(crate) const ITEMS_JSON: &str = include_str!("../../../src/items.json");
const AFFIXES_JSON: &str = include_str!("../../../src/affixes.json");
const LEVEL_CAP_JSON: &str = include_str!("../../../src/level_cap.json");
const SPECIES_JSON: &str = include_str!("../../../src/species.json");
/// Who made each fan-made battle sprite (tools/sprite_credits.py from docs/legal/sprite_credits.csv):
/// its V lines go into battle_data.tsv as they are (tools/gen_battle_data.py credit_lines).
const SPRITE_CREDITS_TSV: &str = include_str!("../../../src/sprite_credits.tsv");
/// Every Duotone file compiled in (their fingerprint goes in the stamp: lib.rs `needed`).
pub(crate) const INPUTS: [&str; 5] = [TYPES_JSON, ITEMS_JSON, AFFIXES_JSON, LEVEL_CAP_JSON, SPECIES_JSON];

/// The 17 types' names as the T lines give them (gen_battle_data.py TYPE_NAMES: the game's
/// own types, no Fairy; the island's catalog has its own list, duo_pocket's `Type::NAMES`).
const TYPE_NAMES: [&str; 17] = [
    "Normal", "Fighting", "Flying", "Poison", "Ground", "Rock", "Bug", "Ghost", "Steel", "Fire", "Water",
    "Grass", "Electric", "Psychic", "Ice", "Dragon", "Dark",
];

// System text files (a/0/0/2) holding name tables (tools/common.py TEXT_TABLES) and others.
const ITEM_NAMES: usize = 64;
const SPECIES_NAMES: usize = 90;
const ABILITY_NAMES: usize = 374;
const TRAINER_NAMES: usize = 382;
const TRAINER_CLASSES: usize = 383;
const MOVE_NAMES: usize = 403;
const MOVE_DESCRIPTIONS: usize = 402;
const ITEM_DESCRIPTIONS: usize = 63;
const PLACE_NAMES: usize = 109;

/// Move targets by number (tools/data/moves.py TARGETS).
const TARGETS: [&str; 14] = [
    "adjacent",
    "self_or_ally",
    "ally",
    "adjacent_foe",
    "all_adjacent",
    "all_adjacent_foes",
    "user_party",
    "self",
    "everyone",
    "random_foe",
    "field",
    "foe_side",
    "user_side",
    "counter",
];

/// Wild encounter slot groups (tools/data/encounters.py GROUPS) and their chances.
const GROUPS: [(&str, usize); 7] = [
    ("grass", 12),
    ("dark_grass", 12),
    ("rustling_grass", 12),
    ("surf", 5),
    ("surf_ripples", 5),
    ("fishing", 5),
    ("fishing_ripples", 5),
];
const GRASS_CHANCES: [u32; 12] = [20, 20, 10, 10, 10, 10, 5, 5, 4, 4, 1, 1];
const WATER_CHANCES: [u32; 5] = [60, 30, 5, 4, 1];
const SEASON_SIZE: usize = 232;
const TRAINER_SCRIPT: usize = 3000;

/// A JSON value printed the way Python's f-string prints what `json.loads` gave: strings bare,
/// numbers as written.
fn py(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Null => "None".to_string(),
        other => other.to_string(),
    }
}

fn parse(name: &str, json: &str) -> Result<Value, Error> {
    serde_json::from_str(json).map_err(|e| Error::new(format!("{name} (compiled in): {e}")))
}

/// Python's truthiness of a JSON value (`if a.get("retired"):`).
fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// The type chart from src/types.json (tools/types_data.py `chart`): count × count values,
/// attacker rows; 0 no effect, 2 not very effective, 4 normal, 8 super effective.
pub(crate) fn type_chart() -> Result<Vec<Vec<u8>>, Error> {
    let types = parse("src/types.json", TYPES_JSON)?;
    let types = types["types"].as_array().ok_or_else(|| Error::new("src/types.json has no types"))?;
    let index = |name: &Value| types.iter().position(|t| &t["name"] == name);
    let mut chart = vec![vec![4u8; types.len()]; types.len()];
    for (a, t) in types.iter().enumerate() {
        for (key, value) in [("super_effective", 8), ("not_very_effective", 2), ("no_effect", 0)] {
            for other in t[key].as_array().into_iter().flatten() {
                let d = index(other)
                    .ok_or_else(|| Error::new(format!("src/types.json: unknown type {other}")))?;
                chart[a][d] = value;
            }
        }
    }
    Ok(chart)
}

/// Everything the lines need from the ROM, read once.
struct Game {
    system: Narc,
    species: Vec<String>,
    items: Vec<String>,
}

/// Name `i` of a table, or "#i" past its end (tools/data/names.py `name`).
fn name(table: &[String], i: usize) -> String {
    table.get(i).cloned().unwrap_or_else(|| format!("#{i}"))
}

/// battle_data.tsv's text, made from a built Duotone ROM.
pub fn make(rom: &Rom) -> Result<String, Error> {
    let system = rom.narc("a/0/0/2")?;
    let species = text::lines(system.get(SPECIES_NAMES));
    let items = text::lines(system.get(ITEM_NAMES));
    let game = Game { system, species, items };
    let mut out: Vec<String> = TYPE_NAMES.iter().enumerate().map(|(i, t)| format!("T\t{i}\t{t}")).collect();
    move_lines(rom, &game, &mut out)?;
    out.push(limits_line(rom)?);
    for (i, n) in game.species.iter().enumerate() {
        out.push(format!("S\t{i}\t{n}").replace('\n', " "));
    }
    mega_lines(&game, &mut out)?;
    let personal = rom.narc("a/0/1/6")?;
    for i in 0..personal.len() {
        let rec = personal.get(i);
        if rec.len() != 76 || i >= game.species.len() {
            continue;
        }
        out.push(format!("B\t{i}\t{} {} {} {} {} {}", rec[0], rec[1], rec[2], rec[3], rec[4], rec[5]));
        out.push(format!("W\t{i}\t{}", rec[21]));
        out.push(format!("Y\t{i}\t{} {}", rec[6], rec[7]));
    }
    for (a, row) in type_chart()?.iter().enumerate() {
        let row: Vec<String> = row.iter().map(std::string::ToString::to_string).collect();
        out.push(format!("C\t{a}\t{}", row.join(" ")));
    }
    item_lines(rom, &game, &mut out)?;
    route_lines(rom, &game, &mut out)?;
    trainer_lines(rom, &game, &mut out)?;
    summary_lines(rom, &game, &mut out)?;
    sprite_form_lines(&personal, &mut out)?;
    out.extend(SPRITE_CREDITS_TSV.lines().filter(|l| l.starts_with("V\t")).map(str::to_string));
    let mut text = out.join("\n");
    text.push('\n');
    Ok(text)
}

/// M lines: every move's name, type, category, power, target, accuracy, PP, priority and
/// description (a/0/2/1: 36 bytes a move, tools/data/moves.py).
fn move_lines(rom: &Rom, game: &Game, out: &mut Vec<String>) -> Result<(), Error> {
    let names = text::lines(game.system.get(MOVE_NAMES));
    let descs = text::lines(game.system.get(MOVE_DESCRIPTIONS));
    let moves = rom.narc("a/0/2/1")?;
    for i in 0..moves.len() {
        let m = moves.get(i);
        if m.len() != 36 {
            continue;
        }
        let category = match m[2] {
            0 => "status".to_string(),
            1 => "physical".to_string(),
            2 => "special".to_string(),
            n => n.to_string(),
        };
        let target =
            TARGETS.get(m[20] as usize).map_or_else(|| m[20].to_string(), std::string::ToString::to_string);
        let desc = descs.get(i).map_or_default(|d| squash(&d.replace('\t', " ")));
        out.push(format!(
            "M\t{i}\t{}\t{}\t{category}\t{}\t{target}\t{}\t{}\t{}\t{desc}",
            name(&names, i).replace('\t', " "),
            m[0],
            m[3],
            m[4],
            m[5],
            m[6] as i8
        ));
    }
    Ok(())
}

/// G lines: a Mega Stone (item id) → its species and the form it gives (src/items.json).
fn mega_lines(game: &Game, out: &mut Vec<String>) -> Result<(), Error> {
    let data = parse("src/items.json", ITEMS_JSON)?;
    let first = data["first_id"].as_i64().unwrap_or(0);
    // Python's {name.lower(): i}: the last species with a name wins
    let find = |s: &str| game.species.iter().rposition(|n| n.to_lowercase() == s);
    for (k, e) in data["items"].as_array().into_iter().flatten().enumerate() {
        let Some(m) = e.get("mega").filter(|m| truthy(Some(m))) else { continue };
        let species = m.get("species").map_or_default(py).to_lowercase();
        if let Some(sp) = find(&species) {
            let form = m.get("form").map_or_else(|| "1".into(), py);
            out.push(format!("G\t{}\t{sp}\t{form}", first + k as i64));
        }
    }
    Ok(())
}

/// I lines: item names, descriptions, prices and battle bag pockets.
fn item_lines(rom: &Rom, game: &Game, out: &mut Vec<String>) -> Result<(), Error> {
    let descs = text::lines(game.system.get(ITEM_DESCRIPTIONS));
    let data = rom.narc("a/0/2/4")?;
    for (i, n) in game.items.iter().enumerate() {
        let d = descs.get(i).map_or_default(|d| squash(&d.replace('\t', " ")));
        let rec = data.get(i);
        let price = if rec.len() >= 2 { le16(rec, 0) as u32 * 10 } else { 0 };
        let pockets = if rec.len() >= 10 { le16(rec, 8) >> 11 } else { 0 };
        if has_text(n) {
            out.push(format!("I\t{i}\t{}\t{d}\t{price}\t{pockets}", squash(&n.replace('\t', " "))));
        }
    }
    Ok(())
}

/// Z, Q, R and E lines: zones with their place names, every place name, the trainers on each
/// map, and what each wild encounter file holds.
fn route_lines(rom: &Rom, game: &Game, out: &mut Vec<String>) -> Result<(), Error> {
    let places: Vec<String> =
        text::lines(game.system.get(PLACE_NAMES)).iter().map(|s| s.replace(['\n', '\t'], " ")).collect();
    let zones_narc = rom.narc("a/0/1/2")?;
    let zones = zones_narc.get(0);
    let events = rom.narc("a/1/2/6")?;
    let trainer_count = rom.narc("a/0/9/1")?.len();
    let headers: Vec<&[u8]> =
        (0..zones.len().saturating_sub(47).div_ceil(48)).map(|z| &zones[48 * z..48 * z + 48]).collect();
    for (zone, h) in headers.iter().enumerate() {
        let e = le16(h, 20) & 0x1FFF;
        let loc = (le16(h, 26) & 0xFF) as usize;
        let place = places.get(loc).cloned().unwrap_or_else(|| format!("Zone {zone}"));
        let e = if e == 0x1FFF { -1 } else { e as i32 };
        out.push(format!("Z\t{zone}\t{e}\t{place}"));
    }
    for (k, nm) in places.iter().enumerate() {
        if has_text(nm) {
            out.push(format!("Q\t{k}\t{nm}"));
        }
    }
    for (zone, h) in headers.iter().enumerate() {
        let trainers = zone_trainers(events.get(le16(h, 22) as usize), trainer_count);
        if !trainers.is_empty() {
            let ids: Vec<String> = trainers.iter().map(std::string::ToString::to_string).collect();
            out.push(format!("R\t{zone}\t{}", ids.join(",")));
        }
    }
    let enc = rom.narc("a/1/2/7")?;
    for e in 0..enc.len() {
        let buf = enc.get(e);
        if buf.is_empty() || buf.len() % SEASON_SIZE != 0 {
            continue;
        }
        for s in 0..buf.len() / SEASON_SIZE {
            let d = &buf[s * SEASON_SIZE..(s + 1) * SEASON_SIZE];
            let mut pos = 8;
            for (g, &(group, count)) in GROUPS.iter().enumerate() {
                let start = pos;
                pos += 4 * count;
                if d[g] == 0 {
                    continue;
                }
                let chances: &[u32] = if count == 12 { &GRASS_CHANCES } else { &WATER_CHANCES };
                // (species, lowest level, highest, summed chance) in the order first seen
                let mut merged: Vec<(u16, u8, u8, u32)> = vec![];
                for (k, &chance) in chances.iter().enumerate() {
                    let o = start + 4 * k;
                    let (sp, lo, hi) = (le16(d, o) & 0x7FF, d[o + 2], d[o + 3]);
                    if sp == 0 {
                        continue;
                    }
                    match merged.iter_mut().find(|m| m.0 == sp) {
                        Some(m) => {
                            m.1 = m.1.min(lo);
                            m.2 = m.2.max(hi);
                            m.3 += chance;
                        }
                        None => merged.push((sp, lo, hi, chance)),
                    }
                }
                for (sp, lo, hi, ch) in merged {
                    out.push(format!("E\t{e}\t{s}\t{group}\t{sp}\t{lo}\t{hi}\t{ch}"));
                }
            }
        }
    }
    Ok(())
}

/// Trainer ids of a map's people (an overworld trainer runs script 3000 + its id). Events
/// file: u32 size, u8 counts (furniture 20 B each, then people 36 B each, …).
fn zone_trainers(events: &[u8], trainer_count: usize) -> Vec<usize> {
    if events.len() < 8 {
        return vec![];
    }
    let (nf, nn) = (events[4] as usize, events[5] as usize);
    let off = 8 + nf * 20;
    let mut ids = vec![];
    for k in 0..nn {
        if off + (k + 1) * 36 > events.len() {
            break;
        }
        let script = le16(events, off + k * 36 + 10) as usize;
        if TRAINER_SCRIPT < script && script < TRAINER_SCRIPT + trainer_count {
            ids.push(script - TRAINER_SCRIPT);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// N lines: each trainer's class and name.
fn trainer_lines(rom: &Rom, game: &Game, out: &mut Vec<String>) -> Result<(), Error> {
    let classes = text::lines(game.system.get(TRAINER_CLASSES));
    let names = text::lines(game.system.get(TRAINER_NAMES));
    let data = rom.narc("a/0/9/1")?;
    for i in 1..data.len() {
        let buf = data.get(i);
        if buf.len() < 2 {
            continue;
        }
        let cls = name(&classes, buf[1] as usize).replace('\t', " ");
        let nm = name(&names, i).replace('\t', " ");
        out.push(format!("N\t{i}\t{cls}\t{nm}").replace('\n', " "));
    }
    Ok(())
}

/// A lines: each affix of src/affixes.json that isn't retired.
fn affix_lines(affixes: &Value, out: &mut Vec<String>) {
    for a in affixes["affixes"].as_array().into_iter().flatten() {
        if truthy(a.get("retired")) {
            continue;
        }
        let subtitle = a.get("subtitle").map(py).filter(|s| !s.is_empty());
        out.push(format!(
            "A\t{}\t{}\t{}\t{}\t{}{}",
            py(&a["id"]),
            py(&a["kind"]),
            a.get("weight").map_or_else(|| "common".into(), py),
            squash(&a.get("name").map_or_else(String::new, py)),
            squash_lines(&a.get("text").map_or_else(String::new, py)),
            subtitle.map_or_else(String::new, |s| format!("\t{}", squash(&s)))
        ));
    }
}

/// A, K and L lines: the affixes, ability names and the level cap per badge count.
fn summary_lines(rom: &Rom, game: &Game, out: &mut Vec<String>) -> Result<(), Error> {
    affix_lines(&parse("src/affixes.json", AFFIXES_JSON)?, out);
    for (i, n) in text::lines(game.system.get(ABILITY_NAMES)).iter().enumerate() {
        if has_text(n) {
            out.push(format!("K\t{i}\t{}", squash(n)));
        }
    }
    let cfg = parse("src/level_cap.json", LEVEL_CAP_JSON)?;
    if truthy(cfg.get("enabled")) {
        let mut who: Vec<i64> =
            cfg["leaders"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
        who.extend(cfg["league"].as_i64());
        let data = rom.narc("a/0/9/1")?;
        let parties = rom.narc("a/0/9/2")?;
        let mut caps = vec![];
        for &t in &who {
            caps.push(highest_level(data.get(t as usize), parties.get(t as usize)));
        }
        if caps.len() == 9 && caps.windows(2).all(|w| w[0] <= w[1]) {
            for b in 0..caps.len().min(who.len()) {
                out.push(format!("L\t{b}\t{}\t{}", caps[b], who[b]));
            }
        }
    }
    Ok(())
}

/// The highest level on a trainer's team: a/0/9/2 members are 8 bytes, + 2 with held items
/// (trainer data byte 0 bit 1), + 8 with moves (bit 0); the level is byte 2.
fn highest_level(trainer: &[u8], party: &[u8]) -> u8 {
    let flags = trainer.first().copied().unwrap_or(0);
    let size = 8 + if flags & 2 != 0 { 2 } else { 0 } + if flags & 1 != 0 { 8 } else { 0 };
    let count = (trainer.get(3).copied().unwrap_or(0) as usize).min(party.len() / size);
    (0..count).map(|k| party[k * size + 2]).max().unwrap_or(0)
}

/// The H line: the species count (src/species.json) and the last move's number (the move data
/// archive's last entry), the limits the battle panel goes by.
fn limits_line(rom: &Rom) -> Result<String, Error> {
    let s = parse("src/species.json", SPECIES_JSON)?;
    let count = s["count"].as_u64().unwrap_or(0);
    let last_move = rom.narc("a/0/2/1")?.len().saturating_sub(1);
    Ok(format!("H\t{count}\t{last_move}"))
}

/// X lines: where each alternate form's (and the Eggs') battle sprite lives in a/0/0/4.
fn sprite_form_lines(personal: &Narc, out: &mut Vec<String>) -> Result<(), Error> {
    let s = parse("src/species.json", SPECIES_JSON)?;
    let count = s["count"].as_u64().unwrap_or(0) as usize;
    let egg = s["egg_sprite"].as_i64().unwrap_or(0);
    let form_start = s["sprites"]["form_start"].as_i64().unwrap_or(0);
    let rare_start = s["sprites"]["rare_form_start"].as_i64().unwrap_or(0);
    for k in 0..2 {
        let b = 20 * (egg + k);
        out.push(format!("X\t-1\t{k}\t{b}\t{}\t{}", b + 18, b + 19));
    }
    for i in 0..personal.len().min(count + 1) {
        let rec = personal.get(i);
        if rec.len() != 76 || rec[32] < 2 {
            continue;
        }
        let palette_only = rec[33] >> 6 == 2;
        let form_sprite = le16(rec, 30) as i64;
        for form in 1..rec[32] as i64 {
            let slot = form_sprite + form - 1;
            if palette_only {
                let p = rare_start + 2 * slot;
                out.push(format!("X\t{i}\t{form}\t{}\t{p}\t{}", 20 * i, p + 1));
            } else {
                let base = form_start + 20 * slot;
                out.push(format!("X\t{i}\t{form}\t{base}\t{}\t{}", base + 18, base + 19));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// The same affixes and lines as tests/test_affix_lines.py reads: the Mac's build and the player's
    /// device write one file.
    #[test]
    fn an_affixs_line_is_the_one_the_macs_build_writes() {
        let case = include_str!("../tests/data/affix_lines.json");
        let case: serde_json::Value = serde_json::from_str(case).unwrap();
        let mut lines = Vec::new();
        super::affix_lines(&case, &mut lines);
        assert_eq!(serde_json::json!(lines), case["lines"]);
    }

    #[test]
    fn chart_has_fairy() {
        let chart = super::type_chart().unwrap();
        assert_eq!(chart.len(), 18);
        assert_eq!(chart[15][17], 0, "Dragon does nothing to Fairy");
        assert_eq!(chart[17][15], 8, "Fairy beats Dragon");
    }

    #[test]
    fn trainers_on_a_map() {
        // one piece of furniture, two people: scripts 3005 and 2999
        let mut ev = vec![0u8; 8 + 20 + 72];
        ev[4] = 1;
        ev[5] = 2;
        ev[8 + 20 + 10] = (3005 % 256) as u8;
        ev[8 + 20 + 11] = (3005 / 256) as u8;
        ev[8 + 20 + 36 + 10] = (2999 % 256) as u8;
        ev[8 + 20 + 36 + 11] = (2999 / 256) as u8;
        assert_eq!(super::zone_trainers(&ev, 800), vec![5]);
    }
}
