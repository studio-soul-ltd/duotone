//! The opening's timeline file (`src/opening/*.json`, format 1; docs/OPENING_SCENE_PLAN.md
//! section 3): a flight over the town with actors, title cards, music and (the prologue) the
//! choice of character. Read it ([`Timeline::load`] / [`Timeline::parse`]), check it
//! ([`Timeline::problems`], [`Timeline::ground_problems`]: [`crate::checks`]) and sample it at any moment
//! ([`Timeline::sample`]): the camera, each actor's place, facing and walk step, each card's
//! opacity, and the music's cues ([`Timeline::music_between`]). [`crate::opening`] draws it.
//!
//! Deterministic: everything is worked out from `t` (and the pick) alone, so the same file gives
//! the same frames, in any order.
//!
//! # The file
//!
//! ```json
//! {
//!   "format": 1,
//!   "kind": "prologue",              // or "opener"
//!   "duration": 24,                  // seconds: the flight's length (then it holds)
//!   "zones": [427, 437], "hide": ["c12_air"], "light": "golden", "sun": [-75, 14],
//!   "wind": 200, "fog": [45, 110], "fov": 36, "people_move": true,
//!   "leave_out": [ { "zone": 427, "id": 2 } ],
//!   "extras": [ { "model": 9, "path": [[38, 741], [58, 741]], "offset": 0 } ],
//!   "scenery": { "backdrop": { "map": 281, "materials": ["C12_yama003"], "centre": [48, 720],
//!                              "radius": 200, "count": 14, "scale": 4 },
//!                "forest": [ { "map": 9, "at": [0, 704], "y": 1 } ] },
//!   "camera": { "ease": "inout", "keys": [ { "t": 0, "eye": [50, 16, 774], "look": [50, 6, 738] } ] },
//!   "actors": [
//!     { "id": "nate", "role": "boy", "model": 231, "at": [50, 732], "facing": "up",
//!       "moves": [ { "t": 3, "do": "walk", "path": [[50, 730]], "run": true },
//!                  { "t": 6, "do": "turn", "facing": "down" },
//!                  { "t": 7, "do": "hop" },
//!                  { "t": 8, "do": "step", "for": 2 } ] }
//!   ],
//!   "cards": [ { "t": 2, "for": 3.5, "fade": 0.6, "kind": "presents" } ],
//!   "music": [ { "t": 0, "seq": "SEQ_BGM_SW_C_12", "fade_in": 1.5 } ],
//!   "fade_out": 1.5,
//!   "choice": { "t": 20, "for": 2.5,
//!               "after": { "boy":  [ { "actor": "nate", "t": 0, "do": "walk", "path": [[50, 731]] } ],
//!                          "girl": [ { "actor": "rosa", "t": 0, "do": "hop" } ] } },
//!   "skip": 20
//! }
//! ```
//!
//! - Places are **tiles** as the editor shows them (x across, z down the map; y up for the
//!   camera); times are seconds from the start. The flight's parts (`zones` … `people_move`,
//!   and `camera` = the keys and their `ease`) mean what they mean in a flythrough plan
//!   ([`crate::plan`]); the camera rests on its last key.
//! - `leave_out`: the zones' own people not in this scene, by zone and id (the events file's
//!   NPC id, as `mapstudio --flythrough PLAN --people` lists them: `person zone 427 id 2 …`).
//!   An id the zone doesn't have is refused ([`Timeline::leave_out_of`]), unless the entry has
//!   `"if_there": true` (somebody a build switch puts in: not every build has them).
//! - `extras`: more people walking paths of tiles there and back, as in a flythrough plan
//!   ([`crate::plan::Extra`]: `model`, `path`, `speed`, `offset`); only models with walking
//!   pictures for every facing, on tiles people can walk ([`crate::opening::Opening::new`]).
//! - `scenery`: far mountains in a ring and forest blocks past the zones' edges, drawn only
//!   in the flight, read from the ROM when the opening is opened ([`crate::scenery`]).
//! - `effects`: what is drawn or done over the map ([`crate::effects::Effects`], one object; every
//!   field optional): `leaves` blowing round the camera with the `wind` ([`crate::leaves`]),
//!   `gusts` (the wind made visible: [`crate::gusts`]), `dust` hanging in the air
//!   ([`crate::dust`]; water dripping from a cave's stalactites is the roof's,
//!   `scenery.roof.drips`: [`crate::drips`]), `unown` streaming round the zones' swarm rings
//!   ([`crate::swarm`]: `size`, `keys` of `t`, `speed`, `spread`), `battlers` (Pokémon as their
//!   battle pictures, a dark shape turning to its colours: [`crate::battle_cards`]), `mist` (the
//!   fog's range over time) and `shakes` ([`crate::camera_fx`]), `float` (the camera flown like
//!   something floating: [`crate::camera_fx::Float`]: `bank` degrees of lean per degree a second
//!   of turning, up to `max_bank`; `bob` tiles of drift; `rock` degrees of rocking), `repaint`
//!   (rows of a material's picture painted over: [`crate::repaint`]), `sway` (materials bending
//!   in the `wind`: [`crate::sway`]), `grass` (tall grass as blades: [`crate::grass`]).
//! - `actors`: `role` = `boy` / `girl` (the app puts "you" and "your partner" there in co-op:
//!   [`Timeline::cast`]), `pokemon` or `extra`. `moves` happen at their `t`, one at a time:
//!   `walk` along tiles from where the actor is (`speed` tiles a second, at most
//!   [`RUN_SPEED`], default the game's pace; `"run": true` = running: default speed
//!   [`RUN_SPEED`], and the sheet's running
//!   pictures when it has them, the heroes' do), `turn` to a facing, `hop` (a small jump in
//!   place), `step` (the walk cycle in place for `for` seconds, as Pokémon play), `fly`
//!   (flapping, it climbs `height` tiles while it flies in a straight line to tile `to` at
//!   `speed` tiles a second, defaults [`FLY_HEIGHT`] and [`FLY_SPEED`]; then it is gone:
//!   nothing may follow a fly, in its own moves or a tail). A circle is
//!   a walk round a loop of tiles (back to where it started). `appear` (seconds, default 0):
//!   the actor isn't there before (not drawn, on no tile), as someone stepping out of a door
//!   appears on its mat in the game; its moves start at or after it. `perch` (tiles, default
//!   0): it stands that high above its tile, on a railing or a roof: its tile needn't be one
//!   people walk on, and it doesn't walk. An actor up on a perch or flying is off the ground:
//!   the crossing checks below leave it out.
//! - **Nobody walks through anybody** ([`crate::crossings`]): no two actors or extras on one
//!   tile at once, through the flight and each pick's tail; no two extras' paths share a tile,
//!   nor does an extra's path share one with an actor from the choice on (the wait has no
//!   end); and ([`crate::opening::Opening::new`], which has the town) no actor or extra walks
//!   onto a town person's home tile or into a wanderer's reach (home ± range).
//! - `cards`: [`crate::cards`] (the words are not in the file).
//! - `music`: a `SEQ_BGM_*` name starts at `t` (fading in over `fade_in`); everything fades out
//!   over `fade_out` before the end. `music_out`: the music fades out sooner, at `t` over `for`
//!   seconds (a hush before a cry). `cries`: a Pokémon's cry at `t` (`species`, the ROM's own).
//! - `choice` (prologue only): from `t` the player picks the boy or the girl actor; the scene
//!   holds until then. Every actor's own moves must be done by the choice's `t`. The pick's
//!   `after` moves (`t` from the pick, from where the flight left each actor) play for `for`
//!   seconds and end the prologue.
//! - `skip`: where Start jumps to (default: the choice; an opener's end).
//!
//! Every object refuses fields it doesn't know (a typo is an error, not a default).

use crate::billboard::facing_on_screen;
use crate::cards::{Card, CardKind};
use crate::crowd::dir_of;
pub use crate::crowd::{RUN_SPEED, WALK_SPEED};
use crate::model::TILE_UNITS;
use crate::people::{Aloft, Figure, Who};
use crate::plan::{Ease, Extra, Key, Plan, Pose};
use serde::Deserialize;
use std::path::Path;

/// The format this code reads.
pub const FORMAT: u32 = 1;

/// How long a hop takes (seconds) and how high it goes (world units).
pub const HOP_TIME: f32 = 0.3;
/// See [`HOP_TIME`].
pub const HOP_HEIGHT: f32 = 6.0;
/// A fly's default climb (tiles) and pace (tiles a second): a bird taking off, quicker than a
/// run ([`RUN_SPEED`] is a figure on the ground's limit, not a bird's).
pub const FLY_HEIGHT: f32 = 9.0;
/// See [`FLY_HEIGHT`].
pub const FLY_SPEED: f32 = 6.0;

/// A building's door opening and shutting again (`doors`: [`crate::door`]): the door nearest
/// `at`, within a tile and a half ([`crate::opening::Opening::build`] refuses one with no door
/// there). It plays its own animations, about a quarter of a second each
/// ([`crate::door::DOOR_FPS`]).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DoorMove {
    /// A tile at the door (the door's own: where the warp is).
    pub at: [f32; 2],
    /// When it starts opening (seconds).
    pub open: f32,
    /// When it starts shutting (none: it stays open).
    #[serde(default)]
    pub close: Option<f32>,
}

impl DoorMove {
    /// The door at `t`: shut (`None`), or which animation at which frame. `open_frames` /
    /// `close_frames`: the animations' lengths.
    pub fn pose(&self, t: f32, open_frames: f32, close_frames: f32) -> Option<(crate::door::Swing, f32)> {
        use crate::door::{Swing, DOOR_FPS};
        if t < self.open {
            return None;
        }
        match self.close {
            Some(c) if t >= c => {
                let f = (t - c) * DOOR_FPS;
                (f < close_frames).then_some((Swing::Close, f))
            }
            _ => Some((Swing::Open, ((t - self.open) * DOOR_FPS).min(open_frames))),
        }
    }
}

/// What a timeline is for.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The new game's prologue: ends with the choice of character.
    Prologue,
    /// The few seconds at every start.
    Opener,
}

impl Kind {
    /// Its name as the file spells it (`prologue`).
    pub fn name(self) -> &'static str {
        match self {
            Kind::Prologue => "prologue",
            Kind::Opener => "opener",
        }
    }
}

/// The `light` that follows the DS clock ([`Timeline::set_hour`], [`crate::daytime`]).
pub const CLOCK: &str = "clock";

/// An actor's part.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Nate, or "you" / your partner in co-op.
    Boy,
    /// Rosa, or "you" / your partner in co-op.
    Girl,
    /// A Pokémon.
    Pokemon,
    /// Anyone else.
    Extra,
}

impl Role {
    /// Its name as the file spells it (`boy`), for messages.
    pub fn name(self) -> &'static str {
        match self {
            Role::Boy => "boy",
            Role::Girl => "girl",
            Role::Pokemon => "pokemon",
            Role::Extra => "extra",
        }
    }
}

/// A facing, as the game numbers them (0 up, 1 down, 2 left, 3 right).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Facing {
    /// North (0).
    Up,
    /// South (1).
    Down,
    /// West (2).
    Left,
    /// East (3).
    Right,
}

impl Facing {
    /// The game's number.
    pub fn number(self) -> u16 {
        match self {
            Facing::Up => 0,
            Facing::Down => 1,
            Facing::Left => 2,
            Facing::Right => 3,
        }
    }

    /// The way it points on the ground (x, z).
    pub fn dir(self) -> (f32, f32) {
        dir_of(self.number())
    }
}

/// What a move does.
///
/// Rust note: `#[serde(tag = "do")]` reads the variant's name from the `"do"` field
/// (`{"do": "walk", "path": …}`), and its other fields from the same object.
/// `deny_unknown_fields` then refuses any field that isn't the variant's (`"sped"`, or a hop
/// with a `"for"`); the `t` (and an after-move's `actor`) are taken by the structs around it
/// first.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum Action {
    /// Walk along these tiles (straight lines between them), from where the actor is.
    Walk {
        /// The tiles, in order.
        path: Vec<[f32; 2]>,
        /// Tiles a second (default [`WALK_SPEED`], or [`RUN_SPEED`] for a run).
        #[serde(default)]
        speed: Option<f32>,
        /// Running (the sheet's running pictures when it has them).
        #[serde(default)]
        run: bool,
    },
    /// Face a new way at once.
    Turn {
        /// The new facing.
        facing: Facing,
    },
    /// A small jump in place. (`{}`: a variant with no fields written as a struct, so that
    /// `deny_unknown_fields` reaches it; a plain `Hop` would let any field through.)
    Hop {},
    /// The walk cycle in place (`"do": "step"`).
    #[serde(rename = "step")]
    StepInPlace {
        /// For how long (seconds).
        #[serde(rename = "for")]
        length: f32,
    },
    /// Fly away: flapping, climb `height` tiles along a straight line to tile `to`; then gone.
    Fly {
        /// Where it flies to (tile; usually far out of the picture).
        to: [f32; 2],
        /// How far it climbs (tiles; default [`FLY_HEIGHT`]).
        #[serde(default)]
        height: Option<f32>,
        /// Tiles a second (default [`FLY_SPEED`]).
        #[serde(default)]
        speed: Option<f32>,
    },
}

impl Action {
    /// A walk's pace in tiles a second ([`walk_pace`]); `None` for a move that isn't a walk.
    pub fn pace(&self) -> Option<f32> {
        match self {
            Action::Walk { speed, run, .. } => Some(walk_pace(*speed, *run)),
            _ => None,
        }
    }
}

/// A walk's pace in tiles a second: its `speed`, else the walking or the running pace.
fn walk_pace(speed: Option<f32>, run: bool) -> f32 {
    speed.unwrap_or(if run { RUN_SPEED } else { WALK_SPEED })
}

/// One of the zones' own people, by zone and its id in the zone's events file.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct NpcRef {
    /// The zone.
    pub zone: u32,
    /// The NPC's id in that zone's events file.
    pub id: u16,
    /// Not every build has this person (a build switch puts them in): none with this id is fine.
    #[serde(default)]
    pub if_there: bool,
}

/// One timed move of an actor.
///
/// Rust note: `#[serde(flatten)]` reads the inner value's fields from this same JSON object
/// (`{"t": 3, "do": "walk", "path": …}`, not `{"t": 3, "action": {…}}`): `Move` takes `t`
/// and hands every other field to [`Action`].
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Move {
    /// When it starts (seconds; in a choice's `after`, from the pick).
    pub t: f32,
    /// What it does.
    #[serde(flatten)]
    pub action: Action,
}

/// One person or Pokémon of the opening.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    /// Its name in the file (moves of a choice's `after` name it).
    pub id: String,
    /// Its part.
    pub role: Role,
    /// Overworld model (Nate walking 231, Rosa 240, Pokémon from 4096 up, not one per
    /// species past Gen 4 (Pidove is 4668; `mapstudio --opening-models` shows them):
    /// docs/OPENING_SCENE_SPIKE.md e).
    pub model: u16,
    /// Where it stands at the start (tile).
    pub at: [f32; 2],
    /// Which way it faces at the start.
    #[serde(default = "facing_down")]
    pub facing: Facing,
    /// When it comes into the scene (seconds; default 0): not drawn before, as someone who
    /// steps out of a door appears on its mat in the game. Its moves start from then on.
    #[serde(default)]
    pub appear: f32,
    /// When it leaves the scene (seconds; none = it stays): not drawn from then on, as someone
    /// who walks in at a door in the game (the flight to Mom: the hero goes home).
    #[serde(default)]
    pub leave: Option<f32>,
    /// How high it stands above its tile (tiles; default 0 = on the ground): on a railing or
    /// a roof. Its tile needn't be walkable, and it doesn't walk.
    #[serde(default)]
    pub perch: f32,
    /// Its moves, in time order.
    #[serde(default)]
    pub moves: Vec<Move>,
}

impl Actor {
    /// In the scene at `t`: it has appeared and not left.
    pub fn here_at(&self, t: f32) -> bool {
        t >= self.appear && self.leave.is_none_or(|l| t < l)
    }
}

fn facing_down() -> Facing {
    Facing::Down
}

/// The camera: keys on a smooth curve.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    /// How time runs along the keys.
    #[serde(default)]
    pub ease: Ease,
    /// The keys (times in seconds from the start).
    pub keys: Vec<Key>,
}

/// The music fading out at `t` over `for` seconds, before the end (a hush before a cry).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MusicOut {
    /// When (seconds).
    pub t: f32,
    /// How long it takes (seconds).
    #[serde(rename = "for")]
    pub length: f32,
}

/// A Pokémon's cry at `t`: the ROM's own (the app plays its wave archive's first wave, as the
/// game's `PVPlay` does).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Cry {
    /// When (seconds).
    pub t: f32,
    /// The species (National Dex number, one with a cry: 1-[`crate::checks::LAST_CRY`]).
    pub species: u16,
}

/// A piece of music starting.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Music {
    /// When (seconds).
    pub t: f32,
    /// The sequence's name in the ROM's sound data (`SEQ_BGM_…`).
    pub seq: String,
    /// Fade-in time (seconds).
    #[serde(default)]
    pub fade_in: f32,
}

/// One move of a choice's tail.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct AfterMove {
    /// Which actor (its `id`).
    pub actor: String,
    /// The move (`t` from the pick).
    #[serde(flatten)]
    pub mv: Move,
}

/// The tails after each pick.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct After {
    /// After picking the boy.
    #[serde(default)]
    pub boy: Vec<AfterMove>,
    /// After picking the girl.
    #[serde(default)]
    pub girl: Vec<AfterMove>,
}

/// The prologue's choice of character.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// When the player may pick (seconds).
    pub t: f32,
    /// How long the tail after the pick lasts (seconds).
    #[serde(rename = "for", default)]
    pub length: f32,
    /// The tail's moves per pick.
    #[serde(default)]
    pub after: After,
}

/// A whole timeline file. Read it with [`Timeline::parse`] / [`Timeline::load`] (they check it
/// and make its flight's [`Plan`] once): the flight's fields are read-only after that.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Timeline {
    /// The file's format ([`FORMAT`]).
    pub format: u32,
    /// Prologue or opener.
    pub kind: Kind,
    /// The flight's length (seconds).
    pub duration: f32,
    /// The zones drawn.
    pub zones: Vec<u32>,
    /// Materials left out (a flythrough plan's `hide`).
    #[serde(default)]
    pub hide: Vec<String>,
    /// The sky ("dawn", "golden", "day", "dusk"), or "clock": the game's part of the day at the
    /// DS clock's hour ([`crate::daytime`]; the day until [`Timeline::set_hour`] says the hour).
    #[serde(default)]
    pub light: Option<String>,
    /// The sun (direction, height), degrees.
    #[serde(default)]
    pub sun: Option<[f32; 2]>,
    /// Where the wind blows, degrees.
    #[serde(default)]
    pub wind: f32,
    /// Fog start / full in tiles.
    #[serde(default)]
    pub fog: Option<[f32; 2]>,
    /// What is drawn or done over the map: leaves, gusts, dust, Unown, battle pictures, mist,
    /// shakes, the floating camera, repainted / swaying materials, grass ([`crate::effects`]).
    #[serde(default)]
    pub effects: crate::effects::Effects,
    /// Doors that open and shut (the Pokémon Center's as someone comes out): [`DoorMove`].
    #[serde(default)]
    pub doors: Vec<DoorMove>,
    /// The season: "spring", "summer", "autumn" or "winter" ([`crate::season`]); none = the
    /// game's ([`Timeline::set_month`]: the app gives the DS clock's month), else spring.
    #[serde(default)]
    pub season: Option<crate::season::Season>,
    /// Field of view in degrees (across the height; across the width in an upright picture).
    #[serde(default)]
    pub fov: Option<f32>,
    /// The town's own people move.
    #[serde(default = "yes")]
    pub people_move: bool,
    /// The zones' own people left out of the scene.
    #[serde(default)]
    pub leave_out: Vec<NpcRef>,
    /// More people walking paths of tiles (a flythrough plan's extras).
    #[serde(default)]
    pub extras: Vec<Extra>,
    /// Mountains and forest drawn only in the flight ([`crate::scenery`]).
    #[serde(default)]
    pub scenery: Option<crate::scenery::Scenery>,
    /// The camera.
    pub camera: Camera,
    /// The actors.
    #[serde(default)]
    pub actors: Vec<Actor>,
    /// The title cards.
    #[serde(default)]
    pub cards: Vec<Card>,
    /// The music.
    #[serde(default)]
    pub music: Vec<Music>,
    /// The music fading out before the end ([`MusicOut`]).
    #[serde(default)]
    pub music_out: Vec<MusicOut>,
    /// Cries ([`Cry`]).
    #[serde(default)]
    pub cries: Vec<Cry>,
    /// Fade-out before the end (seconds).
    #[serde(default)]
    pub fade_out: f32,
    /// The choice (prologue only).
    #[serde(default)]
    pub choice: Option<Choice>,
    /// Where Start jumps to (seconds).
    #[serde(default)]
    pub skip: Option<f32>,
    /// The flight as a flythrough plan, made once by [`Timeline::parse`] ([`Timeline::plan`]).
    ///
    /// Rust note: `#[serde(skip)]` leaves a field out of the file: it starts as its `Default`.
    #[serde(skip)]
    plan: Plan,
    /// The DS clock's hour, once [`Timeline::set_hour`] gave it: a `"clock"` light follows it in
    /// whatever season is drawn ([`Timeline::relight`]).
    #[serde(skip)]
    hour: Option<u32>,
}

fn yes() -> bool {
    true
}

/// The player's pick of character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    /// The boy or the girl.
    pub who: Role,
    /// When it was picked (seconds; no earlier than the choice).
    pub at: f32,
}

/// Where the timeline is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// The flight (cards, actors).
    Playing,
    /// Waiting for the pick.
    Choosing,
    /// The tail after the pick.
    After(Role),
    /// Finished.
    Done,
}

impl Phase {
    /// Its name for the app (`playing`, `choosing`, `after_boy`, `after_girl`, `done`; a pick
    /// is the boy or the girl, but every part has its name, so a new one can't be mislabelled).
    pub fn name(self) -> &'static str {
        match self {
            Phase::Playing => "playing",
            Phase::Choosing => "choosing",
            Phase::After(Role::Boy) => "after_boy",
            Phase::After(Role::Girl) => "after_girl",
            Phase::After(Role::Pokemon) => "after_pokemon",
            Phase::After(Role::Extra) => "after_extra",
            Phase::Done => "done",
        }
    }
}

/// An actor at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ActorAt {
    /// Its place in [`Timeline::actors`].
    pub index: usize,
    /// Its part.
    pub role: Role,
    /// Its facing as the game numbers them, the nearest to `figure.dir` (0 up, 1 down, 2 left,
    /// 3 right).
    pub facing: u16,
    /// Where it is and what it does, as a figure among the town's people
    /// (`id` = [`Who::Actor`]`(index)`).
    pub figure: Figure,
}

/// Everything at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// The time sampled.
    pub t: f32,
    /// Where the timeline is.
    pub phase: Phase,
    /// The camera.
    pub camera: Pose,
    /// Each actor in the scene (not one before its `appear` time).
    pub actors: Vec<ActorAt>,
    /// Each card showing, with its opacity (0..1].
    pub cards: Vec<(CardKind, f32)>,
}

/// A sound cue for the player (the music and the cries).
#[derive(Clone, Debug, PartialEq)]
pub enum Cue {
    /// Start this sequence, fading in over `fade_in` seconds.
    Play {
        /// When.
        t: f32,
        /// The sequence's name.
        seq: String,
        /// Fade-in time.
        fade_in: f32,
    },
    /// Fade everything out over `secs`.
    FadeOut {
        /// When.
        t: f32,
        /// How long.
        secs: f32,
    },
    /// A Pokémon's cry.
    Cry {
        /// When.
        t: f32,
        /// The species.
        species: u16,
    },
}

impl Cue {
    /// When it plays (seconds).
    pub fn t(&self) -> f32 {
        match self {
            Cue::Play { t, .. } | Cue::FadeOut { t, .. } | Cue::Cry { t, .. } => *t,
        }
    }
}

impl Timeline {
    /// Reads and checks a file (the ground isn't checked: that needs the town,
    /// [`Timeline::ground_problems`]).
    pub fn load(path: &Path) -> Result<Timeline, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Timeline::parse(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Reads and checks a file's text, and makes its flight's plan.
    pub fn parse(text: &str) -> Result<Timeline, String> {
        Timeline::read(text).map_err(|p| p.join("; "))
    }

    /// As [`Timeline::parse`], with every problem as its own sentence (the event editor shows
    /// each one next to the thing that's wrong: `mapstudio --check-opening`).
    pub fn read(text: &str) -> Result<Timeline, Vec<String>> {
        let mut t: Timeline = serde_json::from_str(text).map_err(|e| vec![e.to_string()])?;
        let p = t.problems();
        if !p.is_empty() {
            return Err(p);
        }
        t.plan = t.make_plan();
        Ok(t)
    }

    /// Calls `visit` at every tile actor `a` walks over: its own walks, then each pick's tail
    /// from where the flight left it.
    pub(crate) fn walked(&self, a: &Actor, visit: &mut impl FnMut(f32, f32)) {
        walk_lines(a.at, walk_paths(a.moves.iter()), visit);
        if let Some(ch) = &self.choice {
            for role in [Role::Boy, Role::Girl] {
                let tail = ch.tail(role).iter().filter(|m| m.actor == a.id).map(|m| &m.mv);
                walk_lines(a.at_the_choice(), walk_paths(tail), visit);
            }
        }
    }

    /// The flight as a flythrough plan (camera, sky, the town's people) for [`crate::flyover`],
    /// made once when the file was read.
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// The flight's plan from the file's fields. The plan's clock is the timeline's: its ease
    /// runs over the camera keys' span (the first key is at 0, so the duration is the last
    /// key's time; past it the camera rests on the last key).
    fn make_plan(&self) -> Plan {
        let defaults = Plan::default();
        Plan {
            zones: self.zones.clone(),
            duration: self.camera.keys.last().map_or(0.0, |k| k.t).max(1e-3),
            keys: self.camera.keys.clone(),
            ease: self.camera.ease,
            hide: self.hide.clone(),
            // ("clock": the day, until set_hour says the hour)
            light: match self.light.as_deref() {
                Some(CLOCK) => Some(crate::daytime::Daytime::Day.light().into()),
                other => other.map(Into::into),
            },
            sun: self.sun.unwrap_or(defaults.sun),
            wind: self.wind,
            fog: self.fog,
            effects: self.effects.clone(),
            season: self.season.unwrap_or_default(),
            fov: self.fov.unwrap_or(defaults.fov),
            people_move: self.people_move,
            extras: self.extras.clone(),
            scenery: self.scenery.clone(),
            fov_fits_width_when_upright: true,
            ..defaults
        }
    }

    /// Draws it in `season`, whatever the file says (Map Studio's `--season`).
    pub fn set_season(&mut self, season: crate::season::Season) {
        self.plan.season = season;
        self.relight();
    }

    /// Draws it in `month`'s season (1-12, the game's rule: [`crate::season::Season::of_month`])
    /// unless the file names one (the app, with the DS clock's month).
    pub fn set_month(&mut self, month: u32) {
        if self.season.is_none() {
            self.plan.season = crate::season::Season::of_month(month);
            self.relight();
        }
    }

    /// Draws a `"clock"` light in the part of the day the game is in at the DS clock's `hour`
    /// (0-23) in the season drawn (in either order with [`Timeline::set_month`] /
    /// [`Timeline::set_season`]); other lights stay.
    pub fn set_hour(&mut self, hour: u32) {
        self.hour = Some(hour);
        self.relight();
    }

    /// A `"clock"` light's part of the day, from the hour given and the season drawn now (the
    /// one place it is worked out: every setter that changes either calls it).
    fn relight(&mut self) {
        if let (Some(CLOCK), Some(hour)) = (self.light.as_deref(), self.hour) {
            self.plan.light = Some(crate::daytime::Daytime::of(self.plan.season, hour).light().into());
        }
    }

    /// Puts `model` in the part `role` (the app: "you" and "your partner" in co-op, Q8 / Q20).
    pub fn cast(&mut self, role: Role, model: u16) {
        for a in self.actors.iter_mut().filter(|a| a.role == role) {
            a.model = model;
        }
    }

    /// Where Start jumps to.
    pub fn skip_to(&self) -> f32 {
        self.skip.unwrap_or(self.choice.as_ref().map_or(self.duration, |c| c.t))
    }

    /// When it ends: an opener at the end of its flight; a prologue when the pick's tail is
    /// over (`None` before a pick: it waits).
    pub fn end(&self, pick: Option<Pick>) -> Option<f32> {
        match (&self.choice, pick) {
            (None, _) => Some(self.duration),
            (Some(ch), Some(p)) => Some(p.at.max(ch.t) + ch.length),
            (Some(_), None) => None,
        }
    }

    /// Where it is at `t`.
    pub fn phase(&self, t: f32, pick: Option<Pick>) -> Phase {
        if let Some(end) = self.end(pick) {
            if t >= end {
                return Phase::Done;
            }
        }
        match (&self.choice, pick) {
            (Some(ch), Some(p)) if t >= p.at.max(ch.t) => Phase::After(p.who),
            (Some(ch), _) if t >= ch.t => Phase::Choosing,
            _ => Phase::Playing,
        }
    }

    /// Everything at `t`, with the pick if one was made.
    pub fn sample(&self, t: f32, pick: Option<Pick>) -> Sample {
        let actors = self.actors_at(t, pick);
        Sample { t, phase: self.phase(t, pick), camera: self.plan.pose(t), actors, cards: self.cards_at(t) }
    }

    /// Every actor in the scene at `t` (one whose `appear` time hasn't come, or whose `leave`
    /// time has, is left out); no camera: [`crate::crossings`] uses it before the plan is made.
    pub(crate) fn actors_at(&self, t: f32, pick: Option<Pick>) -> Vec<ActorAt> {
        // (one that has flown away is gone: `actor_at` gives `None`)
        let here = self.actors.iter().enumerate().filter(|(_, a)| a.here_at(t));
        here.filter_map(|(i, a)| self.actor_at(i, a, t, pick)).collect()
    }

    /// The cards showing at `t`, each with its opacity (0..1].
    pub fn cards_at(&self, t: f32) -> Vec<(CardKind, f32)> {
        self.cards.iter().map(|c| (c.kind, c.opacity(t))).filter(|&(_, o)| o > 0.0).collect()
    }

    /// The sound cues with times in `from < t <= to` (a cue at 0 counts for `from` < 0), in time
    /// order, the fade-out included once the end is known.
    pub fn music_between(&self, from: f32, to: f32, pick: Option<Pick>) -> Vec<Cue> {
        let inside = |t: f32| from < t && t <= to;
        let plays = self.music.iter().map(|m| Cue::Play { t: m.t, seq: m.seq.clone(), fade_in: m.fade_in });
        let outs = self.music_out.iter().map(|m| Cue::FadeOut { t: m.t, secs: m.length });
        let cries = self.cries.iter().map(|c| Cue::Cry { t: c.t, species: c.species });
        let mut out: Vec<Cue> = plays.chain(outs).chain(cries).filter(|c| inside(c.t())).collect();
        out.sort_by(|a, b| a.t().total_cmp(&b.t()));
        if let Some(end) = self.end(pick) {
            let t = (end - self.fade_out).max(0.0);
            if inside(t) {
                out.push(Cue::FadeOut { t, secs: self.fade_out });
            }
        }
        out
    }

    /// Actor `a` (number `index`) at `t`: its own moves (all done by the choice), then the
    /// pick's tail; `None` once it has flown away.
    fn actor_at(&self, index: usize, a: &Actor, t: f32, pick: Option<Pick>) -> Option<ActorAt> {
        let mut moves: Vec<Move> = a.moves.clone();
        if let (Some(ch), Some(p)) = (&self.choice, pick) {
            let at = p.at.max(ch.t);
            moves.extend(
                ch.tail(p.who)
                    .iter()
                    .filter(|m| m.actor == a.id)
                    .map(|m| Move { t: at + m.mv.t, action: m.mv.action.clone() }),
            );
        }
        let mut s = State { x: a.at[0], z: a.at[1], dir: a.facing.dir(), step: 0, lift: 0.0, run: false };
        // where a fly took off from (its ground is the one the bird is measured from)
        let mut took_off = None;
        for m in &moves {
            if m.t > t {
                break;
            }
            let flying = matches!(m.action, Action::Fly { .. });
            if flying {
                took_off = Some([s.x, s.z]);
            }
            let (next, running) = play(&s, &m.action, t - m.t);
            s = next;
            if running {
                break;
            }
            if flying {
                return None;
            }
            s.step = 0;
            s.lift = 0.0;
            s.run = false;
        }
        let figure = Figure {
            id: Who::Actor(index),
            model: a.model,
            x: s.x,
            z: s.z,
            dir: s.dir,
            step: s.step,
            lift: s.lift,
            // off the ground (on its perch, or flying from where it took off: a perched one
            // never walks), measured from that tile's ground, not the ground below it
            aloft: match took_off {
                Some(from) => Some(Aloft { from, perch: a.perch * TILE_UNITS }),
                None => (a.perch > 0.0).then_some(Aloft { from: [s.x, s.z], perch: a.perch * TILE_UNITS }),
            },
            run: s.run,
        };
        Some(ActorAt { index, role: a.role, facing: facing_on_screen(s.dir, (0.0, -1.0)), figure })
    }
}

impl Choice {
    /// The tail after picking `who` (the girl's for the girl, the boy's otherwise).
    pub fn tail(&self, who: Role) -> &[AfterMove] {
        if who == Role::Girl {
            &self.after.girl
        } else {
            &self.after.boy
        }
    }
}

impl Actor {
    /// Where it stands when its own moves are done (by the choice: [`Timeline::problems`]).
    pub fn at_the_choice(&self) -> [f32; 2] {
        moves_end(self.at, &self.moves).1
    }
}

mod motion;
pub(crate) use motion::{after_move, moves_end, walk_lines};
use motion::{play, walk_paths, State};

// Rust note: `#[path]` takes a module's code from another file: the tests live beside this one.
#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
