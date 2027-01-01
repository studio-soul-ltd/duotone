//! Whole battles through `Host::step`, with a pretend game on the other side (no emulator).
//!
//! `Game` (tests/pretend/solo.rs) plays the relay and the battle clients. Our choices replay the decisions recorded in the in-game runs of
//! play_battler.py (build/engine/engine2_battler.log.txt, doubles.log.txt, faint.log.txt): the
//! host must turn the same game answers into the same engine choices. The engine's own rolls
//! differ from those runs (another seed), so only the decisions are compared, not the outcome.
//! Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine::affixes;
use duo_engine::party::Status;
use duo_engine::party_tier::{self, Row, Tier};
use duo_engine_host::host::*;
use duo_engine_host::scq::{self, Command, id::*};

mod pretend;
use duo_reader::mon::PartyBytes;
use pretend::solo::*;

/// A Normal-type Pokémon as a roll sees it (nothing else known of it).
fn normal_type() -> affixes::Holder<'static> {
    affixes::Holder { own_types: &[0], ..Default::default() }
}

fn host<'e>(engine: &'e Engine, data: &'e HostData, battle_type: u32, rule: u32) -> Host<'e> {
    host_with(engine, data, battle_type, rule, CLIENTS_TWO)
}

fn host_with<'e>(
    engine: &'e Engine,
    data: &'e HostData,
    battle_type: u32,
    rule: u32,
    clients: u32,
) -> Host<'e> {
    let mut setup = HostSetup::new(battle_type, rule, clients);
    setup.seed = Some(7);
    let mut h = Host::new(engine, data, setup).unwrap();
    h.set_take_items(true); // the pretend relay knows request 3
    h
}

/// The engine choices the host made for us.
fn our_choices(h: &Host<'_>) -> Vec<String> {
    h.choices.iter().filter_map(|c| c.strip_prefix("me: ").map(str::to_owned)).collect()
}

const GROWL: u16 = 45;
const EMBER: u16 = 52;
const PROTECT: u16 = 182;
const RAZOR_LEAF: u16 = 75;
const FAIRY_WIND: u16 = 584;
const STUN_SPORE: u16 = 78;
const LEECH_SEED: u16 = 73;

fn tepig(id: u8, level: u8) -> GameMon {
    mon(id, 498, 65, level, 66, &[TACKLE, GROWL, EMBER, PROTECT])
}

fn cottonee(id: u8, level: u8) -> GameMon {
    GameMon { gender: 1, ..mon(id, 546, 40, level, 158, &[RAZOR_LEAF, FAIRY_WIND, STUN_SPORE, LEECH_SEED]) }
}

#[test]
fn a_wild_battle_replays_the_recorded_decisions() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    // build/engine/engine2_battler.log.txt: Growl, Ember, switch to Cottonee, Leech Seed, Stun
    // Spore, Razor Leaf, switch back to Tepig (the game's plate 1 now: the order swapped),
    // Protect, Tackle. Level 30 against a level-30 Patrat, so the battle lasts.
    use Act::*;
    let plan = vec![
        vec![Fight(1, 6)],
        vec![Fight(2, 1)],
        vec![Switch(1)],
        vec![Fight(3, 1)],
        vec![Fight(2, 1)],
        vec![Fight(0, 1)],
        vec![Switch(1)],
        vec![Fight(3, 0)],
        vec![Fight(0, 1)],
    ];
    let patrat = mon(12, 504, 45, 30, 50, &[TACKLE]);
    let mut game = Game::new(vec![tepig(0, 30), cottonee(1, 30)], vec![patrat], 1, plan);
    let (result, mons) = game.run(&mut h);

    // the requests: set up, the opening (both leads on the field), then the first question
    let first = &h.sent[..3];
    assert!(matches!(&first[0], Request::Send { cmd: 1, data, .. } if data.is_empty()));
    let Request::Send { cmd: 8, data: opening, .. } = &first[1] else { panic!("the opening: {first:?}") };
    let opening = scq::decode(opening).unwrap();
    assert_eq!(
        opening[..4],
        [
            (SET_ILLUSION, vec![0]),
            (SWITCH_IN, vec![0, 0, 0, 0]),
            (SET_ILLUSION, vec![1]),
            (SWITCH_IN, vec![1, 0, 0, 0])
        ]
    );
    assert!(matches!(&first[2], Request::Send { cmd: 3, .. }));

    // the decisions, as play_battler.py turned the same game answers into engine choices
    let recorded =
        ["move 1", "move 2", "switch 1", "move 3", "move 2", "move 0", "switch 0", "move 3", "move 0"];
    let ours = our_choices(&h);
    let n = ours.len().min(recorded.len());
    assert!(n >= 7, "the battle ended too soon to compare: {ours:?}\n{}", h.take_log().join("\n"));
    assert_eq!(ours[..n], recorded[..n], "{}", h.take_log().join("\n"));

    // the end: a win (or, rarely, a loss), the Pokémon's HP as the clients were shown it
    assert!(result == RESULT_WON || result == RESULT_LOST, "result {result}");
    assert_eq!(mons.len(), 2);
    for m in &mons {
        let shown = game.mons[0].iter().find(|g| g.id == m.id).unwrap();
        assert_eq!(m.hp, shown.hp, "the engine's HP is the HP the clients showed (ID {})", m.id);
        assert_eq!(m.flags, END_MON_HP | END_MON_EXP | END_MON_PP | END_MON_ITEM | END_MON_FORM);
    }
    if result == RESULT_WON {
        assert!(!game.exp_shown.is_empty(), "EXP was shown");
        let lead = mons.iter().find(|m| game.exp_shown.iter().any(|e| e.0 == u32::from(m.id))).unwrap();
        assert!(lead.exp > 0);
    }
    assert!(h.finished());
    // Engine 7: the panel's numbers were worked out at every choice (host.rs refresh_panel)
    let log = h.take_log();
    let panels = log.iter().filter(|l| l.starts_with("panel numbers in")).count();
    assert!(panels >= n, "panel numbers at every choice: {panels} for {n} turns");
    assert!(!log.iter().any(|l| l.starts_with("panel numbers failed")), "{}", log.join("\n"));
}

#[test]
fn a_trainer_double_replays_the_recorded_decisions() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    // build/engine/doubles.log.txt (trainer 164): Growl / Razor Leaf; Ember at Yamask (position
    // 3) / Leech Seed at Yamask; Protect / Razor Leaf; Tackle at Yamask / Razor Leaf
    use Act::*;
    let plan = vec![
        vec![Fight(1, 6), Fight(0, 6)],
        vec![Fight(2, 3), Fight(3, 3)],
        vec![Fight(3, 0), Fight(0, 6)],
        vec![Fight(0, 3), Fight(0, 6)],
    ];
    let croagunk = mon(12, 453, 48, 25, 107, &[252, 398, 185, PROTECT]); // Fake Out, Poison Jab, Feint Attack, Protect
    let yamask = mon(13, 562, 38, 25, 152, &[433, 261, 101, PROTECT]); // Trick Room, Will-O-Wisp, Night Shade, Protect
    let mut game = Game::new(vec![tepig(0, 30), cottonee(1, 30)], vec![croagunk, yamask], 2, plan);
    let (result, mons) = game.run(&mut h);

    // the opening: both places of both sides
    let Request::Send { cmd: 8, data: opening, .. } = &h.sent[1] else { panic!() };
    let opening = scq::decode(opening).unwrap();
    assert_eq!(
        opening[..8],
        [
            (SET_ILLUSION, vec![0]),
            (SWITCH_IN, vec![0, 0, 0, 0]),
            (SET_ILLUSION, vec![0]),
            (SWITCH_IN, vec![0, 1, 1, 0]),
            (SET_ILLUSION, vec![1]),
            (SWITCH_IN, vec![1, 0, 0, 0]),
            (SET_ILLUSION, vec![1]),
            (SWITCH_IN, vec![1, 1, 1, 0]),
        ]
    );
    let recorded = ["move 1;move 0", "move 2,2;move 3,2", "move 3;move 0", "move 0,2;move 0"];
    let ours = our_choices(&h);
    let n = ours.len().min(recorded.len());
    assert!(n >= 2, "{ours:?}");
    for k in 0..n {
        // a place whose Pokémon has fainted (with nobody to send) has no choice: the engine's
        // rolls differ from the recorded run, so a turn may have only the left place's
        assert!(
            recorded[k].starts_with(&ours[k]),
            "turn {}: {} vs {}\n{}",
            k + 1,
            ours[k],
            recorded[k],
            h.take_log().join("\n")
        );
    }
    assert!(result == RESULT_WON || result == RESULT_LOST);
    for m in &mons {
        assert_eq!(m.hp, game.mons[0].iter().find(|g| g.id == m.id).unwrap().hp);
    }
}

#[test]
fn a_fainted_lead_is_replaced_through_commands_7_and_5() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    // build/engine/faint.log.txt: our Tepig at 1 HP falls; "Use next Pokémon" (7 answered 0),
    // the party screen (5 with position 0, answered 0x83), Cottonee comes in
    let mut lead = tepig(0, 12);
    lead.hp = 1;
    let patrat = mon(12, 504, 45, 12, 50, &[TACKLE]);
    let mut game = Game::new(vec![lead, cottonee(1, 12)], vec![patrat], 1, vec![vec![Act::Fight(1, 6)]; 12]);
    let (result, _) = game.run(&mut h);
    let k = game.commands.iter().position(|&c| c == ACMD_USE_NEXT).expect("command 7 was sent");
    assert_eq!(game.commands[k + 1], ACMD_REPLACE);
    let Request::Send { data: places, .. } = &h.sent[k + 1] else { panic!() };
    assert_eq!(places, &vec![0], "our empty place: position 0");
    let Request::Send { cmd: 8, data, .. } = &h.sent[k + 2] else { panic!() };
    let sent_in = scq::decode(data).unwrap();
    assert_eq!(
        sent_in[..3],
        [(SET_ILLUSION, vec![0]), (SWITCH_IN, vec![0, 0, 1, 1]), (SWITCH_IN_ACT, vec![0, 0, 1, 1])]
    );
    assert!(our_choices(&h).contains(&"switch 1".to_owned()));
    assert!(result == RESULT_WON || result == RESULT_LOST);
}

#[test]
fn run_at_use_next_ends_the_battle_as_fled() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut lead = tepig(0, 12);
    lead.hp = 1;
    let patrat = mon(12, 504, 45, 12, 50, &[TACKLE]);
    let mut game = Game::new(vec![lead, cottonee(1, 12)], vec![patrat], 1, vec![vec![Act::Fight(1, 6)]; 12]);
    game.use_next = 1;
    let (result, mons) = game.run(&mut h);
    assert_eq!(result, RESULT_RAN);
    let Request::Send { cmd: 8, data, .. } = &h.sent[h.sent.len() - 2] else { panic!() };
    assert_eq!(scq::decode(data).unwrap(), vec![(MESSAGE_STANDARD_SE, vec![72, 1386])]);
    assert_eq!(mons.iter().find(|m| m.id == 0).unwrap().hp, 0, "the fainted lead stays fainted");
}

#[test]
fn running_away_from_a_wild_pokemon() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let patrat = mon(12, 504, 45, 3, 50, &[TACKLE]);
    let mut game = Game::new(vec![tepig(0, 30)], vec![patrat], 1, vec![vec![Act::Run]; 5]);
    let (result, _) = game.run(&mut h);
    assert_eq!(result, RESULT_RAN, "{}", h.take_log().join("\n"));
    assert_eq!(our_choices(&h)[0], "escape");
}

/// The lines of the log's turn `n` (from its `turn|turn:n` to the next one).
fn turn_lines(log: &[String], n: usize) -> Vec<String> {
    let start = format!("turn|turn:{n}");
    let after = log.iter().skip_while(|l| l.trim() != start).skip(1);
    after.take_while(|l| !l.trim().starts_with("turn|turn:")).map(|l| l.trim().to_owned()).collect()
}

/// Who used a move in these lines ("Tepig,me,1").
fn movers(lines: &[String]) -> Vec<&str> {
    lines.iter().filter_map(|l| l.strip_prefix("move|mon:")?.split('|').next()).collect()
}

/// A wild Pokémon far too fast to run from at the first try, and that never hurts anybody.
fn fast_growler(id: u8) -> GameMon {
    mon(id, 504, 45, 100, 50, &[GROWL])
}

/// A wild battle from this seed with `plan` as our answers: our choices, the log, the commands the
/// game played and the result.
fn wild_against_growlers(
    seed: u64,
    rule: u32,
    ours: &[GameMon],
    plan: &[Vec<Act>],
) -> (Vec<String>, Vec<String>, Vec<Command>, u32) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(SETUP_WILD, rule, CLIENTS_TWO);
    setup.seed = Some(seed);
    let mut h = Host::new(&engine, &data, setup).unwrap();
    let places = plan[0].len();
    let foes = (0..places as u8).map(|k| fast_growler(12 + k)).collect();
    let mut game = Game::new(ours.to_vec(), foes, places, plan.to_vec());
    let (result, _) = game.run(&mut h);
    (our_choices(&h), h.take_log(), shown(&h), result)
}

/// [`wild_against_growlers`] from the first seed whose first run fails (about one in seven gets
/// away at once): our choices, the log, the result.
fn first_run_fails(rule: u32, ours: &[GameMon], plan: &[Vec<Act>]) -> (Vec<String>, Vec<String>, u32) {
    let failed = |log: &[String]| {
        log.iter()
            .map(|l| l.trim())
            .find(|l| l.contains("escape") && l.contains("|player:me"))
            .is_some_and(|l| l.starts_with("cannot"))
    };
    for seed in 1..20 {
        let (choices, log, _, result) = wild_against_growlers(seed, rule, ours, plan);
        if failed(&log) {
            return (choices, log, result);
        }
    }
    panic!("no run failed at the first try in 19 battles");
}

/// The turns in which a run failed.
fn failed_runs(log: &[String]) -> Vec<usize> {
    (1..60).filter(|&n| turn_lines(log, n).iter().any(|l| l.starts_with("cannotescape"))).collect()
}

#[test]
fn a_failed_run_in_a_double_costs_the_whole_side_its_turn() {
    // Reported on 0.3.0 (card dudd1po1): the game leaves the places after a Run without an action
    // (0), and the engine played that as the second Pokémon's first move, at our own first one.
    let plan = vec![vec![Act::Run, Act::Nothing]; 40];
    let (choices, log, result) = first_run_fails(RULE_DOUBLE, &[tepig(0, 5), snivy(1, 5)], &plan);
    let text = log.join("\n");
    assert!(choices.iter().all(|c| c == "escape;pass"), "{choices:?}\n{text}");
    let failed = failed_runs(&log);
    assert!(!failed.is_empty(), "a run failed: {text}");
    for n in failed {
        let lines = turn_lines(&log, n);
        assert!(movers(&lines).iter().all(|m| m.contains(",foe,")), "turn {n}: {lines:?}");
    }
    assert_eq!(result, RESULT_RAN, "a later run got away: {text}");
}

#[test]
fn a_failed_run_in_a_triple_costs_the_whole_side_its_turn() {
    let plan = vec![vec![Act::Run, Act::Nothing, Act::Nothing]; 40];
    let ours = vec![tepig(0, 5), snivy(1, 5), patrat(2, 5)];
    let (choices, log, result) = first_run_fails(RULE_TRIPLE, &ours, &plan);
    let text = log.join("\n");
    assert!(choices.iter().all(|c| c == "escape;pass;pass"), "{choices:?}\n{text}");
    assert!(!failed_runs(&log).is_empty(), "a run failed: {text}");
    assert!(!text.contains("move|mon:Snivy,me") && !text.contains("move|mon:Patrat,me"), "{text}");
    assert_eq!(result, RESULT_RAN, "{text}");
}

#[test]
fn a_run_on_the_second_pokemon_leaves_the_firsts_action() {
    // (the game asks the second first when the first has a forced action, which it keeps)
    let plan = vec![vec![Act::Fight(0, 1), Act::Run]; 40];
    let (choices, log, _) = first_run_fails(RULE_DOUBLE, &[tepig(0, 5), snivy(1, 5)], &plan);
    let text = log.join("\n");
    assert_eq!(choices[0], "move 0,1;escape", "{text}");
    let first = *failed_runs(&log).first().expect("a run failed");
    let lines = turn_lines(&log, first);
    let ours: Vec<_> = movers(&lines).into_iter().filter(|m| m.contains(",me,")).collect();
    assert_eq!(ours, ["Tepig,me,1"], "{lines:?}");
}

#[test]
fn a_run_after_the_first_pokemon_fainted() {
    const MEMENTO: u16 = 262;
    let mut plan = vec![vec![Act::Fight(0, 1), Act::Fight(1, 1)]];
    plan.extend(vec![vec![Act::Nothing, Act::Run]; 40]);
    let ours = vec![mon(0, 498, 65, 5, 66, &[MEMENTO]), tepig(1, 5)];
    let (choices, log, result) = first_run_fails(RULE_DOUBLE, &ours, &plan);
    let text = log.join("\n");
    assert!(choices[1..].iter().all(|c| c == "escape"), "{choices:?}\n{text}");
    assert!(!text.contains("refused"), "{text}");
    assert_eq!(result, RESULT_RAN, "{text}");
}

/// A Pokémon with Rollout in its second place: from the next turn on it is locked into it.
fn roller(id: u8) -> GameMon {
    const ROLLOUT: u16 = 205;
    mon(id, 504, 45, 5, 50, &[TACKLE, ROLLOUT])
}

#[test]
fn a_locked_pokemon_leaves_its_teammates_choice() {
    // the engine offers a locked Pokémon one move only: its place in the four was refused, and
    // the whole side used its first moves instead
    let mut plan = vec![vec![Act::Fight(1, 1), Act::Fight(1, 1)]; 3];
    plan.extend(vec![vec![Act::Run, Act::Fight(1, 1)]; 40]);
    let (choices, log, _) = first_run_fails(RULE_DOUBLE, &[tepig(0, 5), roller(1)], &plan);
    let text = log.join("\n");
    assert!(choices[1].starts_with("move 1;move 0"), "Growl stays: {choices:?}\n{text}");
    assert!(!text.contains("refused"), "{text}");
}

#[test]
fn a_run_keeps_a_locked_second_pokemons_move() {
    // the game leaves a forced action alone when it clears the places after a Run
    let mut plan = vec![vec![Act::Fight(1, 1), Act::Fight(1, 1)]];
    plan.extend(vec![vec![Act::Run, Act::Fight(1, 1)]; 40]);
    let (choices, log, _) = first_run_fails(RULE_DOUBLE, &[tepig(0, 5), roller(1)], &plan);
    let text = log.join("\n");
    assert_eq!(choices[1], "escape;move 0", "{choices:?}\n{text}");
    assert!(!text.contains("refused"), "{text}");
}

#[test]
fn a_run_the_engine_refuses_is_a_failed_run() {
    // our second Pokémon rooted itself (Ingrain): the engine lets nobody run, the game's menu
    // offers Run on the first all the same
    const INGRAIN: u16 = 275;
    let mut plan = vec![vec![Act::Fight(1, 1), Act::Fight(0, 1)]];
    plan.extend(vec![vec![Act::Run, Act::Nothing]; 3]);
    let ours = vec![tepig(0, 5), mon(1, 495, 45, 5, 65, &[INGRAIN])];
    let (choices, log, played, _) = wild_against_growlers(7, RULE_DOUBLE, &ours, &plan);
    let text = log.join("\n");
    assert_eq!(choices[1..4], ["pass;pass"; 3], "{text}");
    let told = played
        .iter()
        .filter(|c| **c == (MESSAGE_STANDARD, vec![duo_engine_host::translate::STD_CANT_ESCAPE]))
        .count();
    assert!(told >= 3, "\"Couldn't get away!\" each time: {}", scq::show(&played));
}

#[test]
fn a_refused_run_beside_a_refused_move_gives_the_runner_no_move() {
    // rooted by its Ingrain's last PP, the second Pokémon picks it again: the Run and the pick are
    // both refused, and so are its first moves (no PP). Only its third can be used
    const INGRAIN: u16 = 275;
    let mut plan = vec![vec![Act::Fight(1, 1), Act::Fight(0, 1)]];
    plan.extend(vec![vec![Act::Run, Act::Fight(0, 1)]; 3]);
    let mut rooted = mon(1, 495, 45, 5, 65, &[INGRAIN, TACKLE, GROWL]);
    rooted.moves[0].1 = 1;
    rooted.moves[1].1 = 0;
    let (choices, log, _, _) = wild_against_growlers(7, RULE_DOUBLE, &[tepig(0, 5), rooted], &plan);
    let text = log.join("\n");
    assert_eq!(choices[1..4], ["pass;random"; 3], "{text}");
    let lines = turn_lines(&log, 2);
    let ours: Vec<_> = movers(&lines).into_iter().filter(|m| m.contains(",me,")).collect();
    assert_eq!(ours, ["Snivy,me,2"], "the runner does nothing: {lines:?}");
}

#[test]
fn a_companion_acts_when_our_run_fails() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host_with(&engine, &data, SETUP_WILD, RULE_DOUBLE, CLIENTS_ALLY);
    let clients = vec![
        (vec![tepig(0, 5)], vec![0]),
        (vec![fast_growler(12), fast_growler(13)], vec![1, 3]),
        (vec![snivy(6, 5)], vec![2]),
    ];
    let mut game = Game::double_of(clients, vec![vec![Act::Run]; 40]);
    let (result, _) = game.run(&mut h);
    let log = h.take_log();
    let text = log.join("\n");
    assert!(our_choices(&h).iter().all(|c| c == "escape"), "{text}");
    let first = *failed_runs(&log).first().expect("a run failed");
    let lines = turn_lines(&log, first);
    let ours: Vec<_> = movers(&lines).into_iter().filter(|m| !m.contains(",foe,")).collect();
    assert_eq!(ours, ["Snivy,ally,2"], "{lines:?}");
    assert_eq!(result, RESULT_RAN, "{text}");
}

#[test]
fn mega_evolution_when_the_panel_asks() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    // build/engine/mega.log.txt: Charizard holding Charizardite X, "move 1,mega"
    let mut zard = mon(0, 6, 78, 36, 66, &[EMBER, GROWL, 10, 337]);
    zard.item = 641;
    let watchog = mon(12, 505, 60, 30, 51, &[TACKLE]);
    let mut game = Game::new(vec![zard], vec![watchog], 1, vec![vec![Act::Fight(1, 6)]]);
    // the first two waits: set up, the opening; then the question, with Mega Evolution chosen
    for _ in 0..3 {
        let snap = game.snapshot();
        let Some(Request::Send { cmd, data, .. }) = h.step(&snap) else { panic!() };
        game.play(cmd, &data);
    }
    h.set_mega(0, true);
    let snap = game.snapshot();
    let Some(Request::Send { cmd: 8, data, .. }) = h.step(&snap) else { panic!() };
    game.play(8, &data);
    assert_eq!(our_choices(&h)[0], "move 1,mega");
    let turn = scq::decode(&data).unwrap();
    assert!(turn.contains(&(CHANGE_FORM, vec![0, 1])), "{}", scq::show(&turn));
    assert!(turn.iter().any(|c| c.0 == SET_MESSAGE && c.1[0] == 1228));
    let (_, mons) = game.run(&mut h);
    let m = mons.iter().find(|m| m.id == 0).unwrap();
    assert_eq!((m.form, m.item), (0, 641), "the stone stays and the form goes back");
}

/// Elesa's Ampharos: a trainer's Pokémon Mega Evolves by itself with its first move, though the
/// player has no Key Stone. The Mega's typing, stats and ability count from that turn: Mold Breaker's
/// lightning hits our Lanturn through its Volt Absorb.
#[test]
fn a_trainers_ampharos_mega_evolves_on_its_first_turn() {
    const AMPHAROSITE: u16 = 655;
    const DISCHARGE: u16 = 435;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(153), false); // Leader Elesa
    let mut ampharos = mon(12, 181, 90, 36, 9, &[DISCHARGE]); // Static
    ampharos.item = AMPHAROSITE;
    let foes = vec![ampharos, mon(13, 417, 60, 34, 10, &[PROTECT])]; // Pachirisu, Volt Absorb
    let lanturns = (0..2).map(|id| mon(id, 171, 125, 36, 10, &[GROWL])).collect(); // Volt Absorb
    let mut game = Game::new(lanturns, foes, 2, vec![vec![Act::Fight(0, 6), Act::Fight(0, 6)]; 2]);
    game.no_key_stone = true;
    for _ in 0..4 {
        let snap = game.snapshot();
        let Some(Request::Send { cmd, data, .. }) = h.step(&snap) else { panic!() };
        game.play(cmd, &data);
    }
    let sent = shown(&h);
    let log = h.take_log().join("\n");
    let first = h.choices.iter().find(|c| c.starts_with("foe: move")).expect("the foe's first choice");
    assert!(first.contains(",mega"), "{first}\n{log}");
    let turn_1 = &log[..log.find("turn|turn:2").unwrap_or(log.len())];
    assert!(turn_1.contains("mega|mon:Ampharos,foe,1|species:Ampharos-Mega|from:item:Ampharosite"), "{log}");
    // the game is told the new form and that the stone reacts
    assert!(sent.contains(&(CHANGE_FORM, vec![12, 1])), "{}", scq::show(&sent));
    assert!(sent.iter().any(|c| c.0 == SET_MESSAGE && c.1[0] == 1228), "{}", scq::show(&sent));
    // Mold Breaker: both Lanturn are hurt, nobody's Volt Absorb drinks it
    for ours in ["Lanturn 1,me,1", "Lanturn 2,me,2"] {
        assert!(turn_1.contains(&format!("damage|mon:{ours}")), "{log}");
    }
    assert!(sent.contains(&(CHANGE_TYPE, vec![12, 12 | 15 << 8])), "Electric / Dragon: {}", scq::show(&sent));
    let sp_atk =
        sent.iter().find(|c| c.0 == SET_REAL_STAT && c.1[..2] == [12, 10]).expect("its new Sp. Atk").1[2];
    // level 36, IVs 31: 134 from the Mega's 165 before EVs (98 from Ampharos's own 115)
    assert!(sp_atk >= 134, "Sp. Atk {sp_atk}");
}

#[test]
fn no_mega_evolution_without_a_key_stone() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut zard = mon(0, 6, 78, 36, 66, &[EMBER, GROWL, 10, 337]);
    zard.item = 641;
    let watchog = mon(12, 505, 60, 30, 51, &[TACKLE]);
    let mut game = Game::new(vec![zard], vec![watchog], 1, vec![vec![Act::Fight(1, 6)]]);
    game.no_key_stone = true;
    for _ in 0..3 {
        let snap = game.snapshot();
        let Some(Request::Send { cmd, data, .. }) = h.step(&snap) else { panic!() };
        game.play(cmd, &data);
    }
    // the panel's Mega button is pressed, but the bag has no Key Stone: a plain move
    h.set_mega(0, true);
    let snap = game.snapshot();
    let Some(Request::Send { cmd: 8, data, .. }) = h.step(&snap) else { panic!() };
    game.play(8, &data);
    assert_eq!(our_choices(&h)[0], "move 1");
    assert!(!scq::decode(&data).unwrap().contains(&(CHANGE_FORM, vec![0, 1])));
    assert!(h.take_log().iter().any(|l| l.contains("no Key Stone")));
}

/// A currency item (690–698) is nothing in a battle, on our side or a foe's, and ours still holds
/// it after. An item number nobody knows still gives up.
#[test]
fn a_currency_item_held_is_nothing_in_the_battle_and_still_held_after() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let patrat = || mon(12, 504, 45, 3, 50, &[TACKLE]);
    for (ours, foes) in [(690, 0), (0, 694), (698, 698)] {
        let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
        let lead = GameMon { item: ours, ..tepig(0, 30) };
        let foe = GameMon { item: foes, ..patrat() };
        let mut game = Game::new(vec![lead], vec![foe], 1, vec![vec![Act::Fight(0, 1)]; 10]);
        let (result, mons) = game.run(&mut h);
        assert_eq!(result, RESULT_WON, "ours {ours}, the foe's {foes}\n{}", h.take_log().join("\n"));
        assert_eq!(mons[0].item, ours, "still held (the foe held {foes})");
    }

    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let unknown = GameMon { item: 1000, ..tepig(0, 30) };
    let game = Game::new(vec![unknown], vec![patrat()], 1, vec![]);
    assert!(h.step(&game.snapshot()).is_some());
    let answered = Snapshot { wait_seq: 2, ..game.snapshot() };
    assert!(matches!(h.step(&answered), Some(Request::Detach { .. })), "{}", h.take_log().join("\n"));
}

#[test]
fn what_it_wont_host_and_giving_up() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    assert!(Host::new(&engine, &data, HostSetup::new(SETUP_TRAINER, 3, 0b11)).is_err(), "rotations: not yet");
    assert!(
        Host::new(&engine, &data, HostSetup::new(3, RULE_SINGLE, 0b11)).is_err(),
        "link battles: not yet"
    );
    let hosted =
        |battle_type, rule, mask| Host::new(&engine, &data, HostSetup::new(battle_type, rule, mask)).is_ok();
    for battle_type in [SETUP_WILD, SETUP_TRAINER, SETUP_FACILITY] {
        for rule in [RULE_SINGLE, RULE_DOUBLE, RULE_TRIPLE] {
            assert!(hosted(battle_type, rule, 0b11), "us and one foe: type {battle_type}, rule {rule}");
            for mask in [0b111, 0b1011, 0b1111] {
                // two clients share a double's places: no single or triple has them. A wild battle
                // has one foe client (a caught Pokémon is named by its place in that one's party)
                let may = rule == RULE_DOUBLE && (battle_type != SETUP_WILD || mask == CLIENTS_ALLY);
                assert_eq!(
                    hosted(battle_type, rule, mask),
                    may,
                    "type {battle_type}, rule {rule}, {mask:#b}"
                );
            }
        }
        for mask in [0b1, 0b10, 0b101, 0b1_0011] {
            assert!(
                !hosted(battle_type, RULE_DOUBLE, mask),
                "nobody to battle, or a fifth client: {mask:#b}"
            );
        }
    }

    // the relay refused a request: give up
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let game = Game::new(vec![tepig(0, 5)], vec![mon(12, 504, 45, 3, 50, &[TACKLE])], 1, vec![]);
    assert!(matches!(h.step(&game.snapshot()), Some(Request::Send { cmd: 1, .. })));
    let refused = Snapshot { wait_seq: 2, error: 2, ..game.snapshot() };
    assert!(matches!(h.step(&refused), Some(Request::Detach { .. })));
    assert!(h.finished());

    // the clients never finish the set-up
    let mut setup = HostSetup::new(SETUP_WILD, RULE_SINGLE, 0b11);
    setup.timeout_frames = 10;
    let mut h = Host::new(&engine, &data, setup).unwrap();
    assert!(h.step(&game.snapshot()).is_some());
    let busy = Snapshot { state: STATE_WAIT_CLIENTS, ..game.snapshot() };
    let gave_up = (0..20).find_map(|_| h.step(&busy));
    assert!(matches!(gave_up, Some(Request::Detach { .. })));

    // no Pokémon in the snapshot at the set-up's answers: give up (the glue must copy them)
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    assert!(h.step(&game.snapshot()).is_some());
    let empty = Snapshot { wait_seq: 2, mons: Default::default(), ..game.snapshot() };
    assert!(matches!(h.step(&empty), Some(Request::Detach { .. })));
}

#[test]
fn a_status_from_the_party_goes_in() {
    // the party's status word (burned) reaches the engine: its first turn shows the burn
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let lead = cottonee(0, 20); // not Tepig: a Fire type can't be burned
    let mut game =
        Game::new(vec![lead], vec![mon(12, 504, 45, 20, 50, &[TACKLE])], 1, vec![vec![Act::Fight(1, 6)]]);
    // burn our lead in its party data
    let mut bytes = game.snapshot();
    let mut party = PartyBytes::decode(&bytes.mons[0][0].party).unwrap();
    let mut pm = party.to_party_mon();
    pm.status = Status::Burn;
    party.apply(&pm);
    bytes.mons[0][0].party = party.encode().to_vec();
    let Some(Request::Send { cmd: 1, .. }) = h.step(&bytes) else { panic!() };
    game.play(1, &[]);
    let snap = Snapshot { mons: bytes.mons.clone(), ..game.snapshot() };
    let Some(Request::Send { cmd: 8, data, .. }) = h.step(&snap) else { panic!() };
    game.play(8, &data);
    let Some(Request::Send { cmd: 3, .. }) = h.step(&game.snapshot()) else { panic!() };
    game.play(3, &[]);
    let Some(Request::Send { cmd: 8, data, .. }) = h.step(&game.snapshot()) else { panic!() };
    let turn = scq::decode(&data).unwrap();
    assert!(turn.contains(&(SET_MESSAGE, vec![261, 0])), "hurt by its burn: {}", scq::show(&turn));
}

#[test]
fn a_sleeper_from_the_party_sleeps_then_wakes() {
    // card emoiojem: asleep in its party data it had no sleep counter in the engine ("cannot
    // subtract Undefined" every turn) and attacked at once. Card lu7g2i4h: the game's party
    // keeps only "asleep" (2), so its turns are rolled anew, 1-3 as the game does: "fast asleep"
    // that many turns, then it wakes up and Ember knocks the Patrat out. Several seeds, so each
    // roll shows up.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..12u64 {
        let mut setup = HostSetup::new(SETUP_WILD, RULE_SINGLE, CLIENTS_TWO);
        setup.seed = Some(seed);
        let mut h = Host::new(&engine, &data, setup).unwrap();
        h.set_take_items(true);
        let lead = GameMon { status: Status::Sleep(2), ..tepig(0, 30) };
        let patrat = mon(12, 504, 45, 3, 50, &[GROWL]);
        let mut game = Game::new(vec![lead], vec![patrat], 1, vec![vec![Act::Fight(2, 6)]; 6]);
        let (result, _) = game.run(&mut h);
        let log = h.take_log().join("\n");
        assert_eq!(result, RESULT_WON, "{log}");
        let all: Vec<_> = h
            .sent
            .iter()
            .filter_map(|r| match r {
                Request::Send { cmd: 8, data, .. } => Some(scq::decode(data).unwrap()),
                _ => None,
            })
            .flatten()
            .collect();
        let said = |msg: u32| all.iter().filter(|c| **c == (SET_MESSAGE, vec![msg, 0])).count();
        let slept = said(309);
        assert!((1..=3).contains(&slept), "fast asleep 1-3 turns (seed {seed}): {}", scq::show(&all));
        assert_eq!(said(312), 1, "then woke up: {}", scq::show(&all));
        assert!(!log.contains("Undefined"), "{log}");
        seen.insert(slept);
    }
    assert_eq!(seen.len(), 3, "every roll 1-3 turns shows up: {seen:?}");
}

/// Charizard Lv. 50 with the EXP of Lv. 54 banked (medium slow: 150,476), the lead's repro:
/// one KO brings four level-ups and Inferno (Lv. 54) offered, all inside the game's `45`.
fn banked_charizard() -> GameMon {
    let moves = [EMBER, 10, 53, 337]; // Ember, Scratch, Flamethrower, Dragon Claw
    GameMon { exp: 150_476, ..mon(0, 6, 78, 50, 66, &moves) }
}

/// One wild battle with that Charizard: our choices, the end's Pokémon, the host's notes and
/// the commands 8 sent.
fn level_up_battle(
    learn: Option<(u32, usize, u16)>,
    mons_once: bool,
) -> (Vec<String>, Vec<EndMon>, Vec<String>, Vec<Vec<u8>>) {
    level_up_battle_with(banked_charizard(), learn, mons_once)
}

/// The same battle with another lead.
fn level_up_battle_with(
    lead: GameMon,
    learn: Option<(u32, usize, u16)>,
    mons_once: bool,
) -> (Vec<String>, Vec<EndMon>, Vec<String>, Vec<Vec<u8>>) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let bulbasaur = mon(12, 1, 45, 30, 65, &[TACKLE]);
    let mut game = Game::new(vec![lead], vec![bulbasaur], 1, vec![vec![Act::Fight(2, 1)]; 6]);
    game.learn = learn;
    game.mons_once = mons_once;
    let (result, mons) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_WON, "{}", log.join("\n"));
    let sent = h
        .sent
        .iter()
        .filter_map(|r| match r {
            Request::Send { cmd: 8, data, .. } => Some(data.clone()),
            _ => None,
        })
        .collect();
    (our_choices(&h), mons, log, sent)
}

const INFERNO: u16 = 517;

#[test]
fn the_games_move_screen_decides_what_the_engine_learns() {
    // the player forgets Ember (slot 0) for Inferno in the game's own screen
    let (choices, mons, log, sent) = level_up_battle(Some((0, 0, INFERNO)), false);
    assert!(choices.contains(&"learnmove 0".to_owned()), "{choices:?}\n{}", log.join("\n"));
    // the engine's party has Inferno in slot 0 too, with the new move's PP (Inferno: 5)
    let lead = mons.iter().find(|m| m.id == 0).unwrap();
    assert_eq!(lead.pp[0], 5, "{lead:?}");
    // the level-ups are the client's: one `45`, and the `sethp` lines between them write nothing
    let all: Vec<_> = sent.iter().flat_map(|d| scq::decode(d).unwrap()).collect();
    let exp = all.iter().position(|c| c.0 == EXPERIENCE).expect("the EXP");
    assert!(!all[exp..].iter().any(|c| c.0 == ADD_HP || c.0 == SUBTRACT_HP), "{}", scq::show(&all[exp..]));
}

#[test]
fn a_move_learned_into_a_free_slot_ends_with_its_pp() {
    // the lead's report (2026-12-09): with three moves the engine learns Inferno into the free
    // slot at once (no request); the end used to fill only the three slots it started with, and
    // the relay wrote 0 PP over the fourth
    let lead = GameMon { exp: 150_476, ..mon(0, 6, 78, 50, 66, &[EMBER, 10, 53]) };
    let (choices, mons, log, _) = level_up_battle_with(lead, None, false);
    assert!(!choices.iter().any(|c| c.starts_with("learnmove")), "{choices:?}");
    let lead = mons.iter().find(|m| m.id == 0).unwrap();
    assert_eq!(lead.pp[3], 5, "Inferno's PP\n{lead:?}\n{}", log.join("\n"));
}

#[test]
fn a_move_learned_into_a_free_slot_pays_its_own_pp() {
    // Inferno is learned into slot 3 from the first of two foes and used on the second: the client
    // counts it off slot 3 (it came off slot 0: the translator's list didn't have the move)
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_SINGLE);
    let lead = GameMon { exp: 150_476, ..mon(0, 6, 78, 50, 66, &[EMBER, 10, 53]) };
    let foes = vec![mon(12, 1, 45, 30, 65, &[TACKLE]), patrat(13, 30)];
    let mut plan = vec![vec![Act::Fight(2, 1)]; 8];
    plan[1] = vec![Act::Fight(3, 1)];
    let mut game = Game::new(vec![lead], foes, 1, plan);
    game.learn = Some((0, 3, 517));
    let (result, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    let paid: Vec<Vec<u32>> = h
        .sent
        .iter()
        .filter_map(|r| match r {
            Request::Send { cmd: 8, data, .. } => scq::decode(data).ok(),
            _ => None,
        })
        .flatten()
        .filter(|(cmd, args)| *cmd == SUBTRACT_PP && args[0] == 0)
        .map(|(_, args)| args)
        .collect();
    assert_eq!(paid[..2], [vec![0, 2, 1], vec![0, 3, 1]], "{log}");
    assert_eq!(mons.iter().find(|m| m.id == 0).unwrap().pp[3], 4, "{log}");
}

/// A Pidgey one point short of Lv. 13 beats the first of two foes, where the game teaches it `mv` in
/// slot 3, and picks that on the second: the log.
fn pidgey_picks_what_it_learned(mv: u16) -> String {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_SINGLE);
    let lead = GameMon { exp: 1_260, ..mon(0, 16, 51, 12, 60, &[TACKLE, 28, 16]) };
    let foes = vec![GameMon { hp: 1, ..patrat(12, 5) }, patrat(13, 5)];
    let mut plan = vec![vec![Act::Fight(3, 1)]; 12];
    plan[0] = vec![Act::Fight(0, 1)];
    let mut game = Game::new(vec![lead], foes, 1, plan);
    game.learn = Some((0, 3, mv));
    let (result, _) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    log
}

#[test]
fn a_move_only_duotone_teaches_is_played_when_picked() {
    // Pidgey learns Quick Attack at Lv. 13 in Duotone and never by level in battler's own data: the
    // engine didn't have the move, and played the first one instead of the one picked
    let log = pidgey_picks_what_it_learned(98);
    assert!(log.contains("me chooses move 3"), "{log}");
    assert!(log.contains("name:Quick Attack"), "{log}");
    assert!(!log.contains("which the engine doesn't have"), "{log}");
}

#[test]
fn a_pick_the_engine_doesnt_have_is_in_the_log() {
    // Splash, which the engine teaches no Pidgey: the first move is played, and the log says why
    let log = pidgey_picks_what_it_learned(150);
    assert!(log.contains("me picked move number 150, which the engine doesn't have"), "{log}");
}

#[test]
fn each_pick_the_engine_doesnt_have_gets_its_own_line() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let mut plan = vec![vec![Act::Fight(0, 6); 2]; 6];
    plan[0] = vec![Act::FightWith(150, 6), Act::FightWith(151, 6)];
    let foes = (12..14).map(|id| patrat(id, 5)).collect();
    let mut game = Game::new(vec![garchomp(0, 100), garchomp(1, 100)], foes, 2, plan);
    let (result, _) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    for mv in [150, 151] {
        assert!(log.contains(&format!("me picked move number {mv}, which the engine doesn't have")), "{log}");
    }
}

#[test]
fn not_learned_in_the_game_is_not_learned_in_the_engine() {
    let (choices, _, log, _) = level_up_battle(None, false);
    assert!(choices.contains(&"learnmove 4".to_owned()), "{choices:?}\n{}", log.join("\n"));
}

#[test]
fn a_glue_that_gives_the_pokemon_once_still_finishes_the_battle() {
    // the first glue copies the clients' Pokémon only at the set-up: the host waits a few
    // frames for them, then takes the move as not learned
    let (choices, _, log, _) = level_up_battle(Some((0, 0, INFERNO)), true);
    assert!(choices.contains(&"learnmove 4".to_owned()), "{choices:?}");
    assert!(log.iter().any(|l| l.contains("weren't handed in again")), "{}", log.join("\n"));
}

const EARTHQUAKE: u16 = 89;

fn garchomp(id: u8, level: u8) -> GameMon {
    mon(id, 445, 108, level, 24, &[EARTHQUAKE])
}

fn patrat(id: u8, level: u8) -> GameMon {
    mon(id, 504, 45, level, 50, &[TACKLE])
}

#[test]
fn a_trainers_two_fainted_pokemon_are_replaced_by_its_own_ai() {
    // our two Garchomp's Earthquakes knock out both of the trainer's front Pokémon in one turn:
    // one command 5 asks for both of its places (1 and 3), its AI client answers them
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let plan = vec![vec![Act::Fight(0, 6), Act::Fight(0, 6)]; 6];
    let foes = (12..16).map(|id| patrat(id, 5)).collect();
    let mut game = Game::new(vec![garchomp(0, 100), garchomp(1, 100)], foes, 2, plan);
    let (result, _) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    assert!(game.replace_asked.windows(2).any(|w| w == [1, 3]), "asked {:?}\n{log}", game.replace_asked);
    // the trainer's Foe AI (Engine 6) picks its replacements itself (the game's AI client's
    // answer is the fallback): both benched Patrat, one each
    let foe_switches: Vec<_> = h.choices.iter().filter(|c| c.starts_with("foe: switch")).collect();
    assert_eq!(foe_switches.len(), 1, "{foe_switches:?}");
    let picks = foe_switches[0].trim_start_matches("foe: ");
    assert!(picks == "switch 2;switch 3" || picks == "switch 3;switch 2", "{picks}");
}

#[test]
fn stealth_rock_after_both_foes_fainted_is_shown_and_the_battle_goes_on() {
    // our Garchomp's Swift knocks out both of the trainer's front Pokémon, then its slower partner
    // uses Stealth Rock at a side where nobody stands: the rocks are set as in the game (the
    // engine once stopped the whole app here, docs/BATTLE_ENGINE.md "A side where nobody stands")
    const SWIFT: u16 = 129;
    const STEALTH_ROCK: u16 = 446;
    const STD_STEALTH_ROCK: u32 = 156;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let plan = vec![vec![Act::Fight(0, 6), Act::Fight(0, 6)]; 6];
    let foes = (12..16).map(|id| patrat(id, 5)).collect();
    let ours = vec![mon(0, 445, 108, 100, 24, &[SWIFT]), mon(1, 524, 55, 20, 5, &[STEALTH_ROCK])];
    let mut game = Game::new(ours, foes, 2, plan);
    let (result, _) = game.run(&mut h);
    let rocks = shown(&h).iter().filter(|c| **c == (MESSAGE_STANDARD, vec![STD_STEALTH_ROCK, 1])).count();
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    assert_eq!(rocks, 1, "the rocks' message, once\n{log}");
    // both came down before the rocks, and both replacements were hurt by them
    let at = |what: &str| log.find(what).unwrap_or_else(|| panic!("no {what:?}\n{log}"));
    assert_eq!(log[..at("sidestart|side:1|move:Stealth Rock")].matches("  faint|").count(), 2, "{log}");
    for foe in ["foe,1", "foe,2"] {
        assert!(log.contains(&format!(",{foe}|from:move:Stealth Rock|")), "{foe} not hurt\n{log}");
    }
}

#[test]
fn the_foe_ai_decides_before_our_choice_reaches_the_engine() {
    // a trainer battle: every turn the log has the Foe AI's choice before ours
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(156), false); // Leader Cheren: the Leader level
    assert_eq!(h.ai_config().level, duo_engine::ai::Level::Leader);
    let plan = vec![vec![Act::Fight(0, 6), Act::Fight(0, 6)]; 6];
    let foes = (12..16).map(|id| patrat(id, 5)).collect();
    let mut game = Game::new(vec![garchomp(0, 100), garchomp(1, 100)], foes, 2, plan);
    let (result, _) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_WON, "{}", log.join("\n"));
    assert!(log.iter().any(|l| l.starts_with("foe AI: Leader")), "{}", log.join("\n"));
    let ai = log.iter().position(|l| l.starts_with("foe AI (Leader): ")).expect("an AI choice");
    let ours = log.iter().position(|l| l.starts_with("me chooses ")).expect("our choice");
    assert!(ai < ours, "the AI chose after us:\n{}", log.join("\n"));
}

#[test]
fn the_foe_ai_thinks_on_its_own_thread_while_the_player_chooses() {
    // the glue's hosts (think_on_threads): every Leader decision, the turns' and the
    // replacements', is made on a thread started when the clients are asked (host/think.rs);
    // `step` answers nothing while it runs instead of holding up the frame
    let engine: &'static Engine = Box::leak(Box::new(Engine::load_default().unwrap()));
    let data: &'static HostData = Box::leak(Box::new(HostData::new(engine).unwrap()));
    let mut h = host(engine, data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(156), false); // Leader Cheren
    h.think_on_threads();
    let plan = vec![vec![Act::Fight(0, 6), Act::Fight(0, 6)]; 6];
    let foes = (12..16).map(|id| patrat(id, 5)).collect();
    let mut game = Game::new(vec![garchomp(0, 100), garchomp(1, 100)], foes, 2, plan);
    let (result, _) = game.run(&mut h);
    let times = h.step_times().clone();
    let log = h.take_log();
    let all = log.join("\n");
    assert_eq!(result, RESULT_WON, "{all}");
    let ahead = log
        .iter()
        .filter(|l| l.starts_with("foe AI (Leader): ") && l.ends_with("while the player chose)"))
        .count();
    let in_step = log
        .iter()
        .filter(|l| l.starts_with("foe AI (Leader): ") && !l.ends_with("while the player chose)"))
        .count();
    assert!(ahead >= 2, "decisions made ahead: {ahead}\n{all}");
    assert_eq!(in_step, 0, "every decision on its thread\n{all}");
    // the foe's choice still goes in before ours, and the timing line ends the log
    let ai = log.iter().position(|l| l.starts_with("foe AI (Leader): ")).unwrap();
    let ours = log.iter().position(|l| l.starts_with("me chooses ")).unwrap();
    assert!(ai < ours, "{all}");
    assert!(times.turns >= 1 && times.answers > times.turns, "{times:?}");
    assert!(log.iter().any(|l| l.starts_with("engine time: ")), "{all}");
}

#[test]
fn ai_levels_come_from_the_table_and_challenge_mode_raises_them() {
    use duo_engine::ai::Level;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(164), false); // a Route 20 trainer
    assert_eq!(h.ai_config().level, Level::Route);
    h.set_foe(Some(164), true);
    assert_eq!(h.ai_config().level, Level::Gym);
    h.set_foe(Some(171), false); // an Aspertia Gym trainer
    assert_eq!(h.ai_config().level, Level::Gym);
    h.set_ai_level(Some(Level::Route));
    assert_eq!(h.ai_config().level, Level::Route);
    let mut wild = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    assert_eq!(wild.ai_config().level, Level::Wild);
    wild.set_ai_level(Some(Level::Leader)); // wild Pokémon stay wild, override or not
    assert_eq!(wild.ai_config().level, Level::Wild);
}

#[test]
fn our_two_fainted_pokemon_are_replaced_in_one_party_screen() {
    // the trainer's Garchomp's Earthquake knocks out both of ours: command 5 with our places
    // 0 and 2, the party screen answers two plates, both come in
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let plan = vec![vec![Act::Fight(0, 1), Act::Fight(0, 1)]; 8];
    let ours = (0..4).map(|id| patrat(id, 5)).collect();
    let mut game = Game::new(ours, vec![garchomp(12, 100), garchomp(13, 100)], 2, plan);
    let (result, _) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_LOST, "{log}");
    assert!(game.replace_asked.windows(2).any(|w| w == [0, 2]), "asked {:?}\n{log}", game.replace_asked);
    assert!(
        our_choices(&h).iter().any(|c| c.starts_with("switch ") && c.contains(";switch ")),
        "{:?}",
        h.choices
    );
}

// --- Bag items and catching (docs/BATTLE_ENGINE.md "Engine 2: catching and bag items") -------

const POTION: u16 = 17;
const ANTIDOTE: u16 = 18;
const REVIVE: u16 = 28;
const ETHER: u16 = 38;
const X_ATTACK: u16 = 57;
const MASTER_BALL: u16 = 1;
const POKE_BALL: u16 = 4;
const PREMIER_BALL: u16 = 12;

/// The commands from the first "PLAYER used the ITEM." to the end of the item's turn (0x19).
fn item_turn(h: &Host<'_>) -> Vec<Command> {
    let all = shown(h);
    let start = all.iter().position(|c| c.0 == MESSAGE_STANDARD && c.1[0] == 33).expect("an item was used");
    let end = (start..all.len()).find(|&k| all[k].0 == SET_CONTINUATION_FLAG).unwrap();
    all[start..=end].to_vec()
}

/// The request before the turn that shows the item: the relay takes it out of the bag first.
fn take_comes_first(h: &Host<'_>, item: u16) {
    let k = h
        .sent
        .iter()
        .position(|r| matches!(r, Request::TakeItem { item: i, .. } if *i == item))
        .expect("taken out of the bag");
    let Request::Send { cmd: 8, data, .. } = &h.sent[k + 1] else {
        panic!("the turn follows: {:?}", h.sent[k + 1])
    };
    assert!(scq::decode(data).unwrap().contains(&(MESSAGE_STANDARD, vec![33, 0, u32::from(item)])));
}

#[test]
fn a_potion_on_the_pokemon_out() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut lead = tepig(0, 12);
    lead.hp = 10;
    let mut game = Game::new(
        vec![lead],
        vec![mon(12, 504, 45, 3, 50, &[TACKLE])],
        1,
        vec![vec![Act::Item(POTION, 0, 0)]],
    );
    game.run(&mut h);
    assert_eq!(our_choices(&h)[0], "item potion,-1");
    assert_eq!(game.taken, vec![(POTION, 1)]);
    take_comes_first(&h, POTION);
    // captured from the game's own server (Gyarados, a Potion): 5A 33 · 4D 606 · 4D 611 · 02 · 41 · 5B 387 · 4C 566 · 19
    let turn = item_turn(&h);
    assert_eq!(
        turn,
        vec![
            (MESSAGE_STANDARD, vec![33, 0, 17]),
            (ANIM_BY_POS, vec![0, 606]),
            (ANIM_BY_POS, vec![0, 611]),
            (ADD_HP, vec![0, 20]),
            (SIMPLE_HP, vec![0]),
            (SET_MESSAGE, vec![387, 0]),
            (SIMPLE_ANIM, vec![566]),
            (SET_CONTINUATION_FLAG, vec![0, 0]),
        ],
        "{}",
        scq::show(&turn)
    );
}

#[test]
fn a_potion_and_a_revive_in_the_party() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut bench = cottonee(1, 12);
    bench.hp = 5;
    let mut fainted = cottonee(2, 12);
    fainted.hp = 0;
    let plan = vec![vec![Act::Item(POTION, 1, 0)], vec![Act::Item(REVIVE, 2, 0)]];
    let mut game =
        Game::new(vec![tepig(0, 30), bench, fainted], vec![mon(12, 504, 45, 3, 50, &[TACKLE])], 1, plan);
    game.run(&mut h);
    assert_eq!(&our_choices(&h)[..2], ["item potion,-2", "item revive,-3"]);
    assert_eq!(game.taken, vec![(POTION, 1), (REVIVE, 1)]);
    let all = shown(&h);
    // in the party, not out: 4D (6, 658), the HP without a bar (captured: Dragonite, Volcarona)
    let potion = all.iter().position(|c| *c == (MESSAGE_STANDARD, vec![33, 0, 17])).unwrap();
    assert_eq!(
        all[potion + 1..potion + 4],
        [(ANIM_BY_POS, vec![6, 658]), (ADD_HP, vec![1, 20]), (SET_MESSAGE, vec![387, 1])]
    );
    let revive = all.iter().position(|c| *c == (MESSAGE_STANDARD, vec![33, 0, 28])).unwrap();
    assert_eq!(all[revive + 1], (ANIM_BY_POS, vec![6, 658]));
    assert_eq!(all[revive + 2].0, ADD_HP, "{}", scq::show(&all[revive..]));
    assert!(all[revive + 2].1[1] > 0);
    assert_eq!(all[revive + 3], (SET_MESSAGE, vec![3, 2]));
    assert!(game.mons[0][2].hp > 0, "the clients saw it come back");
}

// --- A Revive in a double battle (player report 20261230-212001-987nr9: Cheren, pick four) -----
//
// On 0.3.0 the revived one stayed off the field; it returns to its own place at once, as in the game
// (docs/BATTLE_ENGINE.md "The game's own Revive in a double").

/// A double where our place 0 faints on turn 1 with nobody left to come in, and our place 1
/// revives it on turn 2. After that `later`, one entry a turn.
fn revived_in_its_own_place(foes: Vec<GameMon>, later: Vec<Vec<Act>>) -> Game {
    const MEMENTO: u16 = 262; // (its user faints: the same turn every time)
    const SPLASH: u16 = 150;
    let mut fainting = patrat(0, 50);
    fainting.moves = vec![(MEMENTO, 10), (TACKLE, 35)];
    let mut other = garchomp(1, 50);
    other.moves = vec![(TACKLE, 35), (SPLASH, 40)];
    let mut plan = vec![vec![Act::Fight(0, 1), Act::Fight(1, 2)], vec![Act::Item(REVIVE, 0, 0)]];
    plan.extend(later);
    Game::new(vec![fainting, other], foes, 2, plan)
}

/// A foe that can hardly hurt anybody and takes long to beat.
fn slow_foe(id: u8) -> GameMon {
    const SPLASH: u16 = 150;
    let mut m = mon(id, 504, 45, 50, 300, &[SPLASH]);
    m.moves = vec![(SPLASH, 40)];
    m
}

#[test]
fn a_pokemon_revived_in_its_own_place_in_a_double_fights_again() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let fight = vec![Act::Fight(1, 1), Act::Fight(0, 1)]; // (place 0 uses Tackle, place 1 too)
    let mut game = revived_in_its_own_place(vec![slow_foe(12), slow_foe(13)], vec![fight; 3]);
    while game.turn < 5 {
        assert!(game.step_once(&mut h).is_none(), "the battle ended early\n{}", h.take_log().join("\n"));
    }
    let ours = our_choices(&h);
    assert_eq!(ours[1], "item revive,-1", "{ours:?}");
    assert!(game.mons[0][0].hp > 0, "the clients saw it come back");
    // the game asks for its move from now on, so the engine has to take one: two choices a turn
    assert!(
        ours[2..].iter().any(|c| c.contains(';')),
        "it never acts again: {ours:?}\n{}",
        h.take_log().join("\n")
    );
}

#[test]
fn the_battle_goes_on_when_only_the_revived_pokemon_is_left() {
    // turn 3: the other one faints too. The revived one has to be out, or come in: else we have
    // nobody on the field, nobody is asked for, and the battle can't be won or lost any more
    const MEMENTO: u16 = 262;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let mut game = revived_in_its_own_place(
        vec![slow_foe(12), slow_foe(13)],
        vec![vec![Act::Fight(1, 1), Act::Fight(1, 1)], vec![Act::Fight(1, 1)], vec![Act::Fight(1, 1)]],
    );
    game.mons[0][1].moves[1] = (MEMENTO, 10); // (turn 1: at the foe's other place)
    game.plan[0][1] = Act::Fight(0, 3);
    while game.turn < 5 {
        assert!(game.step_once(&mut h).is_none(), "the battle ended early\n{}", h.take_log().join("\n"));
    }
    let ours = our_choices(&h);
    assert!(
        ours.len() > 3,
        "we choose nothing after our other Pokemon fainted: {ours:?}\n{}",
        h.take_log().join("\n")
    );
}

#[test]
fn a_foe_with_nobody_to_aim_at_never_ends_the_battle_as_ran_away() {
    // the report's end: nobody of ours on the field, and a foe whose only move left with PP needs
    // a target: "no move was valid during random selection", the host gave up (Detach), and
    // relay.cpp's abandon() told the game "ran away", which its scripts count as not lost
    const MEMENTO: u16 = 262;
    const HEAL_PULSE: u16 = 505;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let mut aimer = slow_foe(12);
    aimer.moves = vec![(HEAL_PULSE, 10), (PROTECT, 3)]; // (the report's Audino, 10 PP there)
    let mut game =
        revived_in_its_own_place(vec![aimer, slow_foe(13)], vec![vec![Act::Fight(1, 1), Act::Fight(1, 3)]]);
    game.mons[0][1].moves[1] = (MEMENTO, 10);
    game.plan[0][1] = Act::Fight(0, 3);
    let (result, _) = game.run(&mut h); // (step_once panics on a Detach, with the reason)
    assert!([RESULT_WON, RESULT_LOST].contains(&result), "result {result}");
}

#[test]
fn a_foe_whose_only_move_needs_its_fainted_partner_fights_on() {
    // the same give-up without a Revive: Helping Hand is aimed at a partner, and there is none
    const MEMENTO: u16 = 262;
    const HELPING_HAND: u16 = 270;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let mut helper = slow_foe(12);
    helper.moves = vec![(HELPING_HAND, 20)];
    let mut fainting = slow_foe(13);
    fainting.moves = vec![(MEMENTO, 10)];
    let mut first = garchomp(0, 50);
    first.moves = vec![(PROTECT, 10)];
    let mut second = garchomp(1, 50);
    second.moves = vec![(PROTECT, 10)];
    let mut game =
        Game::new(vec![first, second], vec![helper, fainting], 2, vec![vec![Act::Fight(0, 0); 2]; 5]);
    while game.turn < 5 {
        assert!(game.step_once(&mut h).is_none(), "the battle ended early\n{}", h.take_log().join("\n"));
    }
    assert_eq!(game.mons[1][1].hp, 0, "its partner fainted");
}

#[test]
fn an_x_attack_an_antidote_and_an_ether() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut lead = cottonee(0, 20);
    lead.status = Status::Poison;
    lead.moves[0].1 = 2; // Razor Leaf with 2 PP left
    let plan =
        vec![vec![Act::Item(X_ATTACK, 0, 0)], vec![Act::Item(ANTIDOTE, 0, 0)], vec![Act::Item(ETHER, 0, 0)]];
    let mut game = Game::new(vec![lead], vec![mon(12, 504, 45, 3, 50, &[TACKLE])], 1, plan);
    game.run(&mut h);
    assert_eq!(
        &our_choices(&h)[..3],
        ["item xattack", "item antidote,-1", "item ether,-1,razorleaf"],
        "{}",
        h.take_log().join("\n")
    );
    assert_eq!(game.taken, vec![(X_ATTACK, 1), (ANTIDOTE, 1), (ETHER, 1)]);
    let all = shown(&h);
    let after = |item: u32| {
        let k = all.iter().position(|c| *c == (MESSAGE_STANDARD, vec![33, 0, item])).unwrap();
        all[k + 1..k + 5].to_vec()
    };
    // captured: X Attack 4D 606 · 09 · 37 · 5B 27 (the engine raises it by 2); Antidote 4D 606 · 10 · 35 · 5B 246
    assert_eq!(
        after(57),
        [
            (ANIM_BY_POS, vec![0, 606]),
            (STAT_STAGE_UP, vec![0, 1, 2]),
            (RAISE_STAT, vec![0, 1, 2]),
            (SET_MESSAGE, vec![27, 0, 1, 2])
        ]
    );
    assert_eq!(
        after(18),
        [
            (ANIM_BY_POS, vec![0, 606]),
            (CURE_STATUS_CONDITION, vec![0]),
            (STATUS_ICON, vec![0, 0]),
            (SET_MESSAGE, vec![246, 0])
        ]
    );
    // an Ether: 10 PP back to Razor Leaf (slot 0), "Cottonee restored Razor Leaf's PP!"
    let ether = after(38);
    assert_eq!(ether[0], (ANIM_BY_POS, vec![0, 606]));
    assert_eq!(ether[1].0, ADD_PP);
    assert_eq!(ether[1].1[..2], [0, 0]);
    assert_eq!(ether[2], (SET_MESSAGE, vec![390, 0, 75]));
}

#[test]
fn a_master_ball_catches_the_wild_pokemon() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut game = Game::new(
        vec![tepig(0, 12)],
        vec![mon(12, 504, 45, 20, 50, &[TACKLE])],
        1,
        vec![vec![Act::Item(MASTER_BALL, 0, 0)]],
    );
    let (result, mons) = game.run(&mut h);
    assert_eq!(result, RESULT_CAUGHT, "{}", h.take_log().join("\n"));
    assert_eq!(
        game.end,
        Some((END_COPY_CLIENTS | END_CAUGHT | END_REWARDS, 0)),
        "caught: the foe's party place 0"
    );
    assert_eq!(our_choices(&h)[0], "item masterball,1", "the lone foe: position 1");
    assert_eq!(game.taken, vec![(MASTER_BALL, 1)]);
    // the throw: position 1, three shakes (one for a critical catch), caught, the ball
    assert_eq!(game.throws.len(), 1);
    let t = &game.throws[0];
    assert_eq!((t[0], t[2], t[5]), (1, 1, 1));
    assert!(t[1] == 3 || (t[3] == 1 && t[1] <= 3));
    let all = shown(&h);
    assert!(
        !all.iter().any(|c| c.0 == PLAY_WIN_BGM),
        "no win music after a catch: {}",
        h.take_log().join("\n")
    );
    // the caught one goes back with the engine's HP; ours as before
    let caught = mons.iter().find(|m| m.id == 12).expect("the caught Pokémon's values");
    assert_eq!((caught.flags, caught.hp), (END_MON_HP, game.mons[1][0].max_hp));
    assert!(mons.iter().any(|m| m.id == 0));
}

/// The player's report of 2026-12-28: a Premier Ball, picked by both of ours in a wild double, was
/// refused and each used its first move (battler's Premier Ball names no target).
#[test]
fn a_premier_ball_is_thrown() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    for (rule, places) in [(RULE_SINGLE, 1u8), (RULE_DOUBLE, 2)] {
        let ours = (0..places).map(|id| tepig(id, 60)).collect();
        let foes = (0..places).map(|k| patrat(12 + k, 3)).collect();
        let plan = vec![vec![Act::Item(PREMIER_BALL, 1, 0)]; 12];
        let mut game = Game::new(ours, foes, usize::from(places), plan);
        let mut h = host(&engine, &data, SETUP_WILD, rule);
        let (result, _) = game.run(&mut h);
        let log = h.take_log().join("\n");
        assert!(!log.contains("the engine refused"), "{places} a side:\n{log}");
        assert_eq!(result, RESULT_CAUGHT, "{places} a side:\n{log}");
        assert!(game.throws.iter().all(|t| t[5] == u32::from(PREMIER_BALL)), "{:?}", game.throws);
    }
}

/// No ball can be left without a target again, whatever battler's data says of it.
#[test]
fn every_ball_aims_at_a_foe() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let dex = engine.dex().unwrap();
    let mut balls = 0;
    for name in (1..=16).chain(492..=500).chain([576]).filter_map(|id| data.names.items.name(id)) {
        let Ok(item) = dex.items.get_by_id(&battler::Id::from(name)) else { continue };
        if item.data.flags.contains(&battler::ItemFlag::Ball) {
            assert_eq!(item.data.target, Some(battler::ItemTarget::Foe), "{name}");
            balls += 1;
        }
    }
    assert!(balls >= 24, "only {balls} balls looked at");
}

#[test]
fn poke_balls_that_fail_then_maybe_catch() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    // a Snorlax (catch rate 25) at full HP: most Poké Balls fail; its Splash does nothing
    let snorlax = mon(12, 143, 160, 40, 17, &[150]);
    let mut game =
        Game::new(vec![tepig(0, 60)], vec![snorlax], 1, vec![vec![Act::Item(POKE_BALL, 0, 0)]; 12]);
    let (result, _) = game.run(&mut h);
    let throws = game.throws.len();
    assert!(throws >= 2, "{}", h.take_log().join("\n"));
    assert_eq!(
        game.taken.iter().map(|t| t.1).sum::<u32>() as usize,
        throws,
        "one ball out of the bag a throw"
    );
    for (k, t) in game.throws.iter().enumerate() {
        assert!(t[1] <= 3 && t[0] == 1 && t[5] == u32::from(POKE_BALL));
        let last = k + 1 == throws;
        assert_eq!(t[2] == 1, last && result == RESULT_CAUGHT, "only the last throw can catch: {t:?}");
    }
    // a failed throw: 5A 33 · 46 (…, caught 0) · 4C 566 · 19, then the foe's move (the client says "broke free")
    let all = shown(&h);
    let k = all.iter().position(|c| c.0 == BALL_THROW && c.1[2] == 0).expect("a failed throw");
    assert_eq!(all[k - 1], (MESSAGE_STANDARD, vec![33, 0, 4]));
    assert_eq!(all[k + 1], (SIMPLE_ANIM, vec![566]));
    assert_eq!(all[k + 2], (SET_CONTINUATION_FLAG, vec![0, 0]));
}

// --- Balls in wild doubles (docs/BATTLE_ENGINE.md "Plan: balls in wild doubles") ---------------

/// A wild double: Tepig and Cottonee against two weak Purrloin (IDs 12 and 13, foe positions 1
/// and 3), our plan per turn; the host after the battle and the game's view.
fn double_catch(plan: Vec<Vec<Act>>, cap: u32) -> (Host<'static>, Game, u32, Vec<EndMon>) {
    double_catch_with((PURRLOIN, 41, LIMBER), plan, cap)
}

/// The foes of [`double_catch_with`]: (species, base HP, ability).
const PURRLOIN: u16 = 509;
const LIMBER: u16 = 7; // (paralysis can't touch it)
const PATRAT: u16 = 504;
const RUN_AWAY: u16 = 50;

/// [`double_catch`] against two of another foe: (species, base HP, ability).
fn double_catch_with(
    foe: (u16, u32, u16),
    plan: Vec<Vec<Act>>,
    cap: u32,
) -> (Host<'static>, Game, u32, Vec<EndMon>) {
    // (Rust note: `Box::leak` keeps the engine for the whole test run, so the host can borrow
    // it from a helper; fine in a test)
    let engine: &'static Engine = Box::leak(Box::new(Engine::load_default().unwrap()));
    let data: &'static HostData = Box::leak(Box::new(HostData::new(engine).unwrap()));
    let mut h = host(engine, data, SETUP_WILD, RULE_DOUBLE);
    let (species, base_hp, ability) = foe;
    let foes = vec![
        mon(12, species, base_hp, 3, ability, &[TACKLE]),
        mon(13, species, base_hp, 3, ability, &[TACKLE]),
    ];
    let mut game = Game::new(vec![tepig(0, 30), cottonee(1, 30)], foes, 2, plan);
    game.level_cap = cap;
    let (result, mons) = game.run(&mut h);
    (h, game, result, mons)
}

/// The commands that followed the first caught throw (46 … caught 1).
fn after_the_catch(h: &Host<'_>) -> Vec<Command> {
    let all = shown(h);
    let k = all.iter().position(|c| c.0 == BALL_THROW && c.1[2] == 1).expect("a caught throw");
    all[k + 1..].to_vec()
}

#[test]
fn a_ball_at_either_foe_of_two_and_the_battle_goes_on() {
    // the ball at the second foe (battle position 3); our other Pokémon fights the first
    let (mut h, game, result, mons) =
        double_catch(vec![vec![Act::Item(MASTER_BALL, 3, 0), Act::Fight(0, 1)]], 100);
    let log = h.take_log().join("\n");
    assert!(
        our_choices(&h)[0].starts_with("item masterball,2;"),
        "the second foe: the engine's position 2\n{log}"
    );
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    assert_eq!(game.throws.len(), 1);
    assert_eq!((game.throws[0][0], game.throws[0][2]), (3, 1), "thrown at position 3, caught");
    // the battle went on: the caught one's place emptied on the clients (as after a faint), no
    // "fainted" message, no EXP twice; the other foe beaten later
    let rest = after_the_catch(&h);
    assert_eq!(rest[0].0, SUBTRACT_HP, "{rest:?}");
    assert_eq!(rest[0].1[0], 13);
    assert_eq!(rest[1], (FAINT, vec![13]));
    assert!(
        !rest.iter().any(|c| c.0 == SET_MESSAGE && c.1 == [duo_engine_host::translate::SET_FAINTED, 13]),
        "the caught one never faints"
    );
    assert!(rest.iter().any(|c| c.0 == FAINT && c.1 == [12]), "the other foe fainted later\n{log}");
    // the end: caught, the place of the second foe (1), its HP the engine's
    assert_eq!(game.end, Some((END_COPY_CLIENTS | END_CAUGHT | END_REWARDS, 1)), "{log}");
    let caught = mons.iter().find(|m| m.id == 13).expect("the caught one's values");
    assert_eq!((caught.flags, caught.hp), (END_MON_HP, game.mons[1][1].max_hp));
    assert_eq!(game.taken, vec![(MASTER_BALL, 1)]);
    // the last foe fainted, not caught: its win has the win music
    assert!(shown(&h).iter().any(|c| c.0 == PLAY_WIN_BGM), "{log}");
}

/// A wild double where the first turn catches the second foe (ID 13), then `next` is our plan: the
/// end's (flags, caught place) and result, and the caught one's end values.
fn catch_then(ours: Vec<GameMon>, next: Vec<Act>) -> (u32, (u32, u32), Option<EndMon>, String) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_DOUBLE);
    let foes =
        vec![mon(12, PATRAT, 45, 20, RUN_AWAY, &[TACKLE]), mon(13, PATRAT, 45, 20, RUN_AWAY, &[TACKLE])];
    let mut plan = vec![vec![Act::Item(MASTER_BALL, 3, 0), Act::Fight(2, 1)]]; // (Stun Spore)
    plan.extend(std::iter::repeat_n(next, 12));
    let mut game = Game::new(ours, foes, 2, plan);
    game.level_cap = 100;
    let (result, mons) = game.run(&mut h);
    let caught = mons.into_iter().find(|m| m.id == 13);
    (result, game.end.expect("an end"), caught, h.take_log().join("\n"))
}

#[test]
fn a_catch_is_kept_when_the_battle_is_then_lost() {
    // a player's report, 2026-12-25: Kricketot caught, the Unown beside it won: Kricketot gone
    // (level 100: the catch's EXP changes nothing the pretend game would have to follow)
    let weak = |m: GameMon| GameMon { hp: 1, ..m };
    let ours = vec![weak(tepig(0, 100)), weak(cottonee(1, 100))];
    let (result, (flags, place), caught, log) = catch_then(ours, vec![Act::Fight(1, 1), Act::Fight(2, 1)]);
    assert_eq!(result, RESULT_LOST, "still a loss (the blackout)\n{log}");
    assert_eq!(flags & (END_CAUGHT | END_CAUGHT_MORE | END_CAUGHT_KEPT), END_CAUGHT_KEPT, "{log}");
    assert_eq!(place, 6 | 1 << 9, "no catch of the game's own; ours: place 1");
    assert!(caught.is_some_and(|m| m.hp > 0), "its end values\n{log}");
}

#[test]
fn a_catch_is_kept_when_the_player_then_runs() {
    let ours = vec![tepig(0, 60), cottonee(1, 60)];
    let (result, (flags, place), caught, log) = catch_then(ours, vec![Act::Run]);
    assert_eq!(result, RESULT_RAN, "{log}");
    assert_eq!((flags & (END_CAUGHT | END_CAUGHT_KEPT), place), (END_CAUGHT_KEPT, 6 | 1 << 9), "{log}");
    assert!(caught.is_some(), "{log}");
}

#[test]
fn a_foe_caught_while_paralysed_keeps_its_paralysis() {
    // review L5: the caught one leaves as after a faint, and FAINT clears the game's status for
    // it; the game stores the catch from that, so the status is set again after the FAINT
    let plan = vec![
        // Growl; Stun Spore at the second foe (three tries: it may miss)
        vec![Act::Fight(1, 1), Act::Fight(2, 3)],
        vec![Act::Fight(1, 1), Act::Fight(2, 3)],
        vec![Act::Fight(1, 1), Act::Fight(2, 3)],
        vec![Act::Item(MASTER_BALL, 3, 0), Act::Fight(1, 1)],
    ];
    let (mut h, _game, result, _) = double_catch_with((PATRAT, 45, RUN_AWAY), plan, 100);
    let log = h.take_log().join("\n");
    assert!(log.contains("status|mon:Patrat 2,foe,2|status:Paralysis"), "Stun Spore paralysed it\n{log}");
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    let rest = after_the_catch(&h);
    let faint = rest.iter().position(|c| *c == (FAINT, vec![13])).expect("it left as after a faint");
    assert_eq!(rest[faint + 1], (SET_MOVE_CONDITION, vec![13, 1, 1]), "paralysis set again\n{rest:?}");
}

#[test]
fn a_paralysed_foe_that_faints_has_its_status_set_again_by_nothing() {
    // re-review H1: only a caught one gets its status back after FAINT; a fainted one keeps
    // none (else the game would keep it: a Revive would bring it back still paralysed)
    let plan = vec![
        vec![Act::Fight(1, 1), Act::Fight(2, 3)],
        vec![Act::Fight(1, 1), Act::Fight(2, 3)],
        vec![Act::Fight(1, 1), Act::Fight(2, 3)],
        vec![Act::Fight(0, 3), Act::Fight(0, 1)], // Tackle at the paralysed one; Razor Leaf
        vec![Act::Fight(0, 1), Act::Fight(0, 1)],
    ];
    let (mut h, _game, _result, _) = double_catch_with((PATRAT, 45, RUN_AWAY), plan, 100);
    let log = h.take_log().join("\n");
    assert!(log.contains("status|mon:Patrat 2,foe,2|status:Paralysis"), "Stun Spore paralysed it\n{log}");
    assert!(log.contains("faint|mon:Patrat 2,foe,2"), "it fainted\n{log}");
    let all = shown(&h);
    let faint = all.iter().position(|c| *c == (FAINT, vec![13])).expect("its FAINT");
    assert!(
        !all[faint..].iter().any(|c| c.0 == SET_MOVE_CONDITION && c.1.first() == Some(&13)),
        "no status for the fainted one\n{:?}",
        &all[faint..]
    );
}

#[test]
fn both_throw_at_one_foe_and_the_second_ball_goes_to_the_other() {
    // Playwright 2026-12-19: the first ball catches it, the second switches to the other foe
    let (mut h, game, result, mons) =
        double_catch(vec![vec![Act::Item(MASTER_BALL, 1, 0), Act::Item(MASTER_BALL, 1, 0)]], 100);
    let log = h.take_log().join("\n");
    assert_eq!(our_choices(&h)[0], "item masterball,1;item masterball,1", "{log}");
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    let at: Vec<(u32, u32)> = game.throws.iter().map(|t| (t[0], t[2])).collect();
    assert_eq!(at, [(1, 1), (3, 1)], "the second ball went to position 3\n{log}");
    // both caught in one turn: the end names both (place 0 first, place 1 as bit 8 + 1)
    assert_eq!(
        game.end,
        Some((END_COPY_CLIENTS | END_CAUGHT | END_CAUGHT_MORE | END_REWARDS, 1 << 9)),
        "{log}"
    );
    for id in [12, 13] {
        let m = mons.iter().find(|m| m.id == id).expect("each caught one's values");
        assert_eq!(m.flags, END_MON_HP);
    }
    assert_eq!(game.taken, vec![(MASTER_BALL, 2)], "two balls out of the bag");
    assert!(!shown(&h).iter().any(|c| c.0 == PLAY_WIN_BGM), "a catch ended it: the game's fanfare");
}

#[test]
fn no_foe_left_for_the_second_ball_keeps_it_in_the_bag() {
    // the first foe fainted in turn 1 (Tepig's Tackle; Cottonee's Stun Spore at the other); turn
    // 2 both throw at the last one:
    // the first ball catches it and the battle is over, the second is never thrown
    let plan = vec![
        vec![Act::Fight(0, 1), Act::Fight(2, 3)],
        vec![Act::Item(MASTER_BALL, 3, 0), Act::Item(MASTER_BALL, 3, 0)],
    ];
    let (mut h, game, result, _) = double_catch(plan, 100);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    assert_eq!(game.throws.len(), 1, "{log}");
    assert_eq!(game.taken, vec![(MASTER_BALL, 1)], "the second ball stays in the bag\n{log}");
    assert_eq!(game.end.map(|e| e.1), Some(1), "the second foe's place only");
}

#[test]
fn a_catch_gives_the_exp_of_beating_it_with_the_level_cap_and_the_bank() {
    // Playwright 2026-12-20 (Gen 6+): EXP for the caught one, as for a faint; at the level cap
    // it is banked
    let (mut h, game, result, _) =
        double_catch(vec![vec![Act::Item(MASTER_BALL, 1, 0), Act::Item(MASTER_BALL, 3, 0)]], 100);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    assert!(!game.exp_shown.is_empty(), "EXP shown for the catches\n{log}");
    let (mut h, game, result, _) =
        double_catch(vec![vec![Act::Item(MASTER_BALL, 1, 0), Act::Item(MASTER_BALL, 3, 0)]], 30);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    assert!(game.exp_shown.is_empty(), "at the cap nothing is shown: {:?}", game.exp_shown);
    assert!(game.rewards.iter().any(|r| r.banked > 0), "banked: {:?}\n{log}", game.rewards);
}

#[test]
fn an_older_relay_that_cant_take_items() {
    // a ROM whose relay predates request 3 refuses it (error 1): the battle goes on
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut lead = tepig(0, 12);
    lead.hp = 10;
    let mut game = Game::new(
        vec![lead],
        vec![mon(12, 504, 45, 3, 50, &[TACKLE])],
        1,
        vec![vec![Act::Item(POTION, 0, 0)]],
    );
    for _ in 0..3 {
        let Some(Request::Send { cmd, data, .. }) = h.step(&game.snapshot()) else { panic!() };
        game.play(cmd, &data);
    }
    assert!(matches!(h.step(&game.snapshot()), Some(Request::TakeItem { item: POTION, count: 1 })));
    game.wait_seq += 1;
    let refused = Snapshot { error: ERR_REQUEST, ..game.snapshot() };
    assert!(matches!(h.step(&refused), Some(Request::Send { cmd: 8, .. })), "the turn is shown all the same");
}

#[test]
fn a_glue_that_cant_take_items_never_gets_asked() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    h.set_take_items(false);
    let mut lead = tepig(0, 12);
    lead.hp = 10;
    let mut game = Game::new(
        vec![lead],
        vec![mon(12, 504, 45, 3, 50, &[TACKLE])],
        1,
        vec![vec![Act::Item(POTION, 0, 0)]],
    );
    game.run(&mut h);
    assert!(game.taken.is_empty());
    assert!(item_turn(&h).contains(&(ADD_HP, vec![0, 20])), "the Potion works all the same");
}

#[test]
fn duotone_items_battler_cant_use_by_itself() {
    // engine/core/data/items.json: an Elixir, a Revival Herb, a Casteliacone (Gen 5's own)
    const ELIXIR: u16 = 40;
    const REVIVAL_HERB: u16 = 37;
    const CASTELIACONE: u16 = 591;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut lead = cottonee(0, 20);
    lead.moves[0].1 = 2;
    lead.moves[1].1 = 3;
    lead.status = Status::Paralysis;
    let mut fainted = tepig(1, 20);
    fainted.hp = 0;
    let plan = vec![
        vec![Act::Item(ELIXIR, 0, 0)],
        vec![Act::Item(REVIVAL_HERB, 1, 0)],
        vec![Act::Item(CASTELIACONE, 0, 0)],
    ];
    let mut game = Game::new(vec![lead, fainted], vec![mon(12, 504, 45, 3, 50, &[TACKLE])], 1, plan);
    game.run(&mut h);
    assert_eq!(
        &our_choices(&h)[..3],
        ["item elixir,-1", "item revivalherb,-2", "item casteliacone,-1"],
        "{}",
        h.take_log().join("\n")
    );
    let all = shown(&h);
    let k = all.iter().position(|c| *c == (MESSAGE_STANDARD, vec![33, 0, 40])).unwrap();
    assert_eq!(
        all[k + 2..k + 4],
        [(ADD_PP, vec![0, 0, 10]), (ADD_PP, vec![0, 1, 10])],
        "{}",
        scq::show(&all[k..])
    );
    assert!(all[k..].contains(&(SET_MESSAGE, vec![393, 0])), "one message for every move");
    let k = all.iter().position(|c| *c == (MESSAGE_STANDARD, vec![33, 0, 37])).unwrap();
    assert_eq!(all[k + 2], (ADD_HP, vec![1, u32::from(game.mons[0][1].max_hp)]), "back with full HP");
    let k = all.iter().position(|c| *c == (MESSAGE_STANDARD, vec![33, 0, 591])).unwrap();
    assert_eq!(all[k + 4], (SET_MESSAGE, vec![279, 0]), "cured of paralysis: {}", scq::show(&all[k..]));
}

// --- Engine 3: rewards (the level cap, banked EXP, EVs, the Amulet Coin) ---------------------

const POWER_BRACER: u16 = 289;
const AMULET_COIN: u16 = 223;

/// A wild battle of a Tepig (`lead`) against a Patrat Lv. 2 (1 Attack EV), Tackle until it
/// faints, with the relay saying `cap`. The game's view at the end.
fn reward_battle(lead: GameMon, cap: u32) -> (Game, Vec<EndMon>, Vec<String>) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut game = Game::new(vec![lead], vec![patrat(12, 2)], 1, vec![vec![Act::Fight(0, 1)]; 10]);
    game.level_cap = cap;
    let (result, mons) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_WON, "{}", log.join("\n"));
    (game, mons, log)
}

/// The EXP Tepig (Medium Slow) has at `level`, from the engine's data.
fn tepig_exp(level: u8) -> u32 {
    let engine = Engine::load_default().unwrap();
    HostData::new(&engine).unwrap().lookup.exp_at(498, 0, level)
}

#[test]
fn at_the_level_cap_nothing_is_shown_and_the_exp_is_banked() {
    let at_cap = GameMon { exp: tepig_exp(13), ..tepig(0, 13) };
    let (game, mons, log) = reward_battle(at_cap, 13);
    assert!(game.exp_shown.is_empty(), "no EXP at the cap: {:?}", game.exp_shown);
    assert!(game.evs_shown.is_empty(), "no EVs at the cap");
    assert_eq!(mons[0].exp, tepig_exp(13), "the EXP stays");
    let reward = game.rewards[0];
    assert!(reward.banked > 0 && reward.flags == REWARD_EVS | REWARD_BANK, "{reward:?}\n{}", log.join("\n"));
    assert_eq!(reward.evs, [0; 6]);
    assert_eq!(game.end.unwrap().0 & END_REWARDS, END_REWARDS);
    assert!(log.iter().any(|l| l.contains("level cap 13")), "{}", log.join("\n"));
}

#[test]
fn a_gain_stops_at_the_cap_and_the_rest_is_banked() {
    let near = GameMon { exp: tepig_exp(13) - 5, ..tepig(0, 12) };
    let (game, mons, _) = reward_battle(near, 13);
    assert_eq!(game.exp_shown, vec![(0, 5)], "only the room up to the cap");
    assert_eq!(mons[0].exp, tepig_exp(13));
    assert!(game.rewards[0].banked > 0);
    assert_eq!(game.evs_shown, vec![vec![0, 0, 1, 0, 0, 0, 0]], "a gain brings the foe's EVs");
}

#[test]
fn a_raised_cap_pays_the_banked_exp_with_the_next_gain() {
    let banked = GameMon { exp: tepig_exp(13), banked: 1024, ..tepig(0, 13) };
    let (game, mons, _) = reward_battle(banked, 18);
    let (_, shown) = game.exp_shown[0];
    assert!(shown > 1024, "the bank comes with the gain: {shown}");
    assert_eq!(mons[0].exp, tepig_exp(13) + shown);
    assert_eq!(game.rewards[0].banked, 0);
}

#[test]
fn evs_by_the_games_rule_and_the_amulet_coin() {
    // no cap from the relay: battler's EXP as it is; a Power Bracer adds 4 to the Attack EV
    let braced = GameMon { item: POWER_BRACER, ..tepig(0, 10) };
    let (game, _, _) = reward_battle(braced, 0);
    assert_eq!(game.evs_shown, vec![vec![0, 0, 5, 0, 0, 0, 0]]);
    assert_eq!(game.rewards[0].evs, [0, 5, 0, 0, 0, 0]);
    assert_eq!(game.end.unwrap().0 & END_MONEY_DOUBLE, 0);
    let coin = GameMon { item: AMULET_COIN, ..tepig(0, 10) };
    let (game, _, log) = reward_battle(coin, 0);
    assert_eq!(game.end.unwrap().0 & END_MONEY_DOUBLE, END_MONEY_DOUBLE, "{}", log.join("\n"));
}

#[test]
fn the_ev_ceiling_stops_battle_evs() {
    // 0 badges: 32 a stat. A Tepig at 30 Attack with a Power Bracer earns 5 (1 + 4): 2 fit.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let near = GameMon { item: POWER_BRACER, evs: [0, 30, 0, 0, 0, 0], ..tepig(0, 10) };
    let mut game = Game::new(vec![near], vec![patrat(12, 2)], 1, vec![vec![Act::Fight(0, 1)]; 10]);
    game.level_cap = 17; // (a cap of 0 / 100 = none: no EV ceiling either)
    game.badges = Some(0);
    let (result, _) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_WON, "{}", log.join("\n"));
    assert_eq!(game.evs_shown, vec![vec![0, 0, 2, 0, 0, 0, 0]], "only what the ceiling has room for");
    assert_eq!(game.rewards[0].evs, [0, 32, 0, 0, 0, 0]);
    assert!(log.iter().any(|l| l.contains("EV ceiling 32")), "{}", log.join("\n"));
}

#[test]
fn the_level_cap_turned_off_turns_the_ev_ceiling_off() {
    // the new-game setting (bit 10; the cap reads 100): 0 badges, yet the whole 5 counts
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let near = GameMon { item: POWER_BRACER, evs: [0, 30, 0, 0, 0, 0], ..tepig(0, 10) };
    let mut game = Game::new(vec![near], vec![patrat(12, 2)], 1, vec![vec![Act::Fight(0, 1)]; 10]);
    game.level_cap = 100;
    game.level_cap_off = true;
    game.badges = Some(0);
    let (result, _) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_WON, "{}", log.join("\n"));
    assert_eq!(game.evs_shown, vec![vec![0, 0, 5, 0, 0, 0, 0]]);
    assert_eq!(game.rewards[0].evs, [0, 35, 0, 0, 0, 0]);
    assert!(log.iter().any(|l| l.contains("EV ceiling 252")), "{}", log.join("\n"));
}

// --- Exp. Share and the Gen 5 split (docs/BATTLE_ENGINE.md "Engine 3: rewards") -----------

const EXP_SHARE: u16 = 216;
const LUCKY_EGG: u16 = 231;

/// A wild single of `ours` (the first leads, the rest stay benched) against a Patrat Lv. 6
/// (base EXP 51, 1 Attack EV), Tackle until it faints, no cap. The game's view at the end.
fn share_battle(ours: Vec<GameMon>) -> (Game, Vec<EndMon>, Vec<String>) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut game = Game::new(ours, vec![patrat(12, 6)], 1, vec![vec![Act::Fight(0, 1)]; 10]);
    let (result, mons) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_WON, "{}", log.join("\n"));
    (game, mons, log)
}

/// Gen 5's EXP from a wild Patrat Lv. 6 for a Pokémon of level `lp` with the share divisor `s`:
/// floor(floor(51 × 6 / 5 / s) × ((2L + 10) / (L + Lp + 10))^2.5) + 1.
fn gen5_patrat(lp: u32, s: u32) -> u32 {
    let base = 51 * 6 / 5 / s;
    let r = (22.0f64 / (6.0 + lp as f64 + 10.0)).powf(2.5);
    (base as f64 * r).floor() as u32 + 1
}

fn shown_for(game: &Game, id: u32) -> u32 {
    game.exp_shown.iter().filter(|e| e.0 == id).map(|e| e.1).sum()
}

#[test]
fn alone_the_participant_gets_it_all() {
    let (game, _, log) = share_battle(vec![tepig(0, 10), cottonee(1, 10)]);
    assert_eq!(shown_for(&game, 0), gen5_patrat(10, 1), "{}", log.join("\n"));
    assert_eq!(shown_for(&game, 1), 0, "a benched Pokémon without an Exp. Share gets nothing");
}

#[test]
fn a_benched_exp_share_holder_gets_half_and_the_evs() {
    let holder = GameMon { item: EXP_SHARE, ..cottonee(1, 10) };
    let start = holder.exp;
    let (game, mons, log) = share_battle(vec![tepig(0, 10), holder]);
    let log = log.join("\n");
    assert_eq!(shown_for(&game, 0), gen5_patrat(10, 2), "the participant's half: {log}");
    assert_eq!(shown_for(&game, 1), gen5_patrat(10, 2), "the holder's half: {log}");
    assert_eq!(
        game.evs_shown,
        vec![vec![0, 0, 1, 0, 0, 0, 0], vec![1, 0, 1, 0, 0, 0, 0]],
        "both get the EVs"
    );
    let end = mons.iter().find(|m| m.id == 1).expect("the holder is written back");
    assert_eq!(end.exp, start + gen5_patrat(10, 2), "{log}");
    assert_eq!(game.rewards.iter().find(|r| r.id == 1).unwrap().evs, [0, 1, 0, 0, 0, 0]);
}

#[test]
fn two_holders_split_their_half_and_a_participant_holder_gets_both() {
    let lead = GameMon { item: EXP_SHARE, ..tepig(0, 10) };
    let bench = GameMon { item: EXP_SHARE, ..cottonee(1, 10) };
    let (game, _, log) = share_battle(vec![lead, bench, cottonee(2, 10)]);
    let log = log.join("\n");
    assert_eq!(shown_for(&game, 0), gen5_patrat(10, 2) + gen5_patrat(10, 4), "{log}");
    assert_eq!(shown_for(&game, 1), gen5_patrat(10, 4), "{log}");
    assert_eq!(shown_for(&game, 2), 0, "{log}");
}

#[test]
fn a_lucky_egg_beside_a_holder_gives_half_as_much_again() {
    let holder = GameMon { item: EXP_SHARE, ..cottonee(1, 10) };
    let (game, _, _) = share_battle(vec![GameMon { item: LUCKY_EGG, ..tepig(0, 10) }, holder]);
    assert_eq!(shown_for(&game, 0), gen5_patrat(10, 2) * 3 / 2, "Gen 5's Lucky Egg: × 1.5");
    assert_eq!(shown_for(&game, 1), gen5_patrat(10, 2));
}

#[test]
fn a_benched_holder_levels_up() {
    // Cottonee (Medium Fast) 1 EXP short of Lv. 11 (1331)
    let holder = GameMon { item: EXP_SHARE, exp: 1330, ..cottonee(1, 10) };
    let (game, mons, log) = share_battle(vec![tepig(0, 10), holder]);
    let end = mons.iter().find(|m| m.id == 1).unwrap();
    assert!(end.exp > 1331, "{}", log.join("\n"));
    assert!(game.exp_shown.iter().any(|e| e.0 == 1), "the game shows the holder's EXP (and level-up)");
}

#[test]
fn a_benched_holder_at_the_cap_banks_it_and_gets_no_evs() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let cottonee_13 = data.lookup.exp_at(546, 0, 13);
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let holder = GameMon { item: EXP_SHARE, exp: cottonee_13, ..cottonee(1, 13) };
    let mut game =
        Game::new(vec![tepig(0, 10), holder], vec![patrat(12, 6)], 1, vec![vec![Act::Fight(0, 1)]; 10]);
    game.level_cap = 13;
    let (result, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    assert_eq!(shown_for(&game, 1), 0, "nothing shown at the cap: {log}");
    assert!(shown_for(&game, 0) > 0, "{log}");
    assert_eq!(mons.iter().find(|m| m.id == 1).unwrap().exp, cottonee_13);
    let reward = game.rewards.iter().find(|r| r.id == 1).unwrap();
    assert_eq!(reward.evs, [0; 6], "no EVs at the cap");
    assert_eq!(reward.banked, gen5_patrat(13, 2), "{log}");
}

// --- Engine 4: battle types (docs/BATTLE_ENGINE.md "Engine 4: battle types") -----------------

fn snivy(id: u8, level: u8) -> GameMon {
    mon(id, 495, 45, level, 65, &[TACKLE, 43, 22, 74]) // Tackle, Leer, Vine Whip, Growth
}

#[test]
fn a_triple_battle_with_a_shift_and_aimed_moves() {
    // the Floccesy Woods boss's battle: three a side, positions side + 2 × place (ours 0 / 2 / 4,
    // the foe's 1 / 3 / 5; captured 2026-11-29). Turn 1: our left Tackles the foe's right place
    // (position 5, which faces it: the engine's target 3), the centre uses Razor Leaf (a spread
    // move: no target), the right one Shifts to the centre: the game's `44 Shift (0, 4, 2)` + "moved to the
    // center!", and the game's party order swaps places 1 and 2.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_TRIPLE);
    use Act::*;
    let plan = vec![vec![Fight(0, 5), Fight(0, 6), Shift]];
    let ours = vec![tepig(0, 40), cottonee(1, 40), snivy(2, 40), tepig(3, 40)];
    let foes = vec![patrat(12, 20), mon(13, 483, 100, 22, 46, &[TACKLE]), patrat(14, 20)]; // Dialga in the middle
    let mut game = Game::new(ours, foes, 3, plan);
    let (result, _) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(
        opening_switch_ins(&h),
        [[0, 0, 0], [0, 1, 1], [0, 2, 2], [1, 0, 0], [1, 1, 1], [1, 2, 2]].map(|a| a.to_vec()).to_vec(),
        "{log}"
    );
    let ours = our_choices(&h);
    assert_eq!(ours[0], "move 0,3;move 0;shift", "{log}");
    assert_eq!(game.shifts.first(), Some(&vec![0, 4, 2]), "{log}");
    let all = shown(&h);
    let k = all.iter().position(|c| c.0 == SHIFT).unwrap();
    assert_eq!(
        all[k + 1],
        (SET_MESSAGE, vec![231, 2]),
        "the shifted Pokémon's message: {}",
        scq::show(&all[k..])
    );
    assert!(result == RESULT_WON || result == RESULT_LOST, "{log}");
}

#[test]
fn a_triples_fainted_places_are_asked_by_their_positions() {
    // Earthquake from our three Garchomp: the foe's three faint together; its AI client answers
    // command 5 for positions 1, 3 and 5 (one replacement left: two of them "nobody")
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_TRIPLE);
    let ours = vec![garchomp(0, 80), garchomp(1, 80), garchomp(2, 80)];
    let foes = vec![patrat(12, 5), patrat(13, 5), patrat(14, 5), patrat(15, 5)];
    let mut game = Game::new(ours, foes, 3, vec![vec![Act::Fight(0, 6); 3]; 4]);
    let (result, _) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    let asked: Vec<u8> = game.replace_asked.iter().copied().filter(|p| p & 1 == 1).collect();
    assert!(!asked.is_empty() && asked.iter().all(|p| [1, 3, 5].contains(p)), "{asked:?}\n{log}");
}

#[test]
fn a_multi_battle_with_an_ally_whose_ai_chooses() {
    // us (client 0, position 0) and an ally trainer (client 2, position 2) against two trainers
    // (clients 1 and 3): one place each. The ally's own AI client answers command 3 (its first
    // move at position 1 = the first foe: the engine's target 1); our Tackle at position 3 (the
    // second foe, side position 2) is the engine's target 2.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host_with(&engine, &data, SETUP_TRAINER, RULE_DOUBLE, CLIENTS_MULTI);
    let plan = vec![vec![Act::Fight(0, 3)]];
    let mut game =
        Game::multi(vec![tepig(0, 30)], vec![patrat(12, 10)], vec![snivy(6, 30)], vec![patrat(18, 10)], plan);
    let (result, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(
        opening_switch_ins(&h),
        [[0, 0, 0], [1, 0, 0], [2, 0, 0], [3, 0, 0]].map(|a| a.to_vec()).to_vec(),
        "{log}"
    );
    assert_eq!(our_choices(&h)[0], "move 0,2", "{log}");
    assert!(h.choices.iter().any(|c| c == "ally: move 0,1"), "the ally's AI pick: {:?}\n{log}", h.choices);
    assert!(result == RESULT_WON || result == RESULT_LOST, "{log}");
    assert_eq!(mons.len(), 1, "only our own Pokémon go back to our party");
}

/// A multi battle (us and an ally trainer against two trainers) played to its end: its result, our
/// Pokémon after it, who chose what, and the log.
fn multi_battle(
    ours: Vec<GameMon>,
    ally: Vec<GameMon>,
    foe: Vec<GameMon>,
    foe2: Vec<GameMon>,
) -> (u32, Vec<EndMon>, Vec<String>, String) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host_with(&engine, &data, SETUP_TRAINER, RULE_DOUBLE, CLIENTS_MULTI);
    let mut game = Game::multi(ours, foe, ally, foe2, vec![]);
    let (result, mons) = game.run(&mut h);
    (result, mons, h.choices.clone(), h.take_log().join("\n"))
}

/// The place in `choices` of a player's last one.
fn last_choice(choices: &[String], player: &str) -> usize {
    choices.iter().rposition(|c| c.split(':').next() == Some(player)).expect("the player chose")
}

#[test]
fn an_ally_who_fights_on_alone_wins_the_battle_for_us() {
    // our only Pokémon faints on the first turn; the ally beats four foes, one a turn at most
    let foes = |id: u8| vec![garchomp(id, 30), garchomp(id + 1, 30)];
    let (result, mons, choices, log) =
        multi_battle(vec![patrat(0, 2)], vec![garchomp(6, 100)], foes(12), foes(18));
    assert_eq!(result, RESULT_WON, "{log}");
    assert_eq!(mons.iter().map(|m| m.hp).collect::<Vec<_>>(), [0], "ours stays fainted: {log}");
    assert!(last_choice(&choices, "ally") > last_choice(&choices, "me") + 3, "{choices:?}\n{log}");
    assert!(!log.contains("refused"), "{log}");
}

#[test]
fn an_ally_who_loses_after_us_loses_the_battle() {
    let (result, mons, choices, log) = multi_battle(
        vec![patrat(0, 2)],
        (6..10).map(|id| patrat(id, 5)).collect(),
        vec![garchomp(12, 80)],
        vec![garchomp(18, 80)],
    );
    assert_eq!(result, RESULT_LOST, "{log}");
    assert!(mons.iter().all(|m| m.hp == 0), "{log}");
    assert!(last_choice(&choices, "ally") > last_choice(&choices, "me") + 2, "{choices:?}\n{log}");
    assert!(!log.contains("refused"), "{log}");
}

#[test]
fn we_fight_on_when_our_ally_has_nobody_left() {
    let foes = |id: u8| vec![garchomp(id, 30), garchomp(id + 1, 30)];
    let (result, mons, choices, log) =
        multi_battle(vec![garchomp(0, 100)], vec![patrat(6, 2)], foes(12), foes(18));
    assert_eq!(result, RESULT_WON, "{log}");
    assert!(mons[0].hp > 0, "{log}");
    assert!(last_choice(&choices, "me") > last_choice(&choices, "ally") + 3, "{choices:?}\n{log}");
    assert!(!log.contains("refused"), "{log}");
}

#[test]
fn doubles_with_one_able_pokemon_become_a_trainer_single() {
    // partner.cpp turns a double against one trainer into a single when we have only one
    // Pokémon that can fight (here: a fainted lead, then Cottonee): the engine must send out
    // Cottonee (the game's own server sends the first one able: member 1 into place 0)
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_SINGLE);
    let mut fainted = tepig(0, 20);
    fainted.hp = 0;
    let foes = vec![patrat(12, 5), patrat(13, 5)];
    let mut game = Game::new(vec![fainted, cottonee(1, 20)], foes, 1, vec![]);
    let (result, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(opening_switch_ins(&h)[0], vec![0, 0, 1], "{log}");
    assert_eq!(result, RESULT_WON, "{log}");
    assert_eq!(mons.iter().find(|m| m.id == 0).unwrap().hp, 0, "the fainted one stays fainted");
}

#[test]
fn no_running_from_a_trainer() {
    // the game's client never offers Run in a trainer battle ("No! There's no running from a
    // Trainer battle!"); an answer that says so anyway is the first move, never the engine's escape
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_SINGLE);
    let mut game = Game::new(vec![tepig(0, 30)], vec![patrat(12, 5)], 1, vec![vec![Act::Run]; 3]);
    let (result, _) = game.run(&mut h);
    assert_eq!(our_choices(&h)[0], "move 0");
    assert_eq!(result, RESULT_WON);
}

#[test]
fn a_story_battle_lost_ends_as_lost() {
    // the rival / Cheren battles: the game's own closing decides what a loss means (a story
    // battle you may lose carries on, the script reads the result): the host only says lost
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let mut game =
        Game::new(vec![patrat(0, 3), patrat(1, 3)], vec![garchomp(12, 80), garchomp(13, 80)], 2, vec![]);
    let (result, mons) = game.run(&mut h);
    assert_eq!(result, RESULT_LOST, "{}", h.take_log().join("\n"));
    assert!(mons.iter().all(|m| m.hp == 0));
}

// --- Engine 14: Pick four (docs/BATTLE_ENGINE.md "Engine 14: Pick four") -----------------------

/// Our six for the Pick four battles: two strong ones first, four weak ones.
fn six() -> Vec<GameMon> {
    vec![garchomp(0, 100), garchomp(1, 100), tepig(2, 20), cottonee(3, 20), patrat(4, 5), snivy(5, 5)]
}

/// Leader Cheren (trainer 156: a Leader in the AI table) with `foes` against `ours`.
fn pick_four_battle(
    ours: Vec<GameMon>,
    foes: Vec<GameMon>,
    picks: Option<&[usize]>,
) -> (Host<'static>, Game, u32, Vec<EndMon>) {
    // Rust note: `Box::leak` gives a value that lives for the rest of the program ('static), so
    // the host can borrow the engine past this function (fine in a test).
    let engine: &'static Engine = Box::leak(Box::new(Engine::load_default().unwrap()));
    let data: &'static HostData = Box::leak(Box::new(HostData::new(engine).unwrap()));
    let mut h = host(engine, data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(156), false);
    assert!(h.pick_four(), "Cheren picks four");
    let mut game = Game::new(ours, foes, 2, vec![]);
    if let Some(picks) = picks {
        // the glue shows the team preview screen: the host waits for the player's picks
        h.set_preview_wait(true);
        assert!(h.wants_mons(), "the parties are read at the first wait");
        for _ in 0..3 {
            assert_eq!(h.step(&game.snapshot()), None, "waiting for the player's picks");
        }
        let preview = h.team_preview().expect("a team preview");
        assert!(preview.waiting && preview.pick == 4);
        assert_eq!(preview.ours.len(), 6);
        assert_eq!(preview.theirs.len(), 6);
        assert_eq!(preview.ours[0].species, 445);
        assert!(preview.theirs.iter().all(|m| m.item == 0 && m.max_hp == 0), "the foe's details stay hidden");
        assert!(h.set_team_preview(&[0, 0, 1, 2]).is_err(), "each Pokémon only once");
        assert!(h.set_team_preview(&[0, 1]).is_err(), "four of six");
        h.set_team_preview(picks).unwrap();
    }
    let (result, mons) = game.run(&mut h);
    (h, game, result, mons)
}

#[test]
fn a_pick_four_battle_brings_the_first_four_without_a_screen() {
    let foes = (12..18).map(|id| patrat(id, 5)).collect();
    let (mut h, game, result, mons) = pick_four_battle(six(), foes, None);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    // the arrange came first (nothing to the clients), then command 1
    let Request::Send { cmd, data, .. } = &h.sent[0] else { panic!() };
    assert_eq!(*cmd, ARRANGE_CMD);
    assert_eq!(&data[0..7], &[4, 0, 1, 2, 3, 4, 5], "ours: the first four, then the rest");
    assert_eq!(data[8], 4, "the foe shows four: {data:?}");
    assert_eq!(game.commands[0], ACMD_SETUP);
    assert_eq!(game.arranged.len(), 1);
    assert!(log.contains("no team preview screen: the first 4"), "{log}");
    assert!(log.contains("foe AI (Leader): team "), "the foe's AI picked: {log}");
    // only the four picked come back; the two that sat out are untouched
    let ids: Vec<u8> = mons.iter().map(|m| m.id).collect();
    assert!(ids.iter().all(|&id| id < 4), "{ids:?}");
    for id in [4, 5] {
        let m = game.mons[0].iter().find(|m| m.id == id).unwrap();
        assert_eq!(m.hp, m.max_hp, "Pokémon {id} sat out");
    }
}

#[test]
fn the_team_preview_screen_picks_the_four_and_the_leads() {
    let foes = (12..18).map(|id| patrat(id, 5)).collect();
    let (h, game, result, mons) = pick_four_battle(six(), foes, Some(&[1, 3, 0, 4]));
    assert_eq!(result, RESULT_WON);
    let Request::Send { cmd: ARRANGE_CMD, data, .. } = &h.sent[0] else { panic!("{:?}", h.sent[0]) };
    assert_eq!(&data[0..7], &[4, 1, 3, 0, 4, 2, 5], "picked first, leads first, then the rest");
    // the game sent out its party's first two = the first picked; the opening places them
    let Request::Send { cmd: 8, data: opening, .. } = &h.sent[2] else {
        panic!("the opening: {:?}", h.sent[2])
    };
    let switch_ins: Vec<Vec<u32>> = scq::decode(opening)
        .unwrap()
        .into_iter()
        .filter(|c| c.0 == SWITCH_IN)
        .map(|c| c.1[..3].to_vec())
        .collect();
    assert_eq!(&switch_ins[..2], &[vec![0, 0, 0], vec![0, 1, 1]]);
    assert_eq!(game.mons[0][0].id, 1, "the relay put the first pick in front");
    let mut ids: Vec<u8> = mons.iter().map(|m| m.id).collect();
    ids.sort();
    assert_eq!(ids, vec![0, 1, 3, 4], "only the picked ones come back");
    let sat_out = game.mons[0].iter().find(|m| m.id == 5).unwrap();
    assert_eq!((sat_out.hp, sat_out.level), (sat_out.max_hp, 5), "Snivy sat out");
    assert!(h.team_preview().is_none(), "the preview is over");
}

/// Playwright, 2026-12-24: "make her always lead with Pachirisu". Against six Ground types nothing
/// Electric does well, and she'd leave Pachirisu home (engine/core/tests/pick_four.rs), and
/// Ampharos, her Mega ("every Leader should always bring their Mega", 2026-12-25).
#[test]
fn elesa_leads_with_pachirisu_and_brings_her_mega_against_an_all_ground_team() {
    const ELESA: u32 = 153;
    use duo_engine::ai::{Level, PickRules};
    const AMPHAROSITE: u16 = 655;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    // Sandile, Drilbur, Palpitoad, Rhyhorn, Cubone, Gligar: (species, HP, ability, moves)
    let ground: [(u16, u32, u16, [u16; 2]); 6] = [
        (551, 50, 153, [523, 44]),
        (529, 60, 146, [91, 232]),
        (536, 75, 33, [341, 61]),
        (111, 80, 69, [523, 23]),
        (104, 50, 69, [523, 29]),
        (207, 65, 8, [98, 282]),
    ];
    // Her six as the game has them (src/vgc/teams.json), Pachirisu first
    let hers: [(u16, u32, u8, u16, [u16; 4]); 6] = [
        (417, 60, 34, 10, [266, 85, 609, PROTECT]),
        (181, 90, 36, 9, [486, 178, 109, PROTECT]),
        (523, 75, 34, 31, [351, 488, 23, PROTECT]),
        (587, 55, 34, 9, [270, 332, 609, PROTECT]),
        (350, 95, 34, 56, [352, 574, 213, PROTECT]),
        (407, 60, 34, 38, [72, 73, 78, PROTECT]),
    ];
    for seed in 1..=5 {
        let mut setup = HostSetup::new(SETUP_TRAINER, RULE_DOUBLE, CLIENTS_TWO);
        setup.seed = Some(seed);
        let mut h = Host::new(&engine, &data, setup).unwrap();
        h.set_take_items(true);
        h.set_foe(Some(ELESA), false);
        assert!(h.pick_four(), "Elesa picks four");
        // what she has to do stays, whatever level her AI plays at
        h.set_ai_level(Some(Level::Gym));
        assert_eq!(h.ai_config().pick, PickRules { leads_with: Some(0), brings_mega: true });
        h.set_ai_level(None);
        let ours = ground.iter().zip(0..).map(|(&(n, hp, ab, m), id)| mon(id, n, hp, 36, ab, &m)).collect();
        let mut foes: Vec<GameMon> =
            hers.iter().zip(12..).map(|(&(n, hp, lv, ab, m), id)| mon(id, n, hp, lv, ab, &m)).collect();
        foes[1].item = AMPHAROSITE;
        let mut game = Game::new(ours, foes, 2, vec![]);
        // to the first turn: her pick is made before anything is on the field
        while !h.choices.iter().any(|c| c.starts_with("foe: team")) {
            assert!(game.step_once(&mut h).is_none(), "the battle ended without a pick");
        }
        let pick = h.choices.iter().find(|c| c.starts_with("foe: team")).unwrap();
        assert!(pick.starts_with("foe: team 0 "), "Pachirisu leads: {pick}");
        assert!(pick.split(' ').skip(2).any(|slot| slot == "1"), "Ampharos, her Mega, comes: {pick}");
    }
}

#[test]
fn with_four_or_fewer_you_bring_them_all() {
    // we have three: no screen for us (we bring all three); the foe still picks four of six
    let foes = (12..18).map(|id| patrat(id, 5)).collect();
    let (h, _, result, _) =
        pick_four_battle(vec![garchomp(0, 100), garchomp(1, 100), tepig(2, 20)], foes, None);
    assert_eq!(result, RESULT_WON);
    let Request::Send { cmd: ARRANGE_CMD, data, .. } = &h.sent[0] else { panic!() };
    assert_eq!(&data[0..4], &[3, 0, 1, 2]);
    assert_eq!(data[8], 4);
    // nobody above four: no preview, no arrange
    let foes = (12..16).map(|id| patrat(id, 5)).collect();
    let (mut h2, _, result, _) = pick_four_battle(vec![garchomp(0, 100), garchomp(1, 100)], foes, None);
    assert_eq!(result, RESULT_WON);
    assert!(h2.sent.iter().all(|r| !matches!(r, Request::Send { cmd: ARRANGE_CMD, .. })));
    assert!(h2.take_log().iter().any(|l| l.contains("nobody has more than four")));
}

// --- Eggs and fainted Pokémon: only those that can battle are picked ---------------------------

fn egg(id: u8) -> GameMon {
    GameMon { egg: true, ..tepig(id, 1) }
}

fn fainted(m: GameMon) -> GameMon {
    GameMon { hp: 0, ..m }
}

/// Cheren's battle with `ours`, stopped at the team preview.
fn at_the_preview(ours: Vec<GameMon>) -> (Host<'static>, Game) {
    let engine: &'static Engine = Box::leak(Box::new(Engine::load_default().unwrap()));
    let data: &'static HostData = Box::leak(Box::new(HostData::new(engine).unwrap()));
    let mut h = host(engine, data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(156), false);
    h.set_preview_wait(true);
    let game = Game::new(ours, (12..18).map(|id| patrat(id, 5)).collect(), 2, vec![]);
    for _ in 0..3 {
        assert_eq!(h.step(&game.snapshot()), None, "waiting for the player's picks");
    }
    (h, game)
}

#[test]
fn an_egg_is_not_picked_and_keeps_its_secret() {
    let ours = vec![garchomp(0, 100), garchomp(1, 100), tepig(2, 20), cottonee(3, 20), patrat(4, 5), egg(5)];
    let (mut h, mut game) = at_the_preview(ours);
    let preview = h.team_preview().unwrap();
    assert_eq!(preview.pick, 4);
    let secret = duo_engine_host::host::PreviewMon { egg: true, ..Default::default() };
    assert_eq!(preview.ours[5], secret, "nothing but that it's an Egg");
    let refused = h.set_team_preview(&[0, 1, 2, 5]).unwrap_err().to_string();
    assert!(refused.contains("Egg"), "{refused}");
    h.set_team_preview(&[4, 0, 1, 2]).unwrap();
    let (result, mons) = game.run(&mut h);
    assert_eq!(result, RESULT_WON, "{}", h.take_log().join("\n"));
    assert_eq!(&game.arranged[0][..7], &[4, 4, 0, 1, 2, 3, 5]);
    assert!(mons.iter().all(|m| m.id != 5));
}

#[test]
fn with_fewer_than_four_that_can_battle_the_player_picks_those() {
    let ours = vec![
        garchomp(0, 100),
        fainted(tepig(1, 20)),
        garchomp(2, 100),
        fainted(cottonee(3, 20)),
        fainted(patrat(4, 5)),
        egg(5),
    ];
    let (mut h, mut game) = at_the_preview(ours);
    assert_eq!(h.team_preview().unwrap().pick, 2);
    let refused = h.set_team_preview(&[0, 1]).unwrap_err().to_string();
    assert!(refused.contains("fainted"), "{refused}");
    h.set_team_preview(&[2, 0]).unwrap();
    let (result, _) = game.run(&mut h);
    assert_eq!(result, RESULT_WON, "{}", h.take_log().join("\n"));
    // the game still gets four: the picks, then fainted ones; the Egg stays home
    assert_eq!(&game.arranged[0][..7], &[4, 2, 0, 1, 3, 4, 5]);
}

#[test]
fn without_a_screen_those_that_can_battle_come_first() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(156), false);
    let ours =
        vec![egg(0), fainted(tepig(1, 20)), garchomp(2, 100), garchomp(3, 100), tepig(4, 20), patrat(5, 5)];
    let mut game = Game::new(ours, (12..18).map(|id| patrat(id, 5)).collect(), 2, vec![]);
    game.run(&mut h);
    assert_eq!(&game.arranged[0][..5], &[4, 2, 3, 4, 5]);
}

#[test]
fn a_player_with_only_an_egg_left_has_lost() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let mut game = Game::new(
        vec![patrat(0, 3), patrat(1, 3), egg(2)],
        vec![garchomp(12, 80), garchomp(13, 80)],
        2,
        vec![],
    );
    let (result, mons) = game.run(&mut h);
    assert_eq!(result, RESULT_LOST, "{}", h.take_log().join("\n"));
    assert!(mons.iter().all(|m| m.id != 2), "nothing is written to the Egg");
}

/// The game would wait for ever for a Pokémon nobody can send: with only an Egg on the bench it is
/// never asked for one.
#[test]
fn nobody_is_asked_for_when_only_an_egg_is_left() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    // alone on the field: the battle ends
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_SINGLE);
    let mut game = Game::new(vec![patrat(0, 3), egg(1)], vec![garchomp(12, 80)], 1, vec![]);
    let (result, _) = game.run(&mut h);
    assert_eq!(result, RESULT_LOST, "{}", h.take_log().join("\n"));
    assert_eq!(game.replace_asked, [0u8; 0]);
    // beside another: the battle goes on without the one that fainted
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let ours = vec![GameMon { hp: 1, ..tepig(0, 5) }, garchomp(1, 100), egg(2)];
    let mut game = Game::new(ours, vec![garchomp(12, 50), garchomp(13, 50)], 2, vec![]);
    let (_, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert!(mons.iter().any(|m| m.id == 0 && m.hp == 0), "Tepig fainted: {mons:?}\n{log}");
    assert_eq!(game.replace_asked, [0u8; 0], "{log}");
}

#[test]
fn a_revive_does_nothing_to_an_egg() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, 0);
    let mut game = Game::new(
        vec![garchomp(0, 60), egg(1)],
        vec![garchomp(12, 60)],
        1,
        vec![vec![Act::Item(REVIVE, 1, 0)]],
    );
    game.run(&mut h);
    let log = h.take_log().join("\n");
    assert!(log.contains("on an Egg"), "{log}");
    assert!(game.taken.is_empty(), "the Revive stays in the Bag: {:?}", game.taken);
}

// --- The new-game settings (docs/BATTLE_ENGINE.md "New-game settings") -------------------------

/// Leader Cheren (156) with six Herdier (507: his first hand-set affixes, Champion) against our
/// six, the relay saying `affixes_off` / `pick_four_off`; the log afterwards.
fn cheren_with_settings(affixes_off: bool, pick_four_off: bool) -> (Host<'static>, Game, u32, String) {
    let engine: &'static Engine = Box::leak(Box::new(Engine::load_default().unwrap()));
    let data: &'static HostData = Box::leak(Box::new(HostData::new(engine).unwrap()));
    let mut h = host(engine, data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(156), false);
    let foes = (12..18).map(|id| mon(id, 507, 45, 5, 50, &[TACKLE])).collect();
    let mut game = Game::new(six(), foes, 2, vec![]);
    game.affixes_off = affixes_off;
    game.pick_four_off = pick_four_off;
    let (result, _) = game.run(&mut h);
    let log = h.take_log().join("\n");
    (h, game, result, log)
}

#[test]
fn with_everything_on_cheren_picks_four_and_his_herdier_has_affixes() {
    let (h, _, result, log) = cheren_with_settings(false, false);
    assert_eq!(result, RESULT_WON, "{log}");
    assert!(h.sent.iter().any(|r| matches!(r, Request::Send { cmd: ARRANGE_CMD, .. })), "Pick four arranged");
    assert!(log.contains("affixes: foe 507 rarity 3"), "{log}");
    assert!(!log.contains("new-game settings"), "{log}");
}

#[test]
fn the_new_game_settings_turn_pick_four_and_affixes_off() {
    let (h, game, result, log) = cheren_with_settings(true, true);
    assert_eq!(result, RESULT_WON, "{log}");
    // Pick four off: no arrange, no preview, the whole team (every foe Pokémon fought)
    assert!(h.sent.iter().all(|r| !matches!(r, Request::Send { cmd: ARRANGE_CMD, .. })), "{log}");
    assert!(game.arranged.is_empty());
    assert!(h.team_preview().is_none());
    assert!(log.contains("new-game settings: Pick four off"), "{log}");
    // affixes off: nobody battles with any, nothing is shown
    assert!(log.contains("new-game settings: affixes and rarity off"), "{log}");
    assert!(!log.contains("affixes: foe"), "{log}");
    assert!(h.affix_view().is_empty());
}

#[test]
fn a_forced_pick_four_wins_over_the_setting() {
    // tests and tools that force Pick four on keep it (the setting only fills in the table's say)
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(156), false);
    h.set_pick_four(Some(true));
    let foes = (12..18).map(|id| patrat(id, 5)).collect();
    let mut game = Game::new(six(), foes, 2, vec![]);
    game.pick_four_off = true;
    let (result, _) = game.run(&mut h);
    assert_eq!(result, RESULT_WON);
    assert!(h.sent.iter().any(|r| matches!(r, Request::Send { cmd: ARRANGE_CMD, .. })));
}

#[test]
fn only_leaders_pick_four() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(171), false); // an Aspertia Gym trainer
    assert!(!h.pick_four());
    h.set_foe(Some(171), true); // Challenge Mode: plays like a Leader, but doesn't pick four
    assert!(!h.pick_four());
    h.set_foe(Some(764), false); // Cheren in Challenge Mode's trainer file
    assert!(h.pick_four());
    h.set_pick_four(Some(false));
    assert!(!h.pick_four());
    let mut wild = host(&engine, &data, SETUP_WILD, RULE_DOUBLE);
    wild.set_pick_four(Some(true));
    assert!(!wild.pick_four(), "never in a wild battle");
}

/// Pocket piece 7 (Playwright, 2026-12-10): the new-game setting "level cap off" (the relay's
/// `levelCap` bit 10) lifts the trainers' EV ceiling too: trainer 164, met at 0 badges, carries
/// full EVs. Croagunk (Attack = Sp. Atk 61: Attack first) gets 252 Attack, 252 Speed, 6 Defense.
#[test]
fn the_level_cap_off_gives_trainers_full_evs() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(SETUP_TRAINER, RULE_DOUBLE, CLIENTS_TWO);
    setup.seed = Some(0xE12);
    let mut h = Host::new(&engine, &data, setup).unwrap();
    h.set_foe(Some(164), false);
    let plan = vec![vec![Act::Fight(0, 1), Act::Fight(0, 1)]; 8];
    let croagunk = mon(12, 453, 48, 25, 107, &[252, 398, 185, PROTECT]);
    let yamask = mon(13, 562, 38, 25, 152, &[433, 261, 101, PROTECT]);
    let mut game = Game::new(vec![tepig(0, 30), cottonee(1, 30)], vec![croagunk, yamask], 2, plan);
    game.level_cap = 100;
    game.level_cap_off = true;
    game.badges = Some(0);
    game.run(&mut h);
    let value = h.record().expect("a record");
    let record: duo_engine::record::Record = serde_json::from_value(value).unwrap();
    let foe = serde_json::to_value(&record.setup.sides[1][0].team).unwrap();
    let evs = &foe["members"][0]["evs"];
    assert_eq!(
        [&evs["hp"], &evs["atk"], &evs["def"], &evs["spa"], &evs["spd"], &evs["spe"]]
            .map(serde_json::Value::as_u64),
        [Some(0), Some(252), Some(6), Some(0), Some(0), Some(252)],
        "{foe}"
    );
}

/// A dungeon trainer stands at the player's level cap, the last Pokémon one over it: the lowest
/// level says how many badges the player has. Hiker Bram (433) at 41 and 42 = the cap of four
/// badges, so the EVs of four; the 42 alone would be five.
#[test]
fn a_dungeon_trainers_evs_are_those_of_the_cap_it_stands_at() {
    use duo_engine_host::ev_ceiling::for_trainer;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(SETUP_TRAINER, RULE_DOUBLE, CLIENTS_TWO);
    setup.seed = Some(0xE12);
    let mut h = Host::new(&engine, &data, setup).unwrap();
    h.set_foe(Some(433), false);
    let plan = vec![vec![Act::Fight(0, 1), Act::Fight(0, 1)]; 8];
    let conkeldurr = mon(12, 534, 149, 41, 62, &[359, 183, 157, PROTECT]);
    let hariyama = mon(13, 297, 185, 42, 47, &[252, 370, 157, PROTECT]);
    let mut game = Game::new(vec![tepig(0, 60), cottonee(1, 60)], vec![conkeldurr, hariyama], 2, plan);
    game.level_cap = 41;
    game.badges = Some(4);
    game.run(&mut h);
    let value = h.record().expect("a record");
    let record: duo_engine::record::Record = serde_json::from_value(value).unwrap();
    let foe = serde_json::to_value(&record.setup.sides[1][0].team).unwrap();
    let four = u64::from(for_trainer(4, false));
    assert!(four < u64::from(for_trainer(5, false)));
    for member in 0..2 {
        assert_eq!(foe["members"][member]["evs"]["atk"].as_u64(), Some(four), "{foe}");
    }
}

/// Engine 11: a battle through the host is recorded (setup, seed, every choice incl. the Foe
/// AI's, the log), kept in the recorder, and replays line for line from the record alone.
#[test]
fn a_hosted_battle_is_recorded_and_replays_exactly() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(SETUP_TRAINER, RULE_DOUBLE, CLIENTS_TWO);
    setup.seed = Some(0xE11);
    let mut h = Host::new(&engine, &data, setup).unwrap();
    h.set_take_items(true);
    h.set_foe(Some(164), false);
    use Act::*;
    let plan = vec![
        vec![Fight(1, 6), Fight(0, 6)],
        vec![Fight(2, 3), Fight(3, 3)],
        vec![Fight(3, 0), Fight(0, 6)],
        vec![Fight(0, 3), Fight(0, 6)],
    ];
    let croagunk = mon(12, 453, 48, 25, 107, &[252, 398, 185, PROTECT]);
    let yamask = mon(13, 562, 38, 25, 152, &[433, 261, 101, PROTECT]);
    let mut game = Game::new(vec![tepig(0, 30), cottonee(1, 30)], vec![croagunk, yamask], 2, plan);
    game.run(&mut h);
    assert!(!h.wants_view(), "no view wanted once the battle is over");

    let value = h.record().expect("a record");
    if let Ok(path) = std::env::var("DUO_E11_SAVE") {
        // (a sample record for tools/debug/battle_log.py's checks)
        std::fs::write(path, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    }
    assert_eq!(value["meta"]["kind"], "host");
    assert_eq!(value["meta"]["foe_trainer"], 164);
    assert!(value["meta"]["notes"].as_array().is_some_and(|n| !n.is_empty()));
    let record: duo_engine::record::Record = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(record.setup.seed, Some(0xE11));
    // Pocket piece 7: trainer 164 (Route 20) is met with 0 badges, and trainers are one step
    // behind the player, so its Pokémon carry no EVs
    let foe = serde_json::to_value(&record.setup.sides[1][0].team).unwrap();
    let evs = &foe["members"][0]["evs"];
    assert_eq!(
        [&evs["hp"], &evs["atk"], &evs["def"], &evs["spa"], &evs["spd"], &evs["spe"]]
            .map(serde_json::Value::as_u64),
        [Some(0), Some(0), Some(0), Some(0), Some(0), Some(0)],
        "{foe}"
    );
    assert!(record.ended);
    assert!(record.choices.iter().any(|c| c.player == "foe"), "the Foe AI's choices are recorded");
    let replay = engine.replay(&record).unwrap();
    assert!(replay.same, "{:?}", replay.divergence);

    // the recorder has it while the host lives, and keeps it after. The recorder is one for the
    // whole test program, and under plain `cargo test` the other tests in this file run battles
    // in the same process at the same time (their hosts live, finish, and fill the ring), so
    // only our own record is looked for: never how many there are in all.
    let seeded = |v: &serde_json::Value| v["setup"]["seed"] == 0xE11;
    assert!(duo_engine_host::recorder::all().iter().any(seeded));
    drop(h);
    let dir = std::env::temp_dir().join(format!("duo-e11-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let files = duo_engine_host::recorder::save(&dir).unwrap();
    assert!(!files.is_empty());
    let ours = files.iter().filter(|f| {
        let text = std::fs::read_to_string(f).unwrap();
        seeded(&serde_json::from_str::<serde_json::Value>(&text).unwrap())
    });
    assert_eq!(ours.count(), 1, "our finished battle is saved once");
    std::fs::remove_dir_all(&dir).ok();
}

/// Engine 11: the game's view of the field is taken once per turn, at the choice.
#[test]
fn the_games_view_is_noted_once_a_turn() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let patrat = mon(12, 504, 45, 30, 50, &[TACKLE]);
    let mut game = Game::new(vec![tepig(0, 30)], vec![patrat], 1, vec![vec![Act::Fight(0, 1)]; 30]);
    // step until the host waits for our first choice
    for _ in 0..50 {
        if h.wants_view() {
            break;
        }
        game.step_once(&mut h);
    }
    assert!(h.wants_view());
    h.note_view(&[[0, 0, 498, 90, 100], [1, 0, 504, 80, 80]]);
    assert!(!h.wants_view(), "once a turn");
    let v = h.record().unwrap();
    let views = v["meta"]["views"].as_array().unwrap();
    assert_eq!(views.len(), 1);
    assert_eq!(views[0]["mons"][0]["player"], "me");
    assert_eq!(views[0]["mons"][1]["player"], "foe");
    assert_eq!(views[0]["mons"][0]["hp"], 90);
}

// --- Engine 12: every player battle on the engine (docs/BATTLE_ENGINE.md "Engine 12") ---------

/// Cheren's Pick four battle, but one of our six is a species the engine doesn't know: the host
/// refuses the team at the team preview, before command 1. `fallback` = the developer switch.
fn refused_at_the_preview(fallback: bool) -> (Option<Request>, Vec<String>, Host<'static>, Game) {
    let engine: &'static Engine = Box::leak(Box::new(Engine::load_default().unwrap()));
    let data: &'static HostData = Box::leak(Box::new(HostData::new(engine).unwrap()));
    let mut h = host(engine, data, SETUP_TRAINER, RULE_DOUBLE);
    h.set_foe(Some(156), false);
    h.set_fallback(fallback);
    let mut ours = six();
    ours[5] = mon(5, 9999, 50, 5, 0, &[TACKLE]); // no such Pokémon
    let foes =
        vec![patrat(6, 10), patrat(7, 10), patrat(8, 10), patrat(9, 10), patrat(10, 10), patrat(11, 10)];
    let game = Game::new(ours, foes, 2, vec![]);
    let request = h.step(&game.snapshot());
    assert!(h.finished(), "the host gave up");
    let log = h.take_log();
    (request, log, h, game)
}

#[test]
fn a_give_up_before_command_1_ends_as_ran_away() {
    // players (the default): no Game rules battle, the battle just ends as ran away
    let (request, log, mut h, mut game) = refused_at_the_preview(false);
    // the set-up first (the game's closing sequence needs clients that loaded the battle) …
    let Some(Request::Send { cmd: 1, .. }) = request else {
        panic!("the set-up first, not {request:?}\n{}", log.join("\n"))
    };
    assert_eq!(h.step(&game.snapshot()), None, "one request per wait");
    game.play(1, &[]);
    // … then the end at the next wait
    let request = h.step(&game.snapshot());
    let Some(Request::End { result, flags, mons, rewards, .. }) = request else {
        panic!("an end request, not {request:?}\n{}", log.join("\n"))
    };
    assert_eq!(h.step(&game.snapshot()), None, "nothing after the end");
    assert_eq!(result, RESULT_RAN);
    assert_eq!(flags, END_COPY_CLIENTS, "the Pokémon stay as they were");
    assert!(mons.is_empty() && rewards.is_empty(), "nothing changes and nothing is earned");
    assert!(log.iter().any(|l| l.contains("gave up before command 1")), "{}", log.join("\n"));

    // the developer switch (IRON_ENGINE_FALLBACK=1): the game's own code takes it, as before
    let (request, log, _, _) = refused_at_the_preview(true);
    assert!(matches!(request, Some(Request::Detach { .. })), "{request:?}\n{}", log.join("\n"));
}

#[test]
fn a_test_give_up_at_the_first_wait_ends_as_ran_away() {
    // IRON_ENGINE_TEST_GIVEUP=1 in the emulator: what the game shows when the host refuses
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    h.give_up_at_next_wait("a test");
    let mut game = Game::new(vec![tepig(0, 5)], vec![patrat(12, 3)], 1, vec![]);
    assert!(matches!(h.step(&game.snapshot()), Some(Request::Send { cmd: 1, .. })), "the set-up first");
    assert!(h.finished());
    game.play(1, &[]);
    assert!(matches!(h.step(&game.snapshot()), Some(Request::End { result: RESULT_RAN, .. })));
    assert_eq!(h.step(&game.snapshot()), None, "nothing more after the end");
}

/// Our set message `loot_drop`'s number (src/text/battle.json).
fn loot_line() -> u32 {
    let v: serde_json::Value = serde_json::from_str(include_str!("../../../src/text/battle.json")).unwrap();
    v["set"]["loot_drop"]["line"].as_u64().unwrap() as u32
}

/// The items of these (item, count) lines, one entry each, without the affix items, the EXP
/// candies and the valuables: tables of their own (tests/currency_drops.rs).
fn place_loot(lines: &[(u16, u32)]) -> Vec<u16> {
    let all = lines.iter().flat_map(|&(i, n)| std::iter::repeat_n(i, n as usize));
    all.filter(|&i| duo_engine::currency::job_of(i).is_none() && !drops_anywhere(i)).collect()
}

/// An EXP candy, or a valuable (src/valuable_drops.json: a wild double drops them in any place).
fn drops_anywhere(item: u16) -> bool {
    let v: serde_json::Value =
        serde_json::from_str(include_str!("../../../src/valuable_drops.json")).unwrap();
    let names = duo_engine::names::Names::builtin().unwrap();
    let valuable = |i: &serde_json::Value| names.items.id(i["item"].as_str().unwrap()) == Some(item);
    duo_engine_host::exp_candies::exp_of(item).is_some()
        || v["items"].as_array().unwrap().iter().any(valuable)
}

/// A wild double against two weak Patrat, at `zone`: (the game, the drop messages shown).
fn dungeon_battle(zone: Option<u16>) -> (Game, Vec<Command>, Vec<String>) {
    let (game, drops, log, _) = dungeon_battle_in(zone, None);
    (game, drops, log)
}

/// A dungeon battle's outcome: the game, the drops asked of the relay, the drop messages shown,
/// and the drops handed to the run (item, count).
type DungeonBattle = (Game, Vec<Command>, Vec<String>, Vec<(u16, u32)>);

/// [`dungeon_battle`] with a run on (`run`: its dungeon): also the drops handed to the run.
fn dungeon_battle_in(zone: Option<u16>, run: Option<u16>) -> DungeonBattle {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_DOUBLE);
    h.set_run(run.map(|dungeon| duo_engine_host::runs::RunOn {
        dungeon,
        roll: Default::default(),
        own: true,
    }));
    let foes = vec![patrat(12, 3), patrat(13, 3)];
    let plan = vec![vec![Act::Fight(2, 1), Act::Fight(0, 3)]; 6];
    let mut game = Game::new(vec![tepig(0, 60), cottonee(1, 60)], foes, 2, plan);
    game.zone = zone;
    let (result, _) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_WON, "{}", log.join("\n"));
    let says_loot = |c: &Command| {
        c.0 == SET_MESSAGE && c.1.first() == Some(&loot_line()) && !drops_anywhere(c.1[2] as u16)
    };
    let drops = shown(&h).into_iter().filter(says_loot).collect();
    let held = h.take_run_finds().iter().map(|f| (f.item, f.count)).collect();
    (game, drops, log, held)
}

#[test]
fn a_dungeons_wild_pokemon_drop_loot_into_the_bag() {
    // Floccesy Woods (zone 220, src/areas/forest.json): its rarity odds and its loot table
    let (game, drops, log) = dungeon_battle(Some(220));
    assert!(log.iter().any(|l| l.contains("dungeon: Floccesy Woods")), "{}", log.join("\n"));
    let names = duo_engine::names::Names::builtin().unwrap();
    let table: Vec<u16> = duo_engine_host::dungeons::for_zone(220)
        .unwrap()
        .loot
        .as_ref()
        .unwrap()
        .items
        .iter()
        .map(|i| names.items.id(&i.item).unwrap())
        .collect();
    // every message names a fainted foe and an item of the table; the bag gets exactly those
    let mut said: Vec<u16> = drops.iter().map(|c| c.1[2] as u16).collect();
    assert!(drops.iter().all(|c| c.1[1] == 12 || c.1[1] == 13), "{drops:?}");
    assert!(said.iter().all(|i| table.contains(i)), "{said:?}");
    let mut given = place_loot(&game.given);
    said.sort_unstable();
    given.sort_unstable();
    assert_eq!(said, given, "{}", log.join("\n"));
    assert!(!given.is_empty(), "seed 7 drops something here: {}", log.join("\n"));
}

#[test]
fn a_runs_drops_are_handed_to_the_run_not_put_in_the_bag() {
    // Duotone's docs/DUNGEON_REVAMP.md seam 3, "Built: run-loot": the same battle with Floccesy
    // Woods' run on (dungeon 1, before its roll: an empty roll) says the same drops, but none
    // goes to the Bag: the glue carries them to the game
    let (_, plain, _) = dungeon_battle(Some(220));
    let (game, drops, log, held) = dungeon_battle_in(Some(220), Some(1));
    assert_eq!(drops, plain, "the same drops, said the same way");
    assert!(game.given.is_empty(), "nothing into the Bag: {:?}", game.given);
    let mut said: Vec<u16> = drops.iter().map(|c| c.1[2] as u16).collect();
    let mut kept = place_loot(&held);
    said.sort_unstable();
    kept.sort_unstable();
    assert_eq!(said, kept, "{}", log.join("\n"));
    let whose = |l: &String| l.contains("held for the run") || l.contains("the player's at once");
    assert!(log.iter().any(whose), "{}", log.join("\n"));
    // another dungeon's run (the Rift Grotto's) doesn't hold the woods' drops
    let (game, _, _, held) = dungeon_battle_in(Some(220), Some(2));
    assert!(held.is_empty() && !place_loot(&game.given).is_empty(), "not the run's battle: to the Bag");
}

#[test]
fn no_loot_outside_a_dungeon_or_from_an_older_relay() {
    for zone in [Some(128), None] {
        let (game, drops, _) = dungeon_battle(zone);
        assert!(drops.is_empty() && place_loot(&game.given).is_empty(), "zone {zone:?}");
    }
}

/// A wild Patrat (ID 12) met at `zone` (strong or not) with the relay's party tier and the
/// battle seed `seed`, run from: (the rarity the host rolled for it, the host's log).
fn wild_roll(
    engine: &Engine,
    data: &HostData,
    zone: Option<u16>,
    strong: bool,
    tier: Option<Tier>,
    seed: u64,
) -> (u8, Vec<String>) {
    let mut setup = HostSetup::new(SETUP_WILD, RULE_SINGLE, CLIENTS_TWO);
    setup.seed = Some(seed);
    let mut h = Host::new(engine, data, setup).unwrap();
    h.set_take_items(true);
    let patrat = mon(12, 504, 45, 3, 50, &[TACKLE]);
    let mut game = Game::new(vec![tepig(0, 30)], vec![patrat], 1, vec![vec![Act::Run]; 5]);
    game.zone = zone;
    game.strong_wild = strong;
    game.party_tier = tier;
    let (result, _) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_RAN, "{}", log.join("\n"));
    let rarity = log
        .iter()
        .find_map(|l| l.strip_prefix("affixes: foe 504 rarity "))
        .map_or(0, |r| r[..1].parse().unwrap());
    (rarity, log)
}

#[test]
fn the_party_tier_picks_the_wild_odds_row() {
    // docs/PARTY_TIER.md: the relay's partyTier (v6) chooses the row of src/party_tier.json for
    // where the battle is (Route 19, zone 128; Floccesy Woods, 220) and strong or not
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let pid = 0x0102_0304u64 + 12;
    for (zone, strong, row, words) in [
        (Some(128), false, Row::Route, "route odds"),
        (Some(220), false, Row::Dungeon, "dungeon odds"),
        (Some(220), true, Row::Strong, "strong odds"),
    ] {
        for tier in Tier::ALL {
            let odds = party_tier::odds(row, tier);
            for seed in 1..=4u64 {
                let (rarity, log) = wild_roll(&engine, &data, zone, strong, Some(tier), seed);
                let line = format!("party tier: {} ({words} {})", tier.word(), odds.shown());
                assert!(log.contains(&line), "{line}\n{}", log.join("\n"));
                // the roll is the row's (Normal = the game's type 0: Patrat's one type)
                let want =
                    affixes::roll_with(&normal_type(), seed ^ pid.wrapping_mul(0x9E37_79B9_7F4A_7C15), odds)
                        .rarity;
                assert_eq!(rarity, want, "zone {zone:?} strong {strong} {} seed {seed}", tier.key());
            }
        }
    }
    // and the tier changes what comes: a battle seed whose Patrat is plain with no tier and
    // not plain at Legendary (route odds 85 % plain against 25 %)
    let roll = |seed: u64, tier| {
        let odds = party_tier::odds(Row::Route, tier);
        affixes::roll_with(&normal_type(), seed ^ pid.wrapping_mul(0x9E37_79B9_7F4A_7C15), odds).rarity
    };
    let seed = (1..).find(|&s| roll(s, Tier::None) == 0 && roll(s, Tier::Legendary) != 0).unwrap();
    let none = wild_roll(&engine, &data, Some(128), false, Some(Tier::None), seed).0;
    let legendary = wild_roll(&engine, &data, Some(128), false, Some(Tier::Legendary), seed).0;
    assert_eq!((none, legendary), (0, roll(seed, Tier::Legendary)), "seed {seed}");
}

#[test]
fn an_older_relay_rolls_with_no_party_tier() {
    // a version 5 relay publishes no partyTier: the "none" row, and the log says it wasn't known
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let none = party_tier::odds(Row::Route, Tier::None);
    for seed in 1..=4u64 {
        let (rarity, log) = wild_roll(&engine, &data, Some(128), false, None, seed);
        let line = format!("party tier: none (not known: an older relay) (route odds {})", none.shown());
        assert!(log.contains(&line), "{}", log.join("\n"));
        assert_eq!(rarity, wild_roll(&engine, &data, Some(128), false, Some(Tier::None), seed).0);
    }
}

#[test]
fn a_dungeon_patch_pokemon_battles_with_its_hand_set_and_keeps_it_when_caught() {
    // Floccesy Woods' shaking grass (zone 220, levelCap bit 14): a Spiritomb that the game made
    // with Tackle gets the area file's set (wild.rustling_sets), and a catch keeps it
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let names = duo_engine::names::Names::builtin().unwrap();
    let set = duo_engine_host::dungeons::for_zone(220)
        .unwrap()
        .rustling_set("Spiritomb")
        .expect("Spiritomb's set")
        .clone();
    let spiritomb = || mon(12, 442, 50, 17, 39, &[TACKLE]);
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut game =
        Game::new(vec![tepig(0, 60)], vec![spiritomb()], 1, vec![vec![Act::Item(MASTER_BALL, 0, 0)]]);
    game.zone = Some(220);
    game.strong_wild = true;
    let (result, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    assert!(log.contains("dungeon set: Spiritomb"), "{log}");
    // the write for the emulator: the set's moves with full PP, item, ability, nature, EVs
    let writes = h.take_set_writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    let SetWrite { pid, set: rec, made_room } = &writes[0];
    assert_eq!((*pid, *made_room), (0x0102_0304 + 12, None));
    let ids: Vec<u16> = set.moves.iter().map(|m| names.moves.id(m).unwrap()).collect();
    assert_eq!(rec.moves.iter().map(|m| m.0).collect::<Vec<_>>(), ids);
    assert!(rec.moves.iter().all(|m| m.1 >= 5), "full PP: {rec:?}");
    assert_eq!(rec.item, set.item.as_ref().map(|i| names.items.id(i).unwrap()));
    assert_eq!(rec.ability, set.ability.as_ref().map(|a| names.abilities.id(a).unwrap()));
    assert_eq!(rec.nature, set.nature);
    assert_eq!(rec.evs, Some(set.evs));
    assert_eq!(rec.evs.unwrap()[0], 0, "no HP EVs");
    // the catch: the relay takes the moves from the party data (END_MON_MOVES), the PP and item
    let caught = mons.iter().find(|m| m.id == 12).expect("the caught Pokémon's values");
    assert_eq!(caught.flags, END_MON_HP | END_MON_PP | END_MON_ITEM | END_MON_MOVES, "{caught:?}");
    assert_eq!(caught.item, rec.item.unwrap(), "it still holds its item");
    assert_eq!(&caught.pp[..ids.len()], &rec.moves.iter().map(|m| m.1).collect::<Vec<_>>()[..], "no PP used");
    assert!(h.take_set_writes().is_empty(), "each set is written once");

    // an ordinary step's battle there (no bit 14) and the same Pokémon on a route: no set
    for (zone, strong_wild) in [(Some(220), false), (Some(128), true)] {
        let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
        let mut game =
            Game::new(vec![tepig(0, 60)], vec![spiritomb()], 1, vec![vec![Act::Item(MASTER_BALL, 0, 0)]]);
        game.zone = zone;
        game.strong_wild = strong_wild;
        let (_, mons) = game.run(&mut h);
        assert!(h.take_set_writes().is_empty(), "zone {zone:?} bit 14 {strong_wild}");
        assert_eq!(mons.iter().find(|m| m.id == 12).map(|m| m.flags), Some(END_MON_HP));
    }
}

// --- a dungeon run's No Medicine (X2: docs/DUNGEON_REVAMP.md "Built: run-effects") -------------

/// A wild single in the Rift Grotto (zone 221, dungeon 2) during a run with No Medicine.
fn no_medicine_battle(item: u16) -> (Host<'static>, Game) {
    // (the engine and the host's data live for the whole test run: leaked once, as a test may)
    let engine: &'static Engine = Box::leak(Box::new(Engine::load_default().unwrap()));
    let data: &'static HostData = Box::leak(Box::new(HostData::new(engine).unwrap()));
    let mut h = host(engine, data, SETUP_WILD, RULE_SINGLE);
    let roll = duo_engine::run_effects::Roll {
        slots: vec![duo_engine::run_effects::table().by_key("no_medicine").unwrap().0],
    };
    h.set_run(Some(duo_engine_host::runs::RunOn { dungeon: 2, roll, own: true }));
    let mut lead = tepig(0, 12);
    lead.hp = 10;
    let mut game = Game::new(
        vec![lead],
        vec![mon(12, 504, 45, 20, 50, &[TACKLE])],
        1,
        vec![vec![Act::Item(item, 0, 0)]],
    );
    game.zone = Some(221);
    game.run(&mut h);
    (h, game)
}

#[test]
fn no_medicine_refuses_a_potion_and_lets_a_poke_ball_through() {
    let (mut h, game) = no_medicine_battle(POTION);
    let log = h.take_log().join("\n");
    assert!(log.contains("run: dungeon 2, its effects: No Medicine"), "{log}");
    assert!(log.contains("run: No Medicine refused the Potion"), "{log}");
    assert_eq!(our_choices(&h)[0], "move 0", "the Pokémon uses its first move instead");
    assert!(game.taken.is_empty(), "the Potion stays in the Bag");

    let (mut h, game) = no_medicine_battle(MASTER_BALL);
    let log = h.take_log().join("\n");
    assert!(!log.contains("refused"), "{log}");
    assert_eq!(our_choices(&h)[0], "item masterball,1");
    assert_eq!(game.taken, vec![(MASTER_BALL, 1)]);
}

/// Affix grades (docs/BATTLE_ENGINE.md "Affix grades"): **only a player's EVs make an affix
/// stronger.** Our Tepig and the other side's Patrat both have the Swift at grade 3 and Speed EVs:
/// ours fights with them counted, a wild Pokémon's and a trainer's never.
#[test]
fn only_a_players_evs_count_for_its_affixes() {
    use duo_engine::affixes::{self, Affixes, BattlerId};
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let swift =
        Affixes { rarity: 1, ids: vec![27], grades: vec![3], veteran_type: None, ..Default::default() };
    // (the game's order: HP, Attack, Defense, Speed, Sp. Atk, Sp. Def)
    let trained = |m: GameMon| GameMon { affixes: swift.clone(), evs: [0, 0, 0, 126, 0, 0], ..m };
    for battle_type in [SETUP_WILD, SETUP_TRAINER] {
        let mut h = host(&engine, &data, battle_type, RULE_SINGLE);
        let mut game = Game::new(vec![trained(tepig(0, 30))], vec![trained(patrat(12, 5))], 1, vec![]);
        game.run(&mut h);
        assert_eq!(h.affix_ids("me"), [["affixswiftg3e126"]], "battle type {battle_type}");
        // the panel's view: ours in numbers, the foe's never
        let view = h.affix_view();
        let numbers = |id: u32| &view.iter().find(|m| m.id == id).expect("a Pokémon with affixes").numbers;
        let ours = numbers(0);
        assert_eq!(ours.len(), 1);
        assert_eq!(
            (ours[0].name.clone(), ours[0].split.as_str()),
            (format!("{} III", affixes::table().get(27).unwrap().name), "20% + 2.5% from Speed EVs")
        );
        assert!(view.iter().filter(|m| m.id >= 12).all(|m| m.numbers.is_empty()), "a foe's numbers are said");
        let foe = h.affix_ids("foe");
        assert_eq!(foe.len(), 1);
        for id in &foe[0] {
            assert_eq!(BattlerId::parse(id).map(|id| id.evs), Some(0), "{id}: the foe's EVs counted");
        }
        if battle_type == SETUP_WILD {
            assert_eq!(foe, [["affixswiftg3"]]);
        }
    }

    // a multi battle: the partner the story gives us ("ally") is the game's, as the foes are
    let mut h = host_with(&engine, &data, SETUP_TRAINER, RULE_DOUBLE, CLIENTS_ALLY);
    let clients = vec![
        (vec![trained(tepig(0, 30))], vec![0]),
        (vec![trained(patrat(12, 5)), patrat(13, 5)], vec![1, 3]),
        (vec![trained(tepig(6, 30))], vec![2]),
    ];
    Game::double_of(clients, vec![]).run(&mut h);
    assert_eq!(h.affix_ids("me"), [["affixswiftg3e126"]], "ours in a multi battle");
    let evs_of = |ids: Vec<Vec<String>>| -> Vec<u8> {
        ids.iter().flatten().map(|id| BattlerId::parse(id).expect("an affix's name").evs).collect()
    };
    assert_eq!(h.affix_ids("ally"), [["affixswiftg3"]], "the story partner's EVs counted");
    let said: Vec<u32> = h.affix_view().iter().filter(|m| !m.numbers.is_empty()).map(|m| m.id).collect();
    assert_eq!(said, [0], "numbers only for the player's own: not for the partner the story gives");
    assert!(evs_of(h.affix_ids("foe")).iter().all(|&evs| evs == 0), "the trainer's EVs counted");

    // a facility (the World Tournament): our Pokémon are still ours, its trainer's are the game's
    let mut setup = HostSetup::new(SETUP_FACILITY, RULE_SINGLE, CLIENTS_TWO);
    setup.seed = Some(7);
    let mut h = Host::new(&engine, &data, setup).unwrap();
    h.set_take_items(true);
    h.set_foe(Some(0x800), false);
    let mut game = Game::new(vec![trained(tepig(0, 50))], vec![trained(patrat(12, 50))], 1, vec![]);
    game.version = LEVEL_SYNC_SINCE;
    game.run(&mut h);
    assert_eq!(h.affix_ids("me"), [["affixswiftg3e126"]], "ours in a facility");
    assert_eq!(evs_of(h.affix_ids("foe")), [0], "a facility trainer's EVs counted");
}

/// Our Pidgey's Whirlwind on the first of two foes (ability `ability`), one more on the bench or not:
/// the log and the turn's commands.
fn whirlwind_turn(ability: u16, bench: bool) -> (String, Vec<Command>) {
    const WHIRLWIND: u16 = 18;
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_TRAINER, RULE_DOUBLE);
    let mut foes = vec![mon(12, 700, 95, 15, ability, &[TACKLE]), mon(13, 531, 103, 15, 131, &[TACKLE])];
    if bench {
        foes.push(patrat(14, 15));
    }
    let ours = vec![mon(0, 16, 40, 17, 51, &[WHIRLWIND]), mon(1, 33, 61, 17, 38, &[GROWL])];
    let mut game = Game::new(ours, foes, 2, vec![vec![Act::Fight(0, 1), Act::Fight(0, 6)]]);
    for _ in 0..5 {
        let snap = game.snapshot();
        let Some(Request::Send { cmd, data, .. }) = h.step(&snap) else { break };
        game.play(cmd, &data);
    }
    let sent = shown(&h);
    (h.take_log().join("\n"), sent)
}

#[test]
fn whirlwind_brings_in_another_or_leaves_the_target_in_sight() {
    // a player's: Whirlwind on Cheren's Sylveon hid it, and it went on fighting unseen. The animation
    // sends the target off the screen, so it plays only when somebody comes in after it.
    let blown = |sent: &[Command]| sent.iter().any(|c| c.0 == MOVE_ANIM && c.1[2] == 18);
    let comes_in = |sent: &[Command]| sent.iter().any(|c| c.0 == SWITCH_IN_ACT && c.1[..3] == [1, 0, 2]);
    const PIXILATE: u16 = 182;
    const SUCTION_CUPS: u16 = 21;
    let (log, sent) = whirlwind_turn(PIXILATE, true);
    assert!(log.contains("drag|player:foe|position:1|name:Patrat"), "{log}");
    assert!(blown(&sent) && comes_in(&sent), "{}", scq::show(&sent));
    for (ability, bench) in [(SUCTION_CUPS, true), (PIXILATE, false)] {
        let (log, sent) = whirlwind_turn(ability, bench);
        assert!(!log.contains("drag|"), "{log}");
        assert!(!blown(&sent), "ability {ability}: {}", scq::show(&sent));
    }
}
