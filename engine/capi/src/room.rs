//! The dressing room's C API (`duo_room_*`, docs/DRESS_UP.md "The room"): the room a Pokémon is
//! dressed in, built from the game's own models and pictures read from the cart's ROM
//! ([`super::rom_lease`]) and drawn by Map Studio's renderer (flyview's `dressing`) into whatever
//! framebuffer the app has bound. Shaped like `duo_island_*` (src/island.rs), and much smaller:
//! nothing in the room moves but the camera.
//!
//! ```c
//! DuoRoom* r = duo_room_load(cart_lease, "…/shaders");     // a thread reads and lights it
//! while (duo_room_status(r) == 0) wait();
//! DuoRoomCamera cam = {0, 0.33f, 0.65f, 1};                 // seen from the front, the feet there
//! DuoRoomView v;  duo_room_view(r, &cam, w, h, &v);         // where the Pokémon and the mirror are
//! // on the thread whose OpenGL context is current (3.3 core / 4.1 core / GLES 3):
//! duo_room_gl_init(r, get_proc_address, user);
//! when the camera or the size changed: bind the framebuffer; duo_room_draw(r, &cam, w, h);
//! the context went away: duo_room_gl_lost(r); later duo_room_gl_init on the new one
//! duo_room_gl_free(r);                                      // context current
//! duo_room_free(r);
//! ```
//!
//! The mirror shows the stage and the curtain. The Pokémon, its shadow and its other side in the
//! mirror aren't here: the app draws them over the picture, at the places [`DuoRoomView`] says.
//!
//! **Threads**: as `duo_island_*`: one at a time, the GL calls on the context's own.

use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

use flyview::dressing::file::{ROOM_JSON, RoomFile};
use flyview::dressing::{Framing, Room, View};
use flyview::gl::shaders::ShaderLibrary;
use flyview::gl::{GlScene, Layer, ShaderSet, Target};
use flyview::glow;

use super::rom_lease::{DuoRomLease, Lease};
use super::worker::{CANCELLED, DuoGlLoader, Stages, Worker, gl_context, report, size_of};
use super::{arg, set_error, to_c};

/// Where the room is seen from, and where in the picture the Pokémon stands.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoRoomCamera {
    /// How far round it is turned: 0 = seen from the front, 1 = from the back.
    pub turned: f32,
    /// Its feet, in shares of the picture from its top left.
    pub feet_x: f32,
    /// See `feet_x`.
    pub feet_y: f32,
    /// 1 = as near as the room's file says, 2 = twice as near.
    pub zoom: f32,
}

/// Where things are in the picture, in its pixels from the top left.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DuoRoomView {
    /// Its feet: x, y.
    pub feet: [f32; 2],
    /// Pixels a room unit is where it stands.
    pub unit: f32,
    /// The mirror's glass, x and y each: top left, top right, bottom right, bottom left.
    pub glass: [f32; 8],
    /// Its feet in the mirror: x, y.
    pub mirrored_feet: [f32; 2],
    /// Pixels a room unit is where it stands in the mirror.
    pub mirrored_unit: f32,
}

/// A dressing room as C sees it (opaque).
pub struct DuoRoom {
    worker: Worker<Loaded>,
    gpu: Option<Gpu>,
}

/// What the worker makes.
struct Loaded {
    room: Room,
    shaders: ShaderSet,
}

/// The GPU side: the app's GL functions and what we uploaded.
struct Gpu {
    gl: glow::Context,
    scene: GlScene,
}

/// Starts building the room from the cart `rom` lends (a share of its lease: the room keeps its
/// own, and holds the bytes only while it reads them), the shaders' shared include from the folder
/// `shader_dir` (the app's `shaders/`). Null on a bad argument ([`super::duo_last_error`]); a ROM
/// without the parts fails later ([`duo_room_error`]). Free with [`duo_room_free`].
///
/// # Safety
/// `rom` is null or a share not yet dropped or ended. `shader_dir` is null or a NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_load(rom: *const DuoRomLease, shader_dir: *const c_char) -> *mut DuoRoom {
    // SAFETY: passed on from our caller's promise.
    let Some(shader_dir) = (unsafe { arg(shader_dir, "shader_dir") }) else { return ptr::null_mut() };
    // SAFETY: null or a live share (our caller's promise); the room keeps its own `Arc`.
    let Some(lease) = (unsafe { rom.as_ref() }).map(DuoRomLease::lease) else {
        set_error("the room is built from a ROM: none given");
        return ptr::null_mut();
    };
    let shader_dir = PathBuf::from(shader_dir);
    if !shader_dir.is_dir() {
        set_error(format!("shader_dir {} isn't a folder", shader_dir.display()));
        return ptr::null_mut();
    }
    match Worker::start("duo-room", move |stages| load(&lease, &shader_dir, stages)) {
        Ok(worker) => Box::into_raw(Box::new(DuoRoom { worker, gpu: None })),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// The worker's job. The cart's bytes are let go of before the light is worked out: most of the
/// time goes there.
fn load(lease: &Lease, shader_dir: &Path, stages: &Stages) -> Result<Loaded, String> {
    let shaders = flyview::island::shaders(&ShaderLibrary::open(Some(shader_dir.to_path_buf())));
    let file = RoomFile::parse(ROOM_JSON)?;
    let unlit = {
        let reading = lease.read()?;
        let rom = ndsfs::Rom::from_bytes(reading.bytes()).map_err(|e| format!("the ROM: {e}"))?;
        Room::gather(&rom, &file)?
    };
    stages.reached(40)?;
    let room = unlit.light(&|| stages.wanted()).ok_or(CANCELLED)?;
    Ok(Loaded { room, shaders })
}

/// The handle behind `r`.
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`], not used by another thread meanwhile.
unsafe fn room<'a>(r: *mut DuoRoom) -> Option<&'a mut DuoRoom> {
    // SAFETY: the caller's promise.
    let r = unsafe { r.as_mut() };
    if r.is_none() {
        set_error("room is null");
    }
    r
}

/// The room's moment `camera` asks for, in a picture of `size`; `None` and an error for a null or
/// senseless camera.
///
/// # Safety
/// `camera` is null or points at a `DuoRoomCamera`.
unsafe fn seen(room: &Room, camera: *const DuoRoomCamera, size: (u32, u32)) -> Option<View> {
    // SAFETY: the caller's promise.
    let c = unsafe { camera.as_ref() }
        .filter(|c| [c.turned, c.feet_x, c.feet_y, c.zoom].iter().all(|n| n.is_finite()) && c.zoom > 0.0);
    let Some(c) = c else {
        set_error("no camera, or one that isn't numbers");
        return None;
    };
    Some(room.view(c.turned, Framing { feet: [c.feet_x, c.feet_y], zoom: c.zoom }, size))
}

/// 0 still loading, 1 ready, -1 failed (or null). Anything but 0 means the loading thread has ended.
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_status(r: *mut DuoRoom) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { room(r) }.map_or(-1, |r| r.worker.status())
}

/// Why loading failed (null while loading or after success). Free with
/// [`super::duo_string_free`].
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_error(r: *mut DuoRoom) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { room(r) }.and_then(|r| r.worker.error()) {
        Some(e) => to_c(e.to_owned()),
        None => ptr::null_mut(),
    }
}

/// Where things are in a `w` × `h` picture seen with `camera`, into `out`. 0 = done, -1 = not
/// loaded yet, or a bad argument ([`super::duo_last_error`]).
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`], not used by another thread meanwhile;
/// `camera` and `out` are null or point at theirs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_view(
    r: *mut DuoRoom,
    camera: *const DuoRoomCamera,
    w: c_int,
    h: c_int,
    out: *mut DuoRoomView,
) -> c_int {
    // SAFETY: the caller's promise.
    let (Some(r), Some(size)) = (unsafe { room(r) }, size_of(w, h)) else { return -1 };
    // SAFETY: the caller's promise.
    let (Some(l), Some(out)) = (r.worker.loaded(), unsafe { out.as_mut() }) else {
        set_error("the room isn't loaded, or out is null");
        return -1;
    };
    // SAFETY: the caller's promise.
    let Some(v) = (unsafe { seen(&l.room, camera, size) }) else { return -1 };
    let [a, b, c, d] = v.glass;
    *out = DuoRoomView {
        feet: v.feet,
        unit: v.unit,
        glass: [a[0], a[1], b[0], b[1], c[0], c[1], d[0], d[1]],
        mirrored_feet: v.mirrored_feet,
        mirrored_unit: v.mirrored_unit,
    };
    0
}

/// Gets the OpenGL functions through `loader` and uploads the room (once). 0 = done, -1 = not
/// ready, no loader, a GPU side already there, or an upload failed ([`super::duo_last_error`]).
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`]. An OpenGL context (3.3 core or newer, or
/// GLES 3) is current on this thread, and `loader` returns its functions (or null) for any name;
/// `user` is passed to it as it is.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_gl_init(r: *mut DuoRoom, loader: DuoGlLoader, user: *mut c_void) -> c_int {
    // SAFETY: the caller's promise.
    let Some(r) = (unsafe { room(r) }) else { return -1 };
    if r.gpu.is_some() {
        set_error("already set up: duo_room_gl_free (same context) or duo_room_gl_lost first");
        return -1;
    }
    let Some(l) = r.worker.loaded() else {
        set_error("the room isn't loaded");
        return -1;
    };
    // SAFETY: the context is current and `loader` returns its functions (the caller's promise).
    let Some(gl) = (unsafe { gl_context(loader, user) }) else { return -1 };
    let mut scene = GlScene::default();
    scene.upload(&gl, Layer::Models, &l.room.models());
    scene.set_beyond(&gl, Some(&l.room.mirror()));
    let result = report(&mut scene);
    r.gpu = Some(Gpu { gl, scene });
    result
}

/// Draws the room seen with `camera` into the framebuffer bound now, `w` × `h` pixels (all of it:
/// the viewport is set). 0 = drawn, -1 = not set up, a bad argument, or something failed in this
/// call ([`super::duo_last_error`]).
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`]; the context [`duo_room_gl_init`] was
/// called with is current on this thread; `camera` is null or points at one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_draw(
    r: *mut DuoRoom,
    camera: *const DuoRoomCamera,
    w: c_int,
    h: c_int,
) -> c_int {
    // SAFETY: the caller's promise.
    let (Some(r), Some(size)) = (unsafe { room(r) }, size_of(w, h)) else { return -1 };
    let (Some(l), Some(gpu)) = (r.worker.loaded(), r.gpu.as_mut()) else {
        set_error("duo_room_gl_init first");
        return -1;
    };
    // SAFETY: the caller's promise.
    let Some(v) = (unsafe { seen(&l.room, camera, size) }) else { return -1 };
    let whole = [0, 0, w, h];
    let target = Target { viewport: whole, scissor: whole };
    gpu.scene.draw(&gpu.gl, &v.camera, &l.shaders, &Room::options(), target);
    report(&mut gpu.scene)
}

/// Frees the GPU side (the context current); [`duo_room_gl_init`] can make it again.
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`]; the context [`duo_room_gl_init`] was
/// called with is current on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_gl_free(r: *mut DuoRoom) {
    // SAFETY: the caller's promise.
    if let Some(mut gpu) = unsafe { r.as_mut() }.and_then(|r| r.gpu.take()) {
        gpu.scene.destroy(&gpu.gl);
    }
}

/// The context is gone (its objects with it): forgets the GPU side without any GL call.
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_gl_lost(r: *mut DuoRoom) {
    // SAFETY: the caller's promise.
    if let Some(r) = unsafe { r.as_mut() } {
        r.gpu = None;
    }
}

/// Frees the room; one still loading is stopped first (a few milliseconds while its light is
/// worked out, else the reading it is in).
///
/// # Safety
/// `r` is null or a live pointer from [`duo_room_load`], not used afterwards;
/// [`duo_room_gl_free`] was called first if it has a GPU side.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_room_free(r: *mut DuoRoom) {
    if !r.is_null() {
        // SAFETY: a live pointer from `duo_room_load`'s `Box::into_raw`, given back once.
        drop(unsafe { Box::from_raw(r) });
    }
}
