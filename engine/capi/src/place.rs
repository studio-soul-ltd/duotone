//! A place of the game seen by a camera the app moves (`duo_place_*`, docs/EMULATOR_BATTLE_UI.md
//! "The place behind the team preview"): one zone with its people, read from the cart's ROM
//! ([`super::rom_lease`]) and drawn by Map Studio's renderer (flyview's `flyover`) into whatever
//! framebuffer the app has bound. Shaped like `duo_room_*` (src/room.rs). The team preview draws a
//! Leader's Gym with it, behind its window, and for every other trainer the place where the player
//! stands ([`DuoPlaceMeeting`]).
//!
//! ```c
//! uint16_t set[] = {0x2d1};                                 // the story flags that are set now
//! DuoPlaceAsk ask = {126, 0, 12, 1, set, NULL};
//! DuoPlace* p = duo_place_load(cart_lease, &ask, "…/shaders");
//! while (duo_place_status(p) == 0) wait();
//! // on the thread whose OpenGL context is current (3.3 core / 4.1 core / GLES 3):
//! duo_place_gl_init(p, get_proc_address, user);
//! every frame: bind the framebuffer; duo_place_draw(p, &camera, seconds, w, h);
//! a pass of the app's own over it: duo_place_view(p, &view)    // its camera and its depth
//! the context went away: duo_place_gl_lost(p); later duo_place_gl_init on the new one
//! duo_place_gl_free(p);                                     // context current
//! duo_place_free(p);
//! ```
//!
//! **Threads**: as `duo_room_*`: one at a time, the GL calls on the context's own.

use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

use flyview::flyover::Flyover;
use flyview::gl::shaders::ShaderLibrary;
use flyview::gl::{GlCamera, GlScene, Layer, ShaderSet, Target};
use flyview::glow;
use flyview::meeting::{self, Meeting, Subject};
use flyview::plan::{Key, Plan};
use flyview::scene::Scene;
use flyview::season::Season;
use flyview::sprites::RomSprites;

use super::rom_lease::{DuoRomLease, Lease};
use super::worker::{DuoGlLoader, Stages, Worker, gl_context, report, size_of};
use super::{arg, set_error, to_c};

/// Which place, and at what moment of the story.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoPlaceAsk {
    /// The zone.
    pub zone: c_int,
    /// 0 spring, 1 summer, 2 autumn, 3 winter.
    pub season: c_int,
    /// The DS clock's hour, 0-23: outside, the place is in the light of the game's part of the day.
    pub hour: c_int,
    /// How many `flags`.
    pub flag_count: c_int,
    /// The story flags that are set: whoever one of them hides isn't there.
    pub flags: *const u16,
    /// Where the player is and whom they are about to battle: the map round them is read, across
    /// zones, and [`duo_place_subject`] says where the trainer stands. Null: the zone alone, as the
    /// events file has it.
    pub meeting: *const DuoPlaceMeeting,
}

/// The player's moment before a battle (flyview's `Meeting`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoPlaceMeeting {
    /// The player's tile, east.
    pub x: c_int,
    /// And south.
    pub z: c_int,
    /// The way they face: 0 up, 1 down, 2 left, 3 right.
    pub facing: c_int,
    /// The trainer's id.
    pub trainer: c_int,
    /// Another player's overworld model, to stand there in place of a trainer; below 0: none.
    pub visitor: c_int,
}

/// Whom the camera looks at, in tiles.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DuoPlaceSubject {
    /// Their tile, east.
    pub x: f32,
    /// And south.
    pub z: f32,
    /// The floor's height there.
    pub floor: f32,
    /// How far south of them a camera sees them with nothing in between.
    pub away: f32,
    /// And how far over the floor.
    pub up: f32,
    /// 1: somebody stands there; 0: the player's own tile, nobody.
    pub somebody: c_int,
}

/// Where the place is seen from, in tiles (x east, y up, z south).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoPlaceCamera {
    /// The camera.
    pub eye: [f32; 3],
    /// What it looks at.
    pub look: [f32; 3],
    /// Field of view across the height, in degrees.
    pub fov: f32,
}

/// A place as C sees it (opaque).
pub struct DuoPlace {
    worker: Worker<Loaded>,
    gpu: Option<Gpu>,
}

/// What the worker makes.
struct Loaded {
    fly: Flyover,
    shaders: ShaderSet,
    /// Whom the player faces (a meeting's place only).
    subject: Option<Subject>,
}

/// The GPU side: the app's GL functions and what we uploaded.
struct Gpu {
    gl: glow::Context,
    scene: GlScene,
    /// The last frame's camera ([`duo_place_view`]).
    seen: Option<GlCamera>,
}

/// The meeting `ask` tells of: `Some(None)` when it has none, `None` for one that makes no sense
/// (the error is set).
///
/// # Safety
/// `ask.meeting` is null or points at a [`DuoPlaceMeeting`].
unsafe fn meeting_of(ask: &DuoPlaceAsk, plan: &Plan) -> Option<Option<Meeting>> {
    // SAFETY: null or a meeting (the caller's promise).
    let Some(m) = (unsafe { ask.meeting.as_ref() }) else { return Some(None) };
    let numbers = (u16::try_from(m.facing), u16::try_from(m.trainer));
    let (Ok(facing @ 0..=3), Ok(trainer)) = numbers else {
        set_error("a meeting's facing is 0-3 and its trainer an id");
        return None;
    };
    // (below 0: nobody visits)
    let visitor = u16::try_from(m.visitor).ok();
    let at = (m.x, m.z);
    Some(Some(Meeting { zone: plan.zones[0], at, facing, trainer, visitor, season: plan.season }))
}

/// The plan `ask` means: a still one, whose only key every frame replaces ([`duo_place_draw`]).
///
/// # Safety
/// `ask.flags` is null or `flag_count` flags.
unsafe fn plan_of(ask: &DuoPlaceAsk) -> Option<Plan> {
    let season = match ask.season {
        0 => Season::Spring,
        1 => Season::Summer,
        2 => Season::Autumn,
        3 => Season::Winter,
        _ => {
            set_error("no such season");
            return None;
        }
    };
    let (Ok(zone), Ok(count)) = (u32::try_from(ask.zone), usize::try_from(ask.flag_count)) else {
        set_error("a zone or a number of flags below 0");
        return None;
    };
    let flags_set = if ask.flags.is_null() || count == 0 {
        Vec::new()
    } else {
        // SAFETY: `flag_count` flags to read (the caller's promise).
        unsafe { std::slice::from_raw_parts(ask.flags, count) }.to_vec()
    };
    let sky = [0, 0, 0];
    let keys = vec![Key { t: 0.0, eye: [0.0, 1.0, 1.0], look: [0.0; 3], fov: None }];
    Some(Plan { zones: vec![zone], sky, season, flags_set, keys, ..Plan::default() })
}

/// Starts reading the place `ask` names from the cart `rom` lends (a share of its lease: the place
/// keeps its own, and holds the bytes only while it reads them), the shaders from the folder
/// `shader_dir` (the app's `shaders/`). Null on a bad argument ([`super::duo_last_error`]); a zone
/// that can't be read fails later ([`duo_place_error`]). Free with [`duo_place_free`].
///
/// # Safety
/// `rom` is null or a share not yet dropped or ended. `ask` is null or points at a `DuoPlaceAsk`
/// whose `flags` is null or `flag_count` flags and whose `meeting` is null or points at a
/// `DuoPlaceMeeting`. `shader_dir` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_load(
    rom: *const DuoRomLease,
    ask: *const DuoPlaceAsk,
    shader_dir: *const c_char,
) -> *mut DuoPlace {
    // SAFETY: passed on from our caller's promise.
    let Some(shader_dir) = (unsafe { arg(shader_dir, "shader_dir") }) else { return ptr::null_mut() };
    // SAFETY: null or a live share, and null or a `DuoPlaceAsk` (our caller's promise).
    let (Some(lease), Some(ask)) = (unsafe { rom.as_ref() }.map(DuoRomLease::lease), unsafe { ask.as_ref() })
    else {
        set_error("a place is read from a ROM, and needs to be named: one of the two is null");
        return ptr::null_mut();
    };
    // SAFETY: passed on from our caller's promise.
    let Some(plan) = (unsafe { plan_of(ask) }) else { return ptr::null_mut() };
    let Ok(hour @ 0..=23) = u32::try_from(ask.hour) else {
        set_error("an hour is 0-23");
        return ptr::null_mut();
    };
    // SAFETY: passed on from our caller's promise.
    let Some(meeting) = (unsafe { meeting_of(ask, &plan) }) else { return ptr::null_mut() };
    let shader_dir = PathBuf::from(shader_dir);
    if !shader_dir.is_dir() {
        set_error(format!("shader_dir {} isn't a folder", shader_dir.display()));
        return ptr::null_mut();
    }
    match Worker::start("duo-place", move |stages| load(&lease, plan, hour, meeting, &shader_dir, stages)) {
        Ok(worker) => Box::into_raw(Box::new(DuoPlace { worker, gpu: None })),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// The worker's job.
fn load(
    lease: &Lease,
    mut plan: Plan,
    hour: u32,
    meeting: Option<Meeting>,
    shader_dir: &Path,
    stages: &Stages,
) -> Result<Loaded, String> {
    let shaders = plan.shaders(&ShaderLibrary::open(Some(shader_dir.to_path_buf())))?;
    let reading = lease.read()?;
    let rom = ndsfs::Rom::from_bytes(reading.bytes()).map_err(|e| format!("the ROM: {e}"))?;
    plan.hour = meeting::hour_outside(&rom, plan.zones[0], plan.season, hour)?;
    let (scene, subject) = match meeting {
        Some(m) => {
            let place = meeting::read(&rom, &m, &plan.flags_set)?;
            (place.scene, Some(place.subject))
        }
        None => (Scene::read_plan(&rom, &plan)?, None),
    };
    stages.reached(70)?;
    let sprites = RomSprites::read(&rom)?;
    let fly = Flyover::new(plan, scene, |model| sprites.frames(model))?;
    Ok(Loaded { fly, shaders, subject })
}

/// The handle behind `p`.
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`], not used by another thread meanwhile.
unsafe fn place<'a>(p: *mut DuoPlace) -> Option<&'a mut DuoPlace> {
    // SAFETY: the caller's promise.
    let p = unsafe { p.as_mut() };
    if p.is_none() {
        set_error("place is null");
    }
    p
}

/// 0 still loading, 1 ready, -1 failed (or null). Anything but 0 means the loading thread has ended.
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_status(p: *mut DuoPlace) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { place(p) }.map_or(-1, |p| p.worker.status())
}

/// Why loading failed (null while loading or after success). Free with
/// [`super::duo_string_free`].
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_error(p: *mut DuoPlace) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { place(p) }.and_then(|p| p.worker.error()) {
        Some(e) => to_c(e.to_owned()),
        None => ptr::null_mut(),
    }
}

/// Whom the player faces in a loaded meeting's place. 0 = `out` is filled, -1 = not loaded, or the
/// place was asked for without a meeting ([`super::duo_last_error`]).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`], not used by another thread meanwhile;
/// `out` is null or points at a [`DuoPlaceSubject`] to write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_subject(p: *mut DuoPlace, out: *mut DuoPlaceSubject) -> c_int {
    // SAFETY: the caller's promise.
    let (Some(p), Some(out)) = (unsafe { place(p) }, unsafe { out.as_mut() }) else { return -1 };
    let Some(s) = p.worker.loaded().and_then(|l| l.subject) else {
        set_error("no meeting's place is loaded");
        return -1;
    };
    *out = DuoPlaceSubject {
        x: s.at.0 as f32,
        z: s.at.1 as f32,
        floor: s.floor,
        away: s.away,
        up: s.up,
        somebody: c_int::from(s.somebody),
    };
    0
}

/// Gets the OpenGL functions through `loader` and uploads the place (once). 0 = done, -1 = not
/// ready, no loader, a GPU side already there, or an upload failed ([`super::duo_last_error`]).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`]. An OpenGL context (3.3 core or newer, or
/// GLES 3) is current on this thread, and `loader` returns its functions (or null) for any name;
/// `user` is passed to it as it is.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_gl_init(
    p: *mut DuoPlace,
    loader: DuoGlLoader,
    user: *mut c_void,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { place(p) }) else { return -1 };
    if p.gpu.is_some() {
        set_error("already set up: duo_place_gl_free (same context) or duo_place_gl_lost first");
        return -1;
    }
    let Some(l) = p.worker.loaded() else {
        set_error("the place isn't loaded");
        return -1;
    };
    // SAFETY: the context is current and `loader` returns its functions (the caller's promise).
    let Some(gl) = (unsafe { gl_context(loader, user) }) else { return -1 };
    let mut scene = GlScene::default();
    scene.upload(&gl, Layer::Models, &l.fly.models());
    let result = report(&mut scene);
    p.gpu = Some(Gpu { gl, scene, seen: None });
    result
}

/// Draws the place `seconds` in (its people walk and look about) as `camera` sees it, into the
/// framebuffer bound now, `w` × `h` pixels (all of it: the viewport is set). 0 = drawn, -1 = not
/// set up, a bad argument, or something failed in this call ([`super::duo_last_error`]).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`]; the context [`duo_place_gl_init`] was
/// called with is current on this thread; `camera` is null or points at one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_draw(
    p: *mut DuoPlace,
    camera: *const DuoPlaceCamera,
    seconds: f32,
    w: c_int,
    h: c_int,
) -> c_int {
    // SAFETY: the caller's promise.
    let (Some(p), Some(size)) = (unsafe { place(p) }, size_of(w, h)) else { return -1 };
    // SAFETY: the caller's promise.
    let Some(c) = (unsafe { camera.as_ref() }).filter(|c| sensible(c, seconds)) else {
        set_error("no camera, or one that sees nothing");
        return -1;
    };
    let (Some(l), Some(gpu)) = (p.worker.loaded(), p.gpu.as_mut()) else {
        set_error("duo_place_gl_init first");
        return -1;
    };
    l.fly.plan.keys = vec![Key { t: 0.0, eye: c.eye, look: c.look, fov: Some(c.fov) }];
    let f = l.fly.frame(seconds, size, |_, _| None, &[]);
    gpu.scene.set_cards(&gpu.gl, &f.cards);
    gpu.scene.upload(&gpu.gl, Layer::Sprites, &f.sprites);
    let whole = [0, 0, w, h];
    gpu.scene.draw(&gpu.gl, &f.camera, &l.shaders, &f.options, Target { viewport: whole, scissor: whole });
    gpu.seen = Some(f.camera);
    report(&mut gpu.scene)
}

/// How the last [`duo_place_draw`] saw the place: for a pass of the app's own over the picture (the
/// player's World effects). World units: 16 a tile; x east, y up, z south.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DuoPlaceView {
    /// World to camera, column-major.
    pub view: [f32; 16],
    /// Camera to clip space, column-major.
    pub proj: [f32; 16],
    /// The eye.
    pub eye: [f32; 3],
    /// The framebuffer that holds the scene's depth (24 bits; 1 = nothing there), of the context
    /// the place is drawn with. The place's own: to read from, until the next draw.
    pub framebuffer: u32,
    /// That framebuffer's size in pixels.
    pub w: c_int,
    /// See `w`.
    pub h: c_int,
}

/// How the last [`duo_place_draw`] saw the place. 0 = `out` is filled, -1 = nothing drawn yet
/// ([`super::duo_last_error`]).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`], not used by another thread meanwhile;
/// `out` is null or points at a [`DuoPlaceView`] to write.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_view(p: *mut DuoPlace, out: *mut DuoPlaceView) -> c_int {
    // SAFETY: the caller's promise.
    let (Some(p), Some(out)) = (unsafe { place(p) }, unsafe { out.as_mut() }) else { return -1 };
    let seen = p.gpu.as_ref().and_then(|g| g.seen.zip(g.scene.drawn()));
    let Some((camera, (framebuffer, (w, h)))) = seen else {
        set_error("nothing is drawn yet");
        return -1;
    };
    *out = DuoPlaceView {
        view: camera.view,
        proj: camera.proj,
        eye: camera.eye,
        framebuffer: framebuffer.0.get(),
        w,
        h,
    };
    0
}

/// A camera that looks somewhere, not straight up or down, at a time that is a number.
fn sensible(c: &DuoPlaceCamera, seconds: f32) -> bool {
    let numbers = c.eye.iter().chain(&c.look).chain([&c.fov, &seconds]).all(|n| n.is_finite());
    let level = (c.look[0] - c.eye[0]).hypot(c.look[2] - c.eye[2]);
    numbers && level > 0.01 && c.fov > 1.0 && c.fov < 170.0
}

/// Frees the GPU side (the context current); [`duo_place_gl_init`] can make it again.
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`]; the context [`duo_place_gl_init`] was
/// called with is current on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_gl_free(p: *mut DuoPlace) {
    // SAFETY: the caller's promise.
    if let Some(mut gpu) = unsafe { p.as_mut() }.and_then(|p| p.gpu.take()) {
        gpu.scene.destroy(&gpu.gl);
    }
}

/// The context is gone (its objects with it): forgets the GPU side without any GL call.
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_gl_lost(p: *mut DuoPlace) {
    // SAFETY: the caller's promise.
    if let Some(p) = unsafe { p.as_mut() } {
        p.gpu = None;
    }
}

/// Frees the place; one still loading is waited for (the reading it is in).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_place_load`], not used afterwards;
/// [`duo_place_gl_free`] was called first if it has a GPU side.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_place_free(p: *mut DuoPlace) {
    if !p.is_null() {
        // SAFETY: a live pointer from `duo_place_load`'s `Box::into_raw`, given back once.
        drop(unsafe { Box::from_raw(p) });
    }
}
