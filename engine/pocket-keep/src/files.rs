//! The files that belong to one save: the `.sav`, its store file and the store file's backup.
//!
//! **The naming rule** (the one place the app knows it; tools/save_files.py is the tools' copy,
//! and both tests pin the same examples): the store file is the `.sav`'s name with its last
//! `.sav` part (followed by the end or a `.`) replaced by `.pocket`, whatever follows kept; the
//! backup is the store file's name + `.bak`. A name without such a part gets `.pocket` added.
//!
//! | save | store file | backup |
//! |---|---|---|
//! | `Duotone.sav` | `Duotone.pocket` | `Duotone.pocket.bak` |
//! | `Duotone.slot2.sav` | `Duotone.slot2.pocket` | `Duotone.slot2.pocket.bak` |
//! | `Duotone.slot2.sav.2` (a second window's) | `Duotone.slot2.pocket.2` | `Duotone.slot2.pocket.2.bak` |
//! | `Duotone.sav.deleted-20261211-101500` | `Duotone.pocket.deleted-20261211-101500` | `….bak` |
//!
//! So a save renamed by [`rename_save`] takes its store with it under the matching names (a
//! deleted save's store is deleted, renamed, the same way), and an import's store
//! ([`crate::Keeper::import`], [`bring_store`]) comes under this save's names.
//!
//! Two more names, used only by the keeper: a write's temporary file (the file + `.tmp`) and a
//! kept copy (any of the files + `.kept-<event>-<UTC date>-<time>`, or `.kept-<event>.<part>-…`
//! for a second copy of one file in one event, [`SetAside`]). **Nothing here deletes a store
//! file:** one that must leave its name is moved aside as a kept copy
//! ([`keep_aside`]). Only old kept copies are ever deleted: a slot keeps those of its newest
//! [`KEPT_EVENTS`] set-asides ([`prune_kept`], Playwright 2026-12-11).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Kept;

/// One save's files. Only the paths: whether each exists is asked when needed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveFiles {
    pub sav: PathBuf,
    pub pocket: PathBuf,
    pub backup: PathBuf,
}

impl SaveFiles {
    /// The files that go with the save at `sav`.
    pub fn of(sav: &Path) -> SaveFiles {
        let name = sav.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        // Rust note: `match_indices` gives every place the text occurs; `rfind`-like, the last
        // one that is a whole part of the name ("my.save" has none) is taken.
        let part = name
            .match_indices(".sav")
            .map(|(at, _)| at)
            .filter(|&at| name[at + 4..].is_empty() || name[at + 4..].starts_with('.'))
            .last();
        let pocket_name = match part {
            Some(at) => format!("{}.pocket{}", &name[..at], &name[at + ".sav".len()..]),
            None => format!("{name}.pocket"),
        };
        let pocket = sav.with_file_name(pocket_name);
        SaveFiles { sav: sav.to_path_buf(), backup: with_suffix(&pocket, ".bak"), pocket }
    }

    /// All three, the save first.
    pub fn all(&self) -> [&Path; 3] {
        [&self.sav, &self.pocket, &self.backup]
    }

    /// Where a write goes before it's renamed into place.
    pub(crate) fn temporary(&self) -> PathBuf {
        with_suffix(&self.pocket, ".tmp")
    }
}

/// `path` with `suffix` added to its file name.
pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// Rename a save and its store (a deleted save kept as `<save>.deleted-<date>`). The store
/// files go first, the save last. A store file the source lacks but the destination has is moved
/// aside there ([`keep_aside`]), never deleted, so the save there never meets another game's
/// store. If a rename fails, the ones already made are undone (best effort), so a save is never
/// left without its store. Renaming a save onto itself does nothing.
pub fn rename_save(from: &Path, to: &Path) -> io::Result<()> {
    if same_file(from, to) {
        return Ok(());
    }
    let (a, b) = (SaveFiles::of(from), SaveFiles::of(to));
    let event = SetAside::next(&b, unix_now());
    // every rename made, to undo on a failure
    let mut done: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut step = |x: &Path, y: &Path| -> io::Result<()> {
        if x.exists() {
            fs::rename(x, y)?;
            done.push((x.to_path_buf(), y.to_path_buf()));
        } else if y.exists() {
            let kept = keep_aside(y, &event, Aside::Move)?;
            done.push((y.to_path_buf(), kept));
        }
        Ok(())
    };
    let result = [(&a.pocket, &b.pocket), (&a.backup, &b.backup), (&a.sav, &b.sav)]
        .into_iter()
        .try_for_each(|(x, y)| step(x, y));
    if result.is_err() {
        // (a failure to undo leaves the file under its new name: still on disk, never lost)
        for (x, y) in done.iter().rev() {
            let _ = fs::rename(y, x);
        }
    }
    result
}

/// Bring the store files of the save `from` under the save `to`'s names (an import, or a save
/// that starts as a copy of another: the save's own bytes are the caller's). The destination ends
/// with exactly the source's store files, and nothing of its own is lost:
/// - first each store file the destination has is copied aside ([`keep_aside`]; one with the
///   same bytes as the file replacing it needs none); if a copy fails, nothing is replaced;
/// - then the backup, then the store file: each source file is copied to `<dest>.tmp`, flushed
///   and renamed into place; a destination file the source lacks is moved aside onto its copy.
///   (The backup goes first, so a cut between the two leaves the old store file beside the old
///   save, which still loads it.)
///
/// `kept` gets each copy kept aside (also when a later step fails), all under `event`.
pub(crate) fn bring_store(
    from: &SaveFiles,
    to: &SaveFiles,
    event: &SetAside,
    kept: &mut Vec<Kept>,
) -> io::Result<()> {
    if same_file(&from.sav, &to.sav) {
        return Ok(());
    }
    let pairs = [(&from.backup, &to.backup), (&from.pocket, &to.pocket)];
    for (src, dst) in pairs {
        if dst.exists() && !same_bytes(src, dst) {
            kept.push(Kept { copy: keep_aside(dst, event, Aside::Copy)?, of: dst.clone() });
        }
    }
    for (src, dst) in pairs {
        if src.exists() {
            write_new(&with_suffix(dst, ".tmp"), &fs::read(src)?)?;
            fs::rename(with_suffix(dst, ".tmp"), dst)?;
        } else if dst.exists() {
            keep_aside(dst, event, Aside::Move)?;
        }
    }
    sync_folder(&to.pocket);
    Ok(())
}

/// Replace the file at `path` with `bytes`, crash-safe: written to `<path>.tmp`, flushed, renamed
/// into place, the folder flushed. A cut leaves the old file or the new one, never half of one.
pub(crate) fn write_replacing(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = with_suffix(path, ".tmp");
    write_new(&tmp, bytes)?;
    fs::rename(&tmp, path)?;
    sync_folder(path);
    Ok(())
}

/// Write `bytes` to a new file at `path` (replacing one there) and flush them to the disk, so a
/// rename that follows never names a half-written file.
pub(crate) fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut f = fs::File::create(path)?;
    f.write_all(bytes)?;
    f.sync_all()
}

/// Flush the folder holding `path`, so renames in it are on the disk (POSIX: a rename lives in
/// the folder's entries). Windows has no such call and keeps renames itself.
pub(crate) fn sync_folder(path: &Path) {
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && let Ok(d) = fs::File::open(if dir.as_os_str().is_empty() { Path::new(".") } else { dir })
    {
        // (a failure here leaves the renames to the system's own flush: nothing to undo)
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Whether two paths name one file (the same text, or both resolve to one existing file).
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

/// Whether two files both exist and hold the same bytes (the length first, so most differing
/// files are told apart without reading them).
fn same_bytes(a: &Path, b: &Path) -> bool {
    let len = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
    match (len(a), len(b)) {
        (Some(x), Some(y)) if x == y => matches!((fs::read(a), fs::read(b)), (Ok(x), Ok(y)) if x == y),
        _ => false,
    }
}

/// How [`keep_aside`] keeps a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Aside {
    /// A copy: the file stays where it is (`open`, before anything may write over it).
    Copy,
    /// Moved: the file leaves its name (a file that must go, never deleted).
    Move,
}

/// One set-aside event: every file one open, import, copied save or rename keeps aside in a slot
/// shares its number, and the number orders the slot's events ([`prune_kept`]).
///
/// **Kept names:** `<file>.kept-<event>-<UTC date>-<time>`, for example
/// `Duotone.slot2.pocket.kept-4-20261211-101500`. The event number is one above the highest any
/// kept copy of the slot (its `.pocket` and `.pocket.bak`) carries, so it only goes up, whatever
/// the clock says; the date is for people. One event can keep the same file twice (an import
/// keeps the slot's old `.pocket` as it brings the imported one, then the open may keep the
/// imported one: re-review 3, M1): the second copy is `<file>.kept-<event>.2-<date>-<time>`, the
/// next `.3`, and so on. Only names of exactly these shapes are the keeper's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SetAside {
    number: u64,
    stamp: String,
}

impl SetAside {
    /// The next event for `files`' slot, stamped `unix_seconds` (called once per open, import
    /// or rename, so all its copies are one event).
    pub(crate) fn next(files: &SaveFiles, unix_seconds: u64) -> SetAside {
        let highest =
            [&files.pocket, &files.backup].into_iter().flat_map(|f| kept_copies(f)).map(|(n, _)| n).max();
        SetAside { number: highest.map_or(1, |n| n.saturating_add(1)), stamp: utc_stamp(unix_seconds) }
    }

    /// This event's kept name for `path`'s `part`-th copy (1: the first, which has no part).
    fn name_for(&self, path: &Path, part: u32) -> PathBuf {
        let part = if part > 1 { format!(".{part}") } else { String::new() };
        with_suffix(path, &format!(".kept-{}{part}-{}", self.number, self.stamp))
    }
}

/// How many copies of one file one event may keep (an import keeps at most two: the slot's old
/// file and the brought one; the bound only stops a loop over a folder full of taken names).
const PARTS: u32 = 9;

/// Keep `path` aside under `event`'s kept name and give the kept copy's path. When a kept copy
/// of it with the same bytes is already there (the same file met again at every start until the
/// next write), no new one is made: a copy does nothing and a move renames the file onto that
/// copy (the same bytes: nothing lost). Otherwise the copy takes the event's first free name for
/// `path` (part 1, then `.2`, …): a kept name already taken is never written over (an error once
/// [`PARTS`] are taken).
pub(crate) fn keep_aside(path: &Path, event: &SetAside, how: Aside) -> io::Result<PathBuf> {
    if let Some((_, earlier)) = kept_copies(path).into_iter().find(|(_, k)| same_bytes(path, k)) {
        if how == Aside::Move {
            fs::rename(path, &earlier)?;
        }
        return Ok(earlier);
    }
    let Some(to) = (1..=PARTS).map(|part| event.name_for(path, part)).find(|to| !to.exists()) else {
        let first = event.name_for(path, 1);
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} and its {} further parts are taken", first.display(), PARTS - 1),
        ));
    };
    match how {
        Aside::Copy => fs::copy(path, &to).map(drop)?,
        Aside::Move => fs::rename(path, &to)?,
    }
    Ok(to)
}

/// The keeper's kept copies of `path` beside it (names [`SetAside`] makes, nothing else), with
/// their event numbers.
fn kept_copies(path: &Path) -> Vec<(u64, PathBuf)> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else { return Vec::new() };
    let prefix = format!("{}.kept-", name.to_string_lossy());
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    // Rust note: `flatten` on an iterator of `Result`s keeps the `Ok` values and skips errors.
    let mut v: Vec<(u64, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            Some((kept_number(name.strip_prefix(&prefix)?)?, e.path()))
        })
        .collect();
    v.sort();
    v
}

/// The event number of a kept name's part after `.kept-`, when it is exactly
/// `<number>-<8 digits>-<6 digits>` or `<number>.<part>-<8 digits>-<6 digits>` with a part of 2
/// to [`PARTS`] (None for any other name: never the keeper's).
fn kept_number(rest: &str) -> Option<u64> {
    let mut fields = rest.split('-');
    let (event, date, time) = (fields.next()?, fields.next()?, fields.next()?);
    let digits = |s: &str, len: Option<usize>| {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && len.is_none_or(|n| s.len() == n)
    };
    // Rust note: `split_once` splits at the first `.`, giving None when there is none.
    let (number, part_ok) = match event.split_once('.') {
        None => (event, true),
        Some((number, part)) => {
            (number, digits(part, Some(1)) && part.parse::<u32>().is_ok_and(|p| (2..=PARTS).contains(&p)))
        }
    };
    let shaped = fields.next().is_none()
        && part_ok
        && digits(number, None)
        && number.len() <= 19
        && digits(date, Some(8))
        && digits(time, Some(6));
    if shaped { number.parse().ok() } else { None }
}

/// How many set-aside events' kept copies a slot keeps (Playwright, 2026-12-11: "keep the
/// newest 3 per save slot and delete older ones").
pub const KEPT_EVENTS: usize = 3;

/// Delete the kept copies of `files`' slot older than its newest [`KEPT_EVENTS`] set-aside
/// events, never one named in `protect` (the copies the caller just reported; compared by file
/// name, since every candidate is in the save's folder). Gives a line for each copy that
/// couldn't be deleted. **The only code that deletes a player's file**, so strict:
/// - **Ordered by the event number** in the name ([`SetAside`]), which only goes up: a clock set
///   back can't make the newest copies look old. (Not by the time: a phone's clock may be wrong;
///   not by the files' modified time: a copy or a rename keeps the source's.)
/// - **An event is one number**: everything one open, import, copied save or rename keeps aside
///   (the `.pocket`, the `.pocket.bak`, and a second copy of either, `….kept-<event>.2-…`) is one
///   event, so an import never pushes out more of the slot's older copies than an open does. (A copy reused for its identical bytes keeps its old number, so its
///   partner from that old event may go: what is kept is still the newest 3 events' copies.)
/// - **Only the keeper's names:** a name not exactly `<file>.kept-<number>[.<part>]-<date>-<time>`
///   (`… (copy)`, `….txt`, older shapes) is never deleted, and only this slot's files count (the
///   prefix is the slot's own `.pocket.kept-` / `.pocket.bak.kept-`: slot 1's never match slot
///   10's; a second window's `….pocket.2` is a slot of its own).
pub(crate) fn prune_kept(files: &SaveFiles, protect: &[PathBuf]) -> Vec<String> {
    let protected: Vec<&std::ffi::OsStr> = protect.iter().filter_map(|p| p.file_name()).collect();
    let copies: Vec<(u64, PathBuf)> =
        [&files.pocket, &files.backup].into_iter().flat_map(|f| kept_copies(f)).collect();
    let mut events: Vec<u64> = copies.iter().map(|(n, _)| *n).collect();
    events.sort_unstable_by(|a, b| b.cmp(a));
    events.dedup();
    let Some(&oldest_kept) = events.get(KEPT_EVENTS.saturating_sub(1)) else { return Vec::new() };
    copies
        .iter()
        .filter(|(n, path)| *n < oldest_kept && !path.file_name().is_some_and(|f| protected.contains(&f)))
        .filter_map(|(_, path)| {
            fs::remove_file(path).err().map(|e| format!("{}: not deleted ({e})", path.display()))
        })
        .collect()
}

/// The time now, in seconds since 1970 (0 if the clock is before it).
pub(crate) fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `YYYYMMDD-HHMMSS` in UTC for a Unix time (the civil calendar from days since 1970: Howard
/// Hinnant's `civil_from_days`, valid for every date a file can carry).
fn utc_stamp(unix_seconds: u64) -> String {
    let days = (unix_seconds / 86_400) as i64;
    let secs = unix_seconds % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}{month:02}{day:02}-{:02}{:02}{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The naming rule's examples (tests/test_save_files.py pins the same ones).
    #[test]
    fn the_naming_rule() {
        let cases = [
            ("Duotone.sav", "Duotone.pocket", "Duotone.pocket.bak"),
            ("Duotone.slot2.sav", "Duotone.slot2.pocket", "Duotone.slot2.pocket.bak"),
            ("Duotone.slot2.sav.2", "Duotone.slot2.pocket.2", "Duotone.slot2.pocket.2.bak"),
            (
                "Duotone.sav.deleted-20261211-101500",
                "Duotone.pocket.deleted-20261211-101500",
                "Duotone.pocket.deleted-20261211-101500.bak",
            ),
            ("my.save.file", "my.save.file.pocket", "my.save.file.pocket.bak"),
        ];
        for (sav, pocket, backup) in cases {
            let f = SaveFiles::of(&Path::new("/saves").join(sav));
            assert_eq!(f.pocket, Path::new("/saves").join(pocket), "{sav}");
            assert_eq!(f.backup, Path::new("/saves").join(backup), "{sav}");
        }
    }

    #[test]
    fn stamps_are_utc_calendar_times() {
        assert_eq!(utc_stamp(0), "19700101-000000");
        assert_eq!(utc_stamp(951_782_400), "20000229-000000"); // a leap day
        assert_eq!(utc_stamp(1_796_985_296), "20261211-103456");
    }

    /// The names in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn a_store_brought_over_keeps_the_old_aside() {
        let dir = tempfile::tempdir().unwrap();
        let (fa, fb) = (SaveFiles::of(&dir.path().join("A.sav")), SaveFiles::of(&dir.path().join("B.sav")));
        fs::write(&fa.pocket, "store a").unwrap();
        fs::write(&fb.sav, "save b").unwrap();
        fs::write(&fb.pocket, "store b").unwrap();
        fs::write(&fb.backup, "backup b").unwrap();
        let mut kept = Vec::new();
        bring_store(&fa, &fb, &SetAside::next(&fb, 0), &mut kept).unwrap();
        assert_eq!(fs::read_to_string(&fb.pocket).unwrap(), "store a");
        assert!(!fb.backup.exists(), "B's old backup belonged to another store");
        assert_eq!(fs::read_to_string(&fb.sav).unwrap(), "save b", "the save is the caller's");
        assert!(fa.pocket.exists());
        // both of B's old files are kept aside, byte for byte; no .tmp left
        let of: Vec<&Path> = kept.iter().map(|k| k.of.as_path()).collect();
        assert_eq!(of, [fb.backup.as_path(), fb.pocket.as_path()]);
        assert_eq!(fs::read_to_string(&kept[0].copy).unwrap(), "backup b");
        assert_eq!(fs::read_to_string(&kept[1].copy).unwrap(), "store b");
        assert_eq!(
            names(dir.path()),
            [
                "A.pocket",
                "B.pocket",
                "B.pocket.bak.kept-1-19700101-000000",
                "B.pocket.kept-1-19700101-000000",
                "B.sav"
            ]
        );
        // onto itself: nothing
        bring_store(&fa, &fa, &SetAside::next(&fa, 0), &mut kept).unwrap();
        assert_eq!(fs::read_to_string(&fa.pocket).unwrap(), "store a");
    }

    #[test]
    fn a_source_without_store_files_deletes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (fa, fb) = (SaveFiles::of(&dir.path().join("A.sav")), SaveFiles::of(&dir.path().join("B.sav")));
        fs::write(&fb.pocket, "store b").unwrap();
        fs::write(&fb.backup, "backup b").unwrap();
        let mut kept = Vec::new();
        bring_store(&fa, &fb, &SetAside::next(&fb, 0), &mut kept).unwrap();
        assert!(!fb.pocket.exists() && !fb.backup.exists(), "the slot ends with the source's (none)");
        assert_eq!(kept.len(), 2);
        assert_eq!(fs::read_to_string(&kept[0].copy).unwrap(), "backup b");
        assert_eq!(fs::read_to_string(&kept[1].copy).unwrap(), "store b");
        assert_eq!(names(dir.path()).len(), 2, "moved onto their copies: one copy each");
    }

    /// A slot's store file that can't be read can't be kept aside: nothing is replaced.
    #[cfg(unix)]
    #[test]
    fn a_failed_copy_aside_replaces_nothing() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let (fa, fb) = (SaveFiles::of(&dir.path().join("A.sav")), SaveFiles::of(&dir.path().join("B.sav")));
        fs::write(&fa.pocket, "store a").unwrap();
        fs::write(&fb.pocket, "store b").unwrap();
        fs::set_permissions(&fb.pocket, fs::Permissions::from_mode(0o000)).unwrap();
        let mut kept = Vec::new();
        let r = bring_store(&fa, &fb, &SetAside::next(&fb, 0), &mut kept);
        fs::set_permissions(&fb.pocket, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(r.is_err());
        assert!(kept.is_empty());
        assert_eq!(fs::read_to_string(&fb.pocket).unwrap(), "store b", "not replaced");
    }

    #[test]
    fn the_same_file_is_kept_aside_once() {
        let dir = tempfile::tempdir().unwrap();
        let f = SaveFiles::of(&dir.path().join("Duotone.sav"));
        let p = &f.pocket;
        fs::write(p, "one").unwrap();
        let first = keep_aside(p, &SetAside::next(&f, 0), Aside::Copy).unwrap();
        assert_eq!(first, dir.path().join("Duotone.pocket.kept-1-19700101-000000"));
        assert_eq!(keep_aside(p, &SetAside::next(&f, 60), Aside::Copy).unwrap(), first, "the same bytes");
        fs::write(p, "two").unwrap();
        let second = keep_aside(p, &SetAside::next(&f, 60), Aside::Copy).unwrap();
        assert_eq!(second, dir.path().join("Duotone.pocket.kept-2-19700101-000100"), "a new event");
        // a move onto the identical copy: the file leaves, nothing new appears
        assert_eq!(keep_aside(p, &SetAside::next(&f, 120), Aside::Move).unwrap(), second);
        assert!(!p.exists());
        assert_eq!(names(dir.path()).len(), 2);
        // a backup's copies are its own, numbered with the slot's events
        fs::write(&f.backup, "one").unwrap();
        assert_eq!(
            keep_aside(&f.backup, &SetAside::next(&f, 0), Aside::Copy).unwrap(),
            dir.path().join("Duotone.pocket.bak.kept-3-19700101-000000")
        );
        // a kept name already taken is never written over: a second copy of the file in the same
        // event takes the next part (re-review 3, M1), and once every part is taken, an error
        fs::write(&f.backup, "three").unwrap();
        let event = SetAside::next(&f, 0);
        fs::write(event.name_for(&f.backup, 1), "someone's").unwrap();
        assert_eq!(
            keep_aside(&f.backup, &event, Aside::Copy).unwrap(),
            dir.path().join("Duotone.pocket.bak.kept-4.2-19700101-000000")
        );
        assert_eq!(fs::read_to_string(event.name_for(&f.backup, 1)).unwrap(), "someone's");
        for part in 3..=PARTS {
            fs::write(event.name_for(&f.backup, part), format!("part {part}")).unwrap();
        }
        fs::write(&f.backup, "four").unwrap();
        assert_eq!(
            keep_aside(&f.backup, &event, Aside::Copy).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read_to_string(event.name_for(&f.backup, PARTS)).unwrap(), format!("part {PARTS}"));
        assert_eq!(SetAside::next(&f, 0).number, 5, "parts are one event");
    }

    #[test]
    fn a_failed_rename_is_undone() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("Duotone.sav");
        let fa = SaveFiles::of(&a);
        for p in fa.all() {
            fs::write(p, "x").unwrap();
        }
        // the save's new name is a folder that isn't empty: its rename fails after the store's
        let to = dir.path().join("Gone.sav");
        fs::create_dir(&to).unwrap();
        fs::write(to.join("inside"), "y").unwrap();
        assert!(rename_save(&a, &to).is_err());
        assert!(fa.all().iter().all(|p| p.exists()), "the store files came back to the save");
        let fb = SaveFiles::of(&to);
        assert!(!fb.pocket.exists() && !fb.backup.exists());
    }

    #[test]
    fn a_rename_moves_all_three() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("Duotone.slot3.sav");
        let gone = dir.path().join("Duotone.slot3.sav.deleted-20261211-101500");
        let fa = SaveFiles::of(&a);
        for p in fa.all() {
            fs::write(p, p.to_string_lossy().as_bytes()).unwrap();
        }
        rename_save(&a, &gone).unwrap();
        assert!(fa.all().iter().all(|p| !p.exists()));
        let fg = SaveFiles::of(&gone);
        assert_eq!(fs::read_to_string(&fg.pocket).unwrap(), fa.pocket.to_string_lossy());
        assert_eq!(fs::read_to_string(&fg.backup).unwrap(), fa.backup.to_string_lossy());
    }

    #[test]
    fn only_the_keepers_exact_names_count() {
        assert_eq!(kept_number("4-20261211-101500"), Some(4));
        assert_eq!(kept_number("12-19700101-000000"), Some(12));
        assert_eq!(kept_number("4.2-20261211-101500"), Some(4), "a second copy in event 4");
        assert_eq!(kept_number("4.9-20261211-101500"), Some(4));
        for odd in [
            "4.1-20261211-101500",
            "4.0-20261211-101500",
            "4.02-20261211-101500",
            "4.10-20261211-101500",
            "4.-20261211-101500",
            ".2-20261211-101500",
            "4.2.3-20261211-101500",
            "4.x-20261211-101500",
            "20261211-101500",
            "4-20261211-101500 (copy)",
            "4-20261211-101500.txt",
            "4-20261211-101500-2",
            "4-2026121-101500",
            "-20261211-101500",
            "x-20261211-101500",
            "4-20261211-1015000",
            "99999999999999999999-20261211-101500",
            "",
        ] {
            assert_eq!(kept_number(odd), None, "{odd}");
        }
    }

    /// One folder with what pruning must tell apart (re-review 2, L1 to L3): the slot's own
    /// events, slot 10 beside slot 1, a second window's files, names not the keeper's, and a clock
    /// set back (event 5 is stamped years before event 1).
    #[test]
    fn a_slot_keeps_its_newest_three_set_asides() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let f = SaveFiles::of(&d.join("Duotone.slot1.sav"));
        let part = |path: &Path, n: u64, t: u64, p: u32| {
            SetAside { number: n, stamp: utc_stamp(t) }.name_for(path, p)
        };
        let at = |path: &Path, n: u64, t: u64| part(path, n, t, 1);
        let year = 365 * 86_400;
        // events 1 to 5; 1 and 3 kept both files; the clock went back before 4 and 5
        for (n, t, both) in [
            (1, 50 * year, true),
            (2, 51 * year, false),
            (3, 52 * year, true),
            (4, 10 * year, false),
            (5, 11 * year, false),
        ] {
            fs::write(at(&f.pocket, n, t), format!("p{n}")).unwrap();
            if both {
                fs::write(at(&f.backup, n, t), format!("b{n}")).unwrap();
            }
        }
        // events 2 and 3 also kept a second copy of the .pocket (an import's bring, then its open)
        fs::write(part(&f.pocket, 2, 51 * year, 2), "p2 again").unwrap();
        fs::write(part(&f.pocket, 3, 52 * year, 2), "p3 again").unwrap();
        let others = [
            "Duotone.slot10.pocket.kept-1-19700101-000000",  // slot 10's
            "Duotone.slot1.pocket.2.kept-1-19700101-000000", // the second window's
            "Duotone.slot1.pocket.kept-1-20200101-000000 (copy)",
            "Duotone.slot1.pocket.kept-1-20200101-000000.txt",
            "Duotone.slot1.pocket.kept-20200101-000000", // an older shape
            "Duotone.slot1.pocket.kept-by-hand",
        ];
        for o in others {
            fs::write(d.join(o), "not this slot's to delete").unwrap();
        }
        // event 1's .pocket copy is this open's (reported), named by file name alone (a save path
        // with no folder gives copies as bare names)
        let protect = [PathBuf::from(at(&f.pocket, 1, 50 * year).file_name().unwrap())];
        assert!(prune_kept(&f, &protect).is_empty());
        let mut want: Vec<String> = others.iter().map(ToString::to_string).collect();
        want.extend(
            [
                at(&f.pocket, 1, 50 * year), // protected
                at(&f.backup, 3, 52 * year),
                at(&f.pocket, 3, 52 * year),
                part(&f.pocket, 3, 52 * year, 2), // a part of event 3 stays with it
                at(&f.pocket, 4, 10 * year),      // newest events, whatever their dates
                at(&f.pocket, 5, 11 * year),
            ]
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned()),
        );
        want.sort();
        assert_eq!(
            names(d),
            want,
            "events 3, 4, 5 stay with the protected copy; events 1 (backup) and 2 (both parts) go"
        );
        // the next event goes on from the highest number, not the clock
        assert_eq!(SetAside::next(&f, 0).number, 6);
        // fewer than three events: nothing goes
        let dir2 = tempfile::tempdir().unwrap();
        let g = SaveFiles::of(&dir2.path().join("Duotone.sav"));
        fs::write(at(&g.pocket, 1, 0), "x").unwrap();
        assert!(prune_kept(&g, &[]).is_empty());
        assert_eq!(names(dir2.path()).len(), 1);
    }

    /// A save path with no folder: its kept copies and the protected names still match.
    #[test]
    fn a_bare_save_name_has_kept_names_beside_it() {
        let f = SaveFiles::of(Path::new("Duotone.sav"));
        let e = SetAside { number: 2, stamp: utc_stamp(0) };
        assert_eq!(e.name_for(&f.pocket, 1), Path::new("Duotone.pocket.kept-2-19700101-000000"));
        assert_eq!(kept_number("2-19700101-000000"), Some(2));
    }
}
