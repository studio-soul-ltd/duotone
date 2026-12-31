//! # coop-protocol: what the players say to each other
//!
//! Two (or more) players each run their own copy of the game. Every few frames each game sends
//! where its player is (map, tile, facing...), and shows the other players as characters on
//! the map. This crate defines those messages and how they travel over a network connection.
//!
//! ## The wire format: one JSON object per line
//!
//! A TCP connection is just a stream of bytes, with no idea where one message ends and the next
//! begins. We need a *framing* rule. Ours: every message is a single line of JSON ending in `\n`.
//!
//! ```text
//! {"type":"hello","version":1,"name":"Nate"}
//! {"type":"state","player_id":0,"state":{"zone":427,"x":36,"z":716,...}}
//! ```
//!
//! JSON is a little bigger and slower than a packed binary format, but you can read it with your
//! own eyes (e.g. with `nc`), which makes learning and debugging much easier. A player's state is
//! under 200 bytes and we send it about 15 times a second, so size doesn't matter here.
//!
//! Rust note: `//!` comments document the module they're in (this file); `///` comments document
//! the item that follows. `cargo doc --open` turns both into a web page.

// Strict here (2026-12-06): a cast that can drop bits must say so, because a silent
// truncation garbles a message on the wire. (`u8::try_from`, or `#[allow]` with the reason.)
#![warn(clippy::cast_possible_truncation)]

mod follower;
mod outfits;
mod room_word;

pub use follower::{Follower, ACTS, MAX_ACTS, MAX_FOLLOWER_NAME};
pub use outfits::{outfits_from_text, outfits_to_text, Outfit, MAX_OUTFITS, OUTFIT_BYTES};
pub use room_word::{FastForward, RoomWord};

use serde::{Deserialize, Serialize};
use std::io::{self, BufRead, Write};

/// Bumped whenever a message changes shape, so an old client and a new relay refuse each other
/// with a clear reason instead of misreading each other's messages.
/// (2: `moving: bool` became `gait`, so the other game can show running. 3: `chat` messages.
/// 4: `party` messages, for battles together. 5: `battle_ask` / `battle_choice`, so the partner
/// picks their own Pokemon's moves. 6: `battle_start`, so a battle starts on both games. 7: `link`,
/// the battle's own link traffic. 8: `busy`, so a battle together only starts when the other game
/// can join it. 9: `ping`, so a connection that went quiet counts as gone. 10: rooms (`hello`
/// creates or joins one, `welcome` names it), the host's `settings`, `room_closed`. 11:
/// `battle_decline`, so a battle together the other game can't join is called off at once. 12:
/// trainer battles together: `battle_start` carries `foes` (was `wild`), `trainers` and `split`.
/// 13: `state` carries the sender's `time`, so the other game can replay steps smoothly.
/// 14: reconnecting: `welcome` carries a `token`, `hello` may ask to `rejoin` with it, a game
/// leaving on purpose says `bye`, and `peer_left` says whether they may come back (`away`).
/// 15: battles on the Host's battle engine (docs/BATTLE_ENGINE.md "Engine 5"): `engine` (this game
/// can), `engine_battle` (one battle's traffic), `vs_ask` / `vs_answer` (a VS battle), and
/// `battle_start` gains `engine`, `level50` and the kind `versus`.
/// 16: `engine` gains `panel`: the sender's game takes battle panel numbers from the Host's engine
/// in a shared battle (docs/BATTLE_ENGINE.md "Engine 7"). Version 15 games still join: nothing
/// else changed shape, and the host sends panel numbers only to a game that said `panel`.
/// 17: `engine` gains `affixes`: the sender's game takes the Host's affix view (tier words, the
/// affixes shown) and its wild rolls in a shared battle (docs/BATTLE_ENGINE.md "Engine 9"). Version
/// 15 and 16 games still join: the host sends affixes only to a game that said `affixes`.
/// 18: `busy` may carry `dungeon`: which dungeon the sender holds or asks for, so only one of the
/// two players is inside a dungeon at a time (docs/COOP.md "Dungeons: one player at a time"). Older
/// games still join: a `busy` without it reads as "no news", and a game that never said anything
/// about dungeons is judged by the zone it's on.
/// 19: the link battle on the game's own code is gone (unreachable for players since Engine 12):
/// `battle_ask`, `battle_choice` and `link` are no more, and `battle_start` is always a start on
/// the Host's battle engine (no `engine`, no `split`; one `trainer` instead of `trainers`). Older
/// games are refused: their starts no longer read the same.
/// 20: `busy` may carry `learning`: the sender's own Pokemon has a move offer up in a battle
/// together (docs/MOVES_SCREEN.md "Co-op"), so the partner shows "<Name> is choosing a move for
/// <Pokemon>" instead of "Waiting for <Name>...". Version 19 games still join: a `busy` without it
/// reads as "not choosing", and they ignore the field in what they get.)
/// 21: `busy` may carry `lesson`: the sender's player is in one of Duotone's tutorials (the first
/// is Pick four's question and tutorial at the team preview: docs/EMULATOR_BATTLE_UI.md "Pick four
/// team preview"), so the partner, waiting for them, shows "<Name> is learning how picking works..."
/// instead of "Waiting for <Name>...". Version 19 and 20 games still join: a `busy` without it
/// reads as "no lesson", and they ignore the field in what they get.
/// 22: `engine` gains `level_cap` and `level_cap_off`: the sender's level cap now, as its game
/// uses it in battles (docs/COOP.md "The partner's level cap"), so a host knows the guest's cap
/// before a battle together's first command (level sync: each player's Pokemon above their own
/// cap battle at it, docs/PARTY_TIER.md "Built: branch 4"). Sent with `on` and again whenever the
/// cap changes. Version 19-21 games still join: an `engine` without it reads as 0, "not said"
/// (their Pokemon battle at their own levels), and they ignore the fields in what they get.)
/// 23: `run_sync` carries up to three Rolls (`rolls`, `roll_count`; was one `roll`). Version 19-22
/// games still join: no released one of them ever sends `run_sync` or says `runs` (their build
/// switch `dungeon_runs` is off), so nothing a player's game says changed shape.
/// Also 23: `engine` gains `followers`, and those who say it get `follower`: the other player's
/// follower Pokemon ([`Follower`], docs/FOLLOWERS_PLAN.md "Built: co-op"). Version 19-22 games never
/// say it, so they never get one.
/// Also 23, in the same way: `engine` gains `outfits`, and those who say it get `outfits`: what the
/// other player's Pokemon wear ([`Outfit`], docs/DRESS_UP.md "In co-op").
/// 24: no message changed. Pokemon have affix grades since 0.3.0, and an older game leaves a graded
/// affix out of a battle without a word, so both players need 0.3.0 (docs/COOP.md "0.3.0: both
/// players need it"): every older game is refused.
pub const PROTOCOL_VERSION: u32 = 24;

/// The oldest protocol version a game may still join with ([`protocol_compatible`]): a bump that
/// only adds a field old games can leave out (with `#[serde(default)]`) keeps the older version in
/// (16-18 let 15 in, 20-23 let 19 in); one that removes or reshapes a message players' games send
/// moves it up to itself (19), and so does one after which two games would fight different battles
/// (24). Moving it shuts the players of older releases out of the public relay the day that is
/// replaced. Move [`OLDEST_RELEASE`] with it.
pub const OLDEST_PROTOCOL_VERSION: u32 = 24;

/// The first release that speaks [`OLDEST_PROTOCOL_VERSION`], as a player who must update reads it.
pub const OLDEST_RELEASE: &str = "0.3.0";

/// Whether a game speaking protocol `version` may join a relay of this one (its hello).
pub fn protocol_compatible(version: u32) -> bool {
    (OLDEST_PROTOCOL_VERSION..=PROTOCOL_VERSION).contains(&version)
}

/// How a relay's answer to a game newer than itself begins, in every version of the relay so far:
/// the game knows by it what is wrong ([`why_refused`]).
const RELAY_SPEAKS: &str = "this relay speaks protocol";

/// Why a relay of this version turns away a game speaking protocol `version`; `None` = it may join.
/// Every released game shows a relay's reason as it comes, so an older one reads here what to do.
pub fn refusal(version: u32) -> Option<String> {
    if protocol_compatible(version) {
        None
    } else if version < OLDEST_PROTOCOL_VERSION {
        Some(format!("Update Duotone to play together (this relay needs {OLDEST_RELEASE} or newer)"))
    } else {
        Some(format!(
            "{RELAY_SPEAKS} {OLDEST_PROTOCOL_VERSION}-{PROTOCOL_VERSION}, your game speaks {version}"
        ))
    }
}

/// A relay's reason as our game shows it: one that only names protocol versions comes from a relay
/// older than our game, which is said first.
pub fn why_refused(reason: String) -> String {
    if reason.starts_with(RELAY_SPEAKS) {
        format!("This relay is older than your game ({reason})")
    } else {
        reason
    }
}

/// Whether a field where 0 means "not said" is left out of the JSON.
fn not_said(value: &u32) -> bool {
    *value == 0
}

/// The letters a room code is made of: no I, O, 0 or 1, which are easy to mix up.
pub const ROOM_CODE_LETTERS: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// How long a room code is.
pub const ROOM_CODE_LENGTH: usize = 4;

/// How often a game says "still here" ([`Message::Ping`]), whatever else it's doing.
pub const HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(2);

/// How long the relay and the games wait without hearing anything before counting the other end
/// as gone. A connection can die without closing (Wi-Fi drops, a laptop sleeps): the operating
/// system may take minutes to notice, so we don't wait for it.
pub const SILENCE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

/// How long the relay keeps the place of a player whose connection dropped without a `bye` (a
/// phone that went to sleep, Wi-Fi that dropped): their number, and the room itself if they're
/// its host. A game that comes back within this time rejoins with its token
/// ([`RoomRequest::Rejoin`]); after it, they count as gone (and a host's room closes).
pub const RESUME_GRACE: std::time::Duration = std::time::Duration::from_secs(120);

/// The biggest `body` one `engine_battle` message may carry (bytes of JSON text). The engine's
/// biggest piece is one adapter command: 3000 bytes as hex plus a little.
pub const MAX_ENGINE_BODY: usize = 12 * 1024;

/// The longest chat text, in characters; the relay cuts longer ones.
pub const MAX_CHAT: usize = 80;

/// A Pokemon as the game stores it in the party: 220 bytes (encrypted the game's own way; we
/// just carry the bytes). A party has at most 6.
pub const PARTY_POKEMON_BYTES: usize = 220;
pub const MAX_PARTY: usize = 6;

/// The longest line we accept. A peer sending more is either buggy or hostile; without a limit
/// a single endless line would make us buffer memory forever.
pub const MAX_LINE: usize = 16 * 1024;

/// The longest Pokemon name a `learning` carries (characters; the game's own are at most 10). The
/// relay cuts longer ones, as it does chats.
pub const MAX_LEARNING_NAME: usize = 12;

/// A move offer the sender's own Pokemon has up in a battle together (protocol 20; docs/MOVES_SCREEN.md
/// "Co-op"): its player is choosing which move to forget. Sent on every `busy` while it lasts.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Learning {
    /// The Pokemon's national dex number (for logs; the name is what's shown).
    pub species: u16,
    /// Its name as the sender's game shows it (the nickname, else the species' name).
    pub name: String,
}

/// A Duotone tutorial the sender's player is in (protocol 21), sent on every `busy` while it lasts:
/// the partner's game says why it waits. One name per tutorial, so a later one is a new variant.
///
/// serde note: `rename_all = "snake_case"` writes `PickFour` as `"pick_four"`; `#[serde(other)]`
/// reads any name this build doesn't know as [`Lesson::Other`] (a newer game's tutorial), so the
/// whole `busy` still reads instead of being dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lesson {
    /// Pick four's "Played VGC-style battles before?" question and its tutorial.
    PickFour,
    /// A tutorial a newer game has and this one doesn't know (shown as a plain lesson).
    #[serde(other)]
    Other,
}

/// Which dungeon a game holds or asks for (protocol 18; docs/COOP.md "Dungeons: one player at a
/// time"; the rules are in coop/client/src/dungeon.rs). A dungeon is named by its zone (the game's
/// map number); 0 = none.
///
/// Rust note: `#[serde(default)]` on a whole struct fills every field that's missing with that
/// field's default, so a claim with fields left out still reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DungeonClaim {
    /// The dungeon (zone) the sender holds or asks for, 0 = none.
    pub zone: u16,
    /// True while the sender only asks for it (it waits for our answer before going in); false
    /// once it holds it (inside, or standing at its way in after being let in or coming out).
    pub asking: bool,
    /// True while the sender is inside the dungeon (for logs and the debug report only).
    pub inside: bool,
    /// The sender's claim number: +1 each time its `zone` / `asking` changes.
    pub seq: u32,
    /// The last claim number the sender has heard from us: our claim is "seen" by them once this
    /// reaches it.
    pub seen: u32,
}

/// A dungeon run's name across two games (docs/DUNGEON_REVAMP.md "Built: run-coop"): the run's
/// first player's game (its trainer + secret ID) and the run's number there. Whoever joins the run
/// keeps this name beside their own number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunId {
    pub owner: u32,
    pub number: u32,
}

/// One Roll of a run, as the save keeps it: four slots of list << 12 | effect id, 0 = an empty one.
pub type Roll = [u16; 4];
/// The most Rolls a run has (src/mailboxes/IRONRUNS.json).
pub const MAX_ROLLS: usize = 3;
/// A run's Rolls by their number, those drawn.
pub type Rolls = [Option<Roll>; MAX_ROLLS];

/// The run a game has on ([`RunSync`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunOn {
    /// The dungeon's id (src/dungeons.json; not a zone, as in [`DungeonClaim`]).
    pub dungeon: u16,
    pub run: RunId,
    /// The sender joined it (false = it is their own, they are its first player).
    pub joined: bool,
    /// How many Rolls it has in all, drawn or still ahead (0: not said).
    pub roll_count: u8,
    /// Its Rolls so far.
    pub rolls: Rolls,
}

/// What a game says about its dungeon run ([`Message::RunSync`]; the rules are in
/// coop/client/src/run.rs): the one that is on, or none. How one ended is the sender's own business.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RunSync {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<RunOn>,
}

/// Which way a character faces. The numbers are the game's own (`Direction` in swan's
/// field_mmodel.h), so the emulator can copy them straight from RAM.
///
/// Rust note: `#[derive(...)]` asks the compiler to write common code for us:
/// `Debug` (printing with `{:?}`), `Clone`/`Copy` (duplicating the value), `PartialEq`/`Eq`
/// (comparing with `==`), and serde's `Serialize`/`Deserialize` (to and from JSON).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    Up = 0,
    Down = 1,
    Left = 2,
    Right = 3,
}

impl Facing {
    /// The game's number for a direction, or `None` for one we don't know.
    ///
    /// Rust note: `Option<T>` is how Rust says "maybe a value": `Some(value)` or `None`.
    /// There is no `null`, so the compiler makes you handle the "nothing" case.
    pub fn from_game(value: u8) -> Option<Facing> {
        match value {
            0 => Some(Facing::Up),
            1 => Some(Facing::Down),
            2 => Some(Facing::Left),
            3 => Some(Facing::Right),
            _ => None, // `_` matches anything not listed above
        }
    }
}

/// How a player is moving.
///
/// Rust note: `#[repr(u8)]` stores the enum as one byte with exactly these numbers, so it can
/// cross into C as a `uint8_t` (see `Gait::from_game` for the way back).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Gait {
    Standing = 0,
    /// one tile every 16 frames
    Walking = 1,
    /// one tile every 8 frames (holding B)
    Running = 2,
}

impl Gait {
    /// From its number (anything unknown counts as standing).
    pub fn from_game(value: u8) -> Gait {
        match value {
            1 => Gait::Walking,
            2 => Gait::Running,
            _ => Gait::Standing,
        }
    }
}

/// Where a player is and what they look like: everything another game needs to draw them.
///
/// Positions are the game's own units. On grid maps a character stands on tiles: `x` and `z`
/// count tiles across and down the map (`GPos` in swan's FieldActor), and `height` is the
/// world height in fixed point (`WPos.y`, 1.0 = 4096) for stairs and bridges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerState {
    /// The map (zone ID). Players on different maps don't see each other.
    pub zone: u16,
    /// Tile column.
    pub x: u16,
    /// Tile row (the game calls the ground plane x/z; y is up).
    pub z: u16,
    /// World height, fixed point (4096 = one unit).
    pub height: i32,
    pub facing: Facing,
    /// How they're moving right now, so the other game can play the same animation.
    pub gait: Gait,
    /// What to draw: the overworld model number of the player's character (`ModelID` in
    /// swan's FieldActor; e.g. 231 is the boy walking). It changes on a bike or while surfing,
    /// so the other game can draw exactly what this player looks like.
    pub model: u16,
}

/// What kind of battle is starting on both games. More (player vs player) can be added without
/// changing how the start travels.
///
/// Rust note: `#[non_exhaustive]` tells code in *other* crates that more variants may come, so
/// their `match` needs a `_ =>` arm and won't break when we add one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
#[non_exhaustive]
pub enum BattleKind {
    /// Both players together against wild Pokemon.
    WildTag = 0,
    /// Both players together against a lone trainer who spotted one of them.
    TrainerTag = 1,
    /// The two players against each other (a VS battle: only on the battle engine). It carries no
    /// foes: each game's foe is the other player's party.
    Versus = 2,
}

impl BattleKind {
    /// From its number, or `None` for one we don't know.
    pub fn from_game(value: u8) -> Option<BattleKind> {
        match value {
            0 => Some(BattleKind::WildTag),
            1 => Some(BattleKind::TrainerTag),
            2 => Some(BattleKind::Versus),
            _ => None,
        }
    }

    /// The most foe Pokemon a start of this kind carries: two wild Pokemon, or a trainer's
    /// whole team.
    pub fn max_foes(self) -> usize {
        match self {
            BattleKind::WildTag => MAX_WILD,
            BattleKind::TrainerTag => MAX_PARTY,
            BattleKind::Versus => 0,
        }
    }

    /// Whether a start of this kind may carry `foes` Pokemon and this `trainer` (the relay and the
    /// client both check it): 1-2 wild Pokemon and no trainer; a lone trainer (its ID, never 0)
    /// with its whole team; or, for a VS battle, nothing at all.
    pub fn start_ok(self, foes: usize, trainer: u16) -> bool {
        match self {
            BattleKind::WildTag | BattleKind::TrainerTag => {
                (1..=self.max_foes()).contains(&foes) && (trainer != 0) == (self == BattleKind::TrainerTag)
            }
            BattleKind::Versus => foes == 0 && trainer == 0,
        }
    }
}

/// What a game asks for when it connects: a new room (it becomes the host) or the room with
/// this code.
///
/// serde note: `tag = "kind"` writes the variant into a `"kind"` field of its own little object,
/// so the hello reads `"room":{"kind":"create"}` or `"room":{"kind":"join","code":"KQ4M"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RoomRequest {
    Create,
    Join {
        code: String,
    },
    /// Back after the connection dropped: the room's code and the token the relay gave us in
    /// its welcome. We get our old number back (and the host's role, if it was ours).
    Rejoin {
        code: String,
        token: String,
    },
}

/// Whose steps roll the wild encounters while the players walk together.
///
/// Rust note: `#[derive(Default)]` on an enum needs one variant marked `#[default]`; then
/// `Roller::default()` is that one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
#[repr(u8)]
pub enum Roller {
    /// Only the host's game rolls (the partner's steps start nothing while together).
    #[default]
    Host = 0,
    /// Only the partner's game rolls.
    Partner = 1,
    /// Both games roll; the one that finds a Pokemon hosts the battle.
    Either = 2,
}

impl Roller {
    /// From its number (an unknown one counts as `Host`).
    pub fn from_game(value: u8) -> Roller {
        match value {
            1 => Roller::Partner,
            2 => Roller::Either,
            _ => Roller::Host,
        }
    }
}

/// The room's settings. The host decides them; they apply to both games.
///
/// Rust note: deriving `Default` would make every `bool` false; our defaults aren't, so `Default`
/// is written by hand below instead (an `impl` of the trait for our type).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomSettings {
    /// Wild battles are fought together when the two walk together.
    pub wild_together: bool,
    /// Whose steps roll them.
    pub wild_roller: Roller,
    /// Trainer battles are fought together when the two walk together.
    pub trainers_together: bool,
    /// The host's fast forward: the partner's game follows it.
    pub fast_forward: bool,
}

impl Default for RoomSettings {
    fn default() -> Self {
        RoomSettings {
            wild_together: true,
            wild_roller: Roller::Host,
            trainers_together: true,
            fast_forward: false,
        }
    }
}

/// The most wild Pokemon a [`Message::BattleStart`] may carry.
pub const MAX_WILD: usize = 2;

/// Everything that can travel between a game and the relay.
///
/// Rust note: an `enum` here is much more than a list of names: each *variant* can carry its
/// own data, like a small struct. `match` on it later forces us to handle every variant, so
/// adding a new message makes the compiler point at every place that has to deal with it.
///
/// serde note: `tag = "type"` writes the variant's name into a `"type"` field, giving JSON like
/// `{"type":"welcome","player_id":1}`; `rename_all = "snake_case"` turns `PeerJoined` into
/// `"peer_joined"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    /// Game -> relay, first thing after connecting: who we are, and which room.
    Hello { version: u32, name: String, room: RoomRequest },
    /// Relay -> game: you're in, this is your number, the room's code, and whether you're its host
    /// (the one who created it; number 0). `token` is a secret only this game knows: if the
    /// connection drops, it rejoins with it ([`RoomRequest::Rejoin`]) and keeps its place.
    Welcome {
        player_id: u8,
        room: String,
        host: bool,
        #[serde(default)]
        token: String,
    },
    /// Relay -> game: you're not in (wrong version, game full...). The relay then hangs up.
    Rejected { reason: String },
    /// Relay -> game: someone else is here (sent for everyone already there, then for each
    /// newcomer).
    PeerJoined { player_id: u8, name: String },
    /// Relay -> game: someone left. `away` = their connection dropped and their place is kept
    /// for [`RESUME_GRACE`]: they may come back (with a `peer_joined`); false = gone for good.
    PeerLeft {
        player_id: u8,
        #[serde(default)]
        away: bool,
    },
    /// Game -> relay: we're leaving on purpose (don't keep our place). Then the game hangs up.
    Bye,
    /// Both ways. A game sends its own state (its `player_id` is ignored: the relay fills in
    /// the sender's real number before passing it on, so nobody can pretend to be someone else).
    ///
    /// `time` is when the sender's game made it, in milliseconds on the sender's own clock
    /// (counted from when it connected). The receiving game can't compare it with its own clock,
    /// but the *differences* tell it how far apart the steps really were, so it can replay them
    /// at that pace even when the network delivers several at once (Wi-Fi does). The relay
    /// passes it on unchanged.
    State {
        player_id: u8,
        state: PlayerState,
        #[serde(default)]
        time: u32,
    },
    /// Both ways: a short text from one player to the others, like "Nate waves at you!" when
    /// you press A facing your partner. As with `state`, the relay fills in the real sender.
    Chat { player_id: u8, text: String },
    /// Both ways: a player's party, so the other game can put their real Pokemon in a battle
    /// together. Each Pokemon is its 220 bytes as hex text (see `to_hex` / `from_hex`); sent when
    /// the party changes. As with `state`, the relay fills in the real sender.
    Party { player_id: u8, pokemon: Vec<String> },
    /// A battle together (or a VS battle) has started on the sender's game, on its battle engine
    /// (docs/BATTLE_ENGINE.md "Engine 5"): the other game builds a local battle of its own and
    /// joins as the guest. `battle` numbers them (the same start isn't acted on twice); `foes`
    /// holds the Pokemon we fight, each its 220 bytes as hex like a party: the wild ones, or a lone
    /// trainer's whole team as the sender's game made it (`trainer` = its ID; 0 for the others).
    /// A VS battle carries no foes; `level50` = every Pokemon at level 50. As always, the relay
    /// fills in the sender.
    ///
    /// serde note: `#[serde(default)]` lets a field be missing (a wild battle has no trainer):
    /// it's then `Default::default()`, 0 / false.
    BattleStart {
        player_id: u8,
        battle: u32,
        kind: BattleKind,
        foes: Vec<String>,
        #[serde(default)]
        trainer: u16,
        #[serde(default)]
        level50: bool,
        /// Which version of the other player's party the sender's game built this battle with (the
        /// app's print of it, docs/COOP.md "The party a battle together uses"): the other game
        /// joins only while its party is still that one, as the battle's end writes back what
        /// became of it. 0 = not said: a VS battle (nothing is written back), or a
        /// game that doesn't know it.
        #[serde(default, skip_serializing_if = "not_said")]
        guest_party: u32,
    },
    /// Both ways: whether the sender's game can join a battle together right now. `busy` is true
    /// while it's in a battle of its own, a menu, a conversation or anything else that isn't
    /// walking on the map. Sent when it changes and now and then (so a player who joins later
    /// hears it too). As always, the relay fills in the sender.
    ///
    /// `dungeon` (v18): the sender's dungeon claim ([`DungeonClaim`]), on every `busy` a v18 game
    /// sends. A v15-17 game leaves it out (`None`: no news, the last claim heard stands; never
    /// heard one = the zone it's on decides). Old games simply ignore the extra field.
    ///
    /// `learning` (v20): the sender's own Pokemon has a move offer up in a battle together
    /// ([`Learning`]). Left out (`None`) = not choosing; a v19 game never sends it.
    ///
    /// `lesson` (v21): the sender's player is in a tutorial ([`Lesson`]). Left out (`None`) = none;
    /// a v19 / v20 game never sends it.
    ///
    /// serde note: `skip_serializing_if` leaves the field out of the JSON when it's `None`, so a
    /// plain `busy` looks exactly as it did before version 18 (and 20).
    Busy {
        player_id: u8,
        busy: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        dungeon: Option<DungeonClaim>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        learning: Option<Learning>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lesson: Option<Lesson>,
    },
    /// Game -> relay every [`HEARTBEAT`]: "still here". The relay answers each with a ping of its
    /// own (to that game only), so both ends hear something regularly.
    ///
    /// serde note: a variant with no data is written as just its tag: `{"type":"ping"}`.
    Ping,
    /// Host -> relay -> partner: the room's settings (the relay keeps the latest and hands it to
    /// anyone who joins later; a partner's `settings` are ignored).
    Settings { player_id: u8, settings: RoomSettings },
    /// Both ways: our game can't join the battle together number `battle` that the other game
    /// just started (it's in a battle or an encounter of its own), so the other game calls it off
    /// at once instead of waiting for us. As always, the relay fills in the sender.
    BattleDecline { player_id: u8, battle: u32 },
    /// Relay -> game: the room is over (its host left). The relay then hangs up.
    RoomClosed { reason: String },
    /// Both ways (v15): whether the sender's game has battles on the battle engine turned on.
    /// A battle together or a VS battle needs it on both games (else it's refused: Engine 12).
    /// Sent after joining and when it changes. The relay fills in the sender.
    /// `panel` (v16): the sender's game takes battle panel numbers from the Host's engine in a
    /// shared battle (Engine 7); a v15 game leaves it out, which reads as false.
    /// `affixes` (v17): the sender's game takes the Host's affix view and wild rolls (Engine 9);
    /// a v15 / v16 game leaves it out (false).
    /// `level_cap` (v22): the sender's level cap now (1-100, 100 = none), as its game publishes it
    /// (IRONCOOP v12 `levelCap`); 0 = not said (an older ROM, or not known yet).
    /// `level_cap_off`: its new-game setting "level cap off". Sent again when either changes.
    /// `runs`: the sender's game has dungeon runs and reads `run_sync`, so a partner may join its
    /// run; without it, one player per dungeon.
    /// `followers`: the sender's game has follower Pokemon and reads `follower`, in the same way.
    /// `outfits`: the sender's game has dressed Pokemon and reads `outfits`, in the same way.
    ///
    /// Rust note: `#[serde(default)]` fills a field that isn't in the JSON with its type's default
    /// (`false`), so a field added later needs no new version.
    Engine {
        player_id: u8,
        on: bool,
        #[serde(default)]
        panel: bool,
        #[serde(default)]
        affixes: bool,
        #[serde(default)]
        level_cap: u8,
        #[serde(default)]
        level_cap_off: bool,
        #[serde(default)]
        runs: bool,
        #[serde(default)]
        followers: bool,
        #[serde(default)]
        outfits: bool,
    },
    /// Both ways: the sender's dungeon run ([`RunSync`]), sent when it changes and to whoever starts
    /// reading it. **Only for a game that said `runs`** in its `engine`: the sender waits until
    /// somebody in the room has said it. The relay passes it on to the whole room (every game since
    /// protocol 24 knows the message) and fills in the sender.
    RunSync { player_id: u8, run: RunSync },
    /// Both ways: the sender's follower Pokemon as it is now, `None` = in its ball. Sent when that
    /// changes and to whoever starts reading it; **only for a game that said `followers`** in its
    /// `engine`, as with `run_sync`. The relay passes on only what [`Follower::checked`] lets through,
    /// and not more than a game ever needs to say. The relay fills in the sender.
    Follower { player_id: u8, follower: Option<Follower> },
    /// Both ways: what the Pokemon in the sender's party wear now, each entry as hex text
    /// ([`outfits_to_text`]); none = nobody is dressed. Sent when that changes and to whoever starts
    /// reading it; **only for a game that said `outfits`** in its `engine`, as with `run_sync`. The relay
    /// passes on only what [`outfits_from_text`] reads, and not more than a game ever needs to say. The
    /// relay fills in the sender.
    Outfits { player_id: u8, outfits: Vec<String> },
    /// Both ways (v15): one piece of a battle on the Host's battle engine (number `battle`):
    /// the host's requests for the guest's game, the guest's answers. `body` is the engine's own
    /// JSON text (engine/host/src/wire.rs): we pass it on without looking inside, in order, at
    /// most [`MAX_ENGINE_BODY`] bytes. The relay fills in the sender. Battle 0 = a [`RoomWord`].
    EngineBattle { player_id: u8, battle: u32, body: String },
    /// Both ways (v15): "battle me!" (facing the other player + A, or the co-op page). `level50`
    /// = every Pokemon at level 50 (the default), else their own levels.
    VsAsk { player_id: u8, battle: u32, level50: bool },
    /// Both ways (v15): the answer to a `vs_ask` with the same number.
    VsAnswer { player_id: u8, battle: u32, accept: bool },
}

/// Bytes as hex text, two digits a byte ("0aff" for [10, 255]).
///
/// Rust note: `iter().map(...).collect()` is a pipeline: walk the bytes, turn each into a
/// two-character `String` with `format!`, and join them into one `String`. `{:02x}` means
/// "lowercase hex, at least two digits, padded with 0".
pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hex text back to bytes, or `None` if it isn't valid hex (an odd length, or a letter that
/// isn't 0-9 / a-f).
///
/// Rust note: `as_bytes().chunks(2)` walks the text two characters at a time;
/// `u8::from_str_radix(.., 16)` reads a number written in base 16. `collect::<Option<Vec<u8>>>()`
/// is a neat trick: collecting `Option`s gives `Some(all of them)`, or `None` as soon as one is
/// `None`.
pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| std::str::from_utf8(pair).ok().and_then(|s| u8::from_str_radix(s, 16).ok()))
        .collect::<Option<Vec<u8>>>()
}

/// Writes one message as a line of JSON.
///
/// Rust note: `impl Write` means "any type that implements the `Write` trait" (a TCP stream, a
/// file, a `Vec<u8>` in tests...). A *trait* is a set of methods a type promises to have, like
/// an interface in other languages.
///
/// `io::Result<()>` is either `Ok(())` (worked, nothing to return) or `Err(error)`. The `?` after
/// a call means "if this failed, return the error from this function now".
pub fn write_message(writer: &mut impl Write, message: &Message) -> io::Result<()> {
    // serde_json can't fail on our types (no maps with non-string keys etc.), but its function
    // still returns a Result, so we convert its error type into an io::Error for our callers.
    let mut line = serde_json::to_vec(message).map_err(io::Error::other)?;
    line.push(b'\n');
    // One write call for the whole line, so two threads writing to the same stream (behind a
    // lock) never interleave half-messages.
    writer.write_all(&line)?;
    writer.flush()
}

/// Reads the next message. `Ok(None)` means the other side closed the connection cleanly.
///
/// Rust note: `&mut impl BufRead` borrows the reader mutably: we may change it (consume bytes)
/// but we don't own it, so the caller keeps using it afterwards. `BufRead` is a reader with an
/// internal buffer, which is what lets us read "up to the next newline" efficiently.
pub fn read_message(reader: &mut impl BufRead) -> io::Result<Option<Message>> {
    let mut line = Vec::new();
    // `take` puts a ceiling on how much this one read may consume (see MAX_LINE).
    //
    // Rust note: `take` consumes whatever it's called on (it wraps it in a `Take`). We only
    // *borrow* the caller's reader, so we must not give the reader itself away. Instead we give
    // `take` our borrow, `reader` (of type `&mut R`): a mutable reference is itself a reader
    // (the standard library implements `Read` for `&mut R`), and handing over the reference
    // leaves the caller's reader where it is, minus the bytes we read.
    //
    // We write `io::Read::take(reader, ...)` rather than `reader.take(...)` on purpose: with the
    // method syntax the compiler looks through the reference and picks `take` on the reader's
    // own type, which would try to move it out of the borrow (error E0507). Naming the trait
    // function makes `Self` the type of the argument we pass: the reference.
    let read = io::Read::take(reader, MAX_LINE as u64 + 1).read_until(b'\n', &mut line)?;
    if read == 0 {
        return Ok(None); // end of stream: the peer hung up
    }
    if line.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            if read > MAX_LINE { "message too long" } else { "connection closed mid-message" },
        ));
    }
    let message = serde_json::from_slice(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    Ok(Some(message))
}

// Rust note: `#[cfg(test)]` compiles this module only for `cargo test`. Tests are ordinary
// functions marked `#[test]`; a test passes if it returns without panicking.
// --- Local co-op: finding a game on the same Wi-Fi ----------------------------------------------

/// The UDP port games use to find each other on the local network (docs/COOP.md "Local co-op").
/// A hosting game listens here for questions and sends its announcements here.
pub const LAN_PORT: u16 = 7778;

/// The multicast group games also use besides plain broadcast (some routers pass one and not the
/// other). 239.255.0.0/16 is the "organisation-local" block, meant for uses like this one.
pub const LAN_GROUP: std::net::Ipv4Addr = std::net::Ipv4Addr::new(239, 255, 77, 78);

/// What every discovery packet says it's for, so packets from other programs using the port are
/// ignored.
pub const LAN_GAME: &str = "duotone";

/// Bumped when a discovery packet changes shape (separate from [`PROTOCOL_VERSION`], which is
/// about the game's connection to the relay).
pub const LAN_VERSION: u32 = 1;

/// The biggest discovery packet we read; ours are about 200 bytes.
pub const MAX_LAN_PACKET: usize = 1024;

/// One discovery packet: a UDP datagram holding one JSON object (no newline needed: a datagram
/// arrives whole or not at all, so it needs no framing).
///
/// ```text
/// {"type":"query","game":"duotone","lan":1}
/// {"type":"game","game":"duotone","lan":1,"version":14,"id":81985529216486895,
///  "name":"Nate","room":"KQ4M","port":7777,"players":1,"max_players":2}
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LanPacket {
    /// "Is anyone hosting?", from a game looking for one. Hosts answer with a [`LanPacket::Game`]
    /// sent straight back to whoever asked.
    Query { game: String, lan: u32 },
    /// "I'm hosting": sent by a host every second (to everyone) and in answer to a query.
    Game {
        game: String,
        lan: u32,
        /// the host's [`PROTOCOL_VERSION`]: a game speaking another one doesn't join (it's listed,
        /// marked as needing another version)
        version: u32,
        /// a random number per hosting game: the same game heard over two networks (or through
        /// 127.0.0.1) is listed once
        id: u64,
        /// the host player's name
        name: String,
        /// the room code to join with
        room: String,
        /// the relay's TCP port on the host (the address is where the packet came from)
        port: u16,
        players: u8,
        max_players: u8,
    },
}

impl LanPacket {
    /// A query from this version of the game.
    pub fn query() -> LanPacket {
        LanPacket::Query { game: LAN_GAME.into(), lan: LAN_VERSION }
    }

    /// The packet as bytes to send.
    pub fn to_bytes(&self) -> Vec<u8> {
        // Rust note: `expect` is `unwrap` with a message; turning our own enum into JSON can't fail.
        serde_json::to_vec(self).expect("a LanPacket is always valid JSON")
    }

    /// Reads a received datagram. `None` for anything that isn't a discovery packet of ours:
    /// another program's packet, a newer discovery format, or junk.
    pub fn from_bytes(bytes: &[u8]) -> Option<LanPacket> {
        if bytes.len() > MAX_LAN_PACKET {
            return None;
        }
        // Rust note: `.ok()?` turns the `Result` into an `Option` and returns `None` on an error.
        let packet: LanPacket = serde_json::from_slice(bytes).ok()?;
        let (game, lan) = match &packet {
            LanPacket::Query { game, lan } | LanPacket::Game { game, lan, .. } => (game, *lan),
        };
        (game == LAN_GAME && lan == LAN_VERSION).then_some(packet)
    }
}

#[cfg(test)]
mod tests {
    use super::*; // everything from the parent module (this file)
    use std::io::Cursor; // an in-memory reader, standing in for a network connection

    fn sample_state() -> PlayerState {
        PlayerState {
            zone: 427,
            x: 36,
            z: 716,
            height: 4096,
            facing: Facing::Down,
            gait: Gait::Running,
            model: 231,
        }
    }

    #[test]
    fn every_message_survives_a_round_trip() {
        let messages = vec![
            Message::Hello { version: PROTOCOL_VERSION, name: "Nate".into(), room: RoomRequest::Create },
            Message::Hello {
                version: PROTOCOL_VERSION,
                name: "Rosa".into(),
                room: RoomRequest::Join { code: "KQ4M".into() },
            },
            Message::Welcome { player_id: 1, room: "KQ4M".into(), host: false, token: "5f0e".into() },
            Message::Hello {
                version: PROTOCOL_VERSION,
                name: "Rosa".into(),
                room: RoomRequest::Rejoin { code: "KQ4M".into(), token: "5f0e".into() },
            },
            Message::Bye,
            Message::Settings {
                player_id: 0,
                settings: RoomSettings { wild_roller: Roller::Either, ..RoomSettings::default() },
            },
            Message::RoomClosed { reason: "the host left".into() },
            Message::BattleDecline { player_id: 1, battle: 4 },
            Message::Rejected { reason: "full".into() },
            Message::PeerJoined { player_id: 2, name: "Rosa".into() },
            Message::PeerLeft { player_id: 2, away: true },
            Message::State { player_id: 1, state: sample_state(), time: 123_456 },
            Message::Chat { player_id: 1, text: "Nate waves at you!".into() },
            Message::Party { player_id: 1, pokemon: vec![to_hex(&[0u8; PARTY_POKEMON_BYTES])] },
            Message::BattleStart {
                player_id: 0,
                battle: 3,
                kind: BattleKind::WildTag,
                foes: vec![to_hex(&[5u8; PARTY_POKEMON_BYTES])],
                trainer: 0,
                level50: false,
                guest_party: 0,
            },
            Message::BattleStart {
                player_id: 1,
                battle: 4,
                kind: BattleKind::TrainerTag,
                foes: vec![to_hex(&[1u8; PARTY_POKEMON_BYTES]), to_hex(&[2u8; PARTY_POKEMON_BYTES])],
                trainer: 171,
                level50: false,
                guest_party: 0xDEAD_BEEF,
            },
            Message::BattleStart {
                player_id: 0,
                battle: 5,
                kind: BattleKind::Versus,
                foes: vec![],
                trainer: 0,
                level50: true,
                guest_party: 0,
            },
            Message::Engine {
                player_id: 1,
                on: true,
                panel: true,
                affixes: true,
                level_cap: 17,
                level_cap_off: false,
                runs: true,
                followers: true,
                outfits: true,
            },
            Message::Outfits { player_id: 1, outfits: outfits_to_text(&[[0xAB; OUTFIT_BYTES]]) },
            Message::Follower { player_id: 1, follower: None },
            Message::Follower {
                player_id: 0,
                follower: Some(Follower {
                    species: 25,
                    form: 1,
                    sex: 1,
                    name: "Sparky".into(),
                    personality: 4,
                    moments: 0x8001,
                    zone: 427,
                    away: true,
                    list: 255,
                    acts: vec![2, 10, 6, 6],
                    x: 36,
                    z: 716,
                    height: -4096,
                }),
            },
            Message::RunSync { player_id: 1, run: RunSync::default() },
            Message::RunSync {
                player_id: 0,
                run: RunSync {
                    on: Some(RunOn {
                        dungeon: 1,
                        run: RunId { owner: 0xDEAD_BEEF, number: 7 },
                        joined: true,
                        roll_count: 2,
                        rolls: [Some([0x1002, 0x2003, 0x3001, 0]), None, None],
                    }),
                },
            },
            Message::EngineBattle {
                player_id: 0,
                battle: 5,
                body: "{\"type\":\"resume\",\"next\":3}".into(),
            },
            Message::VsAsk { player_id: 1, battle: 6, level50: true },
            Message::VsAnswer { player_id: 0, battle: 6, accept: false },
            Message::Busy { player_id: 1, busy: true, dungeon: None, learning: None, lesson: None },
            Message::Busy {
                player_id: 0,
                busy: false,
                dungeon: Some(DungeonClaim { zone: 220, asking: true, inside: false, seq: 3, seen: 2 }),
                learning: None,
                lesson: None,
            },
            Message::Busy {
                player_id: 1,
                busy: true,
                dungeon: None,
                learning: Some(Learning { species: 499, name: "Pignite".into() }),
                lesson: None,
            },
            Message::Busy {
                player_id: 0,
                busy: true,
                dungeon: None,
                learning: None,
                lesson: Some(Lesson::PickFour),
            },
            Message::Ping,
        ];
        let mut wire = Vec::new(); // Vec<u8> implements Write: it collects the bytes
        for m in &messages {
            write_message(&mut wire, m).unwrap();
        }
        let mut reader = Cursor::new(wire);
        for expected in &messages {
            // `unwrap()` takes the value out of an Ok/Some, and panics (fails the test) otherwise
            let got = read_message(&mut reader).unwrap().unwrap();
            assert_eq!(&got, expected);
        }
        assert!(read_message(&mut reader).unwrap().is_none(), "nothing left after the last line");
    }

    #[test]
    fn the_json_is_readable() {
        let mut wire = Vec::new();
        write_message(
            &mut wire,
            &Message::Welcome { player_id: 3, room: "KQ4M".into(), host: false, token: "5f0e".into() },
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(wire).unwrap(),
            "{\"type\":\"welcome\",\"player_id\":3,\"room\":\"KQ4M\",\"host\":false,\"token\":\"5f0e\"}\n"
        );
    }

    #[test]
    fn a_battle_start_without_the_partys_version_reads_as_not_said() {
        let start = |guest_party| Message::BattleStart {
            player_id: 0,
            battle: 3,
            kind: BattleKind::Versus,
            foes: vec![],
            trainer: 0,
            level50: true,
            guest_party,
        };
        // 0 is written as no field at all, and read back from none
        let old = r#"{"type":"battle_start","player_id":0,"battle":3,"kind":"versus","foes":[],"trainer":0,"level50":true}"#;
        assert_eq!(serde_json::from_str::<Message>(old).unwrap(), start(0));
        assert_eq!(serde_json::to_string(&start(0)).unwrap(), old);
        assert!(serde_json::to_string(&start(7)).unwrap().contains(r#""guest_party":7"#));
    }

    #[test]
    fn busy_without_a_dungeon_looks_as_before_version_18() {
        // a plain busy is written exactly as v8-17 wrote it, and an old game's busy reads as "no news"
        let mut wire = Vec::new();
        write_message(
            &mut wire,
            &Message::Busy { player_id: 1, busy: true, dungeon: None, learning: None, lesson: None },
        )
        .unwrap();
        assert_eq!(String::from_utf8(wire).unwrap(), "{\"type\":\"busy\",\"player_id\":1,\"busy\":true}\n");
        let old =
            read_message(&mut Cursor::new(b"{\"type\":\"busy\",\"player_id\":2,\"busy\":false}\n".to_vec()))
                .unwrap();
        assert_eq!(
            old,
            Some(Message::Busy { player_id: 2, busy: false, dungeon: None, learning: None, lesson: None })
        );
        // a claim with fields left out still reads (the rest default)
        let part = read_message(&mut Cursor::new(
            b"{\"type\":\"busy\",\"player_id\":2,\"busy\":false,\"dungeon\":{\"zone\":220}}\n".to_vec(),
        ))
        .unwrap();
        assert_eq!(
            part,
            Some(Message::Busy {
                player_id: 2,
                busy: false,
                dungeon: Some(DungeonClaim { zone: 220, ..Default::default() }),
                learning: None,
                lesson: None,
            })
        );
    }

    #[test]
    fn busy_without_a_move_offer_looks_as_before_version_20() {
        // not choosing: the very bytes a v19 game writes (and a v19 busy reads as "not choosing")
        let claim = DungeonClaim { zone: 220, asking: false, inside: true, seq: 1, seen: 0 };
        let mut wire = Vec::new();
        write_message(
            &mut wire,
            &Message::Busy { player_id: 1, busy: true, dungeon: Some(claim), learning: None, lesson: None },
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(wire).unwrap(),
            "{\"type\":\"busy\",\"player_id\":1,\"busy\":true,\"dungeon\":{\"zone\":220,\"asking\":false,\"inside\":true,\"seq\":1,\"seen\":0}}\n"
        );
        // choosing: the field written, and read back
        let choosing = Message::Busy {
            player_id: 0,
            busy: true,
            dungeon: None,
            learning: Some(Learning { species: 498, name: "Tepig".into() }),
            lesson: None,
        };
        let mut wire = Vec::new();
        write_message(&mut wire, &choosing).unwrap();
        assert_eq!(
            String::from_utf8(wire.clone()).unwrap(),
            "{\"type\":\"busy\",\"player_id\":0,\"busy\":true,\"learning\":{\"species\":498,\"name\":\"Tepig\"}}\n"
        );
        assert_eq!(read_message(&mut Cursor::new(wire)).unwrap(), Some(choosing));
    }

    #[test]
    fn busy_without_a_lesson_looks_as_before_version_21() {
        // no lesson: the very bytes a v20 game writes
        let mut wire = Vec::new();
        write_message(
            &mut wire,
            &Message::Busy { player_id: 1, busy: true, dungeon: None, learning: None, lesson: None },
        )
        .unwrap();
        assert_eq!(String::from_utf8(wire).unwrap(), "{\"type\":\"busy\",\"player_id\":1,\"busy\":true}\n");
        // Pick four's tutorial: the field written as its name, and read back
        let teaching = Message::Busy {
            player_id: 0,
            busy: true,
            dungeon: None,
            learning: None,
            lesson: Some(Lesson::PickFour),
        };
        let mut wire = Vec::new();
        write_message(&mut wire, &teaching).unwrap();
        assert_eq!(
            String::from_utf8(wire.clone()).unwrap(),
            "{\"type\":\"busy\",\"player_id\":0,\"busy\":true,\"lesson\":\"pick_four\"}\n"
        );
        assert_eq!(read_message(&mut Cursor::new(wire)).unwrap(), Some(teaching));
        // a newer game's tutorial this build doesn't know still reads (as Other), busy and all
        let newer = read_message(&mut Cursor::new(
            b"{\"type\":\"busy\",\"player_id\":2,\"busy\":true,\"lesson\":\"crates\"}\n".to_vec(),
        ))
        .unwrap();
        assert_eq!(
            newer,
            Some(Message::Busy {
                player_id: 2,
                busy: true,
                dungeon: None,
                learning: None,
                lesson: Some(Lesson::Other)
            })
        );
    }

    #[test]
    fn a_run_reads_whatever_an_other_version_says() {
        // an engine message from before the runs: it doesn't read `run_sync`
        let old = read_message(&mut Cursor::new(
            b"{\"type\":\"engine\",\"player_id\":1,\"on\":true,\"panel\":true,\"level_cap\":17}\n".to_vec(),
        ))
        .unwrap();
        assert!(matches!(
            old,
            Some(Message::Engine { runs: false, followers: false, outfits: false, level_cap: 17, .. })
        ));
        // what a newer game adds is passed over
        let newer = read_message(&mut Cursor::new(
            b"{\"type\":\"run_sync\",\"player_id\":1,\"run\":{\"on\":{\"run\":{\"owner\":5,\"number\":2},\"floor\":3},\"cap\":30}}\n"
                .to_vec(),
        ))
        .unwrap();
        let on = RunOn { run: RunId { owner: 5, number: 2 }, ..RunOn::default() };
        assert_eq!(newer, Some(Message::RunSync { player_id: 1, run: RunSync { on: Some(on) } }));
    }

    #[test]
    fn garbage_is_an_error_not_a_crash() {
        let mut reader = Cursor::new(b"this is not json\n".to_vec());
        let err = read_message(&mut reader).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_huge_line_is_refused() {
        let mut huge = vec![b'x'; MAX_LINE + 10];
        huge.push(b'\n');
        let err = read_message(&mut Cursor::new(huge)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn hex_round_trips_and_rejects_nonsense() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(from_hex(&to_hex(&bytes)), Some(bytes));
        assert_eq!(to_hex(&[10, 255]), "0aff");
        assert_eq!(from_hex("abc"), None, "odd length");
        assert_eq!(from_hex("zz"), None, "not hex");
    }

    #[test]
    fn gait_round_trips_through_its_number() {
        for g in [Gait::Standing, Gait::Walking, Gait::Running] {
            assert_eq!(Gait::from_game(g as u8), g);
        }
        assert_eq!(Gait::from_game(7), Gait::Standing);
    }

    #[test]
    fn battle_kinds_use_their_numbers() {
        assert_eq!(BattleKind::from_game(0), Some(BattleKind::WildTag));
        assert_eq!(BattleKind::from_game(1), Some(BattleKind::TrainerTag));
        assert_eq!(BattleKind::from_game(9), None);
        assert_eq!(BattleKind::WildTag as u8, 0);
        assert_eq!(BattleKind::TrainerTag as u8, 1);
    }

    #[test]
    fn battle_starts_carry_what_their_kind_allows() {
        // wild: 1-2 Pokemon, no trainer
        assert!(BattleKind::WildTag.start_ok(2, 0));
        assert!(!BattleKind::WildTag.start_ok(3, 0));
        assert!(!BattleKind::WildTag.start_ok(0, 0));
        assert!(!BattleKind::WildTag.start_ok(1, 171));
        // a lone trainer: its ID and its whole team (up to 6)
        assert!(BattleKind::TrainerTag.start_ok(6, 171));
        assert!(BattleKind::TrainerTag.start_ok(1, 171));
        assert!(!BattleKind::TrainerTag.start_ok(7, 171));
        assert!(!BattleKind::TrainerTag.start_ok(4, 0));
        // a VS battle carries nothing
        assert!(BattleKind::Versus.start_ok(0, 0));
        assert!(!BattleKind::Versus.start_ok(1, 0));
        assert!(!BattleKind::Versus.start_ok(0, 171));
        assert_eq!(BattleKind::from_game(2), Some(BattleKind::Versus));
    }

    #[test]
    fn an_older_game_reads_what_to_do_and_a_newer_one_whose_fault_it_is() {
        // every release before 0.3.0 speaks 22 or less; 23 only developers' builds
        for version in [0, 18, 19, 22, 23] {
            assert_eq!(
                refusal(version).as_deref(),
                Some("Update Duotone to play together (this relay needs 0.3.0 or newer)")
            );
        }
        assert_eq!(refusal(PROTOCOL_VERSION), None);
        // a later game on a relay of this version, and this game on a relay of 0.2.x
        assert_eq!(
            why_refused(refusal(25).unwrap()),
            "This relay is older than your game (this relay speaks protocol 24-24, your game speaks 25)"
        );
        // any other reason stays as it is
        assert_eq!(why_refused("there's no room KQ4M".into()), "there's no room KQ4M");
    }

    #[test]
    fn facing_uses_the_games_numbers() {
        assert_eq!(Facing::from_game(2), Some(Facing::Left));
        assert_eq!(Facing::from_game(9), None);
        assert_eq!(Facing::Right as u8, 3);
    }

    #[test]
    fn lan_packets_round_trip_and_strangers_are_ignored() {
        let game = LanPacket::Game {
            game: LAN_GAME.into(),
            lan: LAN_VERSION,
            version: PROTOCOL_VERSION,
            id: 42,
            name: "Nate".into(),
            room: "KQ4M".into(),
            port: 7777,
            players: 1,
            max_players: 2,
        };
        for p in [LanPacket::query(), game] {
            assert_eq!(LanPacket::from_bytes(&p.to_bytes()), Some(p));
        }
        // another program on the port, a future discovery format, junk
        assert_eq!(LanPacket::from_bytes(br#"{"type":"query","game":"other","lan":1}"#), None);
        assert_eq!(LanPacket::from_bytes(br#"{"type":"query","game":"duotone","lan":99}"#), None);
        assert_eq!(LanPacket::from_bytes(b"\xff\x00hello"), None);
        assert_eq!(LanPacket::from_bytes(&vec![b' '; MAX_LAN_PACKET + 1]), None);
    }
}
