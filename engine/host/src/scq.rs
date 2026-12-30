//! The battle server's command queue ("SCQUE"): the byte stream the game's server hands every
//! battle client each turn (docs/BATTLE_ENGINE.md "Server commands"). Encode and decode.
//!
//! The port of `tools/engine/scq.py` (which stays for the Python tools). A command is a u16 id
//! (big-endian), then its arguments packed by a *format* the game's table gives for that id
//! (overlay 167 `0x21D6E50`, one byte per command). Multi-byte fields are big-endian, bit
//! fields high bits first.
//!
//! **The format table is a static table here** ([`FORMAT_OF`]): 94 small numbers of ours, the
//! same list docs/BATTLE_ENGINE.md prints (id:format), checked against the running game when it
//! was captured. The Python codec reads it from the game each time; the host can't read RAM, so
//! it carries the table, and the emulator can compare it with the game's own 0x60 bytes once
//! per battle ([`check_table`], by the Battle link at each Ask). A different table (a
//! changed ROM) is a reason not to attach the engine.

use anyhow::{Result, bail};

/// One argument field of a format: its width in bits, then the arguments packed into it as
/// (argument index, bits), high bits first.
///
/// Rust note: `&'static [(usize, u32)]` is a slice (a view of a list) that lives for the
/// whole program: these tables are written into the program itself.
type Field = (u32, &'static [(usize, u32)]);

/// The fields of a format code (the writer's switch, overlay 167 `0x21B0B90`). Message
/// formats (0x00, 0x10) aren't here: they have their own layout (see [`encode`]).
fn fields(format: u8) -> Option<&'static [Field]> {
    // Rust note: `match` on a number with a `Some(&[...])` per arm: each arm is a constant
    // list, so nothing is built while the program runs.
    Some(match format {
        0x01 => &[(8, &[(0, 8)])],
        0x02 => &[(8, &[(0, 8)]), (8, &[(1, 8)])],
        0x03 => &[(8, &[(0, 5), (1, 3)]), (8, &[(2, 8)])],
        0x04 => &[(8, &[(0, 5), (1, 3)]), (8, &[(2, 8)]), (16, &[(3, 16)])],
        0x05 => &[(16, &[(0, 5), (1, 5), (2, 5)]), (16, &[(3, 16)]), (16, &[(4, 16)])],
        0x06 => &[(16, &[(0, 5), (1, 5), (2, 5)]), (16, &[(3, 5), (4, 5), (5, 5)])],
        0x07 => &[
            (8, &[(0, 8)]),
            (8, &[(1, 8)]),
            (8, &[(2, 8)]),
            (8, &[(3, 8)]),
            (8, &[(4, 8)]),
            (8, &[(5, 8)]),
            (8, &[(6, 8)]),
        ],
        0x08 => &[
            (8, &[(0, 8)]),
            (8, &[(1, 8)]),
            (8, &[(2, 8)]),
            (8, &[(3, 8)]),
            (8, &[(4, 8)]),
            (8, &[(5, 8)]),
            (8, &[(6, 8)]),
            (8, &[(7, 8)]),
        ],
        0x11 => &[(16, &[(0, 16)])],
        0x12 => &[(8, &[(0, 8)]), (16, &[(1, 16)])],
        0x13 => &[(8, &[(0, 5), (1, 3)]), (16, &[(2, 16)])],
        0x14 => &[(8, &[(0, 5), (1, 3)]), (8, &[(2, 5), (3, 3)])],
        0x15 => &[(16, &[(0, 5), (1, 3)]), (16, &[(2, 7), (3, 1)]), (16, &[(4, 16)])],
        0x16 => &[(8, &[(0, 3), (1, 2), (2, 1), (3, 1), (4, 1)]), (16, &[(5, 16)])],
        0x22 => &[(8, &[(0, 8)]), (32, &[(1, 32)])],
        0x23 => &[(16, &[(0, 5), (1, 5), (2, 5)])],
        0x24 => &[(24, &[(0, 5), (1, 5), (2, 14)]), (8, &[(3, 8)])],
        0x25 => &[(8, &[(0, 3), (1, 3), (2, 1), (3, 1)]), (16, &[(4, 16)])],
        0x26 => &[(24, &[(0, 5), (1, 5), (2, 5), (3, 5)]), (16, &[(4, 16)]), (16, &[(5, 16)])],
        0x32 => &[(8, &[(0, 4), (1, 4)])],
        0x33 => &[(24, &[(0, 5), (1, 5), (2, 14)])],
        0x34 => &[(24, &[(0, 5), (1, 5), (2, 14)]), (16, &[(3, 16)])],
        0x42 => &[(8, &[(0, 5), (1, 3)])],
        0x43 => &[(8, &[(0, 8)]), (8, &[(1, 8)]), (16, &[(2, 16)])],
        0x44 => &[(16, &[(0, 5), (1, 5), (2, 6)]), (16, &[(3, 16)])],
        0x53 => &[(8, &[(0, 8)]), (8, &[(1, 8)]), (32, &[(2, 32)])],
        0x54 => &[(8, &[(0, 8)]), (8, &[(1, 8)]), (16, &[(2, 16)]), (16, &[(3, 16)])],
        _ => return None,
    })
}

/// The format code of every command id 0x00–0x5F (the game's table at `0x21D6E50`, 0x60 bytes;
/// docs/BATTLE_ENGINE.md "Format per id"). 0 for ids that aren't commands.
pub const FORMAT_OF: [u8; TABLE_LEN] = {
    // Rust note: a `const` block runs when the program is *compiled*: this fills the array from
    // the pairs below once, and the finished array is what the program carries.
    let pairs: [(usize, u8); 93] = [
        (0x01, 0x12),
        (0x02, 0x12),
        (0x03, 0x01),
        (0x04, 0x03),
        (0x05, 0x03),
        (0x06, 0x42),
        (0x07, 0x03),
        (0x08, 0x03),
        (0x09, 0x03),
        (0x0A, 0x03),
        (0x0B, 0x08),
        (0x0C, 0x01),
        (0x0D, 0x01),
        (0x0E, 0x22),
        (0x0F, 0x53),
        (0x10, 0x01),
        (0x11, 0x12),
        (0x12, 0x04),
        (0x13, 0x33),
        (0x14, 0x12),
        (0x15, 0x53),
        (0x16, 0x12),
        (0x17, 0x12),
        (0x18, 0x26),
        (0x19, 0x02),
        (0x1A, 0x02),
        (0x1B, 0x02),
        (0x1C, 0x02),
        (0x1D, 0x12),
        (0x1E, 0x12),
        (0x1F, 0x15),
        (0x20, 0x01),
        (0x21, 0x22),
        (0x22, 0x02),
        (0x23, 0x01),
        (0x24, 0x01),
        (0x25, 0x33),
        (0x26, 0x02),
        (0x27, 0x12),
        (0x28, 0x01),
        (0x29, 0x32),
        (0x2A, 0x01),
        (0x2B, 0x01),
        (0x2C, 0x02),
        (0x2D, 0x26),
        (0x2E, 0x01),
        (0x2F, 0x01),
        (0x30, 0x24),
        (0x31, 0x42),
        (0x32, 0x43),
        (0x33, 0x43),
        (0x34, 0x01),
        (0x35, 0x02),
        (0x36, 0x01),
        (0x37, 0x23),
        (0x38, 0x23),
        (0x39, 0x01),
        (0x3A, 0x01),
        (0x3B, 0x02),
        (0x3C, 0x12),
        (0x3D, 0x14),
        (0x3E, 0x07),
        (0x3F, 0x02),
        (0x40, 0x01),
        (0x41, 0x01),
        (0x42, 0x01),
        (0x43, 0x42),
        (0x44, 0x23),
        (0x45, 0x22),
        (0x46, 0x16),
        (0x47, 0x12),
        (0x48, 0x32),
        (0x49, 0x12),
        (0x4A, 0x54),
        (0x4B, 0x01),
        (0x4C, 0x11),
        (0x4D, 0x12),
        (0x4E, 0x43),
        (0x4F, 0x02),
        (0x50, 0x14),
        (0x51, 0x01),
        (0x52, 0x01),
        (0x53, 0x02),
        (0x54, 0x13),
        (0x55, 0x11),
        (0x56, 0x01),
        (0x57, 0x01),
        (0x58, 0x01),
        (0x59, 0x12),
        (0x5A, 0x00),
        (0x5B, 0x00),
        (0x5C, 0x10),
        (0x5D, 0x10),
    ];
    let mut table = [0u8; TABLE_LEN];
    let mut k = 0;
    // Rust note: only `while` loops are allowed in a `const` block (no `for` yet).
    while k < pairs.len() {
        table[pairs[k].0] = pairs[k].1;
        k += 1;
    }
    table
};

/// Bytes of the game's format table.
pub const TABLE_LEN: usize = 0x60;
/// Where the format table is in the game's RAM (overlay 167 loaded).
pub const TABLE_ADDR: u32 = 0x021D_6E50;
/// Ends a message command's argument list.
pub const MSG_END: u32 = 0xFFFF_0000;
/// `0x5F n`: skip n bytes (a slot the game's server reserved and didn't fill).
pub const SKIP: u16 = 0x5F;

/// The first byte of a **note** of ours in the queue: a [`SKIP`] whose bytes the game passes over, for
/// the Battle link, which reports it when the game's client reads past it (link/notes.rs). In the
/// queue it reaches a Guest's game too, at its place among the commands.
const NOTE_AFFIX_ACTS: u8 = 0xA5;

/// An affix (its id) of a Pokémon acts here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AffixAct {
    /// Its ID in the game's battle.
    pub pokemon: u8,
    pub affix: u8,
    /// The Pokémon it changed, a bit for each ID (Dialga: the foes whose Speed fell); 0 when the log
    /// names none.
    pub changed: u32,
    /// This was its last time in the battle ([`duo_engine::affixes::Def::times`]).
    pub spent: bool,
}

impl AffixAct {
    /// As a command for [`encode`].
    pub fn command(self) -> Command {
        let mut bytes = vec![NOTE_AFFIX_ACTS, self.pokemon, self.affix, u8::from(self.spent)];
        bytes.extend(self.changed.to_be_bytes());
        (SKIP, bytes.into_iter().map(u32::from).collect())
    }

    /// From a [`SKIP`]'s bytes; `None`: a slot the game skips.
    pub fn read(skipped: &[u8]) -> Option<AffixAct> {
        match *skipped {
            [NOTE_AFFIX_ACTS, pokemon, affix, spent, a, b, c, d] => Some(AffixAct {
                pokemon,
                affix,
                changed: u32::from_be_bytes([a, b, c, d]),
                spent: spent != 0,
            }),
            _ => None,
        }
    }
}

/// Message commands: 0x5A standard, 0x5B set, 0x5C / 0x5D the same with a sound effect.
pub fn is_message(cmd: u16) -> bool {
    (0x5A..=0x5D).contains(&cmd)
}

/// Compares the game's own table (0x60 bytes read at [`TABLE_ADDR`]) with ours: the ids whose
/// format differs. Empty = the codec matches this ROM.
pub fn check_table(game: &[u8]) -> Vec<u16> {
    (0..TABLE_LEN)
        .filter(|&id| game.get(id).copied().unwrap_or(0xFF) != FORMAT_OF[id])
        // Rust note: `as` converts between number types; a `usize` below 0x60 always fits in a u16.
        .map(|id| id as u16)
        .collect()
}

/// One server command: its id and arguments (all as plain numbers).
pub type Command = (u16, Vec<u32>);

/// Packs commands into the byte stream the clients read (adapter command 8's data).
///
/// A message (0x5A–0x5D): u16 message number (0x5C / 0x5D: + u16 sound effect), then each
/// argument as a u32, then [`MSG_END`]. 0x33 (damage to several Pokémon): its packed fields,
/// then one byte per Pokémon ID (the last `args[0]` arguments). [`SKIP`]: how many bytes, then those
/// (each argument one).
pub fn encode(commands: &[Command]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    for (cmd, args) in commands {
        let cmd = *cmd;
        // Rust note: `extend_from_slice` appends a whole list of bytes; `to_be_bytes` gives a
        // number's bytes in big-endian order (highest first).
        out.extend_from_slice(&cmd.to_be_bytes());
        if is_message(cmd) {
            let head = if cmd >= 0x5C { 2 } else { 1 };
            for (k, &v) in args.iter().enumerate() {
                if k < head {
                    out.extend_from_slice(&(v as u16).to_be_bytes());
                } else {
                    out.extend_from_slice(&v.to_be_bytes());
                }
            }
            out.extend_from_slice(&MSG_END.to_be_bytes());
            continue;
        }
        if cmd == SKIP {
            out.push(args.len() as u8);
            out.extend(args.iter().map(|&byte| byte as u8));
            continue;
        }
        let format = FORMAT_OF.get(usize::from(cmd)).copied().unwrap_or(0);
        let Some(fields) = fields(format) else {
            bail!("command {cmd:#04x} has no format we know (format {format:#04x})");
        };
        for &(bits, parts) in fields {
            let mut value: u64 = 0;
            for &(index, width) in parts {
                let arg = u64::from(args.get(index).copied().unwrap_or(0));
                value = (value << width) | (arg & ((1 << width) - 1));
            }
            let bytes = value.to_be_bytes();
            // the field's own bytes are the last bits / 8 of the 8-byte big-endian number
            out.extend_from_slice(&bytes[8 - (bits / 8) as usize..]);
        }
        if cmd == 0x33 {
            let count = args.first().copied().unwrap_or(0) as usize;
            let from = args.len().saturating_sub(count);
            out.extend(args[from..].iter().map(|&id| id as u8));
        }
    }
    Ok(out)
}

/// Reads a big-endian number of `bytes` bytes at `pos`.
fn be(data: &[u8], pos: usize, bytes: usize) -> Result<u64> {
    let Some(slice) = data.get(pos..pos + bytes) else {
        bail!("the queue ends in the middle of a command (at byte {pos})");
    };
    Ok(slice.iter().fold(0, |v, &b| (v << 8) | u64::from(b)))
}

/// Reads a byte stream back into commands (skips reserved slots): for tests and logs.
pub fn decode(data: &[u8]) -> Result<Vec<Command>> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 2 <= data.len() {
        let cmd = be(data, pos, 2)? as u16;
        pos += 2;
        if cmd == SKIP {
            pos += 1 + be(data, pos, 1)? as usize;
            continue;
        }
        let mut args = Vec::new();
        if is_message(cmd) {
            args.push(be(data, pos, 2)? as u32);
            pos += 2;
            if cmd >= 0x5C {
                args.push(be(data, pos, 2)? as u32);
                pos += 2;
            }
            loop {
                let v = be(data, pos, 4)? as u32;
                pos += 4;
                if v == MSG_END {
                    break;
                }
                args.push(v);
            }
        } else {
            let format = FORMAT_OF.get(usize::from(cmd)).copied().unwrap_or(0);
            let Some(fields) = fields(format) else {
                bail!("command {cmd:#04x} at byte {} has no format", pos - 2);
            };
            let count = 1 + fields.iter().flat_map(|(_, parts)| parts.iter()).map(|p| p.0).max().unwrap_or(0);
            args = vec![0; count];
            for &(bits, parts) in fields {
                let value = be(data, pos, (bits / 8) as usize)?;
                pos += (bits / 8) as usize;
                let mut shift: u32 = parts.iter().map(|p| p.1).sum();
                for &(index, width) in parts {
                    shift -= width;
                    args[index] = ((value >> shift) & ((1 << width) - 1)) as u32;
                }
            }
            if cmd == 0x33 {
                let n = args[0] as usize;
                for k in 0..n {
                    args.push(be(data, pos + k, 1)? as u32);
                }
                pos += n;
            }
        }
        out.push((cmd, args));
    }
    Ok(out)
}

/// Command names (PW2Code's `enum ServerCommandID`, ours where it has none): for logs.
pub fn name(cmd: u16) -> &'static str {
    const NAMES: [&str; 0x5E] = [
        "?",
        "SubtractHP",
        "AddHP",
        "HPZero",
        "SubtractPP",
        "SubtractPPOrg",
        "MoveUsed",
        "AddPP",
        "AddPPOrg",
        "StatStageUp",
        "StatStageDown",
        "StatStageSetAll",
        "StatStageRecover",
        "StatStageReset",
        "AddCritStage",
        "SetMoveCondition",
        "CureStatusCondition",
        "CureMoveCondition",
        "SwitchIn",
        "SetRealStat",
        "SetWeight",
        "MoveConditionTurnCheck",
        "ChangeType",
        "ConsumeItem",
        "UpdateUsedMove",
        "SetContinuationFlag",
        "ResetContinuationFlag",
        "SetTurnFlag",
        "ResetTurnFlag",
        "ChangeAbility",
        "SetItem",
        "UpdateMoveID",
        "SwitchOutClear",
        "AddFieldEffect",
        "AddFieldEffectDepend",
        "RemoveFieldEffectDepend",
        "RemoveFieldEffect",
        "SetPokeCounter",
        "BatonPass",
        "CreateSubstitute",
        "RemoveSubstitute",
        "Op29",
        "SetIllusion",
        "ClearConsumedItem",
        "CureMoveConditionDependPoke",
        "AddMoveDamage",
        "TurnCheck",
        "TurnCheckField",
        "MoveAnim",
        "Hide",
        "MoveDamage",
        "MoveDamagePlural",
        "OHKOMove",
        "StatusIcon",
        "ConfusionDamage",
        "RaiseStat",
        "LowerStat",
        "Faint",
        "Revive",
        "SwitchOutMessage",
        "SwitchOut",
        "SwitchInAct",
        "Act3E",
        "WeatherStart",
        "WeatherEnd",
        "SimpleHP",
        "UseItem",
        "Act43",
        "Shift",
        "Experience",
        "BallThrow",
        "Act47",
        "Act48",
        "ChangeAbilityAct",
        "SwapAbility",
        "IllusionBreak",
        "SimpleAnim",
        "AnimByPos",
        "AnimByVector",
        "ChangeForm",
        "MoveAct",
        "SubstituteCreate",
        "SubstituteDelete",
        "Transform",
        "SubstituteDamage",
        "PlayWinBGM",
        "HideMessageWindow",
        "AbilityPopupIn",
        "AbilityPopupOut",
        "MoveMessage",
        "MessageStandard",
        "SetMessage",
        "MessageStandardSE",
        "SetMessageSE",
    ];
    NAMES.get(usize::from(cmd)).copied().unwrap_or("?")
}

/// The command ids the translator writes, by name (the same names as [`name`]).
///
/// Rust note: `pub mod` inside a file makes a small module; `use crate::scq::id::*` then
/// brings every constant in it into scope at once.
pub mod id {
    pub const SUBTRACT_HP: u16 = 0x01;
    pub const ADD_HP: u16 = 0x02;
    pub const SUBTRACT_PP: u16 = 0x04;
    /// (ID, move slot, amount): an Ether's PP back.
    pub const ADD_PP: u16 = 0x07;
    /// (format 16) position, shakes 0-3, caught 0/1, critical 0/1, 0, the ball's item number.
    pub const BALL_THROW: u16 = 0x46;
    pub const MOVE_USED: u16 = 0x06;
    pub const STAT_STAGE_UP: u16 = 0x09;
    pub const STAT_STAGE_DOWN: u16 = 0x0A;
    pub const SET_MOVE_CONDITION: u16 = 0x0F;
    pub const CURE_STATUS_CONDITION: u16 = 0x10;
    pub const CURE_MOVE_CONDITION: u16 = 0x11;
    pub const SWITCH_IN: u16 = 0x12;
    pub const SET_REAL_STAT: u16 = 0x13;
    pub const MOVE_CONDITION_TURN_CHECK: u16 = 0x15;
    pub const CHANGE_TYPE: u16 = 0x16;
    pub const CONSUME_ITEM: u16 = 0x17;
    pub const UPDATE_USED_MOVE: u16 = 0x18;
    pub const SET_CONTINUATION_FLAG: u16 = 0x19;
    pub const CHANGE_ABILITY: u16 = 0x1D;
    pub const SET_ITEM: u16 = 0x1E;
    pub const SWITCH_OUT_CLEAR: u16 = 0x20;
    pub const REMOVE_FIELD_EFFECT_DEPEND: u16 = 0x23;
    pub const SET_POKE_COUNTER: u16 = 0x25;
    pub const SET_ILLUSION: u16 = 0x2A;
    pub const CURE_MOVE_CONDITION_DEPEND_POKE: u16 = 0x2C;
    pub const ADD_MOVE_DAMAGE: u16 = 0x2D;
    pub const TURN_CHECK: u16 = 0x2E;
    pub const TURN_CHECK_FIELD: u16 = 0x2F;
    pub const MOVE_ANIM: u16 = 0x30;
    pub const MOVE_DAMAGE_PLURAL: u16 = 0x33;
    pub const OHKO_MOVE: u16 = 0x34;
    pub const STATUS_ICON: u16 = 0x35;
    pub const CONFUSION_DAMAGE: u16 = 0x36;
    pub const RAISE_STAT: u16 = 0x37;
    pub const LOWER_STAT: u16 = 0x38;
    pub const FAINT: u16 = 0x39;
    pub const SWITCH_OUT_MESSAGE: u16 = 0x3B;
    pub const SWITCH_OUT: u16 = 0x3C;
    pub const SWITCH_IN_ACT: u16 = 0x3D;
    pub const ACT_3E: u16 = 0x3E;
    pub const WEATHER_START: u16 = 0x3F;
    pub const WEATHER_END: u16 = 0x40;
    pub const SIMPLE_HP: u16 = 0x41;
    pub const USE_ITEM: u16 = 0x42;
    /// A triple battle's Shift: (client, from position, to position); the client swaps the two
    /// places (captured 2026-11-29: our right Pokémon to the centre = `44 (0, 4, 2)`, then
    /// `5B 231 <ID>` "… moved to the center!").
    pub const SHIFT: u16 = 0x44;
    pub const EXPERIENCE: u16 = 0x45;
    pub const SIMPLE_ANIM: u16 = 0x4C;
    pub const ANIM_BY_POS: u16 = 0x4D;
    pub const ANIM_BY_VECTOR: u16 = 0x4E;
    pub const CHANGE_FORM: u16 = 0x4F;
    pub const PLAY_WIN_BGM: u16 = 0x55;
    pub const HIDE_MESSAGE_WINDOW: u16 = 0x56;
    pub const ABILITY_POPUP_IN: u16 = 0x57;
    pub const ABILITY_POPUP_OUT: u16 = 0x58;
    pub const MOVE_MESSAGE: u16 = 0x59;
    pub const MESSAGE_STANDARD: u16 = 0x5A;
    pub const SET_MESSAGE: u16 = 0x5B;
    pub const MESSAGE_STANDARD_SE: u16 = 0x5C;
}

/// Commands as text, one a line ("01 SubtractHP 12 5"): for logs and test failures.
pub fn show(commands: &[Command]) -> String {
    commands
        .iter()
        .map(|(c, a)| {
            let args: Vec<String> = a.iter().map(u32::to_string).collect();
            format!("{c:02X} {:<24} {}", name(*c), args.join(" "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hit_packs_like_the_game() {
        // 01 SubtractHP 12 5 · 33 MoveDamagePlural 1 1 33 12 (one target, its ID after)
        let cmds = vec![(0x01, vec![12, 5]), (0x33, vec![1, 1, 33, 12]), (0x5A, vec![81])];
        let data = encode(&cmds).unwrap();
        assert_eq!(&data[..5], &[0x00, 0x01, 12, 0x00, 5]);
        // 0x33: format 0x43 = a0:8 a1:8 a2:16, then the ID byte
        assert_eq!(&data[5..12], &[0x00, 0x33, 1, 1, 0x00, 33, 12]);
        // a message: u16 number, then MSG_END
        assert_eq!(&data[12..], &[0x00, 0x5A, 0x00, 81, 0xFF, 0xFF, 0x00, 0x00]);
        assert_eq!(decode(&data).unwrap(), cmds);
    }

    #[test]
    fn bit_fields_and_sounds_round_trip() {
        let cmds = vec![
            (0x04, vec![12, 3, 1]),          // [a0:5 a1:3] a2:8
            (0x15, vec![2, 36, 3_146_112]),  // a0:8 a1:8 a2:32 (the turn checks)
            (0x1F, vec![12, 3, 100, 1, 52]), // 16-bit fields with bit fields in them
            (0x30, vec![0, 1, 621, 0]),      // 24-bit field with 14 bits of move
            (0x5C, vec![72, 1386]),          // message + sound effect
            (0x5B, vec![90, 12, 2, 1]),
            (0x0F, vec![12, 5, 7801]), // a0:8 a1:8 a2:32
        ];
        assert_eq!(decode(&encode(&cmds).unwrap()).unwrap(), cmds);
    }

    #[test]
    fn a_skip_is_skipped() {
        let mut data = vec![0x00, 0x5F, 2, 0xAA, 0xBB];
        data.extend(encode(&[(0x56, vec![0])]).unwrap());
        assert_eq!(decode(&data).unwrap(), vec![(0x56, vec![0])]);
    }

    #[test]
    fn a_note_of_ours_is_a_skip_to_the_game() {
        let act = AffixAct { pokemon: 12, affix: 4, changed: 1 << 13 | 1, spent: true };
        let data = encode(&[act.command(), (0x56, vec![0])]).unwrap();
        assert_eq!(&data[..11], &[0x00, 0x5F, 8, NOTE_AFFIX_ACTS, 12, 4, 1, 0, 0, 0x20, 1]);
        assert_eq!(AffixAct::read(&data[3..11]), Some(act));
        assert_eq!(AffixAct::read(&[0xAA, 0xBB]), None);
        assert_eq!(decode(&data).unwrap(), vec![(0x56, vec![0])]);
    }

    #[test]
    fn the_table_checks_against_the_game() {
        assert!(check_table(&FORMAT_OF).is_empty());
        let mut other = FORMAT_OF;
        other[0x30] = 0x23;
        assert_eq!(check_table(&other), vec![0x30]);
        assert_eq!(name(0x45), "Experience");
    }
}
