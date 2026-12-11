//! Changes to one record's bytes (in a buffer, never the game's memory): the caller reads the
//! record, changes it here and writes the bytes back itself. EVs and level need the party form
//! (220 bytes); the summary's move swap and markings work on either form (their first 136 bytes).
//!
//! The reader's memory side stays read-only ([`crate::memory`]); this only decodes, edits and
//! encodes again with a fresh checksum, so every screen that changes a Pokémon (the EV training
//! mini-games, the tests' party boost, the summary's move order and markings) does it with the
//! one codec (the Moves screen's anytime swap too). Stats are worked out again
//! from the tables' base stats ([`crate::growth::stats_for`]), as the game would on a level-up.
use anyhow::{Result, bail};

use crate::bytes::{put16, put32, u16_at};
use crate::growth::{exp_for_level, stats_for};
use crate::mon::{BOX_SIZE, PARTY_SIZE, PartyBytes};
use crate::tables::Tables;

/// Block A: +8 EXP, +0x10 the six EVs. The battle stats part: +4 level, +6 HP, +8 max HP, then
/// Atk, Def, Spe, SpA, SpD (u16 each).
const EXP: usize = 0x08;
const EVS: usize = 0x10;
const LEVEL: usize = 4;
const HP: usize = 6;
const MAX_HP: usize = 8;
/// Block A +0x0E: the markings (bits 0-5 circle, triangle, square, heart, star, diamond). Block B:
/// +0 the four moves (u16 each), +8 their PP, +0xC their PP Ups.
const MARKINGS: usize = 0x0E;
const MOVES: usize = 0;
const PP: usize = 8;
const PP_UPS: usize = 0x0C;

fn decode(raw: &[u8]) -> Result<PartyBytes> {
    if raw.len() < PARTY_SIZE {
        bail!("a party Pokémon is {PARTY_SIZE} bytes, got {}", raw.len());
    }
    PartyBytes::decode(raw)
}

/// Writes the stats the record's species, IVs, EVs, nature and level give (when the tables know
/// the species; false otherwise). The HP keeps its damage (a fainted Pokémon stays at 0).
fn recalc(p: &mut PartyBytes, tables: &Tables) -> bool {
    let m = p.to_mon(true);
    let Some(sp) = tables.species.get(&m.species) else { return false };
    let stats = stats_for(m.species, sp.base, m.ivs, m.evs, m.nature, p.stats[LEVEL]);
    let (hp, old_max) = (u16_at(&p.stats, HP), u16_at(&p.stats, MAX_HP));
    for (k, s) in stats.iter().enumerate() {
        put16(&mut p.stats, MAX_HP + 2 * k, *s);
    }
    if hp > 0 {
        let kept = i32::from(hp) + i32::from(stats[0]) - i32::from(old_max);
        put16(&mut p.stats, HP, kept.clamp(1, i32::from(stats[0])) as u16);
    }
    true
}

/// New EVs (HP, Atk, Def, Spe, SpA, SpD), the stats worked out again when the tables know the
/// species. Fails (and changes nothing) when the bytes aren't a party Pokémon.
pub fn set_evs(raw: &mut [u8], evs: [u8; 6], tables: &Tables) -> Result<()> {
    let mut p = decode(raw)?;
    p.blocks[0][EVS..EVS + 6].copy_from_slice(&evs);
    recalc(&mut p, tables);
    raw[..PARTY_SIZE].copy_from_slice(&p.encode());
    Ok(())
}

/// A new level (1–100) with the EXP at that level's start (by the species' growth rate: with
/// the level byte alone the next battle levels it from its old EXP again), the stats worked out
/// again and the HP full. Fails when the bytes aren't a party Pokémon or the tables don't know
/// its species.
pub fn set_level(raw: &mut [u8], level: u8, tables: &Tables) -> Result<()> {
    let mut p = decode(raw)?;
    let Some(sp) = tables.species.get(&p.species()) else {
        bail!("species {} isn't in the tables", p.species())
    };
    let level = level.clamp(1, 100);
    p.stats[LEVEL] = level;
    put32(&mut p.blocks[0], EXP, exp_for_level(sp.growth, level));
    recalc(&mut p, tables);
    let max = u16_at(&p.stats, MAX_HP);
    put16(&mut p.stats, HP, max);
    raw[..PARTY_SIZE].copy_from_slice(&p.encode());
    Ok(())
}

/// The blocks of a record of either form, to change and write back with [`put_blocks`].
fn decode_blocks(raw: &[u8]) -> Result<PartyBytes> {
    Ok(PartyBytes::decode_record(raw)?.0)
}

/// Writes the blocks back (the first 136 bytes, a fresh checksum): the battle stats part of a
/// party record is keyed by the PID alone, so it stays as it was.
fn put_blocks(raw: &mut [u8], p: &PartyBytes) {
    raw[..BOX_SIZE].copy_from_slice(&p.encode()[..BOX_SIZE]);
}

/// Moves `a` and `b` (0-3) trade places with their PP and PP Ups, as the game's summary swaps
/// them. Returns the two moves (as they were in `a` and `b`); fails (and changes nothing) when
/// either place is empty or the bytes aren't a Pokémon.
pub fn swap_moves(raw: &mut [u8], a: usize, b: usize) -> Result<(u16, u16)> {
    if a > 3 || b > 3 {
        bail!("move places are 0-3, got {a} and {b}");
    }
    let mut p = decode_blocks(raw)?;
    let blk = &mut p.blocks[1];
    let (ma, mb) = (u16_at(blk, MOVES + 2 * a), u16_at(blk, MOVES + 2 * b));
    if ma == 0 || mb == 0 {
        bail!("an empty move place");
    }
    put16(blk, MOVES + 2 * a, mb);
    put16(blk, MOVES + 2 * b, ma);
    blk.swap(PP + a, PP + b);
    blk.swap(PP_UPS + a, PP_UPS + b);
    put_blocks(raw, &p);
    Ok((ma, mb))
}

/// Puts `mv` into place `slot` (0-3) with `pp` PP and no PP Ups, as the game's
/// `PokeParty_SetMove` does (docs/MOVES_SCREEN.md: a move put back gets full PP; the caller passes
/// the move's base PP from the ROM's move data). Returns the move that was there (0 = empty).
/// Fails (and changes nothing) when `mv` is 0, it is already known in another place, or the bytes
/// aren't a Pokémon.
pub fn set_move(raw: &mut [u8], slot: usize, mv: u16, pp: u8) -> Result<u16> {
    if slot > 3 {
        bail!("move places are 0-3, got {slot}");
    }
    if mv == 0 {
        bail!("no move to put in");
    }
    let mut p = decode_blocks(raw)?;
    let blk = &mut p.blocks[1];
    if (0..4).any(|k| k != slot && u16_at(blk, MOVES + 2 * k) == mv) {
        bail!("move {mv} is known already");
    }
    let old = u16_at(blk, MOVES + 2 * slot);
    put16(blk, MOVES + 2 * slot, mv);
    blk[PP + slot] = pp;
    blk[PP_UPS + slot] = 0;
    put_blocks(raw, &p);
    Ok(old)
}

/// Flips marking `mark` (0-5). Returns whether it's on now; fails (and changes nothing) when the
/// bytes aren't a Pokémon.
pub fn toggle_marking(raw: &mut [u8], mark: u8) -> Result<bool> {
    if mark > 5 {
        bail!("markings are 0-5, got {mark}");
    }
    let mut p = decode_blocks(raw)?;
    p.blocks[0][MARKINGS] ^= 1 << mark;
    let on = p.blocks[0][MARKINGS] & (1 << mark) != 0;
    put_blocks(raw, &p);
    Ok(on)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mon::read_mon;

    fn tables() -> Tables {
        // Snivy (495): base 45 45 55 63 45 55, medium slow (3)
        Tables::parse("T\t0\tNormal\nS\t495\tSnivy\nY\t495\t11 11\nB\t495\t45 45 55 63 45 55\nW\t495\t3\nM\t1\tPound\t0\tphysical\t40\tadjacent\t100\t35\t0\tx\nI\t0\tNone\t?\t0\t0\n")
            .unwrap()
    }

    /// A Snivy with IVs and EVs 0 and a nature that changes nothing (Hardy).
    fn snivy(level: u8, hp: u16, max_hp: u16) -> [u8; PARTY_SIZE] {
        let mut p = PartyBytes {
            pid: 0x1234_5678,
            flags: 0,
            checksum: 0,
            blocks: [[0; 32]; 4],
            stats: [0; 84],
            plain: false,
        };
        p.blocks[0][0..2].copy_from_slice(&495u16.to_le_bytes());
        p.stats[LEVEL] = level;
        put16(&mut p.stats, HP, hp);
        put16(&mut p.stats, MAX_HP, max_hp);
        p.encode()
    }

    #[test]
    fn evs_change_the_stats_and_keep_the_damage() {
        let t = tables();
        let mut raw = snivy(50, 90, 100);
        set_evs(&mut raw, [252, 0, 0, 0, 0, 0], &t).unwrap();
        let m = read_mon(&raw).unwrap();
        assert_eq!(m.evs, [252, 0, 0, 0, 0, 0]);
        // HP at 50 with base 45, IV 0, 252 EVs: (90 + 63) * 50 / 100 + 60 = 136
        assert_eq!(m.stats[0], 136);
        assert_eq!(m.hp, 126, "10 damage kept");
        // Atk: 90 * 50 / 100 + 5 = 50
        assert_eq!(m.stats[1], 50);
    }

    #[test]
    fn a_new_level_sets_the_exp_and_heals() {
        let t = tables();
        let mut raw = snivy(5, 3, 20);
        set_level(&mut raw, 20, &t).unwrap();
        let m = read_mon(&raw).unwrap();
        assert_eq!(m.level, 20);
        assert_eq!(m.experience, exp_for_level(3, 20));
        assert_eq!(m.hp, m.stats[0]);
        // HP at 20, base 45, IV 0, no EVs: 90 * 20 / 100 + 30 = 48
        assert_eq!(m.stats[0], 48);
    }

    #[test]
    fn moves_swap_with_their_pp_in_either_form() {
        let mut raw = snivy(5, 20, 20);
        let mut p = PartyBytes::decode(&raw).unwrap();
        put16(&mut p.blocks[1], 0, 33);
        put16(&mut p.blocks[1], 2, 22);
        p.blocks[1][8] = 35;
        p.blocks[1][9] = 25;
        p.blocks[1][0xD] = 2;
        raw = p.encode();
        let stats_before = raw[BOX_SIZE..].to_vec();
        assert_eq!(swap_moves(&mut raw, 0, 1).unwrap(), (33, 22));
        let m = read_mon(&raw).unwrap();
        assert_eq!(
            (m.moves[0], m.moves[1], m.pp[0], m.pp[1], m.pp_ups[0], m.pp_ups[1]),
            (22, 33, 25, 35, 2, 0)
        );
        assert_eq!(raw[BOX_SIZE..], stats_before[..], "the battle stats part is untouched");
        // a box record: 136 bytes
        let mut boxed = raw[..BOX_SIZE].to_vec();
        swap_moves(&mut boxed, 1, 0).unwrap();
        assert_eq!(read_mon(&boxed).unwrap().moves[0], 33);
        assert!(swap_moves(&mut boxed, 0, 2).is_err(), "place 2 is empty");
    }

    #[test]
    fn a_move_goes_in_with_full_pp_and_no_pp_ups() {
        let mut raw = snivy(5, 20, 20);
        let mut p = PartyBytes::decode(&raw).unwrap();
        put16(&mut p.blocks[1], 0, 33);
        put16(&mut p.blocks[1], 2, 22);
        p.blocks[1][9] = 3;
        p.blocks[1][0xD] = 2;
        raw = p.encode();
        let stats_before = raw[BOX_SIZE..].to_vec();
        assert_eq!(set_move(&mut raw, 1, 74, 20).unwrap(), 22);
        let m = read_mon(&raw).unwrap();
        assert_eq!((m.moves[0], m.moves[1], m.pp[1], m.pp_ups[1]), (33, 74, 20, 0));
        assert_eq!(raw[BOX_SIZE..], stats_before[..], "the battle stats part is untouched");
        let before = raw;
        assert!(set_move(&mut raw, 2, 33, 35).is_err(), "Tackle is known in place 0");
        assert!(set_move(&mut raw, 2, 0, 35).is_err(), "no move");
        assert!(set_move(&mut raw, 4, 45, 35).is_err(), "no place 4");
        assert_eq!(raw, before);
        // into an empty place; the same move into its own place is allowed
        assert_eq!(set_move(&mut raw, 3, 45, 40).unwrap(), 0);
        assert_eq!(set_move(&mut raw, 3, 45, 40).unwrap(), 45);
        assert_eq!(read_mon(&raw).unwrap().moves[3], 45);
    }

    #[test]
    fn a_marking_flips() {
        let mut raw = snivy(5, 20, 20);
        assert!(toggle_marking(&mut raw, 3).unwrap());
        assert_eq!(read_mon(&raw).unwrap().markings, 1 << 3);
        assert!(!toggle_marking(&mut raw, 3).unwrap());
        assert_eq!(read_mon(&raw).unwrap().markings, 0);
    }

    #[test]
    fn not_a_pokemon_changes_nothing() {
        let t = tables();
        let mut raw = [7u8; PARTY_SIZE];
        assert!(set_evs(&mut raw, [1; 6], &t).is_err());
        assert!(set_level(&mut raw, 9, &t).is_err());
        assert!(swap_moves(&mut raw, 0, 1).is_err());
        assert!(toggle_marking(&mut raw, 0).is_err());
        assert!(set_move(&mut raw, 0, 33, 35).is_err());
        assert_eq!(raw, [7u8; PARTY_SIZE]);
    }
}
