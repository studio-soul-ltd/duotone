//! Keeps the Pocket Dimension's store file beside its save (docs/POCKET_DIMENSION.md section 6.0
//! "The store's own file", "Built: the store's own file"; Q25).
//!
//! The rules crate (`duo-pocket`) turns a [`Pocket`] into bytes and back and touches no files.
//! This crate is everything about the file on disk, behind one type, [`Keeper`]:
//!
//! ```text
//! Keeper::open(sav, sav bytes)  the save's tie (record 3 of our save block) + the two files →
//!                               which one loads (crate::choose), others copied aside
//! keeper.pocket() / pocket_mut()  the store, for the app
//! keeper.commit(trainer, write_out)  the game is saving: the app's save memory written to the
//!                               `.sav` first, then the next generation, written crash-safe,
//!                               the previous file kept as the backup → the tie for the game
//!                               to put in record 3
//! Keeper::open_copy(sav, origin, bytes)  a save that starts as a copy of another: its store too
//! keeper.import(from, bytes)    a save imported into this slot: its store comes with it
//! keeper.retarget(sav)          the emulator now saves to another file (the store goes along)
//! keeper.follow(trainer, sav)   the game in memory is this one (a new game, the saved game
//!                               back): the store follows it, never refusing a save
//! keeper.reopen(sav bytes)      the game started again (a reset): the store as last written
//! rename_save                   a save renamed with its store (the save screen's delete)
//! SaveFiles::of(sav)            the naming rule: which files belong to a save
//! SaveBlock::of(sav bytes)      the app's one reader of our save block (crate::save)
//! ```
//!
//! **The order that makes it crash-safe** (piece 2b-1's game side keeps it): the store file is
//! written *before* the save that names it. `commit` writes the new file to a temporary name,
//! flushes it to the disk, renames the old `.pocket` to `.pocket.bak` and the new file into
//! place; only then does the game get the tie and write its save. A power cut at any point
//! leaves either the new file with the new save, or a file matching the old save (the `.pocket`
//! not yet replaced, or the `.pocket.bak` once it was), which `open` finds by the tie. The
//! backup kept is the file the `.sav` on the disk names, and `commit` has the app write its save
//! memory to that `.sav` just before it decides (the save-safety review's L2), so the disk's save
//! is never one the two files don't hold (review M2: [`disk_save_names_backup`]).
//!
//! Errors: `open` never fails (a file it can't read is copied aside and a new store started, or
//! the files are left alone and writing refused: [`Opened`] says which, with [`Notice`]s for the
//! player); `commit` and `import` return [`KeepError`].
//!
//! Rust note: `mod` without `pub` keeps a file private to this crate; `pub use` hands chosen
//! names on, so callers write `duo_pocket_keep::Tie`.

mod choose;
mod files;
mod save;
mod tie;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub use choose::{Agreement, Source, Which};
pub use duo_pocket::{FileError, Pocket};
pub use files::{KEPT_EVENTS, SaveFiles, rename_save};
#[cfg(any(test, feature = "test-saves"))]
pub use save::test_saves;
pub use save::{Record, Records, SaveBlock, SaveSays};
pub use tie::{RECORD_BYTES, RECORD_ID, RECORD_VERSION, TIE_BYTES, Tie};

use choose::{Read, choose};
use files::{Aside, SetAside, unix_now};

/// Why a write or an import didn't happen. Nothing on disk changed, except as said.
#[derive(Debug)]
pub enum KeepError {
    /// Writing is refused for this store ([`Opened::refused`] says why: a newer Duotone's
    /// files, or one that couldn't be kept aside).
    Refused(String),
    /// The store in memory is another game's (`store`, a trainer + secret ID) than the one
    /// saving (`game`): it is never written for another game (a save swapped under the keeper
    /// without an open or an import).
    OtherGame { store: u32, game: u32 },
    /// The disk said no (`what` failed). A write that fails leaves the old `.pocket` in place
    /// (at worst also a stray `.tmp`, replaced by the next write).
    Io { what: String, error: io::Error },
    /// [`Keeper::reopen`] was given no save memory (0 bytes: the emulator has none loaded), so
    /// it can't tell which store the save names: the store stays as it is (review L4: never a
    /// new, empty store in its place).
    NoSaveMemory,
}

impl std::fmt::Display for KeepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeepError::Refused(why) => write!(f, "the store file isn't written: {why}"),
            KeepError::OtherGame { store, game } => {
                write!(
                    f,
                    "the store is game {store:08x}'s, not {game:08x}'s: it isn't written for another game"
                )
            }
            KeepError::Io { what, error } => write!(f, "{what}: {error}"),
            KeepError::NoSaveMemory => {
                write!(f, "no save memory to open the store from: the store is kept as it is")
            }
        }
    }
}

impl std::error::Error for KeepError {}

/// Rust note: a helper that turns an `io::Result` into ours, saying what was being done
/// (`.map_err(io_error("…"))`): a function that returns a closure.
fn io_error(what: impl std::fmt::Display) -> impl FnOnce(io::Error) -> KeepError {
    let what = what.to_string();
    move |error| KeepError::Io { what, error }
}

/// A copy kept aside, and the file it is a copy of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The kept copy (`<file>.kept-<event>[.<part>]-<UTC date>-<time>`; an earlier one with the
    /// same bytes when there was one: crate::files::keep_aside).
    pub copy: PathBuf,
    /// The file it was kept from.
    pub of: PathBuf,
}

/// Something the player should hear about from an open (piece 4 shows a short notice for each;
/// the words are piece 4's). In the order they are found; each at most once.
///
/// **The keys ([`Notice::key`]) reach C as strings that piece 4 matches on: append-only, like
/// the kit's decoration names.** A new notice goes at the end with a new key; a key is never
/// renamed or reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Notice {
    /// The store came from the backup (`.pocket.bak`): the last write's file didn't match.
    LoadedBackup,
    /// A file was set aside (a kept copy: [`Opened::kept`]).
    SetAside,
    /// The save names a store file (record 3) that isn't here: the newer of this game's files,
    /// or a new store, was loaded instead.
    StoreMissing,
    /// A newer Duotone's file is here: nothing loaded, writes refused until a newer app.
    NewerFile,
    /// A file couldn't be set aside, so writes are refused (the disk; [`Opened::problems`]).
    NotWritable,
    /// An imported save's (or a copied save's) store didn't come with it.
    StoreNotBrought,
}

impl Notice {
    /// Its name for the C API's JSON (`duo_pocket_info`'s `notices`).
    pub fn key(self) -> &'static str {
        match self {
            Notice::LoadedBackup => "loaded_backup",
            Notice::SetAside => "set_aside",
            Notice::StoreMissing => "store_missing",
            Notice::NewerFile => "newer_file",
            Notice::NotWritable => "not_writable",
            Notice::StoreNotBrought => "store_not_brought",
        }
    }
}

/// What happened when a store was opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    pub from: Source,
    pub agreement: Agreement,
    /// The tie of the file loaded (None for a new store).
    pub tie: Option<Tie>,
    /// Copies kept aside (by an import before the open, then by the open).
    pub kept: Vec<Kept>,
    /// Problems met (a file that didn't read, a copy that couldn't be made, a store the save
    /// names that isn't here), in words for the log.
    pub problems: Vec<String>,
    /// Set when the keeper won't write: the files are a newer Duotone's, or a file that had to
    /// be kept aside couldn't be.
    pub refused: Option<String>,
    /// What the player should hear about, as values piece 4 can show.
    pub notices: Vec<Notice>,
}

/// One save's store, as the app holds it while the game runs.
///
/// **Its promise:** the store in memory belongs to the save it was opened with (a store loaded
/// for a game is that game's; a new store for a game carries its trainer), and
/// [`Keeper::commit`] refuses to write it for any other game.
#[derive(Debug)]
pub struct Keeper {
    files: SaveFiles,
    pocket: Pocket,
    opened: Opened,
    /// The highest generation of any store file read at the open (or written since), so each
    /// write's generation is new in this slot even after an older file was loaded.
    highest: u32,
    /// The store is a new game's ([`Keeper::follow`]): the slot's files are another game's and
    /// are kept aside before the next write.
    aside_first: bool,
    /// How the last commit's write-out of the save memory went (None: no commit yet, or the last one
    /// was refused before it got that far: another game's store, a newer Duotone's file).
    written_out: Option<Result<(), String>>,
}

/// The app's "write the save memory to the `.sav` now" ([`Keeper::commit`]): Ok once the disk's
/// `.sav` holds it, else why not.
///
/// Rust note: `dyn FnMut` is any closure that may change what it captured, its exact type chosen
/// by the caller and looked up at run time; `&mut` borrows it for the call.
pub type WriteOut<'a> = &'a mut dyn FnMut() -> Result<(), String>;

impl Keeper {
    /// Open the store of the save at `sav`. `sav_bytes` = the save as the emulator holds it
    /// (None: read from `sav`; a missing file has no game). Never fails: see [`Opened`].
    pub fn open(sav: &Path, sav_bytes: Option<&[u8]>) -> Keeper {
        let from_disk;
        let sav_bytes = match sav_bytes {
            Some(b) => b,
            None => {
                from_disk = fs::read(sav).unwrap_or_default();
                &from_disk
            }
        };
        let files = SaveFiles::of(sav);
        let event = SetAside::next(&files, unix_now());
        Keeper::open_after(files, sav_bytes, &event, Vec::new(), None)
    }

    /// The save at `sav` starts as a copy of the save at `origin` (melonDS's second window with
    /// no save of its own starts from the first window's): `origin`'s store files are brought
    /// under `sav`'s names as an import brings them, then the store is opened with `sav_bytes`
    /// (the copied save, as the emulator holds it). Never fails: a store that couldn't be
    /// brought is a problem and a notice, and the files there are judged by the usual rules.
    pub fn open_copy(sav: &Path, origin: &Path, sav_bytes: &[u8]) -> Keeper {
        let files = SaveFiles::of(sav);
        let event = SetAside::next(&files, unix_now());
        let mut kept = Vec::new();
        let failed = files::bring_store(&SaveFiles::of(origin), &files, &event, &mut kept)
            .err()
            .map(|e| format!("{}'s store didn't come with it: {e}", origin.display()));
        Keeper::open_after(files, sav_bytes, &event, kept, failed)
    }

    /// The open itself, after an import or a copy kept `kept_before` aside (`not_brought`: why
    /// its store didn't come). Everything it keeps aside is one set-aside `event` with theirs.
    fn open_after(
        files: SaveFiles,
        sav_bytes: &[u8],
        event: &SetAside,
        kept_before: Vec<Kept>,
        not_brought: Option<String>,
    ) -> Keeper {
        let says = SaveSays::read(sav_bytes);
        let mut problems: Vec<String> = not_brought.iter().cloned().collect();
        let mut read = |path: &Path| match fs::read(path) {
            Ok(bytes) => Read::of(Some(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Read::Missing,
            Err(e) => {
                problems.push(format!("{}: {e}", path.display()));
                Read::Missing
            }
        };
        let (pocket_read, backup_read) = (read(&files.pocket), read(&files.backup));
        for (path, r) in [(&files.pocket, &pocket_read), (&files.backup, &backup_read)] {
            if let Read::Damaged(e) | Read::Newer(e) = r {
                problems.push(format!("{}: {e}", path.display()));
            }
        }
        let highest = [&pocket_read, &backup_read].iter().filter_map(|r| r.generation()).max().unwrap_or(0);
        let choice = choose(says, &pocket_read, &backup_read);
        let mut refused = choice.refuse.as_ref().map(|e| format!("a newer Duotone's store file ({e})"));
        let mut notices = Vec::new();
        if choice.refuse.is_some() {
            notices.push(Notice::NewerFile);
        }
        if let (SaveSays::Game { tie: Some(t), .. }, Agreement::Mismatch, None) =
            (says, choice.agreement, &choice.refuse)
        {
            problems.push(format!("the save names store generation {}, which isn't here", t.generation));
            notices.push(Notice::StoreMissing);
        }
        let mut kept = kept_before;
        for which in &choice.keep {
            let from = match which {
                Which::Pocket => &files.pocket,
                Which::Backup => &files.backup,
            };
            match files::keep_aside(from, event, Aside::Copy) {
                Ok(copy) => kept.push(Kept { copy, of: from.clone() }),
                Err(e) => {
                    // never write over a file that couldn't be kept
                    let why = format!("{} couldn't be kept aside ({e})", from.display());
                    problems.push(why.clone());
                    refused.get_or_insert(why);
                    notices.push(Notice::NotWritable);
                }
            }
        }
        if choice.from == Source::Backup {
            notices.insert(0, Notice::LoadedBackup);
        }
        if !kept.is_empty() {
            notices.push(Notice::SetAside);
        }
        if not_brought.is_some() {
            notices.push(Notice::StoreNotBrought);
        }
        notices.dedup();
        if !kept.is_empty() {
            // the slot keeps its newest set-asides only (this open's copies always stay)
            let protect: Vec<PathBuf> = kept.iter().map(|k| k.copy.clone()).collect();
            problems.extend(files::prune_kept(&files, &protect));
        }
        let loaded = match choice.from {
            Source::Pocket => pocket_read,
            Source::Backup => backup_read,
            Source::New => Read::Missing,
        };
        let (pocket, tie) = match loaded {
            Read::Good { pocket, tie } => (*pocket, Some(tie)),
            _ => {
                let mut fresh = Pocket::new();
                // a new store for a game is that game's from the start (Keeper's promise)
                if let SaveSays::Game { trainer, .. } = says {
                    fresh.trainer = trainer;
                }
                (fresh, None)
            }
        };
        let opened =
            Opened { from: choice.from, agreement: choice.agreement, tie, kept, problems, refused, notices };
        Keeper { files, pocket, opened, highest, aside_first: false, written_out: None }
    }

    pub fn files(&self) -> &SaveFiles {
        &self.files
    }

    pub fn pocket(&self) -> &Pocket {
        &self.pocket
    }

    /// The store, to change (the rules crate's calls). Changes reach the disk at the next
    /// [`Keeper::commit`].
    pub fn pocket_mut(&mut self) -> &mut Pocket {
        &mut self.pocket
    }

    pub fn opened(&self) -> &Opened {
        &self.opened
    }

    /// The store in memory is all this save's stored Pokémon: who isn't in it isn't stored. False
    /// after an open that refused the files, or found the save's own store missing, damaged or
    /// another one's: then a Pokémon may be in a file that wasn't loaded.
    pub fn holds_everyone(&self) -> bool {
        self.opened.refused.is_none()
            && match self.opened.agreement {
                Agreement::Matched => true,
                Agreement::Mismatch => false,
                // (the save names no store: only a file that didn't read leaves a doubt)
                Agreement::NoRecord | Agreement::NoGame => self.opened.problems.is_empty(),
            }
    }

    /// How the last [`Keeper::commit`]'s write-out of the save memory went: Ok = the disk's
    /// `.sav` held the save memory when the commit decided; None = no commit yet,
    /// or the last one was refused before it got that far.
    pub fn written_out(&self) -> Option<&Result<(), String>> {
        self.written_out.as_ref()
    }

    /// The game is saving: write the store as its next generation for the game whose trainer +
    /// secret ID is `trainer`, crash-safe (the module's notes), and give the tie the game puts in
    /// record 3. Refused for another game's store ([`KeepError::OtherGame`]). On an error the
    /// store keeps its old generation and the old file stays.
    ///
    /// `write_out` writes the app's save memory to the `.sav` and is called just before the
    /// write decides which file stays as the backup ([`disk_save_names_backup`]): that rule is
    /// only whole when the disk's save is the save memory. A failed write-out doesn't stop the
    /// commit (the rule then decides from the disk as it is: the old limit, for this save only);
    /// how it went is [`Keeper::written_out`].
    pub fn commit(&mut self, trainer: u32, write_out: WriteOut) -> Result<Tie, KeepError> {
        self.written_out = None;
        if let Some(why) = &self.opened.refused {
            return Err(KeepError::Refused(why.clone()));
        }
        if self.pocket.trainer != 0 && self.pocket.trainer != trainer {
            return Err(KeepError::OtherGame { store: self.pocket.trainer, game: trainer });
        }
        if self.aside_first {
            self.keep_slot_aside()?;
            self.aside_first = false;
        }
        let before = (self.pocket.generation, self.pocket.trainer);
        // the next generation no file in this slot has had (a generation never goes back to 0,
        // the number of a store never written)
        self.pocket.generation = self.pocket.generation.max(self.highest).checked_add(1).unwrap_or(1);
        self.pocket.trainer = trainer;
        let bytes = self.pocket.save();
        let tie = Tie::of(&bytes, self.pocket.generation, self.pocket.store().members().len() as u32);
        self.written_out = Some(write_out());
        match write_rotating(&self.files, &bytes) {
            Ok(()) => {
                self.highest = self.pocket.generation;
                Ok(tie)
            }
            Err(e) => {
                (self.pocket.generation, self.pocket.trainer) = before;
                Err(e)
            }
        }
    }

    /// A save was imported into this slot (`from` = the file it came from, `from_bytes` = the
    /// save as the emulator now holds it in its save memory; None: `from`'s bytes). In this order:
    /// 1. **the imported save is written to the slot's `.sav`** (`.tmp`, flushed, renamed in);
    /// 2. its store files are brought under the slot's names (the slot's own kept aside first,
    ///    copied crash-safe, nothing deleted: crate::files::bring_store);
    /// 3. the store is opened again as the imported save says.
    ///
    /// The save goes first so that a power cut at any point leaves a pair the open rules handle
    /// without losing anything: before 1, the old save with its own store; between 1 and 2, the
    /// imported save beside the slot's old store (another game's: set aside, never loaded; the
    /// old save it belonged to was the one being replaced, and the imported store is still beside
    /// its source file); after 2, the imported pair. (melonDS's SaveManager writes the same bytes
    /// to the `.sav` again at its next flush: harmless.)
    ///
    /// On an error the store is still opened again as the imported save says (so no other
    /// game's store stays in memory: the slot's old files are judged by the usual rules, which
    /// never load another game's), and the error is returned; when the save couldn't be written,
    /// its store isn't brought either. Only when `from_bytes` is None and `from` can't be read
    /// (so nothing was imported) does nothing change.
    pub fn import(&mut self, from: &Path, from_bytes: Option<&[u8]>) -> Result<(), KeepError> {
        let from_disk;
        let bytes = match from_bytes {
            Some(b) => b,
            None => {
                from_disk = fs::read(from).map_err(io_error(format!("reading {}", from.display())))?;
                &from_disk
            }
        };
        let event = SetAside::next(&self.files, unix_now());
        let mut kept = Vec::new();
        let result = files::write_replacing(&self.files.sav, bytes)
            .map_err(io_error(format!("writing the imported save to {}", self.files.sav.display())))
            .and_then(|()| {
                files::bring_store(&SaveFiles::of(from), &self.files, &event, &mut kept)
                    .map_err(io_error(format!("bringing {}'s store", from.display())))
            });
        let not_brought =
            result.as_ref().err().map(|e| format!("the imported save's store didn't come: {e}"));
        *self = Keeper::open_after(self.files.clone(), bytes, &event, kept, not_brought);
        result
    }

    /// The emulator now writes the save to `sav` (melonDS's save-state option that moves the
    /// save with a state): the store's next write goes beside it. The store in memory stays.
    pub fn retarget(&mut self, sav: &Path) {
        self.files = SaveFiles::of(sav);
    }

    /// Open the store again as the save memory `sav_bytes` says (the game read its save again:
    /// a reset loses what the game hadn't saved, so the store drops what it took since its last
    /// write too, and both stay in step). Refused with no save memory at all (0 bytes):
    /// [`KeepError::NoSaveMemory`], the store as it was (a blank save memory, a new card, is a
    /// save with no game: a new store, as at an open).
    pub fn reopen(&mut self, sav_bytes: &[u8]) -> Result<(), KeepError> {
        if sav_bytes.is_empty() {
            return Err(KeepError::NoSaveMemory);
        }
        let event = SetAside::next(&self.files, unix_now());
        *self = Keeper::open_after(self.files.clone(), sav_bytes, &event, Vec::new(), None);
        Ok(())
    }

    /// The game in memory is now the one whose trainer + secret ID is `trainer` (read from the
    /// running game at a deposit or a save; `sav_bytes` = the save memory). The store follows it,
    /// so a store is only ever that game's (the keeper's promise) and nothing is refused:
    /// - the store's own game (or `trainer` 0: no game known yet): nothing changes;
    /// - a store with no game yet (a slot with no game when opened): it becomes this game's;
    /// - the game the save memory holds (the player went back to the saved game): opened again
    ///   from the save memory ([`Keeper::reopen`]);
    /// - any other game (a new game started in this slot): a new, empty store for it; the slot's
    ///   files are another game's, so the next [`Keeper::commit`] keeps them aside before it
    ///   writes (nothing is lost).
    pub fn follow(&mut self, trainer: u32, sav_bytes: &[u8]) -> Followed {
        if trainer == 0 || self.pocket.trainer == trainer {
            return Followed::Same;
        }
        if self.pocket.trainer == 0 {
            self.pocket.trainer = trainer;
            return Followed::Adopted;
        }
        if matches!(SaveSays::read(sav_bytes), SaveSays::Game { trainer: t, .. } if t == trainer)
            && self.reopen(sav_bytes).is_ok()
        {
            return Followed::Reopened;
        }
        let mut fresh = Pocket::new();
        fresh.trainer = trainer;
        self.pocket = fresh;
        self.opened.tie = None;
        self.aside_first = true;
        Followed::NewGame
    }

    /// The `.pocket` and `.pocket.bak` copied aside (one set-aside event), before a write for a
    /// new game in this slot. An error stops the write: never write over a file not kept.
    fn keep_slot_aside(&mut self) -> Result<(), KeepError> {
        let event = SetAside::next(&self.files, unix_now());
        for from in [self.files.pocket.clone(), self.files.backup.clone()] {
            if !from.exists() {
                continue;
            }
            let copy = files::keep_aside(&from, &event, Aside::Copy)
                .map_err(io_error(format!("keeping {} aside", from.display())))?;
            self.opened.kept.push(Kept { copy, of: from });
        }
        if !self.opened.kept.is_empty() && !self.opened.notices.contains(&Notice::SetAside) {
            self.opened.notices.push(Notice::SetAside);
        }
        Ok(())
    }
}

/// What [`Keeper::follow`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Followed {
    /// The store was already this game's.
    Same,
    /// The store had no game yet and is now this one's.
    Adopted,
    /// Opened again from the save memory (the saved game is back).
    Reopened,
    /// A new game: a new, empty store (the slot's files are kept aside at the next write).
    NewGame,
}

/// Write `bytes` as `files`' store file: to the temporary name, flushed to the disk, the old
/// `.pocket` renamed to the `.pocket.bak` (unless the backup is the file the `.sav` on the disk
/// names: [`disk_save_names_backup`]), the new file renamed into place, the folder flushed.
fn write_rotating(files: &SaveFiles, bytes: &[u8]) -> Result<(), KeepError> {
    let tmp = files.temporary();
    // the bytes on the disk before any rename, so a rename never names a half-written file
    files::write_new(&tmp, bytes).map_err(io_error(format!("writing {}", tmp.display())))?;
    if files.pocket.exists() && !disk_save_names_backup(files) {
        fs::rename(&files.pocket, &files.backup)
            .map_err(io_error(format!("keeping {} as the backup", files.pocket.display())))?;
    }
    fs::rename(&tmp, &files.pocket)
        .map_err(io_error(format!("putting {} in place", files.pocket.display())))?;
    files::sync_folder(&files.pocket);
    Ok(())
}

/// The `.sav` on the disk names the backup, not the store file (review M2). The game has saved
/// since, but the emulator writes its save memory to the `.sav` only 2 s after the game's last
/// card write (melonDS SaveManager), so a second save close behind the first, or a card write
/// that failed after its store was written, leaves the store file a generation the disk's save
/// doesn't name. Rotating then would put the one file that matches out of reach: the backup stays
/// and only the store file is replaced. The same rules as [`Keeper::open`] decide
/// (crate::choose); a `.sav` that can't be read (none yet) keeps the usual rotation.
///
/// **What makes one of the two files always match** (the save-safety review's L2): the disk's
/// `.sav` must hold the save memory when this reads it. Otherwise a save made and not yet on the
/// disk (N+1, disk N) reaches the disk after this commit (N+2) kept N and replaced N+1, if N+2's
/// own card write then never happens: the disk names N+1, in neither file, until the next
/// finished save (rule 2's "newer file" loads; nothing is lost). So [`Keeper::commit`] has the
/// app write its save memory out first; this rule alone covers only a write-out that failed.
fn disk_save_names_backup(files: &SaveFiles) -> bool {
    let Ok(sav) = fs::read(&files.sav) else { return false };
    let read = |path: &Path| Read::of(fs::read(path).ok().as_deref());
    let choice = choose(SaveSays::read(&sav), &read(&files.pocket), &read(&files.backup));
    choice.from == Source::Backup && choice.agreement == Agreement::Matched
}

#[cfg(test)]
mod tests;
