//! The store: places, space and who lives where (docs/POCKET_DIMENSION.md Q2, Q5, Q6, Q10, Q14).
//!
//! The store replaces the PC's boxes. A **place** (a meadow, later a pond, a cave …) is a box the
//! player sees: its Pokémon live there. **Space** is how many Pokémon the places hold together;
//! a new save starts with one meadow for 16. A Pokémon can live in any place with room; one whose
//! type suits the place grows happier there (the work module counts that).
//!
//! An old save's PC Pokémon all move across, over the limit if need be (Q10): the store then
//! takes no more until space is freed or gained.

use crate::PocketError;
use crate::gains::HAPPINESS_MAX;
use crate::mon::MonBytes;
use crate::types::{PlaceKind, Type};

/// A new save's space: one place for 16 (Q2).
pub const START_SPACE: u16 = 16;
/// The most Pokémon the store ever holds (Q14: the game's own limit, and the file's).
pub const STORE_MAX: usize = 720;

/// A stored Pokémon's number in the store: given once, never reused, kept while it's stored
/// (sorting or moving it doesn't change it). Jobs name their worker by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MemberId(pub u32);

/// A place's number: its index in [`Store::places`] (places are only ever added).
pub type PlaceId = u8;

/// One place on the island.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub kind: PlaceKind,
    /// How many Pokémon it holds (it may hold more after an old PC moved across: Q10).
    pub capacity: u16,
}

/// Where a stored Pokémon stands on its place's ground (piece 4b-4, ADR 0004): `x` across and `z`
/// deep from the place's north-west corner, in [`Spot::PER_TILE`]ths of a tile. The store only keeps
/// it and follows it through the moves; what is free ground there is the renderer's to say (it
/// knows the floor: `flyview`'s `Island::free_spot`), so a spot that a building or another
/// Pokémon later covers is stood next to, not refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Spot {
    pub x: u16,
    pub z: u16,
}

impl Spot {
    /// A spot's units in one tile (a sixteenth of a tile: finer than a finger can aim).
    pub const PER_TILE: u16 = 16;
}

/// One stored Pokémon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub id: MemberId,
    pub place: PlaceId,
    /// Its record, as the game keeps it in a box.
    pub mon: MonBytes,
    /// Its island happiness (0–[`HAPPINESS_MAX`]; crate::gains).
    pub happiness: u8,
    /// It levelled up from work and the player hasn't looked yet: the level it had before (its
    /// card offers the moves and evolution for every level since: Q19d's "!").
    pub unseen_from: Option<u8>,
    /// Banked EXP under one of the record's bank units (32), which the record can't hold: the
    /// rules count it in, so work loses nothing to the rounding. Lost (under 32 EXP) when the
    /// Pokémon leaves the store.
    pub bank_rest: u8,
    /// Where it stands on its place (`None`: not placed yet, the island gives it a free spot the
    /// next time it shows, then remembers it).
    pub spot: Option<Spot>,
    /// Island seconds it has worked and not been paid for yet (F2: a job's pay for every
    /// [`crate::gains::PAY_SECONDS`], paid as its jobs finish; under that once paid). It goes
    /// with the Pokémon from job to job; when it leaves the store its whole pays are paid
    /// (crate::work::pay_out) and only the rest, under one pay, is lost.
    pub worked: u32,
}

/// The store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    pub(crate) places: Vec<Place>,
    pub(crate) members: Vec<Member>,
    /// The next [`MemberId`] to give.
    pub(crate) next_id: u32,
    /// How many times the "isn't a good fit" heads-up has been shown (D1, F1): it shows while
    /// this is under [`FIT_TIPS_MAX`]; "Don't tell me again" sets it to the most.
    pub(crate) fit_tips: u8,
}

/// The heads-up shows this many times at most (D1).
pub const FIT_TIPS_MAX: u8 = 3;

impl Default for Store {
    fn default() -> Self {
        Store::new()
    }
}

impl Store {
    /// A new save's store: one meadow for [`START_SPACE`].
    pub fn new() -> Store {
        Store {
            places: vec![Place { kind: PlaceKind::Meadow, capacity: START_SPACE }],
            members: Vec::new(),
            next_id: 1,
            fit_tips: 0,
        }
    }

    /// The "isn't a good fit" heads-up should show when a Pokémon that doesn't fit is chosen
    /// (D1: three times at most, never after "Don't tell me again").
    pub fn fit_tip(&self) -> bool {
        self.fit_tips < FIT_TIPS_MAX
    }

    /// How many times it has shown (the most: never again).
    pub fn fit_tips(&self) -> u8 {
        self.fit_tips
    }

    /// The heads-up was shown; `never`: the player chose "Don't tell me again".
    pub(crate) fn fit_tip_seen(&mut self, never: bool) {
        self.fit_tips = if never { FIT_TIPS_MAX } else { self.fit_tips.saturating_add(1).min(FIT_TIPS_MAX) };
    }

    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// Every stored Pokémon, in the order they came.
    pub fn members(&self) -> &[Member] {
        &self.members
    }

    pub fn member(&self, id: MemberId) -> Option<&Member> {
        self.members.iter().find(|m| m.id == id)
    }

    pub(crate) fn member_mut(&mut self, id: MemberId) -> Option<&mut Member> {
        self.members.iter_mut().find(|m| m.id == id)
    }

    /// The Pokémon living in `place`.
    pub fn living_in(&self, place: PlaceId) -> impl Iterator<Item = &Member> {
        // Rust note: `impl Iterator<Item = …>` hands back "something you can loop over" without
        // building a list; the loop asks for one member at a time.
        self.members.iter().filter(move |m| m.place == place)
    }

    /// How many Pokémon all places hold together.
    pub fn space(&self) -> usize {
        let total: usize = self.places.iter().map(|p| usize::from(p.capacity)).sum();
        total.min(STORE_MAX)
    }

    /// The store can't take another Pokémon (full, or over the limit after Q10).
    pub fn is_full(&self) -> bool {
        self.members.len() >= self.space()
    }

    /// Room left in `place` (0 when it holds as many or more).
    pub fn room_in(&self, place: PlaceId) -> usize {
        let Some(p) = self.places.get(usize::from(place)) else { return 0 };
        usize::from(p.capacity).saturating_sub(self.living_in(place).count())
    }

    /// The place a newcomer goes to: one that suits its types and has room, else any with room
    /// (Q6: a catch always has somewhere to go while there's space).
    fn place_for(&self, types: Option<[Type; 2]>) -> Option<PlaceId> {
        // places are numbered by a byte (the file keeps PlaceId as u8), so `as` never cuts here
        let with_room: Vec<PlaceId> =
            (0..self.places.len()).map(|p| p as PlaceId).filter(|&p| self.room_in(p) > 0).collect();
        let suits = |p: &&PlaceId| types.is_some_and(|t| self.places[usize::from(**p)].kind.fits(t));
        with_room.iter().find(suits).or(with_room.first()).copied()
    }

    /// Take a Pokémon in (a catch, a gift, a trade, one swapped out of the party).
    pub fn admit(&mut self, mon: MonBytes, types: Option<[Type; 2]>) -> Result<MemberId, PocketError> {
        if self.is_full() {
            return Err(PocketError::StoreFull);
        }
        let place = self.place_for(types).ok_or(PocketError::StoreFull)?;
        Ok(self.push(mon, place, None))
    }

    /// Take a Pokémon in from an old save's PC (Q10): over the limit if need be, into a place
    /// that suits it with room, else one with room, else the first. Refused only past
    /// [`STORE_MAX`].
    pub fn admit_from_old_pc(
        &mut self,
        mon: MonBytes,
        types: Option<[Type; 2]>,
    ) -> Result<MemberId, PocketError> {
        if self.members.len() >= STORE_MAX {
            return Err(PocketError::StoreFull);
        }
        let place = self.place_for(types).unwrap_or(0);
        Ok(self.push(mon, place, None))
    }

    /// Take a Pokémon in at the place the player chose (the PC page: one from the party or the
    /// Battle Box put down in a Place), standing at `spot` if it was dropped on the island.
    /// Refused when that place has no room (decision 3: never into a place at or over its
    /// capacity) or the store is at [`STORE_MAX`].
    pub fn admit_at(
        &mut self,
        mon: MonBytes,
        place: PlaceId,
        spot: Option<Spot>,
    ) -> Result<MemberId, PocketError> {
        if usize::from(place) >= self.places.len() {
            return Err(PocketError::NoSuchPlace);
        }
        if self.members.len() >= STORE_MAX {
            return Err(PocketError::StoreFull);
        }
        if self.room_in(place) == 0 {
            return Err(PocketError::NoRoom);
        }
        Ok(self.push(mon, place, spot))
    }

    /// Take in a Pokémon the game has already let go (the PC page's deposit, after the game moved
    /// it into the hand): at `place`, over its capacity if need be, as an old PC's move may
    /// (decision 3's limit is the page's check before the game's half), standing at `spot` if it
    /// was dropped on the island. Refused only for a place that doesn't exist or at [`STORE_MAX`].
    pub fn receive_at(
        &mut self,
        mon: MonBytes,
        place: PlaceId,
        spot: Option<Spot>,
    ) -> Result<MemberId, PocketError> {
        if usize::from(place) >= self.places.len() {
            return Err(PocketError::NoSuchPlace);
        }
        if self.members.len() >= STORE_MAX {
            return Err(PocketError::StoreFull);
        }
        Ok(self.push(mon, place, spot))
    }

    /// Put a Pokémon in at `place` and `spot` (also a swap with the party, which reuses the place
    /// and the spot another left).
    pub(crate) fn push(&mut self, mon: MonBytes, place: PlaceId, spot: Option<Spot>) -> MemberId {
        let id = MemberId(self.next_id);
        self.next_id += 1;
        self.members.push(Member {
            id,
            place,
            mon,
            happiness: 0,
            unseen_from: None,
            bank_rest: 0,
            spot,
            worked: 0,
        });
        id
    }

    /// Take a Pokémon out of the store (to the party, or released). Its job, if any, is the
    /// island's to free (crate::Pocket::take_out does both).
    pub(crate) fn remove(&mut self, id: MemberId) -> Option<Member> {
        let k = self.members.iter().position(|m| m.id == id)?;
        Some(self.members.remove(k))
    }

    /// Move a stored Pokémon to `place`, standing at `spot`. Into another place it needs room
    /// there, and without a spot it has none until the island gives it one. Within its own place
    /// it only stands somewhere else (a spot is needed: without one nothing changes).
    pub fn move_to(&mut self, id: MemberId, place: PlaceId, spot: Option<Spot>) -> Result<(), PocketError> {
        if usize::from(place) >= self.places.len() {
            return Err(PocketError::NoSuchPlace);
        }
        let now = self.member(id).ok_or(PocketError::NoSuchMember)?.place;
        if now != place && self.room_in(place) == 0 {
            return Err(PocketError::NoRoom);
        }
        if let Some(m) = self.member_mut(id) {
            if now != place || spot.is_some() {
                m.spot = spot;
            }
            m.place = place;
        }
        Ok(())
    }

    /// Give stored Pokémon their spots, each in the place the island saw it in (the automatic
    /// spots the island gave the ones that had none: piece 4b-4). All or nothing: refused when
    /// one of them is gone (`NoSuchMember`) or lives in another place by now (`NotThere`), so a
    /// stale answer from the island never puts anyone on another place's ground. One that has a
    /// spot by now (the player put it down meanwhile) keeps it: a late answer never undoes a drop.
    pub fn set_spots(&mut self, spots: &[(MemberId, PlaceId, Spot)]) -> Result<(), PocketError> {
        for &(id, place, _) in spots {
            if self.member(id).ok_or(PocketError::NoSuchMember)?.place != place {
                return Err(PocketError::NotThere);
            }
        }
        for &(id, _, spot) in spots {
            if let Some(m) = self.member_mut(id) {
                // Rust note: `get_or_insert` fills an `Option` only when it is `None`.
                m.spot.get_or_insert(spot);
            }
        }
        Ok(())
    }

    /// Two stored Pokémon of one place trade spots (a drop of one on the other: piece 4b-4). All
    /// or nothing: refused when either is gone (`NoSuchMember`) or they live in different places
    /// (`NotThere`: a trade never moves anyone to another place). Each comes with where the island
    /// showed it, stood in for one with no spot stored yet (an automatic spot not remembered
    /// yet), so the trade still swaps what the player saw.
    pub fn trade_spots(
        &mut self,
        (a, shown_a): (MemberId, Option<Spot>),
        (b, shown_b): (MemberId, Option<Spot>),
    ) -> Result<(), PocketError> {
        // Rust note: a pattern as a parameter, `(a, shown_a)`, takes the pair apart as it arrives.
        let (pa, sa) =
            self.member(a).map(|m| (m.place, m.spot.or(shown_a))).ok_or(PocketError::NoSuchMember)?;
        let (pb, sb) =
            self.member(b).map(|m| (m.place, m.spot.or(shown_b))).ok_or(PocketError::NoSuchMember)?;
        if pa != pb {
            return Err(PocketError::NotThere);
        }
        if let Some(m) = self.member_mut(a) {
            m.spot = sb;
        }
        if let Some(m) = self.member_mut(b) {
            m.spot = sa;
        }
        Ok(())
    }

    /// The first place grows (an upgrade); the store never passes [`STORE_MAX`].
    pub(crate) fn grow(&mut self, by: u16) {
        let others: usize = self.places.iter().skip(1).map(|p| usize::from(p.capacity)).sum();
        let first = &mut self.places[0];
        let most = STORE_MAX.saturating_sub(others).min(usize::from(u16::MAX));
        first.capacity = (usize::from(first.capacity) + usize::from(by)).min(most) as u16;
    }

    /// Raise a Pokémon's happiness by `by`, up to the most.
    pub(crate) fn cheer(&mut self, id: MemberId, by: u64) {
        if let Some(m) = self.member_mut(id) {
            let raised = u64::from(m.happiness) + by;
            m.happiness = raised.min(u64::from(HAPPINESS_MAX)) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUG: Option<[Type; 2]> = Some([Type::BUG, Type::BUG]);
    const FIRE: Option<[Type; 2]> = Some([Type::FIRE, Type::FIRE]);

    #[test]
    fn a_new_store_is_one_place_for_16() {
        let s = Store::new();
        assert_eq!(s.places().len(), 1);
        assert_eq!(s.space(), 16);
    }

    #[test]
    fn the_17th_is_refused() {
        let mut s = Store::new();
        for _ in 0..16 {
            s.admit([0; 136], BUG).unwrap();
        }
        assert!(s.is_full());
        assert_eq!(s.admit([0; 136], FIRE), Err(PocketError::StoreFull));
    }

    #[test]
    fn an_old_pc_moves_across_over_the_limit() {
        let mut s = Store::new();
        for _ in 0..40 {
            s.admit_from_old_pc([0; 136], FIRE).unwrap();
        }
        assert_eq!(s.members().len(), 40);
        assert!(s.is_full());
        assert_eq!(s.admit([0; 136], FIRE), Err(PocketError::StoreFull));
        // freeing space isn't enough until it's under the limit
        for _ in 0..24 {
            let id = s.members()[0].id;
            assert!(s.remove(id).is_some());
        }
        assert!(s.is_full());
        let id = s.members()[0].id;
        s.remove(id);
        assert!(s.admit([0; 136], FIRE).is_ok());
    }

    #[test]
    fn ids_are_never_reused() {
        let mut s = Store::new();
        let a = s.admit([0; 136], None).unwrap();
        s.remove(a);
        let b = s.admit([0; 136], None).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn growing_stops_at_720() {
        let mut s = Store::new();
        s.grow(8);
        assert_eq!(s.space(), 24);
        s.grow(u16::MAX);
        assert_eq!(s.space(), STORE_MAX);
    }

    #[test]
    fn moving_needs_room() {
        let mut s = Store::new();
        let a = s.admit([0; 136], None).unwrap();
        assert_eq!(s.move_to(a, 1, None), Err(PocketError::NoSuchPlace));
        s.places.push(Place { kind: PlaceKind::Meadow, capacity: 0 });
        assert_eq!(s.move_to(a, 1, None), Err(PocketError::NoRoom));
        s.places[1].capacity = 1;
        assert_eq!(s.move_to(a, 1, None), Ok(()));
        assert_eq!(s.member(a).unwrap().place, 1);
    }

    #[test]
    fn admitting_at_a_place_needs_its_room() {
        let mut s = Store::new();
        s.places[0].capacity = 1;
        assert_eq!(s.admit_at([0; 136], 1, None), Err(PocketError::NoSuchPlace));
        let a = s.admit_at([1; 136], 0, None).unwrap();
        assert_eq!(s.member(a).unwrap().place, 0);
        assert_eq!(s.admit_at([2; 136], 0, None), Err(PocketError::NoRoom));
        // a place over its capacity (an old PC moved across) takes nobody either
        s.admit_from_old_pc([3; 136], None).unwrap();
        assert_eq!(s.admit_at([4; 136], 0, None), Err(PocketError::NoRoom));
        assert_eq!(s.members().len(), 2);
    }

    #[test]
    fn a_newcomer_prefers_a_place_that_suits_it() {
        let mut s = Store::new();
        // pretend a second meadow exists; a Bug type goes to the first that suits (both do), a
        // Fire type to the first with room
        s.places.push(Place { kind: PlaceKind::Meadow, capacity: 4 });
        s.places[0].capacity = 1;
        s.admit([0; 136], FIRE).unwrap();
        let b = s.admit([0; 136], BUG).unwrap();
        assert_eq!(s.member(b).unwrap().place, 1);
    }

    #[test]
    fn happiness_stops_at_the_most() {
        let mut s = Store::new();
        let a = s.admit([0; 136], None).unwrap();
        s.cheer(a, 1000);
        assert_eq!(s.member(a).unwrap().happiness, HAPPINESS_MAX);
    }

    const AT: Spot = Spot { x: 40, z: 72 };

    #[test]
    fn a_spot_follows_its_pokemon() {
        let mut s = Store::new();
        s.places.push(Place { kind: PlaceKind::Meadow, capacity: 4 });
        let a = s.admit_at([1; 136], 0, Some(AT)).unwrap();
        assert_eq!(s.member(a).unwrap().spot, Some(AT));
        // within its own place: only where it stands changes; without a spot nothing does
        let there = Spot { x: 8, z: 8 };
        s.move_to(a, 0, Some(there)).unwrap();
        assert_eq!(s.member(a).unwrap().spot, Some(there));
        s.move_to(a, 0, None).unwrap();
        assert_eq!(s.member(a).unwrap().spot, Some(there));
        // into another place: its spot there, or none until the island gives it one
        s.move_to(a, 1, None).unwrap();
        assert_eq!((s.member(a).unwrap().place, s.member(a).unwrap().spot), (1, None));
        s.move_to(a, 0, Some(AT)).unwrap();
        assert_eq!((s.member(a).unwrap().place, s.member(a).unwrap().spot), (0, Some(AT)));
    }

    #[test]
    fn a_move_within_a_full_place_needs_no_room() {
        let mut s = Store::new();
        s.places[0].capacity = 1;
        let a = s.admit_at([1; 136], 0, None).unwrap();
        assert_eq!(s.move_to(a, 0, Some(AT)), Ok(()));
        assert_eq!(s.member(a).unwrap().spot, Some(AT));
    }

    #[test]
    fn automatic_spots_are_all_or_nothing() {
        let mut s = Store::new();
        s.places.push(Place { kind: PlaceKind::Meadow, capacity: 4 });
        let a = s.admit_at([1; 136], 0, None).unwrap();
        let b = s.admit_at([2; 136], 0, None).unwrap();
        // b moved away before the island's answer came: nobody is placed
        s.move_to(b, 1, None).unwrap();
        assert_eq!(s.set_spots(&[(a, 0, AT), (b, 0, AT)]), Err(PocketError::NotThere));
        assert_eq!(s.member(a).unwrap().spot, None);
        assert_eq!(s.set_spots(&[(a, 0, AT), (MemberId(99), 0, AT)]), Err(PocketError::NoSuchMember));
        assert_eq!(s.set_spots(&[(a, 0, AT), (b, 1, Spot { x: 1, z: 2 })]), Ok(()));
        assert_eq!(s.member(a).unwrap().spot, Some(AT));
        assert_eq!(s.member(b).unwrap().spot, Some(Spot { x: 1, z: 2 }));
    }

    #[test]
    fn a_trade_across_places_is_refused() {
        let mut s = Store::new();
        s.places.push(Place { kind: PlaceKind::Meadow, capacity: 4 });
        let a = s.admit_at([1; 136], 0, Some(AT)).unwrap();
        let b = s.admit_at([2; 136], 1, None).unwrap();
        assert_eq!(s.trade_spots((a, None), (b, Some(AT))), Err(PocketError::NotThere));
        assert_eq!((s.member(a).unwrap().spot, s.member(b).unwrap().spot), (Some(AT), None));
    }
}
