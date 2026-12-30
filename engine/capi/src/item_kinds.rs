//! What kind each item is, for the Bag's and the Shop's filters (`duo_item_kind`; docs/ITEMS.md "The
//! kinds"). The list is `src/ui/item_kinds.json`, built into the library; `tools/item_kinds.py` checks at
//! each `make build` that no item of those pockets is missing.
//!
//! ```c
//! if (strcmp(duo_item_kind(4), "balls") == 0) …    // "" = no filter shows the item
//! ```

use std::collections::HashMap;
use std::ffi::{CString, c_char};
use std::sync::OnceLock;

/// The list as it is written.
const DATA: &str = include_str!("../../../src/ui/item_kinds.json");
/// The list's word for an item that no filter shows.
const NONE: &str = "none";

/// Pocket, kind, item number, name: as in the file. Rust note: serde fills it from the JSON by the
/// fields' names, and leaves out what isn't asked for (`_about`).
#[derive(serde::Deserialize)]
struct File {
    pockets: HashMap<String, HashMap<String, HashMap<u16, String>>>,
}

/// Item -> its kind; an item that no filter shows isn't in it.
fn read(json: &str) -> serde_json::Result<HashMap<u16, CString>> {
    let file: File = serde_json::from_str(json)?;
    let mut kinds = HashMap::new();
    for (kind, items) in file.pockets.into_values().flatten().filter(|(kind, _)| kind != NONE) {
        // (a kind is one of our words: no zero byte in it)
        let kind = CString::new(kind).unwrap_or_default();
        kinds.extend(items.into_keys().map(|item| (item, kind.clone())));
    }
    Ok(kinds)
}

/// The kind of an item (its number in the Bag): "balls", "hp", "status", …; "" when no filter shows it or
/// its kind isn't the item's own (a TM's is its move's). Never null; the text stays as long as the program.
#[unsafe(no_mangle)]
pub extern "C" fn duo_item_kind(item: u16) -> *const c_char {
    // Rust note: `OnceLock` reads the list the first time it's asked for and keeps it until the program
    // ends, so a pointer into it stays good.
    static KINDS: OnceLock<HashMap<u16, CString>> = OnceLock::new();
    let kinds = KINDS.get_or_init(|| read(DATA).unwrap_or_default());
    kinds.get(&item).map_or(c"", CString::as_c_str).as_ptr()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    fn kind(item: u16) -> String {
        // SAFETY: never null, and it ends with a zero (above).
        unsafe { CStr::from_ptr(duo_item_kind(item)) }.to_str().unwrap().to_owned()
    }

    #[test]
    fn the_list_is_read() {
        assert!(read(DATA).unwrap().len() > 400);
    }

    #[test]
    fn an_item_has_its_kind() {
        for (item, its) in [(4, "balls"), (57, "battle"), (682, "mega"), (690, "currency"), (79, "field")] {
            assert_eq!(kind(item), its, "{item}");
        }
        for (item, its) in [(92, "treasure"), (17, "hp"), (28, "revive"), (155, "heal"), (184, "resist")] {
            assert_eq!(kind(item), its, "{item}");
        }
    }

    #[test]
    fn one_no_filter_shows_has_none() {
        for item in [0, 164, 328, 450, u16::MAX] {
            assert_eq!(kind(item), "", "{item}");
        }
    }
}
