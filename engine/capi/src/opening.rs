//! The opening's C API (`duo_opening_*`): the app plays an opening timeline (`src/opening/*.json`,
//! docs/OPENING_SCENE_PLAN.md) over the town read from the ROM bytes it already holds, drawn
//! with Map Studio's own renderer (`mapstudio/crates/flyview`) into whatever framebuffer the app
//! has bound. Nothing made from the ROM is written anywhere; the ROM isn't copied. The app hands
//! over the ROM the emulator runs (the built Duotone.nds, with the project's own map edits):
//! nothing here reads any other ROM.
//!
//! ```c
//! DuoOpeningWho who = {2, 240, 231};                        // you are the girl; your partner Nate
//! DuoOpening* o = duo_opening_load_in(rom, rom_len, json, "…/shaders", &who, month); // a thread
//! while (duo_opening_status(o) == 0) show(duo_opening_progress(o));         // 0-100
//! if (duo_opening_status(o) < 0) log(duo_opening_error(o));
//! // on the thread whose OpenGL context is current (3.3 core / 4.1 core / GLES 3):
//! duo_opening_gl_init(o, get_proc_address, user);
//! every frame: bind the framebuffer; duo_opening_draw(o, t, w, h);
//!              char* s = duo_opening_state(o, t, w, h);   // cards, actors' boxes, music cues
//! the choice is on her: duo_opening_ring(o, 2);            // the floor's ring round her
//! on a tap / A: duo_opening_pick(o, 2, t);                 // the girl
//! the context went away: duo_opening_gl_lost(o); later duo_opening_gl_init on the new one
//! duo_opening_gl_free(o);                                  // context current
//! duo_opening_free(o);
//! ```
//!
//! **Who is who.** A timeline has (at most) one `boy` and one `girl` actor. [`DuoOpeningWho`]
//! says which of the two is "you" and which overworld model each wears: the opener puts the
//! save's character and the co-op partner there (Q8, Q20); the prologue passes `you` = 0 and
//! keeps the file's Nate and Rosa. The state names each actor `you` / `partner`.
//!
//! **Threads.** `duo_opening_load` starts a worker that reads the town, the people's pictures
//! and the shaders, then ends; the rest is called from one thread at a time (the GL ones on the
//! thread whose context is current). The ROM's bytes must stay put until the worker has ended:
//! `duo_opening_status` ≠ 0 says so (it joins the worker before saying it), and
//! `duo_opening_free` stops and joins it.
//!
//! **The JSON** of `duo_opening_state` and `duo_opening_info` is the [`State`] and [`Info`]
//! structs below, written by serde: their fields are the keys (a test pins them).

use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

use flyview::cards::CardKind;
use flyview::gl::shaders::ShaderLibrary;
use flyview::gl::{GlScene, Layer, ShaderSet, Target};
use flyview::glow;
use flyview::opening::Opening;
use flyview::scene::Scene;
use flyview::sprites::RomSprites;
use flyview::timeline::{Cue, Pick, Role, Timeline};
use serde::Serialize;

use super::worker::{DuoGlLoader, RomBytes, Stages, Worker, gl_context, report, size_of};
use super::{arg, set_error, to_c};

/// Which of the timeline's two characters is "you", and the overworld model each wears.
///
/// Rust note: `#[repr(C)]` lays the fields out as C does, so the header's struct of the same
/// fields matches it byte for byte (`DUO_LAYOUT` checks in duo_engine.h).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DuoOpeningWho {
    /// 0 = nobody (the file's cast as it is: the prologue), 1 = you are the boy actor, 2 = the
    /// girl actor (the other one is your partner). A solo timeline (one character only: the
    /// flight to Mom) casts you as its character whichever you name.
    pub you: c_int,
    /// Your overworld model (Nate walking 231, Rosa 240); 0 = the file's.
    pub you_model: u16,
    /// Your partner's model (the co-op partner's look; the other character when alone); 0 =
    /// the file's. Must be 0 for a solo timeline (no partner to wear it).
    pub partner_model: u16,
}

/// An opening as C sees it (opaque).
pub struct DuoOpening {
    /// The town being read, then read (freeing the handle stops the worker and waits).
    worker: Worker<Loaded>,
    /// Its GPU side (after `duo_opening_gl_init`).
    gpu: Option<Gpu>,
    /// The player's pick.
    pick: Option<Pick>,
    /// The time of the last ready `duo_opening_state` (its music cues are the ones after it).
    music_from: Option<f32>,
}

/// What the worker makes.
struct Loaded {
    opening: Opening,
    shaders: ShaderSet,
    /// Which role is "you" (`None`: nobody).
    you: Option<Role>,
    /// `duo_opening_info`'s JSON, made once.
    info: String,
}

/// The GPU side: the app's GL functions and what we uploaded.
struct Gpu {
    gl: glow::Context,
    scene: GlScene,
}

/// [`duo_opening_load_at`] in spring (month 0) at midday, unless the file names a season: the
/// call of apps built before the month (see [`duo_opening_load_in`]).
///
/// # Safety
/// As [`duo_opening_load_at`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_load(
    rom: *const u8,
    len: usize,
    json: *const c_char,
    shader_dir: *const c_char,
    who: *const DuoOpeningWho,
) -> *mut DuoOpening {
    // SAFETY: our caller's promise is the one duo_opening_load_in asks.
    unsafe { duo_opening_load_in(rom, len, json, shader_dir, who, 0) }
}

/// [`duo_opening_load_at`] at midday: the call of apps built before the hour (the pinned fork
/// until it passes one; a fork proof's BASE build links this library too). Delete it, and
/// [`duo_opening_load`], once no pinned app calls them.
///
/// # Safety
/// As [`duo_opening_load_at`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_load_in(
    rom: *const u8,
    len: usize,
    json: *const c_char,
    shader_dir: *const c_char,
    who: *const DuoOpeningWho,
    month: c_int,
) -> *mut DuoOpening {
    // SAFETY: our caller's promise is the one duo_opening_load_at asks.
    unsafe { duo_opening_load_at(rom, len, json, shader_dir, who, month, -1) }
}

/// Starts loading an opening: `json` (a timeline file's text) over the town of the ROM at `rom`
/// (`len` bytes, the whole ROM as the emulator holds it), the shaders from the folder
/// `shader_dir` (the app's `shaders/`: the sky needs `flyover_sky.glsl`; on Android a real
/// folder the app copied out of its assets), cast with `who` (null = nobody: the file's cast),
/// in the season of `month` (the DS clock's, 1-12; anything else = spring) unless the file
/// names one, and with a `"clock"` light in the part of the day the game is in at `hour` (the
/// DS clock's, 0-23; anything else = midday) in that season (flyview's `daytime`: the flight to
/// Mom matches the field it hands over to). The app's one call.
/// The timeline is checked at once (null on a bad file, a bad argument, a `shader_dir` that
/// isn't a folder, or a `who` with no such role: [`super::duo_last_error`]); the town is read
/// on a thread of its own. Free with [`duo_opening_free`].
///
/// # Safety
/// `rom` points at `len` readable bytes that stay valid and unchanged until
/// [`duo_opening_status`] has returned something other than 0 or the opening is freed. `json`
/// and `shader_dir` are null or NUL-terminated strings; `who` is null or points at a
/// `DuoOpeningWho`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_load_at(
    rom: *const u8,
    len: usize,
    json: *const c_char,
    shader_dir: *const c_char,
    who: *const DuoOpeningWho,
    month: c_int,
    hour: c_int,
) -> *mut DuoOpening {
    // SAFETY: passed on from our caller's promise.
    let (Some(json), Some(shader_dir)) =
        (unsafe { arg(json, "json") }, unsafe { arg(shader_dir, "shader_dir") })
    else {
        return ptr::null_mut();
    };
    if rom.is_null() || len == 0 {
        set_error("rom is null or empty");
        return ptr::null_mut();
    }
    let shader_dir = PathBuf::from(shader_dir);
    if !shader_dir.is_dir() {
        set_error(format!("shader_dir {} isn't a folder", shader_dir.display()));
        return ptr::null_mut();
    }
    // SAFETY: null or a `DuoOpeningWho` (the caller's promise); copied out at once.
    let who = unsafe { who.as_ref() }.copied().unwrap_or_default();
    let (timeline, you) = match cast(json, who, month, hour) {
        Ok(cast) => cast,
        Err(e) => {
            set_error(e);
            return ptr::null_mut();
        }
    };
    // SAFETY: `len` readable bytes that stay put until the worker has ended (our caller's
    // promise: until `duo_opening_status` has joined it, or `duo_opening_free` has).
    let bytes = unsafe { RomBytes::new(rom, len) };
    // Rust note: the closure must use `bytes` whole (a `move` closure takes what it names), so
    // that `RomBytes`'s `Send` promise is what moves it to the worker's thread.
    let worker =
        Worker::start("duo-opening", move |stages| load(bytes.bytes(), timeline, you, &shader_dir, stages));
    match worker {
        Ok(worker) => Box::into_raw(Box::new(DuoOpening { worker, gpu: None, pick: None, music_from: None })),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// The timeline read from `json`, in `month`'s season at `hour`, cast with `who`, and which
/// role is "you".
fn cast(
    json: &str,
    who: DuoOpeningWho,
    month: c_int,
    hour: c_int,
) -> Result<(Timeline, Option<Role>), String> {
    let mut timeline = Timeline::parse(json)?;
    // a clock that gives no month or hour (never set, or a bad byte: the RTC's BCD reads up to
    // 39) leaves the file's season, else spring, and midday, rather than no opening at all
    if let Ok(m @ 1..=12) = u32::try_from(month) {
        timeline.set_month(m);
    }
    if let Ok(h @ 0..=23) = u32::try_from(hour) {
        timeline.set_hour(h);
    }
    let you = match who.you {
        0 => return Ok((timeline, None)),
        1 => Role::Boy,
        2 => Role::Girl,
        n => return Err(format!("who.you = {n} (0 nobody, 1 the boy, 2 the girl)")),
    };
    let has = |role| timeline.actors.iter().any(|a| a.role == role);
    let (you, partner) = match (has(Role::Boy), has(Role::Girl)) {
        // both characters (the prologue, the opener): you are the one `who` names
        (true, true) => (you, Some(if you == Role::Boy { Role::Girl } else { Role::Boy })),
        // a solo timeline (the flight to Mom): its one character is you, boy or girl, wearing
        // `you_model`; nobody plays a partner
        (true, false) => (Role::Boy, None),
        (false, true) => (Role::Girl, None),
        (false, false) => return Err("the timeline has no boy or girl actor to cast".into()),
    };
    if partner.is_none() && who.partner_model != 0 {
        return Err("who.partner_model given, but the timeline has no partner to cast".into());
    }
    let parts = [(Some(you), who.you_model), (partner, who.partner_model)];
    for (role, model) in parts {
        // Rust note: `1..` matches any number from 1 up (0 = keep the file's model).
        if let (Some(role), 1..) = (role, model) {
            timeline.cast(role, model);
        }
    }
    Ok((timeline, Some(you)))
}

/// The worker's job: the town, its people's pictures and the shaders. Between the stages it
/// stops if `cancel` is set (the longest stage, reading the town, is the most a free waits).
fn load(
    rom: &[u8],
    timeline: Timeline,
    you: Option<Role>,
    shader_dir: &Path,
    stages: &Stages,
) -> Result<Loaded, String> {
    let rom = ndsfs::Rom::from_bytes(rom).map_err(|e| format!("the ROM: {e}"))?;
    let shaders = timeline.plan().shaders(&ShaderLibrary::open(Some(shader_dir.to_path_buf())))?;
    stages.reached(10)?;
    let scene = Scene::read_plan(&rom, timeline.plan())?;
    stages.reached(60)?;
    let sprites = RomSprites::read(&rom)?;
    stages.reached(70)?;
    let opening = Opening::new(timeline, scene, |model| sprites.frames(model))?;
    let info = serde_json::to_string(&Info::of(&opening, you)).map_err(|e| e.to_string())?;
    Ok(Loaded { opening, shaders, you, info })
}

// ---- the JSON (the contract with the app: a test pins every key) -------------------------------

/// `duo_opening_info`: what was loaded (for logs and tests).
#[derive(Serialize)]
pub struct Info {
    /// `prologue` or `opener`.
    pub kind: &'static str,
    /// The flight's length (seconds).
    pub duration: f32,
    /// Where Start jumps to (seconds).
    pub skip: f32,
    /// When the choice starts (null: an opener).
    pub choice: Option<f32>,
    /// The zones drawn.
    pub zones: Vec<u32>,
    /// Map blocks, and their models' meshes, materials (the buildings are drawn into the blocks'
    /// models) and triangles. The blocks' models only: the timeline's scenery (mountains and
    /// forest, about 17 k triangles in the project's openings, more than the town) is drawn but
    /// not counted here. A `scenery_triangles` key comes later, added beside these (never
    /// changing them) together with the fork's side.
    pub blocks: usize,
    /// See `blocks`.
    pub meshes: usize,
    /// See `blocks`.
    pub materials: usize,
    /// See `blocks`.
    pub triangles: usize,
    /// The town's own people (after `leave_out`), and the timeline's extras.
    pub people: usize,
    /// See `people`.
    pub extras: usize,
    /// Town people whose model has no frames: the app draws them not at all.
    pub people_without_frames: usize,
    /// The actors.
    pub actors: Vec<InfoActor>,
}

/// One actor in [`Info`].
#[derive(Serialize)]
pub struct InfoActor {
    /// Its id in the file.
    pub id: String,
    /// `boy`, `girl`, `pokemon`, `extra`.
    pub role: &'static str,
    /// `you`, `partner` or null.
    pub who: Option<&'static str>,
    /// The overworld model it wears.
    pub model: u16,
    /// Whether that model has frames (else it isn't drawn).
    pub frames: bool,
}

impl Info {
    fn of(o: &Opening, you: Option<Role>) -> Info {
        let models = o.fly.scene.blocks.iter().filter_map(|b| b.model.as_ref());
        let (mut meshes, mut materials, mut triangles) = (0, 0, 0);
        for m in models {
            meshes += m.meshes.len();
            materials += m.materials.len();
            triangles += m.meshes.iter().map(|x| x.indices.len() / 3).sum::<usize>();
        }
        let pictures = &o.fly.crowd.pictures;
        let t = &o.timeline;
        Info {
            kind: t.kind.name(),
            duration: t.duration,
            skip: t.skip_to(),
            choice: t.choice.as_ref().map(|c| c.t),
            zones: t.zones.clone(),
            blocks: o.fly.scene.blocks.len(),
            meshes,
            materials,
            triangles,
            people: o.fly.scene.people.len(),
            extras: t.extras.len(),
            people_without_frames: o
                .fly
                .scene
                .people
                .iter()
                .filter(|p| pictures.sheet(p.model).is_none())
                .count(),
            actors: t
                .actors
                .iter()
                .map(|a| InfoActor {
                    id: a.id.clone(),
                    role: a.role.name(),
                    who: who_name(a.role, you),
                    model: a.model,
                    frames: pictures.sheet(a.model).is_some(),
                })
                .collect(),
        }
    }
}

/// `duo_opening_state`: the moment asked for.
#[derive(Serialize)]
pub struct State<'a> {
    /// The time asked for (seconds).
    pub t: f32,
    /// `playing`, `choosing`, `after_boy`, `after_girl`, `done`.
    pub phase: &'static str,
    /// `boy` / `girl` once picked, else null.
    pub pick: Option<&'static str>,
    /// When it ends (null while a prologue waits for the pick).
    pub end: Option<f32>,
    /// Where Start jumps to.
    pub skip: f32,
    /// The flight's length.
    pub duration: f32,
    /// The cards showing.
    pub cards: Vec<StateCard>,
    /// The actors on screen.
    pub actors: Vec<StateActor<'a>>,
    /// The music cues since the last ready call.
    pub music: Vec<StateCue<'a>>,
}

/// A card showing, with its words (the only place they are written: flyview's `cards`).
#[derive(Serialize)]
pub struct StateCard {
    /// `presents`, `based_on`, `logo`.
    pub kind: &'static str,
    /// 0..1.
    pub opacity: f32,
    /// The main line.
    pub line: &'static str,
    /// The small line under it (the Game Freak card's not-affiliated line), else null.
    pub small: Option<&'static str>,
}

/// An actor on screen.
#[derive(Serialize)]
pub struct StateActor<'a> {
    /// Its id in the file.
    pub id: &'a str,
    /// `boy`, `girl`, `pokemon`, `extra`.
    pub role: &'static str,
    /// `you`, `partner` or null.
    pub who: Option<&'static str>,
    /// Its box in pixels from the picture's top-left: left, top, width, height.
    pub rect: [f32; 4],
}

/// A sound cue (the music, a cry), told apart by `cue`.
///
/// Rust note: `#[serde(tag = "cue")]` writes the variant's name into a `"cue"` field beside the
/// variant's own fields (`{"cue":"play","t":0,"seq":…}`).
#[derive(Serialize)]
#[serde(tag = "cue", rename_all = "snake_case")]
pub enum StateCue<'a> {
    /// Start a sequence at `t`, fading in over `fade_in` seconds.
    Play {
        /// When.
        t: f32,
        /// The `SEQ_BGM_…` name.
        seq: &'a str,
        /// Fade-in (seconds).
        fade_in: f32,
    },
    /// Fade everything out from `t` over `secs`.
    FadeOut {
        /// When.
        t: f32,
        /// How long.
        secs: f32,
    },
    /// A Pokémon's cry at `t` (the app plays the ROM's own).
    Cry {
        /// When.
        t: f32,
        /// The species.
        species: u16,
    },
}

impl StateCard {
    fn of(kind: CardKind, opacity: f32) -> StateCard {
        let words = kind.words();
        StateCard { kind: kind.name(), opacity, line: words.line, small: words.small }
    }
}

impl<'a> StateCue<'a> {
    fn of(cue: &'a Cue) -> StateCue<'a> {
        match cue {
            Cue::Play { t, seq, fade_in } => StateCue::Play { t: *t, seq, fade_in: *fade_in },
            Cue::FadeOut { t, secs } => StateCue::FadeOut { t: *t, secs: *secs },
            Cue::Cry { t, species } => StateCue::Cry { t: *t, species: *species },
        }
    }
}

/// `"you"`, `"partner"` or null for an actor in `role`.
fn who_name(role: Role, you: Option<Role>) -> Option<&'static str> {
    match (role, you) {
        (Role::Boy | Role::Girl, Some(y)) if y == role => Some("you"),
        (Role::Boy | Role::Girl, Some(_)) => Some("partner"),
        _ => None,
    }
}

// ---- the handle -----------------------------------------------------------------------------

/// Converts the C pointer back to a reference (None for null).
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`], not used by another thread meanwhile.
unsafe fn opening<'a>(o: *mut DuoOpening) -> Option<&'a mut DuoOpening> {
    // SAFETY: the caller's promise.
    unsafe { o.as_mut() }
}

/// How far loading is, 0–100 (-1 for null).
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_progress(o: *const DuoOpening) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { o.as_ref() }.map_or(-1, |o| o.worker.progress())
}

/// 0 still loading, 1 ready, -1 failed (or null). Anything but 0 means the loading thread has
/// ended (it is joined first), so the ROM's bytes may go.
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_status(o: *mut DuoOpening) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { opening(o) }.map_or(-1, |o| o.worker.status())
}

/// Why loading failed (null while loading or after success). Free with
/// [`super::duo_string_free`].
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_error(o: *mut DuoOpening) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { opening(o) }.and_then(|o| o.worker.error()) {
        Some(e) => to_c(e.to_owned()),
        None => ptr::null_mut(),
    }
}

/// What was loaded, as JSON ([`Info`]); null until ready. Free with [`super::duo_string_free`].
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_info(o: *mut DuoOpening) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(l) = (unsafe { opening(o) }).and_then(|o| o.worker.loaded()) else { return ptr::null_mut() };
    to_c(l.info.clone())
}

/// Gets the OpenGL functions through `loader` and uploads the town (its models, once). 0 = done,
/// -1 = not ready, no loader, a GPU side already there (`duo_opening_gl_free` or
/// `duo_opening_gl_lost` first), or an upload failed ([`super::duo_last_error`]).
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`]. An OpenGL context (3.3 core or newer,
/// or GLES 3) is current on this thread, and `loader` returns its functions (or null) for any
/// name; `user` is passed to it as it is.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_gl_init(
    o: *mut DuoOpening,
    loader: DuoGlLoader,
    user: *mut c_void,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(o) = (unsafe { opening(o) }) else { return -1 };
    if o.gpu.is_some() {
        set_error("already set up: duo_opening_gl_free (same context) or duo_opening_gl_lost first");
        return -1;
    }
    let Some(l) = o.worker.loaded() else {
        set_error("the opening isn't loaded");
        return -1;
    };
    // SAFETY: the context is current and `loader` returns its functions (the caller's promise).
    let Some(gl) = (unsafe { gl_context(loader, user) }) else { return -1 };
    let mut scene = GlScene::default();
    scene.upload(&gl, Layer::Models, &l.opening.fly.models());
    let result = report(&mut scene);
    o.gpu = Some(Gpu { gl, scene });
    result
}

/// Draws the moment `t` seconds in (with the pick, if made) into the framebuffer bound now, `w`
/// × `h` pixels (all of it: the viewport is set). 0 = drawn, -1 = not set up, a bad size, or
/// something failed in this call ([`super::duo_last_error`]).
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`]; the context [`duo_opening_gl_init`]
/// was called with is current on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_draw(o: *mut DuoOpening, t: f32, w: c_int, h: c_int) -> c_int {
    // SAFETY: the caller's promise.
    let Some(o) = (unsafe { opening(o) }) else { return -1 };
    let Some((w, h)) = size_of(w, h) else { return -1 };
    let pick = o.pick;
    // Rust note: borrowing `o.worker` and `o.gpu` mutably at once is fine: they are separate fields.
    let (Some(l), Some(gpu)) = (o.worker.loaded(), o.gpu.as_mut()) else {
        set_error("duo_opening_gl_init first");
        return -1;
    };
    // every model's frames were read by `Opening::new`; one without (`Info`'s
    // `people_without_frames`) is left out: the app has no still pictures (Map Studio's cache)
    let (frame, _) = l.opening.frame(t, (w, h), pick, |_, _| None);
    // the people's pictures stay on the GPU (the card layer): only their corners go each frame
    gpu.scene.set_cards(&gpu.gl, &frame.cards);
    gpu.scene.upload(&gpu.gl, Layer::Sprites, &frame.sprites);
    let whole = [0, 0, w as i32, h as i32];
    gpu.scene.draw(
        &gpu.gl,
        &frame.camera,
        &l.shaders,
        &frame.options,
        Target { viewport: whole, scissor: whole },
    );
    report(&mut gpu.scene)
}

/// From the next [`duo_opening_draw`] on, a ring lies on the floor round the boy (`who` 1) or the
/// girl (2), in their colours; 0 = nobody (as it begins). It is part of the scene, so whoever
/// stands in front of it hides it (flyview's `ring`); the app says who the choice is on. 0 = done,
/// -1 = not loaded, or a bad `who`.
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_ring(o: *mut DuoOpening, who: c_int) -> c_int {
    // SAFETY: the caller's promise.
    let Some(o) = (unsafe { opening(o) }) else { return -1 };
    let ring = match who {
        0 => None,
        1 => Some(Role::Boy),
        2 => Some(Role::Girl),
        _ => {
            set_error(format!("who = {who} (0 nobody, 1 the boy, 2 the girl)"));
            return -1;
        }
    };
    let Some(l) = o.worker.loaded() else {
        set_error("the opening isn't loaded");
        return -1;
    };
    l.opening.ring = ring;
    0
}

/// The player picks the boy (`who` 1) or the girl (2) at `t` seconds (the prologue's choice; a
/// pick before the choice counts from its start). 0 = taken, -1 = not loaded, no choice, a pick
/// already made, or a bad `who`.
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_pick(o: *mut DuoOpening, who: c_int, t: f32) -> c_int {
    // SAFETY: the caller's promise.
    let Some(o) = (unsafe { opening(o) }) else { return -1 };
    let role = match who {
        1 => Role::Boy,
        2 => Role::Girl,
        _ => {
            set_error(format!("who = {who} (1 the boy, 2 the girl)"));
            return -1;
        }
    };
    let taken = o.pick.is_some();
    let Some(l) = o.worker.loaded() else {
        set_error("the opening isn't loaded");
        return -1;
    };
    if l.opening.timeline.choice.is_none() || taken {
        set_error("no choice to make (an opener, or already picked)");
        return -1;
    }
    o.pick = Some(Pick { who: role, at: t });
    0
}

/// The moment `t` seconds in, for a picture `w` × `h` pixels, as JSON ([`State`]); null until
/// ready or on a bad size ([`super::duo_last_error`]). The music cues are those since the last
/// call that returned a state (all of them from 0 on the first, or when `t` went back).
/// Free with [`super::duo_string_free`].
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_state(o: *mut DuoOpening, t: f32, w: c_int, h: c_int) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(o) = (unsafe { opening(o) }) else { return ptr::null_mut() };
    let Some(size) = size_of(w, h) else { return ptr::null_mut() };
    let pick = o.pick;
    let from = o.music_from.filter(|&f| f <= t).unwrap_or(-1.0);
    let Some(l) = o.worker.loaded() else { return ptr::null_mut() };
    let tl = &l.opening.timeline;
    let sample = tl.sample(t, pick);
    let cues = tl.music_between(from, t, pick);
    let state = State {
        t,
        phase: sample.phase.name(),
        pick: pick.map(|p| p.who.name()),
        end: tl.end(pick),
        skip: tl.skip_to(),
        duration: tl.duration,
        cards: sample.cards.iter().map(|&(kind, opacity)| StateCard::of(kind, opacity)).collect(),
        actors: l
            .opening
            .on_screen(&sample, size)
            .iter()
            .map(|a| StateActor {
                id: &tl.actors[a.index].id,
                role: a.role.name(),
                who: who_name(a.role, l.you),
                rect: a.rect,
            })
            .collect(),
        music: cues.iter().map(StateCue::of).collect(),
    };
    let json = serde_json::to_string(&state);
    // the cues are handed out only now that the state is ready (one asked for while loading
    // mustn't swallow the cue at 0)
    o.music_from = Some(t);
    match json {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// Frees what [`duo_opening_gl_init`] put on the GPU (null, or nothing there, is ignored).
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`]; the context `duo_opening_gl_init`
/// was called with is current on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_gl_free(o: *mut DuoOpening) {
    // SAFETY: the caller's promise (a live pointer).
    if let Some(mut gpu) = unsafe { opening(o) }.and_then(|o| o.gpu.take()) {
        gpu.scene.destroy(&gpu.gl);
    }
}

/// Forgets the GPU side without any GL call, for a context that has gone away (Android drops it
/// with the surface; Qt may make a new one): its objects went with it. Then
/// [`duo_opening_gl_init`] on the new context. Null is ignored.
///
/// # Safety
/// `o` is null or a live pointer from [`duo_opening_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_gl_lost(o: *mut DuoOpening) {
    // SAFETY: the caller's promise.
    if let Some(o) = unsafe { opening(o) } {
        // the GL names are only numbers: dropping them frees nothing (and must not, here)
        drop(o.gpu.take());
    }
}

/// Frees an opening (null is ignored). If it's still loading, it tells the worker to stop and
/// waits for it: at most the stage it is in (reading the town: about a second on a phone). Call
/// [`duo_opening_gl_free`] first (with the context current): what is still on the GPU then is
/// left there (it goes with the context).
///
/// # Safety
/// `o` is null or came from [`duo_opening_load`] and wasn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_opening_free(o: *mut DuoOpening) {
    if o.is_null() {
        return;
    }
    // SAFETY: it came from Box::into_raw in duo_opening_load and is freed only once. Dropping
    // it drops its worker, which stops the loading thread and waits for it.
    drop(unsafe { Box::from_raw(o) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::CANCELLED;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

    /// A ROM the stages can read: the built one, else `DUOTONE_ROM` (`None`: skipped).
    fn a_rom() -> Option<Vec<u8>> {
        let built = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/Duotone.nds");
        let path = if built.is_file() { built } else { PathBuf::from(std::env::var_os("DUOTONE_ROM")?) };
        std::fs::read(path).ok()
    }

    #[test]
    fn a_cancelled_load_stops_at_its_next_stage() {
        let Some(rom) = a_rom() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let t = Timeline::parse(
            r#"{ "format": 1, "kind": "opener", "duration": 1, "zones": [427],
                 "camera": { "keys": [ { "t": 0, "eye": [0, 9, 9], "look": [0, 0, 0] } ] } }"#,
        )
        .unwrap();
        let (progress, cancel) = (AtomicU8::new(0), AtomicBool::new(true));
        let shaders = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
        match load(&rom, t, None, &shaders, &Stages::of(&progress, &cancel)) {
            Err(e) => assert_eq!(e, CANCELLED),
            Ok(_) => panic!("loaded though cancelled"),
        }
        // it stopped at the first stage, before reading the town
        assert_eq!(progress.load(Ordering::Relaxed), 10);
    }

    #[test]
    fn the_month_picks_the_season_unless_the_file_names_one() {
        use flyview::season::Season;
        let file = |season: &str| {
            format!(
                r#"{{ "format": 1, "kind": "opener", "duration": 1, "zones": [427], {season}
                     "camera": {{ "keys": [ {{ "t": 0, "eye": [0, 9, 9], "look": [0, 0, 0] }} ] }} }}"#
            )
        };
        let season =
            |json: &str, month| cast(json, DuoOpeningWho::default(), month, -1).map(|(t, _)| t.plan().season);
        assert_eq!(season(&file(""), 0), Ok(Season::Spring));
        assert_eq!(season(&file(""), 2), Ok(Season::Summer));
        assert_eq!(season(&file(""), 12), Ok(Season::Winter));
        assert_eq!(season(&file(r#""season": "autumn","#), 12), Ok(Season::Autumn));
        // no month the clock could mean: spring, not a failure
        assert_eq!(season(&file(""), 39), Ok(Season::Spring));
        assert_eq!(season(&file(""), -1), Ok(Season::Spring));
    }

    #[test]
    fn a_solo_timeline_casts_you_as_its_one_character() {
        let file = |actors: &str| {
            format!(
                r#"{{ "format": 1, "kind": "opener", "duration": 1, "zones": [427], "actors": [{actors}],
                     "camera": {{ "keys": [ {{ "t": 0, "eye": [0, 9, 9], "look": [0, 0, 0] }} ] }} }}"#
            )
        };
        let nate = r#"{ "id": "hero", "role": "boy", "model": 231, "at": [38, 710] }"#;
        let rosa = r#"{ "id": "rosa", "role": "girl", "model": 240, "at": [35, 712] }"#;
        let who = |you, you_model, partner_model| DuoOpeningWho { you, you_model, partner_model };
        let models = |t: &Timeline| t.actors.iter().map(|a| (a.role, a.model)).collect::<Vec<_>>();

        // the picked girl plays the solo file's one character, in her look
        let (t, you) = cast(&file(nate), who(2, 240, 0), 0, -1).unwrap();
        assert_eq!(you, Some(Role::Boy));
        assert_eq!(models(&t), [(Role::Boy, 240)]);
        // the picked boy too, in the file's look
        let (t, you) = cast(&file(nate), who(1, 0, 0), 0, -1).unwrap();
        assert_eq!((you, models(&t)), (Some(Role::Boy), vec![(Role::Boy, 231)]));
        // a partner's look with nobody to wear it is refused, with words
        let e = cast(&file(nate), who(1, 0, 231), 0, -1).unwrap_err();
        assert!(e.contains("no partner"), "{e}");
        // no character at all
        let e = cast(&file(""), who(1, 0, 0), 0, -1).unwrap_err();
        assert!(e.contains("no boy or girl"), "{e}");
        // both characters: as before, you are the one named, the other your partner
        let (t, you) = cast(&file(&format!("{nate}, {rosa}")), who(2, 0, 4668), 0, -1).unwrap();
        assert_eq!(you, Some(Role::Girl));
        assert_eq!(models(&t), [(Role::Boy, 4668), (Role::Girl, 240)]);
    }

    #[test]
    fn a_clock_light_follows_the_hour_in_the_season_drawn() {
        let file = |light: &str| {
            format!(
                r#"{{ "format": 1, "kind": "opener", "duration": 1, "zones": [427], "light": "{light}",
                     "camera": {{ "keys": [ {{ "t": 0, "eye": [0, 9, 9], "look": [0, 0, 0] }} ] }} }}"#
            )
        };
        let light = |json: &str, month, hour| {
            cast(json, DuoOpeningWho::default(), month, hour).map(|(t, _)| t.plan().light.clone().unwrap())
        };
        // December is winter: 18:00 is evening, 19:00 night, 6:00 still late night
        assert_eq!(light(&file("clock"), 12, 18).as_deref(), Ok("evening"));
        assert_eq!(light(&file("clock"), 12, 19).as_deref(), Ok("night"));
        assert_eq!(light(&file("clock"), 12, 6).as_deref(), Ok("late_night"));
        // February is summer: 6:00 is morning already
        assert_eq!(light(&file("clock"), 2, 6).as_deref(), Ok("morning"));
        // no hour from the clock: midday
        assert_eq!(light(&file("clock"), 12, -1).as_deref(), Ok("day"));
        assert_eq!(light(&file("clock"), 12, 99).as_deref(), Ok("day"));
        // a named light stays whatever the hour
        assert_eq!(light(&file("golden"), 12, 22).as_deref(), Ok("golden"));
    }
}
