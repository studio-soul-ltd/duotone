//! What machine boxes, routes and the Crates hold (4c-3b, docs/POCKET_DIMENSION.md "Plan: 4c-3b
//! branch 1", section 1): a [`Thing`] (a bag item or a material), a [`Want`] (one thing, or any of a
//! [`Group`]) and their packing in the store's file. Moved out of catalog.rs (review of 4c-3b
//! branch 1, finding 5).

use super::{GroupId, ItemId, MaterialId};

/// A bag item or a material: what machine boxes, routes and the Crates hold (4c-3b).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Thing {
    Item(ItemId),
    Material(MaterialId),
}

/// Material and group numbers are under this (their packed `u16` keeps the two top bits for the
/// kind: [`Thing::pack`], [`Want::pack`]).
pub const PACKED_ID_END: u16 = 0x4000;
/// A packed group's bit, and a packed item's.
const PACKED_GROUP: u16 = 0x4000;
pub(crate) const PACKED_ITEM: u16 = 0x8000;

impl Thing {
    /// One `u16` in the store's file: a material is its number (under [`PACKED_ID_END`]), an item
    /// `0x8000 | id`. Files from before 4c-3b hold only material numbers there, so they read the
    /// same.
    ///
    /// A material from [`PACKED_ID_END`] or an item from `0x8000` would be read back as another
    /// thing: the catalog refuses such numbers (crate::catalog::Catalog::check, `knows`), and the
    /// rules let in only things it knows (crate::Pocket::put_in).
    pub fn pack(self) -> u16 {
        match self {
            Thing::Material(m) => {
                debug_assert!(m < PACKED_ID_END, "a material number past the packing: {m}");
                m
            }
            Thing::Item(i) => {
                debug_assert!(i < PACKED_ITEM, "an item number past the packing: {i}");
                PACKED_ITEM | i
            }
        }
    }

    /// The thing a packed `u16` names (`None`: a group's number, not a thing).
    pub fn unpack(v: u16) -> Option<Thing> {
        match Want::unpack(v) {
            Want::One(t) => Some(t),
            Want::Group(_) => None,
        }
    }
}

/// What a recipe's input or a route asks for: one thing, or any of a group ([`Group`]: the Ball
/// Workshop's "any Apricorn", 9a).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Want {
    One(Thing),
    Group(GroupId),
}

impl Want {
    /// A material, wanted.
    pub fn material(m: MaterialId) -> Want {
        Want::One(Thing::Material(m))
    }

    /// An item, wanted.
    pub fn item(i: ItemId) -> Want {
        Want::One(Thing::Item(i))
    }

    /// The one thing it asks for (`None`: a group).
    pub fn thing(self) -> Option<Thing> {
        match self {
            Want::One(t) => Some(t),
            Want::Group(_) => None,
        }
    }

    /// One `u16` in the store's file: a thing as [`Thing::pack`], a group `0x4000 | id`.
    pub fn pack(self) -> u16 {
        match self {
            Want::One(t) => t.pack(),
            Want::Group(g) => {
                debug_assert!(g < PACKED_ID_END, "a group number past the packing: {g}");
                PACKED_GROUP | g
            }
        }
    }

    /// What a packed `u16` names (every `u16` names something: an unknown id is the catalog's to
    /// refuse).
    pub fn unpack(v: u16) -> Want {
        if v & PACKED_ITEM != 0 {
            Want::One(Thing::Item(v & !PACKED_ITEM))
        } else if v & PACKED_GROUP != 0 {
            Want::Group(v & !PACKED_GROUP)
        } else {
            Want::One(Thing::Material(v))
        }
    }

    /// `thing` is what it asks for (itself, or a member of its group among `groups`: the
    /// catalog's).
    pub fn matches(self, thing: Thing, groups: &[Group]) -> bool {
        match self {
            Want::One(t) => t == thing,
            Want::Group(g) => groups.iter().any(|grp| grp.id == g && grp.members.contains(&thing)),
        }
    }

    /// The things it may be, in order (a group's members in the group's order; one unknown
    /// group: none).
    pub fn things(self, groups: &[Group]) -> Vec<Thing> {
        match self {
            Want::One(t) => vec![t],
            Want::Group(g) => {
                groups.iter().find(|grp| grp.id == g).map_or_else(Vec::new, |grp| grp.members.clone())
            }
        }
    }
}

/// A group of things a recipe takes any of (4c-3b, 9a: the seven Apricorns), in an order: a
/// batch takes them in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: GroupId,
    /// Its name in data files: never changes.
    pub key: String,
    pub name: String,
    pub members: Vec<Thing>,
}
