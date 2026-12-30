//! The game's Pokémon into a battle and back out (needs `make engine-setup`).

use duo_engine::names::Names;
use duo_engine::party::{self, MoveSlot, PartyMon, Stats, Status, TrainedBy};
use duo_engine::{Engine, Format, Kind, Player, Setup};

/// Our starter, as the translator would read it from the game: Tepig Lv 5, Tackle + Ember.
fn tepig() -> PartyMon {
    PartyMon {
        species: 498,
        level: 5,
        nickname: "Bacon".to_owned(),
        gender: 0,
        nature: 3,   // Adamant
        ability: 66, // Blaze
        moves: vec![MoveSlot { id: 33, pp: 35, pp_ups: 0 }, MoveSlot { id: 52, pp: 25, pp_ups: 0 }],
        ivs: Stats::all(31),
        hp: 18,
        friendship: 70,
        experience: 135,
        ball: 4, // Poké Ball
        ..Default::default()
    }
}

fn patrat() -> PartyMon {
    PartyMon {
        species: 504,
        level: 3,
        gender: 1,
        ability: 50, // Run Away
        moves: vec![MoveSlot { id: 33, pp: 35, pp_ups: 0 }],
        hp: 13,
        experience: 27,
        ..Default::default()
    }
}

fn player(id: &str, kind: Kind, mons: &[PartyMon], names: &Names) -> Player {
    Player {
        id: id.to_owned(),
        name: id.to_owned(),
        kind,
        team: party::team(mons, names, TrainedBy::Game).unwrap(),
    }
}

#[test]
fn a_party_goes_in_and_comes_back_out() {
    let names = Names::builtin().unwrap();
    let engine = Engine::load_default().unwrap();
    let me = tepig();
    let member = me.to_battler(&names, TrainedBy::Game).unwrap();
    assert_eq!(member.species, "Tepig");
    assert_eq!(member.name, "Bacon");
    assert_eq!(member.moves, ["Tackle", "Ember"]);
    assert_eq!(member.ball.as_deref(), Some("Poké Ball"));

    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(3),
        mega: false,
        sides: [
            vec![player("me", Kind::Player, std::slice::from_ref(&me), &names)],
            vec![player("wild", Kind::Wild, &[patrat()], &names)],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    battle.choose("me", "move 1").unwrap(); // Ember
    battle.choose("wild", "move 0").unwrap(); // Tackle
    let log = battle.new_log().join("\n");
    assert!(log.contains("name:Ember"), "{log}");

    let mine = battle.party_after("me", &names).unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!((mine[0].species, mine[0].form), (498, 0));
    assert_eq!(mine[0].pp, [35, 24], "one Ember used");
    let wild = battle.party_after("wild", &names).unwrap();
    assert!(wild[0].hp < 13, "Ember hit Patrat: {log}");

    // Written back into the game's Pokémon.
    let mut after = me.clone();
    mine[0].apply_to(&mut after);
    assert_eq!(after.moves[1].pp, 24);
    assert_eq!(after.hp, mine[0].hp);
    assert!(after.hp <= 18);
}

#[test]
fn starting_hp_pp_and_status_carry_into_the_battle() {
    let names = Names::builtin().unwrap();
    let engine = Engine::load_default().unwrap();
    let mut hurt = tepig();
    hurt.hp = 7;
    hurt.moves[1].pp = 2;
    hurt.status = Status::Paralysis;
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(5),
        mega: false,
        sides: [
            vec![player("me", Kind::Player, &[hurt], &names)],
            vec![player("wild", Kind::Wild, &[patrat()], &names)],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    let before = battle.party_after("me", &names).unwrap();
    assert_eq!(before[0].hp, 7);
    assert_eq!(before[0].pp, [35, 2]);
    assert_eq!(before[0].status.as_deref(), Some("par"));
}

#[test]
fn a_mega_evolution_is_undone_afterwards() {
    let names = Names::builtin().unwrap();
    // Charizardite X is our item 641 (src/items.json: Mega Stones from 640).
    assert_eq!(names.items.name(641), Some("Charizardite X"));
    let engine = Engine::load_default().unwrap();
    let charizard = PartyMon {
        species: 6,
        level: 50,
        ability: 66,
        item: 641,
        moves: vec![MoveSlot { id: 150, pp: 40, pp_ups: 0 }], // Splash
        ivs: Stats::all(31),
        hp: 153,
        ..Default::default()
    };
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(1),
        mega: true,
        sides: [
            vec![player("me", Kind::Player, &[charizard], &names)],
            vec![player("foe", Kind::Trainer, &[patrat()], &names)],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    battle.choose("me", "move 0,mega").unwrap();
    battle.choose("foe", "move 0").unwrap();
    let log = battle.new_log().join("\n");
    assert!(log.contains("species:Charizard-Mega-X"), "{log}");
    let mine = battle.party_after("me", &names).unwrap();
    assert_eq!((mine[0].species, mine[0].form), (6, 0), "out of battle it's Charizard");
    assert_eq!(mine[0].item_at_start, Some(641));
    assert_eq!(mine[0].item, Some(641));
}

/// Turns of a battle where we use Tackle and the wild Patrat its Tackle; the log of each.
fn tackle_turns(battle: &mut duo_engine::Battle<'_>, turns: usize) -> Vec<String> {
    (0..turns)
        .map(|_| {
            battle.choose("me", "move 0").unwrap();
            battle.choose("wild", "move 0").unwrap();
            battle.new_log().join("\n")
        })
        .collect()
}

fn asleep_battle<'e>(engine: &'e Engine, names: &Names, turns: u8) -> duo_engine::Battle<'e> {
    let mut sleeper = tepig();
    sleeper.status = Status::Sleep(turns);
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Singles,
        seed: Some(11),
        mega: false,
        sides: [
            vec![player("me", Kind::Player, &[sleeper], names)],
            vec![player("wild", Kind::Wild, &[patrat()], names)],
        ],
    };
    engine.start(&setup).unwrap()
}

/// Card emoiojem: a Pokémon that came in asleep had no sleep counter (battler's Sleep did
/// `time - 1` on undefined every turn) and acted anyway. With N turns in the party it now sleeps
/// N turns and wakes (and acts) on the next, as in Gen 5.
#[test]
fn a_pokemon_asleep_from_the_party_sleeps_its_turns_then_wakes() {
    let names = Names::builtin().unwrap();
    let engine = Engine::load_default().unwrap();
    assert_eq!(Status::Sleep(2).battler_time(), Some(3));
    let member =
        PartyMon { status: Status::Sleep(2), ..tepig() }.to_battler(&names, TrainedBy::Game).unwrap();
    assert_eq!(member.persistent_battle_data.status.as_deref(), Some("slp"));
    assert_eq!(member.persistent_battle_data.status_time, Some(3));

    let mut battle = asleep_battle(&engine, &names, 2);
    let start = battle.new_log().join("\n");
    let logs = tackle_turns(&mut battle, 3);
    let all = format!("{start}\n{}", logs.join("\n---\n"));
    assert!(!all.contains("Undefined"), "no fxlang error: {all}");
    for (k, log) in logs.iter().enumerate().take(2) {
        assert!(log.contains("cant|mon:Bacon"), "turn {}: still asleep: {all}", k + 1);
        assert!(!log.contains("move|mon:Bacon"), "turn {}: no move while asleep: {all}", k + 1);
    }
    assert!(logs[2].contains("curestatus|mon:Bacon"), "turn 3: wakes up: {all}");
    assert!(logs[2].contains("move|mon:Bacon"), "turn 3: and acts: {all}");
    let mine = battle.party_after("me", &names).unwrap();
    assert_eq!(mine[0].status, None);
    let mut after = PartyMon { status: Status::Sleep(2), ..tepig() };
    mine[0].apply_to(&mut after);
    assert_eq!(after.status, Status::None, "awake in the party");
}

#[test]
fn the_turns_left_asleep_go_back_into_the_party() {
    let names = Names::builtin().unwrap();
    let engine = Engine::load_default().unwrap();
    let mut battle = asleep_battle(&engine, &names, 3);
    let logs = tackle_turns(&mut battle, 1);
    assert!(logs[0].contains("cant|mon:Bacon"), "{}", logs[0]);
    let mine = battle.party_after("me", &names).unwrap();
    assert_eq!(mine[0].status.as_deref(), Some("slp"));
    assert_eq!(mine[0].status_time, Some(3), "4 tries to move at the start, one used");
    let mut after = PartyMon { status: Status::Sleep(3), ..tepig() };
    mine[0].apply_to(&mut after);
    assert_eq!(after.status, Status::Sleep(2), "two turns of sleep left");
    assert_eq!(after.status.to_game(), 2, "the game's word: asleep (the party keeps no turns)");

    // and a Pokémon asleep since before the battle with one turn left wakes at its second try
    assert_eq!(party::Status::from_battler(Some("slp"), Some(1), 3), Status::None);
    assert_eq!(party::Status::from_battler(Some("slp"), None, 3), Status::Sleep(3), "older battler: kept");
}

/// An item battler doesn't have (a currency item, a key item) is no item in the battle; a number
/// nobody knows is still an error, so a wrong read can't pass as "holds nothing".
#[test]
fn an_item_battler_lacks_is_no_item_and_an_unknown_one_fails() {
    let names = Names::builtin().unwrap();
    let held = |item: u16| PartyMon { item, ..tepig() }.to_battler(&names, TrainedBy::Game).map(|m| m.item);
    assert_eq!(held(0).unwrap(), None);
    assert_eq!(held(641).unwrap().as_deref(), Some("Charizardite X"));
    for item in (690..=698).chain([436]) {
        assert_eq!(held(item).unwrap(), None, "item {item}");
    }
    assert!(format!("{:#}", held(1000).unwrap_err()).contains("item 1000"));
}
