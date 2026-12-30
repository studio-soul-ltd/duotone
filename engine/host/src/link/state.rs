//! What the app's screens may ask a [`Link`] about: plain values, no decisions left to make.
//!
//! - [`LinkState`]: the battle as the battle panel, the co-op page and the control port see it
//!   ([`Link::state`]); with Game memory it also reads the battle's own data live ([`BattleView`]).
//! - [`Preview`]: Pick four's team preview screen ([`Link::team_preview`]).

use duo_reader::memory::GameMemory;
use duo_reader::mon::PARTY_SIZE;
use duo_reader::save::read_record;

use super::game::{self, *};
use super::{Link, Refuse, Role, Side};
use crate::mailbox::{ATTACH_YES, OFF_ATTACH, OFF_MAIN_MODULE, OFF_STATE, STATE_ENDING};

/// Frames our relay may wait for a request before the panel says "Waiting for …".
pub const WAITING_AFTER: u32 = 20;

/// A shared battle (a Battle together or a VS battle) as the co-op session asks about it: the one
/// running here, else the one waiting here for our engine to load, else the one pending.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SharedNow {
    /// Its number (0 = none).
    pub battle: u32,
    /// 0 none, 1 we host it, 2 we're its guest.
    pub role: u32,
    /// 0 together, 1 VS.
    pub kind: u32,
}

/// The engine side of a shared battle for the control port (tests read it).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SharedReport {
    /// 0 none, 1 host, 2 guest: the running battle's, else the pending one's.
    pub role: u32,
    pub battle: u32,
    /// One is to come: its battle hasn't asked yet, or waits for our engine to load.
    pub pending: bool,
    pub running: bool,
    pub versus: bool,
    /// Pieces from the other game not handed in yet / for the other game not taken yet.
    pub inbox: u32,
    pub outbox: u32,
    /// Pieces received / sent in all.
    pub received: u32,
    pub sent: u32,
    /// The winner kept from the last finished battle (as [`LinkState::winner`], but not live).
    pub winner: i32,
    pub waiting: bool,
}

/// One of our Pokémon in the battle's own party list (battle order: the first ones are out).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OurMon {
    /// The list has a Pokémon here.
    pub present: bool,
    /// Its party record could be found (the pointer is in main RAM).
    pub valid: bool,
    pub species: u16,
    /// Its held item, -1 when its record doesn't read.
    pub item: i32,
}

impl Default for OurMon {
    fn default() -> Self {
        OurMon { present: false, valid: false, species: 0, item: -1 }
    }
}

/// The battle's own data, read live from Game memory (for the battle panel).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BattleView {
    /// The game is in its closing (relay state Ending: the last message waits for A / a touch).
    pub ending: bool,
    /// The engine plays this battle, to its end (`attach` = yes): the next four are good.
    pub attached: bool,
    /// The clients' PokeCon, the player's client and the battle style (0 single, 1 double,
    /// 2 triple, 3 rotation).
    pub poke_con: u32,
    pub my_client: u32,
    pub style: u32,
    /// The battle's bag (0 = none).
    pub bag: u32,
    /// Our client's party in battle order (while the engine plays the battle): how many, and
    /// each one.
    pub our_count: u32,
    pub ours: [OurMon; 6],
}

/// Everything about the link a screen may ask.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LinkState {
    /// The live mailbox (0 = not found).
    pub mailbox: u32,
    /// The battle code is loaded / this battle has asked.
    pub in_battle: bool,
    pub asked: bool,
    /// The engine plays this game's battle here (we host it): our own engine runs.
    pub hosting: bool,
    /// A battle on the engine: hosted here or by the other player's game.
    pub on_engine: bool,
    /// The bag holds a Key Stone (read at this battle's Ask; an older relay: true).
    pub key_stone: bool,
    /// A battle together's one Mega Evolution is the partner's (picked this turn, or used).
    pub mega_taken: bool,
    /// The last battle that asked was a shared one that ended before its first turn was played here
    /// (called off, refused, or given up by either game): it ends as "ran away", and nobody won it.
    pub called_off: bool,
    /// Our relay waits for the other game (the other player is still choosing).
    pub waiting_for_partner: bool,
    /// A VS battle's winner from our side: 1 we won, 0 we lost, -1 a draw, -2 not known.
    pub winner: i32,
    pub shared: SharedNow,
    pub report: SharedReport,
    /// This battle is a dungeon run's and its roll refuses every Bag item but a Poké Ball (No
    /// Medicine, Q8: crate::runs::refuses_item): the battle panel greys them. Hosted here only (a
    /// battle together's guest: docs/DUNGEON_REVAMP.md branch 5).
    /// Whether a ball can be thrown at all is the game's own answer, which the panel reads
    /// (`canBall`): with neither, it greys the whole Bag button (review finding 3).
    pub run_refuses_items: bool,
    /// Read from Game memory; all default when [`Link::state`] got none.
    pub view: BattleView,
}

/// One Pokémon on the team preview screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewMon {
    pub species: u32,
    pub form: u32,
    pub level: u32,
    /// 0 male, 1 female, 2 none.
    pub gender: u32,
    /// Ours only (0 for the foe's: a preview doesn't show them).
    pub item: u32,
    pub hp: u32,
    pub max_hp: u32,
    /// Ours: the nickname in the game's text units (0 = none), from the party Pokémon.
    pub nick: [u16; 11],
    /// An Egg: it can't be picked, and nothing else is known of it (all 0, no nickname).
    pub egg: bool,
}

impl Default for PreviewMon {
    fn default() -> Self {
        PreviewMon {
            species: 0,
            form: 0,
            level: 0,
            gender: 2,
            item: 0,
            hp: 0,
            max_hp: 0,
            nick: [0; 11],
            egg: false,
        }
    }
}

/// Pick four's team preview screen (docs/BATTLE_ENGINE.md "Engine 14").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// 1 = show the screen (the battle waits for the picks), 2 = the picks are in, 0 = none.
    pub status: i32,
    /// The foe (a trainer id: battle_data.tsv gives "Leader Cheren"); `u32::MAX` = none.
    pub trainer: u32,
    /// 0 single (one lead), 1 double (two).
    pub style: u32,
    pub pick: u32,
    pub our_count: u32,
    pub their_count: u32,
    /// Party order.
    pub ours: [PreviewMon; 6],
    pub theirs: [PreviewMon; 6],
    /// The last picks' answer: 1 taken, 0 refused, -1 none yet.
    pub last_send: i32,
    /// Why they were refused.
    pub error: String,
    /// A VS battle: the other player's name, shown in place of the trainer's.
    pub title: String,
}

impl Default for Preview {
    fn default() -> Self {
        Preview {
            status: 0,
            trainer: u32::MAX,
            style: 1,
            pick: 0,
            our_count: 0,
            their_count: 0,
            ours: [PreviewMon::default(); 6],
            theirs: [PreviewMon::default(); 6],
            last_send: -1,
            error: String::new(),
            title: String::new(),
        }
    }
}

/// The held item of the party record at `record` (-1 when it isn't a Pokémon's record).
fn held_item(mem: &impl GameMemory, record: u32) -> i32 {
    // Rust note: `filter` keeps the `Some` only when the test is true; `map_or` turns the
    // `Option` into a plain value, with -1 for `None`.
    read_record(mem, record, true).filter(duo_reader::mon::Mon::is_some).map_or(-1, |m| i32::from(m.item))
}

/// A party record's address the glue would follow: all of it inside main RAM.
pub(super) fn record_in_ram(addr: u32) -> bool {
    game::in_ram(addr) && game::in_ram(addr + PARTY_SIZE as u32 - 1)
}

impl Link<'_> {
    /// A VS battle's winner from our side, live while the battle runs (the Host knows once the
    /// engine has decided), else the one kept from the last battle.
    fn winner_now(&self) -> i32 {
        match &self.battle {
            Some(Side::Host(h)) if self.running_role == Role::Host => {
                if let Some(w) = h.winner() {
                    return super::our_view_of(w);
                }
            }
            Some(Side::Guest(g)) => {
                if let Some(w) = g.winner() {
                    return super::guest_winner(w);
                }
            }
            _ => {}
        }
        self.winner
    }

    pub(super) fn shared_now(&self) -> SharedNow {
        if self.running != 0 {
            SharedNow { battle: self.running, role: self.running_role as u32, kind: self.running_kind }
        } else {
            self.shared_next()
        }
    }

    /// The shared battle to come (number and role 0 = none): the one that has asked and waits for
    /// our engine to load (still the co-op session's to call off when the partner declines or
    /// leaves, card 0pl6wz1d), else the pending one.
    fn shared_next(&self) -> SharedNow {
        let (battle, host, kind) = match &self.refuse {
            Refuse::Loading(Some(s)) => (s.battle, s.host, s.kind),
            _ => (self.shared_battle, self.shared_host, self.shared_kind),
        };
        let role = match (battle, host) {
            (0, _) => Role::None,
            (_, true) => Role::Host,
            (_, false) => Role::Guest,
        };
        SharedNow { battle, role: role as u32, kind }
    }

    fn shared_report(&self) -> SharedReport {
        let next = self.shared_next();
        let running = self.running != 0;
        let waiting = running && self.wait_frames > WAITING_AFTER;
        let shown = self.shared_now();
        SharedReport {
            role: shown.role,
            battle: shown.battle,
            pending: next.battle != 0,
            running,
            versus: shown.kind == 1,
            inbox: self.inbox.len() as u32,
            outbox: self.outbox.len() as u32,
            received: self.received,
            sent: self.sent,
            winner: self.winner,
            waiting,
        }
    }

    /// The battle's own data, read now.
    fn view(&self, mem: &impl GameMemory) -> BattleView {
        let mut v = BattleView::default();
        let mailbox = self.mailbox;
        // (only once this battle has asked: until then the mailbox is the last battle's, in Ending)
        let ours_now = self.in_battle && self.asked && super::live(mem, mailbox);
        v.ending = ours_now && u32_at(mem, mailbox + OFF_STATE as u32) == STATE_ENDING;
        // the engine plays this battle (attach = yes), to its end: the Host is let go at the end
        // request, the closing still shows the engine's Pokémon
        if ours_now && u32_at(mem, mailbox + OFF_ATTACH as u32) == ATTACH_YES {
            let main = u32_at(mem, mailbox + OFF_MAIN_MODULE as u32);
            if in_ram(main) {
                let setup = u32_at(mem, main + MAIN_SETUP);
                v.poke_con = main + MAIN_POKE_CON;
                v.my_client = u32::from(u8_at(mem, main + MAIN_MY_CLIENT));
                v.style = if in_ram(setup) { u32_at(mem, setup + SETUP_RULE) } else { 0 };
                v.attached = v.my_client < 4;
                if v.attached && in_ram(setup) {
                    let bag = u32_at(mem, setup + SETUP_BAG);
                    v.bag = if in_ram(bag) { bag } else { 0 };
                }
            }
        }
        if self.battle.is_some() {
            // our client's party[0]: the game reorders its members on a switch, so the first
            // ones are on the field
            let party = u32_at(mem, mailbox + OFF_MAIN_MODULE as u32) + MAIN_POKE_CON + POKE_CON_PARTIES;
            v.our_count = u32::from(u8_at(mem, party + PARTY_COUNT)).min(6);
            for (i, slot) in v.ours.iter_mut().enumerate().take(v.our_count as usize) {
                let battle_mon = u32_at(mem, party + 4 * i as u32);
                if battle_mon == 0 {
                    continue;
                }
                let record = u32_at(mem, battle_mon + BATTLE_MON_PARTY);
                let valid = record_in_ram(record);
                *slot = OurMon {
                    present: true,
                    valid,
                    species: (u32_at(mem, battle_mon + BATTLE_MON_SPECIES) & 0xFFFF) as u16,
                    item: if valid { held_item(mem, record) } else { -1 },
                };
            }
        }
        v
    }

    /// This battle refuses every Bag item but a Poké Ball (a run's No Medicine): hosted here, by the
    /// roll it plays with; as the guest of a battle together, by our own run's, which is the
    /// host's too (one run for two players: docs/DUNGEON_REVAMP.md "Built: run-coop"; kind 1, a
    /// VS battle, is in no run).
    fn run_refuses_items(&self) -> bool {
        let roll = match (&self.battle, &self.run) {
            (Some(Side::Host(h)), _) => h.run_roll(),
            (Some(Side::Guest(_)), Some(run)) if self.running_kind != 1 => &run.roll,
            _ => return false,
        };
        crate::runs::refuses_item(roll, false)
    }

    fn mega_taken(&self) -> bool {
        match &self.battle {
            Some(Side::Host(h)) => h.mega_taken(),
            Some(Side::Guest(g)) => g.mega_taken(),
            None => false,
        }
    }

    /// Everything a screen may ask. With `mem` the battle's own data is read now
    /// ([`LinkState::view`]); without, that part is empty.
    ///
    /// Rust note: `Option<&M>` is "maybe a reference": `None` here means "no memory to read".
    pub fn state<M: GameMemory>(&self, mem: Option<&M>) -> LinkState {
        LinkState {
            mailbox: self.mailbox,
            in_battle: self.in_battle,
            asked: self.asked,
            hosting: matches!(self.battle, Some(Side::Host(_))),
            on_engine: self.battle.is_some(),
            key_stone: self.key_stone,
            mega_taken: self.mega_taken(),
            called_off: self.called_off,
            waiting_for_partner: self.running != 0 && self.wait_frames > WAITING_AFTER,
            winner: self.winner_now(),
            shared: self.shared_now(),
            report: self.shared_report(),
            run_refuses_items: self.run_refuses_items(),
            view: mem.map_or_default(|m| self.view(m)),
        }
    }

    /// The team preview screen as it is now; `status` 1 = show it. Without a battle on the
    /// engine there is none (an empty one).
    pub fn team_preview(&self) -> Preview {
        if self.battle.is_none() {
            return Preview::default();
        }
        self.preview.clone()
    }
}
