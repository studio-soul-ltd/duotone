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
}

/// The store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    pub(crate) places: Vec<Place>,
    pub(crate) members: Vec<Member>,
    /// The next [`MemberId`] to give.
    pub(crate) next_id: u32,
}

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
        }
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
        Ok(self.push(mon, place))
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
        Ok(self.push(mon, place))
    }

    /// Put a Pokémon in at `place` (also a swap with the party, which reuses the place another left).
    pub(crate) fn push(&mut self, mon: MonBytes, place: PlaceId) -> MemberId {
        let id = MemberId(self.next_id);
        self.next_id += 1;
        self.members.push(Member { id, place, mon, happiness: 0, unseen_from: None, bank_rest: 0 });
        id
    }

    /// Take a Pokémon out of the store (to the party, or released). Its job, if any, is the
    /// island's to free (crate::Pocket::take_out does both).
    pub(crate) fn remove(&mut self, id: MemberId) -> Option<Member> {
        let k = self.members.iter().position(|m| m.id == id)?;
        Some(self.members.remove(k))
    }

    /// Move a stored Pokémon to another place with room.
    pub fn move_to(&mut self, id: MemberId, place: PlaceId) -> Result<(), PocketError> {
        if usize::from(place) >= self.places.len() {
            return Err(PocketError::NoSuchPlace);
        }
        let now = self.member(id).ok_or(PocketError::NoSuchMember)?.place;
        if now == place {
            return Ok(());
        }
        if self.room_in(place) == 0 {
            return Err(PocketError::NoRoom);
        }
        if let Some(m) = self.member_mut(id) {
            m.place = place;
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
        assert_eq!(s.move_to(a, 1), Err(PocketError::NoSuchPlace));
        s.places.push(Place { kind: PlaceKind::Meadow, capacity: 0 });
        assert_eq!(s.move_to(a, 1), Err(PocketError::NoRoom));
        s.places[1].capacity = 1;
        assert_eq!(s.move_to(a, 1), Ok(()));
        assert_eq!(s.member(a).unwrap().place, 1);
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
}
