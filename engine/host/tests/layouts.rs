//! Doubles whose clients share the four places unevenly (docs/BATTLE_ENGINE.md "Engine 4: battle
//! types"): us and an ally against one foe with two places (wild Pokémon met with a story
//! companion), and us with two places against two trainers. Whole battles through `Host::step`
//! with a pretend game; what running, catching and EXP must do is the base game's own
//! (docs/GAME_FACTS.md "A companion on the road").

use duo_engine::Engine;
use duo_engine_host::host::*;
use duo_engine_host::scq::Command;
use duo_engine_host::scq::id::{BALL_THROW, FAINT};

mod pretend;
use pretend::solo::*;

const PATRAT: u16 = 504;
const PURRLOIN: u16 = 509;
const TEPIG: u16 = 498;
const GARCHOMP: u16 = 445;
const LIMBER: u16 = 7;
const ROUGH_SKIN: u16 = 24;
const SPLASH: u16 = 150;
const EARTHQUAKE: u16 = 89;
const MASTER_BALL: u16 = 1;

fn tepig(id: u8, level: u8) -> GameMon {
    mon(id, TEPIG, 65, level, 66, &[TACKLE])
}

/// One that only splashes: its side's work is ours.
fn idle(id: u8, level: u8) -> GameMon {
    mon(id, PATRAT, 45, level, 50, &[SPLASH])
}

fn wild(id: u8, level: u8) -> GameMon {
    mon(id, PURRLOIN, 41, level, LIMBER, &[TACKLE])
}

/// One that beats anything here in a hit.
fn strong(id: u8) -> GameMon {
    mon(id, GARCHOMP, 108, 100, ROUGH_SKIN, &[TACKLE, EARTHQUAKE])
}

/// A battle played to its end.
struct Played {
    game: Game,
    result: u32,
    mons: Vec<EndMon>,
    choices: Vec<String>,
    /// The opening's switch-ins: (client, its place, its party member).
    opening: Vec<Vec<u32>>,
    /// The server commands shown, in order.
    shown: Vec<Command>,
    log: String,
}

fn play(battle_type: u32, clients: u32, mut game: Game) -> Played {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(battle_type, RULE_DOUBLE, clients);
    setup.seed = Some(7);
    let mut host = Host::new(&engine, &data, setup).unwrap();
    host.set_take_items(true); // the pretend relay knows request 3
    let (result, mons) = game.run(&mut host);
    let log = host.take_log().join("\n");
    assert!(!log.contains("refused"), "{log}");
    Played {
        game,
        result,
        mons,
        choices: host.choices.clone(),
        opening: opening_switch_ins(&host),
        shown: shown(&host),
        log,
    }
}

/// Wild Pokémon (one client, two places) met with a companion.
fn with_ally(ours: Vec<GameMon>, ally: Vec<GameMon>, foes: Vec<GameMon>, plan: Vec<Vec<Act>>) -> Played {
    let clients = vec![(ours, vec![0]), (foes, vec![1, 3]), (ally, vec![2])];
    play(SETUP_WILD, CLIENTS_ALLY, Game::double_of(clients, plan))
}

impl Played {
    /// How many times a player chose.
    fn turns_of(&self, player: &str) -> usize {
        self.choices.iter().filter(|c| c.split(':').next() == Some(player)).count()
    }
}

#[test]
fn the_opening_fills_all_four_places() {
    let b = with_ally(vec![strong(0)], vec![tepig(6, 30)], vec![wild(12, 5), wild(13, 5)], vec![]);
    // the wild client has two places
    assert_eq!(b.opening, [[0, 0, 0], [1, 0, 0], [1, 1, 1], [2, 0, 0]], "{}", b.log);
    assert_eq!(b.result, RESULT_WON, "{}", b.log);
    assert!(b.turns_of("ally") > 0, "the ally's own AI chooses: {:?}", b.choices);
    assert_eq!(b.mons.iter().map(|m| m.id).collect::<Vec<_>>(), [0], "only ours go back to our party");
}

#[test]
fn both_wild_pokemon_can_be_aimed_at() {
    let plan = vec![vec![Act::Fight(0, 3)], vec![Act::Fight(0, 1)]];
    let b = with_ally(vec![strong(0)], vec![idle(6, 30)], vec![wild(12, 5), wild(13, 5)], plan);
    let fainted: Vec<_> = b.shown.iter().filter(|c| c.0 == FAINT).map(|c| c.1[0]).collect();
    assert_eq!(fainted, [13, 12], "position 3 first, then position 1: {}", b.log);
    assert_eq!(b.result, RESULT_WON);
}

#[test]
fn the_ally_fights_on_alone_and_can_win_or_lose() {
    // the ally beats one foe a turn; the other's Earthquake reaches our only Pokémon on the first
    let shaker = |id| mon(id, PURRLOIN, 41, 60, LIMBER, &[EARTHQUAKE]);
    let won = with_ally(vec![idle(0, 2)], vec![strong(6)], vec![shaker(12), shaker(13)], vec![]);
    let lost = with_ally(vec![idle(0, 2)], vec![idle(6, 2)], vec![wild(12, 80), wild(13, 80)], vec![]);
    assert_eq!(lost.result, RESULT_LOST, "{}", lost.log);
    assert_eq!(won.result, RESULT_WON, "{}", won.log);
    assert!(won.mons[0].hp == 0 && won.turns_of("ally") > won.turns_of("me"), "{:?}", won.choices);
    assert!(lost.mons.iter().all(|m| m.hp == 0), "{}", lost.log);
}

#[test]
fn our_next_pokemon_takes_only_our_place() {
    let b =
        with_ally(vec![idle(0, 2), strong(1)], vec![idle(6, 100)], vec![wild(12, 60), wild(13, 60)], vec![]);
    assert!(b.game.replace_asked.contains(&0), "asked for our place: {:?}\n{}", b.game.replace_asked, b.log);
    assert!(!b.game.replace_asked.contains(&2), "never for the ally's: {:?}", b.game.replace_asked);
    assert_eq!(b.result, RESULT_WON, "{}", b.log);
}

#[test]
fn running_from_wild_pokemon_ends_the_battle_for_the_ally_too() {
    let b =
        with_ally(vec![strong(0)], vec![tepig(6, 5)], vec![wild(12, 5), wild(13, 5)], vec![vec![Act::Run]]);
    assert_eq!(b.result, RESULT_RAN, "{}", b.log);
    assert_eq!(b.turns_of("me"), 1, "at once: {:?}", b.choices);
    assert!(b.game.exp_shown.is_empty());
}

#[test]
fn a_ball_catches_one_of_the_two_beside_an_ally() {
    let plan = vec![vec![Act::Item(MASTER_BALL, 3, 0)]];
    let b = with_ally(vec![strong(0)], vec![idle(6, 30)], vec![wild(12, 5), wild(13, 5)], plan);
    assert_eq!(b.result, RESULT_CAUGHT, "{}", b.log);
    let throws: Vec<_> = b.shown.iter().filter(|c| c.0 == BALL_THROW).map(|c| (c.1[0], c.1[2])).collect();
    assert_eq!(throws, [(3, 1)], "at position 3, caught");
    assert_eq!(b.game.end.unwrap().1, 1, "the foe's second Pokémon");
    assert!(b.mons.iter().any(|m| m.id == 13), "the caught one's values go back: {:?}", b.mons);
    assert!(b.mons.iter().all(|m| m.id != 6), "never the ally's");
}

#[test]
fn an_able_ally_takes_half_of_the_experience() {
    // the game divides by every able Pokémon that faced the fainted one, the ally's too, and
    // gives only ours their share
    // (on the first turn we only splash: the foes' Earthquakes take the weak ally out)
    let exp_beside = |ally: GameMon| {
        let ours = mon(0, GARCHOMP, 108, 60, ROUGH_SKIN, &[TACKLE, SPLASH]);
        let foes = [12, 13].map(|id| mon(id, PURRLOIN, 41, 20, LIMBER, &[EARTHQUAKE])).to_vec();
        let plan = vec![vec![Act::Fight(1, 1)], vec![Act::Fight(0, 1)], vec![Act::Fight(0, 3)]];
        let b = with_ally(vec![ours], vec![ally], foes, plan);
        assert_eq!(b.result, RESULT_WON, "{}", b.log);
        assert!(b.game.exp_shown.iter().all(|e| e.0 == 0), "only ours gain: {:?}", b.game.exp_shown);
        b.game.exp_shown.iter().map(|e| e.1).collect::<Vec<_>>()
    };
    let (halved, whole) = (exp_beside(idle(6, 100)), exp_beside(idle(6, 1)));
    assert_eq!((halved.len(), whole.len()), (2, 2), "{halved:?} {whole:?}");
    for (half, all) in halved.iter().zip(&whole) {
        assert!((2 * half).abs_diff(*all) <= 2, "half of {all} is {half}"); // (each is rounded, + 1)
    }
}

#[test]
fn we_have_two_places_against_two_trainers() {
    let clients = vec![
        (vec![strong(0), strong(1)], vec![0, 2]),
        (vec![wild(12, 30), wild(13, 30)], vec![1]),
        (vec![], vec![]),
        (vec![wild(18, 30)], vec![3]),
    ];
    let b =
        play(SETUP_TRAINER, 0b1011, Game::double_of(clients, vec![vec![Act::Fight(0, 1), Act::Fight(0, 3)]]));
    assert_eq!(b.opening, [[0, 0, 0], [0, 1, 1], [1, 0, 0], [3, 0, 0]], "{}", b.log);
    assert_eq!(b.result, RESULT_WON, "{}", b.log);
    assert_eq!(b.turns_of("ally"), 0);
}

#[test]
fn an_ally_and_we_against_one_trainer_with_two_places() {
    let clients = vec![
        (vec![strong(0)], vec![0]),
        (vec![wild(12, 30), wild(13, 30), wild(14, 30)], vec![1, 3]),
        (vec![strong(6)], vec![2]),
    ];
    let b = play(SETUP_TRAINER, CLIENTS_ALLY, Game::double_of(clients, vec![]));
    assert_eq!(b.result, RESULT_WON, "{}", b.log);
    assert!(b.game.replace_asked.iter().any(|p| p % 2 == 1), "its third came in: {:?}", b.game.replace_asked);
}
