//! The translator: the engine's log lines → the game's server commands.
//!
//! battler (the battle engine) tells what happened in a turn as log lines
//! (`move|mon:Tepig,me,1|name:Tackle|target:Patrat,foe,1`, `damage|mon:…|health:9/21`,
//! `faint|mon:…`). The game's battle clients are told the same thing as server commands
//! ([`crate::scq`]): state commands that keep their copy of the Pokémon right, things to show,
//! and numbered messages. This module turns the first into the second, so the game's own battle
//! screens play the engine's battle.
//!
//! **This is the only translator.** It began as a line-for-line port of the Python one
//! (`tools/engine/translate.py`, removed in Refactor 7), and `tests/translate.rs` still carries
//! every one of that copy's line → command pairs. The table of every log line kind and how each sequence
//! was found (captured from the game's own server) is docs/BATTLE_ENGINE.md "Engine 2: log lines
//! → server commands".
//!
//! ```ignore
//! let mut t = Translator::new(Arc::new(lookup), players);   // who is who: Player, Mon
//! t.translate(&opening, false);                   // follow along without writing (`emit` false)
//! let out = t.translate(&lines, true);            // one chunk of the log (up to the next request)
//! let data = scq::encode(&out.commands)?;         // -> adapter command 8
//! out.unmapped                                    // lines shown only generically, or not at all
//! ```

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use duo_engine::affixes;
use duo_engine::names::battler_id;
use duo_engine::party::Stats;

use crate::lookup::Lookup;
use crate::loot;
use crate::scq::Command;
use crate::scq::id::*;

// Round 4's cases (docs/BATTLE_ENGINE.md "Round 4") live in their own file, translate/round4.rs.
mod round4;
// Engine 8's cases (docs/BATTLE_ENGINE.md "Engine 8"): newer moves and effects in the game's words.
mod engine8;
mod engine9;
mod runs;

// --- The game's numbers (US Black 2; found by capturing the game's own server) ---------------

// standard messages (battle text file 19; server command 0x5A)
pub const STD_FAILED: u32 = 71; // "But it failed!"
pub const STD_GOT_AWAY: u32 = 72; // "Got away safely!" (sent as 0x5C with sound effect 1386)
pub const STD_CANT_ESCAPE: u32 = 73; // "Couldn't get away!"
pub const STD_SUPER: u32 = 78; // "It's super effective!"
pub const STD_RESISTED: u32 = 79; // "It's not very effective..."
pub const STD_CONFUSION_HIT: u32 = 80;
/// "X moved to the center!" (battle text set 231, argument: the Pokémon; a triple's Shift)
pub const SET_MOVED_TO_CENTER: u32 = 231; // "It hurt itself in its confusion!" (argument: the Pokémon)
pub const STD_CRIT: u32 = 81; // "A critical hit!"
pub const STD_OHKO: u32 = 97; // "It's a one-hit KO!"
pub const STD_NOTHING: u32 = 102; // "But nothing happened!"
pub const STD_EXP: u32 = 42; // "X gained N Exp. Points!" (Pokémon, amount)
pub const STD_HIT_TIMES: u32 = 32; // "Hit N time(s)!"
pub const STD_TRICK_ROOM_OVER: u32 = 116; // "The twisted dimensions returned to normal!"
pub const SE_RUN: u32 = 1386;

// set messages (battle text file 18; command 0x5B: the "our Pokémon" line's number, the game
// adds 1 (wild) or 2 (the foe's) from the Pokémon in the first argument)
pub const SET_FAINTED: u32 = 0;
pub const SET_STAT_UP: u32 = 27; // (Pokémon, stat, stages)
pub const SET_STAT_DOWN: u32 = 90;
pub const SET_STAT_MAX: u32 = 153; // (Pokémon, stat): "won't go any higher!"
pub const SET_STAT_MIN: u32 = 174; // (Pokémon, stat): "won't go any lower!"
pub const SET_NO_AFFECT: u32 = 210; // "It doesn't affect X..."
/// "It's super effective on X!" / "on X and Y!" / "on X, Y, and Z!" (IDs as arguments)
pub const SET_SUPER_ON: [u32; 3] = [6, 9, 12];
/// "It's not very effective on X." (captured: 15 with one ID)
pub const SET_RESISTED_ON: [u32; 3] = [15, 18, 21];
pub const SET_CRIT_ON: u32 = 384; // "A critical hit on X!"
pub const SET_AVOIDED: u32 = 213; // "X avoided the attack!"
pub const SET_STATUS_RESTORED: u32 = 228; // "X's status was restored!" (generic cure)
pub const SET_FLINCHED: u32 = 363;
pub const SET_RECOIL: u32 = 378;
pub const SET_HP_RESTORED: u32 = 387;
pub const SET_SANDSTORM_HURT: u32 = 396;
pub const SET_HAIL_HURT: u32 = 399;
pub const SET_PROTECTED: u32 = 517; // "X protected itself!" when it uses Protect
pub const SET_PROTECTED_FROM: u32 = 523; // the same words when it then stops an attack
pub const SET_SEALED: u32 = 589; // "X can't use the sealed Y!" (Imprison: ID, move)
pub const SET_WIDE_GUARD_FROM: u32 = 797; // "Wide Guard protected X!" when it stops a move
pub const SET_QUICK_GUARD_FROM: u32 = 800; // "Quick Guard protected X!" when it stops a move
pub const STD_WIDE_GUARD: u32 = 160; // "Wide Guard protected your team!" (+ the side: the client picks "the foe's")
pub const STD_QUICK_GUARD: u32 = 162; // "Quick Guard protected your team!"
pub const SET_LEECH_SEEDED: u32 = 607;
pub const SET_LEECH_SAP: u32 = 610;
pub const SET_MUST_RECHARGE: u32 = 848;
pub const SET_DRAINED: u32 = 899;
pub const SET_ITEM_RESTORED_HP: u32 = 908; // (Pokémon, item)
pub const SET_ITEM_LITTLE_HP: u32 = 914; // (Pokémon, item): Leftovers
pub const SET_ROCKY_HELMET: u32 = 424;
pub const SET_LIFE_ORB: u32 = 1013;
pub const SET_BRACED: u32 = 511; // Endure
pub const SET_ENDURED: u32 = 514;
pub const SET_PUMPED: u32 = 1041; // Focus Energy
pub const SET_TWISTED: u32 = 857; // Trick Room
pub const SET_SPIKES_HURT: u32 = 851;
pub const SET_STONES_HURT: u32 = 854;
pub const LEECH_SEED: u32 = 18; // its "move condition" number (0x0F: ID, 18, 1)
pub const ANIM_LEECH_SEED: u32 = 629; // 0x4E (the seeder's position, the seeded one's, 629)
pub const COUNTER_PROTECT: u32 = 3; // 0x25 (ID, 3, n): Protect-like moves used n times in a row
pub const CONFUSION: u32 = 6; // a "move condition" like the statuses, no icon
pub const CONFUSION_CONT: u32 = 196;
pub const ANIM_CONFUSED: u32 = 603;
pub const SET_CONFUSED: u32 = 345;
pub const SET_IS_CONFUSED: u32 = 348;
pub const SET_CONFUSION_OVER: u32 = 351;
pub const ANIM_HEAL: u32 = 611;
pub const ANIM_WEATHER_HURT: u32 = 656; // 0x4D at each Pokémon a hail / sandstorm hurts
pub const ANIM_WEATHER_TURN: u32 = 597; // 0x4C once after them
pub const NO_TARGET: u32 = 6; // a move with no chosen target position
pub const SWITCH_OUT_EFFECT: u32 = 620; // 0x3C's second argument
pub const WIN_BGM: u32 = 1148; // 0x55: the wild battle's win music

/// A status condition: its number in commands 0x0F / 0x35, the "continues how" word the game's
/// server sends with it, the animation at the Pokémon (0x4D) and its messages.
#[derive(Debug, Clone, Copy)]
struct StatusInfo {
    number: u32,
    cont: u32,
    anim: u32,
    set_msg: u32,       // "X was poisoned!"
    hurt_msg: u32,      // "X was hurt by poison!" (0: none)
    cant_msg: u32,      // "X is paralyzed! It can't move!" (0: none)
    cured_msg: u32,     // "X was cured of its poisoning."
    already_msg: u32,   // "X is already poisoned."
    item_cure_msg: u32, // "X's ITEM cured its poison!" (Pokémon, item)
    icon: u32,          // the status icon when it isn't `number` (bad poison); 0 = `number`
}

/// The statuses by battler's name (as a key: "Bad Poison" = "badpoison").
fn status_info(name: &str) -> Option<StatusInfo> {
    let s =
        |number, cont, anim, set_msg, hurt_msg, cant_msg, cured_msg, already_msg, item_cure_msg| StatusInfo {
            number,
            cont,
            anim,
            set_msg,
            hurt_msg,
            cant_msg,
            cured_msg,
            already_msg,
            item_cure_msg,
            icon: 0,
        };
    Some(match name {
        "paralysis" => s(1, 1, 602, 273, 0, 276, 279, 282, 920),
        "sleep" => s(2, 212, 598, 306, 0, 309, 312, 315, 923),
        "freeze" => s(3, 1, 601, 288, 0, 291, 294, 297, 1010),
        "burn" => s(4, 1, 600, 255, 261, 0, 264, 267, 929),
        "poison" => s(5, 1, 599, 234, 243, 0, 246, 249, 917),
        "badpoison" => StatusInfo { icon: 6, ..s(5, 7801, 599, 237, 243, 0, 246, 249, 917) },
        _ => return None,
    })
}

/// Weather numbers in commands 0x3F / 0x40.
fn weather_number(key: &str) -> Option<u32> {
    match key {
        "harshsunlight" | "sun" | "sunnyday" => Some(1),
        "rain" | "raindance" => Some(2),
        "hail" | "snow" => Some(3),
        "sandstorm" => Some(4),
        _ => None,
    }
}

/// Stat numbers in the stage commands (0x09 / 0x0A, messages 27 / 90 / 153 / 174).
fn stat_number(name: &str) -> Option<u32> {
    match name {
        "atk" => Some(1),
        "def" => Some(2),
        "spa" => Some(3),
        "spd" => Some(4),
        "spe" => Some(5),
        "accuracy" | "acc" => Some(6),
        "evasion" | "eva" => Some(7),
        _ => None,
    }
}

/// A side's condition starting / ending: the standard message, with the side as its argument.
fn side_start(key: &str) -> Option<u32> {
    Some(match key {
        "reflect" => 124,
        "lightscreen" => 128,
        "safeguard" => 132,
        "mist" => 136,
        "tailwind" => 140,
        "luckychant" => 144,
        "spikes" => 148,
        "toxicspikes" => 152,
        "stealthrock" => 156,
        "wideguard" => 160,
        "quickguard" => 162,
        _ => return None,
    })
}

fn side_end(key: &str) -> Option<u32> {
    Some(match key {
        "reflect" => 126,
        "lightscreen" => 130,
        "safeguard" => 134,
        "mist" => 138,
        "tailwind" => 142,
        "luckychant" => 146,
        "spikes" => 150,
        "toxicspikes" => 154,
        "stealthrock" => 158,
        _ => return None,
    })
}

/// What a held item's damage to a Pokémon says (set message, argument: the one hurt).
fn item_hurt(key: &str) -> Option<u32> {
    match key {
        "rockyhelmet" => Some(SET_ROCKY_HELMET),
        "lifeorb" => Some(SET_LIFE_ORB),
        _ => None,
    }
}

/// A name as a look-up key: lower case, ASCII letters and digits only ("Will-O-Wisp" →
/// "willowisp"; the Python `key`).
pub fn key(name: &str) -> String {
    battler_id(name)
}

// --- Who is who ---------------------------------------------------------------------------

/// One Pokémon of a player: its name in the engine's log, its ID in the game's battle, its
/// moves (game numbers, in slot order) and its HP as the game's clients know it.
#[derive(Debug, Clone, Default)]
pub struct Mon {
    pub name: String,
    pub ident: u32,
    pub moves: Vec<u16>,
    pub hp: u32,
    pub max_hp: u32,
    /// battler's status name as a key ("par", "brn"…; "" = none), as the switch line said.
    pub status: String,
    // for a form change's new numbers (Mega Evolution): what it is and how it was raised.
    pub species: u16,
    pub form: u8,
    /// The game still shows the form from before: `form` changed while it wasn't out (`show_form`).
    pub form_waits: bool,
    pub level: u8,
    /// IVs / EVs in the game's order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def).
    pub ivs: [u16; 6],
    pub evs: [u16; 6],
    /// 0 Hardy … 24 Quirky.
    pub nature: u8,
    /// Engine 8: the name it shows while an Illusion disguises it ("" = none): battler's lines
    /// name the disguise until the illusion breaks.
    pub disguised_as: String,
    /// Engine 9: its rarity and affixes (all of them; which ones the player has seen is
    /// [`Translator::revealed`]).
    pub affixes: duo_engine::affixes::Affixes,
    /// An Egg: never battles, and no item is used on it.
    pub egg: bool,
}

impl Mon {
    pub fn new(name: &str, ident: u32, moves: &[u16]) -> Self {
        Mon { name: name.to_owned(), ident, moves: moves.to_vec(), ivs: [31; 6], ..Default::default() }
    }

    /// Attack, Defense, Sp. Atk, Sp. Def, Speed with these base stats (the game's formula:
    /// ((2 × base + IV + EV / 4) × level / 100 + 5) × nature).
    pub fn stats_as(&self, base: &Stats) -> [u32; 5] {
        // the game's order after HP (natures use it too): Attack, Defense, Speed, Sp. Atk, Sp. Def
        let order = [base.atk, base.def, base.spe, base.spa, base.spd];
        let (up, down) = (usize::from(self.nature / 5), usize::from(self.nature % 5));
        let mut out = [0; 5];
        // we want Attack, Defense, Sp. Atk, Sp. Def, Speed: their places in the game's order
        for (n, k) in [0usize, 1, 3, 4, 2].into_iter().enumerate() {
            let b = u32::from(order[k]);
            let mut value = (2 * b + u32::from(self.ivs[k + 1]) + u32::from(self.evs[k + 1]) / 4)
                * u32::from(self.level)
                / 100
                + 5;
            if up != down {
                if k == up {
                    value = value * 11 / 10;
                } else if k == down {
                    value = value * 9 / 10;
                }
            }
            out[n] = value;
        }
        out
    }
}

/// A player of the engine's battle = a client of the game's.
///
/// `positions`: the game's battle position of each of this player's places on the field (a
/// single battle: [0] for client 0, [1] for client 1; doubles: [0, 2] and [1, 3]; triples: [0, 2, 4]
/// and [1, 3, 5]; two players on a side share its places in client order: `host.rs`'s `seats`).
/// `base`: the engine numbers a side's places across its players (battler's "side position"), so the
/// second player on a double's side starts at place 1 (`base` 1). `order`: the game's party order
/// (the game swaps a Pokémon coming in with the one going out, so "member n"
/// in a switch command is a place in this order, not in the team).
#[derive(Debug, Clone)]
pub struct Player {
    pub ident: String,
    pub client: u32,
    pub side: u32,
    pub mons: Vec<Mon>,
    pub positions: Vec<u32>,
    /// The side position (0-based) of this player's first place (0, or 1 for the second player of
    /// a side in a multi battle).
    pub base: u32,
    pub wild: bool,
    /// Indexes into `mons`, in the game's party order.
    pub order: Vec<usize>,
    /// Engine position (1-based) → index into `mons`.
    ///
    /// Rust note: a `BTreeMap` keeps its keys sorted, so walking it goes left to right.
    pub active: BTreeMap<u32, usize>,
}

impl Player {
    pub fn new(ident: &str, client: u32, side: u32, mons: Vec<Mon>, positions: Vec<u32>, wild: bool) -> Self {
        let order = (0..mons.len()).collect();
        Player {
            ident: ident.to_owned(),
            client,
            side,
            mons,
            positions,
            base: 0,
            wild,
            order,
            active: BTreeMap::new(),
        }
    }

    /// This player's place (0-based, as the game's client counts them) of an engine side position
    /// (1-based).
    pub fn place(&self, engine_pos: u32) -> u32 {
        engine_pos.saturating_sub(1 + self.base)
    }

    /// The game's battle position of one of this player's places (1-based; `None` = none).
    pub fn pos(&self, engine_pos: Option<u32>) -> u32 {
        match engine_pos {
            None => NO_TARGET,
            Some(p) => self.positions[self.place(p) as usize % self.positions.len()],
        }
    }
}

/// One log line: `title|key:value|flag|…` (battler's battle-logs.md).
#[derive(Debug, Clone)]
pub struct Line {
    pub title: String,
    pub args: HashMap<String, String>,
    pub flags: HashSet<String>,
    pub raw: String,
}

impl Line {
    pub fn parse(raw: &str) -> Self {
        let mut parts = raw.split('|');
        let title = parts.next().unwrap_or("").to_owned();
        let mut args = HashMap::new();
        let mut flags = HashSet::new();
        for p in parts {
            // Rust note: `split_once` cuts at the first ':' and gives both halves, or `None`.
            if let Some((k, v)) = p.split_once(':') {
                args.insert(k.to_owned(), v.to_owned());
            } else if !p.is_empty() {
                flags.insert(p.to_owned());
            }
        }
        Line { title, args, flags, raw: raw.to_owned() }
    }

    /// An argument's value, "" when it's missing.
    pub fn get(&self, name: &str) -> &str {
        self.args.get(name).map_or("", String::as_str)
    }

    pub fn has(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }
}

/// Parsed lines without the public copies: after `split|side:n` come the private line (real HP)
/// and the public one (HP as a share); we keep the private one.
pub fn drop_public(lines: &[String]) -> Vec<Line> {
    let mut out = Vec::new();
    let mut k = 0;
    while k < lines.len() {
        let line = Line::parse(&lines[k]);
        if line.title == "split" {
            if k + 1 < lines.len() {
                out.push(Line::parse(&lines[k + 1]));
            }
            k += 3;
            continue;
        }
        out.push(line);
        k += 1;
    }
    out
}

/// What one chunk of the log became.
#[derive(Debug, Clone, Default)]
pub struct Output {
    pub commands: Vec<Command>,
    /// (line, why): lines shown only generically, or not at all.
    pub unmapped: Vec<(String, String)>,
    /// Pokémon IDs that fainted.
    pub fainted: Vec<u32>,
    /// (Pokémon ID, amount).
    pub exp: Vec<(u32, u32)>,
    /// The winning side once decided (-1 = a tie).
    pub winner: Option<i32>,
    pub escaped: bool,
    /// A new turn began.
    pub turn: Option<u64>,
    /// The lines read (private copies), in order.
    pub lines: Vec<String>,
    /// Per command: the index in `lines` of its line.
    pub origin: Vec<usize>,
    /// Pokémon IDs that Mega Evolved in this chunk.
    pub megas: Vec<u32>,
    /// (player, place 1..) called back by a move (U-turn): not fainted.
    pub recalled: Vec<(String, u32)>,
    /// Pokémon IDs whose held item was used up (eaten, consumed: not knocked off / stolen, which
    /// Gen 5 gives back after the battle). Ours, not in the Python version: for the write-back.
    pub items_used: Vec<u32>,
    /// Items the person playing used from the Bag, by the game's item number, once per use. The
    /// game's own server takes each out of the bag when it's used (`MainModule_DecrementPlayerItem`);
    /// with the engine nobody does, so the host asks the relay to (`Request::TakeItem`).
    pub bag_items: Vec<u16>,
    /// The wild Pokémon Poké Balls caught in this chunk, in the order they were caught (a wild
    /// double: two in one turn when both of ours throw).
    pub caught: Vec<Caught>,
    /// Items wild Pokémon dropped in this chunk (`Translator::loot`), by the game's
    /// number, once per item: the host has the relay put them in the bag.
    pub drops: Vec<u16>,
}

/// A caught Pokémon: who it was, and where the game keeps it (for the end request).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caught {
    /// The player it belonged to (index into `Translator::players`) and its index there.
    pub player: usize,
    pub mon: usize,
    /// Its Pokémon ID in the battle.
    pub ident: u32,
    /// Its place in its client's party, in the game's party order: BtlSetup +0xAC.
    pub member: u32,
}

impl Output {
    /// (line, the index of its first command (where it would be, when it has none), its
    /// commands) per line read: for test logs, which show each line as the game plays it.
    pub fn by_line(&self) -> Vec<(String, usize, Vec<Command>)> {
        let mut out = Vec::new();
        let mut at = 0;
        for (n, raw) in self.lines.iter().enumerate() {
            let mine: Vec<usize> = (0..self.origin.len()).filter(|&k| self.origin[k] == n).collect();
            let first = mine.first().copied().unwrap_or(at);
            out.push((raw.clone(), first, mine.iter().map(|&k| self.commands[k].clone()).collect()));
            if let Some(&start) = mine.first() {
                // a move's last commands come after everything it did: the next line starts after
                // this line's first run of commands, not after its last one
                let mut run = start;
                while mine.contains(&(run + 1)) {
                    run += 1;
                }
                at = at.max(run + 1);
            }
        }
        out
    }
}

/// The lines that say nothing the game's clients need (set-up, bookkeeping, debugging).
const IGNORED: &[&str] = &[
    "info",
    "side",
    "player",
    "teamsize",
    "teampreviewstart",
    "teampreview",
    "mon",
    "battlestart",
    "continue",
    "time",
    "maxsidelength",
    "debug",
    "fxlang_debug",
    "catchrate",
    "turnlimit",
    "split",
    "swapplayer",
    "addslotcondition",
    "removeslotcondition",
    "learnedmove",
    "didnotlearnmove",
];
/// A move's own lines end where one of these begins.
const BLOCK_END: &[&str] = &[
    "move",
    "switch",
    "switchout",
    "drag",
    "appear",
    "replace",
    "residual",
    "turn",
    "win",
    "tie",
    "cant",
    "mega",
    "primal",
    "escaped",
    "cannotescape",
    "useitem",
    "exp",
    "swap",
];

/// A Pokémon found by its log reference: (player index, mon index, place on the field).
type Found = (usize, usize, Option<u32>);

/// What a move's block says about the move as a whole (the Python `info` dict).
struct MoveInfo {
    user: u32,
    user_pos: u32,
    mv: u16,
    typ: u32,
    supers: HashSet<String>,
    resisted: HashSet<String>,
    crit: HashSet<String>,
    ohko: HashSet<String>,
    /// It hit two or more times (round 4: the effectiveness is said once, after the hits).
    multi: bool,
}

/// The translator for one battle (it follows the field: who is out where, HP, the game's party
/// order, the weather, an ability banner that's up).
pub struct Translator {
    /// Shared by every battle of an engine (see `HostData`).
    pub lookup: Arc<Lookup>,
    pub players: Vec<Player>,
    weather: u32,
    out: Output,
    emit: bool,
    /// The battle's opening: the game showed its own send-out (adapter command 1 and our
    /// switch-ins), so `switch` / `appear` lines only follow along; everything else is written.
    pub quiet_switches: bool,
    turn_end: bool,
    current: usize,
    banner: Option<u32>,
    seeders: HashMap<u32, u32>,
    protects: HashMap<u32, u32>,
    weather_anim: u32,
    /// The Pokémon whose level-ups are being written (`levelup` lines): their `sethp` lines are
    /// the client's own work in `45 Experience`, so they only follow along.
    levelled: Option<(usize, usize)>,
    /// What round 3's cases follow between lines (the block at the end of this file).
    r3: Round3,
    /// What round 4's cases follow between lines (translate/round4.rs).
    r4: round4::Round4,
    /// The last wild foe to leave the field was caught (not fainted): the win that follows has no
    /// win music (the game's catch fanfare played). A foe fainting after an earlier catch (a wild
    /// double) clears it: that win has its music.
    last_foe_caught: bool,
    /// Engine 3's rewards (the host sets them): the EXP the game gets with the level cap, the
    /// EVs. `None` = battler's EXP as it is and no EVs (tests, the translator on its own).
    pub rewards: Option<crate::rewards::Rewards>,
    /// Engine 9: the affixes each Pokémon (by its ID in the game's battle) has shown so far.
    pub revealed: HashMap<u32, Vec<u8>>,
    /// The affixes noted as acting in this move or, outside one, in this chunk (engine9.rs).
    acted: Vec<(u32, u8)>,
    /// How often each that is used up one day has acted in this battle.
    act_counts: HashMap<(u32, u8), u8>,
    /// What wild foes drop when they faint (the host sets it: crate::loot), said with our set
    /// messages ([`loot::Dropped::said`]).
    pub loot: Option<loot::LootRoller>,
}

/// Does this command say that a Pokémon dropped `item` (one of it or several)?
fn says_drop_of(item: u16, (id, args): &Command) -> bool {
    *id == SET_MESSAGE
        && args.get(2) == Some(&u32::from(item))
        && (loot::SAID.iter().any(|key| args[0] == engine8::our_set(key))
            || args[0] == engine8::our_set(loot::SEVERAL))
}

/// This turn's drops of `item` are held for the run, not in the Bag: each message that says one is
/// followed by one that says so (`drop_held`).
pub(crate) fn say_held(commands: &mut Vec<Command>, item: u16) {
    let held = (MESSAGE_STANDARD, vec![engine8::our_std("drop_held")]);
    // (from the end, so that the places still to come don't move)
    for at in (0..commands.len()).rev() {
        if says_drop_of(item, &commands[at]) {
            commands.insert(at + 1, held.clone());
        }
    }
}

/// One of `item` found no room in the Bag: the last message that says it was dropped says so. A drop
/// of one becomes "no room" (`drop_no_room`); one of several says one fewer, and "no room" follows
/// it, once however many are left over. `may_be_several`: a drop of this item may be more than one
/// ([`loot::LootRoller::may_be_several`]). `false`: no message says the item was dropped.
pub(crate) fn say_no_room(commands: &mut Vec<Command>, item: u16, may_be_several: bool) -> bool {
    let several = engine8::our_set(loot::SEVERAL);
    let (dropped, no_room) = (engine8::our_set(loot::LOOT_DROP), engine8::our_set("drop_no_room"));
    let Some(at) = commands.iter().rposition(|c| says_drop_of(item, c)) else { return false };
    let (says, pokemon) = (commands[at].1[0], commands[at].1[1]);
    let line = (SET_MESSAGE, vec![no_room, pokemon, u32::from(item)]);
    // (two single drops of an item by one Pokemon look the same here: those are said one by one)
    let said_already = may_be_several && commands.get(at + 1) == Some(&line);
    if says == several {
        let args = &mut commands[at].1;
        args[3] -= 1;
        if args[3] == 1 {
            args[0] = dropped;
            args.truncate(3);
        }
        if !said_already {
            commands.insert(at + 1, line);
        }
    } else if said_already {
        commands.remove(at);
    } else {
        commands[at] = line;
    }
    true
}

impl Translator {
    pub fn new(lookup: Arc<Lookup>, players: Vec<Player>) -> Self {
        Translator {
            lookup,
            players,
            weather: 0,
            out: Output::default(),
            emit: true,
            quiet_switches: false,
            turn_end: false,
            current: 0,
            banner: None,
            seeders: HashMap::new(),
            protects: HashMap::new(),
            weather_anim: 0,
            levelled: None,
            r3: Round3::default(),
            r4: round4::Round4::default(),
            last_foe_caught: false,
            revealed: HashMap::new(),
            acted: Vec::new(),
            act_counts: HashMap::new(),
            rewards: None,
            loot: None,
        }
    }

    /// A player by its engine id.
    pub fn player(&self, ident: &str) -> Option<&Player> {
        self.players.iter().find(|p| p.ident == ident)
    }

    fn player_index(&self, ident: &str) -> Result<usize> {
        self.players.iter().position(|p| p.ident == ident).with_context(|| format!("no player {ident:?}"))
    }

    /// `Name,player[,position]` → the player, the Pokémon and its place on the field.
    fn find(&self, reference: &str) -> Result<Found> {
        let bits: Vec<&str> = reference.split(',').collect();
        let last_is_number =
            bits.last().is_some_and(|b| !b.is_empty() && b.chars().all(|c| c.is_ascii_digit()));
        let (name, pid, pos) = if last_is_number && bits.len() >= 3 {
            (bits[..bits.len() - 2].join(","), bits[bits.len() - 2], bits[bits.len() - 1].parse::<u32>().ok())
        } else if bits.len() >= 2 {
            (bits[..bits.len() - 1].join(","), bits[bits.len() - 1], None)
        } else {
            return Err(anyhow!("no Pokémon {reference:?}"));
        };
        let pi = self.player_index(pid)?;
        let player = &self.players[pi];
        if let Some(p) = pos
            && let Some(&k) = player.active.get(&p)
            && (player.mons[k].name == name || player.mons[k].disguised_as == name)
        {
            return Ok((pi, k, pos));
        }
        let k = player
            .mons
            .iter()
            .position(|m| m.name == name)
            .with_context(|| format!("no Pokémon {reference:?}"))?;
        Ok((pi, k, pos))
    }

    fn mon(&self, f: Found) -> &Mon {
        &self.players[f.0].mons[f.1]
    }

    fn ident(&self, f: Found) -> u32 {
        self.mon(f).ident
    }

    fn pos_of(&self, f: Found) -> u32 {
        self.players[f.0].pos(f.2)
    }

    /// Every Pokémon on the field: players in order, each left to right.
    fn on_field(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (pi, p) in self.players.iter().enumerate() {
            for &k in p.active.values() {
                out.push((pi, k));
            }
        }
        out
    }

    // --- writing commands ---
    fn put(&mut self, cmd: u16, args: &[u32]) {
        if self.emit {
            self.out.commands.push((cmd, args.to_vec()));
            self.out.origin.push(self.current);
        }
    }

    fn miss(&mut self, line: &Line, why: &str) {
        if self.emit {
            self.out.unmapped.push((line.raw.clone(), why.to_owned()));
        }
    }

    /// Takes the line's `health` (`9/21`, or `0` when fainted); returns the change.
    fn set_hp(&mut self, f: Found, health: &str) -> i64 {
        let digits: String = health.chars().take_while(char::is_ascii_digit).collect();
        let new: u32 = digits.parse().unwrap_or(0);
        let rest = &health[digits.len()..];
        let max =
            rest.strip_prefix('/').map(|r| r.chars().take_while(char::is_ascii_digit).collect::<String>());
        let mon = &mut self.players[f.0].mons[f.1];
        if let Some(max) = max.and_then(|m| m.parse::<u32>().ok())
            && !digits.is_empty()
            && mon.max_hp == 0
        {
            mon.max_hp = max;
        }
        let delta = i64::from(new) - i64::from(mon.hp);
        mon.hp = new;
        delta
    }

    // --- the whole chunk ---

    /// One chunk of the engine's log (everything it wrote before asking for choices again).
    /// `emit` false: only follow along (the game showed it itself).
    pub fn translate(&mut self, lines: &[String], emit: bool) -> Output {
        self.out = Output::default();
        self.emit = emit;
        self.acted.clear();
        let parsed = drop_public(lines);
        self.out.lines = parsed.iter().map(|l| l.raw.clone()).collect();
        let mut k = 0;
        while k < parsed.len() {
            let line = &parsed[k];
            self.current = k;
            // running away: nobody is called back on the screen. battler calls back every Pokémon
            // of the player who ran (`leave_battle`), so two in a double or a battle together (one
            // engine player with both people's places): "Tepig, come back!" showed on the host and
            // "Trainer Nate withdrew Oshawott!" on the guest (found 2026-12-01, Engine 12 co-op pass)
            if line.title == "switchout" {
                let mut end = k;
                while parsed.get(end).is_some_and(|n| n.title == "switchout") {
                    end += 1;
                }
                if parsed.get(end).is_some_and(|n| n.title == "escaped") {
                    k = end;
                    continue;
                }
            }
            if line.title == "useitem" {
                // an item from a bag: its effect's lines are its own (`bag_item`, at the end)
                let mut end = k + 1;
                while end < parsed.len() && !BLOCK_END.contains(&parsed[end].title.as_str()) {
                    end += 1;
                }
                if let Err(e) = self.bag_item(line, &parsed[k + 1..end]) {
                    self.miss(line, &format!("not translated: {e:#}"));
                }
                k = end;
                continue;
            }
            if line.title == "move" || line.title == "animatemove" {
                let mut end = k + 1;
                // (round 4: Baton Pass's `switchout|…|copyvolatile` is part of its move: the game
                // sends the move's `18` / `19` after the Pokémon left)
                while end < parsed.len()
                    && (!BLOCK_END.contains(&parsed[end].title.as_str())
                        || (parsed[end].title == "switchout" && parsed[end].has("copyvolatile")))
                {
                    end += 1;
                }
                if let Err(e) = self.do_move(line, &parsed[k + 1..end], k) {
                    self.miss(line, &format!("not translated: {e:#}"));
                }
                k = end;
                continue;
            }
            self.line(line, None);
            k += 1;
        }
        self.current = parsed.len().saturating_sub(1);
        self.round4_flush();
        self.close_banner();
        // who of ours took the field (an Amulet Coin's holder doubles the prize money)
        if let Some(r) = self.rewards.as_mut() {
            for p in self.players.iter().filter(|p| p.client == 0) {
                for &k in p.active.values() {
                    r.appeared(p.mons[k].ident);
                }
            }
        }
        if self.out.winner.is_some() || self.out.escaped {
            self.turn_end = false; // the battle is over: nothing follows the last EXP
        }
        self.turn_checks(); // a chunk that stops before the next turn (a faint, the end)
        if self.out.winner == Some(0) && self.players.iter().any(|p| p.wild) && !self.last_foe_caught {
            // (after a catch the game plays its own fanfare: its server sends no win music)
            // our side won a wild battle: the win music starts before the EXP for the last foe
            // (a trainer's defeat is the game's own closing)
            let cmds = &self.out.commands;
            let last_faint = cmds.iter().rposition(|(c, _)| *c == FAINT).unwrap_or(0);
            let first = (last_faint..cmds.len())
                .find(|&n| cmds[n].0 == MESSAGE_STANDARD && cmds[n].1.first() == Some(&STD_EXP))
                .unwrap_or(cmds.len());
            let origin = self.out.origin.get(first).copied().unwrap_or(self.current);
            self.out.commands.insert(first, (PLAY_WIN_BGM, vec![WIN_BGM]));
            self.out.origin.insert(first, origin);
        }
        std::mem::take(&mut self.out)
    }

    // --- a move and what it did ---
    fn do_move(&mut self, line: &Line, block: &[Line], index: usize) -> Result<()> {
        self.close_banner();
        self.acted.clear();
        let user = self.find(line.get("mon"))?;
        let name = line.get("name");
        // Engine 8: `shown` names the move in the texts ("X used Y!": ours 1-621, or 622+ for a
        // move only Metronome calls); `mv` is what the clients' state gets (the stand-in's number
        // past 621: the game has no data there); `anim` the animation (a stand-in past 559)
        let shown = self.lookup.move_id(name);
        let mv = match crate::lookup::state_move(shown) {
            0 => crate::lookup::anim_move(0, name),
            m => m,
        };
        let anim = crate::lookup::anim_move(shown, name);
        let typ = u32::from(
            self.lookup
                .move_types
                .get(&shown)
                .or_else(|| self.lookup.move_types.get(&mv))
                .copied()
                .unwrap_or(0),
        );
        if shown == 0 {
            self.miss(line, "a move the game has no number for (shown as its stand-in)");
        }
        let mut target_pos = NO_TARGET;
        if !line.get("target").is_empty() {
            let t = self.find(line.get("target"))?;
            target_pos = self.pos_of(t);
        }
        let user_pos = self.pos_of(user);
        let user_ident = self.ident(user);
        let is_move = line.title == "move";
        if is_move {
            let k = key(name);
            // Quick Guard / Wide Guard count in the same run (captured: `25` (ID, 3, 0) before
            // Quick Guard, (ID, 3, 1) after it, as Protect)
            if ["protect", "detect", "endure", "quickguard", "wideguard"].contains(&k.as_str())
                || engine8::protect_like(&k)
            {
                if self.protects.get(&user_ident).copied().unwrap_or(0) == 0 {
                    self.put(SET_POKE_COUNTER, &[user_ident, COUNTER_PROTECT, 0]); // a new run of them
                }
            } else {
                self.protects.remove(&user_ident);
            }
        }
        // a two-turn move's second turn (round 3): no PP, its charge condition ends
        let unleashed = is_move && self.r3.charging.get(&user_ident) == Some(&mv);
        // round 4: Struggle ("has no moves left!" first, no PP), Bide's later turns (no PP, no
        // "used"), … (translate/round4.rs `MoveStart`)
        let start = if is_move { self.round4_move_start(user_ident, mv) } else { self.round4_anim_start() };
        if is_move {
            if line.get("from").is_empty() && !unleashed && !start.no_pp {
                // a move called by another move / effect costs no PP
                let slot = self.mon(user).moves.iter().position(|&m| m == mv).unwrap_or(0) as u32;
                self.put(SUBTRACT_PP, &[user_ident, slot, 1]);
                self.put(MOVE_USED, &[user_ident, slot]);
            }
            if !start.no_message {
                let said = if shown == 0 { mv } else { shown };
                self.put(MOVE_MESSAGE, &[user_ident, u32::from(said)]);
            }
            if unleashed {
                self.unleash(user_ident);
            }
        }
        // what the block says about the move as a whole
        let own = |t: &str| {
            block.iter().any(|b| b.title == t && b.get("from").is_empty() && b.get("what").is_empty())
        };
        let (missed, immune) = (own("miss"), own("immune"));
        let failed = own("fail") || line.has("notarget");
        const HIT: &[&str] = &[
            "damage",
            "heal",
            "status",
            "boost",
            "unboost",
            "start",
            "weather",
            "singleturn",
            "sidestart",
            "fieldstart",
            "activate",
            "ohko",
        ];
        let hit = block.iter().any(|b| HIT.contains(&b.title.as_str()));
        let success = (hit || !(missed || immune || failed)) && !Self::round4_blocked(block);
        let mist = block
            .iter()
            .any(|b| b.title == "activate" && ["mist", "safeguard"].contains(&key(b.get("move")).as_str()));
        let refs = |t: &str| -> HashSet<String> {
            block.iter().filter(|b| b.title == t).map(|b| b.get("mon").to_owned()).collect()
        };
        let info = MoveInfo {
            user: user_ident,
            user_pos,
            mv,
            typ,
            supers: refs("supereffective"),
            resisted: refs("resisted"),
            crit: refs("crit"),
            ohko: refs("ohko"),
            multi: block
                .iter()
                .any(|b| b.title == "hitcount" && b.get("hits").parse::<u32>().unwrap_or(1) > 1),
        };
        let spread: Vec<&str> = line.get("spread").split(';').filter(|t| !t.is_empty()).collect();
        // more than one Pokémon a side (doubles, triples, a multi battle's two players a side)
        let doubles = self.players.iter().any(|p| p.positions.len() > 1)
            || self.players.iter().any(|p| self.players.iter().filter(|q| q.side == p.side).count() > 1);
        // a move that hit several Pokémon at once: their HP first, then one bar command for all
        // (captured: Razor Leaf on two foes), so the block's own damage lines are taken together
        let own_damage: Vec<usize> = (0..block.len())
            .filter(|&n| block[n].title == "damage" && block[n].get("from").is_empty())
            .collect();
        let distinct: HashSet<&str> = own_damage.iter().map(|&n| block[n].get("mon")).collect();
        let together: Vec<usize> =
            if distinct.len() > 1 && spread.len() > 1 { own_damage } else { Vec::new() };
        // Whirlwind's and Roar's animations send the target off the screen, and only the Pokémon dragged
        // in after the block fills the place again: none for a target that stays (Suction Cups, Ingrain)
        let dragged = self.out.lines.get(index + 1 + block.len()).is_some_and(|l| l.starts_with("drag|"));
        let left_hidden = SENDS_AWAY.contains(&anim) && !dragged;
        // Substitute shows no move animation (captured): the doll is its animation
        let mut boosts = Vec::new();
        if success && !line.has("noanim") && mv != SUBSTITUTE && !left_hidden {
            // an affix that makes this move better shows before the animation (translate/engine9.rs)
            boosts = self.boosts_of_the_move(user, block);
            for &n in &boosts {
                self.current = index + 1 + n;
                self.line(&block[n], Some(&info));
            }
            self.current = index;
            let anim_to =
                if doubles && (spread.len() > 1 || (line.get("target").is_empty() && !together.is_empty())) {
                    NO_TARGET
                } else {
                    self.anim_target(block, user_pos, target_pos)
                };
            if info.multi {
                // round 4: a move that hits more than once starts with 4E (user, target, 638)
                self.round4_multi_start(user_pos, anim_to);
            }
            // a two-turn move's second half is the animation's variant 1 (captured: Dig, Solar Beam)
            self.put(
                MOVE_ANIM,
                &[
                    user_pos,
                    anim_to,
                    u32::from(anim),
                    u32::from(unleashed || start.variant || Self::round4_variant(block)),
                ],
            );
        }
        let maxed = block.iter().any(|b| (b.title == "boost" || b.title == "unboost") && b.get("by") == "0");
        let mut done_together = false;
        for (n, b) in block.iter().enumerate() {
            if (maxed || mist) && b.title == "fail" && b.get("what").is_empty() {
                continue; // "won't go any higher!" was the failure's message
            }
            if boosts.contains(&n) {
                continue; // (shown before the animation)
            }
            self.current = index + 1 + n;
            if together.contains(&n) {
                if !done_together {
                    let lines: Vec<&Line> = together.iter().map(|&k| &block[k]).collect();
                    if let Err(e) = self.spread_damage(&lines, &info) {
                        self.miss(b, &format!("not translated: {e:#}"));
                    }
                    done_together = true;
                }
                continue;
            }
            self.line(b, Some(&info));
        }
        self.current = index;
        if mv == RAGE_POWDER && success && !block.iter().any(|b| b.title == "singleturn") {
            // battler writes no line for Rage Powder itself (round 3: "center of attention")
            self.put(SET_MESSAGE, &[SET_CENTER, user_ident]);
        }
        if unleashed {
            // the second turn: the user shows again, no `18` (captured)
            self.r3.charging.remove(&user_ident);
            self.put(r3id::HIDE, &[user_ident, 0]);
            self.put(SET_CONTINUATION_FLAG, &[user_ident, 0]);
        } else if is_move {
            // (round 4: an ability's banner opened by the move's effects closes before the move's
            // last commands, captured: Effect Spore)
            self.close_banner();
            self.put(
                UPDATE_USED_MOVE,
                &[user_ident, target_pos, u32::from(success), typ, u32::from(mv), u32::from(mv)],
            );
            self.put(SET_CONTINUATION_FLAG, &[user_ident, 0]);
        }
        Ok(())
    }

    /// One move's damage to several Pokémon (doubles): `01` each, one `33` with every ID, the
    /// effectiveness by name, then each one's damage record. The `33`'s strength: 3 with one of
    /// two targets resisting (round 3), **2 with one weak and the other resisting** (round 4,
    /// captured: Electroweb on a Togekiss and a Venusaur): super effective for someone wins, then
    /// not very effective for someone, else 1.
    fn spread_damage(&mut self, lines: &[&Line], mv: &MoveInfo) -> Result<()> {
        let mut hits = Vec::new();
        for line in lines {
            let f = self.find(line.get("mon"))?;
            let delta = -self.set_hp(f, line.get("health"));
            if delta > 0 {
                let ident = self.ident(f);
                hits.push((line.get("mon").to_owned(), ident, delta as u32));
                self.put(SUBTRACT_HP, &[ident, delta as u32]);
            }
        }
        if hits.is_empty() {
            return Ok(());
        }
        let weak: Vec<u32> = hits.iter().filter(|h| mv.supers.contains(&h.0)).map(|h| h.1).collect();
        let strong: Vec<u32> = hits.iter().filter(|h| mv.resisted.contains(&h.0)).map(|h| h.1).collect();
        let strength = if !weak.is_empty() {
            2
        } else if !strong.is_empty() {
            3
        } else {
            1
        };
        let mut args = vec![hits.len() as u32, strength, u32::from(mv.mv)];
        args.extend(hits.iter().map(|h| h.1));
        self.put(MOVE_DAMAGE_PLURAL, &args);
        if !weak.is_empty() {
            let mut a = vec![SET_SUPER_ON[(weak.len() - 1).min(2)]];
            a.extend(&weak);
            self.put(SET_MESSAGE, &a);
        }
        if !strong.is_empty() {
            let mut a = vec![SET_RESISTED_ON[(strong.len() - 1).min(2)]];
            a.extend(&strong);
            self.put(SET_MESSAGE, &a);
        }
        for h in &hits {
            if mv.crit.contains(&h.0) {
                self.put(SET_MESSAGE, &[SET_CRIT_ON, h.1]);
            }
        }
        for h in &hits {
            self.put(ADD_MOVE_DAMAGE, &[h.1, mv.user, mv.user_pos, mv.typ, u32::from(mv.mv), h.2]);
        }
        Ok(())
    }

    /// Where the move's animation goes when the engine named no target: at the first Pokémon
    /// the move changed (Tail Whip: the foe; Swords Dance: its user), a field move (weather) at
    /// "no position", anything else at its user (Splash).
    fn anim_target(&self, block: &[Line], user_pos: u32, target_pos: u32) -> u32 {
        if target_pos != NO_TARGET {
            return target_pos;
        }
        for b in block {
            if [
                "weather",
                "fieldstart",
                "sidestart",
                "addpseudoweather",
                "addsidecondition",
                "clearallboosts",
            ]
            .contains(&b.title.as_str())
            {
                return NO_TARGET;
            }
            // Quick Guard / Wide Guard cover the user's side: "no position" (captured: 30 (user, 6, move))
            if b.title == "singleturn" && ["quickguard", "wideguard"].contains(&key(b.get("move")).as_str()) {
                return NO_TARGET;
            }
            if !b.get("mon").is_empty()
                && ["boost", "unboost", "heal", "damage", "status", "start", "singleturn"]
                    .contains(&b.title.as_str())
                && let Ok(f) = self.find(b.get("mon"))
            {
                return self.pos_of(f);
            }
        }
        user_pos
    }

    /// A move the engine learned into a free slot, without asking: into the Pokémon's move list, as
    /// `04 SubtractPP` names a slot (one over an old move is asked first: `Host::learn_choice`).
    fn learned_into_free_slot(&mut self, line: &Line) {
        let mv = self.lookup.move_id(line.get("move"));
        let Ok(found) = self.find(line.get("mon")) else { return };
        let moves = &mut self.players[found.0].mons[found.1].moves;
        if mv != 0 && moves.len() < 4 && !moves.contains(&mv) {
            moves.push(mv);
        }
    }

    // --- one line ---
    fn line(&mut self, line: &Line, mv: Option<&MoveInfo>) {
        if !["levelup", "sethp", "learnedmove", "didnotlearnmove"].contains(&line.title.as_str()) {
            self.levelled = None;
        }
        if line.title == "learnedmove" && line.get("forgot").is_empty() {
            self.learned_into_free_slot(line);
        }
        if IGNORED.contains(&line.title.as_str()) {
            return;
        }
        if self.weather_anim != 0 && !(line.title == "damage" && line.get("from").starts_with("weather:")) {
            let anim = self.weather_anim;
            self.put(SIMPLE_ANIM, &[anim]);
            self.weather_anim = 0;
        }
        if self.banner.is_some() && !line.get("from").starts_with("ability:") {
            self.close_banner();
        }
        // a dungeon run's effects (translate/runs.rs)
        match self.runs(line) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                self.miss(line, &format!("not translated: {e:#}"));
                return;
            }
        }
        // Engine 9: a line that shows an affix says so first (translate/engine9.rs)
        match self.engine9(line) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                self.miss(line, &format!("not translated: {e:#}"));
                return;
            }
        }
        // round 4's cases first (translate/round4.rs), then round 3's (volatile conditions, two-turn moves, item / type / ability
        // changes …: the block at the end of this file); `false` = not one of them
        match self.round4(line, mv) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                self.miss(line, &format!("not translated: {e:#}"));
                return;
            }
        }
        match self.round3(line, mv) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                self.miss(line, &format!("not translated: {e:#}"));
                return;
            }
        }
        match self.engine8(line, mv) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                self.miss(line, &format!("not translated: {e:#}"));
                return;
            }
        }
        // Rust note: a `match` on a `&str` picks the handler by the line's kind; `?` inside
        // the handlers hands an error (a Pokémon the log names that we don't know) back here.
        let done = match line.title.as_str() {
            "turn" => {
                self.turn_checks();
                self.out.turn = line.get("turn").parse().ok().or(Some(0));
                Ok(())
            }
            "residual" => {
                // the moves are over: the message window goes; the end-of-turn effects follow
                self.put(HIDE_MESSAGE_WINDOW, &[0]);
                self.turn_end = true;
                Ok(())
            }
            "damage" => self.on_damage(line, mv),
            "heal" => self.on_heal(line, mv),
            "levelup" => self.on_levelup(line),
            "sethp" => self.on_sethp(line),
            "crit" | "supereffective" | "resisted" | "ohko" | "specieschange" => Ok(()), // said with the damage / the form change
            "animatemove" => self.on_animatemove(line),
            "hitcount" => {
                let hits: u32 = line.get("hits").parse().unwrap_or(1);
                if hits > 1 {
                    // one hit: the game says nothing (captured: Fury Attack hitting once)
                    self.put(MESSAGE_STANDARD, &[STD_HIT_TIMES, hits]);
                }
                Ok(())
            }
            "sidestart" | "sideend" => {
                let what =
                    key(if line.get("move").is_empty() { line.get("condition") } else { line.get("move") });
                let start = line.title == "sidestart";
                match if start { side_start(&what) } else { side_end(&what) } {
                    Some(n) => self.put(MESSAGE_STANDARD, &[n, line.get("side").parse().unwrap_or(0)]),
                    None if start => self.miss(line, "no mapping yet (a side condition)"),
                    None => self.miss(line, "no mapping yet (a side condition ending)"),
                }
                Ok(())
            }
            "fieldstart" => self.on_fieldstart(line),
            "fieldend" => {
                let what =
                    key(if line.get("move").is_empty() { line.get("condition") } else { line.get("move") });
                if what == "trickroom" {
                    self.put(MESSAGE_STANDARD, &[STD_TRICK_ROOM_OVER]);
                } else {
                    self.miss(line, "no mapping yet (a field effect ending)");
                }
                Ok(())
            }
            "miss" => self.find(line.get("mon")).map(|f| {
                let id = self.ident(f);
                self.put(SET_MESSAGE, &[SET_AVOIDED, id]);
            }),
            "immune" => self.find(line.get("mon")).map(|f| {
                let id = self.ident(f);
                self.put(SET_MESSAGE, &[SET_NO_AFFECT, id]);
            }),
            "fail" => self.on_fail(line),
            "faint" => self.on_faint(line),
            "switchout" => self.find(line.get("mon")).map(|f| {
                self.leave(f.0, f.1, f.2);
                let pid = self.players[f.0].ident.clone();
                self.out.recalled.push((pid, f.2.unwrap_or(1)));
            }),
            "switch" | "appear" | "drag" | "replace" => self.on_switch(line),
            "swap" => self.on_swap(line),
            "status" => self.on_status(line),
            "curestatus" => self.on_curestatus(line),
            "cant" => self.on_cant(line),
            "start" => self.on_start(line, mv),
            "end" => self.on_end(line),
            "activate" => self.on_activate(line),
            "singleturn" => self.on_singleturn(line),
            "boost" => self.stages(line, true),
            "unboost" => self.stages(line, false),
            "weather" => self.on_weather(line),
            "clearweather" => {
                if self.weather != 0 {
                    let w = self.weather;
                    self.put(WEATHER_END, &[w]);
                }
                self.weather = 0;
                Ok(())
            }
            "ability" => self.find(line.get("mon")).map(|f| {
                let id = self.ident(f);
                self.put(ABILITY_POPUP_IN, &[id]);
                self.put(ABILITY_POPUP_OUT, &[id]);
            }),
            "item" => self.find(line.get("mon")).map(|f| {
                let id = self.ident(f);
                self.put(USE_ITEM, &[id]);
            }),
            "itemend" => self.on_itemend(line),
            "mega" => self.on_mega(line),
            "revertmega" => self.find(line.get("mon")).map(|f| {
                let (species, form) = self.lookup.form(line.get("species"));
                let species = if species == 0 { self.mon(f).species } else { species };
                self.change_form(f, species, form);
            }),
            "formechange" => {
                self.miss(line, "no mapping yet (which form number the species' sprite files use)");
                Ok(())
            }
            "exp" => self.find(line.get("mon")).map(|f| {
                let id = self.ident(f);
                let earned: u32 = line.get("exp").parse().unwrap_or(0);
                // what the game gets: the level cap and the bank decide (rewards.rs); battler's
                // amount as it is without rewards
                let ours = self.players[f.0].client == 0;
                let gain = self.rewards.as_mut().filter(|_| ours).and_then(|r| r.award(id, earned));
                let (amount, evs) = gain.map_or((earned, [0; 6]), |g| (g.exp, g.evs));
                if amount > 0 {
                    self.put(MESSAGE_STANDARD, &[STD_EXP, id, amount]);
                    let mut args = vec![id];
                    args.extend(evs.iter().map(|&e| u32::from(e)));
                    self.put(ACT_3E, &args); // the EVs the client adds (HP, Atk, Def, Spe, SpA, SpD)
                    self.put(EXPERIENCE, &[id, amount]);
                    self.out.exp.push((id, amount));
                } else {
                    // at the cap: the game shows nothing (no EXP, no EVs: the gain was banked)
                    self.miss(line, "at the level cap: banked, nothing shown");
                }
                // battler writes each level-up as `sethp` (keeping the HP's share) then `levelup`
                self.levelled = Some((f.0, f.1));
            }),
            "win" => {
                self.out.winner = Some(line.get("side").parse().unwrap_or(0));
                Ok(())
            }
            "tie" => {
                self.out.winner = Some(-1);
                Ok(())
            }
            "escaped" => {
                self.put(MESSAGE_STANDARD_SE, &[STD_GOT_AWAY, SE_RUN]);
                self.out.escaped = true;
                Ok(())
            }
            "cannotescape" => {
                self.put(MESSAGE_STANDARD, &[STD_CANT_ESCAPE]);
                Ok(())
            }
            _ => {
                self.miss(line, "no mapping yet");
                Ok(())
            }
        };
        if let Err(e) = done {
            self.miss(line, &format!("not translated: {e:#}"));
        }
    }

    fn close_banner(&mut self) {
        if let Some(id) = self.banner.take() {
            self.put(ABILITY_POPUP_OUT, &[id]);
        }
    }

    /// The very end of a turn: the clients count their conditions' turns down.
    fn turn_checks(&mut self) {
        if self.weather_anim != 0 {
            let anim = self.weather_anim;
            self.put(SIMPLE_ANIM, &[anim]);
            self.weather_anim = 0;
        }
        if !self.turn_end {
            return;
        }
        self.turn_end = false;
        let mons: Vec<u32> =
            self.on_field().into_iter().map(|(p, k)| self.players[p].mons[k].ident).collect();
        let packed = pack_turn_check_ids(&mons);
        self.put(MOVE_CONDITION_TURN_CHECK, &[mons.len() as u32, 36, packed]);
        self.put(TURN_CHECK_FIELD, &[0]);
        for id in mons {
            self.put(TURN_CHECK, &[id]);
        }
    }

    // hits
    fn on_damage(&mut self, line: &Line, mv: Option<&MoveInfo>) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let delta = -self.set_hp(f, line.get("health"));
        let pos = self.pos_of(f);
        let id = self.ident(f);
        let from = line.get("from");
        let cause = key(from);
        if delta <= 0 {
            return Ok(());
        }
        let delta = delta as u32;
        if let (Some(mv), true) = (mv, from.is_empty()) {
            // the move's own damage: the HP, then the bar with the hit's strength, then the texts
            let r = line.get("mon");
            let eff = if mv.supers.contains(r) {
                2
            } else if mv.resisted.contains(r) {
                3
            } else {
                1
            };
            self.put(SUBTRACT_HP, &[id, delta]);
            if mv.ohko.contains(r) {
                self.put(OHKO_MOVE, &[id]);
                self.put(MESSAGE_STANDARD, &[STD_OHKO]);
            } else {
                self.put(MOVE_DAMAGE_PLURAL, &[1, eff, u32::from(mv.mv), id]);
                if eff == 2 && !mv.multi {
                    self.put(MESSAGE_STANDARD, &[STD_SUPER]);
                } else if eff == 3 && !mv.multi {
                    self.put(MESSAGE_STANDARD, &[STD_RESISTED]);
                }
                if mv.crit.contains(r) {
                    self.put(MESSAGE_STANDARD, &[STD_CRIT]);
                }
            }
            self.put(ADD_MOVE_DAMAGE, &[id, mv.user, mv.user_pos, mv.typ, u32::from(mv.mv), delta]);
            return Ok(());
        }
        let status = status_info(cause.strip_prefix("status").unwrap_or(&cause));
        let item_name = key(from.split_once(':').map_or("", |p| p.1));
        if let Some(s) = status.filter(|s| s.hurt_msg != 0) {
            self.put(ANIM_BY_POS, &[pos, s.anim]);
            self.put(SUBTRACT_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
            self.put(SET_MESSAGE, &[s.hurt_msg, id]);
        } else if ["weatherhail", "weathersnow", "weathersandstorm", "hail", "sandstorm"]
            .contains(&cause.as_str())
        {
            let hail = !cause.contains("sand");
            self.put(SET_MESSAGE, &[if hail { SET_HAIL_HURT } else { SET_SANDSTORM_HURT }, id]);
            self.put(ANIM_BY_POS, &[pos, ANIM_WEATHER_HURT]);
            self.put(SUBTRACT_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
        } else if cause.ends_with("recoil") {
            self.put(SUBTRACT_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
            self.put(SET_MESSAGE, &[SET_RECOIL, id]);
        } else if cause == "confusion" || cause == "conditionconfusion" {
            self.put(CONFUSION_DAMAGE, &[id]);
            self.put(SUBTRACT_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
            self.put(MESSAGE_STANDARD, &[STD_CONFUSION_HIT, id]);
        } else if ["moveleechseed", "leechseed", "conditionleechseed"].contains(&cause.as_str()) {
            // each turn: the seed's animation from the seeded one to the seeder's place, the HP,
            // the message (captured); the seeder's HP follows as a `heal` line
            let from_pos = self.seeders.get(&id).copied().unwrap_or(pos ^ 1);
            self.put(ANIM_BY_VECTOR, &[from_pos, pos, ANIM_LEECH_SEED]);
            self.put(SUBTRACT_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
            self.put(SET_MESSAGE, &[SET_LEECH_SAP, id]);
        } else if let (true, Some(msg)) = (cause.starts_with("item"), item_hurt(&item_name)) {
            self.put(SUBTRACT_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
            self.put(SET_MESSAGE, &[msg, id]);
        } else if ["movespikes", "spikes", "movestealthrock", "stealthrock"].contains(&cause.as_str()) {
            self.put(SUBTRACT_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
            let msg = if cause.contains("spikes") { SET_SPIKES_HURT } else { SET_STONES_HURT };
            self.put(SET_MESSAGE, &[msg, id]);
        } else {
            self.put(SUBTRACT_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
            self.miss(line, "the HP bar moves; no message for this cause yet");
        }
        Ok(())
    }

    fn on_heal(&mut self, line: &Line, mv: Option<&MoveInfo>) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let delta = self.set_hp(f, line.get("health"));
        let pos = self.pos_of(f);
        let id = self.ident(f);
        let from = line.get("from");
        if delta <= 0 {
            return Ok(());
        }
        let delta = delta as u32;
        if let Some(item) = from.strip_prefix("item:") {
            let number = u32::from(self.lookup.item(item));
            self.put(USE_ITEM, &[id]);
            self.put(ANIM_BY_POS, &[pos, ANIM_HEAL]);
            self.put(ADD_HP, &[id, delta]);
            self.put(SIMPLE_HP, &[id]);
            let little = ["leftovers", "shellbell", "blacksludge"].contains(&key(item).as_str());
            self.put(
                SET_MESSAGE,
                &[if little { SET_ITEM_LITTLE_HP } else { SET_ITEM_RESTORED_HP }, id, number],
            );
            return Ok(());
        }
        let cause = key(from);
        if cause != "moveleechseed" {
            self.put(ANIM_BY_POS, &[pos, ANIM_HEAL]);
        }
        self.put(ADD_HP, &[id, delta]);
        self.put(SIMPLE_HP, &[id]);
        if cause == "moveleechseed" {
            // "X's health is sapped by Leech Seed!" was said with the seeded one's damage
        } else if cause == "drain"
            || cause == "movedrain"
            // (an affix's `of:` is its holder, who gives the HP, during a move too: Fed by Ho-Oh when
            // the hit makes it faint, the Relay after U-turn)
            || (mv.is_some() && !line.get("of").is_empty() && affixes::key_in_log(from).is_none())
        {
            let drained = if line.get("of").is_empty() { id } else { self.ident(self.find(line.get("of"))?) };
            self.put(SET_MESSAGE, &[SET_DRAINED, drained]);
        } else {
            self.put(SET_MESSAGE, &[SET_HP_RESTORED, id]);
        }
        Ok(())
    }

    /// A level-up (after `exp`): the game's server sends nothing for it (captured: Lv. 50 → 54
    /// in one EXP gain was `5A 42` · `3E` · `45` and no more); the client's `45 Experience`
    /// does every level, its stats box and HP, and the move screens itself. We only follow
    /// the level and the new maximum HP (its `sethp` lines are the same thing).
    fn on_levelup(&mut self, line: &Line) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let mon = &mut self.players[f.0].mons[f.1];
        if let Ok(level) = line.get("level").parse() {
            mon.level = level;
        }
        if let Ok(max) = line.get("hp").parse::<u32>() {
            // the client's own level-up (0x45) raises the HP by what the maximum rose (Gen 5),
            // so a Pokemon that levels up at 4/24 has 6/26 in the game. We follow the client:
            // a hit for the engine's 4 HP after that left it at 2 HP in the game, "fainted"
            // but not empty (Engine 13: Hugh's second battle, no replacement screen asked)
            if mon.max_hp > 0 && mon.hp > 0 && max > mon.max_hp {
                mon.hp = (mon.hp + (max - mon.max_hp)).min(max);
            }
            mon.max_hp = max;
        }
        self.levelled = Some((f.0, f.1));
        Ok(())
    }

    fn on_sethp(&mut self, line: &Line) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        if self.levelled == Some((f.0, f.1)) {
            // the level-up's HP: the client works it out itself in 0x45 (Gen 5: the HP goes up by
            // what the maximum went up, on_levelup), so battler's own value (it keeps the HP's
            // share: 4/24 -> 4/26) isn't taken; the next HP line moves the client from its own
            return Ok(());
        }
        let delta = self.set_hp(f, line.get("health"));
        let id = self.ident(f);
        if delta != 0 {
            self.put(if delta > 0 { ADD_HP } else { SUBTRACT_HP }, &[id, delta.unsigned_abs() as u32]);
            self.put(SIMPLE_HP, &[id]);
        }
        Ok(())
    }

    /// A multi-hit move's next hit (inside the move's block): its animation again.
    fn on_animatemove(&mut self, line: &Line) -> Result<()> {
        let user = self.find(line.get("mon"))?;
        let mut target = NO_TARGET;
        if !line.get("target").is_empty() {
            target = self.pos_of(self.find(line.get("target"))?);
        }
        let from = self.pos_of(user);
        let name = line.get("name");
        let mv = u32::from(crate::lookup::anim_move(self.lookup.move_id(name), name));
        self.put(MOVE_ANIM, &[from, target, mv, 0]);
        Ok(())
    }

    fn on_fieldstart(&mut self, line: &Line) -> Result<()> {
        let what = key(if line.get("move").is_empty() { line.get("condition") } else { line.get("move") });
        if what == "trickroom" && !line.get("of").is_empty() {
            let id = self.ident(self.find(line.get("of"))?);
            self.put(SET_MESSAGE, &[SET_TWISTED, id]);
            self.miss(line, "message only: the clients' field effect (command 0x21) isn't set");
        } else {
            self.miss(line, "no mapping yet (a field effect)");
        }
        Ok(())
    }

    fn on_fail(&mut self, line: &Line) -> Result<()> {
        let id = self.ident(self.find(line.get("mon"))?);
        let what = line.get("what");
        if what == "unboost" || what == "boost" {
            for stat in line.get("boosts").split(',') {
                if let Some(n) = stat_number(stat) {
                    self.put(
                        SET_MESSAGE,
                        &[if what == "unboost" { SET_STAT_MIN } else { SET_STAT_MAX }, id, n],
                    );
                }
            }
            return Ok(());
        }
        let k = key(what);
        if let Some(s) = status_info(k.strip_prefix("status").unwrap_or(&k)) {
            self.put(SET_MESSAGE, &[s.already_msg, id]);
            return Ok(());
        }
        self.put(MESSAGE_STANDARD, &[STD_FAILED]);
        Ok(())
    }

    fn on_faint(&mut self, line: &Line) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let id = self.ident(f);
        let hp = self.mon(f).hp;
        if hp != 0 {
            self.put(SUBTRACT_HP, &[id, hp]);
            self.put(SIMPLE_HP, &[id]);
            self.players[f.0].mons[f.1].hp = 0;
        }
        self.put(SET_MESSAGE, &[SET_FAINTED, id]);
        self.put(FAINT, &[id]);
        for (p, k) in self.on_field() {
            if (p, k) != (f.0, f.1) {
                let other = self.players[p].mons[k].ident;
                self.put(CURE_MOVE_CONDITION_DEPEND_POKE, &[other, id]);
            }
        }
        self.put(REMOVE_FIELD_EFFECT_DEPEND, &[id]);
        if let Some(pos) = f.2 {
            self.players[f.0].active.remove(&pos);
        }
        self.players[f.0].mons[f.1].status.clear();
        self.out.fainted.push(id);
        if self.players[f.0].side != 0 {
            self.last_foe_caught = false;
            let (species, form) = (self.mon(f).species, self.mon(f).form);
            if let Some(r) = self.rewards.as_mut() {
                r.foe_fainted(species, form); // its EV yield goes with the next EXP lines
            }
            // a wild Pokémon defeated drops its loot ("The wild Bronzor dropped its Hard
            // Stone!"), more and better the rarer it was
            if self.players[f.0].wild
                && let Some(loot) = &self.loot
            {
                let drops = loot.drops(id, self.mon(f).affixes.rarity);
                for drop in drops {
                    let (said, item) = (engine8::our_set(drop.said), u32::from(drop.item));
                    // (how many: only a message of several shows it)
                    let args = [said, id, item, u32::from(drop.count)];
                    self.put(SET_MESSAGE, if drop.count > 1 { &args } else { &args[..3] });
                    self.out.drops.extend(std::iter::repeat_n(drop.item, usize::from(drop.count)));
                }
            }
        }
        Ok(())
    }

    /// A Pokémon is called back (the engine says so only by the next one's `switch`).
    fn leave(&mut self, pi: usize, k: usize, epos: Option<u32>) {
        let client = self.players[pi].client;
        let pos = self.players[pi].pos(epos);
        let id = self.players[pi].mons[k].ident;
        // "X, come back!" / "Y withdrew X!": the game names the Pokémon with this ID (not the
        // one at a place: card azngzijr, a double's recall after a switch named the Pokémon
        // whose ID was the place's number)
        self.put(SWITCH_OUT_MESSAGE, &[client, id]);
        self.put(SWITCH_OUT, &[pos, SWITCH_OUT_EFFECT]);
        for (p, m) in self.on_field() {
            let other = self.players[p].mons[m].ident;
            self.put(CURE_MOVE_CONDITION_DEPEND_POKE, &[other, id]);
        }
        self.put(REMOVE_FIELD_EFFECT_DEPEND, &[id]);
        self.put(SWITCH_OUT_CLEAR, &[id]);
        if let Some(p) = epos {
            self.players[pi].active.remove(&p);
        }
    }

    fn on_switch(&mut self, line: &Line) -> Result<()> {
        let pi = self.player_index(line.get("player"))?;
        let epos: u32 = line.get("position").parse().unwrap_or(1);
        let mut index = self.players[pi]
            .mons
            .iter()
            .position(|m| m.name == line.get("name"))
            .with_context(|| format!("no Pokémon {:?}", line.get("name")))?;
        // Engine 8: an Illusion comes in under another's name (the health gives it away)
        if let Some(real) = self.illusion_behind(pi, index, line.get("health")) {
            self.players[pi].mons[real].disguised_as = line.get("name").to_owned();
            index = real;
        }
        self.set_hp((pi, index, Some(epos)), line.get("health"));
        self.players[pi].mons[index].status = key(line.get("status"));
        let place = self.players[pi].place(epos);
        let empty = !self.players[pi].active.contains_key(&epos); // its Pokémon fainted: nobody is called back
        if !empty && line.title != "replace" {
            let out = self.players[pi].active[&epos];
            self.leave(pi, out, Some(epos));
        }
        let member = self.players[pi].order.iter().position(|&m| m == index).unwrap_or(index);
        if self.emit && !self.quiet_switches {
            let client = self.players[pi].client;
            self.put(SET_ILLUSION, &[client]);
            // the last argument: 1 when the place was empty (captured after a faint), 0 for a plain switch
            self.put(SWITCH_IN, &[client, place, member as u32, u32::from(empty)]);
            self.put(SWITCH_IN_ACT, &[client, place, member as u32, 1]);
            // the game swaps the two in its party order
            let order = &mut self.players[pi].order;
            if (place as usize) < order.len() {
                order.swap(place as usize, member);
            }
        }
        self.players[pi].active.insert(epos, index);
        let mon = &self.players[pi].mons[index];
        if mon.form_waits {
            self.show_form((pi, index, Some(epos)), mon.form);
        }
        Ok(())
    }

    /// A triple battle's Shift (`swap|mon:X,me,3|position:2`: the reference has the old place,
    /// `position` the new one, 1-based): the game's `44 Shift (client, from, to)` and its message.
    /// Both Pokémon change places (the one in the centre goes to the edge), in the game's party
    /// order too.
    fn on_swap(&mut self, line: &Line) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let from = f.2.context("a swap without the Pokémon's place")?;
        let to: u32 = line.get("position").parse().context("a swap without a position")?;
        let to = to + self.players[f.0].base; // battler's swap names the player's own place
        let id = self.ident(f);
        let p = &self.players[f.0];
        let (from_place, to_place) = (p.place(from) as usize, p.place(to) as usize);
        let (Some(&from_pos), Some(&to_pos)) = (p.positions.get(from_place), p.positions.get(to_place))
        else {
            self.miss(line, "a swap to a place the player doesn't have");
            return Ok(());
        };
        let client = p.client;
        self.put(SHIFT, &[client, from_pos, to_pos]);
        self.put(SET_MESSAGE, &[SET_MOVED_TO_CENTER, id]);
        let p = &mut self.players[f.0];
        if from_place < p.order.len() && to_place < p.order.len() {
            p.order.swap(from_place, to_place);
        }
        // Rust note: `remove` hands back the value it took out (if there was one).
        let other = p.active.remove(&to);
        p.active.remove(&from);
        p.active.insert(to, f.1);
        if let Some(o) = other {
            p.active.insert(from, o);
        }
        Ok(())
    }

    // status
    fn on_status(&mut self, line: &Line) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let name = key(line.get("status"));
        let Some(s) = status_info(&name) else {
            self.miss(line, "a status the game doesn't have");
            return Ok(());
        };
        let (id, pos) = (self.ident(f), self.pos_of(f));
        self.players[f.0].mons[f.1].status = name;
        self.put(SET_MOVE_CONDITION, &[id, s.number, s.cont]);
        self.put(STATUS_ICON, &[id, if s.icon != 0 { s.icon } else { s.number }]);
        self.put(ANIM_BY_POS, &[pos, s.anim]);
        self.put(SET_MESSAGE, &[s.set_msg, id]);
        Ok(())
    }

    fn on_curestatus(&mut self, line: &Line) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let id = self.ident(f);
        let status = status_info(&key(line.get("status")));
        self.players[f.0].mons[f.1].status.clear();
        let item = line.get("from").strip_prefix("item:");
        if item.is_some() {
            self.put(USE_ITEM, &[id]);
        }
        self.put(CURE_STATUS_CONDITION, &[id]);
        self.put(STATUS_ICON, &[id, 0]);
        match (item, status) {
            (Some(item), Some(s)) => {
                let number = u32::from(self.lookup.item(item));
                self.put(SET_MESSAGE, &[s.item_cure_msg, id, number]);
            }
            (None, Some(s)) => self.put(SET_MESSAGE, &[s.cured_msg, id]),
            _ => self.put(SET_MESSAGE, &[SET_STATUS_RESTORED, id]),
        }
        Ok(())
    }

    fn on_cant(&mut self, line: &Line) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let (id, pos) = (self.ident(f), self.pos_of(f));
        let cause = key(line.get("from"));
        let status = status_info(cause.strip_prefix("status").unwrap_or(&cause)).filter(|s| s.cant_msg != 0);
        if let Some(s) = status {
            self.put(SET_MESSAGE, &[s.cant_msg, id]);
            self.put(ANIM_BY_POS, &[pos, s.anim]);
        } else if cause == "flinch" || cause == "conditionflinch" {
            self.put(SET_MESSAGE, &[SET_FLINCHED, id]);
        } else if cause == "mustrecharge" || cause == "conditionmustrecharge" {
            self.put(SET_MESSAGE, &[SET_MUST_RECHARGE, id]);
        } else {
            self.put(MESSAGE_STANDARD, &[STD_FAILED]);
            self.miss(line, "shown as \"But it failed!\"");
        }
        self.put(SET_CONTINUATION_FLAG, &[id, 0]);
        Ok(())
    }

    fn on_start(&mut self, line: &Line, mv: Option<&MoveInfo>) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let (id, pos) = (self.ident(f), self.pos_of(f));
        let what =
            key(if line.get("condition").is_empty() { line.get("move") } else { line.get("condition") });
        match what.as_str() {
            "confusion" => {
                self.put(SET_MOVE_CONDITION, &[id, CONFUSION, CONFUSION_CONT]);
                self.put(ANIM_BY_POS, &[pos, ANIM_CONFUSED]);
                self.put(SET_MESSAGE, &[SET_CONFUSED, id]);
            }
            "leechseed" => {
                self.put(SET_MOVE_CONDITION, &[id, LEECH_SEED, 1]);
                self.put(SET_MESSAGE, &[SET_LEECH_SEEDED, id]);
                if let Some(mv) = mv {
                    self.seeders.insert(id, mv.user_pos);
                }
            }
            "focusenergy" => {
                self.put(SET_MESSAGE, &[SET_PUMPED, id]);
                self.miss(line, "message only: the clients' critical-hit stage isn't set");
            }
            _ => self.miss(line, "no mapping yet (a volatile condition)"),
        }
        Ok(())
    }

    fn on_end(&mut self, line: &Line) -> Result<()> {
        let id = self.ident(self.find(line.get("mon"))?);
        let what =
            key(if line.get("condition").is_empty() { line.get("move") } else { line.get("condition") });
        if what == "confusion" {
            self.put(CURE_MOVE_CONDITION, &[id, CONFUSION]);
            self.put(SET_MESSAGE, &[SET_CONFUSION_OVER, id]);
        } else if !line.has("silent") {
            self.miss(line, "no mapping yet (a volatile condition ending)");
        }
        Ok(())
    }

    fn on_activate(&mut self, line: &Line) -> Result<()> {
        let what =
            key(if line.get("condition").is_empty() { line.get("move") } else { line.get("condition") });
        let has_mon = !line.get("mon").is_empty();
        if !line.get("ability").is_empty() && has_mon && what.is_empty() {
            // an ability goes off: its banner slides in, what it did follows as lines with
            // `from:ability:…`, then the banner slides out (captured: Intimidate)
            let id = self.ident(self.find(line.get("mon"))?);
            self.close_banner();
            self.put(ABILITY_POPUP_IN, &[id]);
            self.banner = Some(id);
        } else if what == "confusion" && has_mon {
            let f = self.find(line.get("mon"))?;
            let (id, pos) = (self.ident(f), self.pos_of(f));
            self.put(ANIM_BY_POS, &[pos, ANIM_CONFUSED]);
            self.put(SET_MESSAGE, &[SET_IS_CONFUSED, id]);
        } else if (what == "protect" || what == "detect" || engine8::protect_like(&what)) && has_mon {
            let id = self.ident(self.find(line.get("mon"))?);
            self.put(SET_MESSAGE, &[SET_PROTECTED_FROM, id]);
        } else if (what == "quickguard" || what == "wideguard") && has_mon {
            // a guard stops a move for one Pokémon of its side: "Quick Guard protected X!" (set
            // 800) / "Wide Guard protected X!" (set 797), once per Pokémon it covered
            let id = self.ident(self.find(line.get("mon"))?);
            self.put(
                SET_MESSAGE,
                &[if what == "quickguard" { SET_QUICK_GUARD_FROM } else { SET_WIDE_GUARD_FROM }, id],
            );
        } else if what == "endure" && has_mon {
            let id = self.ident(self.find(line.get("mon"))?);
            self.put(SET_MESSAGE, &[SET_ENDURED, id]);
        } else if what == "splash" {
            self.put(MESSAGE_STANDARD, &[STD_NOTHING]);
        } else {
            self.miss(line, "no mapping yet (an effect's own message)");
        }
        Ok(())
    }

    fn on_singleturn(&mut self, line: &Line) -> Result<()> {
        let what = key(if line.get("move").is_empty() { line.get("condition") } else { line.get("move") });
        if what == "protect" || what == "detect" || what == "endure" || engine8::protect_like(&what) {
            // the clients count these moves used in a row (their chance falls): `25` (ID, 3, n)
            let id = self.ident(self.find(line.get("mon"))?);
            let n = self.protects.entry(id).or_insert(0);
            *n += 1;
            let n = *n;
            self.put(SET_POKE_COUNTER, &[id, COUNTER_PROTECT, n]);
            self.put(SET_MESSAGE, &[if what == "endure" { SET_BRACED } else { SET_PROTECTED }, id]);
        } else if what == "quickguard" || what == "wideguard" {
            // captured (our Bronzong's Quick Guard, a trainer double): `30` (user, 6, move) ·
            // `5A 162` (the user's side) "Quick Guard protected your team!" · `25` (ID, 3, n): the
            // guards share Protect's count of moves used in a row. battler writes `singleturn`
            // with the user (the guard covers its side). Wide Guard the same with 160.
            let f = self.find(line.get("mon"))?;
            let id = self.ident(f);
            let side = self.players[f.0].side;
            let n = self.protects.entry(id).or_insert(0);
            *n += 1;
            let n = *n;
            let std = if what == "quickguard" { STD_QUICK_GUARD } else { STD_WIDE_GUARD };
            self.put(MESSAGE_STANDARD, &[std, side]);
            self.put(SET_POKE_COUNTER, &[id, COUNTER_PROTECT, n]);
        } else {
            self.miss(line, "no mapping yet (a one-turn effect)");
        }
        Ok(())
    }

    // stat stages
    fn stages(&mut self, line: &Line, up: bool) -> Result<()> {
        let id = self.ident(self.find(line.get("mon"))?);
        let by: u32 = line.get("by").parse().unwrap_or(1);
        let Some(stat) = stat_number(line.get("stat")) else {
            self.miss(line, "an unknown stat");
            return Ok(());
        };
        if by == 0 {
            self.put(SET_MESSAGE, &[if up { SET_STAT_MAX } else { SET_STAT_MIN }, id, stat]);
            return Ok(());
        }
        self.put(if up { STAT_STAGE_UP } else { STAT_STAGE_DOWN }, &[id, stat, by]);
        self.put(if up { RAISE_STAT } else { LOWER_STAT }, &[id, stat, by]);
        self.put(SET_MESSAGE, &[if up { SET_STAT_UP } else { SET_STAT_DOWN }, id, stat, by]);
        Ok(())
    }

    fn on_weather(&mut self, line: &Line) -> Result<()> {
        let Some(number) = weather_number(&key(line.get("weather"))) else {
            self.miss(line, "a weather the game doesn't have");
            return Ok(());
        };
        if line.has("residual") {
            if number == 3 || number == 4 {
                self.weather_anim = ANIM_WEATHER_TURN;
            }
            return Ok(());
        }
        self.weather = number;
        // 5 turns; a weather started by an ability stays (255 = no end), with the ability's banner
        let by_ability = line.get("from").starts_with("ability:");
        if by_ability && !line.get("of").is_empty() && self.banner.is_none() {
            let id = self.ident(self.find(line.get("of"))?);
            self.banner = Some(id);
            self.put(ABILITY_POPUP_IN, &[id]);
        }
        self.put(WEATHER_START, &[number, if by_ability { 255 } else { 5 }]);
        Ok(())
    }

    fn on_itemend(&mut self, line: &Line) -> Result<()> {
        let id = self.ident(self.find(line.get("mon"))?);
        // the clients' copy loses the item; what it did (the HP, the cure) follows as its own
        // line with `from:item:…`, where the item's animation is played
        let item = u32::from(self.lookup.item(line.get("item")));
        self.put(SET_ITEM, &[id, 0]);
        self.put(CONSUME_ITEM, &[id, item]);
        // used up (eaten, a Gem, an Air Balloon popped …) unless a foe's move took it (Knock Off,
        // Thief, Trick: Gen 5 gives those back after the battle)
        if self.emit && !line.get("from").starts_with("move:") {
            self.out.items_used.push(id);
        }
        Ok(())
    }

    /// Mega Evolution: the stone reacts, the form changes (the client swaps the sprite), then the
    /// clients' copy gets the new form's numbers (stats 0x13, types 0x16, ability 0x1D).
    fn on_mega(&mut self, line: &Line) -> Result<()> {
        let f = self.find(line.get("mon"))?;
        let id = self.ident(f);
        let name = line.get("species");
        let (mut species, mut form) = self.lookup.form(name);
        if species == 0 {
            let base = name.split("-Mega").next().unwrap_or(name);
            species = if self.mon(f).species != 0 { self.mon(f).species } else { self.lookup.species(base) };
            form = 1;
        }
        let item =
            u32::from(self.lookup.item(line.get("from").strip_prefix("item:").unwrap_or(line.get("from"))));
        self.put(SET_MESSAGE, &[engine8::our_set("mega_reacting"), id, item]); // (Pokémon, item)
        self.change_form(f, species, form);
        // (Pokémon, Pokémon): the second blank is the species' name (a species number there crashed
        // the client). Two Pokémon names make it a seven-line set (src/events/engine_texts.py
        // set_size); the old three-line 1231 showed a foe's as another message (card 2xsy9p6q)
        self.put(SET_MESSAGE, &[engine8::our_set("mega_evolved_into"), id, id]);
        self.out.megas.push(id);
        Ok(())
    }

    /// It stands on the field (a fainted one doesn't, from its `faint` line on).
    fn is_out(&self, f: Found) -> bool {
        self.players[f.0].active.values().any(|&k| k == f.1)
    }

    /// Its form from now on. The game's `4F` changes the sprite of a Pokémon that is out. One that isn't
    /// (a changed one that has just fainted turns back) has none any more: the command would read the
    /// sprite's freed memory. It waits until the Pokémon comes out again (`on_switch`).
    fn show_form(&mut self, f: Found, form: u8) {
        let id = self.ident(f);
        let out = self.is_out(f);
        let mon = &mut self.players[f.0].mons[f.1];
        mon.form = form;
        mon.form_waits = !out;
        if out {
            self.put(CHANGE_FORM, &[id, u32::from(form)]);
        }
    }

    fn change_form(&mut self, f: Found, species: u16, form: u8) {
        let id = self.ident(f);
        self.show_form(f, form);
        let Some(data) = self.lookup.form_data.get(&(species, form)).cloned() else {
            return;
        };
        if self.mon(f).level != 0 {
            for (number, value) in (8..=12).zip(self.mon(f).stats_as(&data.base)) {
                self.put(SET_REAL_STAT, &[id, number, value]);
            }
        }
        self.put(CHANGE_TYPE, &[id, u32::from(data.types[0]) | u32::from(data.types[1]) << 8]);
        if let Some(&ability) = data.abilities.iter().find(|&&a| a != 0) {
            self.put(CHANGE_ABILITY, &[id, u32::from(ability)]);
        }
    }
}

// --- Round 3: volatile conditions, two-turn moves, item / type / ability changes ----------------
//
// The rest of the translator's table (docs/BATTLE_ENGINE.md "Round 3"): each sequence captured
// from the game's own server with tools/engine/capture.py (moves written into a battle against
// a wild Pokémon, 2026-11-29), unless its note says "m" (made from the command list and the
// texts, not seen). Kept apart from the cases above so the two halves can change separately.

/// Command ids round 3 writes that the earlier cases didn't need.
mod r3id {
    pub const STAT_STAGE_RESET: u16 = 0x0D;
    pub const RESET_CONTINUATION_FLAG: u16 = 0x1A;
    pub const CREATE_SUBSTITUTE: u16 = 0x27;
    pub const REMOVE_SUBSTITUTE: u16 = 0x28;
    pub const HIDE: u16 = 0x31;
    pub const TRANSFORM: u16 = 0x53;
    pub const SUBSTITUTE_CREATE: u16 = 0x51;
    pub const SUBSTITUTE_DELETE: u16 = 0x52;
    pub const CHANGE_ABILITY_ACT: u16 = 0x49;
    pub const SWAP_ABILITY: u16 = 0x4A;
    pub const HP_ZERO: u16 = 0x03;
    pub const MOVE_DAMAGE: u16 = 0x32;
}

/// A volatile condition the game keeps as a "move condition" (`0F` ID, number, how it
/// continues): its number, its turns (the continuation word: bits 0–2 = 2 "for some turns",
/// bits 3–8 the turns, bits 9+ a parameter such as the disabled move), the start / end /
/// "can't" texts (set messages, the Pokémon first).
struct Volatile {
    number: u32,
    turns: u32,
    start: u32,
    end: u32,
    cant: u32,
}

/// Captured: Taunt `0F (ID, 11, 26)` + set 568, worn off: set 574; Disable `0F (ID, 13, 16930)`
/// (= 2 | 4 << 3 | Tackle << 9) + set 592 (ID, move), "is disabled" 595 (ID, move). Encore: m.
fn volatile(key: &str) -> Option<Volatile> {
    Some(match key {
        "taunt" => Volatile { number: 11, turns: 3, start: 568, end: 574, cant: 571 },
        "disable" => Volatile { number: 13, turns: 4, start: 592, end: 598, cant: 595 },
        // m: the number from PW2Code's condition list (Headers/conditions.h, which matches every
        // number captured: 11 Taunt, 13 Disable, 18 Leech Seed, 20 Perish Song, 26 charging)
        "encore" => Volatile { number: 23, turns: 3, start: 559, end: 562, cant: 0 },
        _ => return None,
    })
}

/// A type's number in the game (0 Normal … 16 Dark, 17 Fairy: `src/types.json`).
fn type_number(name: &str) -> Option<u32> {
    const TYPES: [&str; 18] = [
        "normal", "fighting", "flying", "poison", "ground", "rock", "bug", "ghost", "steel", "fire", "water",
        "grass", "electric", "psychic", "ice", "dragon", "dark", "fairy",
    ];
    let k = key(name);
    TYPES.iter().position(|&t| t == k).map(|n| n as u32)
}

/// The continuation word for `turns` turns with a parameter (`0F`'s third argument).
fn for_turns(turns: u32, param: u32) -> u32 {
    2 | turns << 3 | param << 9
}

// set messages (the Pokémon first)
const SET_SUB_PUT: u32 = 785; // "X put in a substitute!" (captured)
const SET_SUB_ALREADY: u32 = 788;
const SET_SUB_TOOK: u32 = 791; // "The substitute took damage for X!"
const SET_SUB_FADED: u32 = 794; // "X's substitute faded!"
const SET_TRANSFORMED: u32 = 644; // "X transformed into Y!" (X, Y)
const SET_KNOCKED_OFF: u32 = 1050; // "X knocked off Y's ITEM!" (X, Y, item)
const SET_STOLE: u32 = 1057; // "X stole Y's ITEM!" (X, Y, item)
const SET_SWITCHED_ITEMS: u32 = 682; // "X switched items with its target!"
const SET_OBTAINED: u32 = 685; // "X obtained one ITEM." (X, item)
const SET_TYPE_BECAME: u32 = 896; // "X transformed into the TYPE type!" (X, type)
const SET_SWAPPED_ABILITIES: u32 = 508;
const SET_ACQUIRED: u32 = 405; // "X acquired ABILITY!" (X, ability) (captured: Worry Seed / Entrainment)
const SET_HUNG_ON: u32 = 1007; // "X hung on using its ITEM!" (X, item)
const SET_PERISH_COUNT: u32 = 860; // "X's perish count fell to N!" (X, n)
const SET_RESTED: u32 = 638; // "X slept and became healthy!"
const SET_WRAPPED: u32 = 810; // "X was wrapped by Y!" (X, Y)
const SET_HURT_BY: u32 = 372; // "X is hurt by MOVE!" (X, move)
const SET_FREED: u32 = 375; // "X was freed from MOVE!" (X, move)
const SET_CENTER: u32 = 670; // "X became the center of attention!"
const SET_HELPING: u32 = 1044; // "X is ready to help Y!" (X, Y)
const SET_DROWSY: u32 = 667; // "X grew drowsy!"
const SET_CHARGING: u32 = 664; // "X began charging power!"
const SET_STORING: u32 = 747; // Bide: "X is storing energy!"
const SET_UNLEASHED: u32 = 750; // "X unleashed energy!"
const STD_ALL_STATS_RESET: u32 = 101; // Haze
const STD_PERISH: u32 = 119; // "All Pokémon hearing the song will faint in three turns!"
pub const STD_FORFEITED: u32 = 198;
const STD_TOO_WEAK_FOR_SUB: u32 = 123;

/// Round 3's state between lines.
#[derive(Debug, Default)]
pub struct Round3 {
    /// A Substitute being made: (ID, the HP it cost) once the cost was written.
    sub_cost: Option<(u32, u32)>,
    /// Its `start` came before the cost (battler's order): the ID waiting for the cost.
    sub_waiting: Option<u32>,
    /// A Focus Sash / Band that went off: the Pokémon and the item, said after its damage.
    hung_on: Option<(u32, u32)>,
    /// Pokémon ID → the two-turn move it is charging (its second turn costs no PP).
    pub(super) charging: HashMap<u32, u16>,
    /// Its turn flag (0 = none), reset on the second turn.
    charge_flag: HashMap<u32, u32>,
    /// A Trick / Switcheroo in progress: the items handed out so far ((ID, item, is the
    /// target)) and how many each side lost.
    trick_got: Vec<(u32, u32, bool)>,
    trick_lost: usize,
    /// A Thief / Covet in progress: (the one stolen from, the item).
    stolen: Option<(u32, u32)>,
    /// Transformed Pokémon: (player, mon) → its own moves, back when it leaves the field.
    transformed: HashMap<(usize, usize), Vec<u16>>,
    /// Skill Swap: (the user, its old ability), from its `abilityend`.
    swap_old: Option<(u32, u32)>,
    /// Rest: the Pokémon whose HP comes back next (no text).
    rested: Option<u32>,
}

/// A two-turn move's first turn (captured: Fly, Dig, Solar Beam): the text, whether the user
/// hides (`31 Hide` (ID, 1); every second turn ends `31` (ID, 0)), the turn flag the game sets
/// meanwhile (`19` (ID, flag) / `1A` on the second turn: Fly 3, Dig 5; Solar Beam none).
fn two_turn(key: &str) -> Option<(u32, bool, u32)> {
    Some(match key {
        "fly" | "bounce" => (if key == "fly" { 529 } else { 544 }, true, 3),
        "dig" => (538, true, 5),
        "dive" => (535, true, 4),                         // m
        "shadowforce" | "phantomforce" => (541, true, 6), // m
        "solarbeam" | "solarblade" => (553, false, 0),
        "skullbash" => (556, false, 0), // m
        "skyattack" => (550, false, 0), // m
        "razorwind" => (547, false, 0), // m
        _ => return None,
    })
}

/// The "must recharge" turn flag (captured: Hyper Beam `19` (ID, 12) after its damage, `1A`
/// (ID, 12) the next turn with set 848).
const FLAG_RECHARGE: u32 = 12;
/// The "move condition" a charging Pokémon has (`0F` (ID, 26, 2 turns with the move)).
const CHARGING: u32 = 26;
/// The "its item was knocked off" turn flag (captured: Knock Off `19` (target, 15)).
const FLAG_KNOCKED_OFF: u32 = 15;
/// Focus Energy's turn flag (captured: `19` (ID, 9)).
const FLAG_FOCUS_ENERGY: u32 = 9;

impl Translator {
    /// Round 3's lines and cases: `Ok(true)` = handled here.
    fn round3(&mut self, line: &Line, mv: Option<&MoveInfo>) -> Result<bool> {
        let what = || key(if line.get("move").is_empty() { line.get("condition") } else { line.get("move") });
        match line.title.as_str() {
            "start" => {
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                if let Some(v) = volatile(&what()) {
                    // Disable's parameter: the move it disabled
                    let disabled = u32::from(self.lookup.move_id(line.get("disabledmove")));
                    let param = if what() == "disable" { disabled } else { 0 };
                    self.put(SET_MOVE_CONDITION, &[id, v.number, for_turns(v.turns, param)]);
                    if what() == "disable" {
                        self.put(SET_MESSAGE, &[v.start, id, disabled]);
                    } else {
                        self.put(SET_MESSAGE, &[v.start, id]);
                    }
                    return Ok(true);
                }
                match what().as_str() {
                    "substitute" => {
                        match self.r3.sub_cost.take() {
                            Some((sid, cost)) if sid == id => self.substitute_made(id, cost),
                            _ => self.r3.sub_waiting = Some(id),
                        }
                        Ok(true)
                    }
                    "focusenergy" => {
                        // captured: 30 at the user, 19 (ID, 9) (its critical-hit flag), set 1041
                        self.put(SET_CONTINUATION_FLAG, &[id, FLAG_FOCUS_ENERGY]);
                        self.put(SET_MESSAGE, &[SET_PUMPED, id]);
                        Ok(true)
                    }
                    "perishsong" => {
                        // captured: each turn's end, set 860 (ID, count) per Pokémon
                        let n: u32 = line.get("perish").parse().unwrap_or(3);
                        self.put(SET_MESSAGE, &[SET_PERISH_COUNT, id, n]);
                        Ok(true)
                    }
                    "yawn" => {
                        self.put(SET_MESSAGE, &[SET_DROWSY, id]); // m
                        Ok(true)
                    }
                    "charge" => {
                        // m: its turn flag 2 (PW2Code's flag list, which has Fly 3, Dig 5,
                        // Focus Energy 9 and "no action" 12 as captured), the text
                        self.put(SET_CONTINUATION_FLAG, &[id, 2]);
                        self.put(SET_MESSAGE, &[SET_CHARGING, id]);
                        Ok(true)
                    }
                    "bide" => {
                        self.put(SET_MESSAGE, &[SET_STORING, id]); // m
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            }
            "end" if volatile(&what()).is_some() || what() == "substitute" => {
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                if let Some(v) = volatile(&what()) {
                    self.put(CURE_MOVE_CONDITION, &[id, v.number]);
                    self.put(SET_MESSAGE, &[v.end, id]);
                    return Ok(true);
                }
                match what().as_str() {
                    "substitute" => {
                        // m: the doll goes (the game's sprite swap back), then the text
                        self.put(r3id::REMOVE_SUBSTITUTE, &[id]);
                        self.put(r3id::SUBSTITUTE_DELETE, &[id]);
                        self.put(SET_MESSAGE, &[SET_SUB_FADED, id]);
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            }
            "cant"
                if key(line.get("from")).ends_with("mustrecharge")
                    || key(line.get("from")) == "moverecharge" =>
            {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(r3id::RESET_CONTINUATION_FLAG, &[id, FLAG_RECHARGE]);
                self.put(SET_MESSAGE, &[SET_MUST_RECHARGE, id]);
                Ok(true)
            }
            "cant" if key(line.get("from")) == "moveimprison" => {
                // a move sealed by the foe's Imprison: "X can't use the sealed Y!" (set 589: ID,
                // move) (m: from the texts; the sweep's last generic line before the first Gym)
                let id = self.ident(self.find(line.get("mon"))?);
                let m = u32::from(self.lookup.move_id(line.get("move")));
                self.put(SET_MESSAGE, &[SET_SEALED, id, m]);
                self.put(SET_CONTINUATION_FLAG, &[id, 0]);
                Ok(true)
            }
            "cant" => {
                let cause = key(line.get("from"));
                let cause = cause.strip_prefix("move").unwrap_or(&cause).to_owned();
                let Some(v) = volatile(&cause).filter(|v| v.cant != 0) else { return Ok(false) };
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                // Disable and Taunt name the move (Taunt's line is vanilla's "X can't use MOVE after
                // the taunt!" since Engine 12: PW2Code's "this move" form is gone)
                if (cause == "disable" || cause == "taunt") && !line.get("name").is_empty() {
                    let m = u32::from(self.lookup.move_id(line.get("name")));
                    self.put(SET_MESSAGE, &[v.cant, id, m]);
                } else {
                    self.put(SET_MESSAGE, &[v.cant, id]);
                }
                self.put(SET_CONTINUATION_FLAG, &[id, 0]);
                Ok(true)
            }
            "damage" if mv.is_some_and(|m| m.mv == SUBSTITUTE) => {
                // a Substitute's cost (the move's own `damage` on its user, no cause)
                let Some(mv) = mv else { return Ok(false) };
                if mv.mv != SUBSTITUTE || !line.get("from").is_empty() {
                    return Ok(false);
                }
                let f = self.find(line.get("mon"))?;
                if self.ident(f) != mv.user {
                    return Ok(false);
                }
                let id = mv.user;
                let cost = (-self.set_hp(f, line.get("health"))).max(0) as u32;
                self.put(SUBTRACT_HP, &[id, cost]);
                self.put(SIMPLE_HP, &[id]);
                if self.r3.sub_waiting.take() == Some(id) {
                    self.substitute_made(id, cost);
                } else {
                    self.r3.sub_cost = Some((id, cost));
                }
                Ok(true)
            }
            "prepare" => {
                let f = self.find(line.get("mon"))?;
                let (id, pos) = (self.ident(f), self.pos_of(f));
                let mvid = self.lookup.move_id(line.get("move"));
                let Some((text, hides, flag)) = two_turn(&what()) else { return Ok(false) };
                if flag != 0 {
                    self.put(SET_CONTINUATION_FLAG, &[id, flag]);
                }
                self.put(SET_MESSAGE, &[text, id]);
                let target = if line.get("target").is_empty() {
                    self.facing(f.0)
                } else {
                    self.pos_of(self.find(line.get("target"))?)
                };
                // (Engine 8: Phantom Force's first turn plays its stand-in, Shadow Force)
                self.put(
                    MOVE_ANIM,
                    &[pos, target, u32::from(crate::lookup::anim_move(mvid, line.get("move"))), 0],
                );
                if hides {
                    self.put(r3id::HIDE, &[id, 1]);
                }
                self.put(SET_MOVE_CONDITION, &[id, CHARGING, for_turns(2, u32::from(mvid))]);
                self.r3.charging.insert(id, mvid);
                self.r3.charge_flag.insert(id, flag);
                Ok(true)
            }
            "activate" if what() == "mustrecharge" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_CONTINUATION_FLAG, &[id, FLAG_RECHARGE]);
                Ok(true)
            }
            "status" if mv.is_some_and(|m| m.mv == REST) && key(line.get("status")) == "sleep" => {
                // captured: 0F (ID, 2, 2 turns | 3 << 3 = 26) · 35 (ID, 2) · 4D 598 · set 638
                // "slept and became healthy!"; its HP follows without a text (`heal` below)
                let f = self.find(line.get("mon"))?;
                let (id, pos) = (self.ident(f), self.pos_of(f));
                self.players[f.0].mons[f.1].status = "sleep".to_owned();
                self.put(SET_MOVE_CONDITION, &[id, 2, for_turns(3, 0)]);
                self.put(STATUS_ICON, &[id, 2]);
                self.put(ANIM_BY_POS, &[pos, 598]);
                self.put(SET_MESSAGE, &[SET_RESTED, id]);
                self.r3.rested = Some(id);
                Ok(true)
            }
            "heal" if mv.is_some_and(|m| m.mv == REST) && line.get("from").is_empty() => {
                let f = self.find(line.get("mon"))?;
                let (id, pos) = (self.ident(f), self.pos_of(f));
                let gained = self.set_hp(f, line.get("health")).max(0) as u32;
                self.r3.rested = None;
                if gained > 0 {
                    self.put(ANIM_BY_POS, &[pos, ANIM_HEAL]);
                    self.put(ADD_HP, &[id, gained]);
                    self.put(SIMPLE_HP, &[id]);
                }
                Ok(true)
            }
            "fieldactivate" if what() == "perishsong" => {
                // captured: 0F (ID, 20, …) for each Pokémon hearing it, then std 119; the counts
                // come as `start … perish:n` lines (set 860 (ID, n))
                for (p, k) in self.on_field() {
                    let id = self.players[p].mons[k].ident;
                    self.put(SET_MOVE_CONDITION, &[id, PERISH, for_turns(3, 0)]);
                }
                self.put(MESSAGE_STANDARD, &[STD_PERISH]);
                Ok(true)
            }
            "activate" if trap_text(&what()).is_some() && !line.get("of").is_empty() => {
                // a binding move holds its target: "X was wrapped by Y!" (m)
                let id = self.ident(self.find(line.get("mon"))?);
                let by = self.ident(self.find(line.get("of"))?);
                let (text, user_first) = trap_text(&what()).unwrap_or((SET_WRAPPED, false));
                self.put(SET_MESSAGE, &if user_first { [text, by, id] } else { [text, id, by] });
                Ok(true)
            }
            "damage" if line.get("from").starts_with("move:") && trap_text(&what_from(line)).is_some() => {
                // each turn: the bar, "X is hurt by Wrap!" (set 372: ID, move) (m)
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                let lost = (-self.set_hp(f, line.get("health"))).max(0) as u32;
                let m = u32::from(self.lookup.move_id(line.get("from").trim_start_matches("move:")));
                if lost > 0 {
                    self.put(SUBTRACT_HP, &[id, lost]);
                    self.put(SIMPLE_HP, &[id]);
                }
                self.put(SET_MESSAGE, &[SET_HURT_BY, id, m]);
                Ok(true)
            }
            "end" if trap_text(&what()).is_some() => {
                // "X was freed from Wrap!" (set 375: ID, move) (m)
                let id = self.ident(self.find(line.get("mon"))?);
                let m = u32::from(self.lookup.move_id(if line.get("move").is_empty() {
                    line.get("condition")
                } else {
                    line.get("move")
                }));
                self.put(SET_MESSAGE, &[SET_FREED, id, m]);
                Ok(true)
            }
            "typechange" => {
                // captured (Soak): 16 ChangeType (ID, type | type << 8) · set 896 (ID, type)
                let id = self.ident(self.find(line.get("mon"))?);
                let types: Vec<u32> = line.get("types").split(['/', ',']).filter_map(type_number).collect();
                let Some(&first) = types.first() else {
                    self.miss(line, "a type the game doesn't have");
                    return Ok(true);
                };
                let second = types.get(1).copied().unwrap_or(first);
                self.put(CHANGE_TYPE, &[id, first | second << 8]);
                self.put(SET_MESSAGE, &[SET_TYPE_BECAME, id, first]);
                Ok(true)
            }
            "activate" if what() == "endure" && !line.get("mon").is_empty() => {
                // captured: "X endured the hit!" (set 514) comes after the hit's damage, which
                // battler writes after this line
                let id = self.ident(self.find(line.get("mon"))?);
                self.r3.hung_on = Some((id, 0));
                Ok(true)
            }
            "itemend"
                if ["focussash", "focusband"].contains(&key(line.get("item")).as_str())
                    && line.get("from").is_empty() =>
            {
                // the item goes (1E / 17 as for every used item); "X hung on using its Focus
                // Sash!" (set 1007: ID, item) after the hit (m, by Endure's order)
                self.on_itemend(line)?;
                let id = self.ident(self.find(line.get("mon"))?);
                self.r3.hung_on = Some((id, u32::from(self.lookup.item(line.get("item")))));
                Ok(true)
            }
            "damage"
                if line.get("from").is_empty() && mv.is_some_and(|m| m.ohko.contains(line.get("mon"))) =>
            {
                // captured (Fissure): 03 HPZero (ID) · 32 MoveDamage (ID, 1, move) · 34 OHKOMove
                // (ID) · 2D (ID, user, its position, type, move, the HP it had); the client says
                // "It's a one-hit KO!" itself
                let Some(m) = mv else { return Ok(false) };
                let f = self.find(line.get("mon"))?;
                let id = self.ident(f);
                let lost = (-self.set_hp(f, line.get("health"))).max(0) as u32;
                self.put(r3id::HP_ZERO, &[id]);
                self.put(r3id::MOVE_DAMAGE, &[id, 1, u32::from(m.mv)]);
                self.put(OHKO_MOVE, &[id]);
                self.put(ADD_MOVE_DAMAGE, &[id, m.user, m.user_pos, m.typ, u32::from(m.mv), lost]);
                Ok(true)
            }
            "damage" if self.r3.hung_on.is_some() && line.get("from").is_empty() => {
                let id = self.ident(self.find(line.get("mon"))?);
                let Some((who, item)) = self.r3.hung_on.filter(|h| h.0 == id) else { return Ok(false) };
                self.r3.hung_on = None;
                self.on_damage(line, mv)?;
                if item == 0 {
                    self.put(SET_MESSAGE, &[SET_ENDURED, who]);
                } else {
                    self.put(SET_MESSAGE, &[SET_HUNG_ON, who, item]);
                }
                Ok(true)
            }
            "singleturn" if ["followme", "ragepowder", "spotlight"].contains(&what().as_str()) => {
                // "X became the center of attention!" (set 670) (m: the text, doubles only)
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_CENTER, id]);
                Ok(true)
            }
            "singleturn" if what() == "helpinghand" => {
                // "X is ready to help Y!" (set 1044: the helper, the one helped) (m)
                let helped = self.ident(self.find(line.get("mon"))?);
                let helper =
                    if line.get("of").is_empty() { helped } else { self.ident(self.find(line.get("of"))?) };
                self.put(SET_MESSAGE, &[SET_HELPING, helper, helped]);
                Ok(true)
            }
            "activate" if what() == "bide" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_STORING, id]); // m
                Ok(true)
            }
            "end" if what() == "bide" => {
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_UNLEASHED, id]); // m
                Ok(true)
            }
            "clearallboosts" => {
                // Haze: every stage back to 0 (0D StatStageReset per Pokémon), std 101 (m)
                for (p, k) in self.on_field() {
                    let id = self.players[p].mons[k].ident;
                    self.put(r3id::STAT_STAGE_RESET, &[id]);
                }
                self.put(MESSAGE_STANDARD, &[STD_ALL_STATS_RESET]);
                Ok(true)
            }
            "end" if ["yawn", "charge", "focusenergy"].contains(&what().as_str()) => Ok(true), // no text in the game
            "activate" if what() == "substitute" && !line.get("mon").is_empty() => {
                // the doll takes a hit: "The substitute took damage for X!" (set 791) (m; making
                // a substitute crashed the game's own battle in our ROM, so its hits weren't seen)
                let id = self.ident(self.find(line.get("mon"))?);
                self.put(SET_MESSAGE, &[SET_SUB_TOOK, id]);
                Ok(true)
            }
            "fail" if mv.is_some_and(|m| m.mv == SUBSTITUTE) && line.get("what").is_empty() => {
                // "already has a substitute!" (set 788) or "too weak to make a substitute!" (std 123)
                let f = self.find(line.get("mon"))?;
                let (id, m) = (self.ident(f), self.mon(f));
                if m.max_hp != 0 && m.hp * 4 <= m.max_hp {
                    self.put(MESSAGE_STANDARD, &[STD_TOO_WEAK_FOR_SUB]);
                } else {
                    self.put(SET_MESSAGE, &[SET_SUB_ALREADY, id]);
                }
                Ok(true)
            }
            "activate" if what() == "skillswap" => Ok(true), // said with the abilities below
            "abilityend" if line.get("from").starts_with("move:") => {
                // the ability goes; Skill Swap's user's old one is the target's new one
                let id = self.ident(self.find(line.get("mon"))?);
                if key(line.get("from")) == "moveskillswap" && line.get("of").is_empty() {
                    self.r3.swap_old = Some((id, u32::from(self.lookup.ability(line.get("ability")))));
                }
                Ok(true)
            }
            "abilitystart" if line.get("from").starts_with("move:") => {
                let id = self.ident(self.find(line.get("mon"))?);
                let ability = u32::from(self.lookup.ability(line.get("ability")));
                if key(line.get("from")) == "moveskillswap" {
                    // captured: 4A SwapAbility (user, target, the user's new, the target's new) ·
                    // set 508 (user) · 58 (user) · 58 (target); the second half writes nothing
                    if let Some((user, old)) = self.r3.swap_old.take().filter(|s| s.0 == id) {
                        let target = self.ident(self.find(line.get("source"))?);
                        self.put(r3id::SWAP_ABILITY, &[user, target, ability, old]);
                        self.put(SET_MESSAGE, &[SET_SWAPPED_ABILITIES, user]);
                        self.put(ABILITY_POPUP_OUT, &[user]);
                        self.put(ABILITY_POPUP_OUT, &[target]);
                    }
                } else {
                    // captured (Entrainment; Worry Seed the same): 49 ChangeAbilityAct (ID,
                    // ability) · set 405 (ID, ability) · 1D ChangeAbility · 58 (ID)
                    self.put(r3id::CHANGE_ABILITY_ACT, &[id, ability]);
                    self.put(SET_MESSAGE, &[SET_ACQUIRED, id, ability]);
                    self.put(CHANGE_ABILITY, &[id, ability]);
                    self.put(ABILITY_POPUP_OUT, &[id]);
                }
                Ok(true)
            }
            "itemend" if line.get("from").starts_with("move:") => self.item_taken(line),
            "itemstart" if line.get("from").starts_with("move:") => self.item_given(line),
            "transform" => {
                // captured: 53 Transform (ID, target ID) · set 644 (ID, target ID); its moves are
                // the target's from now on (`04` names their slots), its own back when it leaves
                let f = self.find(line.get("mon"))?;
                let into = self.find(line.get("into"))?;
                let (id, other) = (self.ident(f), self.ident(into));
                self.put(r3id::TRANSFORM, &[id, other]);
                self.put(SET_MESSAGE, &[SET_TRANSFORMED, id, other]);
                let theirs = self.mon(into).moves.clone();
                let own = std::mem::replace(&mut self.players[f.0].mons[f.1].moves, theirs);
                self.r3.transformed.entry((f.0, f.1)).or_insert(own);
                Ok(true)
            }
            "switch" | "drag" | "faint" | "switchout" => {
                // a transformed Pokémon leaving gets its own moves back (then the usual handling)
                let leaving: Vec<(usize, usize)> = self.r3.transformed.keys().copied().collect();
                for (p, k) in leaving {
                    let goes = match line.title.as_str() {
                        "switch" | "drag" => {
                            line.get("player") == self.players[p].ident
                                && line
                                    .get("position")
                                    .parse::<u32>()
                                    .ok()
                                    .and_then(|e| self.players[p].active.get(&e))
                                    == Some(&k)
                        }
                        _ => self.find(line.get("mon")).is_ok_and(|f| (f.0, f.1) == (p, k)),
                    };
                    if goes && let Some(own) = self.r3.transformed.remove(&(p, k)) {
                        self.players[p].mons[k].moves = own;
                    }
                }
                Ok(false)
            }
            "forfeited" => {
                self.put(MESSAGE_STANDARD, &[STD_FORFEITED]);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// A two-turn move's second turn, after its `59` (captured): the charge condition ends
    /// (`11` (ID, 26)) and its turn flag (`1A`), if it has one.
    fn unleash(&mut self, id: u32) {
        self.put(CURE_MOVE_CONDITION, &[id, CHARGING]);
        if let Some(flag) = self.r3.charge_flag.remove(&id).filter(|&f| f != 0) {
            self.put(r3id::RESET_CONTINUATION_FLAG, &[id, flag]);
        }
    }

    /// The battle position a move without a named target goes at: the first Pokémon out on
    /// another side (a single battle: the foe).
    fn facing(&self, player: usize) -> u32 {
        for (pi, p) in self.players.iter().enumerate() {
            if self.players[pi].side != self.players[player].side
                && let Some((&epos, _)) = p.active.iter().next()
            {
                return p.pos(Some(epos));
            }
        }
        NO_TARGET
    }

    /// A move takes a held item (`itemend` with `from:move:…`). Captured: Knock Off = (after its
    /// damage) set 1050 (user, target, item) · `19` (target, 15) · `1E SetItem` (target, 0);
    /// Trick = set 682 (user), then what each got (see `item_given`). Thief: m.
    fn item_taken(&mut self, line: &Line) -> Result<bool> {
        let f = self.find(line.get("mon"))?;
        let id = self.ident(f);
        let item = u32::from(self.lookup.item(line.get("item")));
        let by = key(line.get("from").trim_start_matches("move:"));
        match by.as_str() {
            "knockoff" => {
                let user = self.ident(self.find(line.get("of"))?);
                self.put(SET_MESSAGE, &[SET_KNOCKED_OFF, user, id, item]);
                self.put(SET_CONTINUATION_FLAG, &[id, FLAG_KNOCKED_OFF]);
                self.put(SET_ITEM, &[id, 0]);
            }
            "trick" | "switcheroo" => {
                if self.r3.trick_lost == 0 && self.r3.trick_got.is_empty() {
                    // the first of the pair names the user (`of`), or is the user's own
                    let user =
                        if line.get("of").is_empty() { id } else { self.ident(self.find(line.get("of"))?) };
                    self.put(SET_MESSAGE, &[SET_SWITCHED_ITEMS, user]);
                }
                self.r3.trick_lost += 1;
            }
            "thief" | "covet" => self.r3.stolen = Some((id, item)),
            "fling" => {
                // Engine 8: "X flung its ITEM!" was said by the `activate` line before
                self.put(SET_ITEM, &[id, 0]);
            }
            "bugbite" | "pluck" | "incinerate" => {
                // eaten / burnt up by the foe's move: the item is gone (m: the text follows as
                // the berry's own effect, or none)
                self.put(SET_ITEM, &[id, 0]);
            }
            _ => {
                self.put(SET_ITEM, &[id, 0]);
                self.miss(line, "the item goes; no message for this move yet");
            }
        }
        Ok(true)
    }

    /// A move gives a held item (`itemstart` with `from:move:…`). Captured (Trick): set 685
    /// (target, what it got) · set 685 (user, what it got) · `1E` (user, item) · `1E` (target,
    /// item). Thief / Covet (m): set 1057 (user, target, item) · `1E` (target, 0) · `1E` (user, item).
    fn item_given(&mut self, line: &Line) -> Result<bool> {
        let f = self.find(line.get("mon"))?;
        let id = self.ident(f);
        let item = u32::from(self.lookup.item(line.get("item")));
        let by = key(line.get("from").trim_start_matches("move:"));
        match by.as_str() {
            "trick" | "switcheroo" => {
                // the target's line names the user (`of`)
                self.r3.trick_got.push((id, item, !line.get("of").is_empty()));
                if self.r3.trick_got.len() >= self.r3.trick_lost.max(1) {
                    let mut got = std::mem::take(&mut self.r3.trick_got);
                    self.r3.trick_lost = 0;
                    got.sort_by_key(|g| !g.2); // the target's first
                    for &(who, what, _) in &got {
                        self.put(SET_MESSAGE, &[SET_OBTAINED, who, what]);
                    }
                    for &(who, what, _) in got.iter().rev() {
                        self.put(SET_ITEM, &[who, what]);
                    }
                }
            }
            "thief" | "covet" => {
                let (from, _) = self.r3.stolen.take().unwrap_or((NO_TARGET, item));
                self.put(SET_MESSAGE, &[SET_STOLE, id, from, item]);
                if from != NO_TARGET {
                    self.put(SET_ITEM, &[from, 0]);
                }
                self.put(SET_ITEM, &[id, item]);
            }
            _ => {
                self.put(SET_ITEM, &[id, item]);
                self.put(SET_MESSAGE, &[SET_OBTAINED, id, item]);
            }
        }
        Ok(true)
    }

    /// Captured (Gyarados, Snorlax): `01` (ID, cost) · `41` · `27 CreateSubstitute` (ID, cost) ·
    /// `51 SubstituteCreate` (ID: the doll) · set 785, and no `30` for the move.
    fn substitute_made(&mut self, id: u32, cost: u32) {
        self.put(r3id::CREATE_SUBSTITUTE, &[id, cost]);
        self.put(r3id::SUBSTITUTE_CREATE, &[id]);
        self.put(SET_MESSAGE, &[SET_SUB_PUT, id]);
    }
}

const SUBSTITUTE: u16 = 164;
/// The animations that leave the target off the screen: Whirlwind, Roar.
const SENDS_AWAY: [u16; 2] = [18, 46];
const REST: u16 = 156;
const RAGE_POWDER: u16 = 476;
/// Perish Song's "move condition" number (captured: `0F` (ID, 20, …)).
const PERISH: u32 = 20;

/// A binding move's text when it takes hold (set messages), and whether the user is named
/// first ("X clamped Y!"); m: the texts are the game's, the sequence wasn't seen.
fn trap_text(key: &str) -> Option<(u32, bool)> {
    Some(match key {
        "wrap" => (SET_WRAPPED, false),
        "bind" => (803, false),
        "clamp" => (817, true),
        "whirlpool" => (824, false),
        "firespin" => (827, false),
        "magmastorm" => (830, false),
        "sandtomb" => (833, false),
        _ => return None,
    })
}

/// The move a line's `from:move:…` names, as a key.
fn what_from(line: &Line) -> String {
    key(line.get("from").trim_start_matches("move:"))
}

// --- Bag items and catching (docs/BATTLE_ENGINE.md "Engine 2: catching and bag items") ---------
//
// What the game's own server sends when the player uses an item from the Bag (captured with
// tools/engine/capture.py, US Black 2):
//
//   5A 33 (client, item)        "Nate used the Potion."
//   ... the item's effect ...   on a Pokémon on the field: 4D (its position, 606) first;
//                               on one in the party (not out): 4D (6, 658), and no HP bar (41)
//   4C 566 · 19 (user, 0)       the end of the item's turn
//
// Potion: 4D 611 · 02 · 41 · 5B 387. Antidote: 10 · 35 (ID, 0) · 5B 246 (each status its "cured"
// line). X Attack: 09 · 37 · 5B 27 (the engine's stages). Revive (a Pokémon in the party): 02 ·
// 5B 3, no 3A. Nothing happened: 5A 68 instead of the effect. A Poké Ball: 5A 33 · 46 BallThrow
// (position, shakes 0-3, caught, critical, 0, ball) · 19; the client says "Gotcha!" / "Oh, no!
// The Pokémon broke free!" itself, and the game's server sends nothing more after a catch (no
// win music: the game's own fanfare plays).

/// Standard message 33: "PLAYER used the ITEM." (client, item).
pub const STD_USED_ITEM: u32 = 33;
/// Standard message 67: "The Trainer blocked the Ball! Don't be a thief!".
pub const STD_BALL_BLOCKED: u32 = 67;
/// Standard message 68: "But it had no effect!".
pub const STD_NO_EFFECT: u32 = 68;
/// Set message 3: "X recovered from fainting!".
pub const SET_REVIVED: u32 = 3;
/// Set message 390: "X restored MOVE's PP!" (Pokémon, move).
pub const SET_PP_RESTORED: u32 = 390;
/// Set message 393: "X restored all its moves' PP!" (an Elixir).
pub const SET_ALL_PP_RESTORED: u32 = 393;
/// 0x4D at the Pokémon an item is used on (on the field).
pub const ANIM_ITEM_ON: u32 = 606;
/// 0x4D (6 = no position, 658) when it is in the party, not on the field.
pub const ANIM_ITEM_PARTY: u32 = 658;
/// 0x4C at the end of an item's turn.
pub const ANIM_ITEM_DONE: u32 = 566;

impl Translator {
    /// `useitem|player:…|name:…|target:…` and the lines its effect wrote (`heal`, `curestatus`,
    /// `boost`, `revive` + `sethp`, `restorepp`, `catch` / `catchfailed`, `uncatchable`).
    fn bag_item(&mut self, line: &Line, block: &[Line]) -> Result<()> {
        let pi = self.player_index(line.get("player"))?;
        let client = self.players[pi].client;
        let number = self.lookup.item(line.get("name"));
        if number == 0 {
            self.miss(line, "an item the game doesn't have");
        }
        // the Pokémon whose turn it was (the log doesn't say: the player's first one out)
        let user = self.players[pi].active.values().next().map_or(0, |&k| self.players[pi].mons[k].ident);
        if client == 0 {
            self.out.bag_items.push(number);
        }
        self.put(MESSAGE_STANDARD, &[STD_USED_ITEM, client, u32::from(number)]);
        let mut did = false;
        let mut first = true;
        let mut caught_one = false;
        let mut revived = None;
        // an Elixir restores every move: one line each, one message for all
        let all_moves = block.iter().filter(|l| l.title == "restorepp").count() > 1;
        let mut pp_mon = None;
        for l in block {
            // the line's own index for the commands it writes (test logs show each line with them)
            if let Some(n) = self.out.lines.iter().position(|r| *r == l.raw) {
                self.current = n;
            }
            match l.title.as_str() {
                "catch" | "catchfailed" => {
                    let f = self.find(l.get("mon"))?;
                    let caught = l.title == "catch";
                    let critical = l.has("critical");
                    // battler counts four shake checks; the game shows up to three shakes (a
                    // catch: three; a critical catch: one, as battler says)
                    let shakes = l.get("shakes").parse::<u32>().unwrap_or(0).min(3);
                    let shakes = if caught && !critical { 3 } else { shakes };
                    let pos = self.pos_of(f);
                    self.put(
                        BALL_THROW,
                        &[pos, shakes, u32::from(caught), u32::from(critical), 0, u32::from(number)],
                    );
                    if caught {
                        let ident = self.ident(f);
                        let member =
                            self.players[f.0].order.iter().position(|&m| m == f.1).unwrap_or(f.1) as u32;
                        self.out.caught.push(Caught { player: f.0, mon: f.1, ident, member });
                        if let Some(p) = f.2 {
                            self.players[f.0].active.remove(&p);
                        }
                        caught_one = true;
                        self.last_foe_caught = true;
                        if !self.players[f.0].active.is_empty() {
                            self.leave_caught(f);
                        }
                    }
                    did = true;
                }
                "uncatchable" => {
                    self.put(MESSAGE_STANDARD, &[STD_BALL_BLOCKED]);
                    did = true;
                }
                "heal" | "sethp" | "curestatus" | "boost" | "unboost" | "revive" | "restorepp" => {
                    let f = self.find(l.get("mon"))?;
                    if first {
                        if self.on_field_at(f) {
                            let pos = self.pos_of(f);
                            self.put(ANIM_BY_POS, &[pos, ANIM_ITEM_ON]);
                        } else {
                            self.put(ANIM_BY_POS, &[NO_TARGET, ANIM_ITEM_PARTY]);
                        }
                        first = false;
                    }
                    if l.title == "revive" {
                        // its HP comes with the next line (`sethp`): the words after it, as the
                        // game's server wrote them (02, then 5B 3)
                        revived = Some(self.ident(f));
                    } else {
                        if l.title == "restorepp" {
                            pp_mon = Some(self.ident(f));
                        }
                        self.bag_effect(l, f, all_moves)?;
                    }
                    did = true;
                }
                _ => self.line(l, None),
            }
            if let Some(id) = revived
                && l.title != "revive"
            {
                self.put(SET_MESSAGE, &[SET_REVIVED, id]);
                revived = None;
            }
        }
        if let Some(id) = revived {
            self.put(SET_MESSAGE, &[SET_REVIVED, id]);
        }
        if let Some(id) = pp_mon.filter(|_| all_moves) {
            self.put(SET_MESSAGE, &[SET_ALL_PP_RESTORED, id]);
        }
        if !did {
            self.put(MESSAGE_STANDARD, &[STD_NO_EFFECT]);
        }
        if !caught_one {
            // (a catch ends with the throw: the game's server sent nothing after it but 19)
            self.put(SIMPLE_ANIM, &[ANIM_ITEM_DONE]);
        }
        self.put(SET_CONTINUATION_FLAG, &[user, 0]);
        Ok(())
    }

    /// A wild double's catch with a foe left (docs/BATTLE_ENGINE.md "Plan: balls in wild doubles"):
    /// the battle goes on, so the clients must see the caught one's place as done with, as after a
    /// faint (no replacement comes: a wild party sends none). Its HP goes to 0 on the clients only,
    /// so the game's checks (a move's targets, a ball's foes) skip it; the end's `EndMonHp` gives
    /// it back the engine's HP before the game stores it. The faint's view step shows nothing
    /// more: the Pokémon is already in its ball (its HP box: the app's, IRONDIRC `caughtFoes`).
    /// Nothing that depended on it stays (Leech Seed, a trap).
    fn leave_caught(&mut self, f: Found) {
        let id = self.ident(f);
        let hp = self.mon(f).hp;
        if hp != 0 {
            self.put(SUBTRACT_HP, &[id, hp]);
        }
        self.put(FAINT, &[id]);
        // FAINT clears the game's status for it, and the game stores the caught Pokémon from that
        // at the end: its status set again, quietly (no icon, message or animation: it has left)
        if let Some(s) = status_info(&self.mon(f).status) {
            self.put(SET_MOVE_CONDITION, &[id, s.number, s.cont]);
        }
        for (p, k) in self.on_field() {
            let other = self.players[p].mons[k].ident;
            self.put(CURE_MOVE_CONDITION_DEPEND_POKE, &[other, id]);
        }
        self.put(REMOVE_FIELD_EFFECT_DEPEND, &[id]);
    }

    /// Is this Pokémon out on the field (not in the party)?
    fn on_field_at(&self, f: Found) -> bool {
        self.players[f.0].active.values().any(|&k| k == f.1)
    }

    /// One effect line of a bag item on Pokémon `f` (`all_moves`: one of an Elixir's lines, said
    /// once for all by the caller).
    fn bag_effect(&mut self, l: &Line, f: Found, all_moves: bool) -> Result<()> {
        let id = self.ident(f);
        let out = self.on_field_at(f);
        match l.title.as_str() {
            "heal" | "sethp" => {
                let delta = self.set_hp(f, l.get("health"));
                if delta > 0 {
                    if out {
                        let pos = self.pos_of(f);
                        self.put(ANIM_BY_POS, &[pos, ANIM_HEAL]);
                    }
                    self.put(ADD_HP, &[id, delta as u32]);
                    if out {
                        self.put(SIMPLE_HP, &[id]);
                    }
                    if l.title == "heal" {
                        self.put(SET_MESSAGE, &[SET_HP_RESTORED, id]);
                    }
                }
            }
            "curestatus" => {
                let status = status_info(&key(l.get("status")));
                self.players[f.0].mons[f.1].status.clear();
                self.put(CURE_STATUS_CONDITION, &[id]);
                self.put(STATUS_ICON, &[id, 0]);
                self.put(SET_MESSAGE, &[status.map_or(SET_STATUS_RESTORED, |s| s.cured_msg), id]);
            }
            "boost" | "unboost" => self.stages(l, l.title == "boost")?,
            "restorepp" => {
                let mv = self.lookup.move_id(l.get("move"));
                let by: u32 = l.get("by").parse().unwrap_or(0);
                let slot = self.mon(f).moves.iter().position(|&m| m == mv).unwrap_or(0) as u32;
                if by > 0 {
                    self.put(ADD_PP, &[id, slot, by]);
                }
                if !all_moves {
                    self.put(SET_MESSAGE, &[SET_PP_RESTORED, id, u32::from(mv)]);
                }
            }
            _ => {}
        }
        Ok(())
    }
}

/// `15 MoveConditionTurnCheck`'s third argument: the IDs of the Pokémon on the field, 5 bits each
/// from bit 0 (the client reads as many as the first argument says).
///
/// The game's own server leaves 3 in the fifth slot (bits 20-24, `0x30_0000`) when fewer than
/// five are out (seen in every single, double and 3-Pokémon triple capture), so that stays for
/// byte-identical queues. With five or six out (a triple) the fifth slot is a real ID: OR-ing
/// 0x30_0000 into it turned ID 12 / 14 into 15, an ID nobody has, and the client crashed on it
/// (`BattleMon_IsFainted` on a null Pokémon: Engine 13, the Floccesy Woods boss after our centre
/// fainted). The game's capture with six out: `6 36 0x18E009A1` = IDs 1, 13, 2, 0, 14, 12, nothing more.
pub fn pack_turn_check_ids(ids: &[u32]) -> u32 {
    // Rust note: `fold` walks the list carrying a running value (here the packed word), starting
    // from the first argument; `enumerate` gives each ID's place n for its shift.
    let start = if ids.len() < 5 { 0x30_0000 } else { 0 };
    ids.iter().enumerate().fold(start, |packed, (n, id)| packed | (id << (5 * n)))
}

#[cfg(test)]
mod turn_check_tests {
    use super::pack_turn_check_ids;

    #[test]
    fn the_game_s_own_packing_for_two_three_and_six_on_the_field() {
        // (captured from the game's server: a wild single, the Woods boss's triple)
        assert_eq!(pack_turn_check_ids(&[0, 12]), 3_146_112);
        assert_eq!(pack_turn_check_ids(&[1, 0, 12]), 3_158_017);
        assert_eq!(pack_turn_check_ids(&[1, 13, 2, 0, 14, 12]), 417_335_713);
    }

    #[test]
    fn five_on_the_field_keep_their_fifth_id() {
        let packed = pack_turn_check_ids(&[0, 2, 12, 13, 14]);
        let ids: Vec<u32> = (0..5).map(|n| (packed >> (5 * n)) & 31).collect();
        assert_eq!(ids, vec![0, 2, 12, 13, 14]); // was 15 in the fifth slot: the crash
    }
}
