//! A Pokémon's record: the game's own Pokémon data, from the bytes read out of its memory.
//!
//! Moved here from engine/host's gamemon.rs in Refactor 3 (docs/GAME_DATA_READER.md), so the
//! engine and every screen of the app read Pokémon with the same code. The battle's own copy of
//! a Pokémon (`BattleMon`) is in [`crate::battle`].
//!
//! - **The party Pokémon** (220 bytes, Gen 5; the save's and the party's form): u32 PID, u16
//!   flags, u16 checksum, four 32-byte blocks A–D in an order chosen by the PID
//!   (((PID & 0x3E000) >> 13) % 24) and XOR-encrypted with a generator (an LCG) seeded by the
//!   checksum, then 84 bytes of battle stats encrypted with the same generator seeded by the
//!   PID. The checksum is the sum of the 64 decrypted u16 of the blocks. (See the stat
//!   training notes and `tools/engine/party_ram.py`.) [`PartyBytes`] decrypts, reads into core's
//!   [`PartyMon`], writes the write-back fields and encrypts again.
//! - **The box Pokémon** (136 bytes: the party form without its battle stats; the PC's boxes):
//!   [`PartyBytes::decode_record`] takes either.
//! - **[`Mon`]**: everything a screen shows about one Pokémon, as plain numbers
//!   ([`PartyBytes::to_mon`]).

use anyhow::{Result, bail};
use duo_engine::affixes::Affixes;
use duo_engine::affixes::bytes::{BYTE_RARITY, BYTES_IDS, SLOTS};
use duo_engine::party::{MoveSlot, PartyMon, Stats, Status, ball_item};
use duo_engine::party_tier::Member;

use crate::bytes::{put16, put32, u16_at, u32_at};
use crate::ev_memory;

/// Bytes of a party Pokémon.
pub const PARTY_SIZE: usize = 220;
/// Bytes of a box Pokémon (the party form's first 136 bytes: no battle stats part).
pub const BOX_SIZE: usize = 136;

/// Banked EXP is stored in units of this many EXP (16 bits: two spare bytes of the record).
/// A write rounds to the nearest unit (card okw5msko), so it is at most 16 EXP off either way.
pub const BANK_UNIT: u32 = 32;
/// The most a Pokémon can bank: 0xFFFF units = 2,097,120 EXP (more than any level-100 curve).
pub const BANK_MAX: u32 = 0xFFFF * BANK_UNIT;

/// What a battle stores for `exp` banked EXP: the nearest whole unit (a half rounds up), at most
/// 0xFFFF (src/code/engine/relay.cpp and tools/data/pokemon.py do the same; the cases in
/// BANK_ROUNDING are tests/test_pokemon_codec.py's too).
pub fn bank_units(exp: u32) -> u16 {
    let units = exp / BANK_UNIT + u32::from(exp % BANK_UNIT >= BANK_UNIT / 2);
    units.min(0xFFFF) as u16
}

/// The whole units in `exp` (rounded down), at most 0xFFFF: for a writer that keeps the rest
/// itself (the Pocket: duo_pocket's `bank_rest`), which rounding up would pay twice.
pub fn whole_bank_units(exp: u32) -> u16 {
    (exp / BANK_UNIT).min(0xFFFF) as u16
}

/// The highest ability a record holds: 8 bits at block A +0xD (record 0x15) and bits 8–9 in bits
/// 2–3 of block B +0x1A (record 0x42, beside the hidden-ability flag; docs/SAVE_BLOCK.md
/// "Abilities 256+", src/code/species/abilities.cpp).
pub const ABILITY_MAX: u16 = 1023;
const ABILITY_HIGH_SHIFT: u8 = 2;
const ABILITY_HIGH_MASK: u8 = 3 << ABILITY_HIGH_SHIFT;

/// The order of blocks A, B, C, D for each of the 24 shuffles.
const ORDERS: [&[u8; 4]; 24] = [
    b"ABCD", b"ABDC", b"ACBD", b"ACDB", b"ADBC", b"ADCB", b"BACD", b"BADC", b"BCAD", b"BCDA", b"BDAC",
    b"BDCA", b"CABD", b"CADB", b"CBAD", b"CBDA", b"CDAB", b"CDBA", b"DABC", b"DACB", b"DBAC", b"DBCA",
    b"DCAB", b"DCBA",
];

/// The game's generator over u16 words: XORs `data` in place (the same call decrypts and
/// encrypts).
fn crypt(data: &mut [u8], mut seed: u32) {
    // Rust note: `as_chunks_mut::<2>()` views the bytes as pairs (`[u8; 2]` arrays, mutable);
    // `.0` is the pairs, `.1` what is left over (nothing here: the data is whole words).
    for pair in data.as_chunks_mut::<2>().0 {
        // Rust note: `wrapping_mul` / `wrapping_add` let the number overflow and wrap round, as
        // the game's 32-bit arithmetic does (plain `*` would stop the program on overflow in a
        // debug build).
        seed = seed.wrapping_mul(0x41C6_4E6D).wrapping_add(0x6073);
        let key = (seed >> 16) as u16;
        let v = u16::from_le_bytes([pair[0], pair[1]]) ^ key;
        pair.copy_from_slice(&v.to_le_bytes());
    }
}

/// One Pokémon's lasting identity ([`PartyBytes::identity`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MonIdentity {
    pub pid: u32,
    /// Trainer ID | secret ID << 16 (block A +4).
    pub trainer: u32,
    /// The six IVs, 5 bits each (block B +0x10 without its Egg and nickname bits).
    pub ivs: u32,
    /// Where and when it came: block D +0 to +0x1C (the OT's name, the egg's and the meeting's
    /// dates and places, the ball, the met level and the OT's sex), its Pokérus byte (+0x1A,
    /// which changes) as 0.
    pub origin: [u8; ORIGIN_BYTES],
}

/// Block D's bytes in [`MonIdentity::origin`].
const ORIGIN_BYTES: usize = 0x1D;
/// Block D's Pokérus byte (in the origin's span, but it changes).
const POKERUS: usize = 0x1A;

/// The IVs' 30 bits in block B +0x10 (bit 30 Egg, bit 31 nicknamed: those can change).
const IV_BITS: u32 = (1 << 30) - 1;
const EGG: u32 = 1 << 30;
const NICKNAMED: u32 = 1 << 31;

/// One party Pokémon, decrypted. `blocks` are A, B, C, D in that order (whatever order the PID
/// keeps them in), `stats` the 84-byte battle part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyBytes {
    pub pid: u32,
    pub flags: u16,
    pub checksum: u16,
    pub blocks: [[u8; 32]; 4],
    pub stats: [u8; 84],
    /// The record was in the game's "fast mode" (kept decrypted in RAM: flags bits 0 / 1) and
    /// is written back the same way.
    pub plain: bool,
}

// Offsets in the blocks (Gen 5).
const A: usize = 0;
const B: usize = 1;
const C: usize = 2;
const D: usize = 3;
/// Block A: the EV memory ([`ev_memory`]).
const EV_MEMORY: usize = 0x16;

impl PartyBytes {
    /// Decrypts 220 bytes. Fails when there aren't 220 or the checksum doesn't match (not a
    /// Pokémon: an empty slot, stale memory).
    pub fn decode(raw: &[u8]) -> Result<Self> {
        if raw.len() < PARTY_SIZE {
            bail!("a party Pokémon is {PARTY_SIZE} bytes, got {}", raw.len());
        }
        let pid = u32_at(raw, 0);
        let flags = u16_at(raw, 4);
        let checksum = u16_at(raw, 6);
        let sum_of = |plain: &[u8; 128]| {
            plain
                .as_chunks::<2>()
                .0
                .iter()
                .fold(0u16, |s, p| s.wrapping_add(u16::from_le_bytes([p[0], p[1]])))
        };
        let mut plain = [0u8; 128];
        plain.copy_from_slice(&raw[8..136]);
        crypt(&mut plain, u32::from(checksum));
        // the game's "fast mode" (flags bit 0 the party part, bit 1 the box part decrypted in
        // place while it works on the Pokémon: a wild one being set up): the bytes are plain
        let box_plain = flags & 3 != 0 && sum_of(&plain) != checksum;
        if box_plain {
            plain.copy_from_slice(&raw[8..136]);
        }
        if sum_of(&plain) != checksum {
            bail!("the checksum doesn't match (not a Pokémon)");
        }
        let order = ORDERS[(((pid & 0x3E000) >> 13) % 24) as usize];
        let mut blocks = [[0u8; 32]; 4];
        for (k, letter) in order.iter().enumerate() {
            blocks[usize::from(letter - b'A')].copy_from_slice(&plain[32 * k..32 * k + 32]);
        }
        let mut stats = [0u8; 84];
        stats.copy_from_slice(&raw[136..220]);
        if !(box_plain && flags & 1 != 0) {
            crypt(&mut stats, pid);
        }
        Ok(PartyBytes { pid, flags, checksum, blocks, stats, plain: box_plain })
    }

    /// Decrypts a record in either form: 220 bytes (the party's) or 136 (a box's: the battle
    /// stats part then reads as zeros). The bool says whether the record had its stats part.
    pub fn decode_record(raw: &[u8]) -> Result<(Self, bool)> {
        if raw.len() >= PARTY_SIZE {
            return Ok((PartyBytes::decode(raw)?, true));
        }
        if raw.len() < BOX_SIZE {
            bail!("a Pokémon record is at least {BOX_SIZE} bytes, got {}", raw.len());
        }
        let mut full = [0u8; PARTY_SIZE];
        full[..BOX_SIZE].copy_from_slice(&raw[..BOX_SIZE]);
        let mut p = PartyBytes::decode(&full)?;
        p.stats = [0; 84];
        Ok((p, false))
    }

    /// The bytes are kept decrypted by the game right now ("fast mode": flags bits 0 / 1).
    fn plain_in_ram(&self) -> bool {
        self.plain
    }

    /// Encrypts again (a new checksum from the blocks).
    pub fn encode(&self) -> [u8; PARTY_SIZE] {
        let order = ORDERS[(((self.pid & 0x3E000) >> 13) % 24) as usize];
        let mut plain = [0u8; 128];
        for (k, letter) in order.iter().enumerate() {
            plain[32 * k..32 * k + 32].copy_from_slice(&self.blocks[usize::from(letter - b'A')]);
        }
        let checksum = plain
            .as_chunks::<2>()
            .0
            .iter()
            .fold(0u16, |s, p| s.wrapping_add(u16::from_le_bytes([p[0], p[1]])));
        let mut out = [0u8; PARTY_SIZE];
        put32(&mut out, 0, self.pid);
        put16(&mut out, 4, self.flags);
        put16(&mut out, 6, checksum);
        let plain_now = self.plain_in_ram();
        if !plain_now {
            crypt(&mut plain, u32::from(checksum));
        }
        out[8..136].copy_from_slice(&plain);
        let mut stats = self.stats;
        if !(plain_now && self.flags & 1 != 0) {
            crypt(&mut stats, self.pid);
        }
        out[136..].copy_from_slice(&stats);
        out
    }

    /// A party Pokémon made from plain numbers (tests, and tools that need one): every field
    /// [`PartyBytes::to_party_mon`] reads is written; the rest is zero. `max_hp` goes into the
    /// stats part (the other battle stats stay 0: the game recalculates them).
    pub fn from_party_mon(pid: u32, mon: &PartyMon, max_hp: u16) -> Self {
        let mut p =
            PartyBytes { pid, flags: 0, checksum: 0, blocks: [[0; 32]; 4], stats: [0; 84], plain: false };
        put16(&mut p.blocks[A], 0, mon.species);
        p.set_ability(mon.ability);
        for (k, m) in mon.moves.iter().take(4).enumerate() {
            put16(&mut p.blocks[B], 2 * k, m.id);
            p.blocks[B][0xC + k] = m.pp_ups;
        }
        let ivs = [mon.ivs.hp, mon.ivs.atk, mon.ivs.def, mon.ivs.spe, mon.ivs.spa, mon.ivs.spd];
        let word = ivs.iter().enumerate().fold(0u32, |w, (n, &iv)| w | (u32::from(iv.min(31)) << (5 * n)));
        let nicknamed = if mon.nickname.is_empty() { 0 } else { NICKNAMED };
        let egg = if mon.egg { EGG } else { 0 };
        put32(&mut p.blocks[B], 0x10, word | nicknamed | egg);
        let gender = match mon.gender {
            1 => 2,
            2 => 4,
            _ => 0,
        };
        p.blocks[B][0x18] = gender | (mon.form << 3);
        p.blocks[B][0x19] = mon.nature;
        let units: Vec<u16> = mon.nickname.encode_utf16().take(10).chain(std::iter::once(0xFFFF)).collect();
        for (k, u) in units.into_iter().enumerate() {
            put16(&mut p.blocks[C], 2 * k, u);
        }
        p.blocks[D][0x1B] = match mon.ball {
            1..=16 => mon.ball as u8,
            492..=499 => (mon.ball - 492 + 17) as u8,
            576 => 25,
            _ => 4,
        };
        p.blocks[D][0x1A] = mon.pokerus;
        p.set_affixes(&mon.affixes);
        put16(&mut p.stats, 8, max_hp);
        p.apply(mon);
        // `apply` wrote PP only where the move already was: the moves are there now
        for (k, m) in mon.moves.iter().take(4).enumerate() {
            p.blocks[B][8 + k] = m.pp;
        }
        p
    }

    /// Its ability: the game's byte + bits 8–9 ([`ABILITY_MAX`]).
    pub fn ability(&self) -> u16 {
        let high = (self.blocks[B][0x1A] & ABILITY_HIGH_MASK) >> ABILITY_HIGH_SHIFT;
        u16::from(self.blocks[A][0xD]) | u16::from(high) << 8
    }

    /// Writes its ability (above [`ABILITY_MAX`]: only the low byte); the hidden-ability and N's
    /// flags beside bits 8–9 stay as they are.
    pub fn set_ability(&mut self, ability: u16) {
        let ability = if ability > ABILITY_MAX { ability & 0xFF } else { ability };
        self.blocks[A][0xD] = (ability & 0xFF) as u8;
        let b = &mut self.blocks[B][0x1A];
        *b = (*b & !ABILITY_HIGH_MASK) | (((ability >> 8) as u8) << ABILITY_HIGH_SHIFT);
    }

    /// Clears what changes as its owner walks: the friendship (an Egg's steps) and the Pokérus
    /// byte (its days).
    pub(crate) fn forget_walking(&mut self) {
        self.blocks[A][0xC] = 0;
        self.blocks[D][POKERUS] = 0;
    }

    pub fn species(&self) -> u16 {
        u16_at(&self.blocks[A], 0)
    }

    /// Its form (block B 0x18's top five bits; the low three are the fateful-encounter flag and
    /// the gender).
    pub fn form(&self) -> u8 {
        self.blocks[B][0x18] >> 3
    }

    pub fn item(&self) -> u16 {
        u16_at(&self.blocks[A], 2)
    }

    /// What tells this Pokémon from every other, whatever happens to it later: its PID, its
    /// trainer and secret ID, its IVs and its origin (block D: the OT's name, egg and meeting
    /// dates and places, ball, met level). None of them changes with a level, EXP, EVs, moves, an
    /// evolution, a nickname, Pokérus or the island's work, so two records with one identity are
    /// copies of one Pokémon (the Pocket link: a box Pokémon the store already holds,
    /// docs/POCKET_DIMENSION.md "Built: the inbox"). The IVs alone tell little in Duotone (every
    /// Pokémon has 31 in each: src/patches/max_ivs.json); two different Pokémon share an identity
    /// only if their PIDs match by chance and they also met on the same day, at the same place and
    /// level, in the same ball.
    pub fn identity(&self) -> MonIdentity {
        let mut origin = [0; ORIGIN_BYTES];
        origin.copy_from_slice(&self.blocks[D][..ORIGIN_BYTES]);
        origin[POKERUS] = 0;
        MonIdentity {
            pid: self.pid,
            trainer: u32_at(&self.blocks[A], 4),
            ivs: u32_at(&self.blocks[B], 0x10) & IV_BITS,
            origin,
        }
    }

    /// IVs in our named order (the game packs HP, Atk, Def, Spe, SpA, SpD, 5 bits each).
    pub fn ivs(&self) -> Stats {
        let w = u32_at(&self.blocks[B], 0x10);
        let iv = |n: u32| ((w >> (5 * n)) & 31) as u16;
        Stats { hp: iv(0), atk: iv(1), def: iv(2), spe: iv(3), spa: iv(4), spd: iv(5) }
    }

    pub fn evs(&self) -> Stats {
        let e = |n: usize| u16::from(self.blocks[A][0x10 + n]);
        Stats { hp: e(0), atk: e(1), def: e(2), spe: e(3), spa: e(4), spd: e(5) }
    }

    /// The nickname (block C +0: up to 10 UTF-16 code units, ended by 0xFFFF).
    pub fn nickname(&self) -> String {
        let units: Vec<u16> =
            (0..11).map(|k| u16_at(&self.blocks[C], 2 * k)).take_while(|&u| u != 0xFFFF && u != 0).collect();
        String::from_utf16_lossy(&units)
    }

    /// Everything into core's plain numbers.
    ///
    /// Block A: species +0, item +2, trainer ID +4, secret ID +6, EXP +8, friendship +0xC,
    /// ability +0xD (bits 8–9: [`PartyBytes::ability`]), EVs +0x10. Block B: moves +0
    /// (4 × u16), PP +8, PP Ups +0xC, IVs +0x10
    /// (bit 31: nicknamed), +0x18 bit 1 female, bit 2 genderless, bits 3–7 form; nature +0x19.
    /// Block D: Pokérus +0x1A, ball +0x1B. Stats part: status +0, level +4, HP +6. Banked EXP:
    /// [`PartyBytes::banked_exp`].
    pub fn to_party_mon(&self) -> PartyMon {
        let (a, b, d) = (&self.blocks[A], &self.blocks[B], &self.blocks[D]);
        let moves = (0..4)
            .map(|k| MoveSlot { id: u16_at(b, 2 * k), pp: b[8 + k], pp_ups: b[0xC + k].min(3) })
            .filter(|m| m.id != 0)
            .collect();
        let gender_bits = b[0x18];
        let gender = if gender_bits & 4 != 0 {
            2
        } else if gender_bits & 2 != 0 {
            1
        } else {
            0
        };
        let (tid, sid) = (u16_at(a, 4), u16_at(a, 6));
        let shiny = (tid ^ sid ^ (self.pid >> 16) as u16 ^ self.pid as u16) < 8;
        let nicknamed = u32_at(b, 0x10) & NICKNAMED != 0;
        PartyMon {
            species: self.species(),
            form: gender_bits >> 3,
            level: self.stats[4],
            nickname: if nicknamed { self.nickname() } else { String::new() },
            gender,
            nature: b[0x19] % 25,
            ability: self.ability(),
            item: self.item(),
            moves,
            ivs: self.ivs(),
            evs: self.evs(),
            hp: u16_at(&self.stats, 6),
            status: Status::from_game(u32_at(&self.stats, 0)),
            friendship: a[0xC],
            experience: u32_at(a, 8),
            ball: ball_item(d[0x1B]),
            shiny,
            traded: false,
            banked_exp: self.banked_exp(),
            pokerus: d[0x1A],
            affixes: self.affixes(),
            pid: self.pid,
            egg: self.is_egg(),
        }
    }

    /// Its rarity and affixes (Engine 9): bytes of blocks B and C Black 2 never uses
    /// ([`duo_engine::affixes::Affixes::from_blocks`]; docs/SAVE_BLOCK.md "Affixes in the
    /// Pokémon's own data").
    pub fn affixes(&self) -> Affixes {
        Affixes::from_blocks(&self.blocks[B], &self.blocks[C], &self.blocks[D])
    }

    /// The HP it has left (the party form's battle stats).
    pub fn hp(&self) -> u16 {
        u16_at(&self.stats, 6)
    }

    /// An Egg: block B +0x10 bit 30 (the IV word; the game's own Egg flag).
    pub fn is_egg(&self) -> bool {
        u32_at(&self.blocks[B], 0x10) & EGG != 0
    }

    /// What the party tier's rule reads of it (docs/PARTY_TIER.md: its rarity, an Egg).
    pub fn tier_member(&self) -> Member {
        Member { rarity: self.affixes().rarity, egg: self.is_egg() }
    }

    /// Writes its rarity and affixes (the rest of the blocks untouched; [`PartyBytes::encode`]
    /// makes the new checksum).
    pub fn set_affixes(&mut self, affixes: &Affixes) {
        // Rust note: this pattern hands out each block on its own, so three can be changed in one
        // call (Rust won't lend the same array mutably twice).
        let [_, b, c, d] = &mut self.blocks;
        affixes.write_blocks(b, c, d);
    }

    /// EXP banked past the level cap (Engine 12, docs/SAVE_BLOCK.md "Banked EXP"): 16 bits in
    /// units of [`BANK_UNIT`] EXP, low byte block C +0x16 (record 0x5E, the game's field 0x76),
    /// high byte block D +0x1E (record 0x86, field 0x9C): the two bytes Black 2 never uses.
    pub fn banked_exp(&self) -> u32 {
        let units = u16::from_le_bytes([self.blocks[C][0x16], self.blocks[D][0x1E]]);
        u32::from(units) * BANK_UNIT
    }

    /// Stores `exp` as the bank as a battle does ([`bank_units`]: to the nearest [`BANK_UNIT`], at
    /// most [`BANK_MAX`]); see [`PartyBytes::set_bank_units`].
    pub fn set_banked_exp(&mut self, exp: u32) {
        self.set_bank_units(bank_units(exp));
    }

    /// Stores `units` × [`BANK_UNIT`] EXP as the bank. The contest stats, where the bank was kept
    /// before Engine 12, are the EV memory's ([`crate::ev_memory`]) and stay as they are.
    pub fn set_bank_units(&mut self, units: u16) {
        let [lo, hi] = units.to_le_bytes();
        self.blocks[C][0x16] = lo;
        self.blocks[D][0x1E] = hi;
    }

    /// The most EVs each stat ever had, the game's order ([`ev_memory`]).
    pub fn evs_reached(&self) -> [u8; 6] {
        let mut bytes = [0; ev_memory::BYTES];
        bytes.copy_from_slice(&self.blocks[A][EV_MEMORY..EV_MEMORY + ev_memory::BYTES]);
        let mut now = [0; 6];
        now.copy_from_slice(&self.blocks[A][0x10..0x16]);
        ev_memory::reached(ev_memory::unpack(bytes), now)
    }

    /// Writes the fields a battle changes back (HP, status, PP, EXP, banked EXP, level,
    /// friendship, EVs, the held item) from `mon`; everything else stays as it was. Call [`PartyBytes::encode`]
    /// for the bytes.
    pub fn apply(&mut self, mon: &PartyMon) {
        put16(&mut self.blocks[A], 2, mon.item);
        put32(&mut self.blocks[A], 8, mon.experience);
        self.set_banked_exp(mon.banked_exp);
        self.blocks[A][0xC] = mon.friendship;
        let evs = [mon.evs.hp, mon.evs.atk, mon.evs.def, mon.evs.spe, mon.evs.spa, mon.evs.spd];
        for (n, ev) in evs.into_iter().enumerate() {
            self.blocks[A][0x10 + n] = ev.min(255) as u8;
        }
        // PP by move: the slots keep their moves; a move's PP goes where that move is
        for k in 0..4 {
            let id = u16_at(&self.blocks[B], 2 * k);
            if let Some(slot) = mon.moves.iter().find(|m| m.id == id && id != 0) {
                self.blocks[B][8 + k] = slot.pp;
            }
        }
        put32(&mut self.stats, 0, mon.status.to_game());
        self.stats[4] = mon.level;
        put16(&mut self.stats, 6, mon.hp);
    }
}

/// Everything a screen shows about one Pokémon, as plain numbers ([`PartyBytes::to_mon`]). Stats,
/// IVs and EVs are in the game's order: HP, Attack, Defense, Speed, Sp. Atk, Sp. Def. Names are the
/// game's text units (mostly Unicode; 0x246D / 0x246E are its own ♂ / ♀), without the 0xFFFF end.
///
/// Record offsets (blocks A–D after decrypting, 32 bytes each; docs/SAVE_BLOCK.md):
/// A +0 species, +2 item, +4 trainer ID, +6 secret ID, +8 EXP, +0xC friendship, +0xD ability,
/// +0xE markings (bits 0–5), +0x10 EVs, +0x1C ribbons; B +0 moves, +8 PP, +0xC PP Ups, +0x10 IVs
/// (bit 30 Egg, bit 31 nicknamed), +0x14 ribbons, +0x18 bit 0 fateful, bit 1 female, bit 2
/// genderless, bits 3–7 form, +0x19 nature, +0x1A bit 0 hidden ability (bits 2–3: ability bits
/// 8–9), +0x1B rarity / Veteran, +0x1C prefixes; C +0 nickname, +0x16 banked EXP (low), +0x18
/// ribbons, +0x1C suffixes; D +0 OT name, +0x10 egg date, +0x13 met date, +0x16 egg place, +0x18
/// met place, +0x1A Pokérus, +0x1B ball, +0x1C met level (bit 7: the OT is female), +0x1E banked
/// EXP (high). Stats part: +0 status, +4 level, +6 HP, +8 max HP, +0xA Atk, Def, Spe, SpA, SpD.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Mon {
    pub pid: u32,
    pub species: u16,
    pub form: u8,
    pub item: u16,
    pub ability: u16,
    pub hidden_ability: bool,
    /// 0–24 (Hardy … Quirky).
    pub nature: u8,
    /// 0 male, 1 female, 2 genderless.
    pub gender: u8,
    pub egg: bool,
    pub nicknamed: bool,
    pub shiny: bool,
    pub fateful: bool,
    /// The nickname (the species' name when not nicknamed: the game writes it there too).
    pub nickname: Vec<u16>,
    pub ot_name: Vec<u16>,
    pub ot_female: bool,
    pub tid: u16,
    pub sid: u16,
    pub experience: u32,
    pub banked_exp: u32,
    pub friendship: u8,
    pub markings: u8,
    pub pokerus: u8,
    /// The ball as an item number (Poké Ball 4, Dream Ball 576 …).
    pub ball: u16,
    pub moves: [u16; 4],
    pub pp: [u8; 4],
    pub pp_ups: [u8; 4],
    pub ivs: [u8; 6],
    pub evs: [u8; 6],
    /// 0 plain … 4 Legendary (a number past 4 reads as 0).
    pub rarity: u8,
    pub veteran_type: Option<u8>,
    /// The move Mew taught it, as its record says (`duo_engine::affixes::Affixes::taught_move`).
    pub taught: Option<u16>,
    /// Affix ids this build knows (src/affixes.json), each kind in its slots' order.
    pub prefixes: Vec<u8>,
    pub suffixes: Vec<u8>,
    /// The grade each of them has, beside them: 1–3 (a record without one: the affix's `was`
    /// grade, `duo_engine::affixes::Def::grade_read`).
    pub prefix_grades: Vec<u8>,
    pub suffix_grades: Vec<u8>,
    pub met_place: u16,
    pub met_level: u8,
    /// Year (from 2000), month, day.
    pub met_date: [u8; 3],
    pub egg_place: u16,
    pub egg_date: [u8; 3],
    /// How many ribbons (the bits set in its three ribbon words).
    pub ribbons: u8,
    /// The record had its battle stats part (a party Pokémon). Without it (a box Pokémon) `level`,
    /// `hp`, `status` and `stats` are 0 until [`crate::growth`] fills them from the species' data.
    pub party: bool,
    pub level: u8,
    /// The game's status word (party.rs `Status::from_game`).
    pub status: u32,
    pub hp: u16,
    /// Max HP, Attack, Defense, Speed, Sp. Atk, Sp. Def.
    pub stats: [u16; 6],
}

impl Mon {
    /// A real Pokémon (not an empty slot: species 0).
    pub fn is_some(&self) -> bool {
        self.species != 0
    }
}

/// A record (220 or 136 bytes) as a [`Mon`]: an empty slot (all zeros: the game clears a slot
/// that way) is an empty `Mon` (species 0); None when it isn't a record (too short, or it doesn't
/// decrypt: stale memory).
pub fn read_mon(raw: &[u8]) -> Option<Mon> {
    if raw.len() >= BOX_SIZE && raw[..BOX_SIZE].iter().all(|&b| b == 0) {
        return Some(Mon::default());
    }
    let (bytes, had_stats) = PartyBytes::decode_record(raw).ok()?;
    Some(bytes.to_mon(had_stats))
}

/// The text units of a name field: up to `max` u16, ended by 0xFFFF (or 0).
fn name_units(block: &[u8], max: usize) -> Vec<u16> {
    (0..max).map(|k| u16_at(block, 2 * k)).take_while(|&u| u != 0xFFFF && u != 0).collect()
}

impl PartyBytes {
    /// Everything a screen shows ([`Mon`]). `party` = the record had its stats part
    /// ([`PartyBytes::decode_record`]).
    pub fn to_mon(&self, party: bool) -> Mon {
        let (a, b, c, d) = (&self.blocks[A], &self.blocks[B], &self.blocks[C], &self.blocks[D]);
        let (tid, sid) = (u16_at(a, 4), u16_at(a, 6));
        let iv_word = u32_at(b, 0x10);
        let mut ivs = [0u8; 6];
        for (n, iv) in ivs.iter_mut().enumerate() {
            *iv = ((iv_word >> (5 * n)) & 31) as u8;
        }
        let mut evs = [0u8; 6];
        evs.copy_from_slice(&a[0x10..0x16]);
        // (the affix bytes are read in one place: duo_engine::affixes::bytes)
        let graded = |side: &[u8]| -> (Vec<u8>, Vec<u8>) {
            let table = duo_engine::affixes::table();
            duo_engine::affixes::bytes::slots(side)
                .map(|(id, written)| (id, table.get(id).map_or(written, |def| def.grade_read(written))))
                .unzip()
        };
        let (prefixes, prefix_grades) = graded(&b[BYTES_IDS..BYTES_IDS + SLOTS]);
        let (suffixes, suffix_grades) = graded(&c[BYTES_IDS..BYTES_IDS + SLOTS]);
        let (rarity, veteran_type) = duo_engine::affixes::bytes::rarity_and_type(b[BYTE_RARITY]);
        let ribbons =
            [u32_at(a, 0x1C), u32_at(b, 0x14), u32_at(c, 0x18)].iter().map(|w| w.count_ones()).sum::<u32>();
        let mut stats = [0u16; 6];
        for (k, s) in stats.iter_mut().enumerate() {
            *s = u16_at(&self.stats, 8 + 2 * k);
        }
        Mon {
            pid: self.pid,
            species: self.species(),
            form: self.form(),
            item: self.item(),
            ability: self.ability(),
            hidden_ability: b[0x1A] & 1 != 0,
            nature: b[0x19] % 25,
            gender: if b[0x18] & 4 != 0 {
                2
            } else if b[0x18] & 2 != 0 {
                1
            } else {
                0
            },
            egg: self.is_egg(),
            nicknamed: iv_word & 0x8000_0000 != 0,
            shiny: (tid ^ sid ^ (self.pid >> 16) as u16 ^ self.pid as u16) < 8,
            fateful: b[0x18] & 1 != 0,
            nickname: name_units(c, 11),
            ot_name: name_units(d, 8),
            ot_female: d[0x1C] & 0x80 != 0,
            tid,
            sid,
            experience: u32_at(a, 8),
            banked_exp: self.banked_exp(),
            friendship: a[0xC],
            markings: a[0xE] & 0x3F,
            pokerus: d[0x1A],
            ball: ball_item(d[0x1B]),
            moves: [u16_at(b, 0), u16_at(b, 2), u16_at(b, 4), u16_at(b, 6)],
            pp: [b[8], b[9], b[10], b[11]],
            pp_ups: [b[0xC], b[0xD], b[0xE], b[0xF]],
            ivs,
            evs,
            rarity: if rarity > 4 { 0 } else { rarity },
            veteran_type,
            taught: self.affixes().taught_move(),
            prefixes,
            suffixes,
            prefix_grades,
            suffix_grades,
            met_place: u16_at(d, 0x18),
            met_level: d[0x1C] & 0x7F,
            met_date: [d[0x13], d[0x14], d[0x15]],
            egg_place: u16_at(d, 0x16),
            egg_date: [d[0x10], d[0x11], d[0x12]],
            ribbons: ribbons.min(255) as u8,
            party,
            level: if party { self.stats[4] } else { 0 },
            status: if party { u32_at(&self.stats, 0) } else { 0 },
            hp: if party { u16_at(&self.stats, 6) } else { 0 },
            stats: if party { stats } else { [0; 6] },
        }
    }
}

/// Writes `affixes` into a Pokémon's record in place: the 220-byte party form or the 136-byte
/// box form (the first 136 bytes are the same in both; the battle stats after them don't
/// change). Fails (and changes nothing) when the bytes aren't a Pokémon or have another PID: the
/// emulator uses this on every copy of a wild Pokémon it finds in RAM (Engine 9).
pub fn set_affixes_in_record(raw: &mut [u8], pid: u32, affixes: &Affixes) -> Result<()> {
    const BOX: usize = 136;
    if raw.len() < BOX {
        bail!("a Pokémon record is at least {BOX} bytes, got {}", raw.len());
    }
    if u32_at(raw, 0) != pid {
        bail!("another Pokémon (PID {:#x})", u32_at(raw, 0));
    }
    let mut full = [0u8; PARTY_SIZE];
    full[..BOX].copy_from_slice(&raw[..BOX]);
    // the stats part is decrypted and encrypted again unchanged: any bytes do
    let mut p = PartyBytes::decode(&full)?;
    p.set_affixes(affixes);
    raw[..BOX].copy_from_slice(&p.encode()[..BOX]);
    Ok(())
}

/// A wild Pokémon's hand set as the game's numbers (a dungeon's shaking grass / dust cloud
/// Pokémon: `wild.rustling_sets`, docs/BATTLE_ENGINE.md "Patch Pokémon with hand sets"), written
/// into the game's copies of it ([`set_wild_set_in_record`]) so a caught one keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RecordSet {
    /// (move, its full PP with no PP Ups), up to four, in order; empty = keep the game's moves.
    #[serde(default)]
    pub moves: Vec<(u16, u8)>,
    #[serde(default)]
    pub item: Option<u16>,
    #[serde(default)]
    pub ability: Option<u16>,
    /// The ability is the species' hidden one (block B +0x1A bit 0, the game's flag).
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub nature: Option<u8>,
    /// IVs in the game's order (HP, Atk, Def, Spe, SpA, SpD), 0–31.
    #[serde(default)]
    pub ivs: Option<[u8; 6]>,
    /// EVs in the game's order. HP stays as it is (the battle's own copy keeps its maximum HP).
    #[serde(default)]
    pub evs: Option<[u8; 6]>,
}

impl PartyBytes {
    /// Writes a hand set (moves with full PP and no PP Ups, held item, ability with the hidden
    /// flag, nature, IVs, EVs); the rest of the blocks stays. [`PartyBytes::encode`] makes the
    /// new checksum. The battle stats part isn't recalculated: the game does that when the
    /// battle's end writes the Pokémon back (BattleMon_UpdateData).
    pub fn set_wild_set(&mut self, set: &RecordSet) {
        if !set.moves.is_empty() {
            for k in 0..4 {
                let (id, pp) = set.moves.get(k).copied().unwrap_or((0, 0));
                put16(&mut self.blocks[B], 2 * k, id);
                self.blocks[B][8 + k] = pp;
                self.blocks[B][0xC + k] = 0;
            }
        }
        if let Some(item) = set.item {
            put16(&mut self.blocks[A], 2, item);
        }
        if let Some(ability) = set.ability {
            self.set_ability(ability);
            let flags = &mut self.blocks[B][0x1A];
            *flags = (*flags & !1) | u8::from(set.hidden);
        }
        if let Some(nature) = set.nature {
            self.blocks[B][0x19] = nature % 25;
        }
        if let Some(ivs) = set.ivs {
            // bits 30 / 31 (Egg, nicknamed) stay
            let old = u32_at(&self.blocks[B], 0x10);
            let word = ivs
                .iter()
                .enumerate()
                .fold(old & 0xC000_0000, |w, (n, &iv)| w | (u32::from(iv.min(31)) << (5 * n)));
            put32(&mut self.blocks[B], 0x10, word);
        }
        if let Some(evs) = set.evs {
            for (n, ev) in evs.into_iter().enumerate().skip(1) {
                self.blocks[A][0x10 + n] = ev;
            }
        }
    }
}

/// Writes a hand set ([`RecordSet`]) into a Pokémon's record in place, as
/// [`set_affixes_in_record`] does the affixes (the first 136 bytes; fails and changes nothing on
/// another PID or bytes that aren't a Pokémon).
pub fn set_wild_set_in_record(raw: &mut [u8], pid: u32, set: &RecordSet) -> Result<()> {
    const BOX: usize = 136;
    if raw.len() < BOX {
        bail!("a Pokémon record is at least {BOX} bytes, got {}", raw.len());
    }
    if u32_at(raw, 0) != pid {
        bail!("another Pokémon (PID {:#x})", u32_at(raw, 0));
    }
    let mut full = [0u8; PARTY_SIZE];
    full[..BOX].copy_from_slice(&raw[..BOX]);
    let mut p = PartyBytes::decode(&full)?;
    p.set_wild_set(set);
    raw[..BOX].copy_from_slice(&p.encode()[..BOX]);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A made-up Pokémon, encrypted the game's way (for tests here and in host.rs).
    pub fn sample(pid: u32) -> PartyBytes {
        let mut p =
            PartyBytes { pid, flags: 0, checksum: 0, blocks: [[0; 32]; 4], stats: [0; 84], plain: false };
        put16(&mut p.blocks[A], 0, 498); // Tepig
        put16(&mut p.blocks[A], 2, 155); // Oran Berry
        put16(&mut p.blocks[A], 4, 12345);
        put16(&mut p.blocks[A], 6, 54321);
        put32(&mut p.blocks[A], 8, 135);
        p.blocks[A][0xC] = 70;
        p.blocks[A][0xD] = 66; // Blaze
        p.blocks[A][0x10..0x16].copy_from_slice(&[4, 8, 0, 252, 0, 0]);
        for (k, m) in [33u16, 52, 0, 0].into_iter().enumerate() {
            put16(&mut p.blocks[B], 2 * k, m);
        }
        p.blocks[B][8..12].copy_from_slice(&[35, 25, 0, 0]);
        p.blocks[B][0xC] = 1;
        put32(&mut p.blocks[B], 0x10, 31 | 30 << 5 | 29 << 10 | 28 << 15 | 27 << 20 | 26 << 25);
        p.blocks[B][0x18] = 2; // female, form 0
        p.blocks[B][0x19] = 3; // Adamant
        p.blocks[D][0x1B] = 4; // Poké Ball
        put32(&mut p.stats, 0, 4); // burned (the game's number: party.rs Status::from_game)
        p.stats[4] = 5;
        put16(&mut p.stats, 6, 18);
        put16(&mut p.stats, 8, 20);
        p
    }

    #[test]
    fn a_hand_set_goes_into_the_record_and_the_rest_stays() {
        let mon = sample(0x1234_5678);
        let mut raw = mon.encode();
        let set = RecordSet {
            moves: vec![(396, 20), (182, 10)],
            item: Some(158),
            ability: Some(154),
            hidden: true,
            nature: Some(15),
            ivs: Some([31; 6]),
            evs: Some([0, 0, 0, 252, 252, 4]),
        };
        set_wild_set_in_record(&mut raw[..136], 0x1234_5678, &set).unwrap();
        let back = PartyBytes::decode(&raw).unwrap();
        let pm = back.to_party_mon();
        assert_eq!(
            pm.moves.iter().map(|m| (m.id, m.pp, m.pp_ups)).collect::<Vec<_>>(),
            vec![(396, 20, 0), (182, 10, 0)]
        );
        assert_eq!((pm.item, pm.ability, pm.nature), (158, 154, 15));
        assert_eq!(back.blocks[B][0x1A] & 1, 1, "the hidden-ability flag");
        assert_eq!(pm.ivs, Stats::all(31));
        assert_eq!(
            (pm.evs.hp, pm.evs.spe, pm.evs.spa, pm.evs.spd),
            (4, 252, 252, 4),
            "HP EVs stay the game's"
        );
        assert_eq!((pm.species, pm.level, pm.experience), (498, 5, 135), "the rest stays");
        assert_eq!(back.stats, mon.stats, "the battle stats part is left alone");
        assert!(set_wild_set_in_record(&mut raw[..136], 1, &set).is_err(), "another PID: nothing written");
    }

    /// The identity stays through what happens to a Pokémon later and tells apart two with one
    /// PID, trainer and IVs that met elsewhere or another day (review L1: every Duotone Pokémon
    /// has the same IVs).
    #[test]
    fn the_identity_keeps_through_changes_and_tells_origins_apart() {
        let pid = 0x0001_2000;
        let mut a = sample(pid);
        a.blocks[D][0x13..0x16].copy_from_slice(&[26, 12, 12]); // met 2026-12-12
        put16(&mut a.blocks[D], 0x18, 6); // met place
        let id = a.identity();

        let mut later = a.clone();
        put16(&mut later.blocks[A], 0, 499); // evolved
        put32(&mut later.blocks[A], 8, 9000); // EXP
        later.blocks[A][0x10] = 252; // EVs
        put16(&mut later.blocks[B], 0, 53); // a move
        later.blocks[B][0x13] |= 0x80; // nicknamed
        later.blocks[D][POKERUS] = 0x21; // caught Pokérus
        assert_eq!(later.identity(), id, "the same Pokémon");

        let mut met_elsewhere = a.clone();
        put16(&mut met_elsewhere.blocks[D], 0x18, 7);
        let mut met_another_day = a.clone();
        met_another_day.blocks[D][0x15] = 13;
        let mut other_ball = a.clone();
        other_ball.blocks[D][0x1B] = 3;
        for (what, other) in [("place", met_elsewhere), ("day", met_another_day), ("ball", other_ball)] {
            assert_ne!(other.identity(), id, "one PID, trainer and IVs, another {what}");
        }
        assert_ne!(sample(pid + 1).identity(), sample(pid).identity(), "another PID");
    }

    #[test]
    fn a_pokemon_round_trips_through_the_games_encryption() {
        // every shuffle: PIDs whose ((PID & 0x3E000) >> 13) % 24 is 0..23
        for shuffle in 0..24u32 {
            let pid = 0xA5A5_0000 & !0x3E000 | (shuffle << 13) | 0x1234;
            let mon = sample(pid);
            let raw = mon.encode();
            assert_ne!(&raw[8..40], &mon.blocks[0][..], "the blocks are encrypted");
            let back = PartyBytes::decode(&raw).unwrap();
            assert_eq!(back.blocks, mon.blocks, "shuffle {shuffle}");
            assert_eq!(back.stats, mon.stats);
            assert_eq!(back.encode(), raw, "encode(decode(x)) == x");
        }
    }

    #[test]
    fn the_fields_read_as_the_game_means_them() {
        let m = PartyBytes::decode(&sample(0x0001_2000).encode()).unwrap().to_party_mon();
        assert_eq!((m.species, m.form, m.level, m.hp), (498, 0, 5, 18));
        assert_eq!((m.item, m.ability, m.nature, m.gender), (155, 66, 3, 1));
        assert_eq!(
            m.moves,
            vec![MoveSlot { id: 33, pp: 35, pp_ups: 1 }, MoveSlot { id: 52, pp: 25, pp_ups: 0 }]
        );
        assert_eq!(m.ivs, Stats { hp: 31, atk: 30, def: 29, spe: 28, spa: 27, spd: 26 });
        assert_eq!(m.evs, Stats { hp: 4, atk: 8, def: 0, spe: 252, spa: 0, spd: 0 });
        assert_eq!((m.status, m.friendship, m.experience, m.ball), (Status::Burn, 70, 135, 4));
    }

    #[test]
    fn the_write_back_fields_change_and_nothing_else() {
        let before = sample(0x0003_6000);
        let mut bytes = PartyBytes::decode(&before.encode()).unwrap();
        let mut mon = bytes.to_party_mon();
        mon.hp = 7;
        mon.experience = 300;
        mon.level = 6;
        mon.status = Status::None;
        mon.item = 0;
        mon.moves[1].pp = 20;
        bytes.apply(&mon);
        let after = PartyBytes::decode(&bytes.encode()).unwrap();
        let again = after.to_party_mon();
        assert_eq!(
            (again.hp, again.experience, again.level, again.status, again.item),
            (7, 300, 6, Status::None, 0)
        );
        assert_eq!(again.moves[1].pp, 20);
        assert_eq!(after.blocks[C], before.blocks[C], "block C untouched");
        assert_eq!(after.blocks[D], before.blocks[D], "block D untouched");
        assert_eq!(again.ivs, mon.ivs);
    }

    #[test]
    fn a_pokemon_made_from_numbers_reads_back_the_same() {
        let mon = PartyMon {
            species: 6,
            form: 1,
            level: 36,
            nickname: "Zard".to_owned(),
            gender: 0,
            nature: 3,
            ability: 66,
            item: 641,
            moves: vec![MoveSlot { id: 52, pp: 20, pp_ups: 2 }, MoveSlot { id: 337, pp: 15, pp_ups: 0 }],
            ivs: Stats::all(31),
            evs: Stats { hp: 0, atk: 252, def: 0, spe: 252, spa: 0, spd: 4 },
            hp: 99,
            status: Status::Paralysis,
            friendship: 255,
            experience: 40_007,
            ball: 492,
            shiny: false,
            traded: false,
            banked_exp: 70_016, // a whole number of units (2,188 × 32)
            pokerus: 0x21,
            affixes: Affixes {
                rarity: 3,
                ids: vec![1, 17, 19, 27],
                grades: vec![],
                veteran_type: Some(9),
                ..Default::default()
            },
            pid: 0x1234_5678,
            egg: false,
        };
        let raw = PartyBytes::from_party_mon(0x1234_5678, &mon, 120).encode();
        assert_eq!(PartyBytes::decode(&raw).unwrap().to_party_mon(), mon);
        let egg = PartyMon { egg: true, ..mon };
        let raw = PartyBytes::from_party_mon(0x1234_5678, &egg, 120).encode();
        assert_eq!(PartyBytes::decode(&raw).unwrap().to_party_mon(), egg);
    }

    #[test]
    fn affixes_go_into_a_record_in_place() {
        let mut raw = sample(7).encode();
        let pid = u32_at(&raw, 0);
        let a = Affixes {
            rarity: 2,
            ids: vec![4, 24],
            grades: vec![3, 1],
            veteran_type: None,
            ..Default::default()
        };
        let stats_before = raw[136..].to_vec();
        set_affixes_in_record(&mut raw[..136], pid, &a).unwrap();
        assert_eq!(&raw[136..], &stats_before[..], "the stats part isn't touched");
        let back = PartyBytes::decode(&raw).unwrap();
        assert_eq!(back.affixes(), a);
        assert!(set_affixes_in_record(&mut raw, pid ^ 1, &a).is_err(), "another PID");
    }

    #[test]
    fn the_bank_round_trips_in_units_of_32() {
        for exp in [0, 32, 992, 70_016, BANK_MAX] {
            let mut p = sample(0x0004_2000);
            p.set_banked_exp(exp);
            let back = PartyBytes::decode(&p.encode()).unwrap();
            assert_eq!(back.banked_exp(), exp, "{exp}");
        }
    }

    /// (EXP banked, EXP stored): the battle writers' rounding; tests/test_pokemon_codec.py has
    /// the same table for tools/data/pokemon.py (src/code/engine/relay.cpp: the same sum).
    const BANK_ROUNDING: [(u32, u32); 12] = [
        (0, 0),
        (15, 0),
        (16, 32),
        (31, 32),
        (48, 64),
        (1000, 992),
        (1008, 1024),
        (BANK_MAX - 1, BANK_MAX),
        (BANK_MAX + 15, BANK_MAX),
        (BANK_MAX + 16, BANK_MAX),
        (3_000_000, BANK_MAX),
        (u32::MAX, BANK_MAX),
    ];

    #[test]
    fn the_bank_rounds_to_the_nearest_unit_and_stops_at_its_most() {
        assert_eq!(BANK_MAX, 2_097_120);
        let mut p = sample(0x0004_2000);
        for (exp, stored) in BANK_ROUNDING {
            p.set_banked_exp(exp);
            assert_eq!(p.banked_exp(), stored, "{exp}");
        }
    }

    #[test]
    fn whole_units_round_down() {
        assert_eq!(
            [15, 31, 32, 1008, BANK_MAX + 31, u32::MAX].map(whole_bank_units),
            [0, 0, 1, 31, 0xFFFF, 0xFFFF]
        );
    }

    #[test]
    fn the_bank_uses_only_its_two_bytes() {
        let mut p = sample(0x0005_6000);
        let remembered = [252, 0, 40, 0, 0, 8];
        p.blocks[A][EV_MEMORY..][..ev_memory::BYTES].copy_from_slice(&ev_memory::pack(remembered));
        p.blocks[D][0x1F] = 200; // Pokéstar fame (the game's field 0xB3): not ours
        let a = Affixes {
            rarity: 3,
            ids: vec![1, 17, 19, 27],
            grades: vec![],
            veteran_type: Some(9),
            ..Default::default()
        };
        p.set_affixes(&a);
        let before = p.clone();
        p.set_banked_exp(0x1234 * BANK_UNIT);
        assert_eq!(
            (p.blocks[C][0x16], p.blocks[D][0x1E]),
            (0x34, 0x12),
            "low byte C +0x16, high byte D +0x1E"
        );
        assert_eq!(p.evs_reached()[0], 252, "the EV memory untouched: a battle writes the bank");
        assert_eq!(p.blocks[D][0x1F], 200, "Pokéstar fame untouched");
        assert_eq!(p.affixes(), a, "affixes untouched");
        for (k, (x, y)) in before.blocks.iter().flatten().zip(p.blocks.iter().flatten()).enumerate() {
            let ours = [64 + 0x16, 96 + 0x1E].contains(&k);
            assert!(ours || x == y, "byte {k} of the blocks changed");
        }
    }

    #[test]
    fn abilities_past_255_use_bits_2_and_3_of_record_0x42() {
        let mut p = sample(0x0006_7000);
        p.blocks[B][0x1A] = 0b11; // the hidden-ability flag and N's flag
        let a =
            Affixes { rarity: 4, ids: vec![2], grades: vec![1], veteran_type: Some(3), ..Default::default() };
        p.set_affixes(&a);
        for ability in [305u16, 256, 319, 1023, 66] {
            p.set_ability(ability);
            let back = PartyBytes::decode(&p.encode()).unwrap();
            assert_eq!(back.ability(), ability);
            assert_eq!(back.to_party_mon().ability, ability);
            assert_eq!(back.blocks[B][0x1A] & 0b11, 0b11, "the game's two flags stay");
            assert_eq!(back.affixes(), a, "the rarity byte (record 0x43) stays");
        }
        p.set_ability(305);
        assert_eq!((p.blocks[A][0xD], p.blocks[B][0x1A]), (49, 0b0111), "305 = 49 + 1 << 8");
        p.set_ability(1024 + 66);
        assert_eq!(p.ability(), 66, "past 1,023: the low byte only");
    }

    #[test]
    fn junk_is_refused() {
        assert!(PartyBytes::decode(&[0u8; 10]).is_err());
        let mut raw = sample(7).encode();
        raw[50] ^= 0xFF;
        assert!(PartyBytes::decode(&raw).is_err(), "a changed byte breaks the checksum");
    }
}
