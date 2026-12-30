//! Gifts from the account service into a save (docs/GIFTS_PLAN.md, docs/ACCOUNT_SYNC.md "The order that never
//! loses or doubles a gift"): [`next`] says what to do now, [`Gift::order`] what the game is asked to put in.
//!
//! Three hold a part of the truth, and each can stop at any moment: the service (what this save may have), the
//! game's memory, and the file. The caller asks [`next`] again after every step, with what is true then; no step
//! counts on the one before having worked.
//!
//! ```
//! use duo_gifts::{Gift, Offer, Save, State, Step, next};
//! let offer = Offer { id: "welcome", period: "", items: &[(718, 10)], pokemon: "welcome-eevee" };
//! let gift = Gift::read(&offer).unwrap();
//! let mut empty = [0; duo_gifts::LEDGER_SIZE];
//! empty[0] = 1; // the save's id
//! let save = Save::read(&empty, &empty, true).unwrap();
//! assert_eq!(next(&gift, State::New, &save), Step::Take);
//! assert_eq!(next(&gift, State::Taken, &save), Step::Give);
//! ```

use std::sync::OnceLock;

use duo_engine::affixes::{self, Affixes, bytes::SLOTS};
use duo_engine::names::Names;

// Rust note: `include!` puts another file's text here. This one is made by codebuild from the
// mailbox's description; it lists every field, and we use only some.
#[allow(dead_code)]
mod mailbox {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONGIFT.rs"));
}
use mailbox::{gift_entry, gift_item, gift_ledger, gift_order};

/// The game's two structs a caller passes on, in bytes, and how many kinds of item an order holds.
pub const LEDGER_SIZE: usize = gift_ledger::SIZE;
pub const ORDER_SIZE: usize = gift_order::SIZE;
pub const MOST_ITEMS: usize = gift_order::ITEMS_COUNT;

const MOST_OF_ITEM: u32 = 99;
/// A monthly gift's entry: how many months one entry covers, and where their bits start.
const STRETCH: u32 = 24;
const FIRST_MONTH: u32 = 8;

const WELCOME: &str = "welcome";
const WELCOME_EEVEE: &str = "welcome-eevee";
const EEVEE: u16 = 133;
const EEVEE_LEVEL: u8 = 5;
/// Its affixes and their grades (GIFTS_PLAN.md section 8, C: the same for everyone).
const EEVEE_AFFIXES: [(&str, u8); 2] = [("jirachi", 1), ("swift", 2)];
const GIFTED: &str = "gifted";

const SMALL_CANDY: u16 = 718;
const MASTER_BALL: u16 = 1;

/// A gift as the service's answer has it. `items`: number and count.
#[derive(Debug, Clone, Copy)]
pub struct Offer<'a> {
    pub id: &'a str,
    /// a monthly gift's month, "2027-01"; "" for any other
    pub period: &'a str,
    pub items: &'a [(u32, u32)],
    /// "" for none
    pub pokemon: &'a str,
}

/// A gift this build can write down: its entry in the ledger, and what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gift {
    entry: Entry,
    /// `None`: something in it is newer than this build
    contents: Option<Contents>,
}

/// One gift in the save's ledger, for good (`GiftEntry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Entry {
    /// 0 = the welcome gift
    gift: u32,
    /// 0 = not monthly; else which 24 months (bits 0–7), and a bit for each of them that was had
    months: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Contents {
    items: Vec<(u16, u16)>,
    eevee: bool,
}

/// How far the service has got with a gift for this save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// its list says "new"
    New,
    /// its list says "unfinished": taken for this save once, and not confirmed
    Unfinished,
    /// it has just answered "take": this gift is this save's
    Taken,
}

/// What to do now. After it, ask again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// nothing, and don't show it: the save has it
    Leave,
    /// ask the service for it. (Until the player says so: show it)
    Take,
    /// have the game carry out the order and save. It gives nothing twice: what is only in memory is only saved
    Give,
    /// it is saved, but not yet known to be in the file
    Wait,
    /// tell the service that it is in the file
    Confirm,
    /// this build doesn't know something in it: take nothing, an update is needed
    NeedsUpdate,
    /// the save's list is full: take nothing
    ListFull,
}

/// The two ledgers of the game's mailbox, and whether the last save has reached the file.
#[derive(Debug, Clone, Copy)]
pub struct Save<'a> {
    memory: Ledger<'a>,
    saved: Ledger<'a>,
    in_file: bool,
}

impl<'a> Save<'a> {
    /// `memory` and `saved`: what the mailbox's `ledger` and `saved` point at, [`LEDGER_SIZE`] bytes each.
    /// `None`: not two ledgers of one save.
    pub fn read(memory: &'a [u8], saved: &'a [u8], in_file: bool) -> Option<Save<'a>> {
        let (memory, saved) = (Ledger::read(memory)?, Ledger::read(saved)?);
        (memory.id() == saved.id()).then_some(Save { memory, saved, in_file })
    }

    /// What is left to do once it must be in the save: to give or save it, or to wait for the file.
    /// `None`: it is in the file.
    fn missing(&self, in_memory: bool, in_saved: bool) -> Option<Step> {
        if !(in_memory && in_saved) {
            Some(Step::Give)
        } else if self.in_file {
            None
        } else {
            Some(Step::Wait)
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Ledger<'a>(&'a [u8; LEDGER_SIZE]);

impl<'a> Ledger<'a> {
    fn read(bytes: &'a [u8]) -> Option<Ledger<'a>> {
        let ledger = Ledger(bytes.try_into().ok()?);
        let sound = ledger.count() <= gift_ledger::ENTRIES_COUNT && ledger.id().iter().any(|&byte| byte != 0);
        sound.then_some(ledger)
    }

    fn id(&self) -> &[u8] {
        &self.0[gift_ledger::OFF_SAVE..][..gift_ledger::SAVE_COUNT]
    }

    fn count(&self) -> usize {
        u32_at(self.0, gift_ledger::OFF_COUNT) as usize
    }

    /// The entry that covers the same gift and the same months, as the game looks for it.
    fn find(&self, wanted: Entry) -> Option<Entry> {
        let entries = self.0[gift_ledger::OFF_ENTRIES..].as_chunks::<{ gift_entry::SIZE }>().0;
        entries
            .iter()
            .take(self.count())
            .map(|entry| Entry::read(entry))
            .find(|entry| entry.gift == wanted.gift && entry.stretch() == wanted.stretch())
    }

    fn has(&self, wanted: Entry) -> bool {
        self.find(wanted).is_some_and(|entry| entry.months & wanted.months == wanted.months)
    }

    fn has_room(&self, wanted: Entry) -> bool {
        self.count() < gift_ledger::ENTRIES_COUNT || self.find(wanted).is_some()
    }

    fn thanked(&self) -> bool {
        u32_at(self.0, gift_ledger::OFF_MARKS) & mailbox::MARK_THANKS != 0
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    // (4 bytes are always 4 bytes)
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

impl Entry {
    fn read(bytes: &[u8]) -> Entry {
        Entry { gift: u32_at(bytes, gift_entry::OFF_GIFT), months: u32_at(bytes, gift_entry::OFF_MONTHS) }
    }

    /// `None`: a number or a month the ledger has no place for.
    fn of(id: &str, period: &str) -> Option<Entry> {
        if id == WELCOME {
            return period.is_empty().then_some(Entry { gift: 0, months: 0 });
        }
        // (read back as it was written: "+5" and "007" are numbers to Rust, and not the service's)
        let gift = id.parse().ok().filter(|gift: &u32| *gift != 0 && gift.to_string() == id)?;
        if period.is_empty() {
            return Some(Entry { gift, months: 0 });
        }
        let nth = month_named(period)?.checked_sub(month_of(gift))?;
        let stretch = u8::try_from(nth / STRETCH).ok()?;
        Some(Entry { gift, months: u32::from(stretch) | 1 << (FIRST_MONTH + nth % STRETCH) })
    }

    fn stretch(self) -> u8 {
        self.months as u8
    }
}

/// Months since January 1970: of "2027-01".
fn month_named(period: &str) -> Option<u32> {
    let (year, month) = period.split_once('-')?;
    let digits = |part: &str, long| part.len() == long && part.bytes().all(|b| b.is_ascii_digit());
    if !digits(year, 4) || !digits(month, 2) {
        return None;
    }
    let (year, month): (u32, u32) = (year.parse().ok()?, month.parse().ok()?);
    (1..=12).contains(&month).then_some(year.checked_sub(1970)? * 12 + month - 1)
}

/// Months since January 1970: of a gift's number, which is the second it was made in (UTC).
fn month_of(gift: u32) -> u32 {
    // Howard Hinnant's `civil_from_days`: years that start in March, so that a leap day is a year's last.
    // (A u32 of seconds ends in 2106; within these years every fourth is a leap year but 2100, which `era` minds.)
    let day = gift / 86_400 + 719_468;
    let (era, day) = (day / 146_097, day % 146_097);
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let from_march = (5 * day + 2) / 153;
    // (January 1970 is ten months after March 1969)
    (era * 400 + year - 1969) * 12 + from_march - 10
}

impl Gift {
    /// `None`: this build can't write it down, so it can't be had here (as [`Step::NeedsUpdate`]).
    pub fn read(offer: &Offer) -> Option<Gift> {
        Some(Gift { entry: Entry::of(offer.id, offer.period)?, contents: Contents::read(offer) })
    }

    /// The bytes of the mailbox's `order`. `affixes_on`: this save's game has affixes; without them its Pokémon is
    /// plain. `None`: something in it is newer than this build.
    pub fn order(&self, affixes_on: bool) -> Option<[u8; ORDER_SIZE]> {
        let contents = self.contents.as_ref()?;
        let mut order = contents.order(affixes_on);
        put(&mut order, gift_order::OFF_WHAT, &mailbox::ORDER_ENTRY.to_le_bytes());
        put(&mut order, gift_order::OFF_ENTRY + gift_entry::OFF_GIFT, &self.entry.gift.to_le_bytes());
        put(&mut order, gift_order::OFF_ENTRY + gift_entry::OFF_MONTHS, &self.entry.months.to_le_bytes());
        Some(order)
    }
}

/// The next step for one gift.
pub fn next(gift: &Gift, state: State, save: &Save) -> Step {
    let (in_memory, in_saved) = (save.memory.has(gift.entry), save.saved.has(gift.entry));
    if state == State::Taken || in_memory {
        return match save.missing(in_memory, in_saved) {
            Some(Step::Give) if gift.contents.is_none() => Step::NeedsUpdate,
            Some(step) => step,
            None if state == State::New => Step::Leave, // had by another account that played this save
            None => Step::Confirm,
        };
    }
    if gift.contents.is_none() {
        Step::NeedsUpdate
    } else if save.memory.has_room(gift.entry) {
        Step::Take
    } else {
        Step::ListFull
    }
}

/// The next step for the thank-you of a player who shares how they play: [`Step::Give`], [`Step::Wait`], and
/// [`Step::Leave`] once it is in the file. The service has no part in it.
pub fn next_thanks(save: &Save) -> Step {
    save.missing(save.memory.thanked(), save.saved.thanked()).unwrap_or(Step::Leave)
}

/// The thank-you's order. `balls`: with the three Master Balls.
pub fn thanks_order(balls: bool) -> [u8; ORDER_SIZE] {
    let mut items = vec![(SMALL_CANDY, 5)];
    if balls {
        items.push((MASTER_BALL, 3));
    }
    let mut order = Contents { items, eevee: false }.order(false);
    put(&mut order, gift_order::OFF_MARKS, &mailbox::MARK_THANKS.to_le_bytes());
    order
}

impl Contents {
    fn read(offer: &Offer) -> Option<Contents> {
        let eevee = match offer.pokemon {
            "" => false,
            WELCOME_EEVEE => true,
            _ => return None,
        };
        if offer.items.len() > MOST_ITEMS || (offer.items.is_empty() && !eevee) {
            return None;
        }
        // Rust note: collecting `Option`s into an `Option<Vec>` gives `None` as soon as one of them is.
        let items = offer.items.iter().map(|&(item, count)| known(item, count)).collect::<Option<_>>()?;
        Some(Contents { items, eevee })
    }

    fn order(&self, affixes_on: bool) -> [u8; ORDER_SIZE] {
        let mut order = [0; ORDER_SIZE];
        for (n, (item, count)) in self.items.iter().enumerate() {
            let at = gift_order::OFF_ITEMS + n * gift_item::SIZE;
            put(&mut order, at + gift_item::OFF_ITEM, &item.to_le_bytes());
            put(&mut order, at + gift_item::OFF_COUNT, &count.to_le_bytes());
        }
        if self.eevee {
            put(&mut order, gift_order::OFF_SPECIES, &EEVEE.to_le_bytes());
            order[gift_order::OFF_LEVEL] = EEVEE_LEVEL;
            order[gift_order::OFF_SHINY] = mailbox::SHINY_ALWAYS;
        }
        if self.eevee && affixes_on {
            let affixes = eevee_affixes().to_bytes();
            order[gift_order::OFF_AFFIX_RARITY] = affixes[0];
            put(&mut order, gift_order::OFF_AFFIX_PREFIXES, &affixes[1..][..SLOTS]);
            put(&mut order, gift_order::OFF_AFFIX_SUFFIXES, &affixes[1 + SLOTS..]);
        }
        order
    }
}

fn put(order: &mut [u8; ORDER_SIZE], at: usize, bytes: &[u8]) {
    order[at..at + bytes.len()].copy_from_slice(bytes);
}

/// An item of this build's game (the game itself doesn't check for a number no item has) in a number that can be.
fn known(item: u32, count: u32) -> Option<(u16, u16)> {
    // Rust note: `OnceLock` fills itself the first time it is asked, then keeps what it has.
    static NAMES: OnceLock<Names> = OnceLock::new();
    let names = NAMES.get_or_init(|| Names::builtin().expect("the built-in names are read in a test"));
    let item = u16::try_from(item).ok()?;
    let real = item != 0 && names.held_item(item).is_ok() && (1..=MOST_OF_ITEM).contains(&count);
    real.then_some((item, count as u16))
}

fn eevee_affixes() -> Affixes {
    let table = affixes::table();
    // (all of these are in the built-in table: a test makes this Eevee)
    let graded = EEVEE_AFFIXES.map(|(key, grade)| (table.by_key(key).unwrap().id, grade));
    Affixes::in_order(table.rarities[GIFTED].tier, graded.to_vec(), None)
}

#[cfg(test)]
mod tests;
