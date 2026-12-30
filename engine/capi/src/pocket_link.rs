//! The Pocket link: the app's side of the game's `IRONPOCK` mailbox (src/mailboxes/IRONPOCK.json;
//! the game's side is src/code/pocket/pocket.cpp, built in while the build switch `pocket_store`
//! is on). docs/POCKET_DIMENSION.md "Built: the game side".
//!
//! Once a frame ([`PocketLink::frame`], through `duo_pocket_frame`):
//!
//! ```text
//! find the mailbox      the live copy, kept; looked for (duo-reader's finder) only while none is
//!                       held, plus a slow look at PMC's pool for a newer copy
//! a new session         the game read its save (a boot, a reset, the title screen's second
//!                       read) or the app loaded a save state: the store follows the save memory
//!                       (Keeper::reopen), then `served` / `servedSession` say so
//! give-ups              the game stopped waiting for a save answer: its queue went back to its
//!                       box; we keep what we took (the next save writes it) and say we've seen it
//! the live game         the store follows the game in memory (its trainer, read from the save
//!                       data the mailbox points at): `room` is always the running game's
//!                       (and `roomMax`, the room up to the absolute limit, for the old PC's
//!                       first move)
//! take deposits         each queued Pokémon into the store; `takenSeq` moves on
//! the player's limits   the game's level cap, badges and settings (piece 5), kept for the
//!                       island's rules (pocket_limits; read, never written)
//! answer a save ask     Keeper::commit has the app write its save memory to the `.sav`, then
//!                       writes the store file, the tie goes into the mailbox for
//!                       record 3 (or "failed": a save that can show it says "couldn't save",
//!                       any other asks again: review M5)
//! ```
//!
//! **Each side writes only its own fields** (the description's `by`): the game never writes
//! `served`, the app never writes the game's counters. So "the game gave up" (`saveGiveUps`) and
//! "the game started again" (`session`, or a copy we never served) can't be mistaken for each
//! other (review M1).
//!
//! **Never lost** (Playwright's rule for the store): the game only queues a Pokémon when `room`
//! says the store takes it and a queue slot is free; everything else goes to the game's own box.
//! A queued Pokémon is always taken: if the store filled up in between (it can't in piece 2b-1,
//! where only deposits change it), it goes in over the limit
//! (duo_pocket::Pocket::admit_from_old_pc), never back; one the store can't keep at all (past its
//! absolute limit) is given back (`giveBack`): the game puts it in its own box before it saves
//! (review N9), never dropped. After a give-up the app keeps every Pokémon it took.

use duo_pocket::store::STORE_MAX;
use duo_pocket::{Context, MemberId, MonBytes};
use duo_pocket_keep::{Followed, Keeper, WriteOut};
use duo_reader::mailbox::{Area, POOL_BYTES, copies};
use duo_reader::memory::{GameMemory, GameMemoryWrite, MAIN_RAM, MAIN_RAM_SIZE, in_main_ram};
use duo_reader::mon::PartyBytes;

use crate::pocket_limits::GameLimits;

/// The mailbox's numbers (generated from src/mailboxes/IRONPOCK.json: `make mailboxes`).
///
/// Rust note: `include!` pastes the generated file in here, inside a module of its own, so its
/// names are written `mb::OFF_SERVED`.
#[allow(dead_code)]
pub(crate) mod mb {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONPOCK.rs"));
}

/// While no mailbox is held: frames between looks, at first (PMC's pool; all of main RAM every
/// [`ALL_EVERY`]th look).
const LOOK_EVERY: u32 = 30;
/// ... after [`SLOW_AFTER`] looks found nothing (a ROM without the store: every release today).
const LOOK_EVERY_SLOW: u32 = 120;
const SLOW_AFTER: u32 = 60;
const ALL_EVERY: u32 = 10;
/// While a mailbox is held: frames between looks at PMC's pool for a newer copy (a game started
/// again elsewhere in memory leaves the old copy behind, still looking alive).
const WATCH_EVERY: u32 = 120;
/// The trainer + secret ID in the game's save data (save +0x19414: player block +0x14).
const SAVE_TRAINER: u32 = 0x19414;

/// What happened this frame, for the app (bits of `duo_pocket_frame`'s answer). Append-only:
/// piece 4's notices match on them.
pub mod happened {
    /// A new game session is served (the mailbox found, or the game read its save again).
    pub const FOUND: u32 = 1;
    /// Pokémon went into the store.
    pub const TOOK: u32 = 2;
    /// A save asked, and the store was written (the tie handed over).
    pub const SAVED: u32 = 4;
    /// A save asked, and the store couldn't be written: the game says it couldn't save.
    pub const SAVE_FAILED: u32 = 8;
    /// The game sent a Pokémon to its own box because the store was full (piece 4's notice
    /// "the store is full": pocket-keep's notice key `store_full`).
    pub const STORE_FULL: u32 = 16;
    /// The store was opened again from the save memory (the game read its save again, or the
    /// player went back to the saved game).
    pub const REOPENED: u32 = 32;
    /// A new game started in this slot: the store is a new, empty one for it.
    pub const NEW_GAME: u32 = 64;
    /// The mailbox is a version this app doesn't know: not served (the game uses its own box).
    pub const REFUSED: u32 = 128;
    /// The game stopped waiting for a save answer (it said "couldn't save"): seen; what the store
    /// took stays in it.
    pub const GAVE_UP: u32 = 256;
    /// The game sent a Pokémon to its own box because the store's file is refused (a newer
    /// Duotone's): nothing can go in.
    pub const STORE_REFUSED: u32 = 512;
    /// The game sent a Pokémon to its own box because both queue slots were taken (more than two
    /// in one frame: Poké Transfer's six).
    pub const QUEUE_FULL: u32 = 1024;
    /// The store file failed to write at the `RetryNoticeAsks`-th ask (or a later one) of a save
    /// that can't show "couldn't save" and waits, asking again (review M5; the game counts its
    /// asks: `saveHeldAsks`, review M1): piece 4's notice "Couldn't write the Pocket Dimension
    /// file. Trying again…", with [`PocketLink::save_problem`](super::PocketLink::save_problem)
    /// as the reason. Set at each failed answer from then on.
    pub const SAVE_RETRYING: u32 = 2048;
    /// A Pokémon the store can't keep (past its absolute limit) was given back: the game puts it
    /// in its own box (review N9).
    pub const GAVE_BACK: u32 = 4096;
    /// Each frame the game holds a save because a Pokémon the store didn't take fits in no box
    /// (`saveHeld` = HeldForBox: every box full): piece 4's notice to make room in a box.
    pub const SAVE_WAITS_FOR_BOX: u32 = 8192;
}

/// Where a Pokémon the game puts away now goes ([`PocketLink::goes`]). The numbers reach C
/// (`duo_pocket_where_now`) and the app matches on them: append-only, never renumbered. **5 is
/// taken** by the app's own "given back" (the fork's `PocketWarnings::Goes::BoxGaveBack`: told
/// after the fact by [`happened::GAVE_BACK`], never predicted here): the next variant here is 6.
///
/// Rust note: `#[repr(u8)]` with `= 0 …` fixes each variant's number, so `goes as u8` gives it
/// (a cast of a field-less enum to an integer; `c_int::from` then widens it without a cast).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Goes {
    /// The game's own box, as with no app: no store answers this game (no mailbox, a session not
    /// served, a give-up not seen yet, the link's test switch off).
    NoStore = 0,
    /// The store (the game queues it).
    Store = 1,
    /// The game's box: the store is full (its own limit, or a test's room cap; also while the old
    /// PC's first move holds it past its limit). It moves in by the inbox once there is room.
    BoxStoreFull = 2,
    /// The game's box: the store takes nothing (a newer Duotone's file, a file that couldn't be
    /// kept aside, a queue the game can't make).
    BoxStoreRefused = 3,
    /// The game's box: both queue slots are taken (more than two in one frame).
    BoxQueueFull = 4,
}

/// The mailbox search: when to look, and when each live copy was first seen.
#[derive(Debug, Default)]
struct Search {
    /// Frames until the next look.
    wait: u32,
    /// Looks made so far, and those in a row that found no copy.
    looks: u32,
    fruitless: u32,
    /// Each live copy of the last looks with the look it was first seen at: a copy first seen
    /// later is newer (a game started again), whatever its address.
    seen: Vec<(u32, u32)>,
}

impl Search {
    /// The look `addr` was first seen at (0: not seen).
    fn first_seen(&self, addr: u32) -> u32 {
        self.seen.iter().find(|s| s.0 == addr).map_or(0, |s| s.1)
    }
}

/// One game's Pocket link (one per running game, beside its [`Keeper`]).
#[derive(Debug)]
pub struct PocketLink {
    /// The live mailbox's address (0: none held).
    mailbox: u32,
    /// What we write into `served` (never 0).
    token: u32,
    search: Search,
    /// The keeper is as it was opened from the save: nothing followed, taken or written since,
    /// and no session served yet (the first session needs no reopen).
    as_opened: bool,
    /// The store took Pokémon since it was last opened or written.
    dirty: bool,
    /// The store's changes from the PC page since it was last opened or written (the mailbox's
    /// `unsavedChanges`: the game holds a save that would go ahead without us while it isn't 0).
    unsaved_changes: u32,
    /// A new number each time what the store's page and island show may have changed (a take, the
    /// PC page's change, a reopen, the player's limits): the PC page reads the store's view again
    /// only when it moved. Numbers come from one counter for every link in the process, so
    /// another save's store (a new handle) never repeats the number the page last saw.
    revision: u32,
    /// The queue is in a state the game can't make: nothing is taken and saves fail.
    stuck: bool,
    /// Why the last save's store write failed, until one is answered otherwise (review M5's
    /// notice).
    save_problem: Option<String>,
    /// The game's box counters as last seen (a rise = a Pokémon sent to the box with the app
    /// answering).
    full_to_box: u32,
    queue_full_to_box: u32,
    /// Deposits we gave back that the game hasn't yet returned to its box: their return counts in
    /// `fullToBox`, and was told at the give-back already (review S2), so the next rises take
    /// them off. Forgotten at a new session and at a give-up (the game then returns the whole
    /// queue through `noAppToBox` instead).
    given_back_pending: u32,
    /// A mailbox of an unknown version was met (logged once).
    refused_version: Option<u32>,
    /// Test switches (the control port's `pocket` `link`, dev apps only): the link not answering
    /// at all, and a cap on `room`.
    paused: bool,
    room_cap: Option<u32>,
    /// What the game last said about its player (piece 5: `levelCap`, `badges`, `settings`):
    /// `None` while no mailbox is held or the game hasn't written them yet.
    game_limits: Option<GameLimits>,
    /// Lines for the app's log since the last [`PocketLink::take_log`].
    log: Vec<String>,
}

/// The next revision number (PocketLink::revision): one counter for the whole process.
fn next_revision() -> u32 {
    // Rust note: an atomic counter can be shared by every link without a lock.
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl PocketLink {
    /// A new link; `token` is what it writes into `served` (0 is taken as 1).
    pub fn new(token: u32) -> PocketLink {
        PocketLink {
            mailbox: 0,
            token: token.max(1),
            search: Search::default(),
            as_opened: true,
            dirty: false,
            unsaved_changes: 0,
            revision: next_revision(),
            stuck: false,
            save_problem: None,
            full_to_box: 0,
            queue_full_to_box: 0,
            given_back_pending: 0,
            refused_version: None,
            paused: false,
            room_cap: None,
            game_limits: None,
            log: Vec::new(),
        }
    }

    /// The live mailbox's address (0: none).
    pub fn mailbox(&self) -> u32 {
        self.mailbox
    }

    /// The game in memory is no longer the one served (the app loaded a save state): a new token,
    /// so the mailbox found next is a new session; the held mailbox and the copies seen so far
    /// are forgotten (they were the other memory's), and the next frame looks again.
    pub fn forget_game(&mut self, token: u32) {
        self.token =
            if token == 0 || token == self.token { self.token.wrapping_add(1).max(1) } else { token };
        self.mailbox = 0;
        self.search.seen.clear();
        self.search.wait = 0;
    }

    /// Test switches (the control port, dev apps): `serve` false = the link doesn't answer at all
    /// (as an app that hangs: the game's save waits, then gives up); `room_cap` = at most this
    /// much `room` and `roomMax` (Some(0): the game sends everything to its box and moves nothing
    /// out of a box, as for a store at its absolute limit).
    pub fn set_test(&mut self, serve: bool, room_cap: Option<u32>) {
        self.paused = !serve;
        self.room_cap = room_cap;
    }

    /// Where a Pokémon the game puts away now goes, and why it is the game's box while a store is
    /// there: the game's own test, in its order (src/code/pocket/pocket.cpp whereNow: the app
    /// answers this session, then a free queue slot, then `room`); [`no_room`](Self::no_room) says
    /// why `room` is 0. The app's caught screen words it (docs/POCKET_DIMENSION.md "Built: the
    /// Store's warnings"; sampled at the battle's start: nothing changes `room` during a battle).
    /// The link's test switch `paused` isn't looked at: the game doesn't know it, so a paused link
    /// still reads as the store here, as the game decides.
    pub fn goes(&self, mem: &impl GameMemory, keeper: &Keeper) -> Goes {
        let at = self.mailbox;
        if at == 0 || !is_live(mem, at) || !self.answering(mem, at) {
            return Goes::NoStore;
        }
        let queued = queued(mem, at);
        if queued >= mb::QUEUE_SLOTS {
            Goes::BoxQueueFull
        } else if queued < u32_at(mem, at + mb::OFF_ROOM as u32) {
            Goes::Store
        } else {
            self.no_room(keeper)
        }
    }

    /// Why the store has no room: one answer for the prediction ([`goes`](Self::goes)) and the
    /// bit after the fact ([`box_counters`](Self::box_counters)), so the two never disagree
    /// (review S1). Refused while nothing may go in at all (a file that isn't ours to write, a
    /// queue the game can't make: not [`writable`](Self::writable)), else full.
    fn no_room(&self, keeper: &Keeper) -> Goes {
        if self.writable(keeper) { Goes::BoxStoreFull } else { Goes::BoxStoreRefused }
    }

    /// The PC page changed the store (piece 4a-1: a Pokémon moved in or out, a record edited,
    /// the order chosen): the next save must write it, and a save that would go ahead without
    /// us is held until it does (the mailbox's `unsavedChanges`, written each frame).
    pub fn store_changed(&mut self) {
        self.dirty = true;
        self.as_opened = false;
        self.unsaved_changes = self.unsaved_changes.saturating_add(1);
        self.revision = next_revision();
    }

    /// The island's own time changed what it shows (a tile cleared by its Pokémon: piece 4c-1):
    /// the next save writes it and the page reads the store again, but no Pokémon moved, so the
    /// save gate (`unsavedChanges`, which guards against a Pokémon being in two saves) isn't
    /// held for it (review S3).
    pub fn island_changed(&mut self) {
        self.dirty = true;
        self.as_opened = false;
        self.revision = next_revision();
    }

    /// The player looked at the island (4c-3b branch 3: duo_pocket_away_seen started the "While
    /// you were away" counts again): the next save writes it and a game that reads its save
    /// again opens the store from it again, but the page shows nothing new (no new revision) and
    /// no Pokémon moved (the save gate isn't held).
    pub fn looked(&mut self) {
        self.dirty = true;
        self.as_opened = false;
    }

    /// Something the page shows changed but not the store (the player's limits: a badge opens a
    /// boulder's card): the page reads the store's view again; nothing for a save to write.
    pub fn view_changed(&mut self) {
        self.revision = next_revision();
    }

    /// What the game last said about its player's limits (piece 5; `None`: nothing yet).
    pub fn game_limits(&self) -> Option<GameLimits> {
        self.game_limits
    }

    /// What the store's page and island show may have changed since the last time this said the
    /// same number: the store's contents, or only the player's limits ([`view_changed`](Self::view_changed):
    /// a bump alone doesn't mean a store change to save).
    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// The store may change now: its file can be written (not a newer Duotone's file, nothing
    /// refused at opening) and the link isn't stuck. Deposits get no room otherwise, and the PC
    /// page changes nothing (it shows the game's boxes).
    pub fn writable(&self, keeper: &Keeper) -> bool {
        keeper.opened().refused.is_none() && !self.stuck
    }

    /// The link serves the live game's mailbox now (this session): the PC page shows the store
    /// instead of the game's boxes only then.
    pub fn serving(&self, mem: &impl GameMemory) -> bool {
        let at = self.mailbox;
        at != 0 && !self.paused && is_live(mem, at) && self.answering(mem, at)
    }

    /// The records of everyone in the store, one after the other; None while that can't be told for
    /// certain: nobody serves the game, the store isn't the save's own or can't be written
    /// ([`Keeper::holds_everyone`]), or a Pokémon is still on its way in. `in_game`: the game has the
    /// Pocket (its setting); without it there is no link to ask, and the store must be empty.
    pub fn everyone(&self, mem: &impl GameMemory, keeper: &Keeper, in_game: bool) -> Option<Vec<u8>> {
        let members = keeper.pocket().store().members();
        let settled =
            if in_game { self.serving(mem) && queued(mem, self.mailbox) == 0 } else { members.is_empty() };
        (settled && self.writable(keeper) && keeper.holds_everyone())
            .then(|| members.iter().flat_map(|member| member.mon).collect())
    }

    /// The log's lines since the last call.
    pub fn take_log(&mut self) -> Vec<String> {
        std::mem::take(&mut self.log)
    }

    /// Why the last save's store write failed, while saves keep failing (None once one is written):
    /// the reason in piece 4's notice ([`happened::SAVE_RETRYING`]).
    pub fn save_problem(&self) -> Option<&str> {
        self.save_problem.as_deref()
    }

    /// One emulated frame. `sav` = the save memory as the emulator holds it (the store opens
    /// from it again at a new session); `write_out` writes it to the `.sav` (a save ask's
    /// commit calls it: Keeper::commit). Gives [`happened`] bits.
    pub fn frame(
        &mut self,
        mem: &mut impl GameMemoryWrite,
        keeper: &mut Keeper,
        sav: &[u8],
        write_out: WriteOut,
        ctx: &Context,
    ) -> u32 {
        if self.paused {
            return 0;
        }
        self.find(mem);
        let at = self.mailbox;
        self.read_limits(mem, at);
        if at == 0 {
            return if self.refused_version.is_some() { happened::REFUSED } else { 0 };
        }
        let mut out = 0;
        let session = u32_at(mem, at + mb::OFF_SESSION as u32);
        if u32_at(mem, at + mb::OFF_SERVED as u32) != self.token
            || u32_at(mem, at + mb::OFF_SERVED_SESSION as u32) != session
        {
            out |= self.new_session(mem, keeper, sav, session);
        }
        out |= self.see_give_ups(mem);
        out |= self.follow_live_game(mem, keeper, sav);
        out |= self.take_deposits(mem, keeper, sav, ctx);
        out |= self.answer_save(mem, keeper, sav, write_out);
        mem.write_u32(at + mb::OFF_ROOM as u32, self.room(keeper));
        mem.write_u32(at + mb::OFF_ROOM_MAX as u32, self.room_max(keeper));
        mem.write_u32(at + mb::OFF_UNSAVED_CHANGES as u32, self.unsaved_changes);
        if u32_at(mem, at + mb::OFF_SAVE_HELD as u32) == mb::HELD_FOR_BOX {
            out |= happened::SAVE_WAITS_FOR_BOX;
        }
        out | self.box_counters(mem, keeper)
    }

    /// The game's limits from the mailbox at `at` (0: none held, so none known); a change makes
    /// the page read the store again ([`view_changed`](Self::view_changed)).
    fn read_limits(&mut self, mem: &impl GameMemory, at: u32) {
        let now = if at == 0 {
            None
        } else {
            let f = |off: usize| u32_at(mem, at + off as u32);
            GameLimits::from_words(f(mb::OFF_LEVEL_CAP), f(mb::OFF_BADGES), f(mb::OFF_SETTINGS))
        };
        if now != self.game_limits {
            self.game_limits = now;
            self.view_changed();
        }
    }

    /// The game answers this copy as served: our token, this session, every give-up seen (the
    /// game's `answering()`).
    fn answering(&self, mem: &impl GameMemory, at: u32) -> bool {
        let f = |off: usize| u32_at(mem, at + off as u32);
        f(mb::OFF_SERVED) == self.token
            && f(mb::OFF_SERVED_SESSION) == f(mb::OFF_SESSION)
            && f(mb::OFF_GIVE_UPS_SEEN) == f(mb::OFF_SAVE_GIVE_UPS)
    }

    /// Hold the live copy; look for one (duo-reader's finder) only while none is held, and at
    /// PMC's pool now and then for a newer copy than the one held.
    fn find(&mut self, mem: &impl GameMemory) {
        if self.mailbox != 0 && !is_live(mem, self.mailbox) {
            self.log.push(format!("pocket: the mailbox at {:#x} is gone", self.mailbox));
            self.mailbox = 0;
            self.search.wait = 0;
        }
        if self.search.wait > 0 {
            self.search.wait -= 1;
            return;
        }
        let held = self.mailbox != 0;
        let area = if !held && self.search.looks.is_multiple_of(ALL_EVERY) { Area::All } else { Area::Pool };
        self.search.looks += 1;
        let look = self.search.looks;
        let found = copies(mem, mb::MAGIC, mb::OFF_SELF, area);
        // copies outside the area looked at are still remembered (the pool is inside all of RAM)
        let mut seen: Vec<(u32, u32)> =
            self.search.seen.iter().copied().filter(|s| area == Area::Pool && !in_pool(s.0)).collect();
        seen.extend(found.iter().map(|&a| {
            (
                a,
                match self.search.first_seen(a) {
                    0 => look,
                    first => first,
                },
            )
        }));
        self.search.seen = seen;
        // the newest copy (ties: the lowest address) of a version we know; `only_new`: one we
        // haven't served (a copy we served is taken only when none is held: the held one was
        // lost for a moment)
        let token = self.token;
        let newest = |only_new: bool| {
            self.search
                .seen
                .iter()
                .copied()
                .filter(|&(a, _)| {
                    found.contains(&a) && u32_at(mem, a + mb::OFF_VERSION as u32) == mb::VERSION
                })
                .filter(|&(a, _)| !only_new || u32_at(mem, a + mb::OFF_SERVED as u32) != token)
                // Rust note: `Reverse` flips an ordering, so among copies first seen at the same
                // look the lowest address wins (as the battle link's finder). Which of two such
                // copies is the live game's is not known: the module loads at the same address
                // every boot, so the case is close to theoretical (review 2, L10)
                .max_by_key(|&(a, first)| (first, std::cmp::Reverse(a)))
        };
        if held {
            let held_first = self.search.first_seen(self.mailbox);
            if let Some((a, first)) = newest(true)
                && first > held_first
            {
                self.log.push(format!(
                    "pocket: a newer mailbox at {a:#x} (the one at {:#x} is left)",
                    self.mailbox
                ));
                self.mailbox = a;
            }
            self.search.wait = WATCH_EVERY;
            return;
        }
        match newest(true).or_else(|| newest(false)) {
            Some((a, _)) => {
                self.mailbox = a;
                self.search.fruitless = 0;
                self.refused_version = None;
                self.search.wait = WATCH_EVERY;
            }
            None => {
                self.search.fruitless += 1;
                self.search.wait =
                    if self.search.fruitless >= SLOW_AFTER { LOOK_EVERY_SLOW } else { LOOK_EVERY };
                if let Some(&a) = found.first() {
                    let v = u32_at(mem, a + mb::OFF_VERSION as u32);
                    if self.refused_version != Some(v) {
                        self.refused_version = Some(v);
                        self.log.push(format!(
                            "pocket: the game's mailbox is version {v}, this app knows {}: not served (an update is needed)",
                            mb::VERSION
                        ));
                    }
                }
            }
        }
    }

    /// A new session: the game read its save (or a save state was loaded), so the store follows
    /// the save memory, whatever it took since its last write (the game lost that too). Not for
    /// the first session of a keeper just opened from that same save memory.
    fn new_session(
        &mut self,
        mem: &mut impl GameMemoryWrite,
        keeper: &mut Keeper,
        sav: &[u8],
        session: u32,
    ) -> u32 {
        let at = self.mailbox;
        let mut out = happened::FOUND;
        if !self.as_opened {
            match keeper.reopen(sav) {
                Ok(()) => {
                    out |= happened::REOPENED;
                    self.log.push(
                        "pocket: the game read its save again: the store is as the save names it".into(),
                    );
                }
                Err(e) => self.log.push(format!("pocket: the game read its save again, but {e}")),
            }
        }
        self.as_opened = false;
        self.dirty = false;
        self.unsaved_changes = 0;
        self.revision = next_revision();
        self.stuck = false;
        self.save_problem = None;
        self.full_to_box = u32_at(mem, at + mb::OFF_FULL_TO_BOX as u32);
        self.queue_full_to_box = u32_at(mem, at + mb::OFF_QUEUE_FULL_TO_BOX as u32);
        self.given_back_pending = 0;
        mem.write_u32(at + mb::OFF_SERVED as u32, self.token);
        mem.write_u32(at + mb::OFF_SERVED_SESSION as u32, session);
        out
    }

    /// The game gave up waiting at a save (it said "couldn't save" and put what we never took
    /// back in its box): we keep what we took, skip what it gave back, never answer the ask it
    /// gave up on, and say we've seen it (the game answers us again then).
    fn see_give_ups(&mut self, mem: &mut impl GameMemoryWrite) -> u32 {
        let at = self.mailbox;
        let ups = u32_at(mem, at + mb::OFF_SAVE_GIVE_UPS as u32);
        if ups == u32_at(mem, at + mb::OFF_GIVE_UPS_SEEN as u32) {
            return 0;
        }
        let first = first_queued(mem, at);
        mem.write_u32(at + mb::OFF_TAKEN_SEQ as u32, first);
        // (what we gave back and the game hadn't returned yet goes back with the whole queue,
        // counted in noAppToBox: nothing to take off fullToBox any more)
        self.given_back_pending = 0;
        mem.write_u32(at + mb::OFF_SAVE_ANSWER as u32, u32_at(mem, at + mb::OFF_SAVE_ASK as u32));
        mem.write_u32(at + mb::OFF_GIVE_UPS_SEEN as u32, ups);
        self.log.push(format!(
            "pocket: the game stopped waiting for the store at a save ({ups} so far): what the store took stays{}",
            if self.dirty { " (the next save writes it)" } else { "" }
        ));
        happened::GAVE_UP
    }

    /// The store follows the game in memory: its trainer, read from the save data the mailbox
    /// points at (0 or not readable: no game yet, nothing changes).
    fn follow_live_game(&mut self, mem: &impl GameMemory, keeper: &mut Keeper, sav: &[u8]) -> u32 {
        let save = u32_at(mem, self.mailbox + mb::OFF_SAVE_DATA as u32);
        if !in_main_ram(save) {
            return 0;
        }
        self.follow(keeper, u32_at(mem, save + SAVE_TRAINER), sav)
    }

    /// Every queued deposit into the store (none the game gave back to its box).
    fn take_deposits(
        &mut self,
        mem: &mut impl GameMemoryWrite,
        keeper: &mut Keeper,
        sav: &[u8],
        ctx: &Context,
    ) -> u32 {
        let at = self.mailbox;
        let queued = u32_at(mem, at + mb::OFF_DEPOSIT_SEQ as u32);
        let mut taken = first_queued(mem, at);
        let mut out = 0;
        while taken != queued {
            if queued.wrapping_sub(taken) > mb::QUEUE_SLOTS {
                // never written by the game: a mailbox in a state it can't be in; nothing is
                // taken from it (no slot can be trusted), and no save goes through with it
                self.stick(format!("{queued} queued but {taken} taken: not a queue, left alone"));
                break;
            }
            let slot = at
                + (mb::OFF_DEPOSITS + (taken % mb::QUEUE_SLOTS) as usize * mb::pocket_deposit::SIZE) as u32;
            let seq = u32_at(mem, slot + mb::pocket_deposit::OFF_SEQ as u32);
            let trainer = u32_at(mem, slot + mb::pocket_deposit::OFF_TRAINER as u32);
            let from = u32_at(mem, slot + mb::pocket_deposit::OFF_FROM as u32);
            let mut mon: MonBytes = [0; duo_pocket::mon::MON_BYTES];
            if seq != taken || !mem.read(slot + mb::pocket_deposit::OFF_MON as u32, &mut mon) {
                // can't happen either (the game writes the slot before depositSeq): left queued
                self.stick(format!(
                    "deposit {taken} isn't readable (slot says {seq}): left in the game's queue"
                ));
                break;
            }
            out |= self.follow(keeper, trainer, sav);
            if from == mb::FROM_OLD_PC
                && let Some(id) = already_held(keeper, &mon)
            {
                // a box Pokémon the store already holds (review M1: a store file newer than the
                // save, so the save's boxes still have what the store took): taken, not added,
                // so it is in the store once
                self.log.push(format!(
                    "pocket: deposit {taken} (from the boxes) is member {} already: not added again",
                    id.0
                ));
                taken = taken.wrapping_add(1);
                continue;
            }
            let pocket = keeper.pocket_mut();
            match pocket.admit(mon, ctx).or_else(|_| pocket.admit_from_old_pc(mon, ctx)) {
                Ok(id) => {
                    self.log.push(format!("pocket: deposit {taken} (from {from}) is member {}", id.0));
                    self.dirty = true;
                    self.revision = next_revision();
                    self.as_opened = false;
                    out |= happened::TOOK;
                }
                Err(e) => {
                    // past the store's absolute limit (720): it can't be kept. Given back with
                    // everything queued after it (the store takes none of them either): the game
                    // puts them in its own box before its next save (review N9; never dropped,
                    // the game's memory is the only place they are)
                    out |=
                        self.give_back(mem, taken, queued, format!("deposit {taken} can't be kept ({e:?})"));
                    break;
                }
            }
            taken = taken.wrapping_add(1);
        }
        mem.write_u32(at + mb::OFF_TAKEN_SEQ as u32, taken);
        out
    }

    /// Every deposit from `from` (the one that can't be kept) below `upto` still queued goes back
    /// to the game's box (`giveBack`): the game does it before its next save. Logged once per
    /// give-back; the ones not given back before are counted in `given_back_pending`.
    fn give_back(&mut self, mem: &mut impl GameMemoryWrite, from: u32, upto: u32, why: String) -> u32 {
        let at = self.mailbox + mb::OFF_GIVE_BACK as u32;
        let before = u32_at(mem, at);
        if before == upto {
            return 0;
        }
        // (counters wrap: compared as a distance; deposits below an earlier give-back are counted)
        let new_from = if (before.wrapping_sub(from) as i32) > 0 { before } else { from };
        self.given_back_pending = self.given_back_pending.wrapping_add(upto.wrapping_sub(new_from));
        mem.write_u32(at, upto);
        self.log.push(format!("pocket: {why}: given back to the game's box (deposits before {upto})"));
        happened::GAVE_BACK
    }

    /// The queue is in a state the game can't make (a queue longer than its slots, a slot that
    /// isn't the expected deposit: review L9): nothing taken, and every store write fails until a
    /// new session (`room` 0 meanwhile), since no slot can be trusted to give back: a save that
    /// can show "couldn't save" does, any other waits with the notice (review L4). Logged once.
    fn stick(&mut self, why: String) {
        if !self.stuck {
            self.log.push(format!("pocket: {why}; saves fail until the game starts again"));
        }
        self.stuck = true;
    }

    /// The game's save ask, answered once.
    fn answer_save(
        &mut self,
        mem: &mut impl GameMemoryWrite,
        keeper: &mut Keeper,
        sav: &[u8],
        write_out: WriteOut,
    ) -> u32 {
        let at = self.mailbox;
        let ask = u32_at(mem, at + mb::OFF_SAVE_ASK as u32);
        if ask == u32_at(mem, at + mb::OFF_SAVE_ANSWER as u32) {
            return 0;
        }
        let trainer = u32_at(mem, at + mb::OFF_SAVE_TRAINER as u32);
        let asks = u32_at(mem, at + mb::OFF_SAVE_HELD_ASKS as u32);
        let mut out = self.follow(keeper, trainer, sav);
        let result = if self.stuck {
            out |= happened::SAVE_FAILED
                | self.failed_write(asks, "the game's Pokémon queue can't be read".into());
            mb::RESULT_FAILED
        } else if keeper.opened().refused.is_some() && !self.dirty {
            // a newer Duotone's store is here: nothing was taken (room was 0), so the save goes
            // ahead and leaves record 3 alone
            self.log.push("pocket: save: the store file isn't ours to write; saved without it".into());
            mb::RESULT_NO_STORE
        } else {
            let committed = keeper.commit(trainer, write_out);
            if let Some(Err(why)) = keeper.written_out() {
                self.log.push(format!(
                    "pocket: save: the save memory wasn't written to the .sav first ({why}); the store \
                     is written as the disk's save says"
                ));
            }
            match committed {
                Ok(tie) => {
                    mem.write(at + mb::OFF_TIE as u32, &tie.to_bytes());
                    self.dirty = false;
                    self.unsaved_changes = 0;
                    self.as_opened = false;
                    out |= happened::SAVED;
                    self.log.push(format!(
                        "pocket: save: store generation {} ({} Pokémon)",
                        tie.generation, tie.pokemon
                    ));
                    mb::RESULT_WRITTEN
                }
                Err(e) => {
                    out |= happened::SAVE_FAILED | self.failed_write(asks, e.to_string());
                    mb::RESULT_FAILED
                }
            }
        };
        if result != mb::RESULT_FAILED {
            self.save_problem = None;
        }
        mem.write_u32(at + mb::OFF_SAVE_RESULT as u32, result);
        mem.write_u32(at + mb::OFF_SAVE_ANSWER as u32, ask);
        out
    }

    /// A store write failed (`why`) at the held save's `asks`-th ask (`saveHeldAsks`). Logged
    /// when the reason changes; from the `RetryNoticeAsks`-th ask, [`happened::SAVE_RETRYING`].
    fn failed_write(&mut self, asks: u32, why: String) -> u32 {
        if self.save_problem.as_deref() != Some(why.as_str()) {
            self.log.push(format!("pocket: save: the store couldn't be written ({why})"));
        }
        self.save_problem = Some(why);
        if asks >= mb::RETRY_NOTICE_ASKS { happened::SAVE_RETRYING } else { 0 }
    }

    /// The store follows the game `trainer` (Keeper::follow), as [`happened`] bits.
    fn follow(&mut self, keeper: &mut Keeper, trainer: u32, sav: &[u8]) -> u32 {
        match keeper.follow(trainer, sav) {
            Followed::Same => 0,
            Followed::Adopted => {
                self.as_opened = false;
                0
            }
            Followed::Reopened => {
                self.revision = next_revision();
                self.dirty = false;
                self.unsaved_changes = 0;
                self.as_opened = false;
                self.log
                    .push(format!("pocket: game {trainer:08x} is the saved game again: its store reopened"));
                happened::REOPENED
            }
            Followed::NewGame => {
                self.revision = next_revision();
                self.dirty = false;
                self.unsaved_changes = 0;
                self.as_opened = false;
                self.log.push(format!("pocket: game {trainer:08x} is a new game: a new store"));
                happened::NEW_GAME
            }
        }
    }

    /// How many more Pokémon the store takes now, under its own limit (0 when its file can't be
    /// written: then nothing may go in, since it could never be saved; 0 while a deposit is stuck).
    fn room(&self, keeper: &Keeper) -> u32 {
        self.room_under(keeper, keeper.pocket().store().space())
    }

    /// The same up to its absolute limit ([`STORE_MAX`]): the room the old PC's first move may
    /// use (Q10: it takes everything, past the store's own limit; src/code/pocket/pocket.cpp
    /// `fieldStep`).
    fn room_max(&self, keeper: &Keeper) -> u32 {
        self.room_under(keeper, STORE_MAX)
    }

    /// Room under `limit`: 0 when nothing may go in at all; the test switch's `room_cap` caps it
    /// (tools/debug/pocket_game.py's `oldpc` holds Pokémon in the boxes that way).
    fn room_under(&self, keeper: &Keeper, limit: usize) -> u32 {
        if !self.writable(keeper) {
            return 0;
        }
        let room = limit.saturating_sub(keeper.pocket().store().members().len()) as u32;
        self.room_cap.map_or(room, |cap| room.min(cap))
    }

    /// The game's box counters: a rise = Pokémon it sent to its own box while we answered.
    /// `fullToBox` also counts the deposits we gave back as the game returns them (pocket.cpp
    /// returnGivenBack): those were told at the give-back ([`happened::GAVE_BACK`]), so as many as
    /// are pending are taken off the rise, and only the game's own "no room" choices are told
    /// (review S2). (A rise that holds both in one frame is taken off first: silence over a second
    /// warning; the two never meet in one frame today.)
    fn box_counters(&mut self, mem: &impl GameMemory, keeper: &Keeper) -> u32 {
        let at = self.mailbox;
        let mut out = 0;
        let full = u32_at(mem, at + mb::OFF_FULL_TO_BOX as u32);
        if full != self.full_to_box {
            let rise = full.wrapping_sub(self.full_to_box);
            let returned = rise.min(self.given_back_pending);
            self.given_back_pending -= returned;
            let chosen = rise - returned;
            self.full_to_box = full;
            if chosen > 0 {
                out |= match self.no_room(keeper) {
                    Goes::BoxStoreRefused => happened::STORE_REFUSED,
                    _ => happened::STORE_FULL,
                };
            }
        }
        let queue = u32_at(mem, at + mb::OFF_QUEUE_FULL_TO_BOX as u32);
        if queue != self.queue_full_to_box {
            self.queue_full_to_box = queue;
            out |= happened::QUEUE_FULL;
        }
        out
    }
}

/// The oldest deposit still in the queue: neither taken nor given back to the game's box (the
/// game's `firstQueued`: both counters only go up and never pass `depositSeq`).
fn first_queued(mem: &impl GameMemory, at: u32) -> u32 {
    let queued = u32_at(mem, at + mb::OFF_DEPOSIT_SEQ as u32);
    let taken = u32_at(mem, at + mb::OFF_TAKEN_SEQ as u32);
    let returned = u32_at(mem, at + mb::OFF_RETURNED_SEQ as u32);
    if returned.wrapping_sub(taken) <= queued.wrapping_sub(taken) { returned } else { taken }
}

/// The member that is this Pokémon already ([`duo_reader::mon::PartyBytes::identity`]: its PID,
/// trainer, IVs and origin), if any. A record that doesn't decode is never one (it is admitted as
/// any other). The PID is a record's first four bytes, not encrypted: only a member with the same
/// PID is decoded (review N3). PID 0 is never one: the dev room gave its Pokémon PID 0 before
/// 2026-12-12, two at a time, at one level, place and moment, so two such in an old dev save have
/// one identity and are still two Pokémon (review 3, L1); a copy of one may be added twice, never
/// lost.
fn already_held(keeper: &Keeper, mon: &MonBytes) -> Option<MemberId> {
    if mon[..4] == [0; 4] {
        return None;
    }
    let id = PartyBytes::decode_record(mon).ok()?.0.identity();
    keeper.pocket().store().members().iter().filter(|m| m.mon[..4] == mon[..4]).find_map(|m| {
        let held = PartyBytes::decode_record(&m.mon).ok()?.0;
        (held.identity() == id).then_some(m.id)
    })
}

/// How many deposits the queue holds.
fn queued(mem: &impl GameMemory, at: u32) -> u32 {
    u32_at(mem, at + mb::OFF_DEPOSIT_SEQ as u32).wrapping_sub(first_queued(mem, at))
}

/// A live mailbox copy at `at`: its magic, its `self`, a version we know.
fn is_live(mem: &impl GameMemory, at: u32) -> bool {
    let mut head = [0u8; 16];
    mem.read(at, &mut head)
        && head[..8] == mb::MAGIC[..]
        && word(&head, mb::OFF_VERSION) == mb::VERSION
        && word(&head, mb::OFF_SELF) == at
}

/// `addr` is in PMC's pool (duo-reader's [`Area::Pool`]).
fn in_pool(addr: u32) -> bool {
    addr >= MAIN_RAM + MAIN_RAM_SIZE - POOL_BYTES
}

fn u32_at(mem: &impl GameMemory, addr: u32) -> u32 {
    mem.u32_at(addr).unwrap_or(0)
}

fn word(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

#[cfg(test)]
mod tests;
