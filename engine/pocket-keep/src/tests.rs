//! The keeper on real files in a folder of its own: the write and its backup, every mismatch
//! rule end to end (crate::choose has the rules one by one), imports, refusals.

use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::save::test_saves::save;

const ME: u32 = 0x00C0_FFEE;
const THEM: u32 = 0x0BAD_CAFE;

/// A folder with a save path in it (no files yet).
fn slot() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let sav = dir.path().join("Duotone.slot2.sav");
    (dir, sav)
}

/// The save's bytes with `tie` in record 3 (and the settings record 2 beside it).
fn save_with(tie: Option<Tie>) -> Vec<u8> {
    match tie {
        Some(t) => save(ME, Some(&[(2, 1, &[0; 8]), (RECORD_ID, RECORD_VERSION, &t.to_record())])),
        None => save(ME, Some(&[(2, 1, &[0; 8])])),
    }
}

/// The app's write-out when the test has put the `.sav` on the disk itself (or has none).
fn disk_as_is() -> impl FnMut() -> Result<(), String> {
    || Ok(())
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> =
        fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

#[test]
fn each_write_keeps_the_last_as_the_backup() {
    let (dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    assert_eq!(k.opened().from, Source::New);
    let t1 = k.commit(ME, &mut disk_as_is()).unwrap();
    assert_eq!((t1.generation, t1.pokemon), (1, 0));
    assert_eq!(names(dir.path()), ["Duotone.slot2.pocket"]);
    k.pocket_mut()
        .place_decoration(duo_pocket::Decoration { place: 0, kind: "lamp".into(), tile: [1, 1], turn: 0 })
        .unwrap();
    let t2 = k.commit(ME, &mut disk_as_is()).unwrap();
    assert_eq!(t2.generation, 2);
    assert_eq!(names(dir.path()), ["Duotone.slot2.pocket", "Duotone.slot2.pocket.bak"]);
    let f = k.files().clone();
    assert_eq!(Tie::of(&fs::read(&f.pocket).unwrap(), 2, 0), t2);
    assert_eq!(Tie::of(&fs::read(&f.backup).unwrap(), 1, 0), t1);
    let back = Pocket::load(&fs::read(&f.pocket).unwrap()).unwrap();
    assert_eq!(back.trainer, ME);
    assert_eq!(back.decorations().len(), 1);
}

/// Review M2: two saves before the emulator writes the `.sav` to the disk. The disk's save still
/// names the backup, so the backup stays and only the store file is replaced: a kill now loads
/// the backup, the store that save was made with.
#[test]
fn the_backup_the_disk_save_names_is_kept() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    let t1 = k.commit(ME, &mut disk_as_is()).unwrap();
    fs::write(&sav, save_with(Some(t1))).unwrap(); // the emulator wrote the save with t1
    k.commit(ME, &mut disk_as_is()).unwrap(); // the game saved again (t2): not on the disk yet
    let t3 = k.commit(ME, &mut disk_as_is()).unwrap(); // and again (t3)
    let f = k.files().clone();
    assert_eq!(Tie::of(&fs::read(&f.backup).unwrap(), 1, 0), t1, "the backup is still t1");
    assert_eq!(Tie::of(&fs::read(&f.pocket).unwrap(), 3, 0), t3);
    // killed now: the disk's save (t1) loads its own store
    let k = Keeper::open(&sav, None);
    assert_eq!((k.opened().from, k.opened().agreement), (Source::Backup, Agreement::Matched));
    assert_eq!(k.pocket().generation, 1);
    // once the disk's save names the store file, the next write rotates again
    let mut k = k;
    let t4 = k.commit(ME, &mut disk_as_is()).unwrap();
    fs::write(&sav, save_with(Some(t4))).unwrap();
    let t5 = k.commit(ME, &mut disk_as_is()).unwrap();
    assert_eq!(Tie::of(&fs::read(&f.backup).unwrap(), 4, 0), t4);
    assert_eq!(Tie::of(&fs::read(&f.pocket).unwrap(), 5, 0), t5);
}

/// The save-safety review's L2. Saves 1 and 2 are made, save 2 only in the save memory; save
/// 3's store is written and its card write never happens (cancelled, a card error); the
/// emulator's late write of the save memory (save 2) lands afterwards. Commit 3 has the app write
/// its save memory out first, so it keeps save 2's store as the backup; a write-out that fails
/// leaves the order the rule alone can't cover (neither file is save 2's).
#[test]
fn a_commit_writes_the_save_memory_out_before_it_decides() {
    let order = |works: bool| {
        let (dir, sav) = slot();
        let mut k = Keeper::open(&sav, Some(&save_with(None)));
        let t1 = k.commit(ME, &mut disk_as_is()).unwrap();
        fs::write(&sav, save_with(Some(t1))).unwrap(); // save 1 on the disk
        let t2 = k.commit(ME, &mut disk_as_is()).unwrap(); // save 2: in the save memory only
        let memory = save_with(Some(t2));
        let mut write_out = || {
            if !works {
                return Err("the disk is full".to_string());
            }
            fs::write(&sav, &memory).map_err(|e| e.to_string())
        };
        k.commit(ME, &mut write_out).unwrap(); // save 3: its card write never happens
        let written_out = k.written_out().cloned();
        fs::write(&sav, &memory).unwrap(); // the emulator's late write (save 2)
        let k = Keeper::open(&sav, None);
        (dir, written_out, k.opened().from, k.opened().agreement, k.pocket().generation)
    };
    let (_d, written_out, from, agreement, generation) = order(true);
    assert_eq!(written_out, Some(Ok(())));
    assert_eq!((from, agreement, generation), (Source::Backup, Agreement::Matched, 2), "its own store");
    let (_d, written_out, _, agreement, generation) = order(false);
    assert_eq!(written_out, Some(Err("the disk is full".into())), "the commit goes on and says why");
    assert_ne!(agreement, Agreement::Matched, "without the write-out: neither file is save 2's");
    assert_eq!(generation, 3, "rule 2: the newer file");
}

#[test]
fn a_save_loads_the_store_it_was_made_with() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    let t2 = k.commit(ME, &mut disk_as_is()).unwrap();
    // the game saved with t2 in record 3
    let k = Keeper::open(&sav, Some(&save_with(Some(t2))));
    let o = k.opened();
    assert_eq!((o.from, o.agreement, o.tie), (Source::Pocket, Agreement::Matched, Some(t2)));
    assert!(o.kept.is_empty() && o.problems.is_empty() && o.refused.is_none());
    assert_eq!(k.pocket().generation, 2);
}

#[test]
fn a_power_cut_before_the_save_loads_the_backup_and_keeps_the_newer_file() {
    let (dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    let t1 = k.commit(ME, &mut disk_as_is()).unwrap();
    k.commit(ME, &mut disk_as_is()).unwrap(); // written, but the game's save never happened: the .sav still has t1
    let mut k = Keeper::open(&sav, Some(&save_with(Some(t1))));
    let o = k.opened().clone();
    assert_eq!((o.from, o.agreement), (Source::Backup, Agreement::Matched));
    assert_eq!(o.kept.len(), 1);
    assert_eq!(o.kept[0].of, k.files().pocket);
    assert_eq!(
        fs::read(&o.kept[0].copy).unwrap(),
        fs::read(&k.files().pocket).unwrap(),
        "a copy, byte for byte"
    );
    assert_eq!(k.pocket().generation, 1);
    assert_eq!(o.notices, [Notice::LoadedBackup, Notice::SetAside]);
    // the next save goes on from generation 1 under a number no file here has had (review L1:
    // not 2 again, the kept-aside newer file's)
    assert_eq!(k.commit(ME, &mut disk_as_is()).unwrap().generation, 3);
    assert_eq!(names(dir.path()).len(), 3, ".pocket, .pocket.bak and the kept copy");
}

#[test]
fn a_write_cut_between_its_renames_still_loads() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    let t2 = k.commit(ME, &mut disk_as_is()).unwrap();
    // the third write: .pocket already renamed to .pocket.bak, the new file still .tmp
    let f = k.files().clone();
    fs::rename(&f.pocket, &f.backup).unwrap();
    fs::write(f.temporary(), b"half a new file").unwrap();
    let mut k = Keeper::open(&sav, Some(&save_with(Some(t2))));
    assert_eq!((k.opened().from, k.opened().agreement), (Source::Backup, Agreement::Matched));
    assert!(k.opened().kept.is_empty());
    // the next write replaces the stray .tmp
    assert_eq!(k.commit(ME, &mut disk_as_is()).unwrap().generation, 3);
    assert!(!f.temporary().exists());
}

#[test]
fn neither_file_matching_loads_the_newer_and_keeps_the_other() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    k.commit(ME, &mut disk_as_is()).unwrap();
    let stranger = Tie::of(b"some other file", 9, 0);
    let k = Keeper::open(&sav, Some(&save_with(Some(stranger))));
    let o = k.opened();
    assert_eq!((o.from, o.agreement), (Source::Pocket, Agreement::Mismatch));
    assert_eq!(o.kept.len(), 1);
    assert_eq!(o.kept[0].of, k.files().backup);
    assert!(
        o.problems.iter().any(|p| p == "the save names store generation 9, which isn't here"),
        "{:?}",
        o.problems
    );
    assert_eq!(o.notices, [Notice::StoreMissing, Notice::SetAside]);
}

#[test]
fn a_save_naming_a_store_that_is_gone_says_so() {
    let (_dir, sav) = slot();
    let gone = Tie::of(b"a file that was lost", 4, 12);
    let k = Keeper::open(&sav, Some(&save_with(Some(gone))));
    let o = k.opened();
    assert_eq!((o.from, o.agreement), (Source::New, Agreement::Mismatch));
    assert_eq!(o.problems, ["the save names store generation 4, which isn't here"]);
    assert_eq!(o.notices, [Notice::StoreMissing]);
    assert_eq!(k.pocket().trainer, ME, "a new store for a game is that game's");
}

#[test]
fn opening_again_makes_no_second_identical_copy() {
    // review M2: a new game in a used slot started three times before its first save
    let (dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save(THEM, None)));
    k.commit(THEM, &mut disk_as_is()).unwrap();
    for _ in 0..3 {
        let k = Keeper::open(&sav, Some(&[0xFF; 1024]));
        assert_eq!(k.opened().kept.len(), 1, "still reported as kept");
    }
    assert_eq!(names(dir.path()).len(), 2, ".pocket and one kept copy: {:?}", names(dir.path()));
}

#[test]
fn a_store_is_never_written_for_another_game() {
    // review S1: the invariant that covers any path that swaps the save under the keeper
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    assert_eq!(k.pocket().trainer, ME);
    assert!(matches!(k.commit(THEM, &mut disk_as_is()), Err(KeepError::OtherGame { store: ME, game: THEM })));
    assert!(!k.files().pocket.exists(), "nothing written");
    k.commit(ME, &mut disk_as_is()).unwrap();
    assert!(matches!(k.commit(THEM, &mut disk_as_is()), Err(KeepError::OtherGame { .. })));
    // a save with no game: the store belongs to nobody until its first write
    let (_dir2, sav2) = slot();
    let mut k = Keeper::open(&sav2, Some(&[0xFF; 1024]));
    assert_eq!(k.pocket().trainer, 0);
    k.commit(THEM, &mut disk_as_is()).unwrap();
    assert!(matches!(k.commit(ME, &mut disk_as_is()), Err(KeepError::OtherGame { .. })));
}

#[test]
fn an_edited_file_no_longer_matches() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    let t2 = k.commit(ME, &mut disk_as_is()).unwrap();
    let f = k.files().clone();
    let mut bytes = fs::read(&f.pocket).unwrap();
    // an optional section added (kept by the format): the file still reads, the hash differs
    bytes.extend_from_slice(&[0x01, 0x80, 1, 0, 0, 0, 0x42]);
    let len = (bytes.len() - 14) as u32;
    bytes[10..14].copy_from_slice(&len.to_le_bytes());
    fs::write(&f.pocket, &bytes).unwrap();
    let k = Keeper::open(&sav, Some(&save_with(Some(t2))));
    assert_eq!((k.opened().from, k.opened().agreement), (Source::Pocket, Agreement::Mismatch));
}

#[test]
fn a_new_game_in_a_used_slot_starts_a_new_store() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save(THEM, None)));
    let t = k.commit(THEM, &mut disk_as_is()).unwrap(); // another game's store was here
    // a blank save (a new game not yet saved)
    let k = Keeper::open(&sav, Some(&[0xFF; 1024]));
    assert_eq!((k.opened().from, k.opened().agreement), (Source::New, Agreement::NoGame));
    assert_eq!(k.opened().kept.len(), 1);
    // its first save: our block has no record yet, and the store there is another game's
    let k = Keeper::open(&sav, Some(&save_with(None)));
    assert_eq!((k.opened().from, k.opened().agreement), (Source::New, Agreement::NoRecord));
    assert_ne!(k.opened().tie, Some(t));
}

#[test]
fn a_damaged_file_is_kept_aside() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    let t1 = k.commit(ME, &mut disk_as_is()).unwrap();
    k.commit(ME, &mut disk_as_is()).unwrap();
    let f = k.files().clone();
    let good = fs::read(&f.pocket).unwrap();
    fs::write(&f.pocket, &good[..good.len() / 2]).unwrap();
    let k = Keeper::open(&sav, Some(&save_with(Some(t1))));
    let o = k.opened();
    assert_eq!(o.from, Source::Backup);
    assert_eq!(o.kept.len(), 1);
    assert!(o.problems.iter().any(|p| p.contains("ends too soon")), "{:?}", o.problems);
}

#[test]
fn a_newer_duotones_file_is_never_written_over() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    let f = k.files().clone();
    let mut newer = fs::read(&f.pocket).unwrap();
    newer[8] = 2;
    fs::write(&f.pocket, &newer).unwrap();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    assert!(k.opened().refused.as_deref().unwrap().contains("newer Duotone"));
    assert!(matches!(k.commit(ME, &mut disk_as_is()), Err(KeepError::Refused(_))));
    assert_eq!(fs::read(&f.pocket).unwrap(), newer, "untouched");
    assert!(!f.backup.exists());
}

#[test]
fn a_failed_write_keeps_the_old_file_and_generation() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    let t1 = k.commit(ME, &mut disk_as_is()).unwrap();
    let f = k.files().clone();
    fs::create_dir(f.temporary()).unwrap(); // the temporary name can't be a file
    assert!(matches!(k.commit(ME, &mut disk_as_is()), Err(KeepError::Io { .. })));
    assert_eq!(k.pocket().generation, 1);
    assert_eq!(Tie::of(&fs::read(&f.pocket).unwrap(), 1, 0), t1);
    fs::remove_dir(f.temporary()).unwrap();
    assert_eq!(k.commit(ME, &mut disk_as_is()).unwrap().generation, 2);
}

/// Another game's save and store in a folder of its own beside the slot: (its save path, its
/// save's bytes naming its store).
fn their_save(dir: &Path) -> (PathBuf, Vec<u8>) {
    let elsewhere = dir.join("from-the-phone");
    fs::create_dir_all(&elsewhere).unwrap();
    let theirs = elsewhere.join("Duotone.sav");
    let mut other = Keeper::open(&theirs, Some(&save(THEM, Some(&[(2, 1, &[0; 8])]))));
    other
        .pocket_mut()
        .place_decoration(duo_pocket::Decoration { place: 0, kind: "fence".into(), tile: [2, 3], turn: 1 })
        .unwrap();
    let tie = other.commit(THEM, &mut disk_as_is()).unwrap();
    let their_save = save(THEM, Some(&[(2, 1, &[0; 8]), (RECORD_ID, RECORD_VERSION, &tie.to_record())]));
    fs::write(&theirs, &their_save).unwrap();
    (theirs, their_save)
}

#[test]
fn an_import_brings_its_store_and_keeps_the_slots_aside() {
    let (dir, sav) = slot();
    let (theirs, _) = their_save(dir.path());
    // this slot had its own store
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    k.commit(ME, &mut disk_as_is()).unwrap();
    let (old_pocket, old_backup) =
        (fs::read(&k.files().pocket).unwrap(), fs::read(&k.files().backup).unwrap());
    k.import(&theirs, None).unwrap();
    let o = k.opened().clone();
    assert_eq!((o.from, o.agreement), (Source::Pocket, Agreement::Matched));
    assert_eq!(k.pocket().trainer, THEM);
    assert_eq!(k.pocket().decorations().len(), 1);
    assert!(!k.files().backup.exists(), "the slot ends with the imported save's files");
    assert_eq!(fs::read(&k.files().pocket).unwrap(), fs::read(SaveFiles::of(&theirs).pocket).unwrap());
    // review S2: the slot's old store and backup are kept aside, byte for byte
    assert_eq!(o.kept.len(), 2, "{:?}", o.kept);
    assert_eq!((&o.kept[0].of, &o.kept[1].of), (&k.files().backup, &k.files().pocket));
    assert_eq!(fs::read(&o.kept[0].copy).unwrap(), old_backup);
    assert_eq!(fs::read(&o.kept[1].copy).unwrap(), old_pocket);
    assert_eq!(o.notices, [Notice::SetAside]);
    assert!(!names(dir.path()).iter().any(|n| n.ends_with(".tmp")));
}

#[test]
fn an_import_without_store_files_deletes_nothing() {
    let (dir, sav) = slot();
    let plain = dir.path().join("another-emulator.sav");
    fs::write(&plain, save(THEM, None)).unwrap();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    let old = fs::read(&k.files().pocket).unwrap();
    k.import(&plain, None).unwrap();
    assert!(!k.files().pocket.exists());
    assert_eq!(k.opened().kept.len(), 1);
    assert_eq!(fs::read(&k.opened().kept[0].copy).unwrap(), old, "the old store kept, not deleted");
    assert_eq!((k.opened().from, k.pocket().trainer), (Source::New, THEM));
}

#[test]
fn a_failed_import_never_keeps_the_old_store_for_the_imported_game() {
    // review S1: the copy fails; the keeper must not go on holding the slot's old store
    let (dir, sav) = slot();
    let (theirs, their_bytes) = their_save(dir.path());
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.pocket_mut()
        .place_decoration(duo_pocket::Decoration { place: 0, kind: "lamp".into(), tile: [1, 1], turn: 0 })
        .unwrap();
    k.commit(ME, &mut disk_as_is()).unwrap();
    let old = fs::read(&k.files().pocket).unwrap();
    // the slot's store file can't be replaced: its temporary name is a folder
    fs::create_dir(files::with_suffix(&k.files().pocket, ".tmp")).unwrap();
    assert!(matches!(k.import(&theirs, Some(&their_bytes)), Err(KeepError::Io { .. })));
    let o = k.opened().clone();
    assert_eq!(k.pocket().trainer, THEM, "opened again as the imported save says");
    assert!(k.pocket().decorations().is_empty(), "not the slot's old store");
    assert!(o.notices.contains(&Notice::StoreNotBrought), "{:?}", o.notices);
    assert!(o.problems.iter().any(|p| p.contains("didn't come")), "{:?}", o.problems);
    assert_eq!(fs::read(&k.files().pocket).unwrap(), old, "the old file stays (and is kept aside)");
    assert!(o.kept.iter().any(|kept| fs::read(&kept.copy).unwrap() == old));
    // the imported game's next save writes its own (new) store, never the old one
    fs::remove_dir(files::with_suffix(&k.files().pocket, ".tmp")).unwrap();
    k.commit(THEM, &mut disk_as_is()).unwrap();
    let written = Pocket::load(&fs::read(&k.files().pocket).unwrap()).unwrap();
    assert_eq!((written.trainer, written.decorations().len()), (THEM, 0));
}

#[test]
fn a_save_started_as_a_copy_brings_its_store() {
    // review S3: melonDS's second window starting from the first window's save
    let (dir, first) = slot();
    let mut k = Keeper::open(&first, Some(&save_with(None)));
    let tie = k.commit(ME, &mut disk_as_is()).unwrap();
    let first_bytes = save_with(Some(tie));
    fs::write(&first, &first_bytes).unwrap();
    let second = dir.path().join("Duotone.slot2.sav.2");
    let k2 = Keeper::open_copy(&second, &first, &first_bytes);
    let o = k2.opened();
    assert_eq!((o.from, o.agreement), (Source::Pocket, Agreement::Matched));
    assert_eq!(k2.files().pocket, dir.path().join("Duotone.slot2.pocket.2"));
    assert!(o.notices.is_empty() && o.problems.is_empty(), "{o:?}");
    assert!(SaveFiles::of(&first).pocket.exists(), "the first window's store stays");
}

#[test]
fn a_retargeted_store_writes_beside_the_new_save() {
    let (dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    let state_sav = dir.path().join("Duotone.ml1.sav");
    k.retarget(&state_sav);
    assert_eq!(k.commit(ME, &mut disk_as_is()).unwrap().generation, 2);
    assert!(SaveFiles::of(&state_sav).pocket.exists());
    assert!(!SaveFiles::of(&sav).backup.exists(), "the slot's own file stays as it was");
}

#[test]
fn open_reads_the_save_from_disk_when_not_given() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, None);
    assert_eq!(k.opened().agreement, Agreement::NoGame, "no .sav yet");
    let t = k.commit(ME, &mut disk_as_is()).unwrap();
    fs::write(&sav, save_with(Some(t))).unwrap();
    assert_eq!(Keeper::open(&sav, None).opened().agreement, Agreement::Matched);
}

#[test]
fn an_open_that_sets_a_file_aside_prunes_the_old_copies() {
    // Playwright 2026-12-11: the newest 3 set-asides per slot
    let (dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save(THEM, None)));
    k.commit(THEM, &mut disk_as_is()).unwrap();
    let f = k.files().clone();
    for n in 1..=4 {
        fs::write(files::with_suffix(&f.pocket, &format!(".kept-{n}-20200101-000000")), format!("old {n}"))
            .unwrap();
    }
    let k = Keeper::open(&sav, Some(&[0xFF; 1024]));
    assert_eq!(k.opened().kept.len(), 1);
    assert!(k.opened().kept[0].copy.to_string_lossy().contains(".kept-5-"), "the next event number");
    let left: Vec<String> = names(dir.path()).into_iter().filter(|n| n.contains(".kept-")).collect();
    assert_eq!(left.len(), 3, "{left:?}");
    assert!(left.iter().any(|n| n.contains(".kept-4-")) && left.iter().any(|n| n.contains(".kept-3-")));
    assert!(k.opened().kept[0].copy.exists(), "this open's copy stays");
}

/// Re-review 2, M1: an import writes the imported save before it brings the store, so every
/// power-cut point leaves a pair the open rules handle without loss.
#[test]
fn an_import_writes_the_save_before_its_store() {
    let (dir, sav) = slot();
    let (theirs, their_bytes) = their_save(dir.path());
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    let mine = k.commit(ME, &mut disk_as_is()).unwrap();
    let my_save = save_with(Some(mine));
    fs::write(&sav, &my_save).unwrap();
    let my_store = fs::read(&k.files().pocket).unwrap();
    let pocket_tmp = files::with_suffix(&k.files().pocket, ".tmp");

    // a cut after the save, before the store: the store can't be put in place
    fs::create_dir(&pocket_tmp).unwrap();
    assert!(k.import(&theirs, Some(&their_bytes)).is_err());
    assert_eq!(fs::read(&sav).unwrap(), their_bytes, "the imported save is on disk first");
    let after = Keeper::open(&sav, None); // the next start, from the disk
    assert_eq!(after.pocket().trainer, THEM, "the slot's old store is never loaded for the imported game");
    assert!(after.opened().kept.iter().any(|kept| fs::read(&kept.copy).unwrap() == my_store), "set aside");
    assert!(SaveFiles::of(&theirs).pocket.exists(), "the imported store is still beside its source");
    fs::remove_dir(&pocket_tmp).unwrap();

    // a cut while the save is written: the old save and its store, as they were
    let (dir2, sav2) = slot();
    let mut k = Keeper::open(&sav2, Some(&save_with(None)));
    let mine = k.commit(ME, &mut disk_as_is()).unwrap();
    let my_save = save_with(Some(mine));
    fs::write(&sav2, &my_save).unwrap();
    let my_store = fs::read(&k.files().pocket).unwrap();
    fs::create_dir(files::with_suffix(&sav2, ".tmp")).unwrap();
    let (theirs2, their_bytes2) = their_save(dir2.path());
    assert!(k.import(&theirs2, Some(&their_bytes2)).is_err());
    assert_eq!(fs::read(&sav2).unwrap(), my_save, "the old save untouched");
    assert_eq!(fs::read(&k.files().pocket).unwrap(), my_store, "its store not replaced");
    let after = Keeper::open(&sav2, None);
    assert_eq!((after.opened().from, after.opened().agreement), (Source::Pocket, Agreement::Matched));

    // no cut: the save and the store both arrive
    fs::remove_dir(files::with_suffix(&sav2, ".tmp")).unwrap();
    k.import(&theirs2, Some(&their_bytes2)).unwrap();
    assert_eq!(fs::read(&sav2).unwrap(), their_bytes2);
    let after = Keeper::open(&sav2, None);
    assert_eq!(
        (after.opened().from, after.opened().agreement, after.pocket().trainer),
        (Source::Pocket, Agreement::Matched, THEM)
    );
}

/// Another game's save folder whose store has two writes (`.pocket` = the second, `.pocket.bak`
/// = the first): (its save path, the first write's tie).
fn their_two_writes(dir: &Path) -> (PathBuf, Tie) {
    let elsewhere = dir.join("from-the-phone");
    fs::create_dir_all(&elsewhere).unwrap();
    let theirs = elsewhere.join("Duotone.sav");
    let mut other = Keeper::open(&theirs, Some(&save(THEM, Some(&[(2, 1, &[0; 8])]))));
    let first = other.commit(THEM, &mut disk_as_is()).unwrap();
    other.commit(THEM, &mut disk_as_is()).unwrap();
    (theirs, first)
}

/// Re-review 3, M1: the open after an import or a copied save has to set a file aside at a path
/// the store's bring already kept in the same event (the imported save loads its backup, its tie
/// matches neither file, or it holds no game). Both copies are kept under names of their own,
/// nothing is written over, the store stays writable, and it is still one set-aside event.
#[test]
fn the_open_after_a_bring_keeps_its_own_copies_and_stays_writable() {
    // (the case, the imported save's bytes from the first write's tie)
    type SaveFor = fn(Tie) -> Vec<u8>;
    let cases: [(&str, SaveFor); 3] = [
        ("loads its backup", |first| {
            save(THEM, Some(&[(2, 1, &[0; 8]), (RECORD_ID, RECORD_VERSION, &first.to_record())]))
        }),
        ("names neither file", |_| {
            let stranger = Tie::of(b"some other file", 9, 0);
            save(THEM, Some(&[(2, 1, &[0; 8]), (RECORD_ID, RECORD_VERSION, &stranger.to_record())]))
        }),
        ("holds no game", |_| vec![0xFF; 1024]),
    ];
    for (case, their_bytes) in cases {
        for copied in [false, true] {
            let what = format!("{case}, {}", if copied { "a copied save" } else { "an import" });
            let (dir, sav) = slot();
            let mut k = Keeper::open(&sav, Some(&save_with(None)));
            k.commit(ME, &mut disk_as_is()).unwrap();
            k.commit(ME, &mut disk_as_is()).unwrap();
            let f = k.files().clone();
            let (my_pocket, my_backup) = (fs::read(&f.pocket).unwrap(), fs::read(&f.backup).unwrap());
            let (theirs, first) = their_two_writes(dir.path());
            let bytes = their_bytes(first);
            let mut k = if copied {
                Keeper::open_copy(&sav, &theirs, &bytes)
            } else {
                k.import(&theirs, Some(&bytes)).unwrap();
                k
            };
            let o = k.opened().clone();
            assert_eq!(o.refused, None, "{what}: {:?}", o.problems);
            assert!(!o.notices.contains(&Notice::NotWritable), "{what}: {:?}", o.notices);
            assert!(o.problems.iter().all(|p| !p.contains("kept aside")), "{what}: {:?}", o.problems);
            // every copy has a name of its own, and the slot's old files are among them
            let mut copies: Vec<&PathBuf> = o.kept.iter().map(|kept| &kept.copy).collect();
            copies.sort();
            copies.dedup();
            assert_eq!(copies.len(), o.kept.len(), "{what}: {:?}", o.kept);
            let held: Vec<Vec<u8>> = copies.iter().map(|c| fs::read(c).unwrap()).collect();
            assert!(held.contains(&my_pocket) && held.contains(&my_backup), "{what}: the slot's old store");
            // still one event: one number among this slot's kept copies
            let numbers: std::collections::BTreeSet<String> = names(dir.path())
                .into_iter()
                .filter_map(|n| {
                    n.split(".kept-").nth(1).map(|r| r.split(['-', '.']).next().unwrap().to_string())
                })
                .collect();
            assert_eq!(numbers.len(), 1, "{what}: {:?}", names(dir.path()));
            // and the store is written at the game's next save
            let trainer = if case == "holds no game" { ME } else { THEM };
            let tie = k.commit(trainer, &mut disk_as_is()).unwrap_or_else(|e| panic!("{what}: {e:?}"));
            assert_eq!(Tie::of(&fs::read(&f.pocket).unwrap(), tie.generation, tie.pokemon), tie, "{what}");
        }
    }
}

/// A Dex that reads nothing (the keeper never looks inside a record).
struct NoDex;

impl duo_pocket::Dex for NoDex {
    fn read(&self, _: &duo_pocket::MonBytes) -> Option<duo_pocket::MonFacts> {
        None
    }
    fn write(&self, _: &mut duo_pocket::MonBytes, _: &duo_pocket::MonFacts) {}
    fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
        u32::from(level).pow(3)
    }
    fn bank_unit(&self) -> u32 {
        32
    }
}

/// A stand-in Pokémon (all bytes `n`) put in `k`'s store.
fn admit(k: &mut Keeper, n: u8) {
    let catalog = duo_pocket::Catalog::stand_in();
    let ctx = duo_pocket::Context {
        catalog: &catalog,
        dex: &NoDex,
        limits: duo_pocket::Limits { level_cap: 100, ev_ceiling: 510, badges: 0, known: true },
        plan: &duo_pocket::LandPlan::stand_in(),
    };
    k.pocket_mut().admit([n; duo_pocket::mon::MON_BYTES], &ctx).unwrap();
}

#[test]
fn the_store_follows_the_game_in_memory() {
    let (dir, sav) = slot();
    let saved = save_with(None);
    let mut k = Keeper::open(&sav, Some(&saved));
    admit(&mut k, 1);
    let t1 = k.commit(ME, &mut disk_as_is()).unwrap();
    // the same game: nothing changes
    assert_eq!(k.follow(ME, &saved), Followed::Same);
    assert_eq!(k.follow(0, &saved), Followed::Same, "no game known yet");
    // a new game starts in this slot (the save memory still holds ME's game)
    assert_eq!(k.follow(THEM, &saved), Followed::NewGame);
    assert_eq!((k.pocket().trainer, k.pocket().store().members().len()), (THEM, 0));
    admit(&mut k, 2);
    // its first save keeps ME's files aside before writing THEM's store
    let t = k.commit(THEM, &mut disk_as_is()).unwrap();
    assert!(t.generation > t1.generation, "a generation never goes back");
    assert_eq!(k.opened().kept.len(), 1, "{:?}", names(dir.path()));
    assert!(k.opened().notices.contains(&Notice::SetAside));
    let kept = fs::read(&k.opened().kept[0].copy).unwrap();
    assert_eq!(Tie::of(&kept, t1.generation, 1), t1, "ME's store is kept whole");
    assert_eq!(Pocket::load(&fs::read(&k.files().pocket).unwrap()).unwrap().trainer, THEM);
}

#[test]
fn going_back_to_the_saved_game_opens_its_store_again() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    admit(&mut k, 1);
    let t = k.commit(ME, &mut disk_as_is()).unwrap();
    let saved = save_with(Some(t));
    assert_eq!(k.follow(THEM, &saved), Followed::NewGame);
    // the player resets and continues ME's saved game
    assert_eq!(k.follow(ME, &saved), Followed::Reopened);
    assert_eq!((k.pocket().trainer, k.pocket().store().members().len()), (ME, 1));
    assert_eq!(k.opened().tie, Some(t));
}

#[test]
fn a_store_with_no_game_becomes_the_first_games() {
    let (_dir, sav) = slot();
    let blank = [0xFF; 1024];
    let mut k = Keeper::open(&sav, Some(&blank));
    assert_eq!(k.follow(THEM, &blank), Followed::Adopted);
    assert_eq!(k.pocket().trainer, THEM);
    k.commit(THEM, &mut disk_as_is()).unwrap();
}

#[test]
fn a_reopen_drops_what_was_never_saved() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    let t = k.commit(ME, &mut disk_as_is()).unwrap();
    admit(&mut k, 1);
    // a reset: the game lost its unsaved catch, so the store loses it too
    k.reopen(&save_with(Some(t))).unwrap();
    assert_eq!(k.pocket().store().members().len(), 0);
    assert_eq!(k.opened().tie, Some(t));
}

#[test]
fn a_reopen_with_no_save_memory_keeps_the_store_as_it_is() {
    let (_dir, sav) = slot();
    let mut k = Keeper::open(&sav, Some(&save_with(None)));
    k.commit(ME, &mut disk_as_is()).unwrap();
    admit(&mut k, 1);
    // the emulator has no save memory loaded (0 bytes): it can't say which store the save names,
    // so nothing is dropped and no new store takes its place (review L4)
    assert!(matches!(k.reopen(&[]), Err(KeepError::NoSaveMemory)));
    assert_eq!((k.pocket().trainer, k.pocket().store().members().len()), (ME, 1));
}
