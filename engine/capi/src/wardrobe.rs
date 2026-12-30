//! The dressed Pokémon and the props the player owns, for the app: the rules of
//! `duo_reader::wardrobe` (what is kept) and `duo_reader::dressing` (what the player may do) over the
//! save's wardrobe, whose bytes the app reads from the game's memory (IRONSAVE `wardrobe`) and writes
//! back after a change (docs/DRESS_UP.md "The dressing room's rules").
//!
//! ```c
//! DuoOutfit outfit;
//! if (duo_outfit_find(wardrobe, sizeof wardrobe, &who, &outfit) == 1) …   // what to draw
//!
//! DuoDressing* visit = duo_dressing_new(&who);                              // the room opens
//! DuoDressChange hat = {.what = DUO_DRESS_PUT_ON, .slot = -1, .prop = 59};
//! if (duo_dressing_change(visit, wardrobe, sizeof wardrobe, &body, &hat) == DUO_DRESS_DONE) …   // write it back
//! duo_dressing_free(visit);
//! ```

use std::ffi::c_int;

use duo_reader::dressing::{self, Body, Change, No, Shelf, Visit};
use duo_reader::memory::GameMemory;
use duo_reader::save::SaveInRam;
use duo_reader::wardrobe::{self, BYTES, Look, Outfit, Owner, Place, Refused, SLOTS, Sprite, Wardrobe, Worn};

use crate::pocket::DuoPocket;
use crate::reader::DuoGameMemory;

/// The Pokémon asked about, and the sprite it has now.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoOutfitWho {
    pub pid: u32,
    /// Its original trainer's ID | secret ID << 16.
    pub trainer: u32,
    pub species: u16,
    pub form: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoOutfitPlace {
    pub x: i8,
    pub y: i8,
    pub hidden: u8,
    /// Steps of 15 degrees, clockwise.
    pub tilt: i8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoWorn {
    /// 0 = nothing in this slot.
    pub on: u8,
    pub prop: u8,
    pub front: DuoOutfitPlace,
    pub back: DuoOutfitPlace,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoOutfit {
    pub worn: [DuoWorn; SLOTS],
}

/// The Pokémon in the dressing room (`dressing::Body`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DuoDressBody {
    /// As it is now, in the party.
    pub who: DuoOutfitWho,
    /// The form being dressed: `who`'s, or one it takes in battle.
    pub form: u8,
    pub egg: u8,
    /// `props` bytes, by prop id: the slots it has a place in on that form, bit n = slot n.
    pub fits: *const u8,
    pub props: usize,
}

/// What the room shows of the Pokémon (`dressing::RoomView`); the answers are DUO_DRESS_*.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoDressView {
    pub outfit: DuoOutfit,
    pub places: u8,
    pub unseen: u8,
    pub own_look: u8,
    pub owns_nothing: u8,
    pub closed: c_int,
}

/// One prop of the collection for this Pokémon (`dressing::PropLine`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoDressProp {
    pub owned: u8,
    pub spare: u8,
    pub places: u8,
    pub worn: u8,
    pub no: c_int,
}

/// What the player does: `what` is a DUO_DRESS_PUT_ON …, the rest as it needs.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DuoDressChange {
    pub what: c_int,
    pub slot: c_int,
    pub prop: c_int,
    pub back: c_int,
    pub x: c_int,
    pub y: c_int,
    pub steps: c_int,
    pub hidden: c_int,
    pub to: c_int,
}

/// One Pokémon's stay in the room: what Undo can take back (`dressing::Visit`). The app holds it as a
/// pointer.
pub struct DuoDressing(Visit);

const DONE: c_int = 1;
const FULL: c_int = 0;
const BAD: c_int = -1;

/// The answers and the changes by number: duo_engine.h's DUO_DRESS_* (a test compares them).
mod n {
    use std::ffi::c_int;

    pub const DONE: c_int = 0;
    pub const EGG: c_int = 1;
    pub const NO_PLACE: c_int = 2;
    pub const NOT_OWNED: c_int = 3;
    pub const ALL_WORN: c_int = 4;
    pub const NOTHING_THERE: c_int = 5;
    pub const FULL: c_int = 6;

    pub const PUT_ON: c_int = 0;
    pub const TAKE_OFF: c_int = 1;
    pub const MOVE: c_int = 2;
    pub const TILT: c_int = 3;
    pub const HIDE: c_int = 4;
    pub const LIKE_EVERYDAY: c_int = 5;
    pub const MOVE_OVER: c_int = 6;
}

/// DUO_DRESS_DONE, or why not.
fn answer(no: Option<No>) -> c_int {
    match no {
        None => n::DONE,
        Some(No::Egg) => n::EGG,
        Some(No::NoPlace) => n::NO_PLACE,
        Some(No::NotOwned) => n::NOT_OWNED,
        Some(No::AllWorn) => n::ALL_WORN,
        Some(No::NothingThere) => n::NOTHING_THERE,
        Some(No::Full) => n::FULL,
        Some(No::OutOfRange) => BAD,
    }
}

impl DuoOutfitWho {
    fn owner(&self) -> Owner {
        Owner::new(self.pid, self.trainer, self.species)
    }

    fn sprite(&self) -> Sprite {
        Sprite { species: self.species, form: self.form }
    }
}

impl DuoDressBody {
    /// # Safety
    /// `fits` is null (then nothing fits) or `props` bytes that stay readable for `'a`.
    unsafe fn body<'a>(&self) -> Body<'a> {
        let fits = if self.fits.is_null() {
            &[]
        } else {
            // SAFETY: not null, and `props` readable bytes as the caller promises.
            unsafe { std::slice::from_raw_parts(self.fits, self.props) }
        };
        let now = self.who.sprite();
        Body {
            owner: self.who.owner(),
            now,
            sprite: Sprite { form: self.form, ..now },
            egg: self.egg != 0,
            fits,
        }
    }
}

// Rust note: `From` gives a type its conversion from another; `.into()` then does it.
impl From<Place> for DuoOutfitPlace {
    fn from(p: Place) -> Self {
        DuoOutfitPlace { x: p.x, y: p.y, hidden: p.hidden.into(), tilt: p.tilt }
    }
}

impl From<DuoOutfitPlace> for Place {
    fn from(p: DuoOutfitPlace) -> Self {
        Place { x: p.x, y: p.y, hidden: p.hidden != 0, tilt: p.tilt }
    }
}

impl From<&Outfit> for DuoOutfit {
    fn from(outfit: &Outfit) -> Self {
        let worn = outfit.worn.map(|slot| {
            slot.map_or_else(DuoWorn::default, |w| DuoWorn {
                on: 1,
                prop: w.prop,
                front: w.front.into(),
                back: w.back.into(),
            })
        });
        DuoOutfit { worn }
    }
}

/// The wardrobe at `at`; None = null, or another build's (its length).
///
/// # Safety
/// `at` is null or `len` bytes that stay readable for `'a`, and nothing writes them meanwhile.
unsafe fn wardrobe_at<'a>(at: *const u8, len: usize) -> Option<&'a Wardrobe> {
    // SAFETY: not null, and `len` (= BYTES) readable bytes; an array of bytes needs no alignment.
    (!at.is_null() && len == BYTES).then(|| unsafe { &*at.cast::<Wardrobe>() })
}

/// The same to change.
///
/// # Safety
/// `at` is null or `len` bytes that stay writable for `'a`, and nothing else uses them meanwhile.
unsafe fn wardrobe_mut<'a>(at: *mut u8, len: usize) -> Option<&'a mut Wardrobe> {
    // SAFETY: as above, and the caller promises that they are ours alone.
    (!at.is_null() && len == BYTES).then(|| unsafe { &mut *at.cast::<Wardrobe>() })
}

/// What the Pokémon wears, as it shows on the sprite it has now. 1 = `out` is filled, 0 = nothing
/// (`out` untouched), -1 = bad arguments.
///
/// # Safety
/// `wardrobe` is null or `len` readable bytes; `who` is null or readable; `out` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_outfit_find(
    wardrobe: *const u8,
    len: usize,
    who: *const DuoOutfitWho,
    out: *mut DuoOutfit,
) -> c_int {
    // SAFETY: null, or readable as the caller promises.
    let (wardrobe, who) = unsafe { (wardrobe_at(wardrobe, len), who.as_ref()) };
    let (Some(wardrobe), Some(who), false) = (wardrobe, who, out.is_null()) else { return BAD };
    let Some(outfit) = wardrobe::shown(wardrobe, who.owner(), who.sprite()) else { return 0 };
    // SAFETY: not null; the caller promises it is writable.
    unsafe { out.write((&outfit).into()) };
    1
}

/// The Pokémon's everyday look becomes `outfit` (nothing on: undressed), its places made on the sprite
/// it has now, whatever the player owns: for tests, and for an outfit that comes from elsewhere. The
/// dressing room goes through `duo_dressing_change`. DUO_OUTFIT_DONE, DUO_OUTFIT_FULL (64 looks are
/// kept) or -1 = bad arguments (a place too far, a number out of range); `wardrobe` is changed only
/// when done.
///
/// # Safety
/// `wardrobe` is null or `len` writable bytes; `who` and `outfit` are null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_outfit_put(
    wardrobe: *mut u8,
    len: usize,
    who: *const DuoOutfitWho,
    outfit: *const DuoOutfit,
) -> c_int {
    // SAFETY: null, or readable (the wardrobe: writable, and ours during the call) as the caller promises.
    let (wardrobe, who, outfit) = unsafe { (wardrobe_mut(wardrobe, len), who.as_ref(), outfit.as_ref()) };
    let (Some(wardrobe), Some(who), Some(outfit)) = (wardrobe, who, outfit) else { return BAD };
    let worn = outfit
        .worn
        .map(|w| (w.on != 0).then(|| Worn { prop: w.prop, front: w.front.into(), back: w.back.into() }));
    match wardrobe::put(wardrobe, who.owner(), Look::Everyday, &Outfit { sprite: who.sprite(), worn }) {
        Ok(()) => DONE,
        Err(Refused::Full) => FULL,
        Err(Refused::OutOfRange) => BAD,
    }
}

/// `count` more of a prop for the player: how many were taken (99 of one prop at most; 0 for an id the
/// collection has no count for), -1 = bad arguments.
///
/// # Safety
/// `wardrobe` is null or `len` writable bytes that nothing else uses during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_props_give(wardrobe: *mut u8, len: usize, prop: c_int, count: c_int) -> c_int {
    // SAFETY: as the caller promises.
    let wardrobe = unsafe { wardrobe_mut(wardrobe, len) };
    let (Some(wardrobe), Ok(prop), Ok(count)) = (wardrobe, u8::try_from(prop), u8::try_from(count)) else {
        return BAD;
    };
    wardrobe::give(wardrobe, prop, count).into()
}

/// A stay of this Pokémon in the dressing room begins: nothing to undo yet. `duo_dressing_free` ends it.
/// Null when `who` is.
///
/// # Safety
/// `who` is null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_new(who: *const DuoOutfitWho) -> *mut DuoDressing {
    // SAFETY: null, or readable as the caller promises.
    let Some(who) = (unsafe { who.as_ref() }) else { return std::ptr::null_mut() };
    // Rust note: `into_raw` gives the value away as a plain pointer; `from_raw` below takes it back.
    Box::into_raw(Box::new(DuoDressing(Visit::new(who.owner()))))
}

/// # Safety
/// `visit` is null or from `duo_dressing_new`, and isn't used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_free(visit: *mut DuoDressing) {
    if !visit.is_null() {
        // SAFETY: from `Box::into_raw` in duo_dressing_new, freed once as the caller promises.
        drop(unsafe { Box::from_raw(visit) });
    }
}

fn change_of(c: &DuoDressChange) -> Option<Change> {
    let view = if c.back == 0 { dressing::View::Front } else { dressing::View::Back };
    let slot = usize::try_from(c.slot).ok().filter(|&slot| slot < SLOTS);
    Some(match c.what {
        n::PUT_ON => {
            // (-1: the room chooses the slot)
            if slot.is_none() && c.slot != -1 {
                return None;
            }
            Change::PutOn { prop: u8::try_from(c.prop).ok()?, slot }
        }
        n::TAKE_OFF => Change::TakeOff { slot: slot? },
        n::MOVE => Change::Move { slot: slot?, view, x: c.x, y: c.y },
        n::TILT => Change::Tilt { slot: slot?, view, steps: c.steps },
        n::HIDE => Change::Hide { slot: slot?, view, hidden: c.hidden != 0 },
        n::LIKE_EVERYDAY => Change::LikeEveryday,
        n::MOVE_OVER => Change::MoveOver { from: slot?, to: usize::try_from(c.to).ok()? },
        _ => return None,
    })
}

/// One change: DUO_DRESS_DONE, or why not (nothing is changed then).
///
/// # Safety
/// `visit` is null or from `duo_dressing_new`; `wardrobe` is null or `len` writable bytes that nothing
/// else uses during the call; `body` (and its `fits`) and `change` are null or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_change(
    visit: *mut DuoDressing,
    wardrobe: *mut u8,
    len: usize,
    body: *const DuoDressBody,
    change: *const DuoDressChange,
) -> c_int {
    // SAFETY: null, or as the caller promises.
    let (visit, wardrobe, body, change) =
        unsafe { (visit.as_mut(), wardrobe_mut(wardrobe, len), body.as_ref(), change.as_ref()) };
    let (Some(visit), Some(wardrobe), Some(body), Some(change)) =
        (visit, wardrobe, body, change.and_then(change_of))
    else {
        return BAD;
    };
    // SAFETY: `fits` is readable during the call, as the caller promises.
    let body = unsafe { body.body() };
    answer(visit.0.change(wardrobe, &body, change).err())
}

/// The finger or the stick was let go: the next move is a change of its own for Undo.
///
/// # Safety
/// `visit` is null or from `duo_dressing_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_let_go(visit: *mut DuoDressing) {
    // SAFETY: null, or as the caller promises.
    if let Some(visit) = unsafe { visit.as_mut() } {
        visit.0.let_go();
    }
}

/// 1 = there is something to undo.
///
/// # Safety
/// `visit` is null or from `duo_dressing_new`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_can_undo(visit: *const DuoDressing) -> c_int {
    // SAFETY: null, or as the caller promises.
    unsafe { visit.as_ref() }.is_some_and(|visit| visit.0.can_undo()).into()
}

/// Takes back the newest change: the form it was made on, or -1 = there was none to take back (or bad
/// arguments).
///
/// # Safety
/// `visit` is null or from `duo_dressing_new`; `wardrobe` is null or `len` writable bytes that nothing
/// else uses during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_undo(visit: *mut DuoDressing, wardrobe: *mut u8, len: usize) -> c_int {
    // SAFETY: null, or as the caller promises.
    let (visit, wardrobe) = unsafe { (visit.as_mut(), wardrobe_mut(wardrobe, len)) };
    let (Some(visit), Some(wardrobe)) = (visit, wardrobe) else { return BAD };
    visit.0.undo(wardrobe).map_or(BAD, c_int::from)
}

/// What the room shows of the Pokémon: 1 = `out` is filled, -1 = bad arguments.
///
/// # Safety
/// `wardrobe` is null or `len` readable bytes; `body` (and its `fits`) is null or readable; `out` is
/// null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_view(
    wardrobe: *const u8,
    len: usize,
    body: *const DuoDressBody,
    out: *mut DuoDressView,
) -> c_int {
    // SAFETY: null, or readable as the caller promises.
    let (wardrobe, body) = unsafe { (wardrobe_at(wardrobe, len), body.as_ref()) };
    let (Some(wardrobe), Some(body), false) = (wardrobe, body, out.is_null()) else { return BAD };
    // SAFETY: `fits` is readable during the call, as the caller promises.
    let view = dressing::view(wardrobe, &unsafe { body.body() });
    let shown = DuoDressView {
        outfit: (&view.outfit).into(),
        places: view.places,
        unseen: view.unseen,
        own_look: view.own_look.into(),
        owns_nothing: view.owns_nothing.into(),
        closed: answer(view.closed),
    };
    // SAFETY: not null; the caller promises it is writable.
    unsafe { out.write(shown) };
    1
}

/// The first `count` props of the collection for this Pokémon, by id: how many were filled, -1 = bad
/// arguments.
///
/// # Safety
/// `wardrobe` is null or `len` readable bytes; `body` (and its `fits`) is null or readable; `out` is
/// null or room for `count`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_props(
    wardrobe: *const u8,
    len: usize,
    body: *const DuoDressBody,
    out: *mut DuoDressProp,
    count: usize,
) -> c_int {
    // SAFETY: null, or readable as the caller promises.
    let (wardrobe, body) = unsafe { (wardrobe_at(wardrobe, len), body.as_ref()) };
    let (Some(wardrobe), Some(body), false) = (wardrobe, body, out.is_null()) else { return BAD };
    // SAFETY: `fits` is readable during the call, as the caller promises.
    let body = unsafe { body.body() };
    let filled = wardrobe::PROPS.min(count) as u8; // (PROPS is 128)
    let shelf = Shelf::new(wardrobe, &body);
    for prop in 0..filled {
        let line = shelf.line(prop);
        let line = DuoDressProp {
            owned: line.owned,
            spare: line.spare,
            places: line.places,
            worn: line.worn,
            no: answer(line.no),
        };
        // SAFETY: `prop` < `count`, and the caller promises room for that many.
        unsafe { out.add(usize::from(prop)).write(line) };
    }
    filled.into()
}

/// The party as it is now: those that evolved since they were dressed have their props on the new
/// body, or back in the collection (`dressing::evolved`). How many that was, -1 = bad arguments.
///
/// # Safety
/// `wardrobe` is null or `len` writable bytes that nothing else uses during the call; `party` is null or
/// `count` readable bodies, each with its `fits`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_evolved(
    wardrobe: *mut u8,
    len: usize,
    party: *const DuoDressBody,
    count: usize,
) -> c_int {
    // SAFETY: as the caller promises.
    let Some(wardrobe) = (unsafe { wardrobe_mut(wardrobe, len) }) else { return BAD };
    if party.is_null() {
        return BAD;
    }
    // SAFETY: not null, and `count` readable ones with their `fits`, as the caller promises.
    let party: Vec<Body> =
        unsafe { std::slice::from_raw_parts(party, count).iter().map(|b| b.body()).collect() };
    c_int::try_from(dressing::evolved(wardrobe, &party)).unwrap_or(c_int::MAX)
}

/// The props of Pokémon that are gone are the player's again (`dressing::give_back`): those neither in
/// the save data in memory, whose party is at `party`, nor in the Pocket's store. How many Pokémon that
/// was; -1 = it can't be told now (nothing is changed): a place where one can be wasn't read whole, the
/// store not the save's own (`PocketLink::everyone`), or bad arguments. `pocket_on` = the game has the
/// Pocket Dimension.
///
/// # Safety
/// `wardrobe` is null or `len` writable bytes that nothing else uses during the call; `mem` is null or
/// its `read` is safe to call with its `user`; `pocket` is null or an open handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_dressing_give_back(
    wardrobe: *mut u8,
    len: usize,
    mem: *const DuoGameMemory,
    party: u32,
    pocket: *const DuoPocket,
    pocket_on: c_int,
) -> c_int {
    // SAFETY: null, or as the caller promises.
    let (wardrobe, mem, pocket) = unsafe { (wardrobe_mut(wardrobe, len), mem.as_ref(), pocket.as_ref()) };
    let (Some(wardrobe), Some(mem), Some(pocket)) = (wardrobe, mem, pocket) else { return BAD };
    let mut save = vec![0; SaveInRam::BYTES];
    if !SaveInRam::from_party(party).is_some_and(|at| mem.read(at.base, &mut save)) {
        return BAD;
    }
    pocket
        .link
        .everyone(mem, &pocket.keeper, pocket_on != 0)
        .and_then(|stored| dressing::give_back(wardrobe, &save, &stored))
        .map_or(BAD, |gone| c_int::try_from(gone).unwrap_or(c_int::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHO: DuoOutfitWho = DuoOutfitWho { pid: 5, trainer: 6, species: 25, form: 0 };
    /// Prop 0 goes on the head.
    const FITS: [u8; 1] = [1 << 2];

    fn body() -> DuoDressBody {
        DuoDressBody { who: WHO, form: 0, egg: 0, fits: FITS.as_ptr(), props: FITS.len() }
    }

    fn put_on(prop: c_int) -> DuoDressChange {
        DuoDressChange { what: n::PUT_ON, prop, slot: -1, ..Default::default() }
    }

    #[test]
    fn dressed_and_found_again_through_the_c_api() {
        let mut wardrobe = [0u8; BYTES];
        let mut outfit = DuoOutfit::default();
        let place = DuoOutfitPlace { x: -4, y: 7, hidden: 1, tilt: -3 };
        outfit.worn[2] = DuoWorn { on: 1, prop: 41, front: place, back: DuoOutfitPlace::default() };
        let mut out = DuoOutfit::default();
        // SAFETY: every pointer is to a live value of its type, `wardrobe` with its own length.
        unsafe {
            assert_eq!(duo_outfit_find(wardrobe.as_ptr(), BYTES, &WHO, &mut out), 0);
            assert_eq!(duo_outfit_put(wardrobe.as_mut_ptr(), BYTES, &WHO, &outfit), DONE);
            assert_eq!(duo_outfit_find(wardrobe.as_ptr(), BYTES, &WHO, &mut out), 1);
            assert_eq!(out, outfit);
            let raichu = DuoOutfitWho { species: 26, ..WHO };
            assert_eq!(duo_outfit_find(wardrobe.as_ptr(), BYTES, &raichu, &mut out), 1);
            assert_eq!(out.worn[2].front, DuoOutfitPlace { hidden: 1, ..DuoOutfitPlace::default() });
        }
    }

    #[test]
    fn a_visit_through_the_c_api() {
        let mut wardrobe = [0u8; BYTES];
        let (w, me) = (wardrobe.as_mut_ptr(), body());
        let (mut view, mut lines) = (DuoDressView::default(), [DuoDressProp::default(); 200]);
        // SAFETY: every pointer is to a live value of its type, `w` with its own length, `visit` from
        // duo_dressing_new and freed once at the end.
        unsafe {
            let visit = duo_dressing_new(&WHO);
            assert_eq!(duo_dressing_view(w, BYTES, &me, &mut view), 1);
            assert_eq!((view.owns_nothing, view.closed, view.places), (1, 0, FITS[0]));
            assert_eq!(duo_dressing_change(visit, w, BYTES, &me, &put_on(0)), 3, "not owned");
            assert_eq!(duo_props_give(w, BYTES, 0, 1), 1);
            assert_eq!((duo_props_give(w, BYTES, 256, 1), duo_props_give(w, BYTES, 0, -1)), (BAD, BAD));
            assert_eq!(duo_dressing_change(visit, w, BYTES, &me, &put_on(0)), 0);
            let moved = DuoDressChange { what: 2, slot: 2, back: 1, x: 3, y: -99, ..Default::default() };
            assert_eq!(duo_dressing_change(visit, w, BYTES, &me, &moved), 0);
            duo_dressing_let_go(visit);
            assert_eq!(duo_dressing_view(w, BYTES, &me, &mut view), 1);
            assert_eq!(view.outfit.worn[2].back, DuoOutfitPlace { x: 3, y: -31, hidden: 0, tilt: 0 });
            assert_eq!(duo_dressing_props(w, BYTES, &me, lines.as_mut_ptr(), lines.len()), 128);
            assert_eq!(lines[0], DuoDressProp { owned: 1, spare: 0, places: 4, worn: 4, no: 4 });
            assert_eq!((duo_dressing_can_undo(visit), duo_dressing_undo(visit, w, BYTES)), (1, 0));
            assert_eq!((duo_dressing_undo(visit, w, BYTES), duo_dressing_undo(visit, w, BYTES)), (0, BAD));
            assert_eq!(duo_outfit_find(w, BYTES, &WHO, &mut view.outfit), 0);
            // to a slot it has no place in, to none, and from one with nothing on
            assert_eq!(duo_dressing_change(visit, w, BYTES, &me, &put_on(0)), 0);
            for (slot, to, answer) in [(2, 1, 2), (2, -1, BAD), (1, 2, 5)] {
                let over = DuoDressChange { what: 6, slot, to, ..Default::default() };
                assert_eq!(duo_dressing_change(visit, w, BYTES, &me, &over), answer, "{slot} to {to}");
            }
            duo_dressing_free(visit);
        }
    }

    #[test]
    fn bad_arguments_change_nothing() {
        let mut wardrobe = [0u8; BYTES];
        let mut far = DuoOutfit::default();
        far.worn[0] =
            DuoWorn { on: 1, front: DuoOutfitPlace { x: 32, ..Default::default() }, ..Default::default() };
        let mut out = DuoOutfit::default();
        let (w, me) = (wardrobe.as_mut_ptr(), body());
        // SAFETY: null pointers are allowed; the others are to live values.
        unsafe {
            assert!(duo_dressing_new(std::ptr::null()).is_null());
            let visit = duo_dressing_new(&WHO);
            assert_eq!(duo_outfit_put(w, BYTES, &WHO, &far), BAD);
            assert_eq!(duo_outfit_put(w, BYTES - 1, &WHO, &out), BAD, "another build's");
            assert_eq!(duo_outfit_put(std::ptr::null_mut(), BYTES, &WHO, &out), BAD);
            assert_eq!(duo_outfit_find(w, BYTES, std::ptr::null(), &mut out), BAD);
            for (what, slot) in [(7, 0), (-1, 0), (1, 8), (2, -1), (0, 8)] {
                let odd = DuoDressChange { what, slot, ..Default::default() };
                assert_eq!(duo_dressing_change(visit, w, BYTES, &me, &odd), BAD);
            }
            assert_eq!(duo_dressing_change(std::ptr::null_mut(), w, BYTES, &me, &put_on(0)), BAD);
            assert_eq!(duo_dressing_evolved(w, BYTES, std::ptr::null(), 1), BAD);
            assert_eq!(duo_dressing_give_back(w, BYTES, std::ptr::null(), 0, std::ptr::null(), 0), BAD);
            // (memory that reads, and no store to ask)
            let mem = DuoGameMemory { user: std::ptr::null_mut(), read: None, write: None };
            assert_eq!(duo_dressing_give_back(w, BYTES, &mem, 0x0230_0000, std::ptr::null(), 1), BAD);
            duo_dressing_let_go(std::ptr::null_mut());
            duo_dressing_free(visit);
            duo_dressing_free(std::ptr::null_mut());
        }
        assert_eq!(wardrobe, [0; BYTES]);
    }
    #[test]
    fn the_numbers_are_the_headers() {
        let header = include_str!("../include/duo_engine.h");
        for (name, number) in [
            ("BAD", BAD),
            ("DONE", n::DONE),
            ("EGG", n::EGG),
            ("NO_PLACE", n::NO_PLACE),
            ("NOT_OWNED", n::NOT_OWNED),
            ("ALL_WORN", n::ALL_WORN),
            ("NOTHING_THERE", n::NOTHING_THERE),
            ("FULL", n::FULL),
            ("PUT_ON", n::PUT_ON),
            ("TAKE_OFF", n::TAKE_OFF),
            ("MOVE", n::MOVE),
            ("TILT", n::TILT),
            ("HIDE", n::HIDE),
            ("LIKE_EVERYDAY", n::LIKE_EVERYDAY),
            ("MOVE_OVER", n::MOVE_OVER),
        ] {
            assert!(header.contains(&format!("DUO_DRESS_{name} = {number}")), "{name}");
        }
    }
}
