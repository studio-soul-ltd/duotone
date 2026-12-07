//! The names and tables, loaded once for every screen, and hot-reloaded when their files change.
//!
//! A [`Store`] watches one folder (the app's `build/`, next to Duotone.nds): `battle_data.tsv` and
//! the icon folders `icons/`, `item_icons/`, `type_icons/`. Every screen asks it for names
//! ([`Store::tables`]); no screen keeps its own copy. When a file changes (a new
//! `make build`, the device remaking its files) the watcher thread parses the new file in the
//! background and swaps it in only if it reads whole ([`Tables::parse`]); a broken or half-written
//! file leaves the old tables in place. The icons themselves are pictures the app's C++ loads; the
//! store only notices that a folder changed and moves [`Store::generation`] on, which tells the
//! app's one icon cache to drop its pictures.
//!
//! Not covered: the ROM, the app's own code, and a battle in progress (the engine's battle keeps
//! the data it started with).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::{Duration, SystemTime};

use crate::tables::Tables;

/// The file and folders a store watches, inside its folder.
pub const TABLES_FILE: &str = "battle_data.tsv";
pub const ICON_FOLDERS: [&str; 3] = ["icons", "item_icons", "type_icons"];

/// What a file or folder looked like (size, change time, for a folder its files' count too):
/// when this differs from last time, something changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Look {
    exists: bool,
    count: u64,
    bytes: u64,
    newest: Option<SystemTime>,
}

fn look_file(path: &Path) -> Look {
    match std::fs::metadata(path) {
        Ok(m) => Look { exists: true, count: 1, bytes: m.len(), newest: m.modified().ok() },
        Err(_) => Look::default(),
    }
}

/// A folder's files: how many, their bytes, the newest change (the folder's own change time too:
/// a file renamed in changes only that).
fn look_folder(path: &Path) -> Look {
    let Ok(entries) = std::fs::read_dir(path) else { return Look::default() };
    let mut l = look_file(path);
    l.count = 0;
    l.bytes = 0;
    for e in entries.flatten() {
        if let Ok(m) = e.metadata() {
            l.count += 1;
            l.bytes += m.len();
            // Rust note: `Option`'s `max` keeps the larger, and `None` is less than any `Some`.
            l.newest = l.newest.max(m.modified().ok());
        }
    }
    l
}

/// What came of a reload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reload {
    /// Nothing changed (or the folder has no battle_data.tsv yet).
    Unchanged,
    /// New tables or icons are in; the new generation.
    Swapped(u32),
    /// battle_data.tsv changed but doesn't read: the old tables stay. Why, in words.
    Refused(String),
}

/// The tables of one folder, shared by every screen.
pub struct Store {
    dir: PathBuf,
    tables: RwLock<Arc<Tables>>,
    /// Moves on with every swap (tables or icons); 0 = nothing loaded yet.
    generation: AtomicU32,
    /// The looks of the file and the three folders at the last check.
    looks: Mutex<[Look; 4]>,
    last_error: Mutex<Option<String>>,
}

impl Store {
    /// A store for `dir`, its tables read now (empty tables when there's no file yet; the
    /// watcher picks it up when it comes).
    ///
    /// Rust note: `Arc` ("atomically reference counted") is a pointer several threads can share;
    /// the value is freed when the last one is dropped. The watcher thread holds a `Weak` one,
    /// which doesn't keep the store alive: it stops once the store is gone.
    pub fn open(dir: impl Into<PathBuf>) -> Arc<Store> {
        let store = Arc::new(Store {
            dir: dir.into(),
            tables: RwLock::new(Arc::new(Tables::default())),
            generation: AtomicU32::new(0),
            looks: Mutex::new([Look::default(); 4]),
            last_error: Mutex::new(None),
        });
        store.reload(false);
        store
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The tables as they are now. Hold the `Arc` for as long as one screen's drawing needs a
    /// steady set; a swap meanwhile doesn't change it.
    pub fn tables(&self) -> Arc<Tables> {
        // (a lock is only "poisoned" if a thread panicked while holding it; the tables inside
        // are whole either way, so take them)
        Arc::clone(&self.tables.read().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    pub fn generation(&self) -> u32 {
        self.generation.load(Ordering::Acquire)
    }

    /// Why the last changed battle_data.tsv was refused (None once a good one is in).
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    /// Checks the files; reads battle_data.tsv again when it changed (or always, with `force`),
    /// and swaps in what reads whole. Called by the watcher every second, and by the test
    /// windows' "reload now" command with `force`.
    pub fn reload(&self, force: bool) -> Reload {
        let now = [
            look_file(&self.dir.join(TABLES_FILE)),
            look_folder(&self.dir.join(ICON_FOLDERS[0])),
            look_folder(&self.dir.join(ICON_FOLDERS[1])),
            look_folder(&self.dir.join(ICON_FOLDERS[2])),
        ];
        let before = {
            let mut looks = self.looks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *looks, now)
        };
        let tables_changed = force || now[0] != before[0];
        let icons_changed = now[1..] != before[1..];
        if tables_changed && now[0].exists {
            // read and parse outside every lock: the screens keep drawing with the old tables
            let parsed = std::fs::read_to_string(self.dir.join(TABLES_FILE))
                .map_err(|e| format!("battle_data.tsv: {e}"))
                .and_then(|text| Tables::parse(&text).map_err(|e| e.to_string()));
            match parsed {
                Ok(t) => {
                    *self.tables.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(t);
                    *self.last_error.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                    return Reload::Swapped(self.generation.fetch_add(1, Ordering::AcqRel) + 1);
                }
                Err(e) => {
                    *self.last_error.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some(e.clone());
                    if !icons_changed {
                        return Reload::Refused(e);
                    }
                }
            }
        }
        // (the first check finds the folders "changed" from nothing: nothing was drawn yet)
        let first_check = before == [Look::default(); 4];
        if icons_changed && !first_check {
            return Reload::Swapped(self.generation.fetch_add(1, Ordering::AcqRel) + 1);
        }
        Reload::Unchanged
    }

    /// Starts the watcher: a thread that calls [`Store::reload`] every `every` until the store is
    /// dropped.
    pub fn watch(self: &Arc<Self>, every: Duration) {
        let weak: Weak<Store> = Arc::downgrade(self);
        std::thread::Builder::new()
            .name("duo-reader-watch".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(every);
                    // Rust note: `upgrade` turns the `Weak` back into an `Arc` while the store
                    // still exists; None once it's gone, and the thread ends.
                    let Some(store) = weak.upgrade() else { break };
                    store.reload(false);
                }
            })
            // (a thread that can't start leaves the store working, only not watching)
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "T\t0\tNormal\nS\t1\tBulbasaur\nM\t1\tPound\t0\tphysical\t40\tadjacent\t100\t35\t0\t\nI\t1\tMaster Ball\t\t0\t0\n";

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("duo-reader-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_good_file_swaps_in_and_a_broken_one_is_refused() {
        let d = folder("swap");
        std::fs::write(d.join(TABLES_FILE), GOOD).unwrap();
        let s = Store::open(&d);
        assert_eq!(s.generation(), 1);
        assert_eq!(s.tables().species[&1].name, "Bulbasaur");
        let held = s.tables();

        std::fs::write(d.join(TABLES_FILE), GOOD.replace("Bulbasaur", "Bulbasaur!")).unwrap();
        assert_eq!(s.reload(true), Reload::Swapped(2));
        assert_eq!(s.tables().species[&1].name, "Bulbasaur!");
        assert_eq!(held.species[&1].name, "Bulbasaur", "a screen's held tables don't change under it");

        std::fs::write(d.join(TABLES_FILE), &GOOD[..GOOD.len() - 5]).unwrap();
        assert!(matches!(s.reload(true), Reload::Refused(_)));
        assert_eq!(s.tables().species[&1].name, "Bulbasaur!", "the old tables stay");
        assert!(s.last_error().unwrap().contains("cut short"));
        assert_eq!(s.generation(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn nothing_changed_is_unchanged_and_an_icon_moves_the_generation() {
        let d = folder("icons");
        std::fs::write(d.join(TABLES_FILE), GOOD).unwrap();
        std::fs::create_dir_all(d.join("icons")).unwrap();
        let s = Store::open(&d);
        assert_eq!(s.reload(false), Reload::Unchanged);
        std::fs::write(d.join("icons").join("1.png"), b"not really a picture").unwrap();
        assert_eq!(s.reload(false), Reload::Swapped(2));
        assert_eq!(s.tables().species[&1].name, "Bulbasaur", "the tables stay as they were");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn no_file_yet_is_empty_tables() {
        let d = folder("empty");
        let s = Store::open(&d);
        assert_eq!(s.generation(), 0);
        assert!(s.tables().species.is_empty());
        std::fs::write(d.join(TABLES_FILE), GOOD).unwrap();
        assert_eq!(s.reload(false), Reload::Swapped(1), "the file appearing is a change");
        let _ = std::fs::remove_dir_all(&d);
    }
}
