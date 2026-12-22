//! The relay's mailbox `IRONENGN` as bytes: what the C++ glue copies out of the game's RAM.
//!
//! Its layout and numbers are the Mailbox description `src/mailboxes/IRONENGN.json`; the constants
//! below (`OFF_*`, `STATE_*`, `LEVEL_CAP_*`, ...) are made from it by codebuild (`make mailboxes`)
//! into `src/mailboxes/IRONENGN.rs` and taken in here with `include!`. Version 1 (`SIZE_V1`
//! bytes, before Engine 3's rewards) is still read: it has no level cap and no rewards; versions
//! 2-5 (`SIZE_V5`) have no party tier (none); 7 has 6's layout (level sync's `MonsCmd`). Each
//! field is read only when the copy reaches it. The glue copies the whole mailbox (it's small)
//! and [`Snapshot::from_mailbox`] reads the game-written half; what the host asks for comes back
//! as a [`crate::Request`] the glue writes into the other half, `hostSeq` last.

use anyhow::{Result, bail};

use duo_engine::party_tier::Tier;

use crate::host::{Answer, Snapshot};

// Rust note: `include!` pastes another file's text here as if it were written in this file, so
// its `pub const`s are this module's (`crate::mailbox::OFF_STATE`). `concat!` and `env!` build
// the path at compile time from this crate's own folder.
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONENGN.rs"));

fn u32_at(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

impl Snapshot {
    /// Reads the game-written fields of a mailbox copied from RAM (at least [`SIZE_V1`] bytes).
    /// The clients' Pokémon (`mons`) aren't in the mailbox: the glue adds them when
    /// [`crate::Host::wants_mons`] says so.
    pub fn from_mailbox(bytes: &[u8]) -> Result<Snapshot> {
        if bytes.len() < SIZE_V1 {
            bail!("a mailbox is {SIZE_V1:#x} bytes, got {:#x}", bytes.len());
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
            if version >= 2 && bytes.len() >= OFF_LEVEL_CAP + 4 { u32_at(bytes, OFF_LEVEL_CAP) } else { 0 };
        // Rust note: `&` keeps only the bits of the mask; `!= 0` turns the bit into a `bool`.
        let level_cap = raw_cap & 0xFF;
        let no_key_stone = version >= 5 && raw_cap & LEVEL_CAP_NO_KEY_STONE != 0;
        let affixes_off = version >= 5 && raw_cap & LEVEL_CAP_NO_AFFIXES != 0;
        let pick_four_off = version >= 5 && raw_cap & LEVEL_CAP_NO_PICK_FOUR != 0;
        // the setting itself, not `level_cap == 100`: the cap is 100 after the Champion too
        let level_cap_off = version >= 5 && raw_cap & LEVEL_CAP_NO_CAP != 0;
        // Rust note: `bool::then_some` makes `Some(value)` when true, `None` when false.
        let zone = (version >= 5 && raw_cap & LEVEL_CAP_ZONE != 0)
            .then_some(((raw_cap >> LEVEL_CAP_ZONE_SHIFT) & 0xFFF) as u16);
        let strong_wild = version >= 5 && raw_cap & LEVEL_CAP_STRONG_WILD != 0;
        // Rust note: `as u8` keeps the low 8 bits; the field is 4 bits (0-8), so nothing is lost.
        let badges = (version >= 5 && raw_cap & LEVEL_CAP_BADGES != 0)
            .then_some((raw_cap >> LEVEL_CAP_BADGES_SHIFT & 0xF) as u8);
        // version 6: the party tier, when the relay wrote it (bit 7); else not known
        let raw_tier =
            if version >= 6 && bytes.len() > OFF_PARTY_TIER { u32::from(bytes[OFF_PARTY_TIER]) } else { 0 };
        let party_tier =
            (raw_tier & PARTY_TIER_KNOWN != 0).then(|| Tier::from_game(raw_tier & PARTY_TIER_MASK));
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
            level_cap_off,
            zone,
            strong_wild,
            badges,
            party_tier,
            version,
            ..Default::default()
        };
        for (client, answer) in snap.answers.iter_mut().enumerate() {
            use engine_answer::{OFF_ANSWERED, OFF_RAW, OFF_SIZE, RAW_COUNT};
            let at = OFF_ANSWERS + client * engine_answer::SIZE;
            let size = usize::from(u16::from_le_bytes([bytes[at + OFF_SIZE], bytes[at + OFF_SIZE + 1]]));
            // Rust note: `..` in a slice index is a range; `min` keeps it inside the 16 raw
            // bytes (every answer the host reads is at most 12: three actions of 4 bytes).
            let raw = &bytes[at + OFF_RAW..at + OFF_RAW + RAW_COUNT];
            *answer =
                Answer { answered: bytes[at + OFF_ANSWERED] != 0, data: raw[..size.min(RAW_COUNT)].to_vec() };
        }
        Ok(snap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mailbox_reads_as_the_relay_wrote_it() {
        let mut b = vec![0u8; SIZE_V1];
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
        b.resize(SIZE, 0);
        b[OFF_VERSION] = 2;
        b[OFF_LEVEL_CAP] = 13;
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().level_cap, 13);
        assert_eq!(Snapshot::from_mailbox(&b[..SIZE_V1]).unwrap().level_cap, 0, "a glue that copies 0x1EC");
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
        assert!(!snap.strong_wild, "bit 14 clear: an ordinary step's battle");
        let with_badges = 13 | LEVEL_CAP_BADGES | (1 << LEVEL_CAP_BADGES_SHIFT);
        b[OFF_LEVEL_CAP..OFF_LEVEL_CAP + 4].copy_from_slice(&with_badges.to_le_bytes());
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert_eq!((snap.level_cap, snap.badges), (13, Some(1)), "the badges for the EV ceiling");
        b[OFF_LEVEL_CAP..OFF_LEVEL_CAP + 4]
            .copy_from_slice(&(13 | LEVEL_CAP_ZONE | (220 << LEVEL_CAP_ZONE_SHIFT)).to_le_bytes());
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().badges, None, "an older relay: not known");
        let cap = cap | LEVEL_CAP_STRONG_WILD;
        b[OFF_LEVEL_CAP..OFF_LEVEL_CAP + 4].copy_from_slice(&cap.to_le_bytes());
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert_eq!((snap.zone, snap.strong_wild), (Some(220), true), "a shaking-grass battle in the woods");
        b[OFF_LEVEL_CAP..OFF_LEVEL_CAP + 4].copy_from_slice(&13u32.to_le_bytes());
        // the new-game settings: bits 9 (affixes off) and 12 (Pick four off)
        assert!(!snap.affixes_off && !snap.pick_four_off, "clear bits: everything on");
        b[OFF_LEVEL_CAP + 1] = ((LEVEL_CAP_NO_AFFIXES | LEVEL_CAP_NO_PICK_FOUR) >> 8) as u8;
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert!(snap.affixes_off && snap.pick_four_off && !snap.no_key_stone && !snap.level_cap_off);
        b[OFF_LEVEL_CAP] = 100;
        b[OFF_LEVEL_CAP + 1] = (LEVEL_CAP_NO_CAP >> 8) as u8;
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert!(snap.level_cap_off && !snap.affixes_off, "bit 10: the level cap (and EV ceiling) off");
        b[OFF_LEVEL_CAP + 1] = 0;
        assert!(
            !Snapshot::from_mailbox(&b).unwrap().level_cap_off,
            "100 alone (after the Champion): still on"
        );
        b[OFF_LEVEL_CAP] = 13;
        b[OFF_LEVEL_CAP + 1] = ((LEVEL_CAP_NO_AFFIXES | LEVEL_CAP_NO_PICK_FOUR) >> 8) as u8;
        let snap = Snapshot::from_mailbox(&b).unwrap();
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
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().party_tier, None, "version 5: no party tier");
        b[OFF_VERSION] = 7;
        assert_eq!(
            Snapshot::from_mailbox(&b).unwrap().version,
            7,
            "version 7: the same layout, level sync's MonsCmd"
        );
        b[OFF_VERSION] = 8;
        assert_eq!(
            Snapshot::from_mailbox(&b).unwrap().version,
            8,
            "version 8: the same layout, more than one catch in the end request"
        );
        b[OFF_VERSION] = 9;
        assert!(Snapshot::from_mailbox(&b).is_err());
        assert!(Snapshot::from_mailbox(&b[..0x100]).is_err());
    }

    #[test]
    fn version_6_carries_the_party_tier() {
        let mut b = vec![0u8; SIZE];
        b[..8].copy_from_slice(MAGIC);
        b[OFF_VERSION] = 6;
        b[OFF_LEVEL_CAP] = 13;
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().party_tier, None, "bit 7 clear: not written");
        b[OFF_PARTY_TIER] = (PARTY_TIER_KNOWN | 2) as u8;
        let snap = Snapshot::from_mailbox(&b).unwrap();
        assert_eq!((snap.party_tier, snap.level_cap), (Some(Tier::Gifted), 13));
        b[OFF_PARTY_TIER] = PARTY_TIER_KNOWN as u8;
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().party_tier, Some(Tier::None), "known: none");
        b[OFF_PARTY_TIER] = (PARTY_TIER_KNOWN | 6) as u8;
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().party_tier, Some(Tier::None), "5-7 mean none");
        // a glue that copies a version 5 mailbox's bytes: the cap still, the tier not known
        b[OFF_PARTY_TIER] = (PARTY_TIER_KNOWN | 4) as u8;
        let short = Snapshot::from_mailbox(&b[..SIZE_V5]).unwrap();
        assert_eq!((short.party_tier, short.level_cap), (None, 13));
        // a version 5 relay's mailbox ends before the field: whatever follows isn't read
        b[OFF_VERSION] = 5;
        assert_eq!(Snapshot::from_mailbox(&b).unwrap().party_tier, None);
    }
}
