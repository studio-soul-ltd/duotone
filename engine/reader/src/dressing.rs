//! The rules of the dressing room (docs/DRESS_UP.md "The dressing room's rules"): what the player may
//! do with the props they own, over the wardrobe's bytes ([`crate::wardrobe`]). No screen, no
//! game: whoever shows the room asks here, and shows the answer.
//!
//! ```text
//! a Body     the Pokémon, the form being dressed, and which props have a place on it
//! view       what the room shows: the outfit, the places, why it can't be dressed
//! Shelf      the collection for this Pokémon: per prop how many, where it goes, if it can be put on
//! Visit      one Pokémon's stay in the room: changes, and Undo
//! evolved    a Pokémon that evolved: its props on the new body, or back in the collection
//! give_back  the props of Pokémon that are gone
//! ```
//!
//! Every change is made at once, there is no Save: a change that can't be made changes nothing and
//! says why ([`No`]).

use crate::bytes::{u16_at, u32_at};
use crate::mon::{BOX_SIZE, PARTY_SIZE, PartyBytes};
use crate::save::{PARTY_CAPACITY, PARTY_HEADER, SaveInRam};
use crate::wardrobe::{
    self, ENTRY, FURTHEST, Look, MOST_TILT, Outfit, Owner, Place, Refused, SLOTS, Sprite, Wardrobe, Worn,
};

/// Slots as bits: bit n = slot n (`wardrobe::SLOTS`).
pub type Slots = u8;

/// The Pokémon in the room.
#[derive(Debug, Clone, Copy)]
pub struct Body<'a> {
    pub owner: Owner,
    /// What it is now, in the party.
    pub now: Sprite,
    /// The form being dressed: `now`, or a form it takes in battle (its Mega), whose own look this is.
    pub sprite: Sprite,
    pub egg: bool,
    /// By prop id: the slots it has a place in on `sprite`. One past the end has none.
    pub fits: &'a [Slots],
}

impl Body<'_> {
    fn slots_for(&self, prop: u8) -> Slots {
        self.fits.get(usize::from(prop)).copied().unwrap_or(0)
    }

    /// The look a change goes to: this form's own, unless it is the one the everyday look was made on.
    /// So a Mega's first change gives it a look of its own, and so does another form's (Wash Rotom's,
    /// when it was dressed as Heat Rotom): back in the first form everything is as the player put it.
    fn look(&self, wardrobe: &Wardrobe) -> Look {
        let own = Look::BattleForm(self.sprite);
        let made_on = wardrobe::find(wardrobe, self.owner, Look::Everyday).map(|outfit| outfit.sprite);
        let of_another_form = made_on.is_some_and(|s| s != self.now && s.species == self.now.species);
        if self.sprite != self.now || of_another_form || wardrobe::find(wardrobe, self.owner, own).is_some() {
            own
        } else {
            Look::Everyday
        }
    }

    /// What it wears in this form; nothing yet = a bare outfit.
    fn outfit(&self, wardrobe: &Wardrobe) -> Outfit {
        wardrobe::shown(wardrobe, self.owner, self.sprite).unwrap_or(Outfit::bare(self.sprite))
    }

    /// The outfit a change starts from. A form's own look never has a prop without a place on it: it
    /// starts as what could be seen of the everyday one.
    fn changed_from(&self, wardrobe: &Wardrobe) -> Outfit {
        let outfit = self.outfit(wardrobe);
        if self.look(wardrobe) == Look::Everyday { outfit } else { self.only_fitting(outfit) }
    }

    /// `outfit` without the props that have no place on this body.
    fn only_fitting(&self, outfit: Outfit) -> Outfit {
        let worn = std::array::from_fn(|slot| {
            // Rust note: `filter` on an Option makes it None when the question says no.
            outfit.worn[slot].filter(|w| self.slots_for(w.prop) & bit(slot) != 0)
        });
        Outfit { worn, ..outfit }
    }
}

fn bit(slot: usize) -> Slots {
    1 << slot
}

/// The slots of `outfit` whose prop `is` picks.
fn slots_where(outfit: &Outfit, is: impl Fn(usize, u8) -> bool) -> Slots {
    let picked = |&slot: &usize| outfit.worn[slot].is_some_and(|w| is(slot, w.prop));
    (0..SLOTS).filter(picked).fold(0, |all, slot| all | bit(slot))
}

/// Which side of the Pokémon: each has its own place for a prop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Front,
    Back,
}

/// What the player does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Puts a prop on at its starting spot, in place of what is there. No slot: the first free one it
    /// fits, else the first it fits.
    PutOn {
        prop: u8,
        slot: Option<usize>,
    },
    TakeOff {
        slot: usize,
    },
    /// The prop in `from` goes to `to` (the other ear or hand), and what is there comes to `from`, or off
    /// where it has no place. Both lie at their starting spots.
    MoveOver {
        from: usize,
        to: usize,
    },
    /// To this place from the point, in the point's own axes; it stops at the furthest.
    Move {
        slot: usize,
        view: View,
        x: i32,
        y: i32,
    },
    /// To this many steps of 15 degrees, clockwise; it stops at the furthest.
    Tilt {
        slot: usize,
        view: View,
        steps: i32,
    },
    Hide {
        slot: usize,
        view: View,
        hidden: bool,
    },
    /// The form's own look goes: it wears the everyday one again.
    LikeEveryday,
}

/// Why a change wasn't made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum No {
    /// An Egg can't be dressed.
    Egg,
    /// The prop has no place on this body, or not in that slot.
    NoPlace,
    NotOwned,
    /// Every one the player owns is worn.
    AllWorn,
    /// Nothing is there to take off, move, tilt or hide.
    NothingThere,
    /// 64 looks are kept already: another Pokémon has to be undressed first.
    Full,
    /// Not a form of this Pokémon, or a number that means nothing.
    OutOfRange,
}

/// What the room shows of the Pokémon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomView {
    pub outfit: Outfit,
    /// This form has a look of its own.
    pub own_look: bool,
    /// The slots this body has a place for, whatever the player owns.
    pub places: Slots,
    /// The slots whose prop has no place on this body: worn, but not to be seen.
    pub unseen: Slots,
    /// Why nothing can be put on: an Egg, or 64 looks kept already.
    pub closed: Option<No>,
    pub owns_nothing: bool,
}

pub fn view(wardrobe: &Wardrobe, body: &Body) -> RoomView {
    let outfit = body.outfit(wardrobe);
    let look = body.look(wardrobe);
    let unseen = slots_where(&outfit, |slot, prop| body.slots_for(prop) & bit(slot) == 0);
    let has_an_entry = wardrobe::find(wardrobe, body.owner, look).is_some();
    let closed = if body.egg {
        Some(No::Egg)
    } else if !has_an_entry && !wardrobe::has_room(wardrobe) {
        Some(No::Full)
    } else {
        None
    };
    RoomView {
        outfit,
        own_look: look != Look::Everyday && has_an_entry,
        places: body.fits.iter().fold(0, |all, slots| all | slots),
        unseen,
        closed,
        owns_nothing: (0..=u8::MAX).all(|prop| wardrobe::owned(wardrobe, prop) == 0),
    }
}

/// One prop of the collection, for the Pokémon in the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropLine {
    pub owned: u8,
    /// How many more could go into this look.
    pub spare: u8,
    /// The slots it fits on this body.
    pub places: Slots,
    /// The slots it is in now.
    pub worn: Slots,
    /// Why it can't be put on (once more).
    pub no: Option<No>,
}

/// The collection as the Pokémon in the room can use it.
pub struct Shelf<'a> {
    wardrobe: &'a Wardrobe,
    body: Body<'a>,
    /// What a change starts from.
    outfit: Outfit,
    /// By prop id: how many the other Pokémon wear.
    others: [u16; 256],
}

impl<'a> Shelf<'a> {
    pub fn new(wardrobe: &'a Wardrobe, body: &Body<'a>) -> Shelf<'a> {
        let others = wardrobe::worn(wardrobe, Some(body.owner));
        Shelf { wardrobe, body: *body, outfit: body.changed_from(wardrobe), others }
    }

    pub fn line(&self, prop: u8) -> PropLine {
        let owned = wardrobe::owned(self.wardrobe, prop);
        let taken = self.others[usize::from(prop)] + self.outfit.count(prop);
        let spare = u16::from(owned).saturating_sub(taken) as u8; // (never more than `owned`)
        let places = self.body.slots_for(prop);
        let worn = slots_where(&self.outfit, |_, p| p == prop);
        let no = if owned == 0 {
            Some(No::NotOwned)
        } else if places == 0 {
            Some(No::NoPlace)
        } else if spare == 0 {
            Some(No::AllWorn)
        } else {
            None
        };
        PropLine { owned, spare, places, worn, no }
    }
}

/// Where the prop in a slot is, in one view; Err = nothing is there.
fn place_of(outfit: &mut Outfit, slot: usize, view: View) -> Result<&mut Place, No> {
    // Rust note: `get_mut` is None past the end, and `as_mut` looks into the Option there; `?`
    // hands the Err back to the caller.
    let worn = outfit.worn.get_mut(slot).and_then(Option::as_mut).ok_or(No::NothingThere)?;
    Ok(if view == View::Front { &mut worn.front } else { &mut worn.back })
}

/// The outfit after the change; Err = it can't be made.
fn changed(shelf: &Shelf, change: Change) -> Result<Outfit, No> {
    let mut after = shelf.outfit.clone();
    let within = |value: i32, most: i8| value.clamp(-i32::from(most), i32::from(most)) as i8;
    match change {
        Change::PutOn { prop, slot } => {
            let line = shelf.line(prop);
            let fits = |slot: usize| slot < SLOTS && line.places & bit(slot) != 0;
            let slot = match slot {
                Some(slot) => Some(slot).filter(|&s| fits(s)),
                None => (0..SLOTS)
                    .find(|&s| fits(s) && shelf.outfit.worn[s].is_none())
                    .or_else(|| (0..SLOTS).find(|&s| fits(s))),
            };
            if line.owned == 0 {
                return Err(No::NotOwned);
            }
            let slot = slot.ok_or(No::NoPlace)?;
            if line.worn & bit(slot) != 0 {
                return Ok(after); // (it is there already)
            }
            if let Some(no) = line.no {
                return Err(no);
            }
            after.worn[slot] = Some(Worn { prop, front: Place::default(), back: Place::default() });
        }
        Change::TakeOff { slot } => {
            place_of(&mut after, slot, View::Front)?;
            after.worn[slot] = None;
        }
        Change::MoveOver { from, to } => {
            let there = after.worn.get(to).copied().ok_or(No::NoPlace)?;
            let moved = after.worn.get(from).copied().flatten().ok_or(No::NothingThere)?;
            if there.is_some_and(|w| w.prop == moved.prop) {
                return Ok(after); // (one on each: there is nothing to trade)
            }
            let at = |slot: usize, prop: u8| {
                let fits = shelf.body.slots_for(prop) & bit(slot) != 0;
                fits.then(|| Worn { prop, front: Place::default(), back: Place::default() })
            };
            after.worn[to] = Some(at(to, moved.prop).ok_or(No::NoPlace)?);
            after.worn[from] = there.and_then(|w| at(from, w.prop));
        }
        Change::Move { slot, view, x, y } => {
            let place = place_of(&mut after, slot, view)?;
            (place.x, place.y) = (within(x, FURTHEST), within(y, FURTHEST));
        }
        Change::Tilt { slot, view, steps } => {
            place_of(&mut after, slot, view)?.tilt = within(steps, MOST_TILT);
        }
        Change::Hide { slot, view, hidden } => place_of(&mut after, slot, view)?.hidden = hidden,
        Change::LikeEveryday => {}
    }
    Ok(after)
}

/// What Undo needs for one change.
#[derive(Debug, Clone)]
struct Step {
    /// The form that was dressed.
    form: u8,
    before: Vec<[u8; ENTRY]>,
}

/// A drag or a held stick: many moves, one change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Gesture {
    form: u8,
    slot: usize,
    view: View,
}

/// One Pokémon's stay in the room: it remembers the changes, the newest last, so that Undo takes back
/// one after the other. A new stay (or another save loaded) has nothing to undo.
#[derive(Debug, Clone)]
pub struct Visit {
    owner: Owner,
    steps: Vec<Step>,
    gesture: Option<Gesture>,
}

impl Visit {
    pub fn new(owner: Owner) -> Visit {
        Visit { owner, steps: Vec::new(), gesture: None }
    }

    /// `body`: the Pokémon this visit is for.
    pub fn change(&mut self, wardrobe: &mut Wardrobe, body: &Body, change: Change) -> Result<(), No> {
        if body.egg {
            return Err(No::Egg);
        }
        if body.owner != self.owner || body.sprite.species != body.now.species {
            return Err(No::OutOfRange);
        }
        let before = wardrobe::snapshot(wardrobe, body.owner);
        let look = body.look(wardrobe);
        if change == Change::LikeEveryday {
            if wardrobe::remove(wardrobe, |o, l| (o, l) == (body.owner, look) && l != Look::Everyday) == 0 {
                return Err(No::NothingThere);
            }
        } else {
            let shelf = Shelf::new(wardrobe, body);
            let after = changed(&shelf, change)?;
            if after == shelf.outfit {
                return Ok(()); // (nothing moved: no entry for it, nothing to undo)
            }
            wardrobe::put(wardrobe, body.owner, look, &after).map_err(|why| match why {
                Refused::Full => No::Full,
                Refused::OutOfRange => No::OutOfRange,
            })?;
        }
        drop_bare_looks(wardrobe, body.owner);

        let form = body.sprite.form;
        let gesture = match change {
            Change::Move { slot, view, .. } => Some(Gesture { form, slot, view }),
            _ => None,
        };
        if gesture.is_none() || gesture != self.gesture {
            self.steps.push(Step { form, before });
        }
        self.gesture = gesture;
        Ok(())
    }

    /// The finger or the stick was let go: the next move is a change of its own.
    pub fn let_go(&mut self) {
        self.gesture = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.steps.is_empty()
    }

    /// Takes back the newest change; the form it was made on, for the room to show. None: nothing to
    /// undo, or the wardrobe was changed from elsewhere since, so that it no longer fits (then nothing
    /// is left to undo).
    pub fn undo(&mut self, wardrobe: &mut Wardrobe) -> Option<u8> {
        self.gesture = None;
        let step = self.steps.pop()?;
        let mut after = *wardrobe;
        let restored = wardrobe::restore(&mut after, self.owner, &step.before);
        let (was, now) = (wardrobe::worn(wardrobe, None), wardrobe::worn(&after, None));
        let owned = |prop: u8| u16::from(wardrobe::owned(wardrobe, prop));
        let fits = |prop: u8| now[usize::from(prop)] <= owned(prop).max(was[usize::from(prop)]);
        if !restored || !(0..=u8::MAX).all(fits) {
            self.steps.clear();
            return None;
        }
        *wardrobe = after;
        Some(step.form)
    }
}

/// Another form that wears nothing is only worth an entry while there is an everyday look to differ from.
fn drop_bare_looks(wardrobe: &mut Wardrobe, owner: Owner) {
    if wardrobe::find(wardrobe, owner, Look::Everyday).is_some() {
        return;
    }
    let bare: Vec<Look> = wardrobe::looks(wardrobe)
        .filter(|(o, _, outfit)| *o == owner && outfit.is_bare())
        .map(|(_, look, _)| look)
        .collect();
    wardrobe::remove(wardrobe, |o, look| o == owner && bare.contains(&look));
}

/// The party after an evolution: a Pokémon that has become another species since it was dressed has its
/// props on their starting spots there, and those without a place on the new body are the player's again.
/// It keeps the look it showed; the old species' others, its Mega's too, go. How many Pokémon that was.
/// (Another form of the same species isn't an evolution: there everything is kept. Shedinja isn't what
/// Nincada became: [`Owner`].) `party`: each as it is now, `sprite` = `now`.
pub fn evolved(wardrobe: &mut Wardrobe, party: &[Body]) -> usize {
    let mut changed = 0;
    for body in party.iter().filter(|b| !b.egg) {
        // (two copies of one Pokémon, of two species: the outfit is still that of the one that wears it)
        let is_there = |species: u16| party.iter().any(|b| b.owner == body.owner && b.now.species == species);
        let old: Vec<(Look, Outfit)> = wardrobe::looks(wardrobe)
            .filter(|(o, _, outfit)| *o == body.owner && !is_there(outfit.sprite.species))
            .map(|(_, look, outfit)| (look, outfit))
            .collect();
        // What it showed: its form's own look (the form's number stays), else the everyday one. Without
        // either, what it wore in another form: a species of one form doesn't say which it was.
        let shows = old
            .iter()
            .find(|(look, outfit)| *look != Look::Everyday && outfit.sprite.form == body.now.form)
            .or_else(|| old.iter().find(|(look, _)| *look == Look::Everyday))
            .or(old.first());
        wardrobe::remove(wardrobe, |o, look| o == body.owner && old.iter().any(|(l, _)| *l == look));
        if let Some((_, outfit)) = shows
            && wardrobe::find(wardrobe, body.owner, Look::Everyday).is_none()
        {
            // (an entry was just freed, and `now` comes from the game: this can't be refused)
            let _ =
                wardrobe::put(wardrobe, body.owner, Look::Everyday, &body.only_fitting(outfit.on(body.now)));
        }
        drop_bare_looks(wardrobe, body.owner);
        changed += usize::from(!old.is_empty());
    }
    changed
}

/// The props of Pokémon that are gone (released, traded away) are the player's again; how many
/// Pokémon. `save` = the game's main save data in memory, `elsewhere` = the records of every Pokémon
/// kept outside it (the Pocket's store), one after the other. Only for a moment when each of the
/// player's Pokémon is in one of the two: not in a battle or a trade. None: `save` isn't one, a
/// record of the party or of `elsewhere` can't be read (the game decrypts a Pokémon where it lies to
/// read of it), so nobody can be said to be gone; nothing is changed, ask another time.
pub fn give_back(wardrobe: &mut Wardrobe, save: &[u8], elsewhere: &[u8]) -> Option<usize> {
    if save.len() != SaveInRam::BYTES {
        return None;
    }
    let party = SaveInRam::PARTY as usize;
    let count = u32_at(save.get(party..)?.get(..PARTY_HEADER as usize)?, 4);
    if u32_at(save, party) != PARTY_CAPACITY || count > PARTY_CAPACITY {
        return None;
    }
    // (past the party's count lie the bytes of Pokémon that have left it)
    let first = party + PARTY_HEADER as usize;
    let left = first + PARTY_SIZE * count as usize;
    let (kept, rest) = (save.get(..left)?, save.get(first + PARTY_SIZE * PARTY_CAPACITY as usize..)?);

    let whole = |mon: &[u8]| PartyBytes::decode_record(&mon[..BOX_SIZE]).is_ok();
    let (stored, half) = elsewhere.as_chunks::<BOX_SIZE>();
    let stored = stored.iter().map(|mon| &mon[..]);
    if !half.is_empty() || !stored.chain(kept[first..].chunks(PARTY_SIZE)).all(whole) {
        return None;
    }

    let mut owners = wardrobe::owners(wardrobe);
    // (nor is a dressed one gone whose record in a box doesn't read)
    let boxed = (0..SaveInRam::BOX_COUNT * SaveInRam::BOX_SLOTS)
        .map(|n| {
            SaveInRam { base: 0 }.box_record(n / SaveInRam::BOX_SLOTS, n % SaveInRam::BOX_SLOTS) as usize
        })
        .map(|at| &save[at..at + BOX_SIZE]);
    let dressed = |mon: &&[u8]| owners.iter().any(|owner| owner.pid() == u32_at(mon, 0));
    if !boxed.filter(dressed).all(whole) {
        return None;
    }
    owners.retain(|&owner| ![kept, rest, elsewhere].iter().any(|bytes| holds(bytes, owner)));
    wardrobe::remove(wardrobe, |owner, _| owners.contains(&owner));
    Some(owners.len())
}

/// Whether a Pokémon's record lies anywhere in `bytes` (at a whole word). Looked for everywhere, not at
/// the places we know: the game keeps Pokémon in more of them (the boxes, the Day Care, the Pokémon
/// Kyurem is fused with …), and one we forgot would lose its outfit.
fn holds(bytes: &[u8], owner: Owner) -> bool {
    // Rust note: `step_by(4)` = 0, 4, 8 …; `saturating_sub` keeps a short slice from going below 0.
    (0..(bytes.len() + 1).saturating_sub(BOX_SIZE)).step_by(4).any(|at| {
        u32_at(bytes, at) == owner.pid()
            && PartyBytes::decode_record(&bytes[at..at + BOX_SIZE]).is_ok_and(|(mon, _)| {
                // (block A: +0 the species, +4 the original trainer's ID and secret ID)
                let a = &mon.blocks[0];
                Owner::new(mon.pid, u32_at(a, 4), u16_at(a, 0)) == owner
            })
    })
}

#[cfg(test)]
mod tests;
