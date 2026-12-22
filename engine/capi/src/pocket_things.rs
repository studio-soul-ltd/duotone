//! Things as the island's cards say them (4c-3b: materials, items and groups; the Crates): one
//! [`Amount`] shape for every list the app shows (a machine's batch and boxes, a cost, a route,
//! a clearing's drops, the Crates), so the app reads them one way.

use duo_pocket::catalog::{Catalog, Thing, Want};
use serde::Serialize;

/// An amount of a thing, or of any of a group.
///
/// `thing` says what `id` is: `"material"` (the catalog's), `"item"` (the game's item number:
/// the app names it from the game's text, `name` is null) or `"group"` (any of a group: "any
/// Apricorn"). `want` is the same as one number (duo_pocket::catalog::Want::pack): what a route
/// carries, passed back as is in `add_route`.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Amount {
    pub thing: &'static str,
    pub id: u16,
    pub want: u16,
    pub name: Option<String>,
    pub count: u32,
}

/// `want`'s amount, named by `catalog` where it names it.
pub fn amount(catalog: &Catalog, want: Want, count: u32) -> Amount {
    let (thing, id) = match want {
        Want::One(Thing::Material(m)) => ("material", m),
        Want::One(Thing::Item(i)) => ("item", i),
        Want::Group(g) => ("group", g),
    };
    Amount { thing, id, want: want.pack(), name: catalog.want_name(want).map(str::to_string), count }
}

/// A list of things with their counts, as amounts.
pub fn amounts<'a, N: Copy + Into<u32> + 'a>(
    catalog: &Catalog,
    list: impl IntoIterator<Item = (&'a Thing, &'a N)>,
) -> Vec<Amount> {
    list.into_iter().map(|(&t, &n)| amount(catalog, Want::One(t), n.into())).collect()
}

/// A list of wants with their counts (a batch's inputs), as amounts.
pub fn wants(catalog: &Catalog, list: &[(Want, u16)]) -> Vec<Amount> {
    list.iter().map(|&(w, n)| amount(catalog, w, u32::from(n))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_pocket::catalog::{APRICORN, ORAN_BERRY, WOOD};

    #[test]
    fn a_thing_says_what_it_is_and_one_number_for_routes() {
        let c = Catalog::stand_in();
        let wood = amount(&c, Want::material(WOOD), 3);
        assert_eq!(
            (wood.thing, wood.id, wood.want, wood.name.as_deref(), wood.count),
            ("material", WOOD, WOOD, Some("Wood"), 3)
        );
        let berry = amount(&c, Want::item(ORAN_BERRY), 1);
        assert_eq!(
            (berry.thing, berry.want, berry.name),
            ("item", 0x8000 | ORAN_BERRY, None),
            "the app names items"
        );
        let any = amount(&c, Want::Group(APRICORN), 1);
        assert_eq!(
            (any.thing, any.want, any.name.as_deref()),
            ("group", 0x4000 | APRICORN, Some("Apricorn"))
        );
        assert_eq!(Want::unpack(any.want), Want::Group(APRICORN));
    }
}
