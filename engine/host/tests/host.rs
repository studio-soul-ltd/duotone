//! Whole battles through `Host::step`, with a pretend game on the other side (no emulator).
//!
//! `Game` plays the relay and the battle clients: it hands the host a snapshot at every wait,
//! "plays" each command 8 (follows the HP and the game's party order from the server commands,
//! as the clients do), and answers command 3 / 5 / 6 / 7 the way the game's screens answer
//! (BattleActionParam words). Our choices replay the decisions recorded in the in-game runs of
//! play_battler.py (build/engine/engine2_battler.log.txt, doubles.log.txt, faint.log.txt): the
//! host must turn the same game answers into the same engine choices. The engine's own rolls
//! differ from those runs (another seed), so only the decisions are compared, not the outcome.
//! Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine::party::{MoveSlot, PartyMon, Stats, Status};
use duo_engine_host::gamemon::PartyBytes;
use duo_engine_host::host::*;
use duo_engine_host::scq::{self, Command, id::*};

/// A Pokémon of the pretend game.
#[derive(Clone)]
struct GameMon {
    id: u8,
    species: u16,
    level: u8,
    max_hp: u16,
    hp: u16,
    item: u16,
    ability: u16,
    moves: Vec<(u16, u8)>,
    gender: u8,
    /// EXP points (0 = the level's least).
    exp: u32,
    status: Status,
    /// EXP banked past the level cap (stored in units of 32: use a multiple of 32).
    banked: u32,
}

/// HP from base HP with IVs 31 and no EVs (Gen 5).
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
        item: 0,
        ability,
        moves: moves.iter().map(|&m| (m, 20)).collect(),
        gender: 0,
        exp: 0,
        status: Status::None,
        banked: 0,
    }
}

impl GameMon {
    /// Its `BattleMon` bytes (the fields the host reads) and its party Pokémon (220 bytes).
    fn bytes(&self) -> MonBytes {
        let mut b = vec![0u8; 0x224];
        b[0xC..0xE].copy_from_slice(&self.species.to_le_bytes());
        b[0xE..0x10].copy_from_slice(&self.max_hp.to_le_bytes());
        b[0x10..0x12].copy_from_slice(&self.hp.to_le_bytes());
        b[0x12..0x14].copy_from_slice(&self.item.to_le_bytes());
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
            item: self.item,
            moves: self.moves.iter().map(|&(id, pp)| MoveSlot { id, pp, pp_ups: 0 }).collect(),
            ivs: Stats::all(31),
            hp: self.hp,
            friendship: 70,
            experience: self.exp,
            ball: 4,
            status: self.status,
            banked_exp: self.banked,
            ..Default::default()
        };
        let raw = PartyBytes::from_party_mon(0x0102_0304 + u32::from(self.id), &party, self.max_hp).encode();
        MonBytes { battle_mon: b, party: raw.to_vec() }
    }
}

/// What the player does at a command 3, per place.
#[derive(Clone, Copy, Debug)]
enum Act {
    /// The move in slot n, at a battle position (6 = none chosen).
    Fight(usize, u32),
    /// The party screen's plate n (the game's party order).
    Switch(u32),
    Run,
    /// An item from the Bag: (item, party plate it's used on, parameter: an Ether's move slot).
    Item(u16, u32, u32),
    /// A triple battle's Shift (a side Pokémon to the centre).
    Shift,
}

/// The relay and the clients, pretended.
struct Game {
    /// Per client (0 us, 1 the foe; a multi battle: 2 our ally, 3 the second foe).
    mons: Vec<Vec<GameMon>>,
    /// Each client's party order (the game swaps a Pokémon coming in with the one going out).
    order: Vec<Vec<usize>>,
    /// Places per client (a multi battle: 1 each).
    places: usize,
    /// Four clients, battle position = client (else position = side + 2 × place).
    multi: bool,
    wait_seq: u32,
    /// The answers to the last command, per client.
    answers: Vec<Vec<u8>>,
    /// Every Shift (0x44) played: (client, from, to).
    shifts: Vec<Vec<u32>>,
    /// Our plan, one entry a turn (each a list per place); after it: the first move.
    plan: Vec<Vec<Act>>,
    turn: usize,
    /// The answer to "Use next Pokémon?" (0 use next, 1 run).
    use_next: u8,
    commands: Vec<u32>,
    exp_shown: Vec<(u32, u32)>,
    /// Every `3E` (ID, six EVs) played.
    evs_shown: Vec<Vec<u32>>,
    /// The level cap the relay publishes (0 = a v1 relay: none).
    level_cap: u32,
    /// The relay says the player has no Key Stone (`levelCap` bit 8).
    no_key_stone: bool,
    /// The new-game settings (`levelCap` bits 9 / 12): affixes off, Pick four off.
    affixes_off: bool,
    pick_four_off: bool,
    /// The end request's rewards.
    rewards: Vec<EndReward>,
    /// The player's pick in the game's own "forget a move?" screen, made while the client plays
    /// `45 Experience` for that Pokémon: (ID, slot, new move).
    learn: Option<(u32, usize, u16)>,
    /// A glue that hands the clients' Pokémon in only at the set-up (the first version).
    mons_once: bool,
    /// Every battle position a command 5 / 6 asked for.
    replace_asked: Vec<u8>,
    /// Items the relay took out of the bag (request 3): (item, how many).
    taken: Vec<(u16, u32)>,
    /// Items the relay put in the bag (request 3 with the give bit: a dungeon's loot).
    given: Vec<(u16, u32)>,
    /// The battle's zone the relay publishes (dungeons; `None` = an older relay).
    zone: Option<u16>,
    /// The battle came from shaking grass / a dust cloud (relay `levelCap` bit 14).
    phenomenon: bool,
    /// The end request's flags and caught place.
    end: Option<(u32, u32)>,
    /// Every ball thrown (0x46's arguments).
    throws: Vec<Vec<u32>>,
    /// Per client, how many Pokémon the relay shows (Pick four's arrange; `None` = all).
    shown: Vec<Option<usize>>,
    /// The relay's arrange requests (Pick four): the data as sent.
    arranged: Vec<Vec<u8>>,
}

impl Game {
    fn new(ours: Vec<GameMon>, foes: Vec<GameMon>, places: usize, plan: Vec<Vec<Act>>) -> Self {
        let order = vec![(0..ours.len()).collect(), (0..foes.len()).collect()];
        Game {
            mons: vec![ours, foes],
            order,
            places,
            multi: false,
            wait_seq: 1,
            answers: vec![vec![], vec![]],
            shifts: vec![],
            plan,
            turn: 0,
            use_next: 0,
            commands: vec![],
            exp_shown: vec![],
            evs_shown: vec![],
            level_cap: 0,
            no_key_stone: false,
            affixes_off: false,
            pick_four_off: false,
            rewards: vec![],
            learn: None,
            mons_once: false,
            replace_asked: vec![],
            taken: vec![],
            given: vec![],
            zone: None,
            phenomenon: false,
            end: None,
            throws: vec![],
            shown: vec![None; 4],
            arranged: vec![],
        }
    }

    /// A multi battle: us and our ally (client 2) against two trainers (clients 1 and 3).
    fn multi(
        ours: Vec<GameMon>,
        foe: Vec<GameMon>,
        ally: Vec<GameMon>,
        foe2: Vec<GameMon>,
        plan: Vec<Vec<Act>>,
    ) -> Self {
        let mut g = Game::new(ours, foe, 1, plan);
        g.order.push((0..ally.len()).collect());
        g.order.push((0..foe2.len()).collect());
        g.mons.push(ally);
        g.mons.push(foe2);
        g.answers = vec![vec![]; 4];
        g.multi = true;
        g
    }

    /// The client whose place a battle position is.
    fn client_of(&self, pos: u8) -> usize {
        if self.multi { usize::from(pos) } else { usize::from(pos & 1) }
    }

    fn snapshot(&self) -> Snapshot {
        let mask = if self.multi { 0b1111 } else { 0b11 };
        let mut s = Snapshot {
            state: STATE_WAIT_HOST,
            wait_seq: self.wait_seq,
            client_mask: mask,
            data_max: 3000,
            level_cap: self.level_cap,
            no_key_stone: self.no_key_stone,
            affixes_off: self.affixes_off,
            pick_four_off: self.pick_four_off,
            zone: self.zone,
            phenomenon: self.phenomenon,
            version: 3,
            ..Default::default()
        };
        for c in 0..self.mons.len() {
            s.answers[c] = Answer { answered: true, data: self.answers[c].clone() };
            if !self.mons_once || self.wait_seq == 2 {
                let shown = self.shown[c].unwrap_or(self.mons[c].len());
                s.mons[c] = self.mons[c].iter().take(shown).map(GameMon::bytes).collect();
            }
        }
        s
    }

    fn by_id(&mut self, id: u32) -> Option<&mut GameMon> {
        self.mons.iter_mut().flatten().find(|m| u32::from(m.id) == id)
    }

    /// The clients play a command; their answers.
    fn play(&mut self, cmd: u32, data: &[u8]) {
        if cmd == RELAY_ARRANGE {
            // the relay itself (no client sees it): each client's party in the new order, only
            // `count` shown; the answers stay the last command's
            for c in 0..self.mons.len() {
                let at = 8 * c;
                let count = usize::from(data[at]);
                if count == 0 {
                    continue;
                }
                let all = self.mons[c].len();
                let order: Vec<usize> = data[at + 1..at + 1 + all].iter().map(|&k| usize::from(k)).collect();
                let mut sorted = order.clone();
                sorted.sort();
                assert_eq!(sorted, (0..all).collect::<Vec<_>>(), "the order names every member once");
                self.mons[c] = order.iter().map(|&k| self.mons[c][k].clone()).collect();
                self.order[c] = (0..count).collect();
                self.shown[c] = Some(count);
            }
            self.arranged.push(data.to_vec());
            self.wait_seq += 1;
            return;
        }
        self.commands.push(cmd);
        self.answers = vec![vec![0; 4]; self.mons.len()];
        match cmd {
            ACMD_SERVER_COMMANDS => {
                for (c, args) in scq::decode(data).expect("the clients can read every command") {
                    match c {
                        SUBTRACT_HP => {
                            let m = self.by_id(args[0]).expect("a Pokémon of this battle");
                            assert!(u32::from(m.hp) >= args[1], "HP below 0: {args:?}");
                            m.hp -= args[1] as u16;
                        }
                        ADD_HP => {
                            let m = self.by_id(args[0]).unwrap();
                            m.hp = (m.hp + args[1] as u16).min(m.max_hp);
                        }
                        SWITCH_IN => {
                            let (client, place, member) =
                                (args[0] as usize, args[1] as usize, args[2] as usize);
                            self.order[client].swap(place, member);
                        }
                        EXPERIENCE => {
                            self.exp_shown.push((args[0], args[1]));
                            if let Some((id, slot, mv)) = self.learn.filter(|l| l.0 == args[0]) {
                                self.by_id(id).unwrap().moves[slot] = (mv, 5);
                                self.learn = None;
                            }
                        }
                        BALL_THROW => self.throws.push(args),
                        ACT_3E => self.evs_shown.push(args),
                        SHIFT => {
                            // the client swaps the two places (party order) of the Pokémon there
                            let (client, from, to) =
                                (args[0] as usize, args[1] as usize / 2, args[2] as usize / 2);
                            self.order[client].swap(from, to);
                            self.shifts.push(args);
                        }
                        _ => {}
                    }
                }
            }
            ACMD_CHOOSE => {
                // after the plan: the first move at the foe's first place (a triple: its centre,
                // which every place reaches)
                let target = if self.places == 3 { 3 } else { 1 };
                let step = self
                    .plan
                    .get(self.turn)
                    .cloned()
                    .unwrap_or_else(|| vec![Act::Fight(0, target); self.places]);
                self.turn += 1;
                let mut answer = Vec::new();
                for p in 0..self.places {
                    let mon = &self.mons[0][self.order[0][p]];
                    let act = if mon.hp == 0 {
                        0
                    } else {
                        match step[p.min(step.len() - 1)] {
                            Act::Fight(slot, target) => 1 | target << 4 | u32::from(mon.moves[slot].0) << 7,
                            Act::Switch(plate) => 3 | (p as u32) << 4 | plate << 7,
                            Act::Run => 4,
                            Act::Shift => 5,
                            Act::Item(item, plate, param) => {
                                2 | plate << 4 | u32::from(item) << 7 | param << 23
                            }
                        }
                    };
                    answer.extend(act.to_le_bytes());
                }
                self.answers[0] = answer;
                // the AI clients' picks: their first move at a foe (the foes' are unused, the
                // ally's is its choice)
                for c in 1..self.mons.len() {
                    let places = if self.multi { 1 } else { self.places };
                    let target = if c % 2 == 0 { 1 } else { 0 };
                    let mut answer = Vec::new();
                    for p in 0..places {
                        let mv = self.order[c].get(p).map_or(TACKLE, |&k| self.mons[c][k].moves[0].0);
                        answer.extend((1u32 | target << 4 | u32::from(mv) << 7).to_le_bytes());
                    }
                    self.answers[c] = answer;
                }
            }
            ACMD_USE_NEXT => self.answers[0] = vec![self.use_next],
            ACMD_REPLACE | ACMD_CHANGE => {
                // the party screen (ours) and the trainer's AI: each client answers the empty
                // places that are its own (ours 0 / 2, the foe's 1 / 3) with the first plate past
                // the field that can fight
                let mut answers = vec![Vec::new(); self.mons.len()];
                let mut taken: Vec<Vec<usize>> = vec![Vec::new(); self.mons.len()];
                let places = if self.multi { 1 } else { self.places };
                for &pos in data {
                    let c = self.client_of(pos);
                    let plate = (places..self.order[c].len())
                        .find(|&k| self.mons[c][self.order[c][k]].hp > 0 && !taken[c].contains(&k));
                    let act = match plate {
                        Some(k) => {
                            taken[c].push(k);
                            3 | (k as u32) << 7
                        }
                        None => SWITCH_NOBODY | 3,
                    };
                    answers[c].extend(act.to_le_bytes());
                    self.replace_asked.push(pos);
                }
                for (c, a) in answers.into_iter().enumerate() {
                    if !a.is_empty() {
                        self.answers[c] = a;
                    }
                }
            }
            _ => {}
        }
        self.wait_seq += 1;
    }

    /// Runs the battle to its end request.
    fn run(&mut self, host: &mut Host<'_>) -> (u32, Vec<EndMon>) {
        for _ in 0..2000 {
            if let Some(end) = self.step_once(host) {
                return end;
            }
        }
        panic!("the battle never ended");
    }

    /// One wait of the relay: a snapshot in, the request played; `Some` at the end request.
    fn step_once(&mut self, host: &mut Host<'_>) -> Option<(u32, Vec<EndMon>)> {
        // a frame of something else first: the host says nothing
        assert_eq!(host.step(&Snapshot { state: STATE_WAIT_CLIENTS, ..self.snapshot() }), None);
        let snap = self.snapshot();
        // the host may wait a few frames for the clients' Pokémon (after a level-up), or
        // for the Foe AI deciding on its thread (host/think.rs): a millisecond a "frame" then
        let request = (0..5000)
            .find_map(|k| {
                if k >= 5 {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                host.step(&snap)
            })
            .expect("a request at every wait");
        assert_eq!(host.step(&snap), None, "one request per wait");
        match request {
            Request::Send { cmd, data, mask } => {
                assert_eq!(mask, 0);
                assert!(data.len() <= 3000);
                self.play(cmd, &data);
            }
            Request::End { result, flags, mons, caught_pos, rewards } => {
                self.rewards = rewards;
                assert_eq!(flags & END_COPY_CLIENTS, END_COPY_CLIENTS);
                self.end = Some((flags, caught_pos));
                return Some((result, mons));
            }
            Request::TakeItem { item, count } => {
                // the relay takes it out of the bag and waits again (the same answers)
                self.taken.push((item, count));
                self.wait_seq += 1;
            }
            Request::GiveItem { item, count } => {
                // the relay puts it in the bag and waits again (the same answers); never after the end
                assert!(self.end.is_none());
                self.given.push((item, count));
                self.wait_seq += 1;
            }
            Request::Detach { reason } => {
                panic!("the host gave up: {reason}\n{}", host.take_log().join("\n"))
            }
        }
        None
    }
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

const TACKLE: u16 = 33;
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
        assert_eq!(m.flags, MON_HP | MON_EXP | MON_PP | MON_ITEM | MON_FORM);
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

#[test]
fn what_it_wont_host_and_giving_up() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    assert!(Host::new(&engine, &data, HostSetup::new(SETUP_TRAINER, 3, 0b11)).is_err(), "rotations: not yet");
    assert!(
        Host::new(&engine, &data, HostSetup::new(2, RULE_SINGLE, 0b11)).is_err(),
        "link battles: not yet"
    );
    assert!(
        Host::new(&engine, &data, HostSetup::new(SETUP_TRAINER, RULE_DOUBLE, 0b111)).is_err(),
        "an ally against one trainer: not yet"
    );
    assert!(
        Host::new(&engine, &data, HostSetup::new(SETUP_WILD, RULE_DOUBLE, 0b1111)).is_err(),
        "a wild battle with an ally: not yet"
    );
    assert!(
        Host::new(&engine, &data, HostSetup::new(SETUP_TRAINER, RULE_TRIPLE, 0b1111)).is_err(),
        "a multi triple isn't a thing"
    );
    assert!(
        Host::new(&engine, &data, HostSetup::new(SETUP_TRAINER, RULE_TRIPLE, 0b11)).is_ok(),
        "triples are hosted"
    );
    assert!(
        Host::new(&engine, &data, HostSetup::new(SETUP_TRAINER, RULE_DOUBLE, 0b1111)).is_ok(),
        "multi battles are hosted"
    );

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
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let bulbasaur = mon(12, 1, 45, 30, 65, &[TACKLE]);
    let mut game = Game::new(vec![banked_charizard()], vec![bulbasaur], 1, vec![vec![Act::Fight(2, 1)]; 6]);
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
    let wild = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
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

/// Every command 8 the host sent, decoded, in order.
fn shown(h: &Host<'_>) -> Vec<Command> {
    h.sent
        .iter()
        .filter_map(|r| match r {
            Request::Send { cmd: 8, data, .. } => Some(scq::decode(data).unwrap()),
            _ => None,
        })
        .flatten()
        .collect()
}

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
    assert_eq!(our_choices(&h)[0], "item masterball");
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
    assert_eq!((caught.flags, caught.hp), (MON_HP, game.mons[1][0].max_hp));
    assert!(mons.iter().any(|m| m.id == 0));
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

#[test]
fn no_ball_at_two_wild_pokemon() {
    // the engine's rule (and Gen 5's): a ball needs a lone foe; refused, the turn is a move and
    // nothing comes out of the bag
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_DOUBLE);
    let foes = vec![mon(12, 504, 45, 3, 50, &[TACKLE]), mon(13, 504, 45, 3, 50, &[TACKLE])];
    let plan = vec![vec![Act::Item(POKE_BALL, 0, 0), Act::Fight(0, 1)]];
    let mut game = Game::new(vec![tepig(0, 30), cottonee(1, 30)], foes, 2, plan);
    game.run(&mut h);
    assert!(!our_choices(&h)[0].contains("item"), "{:?}", our_choices(&h));
    assert!(game.taken.is_empty());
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

/// The setup's opening (command 8 after command 1): the SwitchIn commands' (client, place, member).
fn opening_switch_ins(h: &Host<'_>) -> Vec<Vec<u32>> {
    let Request::Send { cmd: 8, data, .. } = &h.sent[1] else { panic!("the opening: {:?}", h.sent[1]) };
    scq::decode(data).unwrap().into_iter().filter(|c| c.0 == SWITCH_IN).map(|c| c.1[..3].to_vec()).collect()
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
    assert_eq!(*cmd, RELAY_ARRANGE);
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
    let Request::Send { cmd: RELAY_ARRANGE, data, .. } = &h.sent[0] else { panic!("{:?}", h.sent[0]) };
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

#[test]
fn with_four_or_fewer_you_bring_them_all() {
    // we have three: no screen for us (we bring all three); the foe still picks four of six
    let foes = (12..18).map(|id| patrat(id, 5)).collect();
    let (h, _, result, _) =
        pick_four_battle(vec![garchomp(0, 100), garchomp(1, 100), tepig(2, 20)], foes, None);
    assert_eq!(result, RESULT_WON);
    let Request::Send { cmd: RELAY_ARRANGE, data, .. } = &h.sent[0] else { panic!() };
    assert_eq!(&data[0..4], &[3, 0, 1, 2]);
    assert_eq!(data[8], 4);
    // nobody above four: no preview, no arrange
    let foes = (12..16).map(|id| patrat(id, 5)).collect();
    let (mut h2, _, result, _) = pick_four_battle(vec![garchomp(0, 100), garchomp(1, 100)], foes, None);
    assert_eq!(result, RESULT_WON);
    assert!(h2.sent.iter().all(|r| !matches!(r, Request::Send { cmd: RELAY_ARRANGE, .. })));
    assert!(h2.take_log().iter().any(|l| l.contains("nobody has more than four")));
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
    assert!(
        h.sent.iter().any(|r| matches!(r, Request::Send { cmd: RELAY_ARRANGE, .. })),
        "Pick four arranged"
    );
    assert!(log.contains("affixes: foe 507 rarity 3"), "{log}");
    assert!(!log.contains("new-game settings"), "{log}");
}

#[test]
fn the_new_game_settings_turn_pick_four_and_affixes_off() {
    let (h, game, result, log) = cheren_with_settings(true, true);
    assert_eq!(result, RESULT_WON, "{log}");
    // Pick four off: no arrange, no preview, the whole team (every foe Pokémon fought)
    assert!(h.sent.iter().all(|r| !matches!(r, Request::Send { cmd: RELAY_ARRANGE, .. })), "{log}");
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
    assert!(h.sent.iter().any(|r| matches!(r, Request::Send { cmd: RELAY_ARRANGE, .. })));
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

/// A wild double against two weak Patrat, at `zone`: (the game, the drop messages shown).
fn dungeon_battle(zone: Option<u16>) -> (Game, Vec<Command>, Vec<String>) {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut h = host(&engine, &data, SETUP_WILD, RULE_DOUBLE);
    let foes = vec![patrat(12, 3), patrat(13, 3)];
    let plan = vec![vec![Act::Fight(2, 1), Act::Fight(0, 3)]; 6];
    let mut game = Game::new(vec![tepig(0, 60), cottonee(1, 60)], foes, 2, plan);
    game.zone = zone;
    let (result, _) = game.run(&mut h);
    let log = h.take_log();
    assert_eq!(result, RESULT_WON, "{}", log.join("\n"));
    let drops =
        shown(&h).into_iter().filter(|c| c.0 == SET_MESSAGE && c.1.first() == Some(&loot_line())).collect();
    (game, drops, log)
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
    let mut given: Vec<u16> =
        game.given.iter().flat_map(|&(i, n)| std::iter::repeat_n(i, n as usize)).collect();
    said.sort_unstable();
    given.sort_unstable();
    assert_eq!(said, given, "{}", log.join("\n"));
    assert!(!given.is_empty(), "seed 7 drops something here: {}", log.join("\n"));
}

#[test]
fn no_loot_outside_a_dungeon_or_from_an_older_relay() {
    for zone in [Some(128), None] {
        let (game, drops, _) = dungeon_battle(zone);
        assert!(drops.is_empty() && game.given.is_empty(), "zone {zone:?}");
    }
}

#[test]
fn a_dungeon_patch_pokemon_battles_with_its_hand_set_and_keeps_it_when_caught() {
    // Floccesy Woods' shaking grass (zone 220, levelCap bit 14): a Lucario that the game made
    // with Tackle gets the area file's set (wild.rustling_sets), and a catch keeps it
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let names = duo_engine::names::Names::builtin().unwrap();
    let set = duo_engine_host::dungeons::for_zone(220)
        .unwrap()
        .rustling_set("Lucario")
        .expect("Lucario's set")
        .clone();
    let lucario = || mon(12, 448, 70, 17, 39, &[TACKLE]);
    let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
    let mut game =
        Game::new(vec![tepig(0, 60)], vec![lucario()], 1, vec![vec![Act::Item(MASTER_BALL, 0, 0)]]);
    game.zone = Some(220);
    game.phenomenon = true;
    let (result, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_CAUGHT, "{log}");
    assert!(log.contains("dungeon set: Lucario"), "{log}");
    // the write for the emulator: the set's moves with full PP, item, ability, nature, EVs
    let writes = h.take_set_writes();
    assert_eq!(writes.len(), 1, "{writes:?}");
    let (pid, rec) = &writes[0];
    assert_eq!(*pid, 0x0102_0304 + 12);
    let ids: Vec<u16> = set.moves.iter().map(|m| names.moves.id(m).unwrap()).collect();
    assert_eq!(rec.moves.iter().map(|m| m.0).collect::<Vec<_>>(), ids);
    assert!(rec.moves.iter().all(|m| m.1 >= 5), "full PP: {rec:?}");
    assert_eq!(rec.item, set.item.as_ref().map(|i| names.items.id(i).unwrap()));
    assert_eq!(rec.ability, set.ability.as_ref().map(|a| names.abilities.id(a).unwrap()));
    assert_eq!(rec.nature, set.nature);
    assert_eq!(rec.evs, Some(set.evs));
    assert_eq!(rec.evs.unwrap()[0], 0, "no HP EVs");
    // the catch: the relay takes the moves from the party data (MON_MOVES), the PP and item
    let caught = mons.iter().find(|m| m.id == 12).expect("the caught Pokémon's values");
    assert_eq!(caught.flags, MON_HP | MON_PP | MON_ITEM | MON_MOVES, "{caught:?}");
    assert_eq!(caught.item, rec.item.unwrap(), "it still holds its item");
    assert_eq!(&caught.pp[..ids.len()], &rec.moves.iter().map(|m| m.1).collect::<Vec<_>>()[..], "no PP used");
    assert!(h.take_set_writes().is_empty(), "each set is written once");

    // an ordinary step's battle there (no bit 14) and the same Pokémon on a route: no set
    for (zone, phenomenon) in [(Some(220), false), (Some(128), true)] {
        let mut h = host(&engine, &data, SETUP_WILD, RULE_SINGLE);
        let mut game =
            Game::new(vec![tepig(0, 60)], vec![lucario()], 1, vec![vec![Act::Item(MASTER_BALL, 0, 0)]]);
        game.zone = zone;
        game.phenomenon = phenomenon;
        let (_, mons) = game.run(&mut h);
        assert!(h.take_set_writes().is_empty(), "zone {zone:?} bit 14 {phenomenon}");
        assert_eq!(mons.iter().find(|m| m.id == 12).map(|m| m.flags), Some(MON_HP));
    }
}
