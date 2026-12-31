//! One Pretend game: the relay and the battle clients of one DS, for a battle the engine hosts.
//!
//! [`Game`] hands the Host a snapshot at every wait, "plays" each command 8 (follows the HP and
//! the game's party order from the server commands, as the clients do), and answers command
//! 3 / 5 / 6 / 7 the way the game's screens answer (BattleActionParam words). Used directly
//! against [`Host::step`] (tests/host.rs) and, through Game memory, against a whole
//! [`duo_engine_host::Link`] (tests/link.rs: [`super::ds::Ds`] is the DS round it).

use duo_engine::affixes::Affixes;
use duo_engine::party::{MoveSlot, PartyMon, Stats, Status};
use duo_engine_host::host::*;
use duo_engine_host::scq::{self, Command, id::*};
use duo_reader::mon::PartyBytes;

pub const TACKLE: u16 = 33;

/// A Pokémon of the pretend game.
#[derive(Clone)]
pub struct GameMon {
    pub id: u8,
    pub species: u16,
    pub level: u8,
    pub max_hp: u16,
    pub hp: u16,
    pub item: u16,
    pub ability: u16,
    pub moves: Vec<(u16, u8)>,
    pub gender: u8,
    /// EXP points (0 = the level's least).
    pub exp: u32,
    pub status: Status,
    /// EXP banked past the level cap (stored in units of 32: use a multiple of 32).
    pub banked: u32,
    /// EVs in the game's order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def); keep HP 0
    /// (`max_hp` is worked out without EVs).
    pub evs: [u16; 6],
    /// Its rarity and affixes as kept in its own data (a wild one with some isn't rolled again).
    pub affixes: Affixes,
    /// An Egg (it keeps its HP, as in the game).
    pub egg: bool,
}

/// HP from base HP with IVs 31 and no EVs (Gen 5).
pub fn hp(base: u32, level: u32) -> u16 {
    ((2 * base + 31) * level / 100 + level + 10) as u16
}

pub fn mon(id: u8, species: u16, base_hp: u32, level: u8, ability: u16, moves: &[u16]) -> GameMon {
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
        evs: [0; 6],
        affixes: Affixes::default(),
        egg: false,
    }
}

impl GameMon {
    /// Its `BattleMon` bytes (the fields the host reads) and its party Pokémon (220 bytes).
    pub fn bytes(&self) -> MonBytes {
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
            evs: Stats {
                hp: self.evs[0],
                atk: self.evs[1],
                def: self.evs[2],
                spe: self.evs[3],
                spa: self.evs[4],
                spd: self.evs[5],
            },
            affixes: self.affixes.clone(),
            egg: self.egg,
            ..Default::default()
        };
        let raw = PartyBytes::from_party_mon(0x0102_0304 + u32::from(self.id), &party, self.max_hp).encode();
        MonBytes { battle_mon: b, party: raw.to_vec() }
    }
}

/// What the player does at a command 3, per place.
#[derive(Clone, Copy, Debug)]
pub enum Act {
    /// A move by its number, whether the Pokémon has it or not, and the target: (move, target).
    FightWith(u16, u32),
    /// The move in slot n, at a battle position (6 = none chosen).
    Fight(usize, u32),
    /// The party screen's plate n (the game's party order).
    Switch(u32),
    Run,
    /// An item from the Bag: (item, party plate it's used on, parameter: an Ether's move slot).
    Item(u16, u32, u32),
    /// A triple battle's Shift (a side Pokémon to the centre).
    Shift,
    /// No action at all (the word 0): what the game leaves in the places after a Run.
    Nothing,
}

/// The relay and the clients, pretended.
pub struct Game {
    /// Per client (0 us, 1 the foe; a multi battle: 2 our ally, 3 the second foe).
    pub mons: Vec<Vec<GameMon>>,
    /// Each client's party order (the game swaps a Pokémon coming in with the one going out).
    pub order: Vec<Vec<usize>>,
    /// Our places on the field (one [`Act`] each a turn).
    pub places: usize,
    /// Per client, its battle positions (its places, left to right).
    pub positions: Vec<Vec<u8>>,
    pub wait_seq: u32,
    /// The answers to the last command, per client.
    pub answers: Vec<Vec<u8>>,
    /// Every Shift (0x44) played: (client, from, to).
    pub shifts: Vec<Vec<u32>>,
    /// Our plan, one entry a turn (each a list per place); after it: the first move.
    pub plan: Vec<Vec<Act>>,
    pub turn: usize,
    /// The answer to "Use next Pokémon?" (0 use next, 1 run).
    pub use_next: u8,
    pub commands: Vec<u32>,
    pub exp_shown: Vec<(u32, u32)>,
    /// Every `3E` (ID, six EVs) played.
    pub evs_shown: Vec<Vec<u32>>,
    /// The level cap the relay publishes (0 = a v1 relay: none).
    pub level_cap: u32,
    /// The player's badges the relay publishes (`levelCap` bit 15, bits 28-31; `None` = an
    /// older relay): the EV ceiling.
    pub badges: Option<u8>,
    /// The relay says the player has no Key Stone (`levelCap` bit 8).
    pub no_key_stone: bool,
    /// The new-game settings (`levelCap` bits 9 / 12): affixes off, Pick four off.
    pub affixes_off: bool,
    pub pick_four_off: bool,
    /// The new-game setting "level cap off" (`levelCap` bit 10): no EV ceiling, and trainers
    /// carry full EVs.
    pub level_cap_off: bool,
    /// The end request's rewards.
    pub rewards: Vec<EndReward>,
    /// The player's pick in the game's own "forget a move?" screen, made while the client plays
    /// `45 Experience` for that Pokémon, or the free slot it goes into: (ID, slot, new move).
    pub learn: Option<(u32, usize, u16)>,
    /// A glue that hands the clients' Pokémon in only at the set-up (the first version).
    pub mons_once: bool,
    /// Every battle position a command 5 / 6 asked for.
    pub replace_asked: Vec<u8>,
    /// Items the relay took out of the bag (request 3): (item, how many).
    pub taken: Vec<(u16, u32)>,
    /// Items the relay put in the bag (request 3 with the give bit: a wild Pokémon's drops).
    pub given: Vec<(u16, u32)>,
    /// How many more items the bag takes (then the relay answers `ERR_NO_ROOM`); `None` = any
    /// number.
    pub bag_room: Option<u32>,
    /// The relay's buffer: the most bytes of one command.
    pub data_max: u32,
    /// The battle's zone the relay publishes (dungeons; `None` = an older relay).
    pub zone: Option<u16>,
    /// The battle's wild Pokémon are strong (relay `levelCap` bit 14, `LevelCapStrongWild`: a
    /// dungeon's shaking grass / dust cloud, or a strong ordinary encounter there).
    pub strong_wild: bool,
    /// The player's party tier the relay publishes (version 6 `partyTier`; `None` = an older
    /// relay).
    pub party_tier: Option<duo_engine::party_tier::Tier>,
    /// The end request's flags and caught place.
    pub end: Option<(u32, u32)>,
    /// Every ball thrown (0x46's arguments).
    pub throws: Vec<Vec<u32>>,
    /// Per client, how many Pokémon the relay shows (Pick four's arrange; `None` = all).
    pub shown: Vec<Option<usize>>,
    /// The relay's arrange requests (Pick four): the data as sent.
    pub arranged: Vec<Vec<u8>>,
    /// The end request carried out through Game memory (tests/pretend/ds.rs): the result and
    /// the Pokémon written back.
    pub ended: Option<(u32, Vec<EndMon>)>,
    /// The relay's `error` word (0 = the last request was fine; not 0: it refused it).
    pub relay_error: u32,
    /// The mailbox's version (3 = Pick four's arrange; 4 = `MonsCmd`, level sync).
    pub version: u32,
    /// The relay's `MonsCmd` requests (level sync): the data as sent.
    pub synced: Vec<Vec<u8>>,
}

impl Game {
    pub fn new(ours: Vec<GameMon>, foes: Vec<GameMon>, places: usize, plan: Vec<Vec<Act>>) -> Self {
        let order = vec![(0..ours.len()).collect(), (0..foes.len()).collect()];
        Game {
            mons: vec![ours, foes],
            order,
            places,
            positions: [0, 1].map(|side| (0..places as u8).map(|p| side + 2 * p).collect()).to_vec(),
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
            badges: None,
            no_key_stone: false,
            affixes_off: false,
            level_cap_off: false,
            pick_four_off: false,
            rewards: vec![],
            learn: None,
            mons_once: false,
            replace_asked: vec![],
            taken: vec![],
            given: vec![],
            bag_room: None,
            data_max: 3000,
            zone: None,
            strong_wild: false,
            party_tier: None,
            end: None,
            throws: vec![],
            shown: vec![None; 4],
            arranged: vec![],
            ended: None,
            relay_error: 0,
            version: 3,
            synced: vec![],
        }
    }

    /// A double of more than two clients: each client's party and battle positions (a client
    /// that isn't there has neither).
    pub fn double_of(clients: Vec<(Vec<GameMon>, Vec<u8>)>, plan: Vec<Vec<Act>>) -> Self {
        let mut g = Game::new(vec![], vec![], clients[0].1.len(), plan);
        g.order = clients.iter().map(|(mons, _)| (0..mons.len()).collect()).collect();
        g.answers = vec![vec![]; clients.len()];
        (g.mons, g.positions) = clients.into_iter().unzip();
        g
    }

    /// A multi battle: us and our ally (client 2) against two trainers (clients 1 and 3).
    pub fn multi(
        ours: Vec<GameMon>,
        foe: Vec<GameMon>,
        ally: Vec<GameMon>,
        foe2: Vec<GameMon>,
        plan: Vec<Vec<Act>>,
    ) -> Self {
        Game::double_of(vec![(ours, vec![0]), (foe, vec![1]), (ally, vec![2]), (foe2, vec![3])], plan)
    }

    /// The client whose place a battle position is.
    pub fn client_of(&self, pos: u8) -> usize {
        self.positions.iter().position(|p| p.contains(&pos)).expect("a position of this battle")
    }

    pub fn snapshot(&self) -> Snapshot {
        let there = |c: &usize| !self.positions[*c].is_empty();
        let mask = (0..self.positions.len()).filter(there).map(|c| 1 << c).sum();
        let mut s = Snapshot {
            state: STATE_WAIT_HOST,
            wait_seq: self.wait_seq,
            client_mask: mask,
            data_max: self.data_max,
            error: self.relay_error,
            level_cap: self.level_cap,
            no_key_stone: self.no_key_stone,
            affixes_off: self.affixes_off,
            pick_four_off: self.pick_four_off,
            level_cap_off: self.level_cap_off,
            zone: self.zone,
            strong_wild: self.strong_wild,
            party_tier: self.party_tier,
            badges: self.badges,
            version: self.version,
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

    pub fn by_id(&mut self, id: u32) -> Option<&mut GameMon> {
        self.mons.iter_mut().flatten().find(|m| u32::from(m.id) == id)
    }

    /// The clients play a command; their answers.
    pub fn play(&mut self, cmd: u32, data: &[u8]) {
        if cmd == ARRANGE_CMD {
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
        if cmd == MONS_CMD {
            // the relay itself (before command 1): levels, maximum HP and HP on the clients'
            // copies; the answers stay the last command's
            assert!(self.commands.is_empty(), "MonsCmd before command 1 only");
            for e in data[4..].chunks(20).take(usize::from(data[0])) {
                let m = &mut self.mons[usize::from(e[0])][usize::from(e[1])];
                m.level = e[2];
                m.max_hp = u16::from_le_bytes([e[4], e[5]]);
                m.hp = u16::from_le_bytes([e[6], e[7]]);
            }
            self.synced.push(data.to_vec());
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
                                let moves = &mut self.by_id(id).unwrap().moves;
                                moves.resize(moves.len().max(slot + 1), (0, 0)); // (a free slot)
                                moves[slot] = (mv, 5);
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
                            Act::FightWith(mv, target) => 1 | target << 4 | u32::from(mv) << 7,
                            Act::Switch(plate) => 3 | (p as u32) << 4 | plate << 7,
                            Act::Run => 4,
                            Act::Shift => 5,
                            Act::Nothing => 0,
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
                    let places = self.positions[c].len();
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
                for &pos in data {
                    let c = self.client_of(pos);
                    let places = self.positions[c].len();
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
    pub fn run(&mut self, host: &mut Host<'_>) -> (u32, Vec<EndMon>) {
        for _ in 0..2000 {
            if let Some(end) = self.step_once(host) {
                return end;
            }
        }
        panic!("the battle never ended");
    }

    /// The relay puts items in the bag, or says that it has no room, and waits again.
    pub fn give(&mut self, item: u16, count: u32) {
        match &mut self.bag_room {
            Some(room) if *room < count => self.relay_error = ERR_NO_ROOM,
            room => {
                // Rust note: `if let Some(room)` on a `&mut Option` gives a `&mut` to what's inside.
                if let Some(room) = room {
                    *room -= count;
                }
                self.given.push((item, count));
            }
        }
        self.wait_seq += 1;
    }

    /// One wait of the relay: a snapshot in, the request played; `Some` at the end request.
    pub fn step_once(&mut self, host: &mut Host<'_>) -> Option<(u32, Vec<EndMon>)> {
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
        self.relay_error = 0; // (each request is answered on its own)
        match request {
            Request::Send { cmd, data, mask } => {
                assert_eq!(mask, 0);
                assert!(data.len() <= self.data_max as usize, "{} bytes", data.len());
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
                self.give(item, count);
            }
            Request::Detach { reason } => {
                panic!("the host gave up: {reason}\n{}", host.take_log().join("\n"))
            }
        }
        None
    }
}

/// Every command 8 the host sent, decoded, in order.
pub fn shown(h: &Host<'_>) -> Vec<Command> {
    h.sent
        .iter()
        .filter_map(|r| match r {
            Request::Send { cmd: 8, data, .. } => Some(scq::decode(data).unwrap()),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The setup's opening (command 8 after command 1): the SwitchIn commands' (client, place, member).
pub fn opening_switch_ins(h: &Host<'_>) -> Vec<Vec<u32>> {
    let Request::Send { cmd: 8, data, .. } = &h.sent[1] else { panic!("the opening: {:?}", h.sent[1]) };
    scq::decode(data).unwrap().into_iter().filter(|c| c.0 == SWITCH_IN).map(|c| c.1[..3].to_vec()).collect()
}
