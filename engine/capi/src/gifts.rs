//! Gifts from the account service for the app (`duo_gifts_*`; docs/GIFTS_PLAN.md): `duo_gifts` with the service's
//! words as C strings.

use std::ffi::{c_char, c_int};

use duo_gifts::{
    Gift, LEDGER_SIZE, MOST_ITEMS, ORDER_SIZE, Offer, Save, State, Step, next, next_thanks, thanks_order,
};

/// A gift as the service's answer has it (`DuoGift` in duo_engine.h).
///
/// Rust note: `repr(C)` lays the fields out as C does, in this order; the header's struct is the same.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoGift {
    pub id: [c_char; 24],
    pub period: [c_char; 16],
    pub pokemon: [c_char; 24],
    /// number and count
    pub items: [[u32; 2]; MOST_ITEMS],
    /// how many the service named, also when there is no room for all of them
    pub item_count: u32,
    /// one of `DUO_GIFT_NEW` …
    pub state: u32,
}

const STATES: [State; 3] = [State::New, State::Unfinished, State::Taken];
/// The steps as the header numbers them, from 0.
const STEPS: [Step; 7] =
    [Step::Leave, Step::Take, Step::Give, Step::Wait, Step::Confirm, Step::NeedsUpdate, Step::ListFull];

fn number(step: Step) -> c_int {
    STEPS.iter().position(|&s| s == step).map_or(-1, |n| n as c_int)
}

// Rust note: C's `char` is an i8 on the Mac and a u8 on Android, so a cast that builds on one doesn't on the other.
// The byte is the same on both: `to_ne_bytes` and `from_ne_bytes` are there for either.
/// The words up to the first 0. "" for no words at all, "?" (which nothing is called) for ones that aren't text.
fn words(field: &[c_char]) -> String {
    let bytes = field
        .iter()
        .map(|&c| {
            let [b] = c.to_ne_bytes();
            b
        })
        .take_while(|&b| b != 0)
        .collect();
    String::from_utf8(bytes).unwrap_or_else(|_| "?".to_owned())
}

impl DuoGift {
    /// `None`: this build can't have it.
    fn read(&self) -> Option<Gift> {
        let (id, period, pokemon) = (words(&self.id), words(&self.period), words(&self.pokemon));
        let items = self.items.map(|[item, count]| (item, count));
        // (more items than there is room for: an order couldn't hold them either)
        let items = items.get(..self.item_count as usize)?;
        Gift::read(&Offer { id: &id, period: &period, items, pokemon: &pokemon })
    }
}

/// # Safety
/// `memory` and `saved` are null or point at `DUO_GIFTS_LEDGER` readable bytes that stay as they are for `'a`.
unsafe fn save<'a>(memory: *const u8, saved: *const u8, in_file: c_int) -> Option<Save<'a>> {
    if memory.is_null() || saved.is_null() {
        return None;
    }
    // SAFETY: not null, and our caller's promise.
    let [memory, saved] =
        [memory, saved].map(|ledger| unsafe { std::slice::from_raw_parts(ledger, LEDGER_SIZE) });
    Save::read(memory, saved, in_file != 0)
}

/// What to do now for this gift: a `DUO_GIFT_…` step, or -1 for a null pointer, a state that is none, or ledgers that
/// aren't one save's.
///
/// # Safety
/// `gift` is null or points at a `DuoGift`; `memory` and `saved` (the mailbox's `ledger` and `saved`) are null or point
/// at `DUO_GIFTS_LEDGER` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_gifts_next(
    gift: *const DuoGift,
    memory: *const u8,
    saved: *const u8,
    in_file: c_int,
) -> c_int {
    // SAFETY: our caller's promises; none of it is kept after this call.
    let (gift, save) = unsafe { (gift.as_ref(), save(memory, saved, in_file)) };
    let (Some(gift), Some(save)) = (gift, save) else { return -1 };
    let Some(&state) = STATES.get(gift.state as usize) else { return -1 };
    number(gift.read().map_or(Step::NeedsUpdate, |gift| next(&gift, state, &save)))
}

/// The same for the thank-you.
///
/// # Safety
/// As `duo_gifts_next`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_gifts_next_thanks(memory: *const u8, saved: *const u8, in_file: c_int) -> c_int {
    // SAFETY: our caller's promise; none of it is kept after this call.
    unsafe { save(memory, saved, in_file) }.map_or(-1, |save| number(next_thanks(&save)))
}

/// The gift as the mailbox's `order`: 1 and its bytes in `out`; 0 = nothing written: this build can't give it, or a
/// null pointer. `affixes_on` = 0: this game has no affixes.
///
/// # Safety
/// `gift` is null or points at a `DuoGift`; `out` is null or points at `DUO_GIFTS_ORDER` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_gifts_order(gift: *const DuoGift, affixes_on: c_int, out: *mut u8) -> c_int {
    // SAFETY: our caller's promise.
    let gift = unsafe { gift.as_ref() };
    let order = gift.and_then(DuoGift::read).and_then(|gift| gift.order(affixes_on != 0));
    // SAFETY: our caller's promise.
    order.is_some_and(|order| unsafe { put(order, out) }).into()
}

/// The thank-you as the mailbox's `order`; `balls` != 0: with the Master Balls. 1, or 0 for a null pointer.
///
/// # Safety
/// `out` is null or points at `DUO_GIFTS_ORDER` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_gifts_thanks(balls: c_int, out: *mut u8) -> c_int {
    // SAFETY: our caller's promise.
    unsafe { put(thanks_order(balls != 0), out) }.into()
}

/// # Safety
/// `out` is null or points at `ORDER_SIZE` writable bytes.
unsafe fn put(order: [u8; ORDER_SIZE], out: *mut u8) -> bool {
    if out.is_null() {
        return false;
    }
    // SAFETY: not null, and our caller's promise. (An array of bytes has no alignment to keep.)
    unsafe { out.cast::<[u8; ORDER_SIZE]>().write(order) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::{null, null_mut};

    const HEADER: &str = include_str!("../include/duo_engine.h");

    fn text<const N: usize>(words: &str) -> [c_char; N] {
        let mut out = [0; N];
        for (to, from) in out.iter_mut().zip(words.bytes()) {
            *to = c_char::from_ne_bytes([from]);
        }
        out
    }

    fn candies(id: &str, item_count: u32, state: u32) -> DuoGift {
        let mut items = [[0; 2]; MOST_ITEMS];
        items[0] = [718, 5];
        DuoGift { id: text(id), period: text(""), pokemon: text(""), items, item_count, state }
    }

    fn ledger(gifts: u8) -> [u8; LEDGER_SIZE] {
        let mut out = [0; LEDGER_SIZE];
        (out[0], out[0x14], out[0x18]) = (9, gifts, 5 * gifts);
        out
    }

    #[test]
    fn the_header_has_the_same_numbers() {
        let mut names =
            vec![("GIFTS_LEDGER", LEDGER_SIZE), ("GIFTS_ORDER", ORDER_SIZE), ("GIFTS_ITEMS", MOST_ITEMS)];
        names.extend(["NEW", "UNFINISHED", "TAKEN"].into_iter().zip(0..));
        names.extend(
            ["LEAVE", "TAKE", "GIVE", "WAIT", "CONFIRM", "NEEDS_UPDATE", "LIST_FULL"].into_iter().zip(0..),
        );
        for (name, n) in names {
            let name = if name.starts_with("GIFTS") { name.to_owned() } else { format!("GIFT_{name}") };
            assert!(HEADER.contains(&format!("#define DUO_{name} {n}\n")), "{name} {n}");
        }
        assert!(HEADER.contains(&format!("DUO_LAYOUT(sizeof(DuoGift) == {});", size_of::<DuoGift>())));
    }

    #[test]
    fn a_gift_goes_all_the_way() {
        let (not, had) = (ledger(0), ledger(1));
        let next = |gift: &DuoGift, memory: &[u8; LEDGER_SIZE], saved: &[u8; LEDGER_SIZE], in_file| {
            // SAFETY: a gift, and two ledgers of the right size.
            unsafe { duo_gifts_next(gift, memory.as_ptr(), saved.as_ptr(), in_file) }
        };
        assert_eq!(next(&candies("5", 1, 0), &not, &not, 1), number(Step::Take));
        let taken = candies("5", 1, 2);
        assert_eq!(next(&taken, &not, &not, 1), number(Step::Give));
        assert_eq!(next(&taken, &had, &had, 0), number(Step::Wait));
        assert_eq!(next(&taken, &had, &had, 1), number(Step::Confirm));

        assert_eq!(next(&candies("5", 8, 0), &not, &not, 1), number(Step::NeedsUpdate));
        assert_eq!(next(&candies("five", 1, 0), &not, &not, 1), number(Step::NeedsUpdate));
        assert_eq!(next(&candies("5", 1, 3), &not, &not, 1), -1);
        assert_eq!(next(&taken, &not, &[0; LEDGER_SIZE], 1), -1);
        // SAFETY: null pointers and ledgers of the right size.
        let nothing = unsafe {
            [
                duo_gifts_next(null(), not.as_ptr(), not.as_ptr(), 1),
                duo_gifts_next(&raw const taken, null(), not.as_ptr(), 1),
                duo_gifts_next_thanks(not.as_ptr(), null(), 1),
            ]
        };
        assert_eq!(nothing, [-1; 3]);
        // SAFETY: ledgers of the right size.
        let thanks = unsafe { duo_gifts_next_thanks(not.as_ptr(), not.as_ptr(), 1) };
        assert_eq!(thanks, number(Step::Give));
    }

    #[test]
    fn an_order_is_written_whole_or_not_at_all() {
        let mut out = [0xEE; ORDER_SIZE];
        let order = |gift: &DuoGift, out: *mut u8| {
            // SAFETY: a gift; `out` is null or an order's size.
            unsafe { duo_gifts_order(gift, 1, out) }
        };
        assert_eq!(order(&candies("5", 8, 0), out.as_mut_ptr()), 0);
        assert_eq!(order(&candies("5", 1, 0), null_mut()), 0);
        assert_eq!(out, [0xEE; ORDER_SIZE]);
        assert_eq!(order(&candies("5", 1, 0), out.as_mut_ptr()), 1);
        assert_eq!(out[..20], [1, 0, 0, 0, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xCE, 2, 5, 0]);
        // SAFETY: an order's size; null.
        let thanks = unsafe { [duo_gifts_thanks(1, out.as_mut_ptr()), duo_gifts_thanks(1, null_mut())] };
        assert_eq!((thanks, out), ([1, 0], thanks_order(true)));
    }
}
