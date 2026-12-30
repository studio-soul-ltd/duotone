//! The Battle link's rules for one game, played against the Pretend game through Game memory.
//!
//! Each test is one rule that was the app glue's (the fork's `IronEngine.cpp`, named in the
//! test) until Refactor 5: written from that file as it behaved, before the app switched to
//! [`Link`]. The Pretend game ([`Ds`]: a DS's memory and relay round the battle clients) stands
//! in for all four of the app's jobs: the link reads and writes its memory, and the test calls
//! one frame at a time with a clock of its own. Shared battles: tests/link_together.rs.
//! Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine::affixes::Affixes;
use duo_engine_host::host::*;
use duo_engine_host::link::game::*;
use duo_engine_host::link::{EngineState, Link, LinkSettings, Mode, REFUSE_WAIT_FRAMES, SCAN_FRAMES, popups};
use duo_engine_host::mailbox::*;
use duo_engine_host::scq::{self, AffixAct, id::*};
use duo_reader::save::read_record;

mod pretend;
use pretend::ds::*;
use pretend::solo::*;

const EMBER: u16 = 52;
const GROWL: u16 = 45;
const POTION: u16 = 17;
const MASTER_BALL: u16 = 1;
/// Leader Cheren: a Leader in the AI table, so his battle is Pick four.
const CHEREN: u32 = 156;

fn loaded() -> (Engine, HostData) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    (engine, data)
}

fn tepig(id: u8, level: u8) -> GameMon {
    mon(id, 498, 65, level, 66, &[TACKLE, GROWL, EMBER, 182])
}

fn patrat(id: u8, level: u8) -> GameMon {
    mon(id, 504, 45, level, 50, &[TACKLE])
}

/// A wild single: our Tepig against a weak Patrat (won in a turn or two).
fn wild() -> Ds<Game> {
    Ds::new(Game::new(vec![tepig(0, 30)], vec![patrat(12, 3)], 1, vec![]), SETUP_WILD, RULE_SINGLE)
}

/// A link as the app makes it, with fixed dice.
fn link<'e>() -> Link<'e> {
    Link::new(LinkSettings { seed: Some(7), ..LinkSettings::default() })
}

fn over(ds: &Ds<Game>) -> bool {
    !matches!(ds.phase, Phase::Ask | Phase::Relayed)
}

/// Runs the battle that has started to where the relay stops asking the engine.
fn play<'e>(ds: &mut Ds<Game>, link: &mut Link<'e>, engine: EngineState<'e>) {
    ds.frames_until(link, engine, 5000, |ds, _| over(ds));
}

// --- finding the mailbox (IronEngine.cpp `Frame`, `live`) ----------------------------------------

#[test]
fn the_mailbox_is_looked_for_only_in_a_battle_and_only_for_two_seconds() {
    let mut ds = wild();
    let mut link = link();
    // on the map nothing is looked for, even with a mailbox's bytes lying in memory
    ds.start_battle();
    ds.leave_battle();
    assert_eq!(ds.frame(&mut link, EngineState::Loading, Mode::Engine), 0);
    assert_eq!(link.state::<Ds<Game>>(None).mailbox, 0);
    assert!(ds.writes.is_empty(), "nothing is written outside a battle");

    // a battle: the frame that finds it says where; a stale image of the module's file lower
    // in memory (the magic, but 0 where a live mailbox holds its own address) is passed over
    ds.poke(0x0220_0000, MAGIC);
    ds.start_battle();
    assert_eq!(ds.frame(&mut link, EngineState::Loading, Mode::Script), MAILBOX);
    assert_eq!(link.state::<Ds<Game>>(None).mailbox, MAILBOX);
    assert_eq!(ds.frame(&mut link, EngineState::Loading, Mode::Script), 0, "found once, not again");

    // a battle whose mailbox isn't there for 2 s (120 frames) is never looked for again, so the
    // relay's question goes unanswered and the game's own code plays it
    let mut ds = wild();
    let mut link = self::link();
    ds.start_battle();
    let magic = ds.box32(OFF_MAGIC);
    ds.poke32(MAILBOX, 0); // (not a mailbox yet)
    for _ in 0..SCAN_FRAMES {
        assert_eq!(ds.frame(&mut link, EngineState::Loading, Mode::Engine), 0);
    }
    ds.poke32(MAILBOX, magic);
    ds.phase = Phase::Ask;
    for _ in 0..ASK_FRAMES {
        assert_eq!(ds.frame(&mut link, EngineState::Loading, Mode::Engine), 0, "too late: not looked for");
    }
    assert_eq!(ds.phase, Phase::GameRules);
    assert_eq!(ds.box32(OFF_ATTACH), 0, "never answered");

    // the next battle's mailbox may be somewhere else: it is looked for again
    ds.leave_battle();
    ds.frame(&mut link, EngineState::Loading, Mode::Engine);
    ds.poke(MAILBOX, &[0; 16]); // (the old module's memory is used for something else)
    ds.mailbox = 0x0229_0000;
    ds.start_battle();
    assert_eq!(ds.frame(&mut link, EngineState::Loading, Mode::Script), 0x0229_0000);
}

// --- the answer to Ask (IronEngine.cpp `Frame`) ---------------------------------------------------

#[test]
fn the_game_rules_mode_answers_no_at_once_and_a_script_mode_leaves_the_answer_alone() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    // mode 0: "no" in the first frame, so the game doesn't wait its 16 frames
    let mut ds = wild();
    let mut link = link();
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::GameRules);
    assert_eq!(ds.box32(OFF_ATTACH), ATTACH_NO);
    assert_eq!(ds.phase, Phase::GameRules);
    assert_eq!(ds.box_writes(0), [(OFF_ATTACH, ATTACH_NO)], "the only write");
    let s = link.state(Some(&ds));
    assert!(s.asked && !s.on_engine && !s.view.attached);

    // mode 1: a test script on the control port answers; the link writes nothing
    let mut ds = wild();
    let mut link = self::link();
    ds.start_battle();
    for _ in 0..ASK_FRAMES {
        ds.frame(&mut link, ready, Mode::Script);
    }
    assert!(ds.writes.is_empty());
    assert_eq!(ds.phase, Phase::GameRules, "nobody answered");
    assert!(!link.state::<Ds<Game>>(None).asked);
}

#[test]
fn each_battle_is_answered_once() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = wild();
    let mut link = link();
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::GameRules);
    // the same battle (the same stamp) asking again isn't answered a second time
    ds.poke32(MAILBOX + OFF_ATTACH as u32, 0);
    ds.poke32(MAILBOX + OFF_STATE as u32, STATE_ASK);
    ds.frame(&mut link, ready, Mode::GameRules);
    assert_eq!(ds.box32(OFF_ATTACH), 0);
    // a new battle is
    ds.leave_battle();
    ds.frame(&mut link, ready, Mode::GameRules);
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::GameRules);
    assert_eq!(ds.box32(OFF_ATTACH), ATTACH_NO);
}

#[test]
fn the_key_stone_is_read_at_ask() {
    let mut link = link();
    assert!(link.state::<Ds<Game>>(None).key_stone, "before any battle: as if there were one");
    // relay v5: levelCap bit 8 = no Key Stone in the bag
    let mut ds = wild();
    ds.clients.no_key_stone = true;
    ds.start_battle();
    ds.frame(&mut link, EngineState::Failed, Mode::GameRules);
    assert!(!link.state::<Ds<Game>>(None).key_stone);
    // an older relay doesn't say: a Key Stone
    let mut link = self::link();
    let mut ds = wild();
    ds.clients.no_key_stone = true;
    ds.version = 4;
    ds.start_battle();
    ds.poke32(MAILBOX + OFF_LEVEL_CAP as u32, LEVEL_CAP_NO_KEY_STONE);
    ds.frame(&mut link, EngineState::Failed, Mode::GameRules);
    assert!(link.state::<Ds<Game>>(None).key_stone);
}

// --- a battle on the engine, start to end (IronEngine.cpp `hostAsk`, `hostFrame`) ------------------

#[test]
fn a_wild_battle_runs_from_ask_to_end_through_game_memory() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = wild();
    let mut link = link();
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::Engine);
    // the answer: yes, and nothing else written
    assert_eq!(ds.box_writes(0), [(OFF_ATTACH, ATTACH_YES)]);
    assert_eq!(ds.phase, Phase::Relayed);
    let s = link.state(Some(&ds));
    assert!(s.in_battle && s.asked && s.on_engine && s.hosting);
    assert_eq!(s.shared.battle, 0, "an ordinary battle");
    assert!(link.team_preview().status == 0 && link.team_preview().trainer == u32::MAX);

    // the first wait: command 1 (the set-up), written as a send with hostSeq last
    let from = ds.writes.len();
    ds.frame(&mut link, ready, Mode::Engine);
    assert_eq!(
        ds.box_writes(from),
        [
            (OFF_REQUEST, REQUEST_SEND),
            (OFF_CMD, ACMD_SETUP),
            (OFF_SIZE, 0),
            (OFF_SEND_MASK, 0),
            (OFF_HOST_SEQ, 1)
        ]
    );
    // the opening: its data goes to the relay's data address before any of the request's fields
    let from = ds.writes.len();
    ds.frame(&mut link, ready, Mode::Engine);
    let (first_addr, data_written) = ds.writes[from].clone();
    assert_eq!(first_addr, DATA);
    let Some(Request::Send { cmd: ACMD_SERVER_COMMANDS, data: opening, .. }) = ds.requests.last() else {
        panic!("the opening: {:?}", ds.requests.last())
    };
    assert_eq!(&data_written, opening);
    assert_eq!(
        ds.box_writes(from),
        [
            (OFF_REQUEST, REQUEST_SEND),
            (OFF_CMD, ACMD_SERVER_COMMANDS),
            (OFF_SIZE, opening.len() as u32),
            (OFF_SEND_MASK, 0),
            (OFF_HOST_SEQ, 2)
        ]
    );
    let opening = scq::decode(opening).unwrap();
    assert!(
        opening.contains(&(SWITCH_IN, vec![0, 0, 0, 0])) && opening.contains(&(SWITCH_IN, vec![1, 0, 0, 0]))
    );

    // while the engine plays it, the battle panel reads the battle's own data through the link
    let v = link.state(Some(&ds)).view;
    assert!(v.attached && !v.ending);
    assert_eq!((v.poke_con, v.my_client, v.style, v.bag), (MAIN_MODULE + MAIN_POKE_CON, 0, RULE_SINGLE, BAG));
    assert_eq!(v.our_count, 1);
    assert!(v.ours[0].present && v.ours[0].valid);
    assert_eq!((v.ours[0].species, v.ours[0].item), (498, 0));
    assert_eq!(link.state::<Ds<Game>>(None).view, Default::default(), "without memory: nothing read");

    // to the end
    let mut before_end = 0;
    ds.frames_until(&mut link, ready, 5000, |ds, _| {
        if ds.phase == Phase::Relayed {
            before_end = ds.writes.len();
        }
        over(ds)
    });
    assert_eq!(ds.phase, Phase::Ending);
    let (result, mons) = ds.clients.ended.clone().expect("the end request");
    assert_eq!(result, RESULT_WON, "{}", link.take_notes().join("\n"));
    assert_eq!(ds.clients.end.map(|e| e.0 & END_COPY_CLIENTS), Some(END_COPY_CLIENTS));
    let ours = mons.iter().find(|m| m.id == 0).expect("our Tepig is written back");
    assert_eq!(ours.hp, ds.clients.mons[0][0].hp, "with the HP the clients showed");
    // the end request's fields in the glue's order: the result first, the request word, then hostSeq
    let end: Vec<usize> = ds.writes[before_end..]
        .iter()
        .filter(|(addr, _)| (MAILBOX..MAILBOX + SIZE as u32).contains(addr))
        .map(|(addr, _)| (addr - MAILBOX) as usize)
        .collect();
    assert_eq!(
        end,
        [
            OFF_RESULT,
            OFF_END_FLAGS,
            OFF_CAUGHT_POS,
            OFF_MON_COUNT,
            OFF_MONS,
            OFF_REWARD_COUNT,
            OFF_REWARDS,
            OFF_REQUEST,
            OFF_HOST_SEQ
        ]
    );
    assert_eq!(ds.box32(OFF_REQUEST), REQUEST_END);

    // the Host is let go at the end request; the closing still shows the engine's battle
    let s = link.state(Some(&ds));
    assert!(!s.on_engine && !s.hosting);
    assert!(s.view.attached && s.view.ending, "the closing: tap anywhere");
    assert_eq!(s.view.our_count, 0, "our party is read only while the engine plays");
    let from = ds.writes.len();
    for _ in 0..30 {
        ds.frame(&mut link, ready, Mode::Engine);
    }
    assert_eq!(ds.writes.len(), from, "nothing more is written in the closing");
    ds.leave_battle();
    ds.frame(&mut link, ready, Mode::Engine);
    let s = link.state(Some(&ds));
    assert!(!s.in_battle && s.mailbox == 0 && !s.view.attached && !s.view.ending);

    // the Host's own notes went to the log, each with the frame it was decided on
    let notes = link.take_notes();
    assert!(notes.iter().all(|n| n.starts_with("[engine f=")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("the end")), "{notes:?}");
}

#[test]
fn a_multi_battles_four_clients_are_all_read() {
    // (the clients' mask names clients 2 and 3 too: their Pokémon come out of the PokeCon as well)
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let game = Game::multi(
        vec![tepig(0, 30)],
        vec![patrat(12, 3)],
        vec![mon(6, 495, 45, 30, 65, &[TACKLE])],
        vec![patrat(18, 3)],
        vec![],
    );
    let mut ds = Ds::new(game, SETUP_TRAINER, RULE_DOUBLE);
    let mut link = link();
    ds.start_battle();
    play(&mut ds, &mut link, ready);
    let notes = link.take_notes().join("\n");
    assert_eq!(ds.phase, Phase::Ending, "{notes}");
    assert_eq!(ds.clients.ended.as_ref().map(|e| e.0), Some(RESULT_WON), "{notes}");
}

#[test]
fn a_bag_item_is_taken_through_relay_request_3() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut lead = tepig(0, 12);
    lead.hp = 10;
    let game = Game::new(vec![lead], vec![patrat(12, 3)], 1, vec![vec![Act::Item(POTION, 0, 0)]]);
    let mut ds = Ds::new(game, SETUP_WILD, RULE_SINGLE);
    let mut link = link();
    ds.start_battle();
    // up to the take: request 3 with the item as cmd and the count as size
    ds.frames_until(&mut link, ready, 5000, |ds, _| !ds.clients.taken.is_empty());
    assert_eq!(ds.clients.taken, [(POTION, 1)]);
    let n = ds.writes.len();
    let last: Vec<(usize, u32)> = ds.box_writes(n - 5);
    let wait = ds.clients.wait_seq - 1;
    assert_eq!(
        last,
        [
            (OFF_REQUEST, REQUEST_TAKE_ITEM),
            (OFF_CMD, u32::from(POTION)),
            (OFF_SIZE, 1),
            (OFF_SEND_MASK, 0),
            (OFF_HOST_SEQ, wait)
        ]
    );
    play(&mut ds, &mut link, ready);
    assert_eq!(ds.phase, Phase::Ending);
}

#[test]
fn a_wild_drop_goes_through_request_3_and_a_full_bag_doesnt_end_the_battle() {
    // a Legendary Patrat on Route 19 (zone 128): it drops an affix item (docs/CURRENCY_ITEMS.md)
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    for bag_full in [false, true] {
        let rarity = duo_engine::affixes::roll_set(
            4,
            &duo_engine::affixes::Holder { own_types: &[0], ..Default::default() },
            &mut duo_engine::affixes::Dice::new(1),
        );
        let foe = GameMon { affixes: rarity, ..patrat(12, 3) };
        let mut game = Game::new(vec![tepig(0, 60)], vec![foe], 1, vec![vec![Act::Fight(0, 1)]; 8]);
        game.zone = Some(128);
        game.bag_room = bag_full.then_some(0);
        let mut ds = Ds::new(game, SETUP_WILD, RULE_SINGLE);
        let mut link = link();
        ds.start_battle();
        play(&mut ds, &mut link, ready);
        assert_eq!(ds.phase, Phase::Ending, "bag full: {bag_full}");
        assert_eq!(ds.clients.given.len(), usize::from(!bag_full), "{:?}", link.take_notes());
        // (the relay's request word: add one, and say when there is no room)
        let word = TAKE_ITEM_GIVE | TAKE_ITEM_CHECK | 1;
        assert_eq!(ds.box_writes(0).iter().filter(|w| **w == (OFF_SIZE, word)).count(), 1);
    }
}

#[test]
fn the_mega_button_reaches_the_battle() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    // Charizard holding Charizardite X
    let mut zard = mon(0, 6, 78, 36, 66, &[EMBER, GROWL, 10, 337]);
    zard.item = 641;
    let game =
        Game::new(vec![zard], vec![mon(12, 505, 60, 30, 51, &[TACKLE])], 1, vec![vec![Act::Fight(1, 6)]]);
    let mut ds = Ds::new(game, SETUP_WILD, RULE_SINGLE);
    let mut link = link();
    link.set_mega(0, true); // (no battle yet: nothing to tell)
    ds.start_battle();
    // the set-up, the opening, the question; then the button, before the choice is read
    ds.frames_until(&mut link, ready, 100, |ds, _| ds.clients.commands.contains(&ACMD_CHOOSE));
    assert_eq!(link.state(Some(&ds)).view.ours[0].item, 641, "the panel's Mega button reads the held item");
    link.set_mega(0, true);
    link.set_panel_mega(0, true);
    ds.frame(&mut link, ready, Mode::Engine);
    let Some(Request::Send { cmd: ACMD_SERVER_COMMANDS, data, .. }) = ds.requests.last() else { panic!() };
    let turn = scq::decode(data).unwrap();
    assert!(turn.contains(&(CHANGE_FORM, vec![0, 1])), "{}", scq::show(&turn));
}

/// The commands of the last queue handed to the game, with its size in bytes.
fn last_queue(ds: &Ds<Game>) -> (Vec<scq::Command>, u32) {
    let last = ds.requests.iter().rev().find_map(|r| match r {
        Request::Send { cmd: ACMD_SERVER_COMMANDS, data, .. } => Some(data),
        _ => None,
    });
    let data = last.expect("server commands were sent");
    (scq::decode(data).unwrap(), data.len() as u32)
}

#[test]
fn an_affix_acts_when_the_client_has_read_that_far() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    // a wild Pokémon touched by Dialga (id 1), which acts as it comes out: in the opening
    let mut dialga = patrat(12, 3);
    dialga.affixes = Affixes { rarity: 1, ids: vec![1], ..Default::default() };
    let game = Game::new(vec![tepig(0, 30)], vec![dialga], 1, vec![]);
    let mut ds = Ds::new(game, SETUP_WILD, RULE_SINGLE);
    let mut link = link();
    ds.start_battle();
    ds.frames_until(&mut link, ready, 100, |ds, _| ds.clients.commands.contains(&ACMD_SERVER_COMMANDS));
    let (commands, size) = last_queue(&ds);
    assert!(commands.iter().any(|c| c.0 == SET_MESSAGE), "its name is said: {}", scq::show(&commands));
    assert_eq!(link.take_affix_acts(), [], "the client hasn't taken the commands yet");
    ds.client_queue(size, 0);
    ds.frame(&mut link, ready, Mode::Engine);
    assert_eq!(link.take_affix_acts(), [], "nor read any");
    ds.client_queue(size, size);
    ds.frame(&mut link, ready, Mode::Engine);
    assert_eq!(link.take_affix_acts(), [AffixAct { pokemon: 12, affix: 1, changed: 1, spent: false }]);
    assert_eq!(link.take_affix_acts(), [], "each is handed out once");
}

#[test]
fn ability_pop_ups_are_kept_for_the_panel_until_taken() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    // a wild Pokémon with Intimidate (22): its pop-up comes with the opening
    let game = Game::new(vec![tepig(0, 30)], vec![mon(12, 504, 45, 3, 22, &[TACKLE])], 1, vec![]);
    let mut ds = Ds::new(game, SETUP_WILD, RULE_SINGLE);
    let mut link = link();
    ds.start_battle();
    ds.frames_until(&mut link, ready, 100, |ds, _| ds.clients.commands.contains(&ACMD_CHOOSE));
    let sent: Vec<u8> = ds
        .requests
        .iter()
        .filter_map(|r| match r {
            Request::Send { cmd: ACMD_SERVER_COMMANDS, data, .. } => Some(scq::decode(data).unwrap()),
            _ => None,
        })
        .flatten()
        .filter(|c| c.0 == ABILITY_POPUP_IN)
        .map(|c| c.1[0] as u8)
        .collect();
    assert_eq!(sent, [12], "Intimidate's pop-up was handed to the game");
    assert_eq!(link.take_popups(), sent);
    assert!(link.take_popups().is_empty(), "each is handed out once");
    assert_eq!(popups::KEPT, 32);
}

#[test]
fn a_dungeon_pokemons_hand_set_is_written_into_every_copy_of_its_record() {
    // (IronEngine.cpp `writeAffixes`: every copy in main RAM, found by its PID, checked by the
    // record's checksum)
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    // Floccesy Woods' shaking grass (zone 220): a Spiritomb gets the area file's set
    let mut game = Game::new(
        vec![tepig(0, 60)],
        vec![mon(12, 442, 50, 17, 39, &[TACKLE])],
        1,
        vec![vec![Act::Item(MASTER_BALL, 0, 0)]],
    );
    game.zone = Some(220);
    game.strong_wild = true;
    let mut ds = Ds::new(game, SETUP_WILD, RULE_SINGLE);
    let mut link = link();
    ds.start_battle();
    let mut notes = Vec::new();
    ds.frames_until(&mut link, ready, 200, |ds, _| ds.clients.commands.contains(&ACMD_CHOOSE));
    notes.extend(link.take_notes());
    let pid = 0x0102_0304 + 12;
    let wrote: Vec<&String> = notes.iter().filter(|n| n.contains("record write")).collect();
    assert_eq!(wrote.len(), 1, "{notes:?}");
    assert!(wrote[0].starts_with("[engine f="), "{wrote:?}");
    assert!(wrote[0].contains("\"set\"") && wrote[0].contains(&format!("\"pid\":{pid}")), "{wrote:?}");
    assert!(
        wrote[0].ends_with(&format!("written into 2 copies of PID {pid:08x}")),
        "the record and its copy: {wrote:?}"
    );
    // both copies now hold the set's moves (the game builds a caught Pokémon from them)
    let set = duo_engine_host::dungeons::for_zone(220).unwrap().rustling_set("Spiritomb").unwrap().clone();
    let names = duo_engine::names::Names::builtin().unwrap();
    let moves: Vec<u16> = set.moves.iter().map(|m| names.moves.id(m).unwrap()).collect();
    for copy in [RECORDS, RECORD_COPIES] {
        let record =
            read_record(&ds, copy + 0x100 * 6, true).expect("still a record (its checksum is right)");
        assert_eq!(record.moves[..moves.len()], moves[..]);
    }
    // and nothing else was touched: our own Tepig's record is as the game made it
    assert_eq!(read_record(&ds, RECORDS, true).unwrap().moves[0], TACKLE);
}

// --- a story companion's wild battle (docs/GAME_FACTS.md "A companion on the road") -----------------

/// A story character as our ally's trainer (one of Hugh's teams).
const HUGH: u32 = 368;

#[test]
fn a_companions_wild_battle_is_hosted_and_its_record_has_all_four_pokemon() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let clients = vec![
        (vec![tepig(0, 60)], vec![0]),
        (vec![patrat(12, 5), patrat(13, 5)], vec![1, 3]),
        (vec![tepig(6, 60), tepig(7, 60)], vec![2]),
    ];
    let mut ds = Ds::new(Game::double_of(clients, vec![]), SETUP_WILD, RULE_DOUBLE);
    ds.ally = Some(HUGH);
    const SEED: u64 = 0xA117; // (its record is found by it: the recorder is the whole program's)
    let mut link = Link::new(LinkSettings { seed: Some(SEED), ..LinkSettings::default() });
    ds.start_battle();
    play(&mut ds, &mut link, ready);
    assert_eq!(ds.clients.ended.as_ref().map(|e| e.0), Some(RESULT_WON), "{:?}", link.take_notes());
    let records = duo_engine_host::recorder::all();
    let record = records.iter().find(|r| r["setup"]["seed"] == SEED).expect("this battle's record");
    let view = &record["meta"]["views"][0]["mons"];
    let out: Vec<_> =
        view.as_array().unwrap().iter().map(|m| (m["player"].clone(), m["place"].clone())).collect();
    assert_eq!(out, [("me", 0), ("foe", 0), ("foe", 1), ("ally", 0)].map(|(p, n)| (p.into(), n.into())));
}

// --- Pick four's team preview screen (IronEngine.cpp `hostPreview`) --------------------------------

fn six() -> Vec<GameMon> {
    let garchomp = |id| mon(id, 445, 108, 100, 24, &[89]);
    vec![garchomp(0), garchomp(1), tepig(2, 20), tepig(3, 20), patrat(4, 5), patrat(5, 5)]
}

fn cheren() -> Ds<Game> {
    let foes = (12..18).map(|id| mon(id, 507, 45, 5, 50, &[TACKLE])).collect();
    let mut ds = Ds::new(Game::new(six(), foes, 2, vec![]), SETUP_TRAINER, RULE_DOUBLE);
    ds.trainer = Some(CHEREN);
    ds
}

#[test]
fn the_team_preview_screen_waits_for_the_picks_and_says_how_they_went() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = cheren();
    let mut link = link();
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::Engine);
    // at Ask: the foe and the style, no screen yet
    let p = link.team_preview();
    assert_eq!((p.status, p.trainer, p.style, p.last_send), (0, CHEREN, RULE_DOUBLE, -1));
    assert!(p.title.is_empty(), "a trainer battle has no other player's name");
    // the first wait: the screen comes up and the battle waits (no request)
    for _ in 0..5 {
        ds.frame(&mut link, ready, Mode::Engine);
    }
    assert!(ds.requests.is_empty(), "waiting for the player's picks");
    let p = link.team_preview();
    assert_eq!((p.status, p.pick, p.our_count, p.their_count), (1, 4, 6, 6));
    assert_eq!((p.ours[0].species, p.ours[0].level, p.ours[2].species), (445, 100, 498));
    assert!(p.ours[0].max_hp > 0 && p.ours[0].hp == p.ours[0].max_hp);
    assert!(
        p.theirs.iter().all(|m| m.species == 507 && m.item == 0 && m.max_hp == 0),
        "the foe's details stay hidden"
    );
    assert!(p.ours.iter().all(|m| m.nick == [0; 11]), "no nicknames in this party");

    // picks that don't fit are refused: the screen stays, with the reason
    link.send_team_preview(&[0, 0, 1, 2]);
    ds.frame(&mut link, ready, Mode::Engine);
    let p = link.team_preview();
    assert_eq!((p.status, p.last_send), (1, 0));
    assert!(p.error.contains("only once"), "{}", p.error);
    assert!(!p.error.contains('"'), "the error's quotes are made single (it goes into a note)");
    let notes = link.take_notes();
    let note = notes.iter().find(|n| n.contains("team preview screen")).expect("a note");
    assert!(note.contains("[\"team preview screen: picks 0 0 1 2 refused: "), "{note}");

    // good ones are taken before the next step; the battle goes on with the arrange
    link.send_team_preview(&[2, 0, 1, 3]);
    ds.frame(&mut link, ready, Mode::Engine);
    let p = link.team_preview();
    assert_eq!((p.status, p.last_send, p.error.as_str()), (2, 1, ""), "the picks are in");
    assert!(link.take_notes().iter().any(|n| n.ends_with("[\"team preview screen: picks 2 0 1 3 taken\"]")));
    assert!(matches!(ds.requests.first(), Some(Request::Send { cmd: ARRANGE_CMD, .. })), "{:?}", ds.requests);
    assert_eq!(&ds.clients.arranged[0][0..7], &[4, 2, 0, 1, 3, 4, 5], "the leads first, then the rest");
    play(&mut ds, &mut link, ready);
    assert_eq!(ds.phase, Phase::Ending);
    assert_eq!(link.team_preview().status, 0, "no screen without a battle on the engine");
    assert_eq!(link.team_preview().trainer, u32::MAX);
}

#[test]
fn the_team_preview_shows_our_nicknames_from_the_party_records() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = cheren();
    let mut link = link();
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::Engine);
    // the game's party record of our first Pokémon gets a nickname (text units), before the
    // screen comes up
    let mut record = duo_reader::mon::PartyBytes::decode(&ds.clients.mons[0][0].bytes().party).unwrap();
    let name: Vec<u16> = "Chompy".encode_utf16().collect();
    // (block C +0: the name, ended by 0xFFFF; block B +0x10 bit 31: nicknamed)
    for (k, unit) in name.iter().chain(&[0xFFFF]).enumerate() {
        record.blocks[2][2 * k..2 * k + 2].copy_from_slice(&unit.to_le_bytes());
    }
    record.blocks[1][0x13] |= 0x80;
    ds.poke(RECORDS, &record.encode());
    for _ in 0..3 {
        ds.frame(&mut link, ready, Mode::Engine);
    }
    let p = link.team_preview();
    assert_eq!(p.status, 1);
    assert_eq!(&p.ours[0].nick[..name.len()], &name[..]);
    assert_eq!(p.ours[0].nick[name.len()], 0, "0-ended");
    assert_eq!(p.ours[1].nick, [0; 11], "not nicknamed: none");
}

/// An Egg's nickname and species stay a secret, though the game's memory has both.
#[test]
fn the_team_preview_says_egg_and_nothing_else_about_it() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = cheren();
    ds.clients.mons[0][4].egg = true;
    let mut link = link();
    ds.start_battle();
    for _ in 0..5 {
        ds.frame(&mut link, ready, Mode::Engine);
    }
    let p = link.team_preview();
    assert_eq!((p.status, p.pick, p.our_count), (1, 4, 6));
    let eggs: Vec<bool> = p.ours.iter().map(|m| m.egg).collect();
    assert_eq!(eggs, [false, false, false, false, true, false]);
    assert_eq!((p.ours[4].species, p.ours[4].level, p.ours[4].max_hp, p.ours[4].nick), (0, 0, 0, [0; 11]));
    link.send_team_preview(&[4, 0, 1, 2]);
    ds.frame(&mut link, ready, Mode::Engine);
    let p = link.team_preview();
    assert_eq!((p.status, p.last_send), (1, 0));
    assert!(p.error.contains("Egg"), "{}", p.error);
}

#[test]
fn without_the_screen_the_first_four_go_in() {
    // (IRON_NO_TEAM_PREVIEW=1: the link's `preview_screen` setting off)
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = cheren();
    let mut link =
        Link::new(LinkSettings { seed: Some(7), preview_screen: false, ..LinkSettings::default() });
    ds.start_battle();
    let mut shown = false;
    ds.frames_until(&mut link, ready, 5000, |ds, link| {
        shown |= link.team_preview().status == 1;
        over(ds)
    });
    assert!(!shown, "the screen never waits");
    assert_eq!(&ds.clients.arranged[0][0..7], &[4, 0, 1, 2, 3, 4, 5]);
    assert_eq!(ds.phase, Phase::Ending);
}

// --- battles the engine can't take (IronEngine.cpp `refuseAsk`, `refuseFrame`, `endAsRan`) -----------

/// The two requests of a refused battle: the set-up, then the end as "ran away", in the glue's
/// write order.
fn assert_ends_as_ran(ds: &Ds<Game>, from: usize) {
    assert_eq!(
        ds.box_writes(from),
        [
            // the set-up first (the game's closing hangs when the clients never loaded the battle)
            (OFF_REQUEST, REQUEST_SEND),
            (OFF_CMD, ACMD_SETUP),
            (OFF_SIZE, 0),
            (OFF_SEND_MASK, 0),
            (OFF_HOST_SEQ, 1),
            // then the end: ran away, the Pokémon as they were, nothing earned
            (OFF_RESULT, RESULT_RAN),
            (OFF_END_FLAGS, END_COPY_CLIENTS),
            (OFF_CAUGHT_POS, 6),
            (OFF_MON_COUNT, 0),
            (OFF_REWARD_COUNT, 0),
            (OFF_REQUEST, REQUEST_END),
            (OFF_HOST_SEQ, 2),
        ]
    );
    assert_eq!(ds.phase, Phase::Ending);
    assert_eq!(ds.clients.ended, Some((RESULT_RAN, vec![])));
}

#[test]
fn a_battle_the_engine_cant_take_is_refused_and_ends_as_ran_away() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    // a layout the Host doesn't take (a rotation battle: rule 3)
    let mut ds = wild();
    ds.rule = 3;
    let mut link = link();
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::Engine);
    assert_eq!(
        ds.box_writes(0),
        [(OFF_ATTACH, ATTACH_YES)],
        "attached all the same: no Game rules for players"
    );
    let s = link.state(Some(&ds));
    assert!(!s.on_engine && !s.hosting, "no battle on the engine");
    play(&mut ds, &mut link, ready);
    assert_ends_as_ran(&ds, 1);
    let notes = link.take_notes();
    assert!(notes[0].starts_with("[engine] not hostable: rule 3 isn't hosted yet"), "{notes:?}");
    assert!(notes[1].ends_with("[\"the engine can't take this battle: it ends as ran away (Engine 12: no Game rules for players)\"]"), "{notes:?}");
    assert!(notes[2].ends_with("[\"refused: the battle ends as ran away\"]"), "{notes:?}");

    // the game's server command formats aren't the engine's (another ROM): refused the same
    // way, without a word about why
    let mut ds = wild();
    ds.poke(FORMAT_TABLE + 1, &[0x77]);
    let mut link = self::link();
    ds.start_battle();
    play(&mut ds, &mut link, ready);
    assert_ends_as_ran(&ds, 1);
    assert!(!link.take_notes().iter().any(|n| n.contains("not hostable")));

    // the engine didn't load at all
    let mut ds = wild();
    let mut link = self::link();
    ds.start_battle();
    play(&mut ds, &mut link, EngineState::Failed);
    assert_ends_as_ran(&ds, 1);

    // the test switch IRON_ENGINE_TEST_REFUSE=1
    let mut ds = wild();
    let mut link = Link::new(LinkSettings { test_refuse: true, ..LinkSettings::default() });
    ds.start_battle();
    play(&mut ds, &mut link, ready);
    assert_ends_as_ran(&ds, 1);
    assert_eq!(link.take_notes()[0], "[engine] not hostable: IRON_ENGINE_TEST_REFUSE");
}

#[test]
fn with_the_developers_fallback_such_a_battle_goes_to_the_games_own_code() {
    let (engine, data) = loaded();
    let mut ds = wild();
    ds.rule = 3;
    let mut link = Link::new(LinkSettings { fallback: true, ..LinkSettings::default() });
    ds.start_battle();
    ds.frame(&mut link, EngineState::Ready(&engine, &data), Mode::Engine);
    assert_eq!(ds.box_writes(0), [(OFF_ATTACH, ATTACH_NO)]);
    assert_eq!(ds.phase, Phase::GameRules);
    // ... and so does one that starts before the engine has loaded
    let mut link = Link::new(LinkSettings { fallback: true, ..LinkSettings::default() });
    let mut ds = wild();
    ds.start_battle();
    ds.frame(&mut link, EngineState::Loading, Mode::Engine);
    assert_eq!(ds.phase, Phase::GameRules);
}

#[test]
fn a_battle_that_starts_while_the_engine_loads_waits_for_it() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = wild();
    let mut link = link();
    ds.start_battle();
    // attached at once (so the game waits), then nothing while it loads
    for _ in 0..200 {
        ds.frame(&mut link, EngineState::Loading, Mode::Engine);
    }
    assert_eq!(ds.box_writes(0), [(OFF_ATTACH, ATTACH_YES)]);
    assert!(ds.requests.is_empty() && ds.phase == Phase::Relayed);
    assert!(!link.state::<Ds<Game>>(None).on_engine);
    // loaded: the engine plays the battle after all
    play(&mut ds, &mut link, ready);
    assert_eq!(ds.clients.ended.as_ref().map(|e| e.0), Some(RESULT_WON));
    let notes = link.take_notes();
    assert!(notes[0].ends_with("[\"the engine is still loading: the battle waits for it (Engine 12: no Game rules for players)\"]"), "{notes:?}");
    assert!(
        notes.iter().any(|n| n.ends_with("[\"the engine has loaded: it plays this battle\"]")),
        "{notes:?}"
    );
}

#[test]
fn an_engine_that_never_loads_ends_the_waiting_battle_as_ran_away_after_10_s() {
    let mut ds = wild();
    let mut link = link();
    ds.start_battle();
    ds.frame(&mut link, EngineState::Loading, Mode::Engine); // (Ask: attached)
    // 600 frames at the relay's first wait
    for _ in 0..REFUSE_WAIT_FRAMES - 1 {
        ds.frame(&mut link, EngineState::Loading, Mode::Engine);
    }
    assert!(ds.requests.is_empty(), "still waiting at frame 599");
    ds.frame(&mut link, EngineState::Loading, Mode::Engine);
    assert_eq!(ds.requests.len(), 1, "the 600th: the set-up, then the end");
    play(&mut ds, &mut link, EngineState::Loading);
    assert_ends_as_ran(&ds, 1);

    // an engine that fails to load while the battle waits: the same, at once
    let mut ds = wild();
    let mut link = self::link();
    ds.start_battle();
    for _ in 0..50 {
        ds.frame(&mut link, EngineState::Loading, Mode::Engine);
    }
    play(&mut ds, &mut link, EngineState::Failed);
    assert_ends_as_ran(&ds, 1);
}

// --- giving up (IronEngine.cpp `hostFrame`'s kind 3 / -1) ------------------------------------------

#[test]
fn a_give_up_before_command_1_ends_as_ran_away() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    // the test switch IRON_ENGINE_TEST_GIVEUP=1: the Host gives up at its first wait, and
    // answers it itself the players' way: the set-up, then the end as ran away
    let mut ds = wild();
    let mut link = Link::new(LinkSettings { test_give_up: true, seed: Some(7), ..LinkSettings::default() });
    ds.start_battle();
    play(&mut ds, &mut link, ready);
    assert_eq!(ds.phase, Phase::Ending);
    assert_eq!(ds.clients.ended.as_ref().map(|e| e.0), Some(RESULT_RAN));
    assert_eq!(ds.clients.commands, [ACMD_SETUP]);

    // with the developer's fallback the Host detaches instead, and the game's own code takes it
    let mut ds = wild();
    let mut link = Link::new(LinkSettings {
        test_give_up: true,
        fallback: true,
        seed: Some(7),
        ..LinkSettings::default()
    });
    ds.start_battle();
    play(&mut ds, &mut link, ready);
    assert_eq!(ds.phase, Phase::GameRules);
    assert_eq!(ds.box32(OFF_ATTACH), ATTACH_NO);
    assert!(ds.requests.is_empty());
    let notes = link.take_notes();
    assert!(notes.iter().any(|n| n.starts_with("[engine] gave up: ")), "{notes:?}");
    assert!(!link.state::<Ds<Game>>(None).on_engine);
}

#[test]
fn a_mailbox_that_cant_be_read_before_command_1_ends_as_ran_away_too() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = wild();
    let mut link = link();
    ds.start_battle();
    ds.frame(&mut link, ready, Mode::Engine);
    // a relay of a version this engine doesn't read
    ds.poke32(MAILBOX + OFF_VERSION as u32, 9);
    play(&mut ds, &mut link, ready);
    assert_ends_as_ran(&ds, 1);
    let notes = link.take_notes();
    assert!(notes.iter().any(|n| n.starts_with("[engine] gave up: mailbox version 9")), "{notes:?}");
}

#[test]
fn a_give_up_after_command_1_detaches_and_the_relay_ends_the_battle() {
    let (engine, data) = loaded();
    let ready = EngineState::Ready(&engine, &data);
    let mut ds = wild();
    let mut link = link();
    ds.start_battle();
    ds.frames_until(&mut link, ready, 100, |ds, _| ds.clients.commands.contains(&ACMD_CHOOSE));
    // the relay refuses a request: the Host gives up
    ds.clients.relay_error = ERR_REQUEST;
    let from = ds.writes.len();
    play(&mut ds, &mut link, ready);
    assert_eq!(ds.box_writes(from), [(OFF_ATTACH, ATTACH_NO)], "attach = no is all that's written");
    assert_eq!(ds.phase, Phase::Abandoned, "the relay ends it as ran away itself");
    assert!(!link.state::<Ds<Game>>(None).on_engine);
    assert!(link.take_notes().iter().any(|n| n.starts_with("[engine] gave up: ")));
}
