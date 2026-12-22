//! The Crates and the player's Materials (docs/POCKET_DIMENSION.md "Plan: 4c-3b branch 1";
//! Answers 1a-1f, 3, 4, 9b; GLOSSARY.md **Crate**, **Material**).
//!
//! **The Crates** are every crate the player built and the house (which holds
//! [`Catalog::house_kinds`] kinds from the start), linked: whatever goes into one counts in all of
//! them. [`Crates`] is the one answer about them: where a thing goes (the holder already holding
//! it first, else the first holder with a kind free: D5's order), how much fits, what to take.
//! Each holder holds up to its kinds of things, [`Catalog::crate_stack`] of each. How many kinds
//! each holder has is the island's machines' ([`Space`]: worked out from them, never stored), so a
//! crate moved moves nothing, and a crate whose kind the catalog no longer knows keeps what it has
//! and takes nothing new.
//!
//! **The Materials** are the player's own record of materials (the pouch until 4c-3b, renamed:
//! 1c, 1f): what the player carries, shown on the Bag's Materials tab (branch 2), 999 of each.
//! Workers never deliver into it (1f); building pays from the Crates first, then from it (1d:
//! [`pay`]).

use std::collections::BTreeMap;

use crate::PocketError;
use crate::catalog::{Catalog, MaterialId, Thing, Want};
use crate::factory::MachineId;

/// The Materials hold up to this many of each (§4: "no cap that matters").
pub const MATERIALS_MAX: u16 = 999;

/// The player's Materials (1c): the pouch's counts, renamed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Materials(pub(crate) BTreeMap<MaterialId, u16>);

impl Materials {
    /// How many of `m`.
    pub fn count(&self, m: MaterialId) -> u16 {
        self.0.get(&m).copied().unwrap_or(0)
    }

    /// Every material held, with its count.
    pub fn all(&self) -> &BTreeMap<MaterialId, u16> {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds `n` of `m`; what doesn't fit under [`MATERIALS_MAX`] is given back.
    pub fn add(&mut self, m: MaterialId, n: u16) -> u16 {
        let have = self.0.entry(m).or_insert(0);
        let fits = n.min(MATERIALS_MAX.saturating_sub(*have));
        *have += fits;
        if *have == 0 {
            self.0.remove(&m);
        }
        n - fits
    }

    /// Takes up to `n` of `m`; how many it took.
    pub(crate) fn take(&mut self, m: MaterialId, n: u16) -> u16 {
        let Some(have) = self.0.get_mut(&m) else { return 0 };
        let took = n.min(*have);
        *have -= took;
        if *have == 0 {
            self.0.remove(&m);
        }
        took
    }
}

/// Who holds things in the Crates: the house, or a crate (its machine's id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Holder {
    House,
    Crate(MachineId),
}

impl Holder {
    /// Its number in the store's file: 0 the house, else the crate's machine id (never 0).
    pub fn pack(self) -> u16 {
        match self {
            Holder::House => 0,
            Holder::Crate(id) => id,
        }
    }

    pub fn unpack(v: u16) -> Holder {
        if v == 0 { Holder::House } else { Holder::Crate(v) }
    }
}

/// How many kinds each holder has room for, the house first, then the crates by id
/// (crate::island::Island::crate_space). The Crates' order: a thing goes to the first holder with
/// room in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Space {
    pub holders: Vec<(Holder, u16)>,
    /// Each kind in a holder holds up to this many.
    pub stack: u16,
}

impl Space {
    /// The kinds all the holders have, together (the terminal's "n of m kinds").
    pub fn kinds(&self) -> u32 {
        self.holders.iter().map(|&(_, k)| u32::from(k)).sum()
    }
}

/// What the Crates hold, by holder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Crates {
    pub(crate) held: BTreeMap<Holder, BTreeMap<Thing, u16>>,
}

impl Crates {
    /// Each holder's things (the file's section; a crate's own contents for picking it up).
    pub fn by_holder(&self) -> &BTreeMap<Holder, BTreeMap<Thing, u16>> {
        &self.held
    }

    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// How many of `thing` the Crates hold, all of them together.
    pub fn count(&self, thing: Thing) -> u32 {
        self.held.values().filter_map(|h| h.get(&thing)).map(|&n| u32::from(n)).sum()
    }

    /// How many of what `want` asks the Crates hold (a group: its members together).
    pub fn count_want(&self, want: Want, catalog: &Catalog) -> u32 {
        want.things(&catalog.groups).into_iter().map(|t| self.count(t)).sum()
    }

    /// Everything in the Crates as one list, summed by thing (the Crate Terminal's).
    pub fn all(&self) -> BTreeMap<Thing, u32> {
        let mut out = BTreeMap::new();
        for h in self.held.values() {
            for (&t, &n) in h {
                *out.entry(t).or_insert(0) += u32::from(n);
            }
        }
        out
    }

    /// How many kinds of thing the holders hold (the terminal's "n of m kinds").
    pub fn kinds_used(&self) -> u32 {
        self.held.values().map(|h| h.len() as u32).sum()
    }

    /// How many more of `thing` fit (the holders already holding it, then each holder with a kind
    /// free), capped at `u16::MAX`.
    pub fn room(&self, thing: Thing, space: &Space) -> u16 {
        let mut room: u32 = 0;
        for &(holder, kinds) in &space.holders {
            let h = self.held.get(&holder);
            match h.and_then(|h| h.get(&thing)) {
                Some(&n) => room += u32::from(space.stack.saturating_sub(n)),
                None if h.map_or(0, BTreeMap::len) < usize::from(kinds) => room += u32::from(space.stack),
                None => {}
            }
        }
        room.min(u32::from(u16::MAX)) as u16
    }

    /// How many more of each thing they hold would fit ([`Crates::room`] for each, in
    /// [`Crates::all`]'s order): the Crate Terminal's Put in caps its count with it.
    pub fn rooms(&self, space: &Space) -> Vec<(Thing, u16)> {
        self.all().into_keys().map(|t| (t, self.room(t, space))).collect()
    }

    /// How many of a thing the Crates hold none of would fit (a full stack in each holder with a
    /// kind free): the Crate Terminal's most for a new thing put in.
    pub fn room_new(&self, space: &Space) -> u16 {
        let free = space
            .holders
            .iter()
            .filter(|&&(holder, kinds)| self.held.get(&holder).map_or(0, BTreeMap::len) < usize::from(kinds))
            .count() as u32;
        (free * u32::from(space.stack)).min(u32::from(u16::MAX)) as u16
    }

    /// All of `goods` fit at once (a clearing's drops: they share the kinds free).
    pub fn fits_all(&self, goods: &[(Thing, u16)], space: &Space) -> bool {
        let mut trial = self.clone();
        goods.iter().all(|&(t, n)| trial.put(t, n, space) == 0)
    }

    /// Puts `n` of `thing` in (D5's order: the holders already holding it, then the first with a
    /// kind free); what doesn't fit is given back.
    pub fn put(&mut self, thing: Thing, n: u16, space: &Space) -> u16 {
        let mut left = n;
        // the holders holding it first, then those with a kind free
        for pass in [true, false] {
            for &(holder, kinds) in &space.holders {
                if left == 0 {
                    return 0;
                }
                let h = self.held.entry(holder).or_default();
                let has = h.contains_key(&thing);
                if has != pass || (!has && h.len() >= usize::from(kinds)) {
                    continue;
                }
                let have = h.entry(thing).or_insert(0);
                let fits = left.min(space.stack.saturating_sub(*have));
                *have += fits;
                left -= fits;
                if *have == 0 {
                    h.remove(&thing);
                }
            }
        }
        self.held.retain(|_, h| !h.is_empty());
        left
    }

    /// Puts `n` of `thing` in, and what doesn't fit at the house past its room (things given back:
    /// a machine picked up, an order cancelled, a stopped route's load). Nothing is lost; nothing
    /// new goes in where the house is past its room until it is under again.
    pub fn put_over(&mut self, thing: Thing, n: u16, space: &Space) {
        let left = self.put(thing, n, space);
        if left > 0 {
            let have = self.held.entry(Holder::House).or_default().entry(thing).or_insert(0);
            *have = have.saturating_add(left);
        }
    }

    /// Takes up to `n` of what `want` asks (a group: its members in the group's order), from the
    /// house first, then the crates by id. What it took, thing by thing.
    pub fn take(&mut self, want: Want, n: u16, catalog: &Catalog) -> Vec<(Thing, u16)> {
        let mut out: Vec<(Thing, u16)> = Vec::new();
        let mut left = n;
        for thing in want.things(&catalog.groups) {
            for h in self.held.values_mut() {
                if left == 0 {
                    break;
                }
                let Some(have) = h.get_mut(&thing) else { continue };
                let took = left.min(*have);
                *have -= took;
                left -= took;
                if *have == 0 {
                    h.remove(&thing);
                }
                match out.iter_mut().find(|(t, _)| *t == thing) {
                    Some((_, k)) => *k += took,
                    None => out.push((thing, took)),
                }
            }
        }
        self.held.retain(|_, h| !h.is_empty());
        out
    }

    /// Empties crate `id` into the others (it is being picked up: a crate holding things can't
    /// just go, D5). Refused (`NoRoom`, nothing changed) when the others can't take it all.
    pub(crate) fn empty_crate(&mut self, id: MachineId, space: &Space) -> Result<(), PocketError> {
        let Some(own) = self.held.get(&Holder::Crate(id)).cloned() else { return Ok(()) };
        let mut rest = self.clone();
        rest.held.remove(&Holder::Crate(id));
        let others = Space {
            holders: space.holders.iter().copied().filter(|&(h, _)| h != Holder::Crate(id)).collect(),
            stack: space.stack,
        };
        for (thing, n) in own {
            if rest.put(thing, n, &others) > 0 {
                return Err(PocketError::NoRoom);
            }
        }
        *self = rest;
        Ok(())
    }

    /// Sets a holder's count of a thing as read from the store's file (crate::file).
    pub(crate) fn set(&mut self, holder: Holder, thing: Thing, n: u16) {
        if n > 0 {
            self.held.entry(holder).or_default().insert(thing, n);
        }
    }
}

/// `cost` can be paid: the Crates and the Materials hold it together (1d).
pub fn can_pay(crates: &Crates, materials: &Materials, cost: &[(MaterialId, u16)]) -> bool {
    cost_from(crates, materials, cost).iter().all(|line| line.short == 0)
}

/// One material of a cost and where it would come from (1d's build card: "10 Planks (8 in
/// crates, 2 in your Bag)"): the Crates first, then the Materials; `short` is what neither holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostLine {
    pub material: MaterialId,
    pub count: u16,
    pub from_crates: u16,
    pub from_bag: u16,
    pub short: u16,
}

/// Where each material of `cost` would come from: the one split, for paying ([`pay`]) and for
/// the build card (crate::Pocket::cost_from).
pub fn cost_from(crates: &Crates, materials: &Materials, cost: &[(MaterialId, u16)]) -> Vec<CostLine> {
    cost.iter()
        .map(|&(material, count)| {
            let from_crates = crates.count(Thing::Material(material)).min(u32::from(count)) as u16;
            let from_bag = (count - from_crates).min(materials.count(material));
            CostLine { material, count, from_crates, from_bag, short: count - from_crates - from_bag }
        })
        .collect()
}

/// Takes `cost`, all or nothing: each material from the Crates first, then the Materials (1d).
pub fn pay(
    crates: &mut Crates,
    materials: &mut Materials,
    cost: &[(MaterialId, u16)],
    catalog: &Catalog,
) -> Result<(), PocketError> {
    if !can_pay(crates, materials, cost) {
        return Err(PocketError::NotEnough);
    }
    for line in cost_from(crates, materials, cost) {
        crates.take(Want::material(line.material), line.from_crates, catalog);
        materials.take(line.material, line.from_bag);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{APRICORN, APRICORNS, PLANKS, STONE, WOOD};

    fn space(crates: &[(u16, u16)]) -> Space {
        let mut holders = vec![(Holder::House, 2)];
        holders.extend(crates.iter().map(|&(id, k)| (Holder::Crate(id), k)));
        Space { holders, stack: 99 }
    }

    const W: Thing = Thing::Material(WOOD);
    const S: Thing = Thing::Material(STONE);
    const P: Thing = Thing::Material(PLANKS);

    #[test]
    fn a_thing_goes_where_it_is_held_first_then_to_a_kind_free() {
        let sp = space(&[(5, 1)]);
        let mut c = Crates::default();
        assert_eq!(c.put(W, 120, &sp), 0, "99 at the house, 21 in the crate");
        assert_eq!(c.held[&Holder::House][&W], 99);
        assert_eq!(c.held[&Holder::Crate(5)][&W], 21);
        assert_eq!(c.put(S, 10, &sp), 0, "the house's second kind");
        assert_eq!(c.room(P, &sp), 0, "every kind taken");
        assert_eq!(c.room_new(&sp), 0, "no holder has a kind free");
        assert_eq!(Crates::default().room_new(&sp), 2 * 99, "a stack in each holder");
        assert_eq!(c.put(P, 3, &sp), 3, "given back");
        assert_eq!(c.room(W, &sp), 78, "the crate's wood has room");
        assert_eq!(
            c.rooms(&sp),
            vec![(S, 89), (W, 78)],
            "each thing held (in `all`'s order), as `room` says"
        );
        assert_eq!(c.count(W), 120);
        assert_eq!(c.kinds_used(), 3);
    }

    #[test]
    fn put_over_keeps_what_doesnt_fit_at_the_house() {
        let sp = space(&[]);
        let mut c = Crates::default();
        c.put(W, 99, &sp);
        c.put_over(W, 5, &sp);
        assert_eq!(c.count(W), 104);
        assert_eq!(c.room(W, &sp), 0);
    }

    #[test]
    fn a_group_takes_its_members_in_order() {
        let catalog = Catalog::stand_in();
        let sp = space(&[(5, 10)]);
        let mut c = Crates::default();
        c.put(Thing::Material(APRICORNS[2]), 2, &sp);
        c.put(Thing::Material(APRICORNS[0]), 1, &sp);
        assert_eq!(c.count_want(Want::Group(APRICORN), &catalog), 3);
        let took = c.take(Want::Group(APRICORN), 2, &catalog);
        assert_eq!(took, vec![(Thing::Material(APRICORNS[0]), 1), (Thing::Material(APRICORNS[2]), 1)]);
    }

    #[test]
    fn a_crate_empties_into_the_others_or_stays() {
        let sp = space(&[(5, 2)]);
        let mut c = Crates::default();
        c.put(W, 99, &sp);
        c.put(S, 99, &sp);
        c.put(P, 4, &sp);
        assert_eq!(c.empty_crate(5, &sp), Err(PocketError::NoRoom), "the house is full");
        let mut d = Crates::default();
        d.put(W, 150, &sp);
        assert_eq!(d.empty_crate(5, &sp), Err(PocketError::NoRoom), "51 more wood don't fit at the house");
        d.take(Want::One(W), 60, &Catalog::stand_in());
        assert_eq!(d.empty_crate(5, &sp), Ok(()));
        assert_eq!(d.count(W), 90);
        assert!(!d.held.contains_key(&Holder::Crate(5)));
    }

    #[test]
    fn paying_takes_from_the_crates_first() {
        let catalog = Catalog::stand_in();
        let sp = space(&[]);
        let (mut c, mut m) = (Crates::default(), Materials::default());
        c.put(P, 8, &sp);
        m.add(PLANKS, 5);
        let line = |count, from_crates, from_bag, short| CostLine {
            material: PLANKS,
            count,
            from_crates,
            from_bag,
            short,
        };
        assert_eq!(cost_from(&c, &m, &[(PLANKS, 10)]), vec![line(10, 8, 2, 0)]);
        assert_eq!(cost_from(&c, &m, &[(PLANKS, 14)]), vec![line(14, 8, 5, 1)], "one short");
        assert_eq!(pay(&mut c, &mut m, &[(PLANKS, 14)], &catalog), Err(PocketError::NotEnough));
        assert_eq!(pay(&mut c, &mut m, &[(PLANKS, 10)], &catalog), Ok(()));
        assert_eq!((c.count(P), m.count(PLANKS)), (0, 3));
    }
}
