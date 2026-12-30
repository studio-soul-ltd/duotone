//! One Pretend game of a pair: the relay and the battle clients of one DS in a **Battle
//! together** or a **VS battle**.
//!
//! Each [`Game`] has its own client numbers and its own Pokémon IDs (the same Pokémon has
//! different IDs on the two games). Used directly against [`Host::step`] / `Guest::step`
//! (tests/together.rs) and, through Game memory, against two whole [`duo_engine_host::Link`]s
//! (tests/link_together.rs: [`super::ds::Ds`] is the DS round each).

use duo_engine::affixes::Affixes;
use duo_engine::party::{MoveSlot, PartyMon, Stats, Status};
use duo_engine_host::host::*;
use duo_engine_host::scq::{self, id::*};
use duo_reader::mon::PartyBytes;

/// In a [`Game::plan`]: run away.
pub const RUN: usize = usize::MAX;

#[derive(Clone, Debug)]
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
    /// Engine 9: its rarity and affixes as kept in its own data.
    pub affixes: Affixes,
    /// Its EVs (a player's make its affixes stronger).
    pub evs: Stats,
    /// An Egg (it keeps its HP, as in the game).
    pub egg: bool,
}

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
        moves: moves.iter().map(|&m| (m, 30)).collect(),
        gender: 0,
        affixes: Affixes::default(),
        evs: Stats::default(),
        egg: false,
    }
}

impl GameMon {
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
            ball: 4,
            status: Status::None,
            affixes: self.affixes.clone(),
            egg: self.egg,
            evs: self.evs,
            ..Default::default()
        };
        let raw =
            PartyBytes::from_party_mon(0x0102_0304 + u32::from(self.species), &party, self.max_hp).encode();
        MonBytes { battle_mon: b, party: raw.to_vec() }
    }
}

pub const TACKLE: u16 = 33;
pub const GROWL: u16 = 45;
pub const EMBER: u16 = 52;
pub const PROTECT: u16 = 182;

pub fn tepig(id: u8, level: u8) -> GameMon {
    mon(id, 498, 65, level, 66, &[TACKLE, GROWL, EMBER, PROTECT])
}
pub fn snivy(id: u8, level: u8) -> GameMon {
    mon(id, 495, 45, level, 65, &[TACKLE, 43, 22, 74])
}
pub fn oshawott(id: u8, level: u8) -> GameMon {
    mon(id, 501, 55, level, 67, &[TACKLE, 39, 55, 117]) // Tackle, Tail Whip, Water Gun, Bide
}
pub fn patrat(id: u8, level: u8) -> GameMon {
    mon(id, 504, 45, level, 50, &[TACKLE])
}
pub fn lillipup(id: u8, level: u8) -> GameMon {
    mon(id, 506, 45, level, 72, &[TACKLE, 43]) // Vital Spirit
}
pub fn pidove(id: u8, level: u8) -> GameMon {
    mon(id, 519, 50, level, 145, &[16, 45]) // Big Pecks: Gust, Growl
}
pub fn purrloin(id: u8, level: u8) -> GameMon {
    mon(id, 509, 41, level, 7, &[10, 45]) // Limber: Scratch, Growl
}
pub fn cottonee(id: u8, level: u8) -> GameMon {
    GameMon { gender: 1, ..mon(id, 546, 40, level, 158, &[75, 584, 78, 73]) }
}

/// One DS: the relay and the battle clients.
pub struct Game {
    /// Per client index, its party (as the game built it), each Pokémon with this game's ID.
    pub mons: Vec<Vec<GameMon>>,
    pub order: Vec<Vec<usize>>,
    pub shown: Vec<Option<usize>>,
    /// Per client, its battle positions (its places, left to right).
    pub positions: Vec<Vec<u8>>,
    pub mask: u32,
    pub wait_seq: u32,
    pub answers: Vec<Vec<u8>>,
    /// Our player's plan: a move slot per turn (after it: the first move), or [`RUN`]; Fight at
    /// position 1.
    pub plan: Vec<usize>,
    pub turn: usize,
    pub commands: Vec<u32>,
    /// Every server command the clients played, in order.
    pub played: Vec<scq::Command>,
    /// Every command 5 / 6's positions.
    pub replace_asked: Vec<Vec<u8>>,
    pub end: Option<Request>,
    pub detached: bool,
    pub level_cap: u32,
    /// The relay's mailbox version (7: level sync's `MonsCmd`; 4 = `MonsCmd` for VS only).
    pub version: u32,
    /// Frames this game's player takes to choose a move (0 = at once): the relay is busy meanwhile.
    pub think: usize,
    /// Frames left before this game's player has chosen.
    pub busy: usize,
    /// Frames this game has run; the frame each move menu opened (its choice lands `think`
    /// frames later).
    pub frames: usize,
    pub menus: Vec<usize>,
    /// Frames the clients take to load the battle (command 1: the game's opening, white until
    /// it arrives, then the intro); the relay is busy meanwhile. 0 = at once.
    pub intro: usize,
    /// The frame command 1 arrived (the white opening ended), once it has.
    pub setup_at: Option<usize>,
    /// Every `45 Experience` (ID, amount).
    pub exp_shown: Vec<(u32, u32)>,
    pub arranged: Vec<Vec<u8>>,
    pub levelled: bool,
    /// Our player's Poké Balls: per turn, `Some((ball, battle position))` = a ball at that foe
    /// instead of the plan's move (balls in wild doubles).
    pub balls: Vec<Option<(u16, u32)>>,
    /// Items the relay took out of this game's bag (request 3): (item, how many).
    pub taken: Vec<(u16, u32)>,
    /// Items the relay put in this game's bag (request 3 with the give bit).
    pub given: Vec<(u16, u32)>,
    /// The battle's zone the relay publishes (`None` = an older relay).
    pub zone: Option<u16>,
}

impl Game {
    /// A battle together: us (client 0, position 0), the foe (client 1, two places), our partner
    /// (client 2, position 2).
    pub fn together(ours: Vec<GameMon>, foes: Vec<GameMon>, partner: Vec<GameMon>, plan: Vec<usize>) -> Self {
        Game::new(vec![ours, foes, partner], vec![vec![0], vec![1, 3], vec![2]], CLIENTS_ALLY, plan)
    }

    /// A VS battle: us (client 0, two places), the other player (client 1).
    pub fn versus(ours: Vec<GameMon>, theirs: Vec<GameMon>, plan: Vec<usize>) -> Self {
        Game::new(vec![ours, theirs], vec![vec![0, 2], vec![1, 3]], CLIENTS_TWO, plan)
    }

    pub fn new(mons: Vec<Vec<GameMon>>, positions: Vec<Vec<u8>>, mask: u32, plan: Vec<usize>) -> Self {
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
            played: vec![],
            replace_asked: vec![],
            end: None,
            detached: false,
            level_cap: 100,
            version: 7,
            think: 0,
            busy: 0,
            frames: 0,
            menus: vec![],
            intro: 0,
            setup_at: None,
            exp_shown: vec![],
            arranged: vec![],
            levelled: false,
            balls: vec![],
            taken: vec![],
            given: vec![],
            zone: None,
        }
    }

    /// One frame passes: a player still choosing gets a frame closer to their choice.
    pub fn tick(&mut self) {
        self.frames += 1;
        self.busy = self.busy.saturating_sub(1);
    }

    pub fn done(&self) -> bool {
        self.end.is_some() || self.detached
    }

    pub fn client_of(&self, pos: u8) -> usize {
        self.positions.iter().position(|p| p.contains(&pos)).expect("a position of this battle")
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut s = Snapshot {
            // (a player still choosing: the relay waits for its client, not for a request)
            state: if self.busy > 0 { STATE_WAIT_CLIENTS } else { STATE_WAIT_HOST },
            wait_seq: self.wait_seq,
            client_mask: self.mask,
            data_max: 3000,
            level_cap: self.level_cap,
            version: self.version,
            zone: self.zone,
            ..Default::default()
        };
        for c in 0..self.mons.len() {
            s.answers[c] = Answer { answered: true, data: self.answers[c].clone() };
            let shown = self.shown[c].unwrap_or(self.mons[c].len());
            s.mons[c] = self.mons[c].iter().take(shown).map(GameMon::bytes).collect();
        }
        s
    }

    pub fn by_id(&mut self, id: u32) -> &mut GameMon {
        self.mons
            .iter_mut()
            .flatten()
            .find(|m| u32::from(m.id) == id)
            .unwrap_or_else(|| panic!("no Pokémon with ID {id} on this game"))
    }

    /// Carries out one request, as the relay and the clients would.
    pub fn apply(&mut self, request: Request) {
        match request {
            Request::Send { cmd: ARRANGE_CMD, data, .. } => {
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
            Request::Send { cmd: MONS_CMD, data, .. } => {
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
            Request::TakeItem { item, count } => {
                self.taken.push((item, count));
                self.wait_seq += 1;
            }
            Request::GiveItem { item, count } => {
                self.given.push((item, count));
                self.wait_seq += 1;
            }
            end @ Request::End { .. } => self.end = Some(end),
            Request::Detach { .. } => self.detached = true,
        }
    }

    pub fn play(&mut self, cmd: u32, data: &[u8], mask: u32) {
        self.commands.push(cmd);
        self.answers = vec![vec![0; 4]; self.mons.len()];
        match cmd {
            ACMD_SETUP => {
                self.setup_at = Some(self.frames);
                self.busy = self.intro;
            }
            ACMD_SERVER_COMMANDS => {
                let told = scq::decode(data).expect("the clients read every command");
                self.played.extend(told.iter().cloned());
                for (c, args) in told {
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
                self.menus.push(self.frames);
                self.busy = self.think;
                let slot = self.plan.get(self.turn).copied().unwrap_or(0);
                let ball = self.balls.get(self.turn).copied().flatten();
                self.turn += 1;
                let mut answer = Vec::new();
                for p in 0..self.positions[0].len() {
                    let m = &self.mons[0][self.order[0][p]];
                    let act = if m.hp == 0 {
                        0
                    } else if let Some((item, pos)) = ball {
                        2 | pos << 4 | u32::from(item) << 7
                    } else if slot == RUN {
                        ACTION_RUN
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
    pub fn own_hp(&self) -> Vec<(u16, u16)> {
        self.mons[0].iter().map(|m| (m.species, m.hp)).collect()
    }

    /// The partner's Pokémon's HP by species as this game shows them (a client of its own).
    pub fn hp_of(&self, client: usize) -> Vec<(u16, u16)> {
        self.mons[client].iter().map(|m| (m.species, m.hp)).collect()
    }
}
