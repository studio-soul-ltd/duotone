//! The order the PC page shows a Place's Pokémon in (docs/POCKET_DIMENSION.md "Plan: piece 4",
//! decision 4; docs/adr/0003-store-places-have-no-fixed-slots.md).
//!
//! A Place has no slots: the store keeps only who lives where. The player picks an order and the
//! store remembers it (the file's optional section [`crate::file::TAG_VIEW`]). The sorting itself
//! is the app's: names and levels are read from the records by the game data reader, which these
//! rules don't have (crate::mon). Sorting never moves anyone between Places.

/// How the PC page orders a Place's Pokémon. The numbers are kept in the store file: append-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum PcOrder {
    /// The order they came into the store (the members' own order).
    #[default]
    Arrival = 0,
    /// Pokédex number.
    Dex = 1,
    /// Highest level first.
    Level = 2,
    /// The first type, then Pokédex number.
    Type = 3,
    /// The nickname, A to Z.
    Name = 4,
}

impl PcOrder {
    /// Every order, in its number's order.
    pub const ALL: [PcOrder; 5] =
        [PcOrder::Arrival, PcOrder::Dex, PcOrder::Level, PcOrder::Type, PcOrder::Name];

    /// The order with this number; `None` for one this version doesn't know.
    pub fn from_number(n: u8) -> Option<PcOrder> {
        PcOrder::ALL.get(usize::from(n)).copied()
    }

    /// The name the C API uses (`duo_pocket_view`'s `order`).
    pub fn key(self) -> &'static str {
        match self {
            PcOrder::Arrival => "arrival",
            PcOrder::Dex => "dex",
            PcOrder::Level => "level",
            PcOrder::Type => "type",
            PcOrder::Name => "name",
        }
    }

    /// The order with this name.
    pub fn from_key(key: &str) -> Option<PcOrder> {
        PcOrder::ALL.into_iter().find(|o| o.key() == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_names_round_trip() {
        for (n, o) in PcOrder::ALL.into_iter().enumerate() {
            assert_eq!(o as u8 as usize, n);
            assert_eq!(PcOrder::from_number(n as u8), Some(o));
            assert_eq!(PcOrder::from_key(o.key()), Some(o));
        }
        assert_eq!(PcOrder::from_number(5), None);
        assert_eq!(PcOrder::from_key("colour"), None);
    }
}
