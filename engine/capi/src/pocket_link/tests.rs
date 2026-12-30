//! The Pocket link against a model of the game's side, played in a pretend main RAM.
//!
//! **Why a model and not pocket.cpp itself:** pocket.cpp is DS code. It keeps its own address in
//! a u32 (`self`), calls the game's functions at fixed ROM addresses (the box insert, the PP
//! restore, the box accessor) and lives in IronSave.dll beside the save block; none of that
//! builds or runs on the machine the tests run on. So `Game` below plays the same protocol, one
//! function per C++ function, named after it (`where_now` = `whereNow`, `gate_start` =
//! `gateStart` ...), in tests/game.rs. **How the copy is kept honest:** each path of the game's model that a test
//! window can reach has a twin run on the real code in the game, tools/debug/pocket_game.py; each
//! test's comment names its twin or says why it has none (the app's own search and version checks
//! need no game logic; a few game states can't be set up in a window). Both read the field
//! offsets from the one mailbox description (src/mailboxes/IRONPOCK.json). A change to
//! pocket.cpp's rules changes this model in the same commit (pocket.cpp's header says so).

use super::*;
use duo_pocket::{Catalog, Dex, Limits, MonFacts};
use duo_pocket_keep::{Agreement, Source, Tie};
use duo_reader::memory::RamMut;
use std::cell::Cell;
use std::path::Path;

const ME: u32 = 0x00C0_FFEE;
const THEM: u32 = 0x0BAD_CAFE;
/// Where the pretend game keeps its mailbox: in PMC's pool, as our modules are.
const AT: u32 = MAIN_RAM + MAIN_RAM_SIZE - 0x2_0000;
/// Where it keeps its save data (the live trainer at +0x19414).
const SAVE: u32 = MAIN_RAM + 0x10_0000;

struct NoDex;

impl Dex for NoDex {
    fn read(&self, _: &MonBytes) -> Option<MonFacts> {
        None
    }
    fn write(&self, _: &mut MonBytes, _: &MonFacts) {}
    fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
        u32::from(level).pow(3)
    }
    fn bank_unit(&self) -> u32 {
        32
    }
}

mod everyone;
mod game;
mod inbox;
use game::{Game, Poll};

/// The app's side: a keeper on a slot in a folder of its own, and the link.
struct App {
    dir: tempfile::TempDir,
    keeper: Keeper,
    link: PocketLink,
    sav: Vec<u8>,
    /// The save memory's write-outs to the `.sav` so far.
    write_outs: Cell<u32>,
}

impl App {
    fn new(sav: Vec<u8>) -> App {
        App::with(sav, |_| {})
    }
    /// `prepare` gets the slot's folder before the keeper opens it.
    fn with(sav: Vec<u8>, prepare: impl FnOnce(&Path)) -> App {
        let dir = tempfile::tempdir().unwrap();
        prepare(dir.path());
        let keeper = Keeper::open(&dir.path().join("Duotone.slot1.sav"), Some(&sav));
        App { dir, keeper, link: PocketLink::new(7), sav, write_outs: Cell::new(0) }
    }
    fn frame(&mut self, game: &mut Game) -> u32 {
        self.frame_on(&mut RamMut(&mut game.ram))
    }
    /// Where the game would put a Pokémon away now, as the app tells it (duo_pocket_where_now).
    fn goes(&self, game: &mut Game) -> Goes {
        self.link.goes(&RamMut(&mut game.ram), &self.keeper)
    }
    fn frame_on(&mut self, mem: &mut impl GameMemoryWrite) -> u32 {
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &NoDex,
            limits: Limits { level_cap: 100, ev_ceiling: 510, badges: 0, known: true },
            plan: crate::pocket::land_plan(),
        };
        // the emulator's write-out: the save memory to the slot's .sav (SaveManager::FlushNow)
        let (sav, path, write_outs) = (&self.sav, self.keeper.files().sav.clone(), &self.write_outs);
        let mut write_out = || {
            write_outs.set(write_outs.get() + 1);
            std::fs::write(&path, sav).map_err(|e| e.to_string())
        };
        self.link.frame(mem, &mut self.keeper, &self.sav, &mut write_out, &ctx)
    }
    fn members(&self) -> usize {
        self.keeper.pocket().store().members().len()
    }
    /// A save as the game makes it: the gate, then one poll a frame with the app's frame between
    /// (the card write itself always works here). What the save ended as, and the app's bits.
    fn save(&mut self, game: &mut Game) -> (Poll, u32) {
        self.save_for(game, u32::MAX)
    }
    /// The same for at most `frames` frames (Poll::Wait: still held then).
    fn save_for(&mut self, game: &mut Game, frames: u32) -> (Poll, u32) {
        if !game.gate_start() {
            game.written();
            return (Poll::Start, 0);
        }
        self.held_for(game, frames)
    }
    /// A held save polled for at most `frames` more frames; its card write runs at Poll::Start.
    fn held_for(&mut self, game: &mut Game, frames: u32) -> (Poll, u32) {
        let (end, bits) = self.polled(game, frames);
        if end == Poll::Start {
            game.written();
        }
        (end, bits)
    }
    /// The same, but the card write is cut at Poll::Start (a reset, the app closed): the store
    /// file is written, the card isn't.
    fn held_for_no_write(&mut self, game: &mut Game) -> (Poll, u32) {
        self.polled(game, u32::MAX)
    }
    fn polled(&mut self, game: &mut Game, frames: u32) -> (Poll, u32) {
        let mut bits = 0;
        for _ in 0..frames {
            bits |= self.frame(game);
            match game.gate_poll() {
                Poll::Wait => {}
                end => return (end, bits),
            }
        }
        (Poll::Wait, bits)
    }
    /// The first save of an old save (no record 3 yet): it ties the store, and nothing leaves a
    /// box before it (review M1). The card write ran and the save memory names the tie.
    fn tie_first(&mut self, game: &mut Game) {
        let boxes = game.in_pc();
        self.in_field(game, 30);
        assert_eq!(game.in_pc(), boxes, "nothing moves before the save is tied to a store");
        assert_eq!(self.save(game).0, Poll::Start);
        self.saved(game.record3.unwrap());
    }
    /// `frames` frames with the player free in the field: the app's frame, then the game's field
    /// step (which of the two runs first in a frame doesn't matter: the step stops at a full queue
    /// and the app takes it at its next frame), then one more app frame.
    fn in_field(&mut self, game: &mut Game, frames: u32) {
        for _ in 0..frames {
            self.frame(game);
            game.field_step();
        }
        self.frame(game);
    }
    /// The save memory now names `tie` (the game's card write after a written answer).
    fn saved(&mut self, tie: Tie) {
        self.sav =
            duo_pocket_keep::test_saves::save(ME, Some(&[(RECORD_ID, RECORD_VERSION, &tie.to_record())]));
    }
}

use duo_pocket_keep::{RECORD_ID, RECORD_VERSION};

/// The write-out when the test has put the `.sav` on the disk itself (or has none).
fn disk_as_is() -> impl FnMut() -> Result<(), String> {
    || Ok(())
}

/// A save memory holding ME's game (and none of our block's records).
fn saved_game() -> Vec<u8> {
    duo_pocket_keep::test_saves::save(ME, None)
}

/// pocket_game.py's `serve`, `catch` and `save`.
#[test]
fn a_catch_goes_into_the_store_and_the_save_carries_its_tie() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    assert_eq!(app.goes(&mut game), Goes::NoStore, "no app yet");
    assert!(!game.deposit(1), "no app yet: the game's box");
    assert_eq!((game.get(mb::OFF_NO_APP_TO_BOX), game.boxed.clone()), (1, vec![1]));
    assert_eq!(app.frame(&mut game) & happened::FOUND, happened::FOUND);
    assert_eq!((game.get(mb::OFF_SERVED), game.get(mb::OFF_SERVED_SESSION)), (7, 1));
    assert_eq!(game.get(mb::OFF_ROOM), 16, "one place for 16");
    assert_eq!(app.goes(&mut game), Goes::Store, "the app and the game agree");
    assert!(game.deposit(2));
    assert_eq!(app.frame(&mut game) & happened::TOOK, happened::TOOK);
    assert_eq!((app.members(), game.get(mb::OFF_TAKEN_SEQ), game.get(mb::OFF_ROOM)), (1, 1, 15));
    let (end, bits) = app.save(&mut game);
    assert_eq!((end, bits & happened::SAVED), (Poll::Start, happened::SAVED));
    let tie = game.record3.unwrap();
    assert_eq!((tie.generation, tie.pokemon), (1, 1));
    let file = std::fs::read(&app.keeper.files().pocket).unwrap();
    assert_eq!(Tie::of(&file, 1, 1), tie, "the tie is the file's");
    assert_eq!(app.frame(&mut game) & happened::SAVED, 0, "an ask is answered once");
}

/// pocket_game.py's `queue` has no twin in the game yet (Poké Transfer's six: review M3, piece
/// 2b-2); the count is the game's own `queueFullToBox`.
#[test]
fn two_in_one_frame_go_in_and_a_third_goes_to_the_box_as_queue_full() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    assert!(game.deposit(1) && game.deposit(2));
    assert_eq!(app.goes(&mut game), Goes::BoxQueueFull, "the caught screen's words agree");
    assert!(!game.deposit(3), "the queue is full: the game's box");
    assert_eq!((game.get(mb::OFF_QUEUE_FULL_TO_BOX), game.get(mb::OFF_FULL_TO_BOX)), (1, 0));
    let out = app.frame(&mut game);
    assert_eq!(app.members(), 2);
    assert_eq!(
        out & (happened::QUEUE_FULL | happened::STORE_FULL),
        happened::QUEUE_FULL,
        "not \"the store is full\""
    );
}

/// pocket_game.py's `full` (with the app's room capped at 0).
#[test]
fn a_full_store_sends_the_rest_to_the_box() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    for n in 0..16 {
        assert!(game.deposit(n), "{n}");
        app.frame(&mut game);
    }
    assert_eq!((app.members(), game.get(mb::OFF_ROOM)), (16, 0));
    assert_eq!(app.goes(&mut game), Goes::BoxStoreFull, "the caught screen's words agree");
    assert!(!game.deposit(99));
    assert_eq!(game.get(mb::OFF_FULL_TO_BOX), 1);
    assert_eq!(app.frame(&mut game) & happened::STORE_FULL, happened::STORE_FULL);
    assert_eq!(app.members(), 16);
}

/// pocket_game.py's `full` itself: the test switch's cap on `room`.
#[test]
fn the_room_cap_test_switch_makes_the_store_full() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.link.set_test(true, Some(0));
    app.frame(&mut game);
    assert_eq!(game.get(mb::OFF_ROOM), 0);
    assert_eq!(app.goes(&mut game), Goes::BoxStoreFull);
    assert!(!game.deposit(1));
    assert_eq!(app.frame(&mut game) & happened::STORE_FULL, happened::STORE_FULL);
}

/// pocket_game.py's `fail`.
#[test]
fn a_failed_write_answers_failed() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    // the slot's folder is gone: the store file can't be written
    let folder = app.keeper.files().pocket.parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(&folder).unwrap();
    let (end, bits) = app.save(&mut game);
    assert_eq!((end, bits & happened::SAVE_FAILED), (Poll::Fail, happened::SAVE_FAILED));
    assert_eq!(game.get(mb::OFF_SAVE_RESULT), mb::RESULT_FAILED);
}

/// pocket_game.py's `refused`: a newer Duotone's store file in the slot.
#[test]
fn a_refused_store_takes_nothing_and_answers_no_store() {
    let mut game = Game::new();
    let mut app = App::with(saved_game(), |dir| {
        let mut k = Keeper::open(&dir.join("Duotone.slot1.sav"), Some(&saved_game()));
        k.commit(ME, &mut disk_as_is()).unwrap();
        let file = dir.join("Duotone.slot1.pocket");
        let mut newer = std::fs::read(&file).unwrap();
        newer[8] = 2; // the format version: a newer Duotone's
        std::fs::write(&file, &newer).unwrap();
    });
    assert!(app.keeper.opened().refused.is_some());
    app.frame(&mut game);
    assert_eq!(game.get(mb::OFF_ROOM), 0, "nothing may go in");
    assert_eq!(app.goes(&mut game), Goes::BoxStoreRefused, "refused, not full");
    assert!(!game.deposit(1));
    assert_eq!(
        app.frame(&mut game) & (happened::STORE_REFUSED | happened::STORE_FULL),
        happened::STORE_REFUSED,
        "the box because the file is refused, not because the store is full"
    );
    let (end, _) = app.save(&mut game);
    assert_eq!((end, game.get(mb::OFF_SAVE_RESULT)), (Poll::Start, mb::RESULT_NO_STORE), "saved without it");
    assert_eq!(game.record3, None, "record 3 left alone");
    assert!(app.dir.path().join("Duotone.slot1.pocket").exists(), "the newer file is never written over");
}

/// pocket_game.py's `reset`.
#[test]
fn a_reset_drops_the_unsaved_catches_from_the_store_too() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    app.save(&mut game);
    let tie = game.record3.unwrap();
    app.saved(tie);
    assert!(game.deposit(5));
    app.frame(&mut game);
    assert_eq!(app.members(), 1);
    // the player resets without saving: the module is loaded anew and reads the save
    game.boot(AT);
    let out = app.frame(&mut game);
    assert_eq!(out & (happened::FOUND | happened::REOPENED), happened::FOUND | happened::REOPENED);
    assert_eq!(app.members(), 0, "the catch the game lost isn't in the store either");
    assert_eq!(game.get(mb::OFF_SERVED), 7);
}

/// The island opened at a PC (the Pocket Key's first use) is kept by the next save and by nothing
/// else: a reset or a save state before one takes it back, and another game never sees it. Twin:
/// tools/debug/pocket_open.py.
#[test]
fn an_opened_island_is_kept_by_a_save_alone() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    app.save(&mut game);
    app.saved(game.record3.unwrap());
    // the PC page's change (pocket_pc `open_island`)
    let open = |app: &mut App| {
        app.keeper.pocket_mut().open_island(1_800_000_000, 0, duo_pocket::Stat::Speed).unwrap();
        app.link.store_changed();
    };
    let island = |app: &App| app.keeper.pocket().island().is_some();
    open(&mut app);
    game.boot(AT); // reset without saving
    app.frame(&mut game);
    assert!(!island(&app), "no save, no island");
    open(&mut app);
    app.link.forget_game(9); // a save state loaded
    app.frame(&mut game);
    assert!(!island(&app), "a save state doesn't carry it");
    open(&mut app);
    assert_eq!(app.save(&mut game).0, Poll::Start);
    app.saved(game.record3.unwrap());
    game.boot(AT);
    app.frame(&mut game);
    assert!(island(&app), "saved: open for good");
    game.set_trainer(THEM); // a new game in the slot
    app.frame(&mut game);
    assert!(!island(&app), "another game's island isn't this one's");
}

/// Review M1's second case: the store written, the game's card write failed, then a reset. The
/// store isn't "dirty" (it was written), yet it follows the save, which names the older file.
/// pocket_game.py's `reset` and `restart` (in the game the store was written, then reset).
#[test]
fn a_new_session_always_follows_the_save() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    app.save(&mut game);
    app.saved(game.record3.unwrap()); // generation 1, empty
    assert!(game.deposit(5));
    app.frame(&mut game);
    assert_eq!(app.save(&mut game).0, Poll::Start, "the store written (generation 2, 1 Pokémon) ...");
    // ... but the card write fails: the save memory still names generation 1
    game.boot(AT);
    app.frame(&mut game);
    assert_eq!(app.members(), 0, "the store is the one the save names");
    assert_eq!(app.keeper.opened().tie.map(|t| t.generation), Some(1));
}

/// pocket_game.py's `timeout`: the app stops answering (the test switch), the game gives up.
#[test]
fn a_give_up_keeps_what_the_app_took() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    assert!(game.deposit(1));
    app.frame(&mut game);
    assert_eq!(app.members(), 1, "taken");
    app.link.set_test(false, None); // the app hangs
    // the game doesn't know the test switch: it still queues, and goes() says so (the game's view)
    assert_eq!(app.goes(&mut game), Goes::Store, "paused: as the game decides");
    assert!(game.deposit(2), "the game still counts the app as answering: queued");
    let (end, bits) = app.save(&mut game);
    assert_eq!((end, bits), (Poll::Fail, 0), "no answer: \"couldn't save\"");
    assert_eq!(game.get(mb::OFF_SAVE_GIVE_UPS), 1);
    assert_eq!(
        (game.boxed.clone(), game.get(mb::OFF_RETURNED_SEQ)),
        (vec![2], 2),
        "the untaken one in the box"
    );
    assert!(!game.deposit(3), "the app isn't answering now: the box");
    assert_eq!(game.get(mb::OFF_NO_APP_TO_BOX), 2);
    app.link.set_test(true, None); // the app answers again
    let out = app.frame(&mut game);
    assert_eq!(out & happened::GAVE_UP, happened::GAVE_UP);
    assert_eq!(app.members(), 1, "what it took is kept, nothing taken twice");
    assert_eq!(game.get(mb::OFF_TAKEN_SEQ), 2);
    assert!(game.answering());
    let (end, _) = app.save(&mut game);
    assert_eq!(end, Poll::Start);
    assert_eq!(game.record3.map(|t| t.pokemon), Some(1), "the next save writes it");
}

/// Review L4: a Pokémon given back after a give-up that no box takes stays in the queue, and the
/// save after it fails rather than lose it.
/// No twin in the game: filling all 24 boxes in a test window is too slow to be worth it; the
/// path is `returnQueueToBox`'s false, the same code as pocket_game.py's `timeout` otherwise.
#[test]
fn a_give_up_with_every_box_full_never_saves_without_the_pokemon() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    app.link.set_test(false, None);
    assert!(game.deposit(1));
    game.boxes_full = true;
    assert_eq!(app.save(&mut game).0, Poll::Fail);
    assert_eq!(game.queued(), 1, "still in the queue");
    assert_eq!(app.save(&mut game).0, Poll::Fail, "no app, and no box for it: not saved");
    game.boxes_full = false;
    assert_eq!(app.save(&mut game).0, Poll::Start, "a box took it: saved as without an app");
    assert_eq!(game.boxed, vec![1]);
}

/// Review M5: a save that can't show "couldn't save" (any of the game's savers but our X menu's)
/// holds while the store can't be written, asks again every RetryWaitPolls, and finishes by itself
/// once a write works. From its RetryNoticeAsks-th ask (the game counts them: saveHeldAsks,
/// review M1) the app says it is trying again, with the reason. In the game: pocket_game.py's
/// `retry` (an optional area's save, which can't show it).
#[test]
fn a_save_that_cant_fail_asks_again_until_the_store_is_written() {
    let mut game = Game::new();
    game.may_fail = false;
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    assert!(game.deposit(1));
    app.frame(&mut game);
    let folder = app.keeper.files().pocket.parent().unwrap().to_path_buf();
    let kept = folder.with_extension("away");
    std::fs::rename(&folder, &kept).unwrap(); // the store file can't be written
    let (mut end, mut bits) = app.save_for(&mut game, 1);
    while game.get(mb::OFF_SAVE_HELD_ASKS) < mb::RETRY_NOTICE_ASKS {
        assert_eq!(end, Poll::Wait, "still held: never \"couldn't save\"");
        assert_eq!(bits & happened::SAVE_RETRYING, 0, "no notice before ask {}", mb::RETRY_NOTICE_ASKS);
        (end, bits) = app.held_for(&mut game, 1);
    }
    let (end, bits) = app.held_for(&mut game, 1); // the app answers that ask
    assert_eq!(end, Poll::Wait);
    assert_eq!(bits & happened::SAVE_RETRYING, happened::SAVE_RETRYING);
    assert!(app.link.save_problem().is_some());
    let log = app.link.take_log();
    assert_eq!(log.iter().filter(|l| l.contains("couldn't be written")).count(), 1, "logged once: {log:?}");
    std::fs::rename(&kept, &folder).unwrap(); // the disk is back
    let (end, _) = app.held_for(&mut game, 4 * mb::RETRY_WAIT_POLLS);
    assert_eq!(end, Poll::Start, "the save goes on by itself");
    assert_eq!(game.record3.map(|t| t.pokemon), Some(1), "with the store that holds the catch");
    assert_eq!(app.link.save_problem(), None);
    assert_eq!((game.get(mb::OFF_SAVE_HELD), game.get(mb::OFF_SAVE_HELD_ASKS)), (mb::HELD_NOTHING, 0));
}

/// A save that can show "couldn't save" fails at once (Playwright's M3 way 1), and a second
/// failed save by the player later is not taken for a save asking again: no "trying again".
/// In the game: pocket_game.py's `fail`.
#[test]
fn saves_the_player_makes_again_are_not_retries() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    let folder = app.keeper.files().pocket.parent().unwrap().to_path_buf();
    std::fs::remove_dir_all(&folder).unwrap();
    for _ in 0..3 {
        let (end, bits) = app.save(&mut game);
        assert_eq!((end, bits & happened::SAVE_RETRYING), (Poll::Fail, 0));
        assert_eq!(game.get(mb::OFF_SAVE_HELD_ASKS), 0, "each save counts its own asks");
        for _ in 0..2 * mb::RETRY_WAIT_POLLS {
            app.frame(&mut game);
        }
    }
}

/// Review M5: the app stops answering during a save that can't show "couldn't save": the game
/// gives up as before (the queue to its box, saveGiveUps), and the save goes ahead as with no app.
/// In the game: pocket_game.py's `retry` (its give-up half).
#[test]
fn a_give_up_on_a_save_that_cant_fail_goes_ahead_as_with_no_app() {
    let mut game = Game::new();
    game.may_fail = false;
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    app.link.set_test(false, None);
    assert!(game.deposit(3));
    assert_eq!(app.save(&mut game).0, Poll::Start, "saved, not stuck");
    assert_eq!((game.get(mb::OFF_SAVE_GIVE_UPS), game.boxed.clone()), (1, vec![3]), "the queue in the box");
    assert_eq!(game.record3, None, "no tie: the save is as with no app");
}

/// Piece 4a-1: a change the PC page made counts as unsaved, as a deposit does: the app shows it
/// in `unsavedChanges` until a store is written, and a save that would go ahead without the app
/// is held meanwhile (a Pokémon withdrawn into the party would otherwise be in the save's party
/// and in the old store file both). In the game (the count, not the hold): menu_pc_store.py's
/// `in` and `persist`.
#[test]
fn the_pc_pages_changes_hold_a_save_without_the_app_until_written() {
    let mut game = Game::new();
    game.may_fail = false;
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    assert_eq!(game.get(mb::OFF_UNSAVED_CHANGES), 0);
    app.link.store_changed();
    app.frame(&mut game);
    assert_eq!(game.get(mb::OFF_UNSAVED_CHANGES), 1, "the game sees the change");
    app.link.set_test(false, None); // the app hangs
    assert_eq!(app.save_for(&mut game, 400).0, Poll::Wait, "held, never saved without the store");
    assert_eq!(game.get(mb::OFF_SAVE_HELD), mb::HELD_TO_RETRY);
    app.link.set_test(true, None); // it answers again
    let (end, bits) = app.held_for(&mut game, u32::MAX);
    assert_eq!((end, bits & happened::SAVED), (Poll::Start, happened::SAVED), "the store written first");
    app.frame(&mut game);
    assert_eq!(game.get(mb::OFF_UNSAVED_CHANGES), 0, "written: nothing unsaved");
}

/// Review M5 with review L4: no app, every box full, a save that can't fail: it waits (never
/// saved without the Pokémon), and goes ahead once a box takes it.
#[test]
fn a_save_that_cant_fail_waits_for_a_box() {
    let mut game = Game::new();
    game.may_fail = false;
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    app.link.set_test(false, None);
    assert!(game.deposit(1));
    game.boxes_full = true;
    let (end, _) = app.save_for(&mut game, mb::SAVE_WAIT_FRAMES + 10);
    assert_eq!((end, game.queued()), (Poll::Wait, 1), "held, the Pokémon still queued");
    assert_eq!(game.get(mb::OFF_SAVE_HELD), mb::HELD_FOR_BOX);
    game.boxes_full = false;
    assert_eq!(app.held_for(&mut game, 2).0, Poll::Start);
    assert_eq!(game.boxed, vec![1]);
}

/// Review N9: a Pokémon the store can't keep at all (past its absolute limit, 720) is given back:
/// the game puts it in its own box before its save, and the save goes through. No twin in the
/// game (a store of 720 Pokémon is too slow to build in a test window; reachable only by the old
/// PC's move in piece 2b-2 branch c).
#[test]
fn a_pokemon_the_store_cant_keep_is_given_back_to_the_box() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    let bits = deposit_past_the_limit(&mut app, &mut game, 9);
    assert_eq!(bits & happened::GAVE_BACK, happened::GAVE_BACK);
    assert_eq!(game.get(mb::OFF_GIVE_BACK), 1);
    assert_eq!(app.members(), duo_pocket::store::STORE_MAX, "not taken");
    let (end, save_bits) = app.save(&mut game);
    assert_eq!(end, Poll::Start, "the save goes through");
    assert_eq!((game.boxed.clone(), game.get(mb::OFF_FULL_TO_BOX)), (vec![9], 1), "in the game's box");
    // review S2: its return counts in fullToBox, but it was told once, at the give-back
    let later = save_bits | app.frame(&mut game);
    assert_eq!(later & (happened::STORE_FULL | happened::STORE_REFUSED), 0, "not told again as full");
    assert_eq!(game.queued(), 0);
    assert!(game.record3.is_some(), "the store written without it");
}

/// The store at its absolute limit (720), and a Pokémon queued anyway (as branch c's first move
/// of the old PC will, past the limit), then the app's frame: its bits.
fn deposit_past_the_limit(app: &mut App, game: &mut Game, n: u8) -> u32 {
    let catalog = Catalog::stand_in();
    let ctx = Context {
        catalog: &catalog,
        dex: &NoDex,
        limits: Limits { level_cap: 100, ev_ceiling: 510, badges: 0, known: true },
        plan: crate::pocket::land_plan(),
    };
    for i in 0..duo_pocket::store::STORE_MAX {
        let mut mon: MonBytes = [0; duo_pocket::mon::MON_BYTES];
        mon[..2].copy_from_slice(&(i as u16).to_le_bytes());
        app.keeper.pocket_mut().admit_from_old_pc(mon, &ctx).unwrap();
    }
    app.frame(game);
    assert_eq!(game.get(mb::OFF_ROOM), 0);
    game.set(mb::OFF_ROOM, 1);
    assert!(game.deposit(n), "queued");
    app.frame(game)
}

/// Review L1: a Pokémon given back while every box is full holds the save, and the store file is
/// not written again at each poll meanwhile: the boxes are tried first, the app asked only once
/// one takes it. The app says each frame that the save waits for a box (piece 4's notice).
#[test]
fn a_given_back_pokemon_with_every_box_full_waits_without_writing_the_store() {
    let mut game = Game::new();
    game.may_fail = false;
    let mut app = App::new(saved_game());
    deposit_past_the_limit(&mut app, &mut game, 9);
    assert_eq!(game.get(mb::OFF_GIVE_BACK), 1);
    game.boxes_full = true;
    let asks = game.get(mb::OFF_SAVE_ASK);
    let (end, bits) = app.save_for(&mut game, 100);
    assert_eq!(end, Poll::Wait);
    assert_eq!(game.get(mb::OFF_SAVE_ASK), asks, "the store isn't asked for while no box takes it");
    assert_eq!(bits & happened::SAVE_WAITS_FOR_BOX, happened::SAVE_WAITS_FOR_BOX);
    game.boxes_full = false;
    let (end, _) = app.held_for(&mut game, 4);
    assert_eq!(end, Poll::Start);
    assert_eq!((game.boxed.clone(), game.get(mb::OFF_SAVE_ASK)), (vec![9], asks + 1), "boxed, then one ask");
    assert_eq!(app.frame(&mut game) & happened::SAVE_WAITS_FOR_BOX, 0);
}

/// Review M8: the game cancels a save the gate holds (link features): nothing was started, so
/// the game's cancel is skipped and the hold dropped; the app's late answer is for an ask no save
/// waits for, and the next save asks anew. No twin in the game (the cancels are in link features).
#[test]
fn a_cancelled_held_save_is_dropped_and_its_late_answer_ignored() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    assert!(game.gate_start(), "held");
    assert!(game.gate_cancel(), "the game's cancel skipped");
    assert_eq!(game.gate_poll(), Poll::Open, "nothing held");
    app.frame(&mut game); // the app answers the old ask
    assert!(!game.gate_cancel(), "nothing held: the game's own cancel runs");
    let (end, _) = app.save(&mut game);
    assert_eq!(end, Poll::Start);
    assert_eq!(game.get(mb::OFF_SAVE_ASK), 2, "a new ask");
}

/// Review 2, L9: the two queue states the game can't make (a queue longer than its slots, a slot
/// that isn't the deposit expected) are treated as a Pokémon the store won't take: nothing taken,
/// no save through, logged once, until a new session. No twin in the game (the game can't make
/// them; the RAM would have to be written by hand).
#[test]
fn a_queue_the_game_cant_make_stops_saves_and_is_logged_once() {
    for broken in ["too long", "wrong slot"] {
        let mut game = Game::new();
        let mut app = App::new(saved_game());
        app.frame(&mut game);
        app.link.take_log();
        assert!(game.deposit(1));
        if broken == "too long" {
            game.set(mb::OFF_DEPOSIT_SEQ, 5);
        } else {
            let s = game.slot(0);
            game.ram[s..s + 4].copy_from_slice(&9u32.to_le_bytes());
        }
        for _ in 0..10 {
            app.frame(&mut game);
        }
        let log = app.link.take_log();
        assert_eq!(log.iter().filter(|l| l.contains("saves fail")).count(), 1, "{broken}: once: {log:?}");
        assert_eq!(
            (app.members(), game.get(mb::OFF_TAKEN_SEQ), game.get(mb::OFF_ROOM)),
            (0, 0, 0),
            "{broken}"
        );
        // review S1: the prediction and the bit after the fact give the same reason
        if broken == "wrong slot" {
            assert_eq!(app.goes(&mut game), Goes::BoxStoreRefused, "{broken}: the caught screen's words");
            assert!(!game.deposit(2), "{broken}: room 0: the game's box");
            let bits = app.frame(&mut game);
            assert_eq!(
                bits & (happened::STORE_FULL | happened::STORE_REFUSED),
                happened::STORE_REFUSED,
                "{broken}: the same reason as the prediction"
            );
        }
        assert_eq!(app.save(&mut game).0, Poll::Fail, "{broken}: no save with it left untaken");
        assert_eq!(game.get(mb::OFF_SAVE_RESULT), mb::RESULT_FAILED, "{broken}");
        // review L4: a save that can't fail waits, with the notice and its reason
        game.may_fail = false;
        let (end, bits) = app.save_for(&mut game, mb::RETRY_NOTICE_ASKS * (mb::RETRY_WAIT_POLLS + 1));
        assert_eq!((end, bits & happened::SAVE_RETRYING), (Poll::Wait, happened::SAVE_RETRYING), "{broken}");
        assert!(app.link.save_problem().is_some_and(|p| p.contains("queue")), "{broken}");
        assert!(game.gate_cancel());
        game.may_fail = true;
        // a new session (a reset: the game's memory starts again) clears it
        game.boot(AT);
        app.frame(&mut game);
        assert_eq!(app.save(&mut game).0, Poll::Start, "{broken}: saves again after a reset");
    }
}

/// Review 2, L10: two live copies first seen at the same look (an app attaching with an old copy
/// already in memory): the lowest address, whichever was made last, as the battle link's finder.
/// And forget_game forgets the held copy and the copies seen, so the next frame looks again.
/// The app's search alone (no twin).
#[test]
fn copies_first_seen_together_take_the_lowest_address_and_forget_game_looks_again() {
    for (first, second) in [(AT, AT - 0x2000), (AT - 0x2000, AT)] {
        let mut game = Game::new();
        game.boot(first);
        game.boot(second); // both live, neither served
        let mut app = App::new(saved_game());
        app.frame(&mut game);
        assert_eq!(app.link.mailbox(), AT - 0x2000, "made {first:#x} then {second:#x}");
    }
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    assert_eq!(app.link.mailbox(), AT);
    app.link.forget_game(9);
    assert_eq!((app.link.mailbox(), app.link.search.seen.len()), (0, 0));
    assert_eq!(app.frame(&mut game) & happened::FOUND, happened::FOUND, "found again at once");
    assert_eq!((app.link.mailbox(), game.get(mb::OFF_SERVED)), (AT, 9));
}

/// Review M6 / L8: a game started again elsewhere in memory; the old copy (served by us) stays.
/// The app's search alone (no twin needed: the game only writes `self`; pocket_game.py's `reset`
/// and `restart` find the mailbox again for real).
#[test]
fn a_newer_copy_elsewhere_in_memory_is_found_and_the_old_one_left() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    let elsewhere = AT - 0x2000;
    game.boot(elsewhere); // the old copy stays behind, still looking alive (and served)
    let mut found = false;
    for _ in 0..=WATCH_EVERY {
        found |= app.frame(&mut game) & happened::FOUND != 0;
    }
    assert!(found);
    assert_eq!(app.link.mailbox(), elsewhere);
    assert_eq!(game.get(mb::OFF_SERVED), 7);
}

/// Review L8: an old copy left behind that looks never served (as from a boot the app missed)
/// doesn't capture the link: the copy first seen later is the newer one, whatever the addresses.
#[test]
fn an_older_copy_never_takes_over() {
    let mut game = Game::new(); // copy A at AT
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    let newer = AT - 0x8000;
    game.boot(newer); // a reset: copy B, lower in memory; A stays behind
    for _ in 0..=WATCH_EVERY {
        app.frame(&mut game);
    }
    assert_eq!(app.link.mailbox(), newer);
    // A made to look never served
    let o = (AT - MAIN_RAM) as usize + mb::OFF_SERVED;
    game.ram[o..o + 4].fill(0);
    for _ in 0..=3 * WATCH_EVERY {
        app.frame(&mut game);
    }
    assert_eq!(app.link.mailbox(), newer, "the copy first seen earlier never takes over");
}

/// Review L3: a new game in this slot gets its own store at once, so its room is its own. No twin
/// yet (a second new game in the same slot of a test window).
#[test]
fn a_new_game_gets_a_new_store_at_once() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    for n in 0..16 {
        game.deposit(n);
        app.frame(&mut game);
    }
    assert_eq!(game.get(mb::OFF_ROOM), 0, "ME's store is full");
    app.save(&mut game);
    // a new game started in this slot (no save read: the same session)
    game.set_trainer(THEM);
    assert_eq!(app.frame(&mut game) & happened::NEW_GAME, happened::NEW_GAME);
    assert_eq!((app.keeper.pocket().trainer, app.members(), game.get(mb::OFF_ROOM)), (THEM, 0, 16));
    assert!(game.deposit(1), "its first catch goes to its own store");
    app.frame(&mut game);
    let (end, _) = app.save(&mut game);
    assert_eq!(end, Poll::Start);
    assert_eq!(app.keeper.opened().kept.len(), 1, "ME's store is kept aside");
}

/// A save without the Pocket Dimension (pocket.cpp 8): the mailbox is there but not published.
/// pocket_choice.py's `off`.
#[test]
fn a_game_without_the_pocket_dimension_has_no_store() {
    let mut game = Game::new();
    game.pocket_on = false;
    game.boot(AT);
    let mut app = App::new(saved_game());
    app.in_field(&mut game, 60);
    assert_eq!(app.goes(&mut game), Goes::NoStore);
    assert!(!app.link.serving(&RamMut(&mut game.ram)));
    assert!(!game.deposit(1), "a catch goes to the game's box");
    app.in_field(&mut game, 60);
    assert_eq!((app.members(), game.in_pc()), (0, vec![1]), "and stays there");
    assert_eq!((app.save(&mut game), app.write_outs.get()), ((Poll::Start, 0), 0), "no save is held");
    assert_eq!(game.record3, None);
}

/// A blank card, then a new game with the Pocket Dimension on: published in the same boot, and
/// the other way round. pocket_choice.py's `touch` and `tie`.
#[test]
fn a_new_games_choice_publishes_or_withdraws_in_the_same_boot() {
    let mut game = Game::new();
    game.pocket_on = false;
    game.boot(AT);
    let mut app = App::new(saved_game());
    app.in_field(&mut game, 60);
    let session = game.get(mb::OFF_SESSION);
    game.on_new_game(true);
    let mut bits = 0;
    for _ in 0..=LOOK_EVERY_SLOW {
        bits |= app.frame(&mut game);
    }
    assert_eq!(bits & happened::FOUND, happened::FOUND);
    assert!(game.answering() && game.get(mb::OFF_SESSION) != session, "served, as a new session");
    assert!(game.deposit(1));
    app.frame(&mut game);
    assert_eq!((app.members(), app.goes(&mut game)), (1, Goes::Store));
    assert_eq!(app.save(&mut game).0, Poll::Start);
    assert!(game.record3.is_some());

    game.on_new_game(false);
    app.frame(&mut game);
    assert_eq!(app.goes(&mut game), Goes::NoStore);
    assert!(!game.deposit(2), "the game with it off uses its boxes");
    assert_eq!(app.save(&mut game), (Poll::Start, 0));
    assert_eq!(game.record3, None, "and never carries the older game's tie");
}

/// The app's check alone (no twin: no ROM has another version).
#[test]
fn an_unknown_version_is_not_served() {
    let mut game = Game::new();
    game.set(mb::OFF_VERSION, mb::VERSION + 1);
    let mut app = App::new(saved_game());
    assert_eq!(app.frame(&mut game), happened::REFUSED);
    assert_eq!(game.get(mb::OFF_SERVED), 0, "the game keeps using its own box");
    assert_eq!(app.link.take_log().len(), 1);
}

/// Main RAM that counts what is read (review M6: no 4 MB copy every second).
struct Counting<'a> {
    ram: RamMut<'a>,
    bytes: Cell<usize>,
    biggest: Cell<usize>,
}

impl GameMemory for Counting<'_> {
    fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        self.bytes.set(self.bytes.get() + out.len());
        self.biggest.set(self.biggest.get().max(out.len()));
        self.ram.read(addr, out)
    }
}

impl GameMemoryWrite for Counting<'_> {
    fn write(&mut self, addr: u32, bytes: &[u8]) -> bool {
        self.ram.write(addr, bytes)
    }
}

/// Review M6: the app's search alone (no twin: the reads are counted here).
#[test]
fn the_link_reads_little_once_it_holds_the_mailbox_and_backs_off_without_one() {
    const MINUTE: usize = 3600;
    // the store's ROM: found at once, then only the pool now and then
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    let mut mem = Counting { ram: RamMut(&mut game.ram), bytes: Cell::new(0), biggest: Cell::new(0) };
    for _ in 0..MINUTE {
        app.frame_on(&mut mem);
    }
    assert_eq!(app.link.mailbox(), AT);
    let pool_looks = MINUTE / WATCH_EVERY as usize + 1;
    let all_once = MAIN_RAM_SIZE as usize;
    assert!(
        mem.bytes.get() <= all_once + pool_looks * POOL_BYTES as usize + MINUTE * 4096,
        "{} bytes read in a minute",
        mem.bytes.get()
    );
    assert!(mem.biggest.get() <= (duo_reader::mailbox::PIECE as usize) * 2, "never all of RAM at once");
    // a ROM without the store (every release): looks that slow down
    let mut empty = vec![0u8; MAIN_RAM_SIZE as usize];
    let mut app = App::new(saved_game());
    let mut mem = Counting { ram: RamMut(&mut empty), bytes: Cell::new(0), biggest: Cell::new(0) };
    for _ in 0..10 * MINUTE {
        app.frame_on(&mut mem);
    }
    let per_minute_later = {
        let before = mem.bytes.get();
        for _ in 0..MINUTE {
            app.frame_on(&mut mem);
        }
        mem.bytes.get() - before
    };
    // 30 looks a minute at most, one in ten of all RAM: ~27 MB, not the 240 MB of a 4 MB copy
    // every second
    assert!(per_minute_later <= 30 * POOL_BYTES as usize + 3 * MAIN_RAM_SIZE as usize, "{per_minute_later}");
}

/// The save-safety review's L2: three saves inside the emulator's own 2 s wait, the last one's
/// card write cut (a reset, the app closed). Each store write comes after the save memory is
/// written to the `.sav`, so the disk's save names the store file the write keeps as the backup:
/// killed now, the save on the disk loads the store it was made with. (Twins: pocket_game.py
/// checks the store's info `written_out` at every save, pocket_store.py's `flush` the `.sav` on
/// the disk right after a commit; a window can't cut a card write at the right moment.)
#[test]
fn each_store_write_comes_after_the_save_memory_reaches_the_disk() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.tie_first(&mut game); // save 1, written: the save memory names t1
    assert_eq!(app.save(&mut game).0, Poll::Start); // save 2, written ...
    let t2 = game.record3.unwrap();
    app.saved(t2); // ... into the save memory only
    let outs = app.write_outs.get();
    assert!(game.gate_start());
    assert_eq!(app.held_for_no_write(&mut game).0, Poll::Start); // save 3: its card write is cut
    assert_eq!(app.write_outs.get(), outs + 1, "once, for its one ask");
    assert_eq!(app.keeper.written_out(), Some(&Ok(())));
    let files = app.keeper.files().clone();
    assert_eq!(std::fs::read(&files.sav).unwrap(), app.sav, "the disk holds the save memory");
    let k = Keeper::open(&files.sav, None);
    let o = k.opened();
    assert_eq!((o.from, o.agreement, o.tie), (Source::Backup, Agreement::Matched, Some(t2)));
}

/// A save memory that can't be written to the `.sav` first: logged, and the store is still
/// written, as the disk's save says (review M2's rule). No twin: a window's save folder is
/// always writable.
#[test]
fn a_save_memory_not_written_out_still_saves_and_says_why() {
    let mut game = Game::new();
    // a folder where the .sav goes: nothing can be written there
    let mut app = App::with(saved_game(), |dir| std::fs::create_dir(dir.join("Duotone.slot1.sav")).unwrap());
    app.frame(&mut game);
    let (end, bits) = app.save(&mut game);
    assert_eq!((end, bits & happened::SAVED), (Poll::Start, happened::SAVED));
    assert!(
        app.link.take_log().iter().any(|l| l.contains("wasn't written to the .sav first")),
        "the log says why"
    );
}

#[test]
fn the_islands_own_time_is_written_but_holds_no_save() {
    let mut link = PocketLink::new(7);
    let before = link.revision();
    link.island_changed();
    assert_ne!(link.revision(), before, "the page reads the store again");
    assert!(link.dirty, "the next save writes it");
    assert_eq!(link.unsaved_changes, 0, "no Pokémon moved: the save gate isn't held");
    link.store_changed();
    assert_eq!(link.unsaved_changes, 1, "a change the page made is");
}

/// Piece 5: the game's limits reach the link at its first free field step and follow a Gym's
/// badge; reading them never makes the store need a save. Twin: tools/debug/pocket_badges.py
/// (a save with the Basic Badge, then a second badge written into the game's memory).
#[test]
fn the_games_limits_reach_the_link_and_follow_a_badge() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    assert_eq!(app.link.game_limits(), None, "nothing before the first free field step (levelCap 0)");
    let known = |app: &App| crate::pocket_limits::limits(app.link.game_limits(), None).rules.known;
    assert!(!known(&app), "the island's rules wait (review B1)");
    app.in_field(&mut game, 1);
    let first = crate::pocket_limits::GameLimits { level_cap: 17, badges: 0, level_cap_off: false };
    assert_eq!(app.link.game_limits(), Some(first));
    assert!(known(&app), "said: the island runs with them");
    let (revision, dirty) = (app.link.revision(), app.link.dirty);
    // a Gym won: the badge is set by its script, the next free step publishes it
    (game.badges, game.level_cap) = (1, 18);
    app.frame(&mut game);
    assert_eq!(app.link.game_limits(), Some(first), "not before the game's field step");
    app.in_field(&mut game, 1);
    assert_eq!(app.link.game_limits().map(|l| (l.badges, l.level_cap)), Some((1, 18)));
    assert_ne!(app.link.revision(), revision, "the page reads the store again");
    assert_eq!(app.link.dirty, dirty, "nothing in the store changed: no save asked for");
    let revision = app.link.revision();
    app.in_field(&mut game, 3);
    assert_eq!(app.link.revision(), revision, "the same numbers again change nothing");
    // the new-game setting "level cap off" (IronLevelCap() says 100 then)
    (game.settings, game.level_cap) = (mb::SETTING_NO_LEVEL_CAP, 100);
    app.in_field(&mut game, 1);
    assert!(app.link.game_limits().is_some_and(|l| l.level_cap_off && l.level_cap == 100));
    // a reset: the module's file image again (levelCap 0) until the next free step
    game.boot(AT);
    app.frame(&mut game);
    assert_eq!(app.link.game_limits(), None, "a module loaded anew has said nothing yet");
}

/// No mailbox held: no game limits (the app's own: no twin).
#[test]
fn no_mailbox_no_game_limits() {
    let mut app = App::new(saved_game());
    let mut ram = vec![0u8; MAIN_RAM_SIZE as usize];
    app.frame_on(&mut RamMut(&mut ram));
    assert_eq!(app.link.game_limits(), None);
}
