//! The relay's mailbox `IRONENGN` as bytes: what the C++ glue copies out of the game's RAM.
//!
//! The layout is `EngineMailbox` in `src/code/engine/relay.cpp` (version 3, 0x284 bytes, kept
//! right there by `static_assert`s); keep the offsets here equal to it. Version 1 (0x1EC bytes,
//! before Engine 3's rewards) is still read: it has no level cap and no rewards. The glue copies the whole
//! mailbox (it's small) and [`Snapshot::from_mailbox`] reads the game-written half; what the host
//! asks for comes back as a [`crate::Request`] the glue writes into the other half, `hostSeq` last.

use anyhow::{Result, bail};

use crate::host::{Answer, Snapshot};

/// The least the glue must copy (version 1's size).
pub const MAILBOX_SIZE: usize = 0x1EC;
/// Version 2's size (Engine 3: the level cap and the rewards at the end).
pub const MAILBOX_SIZE_V2: usize = 0x284;
/// "IRONENGN" as the game stores it (two little-endian u32s).
pub const MAGIC: &[u8; 8] = b"IRONENGN";
/// The layout version the relay writes now (this crate also reads 1 to 3). Versions 3 and 4 have
/// version 2's layout; their relay also carries out `RELAY_ARRANGE` (3: Pick four, Engine 14) and
/// `RELAY_MONS` (4: VS battles at level 50, Engine 5).
pub const VERSION: u32 = 5;

// Offsets (u32 unless said). Game → emulator:
pub const OFF_VERSION: usize = 0x08;
pub const OFF_SELF: usize = 0x0C;
/// Emulator → game: 1 = an engine is attached, 2 = none (later: anything but 1 = gone).
pub const OFF_ATTACH: usize = 0x10;
pub const OFF_STATE: usize = 0x14;
pub const OFF_BATTLE: usize = 0x18;
pub const OFF_WAIT_SEQ: usize = 0x1C;
pub const OFF_SETUP: usize = 0x2C;
pub const OFF_DATA_ADDR: usize = 0x30;
pub const OFF_DATA_MAX: usize = 0x34;
pub const OFF_CLIENT_MASK: usize = 0x38;
pub const OFF_LAST_CMD: usize = 0x3C;
pub const OFF_ERROR: usize = 0x40;
/// Four `EngineAnswer`s of 0x30 bytes: +0 u32 address, +4 u16 size, +6 u8 answered, +8 raw[16].
pub const OFF_ANSWERS: usize = 0x48;
pub const ANSWER_SIZE: usize = 0x30;
pub const ANSWER_RAW: usize = 16;
// Emulator → game (the request; `hostSeq` written last):
pub const OFF_HOST_SEQ: usize = 0x108;
pub const OFF_REQUEST: usize = 0x10C;
pub const OFF_CMD: usize = 0x110;
pub const OFF_SIZE: usize = 0x114;
pub const OFF_SEND_MASK: usize = 0x118;
pub const OFF_RESULT: usize = 0x11C;
pub const OFF_END_FLAGS: usize = 0x120;
pub const OFF_CAUGHT_POS: usize = 0x124;
pub const OFF_MON_COUNT: usize = 0x128;
/// Twelve `EngineEndMon`s of 16 bytes.
pub const OFF_MONS: usize = 0x12C;
pub const MAX_END_MONS: usize = 12;
// Version 2 (Engine 3: rewards). Game → emulator, written with Ask:
/// u32 `levelCap`: bits 0-7 `IronLevelCap()` for this battle (100 = none), bit 8
/// [`LEVEL_CAP_NO_KEY_STONE`].
pub const OFF_LEVEL_CAP: usize = 0x1EC;
/// `levelCap` bit 8 (Engine 13): the player has no Key Stone, so our Pokémon can't Mega Evolve.
/// An older relay leaves it clear (Mega Evolution allowed, as before).
pub const LEVEL_CAP_NO_KEY_STONE: u32 = 0x100;
/// `levelCap` bits 9-12 (2026-12-01, the new-game setup page; docs/BATTLE_ENGINE.md "New-game
/// settings"): what the player turned off when the save was started (story variable 0x4066,
/// `src/code/save/new_game.cpp`). An older relay leaves them clear: everything on, as before.
/// No version change: the bits are only ever "off" switches, so a host that doesn't know them
/// simply plays with the feature on.
///
/// Affixes and rarity off: no wild rolls, trainers' hand-set affixes ignored, nobody's shown.
pub const LEVEL_CAP_NO_AFFIXES: u32 = 0x200;
/// The level cap off (the cap in bits 0-7 is then already 100: for the log only).
pub const LEVEL_CAP_NO_CAP: u32 = 0x400;
/// The battle panel's numbers off (the emulator's business: read for the log only).
pub const LEVEL_CAP_NO_NUMBERS: u32 = 0x800;
/// Pick four off: Leaders battle with their whole team, no team preview.
pub const LEVEL_CAP_NO_PICK_FOUR: u32 = 0x1000;
/// `levelCap` bit 13 (2026-12-02, dungeons: docs/BATTLE_ENGINE.md "Dungeon wild battles"): the
/// relay put the battle's zone in bits 16-27 ([`LEVEL_CAP_ZONE_SHIFT`]) and can add items to the
/// bag ([`TAKE_ITEM_GIVE`]). An older relay leaves it clear: no zone known, no drops given.
pub const LEVEL_CAP_ZONE: u32 = 0x2000;
pub const LEVEL_CAP_ZONE_SHIFT: u32 = 16;
/// `levelCap` bit 14 (2026-12-02, docs/BATTLE_ENGINE.md "Shaking grass in the dungeons"): this
/// wild battle came from shaking grass or a dust cloud in a dungeon (src/code/field/dungeon.cpp
/// sets story variable 0x406F, the relay reads and clears it). An older relay leaves it clear.
pub const LEVEL_CAP_PHENOMENON: u32 = 0x4000;
/// Request 3's `size` bit 31: add the items instead of taking them (relays with [`LEVEL_CAP_ZONE`]).
pub const TAKE_ITEM_GIVE: u32 = 0x8000_0000;
// Emulator → game, with the end request (end flag 4):
/// u32 `rewardCount`, then twelve `EngineEndReward`s of 12 bytes (u8 id, u8 flags (1 EVs,
/// 2 banked EXP), u8 evs[6] (HP, Atk, Def, Spe, SpA, SpD), u32 banked).
pub const OFF_REWARD_COUNT: usize = 0x1F0;
pub const OFF_REWARDS: usize = 0x1F4;
pub const REWARD_SIZE: usize = 12;

/// `state` Ask: a battle is starting, is an engine attached?
pub const STATE_ASK: u32 = 4;

fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

impl Snapshot {
    /// Reads the game-written fields of a mailbox copied from RAM (all [`MAILBOX_SIZE`] bytes).
    /// The clients' Pokémon (`mons`) aren't in the mailbox: the glue adds them when
    /// [`crate::Host::wants_mons`] says so.
    pub fn from_mailbox(bytes: &[u8]) -> Result<Snapshot> {
        if bytes.len() < MAILBOX_SIZE {
            bail!("a mailbox is {MAILBOX_SIZE:#x} bytes, got {:#x}", bytes.len());
        }
        if &bytes[..8] != MAGIC {
            bail!("not the IRONENGN mailbox");
        }
        let version = u32_at(bytes, OFF_VERSION);
        if !(1..=VERSION).contains(&version) {
            bail!("mailbox version {version}, this host reads 1 to {VERSION}");
        }
        // Rust note: `&&` stops at the first `false`, so the length is checked before reading.
        let raw_cap =
            if version >= 2 && bytes.len() >= MAILBOX_SIZE_V2 { u32_at(bytes, OFF_LEVEL_CAP) } else { 0 };
        // Rust note: `&` keeps only the bits of the mask; `!= 0` turns the bit into a `bool`.
        let level_cap = raw_cap & 0xFF;
        let no_key_stone = version >= 5 && raw_cap & LEVEL_CAP_NO_KEY_STONE != 0;
        let affixes_off = version >= 5 && raw_cap & LEVEL_CAP_NO_AFFIXES != 0;
        let pick_four_off = version >= 5 && raw_cap & LEVEL_CAP_NO_PICK_FOUR != 0;
        // Rust note: `bool::then_some` makes `Some(value)` when true, `None` when false.
        let zone = (version >= 5 && raw_cap & LEVEL_CAP_ZONE != 0)
            .then_some(((raw_cap >> LEVEL_CAP_ZONE_SHIFT) & 0xFFF) as u16);
        let phenomenon = version >= 5 && raw_cap & LEVEL_CAP_PHENOMENON != 0;
        let mut snap = Snapshot {
            state: u32_at(bytes, OFF_STATE),
            wait_seq: u32_at(bytes, OFF_WAIT_SEQ),
            last_cmd: u32_at(bytes, OFF_LAST_CMD),
            error: u32_at(bytes, OFF_ERROR),
            client_mask: u32_at(bytes, OFF_CLIENT_MASK),
            data_max: u32_at(bytes, OFF_DATA_MAX),
            level_cap,
            no_key_stone,
            affixes_off,
            pick_four_off,
            zone,
            phenomenon,
            version,
            ..Default::default()
        };
        for (client, answer) in snap.answers.iter_mut().enumerate() {
            let at = OFF_ANSWERS + client * ANSWER_SIZE;
            let size = usize::from(u16::from_le_bytes([bytes[at + 4], bytes[at + 5]]));
            // Rust note: `..` in a slice index is a range; `min` keeps it inside the 16 raw
            // bytes (every answer the host reads is at most 12: three actions of 4 bytes).
            let raw = &bytes[at + 8..at + 8 + ANSWER_RAW];
            *answer = Answer { answered: bytes[at + 6] != 0, data: raw[..size.min(ANSWER_RAW)].to_vec() };
        }
        Ok(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mailbox_reads_as_the_relay_wrote_it() {
        let mut b = vec![0u8; MAILBOX_SIZE];
        b[..8].copy_from_slice(MAGIC);
        b[OFF_VERSION] = 1;
        b[OFF_STATE] = 1;
        b[OFF_WAIT_SEQ] = 4;
        b[OFF_LAST_CMD] = 3;
        b[OFF_CLIENT_MASK] = 3;
        b[OFF_DATA_MAX..OFF_DATA_MAX + 2].copy_from_slice(&3000u16.to_le_bytes());
        // client 0 answered command 3: fight, target 6, move 56 (the relay's own test numbers)
        let a = OFF_ANSWERS;
        b[a + 4] = 4;
        b[a + 6] = 1;
        b[a + 8..a + 12].copy_from_slice(&0x0000_1c61u32.to_le_bytes());
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert_eq!(
            (snap.state, snap.wait_seq, snap.last_cmd, snap.client_mask, snap.data_max),
            (1, 4, 3, 3, 3000)
        );
        assert!(snap.answers[0].answered && !snap.answers[1].answered);
        assert_eq!(snap.answers[0].data, vec![0x61, 0x1c, 0, 0]);
        assert!(snap.answers[1].data.is_empty());

        assert_eq!(snap.level_cap, 0, "version 1: no cap known");

        // version 2 carries the level cap, when the glue copied all of it
        b.resize(MAILBOX_SIZE_V2, 0);
        b[OFF_VERSION] = 2;
        b[OFF_LEVEL_CAP] = 13;
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().level_cap, 13);
        assert_eq!(
            Snapshot::from_mailbox(&b[..MAILBOX_SIZE]).unwrap().level_cap,
            0,
            "a glue that copies 0x1EC"
        );
        assert!(
            !Snapshot::from_mailbox(&b).unwrap().no_key_stone,
            "bit 8 clear: a Key Stone (or an older relay)"
        );
        // version 5, bit 8: no Key Stone; the cap is still the low byte
        b[OFF_VERSION] = 5;
        b[OFF_LEVEL_CAP + 1] = 1;
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert_eq!((snap.level_cap, snap.no_key_stone), (13, true));
        b[OFF_LEVEL_CAP + 1] = 0;
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().zone, None, "an older relay: no zone");
        let cap = 13 | LEVEL_CAP_ZONE | (220 << LEVEL_CAP_ZONE_SHIFT);
        b[OFF_LEVEL_CAP..OFF_LEVEL_CAP + 4].copy_from_slice(&cap.to_le_bytes());
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert_eq!((snap.level_cap, snap.zone), (13, Some(220)), "a dungeon's battle");
        assert!(!snap.phenomenon, "bit 14 clear: an ordinary step's battle");
        let cap = cap | LEVEL_CAP_PHENOMENON;
        b[OFF_LEVEL_CAP..OFF_LEVEL_CAP + 4].copy_from_slice(&cap.to_le_bytes());
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert_eq!((snap.zone, snap.phenomenon), (Some(220), true), "a shaking-grass battle in the woods");
        b[OFF_LEVEL_CAP..OFF_LEVEL_CAP + 4].copy_from_slice(&13u32.to_le_bytes());
        // the new-game settings: bits 9 (affixes off) and 12 (Pick four off)
        assert!(!snap.affixes_off && !snap.pick_four_off, "clear bits: everything on");
        b[OFF_LEVEL_CAP + 1] = ((LEVEL_CAP_NO_AFFIXES | LEVEL_CAP_NO_PICK_FOUR) >> 8) as u8;
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert!(snap.affixes_off && snap.pick_four_off && !snap.no_key_stone);
        assert_eq!(snap.level_cap, 13, "the switches don't touch the cap");
        b[OFF_LEVEL_CAP + 1] = 0;
        b[OFF_VERSION] = 2;

        b[OFF_VERSION] = 3;
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().version, 3, "version 3: the same layout, Pick four");
        b[OFF_VERSION] = 4;
        assert_eq!(
            Snapshot::from_mailbox(&b).unwrap().version,
            4,
            "version 4: the same layout, MonsCmd (VS)"
        );
        b[OFF_VERSION] = 5;
        assert_eq!(
            Snapshot::from_mailbox(&b).unwrap().version,
            5,
            "version 5: levelCap bit 8 = no Key Stone"
        );
        b[OFF_VERSION] = 6;
        assert!(Snapshot::from_mailbox(&b).is_err());
        assert!(Snapshot::from_mailbox(&b[..0x100]).is_err());
    }
}
