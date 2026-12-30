//! Who is in the store, for giving back the props of Pokémon that are gone (docs/DRESS_UP.md): None
//! in every case where a Pokémon could be somewhere that wasn't read. Twins in the game: `gone` and
//! `gone_refused` in tools/debug/dressing_room.py.

use super::*;

fn everyone(app: &App, game: &mut Game) -> Option<Vec<u8>> {
    app.link.everyone(&RamMut(&mut game.ram), &app.keeper, true)
}

/// A slot whose save names a store with Pokémon 1 in it: the save memory, and the store file's bytes.
fn a_stored_one() -> (Vec<u8>, Vec<u8>) {
    let mut game = Game::new();
    let mut app = App::new(saved_game());
    app.frame(&mut game);
    assert!(game.deposit(1));
    app.save(&mut game);
    app.saved(game.record3.unwrap());
    let file = std::fs::read(&app.keeper.files().pocket).unwrap();
    (app.sav, file)
}

/// The game with that save, and `file` as its slot's store.
fn opened_with(sav: Vec<u8>, file: Option<&[u8]>) -> (Game, App) {
    let mut game = Game::new();
    let mut app = App::with(sav, |dir| {
        if let Some(bytes) = file {
            std::fs::write(dir.join("Duotone.slot1.pocket"), bytes).unwrap();
        }
    });
    app.frame(&mut game);
    (game, app)
}

#[test]
fn everyone_is_told_when_the_saves_own_store_serves_the_game() {
    let (sav, file) = a_stored_one();
    let (mut game, mut app) = opened_with(sav, Some(&file));
    assert_eq!(app.keeper.opened().agreement, Agreement::Matched);
    assert_eq!(everyone(&app, &mut game), Some(game::record(1).to_vec()));
    // one on its way in is in neither place until the app has taken it
    assert!(game.deposit(2));
    assert_eq!(everyone(&app, &mut game), None);
    app.frame(&mut game);
    assert_eq!(everyone(&app, &mut game).unwrap().len(), 2 * 136);
    // read again by the game, and not served yet
    game.boot(AT);
    assert_eq!(everyone(&app, &mut game), None);
    app.link.set_test(false, None);
    app.frame(&mut game);
    assert_eq!(everyone(&app, &mut game), None, "nobody answers the game");
}

#[test]
fn a_save_that_never_named_a_store_has_nobody_stored() {
    let (mut game, app) = opened_with(saved_game(), None);
    assert_eq!(app.keeper.opened().agreement, Agreement::NoRecord);
    assert_eq!(everyone(&app, &mut game), Some(vec![]));
}

#[test]
fn nobody_is_gone_while_the_saves_store_was_not_read() {
    let (sav, file) = a_stored_one();
    let mut newer = file.clone();
    newer[8] = 2; // (the format's version: a newer Duotone's)
    let damaged = &file[..file.len() / 2];
    // another moment's store of the same game
    let mut other_app = App::new(saved_game());
    let mut other_game = Game::new();
    other_app.frame(&mut other_game);
    other_app.save(&mut other_game);
    let another = std::fs::read(&other_app.keeper.files().pocket).unwrap();
    for (what, store) in [
        ("newer", Some(&newer[..])),
        ("damaged", Some(damaged)),
        ("missing", None),
        ("another", Some(&another)),
    ] {
        let (mut game, app) = opened_with(sav.clone(), store);
        assert_eq!(app.keeper.opened().agreement, Agreement::Mismatch, "{what}");
        assert_eq!(everyone(&app, &mut game), None, "{what}");
        assert_eq!(app.link.everyone(&RamMut(&mut game.ram), &app.keeper, false), None, "{what}, Pocket off");
    }
    // a damaged file, and a save that doesn't say which store is its own
    let (mut game, app) = opened_with(saved_game(), Some(damaged));
    assert_eq!(app.keeper.opened().agreement, Agreement::NoRecord);
    assert_eq!(everyone(&app, &mut game), None);
}

#[test]
fn nobody_is_gone_while_the_queue_is_one_the_game_cannot_make() {
    let (sav, file) = a_stored_one();
    let (mut game, mut app) = opened_with(sav, Some(&file));
    game.set(mb::OFF_DEPOSIT_SEQ, 99);
    app.frame(&mut game);
    assert!(!app.link.writable(&app.keeper));
    game.set(mb::OFF_DEPOSIT_SEQ, game.get(mb::OFF_TAKEN_SEQ));
    assert_eq!(everyone(&app, &mut game), None);
}

#[test]
fn a_game_without_the_pocket_needs_no_link_but_an_empty_store() {
    let mut game = Game::new();
    let app = App::new(saved_game());
    let off = |app: &App, game: &mut Game| app.link.everyone(&RamMut(&mut game.ram), &app.keeper, false);
    assert_eq!(off(&app, &mut game), Some(vec![]));
    let (sav, file) = a_stored_one();
    let (mut game, app) = opened_with(sav, Some(&file));
    assert_eq!(off(&app, &mut game), None, "somebody is in it, whatever the setting says");
}
