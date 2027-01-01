//! A battle place for the app to draw behind a battle (`duo_battle_place_*`, docs/BATTLE_PLACES.md):
//! a piece of a town read from the cart's ROM ([`super::rom_lease`]) and enlarged round the two sides
//! (flyview's `battle_place`), drawn into whatever framebuffer the app has bound, with the battle's
//! own camera. Shaped like `duo_place_*` (src/place.rs), whose lifetime and threads it shares: load,
//! wait for the status, `gl_init` with the context current, draw, `gl_free`, free.

use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

use flyview::battle_place::{BattlePlace, Crowd, FEET, Feet, Moment, Weather};
use flyview::gl::shaders::ShaderLibrary;
use flyview::gl::{GlCamera, GlScene, GuestCorner, Layer, Mask, ShaderSet, Target};
use flyview::glow;
use flyview::season::Season;

use super::rom_lease::{DuoRomLease, Lease};
use super::worker::{DuoGlLoader, Stages, Worker, gl_context, report, size_of};
use super::{arg, set_error, to_c};

/// When the battle is fought, and by whom.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoBattlePlaceMoment {
    /// 0 spring, 1 summer, 2 autumn, 3 winter.
    pub season: c_int,
    /// The DS clock's hour, 0-23.
    pub hour: c_int,
    /// 0 fair, 1 rain, 2 snow, 3 a sandstorm, 4 mist.
    pub weather: c_int,
    /// The pictures of the trainers who fight (`a/0/7/1`), who don't watch; -1 nobody.
    pub trainers: [c_int; 3],
}

/// The battle's camera, in battle units.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoBattlePlaceCamera {
    /// World to camera, column-major.
    pub view: [f32; 16],
    /// Camera to clip space, column-major.
    pub proj: [f32; 16],
    /// The eye.
    pub eye: [f32; 3],
    /// The nearest that `proj` shows.
    pub near: f32,
    /// And the furthest.
    pub far: f32,
}

/// The fighters, whom the app draws itself: what the place needs to know of them for their shadows.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoBattlePlaceFighters {
    /// Their pictures' cards: four corners each, in the order round it.
    pub cards: *const [GuestCorner; 4],
    /// How many cards.
    pub card_count: c_int,
    /// Where each stands: x and z on the floor, half the width of its soft shadow, how much of it is
    /// there (0..1).
    pub feet: *const Feet,
    /// How many stand somewhere.
    pub feet_count: c_int,
    /// Where the pictures are solid (255, else 0), `mask_width` × `mask_height` bytes, row by row; null:
    /// as it was.
    pub mask: *const u8,
    /// Texels across.
    pub mask_width: c_int,
    /// Texels down.
    pub mask_height: c_int,
}

/// What the light does to a sprite that stands in the place.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoBattlePlaceLight {
    /// What its colours are multiplied by.
    pub tint: [f32; 3],
    /// The colour its edges catch on the sun's side.
    pub rim: [f32; 3],
    /// The sunlight that lies over the whole picture (linear colour).
    pub beams: [f32; 3],
    /// Where the sun stands (length 1, battle units).
    pub from: [f32; 3],
}

/// A battle place as C sees it (opaque).
pub struct DuoBattlePlace {
    worker: Worker<Loaded>,
    gpu: Option<Gpu>,
}

/// What the worker makes.
struct Loaded {
    place: BattlePlace,
    shaders: ShaderSet,
}

/// The GPU side: the app's GL functions and what we uploaded.
struct Gpu {
    gl: glow::Context,
    scene: GlScene,
    /// Who moves when, of those who watch.
    crowd: Crowd,
    /// Where the fighters stand.
    feet: Vec<Feet>,
}

fn moment_of(m: &DuoBattlePlaceMoment) -> Option<Moment> {
    let season = usize::try_from(m.season).ok().and_then(|s| Season::ALL.get(s)).copied();
    let hour = u32::try_from(m.hour).ok().filter(|h| *h < 24);
    let weather = usize::try_from(m.weather).ok().and_then(|w| Weather::ALL.get(w)).copied();
    let moment =
        season.zip(hour).zip(weather).map(|((season, hour), weather)| Moment { season, hour, weather });
    if moment.is_none() {
        set_error("a season is 0-3, an hour 0-23, a weather 0-4");
    }
    moment
}

/// The name of the place for a battle fought on this tile of the map (`duo_battle_place_load`'s); null:
/// none. Free with [`super::duo_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn duo_battle_place_at(zone: c_int, x: c_int, z: c_int) -> *mut c_char {
    let name = u32::try_from(zone).ok().and_then(|zone| BattlePlace::at(zone, x, z));
    name.map_or(ptr::null_mut(), |name| to_c(name.into()))
}

/// Starts reading the place called `name` as it is at `moment` from the cart `rom` lends (a share of
/// its lease), its shader from the folder `shader_dir` (the app's `shaders/`). Null on a bad argument
/// or an unknown name ([`super::duo_last_error`]); what can't be read fails later
/// ([`duo_battle_place_error`]). Free with [`duo_battle_place_free`].
///
/// # Safety
/// `rom` is null or a share not yet dropped or ended. `name` and `shader_dir` are null or
/// NUL-terminated strings. `moment` is null or points at one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_load(
    rom: *const DuoRomLease,
    name: *const c_char,
    moment: *const DuoBattlePlaceMoment,
    shader_dir: *const c_char,
) -> *mut DuoBattlePlace {
    // SAFETY: passed on from our caller's promise.
    let (Some(name), Some(dir)) = (unsafe { arg(name, "name") }, unsafe { arg(shader_dir, "shader_dir") })
    else {
        return ptr::null_mut();
    };
    // SAFETY: null or a live share, and null or a moment (our caller's promise).
    let (Some(lease), Some(moment)) =
        (unsafe { rom.as_ref() }.map(DuoRomLease::lease), unsafe { moment.as_ref() })
    else {
        set_error("a battle place is read from a ROM, at a moment: one of the two is null");
        return ptr::null_mut();
    };
    let fighting: Vec<u16> = moment.trainers.iter().filter_map(|n| u16::try_from(*n).ok()).collect();
    let Some(moment) = moment_of(moment) else { return ptr::null_mut() };
    let dir = PathBuf::from(dir);
    if !BattlePlace::exists(name) || !dir.is_dir() {
        set_error(format!("no battle place {name}, or no folder {}", dir.display()));
        return ptr::null_mut();
    }
    let name = name.to_owned();
    match Worker::start("duo-battle-place", move |stages| {
        load(&lease, &name, moment, &fighting, &dir, stages)
    }) {
        Ok(worker) => Box::into_raw(Box::new(DuoBattlePlace { worker, gpu: None })),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// The worker's job.
fn load(
    lease: &Lease,
    name: &str,
    moment: Moment,
    fighting: &[u16],
    dir: &Path,
    stages: &Stages,
) -> Result<Loaded, String> {
    let library = ShaderLibrary::open(Some(dir.to_path_buf()));
    let object = library.get(BattlePlace::SHADER);
    if object.is_none() {
        return Err(format!("shaders/{}.glsl wasn't found", BattlePlace::SHADER));
    }
    let shaders = ShaderSet {
        include: std::sync::Arc::new(library.include.clone()),
        include_generation: library.generation(),
        object,
        post: None,
    };
    let reading = lease.read()?;
    let rom = ndsfs::Rom::from_bytes(reading.bytes()).map_err(|e| format!("the ROM: {e}"))?;
    stages.reached(20)?;
    let place = BattlePlace::read(&rom, name, moment, fighting, &|percent| stages.reached(percent))?;
    Ok(Loaded { place, shaders })
}

/// The handle behind `p`.
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`], not used by another thread meanwhile.
unsafe fn place<'a>(p: *mut DuoBattlePlace) -> Option<&'a mut DuoBattlePlace> {
    // SAFETY: the caller's promise.
    let p = unsafe { p.as_mut() };
    if p.is_none() {
        set_error("the battle place is null");
    }
    p
}

/// 0 still loading, 1 ready, -1 failed (or null). Anything but 0 means the loading thread has ended.
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_status(p: *mut DuoBattlePlace) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { place(p) }.map_or(-1, |p| p.worker.status())
}

/// Why loading failed (null while loading or after success). Free with
/// [`super::duo_string_free`].
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_error(p: *mut DuoBattlePlace) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { place(p) }.and_then(|p| p.worker.error()) {
        Some(e) => to_c(e.to_owned()),
        None => ptr::null_mut(),
    }
}

/// Gets the OpenGL functions through `loader` and uploads the place (once). 0 = done, -1 = not
/// ready, no loader, a GPU side already there, or an upload failed ([`super::duo_last_error`]).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`]. An OpenGL context (3.3 core or newer,
/// or GLES 3) is current on this thread, and `loader` returns its functions (or null) for any name;
/// `user` is passed to it as it is.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_gl_init(
    p: *mut DuoBattlePlace,
    loader: DuoGlLoader,
    user: *mut c_void,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { place(p) }) else { return -1 };
    let (Some(l), None) = (p.worker.loaded(), &p.gpu) else {
        set_error("the battle place isn't loaded, or is set up already");
        return -1;
    };
    // SAFETY: the context is current and `loader` returns its functions (the caller's promise).
    let Some(gl) = (unsafe { gl_context(loader, user) }) else { return -1 };
    let mut scene = GlScene::default();
    scene.upload(&gl, Layer::Models, l.place.models());
    let result = report(&mut scene);
    p.gpu = Some(Gpu { gl, scene, crowd: l.place.crowd(), feet: Vec::with_capacity(FEET) });
    result
}

/// The light on whoever fights in the place, into `light`. 0 = done, -1 = not loaded yet or no `light`.
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`], not used by another thread meanwhile;
/// `light` is null or points at one to be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_light(
    p: *mut DuoBattlePlace,
    light: *mut DuoBattlePlaceLight,
) -> c_int {
    // SAFETY: the caller's promise.
    let (Some(p), Some(light)) = (unsafe { place(p) }, unsafe { light.as_mut() }) else { return -1 };
    let Some(l) = p.worker.loaded() else {
        set_error("the battle place isn't loaded");
        return -1;
    };
    let on = l.place.sprite_light();
    *light = DuoBattlePlaceLight { tint: on.tint, rim: on.rim, beams: on.beams, from: on.from };
    0
}

/// The list of `count` things at `first` (null: none), or `None` if the two don't fit together.
///
/// # Safety
/// `first` is null or points at `count` of them that live as long as `'a`.
unsafe fn list<'a, T>(first: *const T, count: c_int) -> Option<&'a [T]> {
    let count = usize::try_from(count).ok()?;
    if first.is_null() {
        return (count == 0).then_some(&[]);
    }
    // SAFETY: the caller's promise.
    Some(unsafe { std::slice::from_raw_parts(first, count) })
}

/// Who fights in the place, from the next [`duo_battle_place_draw`] on: their shadows fall into it.
/// 0 = done, -1 = not set up, a bad argument, or an upload failed ([`super::duo_last_error`]).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`]; the context
/// [`duo_battle_place_gl_init`] was called with is current on this thread; `fighters` is null or points
/// at one whose lists are as long as it says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_fighters(
    p: *mut DuoBattlePlace,
    fighters: *const DuoBattlePlaceFighters,
) -> c_int {
    // SAFETY: the caller's promise.
    let (Some(p), Some(f)) = (unsafe { place(p) }, unsafe { fighters.as_ref() }) else { return -1 };
    let Some(gpu) = p.gpu.as_mut() else {
        set_error("duo_battle_place_gl_init first");
        return -1;
    };
    let texels = f.mask_width.checked_mul(f.mask_height).filter(|_| !f.mask.is_null());
    // SAFETY: the caller's promise.
    let lists = unsafe {
        (list(f.cards, f.card_count), list(f.feet, f.feet_count), list(f.mask, texels.unwrap_or(0)))
    };
    let (Some(cards), Some(feet), Some(solid)) = lists else {
        set_error("the fighters' lists and their lengths don't fit together");
        return -1;
    };
    let mask = texels.map(|_| Mask { width: f.mask_width, height: f.mask_height, solid });
    gpu.scene.set_guests(&gpu.gl, cards, mask);
    gpu.feet.clear();
    gpu.feet.extend(feet.iter().take(FEET));
    report(&mut gpu.scene)
}

/// Draws the place `seconds` in as `camera` sees it, into the framebuffer bound now, `w` × `h` pixels
/// (all of it: the viewport is set). 0 = drawn, -1 = not set up, a bad argument, or something failed
/// in this call ([`super::duo_last_error`]).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`]; the context
/// [`duo_battle_place_gl_init`] was called with is current on this thread; `camera` is null or points
/// at one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_draw(
    p: *mut DuoBattlePlace,
    camera: *const DuoBattlePlaceCamera,
    seconds: f32,
    w: c_int,
    h: c_int,
) -> c_int {
    // SAFETY: the caller's promise.
    let (Some(p), Some(_)) = (unsafe { place(p) }, size_of(w, h)) else { return -1 };
    // SAFETY: the caller's promise.
    let Some(c) = (unsafe { camera.as_ref() }).filter(|c| sensible(c, seconds)) else {
        set_error("no camera, or one that sees nothing");
        return -1;
    };
    let (Some(l), Some(gpu)) = (p.worker.loaded(), p.gpu.as_mut()) else {
        set_error("duo_battle_place_gl_init first");
        return -1;
    };
    let camera = GlCamera { view: c.view, proj: c.proj, eye: c.eye, near: c.near, far: c.far };
    let whole = [0, 0, w, h];
    let target = Target { viewport: whole, scissor: whole };
    for pose in gpu.crowd.at(seconds) {
        gpu.scene.set_params(Layer::Models, pose.model, pose.params);
        gpu.scene.set_shown(Layer::Models, pose.model, pose.origin.is_some());
        if let Some(origin) = pose.origin {
            gpu.scene.set_origin(Layer::Models, pose.model, origin);
        }
    }
    gpu.scene.draw(&gpu.gl, &camera, &l.shaders, &l.place.options(seconds, &gpu.feet), target);
    report(&mut gpu.scene)
}

/// Numbers only, and something between near and far.
fn sensible(c: &DuoBattlePlaceCamera, seconds: f32) -> bool {
    let numbers = c.view.iter().chain(&c.proj).chain(&c.eye).chain([&seconds]).all(|n| n.is_finite());
    numbers && c.near > 0.0 && c.far > c.near && c.far.is_finite()
}

/// Frees the GPU side (the context current); [`duo_battle_place_gl_init`] can make it again.
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`]; the context
/// [`duo_battle_place_gl_init`] was called with is current on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_gl_free(p: *mut DuoBattlePlace) {
    // SAFETY: the caller's promise.
    if let Some(mut gpu) = unsafe { p.as_mut() }.and_then(|p| p.gpu.take()) {
        gpu.scene.destroy(&gpu.gl);
    }
}

/// Frees the place; one still loading is waited for (the step it is in).
///
/// # Safety
/// `p` is null or a live pointer from [`duo_battle_place_load`], not used afterwards;
/// [`duo_battle_place_gl_free`] was called first if it has a GPU side.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_battle_place_free(p: *mut DuoBattlePlace) {
    if !p.is_null() {
        // SAFETY: a live pointer from `duo_battle_place_load`'s `Box::into_raw`, given back once.
        drop(unsafe { Box::from_raw(p) });
    }
}
