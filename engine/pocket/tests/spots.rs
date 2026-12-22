//! Where stored Pokémon stand on the island (piece 4b-4, ADR 0004): the spot follows the store's
//! moves and swaps, and the store file's optional spots section (docs/POCKET_DIMENSION.md
//! "Plan: piece 4b-4").

mod common;

use common::*;
use duo_pocket::file::TAG_SPOTS;
use duo_pocket::{MemberId, Pocket, PocketError, Spot};

const AT: Spot = Spot { x: 5 * Spot::PER_TILE + 8, z: 9 * Spot::PER_TILE };

/// The spots section's body in a saved file (`None`: no such section).
fn spots_body(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut at = 14;
    while at < bytes.len() {
        let t = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        let len = u32::from_le_bytes(bytes[at + 2..at + 6].try_into().unwrap()) as usize;
        if t == TAG_SPOTS {
            return Some((at + 6, len));
        }
        at += 6 + len;
    }
    None
}

fn spot_of(p: &Pocket, id: MemberId) -> Option<Spot> {
    p.store().member(id).unwrap().spot
}

#[test]
fn a_swap_puts_the_newcomer_on_the_spot_it_left() {
    let c = open();
    let mut p = Pocket::new();
    let a = p.admit_at(grass(5), 0, Some(AT), &c).unwrap();
    let (b, _) = p.swap(a, fire(7), &c).unwrap();
    assert_eq!(spot_of(&p, b), Some(AT));
}

#[test]
fn nobody_else_moves_when_one_leaves() {
    let c = open();
    let mut p = Pocket::new();
    let a = p.admit_at(grass(5), 0, Some(AT), &c).unwrap();
    let there = Spot { x: 40, z: 40 };
    let b = p.receive_at(fire(6), 0, Some(there), &c).unwrap();
    p.take_out(a, &c).unwrap();
    assert_eq!(spot_of(&p, b), Some(there));
}

#[test]
fn spots_are_written_only_once_someone_has_one() {
    let c = open();
    let mut p = Pocket::new();
    let a = p.admit(grass(5), &c).unwrap();
    let plain = p.save();
    assert!(spots_body(&plain).is_none(), "nobody placed: the file as before the section existed");
    p.move_to(a, 0, Some(AT), &c).unwrap();
    let placed = p.save();
    assert_eq!(spots_body(&placed).unwrap().1, 2 + 9, "one spot: count, then id, place, x, z");
    let q = Pocket::load(&placed).unwrap();
    assert_eq!(spot_of(&q, a), Some(AT));
    assert_eq!(q.save(), placed, "decode -> encode: identical bytes");
}

#[test]
fn a_stale_spot_is_dropped_when_read() {
    let c = open();
    let mut p = Pocket::new();
    let a = p.admit_at(grass(5), 0, Some(AT), &c).unwrap();
    let b = p.admit_at(fire(6), 0, Some(Spot { x: 1, z: 1 }), &c).unwrap();
    let bytes = p.save();
    let (at, _) = spots_body(&bytes).unwrap();
    // an older Duotone moved a to another place (the spot still names place 0) and released b
    // (its spot still names it): here, the first entry's place and the second's member are changed
    let mut older = bytes.clone();
    older[at + 2 + 4] = 1; // a's place
    older[at + 2 + 9..at + 2 + 13].copy_from_slice(&999u32.to_le_bytes()); // b's member
    let q = Pocket::load(&older).unwrap();
    assert_eq!(spot_of(&q, a), None, "another place than written: placed again by the island");
    assert_eq!(spot_of(&q, b), None, "its own entry named someone else");
    assert!(spots_body(&q.save()).is_none());
}

#[test]
fn a_spot_twice_keeps_the_first() {
    let c = open();
    let mut p = Pocket::new();
    let a = p.admit_at(grass(5), 0, Some(AT), &c).unwrap();
    let later = Spot { x: 1, z: 2 };
    let b = p.admit_at(fire(6), 0, Some(later), &c).unwrap();
    let mut bytes = p.save();
    let (at, _) = spots_body(&bytes).unwrap();
    // (the second entry renamed to the first's member: the file still loads)
    bytes[at + 2 + 9..at + 2 + 13].copy_from_slice(&a.0.to_le_bytes());
    let q = Pocket::load(&bytes).expect("a cosmetic section never refuses the file");
    assert_eq!(spot_of(&q, a), Some(AT));
    assert_eq!(spot_of(&q, b), None, "its entry named someone else: placed again by the island");
}

#[test]
fn automatic_spots_go_through_the_pocket() {
    let c = open();
    let mut p = Pocket::new();
    let a = p.admit(grass(5), &c).unwrap();
    assert_eq!(p.set_spots(&[(a, 1, AT)]), Err(PocketError::NotThere));
    assert_eq!(p.set_spots(&[(a, 0, AT)]), Ok(()));
    assert_eq!(spot_of(&p, a), Some(AT));
}

#[test]
fn a_late_automatic_spot_never_undoes_a_drop() {
    let c = open();
    let mut p = Pocket::new();
    let a = p.admit(grass(5), &c).unwrap();
    let dropped = Spot { x: 40, z: 50 };
    p.move_to(a, 0, Some(dropped), &c).unwrap();
    assert_eq!(p.set_spots(&[(a, 0, AT)]), Ok(()));
    assert_eq!(spot_of(&p, a), Some(dropped));
}

#[test]
fn two_of_one_place_trade_spots_all_or_nothing() {
    let c = open();
    let mut p = Pocket::new();
    let other = Spot { x: 40, z: 50 };
    let a = p.admit_at(grass(5), 0, Some(AT), &c).unwrap();
    let b = p.admit_at(fire(6), 0, Some(other), &c).unwrap();
    assert_eq!(p.trade_spots((a, None), (b, None)), Ok(()));
    assert_eq!((spot_of(&p, a), spot_of(&p, b)), (Some(other), Some(AT)));
    // (another place: refused, store.rs's own test)
    assert_eq!(p.trade_spots((a, None), (MemberId(9999), None)), Err(PocketError::NoSuchMember));
}

#[test]
fn a_trade_with_one_not_remembered_yet_swaps_what_was_shown() {
    let c = open();
    let mut p = Pocket::new();
    let shown = Spot { x: 70, z: 20 };
    let a = p.admit_at(grass(5), 0, Some(AT), &c).unwrap();
    let b = p.admit(fire(6), &c).unwrap();
    // b stood on an automatic spot the store hadn't remembered: it gets a's, a gets the one shown
    assert_eq!(p.trade_spots((a, Some(Spot { x: 1, z: 1 })), (b, Some(shown))), Ok(()));
    assert_eq!((spot_of(&p, a), spot_of(&p, b)), (Some(shown), Some(AT)));
}
