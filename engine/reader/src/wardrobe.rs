//! The wardrobe: the dressed Pokémon and the props the player owns, record 7 of our save block
//! (docs/SAVE_BLOCK.md "Record 7"; the layout: `src/mailboxes/IRONSAVE.json` "WardrobeRecord").
//!
//! The game only makes the record and saves it. This file knows its bytes: the app reads them from
//! the game's memory, changes them here and writes them back. What a player may do with them is
//! [`crate::dressing`]'s.
//!
//! - A Pokémon is known by its PID and its original trainer ([`Owner`]), so its outfit is found
//!   wherever it is, and after it evolves. Shedinja has both from the Ninjask it was shed by, and is
//!   another Pokémon all the same.
//! - A prop sits on our point for its slot, moved and tilted by its [`Place`]. The places were made
//!   on one sprite; on another (evolved, another form) the prop is back on the point ([`Outfit::on`]).
//! - A Pokémon has one everyday look, and may have one more for each other form of its species, its
//!   Mega's ([`Look`]). Each takes one of the 64 entries.
//! - The collection counts what the player owns, worn props too. Nothing is ever moved between
//!   two places: what is free = owned − [`worn`], so a prop can't be lost or doubled.

// Rust note: `include!` puts the generated file's text here; `#[allow]` because this module needs
// only part of what it has.
#[allow(dead_code)]
mod layout {
    include!("../../../src/mailboxes/IRONSAVE.rs");
}
use layout::{outfit_entry as entry, wardrobe_record};

use crate::bytes::{put16, put32, u16_at, u32_at};

/// Slots of an outfit: right ear, left ear, head, face, body, waist, right hand, left hand.
pub const SLOTS: usize = entry::PROPS_COUNT;
/// Bytes of an entry, and of the whole record.
pub(crate) const ENTRY: usize = entry::SIZE;
pub const BYTES: usize = wardrobe_record::SIZE;
/// How many looks there is room for.
pub const OUTFITS: usize = wardrobe_record::OUTFITS_COUNT;
/// The collection has a count for the props with an id below this.
pub const PROPS: usize = wardrobe_record::OWNED_COUNT;
/// The most the player can own of one prop.
pub const MOST_OWNED: u8 = layout::MOST_OWNED as u8;
/// A prop as a find is this + its id, past the Bag's items (`duo_engine_host::prop_finds`).
pub const PROP_ITEM: u16 = layout::PROP_ITEM as u16;
/// The furthest a prop can be moved from its point, each way, in sprite pixels.
pub const FURTHEST: i8 = 31;
/// The furthest it can be tilted, each way, in steps of 15 degrees.
pub const MOST_TILT: i8 = 3;

/// The record's bytes, as they are in the save.
pub type Wardrobe = [u8; BYTES];

const OUTFIT_BYTES: usize = OUTFITS * ENTRY;
const HIDDEN: u16 = 1 << 12;
const FORM_SHIFT: u32 = 11;

const SHEDINJA: u16 = 292;

/// Whose outfit it is.
///
/// Rust note: deriving `Ord` compares field by field, so owners can be sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Owner {
    pid: u32,
    trainer: u32,
    /// It is a Shedinja: the Ninjask with the same numbers is another Pokémon.
    shed: bool,
}

impl Owner {
    /// `trainer` = the original trainer's ID | secret ID << 16; `species` = what it is now (or was when
    /// it was dressed: evolving changes nothing here).
    pub fn new(pid: u32, trainer: u32, species: u16) -> Owner {
        Owner { pid, trainer, shed: species == SHEDINJA }
    }

    pub fn pid(self) -> u32 {
        self.pid
    }
}

/// A battle sprite: a species' form.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sprite {
    pub species: u16,
    pub form: u8,
}

impl Sprite {
    fn to_word(self) -> u16 {
        self.species | u16::from(self.form) << FORM_SHIFT
    }

    fn from_word(word: u16) -> Sprite {
        Sprite { species: word & ((1 << FORM_SHIFT) - 1), form: (word >> FORM_SHIFT) as u8 }
    }

    fn fits(self) -> bool {
        self.species >> FORM_SHIFT == 0 && self.form < 32
    }
}

/// Where a prop is in one view: sprite pixels from its point (y down), how far it is tilted
/// (steps of 15 degrees, clockwise), and whether it shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Place {
    pub x: i8,
    pub y: i8,
    pub tilt: i8,
    pub hidden: bool,
}

/// `value`'s low `bits` bits.
fn field(value: i8, bits: u32) -> u16 {
    // Rust note: `as u16` on a negative number keeps its low bits, which are its sign and value.
    value as u16 & ((1 << bits) - 1)
}

/// The signed number in the low `bits` bits of `word`.
fn signed(word: u16, bits: u32) -> i8 {
    // the shift left puts the field's sign where an i8 has its own; the shift back spreads it
    ((word << (8 - bits)) as u8 as i8) >> (8 - bits)
}

impl Place {
    fn to_word(self) -> u16 {
        field(self.x, 6)
            | field(self.y, 6) << 6
            | if self.hidden { HIDDEN } else { 0 }
            | field(self.tilt, 3) << 13
    }

    fn from_word(word: u16) -> Place {
        // (-32 and -4 fit the bits but are never written)
        let within = |value: i8, most: i8| value.clamp(-most, most);
        Place {
            x: within(signed(word, 6), FURTHEST),
            y: within(signed(word >> 6, 6), FURTHEST),
            tilt: within(signed(word >> 13, 3), MOST_TILT),
            hidden: word & HIDDEN != 0,
        }
    }

    fn fits(self) -> bool {
        self.x.unsigned_abs() <= FURTHEST as u8
            && self.y.unsigned_abs() <= FURTHEST as u8
            && self.tilt.unsigned_abs() <= MOST_TILT as u8
    }
}

/// A prop in a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Worn {
    /// Its id in src/dressup/props.json. One this build doesn't know is kept, and drawn as nothing.
    pub prop: u8,
    pub front: Place,
    pub back: Place,
}

/// What a Pokémon wears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outfit {
    /// The sprite the places were made on.
    pub sprite: Sprite,
    pub worn: [Option<Worn>; SLOTS],
}

impl Outfit {
    pub fn bare(sprite: Sprite) -> Outfit {
        Outfit { sprite, worn: [None; SLOTS] }
    }

    /// The outfit as it shows on `sprite`: places made on another sprite don't count there, but what
    /// is hidden stays hidden.
    pub fn on(&self, sprite: Sprite) -> Outfit {
        if self.sprite == sprite {
            return self.clone();
        }
        let at_the_point = |p: Place| Place { hidden: p.hidden, ..Place::default() };
        // Rust note: `map` on an array gives an array of the same length; the inner one is `Option`'s.
        let worn = self
            .worn
            .map(|slot| slot.map(|w| Worn { front: at_the_point(w.front), back: at_the_point(w.back), ..w }));
        Outfit { sprite, worn }
    }

    pub fn is_bare(&self) -> bool {
        self.worn.iter().all(Option::is_none)
    }

    /// How many of this prop are in it.
    pub fn count(&self, prop: u8) -> u16 {
        self.worn.iter().flatten().map(|w| u16::from(w.prop == prop)).sum()
    }

    fn decode(e: &[u8]) -> Outfit {
        let worn = std::array::from_fn(|slot| {
            let prop = e[entry::OFF_PROPS + slot].checked_sub(1)?;
            let place = |at: usize| Place::from_word(u16_at(e, at + 2 * slot));
            Some(Worn { prop, front: place(entry::OFF_FRONT), back: place(entry::OFF_BACK) })
        });
        Outfit { sprite: Sprite::from_word(u16_at(e, entry::OFF_SPRITE)), worn }
    }

    /// Into an entry, its owner and look aside; a free slot is 0.
    fn encode(&self, e: &mut [u8]) {
        put16(e, entry::OFF_SPRITE, self.sprite.to_word());
        for (slot, worn) in self.worn.iter().enumerate() {
            e[entry::OFF_PROPS + slot] = worn.map_or(0, |w| w.prop + 1);
            put16(e, entry::OFF_FRONT + 2 * slot, worn.map_or(0, |w| w.front.to_word()));
            put16(e, entry::OFF_BACK + 2 * slot, worn.map_or(0, |w| w.back.to_word()));
        }
    }

    fn can_be_kept(&self) -> bool {
        let fits = |w: &Worn| w.prop < u8::MAX && w.front.fits() && w.back.fits();
        // Rust note: `flatten` walks the slots that hold something.
        self.sprite.fits() && self.worn.iter().flatten().all(fits)
    }
}

/// Which of a Pokémon's looks an outfit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// What it wears, whatever it looks like.
    Everyday,
    /// What it wears in this form of its species, in place of the everyday look: its Mega's own, or
    /// Wash Rotom's when the everyday one was made on Heat Rotom.
    BattleForm(Sprite),
}

impl Look {
    fn of_entry(e: &[u8]) -> Look {
        if u16_at(e, entry::OFF_LOOK) == layout::LOOK_EVERYDAY {
            Look::Everyday
        } else {
            Look::BattleForm(Sprite::from_word(u16_at(e, entry::OFF_SPRITE)))
        }
    }
}

/// Why an outfit wasn't put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// All 64 entries are taken.
    Full,
    /// A place or a number the record has no room for.
    OutOfRange,
}

/// An everyday look without props is no look at all. (A battle form's can be bare: a Mega that
/// takes everything off.)
fn is_free(e: &[u8]) -> bool {
    e[entry::OFF_PROPS..][..SLOTS].iter().all(|&p| p == 0) && Look::of_entry(e) == Look::Everyday
}

fn owner_of(e: &[u8]) -> Owner {
    let sprite = Sprite::from_word(u16_at(e, entry::OFF_SPRITE));
    Owner::new(u32_at(e, entry::OFF_PID), u32_at(e, entry::OFF_TRAINER), sprite.species)
}

/// The record cut into its entries (Rust note: `as_chunks` gives whole arrays, `.0`, and what is left over).
fn entries(wardrobe: &Wardrobe) -> &[[u8; ENTRY]] {
    wardrobe[..OUTFIT_BYTES].as_chunks::<ENTRY>().0
}

fn entries_mut(wardrobe: &mut Wardrobe) -> &mut [[u8; ENTRY]] {
    wardrobe[..OUTFIT_BYTES].as_chunks_mut::<ENTRY>().0
}

/// Every look in the wardrobe, and whose it is.
pub fn looks(wardrobe: &Wardrobe) -> impl Iterator<Item = (Owner, Look, Outfit)> + '_ {
    // Rust note: `impl Iterator + '_` = some iterator that borrows from `wardrobe`.
    entries(wardrobe)
        .iter()
        .filter(|e| !is_free(*e))
        .map(|e| (owner_of(e), Look::of_entry(e), Outfit::decode(e)))
}

/// One look of `owner`, as it was put on; None = it hasn't got one.
pub fn find(wardrobe: &Wardrobe, owner: Owner, look: Look) -> Option<Outfit> {
    looks(wardrobe).find(|&(o, l, _)| (o, l) == (owner, look)).map(|(_, _, outfit)| outfit)
}

/// What `owner` shows while it looks like `sprite`: that form's own look, else its everyday one there.
pub fn shown(wardrobe: &Wardrobe, owner: Owner, sprite: Sprite) -> Option<Outfit> {
    find(wardrobe, owner, Look::BattleForm(sprite))
        .or_else(|| Some(find(wardrobe, owner, Look::Everyday)?.on(sprite)))
}

/// Whether one more look fits.
pub fn has_room(wardrobe: &Wardrobe) -> bool {
    entries(wardrobe).iter().any(|e| is_free(e))
}

/// `owner`'s look becomes this outfit. An everyday one without props goes, and its entry is free; a
/// battle form's stays ([`remove`] takes it away). The collection isn't asked: [`crate::dressing`] does.
pub fn put(wardrobe: &mut Wardrobe, owner: Owner, look: Look, outfit: &Outfit) -> Result<(), Refused> {
    let of_that_form = look == Look::Everyday || look == Look::BattleForm(outfit.sprite);
    if !outfit.can_be_kept() || !of_that_form {
        return Err(Refused::OutOfRange);
    }
    if look == Look::Everyday && outfit.is_bare() {
        remove(wardrobe, |o, l| (o, l) == (owner, look));
        return Ok(());
    }
    let is_it = |e: &[u8; ENTRY]| !is_free(e) && (owner_of(e), Look::of_entry(e)) == (owner, look);
    let all = entries(wardrobe);
    let n =
        all.iter().position(is_it).or_else(|| all.iter().position(|e| is_free(e))).ok_or(Refused::Full)?;
    let e = &mut entries_mut(wardrobe)[n];
    e.fill(0);
    put32(e, entry::OFF_PID, owner.pid);
    put32(e, entry::OFF_TRAINER, owner.trainer);
    let kind = if look == Look::Everyday { layout::LOOK_EVERYDAY } else { layout::LOOK_BATTLE_FORM };
    put16(e, entry::OFF_LOOK, kind);
    outfit.encode(e);
    Ok(())
}

/// Takes the looks `which` picks out of the wardrobe; how many. Their props are free again.
pub fn remove(wardrobe: &mut Wardrobe, which: impl Fn(Owner, Look) -> bool) -> usize {
    let mut gone = 0;
    for e in entries_mut(wardrobe) {
        if !is_free(e) && which(owner_of(e), Look::of_entry(e)) {
            e.fill(0);
            gone += 1;
        }
    }
    gone
}

/// How many of this prop the player owns, worn ones too.
pub fn owned(wardrobe: &Wardrobe, prop: u8) -> u8 {
    if usize::from(prop) < PROPS { wardrobe[wardrobe_record::OFF_OWNED + usize::from(prop)] } else { 0 }
}

/// `count` more of a prop for the player; how many were taken (at most [`MOST_OWNED`] fit). The game's
/// own `DuoProps_Give` (src/code/include/props_collection.h) does the same.
pub fn give(wardrobe: &mut Wardrobe, prop: u8, count: u8) -> u8 {
    if usize::from(prop) >= PROPS {
        return 0;
    }
    let owned = &mut wardrobe[wardrobe_record::OFF_OWNED + usize::from(prop)];
    let more = count.min(MOST_OWNED.saturating_sub(*owned));
    *owned += more;
    more
}

/// Every Pokémon with a look in the wardrobe, once each.
pub fn owners(wardrobe: &Wardrobe) -> Vec<Owner> {
    let mut owners: Vec<Owner> = Vec::new();
    for (owner, _, _) in looks(wardrobe) {
        if !owners.contains(&owner) {
            owners.push(owner);
        }
    }
    owners
}

/// How many of each prop, by id, the Pokémon wear, `except` aside. A Pokémon never shows two looks at
/// once, so a prop in two of its looks is one prop. (Once over the entries: a screen asks for every prop.)
pub fn worn(wardrobe: &Wardrobe, except: Option<Owner>) -> [u16; 256] {
    let mut looks: Vec<(Owner, &[u8])> = entries(wardrobe)
        .iter()
        .filter(|e| !is_free(*e))
        .map(|e| (owner_of(e), &e[entry::OFF_PROPS..][..SLOTS]))
        .filter(|(owner, _)| Some(*owner) != except)
        .collect();
    looks.sort_unstable_by_key(|(owner, _)| *owner);
    let mut all = [0; 256];
    // Rust note: `chunk_by` cuts the sorted list where the owner changes.
    for pokemon in looks.chunk_by(|a, b| a.0 == b.0) {
        let mut most = [0; 256];
        for (_, props) in pokemon {
            for prop in props.iter().filter_map(|p| p.checked_sub(1)) {
                let here = props.iter().filter(|&&p| p == prop + 1).count() as u16;
                most[usize::from(prop)] = here.max(most[usize::from(prop)]);
            }
        }
        for (sum, one) in all.iter_mut().zip(most) {
            *sum += one;
        }
    }
    all
}

/// `owner`'s entries as they are, to put back later ([`restore`]).
pub(crate) fn snapshot(wardrobe: &Wardrobe, owner: Owner) -> Vec<[u8; ENTRY]> {
    entries(wardrobe).iter().filter(|e| !is_free(*e) && owner_of(*e) == owner).copied().collect()
}

/// `owner`'s entries become these; false when there is no room for them (nothing is changed).
pub(crate) fn restore(wardrobe: &mut Wardrobe, owner: Owner, kept: &[[u8; ENTRY]]) -> bool {
    let theirs = snapshot(wardrobe, owner).len();
    if entries(wardrobe).iter().filter(|e| is_free(*e)).count() + theirs < kept.len() {
        return false;
    }
    remove(wardrobe, |o, _| o == owner);
    let free = entries_mut(wardrobe).iter_mut().filter(|e| is_free(*e));
    for (to, from) in free.zip(kept) {
        *to = *from;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIKACHU: Sprite = Sprite { species: 25, form: 0 };
    const RAICHU: Sprite = Sprite { species: 26, form: 0 };
    const LUCARIO: Sprite = Sprite { species: 448, form: 0 };
    const MEGA: Sprite = Sprite { species: 448, form: 1 };

    fn owner(pid: u32) -> Owner {
        Owner::new(pid, 0xBEEF_1234, 25)
    }

    fn at(x: i8, y: i8) -> Place {
        Place { x, y, ..Place::default() }
    }

    fn hat_on(sprite: Sprite, prop: u8, front: Place, back: Place) -> Outfit {
        let mut outfit = Outfit::bare(sprite);
        outfit.worn[2] = Some(Worn { prop, front, back });
        outfit
    }

    fn hat(prop: u8, front: Place, back: Place) -> Outfit {
        hat_on(PIKACHU, prop, front, back)
    }

    fn wear(w: &mut Wardrobe, pid: u32, outfit: &Outfit) -> Result<(), Refused> {
        put(w, owner(pid), Look::Everyday, outfit)
    }

    fn everyday(w: &Wardrobe, pid: u32) -> Option<Outfit> {
        find(w, owner(pid), Look::Everyday)
    }

    #[test]
    fn every_place_comes_out_as_it_went_in() {
        for x in -FURTHEST..=FURTHEST {
            for y in -FURTHEST..=FURTHEST {
                for tilt in -MOST_TILT..=MOST_TILT {
                    for hidden in [false, true] {
                        let place = Place { x, y, tilt, hidden };
                        assert_eq!(Place::from_word(place.to_word()), place);
                    }
                }
            }
        }
    }

    #[test]
    fn any_bits_are_a_place_that_can_be_kept() {
        assert!((0..=u16::MAX).all(|word| Place::from_word(word).fits()));
    }

    #[test]
    fn an_outfit_goes_in_and_comes_out() {
        let mut w = [0; BYTES];
        assert_eq!(everyday(&w, 0), None, "an empty wardrobe has no one, not even PID 0");
        let places =
            [at(FURTHEST, -FURTHEST), at(-1, 1), Place { x: 5, y: -9, tilt: -3, hidden: true }, at(0, 0)];
        let worn = std::array::from_fn(|k| {
            (k != 3).then(|| Worn { prop: 30 * k as u8, front: places[k % 4], back: places[(k + 1) % 4] })
        });
        let all = Outfit { sprite: Sprite { species: 2047, form: 31 }, worn };
        wear(&mut w, 0, &all).unwrap();
        wear(&mut w, 7, &hat(4, at(1, 2), at(3, 4))).unwrap();
        assert_eq!(everyday(&w, 0), Some(all));
        assert_eq!(everyday(&w, 7), Some(hat(4, at(1, 2), at(3, 4))));
        assert_eq!(find(&w, Owner::new(7, 1, 25), Look::Everyday), None, "another trainer's");
    }

    /// The bytes themselves: tests/test_save_block.py reads the same ones.
    #[test]
    fn the_layout_is_fixed() {
        let mut w = [0; BYTES];
        let mega = Sprite { species: 6, form: 2 };
        let front = Place { tilt: -2, ..at(-3, 5) };
        let back = Place { hidden: true, tilt: 3, ..at(1, -1) };
        let whose = Owner::new(0x0102_0304, 0x0506_0708, 6);
        put(&mut w, whose, Look::BattleForm(mega), &hat_on(mega, 41, front, back)).unwrap();
        give(&mut w, 41, 2);
        let mut expected = [0; ENTRY];
        expected[..12].copy_from_slice(&[4, 3, 2, 1, 8, 7, 6, 5, 0x06, 0x10, 1, 0]);
        expected[0x0C + 2] = 42;
        expected[0x14 + 4..][..2].copy_from_slice(&[0x7D, 0xC1]);
        expected[0x24 + 4..][..2].copy_from_slice(&[0xC1, 0x7F]);
        assert_eq!(w[..ENTRY], expected);
        assert_eq!(w[0xD04 + 41], 2);
        assert_eq!((OUTFITS, ENTRY, PROPS, BYTES), (64, 52, 128, 0xD84));
    }

    #[test]
    fn dressing_again_replaces_and_undressing_frees_the_place() {
        let mut w = [0; BYTES];
        wear(&mut w, 1, &hat(4, at(1, 1), at(0, 0))).unwrap();
        wear(&mut w, 2, &hat(5, at(0, 0), at(0, 0))).unwrap();
        wear(&mut w, 1, &hat(9, at(2, 2), at(0, 0))).unwrap();
        assert_eq!(everyday(&w, 1), Some(hat(9, at(2, 2), at(0, 0))));
        wear(&mut w, 1, &Outfit::bare(PIKACHU)).unwrap();
        assert_eq!(everyday(&w, 1), None);
        assert_eq!(w[..ENTRY], [0; ENTRY], "nothing of it is left");
        assert!(everyday(&w, 2).is_some());
    }

    #[test]
    fn the_65th_is_refused_until_one_is_undressed() {
        let mut w = [0; BYTES];
        give(&mut w, 1, 99);
        let outfit = hat(1, at(0, 0), at(0, 0));
        for pid in 0..OUTFITS as u32 {
            assert!(has_room(&w));
            wear(&mut w, pid, &outfit).unwrap();
        }
        let full = w;
        assert!(!has_room(&w));
        assert_eq!(wear(&mut w, 64, &outfit), Err(Refused::Full));
        assert_eq!(wear(&mut w, 64, &Outfit::bare(PIKACHU)), Ok(()), "it wears nothing already");
        assert_eq!(w, full, "the collection behind the last entry too");
        wear(&mut w, 10, &hat(2, at(0, 0), at(0, 0))).unwrap();
        wear(&mut w, 20, &Outfit::bare(PIKACHU)).unwrap();
        wear(&mut w, 64, &outfit).unwrap();
        assert_eq!(everyday(&w, 64), Some(outfit));
    }

    #[test]
    fn what_the_record_cannot_hold_is_refused() {
        let mut w = [0; BYTES];
        for bad in [
            hat(1, at(32, 0), at(0, 0)),
            hat(1, at(0, 0), at(0, -32)),
            hat(1, at(-128, 0), at(0, 0)),
            hat(1, Place { tilt: 4, ..at(0, 0) }, at(0, 0)),
            hat(255, at(0, 0), at(0, 0)),
            hat_on(Sprite { species: 2048, form: 0 }, 1, at(0, 0), at(0, 0)),
            hat_on(Sprite { species: 1, form: 32 }, 1, at(0, 0), at(0, 0)),
        ] {
            assert_eq!(wear(&mut w, 1, &bad), Err(Refused::OutOfRange));
        }
        let of_another_form = put(&mut w, owner(1), Look::BattleForm(MEGA), &hat(1, at(0, 0), at(0, 0)));
        assert_eq!(of_another_form, Err(Refused::OutOfRange));
        assert_eq!(w, [0; BYTES]);
    }

    #[test]
    fn on_another_sprite_a_prop_is_back_on_its_point_and_stays_hidden() {
        let moved = hat(4, Place { tilt: 2, ..at(9, -9) }, Place { hidden: true, ..at(3, 3) });
        assert_eq!(moved.on(PIKACHU), moved);
        let evolved = moved.on(RAICHU);
        assert_eq!(evolved, hat_on(RAICHU, 4, at(0, 0), Place { hidden: true, ..at(0, 0) }));
    }

    #[test]
    fn a_battle_form_shows_its_own_look_and_may_be_bare() {
        let mut w = [0; BYTES];
        let whose = owner(3);
        let hat = hat_on(LUCARIO, 4, at(5, 5), at(0, 0));
        put(&mut w, whose, Look::Everyday, &hat).unwrap();
        assert_eq!(shown(&w, whose, MEGA), Some(hat.on(MEGA)), "none of its own: the everyday one, unmoved");
        let own = hat_on(MEGA, 9, at(1, 1), at(0, 0));
        put(&mut w, whose, Look::BattleForm(MEGA), &own).unwrap();
        assert_eq!(shown(&w, whose, MEGA), Some(own));
        assert_eq!(shown(&w, whose, LUCARIO), Some(hat.clone()), "as the player put it");
        put(&mut w, whose, Look::BattleForm(MEGA), &Outfit::bare(MEGA)).unwrap();
        assert_eq!(shown(&w, whose, MEGA), Some(Outfit::bare(MEGA)));
        assert_eq!(remove(&mut w, |_, look| look == Look::BattleForm(MEGA)), 1);
        assert_eq!(shown(&w, whose, MEGA), Some(hat.on(MEGA)));
    }

    #[test]
    fn a_prop_in_two_looks_of_one_pokemon_is_one_prop() {
        let mut w = [0; BYTES];
        let hat = hat_on(LUCARIO, 4, at(0, 0), at(0, 0));
        put(&mut w, owner(1), Look::Everyday, &hat).unwrap();
        put(&mut w, owner(1), Look::BattleForm(MEGA), &hat.on(MEGA)).unwrap();
        put(&mut w, owner(2), Look::Everyday, &hat).unwrap();
        assert_eq!((worn(&w, None)[4], worn(&w, Some(owner(1)))[4]), (2, 1));
        let mut both_ears = Outfit::bare(LUCARIO);
        both_ears.worn[0] = hat.worn[2];
        both_ears.worn[1] = hat.worn[2];
        put(&mut w, owner(2), Look::Everyday, &both_ears).unwrap();
        assert_eq!(worn(&w, None)[4], 3);
    }

    #[test]
    fn shedinja_is_another_pokemon_than_ninjask() {
        let mut w = [0; BYTES];
        let (ninjask, shedinja) = (Owner::new(5, 6, 291), Owner::new(5, 6, SHEDINJA));
        assert_eq!(ninjask, Owner::new(5, 6, 290), "Nincada and what it becomes are one");
        let (on_it, on_shell) = (Sprite { species: 291, form: 0 }, Sprite { species: SHEDINJA, form: 0 });
        let hat = hat_on(on_it, 4, at(5, 5), at(0, 0));
        put(&mut w, ninjask, Look::Everyday, &hat).unwrap();
        assert_eq!(shown(&w, shedinja, on_shell), None);
        put(&mut w, shedinja, Look::Everyday, &hat_on(on_shell, 4, at(1, 1), at(0, 0))).unwrap();
        assert_eq!(shown(&w, ninjask, on_it), Some(hat));
        assert_eq!((owners(&w).len(), worn(&w, None)[4]), (2, 2));
    }

    #[test]
    fn the_collection_stops_at_99_and_at_its_last_prop() {
        let mut w = [0; BYTES];
        assert_eq!((give(&mut w, 0, 98), give(&mut w, 0, 5), give(&mut w, 0, 5)), (98, 1, 0));
        assert_eq!((give(&mut w, 127, 1), give(&mut w, 128, 1), give(&mut w, 255, 1)), (1, 0, 0));
        assert_eq!((owned(&w, 0), owned(&w, 127), owned(&w, 128), owned(&w, 255)), (99, 1, 0, 0));
        assert_eq!(looks(&w).count(), 0, "no entry was touched");
    }
}
