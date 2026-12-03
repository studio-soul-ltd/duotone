//! **Battles together** and **VS battles** (Engine 5): the host's engine, two pretend games.
//!
//! Each `Game` pretends one DS: its relay and its battle clients, with its own client numbers
//! and its own Pokémon IDs (the same Pokémon has different IDs on the two games: the host's lead
//! is ID 0 on the host's game and ID 6, the partner's client, on the guest's). The host's game is
//! driven by a [`Host`] (with the engine), the guest's by a [`Guest`]; the pieces between them
//! go through a pretend network ([`Net`]) that can drop out, or through the real co-op relay
//! (the last test). Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine::affixes::Affixes;
use duo_engine::party::{MoveSlot, PartyMon, Stats, Status};
use duo_engine_host::Guest;
use duo_engine_host::gamemon::PartyBytes;
use duo_engine_host::host::*;
use duo_engine_host::scq::{self, id::*};

// --- a pretend game --------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct GameMon {
    id: u8,
    species: u16,
    level: u8,
    max_hp: u16,
    hp: u16,
    ability: u16,
    moves: Vec<(u16, u8)>,
    gender: u8,
    /// Engine 9: its rarity and affixes as kept in its own data.
    affixes: Affixes,
}

fn hp(base: u32, level: u32) -> u16 {
    ((2 * base + 31) * level / 100 + level + 10) as u16
}

fn mon(id: u8, species: u16, base_hp: u32, level: u8, ability: u16, moves: &[u16]) -> GameMon {
    let max_hp = hp(base_hp, u32::from(level));
    GameMon {
        id,
        species,
        level,
        max_hp,
        hp: max_hp,
        ability,
        moves: moves.iter().map(|&m| (m, 30)).collect(),
        gender: 0,
        affixes: Affixes::default(),
    }
}

impl GameMon {
    fn bytes(&self) -> MonBytes {
        let mut b = vec![0u8; 0x224];
        b[0xC..0xE].copy_from_slice(&self.species.to_le_bytes());
        b[0xE..0x10].copy_from_slice(&self.max_hp.to_le_bytes());
        b[0x10..0x12].copy_from_slice(&self.hp.to_le_bytes());
        b[0x16..0x18].copy_from_slice(&self.ability.to_le_bytes());
        b[0x18] = self.level;
        b[0x19] = self.id;
        for (k, (m, pp)) in self.moves.iter().enumerate() {
            b[0x104 + 14 * k..0x106 + 14 * k].copy_from_slice(&m.to_le_bytes());
            b[0x106 + 14 * k] = *pp;
        }
        let party = PartyMon {
            species: self.species,
            level: self.level,
            gender: self.gender,
            ability: self.ability,
            moves: self.moves.iter().map(|&(id, pp)| MoveSlot { id, pp, pp_ups: 0 }).collect(),
            ivs: Stats::all(31),
            hp: self.hp,
            friendship: 70,
            ball: 4,
            status: Status::None,
            affixes: self.affixes.clone(),
            ..Default::default()
        };
        let raw =
            PartyBytes::from_party_mon(0x0102_0304 + u32::from(self.species), &party, self.max_hp).encode();
        MonBytes { battle_mon: b, party: raw.to_vec() }
    }
}

const TACKLE: u16 = 33;
const GROWL: u16 = 45;
const EMBER: u16 = 52;
const PROTECT: u16 = 182;

fn tepig(id: u8, level: u8) -> GameMon {
    mon(id, 498, 65, level, 66, &[TACKLE, GROWL, EMBER, PROTECT])
}
fn snivy(id: u8, level: u8) -> GameMon {
    mon(id, 495, 45, level, 65, &[TACKLE, 43, 22, 74])
}
fn oshawott(id: u8, level: u8) -> GameMon {
    mon(id, 501, 55, level, 67, &[TACKLE, 39, 55, 117]) // Tackle, Tail Whip, Water Gun, Bide
}
fn patrat(id: u8, level: u8) -> GameMon {
    mon(id, 504, 45, level, 50, &[TACKLE])
}
fn lillipup(id: u8, level: u8) -> GameMon {
    mon(id, 506, 45, level, 72, &[TACKLE, 43]) // Vital Spirit
}
fn pidove(id: u8, level: u8) -> GameMon {
    mon(id, 519, 50, level, 145, &[16, 45]) // Big Pecks: Gust, Growl
}
fn purrloin(id: u8, level: u8) -> GameMon {
    mon(id, 509, 41, level, 7, &[10, 45]) // Limber: Scratch, Growl
}
fn cottonee(id: u8, level: u8) -> GameMon {
    GameMon { gender: 1, ..mon(id, 546, 40, level, 158, &[75, 584, 78, 73]) }
}

/// One DS: the relay and the battle clients.
struct Game {
    /// Per client index, its party (as the game built it), each Pokémon with this game's ID.
    mons: Vec<Vec<GameMon>>,
    order: Vec<Vec<usize>>,
    shown: Vec<Option<usize>>,
    /// Per client, its battle positions (its places, left to right).
    positions: Vec<Vec<u8>>,
    mask: u32,
    wait_seq: u32,
    answers: Vec<Vec<u8>>,
    /// Our player's plan: a move slot per turn (after it: the first move); Fight at position 1.
    plan: Vec<usize>,
    turn: usize,
    commands: Vec<u32>,
    /// Every command 5 / 6's positions.
    replace_asked: Vec<Vec<u8>>,
    end: Option<Request>,
    detached: bool,
    level_cap: u32,
    /// Every `45 Experience` (ID, amount).
    exp_shown: Vec<(u32, u32)>,
    arranged: Vec<Vec<u8>>,
    levelled: bool,
}

impl Game {
    /// A battle together: us (client 0, position 0), the foe (client 1, two places), our partner
    /// (client 2, position 2).
    fn together(ours: Vec<GameMon>, foes: Vec<GameMon>, partner: Vec<GameMon>, plan: Vec<usize>) -> Self {
        Game::new(vec![ours, foes, partner], vec![vec![0], vec![1, 3], vec![2]], CLIENTS_TOGETHER, plan)
    }

    /// A VS battle: us (client 0, two places), the other player (client 1).
    fn versus(ours: Vec<GameMon>, theirs: Vec<GameMon>, plan: Vec<usize>) -> Self {
        Game::new(vec![ours, theirs], vec![vec![0, 2], vec![1, 3]], CLIENTS_TWO, plan)
    }

    fn new(mons: Vec<Vec<GameMon>>, positions: Vec<Vec<u8>>, mask: u32, plan: Vec<usize>) -> Self {
        let n = mons.len();
        Game {
            order: mons.iter().map(|m| (0..m.len()).collect()).collect(),
            mons,
            shown: vec![None; n],
            positions,
            mask,
            wait_seq: 1,
            answers: vec![vec![]; n],
            plan,
            turn: 0,
            commands: vec![],
            replace_asked: vec![],
            end: None,
            detached: false,
            level_cap: 100,
            exp_shown: vec![],
            arranged: vec![],
            levelled: false,
        }
    }

    fn done(&self) -> bool {
        self.end.is_some() || self.detached
    }

    fn client_of(&self, pos: u8) -> usize {
        self.positions.iter().position(|p| p.contains(&pos)).expect("a position of this battle")
    }

    fn snapshot(&self) -> Snapshot {
        let mut s = Snapshot {
            state: STATE_WAIT_HOST,
            wait_seq: self.wait_seq,
            client_mask: self.mask,
            data_max: 3000,
            level_cap: self.level_cap,
            version: 4,
            ..Default::default()
        };
        for c in 0..self.mons.len() {
            s.answers[c] = Answer { answered: true, data: self.answers[c].clone() };
            let shown = self.shown[c].unwrap_or(self.mons[c].len());
            s.mons[c] = self.mons[c].iter().take(shown).map(GameMon::bytes).collect();
        }
        s
    }

    fn by_id(&mut self, id: u32) -> &mut GameMon {
        self.mons
            .iter_mut()
            .flatten()
            .find(|m| u32::from(m.id) == id)
            .unwrap_or_else(|| panic!("no Pokémon with ID {id} on this game"))
    }

    /// Carries out one request, as the relay and the clients would.
    fn apply(&mut self, request: Request) {
        match request {
            Request::Send { cmd: RELAY_ARRANGE, data, .. } => {
                for c in 0..self.mons.len() {
                    let count = usize::from(data[8 * c]);
                    if count == 0 {
                        continue;
                    }
                    let all = self.mons[c].len();
                    let order: Vec<usize> =
                        data[8 * c + 1..8 * c + 1 + all].iter().map(|&k| usize::from(k)).collect();
                    self.mons[c] = order.iter().map(|&k| self.mons[c][k].clone()).collect();
                    self.order[c] = (0..all).collect();
                    self.shown[c] = Some(count);
                }
                self.arranged.push(data);
                self.wait_seq += 1;
            }
            Request::Send { cmd: RELAY_MONS, data, .. } => {
                for e in data[4..].chunks(20).take(usize::from(data[0])) {
                    let m = &mut self.mons[usize::from(e[0])][usize::from(e[1])];
                    m.level = e[2];
                    m.max_hp = u16::from_le_bytes([e[4], e[5]]);
                    m.hp = u16::from_le_bytes([e[6], e[7]]);
                }
                self.levelled = true;
                self.wait_seq += 1;
            }
            Request::Send { cmd, data, mask } => {
                self.play(cmd, &data, mask);
                self.wait_seq += 1;
            }
            Request::TakeItem { .. } | Request::GiveItem { .. } => self.wait_seq += 1,
            end @ Request::End { .. } => self.end = Some(end),
            Request::Detach { .. } => self.detached = true,
        }
    }

    fn play(&mut self, cmd: u32, data: &[u8], mask: u32) {
        self.commands.push(cmd);
        self.answers = vec![vec![0; 4]; self.mons.len()];
        match cmd {
            ACMD_SERVER_COMMANDS => {
                for (c, args) in scq::decode(data).expect("the clients read every command") {
                    match c {
                        SUBTRACT_HP => {
                            let m = self.by_id(args[0]);
                            assert!(u32::from(m.hp) >= args[1], "HP below 0: {args:?}");
                            m.hp -= args[1] as u16;
                        }
                        ADD_HP => {
                            let m = self.by_id(args[0]);
                            m.hp = (m.hp + args[1] as u16).min(m.max_hp);
                        }
                        SWITCH_IN => {
                            let (client, place, member) =
                                (args[0] as usize, args[1] as usize, args[2] as usize);
                            self.order[client].swap(place, member);
                        }
                        EXPERIENCE => {
                            let _ = self.by_id(args[0]); // EXP only for this game's own Pokémon
                            self.exp_shown.push((args[0], args[1]));
                        }
                        _ => {}
                    }
                }
            }
            ACMD_CHOOSE => {
                let slot = self.plan.get(self.turn).copied().unwrap_or(0);
                self.turn += 1;
                let mut answer = Vec::new();
                for p in 0..self.positions[0].len() {
                    let m = &self.mons[0][self.order[0][p]];
                    let act = if m.hp == 0 {
                        0
                    } else {
                        1 | 1 << 4 | u32::from(m.moves[slot.min(m.moves.len() - 1)].0) << 7
                    };
                    answer.extend(act.to_le_bytes());
                }
                self.answers[0] = answer;
                // the AI clients (asked only when there's no mask): their first move at our side
                if mask == 0 {
                    for c in 1..self.mons.len() {
                        let mut a = Vec::new();
                        for p in 0..self.positions[c].len() {
                            let mv = self.order[c].get(p).map_or(TACKLE, |&k| self.mons[c][k].moves[0].0);
                            a.extend((1u32 | u32::from(mv) << 7).to_le_bytes());
                        }
                        self.answers[c] = a;
                    }
                }
            }
            ACMD_REPLACE | ACMD_CHANGE => {
                self.replace_asked.push(data.to_vec());
                let mut answers = vec![Vec::new(); self.mons.len()];
                let mut taken: Vec<Vec<usize>> = vec![Vec::new(); self.mons.len()];
                for &pos in data {
                    let c = self.client_of(pos);
                    let places = self.positions[c].len();
                    let shown = self.shown[c].unwrap_or(self.mons[c].len());
                    let plate = (places..shown)
                        .find(|&k| self.mons[c][self.order[c][k]].hp > 0 && !taken[c].contains(&k));
                    let act = match plate {
                        Some(k) => {
                            taken[c].push(k);
                            3 | (k as u32) << 7
                        }
                        None => SWITCH_NOBODY | 3,
                    };
                    answers[c].extend(act.to_le_bytes());
                }
                for (c, a) in answers.into_iter().enumerate() {
                    if !a.is_empty() {
                        self.answers[c] = a;
                    }
                }
            }
            _ => {}
        }
    }

    /// This game's own Pokémon's HP by species (client 0).
    fn own_hp(&self) -> Vec<(u16, u16)> {
        self.mons[0].iter().map(|m| (m.species, m.hp)).collect()
    }

    /// The partner's Pokémon's HP by species as this game shows them (a client of its own).
    fn hp_of(&self, client: usize) -> Vec<(u16, u16)> {
        self.mons[client].iter().map(|m| (m.species, m.hp)).collect()
    }
}

// --- the network between the two games --------------------------------------------------------

/// The pieces between the host and the guest, in this process (the last test uses the real
/// co-op relay instead).
#[derive(Default)]
struct Net {
    /// The guest's connection is down: everything sent either way is lost.
    down: bool,
    to_guest: usize,
    to_host: usize,
}

/// One frame of both games: each relay's request, then the pieces across.
fn frame(host: &mut Host<'_>, hg: &mut Game, guest: &mut Guest, gg: &mut Game, net: &mut Net) {
    if !hg.done()
        && let Some(r) = host.step(&hg.snapshot())
    {
        hg.apply(r);
    }
    for b in host.take_outgoing() {
        net.to_guest += 1;
        if !net.down {
            guest.receive(&b).unwrap();
        }
    }
    if !gg.done()
        && let Some(r) = guest.step(&gg.snapshot())
    {
        gg.apply(r);
    }
    for b in guest.take_outgoing() {
        net.to_host += 1;
        if !net.down {
            host.receive(&b).unwrap();
        }
    }
}

fn shared<'e>(engine: &'e Engine, data: &'e HostData, battle_type: u32, kind: RemoteKind) -> Host<'e> {
    let mask = if kind == RemoteKind::Together { CLIENTS_TOGETHER } else { CLIENTS_TWO };
    let mut setup = HostSetup::new(battle_type, RULE_DOUBLE, mask);
    setup.seed = Some(11);
    let mut h = Host::new_remote(engine, data, setup, RemoteSetup { kind, level50: true }).unwrap();
    h.set_take_items(true);
    h
}

/// Runs both games to their ends (or `limit` frames), calling `each` before every frame.
fn run(
    host: &mut Host<'_>,
    hg: &mut Game,
    guest: &mut Guest,
    gg: &mut Game,
    mut each: impl FnMut(usize, &mut Host<'_>, &mut Guest, &mut Net),
) -> Net {
    let mut net = Net::default();
    for f in 0..20_000 {
        each(f, host, guest, &mut net);
        frame(host, hg, guest, gg, &mut net);
        if hg.done() && gg.done() {
            return net;
        }
    }
    panic!(
        "the battle never ended\nhost: {}\nguest: {}",
        host.take_log().join("\n"),
        guest.take_log().join("\n")
    );
}

fn end_of(g: &Game) -> (u32, u32, Vec<EndMon>) {
    match g.end.clone() {
        Some(Request::End { result, flags, mons, .. }) => (result, flags, mons),
        other => panic!("no end request: {other:?} (detached {})", g.detached),
    }
}

/// The host's choices for our side's one engine player.
fn our_choices(h: &Host<'_>) -> Vec<String> {
    h.choices.iter().filter_map(|c| c.strip_prefix("me: ").map(str::to_owned)).collect()
}

// --- the tests ----------------------------------------------------------------------------------

#[test]
fn a_wild_battle_together_on_both_games() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    // the host's game: the host's party (IDs 0-), the wild pair (12-), the guest's party as the
    // partner (6-); the guest's game: its own party (0-), the same wild pair, the host's (6-)
    let host_party = || vec![tepig(0, 20), cottonee(1, 20)];
    let guest_party = || vec![snivy(0, 20), oshawott(1, 20)];
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let mut hg = Game::together(host_party(), wild(), with_ids(guest_party(), 6), vec![1, 0]);
    let mut gg = Game::together(guest_party(), wild(), with_ids(host_party(), 6), vec![1, 0]);
    gg.level_cap = 18; // the guest's own cap: its Pokémon earn no EXP (they're past it)
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");

    // the first turn: the host's Growl and the guest's Leer, one engine choice for our side
    let ours = our_choices(&host);
    assert!(ours[0].contains(';'), "one choice for both places: {ours:?}\n{log}");
    assert_eq!(ours[0], "move 1;move 1", "Growl and Leer: no target to name\n{log}");
    // both games played the same: command 1, the opening, each turn
    let cmds = |g: &Game| g.commands.iter().filter(|&&c| c == ACMD_CHOOSE).count();
    assert_eq!(cmds(&hg), cmds(&gg), "both games were asked every turn\n{log}");
    // the end on both games: each its own Pokémon, by its own IDs, with the HP its game shows
    let (hr, hf, hm) = end_of(&hg);
    let (gr, gf, gm) = end_of(&gg);
    assert_eq!(hr, gr, "the same result");
    assert!(hr == RESULT_WON || hr == RESULT_LOST, "{log}");
    assert!(hf & END_COPY_CLIENTS != 0 && gf & END_COPY_CLIENTS != 0);
    let ids = |m: &[EndMon]| m.iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(ids(&hm), [0, 1], "the host's game writes back the host's Pokémon");
    assert_eq!(ids(&gm), [0, 1], "the guest's game writes back the guest's, by its own IDs");
    for (end, game) in [(&hm, &hg), (&gm, &gg)] {
        for e in end.iter() {
            assert_eq!(
                e.hp,
                game.mons[0].iter().find(|m| m.id == e.id).unwrap().hp,
                "HP as its game showed it"
            );
        }
    }
    // the two games showed the same battle: the partner's Pokémon's HP on each game is that
    // player's own
    assert_eq!(hg.hp_of(2), gg.own_hp(), "the guest's Pokémon on the host's game\n{log}");
    assert_eq!(gg.hp_of(2), hg.own_hp(), "the host's Pokémon on the guest's game\n{log}");
    assert_eq!(hg.hp_of(1), gg.hp_of(1), "the wild Pokémon on both");
    // EXP only on each game for its own Pokémon (the guest is past its cap: none on its game)
    if hr == RESULT_WON {
        assert!(hg.exp_shown.iter().all(|e| e.0 < 6), "{:?}", hg.exp_shown);
        assert!(gg.exp_shown.is_empty(), "the guest's level cap: nothing shown {:?}", gg.exp_shown);
    }
    assert!(host.finished() && guest.finished());
}

#[test]
fn the_host_ends_without_waiting_for_the_guests_end() {
    // the guest never answers its end request (its relay's battle is over); the host's own end
    // must not wait for that answer (in game it waited for the 2-minute time limit, 2026-11-30)
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    host.set_timeout(0); // (no time limit: a wait for the guest's end would never end)
    let mut guest = Guest::new();
    let mut hg =
        Game::together(vec![tepig(0, 20)], vec![patrat(12, 2), lillipup(13, 2)], vec![snivy(6, 20)], vec![0]);
    let mut gg =
        Game::together(vec![snivy(0, 20)], vec![patrat(12, 2), lillipup(13, 2)], vec![tepig(6, 20)], vec![0]);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    assert!(hg.end.is_some() && gg.end.is_some(), "both games got their end");
}

#[test]
fn a_trainer_battle_together_with_its_whole_team_and_a_guests_replacement() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_TRAINER, RemoteKind::Together);
    host.set_foe(Some(164), false);
    let mut guest = Guest::new();
    // the guest's lead is at 1 HP: it faints and the guest's own party screen picks Oshawott;
    // the host brings four (only the first three come)
    let host_party = || vec![tepig(0, 25), cottonee(1, 25), purrloin(2, 25), pidove(3, 25)];
    let guest_party = || {
        let mut weak = snivy(0, 25);
        weak.hp = 1;
        vec![weak, oshawott(1, 25)]
    };
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    // one trainer, three Pokémon, two out: its whole team (no dealing out)
    let trainer = || vec![patrat(12, 12), lillipup(13, 12), purrloin(14, 12)];
    let mut hg = Game::together(host_party(), trainer(), with_ids(guest_party(), 6), vec![2, 1]);
    let mut gg = Game::together(guest_party(), trainer(), with_ids(host_party(), 6), vec![0, 0]);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");

    // three each: the host's four became three on both games (the relay's arrange)
    assert_eq!(hg.arranged.len(), 1, "{log}");
    assert_eq!(hg.shown[0], Some(3), "the host's game shows its three");
    assert_eq!(gg.shown[2], Some(3), "the guest's game shows the host's three too");
    // the guest's lead fainted: its game asked for its own place (position 0), the host's for
    // the partner's (2); the engine got the guest's pick (Oshawott: team slot 3, the leads first)
    assert!(gg.replace_asked.iter().any(|p| p.contains(&0)), "{:?}\n{log}", gg.replace_asked);
    assert!(hg.replace_asked.iter().any(|p| p.contains(&2)), "{:?}\n{log}", hg.replace_asked);
    assert!(our_choices(&host).iter().any(|c| c == "switch 3"), "{:?}\n{log}", host.choices);
    let (hr, _, hm) = end_of(&hg);
    let (gr, _, gm) = end_of(&gg);
    assert_eq!(hr, gr);
    assert!(hr == RESULT_WON || hr == RESULT_LOST, "{log}");
    assert_eq!(hm.len(), 3, "the host's three (the fourth sat out: the relay writes it back unchanged)");
    assert_eq!(gm.len(), 2);
    assert_eq!(gm.iter().find(|m| m.id == 0).unwrap().hp, 0, "the guest's Snivy fainted, on its own game");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "{log}");
    assert_eq!(
        gg.hp_of(2).iter().take(3).cloned().collect::<Vec<_>>(),
        hg.own_hp().into_iter().take(3).collect::<Vec<_>>()
    );
}

#[test]
fn the_guest_drops_and_rejoins() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    // Growl for a while, so the battle lasts through the drop
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let plan = vec![1; 8];
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), with_ids(vec![snivy(0, 14)], 6), plan.clone());
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), with_ids(vec![tepig(0, 14)], 6), plan);
    let mut dropped_at = None;
    let mut back_at = None;
    run(&mut host, &mut hg, &mut guest, &mut gg, |f, host, guest, net| {
        let turns = host.choices.iter().filter(|c| c.starts_with("me: ")).count();
        if dropped_at.is_none() && turns == 2 {
            // the guest's Wi-Fi drops: everything either way is lost; the relay tells the host
            net.down = true;
            host.set_guest_away(true);
            dropped_at = Some(f);
        }
        if dropped_at.is_some() && back_at.is_none() && turns == 5 {
            // back within 120 s: the guest's client rejoins and asks for what it missed
            net.down = false;
            guest.resume();
            back_at = Some(f);
        }
    });
    let log = host.take_log().join("\n");
    assert!(dropped_at.is_some() && back_at.is_some(), "{log}");
    let ours = our_choices(&host);
    // while it was away its Pokémon passed; after the rejoin it chose again
    assert!(ours.iter().any(|c| c.ends_with("pass")), "the guest's Pokémon idled: {ours:?}\n{log}");
    let first_pass = ours.iter().position(|c| c.ends_with("pass")).unwrap();
    assert!(
        ours[first_pass..].iter().any(|c| c.split(';').count() == 2 && !c.ends_with("pass")),
        "the guest chose again: {ours:?}\n{log}"
    );
    // the guest's game caught up: it played what it missed, so it shows the same battle
    let (hr, _, _) = end_of(&hg);
    let (gr, _, gm) = end_of(&gg);
    assert_eq!(hr, gr, "{log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "{log}\n{}", guest.take_log().join("\n"));
    assert_eq!(hg.hp_of(1), gg.hp_of(1));
    assert_eq!(gm[0].hp, gg.mons[0][0].hp);
}

#[test]
fn the_host_drops_and_rejoins() {
    // The HOST's Wi-Fi drops (2026-11-30, Engine 5 "host rejoin"): its engine never stops. Its game
    // sees its own connection go and marks the guest away (the guest's answers can't reach it);
    // everything either way is lost meanwhile. When the host is back in the room the guest's game
    // hears it and asks for everything from its next request (`resume`), as after its own drop.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], vec![1; 8]);
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], vec![1; 8]);
    let (mut dropped, mut back) = (false, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, net| {
        let turns = host.choices.iter().filter(|c| c.starts_with("me: ")).count();
        if !dropped && turns == 1 {
            net.down = true;
            host.set_guest_away(true); // our own connection is gone
            dropped = true;
        }
        if dropped && !back && turns == 4 {
            net.down = false;
            guest.resume(); // the guest heard the host is back
            back = true;
        }
    });
    let log = host.take_log().join("\n");
    assert!(dropped && back, "{log}");
    let ours = our_choices(&host);
    let first_pass = ours.iter().position(|c| c.ends_with("pass")).expect("the guest's Pokemon idled");
    assert!(
        ours[first_pass..].iter().any(|c| c.split(';').count() == 2 && !c.ends_with("pass")),
        "the guest chose again: {ours:?}\n{log}"
    );
    let (hr, _, _) = end_of(&hg);
    let (gr, _, _) = end_of(&gg);
    assert_eq!(hr, gr, "both games end the same: {log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "the guest's game caught up: {log}");
    assert_eq!(hg.hp_of(1), gg.hp_of(1));
}

#[test]
fn the_host_finishes_alone_during_its_drop_and_the_guest_catches_up() {
    // The host's connection drops and its battle ends before it is back (2026-12-02, Kanban
    // ad9z5fr1: in fast test windows the host won in the 20 s cut). The host is kept after its end
    // while `guest_behind` (melonDS IronEngine "linger"): the guest's late resume still gets
    // everything up to its own end, and then the host may go.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], vec![1; 8]);
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], vec![1; 8]);
    let (mut dropped, mut behind_at_end, mut back) = (false, false, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, net| {
        let turns = host.choices.iter().filter(|c| c.starts_with("me: ")).count();
        if !dropped && turns == 1 {
            net.down = true;
            host.set_guest_away(true);
            dropped = true;
        }
        if dropped && !back && host.winner().is_some() {
            // the host's battle is over; its guest is still at turn 1
            behind_at_end = host.guest_behind();
            net.down = false;
            guest.resume();
            back = true;
        }
    });
    let log = host.take_log().join("\n");
    assert!(dropped && back && behind_at_end, "the guest was behind at the host's end: {log}");
    assert!(!host.guest_behind(), "the guest caught up: {log}");
    let (hr, _, _) = end_of(&hg);
    let (gr, _, _) = end_of(&gg);
    assert_eq!(hr, gr, "both games end the same: {log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "the guest's game caught up: {log}");
}

#[test]
fn the_host_drops_before_the_set_up_answer() {
    // The host's connection drops right after it sent the set-up (2026-11-30, seen in game: the
    // battle's intro is slow): the guest's answer with its Pokémon's IDs is lost. The host waits for
    // it (the battle can't be built without it) instead of ending the battle, and the guest's
    // rejoin sends it again.
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], vec![1; 8]);
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], vec![1; 8]);
    let (mut dropped, mut back) = (None, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |f, host, guest, net| {
        if dropped.is_none() && net.to_guest >= 1 && net.to_host == 0 {
            net.down = true;
            host.set_guest_away(true);
            dropped = Some(f);
        }
        if !back && dropped.is_some_and(|d| f > d + 300) {
            net.down = false;
            guest.resume();
            back = true;
        }
    });
    let log = host.take_log().join("\n");
    assert!(back, "{log}");
    assert!(!hg.detached && !gg.detached, "the battle went on: {log}");
    let (hr, _, _) = end_of(&hg);
    let (gr, _, _) = end_of(&gg);
    assert_eq!(hr, gr, "{log}");
    assert_eq!(hg.hp_of(2), gg.own_hp(), "{log}");
}

#[test]
fn the_host_drops_and_both_end_as_ran() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let wild = || vec![patrat(12, 9), lillipup(13, 9)];
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    // the guest hears that the host has gone: its battle ends as ran away (a detach)
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let mut hg = Game::together(vec![tepig(0, 14)], wild(), vec![with6(snivy(0, 14))], vec![1; 8]);
    let mut gg = Game::together(vec![snivy(0, 14)], wild(), vec![with6(tepig(0, 14))], vec![1; 8]);
    let mut net = Net::default();
    for _ in 0..400 {
        if host.choices.len() >= 2 {
            break;
        }
        frame(&mut host, &mut hg, &mut guest, &mut gg, &mut net);
    }
    guest.host_gone();
    frame(&mut host, &mut hg, &mut guest, &mut gg, &mut net);
    assert!(gg.detached, "the guest's game ends as ran away");
    // the host's own game lost its connection: it ends as ran away too
    host.abandon();
    frame(&mut host, &mut hg, &mut guest, &mut gg, &mut net);
    assert!(hg.detached, "the host's game ends as ran away");
    assert!(host.finished() && guest.finished());
}

#[test]
fn a_vs_battle_with_pick_four_at_level_50() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_TRAINER, RemoteKind::Versus);
    host.set_preview_wait(true);
    let mut guest = Guest::new();
    let six = |from: u8, level: u8| {
        vec![
            tepig(from, level),
            snivy(from + 1, level),
            oshawott(from + 2, level),
            patrat(from + 3, level),
            lillipup(from + 4, level),
            pidove(from + 5, level),
        ]
    };
    let his = || six(0, 30);
    let hers = || six(0, 70);
    let as_foe = |mut p: Vec<GameMon>| {
        for m in p.iter_mut() {
            m.id += 12;
        }
        p
    };
    let mut hg = Game::versus(his(), as_foe(hers()), vec![]);
    let mut gg = Game::versus(hers(), as_foe(his()), vec![]);
    let (mut host_picked, mut guest_picked) = (false, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        if !host_picked && let Some(p) = host.team_preview().filter(|p| p.waiting) {
            assert_eq!((p.pick, p.ours.len(), p.theirs.len()), (4, 6, 6));
            host.set_team_preview(&[1, 0, 2, 3]).unwrap();
            host_picked = true;
        }
        if !guest_picked && let Some(p) = guest.team_preview() {
            // the guest's own screen: its team (with HP), the host's (species only), level 50
            assert_eq!((p.pick, p.ours.len(), p.theirs.len()), (4, 6, 6));
            assert!(p.ours.iter().all(|m| m.max_hp > 0) && p.theirs.iter().all(|m| m.hp == 0 && m.item == 0));
            assert!(p.ours.iter().chain(&p.theirs).all(|m| m.level == VS_LEVEL));
            assert!(guest.set_team_preview(&[0, 0, 1, 2]).is_err(), "a double pick is refused");
            guest.set_team_preview(&[4, 5, 0, 1]).unwrap();
            guest_picked = true;
        }
    });
    let log = host.take_log().join("\n");
    assert!(host_picked && guest_picked, "{log}");
    // level 50 on both games' screens, before the parties were arranged
    for g in [&hg, &gg] {
        assert!(g.levelled, "{log}");
        assert!(g.mons.iter().flatten().all(|m| m.level == VS_LEVEL), "every Pokémon at level 50");
    }
    // the picks, each game with its own client numbers: the host's game shows the host's four as
    // client 0 and the guest's as client 1; the guest's the other way round
    let species = |g: &Game, c: usize| g.mons[c].iter().take(4).map(|m| m.species).collect::<Vec<_>>();
    assert_eq!(species(&hg, 0), [495, 498, 501, 504], "the host's picks, leads first\n{log}");
    assert_eq!(species(&hg, 1), [506, 519, 498, 495], "the guest's picks on the host's game");
    assert_eq!(species(&gg, 0), species(&hg, 1), "the guest's own game: its picks as client 0");
    assert_eq!(species(&gg, 1), species(&hg, 0));
    assert_eq!(hg.shown, [Some(4), Some(4)]);
    // the guest's choices reached the engine as the foe's
    assert!(host.choices.iter().any(|c| c.starts_with("foe: move")), "{:?}\n{log}", host.choices);
    // no rewards, nothing used up: both end as "ran" with nothing written back
    for g in [&hg, &gg] {
        let (result, flags, mons) = end_of(g);
        assert_eq!((result, flags, mons.len()), (RESULT_RAN, 0, 0), "{log}");
        assert!(g.exp_shown.is_empty(), "no EXP in a VS battle");
    }
    let winner = host.winner().expect("someone won");
    assert!(winner == 0 || winner == 1 || winner == -1);
    // the guest heard who won, from its own side
    assert_eq!(guest.winner(), Some(if winner < 0 { None } else { Some(winner == 1) }));
    assert_eq!(hg.hp_of(1), gg.own_hp(), "both games showed the same battle\n{log}");
}

#[test]
fn a_battle_together_over_the_real_co_op_relay() {
    use std::time::{Duration, Instant};
    // the pieces travel as coop `engine_battle` messages through a relay on this machine
    let relay = coop_relay::Server::start("127.0.0.1:0", 2).unwrap();
    let address = format!("127.0.0.1:{}", relay.port());
    let nate = coop_client::Client::connect(&address, "Nate").unwrap();
    let rosa = coop_client::Client::join(&address, "Rosa", nate.room()).unwrap();
    let start = Instant::now();
    while !nate.peers().iter().any(|p| p.name == "Rosa") {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
    }
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let with6 = |mut m: GameMon| {
        m.id = 6;
        m
    };
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let mut hg = Game::together(vec![tepig(0, 20)], wild(), vec![with6(snivy(0, 20))], vec![]);
    let mut gg = Game::together(vec![snivy(0, 20)], wild(), vec![with6(tepig(0, 20))], vec![]);
    let battle = 77;
    let start = Instant::now();
    while !(hg.done() && gg.done()) {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "the battle never ended\n{}",
            host.take_log().join("\n")
        );
        if !hg.done()
            && let Some(r) = host.step(&hg.snapshot())
        {
            hg.apply(r);
        }
        for b in host.take_outgoing() {
            nate.send_engine(battle, &b).unwrap();
        }
        while let Some(m) = rosa.next_engine() {
            assert_eq!(m.battle, battle);
            guest.receive(&m.body).unwrap();
        }
        if !gg.done()
            && let Some(r) = guest.step(&gg.snapshot())
        {
            gg.apply(r);
        }
        for b in guest.take_outgoing() {
            rosa.send_engine(battle, &b).unwrap();
        }
        while let Some(m) = nate.next_engine() {
            host.receive(&m.body).unwrap();
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let (hr, _, _) = end_of(&hg);
    let (gr, _, _) = end_of(&gg);
    assert_eq!(hr, gr);
    assert_eq!(hg.hp_of(2), gg.own_hp());
    drop(nate);
    drop(rosa);
    relay.stop();
}

/// Engine 7: the guest's game gets its own battle panel numbers, worked out by the host from the
/// guest's side; its Mega button goes to the host as it changes.
#[test]
fn the_guest_gets_its_own_panel_numbers() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    host.set_guest_panel(true);
    let mut guest = Guest::new();
    guest.set_host_panels(true);
    let host_party = || vec![tepig(0, 20), cottonee(1, 20)];
    let guest_party = || vec![snivy(0, 20), oshawott(1, 20)];
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    let wild = || vec![patrat(12, 4), lillipup(13, 4)];
    let mut hg = Game::together(host_party(), wild(), with_ids(guest_party(), 6), vec![1, 0]);
    let mut gg = Game::together(guest_party(), wild(), with_ids(host_party(), 6), vec![1, 0]);
    let (mut guest_panels, mut host_panels, mut toggled) = (0, 0, false);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        if let Some(j) = guest.panel_json() {
            let v: serde_json::Value = serde_json::from_str(&j).unwrap();
            let ch = v["choosers"].as_array().unwrap();
            assert!(ch.len() <= 1, "only the guest's own Pokémon: {j}");
            if ch.is_empty() {
                return; // (nothing left to choose against: the battle's last request)
            }
            assert_eq!((ch[0]["place"].as_u64(), ch[0]["pos"].as_u64()), (Some(0), Some(0)));
            assert_eq!(ch[0]["name"], "Snivy", "the guest's Pokémon at its own position 0");
            let at = |pos: u64| {
                v["mons"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|m| m["pos"].as_u64() == Some(pos))
                    .map(|m| m["species"].clone())
            };
            assert_eq!(at(0), Some("snivy".into()));
            assert_eq!(at(2), Some("tepig".into()), "the host's Pokémon is the partner");
            let leer = ch[0]["moves"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["damaging"] == true)
                .expect("a damaging move");
            assert!(
                leer["targets"].as_array().unwrap().iter().any(|t| t["min_pct"].is_number()),
                "ranges: {j}"
            );
            guest_panels += 1;
            if !toggled {
                guest.set_panel_mega(0, true); // (no stone: the numbers stay, the piece goes)
                toggled = true;
            }
        }
        if let Some(j) = host.panel_json() {
            let v: serde_json::Value = serde_json::from_str(&j).unwrap();
            let ch = v["choosers"].as_array().unwrap();
            assert!(ch.len() <= 1 && ch.iter().all(|c| c["place"] == 0 && c["name"] == "Tepig"), "{j}");
            host_panels += 1;
        }
    });
    let log = host.take_log().join("\n");
    assert!(guest_panels > 0 && host_panels > 0, "{log}");
    assert!(log.contains("panel numbers (the guest's)"), "{log}");
}

/// A VS battle: the guest's panel is from its own side, the host's Pokémon as its foes.
#[test]
fn the_vs_guest_gets_its_own_panel_numbers() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_TRAINER, RemoteKind::Versus);
    host.set_guest_panel(true);
    let mut guest = Guest::new();
    guest.set_host_panels(true);
    let his = || vec![tepig(0, 30), snivy(1, 30)];
    let hers = || vec![oshawott(0, 30), patrat(1, 30)];
    let as_foe = |mut p: Vec<GameMon>| {
        for m in p.iter_mut() {
            m.id += 12;
        }
        p
    };
    let mut hg = Game::versus(his(), as_foe(hers()), vec![]);
    let mut gg = Game::versus(hers(), as_foe(his()), vec![]);
    let mut seen = 0;
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, guest, _| {
        if let Some(j) = guest.panel_json() {
            let v: serde_json::Value = serde_json::from_str(&j).unwrap();
            for m in v["mons"].as_array().unwrap() {
                let ours = m["side"] == 0;
                let name = m["species"].as_str().unwrap();
                assert_eq!(ours, matches!(name, "oshawott" | "patrat"), "{j}");
                assert_eq!(m["hp"].is_number(), ours, "exact HP only for its own: {j}");
            }
            seen += 1;
        }
    });
    assert!(seen > 0, "{}", host.take_log().join("\n"));
}

/// Engine 9: the guest's game gets the affix view from its own side (its battle IDs: the host's
/// lead is ID 6 there) and the host's wild rolls to write into its own copies.
#[test]
fn the_guest_gets_the_affix_view_and_the_wild_rolls() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    // a battle seed whose roll for the plain-data Lillipup (Normal) isn't plain (85% of rolls are)
    let pid = 0x0102_0304u32 + 506;
    let seed = (1..)
        .find(|s: &u64| {
            !duo_engine::affixes::roll(&[0], s ^ u64::from(pid).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                .is_plain()
        })
        .unwrap();
    let mut setup = HostSetup::new(SETUP_WILD, RULE_DOUBLE, CLIENTS_TOGETHER);
    setup.seed = Some(seed);
    let mut host =
        Host::new_remote(&engine, &data, setup, RemoteSetup { kind: RemoteKind::Together, level50: true })
            .unwrap();
    host.set_take_items(true);
    host.set_guest_affixes(true);
    let mut guest = Guest::new();
    // the host's Tepig: Trained, the Swift (27: only a number, never revealed); the wild Patrat:
    // Gifted, Touched by Dialga (1: shows itself on entry) and the Stout (28: never shows)
    let host_party = || {
        let mut t = tepig(0, 20);
        t.affixes = Affixes { rarity: 1, ids: vec![27], veteran_type: None };
        vec![t, cottonee(1, 20)]
    };
    let guest_party = || vec![snivy(0, 20), oshawott(1, 20)];
    let with_ids = |mut p: Vec<GameMon>, from: u8| {
        for (k, m) in p.iter_mut().enumerate() {
            m.id = from + k as u8;
        }
        p
    };
    let wild = || {
        let mut p = patrat(12, 4);
        p.affixes = Affixes { rarity: 2, ids: vec![1, 28], veteran_type: None };
        vec![p, lillipup(13, 4)]
    };
    let mut hg = Game::together(host_party(), wild(), with_ids(guest_party(), 6), vec![1, 0]);
    let mut gg = Game::together(guest_party(), wild(), with_ids(host_party(), 6), vec![1, 0]);
    let (mut host_writes, mut guest_writes) = (Vec::new(), Vec::new());
    let mut views = Vec::new();
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, host, guest, _| {
        host_writes.extend(host.take_affix_writes());
        guest_writes.extend(guest.take_affix_writes());
        if let Some(j) = guest.affix_json()
            && views.last() != Some(&j)
        {
            views.push(j);
        }
    });
    let log = host.take_log().join("\n");
    let last: serde_json::Value =
        serde_json::from_str(views.last().unwrap_or_else(|| panic!("no affix view: {log}"))).unwrap();
    let by_id = |id: u64| last.as_array().unwrap().iter().find(|m| m["id"].as_u64() == Some(id)).cloned();
    let tepig = by_id(6).unwrap_or_else(|| panic!("the host's Tepig at the guest's ID 6: {last}"));
    assert_eq!(tepig["rarity"], 1);
    assert_eq!(tepig["affixes"], serde_json::json!(["the Swift"]), "the partner's affixes in full");
    assert!(by_id(0).is_none(), "the guest's own Snivy is plain");
    let patrat = by_id(12).unwrap_or_else(|| panic!("the wild Patrat: {last}"));
    assert_eq!(patrat["rarity"], 2);
    assert_eq!(
        patrat["affixes"],
        serde_json::json!(["Touched by Dialga"]),
        "only what showed itself: {last}"
    );
    // the wild rolls: whatever the host's game was told to write, the guest's was too (each once)
    // (the host's own glue may be handed a PID twice: at the first wait and at the set-up, the
    // same roll both times; writing it again changes nothing)
    host_writes.sort_by_key(|w| w.0);
    host_writes.dedup();
    guest_writes.sort_by_key(|w| w.0);
    assert_eq!(host_writes, guest_writes, "{log}");
    assert!(
        host_writes.len() == 1 && host_writes[0].0 == pid,
        "only the plain-data Lillipup rolls: {host_writes:?}"
    );
    assert!(last.as_array().unwrap().iter().any(|m| m["id"] == 13), "the rolled Lillipup has a tier: {last}");
}

/// Engine 9: a guest that never said `affixes` (an older game) gets no affix pieces.
#[test]
fn an_older_guest_gets_no_affix_pieces() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let mut guest = Guest::new();
    let mut t = tepig(0, 20);
    t.affixes = Affixes { rarity: 3, ids: vec![1, 27], veteran_type: None };
    let with_id = |mut m: GameMon, id: u8| {
        m.id = id;
        m
    };
    let mut hg =
        Game::together(vec![t.clone()], vec![patrat(12, 4)], vec![with_id(snivy(0, 20), 6)], vec![1, 0]);
    let mut gg = Game::together(vec![snivy(0, 20)], vec![patrat(12, 4)], vec![with_id(t, 6)], vec![1, 0]);
    run(&mut host, &mut hg, &mut guest, &mut gg, |_, _, guest, _| {
        assert!(guest.affix_json().is_none(), "no affix piece for an older guest");
    });
}
