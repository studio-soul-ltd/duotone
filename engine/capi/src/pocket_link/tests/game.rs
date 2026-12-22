//! The model of the game's side: src/code/pocket/pocket.cpp, one function per C++ function, named
//! after it (`where_now` = `whereNow`, `gate_start` = `gateStart` ...). Why a model, and how it is
//! kept honest: the top of tests.rs. A change to pocket.cpp's rules changes this file in the same
//! commit.
//!
//! Rust note: the items here are `pub` so the tests in the parent module can use them; the module
//! itself is private to the tests, so nothing outside them sees it.

use super::*;

/// pocket.cpp kRestTicks: after a pass that found nothing, one box every 8 field ticks.
pub const REST_TICKS: u32 = 8;

/// Pokémon `n`'s boxed record: a real one (encrypted, its checksum right), PID `n`, so its first
/// byte is `n` and its identity (duo_reader's `PartyBytes::identity`) is its own.
pub fn record(n: u8) -> [u8; 136] {
    record_met(n, 0)
}

/// The same, met at place `place` (block D +0x18): one PID, another Pokémon.
pub fn record_met(n: u8, place: u16) -> [u8; 136] {
    let mut blocks = [[0u8; 32]; 4];
    blocks[0][0] = 1; // species 1
    blocks[0][4..8].copy_from_slice(&ME.to_le_bytes());
    blocks[1][0x10] = n; // its IVs
    blocks[3][0x18..0x1A].copy_from_slice(&place.to_le_bytes());
    let p = duo_reader::mon::PartyBytes {
        pid: u32::from(n),
        flags: 0,
        checksum: 0,
        blocks,
        stats: [0; 84],
        plain: false,
    };
    let mut out = [0u8; 136];
    out.copy_from_slice(&p.encode()[..136]);
    out
}

/// Where a Pokémon goes (pocket.cpp kToStore / kNoApp / kQueueFull / kNoRoom).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Where {
    Store,
    NoApp,
    QueueFull,
    NoRoom,
}

/// What gatePoll says (pocket.h kGateOpen / kGateWait / kGateStart / kGateFail).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Poll {
    Open,
    Wait,
    Start,
    Fail,
}

/// The game's side of the mailbox, as src/code/pocket/pocket.cpp plays it. The gate's state is
/// the mailbox's `saveHeld`, as in the game.
pub struct Game {
    pub ram: Vec<u8>,
    pub at: u32,
    /// pocket.cpp g_wait.
    wait: u32,
    /// The save polled can show "couldn't save" (pocket.cpp g_mayFail: SaveFlow_Main's, our X
    /// menu's); false = any other of the game's savers (review M5).
    pub may_fail: bool,
    /// Pokémon the game's boxes got (their first byte), and whether every box is full.
    pub boxed: Vec<u8>,
    pub boxes_full: bool,
    /// Record 3's tie as the gate last put it there (in the block in memory); `saved_record3` = on
    /// the card (a boot reads it back).
    pub record3: Option<Tie>,
    saved_record3: Option<Tie>,
    /// pocket.cpp g_savedFront: the queue's front when the store was last written for a save,
    /// moved past what the game puts back in a box from there (review L2, re-review N1).
    saved_front: u32,
    /// The PC's open boxes, 30 slots each (0 = empty, else the Pokémon's first byte), as the game
    /// holds them in memory; `saved_pc` = as the last save wrote them (a reset goes back to it).
    pub pc: Vec<[u8; 30]>,
    saved_pc: Vec<[u8; 30]>,
    /// Record 3's flags bit 0 (IronSave::oldPcMoved) in the block in memory; `saved_record3_moved`
    /// = on the card (a boot reads it back).
    pub record3_moved: bool,
    saved_record3_moved: bool,
    /// pocket.cpp g_writing: a card write the gate let start runs (review L3, re-review N2).
    pub writing: bool,
    /// pocket.cpp g_cursor, g_emptyBoxes, g_ticks.
    cursor: usize,
    empty_boxes: usize,
    ticks: u32,
    /// What IronLevelCap(), getBadgeCount and IronGameSettings() give now (the game's state:
    /// a Gym's script sets a badge, the new-game page the settings): 17 / 0 / 0 at the start.
    pub level_cap: u32,
    pub badges: u32,
    pub settings: u32,
    /// The save read at the next boot has the Pocket Dimension (save_block.cpp pocketOn).
    pub pocket_on: bool,
}

impl Game {
    /// A game booted with ME's save read.
    pub fn new() -> Game {
        let mut g = Game {
            ram: vec![0; MAIN_RAM_SIZE as usize],
            at: AT,
            wait: 0,
            may_fail: true,
            boxed: Vec::new(),
            boxes_full: false,
            record3: None,
            saved_record3: None,
            saved_front: 0,
            pc: vec![[0; 30]; 8],
            saved_pc: vec![[0; 30]; 8],
            record3_moved: false,
            saved_record3_moved: false,
            writing: false,
            cursor: 0,
            empty_boxes: 0,
            ticks: 0,
            level_cap: 17,
            badges: 0,
            settings: 0,
            pocket_on: true,
        };
        g.set_trainer(ME);
        g.boot(AT);
        g
    }
    /// An old save's PC: these Pokémon in its boxes, in order (as the save holds them).
    pub fn with_pc(&mut self, pokemon: &[u8]) {
        for (i, &n) in pokemon.iter().enumerate() {
            self.pc[i / 30][i % 30] = n;
        }
        self.saved_pc = self.pc.clone();
    }
    /// The save's card write ran: the boxes as they are now are the saved ones (its poll said 2).
    pub fn written(&mut self) {
        self.write_ended();
        self.saved_pc = self.pc.clone();
        self.saved_record3_moved = self.record3_moved;
        self.saved_record3 = self.record3;
    }
    /// The Pokémon in the PC's boxes now.
    pub fn in_pc(&self) -> Vec<u8> {
        self.pc.iter().flatten().copied().filter(|&n| n != 0).collect()
    }
    /// The module is loaded anew at `at` (a boot, a reset: IRONPOCK_INIT, the rest 0), then the
    /// save is read (onLoad): the boxes as the save holds them.
    pub fn boot(&mut self, at: u32) {
        self.pc = self.saved_pc.clone();
        self.record3_moved = self.saved_record3_moved;
        self.record3 = self.saved_record3;
        self.at = at;
        let o = (at - MAIN_RAM) as usize;
        self.ram[o..o + mb::SIZE].fill(0);
        self.ram[o..o + 8].copy_from_slice(mb::MAGIC);
        self.set(mb::OFF_VERSION, mb::VERSION);
        self.on_load(self.pocket_on);
    }
    /// ours(): the mailbox is published.
    fn ours(&self) -> bool {
        self.get(mb::OFF_SELF) == self.at
    }
    /// IronPocket::onLoad(on): published, or withdrawn (pocket.cpp 8; its people and scene, a flag
    /// and a variable, aren't the link's).
    pub fn on_load(&mut self, on: bool) {
        if on {
            self.publish();
        } else {
            self.withdraw();
        }
    }
    /// IronPocket::onNewGame(on): a new game's setting, which changes only what the last load left
    /// the other way. Its older game's record 3 is gone (IronSave::setSettings).
    pub fn on_new_game(&mut self, on: bool) {
        self.record3 = None;
        self.record3_moved = false;
        if on != self.ours() {
            self.on_load(on);
        }
    }
    /// withdraw().
    fn withdraw(&mut self) {
        self.set(mb::OFF_SELF, 0);
        self.open();
        self.writing = false;
    }
    /// publish().
    fn publish(&mut self) {
        self.set(mb::OFF_SELF, self.at);
        self.set(mb::OFF_SAVE_DATA, SAVE);
        self.set(mb::OFF_SESSION, self.get(mb::OFF_SESSION) + 1);
        self.open();
        self.cursor = 0;
        self.empty_boxes = 0;
        self.saved_front = self.first_queued();
        self.writing = false;
    }
    /// takenUnsaved().
    /// takenUnsaved(): Pokémon taken since the last written store, or the PC page's changes
    /// since (the app's `unsavedChanges`, piece 4a-1).
    fn taken_unsaved(&self) -> bool {
        (self.get(mb::OFF_TAKEN_SEQ).wrapping_sub(self.saved_front) as i32) > 0
            || self.get(mb::OFF_UNSAVED_CHANGES) != 0
    }
    /// IronPocket::fieldStep(): the player free in the field, one frame.
    /// publishLimits(): the player's limits for the island's rules (pocket.cpp, 7).
    fn publish_limits(&mut self) {
        self.set(mb::OFF_LEVEL_CAP, self.level_cap);
        self.set(mb::OFF_BADGES, self.badges);
        self.set(mb::OFF_SETTINGS, self.settings);
    }
    pub fn field_step(&mut self) {
        if !self.ours() {
            return;
        }
        self.publish_limits();
        if self.get(mb::OFF_SAVE_HELD) != mb::HELD_NOTHING || self.writing {
            return;
        }
        if self.record3.is_none() {
            return;
        }
        let room = if self.record3_moved { self.get(mb::OFF_ROOM) } else { self.get(mb::OFF_ROOM_MAX) };
        if self.where_now_in(room) != Where::Store {
            return;
        }
        let boxes = self.pc.len();
        if self.empty_boxes >= boxes {
            self.ticks += 1;
            if self.ticks < REST_TICKS {
                return;
            }
            self.ticks = 0;
        }
        if self.cursor >= boxes {
            self.cursor = 0;
        }
        if let Some(slot) = self.pc[self.cursor].iter().position(|&n| n != 0) {
            let n = self.pc[self.cursor][slot];
            self.queue_from(n, mb::FROM_OLD_PC);
            self.pc[self.cursor][slot] = 0;
            self.empty_boxes = 0;
            return;
        }
        self.cursor += 1;
        if self.empty_boxes < boxes {
            self.empty_boxes += 1;
        }
    }
    /// The live game's trainer (its save data +0x19414): a new game changes it.
    pub fn set_trainer(&mut self, trainer: u32) {
        let o = (SAVE + SAVE_TRAINER - MAIN_RAM) as usize;
        self.ram[o..o + 4].copy_from_slice(&trainer.to_le_bytes());
    }
    fn trainer(&self) -> u32 {
        word(&self.ram, (SAVE + SAVE_TRAINER - MAIN_RAM) as usize)
    }
    pub fn get(&self, off: usize) -> u32 {
        word(&self.ram, (self.at - MAIN_RAM) as usize + off)
    }
    pub fn set(&mut self, off: usize, v: u32) {
        let o = (self.at - MAIN_RAM) as usize + off;
        self.ram[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn bump(&mut self, off: usize) {
        self.set(off, self.get(off) + 1);
    }
    /// answering().
    pub fn answering(&self) -> bool {
        self.ours()
            && self.get(mb::OFF_SERVED) != 0
            && self.get(mb::OFF_SERVED_SESSION) == self.get(mb::OFF_SESSION)
            && self.get(mb::OFF_GIVE_UPS_SEEN) == self.get(mb::OFF_SAVE_GIVE_UPS)
    }
    /// firstQueued().
    fn first_queued(&self) -> u32 {
        let (taken, returned) = (self.get(mb::OFF_TAKEN_SEQ), self.get(mb::OFF_RETURNED_SEQ));
        let queued = self.get(mb::OFF_DEPOSIT_SEQ);
        if returned.wrapping_sub(taken) <= queued.wrapping_sub(taken) { returned } else { taken }
    }
    /// queued().
    pub fn queued(&self) -> u32 {
        self.get(mb::OFF_DEPOSIT_SEQ).wrapping_sub(self.first_queued())
    }
    /// whereNow().
    fn where_now(&self) -> Where {
        self.where_now_in(self.get(mb::OFF_ROOM))
    }
    /// whereNow(room).
    fn where_now_in(&self, room: u32) -> Where {
        if !self.answering() {
            Where::NoApp
        } else if self.queued() >= mb::QUEUE_SLOTS {
            Where::QueueFull
        } else if self.queued() >= room {
            Where::NoRoom
        } else {
            Where::Store
        }
    }
    pub fn slot(&self, seq: u32) -> usize {
        (self.at - MAIN_RAM) as usize
            + mb::OFF_DEPOSITS
            + (seq % mb::QUEUE_SLOTS) as usize * mb::pocket_deposit::SIZE
    }
    /// queue(): the record (136 bytes of `n` here), then depositSeq last.
    fn queue(&mut self, n: u8) {
        self.queue_from(n, mb::FROM_CATCH);
    }
    fn queue_from(&mut self, n: u8, from: u32) {
        self.queue_record(&record(n), from);
    }
    /// queue() with these record bytes.
    pub fn queue_record(&mut self, mon: &[u8; 136], from: u32) {
        let seq = self.get(mb::OFF_DEPOSIT_SEQ);
        let s = self.slot(seq);
        self.ram[s..s + 4].copy_from_slice(&seq.to_le_bytes());
        self.ram[s + 4..s + 8].copy_from_slice(&from.to_le_bytes());
        let trainer = self.trainer();
        self.ram[s + 8..s + 12].copy_from_slice(&trainer.to_le_bytes());
        self.ram[s + mb::pocket_deposit::OFF_MON..s + mb::pocket_deposit::OFF_MON + 136].copy_from_slice(mon);
        self.set(mb::OFF_DEPOSIT_SEQ, seq + 1);
    }
    /// BoxSaveAccessor_InsertPkm: 1 put away, 0 every box full. `boxed` lists what it put away;
    /// it lands in the PC's first empty slot too (the game starts at the box on show: the order
    /// doesn't matter to the inbox, which moves whatever it finds).
    fn insert(&mut self, n: u8) -> bool {
        if self.boxes_full {
            return false;
        }
        self.boxed.push(n);
        if let Some(slot) = self.pc.iter_mut().flatten().find(|slot| **slot == 0) {
            *slot = n;
        }
        true
    }
    /// deposit() for one of the six calls (whereNow taken now): true = into the queue.
    pub fn deposit(&mut self, n: u8) -> bool {
        let where_ = self.where_now();
        self.deposit_to(n, where_)
    }
    fn deposit_to(&mut self, n: u8, where_: Where) -> bool {
        match where_ {
            Where::Store => {
                self.queue(n);
                return true;
            }
            Where::NoApp => self.bump(mb::OFF_NO_APP_TO_BOX),
            Where::QueueFull => self.bump(mb::OFF_QUEUE_FULL_TO_BOX),
            Where::NoRoom => self.bump(mb::OFF_FULL_TO_BOX),
        }
        self.insert(n);
        false
    }
    /// returnToBox(upto, counter): every deposit queued below `upto`, each counted at `counter`.
    fn return_to_box(&mut self, upto: u32, counter: usize) -> bool {
        while self.first_queued() != self.get(mb::OFF_DEPOSIT_SEQ) {
            let seq = self.first_queued();
            if (upto.wrapping_sub(seq) as i32) <= 0 {
                break;
            }
            let n = self.ram[self.slot(seq) + mb::pocket_deposit::OFF_MON];
            if !self.insert(n) {
                return false;
            }
            self.set(mb::OFF_RETURNED_SEQ, seq + 1);
            if self.saved_front == seq {
                self.saved_front = seq + 1;
            }
            self.bump(counter);
        }
        true
    }
    /// returnGivenBack().
    fn return_given_back(&mut self) -> bool {
        self.return_to_box(self.get(mb::OFF_GIVE_BACK), mb::OFF_FULL_TO_BOX)
    }
    /// returnQueueToBox().
    fn return_queue_to_box(&mut self) -> bool {
        self.return_to_box(self.get(mb::OFF_DEPOSIT_SEQ), mb::OFF_NO_APP_TO_BOX)
    }
    /// hold().
    fn hold(&mut self, why: u32) {
        self.set(mb::OFF_SAVE_HELD, why);
        self.wait = 0;
    }
    /// open().
    fn open(&mut self) {
        self.set(mb::OFF_SAVE_HELD, mb::HELD_NOTHING);
        self.set(mb::OFF_SAVE_HELD_ASKS, 0);
    }
    /// ask().
    fn ask(&mut self) {
        let t = self.trainer();
        self.set(mb::OFF_SAVE_TRAINER, t);
        self.bump(mb::OFF_SAVE_ASK);
        self.bump(mb::OFF_SAVE_HELD_ASKS);
        self.hold(mb::HELD_FOR_APP);
    }
    /// failOrHold().
    fn fail_or_hold(&mut self, why: u32) -> Poll {
        if self.may_fail {
            self.open();
            return Poll::Fail;
        }
        self.hold(why);
        Poll::Wait
    }
    /// withoutApp(): what holds the save, or HELD_NOTHING.
    fn without_app(&mut self) -> u32 {
        if !self.return_queue_to_box() {
            return mb::HELD_FOR_BOX;
        }
        if self.taken_unsaved() {
            return mb::HELD_TO_RETRY;
        }
        mb::HELD_NOTHING
    }
    /// startOr().
    fn start_or(&mut self, why: u32) -> Poll {
        if why != mb::HELD_NOTHING {
            return self.fail_or_hold(why);
        }
        self.open();
        self.writing = true;
        Poll::Start
    }
    /// retryBoxes().
    fn retry_boxes(&mut self) -> Poll {
        if !self.answering() {
            let why = self.without_app();
            return self.start_or(why);
        }
        if self.return_given_back() {
            self.ask();
        }
        Poll::Wait
    }
    /// IronPocket::gateStart(): true = held.
    pub fn gate_start(&mut self) -> bool {
        self.open();
        if self.ours() && !self.return_given_back() {
            self.hold(mb::HELD_FOR_BOX);
            return true;
        }
        if self.answering() {
            self.ask();
            return true;
        }
        let why = if self.ours() { self.without_app() } else { mb::HELD_NOTHING };
        if why != mb::HELD_NOTHING {
            self.hold(why);
            return true;
        }
        self.writing = true;
        false
    }
    /// IronPocket::gatePoll() (setStoreTie always has room here).
    pub fn gate_poll(&mut self) -> Poll {
        let held = self.get(mb::OFF_SAVE_HELD);
        if held == mb::HELD_NOTHING {
            return Poll::Open;
        }
        if held == mb::HELD_FOR_BOX {
            return if self.may_fail { self.fail_or_hold(mb::HELD_FOR_BOX) } else { self.retry_boxes() };
        }
        if held == mb::HELD_TO_RETRY {
            if self.may_fail {
                return self.fail_or_hold(mb::HELD_TO_RETRY);
            }
            if !self.answering() {
                return Poll::Wait;
            }
            self.wait += 1;
            if self.wait >= mb::RETRY_WAIT_POLLS {
                self.ask();
            }
            return Poll::Wait;
        }
        if self.get(mb::OFF_SAVE_ANSWER) != self.get(mb::OFF_SAVE_ASK) {
            self.wait += 1;
            if self.wait < mb::SAVE_WAIT_FRAMES {
                return Poll::Wait;
            }
            self.bump(mb::OFF_SAVE_GIVE_UPS);
            let why = self.without_app();
            return if self.may_fail { self.fail_or_hold(why) } else { self.start_or(why) };
        }
        let result = self.get(mb::OFF_SAVE_RESULT);
        if result == mb::RESULT_NO_STORE {
            return self.start_or(mb::HELD_NOTHING);
        }
        if result == mb::RESULT_WRITTEN {
            if !self.return_given_back() {
                return self.fail_or_hold(mb::HELD_FOR_BOX);
            }
            let o = (self.at - MAIN_RAM) as usize + mb::OFF_TIE;
            let mut hash = [0u8; 16];
            hash.copy_from_slice(&self.ram[o + 8..o + 24]);
            self.record3 =
                Some(Tie { generation: word(&self.ram, o), pokemon: word(&self.ram, o + 4), hash });
            self.saved_front = self.first_queued();
            if !self.record3_moved
                && self.get(mb::OFF_TAKEN_SEQ) == self.get(mb::OFF_DEPOSIT_SEQ)
                && self.in_pc().is_empty()
            {
                self.record3_moved = true;
            }
            return self.start_or(mb::HELD_NOTHING);
        }
        self.fail_or_hold(mb::HELD_TO_RETRY)
    }
    /// IronPocket::gateCancel(): true = it was held (the game's cancel is skipped).
    pub fn gate_cancel(&mut self) -> bool {
        if self.get(mb::OFF_SAVE_HELD) == mb::HELD_NOTHING {
            self.writing = false;
            return false;
        }
        self.open();
        true
    }
    /// A give-up counted (as gatePoll's): the app isn't answering until it has seen it.
    pub fn bump_give_ups(&mut self) {
        self.bump(mb::OFF_SAVE_GIVE_UPS);
    }
    /// IronPocket::writeEnded(): the save's poll said 2 or 3.
    pub fn write_ended(&mut self) {
        self.writing = false;
    }
}
