//! The lock on the catalog's ids (`src/pocket/catalog.lock.json`: catalog review finding 2).
//!
//! The store's file keeps a material's, group's, crop's, recipe's, upgrade's and machine's id, so
//! an id must always name the same thing. The lock lists, for each of those lists, every id ever
//! given (its place in the list) and the key it was given to. An id that has left the catalog
//! stays as a tombstone, `{"gone": "<key>"}`, so it is never given again. `make
//! pocket-catalog-lock` ([`update`]) adds new ids at the end and turns removed ones into
//! tombstones; the test ([`check`]) refuses a catalog the lock disagrees with: an id renumbered,
//! reused or skipped, or one the lock doesn't know yet.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::CatalogFile;

/// The lock built in (`src/pocket/catalog.lock.json`).
pub const LOCK_JSON: &str = include_str!("../../../../src/pocket/catalog.lock.json");

/// One id in the lock: the key it was given to, or a retired id's tombstone.
///
/// Rust note: `#[serde(untagged)]` reads whichever variant the JSON fits: a plain string is a
/// `Key`, an object `{"gone": …}` a `Gone`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum Entry {
    Key(String),
    Gone(Retired),
}

/// A retired id: what it named, kept so the id is never given again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Retired {
    gone: String,
}

/// The lock file: one list per kind of id, an entry's place being its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LockFile {
    #[serde(rename = "_doc")]
    doc: Vec<String>,
    materials: Vec<Entry>,
    groups: Vec<Entry>,
    crops: Vec<Entry>,
    recipes: Vec<Entry>,
    upgrades: Vec<Entry>,
    machines: Vec<Entry>,
}

/// Every id the catalog file gives now, with its key, list by list (the lock's order).
fn ids_now(f: &CatalogFile) -> [(&'static str, Vec<(u16, &str)>); 6] {
    [
        ("materials", f.materials.iter().map(|m| (m.id, m.key.as_str())).collect()),
        ("groups", f.groups.iter().map(|g| (g.id, g.key.as_str())).collect()),
        ("crops", f.crops.iter().map(|c| (c.id, c.key.as_str())).collect()),
        ("recipes", f.recipes.iter().map(|r| (r.id, r.key.as_str())).collect()),
        ("upgrades", f.upgrades.iter().map(|u| (u.id, u.key.as_str())).collect()),
        ("machines", f.machines.iter().map(|m| (m.id, m.key.as_str())).collect()),
    ]
}

impl LockFile {
    /// The lock's lists, in [`ids_now`]'s order.
    fn lists_mut(&mut self) -> [&mut Vec<Entry>; 6] {
        [
            &mut self.materials,
            &mut self.groups,
            &mut self.crops,
            &mut self.recipes,
            &mut self.upgrades,
            &mut self.machines,
        ]
    }
}

/// One list's lock brought up to the catalog: locked ids kept (a removed one becomes a
/// tombstone), new ids added after the last locked one, in order. Refuses a locked id that now
/// names another key, a tombstone's id given again, and a gap before a new id.
fn settle(what: &str, locked: &[Entry], now: &[(u16, &str)]) -> Result<Vec<Entry>, String> {
    let now: BTreeMap<u16, &str> = now.iter().copied().collect();
    let mut out = Vec::with_capacity(locked.len());
    for (id, entry) in (0u16..).zip(locked) {
        out.push(match (entry, now.get(&id)) {
            (Entry::Key(was), Some(&key)) if was == key => entry.clone(),
            (Entry::Key(was), Some(key)) => {
                return Err(format!(
                    "{what} {id} was {was:?} and is now {key:?}: an id is never renumbered or reused (give {key:?} the next id)"
                ));
            }
            (Entry::Key(was), None) => Entry::Gone(Retired { gone: was.clone() }),
            (Entry::Gone(r), Some(key)) => {
                return Err(format!(
                    "{what} {id} was {:?}, retired: its id is never given again (give {key:?} the next id)",
                    r.gone
                ));
            }
            (Entry::Gone(_), None) => entry.clone(),
        });
    }
    let first_new = u16::try_from(locked.len()).map_err(|_| format!("{what}: too many ids"))?;
    for (&id, &key) in now.range(first_new..) {
        if usize::from(id) != out.len() {
            return Err(format!("{what} {id} ({key:?}): the next id is {}", out.len()));
        }
        out.push(Entry::Key(key.to_string()));
    }
    Ok(out)
}

/// The lock brought up to `catalog_json` (both files' text), or why it can't be.
fn settled(catalog_json: &str, lock_json: &str) -> Result<(LockFile, LockFile), String> {
    let file: CatalogFile =
        serde_json::from_str(catalog_json).map_err(|e| format!("the island's catalog: {e}"))?;
    let lock: LockFile = serde_json::from_str(lock_json).map_err(|e| format!("the catalog's lock: {e}"))?;
    let mut new = lock.clone();
    for ((what, now), list) in ids_now(&file).into_iter().zip(new.lists_mut()) {
        *list = settle(what, list, &now)?;
    }
    Ok((lock, new))
}

/// Checks the catalog against its lock: every locked id still names its key or stays retired,
/// and the lock knows every id (else: run `make pocket-catalog-lock`).
pub fn check(catalog_json: &str, lock_json: &str) -> Result<(), String> {
    let (lock, new) = settled(catalog_json, lock_json)?;
    if lock == new {
        Ok(())
    } else {
        Err("the catalog's lock is behind the catalog (a new or removed id): run `make pocket-catalog-lock`"
            .into())
    }
}

/// The lock's new text for `catalog_json` (`make pocket-catalog-lock`), or why the catalog can't
/// be locked (a renumbered or reused id).
pub fn update(catalog_json: &str, lock_json: &str) -> Result<String, String> {
    let (_, new) = settled(catalog_json, lock_json)?;
    let text = serde_json::to_string_pretty(&new).map_err(|e| e.to_string())?;
    Ok(text + "\n")
}

/// The key the built-in lock gave upgrade `id` to, whether the catalog still has it or it is
/// retired (`None`: never given). The rules' stand-in keeps upgrades the game's catalog dropped
/// (their rules are tested on it), so the test that its ids name the same things asks the lock.
#[cfg(test)]
pub(crate) fn upgrade_ever(id: u16) -> Option<String> {
    let lock: LockFile = serde_json::from_str(LOCK_JSON).ok()?;
    lock.upgrades.get(usize::from(id)).map(|e| match e {
        Entry::Key(k) => k.clone(),
        Entry::Gone(r) => r.gone.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(list: &[&str]) -> Vec<Entry> {
        list.iter().map(|k| Entry::Key((*k).into())).collect()
    }

    #[test]
    fn new_ids_are_added_at_the_end_and_removed_ones_retired() {
        let locked = keys(&["stone", "wood"]);
        let out = settle("materials", &locked, &[(1, "wood"), (2, "clay")]).unwrap();
        assert_eq!(
            out,
            vec![
                Entry::Gone(Retired { gone: "stone".into() }),
                Entry::Key("wood".into()),
                Entry::Key("clay".into())
            ]
        );
    }

    #[test]
    fn a_renumbered_reused_or_skipped_id_is_refused() {
        let locked = vec![Entry::Key("stone".into()), Entry::Gone(Retired { gone: "cart".into() })];
        let e = settle("materials", &locked, &[(0, "wood")]).unwrap_err();
        assert!(e.contains("materials 0 was \"stone\" and is now \"wood\""), "{e}");
        let e = settle("upgrades", &locked, &[(0, "stone"), (1, "seat")]).unwrap_err();
        assert!(e.contains("retired"), "{e}");
        let e = settle("crops", &locked, &[(0, "stone"), (3, "sitrus")]).unwrap_err();
        assert!(e.contains("the next id is 2"), "{e}");
    }

    #[test]
    fn the_built_in_catalog_is_locked() {
        assert_eq!(check(super::super::CATALOG_JSON, LOCK_JSON), Ok(()));
    }

    #[test]
    fn a_lock_behind_the_catalog_is_refused() {
        let mut lock: LockFile = serde_json::from_str(LOCK_JSON).unwrap();
        lock.machines.pop();
        let behind = serde_json::to_string(&lock).unwrap();
        assert!(check(super::super::CATALOG_JSON, &behind).unwrap_err().contains("make pocket-catalog-lock"));
        assert_eq!(
            update(super::super::CATALOG_JSON, &behind).unwrap(),
            update(super::super::CATALOG_JSON, LOCK_JSON).unwrap()
        );
    }
}
