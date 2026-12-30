//! The wild Pokémon "Taught by Mew" taught a move, from the set-up to the catch (host/wild_sets.rs):
//! what the engine battles with, what Game memory is given and what the caught one ends with agree,
//! alone and in a battle together. A dungeon's hand sets, which go the same way, are in tests/host.rs.
//! Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine::affixes::{self, Affixes, Holder};
use duo_engine::party_tier::{self, Row};
use duo_engine_host::Guest;
use duo_engine_host::host::*;
use duo_engine_host::link::{EngineState, Link, LinkSettings};
use duo_engine_host::wire::Body;
use duo_reader::save::read_record;

mod pretend;
use pretend::ds::{Ds, Phase, RECORDS};
use pretend::solo::{Act, Game, GameMon, mon};
use pretend::{pair, shared};

const TACKLE: u16 = 33;
const GROWL: u16 = 45;
const EMBER: u16 = 52;
const MOONBLAST: u16 = 585;
const TRANSFORM: u16 = 144;
const PROTECT: u16 = 182;
const MASTER_BALL: u16 = 1;
/// The affix "Taught by Mew" (src/affixes.json).
const BY_MEW: u8 = 50;

/// Four moves with their full PP, oldest first.
const FOUR: [(u16, u8); 4] = [(TACKLE, 35), (GROWL, 40), (EMBER, 25), (PROTECT, 10)];
/// ... and after Mew taught it Moonblast.
const FOUR_WITH_MOONBLAST: [(u16, u8); 4] = [(MOONBLAST, 15), (GROWL, 40), (EMBER, 25), (PROTECT, 10)];

/// The affix with Moonblast (grade II), as an earlier roll left it in the record: nothing is rolled again.
fn by_mew() -> Affixes {
    Affixes { rarity: 1, ids: vec![BY_MEW], grades: vec![2], taught: Some(MOONBLAST), ..Default::default() }
}

fn tepig() -> GameMon {
    mon(0, 498, 65, 30, 66, &[TACKLE, GROWL, EMBER, PROTECT])
}

/// A wild Patrat (ID 12) with these moves and Mew's Moonblast.
fn patrat(moves: &[(u16, u8)]) -> GameMon {
    GameMon { moves: moves.to_vec(), affixes: by_mew(), ..mon(12, 504, 45, 20, 50, &[]) }
}

/// A PID of the Pretend game's (solo.rs `GameMon::bytes`).
fn pid_of(id: u32) -> u32 {
    0x0102_0304 + id
}

/// What one battle left: the writes for Game memory, the caught one's end values, the log.
struct Caught {
    writes: Vec<SetWrite>,
    rolls: Vec<(u32, Affixes)>,
    end: EndMon,
    log: String,
}

/// Growl for `turns` turns, then a Master Ball at `foe`; `with` sets the game up further.
fn catch(foe: GameMon, turns: usize, with: impl FnOnce(&mut Game)) -> Caught {
    catch_seeded(7, foe, turns, with)
}

/// [`catch`] with this battle seed (the wild one's roll comes from it).
fn catch_seeded(seed: u64, foe: GameMon, turns: usize, with: impl FnOnce(&mut Game)) -> Caught {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(SETUP_WILD, RULE_SINGLE, CLIENTS_TWO);
    setup.seed = Some(seed);
    let mut host = Host::new(&engine, &data, setup).unwrap();
    host.set_take_items(true);
    let mut plan = vec![vec![Act::Fight(1, 1)]; turns];
    plan.push(vec![Act::Item(MASTER_BALL, 0, 0)]);
    let id = foe.id;
    let mut game = Game::new(vec![tepig()], vec![foe], 1, plan);
    with(&mut game);
    let (result, mons) = game.run(&mut host);
    let log = host.take_log().join("\n");
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    let end = mons.into_iter().find(|m| m.id == id).expect("the caught one's end values");
    Caught { writes: host.take_set_writes(), rolls: host.take_affix_writes(), end, log }
}

/// PP used, slot by slot.
fn used(full: &[(u16, u8)], end: &EndMon) -> Vec<u8> {
    (0..4).map(|k| full.get(k).map_or(0, |m| m.1) - end.pp[k]).collect()
}

#[test]
fn with_four_moves_the_oldest_makes_room() {
    let caught = catch(patrat(&FOUR), 3, |_| ());
    // Game memory: all four with full PP, once (the parties are read at two waits), and which one went
    assert_eq!(caught.writes.len(), 1, "{}", caught.log);
    let write = &caught.writes[0];
    assert_eq!((write.pid, write.made_room), (pid_of(12), Some(TACKLE)));
    assert_eq!(write.set.moves, FOUR_WITH_MOONBLAST);
    assert_eq!((write.set.item, write.set.ability), (None, None), "nothing but its moves");
    // the catch: the moves from that record, the engine's PP: three turns used three
    assert_eq!(caught.end.flags, END_MON_HP | END_MON_PP | END_MON_MOVES, "{}", caught.log);
    let used = used(&FOUR_WITH_MOONBLAST, &caught.end);
    assert_eq!(used.iter().sum::<u8>(), 3, "{used:?}\n{}", caught.log);
}

#[test]
fn a_free_slot_takes_the_move_and_none_goes() {
    let known = &FOUR[..2];
    let caught = catch(patrat(known), 2, |_| ());
    let after = [FOUR[0], FOUR[1], (MOONBLAST, 15)];
    assert_eq!(caught.writes.len(), 1, "{}", caught.log);
    assert_eq!((caught.writes[0].made_room, &caught.writes[0].set.moves[..]), (None, &after[..]));
    let used = used(&after, &caught.end);
    assert_eq!(used.iter().sum::<u8>(), 2, "{used:?}\n{}", caught.log);
    assert_eq!(caught.end.pp[3], 0, "no fourth move");
}

#[test]
fn its_only_attack_stays() {
    let known = [(TACKLE, 35), (GROWL, 40), (PROTECT, 10), (TRANSFORM, 10)];
    let caught = catch(patrat(&known), 0, |_| ());
    assert_eq!(caught.writes[0].made_room, Some(GROWL), "the oldest that isn't its only attack");
    assert_eq!(caught.writes[0].set.moves, [(TACKLE, 35), (MOONBLAST, 15), (PROTECT, 10), (TRANSFORM, 10)]);
}

#[test]
fn the_engine_battles_with_the_taught_move() {
    // Moonblast is all it can do with PP left: the engine must know it, in the slot the record gets
    let known = FOUR.map(|(id, pp)| (id, if id == TACKLE { pp } else { 0 }));
    let caught = catch(patrat(&known), 2, |_| ());
    assert_eq!(caught.end.pp, [13, 0, 0, 0], "{}", caught.log);
}

#[test]
fn a_transformed_ditto_keeps_its_own_moves() {
    let ditto = GameMon { moves: vec![(TRANSFORM, 10)], affixes: by_mew(), ..mon(12, 132, 48, 20, 7, &[]) };
    let caught = catch(ditto, 4, |_| ());
    let after = [(TRANSFORM, 10), (MOONBLAST, 15)];
    assert_eq!(caught.writes[0].set.moves, after);
    // (what it copied is used up with the copy's own PP; its own only until it transformed)
    let used = used(&after, &caught.end);
    assert_eq!((used[0], &used[2..]), (1, &[0, 0][..]), "{used:?}\n{}", caught.log);
    assert!(used[1] <= 3, "{used:?}");
}

#[test]
fn a_hand_set_is_left_alone() {
    // Floccesy Woods' shaking grass: the area file gives a Spiritomb its four moves
    let names = duo_engine::names::Names::builtin().unwrap();
    let set = duo_engine_host::dungeons::for_zone(220).unwrap().rustling_set("Spiritomb").unwrap().clone();
    let ids: Vec<u16> = set.moves.iter().map(|m| names.moves.id(m).unwrap()).collect();
    let by_hand = Holder {
        species: 442,
        pid: pid_of(12),
        nature: set.nature.unwrap(),
        moves: ids[..].try_into().unwrap(),
        own_set: true,
        own_types: &[7, 16], // Ghost, Dark
        ..Default::default()
    };
    // a battle seed that would have Mew teach it one, were its moves the game's
    let odds = party_tier::odds(Row::Strong, Default::default());
    let seed = seed_for(&Holder { own_set: false, ..by_hand }, odds);
    let caught = catch_seeded(seed, mon(12, 442, 50, 17, 39, &[TACKLE]), 0, |game| {
        game.zone = Some(220);
        game.strong_wild = true;
    });
    assert_eq!(caught.writes.len(), 1, "{}", caught.log);
    assert_eq!(caught.writes[0].made_room, None);
    assert_eq!(caught.writes[0].set.moves.iter().map(|m| m.0).collect::<Vec<_>>(), ids);
    assert!(!caught.log.contains("taught by Mew"), "{}", caught.log);
    // what the battle rolled is this holder's roll with those dice: so the seed above is the right one
    let roll = affixes::roll_with(&by_hand, dice_of(seed, pid_of(12)), odds);
    assert!(roll.taught_move().is_none());
    let rolls: Vec<(u32, Affixes)> = if roll.is_plain() { vec![] } else { vec![(pid_of(12), roll)] };
    assert_eq!(caught.rolls, rolls, "{}", caught.log);
}

/// The dice a battle with this seed rolls a wild Pokémon's affixes with (host.rs `assign_affixes`).
fn dice_of(seed: u64, pid: u32) -> u64 {
    seed ^ u64::from(pid).wrapping_mul(0x9E37_79B9_7F4A_7C15)
}

/// The first battle seed whose roll for this Pokémon is "Taught by Mew".
fn seed_for(holder: &Holder, odds: &party_tier::Odds) -> u64 {
    let taught =
        |&seed: &u64| affixes::roll_with(holder, dice_of(seed, holder.pid), odds).taught_move().is_some();
    (1..).find(taught).unwrap()
}

#[test]
fn with_affixes_off_it_is_an_ordinary_pokemon() {
    let caught = catch(patrat(&FOUR), 1, |game| game.affixes_off = true);
    assert!(caught.writes.is_empty(), "{:?}", caught.writes);
    assert_eq!(caught.end.flags, END_MON_HP, "an ordinary catch: only its HP");
}

#[test]
fn the_link_says_which_move_made_room_until_the_next_battle() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let ready = EngineState::Ready(&engine, &data);
    let ball = vec![vec![Act::Item(MASTER_BALL, 0, 0)]];
    let game = Game::new(vec![tepig()], vec![patrat(&FOUR)], 1, ball);
    let mut ds = Ds::new(game, SETUP_WILD, RULE_SINGLE);
    let mut link = Link::new(LinkSettings { seed: Some(7), ..LinkSettings::default() });
    let pid = pid_of(12);
    assert_eq!(link.made_room(pid), None);
    ds.start_battle();
    ds.frames_until(&mut link, ready, 5000, |ds, _| !matches!(ds.phase, Phase::Ask | Phase::Relayed));
    // the foe's record in Game memory has the four, and the link knows which one went
    let record = read_record(&ds, RECORDS + 0x100 * 6, true).expect("still a record");
    assert_eq!(record.moves, FOUR_WITH_MOONBLAST.map(|m| m.0));
    assert_eq!(link.made_room(pid), Some(TACKLE));
    assert_eq!(link.made_room(pid_of(0)), None, "ours gave up none");
    // the caught screen asks after the battle; the next one starts afresh
    ds.leave_battle();
    ds.frame(&mut link, ready, duo_engine_host::link::Mode::Engine);
    assert_eq!(link.made_room(pid), Some(TACKLE));
    ds.start_battle();
    ds.frame(&mut link, ready, duo_engine_host::link::Mode::Script);
    assert_eq!(link.made_room(pid), None);
}

// --- a battle together -----------------------------------------------------------------------------

/// The wild Lillipup (ID 13) both games have.
fn lillipup() -> pair::GameMon {
    pair::GameMon { moves: FOUR.to_vec(), ..pair::lillipup(13, 4) }
}

/// The Pretend pair's PID of it (pair.rs `GameMon::bytes`: by species).
const LILLIPUP_PID: u32 = 0x0102_0304 + 506;

/// A battle seed whose roll for that Lillipup is "Taught by Mew", and the roll.
fn mews_seed() -> (u64, Affixes) {
    let odds = party_tier::odds(Row::Route, Default::default());
    let moves = FOUR.map(|m| m.0);
    let holder = Holder { species: 506, pid: LILLIPUP_PID, moves, own_types: &[0], ..Default::default() };
    let seed = seed_for(&holder, odds);
    (seed, affixes::roll_with(&holder, dice_of(seed, LILLIPUP_PID), odds))
}

#[test]
fn a_guest_that_catches_it_keeps_the_taught_move() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let (seed, roll) = mews_seed();
    let mut setup = HostSetup::new(SETUP_WILD, RULE_DOUBLE, CLIENTS_ALLY);
    setup.seed = Some(seed);
    let remote = RemoteSetup { kind: RemoteKind::Together, level50: true, guest_cap: Default::default() };
    let mut host = Host::new_remote(&engine, &data, setup, remote).unwrap();
    host.set_take_items(true);
    host.set_guest_affixes(true);
    let mut guest = Guest::new();
    let wild = || vec![pair::patrat(12, 4), lillipup()];
    let ours = |id, partner| {
        let (tepig, snivy) = (pair::tepig(id, 20), pair::snivy(partner, 20));
        (tepig, snivy)
    };
    let (host_tepig, snivy_there) = ours(0, 6);
    let (tepig_there, guest_snivy) = ours(6, 0);
    // a turn of Growl and Leer, then the guest's ball at the Lillipup (battle position 3)
    let mut hg = pair::Game::together(vec![host_tepig], wild(), vec![snivy_there], vec![1]);
    let mut gg = pair::Game::together(vec![guest_snivy], wild(), vec![tepig_there], vec![1]);
    gg.balls = vec![None, Some((MASTER_BALL, 3))];
    let (mut host_writes, mut guest_writes) = (Vec::new(), Vec::new());
    shared::run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        host_writes.extend(host.take_set_writes());
        guest_writes.extend(guest.take_set_writes());
    });
    let log = host.take_log().join("\n");
    // both games write the same four moves into their own copies, each once
    let taught = roll.taught_move();
    assert_eq!(host_writes.len(), 1, "{host_writes:?}\n{log}");
    assert_eq!(guest_writes, host_writes, "{log}");
    let write = &guest_writes[0];
    assert_eq!((write.pid, write.made_room), (LILLIPUP_PID, Some(TACKLE)));
    assert_eq!(Some(write.set.moves[0].0), taught);
    assert_eq!(write.set.moves[1..], FOUR[1..], "the other three are its own");
    // the guest's end: the moves from its record, with the engine's PP after one turn
    let (result, _, mons) = shared::end_of(&gg);
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    let end = mons.iter().find(|m| m.id == 13).expect("its Lillipup");
    assert_eq!(end.flags, END_MON_HP | END_MON_PP | END_MON_MOVES, "{log}");
    let used = used(&write.set.moves, end);
    assert_eq!(used.iter().sum::<u8>(), 1, "{used:?}\n{log}");
    assert!(!shared::end_of(&hg).2.iter().any(|m| m.id == 13), "the host's game stores none");
}

#[test]
fn a_piece_that_comes_twice_is_written_once() {
    let write = duo_engine_host::wire::AffixWrite {
        pid: LILLIPUP_PID,
        affixes: by_mew(),
        moves: FOUR_WITH_MOONBLAST.to_vec(),
        made_room: Some(TACKLE),
    };
    let piece = Body::Affixes { view: vec![], writes: vec![write], synced: vec![] }.to_text();
    let mut guest = Guest::new();
    guest.receive(&piece).unwrap();
    guest.receive(&piece).unwrap();
    assert_eq!(guest.take_affix_writes().len(), 1);
    let sets = guest.take_set_writes();
    assert_eq!(sets.len(), 1);
    assert_eq!((sets[0].made_room, &sets[0].set.moves[..]), (Some(TACKLE), &FOUR_WITH_MOONBLAST[..]));
    guest.receive(&piece).unwrap();
    assert!(guest.take_set_writes().is_empty());
}
