//! **Facility battles** (docs/BATTLE_ENGINE.md "Facility battles"): the Battle Subway's and the
//! World Tournament's, through `Host::step` with a pretend game. Needs `make engine-setup`.

use duo_engine::Engine;
use duo_engine::ai::Level;
use duo_engine_host::ai_levels;
use duo_engine_host::host::*;

mod pretend;
use pretend::solo::*;

const POTION: u16 = 17;
/// The tournament's trainers are numbered from here (docs/GAME_FACTS.md).
const PWT_TRAINER: u32 = 0x800;

fn garchomp(id: u8, level: u8) -> GameMon {
    mon(id, 445, 108, level, 24, &[89]) // Earthquake
}

fn patrat(id: u8, level: u8) -> GameMon {
    mon(id, 504, 45, level, 50, &[TACKLE])
}

/// One facility battle, played to its end: the game, the result, the end's Pokémon, our choices
/// and the host's log.
fn battle(
    rule: u32,
    ours: Vec<GameMon>,
    foes: Vec<GameMon>,
    plan: Vec<Vec<Act>>,
    level_cap: u32,
) -> (Game, u32, Vec<EndMon>, Vec<String>, String) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(SETUP_FACILITY, rule, CLIENTS_TWO);
    setup.seed = Some(7);
    let mut h = Host::new(&engine, &data, setup).unwrap();
    h.set_take_items(true);
    h.set_foe(Some(PWT_TRAINER), false);
    let mut game = Game::new(ours, foes, rule as usize + 1, plan);
    game.level_cap = level_cap;
    game.version = LEVEL_SYNC_SINCE;
    let (result, mons) = game.run(&mut h);
    let choices = h.choices.iter().filter(|c| c.starts_with("me: ")).cloned().collect();
    (game, result, mons, choices, h.take_log().join("\n"))
}

#[test]
fn a_won_round_gives_the_result_and_nothing_else() {
    for rule in [RULE_SINGLE, RULE_DOUBLE, RULE_TRIPLE] {
        let places = rule as u8 + 1;
        let ours = (0..places).map(|n| garchomp(n, 50)).collect();
        let foes = (0..places).map(|n| patrat(12 + n, 5)).collect();
        let (game, result, _, _, log) = battle(rule, ours, foes, vec![], 100);
        assert_eq!(result, RESULT_WON, "rule {rule}\n{log}");
        assert!(game.exp_shown.is_empty(), "no EXP: {:?}", game.exp_shown);
        assert!(game.evs_shown.is_empty(), "no EVs");
        assert!(game.rewards.is_empty(), "nothing for the party");
    }
}

#[test]
fn a_lost_round_ends_as_lost() {
    let ours = vec![patrat(0, 5), patrat(1, 5), patrat(2, 5)];
    let (_, result, mons, _, log) = battle(RULE_SINGLE, ours, vec![garchomp(12, 50)], vec![], 100);
    assert_eq!(result, RESULT_LOST, "{log}");
    assert!(mons.iter().all(|m| m.hp == 0), "all three fought\n{log}");
}

#[test]
fn giving_up_is_a_loss() {
    for rule in [RULE_SINGLE, RULE_DOUBLE] {
        let ours = vec![garchomp(0, 50), garchomp(1, 50)];
        let foes = vec![patrat(12, 50), patrat(13, 50)];
        let plan = vec![vec![Act::Run, Act::Run]];
        let (_, result, mons, choices, log) = battle(rule, ours, foes, plan, 100);
        assert_eq!(result, RESULT_LOST, "rule {rule}\n{log}");
        assert!(log.contains("me: gave up"), "rule {rule}\n{log}");
        assert!(choices.is_empty(), "no turn is played: {choices:?}");
        assert!(mons.iter().all(|m| m.hp > 0), "ours still stand");
    }
}

#[test]
fn giving_up_loses_beside_an_ally_who_could_win() {
    // four clients (the Subway's Multi Train): the ally doesn't fight on for us
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(SETUP_FACILITY, RULE_DOUBLE, CLIENTS_MULTI);
    setup.seed = Some(7);
    let mut h = Host::new(&engine, &data, setup).unwrap();
    let plan = vec![vec![Act::Run]];
    let mut game = Game::multi(
        vec![garchomp(0, 50)],
        vec![patrat(12, 5)],
        vec![garchomp(6, 50)],
        vec![patrat(18, 5)],
        plan,
    );
    let (result, _) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_LOST, "{log}");
    assert!(log.contains("me: gave up"), "{log}");
}

#[test]
fn a_bag_item_does_nothing_here() {
    // the game greys the Bag; an answer that uses it anyway doesn't stop the battle
    let ours = vec![GameMon { hp: 60, ..garchomp(0, 50) }];
    let plan = vec![vec![Act::Item(POTION, 0, 0)]];
    let (_, result, _, _, log) = battle(RULE_SINGLE, ours, vec![patrat(12, 5)], plan, 100);
    assert_eq!(result, RESULT_WON, "{log}");
    assert!(!log.contains("me: item"), "{log}");
}

#[test]
fn its_trainers_are_not_the_trainer_tables() {
    // 156 is Leader Cheren in the trainer table; a facility's trainer 156 is somebody else
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = Host::new(&engine, &data, HostSetup::new(SETUP_FACILITY, RULE_DOUBLE, CLIENTS_TWO)).unwrap();
    h.set_foe(Some(156), false);
    assert_eq!(h.ai_config().level, ai_levels::facility());
    assert_eq!(ai_levels::facility(), Level::Gym);
    assert!(!h.pick_four());
}

#[test]
fn the_level_cap_holds_unless_the_facility_sets_a_higher_level() {
    // the story tournament takes the player's own levels: above the cap they battle at the cap
    let (game, ..) = battle(RULE_SINGLE, vec![garchomp(0, 60)], vec![patrat(12, 25)], vec![], 35);
    assert_eq!(game.mons[0][0].level, 35);
    // a facility where everyone battles at 50 stays at 50
    let (game, ..) = battle(RULE_SINGLE, vec![garchomp(0, 50)], vec![patrat(12, 50)], vec![], 35);
    assert_eq!(game.mons[0][0].level, 50);
}
