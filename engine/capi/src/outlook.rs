//! The view out of a room's way out (`duo_outlook_*`): the place its door leads to, read from the
//! cart's ROM and drawn once into a picture with depth, by Map Studio's renderer (flyview's
//! `outlook`, which says what is drawn and how). The app's world effects show it behind the gates'
//! open ends (docs/WORLD_EFFECTS.md "Light in rooms"). Nothing made from the ROM is written
//! anywhere.
//!
//! ```c
//! DuoOutlookDoor door = {438, 0, {88, 0, 16}, {0, -1}};             // the room's zone, spring
//! DuoOutlook* o = duo_outlook_load(cart_lease, &door);              // a thread reads
//! while (duo_outlook_status(o) == 0) wait();
//! // on a thread whose OpenGL context is current (3.3 core / 4.1 core / GLES 3):
//! DuoOutlookView view;
//! duo_outlook_draw(o, get_proc_address, user, rgba, 1024, 768, &view);   // everything in one call
//! duo_outlook_free(o);
//! ```

use std::ffi::{c_char, c_int, c_void};
use std::ptr;

use flyview::outlook::{Outlook, WayOut};
use flyview::season::Season;

use super::rom_lease::{DuoRomLease, Lease};
use super::worker::{DuoGlLoader, Stages, Worker, gl_context, size_of};
use super::{set_error, to_c};

/// A way out of a room, in the room's world units (a tile = 16; x east, y up, z south).
///
/// Rust note: `#[repr(C)]` lays the fields out as a C compiler does, so both sides agree.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoOutlookDoor {
    /// The room's zone.
    pub zone: c_int,
    /// The season outside: 0 spring, 1 summer, 2 autumn, 3 winter.
    pub season: c_int,
    /// The middle of the opening, on the floor.
    pub at: [f32; 3],
    /// The way out (east, south), one long.
    pub out: [f32; 2],
}

/// The camera of a picture (flyview's `outlook::View` says how to find a point in it).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DuoOutlookView {
    /// The eye, in the room's world units.
    pub eye: [f32; 3],
    /// Its right, up and back, each one long.
    pub axes: [[f32; 3]; 3],
    /// How much of the picture (-1..1) one unit across / up at distance 1 is.
    pub scale: [f32; 2],
    /// The distances 0 and 65535 mean.
    pub range: [f32; 2],
    /// The zone it shows.
    pub zone: c_int,
    /// What the wind can bring in from there this season (flyview's `outlook::Blown`): leaves, petals,
    /// sand, snow, each red, green, blue (0..1) and how much of it there is (0..1). None of them: only dust.
    pub blown: [[f32; 4]; 4],
    /// The colours of the season's leaves.
    pub tints: [[f32; 3]; 4],
    /// How much there is in the air, times.
    pub plenty: f32,
}

/// A view being read, then ready to draw (opaque to C).
pub struct DuoOutlook {
    worker: Worker<Outlook>,
}

/// Starts reading what lies behind `door` on a thread of its own, through the cart's lease (a
/// share is kept while it reads). Null for a null argument or a season there isn't
/// ([`super::duo_last_error`]). A way out without a door fails later ([`duo_outlook_error`]).
///
/// # Safety
/// `rom` is null or a live share of a lease; `door` is null or points at a `DuoOutlookDoor`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_outlook_load(
    rom: *const DuoRomLease,
    door: *const DuoOutlookDoor,
) -> *mut DuoOutlook {
    // SAFETY: null or live (our caller's promise); both are copied out at once.
    let (lease, door) = unsafe { (rom.as_ref().map(DuoRomLease::lease), door.as_ref().copied()) };
    let (Some(lease), Some(door)) = (lease, door) else {
        set_error("rom or door is null");
        return ptr::null_mut();
    };
    let way = match way_of(&door) {
        Ok(way) => way,
        Err(e) => {
            set_error(e);
            return ptr::null_mut();
        }
    };
    match Worker::start("duo-outlook", move |stages| read(&lease, &way, stages)) {
        Ok(worker) => Box::into_raw(Box::new(DuoOutlook { worker })),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

fn way_of(door: &DuoOutlookDoor) -> Result<WayOut, String> {
    let season = usize::try_from(door.season).ok().and_then(|s| Season::ALL.get(s).copied());
    Ok(WayOut {
        zone: u32::try_from(door.zone).map_err(|_| format!("no zone {}", door.zone))?,
        at: door.at,
        out: door.out,
        season: season.ok_or(format!("no season {}", door.season))?,
    })
}

fn read(lease: &Lease, way: &WayOut, stages: &Stages) -> Result<Outlook, String> {
    stages.reached(1)?;
    let held = lease.read()?;
    held.still()?;
    let rom = ndsfs::Rom::from_bytes(held.bytes()).map_err(|e| format!("the ROM: {e}"))?;
    Outlook::read(&rom, way)
}

/// 0 still reading, 1 ready to draw, -1 failed ([`duo_outlook_error`]) or `o` null.
///
/// # Safety
/// `o` is null or a live pointer from [`duo_outlook_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_outlook_status(o: *mut DuoOutlook) -> c_int {
    // SAFETY: our caller's promise.
    unsafe { o.as_mut() }.map_or(-1, |o| o.worker.status())
}

/// Why reading failed (null: it hasn't); free with `duo_string_free`.
///
/// # Safety
/// As [`duo_outlook_status`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_outlook_error(o: *mut DuoOutlook) -> *mut c_char {
    // SAFETY: our caller's promise.
    let o = unsafe { o.as_mut() };
    o.and_then(|o| o.worker.error()).map_or(ptr::null_mut(), |e| to_c(e.to_string()))
}

/// Draws it on the current OpenGL context, `w` x `h`, and reads it back: `rgba` gets the picture (top row
/// first), then as large a one of the distances (red * 256 + green; blue 255 = nothing there), `view` the
/// camera. The alphas: how much of a lamp is seen there, and how much light the lamps throw there.
/// Everything is uploaded and freed in the call. 0 = done, -1 = error or not ready
/// ([`super::duo_last_error`]).
///
/// # Safety
/// As [`duo_outlook_status`]; an OpenGL context (3.3 core or newer, or GLES 3) is current and
/// `loader` returns its functions; `rgba` points at `w * h * 8` writable bytes and `view` at a
/// `DuoOutlookView`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_outlook_draw(
    o: *mut DuoOutlook,
    loader: DuoGlLoader,
    user: *mut c_void,
    rgba: *mut u8,
    w: c_int,
    h: c_int,
    view: *mut DuoOutlookView,
) -> c_int {
    if rgba.is_null() || view.is_null() {
        set_error("rgba or view is null");
        return -1;
    }
    // SAFETY: our caller's promise.
    let Some(outlook) = (unsafe { o.as_mut() }).and_then(|o| o.worker.loaded()) else {
        set_error("the view isn't ready");
        return -1;
    };
    if size_of(w, h).is_none() {
        return -1;
    }
    // SAFETY: our caller's promise: the context is current, and `loader` is its.
    let Some(gl) = (unsafe { gl_context(loader, user) }) else { return -1 };
    match outlook.draw(&gl, (w, h)) {
        Ok((picture, v)) => {
            // SAFETY: `picture` holds exactly w * h * 8 bytes, and so does `rgba`; `view` is a
            // `DuoOutlookView` to write (our caller's promise).
            unsafe {
                ptr::copy_nonoverlapping(picture.as_ptr(), rgba, picture.len());
                *view = DuoOutlookView {
                    eye: v.eye,
                    axes: v.axes,
                    scale: v.scale,
                    range: [v.near, v.far],
                    zone: outlook.zone as c_int,
                    blown: [
                        outlook.blown.leaves,
                        outlook.blown.petals,
                        outlook.blown.sand,
                        outlook.blown.snow,
                    ]
                    .map(|l| [l.colour[0], l.colour[1], l.colour[2], l.share]),
                    tints: outlook.blown.tints,
                    plenty: outlook.blown.plenty,
                };
            }
            0
        }
        Err(e) => {
            set_error(e);
            -1
        }
    }
}

/// Frees it (waits for its thread if it still reads). Null is ignored.
///
/// # Safety
/// `o` is null or a live pointer from [`duo_outlook_load`]; it isn't used after.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_outlook_free(o: *mut DuoOutlook) {
    if !o.is_null() {
        // SAFETY: made by Box::into_raw in duo_outlook_load, given back once.
        drop(unsafe { Box::from_raw(o) });
    }
}

// the header's DUO_LAYOUT checks say the same
const _: () =
    assert!(std::mem::size_of::<DuoOutlookDoor>() == 28 && std::mem::size_of::<DuoOutlookView>() == 184);
