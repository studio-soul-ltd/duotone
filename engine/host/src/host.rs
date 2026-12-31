//! The host: one game battle run on the engine, through the game's relay module.
//!
//! The game's battle server is replaced by a relay (`src/code/engine/relay.cpp`, mailbox
//! `IRONENGN`): each time the clients have answered, the relay publishes their answers and waits
//! for a *request* (send this adapter command, or end the battle). The emulator's C++ glue copies
//! what the relay published into a [`Snapshot`], calls [`Host::step`], and writes the
//! [`Request`] it gets back into the mailbox. Everything in between is here: what to ask the
//! clients, the engine's battle, the translation of its log into server commands, the end and
//! what goes back to the party. It does what the first test drivers (`relay_driver.py`, deleted
//! since, and `play_battler.py`) did from outside, in one place (docs/BATTLE_ENGINE.md "Engine 2: the host").
//!
//! ```text
//!  wait 1  ── adapter command 1 (set up: the clients load, "A wild X appeared! Go! Y!")
//!  wait 2  ── (the parties are read, the engine's battle starts) command 8: the opening
//!  wait 3  ── command 3: choose an action
//!  wait 4  ── (answers → engine choices → the turn's log → translated) command 8: the turn
//!          ── faint: [7 "Use next?" in a wild single] → 5 (or 6 mid-turn) → command 8 …
//!  last    ── end: result (1 won, 0 lost, 3 fled), the Pokémon's HP / EXP / PP / item
//! ```
//!
//! A **Pick four** battle (Gym Leaders, the Elite Four, the Champion: [`Host::pick_four`])
//! starts differently: at wait 1 the parties are read, the engine's battle starts with Team
//! preview, the foe's AI picks its four, the player's four come from the team preview screen
//! (or the first four), and the relay puts both parties in pick order with only the four shown
//! (`ARRANGE_CMD`) before command 1, so the game sends out the right leads (`host/pick.rs`).

mod choice;
mod kind;
mod loot;
mod pick;
mod record;
mod remote;
mod stream;
mod sync;
mod team_mega;
mod think;
mod wild_sets;

pub use think::StepTimes;
pub use wild_sets::SetWrite;

pub use pick::{PreviewMon, TeamPreview};
pub use remote::{RemoteKind, RemoteSetup, TOGETHER_TEAM, VS_LEVEL};
pub use stream::GuestRest;

pub use kind::{BattleKind, SETUP_FACILITY, SETUP_TRAINER, SETUP_WILD};

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use duo_engine::ai::{AiConfig, FoeAi, Level};
use duo_engine::names::{Names, battler_id};
use duo_engine::party::{MonAfter, MoveSlot, PartyMon, Stats, Status, TrainedBy};
use duo_engine::run_effects::Roll;
use duo_engine::{Battle, Engine, Format, Kind, Player as SetupPlayer, Setup};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use choice::{ESCAPE, PASS, answer_at, fallbacks, odd_answers, runs_in};

use crate::lookup::{FormData, Lookup};
use crate::rewards::{self, Earner, Rewards};
use crate::runs::{self, RunOn};
use crate::scq::{self, Command};
use crate::translate::{Caught, Mon, Output, Player, SE_RUN, STD_FORFEITED, STD_GOT_AWAY, Translator};
use duo_reader::battle::BattleMon;
use duo_reader::mon::PartyBytes;

// --- the relay's numbers --------------------------------------------------------------------
// The mailbox's own (states, requests, results, end flags, command numbers: `STATE_WAIT_HOST`,
// `ARRANGE_CMD`, `END_MON_HP`, ...) come from its Mailbox description, src/mailboxes/IRONENGN.json,
// through crate::mailbox (re-exported here for the host's users).
pub use crate::mailbox::{
    ARRANGE_CMD, ARRANGE_CMD_SINCE, CAUGHT_MORE_SHIFT, END_CAUGHT, END_CAUGHT_KEPT, END_CAUGHT_MORE,
    END_COPY_CLIENTS, END_MON_EXP, END_MON_FORM, END_MON_HP, END_MON_ITEM, END_MON_MOVES, END_MON_PP,
    END_MONEY_DOUBLE, END_REWARDS, ERR_NO_ROOM, ERR_REQUEST, MONS_CMD, MONS_CMD_SINCE, REQUEST_TAKE_ITEM,
    RESULT_CAUGHT, RESULT_DRAW, RESULT_LOST, RESULT_RAN, RESULT_WON, REWARD_BANK, REWARD_EVS,
    STATE_WAIT_CLIENTS, STATE_WAIT_HOST,
};

/// The relay version whose `MonsCmd` works in any battle: level sync's (host/sync.rs;
/// src/mailboxes/IRONENGN.json `versions` "7"). Its relay notes each Pokémon `MonsCmd` changed
/// and its end copies their battle back without the synced level, maximum HP and stats (HP on
/// the real scale: relay.cpp `copySynced`). Before it `MonsCmd` meant VS only (nothing written
/// back: [`MONS_CMD_SINCE`]), so an older relay's end would keep the synced numbers: the cap rule
/// needs this version, VS's level 50 only `MONS_CMD_SINCE`.
pub const LEVEL_SYNC_SINCE: u32 = 7;
// Rust note: a `const _: () = assert!(..)` is checked when the crate compiles, not when it runs.
const _: () = assert!(LEVEL_SYNC_SINCE <= crate::mailbox::VERSION && MONS_CMD_SINCE < LEVEL_SYNC_SINCE);

/// Adapter commands (server → client; docs/BATTLE_ENGINE.md "Adapter commands").
pub const ACMD_SETUP: u32 = 1;
pub const ACMD_CHOOSE: u32 = 3;
pub const ACMD_REPLACE: u32 = 5;
pub const ACMD_CHANGE: u32 = 6;
pub const ACMD_USE_NEXT: u32 = 7;
pub const ACMD_SERVER_COMMANDS: u32 = 8;
/// How many Pokémon each side brings to a Pick four battle.
pub const PICK_FOUR: usize = 4;

/// The end of a battle nobody played (Engine 12's give-up): ran away, the Pokémon as the clients
/// show them (as they came in), nothing changed or earned.
fn ran_away() -> Request {
    Request::End {
        result: RESULT_RAN,
        flags: END_COPY_CLIENTS,
        caught_pos: 6,
        mons: Vec::new(),
        rewards: Vec::new(),
    }
}
/// BattleActionParam kinds (bits 0–3). `ACTION_NONE`: the Pokémon does nothing this turn. The game
/// clears the places after a Run to it (a forced action stays), and its server skips them: a failed
/// run costs them their turn (docs/BATTLE_ENGINE.md "A failed run").
pub const ACTION_NONE: u32 = 0;
pub const ACTION_FIGHT: u32 = 1;
/// An item from the Bag: bits 4–6 the party member it's used on (the game's party order),
/// 7–22 the item, 23–30 its parameter (an Ether: the move slot). Seen: Potion on member 0
/// `0x882`, on member 1 `0x892`, Ether on slot 3 `0x1801302`, a Poké Ball `0x202`.
pub const ACTION_ITEM: u32 = 2;
pub const ACTION_SWITCH: u32 = 3;
pub const ACTION_RUN: u32 = 4;
/// A triple battle's Shift (the move list's SHIFT: a side Pokémon to the centre), no parameters:
/// `05 00 00 00` (captured in the Floccesy Woods boss's triple, 2026-11-29).
pub const ACTION_SHIFT: u32 = 5;
/// A switch action's "nobody to send" bit.
pub const SWITCH_NOBODY: u32 = 1 << 10;
/// BtlSetup +4 (the rule): 0 single, 1 double, 2 triple (3 rotation: not hosted).
pub const RULE_SINGLE: u32 = 0;
pub const RULE_DOUBLE: u32 = 1;
pub const RULE_TRIPLE: u32 = 2;
/// The clients of a battle (the relay's `clientMask`): us 0, the foe 1, our ally 2 (a trainer whose
/// own AI client chooses its moves), a second foe 3. Even clients are our side, odd ones the
/// foe's. Us and one foe …
pub const CLIENTS_TWO: u32 = 0b11;
/// … us and an ally against one foe with two places (a story companion in a wild battle; the
/// partner in a battle together) …
pub const CLIENTS_ALLY: u32 = 0b111;
/// … or us and an ally against two trainers, a place each. [`seats`] has the rule for them all.
pub const CLIENTS_MULTI: u32 = 0b1111;

/// The look-ups every battle shares, made once per engine (about 0.1 s).
pub struct HostData {
    pub names: Names,
    pub lookup: Arc<Lookup>,
}

impl HostData {
    pub fn new(engine: &Engine) -> Result<Self> {
        let names = Names::builtin()?;
        // Rust note: `Arc` ("atomically reference counted") lets several owners share one value;
        // each battle's translator holds a clone of the pointer, not a copy of the tables.
        let lookup = Arc::new(Lookup::from_engine(engine, &names)?);
        Ok(HostData { names, lookup })
    }
}

/// What the emulator knows about the battle when the game asks (state Ask).
#[derive(Debug, Clone)]
pub struct HostSetup {
    /// BtlSetup +0: 0 wild, 1 trainer, 2 a facility's ([`BattleKind`]; others aren't hosted).
    pub battle_type: u32,
    /// BtlSetup +4: 0 single, 1 double, 2 triple (3 rotation: not hosted yet).
    pub rule: u32,
    /// The mailbox's `clientMask` (bit n = client n takes part; docs/BATTLE_ENGINE.md "Engine 4:
    /// battle types").
    pub client_mask: u32,
    /// The engine's random seed (`None` = a new one).
    pub seed: Option<u64>,
    /// Mega Evolution allowed.
    pub mega: bool,
    /// Frames the clients may take to play a command that needs no player input (1, 8)
    /// before the host gives up (0 = never). Commands the player answers (3, 5, 6, 7) wait for ever.
    pub timeout_frames: u32,
    /// The trainer the player battles (BtlSetup's `trainerSetups[1]` +0 `trainerID`), for its
    /// Foe AI level and archetype (`ai_levels.rs`); `None` = not known (the Route level).
    pub foe_trainer: Option<u32>,
    /// The Foe AI level, overriding the table (tests, a debug switch).
    pub ai_level: Option<Level>,
    /// The game's Challenge Mode: every trainer plays one AI level up.
    pub challenge: bool,
    /// Pick four (Engine 14): `None` = when the foe is a Leader in the AI table (Gym Leaders,
    /// Elite Four, Champion), `Some` = forced on / off (tests, a debug switch).
    pub pick_four: Option<bool>,
    /// What a give-up **before command 1** does (Engine 12, the user's decision 2026-12-01:
    /// every player battle runs on the engine). `false` (players, the default): the set-up
    /// (command 1) goes out, then the battle ends as "ran away" ([`Request::End`] with
    /// [`RESULT_RAN`]; the game's closing sequence hangs if the clients never loaded the battle). `true` (a developer switch): a
    /// [`Request::Detach`], and the game's own battle code ("Game rules") takes the battle, as
    /// before Engine 12. After command 1 a give-up is always a detach, which the relay ends as
    /// "ran away" itself (relay.cpp `abandon`).
    pub fallback: bool,
}

impl HostSetup {
    pub fn new(battle_type: u32, rule: u32, client_mask: u32) -> Self {
        HostSetup {
            battle_type,
            rule,
            client_mask,
            seed: None,
            mega: true,
            timeout_frames: 60 * 120,
            foe_trainer: None,
            ai_level: None,
            challenge: false,
            pick_four: None,
            fallback: false,
        }
    }
}

/// One client's answer to the last adapter command.
#[derive(Debug, Clone, Default)]
pub struct Answer {
    pub answered: bool,
    /// The whole answer (the mailbox's `raw` holds 16 bytes; the glue may copy more from `ptr`).
    pub data: Vec<u8>,
}

/// One of a client's Pokémon as the battle has it: its `BattleMon` bytes (at least 0x148) and
/// the 220 bytes of the party Pokémon its +0 points at (empty when there's none).
#[derive(Debug, Clone, Default)]
pub struct MonBytes {
    pub battle_mon: Vec<u8>,
    pub party: Vec<u8>,
}

/// What the relay published (the mailbox's game-written fields) plus the clients' Pokémon.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub state: u32,
    pub wait_seq: u32,
    pub last_cmd: u32,
    pub error: u32,
    pub client_mask: u32,
    pub data_max: u32,
    pub answers: [Answer; 4],
    /// Per client, its party in the battle (the clients' PokeCon, main +0xC8, `party[client]`):
    /// needed when the answers to the set-up command (1) come; may be empty otherwise.
    pub mons: [Vec<MonBytes>; 4],
    /// The level cap for this battle (relay v2's `levelCap`: `IronLevelCap()`); 0 = not known
    /// (a v1 relay): no cap.
    pub level_cap: u32,
    /// The player has no Key Stone (relay `levelCap` bit 8, Engine 13): the panel's Mega
    /// button is ignored. `false` from an older relay.
    pub no_key_stone: bool,
    /// The new-game setup page turned affixes and rarity off (relay `levelCap` bit 9): every
    /// Pokémon battles plain, nothing rolls, no tier words. `false` from an older relay.
    pub affixes_off: bool,
    /// The new-game setup page turned Pick four off (relay `levelCap` bit 12): Leaders battle
    /// with their whole team, no team preview. `false` from an older relay.
    pub pick_four_off: bool,
    /// The new-game setup page turned the level cap off (relay `levelCap` bit 10), which also
    /// turns the EV ceiling off (crate::ev_ceiling): for this game's own Pokémon and for the
    /// trainers it meets. Not `level_cap == 100`, which is also true after the Champion. `false`
    /// from an older relay.
    pub level_cap_off: bool,
    /// The battle's zone (relay `levelCap` bit 13 + bits 16-27, dungeons); `None` from an older
    /// relay, which also can't add loot to the bag.
    pub zone: Option<u16>,
    /// This dungeon wild battle's Pokémon were made strong (relay `levelCap` bit 14, the game's
    /// src/code/field/wild_levels.cpp: every shaking grass / dust cloud battle there, 1 in 3
    /// others; docs/GAME_FACTS.md "Wild levels"): their rarity is rolled with the strong odds
    /// ([`crate::dungeons::wild_odds`]) and a species with a hand set gets it. An older relay
    /// set it for the shaking grass / dust clouds only; `false` from one older still.
    pub strong_wild: bool,
    /// The player's badges (relay `levelCap` bit 15 + bits 28-31), for the EV ceiling
    /// (crate::ev_ceiling); `None` from an older relay: no ceiling but the game's 252.
    pub badges: Option<u8>,
    /// The player's party tier (relay v6 `partyTier`, docs/PARTY_TIER.md: the game's
    /// `PartyTier`, its own party's and the co-op partner's, the higher; none with affixes off):
    /// the wild Pokémon's odds row ([`crate::dungeons::wild_odds`]). `None`: not known (an older
    /// relay), rolled as none.
    // Rust note: two different "none"s. The outer `Option` says whether the relay told us at all:
    // `None` = not known (a relay older than v6, or bit 7 clear). Inside, `Some(Tier::None)` =
    // known, and the party has no tier (the glossary's word for the lowest tier is "none"). Both
    // roll the same row, but the log says which (`Host::apply_game_settings`).
    pub party_tier: Option<duo_engine::party_tier::Tier>,
    /// The mailbox's `version` (0 = not known): Pick four needs [`ARRANGE_CMD_SINCE`].
    pub version: u32,
}

impl Snapshot {
    /// This game's own EV ceiling (crate::ev_ceiling::for_player: its badges, none with the
    /// level cap off).
    pub fn ev_ceiling(&self) -> u16 {
        crate::ev_ceiling::for_player(self.level_cap_off, self.badges)
    }
}

/// Six stats in the game's order (HP, Atk, Def, Spe, SpA, SpD: its party data, battler's
/// `MonState`, the rewards' lists) from [`Stats`]' named fields ([`Host::read_mon`] and
/// everything that writes EVs / IVs back).
pub(crate) fn game_order(s: &Stats) -> [u16; 6] {
    [s.hp, s.atk, s.def, s.spe, s.spa, s.spd]
}

/// Engine 9: one Pokémon's rarity and the affixes the player may see ([`Host::affix_view`]; the
/// guest's game gets its own in a `wire::Body::Affixes` piece).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AffixShown {
    /// Its ID in the game's battle.
    pub id: u32,
    /// 1 Trained … 4 Legendary.
    pub rarity: u8,
    /// What the game's messages call it: the species' name, or its nickname when it has one.
    pub species: u16,
    pub nickname: String,
    /// Affix names ("Touched by Dialga", "the Fire Veteran"): ours all, a foe's once shown.
    pub affixes: Vec<String>,
    /// The same with grade and numbers, beside `affixes`: **only a player's own side's**. Empty for
    /// a foe's (its grade is never said, a VS opponent's neither) and for the story partner's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<AffixNumbers>,
    /// The legendaries among the same affixes, by id: the one whose aura shows first
    /// ([`duo_engine::affixes::Affixes::auras`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub auras: Vec<u8>,
}

/// One affix in this Pokémon's numbers, as the battle panel shows it while the player asks for them
/// (`duo_engine::affixes::Strength`'s words, the Veteran's type filled in).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AffixNumbers {
    /// "the Swift II".
    pub name: String,
    /// "Its Speed is 17.5% higher."
    pub detail: String,
    /// "15% + 2.5% from Speed EVs"; empty: no EVs in it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub split: String,
    /// Its plain words, when they aren't the affix's usual ones: it does nothing on this Pokémon now (a
    /// Prodigy at its last form).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// What the affix view says of a Pokémon beside its affixes ([`Host::affix_view`]).
#[derive(Debug, Clone, Default)]
struct AffixWho {
    species: u16,
    nickname: String,
    /// Its affixes in numbers when a player trained it (empty: the game's).
    numbers: Vec<AffixNumbers>,
}

/// One Pokémon's values for the end request (`EngineEndMon`, 16 bytes).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndMon {
    pub id: u8,
    pub flags: u8,
    pub hp: u16,
    pub exp: u32,
    pub item: u16,
    pub pp: [u8; 4],
    /// With [`END_MON_FORM`]: the form to give back (`pad[0]`; not in relay v1).
    pub form: u8,
}

/// One of our Pokémon's rewards for the end request (relay v2 `EngineEndReward`, 12 bytes):
/// written into its party data, which the game's own write-back doesn't touch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndReward {
    pub id: u8,
    /// [`REWARD_EVS`] | [`REWARD_BANK`].
    pub flags: u8,
    /// EVs after the battle, the game's order (HP, Atk, Def, Spe, SpA, SpD).
    pub evs: [u8; 6],
    /// EXP banked past the level cap (exact; the relay stores it to the nearest 32: duo_reader::mon
    /// `bank_units`).
    pub banked: u32,
}

/// What the glue writes into the mailbox (then `hostSeq` = the snapshot's `wait_seq`, last).
/// (It also travels to a guest's game in a shared battle: `wire.rs`.)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Request {
    /// request 1: adapter command `cmd` with `data` at `dataAddr`, to the clients in `mask`
    /// (0 = all).
    Send {
        cmd: u32,
        #[serde(with = "crate::wire::hex")]
        data: Vec<u8>,
        mask: u32,
    },
    /// request 2: the end.
    /// `rewards` go to the mailbox's `rewards` (relay v2; a v1 relay ignores them).
    End { result: u32, flags: u32, caught_pos: u32, mons: Vec<EndMon>, rewards: Vec<EndReward> },
    /// request 3 (`REQUEST_TAKE_ITEM`): the relay takes `count` of `item` out of the player's bag
    /// with the game's own function, then waits again with the same answers (nothing is sent to
    /// the clients). The glue writes `request` = 3, `cmd` = item, `size` = count, `sendMask` = 0.
    TakeItem { item: u16, count: u32 },
    /// request 3 with `size` bit 31 ([`crate::mailbox::TAKE_ITEM_GIVE`]): the relay puts `count`
    /// of `item` in the player's bag (a dungeon's loot drop; relays with
    /// [`crate::mailbox::LEVEL_CAP_ZONE`] only). The glue writes it as `TakeItem` with that bit.
    GiveItem { item: u16, count: u32 },
    /// The host gives up (an engine error, a refused request, a client that never answers): the
    /// glue sets `attach` to 2. After command 1 the relay ends the battle as "ran away" with the
    /// Pokémon as the clients show them. Before command 1 only with [`HostSetup::fallback`] (a
    /// developer switch: the game's own server takes the battle); a player's give-up there is the
    /// set-up, then an [`Request::End`] as ran away instead (Engine 12).
    Detach { reason: String },
}

/// What the last request was for (how to read its answers).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Purpose {
    Start,
    Setup,
    Play,
    /// A command 8 with EXP in it: the game's client runs the level-up screens (a button for
    /// the new stats, "forget a move?") inside it, so the player may take as long as they like.
    PlayWaits,
    /// The command 8 before the engine's "learn this move?" (level-up move learning below): its
    /// answer means the game's own move screens are done; the clients' Pokémon tell what was picked.
    Learn,
    Choose,
    UseNext,
    Replace {
        mid_turn: bool,
    },
    /// An item taken out of the bag (the answers stay the last command's).
    Take,
    /// The relay put the parties in pick order (Pick four; nothing went to the clients).
    Arrange,
    End,
}

/// What the host needs to know of a Bag item ([`Host::bag_item`]).
struct BagItem<'a> {
    /// Its name in the name table.
    name: &'a str,
    target: Option<battler::ItemTarget>,
    input: Option<battler::ItemInput>,
    /// A Poké Ball (battler's `Ball` flag).
    ball: bool,
}

/// One client of the game's battle as a player of the engine's battle.
#[derive(Debug, Clone)]
struct Seat {
    /// The engine's player id: "me", "foe", "ally" (a multi battle's partner), "foe2".
    ident: &'static str,
    client: u32,
    side: u32,
    /// The game's battle positions of this client's places (left to right as the client counts).
    positions: Vec<u32>,
    /// Its first place's number on its side (battler's side position, 0-based).
    base: u32,
}

/// Who takes part, from the client mask and the rule. `None` = a battle the host can't model.
///
/// One rule for every layout: a side has `rule + 1` places, numbered left to right as the game
/// numbers its battle positions (side + 2 × place: ours 0 / 2 / 4, the foe's 1 / 3 / 5), and its
/// clients share them in client order. A side's only client has them all; two have one each.
///
/// ```text
///   single, double, triple  0b11     me 0(2 4)      foe 1(3 5)
///   an ally, one foe        0b111    me 0, ally 2   foe 1 3
///   an ally, two foes       0b1111   me 0, ally 2   foe 1, foe2 3
///   two foes                0b1011   me 0 2         foe 1, foe2 3
/// ```
fn seats(client_mask: u32, rule: u32) -> Option<Vec<Seat>> {
    const IDENTS: [&str; 4] = ["me", "foe", "ally", "foe2"];
    if client_mask & CLIENTS_TWO != CLIENTS_TWO || client_mask > CLIENTS_MULTI || rule > RULE_TRIPLE {
        return None;
    }
    let places = rule + 1;
    let there = |client: &u32| client_mask >> client & 1 == 1;
    let mut seats = Vec::new();
    for client in (0..4u32).filter(there) {
        let side = client % 2;
        let clients: Vec<u32> = [side, side + 2].into_iter().filter(there).collect();
        let sharing = clients.len() as u32;
        // (a single's one place or a triple's three don't go round two clients)
        if !places.is_multiple_of(sharing) {
            return None;
        }
        let each = places / sharing;
        let base = client / 2 * each;
        seats.push(Seat {
            ident: IDENTS[client as usize],
            client,
            side,
            positions: (base..base + each).map(|place| side + 2 * place).collect(),
            base,
        });
    }
    Some(seats)
}

/// How many places each client of the game has on the field (0 = it isn't there), by [`seats`].
pub(crate) fn places_of_clients(client_mask: u32, rule: u32) -> [usize; 4] {
    let mut places = [0; 4];
    for seat in seats(client_mask, rule).unwrap_or_default() {
        places[seat.client as usize] = seat.positions.len();
    }
    places
}

/// (the battle's [`Host::changes`], the Mega buttons that are on): what a panel's numbers are for.
pub(crate) type PanelKey = (u64, u8);

/// One battle panel kept up to date (Engine 7): its latest numbers and the one being worked out.
#[derive(Default)]
pub(crate) struct PanelSlot {
    /// The numbers (JSON) for the battle at a key.
    pub(crate) cache: Option<(PanelKey, String)>,
    /// Being worked out on a thread (host/think.rs).
    pub(crate) job: Option<(PanelKey, std::thread::JoinHandle<Result<crate::panel::PanelView>>)>,
}

/// One game battle on the engine.
pub struct Host<'e> {
    engine: &'e Engine,
    data: &'e HostData,
    setup: HostSetup,
    kind: BattleKind,
    battle: Option<Battle<'e>>,
    tr: Option<Translator>,
    outbox: VecDeque<(Request, Purpose)>,
    waiting: Purpose,
    answered_seq: u32,
    data_max: usize,
    /// Mega Evolve at our place n with the next choice (set by the battle panel).
    mega: [bool; 3],
    /// The player has no Key Stone (the snapshot's `no_key_stone`): `mega` is ignored.
    no_key_stone: bool,
    /// The new-game setup page turned affixes off (the snapshot's `affixes_off`, read at the
    /// first wait): every Pokémon battles plain ([`Host::assign_affixes`]).
    affixes_off: bool,
    /// The new-game setup page turned the level cap off (the snapshot's `level_cap_off`, read
    /// at the first wait): this game's trainers carry full EVs ([`Host::give_trainer_evs`]). In
    /// a battle together the host's setting decides the shared foe.
    level_cap_off: bool,
    /// The dungeon this wild battle is in (the snapshot's `zone`, src/areas: docs/BATTLE_ENGINE.md
    /// "Dungeon wild battles"): its rarity odds and loot. `None` elsewhere, in shared battles.
    dungeon: Option<&'static crate::dungeons::Dungeon>,
    /// The dungeon battle's wild Pokémon are strong (the snapshot's `strong_wild`).
    strong_wild: bool,
    /// The player's party tier (the snapshot's `party_tier`; none when not known): the wild
    /// Pokémon's odds row ([`Host::wild_odds`]).
    party_tier: duo_engine::party_tier::Tier,
    /// Level sync (crate::level_sync, host/sync.rs): our Pokémon above the level cap battle at
    /// the cap (a VS battle at level 50: everyone at 50). `None` until decided at the first wait.
    level_sync: Option<crate::level_sync::LevelSync>,
    /// The relay can add items to the bag (the snapshot carried a zone): loot drops go in.
    give_items: bool,
    /// The dungeon run that is on, as the emulator handed it ([`Host::set_run`]), and the roll
    /// this battle plays with: the run's when the battle is in its dungeon and not a VS battle
    /// (crate::runs), else empty.
    run: Option<RunOn>,
    run_roll: Roll,
    /// This battle is the player's own run's (its zone one of the run's rooms, not a VS battle: crate::runs),
    /// so its loot drops are held for the run ([`Host::take_run_finds`]) instead of going to the
    /// Bag: the run loot (Duotone's docs/DUNGEON_REVAMP.md seam 3, "Built: run-loot").
    run_holds: bool,
    /// Loot drops held for the run, not yet taken by the glue ((item, count) a line).
    run_finds: Vec<(u16, u32)>,
    /// How many lines this battle has held so far (host/loot.rs: at most one batch's).
    run_lines: usize,
    /// (player, place 1..) a move called back in the last chunk (U-turn): not fainted.
    last_recalled: Vec<(String, u32)>,
    /// The engine refused our Run this turn ([`Host::choose`]): the next lines sent start with the
    /// message of a failed one.
    run_refused: bool,
    /// Who takes part (client, side, places).
    seats: Vec<Seat>,
    /// Per seat, the places (0-based, the player's own) the engine wants a Pokémon sent into:
    /// ours from the party screen, a trainer's (or our ally's) from its own AI client.
    pending: Vec<Vec<u32>>,
    /// Our party as it came in (team index = place in it), for the end.
    ours: Vec<PartyMon>,
    items_used: Vec<u32>,
    /// The wild Pokémon Poké Balls caught, in order (the battle ends as caught once no foe is
    /// left; a wild double can catch both).
    caught: Vec<Caught>,
    /// The glue can write `Request::TakeItem` ([`Host::set_take_items`]).
    take_items: bool,
    /// A test switch: give up at the next wait with this reason (`give_up_at_next_wait`).
    test_give_up: Option<String>,
    /// A give-up before command 1 sent the set-up (command 1) first: the next wait ends the battle
    /// as ran away (Engine 12: the game's closing sequence needs clients that loaded the battle).
    end_after_setup: bool,
    /// The relay's wait number at the last WaitHost seen (what a give-up's set-up answers).
    seen_wait: u32,
    frames_waiting: u32,
    /// The clients' Pokémon asked for again (`mons_round`, after the setup's round 1) and the
    /// frames waited for them (level-up move learning).
    mons_round: u32,
    learn_frames: u32,
    /// The game's moves per Pokémon ID as last read from the clients (after a level-up).
    learned_view: Vec<(u32, Vec<u16>)>,
    finished: bool,
    /// The foe's AI (Engine 6), made when the engine's battle starts.
    /// Each foe's AI (Engine 6), by its engine player id ("foe", "foe2"), made when the
    /// engine's battle starts.
    ai: Vec<(&'static str, FoeAi)>,
    /// What the *player* has seen of the other side (public log lines only): the battle panel's
    /// numbers use it so they never show a hidden detail (Engine 7, panel.rs).
    panel_seen: duo_engine::ai::seen::Seen,
    /// The panels kept up to date: [0] the host's own player's, [1] the guest's in a shared
    /// battle (Engine 5: worked out here, sent to its game; host/remote.rs).
    panels: [PanelSlot; 2],
    panel_spawner: Option<think::PanelSpawner<'e>>,
    /// The Mega buttons the panel shows as on, per our place (they change the numbers: Mega
    /// Evolution happens before any move). Unlike `mega` (sent with the choice) these follow
    /// the button as it is toggled.
    panel_mega: [bool; 3],
    /// Pick four (host/pick.rs): the team preview from the first wait to the set-up.
    pick: Option<pick::PickState>,
    /// The player's picks from the team preview screen (party places, leads first).
    player_picks: Option<Vec<usize>>,
    /// The glue shows a team preview screen: wait for the player's picks (else the first four).
    wait_for_picks: bool,
    /// The round number the set-up's Pokémon are asked for with (1; 2 when round 1 was the
    /// first wait's, Pick four).
    setup_round: u32,
    log: Vec<String>,
    /// A battle shared with the guest's game (Engine 5: host/remote.rs), else `None`.
    remote: Option<remote::Remote>,
    /// Foe AI decisions on threads ([`Host::think_on_threads`], host/think.rs): how to start
    /// one, the ones being made, and a count of every change to the battle (a decision made for
    /// another count is thrown away).
    spawner: Option<think::Spawner<'e>>,
    thinking: Vec<think::Thinking>,
    changes: u64,
    /// How long `step`'s work took (on the emulator's thread).
    times: StepTimes,
    /// Engine 9: each wild Pokémon's rolled affixes by PID (rolled once a battle, so the team
    /// preview and the battle agree), and the ones the emulator still has to write into the
    /// game's copies of that Pokémon ([`Host::take_affix_writes`]).
    rolled: HashMap<u32, duo_engine::affixes::Affixes>,
    /// A sleeper from the party gets its turns rolled from this and its PID (party.rs
    /// `Status::roll_sleep`: the game keeps no turns): the setup's seed, else the clock once a
    /// battle, so every read of a Pokémon in this battle gives it the same turns.
    sleep_salt: u64,
    /// The affix view from the first wait, before the translator exists ([`Host::affix_view`]).
    early_affixes: Option<Vec<AffixShown>>,
    /// Engine 9: each Pokémon's species and nickname by its ID (what the game's messages call it).
    affix_who: HashMap<u32, AffixWho>,
    affix_writes: Vec<(u32, duo_engine::affixes::Affixes)>,
    /// The wild Pokémon whose moves the game's `BattleMon` hasn't got (host/wild_sets.rs).
    wild_sets: wild_sets::WildSets,
    /// Every request sent (for tests and the debug report).
    pub sent: Vec<Request>,
    /// The engine choices sent, in order ("me: move 0,2;move 1").
    pub choices: Vec<String>,
    /// Engine 11: this battle in the recorder (host/record.rs).
    rec: record::HostRecord,
}

/// Rust note: `Drop` is what runs when a value goes away (here: the C side frees the host).
/// A Foe AI thread still deciding reads the battle data, so it is waited for first.
impl Drop for Host<'_> {
    fn drop(&mut self) {
        self.stop_thinking();
    }
}

impl<'e> Host<'e> {
    /// A host for a battle the game is starting (state Ask). Fails for a battle it can't host
    /// yet: the glue then answers `attach` = 2 and the game's own server runs it.
    pub fn new(engine: &'e Engine, data: &'e HostData, setup: HostSetup) -> Result<Self> {
        let Some(kind) = BattleKind::from_setup(setup.battle_type) else {
            bail!("battle type {} isn't hosted (wild 0, trainer 1 and facility 2 are)", setup.battle_type);
        };
        if !matches!(setup.rule, RULE_SINGLE | RULE_DOUBLE | RULE_TRIPLE) {
            bail!("rule {} isn't hosted yet (single 0, double 1 and triple 2 are)", setup.rule);
        }
        let Some(seats) = seats(setup.client_mask, setup.rule) else {
            bail!(
                "clients {:#b} with rule {}: hosted are us and one foe, and doubles with an ally or a second foe",
                setup.client_mask,
                setup.rule
            );
        };
        if kind == BattleKind::Wild && seats.iter().any(|s| s.ident == "foe2") {
            // (the game never builds one; its end names a caught Pokémon by its place in client 1's
            // party alone)
            bail!("a wild battle with a second foe client isn't hosted");
        }
        Ok(Host::build(engine, data, setup, kind, seats))
    }

    /// A host for these seats (checked by the caller).
    fn build(
        engine: &'e Engine,
        data: &'e HostData,
        setup: HostSetup,
        kind: BattleKind,
        seats: Vec<Seat>,
    ) -> Self {
        let sleep_salt = setup.seed.unwrap_or_else(|| {
            use std::time::{SystemTime, UNIX_EPOCH};
            SystemTime::now().duration_since(UNIX_EPOCH).map_or(0x5EED, |d| d.as_nanos() as u64)
        });
        let pending = vec![Vec::new(); seats.len()];
        Host {
            engine,
            data,
            setup,
            kind,
            battle: None,
            tr: None,
            outbox: VecDeque::new(),
            waiting: Purpose::Start,
            answered_seq: 0,
            data_max: 3000,
            mega: [false; 3],
            no_key_stone: false,
            affixes_off: false,
            level_cap_off: false,
            dungeon: None,
            strong_wild: false,
            party_tier: duo_engine::party_tier::Tier::None,
            level_sync: None,
            give_items: false,
            run: None,
            run_roll: Roll::default(),
            run_holds: false,
            run_finds: Vec::new(),
            run_lines: 0,
            last_recalled: Vec::new(),
            run_refused: false,
            seats,
            pending,
            ours: Vec::new(),
            items_used: Vec::new(),
            caught: Vec::new(),
            take_items: false,
            test_give_up: None,
            end_after_setup: false,
            seen_wait: 0,
            frames_waiting: 0,
            mons_round: 1,
            learn_frames: 0,
            learned_view: Vec::new(),
            finished: false,
            ai: Vec::new(),
            panel_seen: duo_engine::ai::seen::Seen::new(),
            panels: [PanelSlot::default(), PanelSlot::default()],
            panel_spawner: None,
            panel_mega: [false; 3],
            pick: None,
            player_picks: None,
            wait_for_picks: false,
            setup_round: 1,
            log: Vec::new(),
            remote: None,
            spawner: None,
            thinking: Vec::new(),
            changes: 0,
            times: StepTimes::default(),
            rolled: HashMap::new(),
            sleep_salt,
            early_affixes: None,
            affix_who: HashMap::new(),
            affix_writes: Vec::new(),
            wild_sets: wild_sets::WildSets::default(),
            sent: Vec::new(),
            choices: Vec::new(),
            rec: record::HostRecord::new(),
        }
    }

    /// The dungeon run that is on (the game's record 4: its dungeon and roll), or `None`. Before the
    /// battle starts (the glue hands it in right after the host is made, as [`Host::set_foe`]):
    /// the battle plays with the roll when its zone is one of the dungeon's rooms (crate::runs).
    pub fn set_run(&mut self, run: Option<RunOn>) {
        self.run = run;
    }

    /// The run's effects this battle plays with (empty outside a run).
    pub fn run_roll(&self) -> &Roll {
        &self.run_roll
    }

    /// The loot drops held for the run since the last call ((item, count) a line; none outside a
    /// run). The glue carries them to the game, which holds them in the run loot (the game's
    /// record 4): one door with the item balls' finds (Duotone's src/code/dungeon/run.cpp).
    pub fn take_run_finds(&mut self) -> Vec<(u16, u32)> {
        std::mem::take(&mut self.run_finds)
    }

    /// The trainer the player battles (for its Foe AI level) and the game's Challenge Mode.
    /// Before the battle starts (the glue calls it right after the host is made).
    pub fn set_foe(&mut self, trainer: Option<u32>, challenge: bool) {
        self.setup.foe_trainer = trainer;
        self.setup.challenge = challenge;
    }

    /// Plays the foe at this AI level whatever the table says (`None` = the table's).
    pub fn set_ai_level(&mut self, level: Option<Level>) {
        self.setup.ai_level = level;
    }

    /// The Foe AI's level for this battle ([`Host::foe_level`]) and its seed.
    pub fn ai_config(&self) -> AiConfig {
        let (level, archetype) = self.foe_level();
        let seed = self.setup.seed.unwrap_or(0x5EED)
            ^ u64::from(self.setup.foe_trainer.unwrap_or(0)).rotate_left(17);
        let mut config = AiConfig::new(level, archetype, seed);
        config.pick = self.table_trainer().map_or_default(crate::ai_levels::pick_rules);
        config
    }

    /// The Foe AI's numbers so far (decisions, time), if it has been made.
    pub fn ai_stats(&self) -> Option<&duo_engine::ai::AiStats> {
        self.ai.first().map(|(_, a)| &a.stats)
    }

    /// Mega Evolve our Pokémon at place `place` (0 = left / the only one) with its next move.
    pub fn set_mega(&mut self, place: usize, on: bool) {
        if let Some(m) = self.mega.get_mut(place) {
            *m = on;
        }
        self.remote_set_mega(on); // (a battle together has one Mega for both players)
    }

    /// The panel's Mega button for our place `place` as it is now (on / off while the player
    /// picks): the panel's numbers are worked out again for the Mega form (Engine 7).
    pub fn set_panel_mega(&mut self, place: usize, on: bool) {
        if let Some(m) = self.panel_mega.get_mut(place) {
            *m = on;
        }
    }

    /// The host's own notes since the last call (choices, the engine's lines, what wasn't
    /// translated): for the flight recorder.
    pub fn take_log(&mut self) -> Vec<String> {
        let lines = std::mem::take(&mut self.log);
        self.rec.keep_notes(&lines); // (Engine 11: kept for the record too)
        lines
    }

    /// The battle has ended (the end request was handed out) or was given up.
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// A give-up before command 1 hands the battle to the game's own code (`true`, a developer
    /// switch) or ends it as "ran away" (`false`, players: [`HostSetup::fallback`]).
    pub fn set_fallback(&mut self, on: bool) {
        self.setup.fallback = on;
    }

    /// A test switch (the emulator's `IRON_ENGINE_TEST_GIVEUP=1`): the host gives up at the
    /// relay's next wait, as if it had refused the teams, so the give-up path can be watched in
    /// the game (Engine 12: before command 1 the battle ends as ran away).
    pub fn give_up_at_next_wait(&mut self, reason: &str) {
        self.test_give_up = Some(reason.to_owned());
    }

    /// True once a command went to the game's clients (command 1 or later). The relay's own
    /// requests (Pick four's arrange, VS's level-50 stats) don't count: nothing shows on the
    /// screens yet, so before that the battle can still end quietly or go to the game's code.
    pub fn clients_sent(&self) -> bool {
        self.sent.iter().any(|r| matches!(r, Request::Send { cmd, .. } if *cmd < ARRANGE_CMD))
    }

    /// Frames the clients may take to play a command no player answers (0 = never give up).
    pub fn set_timeout(&mut self, frames: u32) {
        self.setup.timeout_frames = frames;
    }

    /// The glue writes `Request::TakeItem` (relay request 3). Off by default: a glue that doesn't
    /// know the request would write nothing and the relay would wait for ever, so the host only
    /// asks for it once the glue says it can (the Battle link always does). Off, a used item stays
    /// in the bag (noted in the log).
    pub fn set_take_items(&mut self, on: bool) {
        self.take_items = on;
    }

    /// The next request needs the clients' Pokémon in the snapshot (`Snapshot::mons`): the
    /// answers to the set-up command (1) are what it waits for. The glue copies them only then.
    pub fn wants_mons(&self) -> bool {
        self.mons_round() != 0
    }

    /// Which time the clients' Pokémon are wanted (0 = not now): 1 at the set-up, 2, 3 … after a
    /// level-up's move screens (the game's choice is read from them). The glue copies them in
    /// once per new number (the Battle link does); a glue that gives them only once still
    /// works: the host then takes the move as not learned after a few frames (`learn_answer`).
    pub fn mons_round(&self) -> u32 {
        if self.finished {
            0
        } else if self.waiting == Purpose::Start
            && ((self.pick_four() && self.pick.is_none()) || self.together())
        {
            // Pick four: the parties are read at the first wait, before command 1; a battle
            // together: each player's first three are shown before command 1
            1
        } else if self.waiting == Purpose::Start && self.early_affixes.is_none() {
            // Engine 9: the rarities before command 1's send-out messages (read_early_affixes;
            // the set-up then asks again as round 2)
            1
        } else if self.waiting == Purpose::Setup {
            self.setup_round
        } else if self.waiting == Purpose::Learn && self.learn_frames > 0 {
            self.mons_round
        } else {
            0
        }
    }

    /// The translator (who is where): for tests and the battle panel.
    pub fn translator(&self) -> Option<&Translator> {
        self.tr.as_ref()
    }

    /// More than one Pokémon a side (doubles, triples, a multi battle): moves then need a target.
    fn doubles(&self) -> bool {
        self.setup.rule != RULE_SINGLE
    }

    /// The engine's format for the rule (two players a side make battler's Multi of a Doubles).
    fn format(&self) -> Format {
        match self.setup.rule {
            RULE_TRIPLE => Format::Triples,
            RULE_DOUBLE => Format::Doubles,
            _ => Format::Singles,
        }
    }

    /// Call with every snapshot (every frame is fine). Returns a request when the relay waits
    /// for one (`state` WaitHost and a `wait_seq` not answered yet), else `None`.
    pub fn step(&mut self, snap: &Snapshot) -> Option<Request> {
        let turn = self.waiting == Purpose::Choose && self.outbox.is_empty();
        let started = std::time::Instant::now();
        let request = self.step_inner(snap);
        self.record_step(snap); // Engine 11: the record, when something changed
        if request.is_some() {
            let took = started.elapsed();
            let t = &mut self.times;
            t.answers += 1;
            t.total += took;
            t.longest = t.longest.max(took);
            if turn {
                t.turns += 1;
                t.turn_total += took;
            }
            if self.finished {
                let line = self.times.summary();
                self.log.push(line);
            }
        }
        request
    }

    /// How long the host's work inside `step` took so far (host/think.rs `StepTimes`).
    pub fn step_times(&self) -> &StepTimes {
        &self.times
    }

    fn step_inner(&mut self, snap: &Snapshot) -> Option<Request> {
        if self.end_after_setup {
            // Engine 12: the clients have loaded the battle (command 1): now the end, as ran away
            if snap.state != STATE_WAIT_HOST || snap.wait_seq == self.answered_seq || snap.wait_seq == 0 {
                return None;
            }
            self.end_after_setup = false;
            self.answered_seq = snap.wait_seq;
            let request = ran_away();
            self.sent.push(request.clone());
            return Some(request);
        }
        if self.finished {
            return None;
        }
        if self.remote.is_some() {
            // a shared battle: we left (the battle ends as ran away), or the guest's game hasn't
            // played everything it was sent yet (both games show each turn together)
            let (now, blocked) = self.remote_gate();
            if now.is_some() {
                return now;
            }
            if blocked && snap.state == STATE_WAIT_HOST && snap.wait_seq != self.answered_seq {
                return None;
            }
        }
        if snap.state != STATE_WAIT_HOST {
            if snap.state == STATE_WAIT_CLIENTS
                && matches!(self.waiting, Purpose::Setup | Purpose::Play)
                && self.setup.timeout_frames != 0
            {
                self.frames_waiting += 1;
                if self.frames_waiting > self.setup.timeout_frames {
                    return Some(self.give_up("the clients never finished playing a command".to_owned()));
                }
            }
            return None;
        }
        if snap.wait_seq == self.answered_seq || snap.wait_seq == 0 {
            return None;
        }
        self.seen_wait = snap.wait_seq;
        if let Some(reason) = self.test_give_up.take() {
            return Some(self.give_up(format!("a test asked for it: {reason}")));
        }
        if self.outbox.is_empty()
            && matches!(self.waiting, Purpose::Choose | Purpose::Replace { .. })
            && self.still_thinking()
        {
            // the Foe AI is still deciding on its thread (host/think.rs): answer next frame
            return None;
        }
        self.frames_waiting = 0;
        if self.waiting == Purpose::Learn
            && snap.mons[0].is_empty()
            && snap.error == 0
            && self.learn_frames < LEARN_FRAMES
        {
            // the move screens are done: ask for the clients' Pokémon (a new round), wait a few
            // frames for them, then go on without (`learn_answer` takes it as not learned)
            if self.learn_frames == 0 {
                self.mons_round += 1;
            }
            self.learn_frames += 1;
            return None;
        }
        if snap.error == ERR_REQUEST && self.waiting == Purpose::Take {
            // a ROM whose relay predates request 3: the item stays in the bag; the battle goes on
            self.log
                .push("the relay can't take items out of the bag (an older ROM): the item stays".to_owned());
        } else if snap.error == ERR_NO_ROOM && self.waiting == Purpose::Take {
            if let Err(e) = self.drop_had_no_room() {
                return Some(self.give_up(format!("{e:#}")));
            }
        } else if snap.error != 0 && self.waiting != Purpose::Start {
            return Some(self.give_up(format!("the relay refused our request (error {})", snap.error)));
        }
        if snap.data_max != 0 {
            self.data_max = snap.data_max as usize;
        }
        if self.waiting == Purpose::Start && self.early_affixes.is_none() {
            // the new-game settings (relay levelCap bits 9-12, the same all battle): before
            // anything reads the parties or decides Pick four
            self.apply_game_settings(snap);
            // Engine 9: rarities before command 1, whose send-out messages name them ("A wild
            // Gifted Lillipup appeared!"); a wild roll is written into the game now
            self.read_early_affixes(snap);
        }
        if self.waiting == Purpose::Start && self.outbox.is_empty() {
            // level sync (host/sync.rs): who battles at another level, decided before anything
            // reads the parties for the engine
            self.decide_level_sync(snap);
            // Pick four: the team preview happens before command 1 (host/pick.rs)
            match self.pick_four_start(snap) {
                Ok(true) => {}
                Ok(false) => return None, // the player is still on the team preview screen
                Err(e) => return Some(self.give_up(format!("{e:#}"))),
            }
        }
        if let Err(e) = self.answered(snap) {
            return Some(self.give_up(format!("{e:#}")));
        }
        let Some((request, purpose)) = self.outbox.pop_front() else {
            return Some(self.give_up("nothing left to send (a host bug)".to_owned()));
        };
        self.waiting = purpose;
        self.answered_seq = snap.wait_seq;
        if purpose == Purpose::End {
            self.finished = true;
        }
        self.sent.push(request.clone());
        Some(request)
    }

    fn give_up(&mut self, reason: String) -> Request {
        self.finished = true;
        self.remote_detach(&reason);
        // Engine 12: before command 1 a player's battle never goes to the game's own code (the
        // "Game rules"): it ends as "ran away" at once, with the Pokémon as they were. A shared
        // battle keeps its detach: the glue ends both games itself (IronEngine.cpp).
        let request = if !self.clients_sent() && !self.setup.fallback && self.remote.is_none() {
            // The game's closing sequence hangs when the clients never loaded the battle (seen in
            // game 2026-12-01: the relay reached Ending and nothing more happened), so the set-up
            // (command 1) goes first and the end follows at the next wait (`end_after_setup`).
            self.log.push(format!(
                "gave up before command 1: the set-up, then the battle ends as ran away ({reason})"
            ));
            self.end_after_setup = true;
            self.answered_seq = self.seen_wait;
            Request::Send { cmd: ACMD_SETUP, data: Vec::new(), mask: 0 }
        } else {
            self.log.push(format!("detach: {reason}"));
            Request::Detach { reason }
        };
        self.sent.push(request.clone());
        request
    }

    fn send(&mut self, cmd: u32, data: Vec<u8>, purpose: Purpose) {
        self.outbox.push_back((Request::Send { cmd, data, mask: 0 }, purpose));
        self.remote_mirror(cmd); // a shared battle: the guest's game is asked too
        if matches!(cmd, ACMD_CHOOSE | ACMD_REPLACE | ACMD_CHANGE) {
            self.think_ahead(); // the foes decide while the player does (host/think.rs)
        }
        if cmd == ACMD_CHOOSE {
            // the panel's numbers for this choice (Engine 7, panel.rs): ours, and the guest's
            self.panel_mega = [false; 3];
            self.refresh_panel(0);
            self.refresh_panel(1);
        }
    }

    /// Server commands as adapter command 8, in chunks that fit the relay's buffer.
    fn play(&mut self, commands: &[Command]) -> Result<()> {
        let mut chunk = Vec::new();
        // a chunk with EXP in it may wait for the player (the level-up screens): no time limit
        let mut waits = false;
        let purpose = |waits: bool| if waits { Purpose::PlayWaits } else { Purpose::Play };
        for cmd in commands {
            let bytes = scq::encode(std::slice::from_ref(cmd))?;
            if !chunk.is_empty() && chunk.len() + bytes.len() > self.data_max {
                let full = std::mem::take(&mut chunk);
                self.send(ACMD_SERVER_COMMANDS, full, purpose(waits));
                waits = false;
            }
            waits |= cmd.0 == scq::id::EXPERIENCE;
            chunk.extend(bytes);
        }
        if !chunk.is_empty() {
            self.send(ACMD_SERVER_COMMANDS, chunk, purpose(waits));
        }
        Ok(())
    }

    /// The answers to the last request: what to do next goes into the outbox.
    fn answered(&mut self, snap: &Snapshot) -> Result<()> {
        if !self.outbox.is_empty() {
            return Ok(()); // the rest of a sequence already decided (more chunks, then …)
        }
        match self.waiting {
            Purpose::Start if self.remote.is_some() => self.remote_start(snap)?,
            Purpose::Start => {
                self.push_level_sync(); // (before command 1: the send-out shows the synced levels)
                self.send(ACMD_SETUP, Vec::new(), Purpose::Setup);
            }
            Purpose::Setup => self.start_battle(snap)?,
            Purpose::Play | Purpose::PlayWaits | Purpose::Take | Purpose::Arrange | Purpose::End => {
                bail!("nothing was decided after the last commands")
            }
            Purpose::Learn => self.learn_answer(snap)?,
            Purpose::Choose => self.turn(snap)?,
            Purpose::UseNext => {
                let run = snap.answers[0].data.first() == Some(&1);
                if run {
                    // "Run" at "Use next Pokémon?": the engine can't flee between turns, so the
                    // battle ends as fled (Gen 5 rolls for it: Engine 5)
                    self.log.push("me: run at \"Use next Pokémon?\"".to_owned());
                    self.play(&[(scq::id::MESSAGE_STANDARD_SE, vec![STD_GOT_AWAY, SE_RUN])])?;
                    self.end(RESULT_RAN)?;
                } else {
                    self.ask_replacements(false)?;
                }
            }
            Purpose::Replace { .. } => self.replaced(snap)?,
        }
        Ok(())
    }

    // --- the start -----------------------------------------------------------------------------

    /// The clients have loaded the battle: read both parties, start the engine's battle, send
    /// the opening, then ask for the first actions.
    fn start_battle(&mut self, snap: &Snapshot) -> Result<()> {
        // Pick four: the engine's battle started at the team preview, with the picked ones
        // (host/pick.rs); otherwise it starts now with every Pokémon the clients have
        let picked = self.pick.take().filter(|p| p.previewing);
        let mut parties = match &picked {
            Some(p) => self.picked_parties(p, snap)?,
            None if self.together() => self.remote_parties(snap)?,
            None => self.read_parties(snap)?,
        };
        self.assign_affixes(&mut parties);
        // (a battle together: only the host's own Pokémon are the host's game's rewards)
        let own = self.remote_host_reads(&parties[0]);
        let rewards = self.rewards_for(&own, snap.level_cap, snap.ev_ceiling());
        let unknown = if snap.level_cap == 0 { " (the relay didn't say: none)" } else { "" };
        self.log.push(format!("level cap {}{unknown}, EV ceiling {}", rewards.cap, rewards.ev_ceiling));
        self.no_key_stone = snap.no_key_stone; // (the relay writes it with Ask: the same all battle)
        if snap.no_key_stone {
            self.log.push("no Key Stone in the bag: our Pokémon can't Mega Evolve".to_owned());
        }
        let (battle, team_names) = match picked {
            Some(p) => (self.battle.take().context("no preview battle")?, p.picked_names()),
            None => self.start_engine(&parties, &rewards, None)?,
        };
        // the translator knows each Pokémon by the name the engine's team gave it
        let mut players = Vec::new();
        for (n, seat) in self.seats.iter().enumerate() {
            let mons = parties[n]
                .iter()
                .enumerate()
                .map(|(k, r)| Mon { name: team_names[n][k].clone(), ..r.mon.clone() })
                .collect();
            let wild = seat.side == 1 && self.wild();
            let mut player =
                Player::new(seat.ident, seat.client, seat.side, mons, seat.positions.clone(), wild);
            player.base = seat.base;
            players.push(player);
        }
        self.ours = parties[0].iter().map(|r| r.party.clone()).collect();
        // a shared battle: the translators' players (ours split in two when together) and the
        // guest's view
        let players = self.remote_players(players, &team_names)?;
        let mut tr = Translator::new(Arc::clone(&self.data.lookup), players);
        tr.rewards = if self.for_nothing() { None } else { Some(rewards) };
        tr.loot = self.loot_roller(&battle, snap.level_cap);
        self.battle = Some(battle);
        if self.ai.is_empty() {
            self.make_ai(); // (a Pick four battle made its AI at the team preview)
        }
        // the opening: the game showed the send-out itself (command 1); entry effects (an
        // Intimidate, a weather ability) are the engine's and are written
        let lines = self.battle_mut()?.new_log();
        self.note_lines(&lines);
        let lines = self.remote_lines(&lines);
        tr.quiet_switches = true;
        let out = tr.translate(&lines, true);
        tr.quiet_switches = false;
        let mut commands = Vec::new();
        for p in &tr.players {
            for (&epos, &index) in &p.active {
                let member = p.order.iter().position(|&m| m == index).unwrap_or(index) as u32;
                commands.push((scq::id::SET_ILLUSION, vec![p.client]));
                commands.push((scq::id::SWITCH_IN, vec![p.client, p.place(epos), member, 0]));
            }
        }
        self.note_unmapped(&out);
        commands.extend(out.commands.iter().cloned());
        self.tr = Some(tr);
        self.play(&commands)?;
        self.remote_translate_guest(true)?;
        if self.decide(&out)? {
            self.advance()?;
        }
        Ok(())
    }

    /// Every seat's Pokémon as the snapshot has them (the clients' PokeCon, party order).
    fn read_parties(&self, snap: &Snapshot) -> Result<Vec<Vec<Read>>> {
        let mut parties = Vec::new();
        for seat in &self.seats {
            let client = seat.client;
            let mons = snap.mons[client as usize]
                .iter()
                .map(|m| self.read_mon(m))
                .collect::<Result<Vec<_>>>()
                .with_context(|| format!("client {client}'s Pokémon"))?;
            if mons.is_empty() {
                bail!("client {client} has no Pokémon in the snapshot");
            }
            parties.push(mons);
        }
        Ok(parties)
    }

    /// Engine 9: the affixes each Pokémon goes into the battle with. Ours (and a partner's) are
    /// the ones in their own data; a trainer's are set by hand (src/vgc/teams.json → the
    /// compiled-in ai_levels table); a wild Pokémon rolls its rarity and affixes now (seeded,
    /// src/party_tier.json's odds: [`crate::dungeons::wild_odds`]) unless its data already has some, and the roll is queued for
    /// the emulator to write into the game's copies of it, so a caught one keeps them.
    fn assign_affixes(&mut self, parties: &mut [Vec<Read>]) {
        use duo_engine::affixes;
        // (a dungeon's patch Pokémon get their hand sets first, whatever the affix setting; a
        // trainer's Pokémon their EVs)
        self.apply_dungeon_sets(parties);
        self.give_trainer_evs(parties);
        for (n, r) in parties.iter().enumerate().flat_map(|(n, side)| side.iter().map(move |r| (n, r))) {
            // (a player's affixes are what their record says: nothing below changes them)
            let trained_by = self.seats.get(n).map_or(TrainedBy::Game, |seat| self.trained_by(seat));
            let numbers = match trained_by {
                TrainedBy::Player if !self.affixes_off => self.numbers_of(&r.party),
                _ => Vec::new(),
            };
            let who = AffixWho { species: r.party.species, nickname: r.party.nickname.clone(), numbers };
            self.affix_who.insert(r.mon.ident, who);
        }
        if self.affixes_off {
            // the player turned affixes off for this save: everyone battles plain (only this
            // battle's copies: nothing is written back, so a Pokémon's own bytes stay as they are)
            // Rust note: `iter_mut().flatten()` walks every Pokémon of every seat, mutably.
            for r in parties.iter_mut().flatten() {
                r.party.affixes = affixes::Affixes::default();
                r.mon.affixes = affixes::Affixes::default();
            }
            return;
        }
        for (n, seat) in self.seats.iter().enumerate() {
            if seat.side != 1 || self.versus() {
                continue;
            }
            let Some(side) = parties.get_mut(n) else { continue };
            for (k, r) in side.iter_mut().enumerate() {
                let set = if self.wild() {
                    let Some(pid) = r.pid else {
                        self.log.push(format!(
                            "affixes: wild slot {k}: its party data couldn't be read ({:02x?}): plain",
                            r.raw_head
                        ));
                        continue;
                    };
                    if !r.party.affixes.is_plain() {
                        continue; // rolled before (a Pokémon met again) or set by hand
                    }
                    let types = self
                        .data
                        .lookup
                        .form_of(r.party.species, r.party.form)
                        .map_or_default(FormData::own_types);
                    let seed = self.setup.seed.unwrap_or(self.roll_seed())
                        ^ u64::from(pid).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                    // tests: IRON_AFFIX_TEST="gifted:dialga,cresselia" gives every wild Pokémon that set;
                    // sets split by '|' go to the wild slots in order (the last one to the rest; "none" = plain);
                    // "@<file>" reads the value from that file at each battle (one window, many tests)
                    let forced = forced_test_set("IRON_AFFIX_TEST", k, &self.data.names);
                    // (a forced set wins over an earlier roll: a test's wild double is one Pokémon and its
                    // twin, the same PID, and each slot may be given its own)
                    let set = match forced {
                        Some(f) => {
                            self.rolled.insert(pid, f.clone());
                            f
                        }
                        // the odds for where it is (a dungeon's rarer, strong ones' rarer still) and
                        // the party tier: src/party_tier.json, chosen in one place
                        None => {
                            let odds = self.wild_odds().odds;
                            self.rolled
                                .entry(pid)
                                .or_insert_with(|| {
                                    let own_set = self.wild_sets.is_hand_set(r.mon.ident);
                                    let holder = affixes::Holder { own_set, ..r.party.holder(&types) };
                                    affixes::roll_with(&holder, seed, odds)
                                })
                                .clone()
                        }
                    };
                    // (PID 0: a test Pokémon; its copies can't be told from empty memory: not written)
                    if !set.is_plain() && pid != 0 && !self.affix_writes.iter().any(|(p, _)| *p == pid) {
                        self.affix_writes.push((pid, set.clone()));
                    }
                    set
                } else {
                    // tests: IRON_AFFIX_TEST_TRAINER (IRON_AFFIX_TEST's form) gives the foe trainers'
                    // Pokémon those sets by party slot (a trainer with none of its own: the triple boss)
                    if let Some(set) = forced_test_set("IRON_AFFIX_TEST_TRAINER", k, &self.data.names) {
                        r.party.affixes = set.clone();
                        r.mon.affixes = set;
                        continue;
                    }
                    // only the trainer the player battles (`foe`) has a table entry
                    let Some(trainer) = self.table_trainer().filter(|_| seat.ident == "foe") else {
                        continue;
                    };
                    let Some(hand) = crate::ai_levels::affixes_for(trainer, k, r.party.species) else {
                        continue;
                    };
                    match affixes::from_keys(&hand.rarity, &hand.list, &self.data.names) {
                        Ok(set) => set,
                        Err(e) => {
                            self.log.push(format!("trainer {trainer} slot {k}: affixes not used: {e:#}"));
                            continue;
                        }
                    }
                };
                if !set.is_plain() {
                    let shown: Vec<String> =
                        set.ids.iter().filter_map(|&id| set.name_of(id, &self.data.names)).collect();
                    self.log.push(format!(
                        "affixes: {} {} rarity {}: {}",
                        seat.ident,
                        r.party.species,
                        set.rarity,
                        shown.join(", ")
                    ));
                }
                r.party.affixes = set.clone();
                r.mon.affixes = set;
            }
        }
        self.teach_wild_ones(parties);
    }

    /// Pocket piece 7: a trainer's Pokémon carry EVs up to the ceiling of one badge fewer than
    /// the player has when meeting that trainer (src/vgc/ai_levels.json `badges`; one step
    /// behind: none before the first Gym; crate::ev_ceiling's spread: every stat but HP), 252
    /// when the level cap is off (`ev_ceiling::for_trainer`; in
    /// a battle together the host's setting decides). The game's trainer data has no EVs, so they go on the engine's
    /// view only, at every party read (the game's `BattleMon` keeps its own stats; the engine
    /// decides the battle). Every foe seat of a trainer battle gets the trainer the player
    /// battles' ceiling (a pair of trainers stands in the same place).
    fn give_trainer_evs(&mut self, parties: &mut [Vec<Read>]) {
        let Some(trainer) = self.table_trainer() else { return };
        let foes = self.seats.iter().zip(&*parties).filter(|(seat, _)| seat.side == 1);
        let lowest = foes.flat_map(|(_, party)| party).map(|r| r.party.level).min().unwrap_or(1);
        let Some(badges) = crate::ai_levels::badges_for(trainer, lowest) else { return };
        let ceiling = crate::ev_ceiling::for_trainer(badges, self.level_cap_off);
        for (n, seat) in self.seats.iter().enumerate() {
            if seat.side != 1 {
                continue;
            }
            for r in parties.get_mut(n).into_iter().flatten() {
                let Some(base) = self.data.lookup.form_of(r.party.species, r.party.form).map(|d| d.base)
                else {
                    continue;
                };
                // (HP stays the game's: its BattleMon keeps the maximum HP it was made with)
                let e = crate::ev_ceiling::trainer_evs(&base, ceiling);
                let p = &mut r.party;
                p.evs = Stats { hp: p.evs.hp, ..e };
                r.mon.evs = game_order(&p.evs);
            }
        }
    }

    /// The odds this battle's wild Pokémon roll their rarity with: where it is (a dungeon or
    /// not), strong or not, the party tier ([`crate::dungeons::wild_odds`], docs/PARTY_TIER.md).
    fn wild_odds(&self) -> crate::dungeons::WildOdds {
        crate::dungeons::wild_odds(self.dungeon, self.strong_wild, self.party_tier)
    }

    /// The new-game settings the relay published with Ask (docs/BATTLE_ENGINE.md "New-game
    /// settings"), with the battle's place and the party tier. Pick four off only when nobody
    /// forced it ([`Host::set_pick_four`]).
    fn apply_game_settings(&mut self, snap: &Snapshot) {
        self.level_cap_off = snap.level_cap_off;
        if snap.affixes_off && !self.affixes_off {
            self.affixes_off = true;
            self.log.push("new-game settings: affixes and rarity off".to_owned());
        }
        if snap.pick_four_off && self.setup.pick_four.is_none() {
            self.setup.pick_four = Some(false);
            self.log.push("new-game settings: Pick four off (whole teams, no team preview)".to_owned());
        }
        // dungeons: the relay's zone (a newer relay, which can also add the loot to the bag);
        // one player's wild battles only (a dungeon is never shared)
        self.give_items = snap.zone.is_some();
        if let Some(zone) = snap.zone
            && self.wild()
            && self.remote.is_none()
            && self.dungeon.is_none()
            && let Some(d) = crate::dungeons::for_zone(zone)
        {
            self.dungeon = Some(d);
            self.strong_wild = snap.strong_wild;
            let from = if snap.strong_wild { " (strong wild Pokémon: the strong odds)" } else { "" };
            self.log.push(format!("dungeon: {} (zone {zone}): its rarity odds and loot{from}", d.name));
        }
        // a dungeon run: its effects when this battle is in its rooms (never a VS battle)
        if let Some(run) =
            self.run.as_ref().filter(|r| !r.roll.is_empty() && !self.versus() && r.applies(snap.zone))
        {
            self.run_roll = run.roll.clone();
            self.log.push(format!("run: dungeon {}, its effects: {}", run.dungeon, self.run_roll.names()));
        }
        // ... and its loot is the run's, whether or not the roll has come yet (the player's own run's:
        // a co-op helper has none, so theirs goes into the Bag)
        self.run_holds = self.run.as_ref().is_some_and(|r| r.own && !self.versus() && r.applies(snap.zone));
        // the party tier (relay v6; none from an older relay): the wild Pokémon's odds row
        self.party_tier = snap.party_tier.unwrap_or_default();
        if self.wild() && !self.versus() && !self.affixes_off {
            let known = if snap.party_tier.is_some() { "" } else { " (not known: an older relay)" };
            self.log.push(format!(
                "party tier: {}{known} ({})",
                self.party_tier.word(),
                self.wild_odds().shown()
            ));
        }
    }

    /// The affix view at the first wait (the snapshot's Pokémon, when the glue hands them in
    /// then): ours with every affix, the foes' with none shown yet.
    fn read_early_affixes(&mut self, snap: &Snapshot) {
        let Ok(mut parties) = self.read_parties(snap) else { return };
        if !self.pick_four() && !self.together() && self.setup_round < 2 {
            // the Pokémon were handed in as round 1 at this wait: the set-up's are round 2 (as
            // Pick four's), so the glue copies them in again then
            self.setup_round = 2;
            self.mons_round = 2;
        }
        self.assign_affixes(&mut parties);
        let mut view = Vec::new();
        for (n, seat) in self.seats.iter().enumerate() {
            for r in parties.get(n).into_iter().flatten() {
                let a = &r.party.affixes;
                if a.is_plain() {
                    continue;
                }
                let names = if seat.side == 0 {
                    a.ids.iter().filter_map(|&id| a.name_of(id, &self.data.names)).collect()
                } else {
                    Vec::new()
                };
                let who = self.affix_who.get(&r.mon.ident).cloned().unwrap_or_default();
                view.push(AffixShown {
                    id: r.mon.ident,
                    rarity: a.rarity,
                    species: who.species,
                    nickname: who.nickname,
                    affixes: names,
                    numbers: if seat.side == 0 { who.numbers } else { Vec::new() },
                    auras: if seat.side == 0 {
                        self.data.lookup.auras(a, &r.party.moves.iter().map(|m| m.id).collect::<Vec<_>>())
                    } else {
                        Vec::new()
                    },
                });
            }
        }
        self.early_affixes = Some(view);
    }

    /// A seed for the wild Pokémon's affixes when the battle has none (tests set one): the clock at
    /// this moment, another at every call (the engine's battle isn't made yet: its own seed is
    /// [`Battle::seed`], which the drops use).
    fn roll_seed(&self) -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0x5EED, |d| d.as_nanos() as u64)
    }

    /// Engine 9: wild Pokémon whose rolled affixes the emulator must still write into the
    /// game's copies of them (PID, affixes); taken once.
    pub fn take_affix_writes(&mut self) -> Vec<(u32, duo_engine::affixes::Affixes)> {
        std::mem::take(&mut self.affix_writes)
    }

    /// battler's names for the affixes of each Pokémon of the engine's player `ident` ("me",
    /// "foe", …), in team order: the grade and the EVs each fights with
    /// (`duo_engine::affixes::BattlerId`). Empty before the battle is made. **For tests and a
    /// debugging dump only** (it copies the whole battle to look inside: never per frame); the
    /// screens ask [`Host::affix_view`].
    pub fn affix_ids(&self, ident: &str) -> Vec<Vec<String>> {
        let copy = self.battle.as_ref().and_then(|b| b.try_clone().ok());
        copy.and_then(|mut b| duo_engine::ai::view::affix_ids(&mut b, ident).ok()).unwrap_or_default()
    }

    /// A player's Pokémon's affixes with their grades and numbers, its EVs counted.
    fn numbers_of(&self, party: &PartyMon) -> Vec<AffixNumbers> {
        let typ = party
            .affixes
            .veteran_type
            .and_then(|v| self.data.names.type_of(v))
            .map_or_default(duo_engine::affixes::type_word);
        let fill = |words: String| words.replace("%type%", &typ);
        let strengths = party.affixes.strengths(&party.holder(&[]), Some(&party.evs));
        strengths
            .into_iter()
            .map(|s| AffixNumbers {
                name: fill(s.name),
                detail: fill(s.detail),
                split: s.split,
                text: s.text,
            })
            .collect()
    }

    /// Engine 9: what the player may see of the battle's Pokémon: per Pokémon ID in the game's
    /// battle, its rarity and the affixes it showed (ours: all of them).
    pub fn affix_view(&self) -> Vec<AffixShown> {
        let Some(tr) = &self.tr else { return self.early_affixes.clone().unwrap_or_default() };
        self.affix_view_of(tr, |ident| self.affix_who.get(&ident).cloned())
    }

    /// The affix view through one translator's eyes (the host's, or the guest's in a shared
    /// battle: its own battle IDs, its own side 0): side 0 shows every affix, the other side only
    /// what that translator saw revealed, never in numbers. `who` gives the rest of a Pokémon by ID.
    ///
    /// Rust note: `impl Fn(u32) -> …` takes any closure with that shape, so each caller passes
    /// its own way of looking the names up (the guest's IDs go through the host's first).
    fn affix_view_of(&self, tr: &Translator, who: impl Fn(u32) -> Option<AffixWho>) -> Vec<AffixShown> {
        let mut out = Vec::new();
        for p in &tr.players {
            for m in &p.mons {
                if m.affixes.is_plain() {
                    continue;
                }
                let ours = p.side == 0;
                let shown = tr.revealed.get(&m.ident);
                let names: Vec<String> = m
                    .affixes
                    .ids
                    .iter()
                    .filter(|id| ours || shown.is_some_and(|v| v.contains(id)))
                    .filter_map(|&id| m.affixes.name_of(id, &self.data.names))
                    .collect();
                let mut auras = self.data.lookup.auras(&m.affixes, &m.moves);
                auras.retain(|id| ours || shown.is_some_and(|v| v.contains(id)));
                let who =
                    who(m.ident).unwrap_or_else(|| AffixWho { species: m.species, ..Default::default() });
                out.push(AffixShown {
                    id: m.ident,
                    rarity: m.affixes.rarity,
                    species: who.species,
                    nickname: who.nickname,
                    affixes: names,
                    numbers: if ours { who.numbers } else { Vec::new() },
                    auras,
                });
            }
        }
        out
    }

    /// Engine 3: what the game gets from this battle, followed per Pokémon of ours (rewards.rs).
    /// `ev_ceiling` = that player's ([`Snapshot::ev_ceiling`]: their badges, none with the level
    /// cap off).
    fn rewards_for(&self, ours: &[Read], level_cap: u32, ev_ceiling: u16) -> Rewards {
        let cap = u8::try_from(level_cap).unwrap_or(rewards::NO_CAP);
        let mut rewards = Rewards::new(Arc::clone(&self.data.lookup), cap, ev_ceiling);
        for r in ours.iter().filter(|r| !r.party.egg) {
            let p = &r.party;
            rewards.add(Earner {
                ident: r.mon.ident,
                species: p.species,
                form: p.form,
                level: p.level,
                exp: p.experience,
                banked: p.banked_exp,
                evs: game_order(&p.evs),
                item: p.item,
                pokerus: p.pokerus,
                appeared: false,
            });
        }
        rewards
    }

    /// One Foe AI per foe (a pair of trainers = two); the second gets its own dice.
    fn make_ai(&mut self) {
        if self.versus() {
            return; // the foe is the other player
        }
        let config = self.ai_config();
        self.log.push(format!("foe AI: {:?}, {:?}", config.level, config.archetype));
        self.ai = self
            .seats
            .iter()
            .filter(|s| s.side == 1)
            .map(|s| {
                let mut c = config.clone();
                c.seed ^= u64::from(s.client).wrapping_mul(0x9E37_79B9);
                (s.ident, FoeAi::new(c))
            })
            .collect();
    }

    /// One of a client's Pokémon: the battle's numbers, the party's for what the battle doesn't
    /// keep (IVs, EVs, nature, gender, EXP, a Mega Stone it didn't take over).
    fn read_mon(&self, bytes: &MonBytes) -> Result<Read> {
        let bm = BattleMon::parse(&bytes.battle_mon)?;
        let party = PartyBytes::decode(&bytes.party)
            .ok()
            .map(|p| p.to_party_mon())
            .filter(|p| p.species == bm.species);
        let known = party.is_some();
        let mut pm = party.unwrap_or_else(|| PartyMon { ivs: Stats::all(31), ..Default::default() });
        let pp_ups = |id: u16| pm.moves.iter().find(|m| m.id == id).map_or(0, |m| m.pp_ups);
        let moves: Vec<MoveSlot> =
            bm.moves.iter().map(|&(id, pp)| MoveSlot { id, pp, pp_ups: pp_ups(id) }).collect();
        pm.species = bm.species;
        pm.form = bm.form;
        pm.level = bm.level;
        // an Egg has HP in the game's data, but never battles (the game checks its Egg flag): with
        // none here, the engine never sends it out and a player with only Eggs left has lost
        pm.hp = if pm.egg { 0 } else { bm.hp };
        pm.ability = bm.ability;
        if bm.item != 0 {
            pm.item = bm.item;
        }
        pm.moves = moves;
        if !known {
            // (the BattleMon's condition slot has the party's numbers)
            pm.status = Status::from_game(u32::from(bm.status));
        }
        // asleep: the party keeps no turns, so they are rolled (1-3) as the game does when a
        // battle starts (card lu7g2i4h); the same Pokémon gets the same roll all battle
        let pid = PartyBytes::decode(&bytes.party).ok().map_or(0, |p| p.pid);
        let roll = (self.sleep_salt ^ u64::from(pid)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 32;
        pm.status = pm.status.roll_sleep(roll);
        // the engine's maximum HP must be the game's: when the IVs / EVs we have don't give it
        // (a foe whose party data we couldn't read), pick an HP IV and EV that do
        let base = self.base_hp(pm.species, pm.form);
        let hp_of = |iv: u16, ev: u16| {
            (2 * u32::from(base) + u32::from(iv) + u32::from(ev) / 4) * u32::from(pm.level) / 100
                + u32::from(pm.level)
                + 10
        };
        if base != 0 && hp_of(pm.ivs.hp, pm.evs.hp) != u32::from(bm.max_hp) {
            'search: for iv in std::iter::once(31).chain(0..31) {
                for ev in (0..256).step_by(4) {
                    if hp_of(iv, ev) == u32::from(bm.max_hp) {
                        pm.ivs.hp = iv;
                        pm.evs.hp = ev;
                        break 'search;
                    }
                }
            }
        }
        let mon = Mon {
            name: String::new(), // set once the team's names are known (start_engine)
            ident: u32::from(bm.id),
            moves: pm.moves.iter().map(|m| m.id).collect(),
            hp: u32::from(pm.hp),
            max_hp: u32::from(bm.max_hp),
            status: String::new(),
            species: pm.species,
            form: pm.form,
            form_waits: false,
            level: pm.level,
            ivs: game_order(&pm.ivs),
            evs: game_order(&pm.evs),
            nature: pm.nature,
            disguised_as: String::new(),
            affixes: pm.affixes.clone(),
            egg: pm.egg,
        };
        let pid = if known {
            bytes.party.get(..4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        } else {
            None
        };
        let raw_head = bytes.party.get(..8).map_or_default(<[u8]>::to_vec);
        let mut read = Read { party: pm, mon, pid, raw_head };
        self.sync_read(&mut read); // above the level cap: as the synced battle has it
        Ok(read)
    }

    fn base_hp(&self, species: u16, form: u8) -> u16 {
        let lookup = &self.data.lookup;
        lookup.form_of(species, form).map_or(0, |d| d.base.hp)
    }

    /// Starts the engine's battle. The engine checks teams strictly (a Chansey must be female,
    /// an ability must be one the species has), and the game's data may not say everything, so
    /// a refused team is tried again with the gender it asks for, then without abilities
    /// (play_battler.py's rule).
    /// Returns the battle and each side's names (team index order), as the engine's log will use them.
    /// `pick` = Some(4): with Team preview, each side picking that many (Pick four).
    fn start_engine(
        &self,
        parties: &[Vec<Read>],
        rewards: &Rewards,
        pick: Option<usize>,
    ) -> Result<(Battle<'e>, Vec<Vec<String>>)> {
        let names = &self.data.names;
        let mut genders: Vec<Vec<u8>> =
            parties.iter().map(|side| side.iter().map(|r| r.party.gender).collect()).collect();
        let mut abilities = true;
        let mut last = anyhow!("the engine refused the teams");
        for _ in 0..24 {
            let mut sides = Vec::new();
            let mut all_names = Vec::new();
            for (s, side) in parties.iter().enumerate() {
                let label = |r: &Read| {
                    names
                        .species(r.party.species, r.party.form)
                        .or_else(|| names.species(r.party.species, 0))
                        .unwrap_or("Pokemon")
                        .to_owned()
                };
                let labels: Vec<String> = side.iter().map(label).collect();
                let mut members = Vec::new();
                for (k, r) in side.iter().enumerate() {
                    let base = &labels[k];
                    let name = if labels.iter().filter(|l| *l == base).count() == 1 {
                        base.clone()
                    } else {
                        format!("{base} {}", k + 1)
                    };
                    let mut pm = r.party.clone();
                    pm.gender = genders[s][k];
                    if s == 0
                        && let Some(e) = rewards.mon(r.mon.ident)
                    {
                        // at the cap battler must not level it; below, the bank counts (rewards.rs)
                        pm.experience = rewards.engine_exp(e);
                    } else if s == 0
                        && let Some(exp) = self.remote_engine_exp(r.mon.ident)
                    {
                        pm.experience = exp; // a guest's Pokémon: its own level cap and bank
                    }
                    self.sync_engine_mon(r, &mut pm); // VS at level 50 (a cap sync is in the read)
                    // (a seat's Pokémon; a party past the seats can't be: both come from the mask)
                    let trained_by = self.seats.get(s).map_or(TrainedBy::Game, |seat| self.trained_by(seat));
                    let mut member =
                        pm.to_battler(names, trained_by).with_context(|| format!("side {s} member {k}"))?;
                    member.name = name.clone();
                    if s == 0 {
                        member.field_position = self.remote_place(k);
                    }
                    if !abilities {
                        member.ability = "No Ability".to_owned();
                    }
                    all_names.push((s, k, name));
                    members.push(member);
                }
                sides.push(battler::TeamData { members, ..Default::default() });
            }
            // each seat's team goes to its side, in seat order (a multi battle: us, then the ally)
            // Rust note: `zip` walks two lists side by side; it hands each team over by value.
            let mut engine_sides: [Vec<SetupPlayer>; 2] = [Vec::new(), Vec::new()];
            for (seat, team) in self.seats.iter().zip(sides) {
                let kind = match (seat.ident, seat.side) {
                    _ if self.for_nothing() => Kind::Trainer, // no EXP, no Bag
                    ("me", _) => Kind::Player,
                    (_, 1) if self.wild() => Kind::Wild,
                    _ => Kind::Trainer,
                };
                let name = if seat.ident == "me" { "Player" } else { seat.ident };
                engine_sides[seat.side as usize].push(SetupPlayer {
                    id: seat.ident.to_owned(),
                    name: name.to_owned(),
                    kind,
                    team,
                });
            }
            // the ally comes after us on our side (side position 1), as `seats` numbers it
            let setup = Setup {
                format: self.format(),
                seed: self.setup.seed,
                mega: self.setup.mega,
                sides: engine_sides,
                run_effects: self.run_roll.clone(),
            };
            // a shared battle: a player who is away may `pass` (their Pokémon idle); a wild one: the
            // places after a Run do (`ACTION_NONE`)
            let may_pass = self.remote.is_some() || self.wild();
            let started = self.engine.start_with(&setup, pick, may_pass);
            match started {
                Ok(battle) => {
                    let mut team_names: Vec<Vec<String>> = vec![Vec::new(); parties.len()];
                    for (s, _, name) in all_names {
                        team_names[s].push(name);
                    }
                    return Ok((battle, team_names));
                }
                Err(e) => {
                    let text = format!("{e:#}");
                    let mut fixed = false;
                    for (s, k, name) in &all_names {
                        if text.contains(&format!("{name} must be")) {
                            genders[*s][*k] = if text.contains(&format!("{name} must be female")) {
                                1
                            } else if text.contains(&format!("{name} must be male")) {
                                0
                            } else {
                                2
                            };
                            fixed = true;
                        }
                    }
                    if !fixed && abilities {
                        abilities = false;
                        fixed = true;
                    }
                    last = e;
                    if !fixed {
                        break;
                    }
                }
            }
        }
        Err(last.context("the engine refused the teams"))
    }

    /// The battle panel's numbers for the battle as it is now (Engine 7, `panel.rs`): JSON with
    /// the Pokémon on the field as the player sees them, each of our moves against each target
    /// (effectiveness, damage range) and the field. Worked out when the player is asked to
    /// choose (and again when a Mega button changes) and kept until the battle changes; `None`
    /// before the battle starts or when it can't be worked out (a note goes to the log). While
    /// the numbers for a new Mega button are being worked out the previous ones are given.
    pub fn panel_json(&mut self) -> Option<String> {
        self.poll_panel(0);
        self.refresh_panel(0);
        let changes = self.changes;
        self.panels[0].cache.as_ref().filter(|(key, _)| key.0 == changes).map(|(_, j)| j.clone())
    }

    /// What panel `slot` is for now (0 the host's player, 1 the guest's: host/remote.rs).
    fn panel_ask(&self, slot: usize) -> Option<crate::panel::PanelAsk> {
        if slot == 1 {
            return self.remote_panel_ask();
        }
        let ids = |side: u32| -> Vec<String> {
            self.seats
                .iter()
                .filter(|s| s.side == side && s.ident != "me")
                .map(|s| s.ident.to_owned())
                .collect()
        };
        let mut mega = 0u8;
        for (n, on) in self.panel_mega.iter().enumerate() {
            if *on && !self.no_key_stone {
                mega |= 1 << n;
            }
        }
        Some(crate::panel::PanelAsk {
            me: "me".to_owned(),
            allies: ids(0),
            foes: ids(1),
            mega,
            // a battle together: only the host's own place (the guest's numbers are its own panel)
            places: if self.together() { 1 } else { 0 },
            swap_ours: false,
        })
    }

    /// Takes panel `slot`'s numbers from its thread once they're done (never waits).
    fn poll_panel(&mut self, slot: usize) {
        // (one for an older state is let finish first: a thread must not outlive the battle data
        // it reads, so jobs are never left running on their own)
        if !self.panels[slot].job.as_ref().is_some_and(|(_, job)| job.is_finished()) {
            return;
        }
        let (key, job) = self.panels[slot].job.take().expect("checked");
        let result = job.join().unwrap_or_else(|_| Err(anyhow!("the panel's thread panicked")));
        self.keep_panel(slot, key, result);
    }

    /// Starts working panel `slot`'s numbers out again when the battle or a Mega button changed:
    /// on a thread when the host has them (`think_on_threads`), else here and now.
    fn refresh_panel(&mut self, slot: usize) {
        let Some(ask) = self.panel_ask(slot) else { return };
        let key: PanelKey = (self.changes, ask.mega);
        let p = &self.panels[slot];
        if p.cache.as_ref().is_some_and(|(k, _)| *k == key) || p.job.is_some() {
            return; // done, or one is being made (an older one: the next poll starts this one)
        }
        let Some(battle) = self.battle.as_ref() else { return };
        if let Some(spawn) = self.panel_spawner {
            match battle.try_clone() {
                Ok(copy) => {
                    let job = spawn(copy, self.panel_seen.clone(), ask);
                    self.panels[slot].job = Some((key, job));
                }
                Err(e) => self.log.push(format!("panel numbers: no copy of the battle ({e:#})")),
            }
            return;
        }
        let result = crate::panel::PanelView::compute_for(battle, &ask, &self.panel_seen);
        self.keep_panel(slot, key, result);
    }

    fn keep_panel(&mut self, slot: usize, key: PanelKey, result: Result<crate::panel::PanelView>) {
        let whose = if slot == 0 { "" } else { " (the guest's)" };
        match result {
            Ok(view) => {
                self.log.push(format!("panel numbers{whose} in {:.1} ms", view.ms));
                self.panels[slot].cache = Some((key, view.to_json()));
            }
            Err(e) => {
                self.log.push(format!("panel numbers{whose} failed ({e:#})"));
                self.panels[slot].cache = None;
            }
        }
    }

    fn battle_mut(&mut self) -> Result<&mut Battle<'e>> {
        self.changes += 1; // (anything that may change the battle: see host/think.rs)
        self.battle.as_mut().context("no battle yet")
    }

    fn tr_mut(&mut self) -> Result<&mut Translator> {
        self.tr.as_mut().context("no translator yet")
    }

    /// Every log line the engine writes goes through here: into our log, and to the Foe AI
    /// (which keeps only what the player's screen shows too).
    fn note_lines(&mut self, lines: &[String]) {
        self.log.extend(lines.iter().map(|l| format!("  {l}")));
        for (_, ai) in &mut self.ai {
            ai.observe(lines);
        }
        self.panel_seen.observe(lines);
    }

    /// The Foe AI's choice for the foe now (`None` = random: a wild Pokémon, nothing asked, or
    /// the AI failed). Asked **before** our choice goes to the engine, so it can't see it.
    fn foe_ai_choice(&mut self, foe: &str) -> Option<String> {
        if let Some(thought) = self.thought_for(foe) {
            return thought; // decided on its thread while the player chose
        }
        let ai = self.ai.iter_mut().find(|(id, _)| *id == foe).map(|(_, ai)| ai);
        let (Some(ai), Some(battle)) = (ai, self.battle.as_ref()) else { return None };
        let started = std::time::Instant::now();
        // (the other side is us: in a multi battle the ally's hidden details aren't guessed yet)
        match ai.choose(battle, foe, "me") {
            Ok(Some(choice)) => {
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                let level = ai.config.level;
                self.log.push(format!("{foe} AI ({level:?}): {choice} ({ms:.0} ms)"));
                Some(choice)
            }
            Ok(None) => None,
            Err(e) => {
                self.log.push(format!("foe AI failed ({e:#}): random"));
                None
            }
        }
    }

    /// Sends the foe's choice: the AI's, else (or when the engine refuses it) a random one.
    fn choose_foe(&mut self, foe: &str, choice: Option<String>) -> Result<()> {
        if let Some(c) = choice
            && self.choose(foe, &c, false).is_ok()
        {
            return Ok(());
        }
        self.choose(foe, "randomall", false)?;
        Ok(())
    }

    fn note_unmapped(&mut self, out: &Output) {
        for (line, why) in &out.unmapped {
            self.log.push(format!("  ?? {line} ({why})"));
        }
    }

    // --- turns -----------------------------------------------------------------------------

    /// The engine's request for a player, as JSON (battler's `Request`).
    fn request(&self, player: &str) -> Option<Value> {
        self.battle.as_ref().and_then(|b| b.request(player).ok().flatten())
    }

    /// The answers to command 3 → the engine's choices → the turn.
    fn turn(&mut self, snap: &Snapshot) -> Result<()> {
        if self.remote.is_some() {
            return self.remote_turn(snap);
        }
        // Only a player the engine waits for chooses: in a multi battle one of a side's two can
        // have nobody left while the other fights on, the player as well as the ally or a foe. The
        // clients answer command 3 all the same.
        let waiting = self.battle.as_ref().map_or_default(Battle::waiting_for);
        // (nobody to ask and no winner: give the battle up, or the menu would come back for ever)
        if waiting.is_empty() {
            bail!("the engine waits for nobody, and nobody has won");
        }
        let asked = |player: &str| waiting.iter().any(|w| w == player);
        if asked("me") && self.gave_up(&actions(&snap.answers[0].data)) {
            self.log.push("me: gave up".to_owned());
            self.play(&[(scq::id::MESSAGE_STANDARD, vec![STD_FORFEITED])])?;
            return self.end(RESULT_LOST);
        }
        // the foes decide first: their AI never sees what we chose this turn
        let foes: Vec<&'static str> =
            self.seats.iter().filter(|s| s.side == 1 && asked(s.ident)).map(|s| s.ident).collect();
        let mut foe_choices = Vec::new();
        for foe in foes {
            let choice = self.foe_ai_choice(foe);
            foe_choices.push((foe, choice));
        }
        if asked("me") {
            let mut acts = actions(&snap.answers[0].data);
            self.refuse_run_items(&mut acts)?;
            let note = self.refuse_egg_items(self.tr.as_ref().context("no translator")?, "me", &mut acts)?;
            self.log.extend(note);
            let request = self.request("me");
            let ours = self.engine_choice("me", &acts, request.as_ref(), true)?;
            if let Some(tr) = &self.tr {
                self.log.extend(odd_answers(tr, "me", &acts));
            }
            self.choose("me", &ours, true)?;
        }
        self.mega = [false; 3];
        // a multi battle's ally: its own AI client answered command 3 like ours (the game's
        // trainer AI picks its move and target); a refused pick becomes a random one
        let ally = self.seats.iter().find(|s| s.ident == "ally" && asked(s.ident)).map(|s| s.client as usize);
        if let Some(ally) = ally {
            let request = self.request("ally");
            let mut acts = actions(&snap.answers[ally].data);
            self.refuse_run_items(&mut acts)?;
            let theirs = self.engine_choice("ally", &acts, request.as_ref(), false)?;
            if let Some(tr) = &self.tr {
                self.log.extend(odd_answers(tr, "ally", &acts));
            }
            if self.choose("ally", &theirs, false).is_err() {
                self.choose("ally", "randomall", false)?;
            }
        }
        // the foes: their AI's choices (random when it has none or the engine refuses it)
        for (foe, choice) in foe_choices {
            self.choose_foe(foe, choice)?;
        }
        self.advance()
    }

    /// Sends a choice; a refused one (the game's menu offered something the engine's rules don't
    /// allow) falls back to the first of [`fallbacks`] the engine takes. A Run that gets lost that
    /// way is shown as a failed one. Returns the choice that was taken.
    fn choose(&mut self, player: &str, choice: &str, fallback: bool) -> Result<String> {
        self.changes += 1; // (a decision thought ahead is for the battle before this)
        let battle = self.battle.as_mut().context("no battle")?;
        let refused = match battle.choose(player, choice) {
            Ok(()) => {
                self.choices.push(format!("{player}: {choice}"));
                self.log.push(format!("{player} chooses {choice}"));
                return Ok(choice.to_owned());
            }
            Err(e) if fallback => e,
            Err(e) => return Err(e.context(format!("{player}: {choice}"))),
        };
        self.log.push(format!("the engine refused {player}'s {choice:?} ({refused:#}); trying another"));
        let Some(taken) = fallbacks(choice).into_iter().find(|alt| battle.choose(player, alt).is_ok()) else {
            return Err(refused.context(format!("{player}: no choice was taken")));
        };
        self.choices.push(format!("{player}: {taken}"));
        self.log.push(format!("{player} chooses {taken} (fallback)"));
        self.run_refused |= runs_in(choice) && !runs_in(&taken); // (each player of a battle together chooses)
        Ok(taken)
    }

    /// Our client's actions (BattleActionParam, one per Pokémon out) in the engine's words.
    /// `who`: "me" (our client's answer) or "ally" (a multi battle's partner, its AI client's
    /// answer); `panel`: the battle panel's Mega button counts (ours only).
    fn engine_choice(&self, who: &str, acts: &[u32], request: Option<&Value>, panel: bool) -> Result<String> {
        let tr = self.tr.as_ref().context("no translator")?;
        // Mega Evolution needs the Key Stone in the bag (Engine 13; the foes' trainers need none)
        let mega = if panel && !self.no_key_stone { self.mega } else { [false; 3] };
        self.engine_choice_in(tr, who, acts, request, &mega, 0, &[])
    }

    /// [`Host::engine_choice`] read with one game's view (`tr`): `mega` = its Mega buttons per
    /// place, `offer_offset` = where its places start in the engine's request (a battle together:
    /// the guest's after the host's), `team_map` = the engine's team slot of each of its Pokémon
    /// (a battle together: both teams are one; empty = the same numbers).
    #[allow(clippy::too_many_arguments)]
    fn engine_choice_in(
        &self,
        tr: &Translator,
        who: &str,
        acts: &[u32],
        request: Option<&Value>,
        mega: &[bool],
        offer_offset: usize,
        team_map: &[usize],
    ) -> Result<String> {
        let me = tr.player(who).with_context(|| format!("no player {who}"))?;
        let offered =
            request.and_then(|r| r.get("active")).and_then(Value::as_array).cloned().unwrap_or_default();
        let mut parts = Vec::new();
        for (n, (&epos, &index)) in me.active.iter().enumerate() {
            let act = answer_at(me, acts, n, epos);
            let mon = &me.mons[index];
            let text = match act & 15 {
                ACTION_SWITCH => {
                    let member = ((act >> 7) & 7) as usize;
                    format!("switch {}", team_slot(team_map, me.order.get(member).copied().unwrap_or(member)))
                }
                ACTION_RUN if !self.wild() => {
                    // the game's own client never lets the player run from a trainer (it says "No!
                    // There's no running from a Trainer battle!" and asks again); an answer that
                    // says so anyway falls back to the first move
                    "move 0".to_owned()
                }
                ACTION_RUN => ESCAPE.to_owned(),
                // (only a Run leaves a place without an action, and nobody runs from a trainer)
                ACTION_NONE if self.wild() => PASS.to_owned(),
                ACTION_SHIFT => "shift".to_owned(),
                ACTION_ITEM => self.item_choice(tr, act, me, team_map)?,
                _ => {
                    let mv = ((act >> 7) & 0xFFFF) as u16;
                    let offer = offered.get(offer_offset + n);
                    // a Pokémon locked into a move (Rollout, Outrage …) is offered only that one
                    let locked = offer
                        .and_then(|o| o.get("locked_into_move"))
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let known = mon.moves.iter().position(|&m| m == mv).unwrap_or(0);
                    let slot = if locked { 0 } else { known };
                    let mut text = format!("move {slot}");
                    let kind = offer
                        .and_then(|o| o.get("moves"))
                        .and_then(|m| m.get(slot))
                        .and_then(|m| m.get("target"))
                        .and_then(Value::as_str)
                        .unwrap_or("Normal");
                    // the engine takes a target only for moves that aim at one Pokémon
                    let aimed = matches!(
                        kind,
                        "Normal" | "Any" | "AdjacentAlly" | "AdjacentAllyOrUser" | "AdjacentFoe"
                    );
                    let target = (act >> 4) & 7;
                    if self.doubles() && aimed {
                        // the engine's target number: the side position (1-based) of the Pokémon
                        // there, negative on the chooser's own side
                        let number = if target < 6 {
                            at_position(tr, target).map(|(p, place)| {
                                let them = &tr.players[p];
                                let k = i64::from(them.base) + place as i64 + 1;
                                if them.side == me.side { -k } else { k }
                            })
                        } else {
                            None
                        };
                        text += &format!(",{}", number.unwrap_or(1));
                    }
                    let mega = mega.get(n).copied().unwrap_or(false)
                        && offer
                            .and_then(|o| o.get("can_mega_evolve"))
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                    if mega {
                        text += ",mega";
                    }
                    text
                }
            };
            parts.push(text);
        }
        Ok(parts.join(";"))
    }

    /// A Bag item by the game's number: its name in the table, who battler lets it be used on,
    /// what it asks for (an Ether: a move slot) and whether it is a Poké Ball.
    fn bag_item(&self, item: u16) -> Result<BagItem<'_>> {
        let name = self
            .data
            .names
            .items
            .name(item)
            .with_context(|| format!("item {item} isn't in the name table"))?;
        let dex = self.engine.dex()?;
        let found = dex
            .items
            .get_by_id(&battler::Id::from(name))
            .with_context(|| format!("battler has no item {name:?}"))?;
        Ok(BagItem {
            name,
            target: found.data.target,
            input: found.data.input,
            ball: found.data.flags.contains(&battler::ItemFlag::Ball),
        })
    }

    /// A dungeon run's **No Medicine** (X2, crate::runs::refuses_item): each Bag item in one
    /// player's answers that it refuses (every item but a Poké Ball)
    /// becomes a Fight answer with no move picked, which the engine plays as the Pokémon's first
    /// move with its target chosen as for any move. Done on the answers, before they become the
    /// engine's choice, so nothing after it (a battle together's item users) counts an item that
    /// was never used; the item stays in the Bag (it leaves only once the engine uses one). The
    /// battle panel doesn't grey the Bag yet (branch 4, docs/DUNGEON_REVAMP.md section 9): until it
    /// does, this is what the player meets; then it stays as a guard behind the greying.
    pub(crate) fn refuse_run_items(&mut self, acts: &mut [u32]) -> Result<()> {
        if !self.run_roll.has("no_medicine") {
            return Ok(());
        }
        for act in acts.iter_mut().filter(|a| **a & 15 == ACTION_ITEM) {
            let item = self.bag_item(((*act >> 7) & 0xFFFF) as u16)?;
            if runs::refuses_item(&self.run_roll, item.ball) {
                let note = format!(
                    "run: No Medicine refused the {}; the Pokémon uses its first move instead",
                    item.name
                );
                self.log.push(note);
                *act = ACTION_FIGHT;
            }
        }
        Ok(())
    }

    /// Each Bag item in `who`'s answers that is meant for an Egg becomes a Fight answer with no
    /// move picked, as [`Host::refuse_run_items`] does it (the item stays in the Bag): to the
    /// engine an Egg is a fainted Pokémon, which a Revive would bring into the battle. Returns a
    /// note for the log.
    fn refuse_egg_items(&self, tr: &Translator, who: &str, acts: &mut [u32]) -> Result<Option<String>> {
        let Some(me) = tr.player(who) else { return Ok(None) };
        let mut note = None;
        for act in acts.iter_mut().filter(|a| **a & 15 == ACTION_ITEM) {
            let member = ((*act >> 4) & 7) as usize;
            let team = me.order.get(member).copied().unwrap_or(member);
            let item = self.bag_item(((*act >> 7) & 0xFFFF) as u16)?;
            if item.target == Some(battler::ItemTarget::Party) && me.mons.get(team).is_some_and(|m| m.egg) {
                note = Some(format!("{who}: no {} on an Egg; the first move instead", item.name));
                *act = ACTION_FIGHT;
            }
        }
        Ok(note)
    }

    /// An item from the Bag (BattleActionParam kind 2) in battler's words: `item potion,-2`
    /// (party slot 2 of the team as the engine was given it), `item xattack` (the Pokémon whose
    /// turn it is), `item pokeball,2` (a ball at the foe in the engine's foe position 2: the
    /// action's target, bits 4–6, is the foe's battle position, 0 = not chosen: the first foe on
    /// the field; docs/BATTLE_ENGINE.md "Plan: balls in wild doubles"), `item ether,-1,hydropump`
    /// (a move).
    fn item_choice(&self, tr: &Translator, act: u32, me: &Player, team_map: &[usize]) -> Result<String> {
        let item = ((act >> 7) & 0xFFFF) as u16;
        let member = ((act >> 4) & 7) as usize;
        let param = ((act >> 23) & 0xFF) as usize;
        let names = &self.data.names;
        let BagItem { name, target, input, .. } = self.bag_item(item)?;
        let mut text = format!("item {}", battler_id(name));
        // the game's party order → the team as the engine has it
        let team = me.order.get(member).copied().unwrap_or(member);
        match target {
            Some(battler::ItemTarget::Party) => text += &format!(",-{}", team_slot(team_map, team) + 1),
            Some(battler::ItemTarget::Foe) => text += &format!(",{}", foe_number(tr, me, member as u32)),
            _ => {}
        }
        if input == Some(battler::ItemInput::MoveSlot) {
            // an Ether: the parameter is the move slot
            let mv = me.mons.get(team).and_then(|m| m.moves.get(param)).copied().unwrap_or(0);
            let move_name =
                names.moves.name(mv).with_context(|| format!("move {mv} isn't in the name table"))?;
            text += &format!(",{}", battler_id(move_name));
        }
        Ok(text)
    }

    /// Translates the engine's log since the last choices, sends it, and decides what comes
    /// next: another turn, replacements, the end.
    fn advance(&mut self) -> Result<()> {
        loop {
            let lines = self.battle_mut()?.new_log();
            self.note_lines(&lines);
            // a run the engine refused: the players read "Couldn't get away!" as for one that failed
            let refused = std::mem::take(&mut self.run_refused).then(|| "cannotescape|player:me".to_owned());
            let lines: Vec<String> = refused.into_iter().chain(lines).collect();
            let lines = self.remote_lines(&lines);
            let mut out = self.tr_mut()?.translate(&lines, true);
            self.note_unmapped(&out);
            self.take_items(&out.bag_items);
            self.give_items(&mut out);
            self.play(&out.commands)?;
            self.remote_translate_guest(false)?; // a shared battle: the same lines for the guest's game
            if !self.decide(&out)? {
                return Ok(());
            }
        }
    }

    /// The items the player used from the Bag come out of the game's bag (relay request 3, before
    /// the turn is shown: the game's server takes them out as the turn runs). The game's own
    /// screens put nothing back, so a refused choice (the engine said no) takes nothing.
    fn take_items(&mut self, items: &[u16]) {
        // Rust note: `chunk_by` groups runs of equal neighbours: two Potions in one turn (doubles)
        // become one request for two
        for run in items.chunk_by(|a, b| a == b) {
            if run[0] == 0 {
                continue;
            }
            if !self.take_items {
                self.log.push(format!(
                    "item {} x{} stays in the bag (the glue can't take items yet)",
                    run[0],
                    run.len()
                ));
                continue;
            }
            self.log.push(format!("take item {} x{} out of the bag", run[0], run.len()));
            self.outbox
                .push_back((Request::TakeItem { item: run[0], count: run.len() as u32 }, Purpose::Take));
        }
    }

    /// After a chunk was sent: the end, our replacements, or the next turn's question. `true` =
    /// the engine went on by itself (a foe's replacement chosen here): translate its new lines.
    fn decide(&mut self, out: &Output) -> Result<bool> {
        self.items_used.extend(&out.items_used);
        self.last_recalled = out.recalled.clone();
        self.caught.extend(out.caught.iter().copied());
        if out.escaped {
            self.end(RESULT_RAN)?;
            return Ok(false);
        }
        if let Some(winner) = out.winner {
            self.end(match winner {
                0 if !self.caught.is_empty() => RESULT_CAUGHT,
                0 => RESULT_WON,
                -1 => RESULT_DRAW,
                _ => RESULT_LOST,
            })?;
            return Ok(false);
        }
        let waiting = self.battle.as_ref().map_or_default(Battle::waiting_for);
        // per seat, the engine's switch request (a replacement to send in)
        let mut waits: Vec<Option<Value>> = vec![None; self.seats.len()];
        let mut others_chose = false;
        for player in &waiting {
            let request = self.request(player);
            let kind =
                request.as_ref().and_then(|r| r.get("type")).and_then(Value::as_str).unwrap_or("").to_owned();
            let seat = self.seats.iter().position(|s| s.ident == player.as_str());
            let wild_foe = seat.is_some_and(|n| self.seats[n].side == 1 && self.wild());
            if player == "me" && kind == "learnmove" {
                // "learn this move?": the game's client asks the player itself, inside the EXP
                // command about to be played; the engine's answer waits for its move screens
                if let Some((last, purpose)) = self.outbox.back_mut()
                    && matches!(purpose, Purpose::Play | Purpose::PlayWaits)
                    && matches!(last, Request::Send { cmd: ACMD_SERVER_COMMANDS, .. })
                {
                    *purpose = Purpose::Learn;
                    self.remote_learn_mark();
                    return Ok(false);
                }
                // nothing new to show (a second move offered by the same level-ups): the game's
                // screens already ran; decide from what was read after them
                let choice = self.learn_choice(request.as_ref())?;
                self.choose(player, &choice, false)?;
                others_chose = true;
            } else if let Some(n) = seat.filter(|_| kind == "switch" && !wild_foe) {
                // a replacement: ours from the party screen; a trainer's (or our ally's) from its
                // own AI client, through the same command 5 / 6 (the game's server sends every
                // empty place to every client)
                waits[n] = request;
            } else if kind != "turn" {
                // a foe's "learn this move?" (no), a wild foe's replacement, or anything else
                // asked of a player the game doesn't ask (random)
                let choice = if kind == "learnmove" { "learnmove 4" } else { "randomall" };
                self.choose(player, choice, false)?;
                others_chose = true;
            }
        }
        if waits.iter().any(Option::is_some) {
            self.pending = waits.iter().map(|w| w.as_ref().map_or_default(needs_switch)).collect();
            let mid_turn = self.mid_turn();
            let ours = !self.pending[0].is_empty();
            if self.wild() && !self.doubles() && !mid_turn && ours {
                // a wild single asks first: "Use next Pokémon" or "Run" (answer u8: 0 / 1)
                self.send(ACMD_USE_NEXT, Vec::new(), Purpose::UseNext);
            } else {
                self.ask_replacements(mid_turn)?;
            }
            return Ok(false);
        }
        if others_chose {
            return Ok(true);
        }
        self.send(ACMD_CHOOSE, Vec::new(), Purpose::Choose);
        Ok(false)
    }

    /// The places the engine wants a Pokémon for were emptied by a move (U-turn), not a faint.
    fn mid_turn(&self) -> bool {
        let recalled = |n: usize, places: &[u32]| {
            let seat = &self.seats[n];
            // the engine names a recalled place by its side position (1-based)
            places.iter().all(|&k| self.last_recalled.contains(&(seat.ident.to_owned(), k + 1 + seat.base)))
        };
        let any = self.pending.iter().any(|p| !p.is_empty());
        any && self.pending.iter().enumerate().all(|(n, p)| recalled(n, p))
    }

    /// Command 5 (after a faint) or 6 (mid-turn) with every empty place's battle position, by
    /// client (ours first, then the trainer's, …): our party screen, and each AI client picking
    /// its own.
    fn ask_replacements(&mut self, mid_turn: bool) -> Result<()> {
        let mut order: Vec<usize> = (0..self.seats.len()).collect();
        order.sort_by_key(|&n| self.seats[n].client);
        let mut places = Vec::new();
        for n in order {
            let positions = &self.seats[n].positions;
            places.extend(self.pending[n].iter().map(|&k| positions[k as usize % positions.len()] as u8));
        }
        self.send(if mid_turn { ACMD_CHANGE } else { ACMD_REPLACE }, places, Purpose::Replace { mid_turn });
        self.remote_ask_replacements(mid_turn);
        Ok(())
    }

    /// A client's party-screen answer as the engine's switch choice: one action per place asked
    /// (`0x83` = switch to member 1, in the game's party order; bit 10 = nobody to send).
    fn switch_choice(player: &Player, acts: &[u32], places: usize) -> String {
        let mut parts = Vec::new();
        for n in 0..places {
            let act = acts.get(n).copied().unwrap_or(SWITCH_NOBODY | ACTION_SWITCH);
            if act & SWITCH_NOBODY != 0 || act & 15 != ACTION_SWITCH {
                parts.push("pass".to_owned());
            } else {
                let member = ((act >> 7) & 7) as usize;
                parts.push(format!("switch {}", player.order.get(member).copied().unwrap_or(member)));
            }
        }
        parts.join(";")
    }

    /// The party screens' answers: ours (client 0), then each AI client's (a trainer's, our
    /// ally's).
    fn replaced(&mut self, snap: &Snapshot) -> Result<()> {
        if self.remote.is_some() {
            return self.remote_replaced(snap);
        }
        // each trainer's Foe AI picks its own replacement (before ours goes in); the game's AI
        // client's pick is the fallback
        let mut foe_ai = Vec::new();
        let asked: Vec<&'static str> = self
            .seats
            .iter()
            .enumerate()
            .filter(|(n, s)| s.side == 1 && !self.pending[*n].is_empty())
            .map(|(_, s)| s.ident)
            .collect();
        for foe in asked {
            if let Some(c) = self.foe_ai_choice(foe) {
                foe_ai.push((foe, c));
            }
        }
        let tr = self.tr.as_ref().context("no translator")?;
        let mut picks = Vec::new();
        for (n, seat) in self.seats.iter().enumerate() {
            if self.pending[n].is_empty() {
                continue;
            }
            let player = tr.player(seat.ident).context("no such player")?;
            let acts = actions(&snap.answers[seat.client as usize].data);
            picks.push((seat.ident, Self::switch_choice(player, &acts, self.pending[n].len())));
        }
        for p in &mut self.pending {
            p.clear();
        }
        for (who, choice) in picks {
            if who == "me" {
                self.choose(who, &choice, true)?;
            } else {
                // the Foe AI's pick, else the game's AI client's; one the engine refuses (a
                // fainted member) becomes a random one
                let ai = foe_ai.iter().find(|(f, _)| *f == who).map(|(_, c)| c.clone());
                let taken = ai.is_some_and(|c| self.choose(who, &c, false).is_ok());
                if !taken && self.choose(who, &choice, false).is_err() {
                    self.choose(who, "randomall", false)?;
                }
            }
        }
        self.advance()
    }

    // --- level-up move learning ---------------------------------------------------------
    //
    // The game's own server sends only `5A 42` · `3E` · `45 Experience` (ID, amount), however
    // many levels that is (captured: Charizard Lv. 50 → 54 with Inferno offered, 2026-11-29);
    // the client's 0x45 runs every level-up, the stats box (a button) and "X wants to learn
    // Inferno… forget a move?" with its move screen, all inside that command 8. The engine
    // meanwhile has levelled up too and waits for our answer to its `learnmove` request. So
    // the game owns the choice: the host waits until the command was played, reads the
    // clients' Pokémon again (round 2, 3 … of `mons_round`) and tells the engine what the
    // player picked (`learnmove k` = forget slot k, `learnmove 4` = not learned).

    /// The command 8 with the level-ups was played: read the game's moves, answer the engine.
    fn learn_answer(&mut self, snap: &Snapshot) -> Result<()> {
        self.learn_frames = 0;
        if snap.mons[0].is_empty() {
            self.log.push(
                "learnmove: the clients' Pokémon weren't handed in again (an older glue?): not learned"
                    .to_owned(),
            );
            self.learned_view.clear();
        } else {
            self.learned_view = snap.mons[0]
                .iter()
                .filter_map(|m| BattleMon::parse(&m.battle_mon).ok())
                .map(|b| (u32::from(b.id), b.moves.iter().map(|&(id, _)| id).collect()))
                .collect();
        }
        self.remote_learned_view(); // a battle together: the guest's moves too
        let request = self.request("me");
        let choice = self.learn_choice(request.as_ref())?;
        self.choose("me", &choice, false)?;
        self.advance()
    }

    /// The engine's answer to its `learnmove` request, from the game's moves as last read: the
    /// slot that now holds the offered move, else 4 (not learned). Keeps the translator's move
    /// list in step (`04 SubtractPP` names a slot).
    fn learn_choice(&mut self, request: Option<&Value>) -> Result<String> {
        let offer = request.and_then(|r| r.get("can_learn_move"));
        let index = offer
            .and_then(|o| o.get("team_position"))
            .and_then(Value::as_u64)
            .context("a learnmove request without a Pokémon")? as usize;
        let name = offer.and_then(|o| o.get("name")).and_then(Value::as_str).unwrap_or("").to_owned();
        let mv = self.data.lookup.move_id(&name);
        // (a battle together: `me`'s team is the host's, then the guest's: the translator's `ally`)
        let (who, index) = self.remote_learn_target(index);
        let tr = self.tr.as_mut().context("no translator")?;
        let me = tr.players.iter_mut().find(|p| p.ident == who).context("no player me")?;
        let mon = me.mons.get_mut(index).context("learnmove: no such Pokémon")?;
        let game = self.learned_view.iter().find(|(id, _)| *id == mon.ident).map(|v| v.1.clone());
        // Rust note: `Option::filter` keeps the value only when the test holds.
        let slot = game.as_ref().and_then(|moves| moves.iter().position(|&m| m == mv)).filter(|_| mv != 0);
        let choice = match slot {
            Some(k) if mon.moves.get(k) != Some(&mv) => {
                if k < mon.moves.len() {
                    mon.moves[k] = mv;
                } else {
                    mon.moves.push(mv);
                }
                let learned = format!("learnmove {k}");
                self.remote_learned(who, index, k, mv); // the guest's view keeps the same moves
                learned
            }
            _ => "learnmove 4".to_owned(),
        };
        let shown = game.map_or_else(|| "?".to_owned(), |m| format!("{m:?}"));
        self.log.push(format!("learnmove {name}: the game's moves {shown} -> {choice}"));
        Ok(choice)
    }

    // --- the end ---------------------------------------------------------------------------

    /// The end request: the result and our Pokémon as the engine leaves them.
    fn end(&mut self, result: u32) -> Result<()> {
        if self.remote.is_some() {
            return self.remote_end(result);
        }
        let names = &self.data.names;
        let after: Vec<MonAfter> = self.battle.as_mut().context("no battle")?.party_after("me", names)?;
        let tr = self.tr.as_ref().context("no translator")?;
        let me = tr.player("me").context("no player me")?;
        let rewards = tr.rewards.as_ref();
        let mut mons = Vec::new();
        let mut notes = Vec::new();
        for a in &after {
            let (Some(mon), Some(start)) = (me.mons.get(a.slot), self.ours.get(a.slot)) else { continue };
            if start.egg {
                continue; // (untouched: nothing of it is written back)
            }
            let pp = a.end_pp(&start.moves);
            // the held item: what it holds at the end; an item taken by a foe's move (Knock Off,
            // Thief) comes back after the battle in Gen 5, a used-up one doesn't
            let item = match a.item {
                Some(item) => item,
                None if self.items_used.contains(&mon.ident) => 0,
                None => a.item_at_start.unwrap_or(start.item),
            };
            // the EXP the game got (the level cap's way), battler's without rewards
            let exp = rewards.and_then(|r| r.mon(mon.ident)).map_or(a.experience, |e| e.exp);
            // a synced Pokémon's HP on its real scale (host/sync.rs)
            let (hp, synced) = self.sync_end_hp(mon.ident, a.hp);
            notes.extend(synced);
            mons.push(EndMon {
                id: mon.ident as u8,
                flags: END_MON_HP | END_MON_EXP | END_MON_PP | END_MON_ITEM | END_MON_FORM,
                hp,
                exp,
                item,
                pp,
                form: start.form,
            });
        }
        // the run's Second Wind: after a won battle, ours still standing heal a little
        let won = matches!(result, RESULT_WON | RESULT_CAUGHT);
        if let Some(note) = runs::second_wind(&self.run_roll, won, &mut mons, me) {
            self.log.push(note);
        }
        let (mut flags, mut caught_pos) = (END_COPY_CLIENTS, 6);
        let mut end_rewards = Vec::new();
        if let Some(r) = rewards {
            flags |= END_REWARDS;
            for e in &r.mons {
                let evs = e.evs.map(|v| v.min(255) as u8);
                end_rewards.push(EndReward {
                    id: e.ident as u8,
                    flags: REWARD_EVS | REWARD_BANK,
                    evs,
                    banked: e.banked,
                });
                if e.banked > 0 {
                    notes.push(format!(
                        "Pokémon {}: {} EXP banked past the level cap {}",
                        e.ident, e.banked, r.cap
                    ));
                }
            }
            if r.money_doubled() {
                flags |= END_MONEY_DOUBLE;
                notes
                    .push("an Amulet Coin / Luck Incense took the field: the prize money doubles".to_owned());
            }
        }
        self.log.extend(notes);
        if !self.caught.is_empty() {
            // the game builds each caught Pokémon from the server's copy of the foe's (the
            // clients' copied over it: status, PP), with the engine's HP
            mons.extend(self.caught_mons(&self.caught.clone()));
            let (pos, caught_flags) = caught_end(result, &self.caught);
            (caught_pos, flags) = (pos, flags | caught_flags);
        }
        let words = ["lost", "won", "a draw", "fled", "the foe fled", "caught"];
        self.log.push(format!("the end: {} (result {result})", words.get(result as usize).unwrap_or(&"?")));
        self.outbox.push_back((
            Request::End { result, flags, caught_pos, mons, rewards: end_rewards },
            Purpose::End,
        ));
        Ok(())
    }
}

/// The end request's (`caughtPos`, flags) for these catches, in the order they were caught: the
/// first's place in the foe's party in bits 0–7 (BtlSetup +0xAC: the game's own catch), each
/// other's as bit 8 + its place (relay version 8: BtlSetup +0xAE, stored after the first by the
/// game's return); flags `END_CAUGHT`, and `END_CAUGHT_MORE` with more than one. None caught:
/// (6, 0), the game's "nothing caught". A battle lost, drawn or run from after a catch: the
/// player keeps it, and the battle still ends as it did: `END_CAUGHT_KEPT`, no first place, every catch a bit.
pub(crate) fn caught_end(result: u32, catches: &[Caught]) -> (u32, u32) {
    let Some((first, rest)) = catches.split_first() else { return (6, 0) };
    if result != RESULT_CAUGHT {
        let places = catches.iter().map(|c| c.member).filter(|&m| m < 6);
        return (places.fold(6, |pos, m| pos | 1 << (CAUGHT_MORE_SHIFT + m)), END_CAUGHT_KEPT);
    }
    let pos = rest
        .iter()
        .map(|c| c.member)
        .filter(|&m| m < 6 && m != first.member)
        .fold(first.member, |pos, m| pos | 1 << (CAUGHT_MORE_SHIFT + m));
    let flags = if rest.is_empty() { END_CAUGHT } else { END_CAUGHT | END_CAUGHT_MORE };
    (pos, flags)
}

/// Frames the host waits for the clients' Pokémon after a level-up's move screens.
const LEARN_FRAMES: u32 = 3;

impl Host<'_> {
    /// The end values of these catches. One whose values can't be read is still a catch (the end
    /// names its place, the game stores its own copy): it only goes without them.
    fn caught_mons(&mut self, catches: &[Caught]) -> Vec<EndMon> {
        let mut mons = Vec::new();
        for &c in catches {
            match self.caught_mon(c) {
                Ok(m) => mons.push(m),
                Err(e) => self.log.push(format!("caught {}: stored without its end values: {e:#}", c.ident)),
            }
        }
        mons
    }

    /// The end values of a caught Pokémon: its HP as the engine leaves it.
    fn caught_mon(&mut self, c: Caught) -> Result<EndMon> {
        let tr = self.tr.as_ref().context("no translator")?;
        let player = tr.players.get(c.player).context("no such player")?;
        let (ident, tracked) = (player.ident.clone(), player.mons.get(c.mon).map_or(0, |m| m.hp));
        let names = &self.data.names;
        let after = self.battle.as_mut().context("no battle")?.party_after(&ident, names).unwrap_or_default();
        let a = after.iter().find(|a| a.slot == c.mon);
        let hp = a.map_or(tracked as u16, |a| a.hp);
        let hand_set = self.wild_sets.is_hand_set(c.ident);
        if !hand_set && !self.wild_sets.is_taught(c.ident) {
            return Ok(EndMon { id: c.ident as u8, flags: END_MON_HP, hp, ..Default::default() });
        }
        // a dungeon's patch Pokémon with a hand set, or one Mew taught a move: its moves (in the party
        // data since the first wait) into the server's BattleMon, the engine's PP, and a hand set's
        // item as it ends with it
        let mut pp = [0u8; 4];
        for (k, v) in a.map_or_default(|a| a.pp.as_slice()).iter().take(4).enumerate() {
            pp[k] = *v;
        }
        let item = a.and_then(|a| a.item).unwrap_or(0);
        self.log.push(format!(
            "caught {}: its {} kept (moves from its party data, PP {pp:?}, item {item})",
            c.ident,
            if hand_set { "hand set" } else { "taught move" }
        ));
        let item_flag = if hand_set { END_MON_ITEM } else { 0 };
        Ok(EndMon {
            id: c.ident as u8,
            flags: END_MON_HP | END_MON_PP | item_flag | END_MON_MOVES,
            hp,
            item,
            pp,
            ..Default::default()
        })
    }
}

/// One Pokémon read from a client: the plain numbers (for the engine) and the translator's view.
#[derive(Clone)]
struct Read {
    party: PartyMon,
    mon: Mon,
    /// The Pokémon's PID (its party data's first word; `None` when that couldn't be read).
    pid: Option<u32>,
    /// The party data's first 8 bytes as they came (PID, flags, checksum: a note when it can't
    /// be read).
    raw_head: Vec<u8>,
}

/// The engine's team slot of a player's Pokémon number `local` (`map` empty: the same).
fn team_slot(map: &[usize], local: usize) -> usize {
    map.get(local).copied().unwrap_or(local)
}

/// An answer's actions: 4 bytes (u32) each.
fn actions(data: &[u8]) -> Vec<u32> {
    data.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// The places (0-based) a switch request names.
fn needs_switch(request: &Value) -> Vec<u32> {
    request
        .get("needs_switch")
        .and_then(Value::as_array)
        .map_or_default(|a| a.iter().filter_map(Value::as_u64).map(|v| v as u32).collect())
}

/// The engine's number for a foe an item aims at (a Poké Ball): its side position, 1-based, from
/// the game's battle position `pos`. A position that isn't a foe's on the field (0: not chosen)
/// = the first foe on the field (the lone foe of a single), else 1.
fn foe_number(tr: &Translator, me: &Player, pos: u32) -> i64 {
    // (a player's `active` is keyed by the engine's side position, 1-based: base + place + 1)
    if let Some((p, place)) = at_position(tr, pos) {
        let them = &tr.players[p];
        let key = them.base + place as u32 + 1;
        if them.side != me.side && them.active.contains_key(&key) {
            return i64::from(key);
        }
    }
    tr.players
        .iter()
        .filter(|p| p.side != me.side)
        .find_map(|p| p.active.keys().next().copied())
        .map_or(1, i64::from)
}

/// Who stands at a battle position: (player index, place 0-based).
fn at_position(tr: &Translator, pos: u32) -> Option<(usize, usize)> {
    tr.players
        .iter()
        .enumerate()
        .find_map(|(pi, p)| p.positions.iter().position(|&q| q == pos).map(|k| (pi, k)))
}

/// Tests only: a forced affix set for party slot `k` from the environment variable `var`
/// ("gifted:dialga,cresselia"; sets split by '|' per slot, the last one for the rest; "none" =
/// plain; "@<file>" = read the value from that file now). `None` = the variable isn't set (or
/// its set doesn't parse).
fn forced_test_set(var: &str, k: usize, names: &Names) -> Option<duo_engine::affixes::Affixes> {
    use duo_engine::affixes;
    // the player build has no test switches (a forced Legendary set would be a cheat)
    if cfg!(feature = "release") {
        return None;
    }
    let v = std::env::var(var).ok()?;
    let v = match v.strip_prefix('@') {
        Some(path) => std::fs::read_to_string(path).ok()?.trim().to_owned(),
        None => v,
    };
    let sets: Vec<&str> = v.split('|').collect();
    let one = sets.get(k).or(sets.last())?.trim();
    if one == "none" {
        return Some(affixes::Affixes::default());
    }
    let (rarity, keys) = one.split_once(':')?;
    let keys: Vec<String> = keys.split(',').map(str::to_owned).collect();
    affixes::from_keys(rarity, &keys, names).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caught_end_names_the_first_and_marks_the_others() {
        let c = |member| Caught { player: 1, mon: member as usize, ident: 12 + member, member };
        assert_eq!(caught_end(RESULT_CAUGHT, &[]), (6, 0), "nothing caught");
        assert_eq!(caught_end(RESULT_CAUGHT, &[c(2)]), (2, END_CAUGHT), "one: as the game's own");
        let both = END_CAUGHT | END_CAUGHT_MORE;
        assert_eq!(
            caught_end(RESULT_CAUGHT, &[c(0), c(1)]),
            (1 << 9, both),
            "place 0 first, place 1 as bit 8 + 1"
        );
        assert_eq!(
            caught_end(RESULT_CAUGHT, &[c(1), c(0)]),
            (1 | 1 << 8, both),
            "the order they were caught in"
        );
        assert_eq!(caught_end(RESULT_LOST, &[]), (6, 0), "lost, nothing caught");
        assert_eq!(
            caught_end(RESULT_DRAW, &[c(0), c(2)]),
            (6 | 1 << 8 | 1 << 10, END_CAUGHT_KEPT),
            "a draw after two catches: both kept"
        );
        assert_eq!(
            caught_end(RESULT_LOST, &[c(1)]),
            (6 | 1 << 9, END_CAUGHT_KEPT),
            "lost after a catch: kept"
        );
    }
}
