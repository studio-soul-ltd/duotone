//! Our own items (`src/items.json`, docs/ITEMS.md) as the rules read them: each entry with its
//! number. What an entry's fields mean is said where they are used: `currency` in
//! [`crate::currency`], `evs` (the candies) in the host's `candies`.

use anyhow::{Context, Result};
use serde_json::Value;

/// src/items.json, compiled in (a phone can't read the repository).
pub const DATA: &str = include_str!("../../../src/items.json");

/// Every item of src/items.json's text as (its number, its entry). An item's number is `first_id`
/// + its place in `items`.
pub fn rows(text: &str) -> Result<Vec<(u16, Value)>> {
    let mut v: Value = serde_json::from_str(text)?;
    let first = v.get("first_id").and_then(Value::as_u64).context("no first_id")?;
    // Rust note: `take` moves the list out of the document (leaving null there), so its entries
    // needn't be copied.
    let Value::Array(items) = v["items"].take() else { anyhow::bail!("no items") };
    (first..).zip(items).map(|(id, item)| Ok((u16::try_from(id)?, item))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_items_number_is_its_place() {
        let rows = rows(r#"{"first_id": 639, "items": [{"name": "A"}, {"name": "B"}]}"#).unwrap();
        assert_eq!(
            rows.iter().map(|(id, it)| (*id, it["name"].as_str())).collect::<Vec<_>>(),
            [(639, Some("A")), (640, Some("B"))]
        );
        assert!(super::rows("{}").is_err());
        assert!(super::rows(r#"{"first_id": 639}"#).is_err());
    }
}
