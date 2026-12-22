//! Which store file a save loads, and which files must be kept aside (docs/POCKET_DIMENSION.md
//! "Built: the store's own file"). Pure: what the save says and what each file held in, the
//! choice out; [`crate::Keeper::open`] reads the files and carries the choice out.
//!
//! The rules (Playwright, 2026-12-11, card w5wge6j6; the last step of 2 is the default they
//! may still change):
//! 1. **The save has a tie** (record 3): this game's store file whose tie equals it, the
//!    `.pocket` first, then the `.pocket.bak` (a power cut after the file was written but before
//!    the save). Loaded from the backup, the `.pocket` is kept aside. (A tie naming another
//!    trainer's file goes on to rule 2.)
//! 2. **Neither matches:** the newer (higher generation) of the two that belong to this game
//!    (their trainer = the save's), the `.pocket` on a tie; a copy of the other is kept.
//! 3. **The save has a game but no tie** (a save from before the store; or a power cut between
//!    the game's save and our block's, which starts the block fresh): as 2, but the `.pocket`
//!    with an older `.pocket.bak` of the same game is the normal pair, so nothing is kept.
//! 4. **The save has no game** (a new game, a blank file): a new store; every store file there
//!    is kept aside (it belongs to no game this save knows).
//!
//! In every case a file that isn't loaded and might be needed (damaged, another game's, the
//! other of a mismatched pair) is **copied aside, never deleted**: the next write would turn the
//! `.pocket` into the `.pocket.bak` and drop the old backup.
//!
//! **A file from a newer Duotone** (a version or required section this code doesn't know) is
//! never written over: the keeper loads nothing and refuses every write ([`Choice::refuse`]),
//! so the player's store waits untouched for the newer app. (A file whose version bytes were
//! damaged reads the same way: left alone too, the safe side.)

use duo_pocket::{FileError, Pocket};

use crate::save::SaveSays;
use crate::tie::Tie;

/// What one store file held.
#[derive(Debug)]
pub(crate) enum Read {
    Missing,
    /// It didn't read (cut short, damaged, not a store file): why.
    Damaged(FileError),
    /// Written by a newer Duotone: why.
    Newer(FileError),
    Good {
        pocket: Box<Pocket>,
        tie: Tie,
    },
}

impl Read {
    /// Sort a file's bytes into the cases above.
    pub(crate) fn of(bytes: Option<&[u8]>) -> Read {
        let Some(bytes) = bytes else { return Read::Missing };
        match Pocket::load(bytes) {
            Ok(pocket) => {
                let tie = Tie::of(bytes, pocket.generation, pocket.store().members().len() as u32);
                Read::Good { pocket: Box::new(pocket), tie }
            }
            // Rust note: `name @ pattern` matches the pattern and also binds the whole value to
            // `name`; `(A | B)` matches either.
            Err(e @ (FileError::NewerVersion(_) | FileError::UnknownSection(_))) => Read::Newer(e),
            Err(e) => Read::Damaged(e),
        }
    }

    fn exists(&self) -> bool {
        !matches!(self, Read::Missing)
    }

    fn tie(&self) -> Option<Tie> {
        match self {
            Read::Good { tie, .. } => Some(*tie),
            _ => None,
        }
    }

    /// Its generation when it read (any game's).
    pub(crate) fn generation(&self) -> Option<u32> {
        match self {
            Read::Good { pocket, .. } => Some(pocket.generation),
            _ => None,
        }
    }

    /// Its generation when it's this game's store.
    fn generation_for(&self, trainer: u32) -> Option<u32> {
        match self {
            Read::Good { pocket, .. } if pocket.trainer == trainer => Some(pocket.generation),
            _ => None,
        }
    }
}

/// One of the two store files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Pocket,
    Backup,
}

/// Where the loaded store came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Pocket,
    Backup,
    /// A new, empty store.
    New,
}

impl From<Which> for Source {
    fn from(w: Which) -> Source {
        match w {
            Which::Pocket => Source::Pocket,
            Which::Backup => Source::Backup,
        }
    }
}

/// What the save said about the store that was loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agreement {
    /// Its tie matched (rule 1).
    Matched,
    /// It had a tie that no file matched (rule 2).
    Mismatch,
    /// It holds a game with no tie (rule 3).
    NoRecord,
    /// It holds no game (rule 4).
    NoGame,
}

/// The decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Choice {
    pub from: Source,
    pub agreement: Agreement,
    /// The files to copy aside before anything is written.
    pub keep: Vec<Which>,
    /// Set when nothing may be written: a file from a newer Duotone (why).
    pub refuse: Option<FileError>,
}

/// Decide (the rules above).
pub(crate) fn choose(save: SaveSays, pocket: &Read, backup: &Read) -> Choice {
    let files = [(Which::Pocket, pocket), (Which::Backup, backup)];
    let others = |chosen: Option<Which>| -> Vec<Which> {
        files.iter().filter(|(w, r)| Some(*w) != chosen && r.exists()).map(|(w, _)| *w).collect()
    };
    if let Some(e) = files.iter().find_map(|(_, r)| match r {
        Read::Newer(e) => Some(e.clone()),
        _ => None,
    }) {
        let agreement = match save {
            SaveSays::NoGame => Agreement::NoGame,
            SaveSays::Game { tie: Some(_), .. } => Agreement::Mismatch,
            SaveSays::Game { tie: None, .. } => Agreement::NoRecord,
        };
        return Choice { from: Source::New, agreement, keep: Vec::new(), refuse: Some(e) };
    }
    let (trainer, tie) = match save {
        SaveSays::NoGame => {
            return Choice {
                from: Source::New,
                agreement: Agreement::NoGame,
                keep: others(None),
                refuse: None,
            };
        }
        SaveSays::Game { trainer, tie } => (trainer, tie),
    };
    // Rust note: a "let chain": `if let … && let …` runs the block only when every pattern
    // matches, each able to use the names bound before it.
    // (only this game's file: a tie naming another trainer's file falls through to rule 2,
    // because a store loaded for the wrong game could never be written again)
    if let Some(want) = tie
        && let Some(&(which, _)) =
            files.iter().find(|(_, r)| r.tie() == Some(want) && r.generation_for(trainer).is_some())
    {
        let keep = if which == Which::Backup { others(Some(which)) } else { Vec::new() };
        return Choice { from: which.into(), agreement: Agreement::Matched, keep, refuse: None };
    }
    // the newer of this game's files; the .pocket wins a tie (Rust note: `max_by_key` keeps the
    // last of equals, so the .pocket is listed last)
    let newest = [(Which::Backup, backup), (Which::Pocket, pocket)]
        .into_iter()
        .filter_map(|(w, r)| r.generation_for(trainer).map(|g| (w, g)))
        .max_by_key(|&(_, g)| g);
    let chosen = newest.map(|(w, _)| w);
    let agreement = if tie.is_some() { Agreement::Mismatch } else { Agreement::NoRecord };
    let normal_pair = tie.is_none()
        && chosen == Some(Which::Pocket)
        && backup.generation_for(trainer).zip(newest).is_some_and(|(b, (_, p))| b < p);
    let keep = if normal_pair { Vec::new() } else { others(chosen) };
    Choice { from: chosen.map_or(Source::New, Source::from), agreement, keep, refuse: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 0x1111;
    const THEM: u32 = 0x2222;

    fn file(generation: u32, trainer: u32) -> (Read, Tie) {
        let mut p = Pocket::new();
        p.generation = generation;
        p.trainer = trainer;
        let bytes = p.save();
        let read = Read::of(Some(&bytes));
        let tie = read.tie().unwrap();
        (read, tie)
    }

    fn game(tie: Option<Tie>) -> SaveSays {
        SaveSays::Game { trainer: ME, tie }
    }

    fn choice(from: Source, agreement: Agreement, keep: &[Which]) -> Choice {
        Choice { from, agreement, keep: keep.to_vec(), refuse: None }
    }

    #[test]
    fn the_pocket_that_matches_is_loaded_and_the_backup_left_alone() {
        let (p, tp) = file(5, ME);
        let (b, _) = file(4, ME);
        assert_eq!(choose(game(Some(tp)), &p, &b), choice(Source::Pocket, Agreement::Matched, &[]));
    }

    #[test]
    fn the_backup_that_matches_is_loaded_and_the_pocket_kept() {
        // a power cut after the file was written, before the game's save: the save is the old one
        let (p, _) = file(5, ME);
        let (b, tb) = file(4, ME);
        assert_eq!(
            choose(game(Some(tb)), &p, &b),
            choice(Source::Backup, Agreement::Matched, &[Which::Pocket])
        );
        // the write cut between its two renames: no .pocket, the old one is the backup
        assert_eq!(
            choose(game(Some(tb)), &Read::Missing, &b),
            choice(Source::Backup, Agreement::Matched, &[])
        );
    }

    #[test]
    fn neither_matching_loads_the_newer_and_keeps_the_other() {
        let (_, stranger) = file(99, ME);
        let (p, _) = file(5, ME);
        let (b, _) = file(4, ME);
        assert_eq!(
            choose(game(Some(stranger)), &p, &b),
            choice(Source::Pocket, Agreement::Mismatch, &[Which::Backup])
        );
        let (p, _) = file(3, ME);
        assert_eq!(
            choose(game(Some(stranger)), &p, &b),
            choice(Source::Backup, Agreement::Mismatch, &[Which::Pocket])
        );
        // equal generations: the .pocket
        let (p, _) = file(4, ME);
        assert_eq!(choose(game(Some(stranger)), &p, &b).from, Source::Pocket);
    }

    #[test]
    fn another_games_store_is_never_loaded_but_kept() {
        let (p, _) = file(5, THEM);
        let (b, _) = file(4, ME);
        assert_eq!(choose(game(None), &p, &b), choice(Source::Backup, Agreement::NoRecord, &[Which::Pocket]));
        let (b, _) = file(4, THEM);
        assert_eq!(
            choose(game(None), &p, &b),
            choice(Source::New, Agreement::NoRecord, &[Which::Pocket, Which::Backup])
        );
    }

    #[test]
    fn a_save_without_a_record_takes_its_newest_store() {
        let (p, _) = file(5, ME);
        let (b, _) = file(4, ME);
        assert_eq!(
            choose(game(None), &p, &b),
            choice(Source::Pocket, Agreement::NoRecord, &[]),
            "the normal pair"
        );
        assert_eq!(choose(game(None), &Read::Missing, &b), choice(Source::Backup, Agreement::NoRecord, &[]));
        assert_eq!(
            choose(game(None), &Read::Missing, &Read::Missing),
            choice(Source::New, Agreement::NoRecord, &[])
        );
    }

    #[test]
    fn a_damaged_file_is_kept_and_the_other_used() {
        let whole = Pocket::new().save();
        let damaged = Read::of(Some(&whole[..whole.len() - 3]));
        assert!(matches!(damaged, Read::Damaged(FileError::Truncated)));
        let (b, tb) = file(4, ME);
        assert_eq!(
            choose(game(Some(tb)), &damaged, &b),
            choice(Source::Backup, Agreement::Matched, &[Which::Pocket])
        );
        let (p, _) = file(5, ME);
        let damaged = Read::of(Some(b"x"));
        assert_eq!(
            choose(game(None), &p, &damaged),
            choice(Source::Pocket, Agreement::NoRecord, &[Which::Backup])
        );
    }

    #[test]
    fn a_save_without_a_game_starts_a_new_store_and_keeps_what_was_there() {
        let (p, _) = file(5, ME);
        assert_eq!(
            choose(SaveSays::NoGame, &p, &Read::Missing),
            choice(Source::New, Agreement::NoGame, &[Which::Pocket])
        );
        assert_eq!(
            choose(SaveSays::NoGame, &Read::Missing, &Read::Missing),
            choice(Source::New, Agreement::NoGame, &[])
        );
    }

    #[test]
    fn a_newer_duotones_file_refuses_every_write() {
        let (p, tp) = file(5, ME);
        let mut bytes = Pocket::new().save();
        bytes[8] = 2; // version 2
        let newer = Read::of(Some(&bytes));
        let c = choose(game(Some(tp)), &newer, &p);
        assert_eq!(c.from, Source::New);
        assert_eq!(c.refuse, Some(FileError::NewerVersion(2)));
        assert!(c.keep.is_empty(), "nothing is touched");
    }

    /// One file's state in the table below.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum State {
        Missing,
        Damaged,
        Newer,
        /// This game's store at a generation.
        Mine(u32),
        /// Another game's store.
        Theirs,
    }

    fn read_of(s: State) -> Read {
        match s {
            State::Missing => Read::Missing,
            State::Damaged => Read::of(Some(b"not a store")),
            State::Newer => {
                let mut bytes = Pocket::new().save();
                bytes[8] = 2;
                Read::of(Some(&bytes))
            }
            State::Mine(g) => file(g, ME).0,
            State::Theirs => file(1, THEM).0,
        }
    }

    /// Every save kind × every state of each file, checked against the rules' promises
    /// (review M5): another game's file is never loaded; a write is refused exactly when either
    /// file is a newer Duotone's; the store loaded is a file that exists and read; the file the
    /// save's tie names loads when it's there; every existing file not loaded is kept, except
    /// the backup when the .pocket loads matched and the normal pair (rule 3).
    #[test]
    fn every_combination_keeps_the_rules_promises() {
        let states =
            [State::Missing, State::Damaged, State::Newer, State::Mine(1), State::Mine(2), State::Theirs];
        let saves = [
            ("no game", SaveSays::NoGame),
            ("no record", game(None)),
            ("tie A", game(Some(file(1, ME).1))),
            ("tie B", game(Some(file(2, ME).1))),
            ("a tie no file has", game(Some(file(7, ME).1))),
            // a tie naming another trainer's file (only a bug could write one): never loaded
            ("a tie of their file", game(Some(file(1, THEM).1))),
        ];
        let mut cases = 0;
        for (kind, save) in saves {
            for p in states {
                for b in states {
                    let (pr, br) = (read_of(p), read_of(b));
                    let c = choose(save, &pr, &br);
                    let at = format!("{kind}, .pocket {p:?}, .pocket.bak {b:?}: {c:?}");
                    let state_of = |w: Which| if w == Which::Pocket { p } else { b };
                    let read_by = |w: Which| if w == Which::Pocket { &pr } else { &br };
                    let loaded = match c.from {
                        Source::Pocket => Some(Which::Pocket),
                        Source::Backup => Some(Which::Backup),
                        Source::New => None,
                    };
                    // a newer Duotone's file: refused, nothing loaded, nothing touched
                    let newer = p == State::Newer || b == State::Newer;
                    assert_eq!(c.refuse.is_some(), newer, "{at}");
                    if newer {
                        assert!(loaded.is_none() && c.keep.is_empty(), "{at}");
                        continue;
                    }
                    // what loads is this game's file, one that exists and read
                    if let Some(w) = loaded {
                        assert!(matches!(state_of(w), State::Mine(_)), "{at}");
                        assert!(matches!(save, SaveSays::Game { .. }), "{at}");
                    }
                    // the file the tie names loads when it's there (the .pocket first)
                    if let SaveSays::Game { tie: Some(t), .. } = save {
                        let named = [Which::Pocket, Which::Backup]
                            .into_iter()
                            .find(|&w| read_by(w).tie() == Some(t) && matches!(state_of(w), State::Mine(_)));
                        assert_eq!(loaded.filter(|_| named.is_some()), named, "{at}");
                        assert_eq!(c.agreement == Agreement::Matched, named.is_some(), "{at}");
                        if named.is_none() {
                            assert_eq!(c.agreement, Agreement::Mismatch, "{at}");
                        }
                    }
                    // without a match, the newer of this game's files (the .pocket on a tie)
                    if c.agreement != Agreement::Matched && matches!(save, SaveSays::Game { .. }) {
                        let gen_of = |s: State| if let State::Mine(g) = s { Some(g) } else { None };
                        let want = match (gen_of(p), gen_of(b)) {
                            (Some(x), Some(y)) => Some(if y > x { Which::Backup } else { Which::Pocket }),
                            (Some(_), None) => Some(Which::Pocket),
                            (None, Some(_)) => Some(Which::Backup),
                            (None, None) => None,
                        };
                        assert_eq!(loaded, want, "{at}");
                    }
                    // every existing file not loaded is kept, with the two documented exceptions
                    let normal_pair = c.agreement == Agreement::NoRecord
                        && matches!((p, b), (State::Mine(x), State::Mine(y)) if y < x);
                    let backup_spared =
                        loaded == Some(Which::Pocket) && (c.agreement == Agreement::Matched || normal_pair);
                    let want_keep: Vec<Which> = [Which::Pocket, Which::Backup]
                        .into_iter()
                        .filter(|&w| state_of(w) != State::Missing && Some(w) != loaded)
                        .filter(|&w| !(w == Which::Backup && backup_spared))
                        .collect();
                    assert_eq!(c.keep, want_keep, "{at}");
                    if save == SaveSays::NoGame {
                        assert_eq!((c.from, c.agreement), (Source::New, Agreement::NoGame), "{at}");
                    }
                    cases += 1;
                }
            }
        }
        assert_eq!(cases, 6 * 5 * 5, "every combination without a newer file was checked");
    }
}
