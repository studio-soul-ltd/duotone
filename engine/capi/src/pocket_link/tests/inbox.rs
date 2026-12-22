//! The inbox: the old PC moves across (piece 2b-2 branch c), and the save gate's rules that came
//! with it (review L2). The App and the game's model: the parent module.

use super::*;

/// pocket_game.py's `oldpc`: an old save's PC moves across in the field, past the store's own limit
/// (Q10), and the save after it marks record 3.
#[test]
fn the_old_pc_moves_across_past_the_limit_and_the_save_marks_record_3() {
    let mut game = Game::new();
    let pc: Vec<u8> = (1..=40).collect();
    game.with_pc(&pc);
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    assert_eq!(
        (game.get(mb::OFF_ROOM), game.get(mb::OFF_ROOM_MAX)),
        (16, 720),
        "one place for 16; 720 in all"
    );
    app.in_field(&mut game, 30);
    assert_eq!((game.in_pc().len(), app.members()), (10, 30), "one a frame");
    assert_eq!(game.get(mb::OFF_ROOM), 0, "past the store's own limit");
    app.in_field(&mut game, 11); // (one frame steps past the emptied box)
    assert_eq!((game.in_pc(), app.members()), (vec![], 40));
    let (end, _) = app.save(&mut game);
    assert_eq!((end, game.record3.unwrap().pokemon, game.record3_moved), (Poll::Start, 40, true));
    let from = word(&game.ram, game.slot(0) + mb::pocket_deposit::OFF_FROM);
    assert_eq!(from, mb::FROM_OLD_PC);
}

/// pocket_game.py's `oldpc` (the reset): a reset half-way puts the old PC back, and the store
/// follows the save again; the move then starts over.
#[test]
fn a_reset_half_way_puts_the_old_pc_back() {
    let mut game = Game::new();
    game.with_pc(&[1, 2, 3, 4, 5, 6]);
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    app.in_field(&mut game, 3);
    assert_eq!((game.in_pc(), app.members()), (vec![4, 5, 6], 3));
    game.boot(AT);
    app.frame(&mut game);
    assert_eq!((game.in_pc(), app.members()), (vec![1, 2, 3, 4, 5, 6], 0));
    app.in_field(&mut game, 6);
    assert_eq!((game.in_pc(), app.members()), (vec![], 6));
}

/// A save half-way through the move leaves record 3's flag clear: the next load moves the rest,
/// still past the store's own limit.
#[test]
fn a_save_half_way_leaves_the_first_move_open() {
    let mut game = Game::new();
    let pc: Vec<u8> = (1..=20).collect();
    game.with_pc(&pc);
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    app.in_field(&mut game, 18);
    let (end, _) = app.save(&mut game);
    assert_eq!((end, game.record3_moved, game.in_pc().len()), (Poll::Start, false, 2));
    app.saved(game.record3.unwrap());
    game.boot(AT);
    app.frame(&mut game);
    assert_eq!((app.members(), game.get(mb::OFF_ROOM)), (18, 0), "the store is past its limit");
    app.in_field(&mut game, 10);
    assert_eq!((game.in_pc(), app.members()), (vec![], 20), "the first move still takes them");
}

/// pocket_game.py's `inbox`: once the first move is done, a box Pokémon moves across only while
/// the store has room under its own limit; it waits in the box meanwhile (never lost).
#[test]
fn after_the_first_move_a_full_store_leaves_arrivals_in_the_box() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.in_field(&mut game, 8);
    let (end, _) = app.save(&mut game);
    assert_eq!((end, game.record3_moved), (Poll::Start, true), "an empty PC: the first move is done at once");
    app.link.set_test(true, Some(0));
    app.frame(&mut game);
    assert!(!game.deposit(9), "the store is full: the box");
    app.in_field(&mut game, 20);
    assert_eq!((game.in_pc(), app.members()), (vec![9], 0), "it waits in the box");
    app.link.set_test(true, None);
    app.in_field(&mut game, 8 * game::REST_TICKS + 1);
    assert_eq!(
        (game.in_pc(), app.members()),
        (vec![], 1),
        "room again: it moves across (resting: one box a rest)"
    );
}

/// Review L1: the mark is counted when the save is written: a Pokémon that reached a box after
/// a pass found the boxes empty keeps the first move open.
#[test]
fn the_first_move_is_marked_only_with_the_boxes_empty_at_the_save() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.in_field(&mut game, 8);
    app.link.set_test(true, Some(0));
    app.frame(&mut game);
    assert!(!game.deposit(9), "the room cap: the box");
    let (end, _) = app.save(&mut game);
    assert_eq!((end, game.record3_moved), (Poll::Start, false), "a Pokémon in a box: not marked");
    app.link.set_test(true, None);
    app.in_field(&mut game, 8 * game::REST_TICKS + 1);
    let (end, _) = app.save(&mut game);
    assert_eq!((end, game.in_pc(), game.record3_moved), (Poll::Start, vec![], true));
}

/// Review L3: nothing leaves a box while a save is held or its card write runs (re-review N2: the
/// gate's own flag, on either of the save's paths, until the poll says the write ended or the
/// game cancels it).
#[test]
fn nothing_moves_while_a_save_is_held_or_written() {
    let mut game = Game::new();
    game.with_pc(&[1, 2]);
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    game.with_pc(&[1, 2]);
    assert!(game.gate_start(), "held for the app");
    for _ in 0..3 {
        game.field_step();
    }
    assert_eq!(game.in_pc(), vec![1, 2], "the save is held");
    assert_eq!(app.held_for_no_write(&mut game).0, Poll::Start);
    app.in_field(&mut game, 10);
    assert_eq!(game.in_pc(), vec![1, 2], "its card write runs");
    game.write_ended();
    app.in_field(&mut game, 10);
    assert_eq!(game.in_pc(), Vec::<u8>::new(), "the write ended: they move");

    game.with_pc(&[3]);
    assert!(game.gate_start());
    assert_eq!(app.held_for_no_write(&mut game).0, Poll::Start);
    game.field_step();
    assert_eq!(game.in_pc(), vec![3], "its card write runs");
    assert!(!game.gate_cancel(), "a running write: the game's own cancel");
    app.in_field(&mut game, 10);
    assert_eq!(game.in_pc(), Vec::<u8>::new(), "cancelled: it moves");

    // review 3, N3: a write the gate lets start at once (no app answering) runs too (after a
    // written save: what the app took is in the store, so nothing holds it, L2)
    assert_eq!(app.save(&mut game).0, Poll::Start);
    game.with_pc(&[4]);
    app.link.set_test(false, None);
    game.bump_give_ups(); // the game counts the app as not answering until it has seen this
    assert!(!game.gate_start(), "no app: the write starts at once");
    app.link.set_test(true, None); // the app answers again while the card write runs
    app.frame(&mut game);
    assert!(game.answering());
    app.in_field(&mut game, 8 * game::REST_TICKS + 1); // (resting after the empty pass)
    assert_eq!(game.in_pc(), vec![4], "its card write runs");
    game.written();
    app.in_field(&mut game, 8 * game::REST_TICKS + 1);
    assert_eq!(game.in_pc(), Vec::<u8>::new(), "written, the app back: it moves");
}

/// pocket_game.py's `oldpc` (its set-up): the test switch's room cap holds the first move too, as
/// a store at its absolute limit; once lifted, the old PC moves across.
#[test]
fn the_room_cap_holds_the_first_move_too() {
    let mut game = Game::new();
    game.with_pc(&[1, 2, 3]);
    let mut app = App::new(saved_game());
    app.link.set_test(true, Some(0));
    app.in_field(&mut game, 30);
    assert_eq!((game.in_pc(), app.members(), game.get(mb::OFF_ROOM_MAX)), (vec![1, 2, 3], 0, 0));
    let (end, _) = app.save(&mut game);
    assert_eq!(
        (end, game.record3_moved),
        (Poll::Start, false),
        "the boxes aren't empty: the first move stays open"
    );
    app.link.set_test(true, None);
    app.in_field(&mut game, 4);
    assert_eq!((game.in_pc(), app.members()), (vec![], 3));
}

/// Nothing moves without an app answering, nor while the store can't be written (`roomMax` 0).
#[test]
fn nothing_moves_without_an_app_or_a_store_to_write() {
    let mut game = Game::new();
    game.with_pc(&[1, 2]);
    for _ in 0..10 {
        game.field_step();
    }
    assert_eq!(game.in_pc(), vec![1, 2], "no app");
    // a newer Duotone's store file in the slot (as a_refused_store_takes_nothing_and_answers_no_store)
    let mut app = App::with(saved_game(), |dir| {
        let mut k = Keeper::open(&dir.join("Duotone.slot1.sav"), Some(&saved_game()));
        k.commit(ME, &mut disk_as_is()).unwrap();
        let file = dir.join("Duotone.slot1.pocket");
        let mut newer = std::fs::read(&file).unwrap();
        newer[8] = 2;
        std::fs::write(&file, &newer).unwrap();
    });
    app.in_field(&mut game, 10);
    assert_eq!((game.in_pc(), game.get(mb::OFF_ROOM_MAX)), (vec![1, 2], 0), "the store refused");
}

/// Review M1 (fix 2): a store file newer than the save, its backup gone, loaded by the keeper's
/// rule 3: the save's boxes still hold what the store took, and the inbox offers them again. The
/// store takes each once (the same identity), so nothing is there twice.
#[test]
fn a_box_pokemon_the_store_already_holds_is_not_added_twice() {
    let mut game = Game::new();
    game.with_pc(&[1, 2, 3, 4, 5, 6]);
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    app.in_field(&mut game, 8);
    assert_eq!((game.in_pc(), app.members()), (vec![], 6));
    // the store is written for the next save, then the card write is cut (no written())
    assert!(game.gate_start());
    let (end, _) = app.held_for_no_write(&mut game);
    assert_eq!(end, Poll::Start);
    std::fs::remove_file(&app.keeper.files().backup).unwrap();
    game.boot(AT);
    app.frame(&mut game);
    assert_eq!((game.in_pc().len(), app.members()), (6, 6), "the newer store, and the boxes as saved");
    app.in_field(&mut game, 10);
    assert_eq!((game.in_pc(), app.members()), (vec![], 6), "each one once");
    let log = app.link.take_log().join("\n");
    assert!(log.contains("not added again"), "{log}");
}

/// Review M1 (fix 1), the plain case: an old save's first save ties a store without the boxes,
/// and its card write cut there leaves nothing to take twice either.
#[test]
fn a_cut_first_save_of_an_old_save_leaves_nothing_twice() {
    let mut game = Game::new();
    game.with_pc(&[1, 2, 3]);
    let mut app = App::new(saved_game());
    app.in_field(&mut game, 20);
    assert!(game.gate_start());
    assert_eq!(app.held_for_no_write(&mut game).0, Poll::Start, "the store written, the card write cut");
    game.boot(AT);
    app.frame(&mut game);
    assert_eq!((game.in_pc(), app.members()), (vec![1, 2, 3], 0), "the store had none of them");
}

/// Review L2 (Playwright, 2026-12-12: held): Pokémon the app took since the last written store
/// are only in its memory, so an app that stops answering holds the save instead of letting it
/// go ahead without them; our menu's save says "couldn't save". Once it answers, the save
/// writes them.
#[test]
fn a_give_up_with_taken_pokemon_unsaved_holds_the_save() {
    let mut game = Game::new();
    game.with_pc(&[1, 2, 3]);
    game.may_fail = false;
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    app.in_field(&mut game, 4);
    assert_eq!(app.members(), 3);
    app.link.set_test(false, None); // the app hangs
    let (end, _) = app.save_for(&mut game, 3 * mb::SAVE_WAIT_FRAMES);
    assert_eq!(end, Poll::Wait, "held: the three are only in the app's memory");
    assert!(game.get(mb::OFF_SAVE_GIVE_UPS) >= 1);
    game.may_fail = true;
    assert!(game.gate_cancel());
    assert_eq!(app.save(&mut game).0, Poll::Fail, "our menu's save: \"couldn't save\"");
    app.link.set_test(true, None);
    game.may_fail = false;
    let (end, _) = app.save(&mut game);
    assert_eq!((end, game.record3.unwrap().pokemon), (Poll::Start, 3), "answered: they are saved");
}

/// Re-review L1: "the same Pokémon" is more than a PID. Two box Pokémon with one PID, trainer and
/// IVs (every Duotone Pokémon has the same IVs) that met in different places are both kept; the
/// same one offered again is not.
#[test]
fn two_pokemon_with_one_pid_are_both_kept() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    for (place, members) in [(1, 1), (2, 2), (1, 2)] {
        game.queue_record(&game::record_met(7, place), mb::FROM_OLD_PC);
        app.frame(&mut game);
        assert_eq!(app.members(), members, "met at {place}");
    }
    let log = app.link.take_log().join("\n");
    assert_eq!(log.matches("not added again").count(), 1, "{log}");
}

/// Review 3, L1: an old dev save's dev-room Pokémon all have PID 0 and, two at a time, one
/// identity; each one is kept.
#[test]
fn pid_0_pokemon_are_never_taken_for_one_already_held() {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    for members in 1..=2 {
        game.queue_record(&game::record(0), mb::FROM_OLD_PC);
        app.frame(&mut game);
        assert_eq!(app.members(), members);
    }
}

/// Re-review N1: deposits the game itself puts back in a box (a give-up with nothing taken) are
/// never "taken", though the app's takenSeq skips them: a later give-up goes ahead, not held.
#[test]
fn a_queue_put_back_in_the_box_never_holds_a_save() {
    let mut game = Game::new();
    game.may_fail = false;
    let mut app = App::new(saved_game());
    app.tie_first(&mut game);
    app.link.set_test(false, None); // the app hangs: the catches stay queued
    assert!(game.deposit(1) && game.deposit(2));
    let (end, _) = app.save(&mut game);
    assert_eq!((end, game.boxed.clone()), (Poll::Start, vec![1, 2]), "given up: the queue to the box");
    app.link.set_test(true, None);
    app.frame(&mut game); // it sees the give-up: its takenSeq skips the two
    assert_eq!(game.get(mb::OFF_TAKEN_SEQ), 2);
    app.link.set_test(false, None); // and hangs again
    let (end, _) = app.save_for(&mut game, 3 * mb::SAVE_WAIT_FRAMES);
    assert_eq!((end, game.get(mb::OFF_SAVE_GIVE_UPS)), (Poll::Start, 2), "nothing unsaved: it goes ahead");
}
