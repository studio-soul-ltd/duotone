//! The on-device files' C API (`duo_ondevice_*`): the first-start screen asks the library to
//! make the ROM-made files (battle_data.tsv, the icons, the save screen's Kyurem) from the
//! player's Duotone.nds, and shows how far it has got (engine/ondevice, docs/ON_DEVICE_FILES.md).
//!
//! ```c
//! char* v = duo_ondevice_check_rom("…/Pokemon Black 2.nds");   // on a thread: reads 512 MB
//! // {"ok":true,"code":"IREO","title":"…","convert":null} or {"ok":false,"message":"…"}
//! if (duo_ondevice_needed(rom, out)) {
//!     DuoOnDevice* job = duo_ondevice_start(rom, out);           // works on its own thread
//!     while (duo_ondevice_state(job) == 0) { show(duo_ondevice_progress(job), step); … }
//!     if (duo_ondevice_state(job) < 0) show(duo_ondevice_error(job));
//!     duo_ondevice_free(job);
//! }
//! ```

use std::ffi::{c_char, c_int};
use std::path::PathBuf;
use std::ptr;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use duo_ondevice::check::{self, Conversion, KNOWN, Verdict};
use duo_ondevice::{Progress, Summary};

use super::{arg, set_error, to_c};

/// A job making the files, as C sees it (opaque).
pub struct DuoOnDevice {
    progress: Arc<Progress>,
    /// None while it runs; then what came of it
    result: Arc<Mutex<Option<Result<Summary, String>>>>,
    thread: Option<JoinHandle<()>>,
}

/// What a file's first bytes and its size alone say, before it is read whole or copied (the
/// first start's file picker: on Android the picked file is a `content://` name only the app's
/// Qt side can open, so it hands over the bytes). `header` = the first `len` bytes (16 are
/// enough), `size` = the file's length. JSON: `{"ok":false,"message":…}` when it can't be a ROM
/// the app takes (a zip, a save file, White 2, a trimmed copy …: one line for the player), else
/// `{"ok":true}` (then [`duo_ondevice_check_rom`] decides). Free with [`super::duo_string_free`].
///
/// # Safety
/// `header` points at `len` readable bytes (or is null with `len` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_check_header(header: *const u8, len: usize, size: u64) -> *mut c_char {
    let bytes: &[u8] = if header.is_null() || len == 0 {
        &[]
    } else {
        // SAFETY: the caller promises `len` readable bytes at `header`.
        unsafe { std::slice::from_raw_parts(header, len) }
    };
    let json = match check::check_header(bytes, size) {
        Some(Verdict::Refused(message)) => serde_json::json!({"ok": false, "message": message}),
        _ => serde_json::json!({"ok": true}),
    };
    to_c(json.to_string())
}

/// Is the file at `path` a ROM the app takes (a clean US Black 2, IREO)? Reads the whole file
/// (1–3 s on a phone): call it on a thread. JSON: `{"ok":true,"code":"IREO","title":…,
/// "convert":null}` (`convert` = the conversion patch's name when one is needed first), or
/// `{"ok":false,"message":…}` in words for the player. Null on a bad argument. Free with
/// [`super::duo_string_free`].
///
/// # Safety
/// `path` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_check_rom(path: *const c_char) -> *mut c_char {
    // SAFETY: passed on from our caller's promise.
    let Some(path) = (unsafe { arg(path, "path") }) else { return ptr::null_mut() };
    let json = match check::check(std::path::Path::new(path), |_| {}) {
        Ok(Verdict::Ok(i)) => {
            let k = &KNOWN[i];
            let convert = match k.conversion {
                Conversion::None => serde_json::Value::Null,
                Conversion::Patch(name) => name.into(),
            };
            serde_json::json!({"ok": true, "code": k.code, "title": k.title, "convert": convert})
        }
        Ok(Verdict::Refused(message)) => serde_json::json!({"ok": false, "message": message}),
        Err(e) => serde_json::json!({"ok": false, "message": e.0}),
    };
    to_c(json.to_string())
}

/// 1 when the files in `out_dir` are missing or were made from another ROM / an older app
/// (its stamp, `ondevice.stamp`), 0 when they're up to date, -1 on a bad argument.
///
/// # Safety
/// Both are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_needed(rom_path: *const c_char, out_dir: *const c_char) -> c_int {
    // SAFETY: passed on from our caller's promise.
    let (Some(rom), Some(out)) = (unsafe { arg(rom_path, "rom_path") }, unsafe { arg(out_dir, "out_dir") })
    else {
        return -1;
    };
    duo_ondevice::needed(rom.as_ref(), out.as_ref()) as c_int
}

/// Starts making the files from the built ROM `rom_path` (Duotone.nds) into `out_dir` (its
/// folder) on a thread of its own. Null on a bad argument. Free with [`duo_ondevice_free`].
///
/// # Safety
/// Both are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_start(
    rom_path: *const c_char,
    out_dir: *const c_char,
) -> *mut DuoOnDevice {
    // SAFETY: passed on from our caller's promise.
    let (Some(rom), Some(out)) = (unsafe { arg(rom_path, "rom_path") }, unsafe { arg(out_dir, "out_dir") })
    else {
        return ptr::null_mut();
    };
    let (rom, out) = (PathBuf::from(rom), PathBuf::from(out));
    let progress = Arc::new(Progress::default());
    let result = Arc::new(Mutex::new(None));
    // Rust note: `Arc` (a shared pointer counted across threads) lets the worker and the C side
    // both hold the progress and the result; `move` gives the closure its own clones.
    let (p, r) = (progress.clone(), result.clone());
    let thread = std::thread::Builder::new().name("duo-ondevice".into()).spawn(move || {
        let made = duo_ondevice::make_all(&rom, &out, &p).map_err(|e| e.0);
        *r.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(made);
    });
    match thread {
        Ok(t) => Box::into_raw(Box::new(DuoOnDevice { progress, result, thread: Some(t) })),
        Err(e) => {
            set_error(format!("couldn't start a thread: {e}"));
            ptr::null_mut()
        }
    }
}

/// Converts the C pointer back to a reference (None for null).
///
/// # Safety
/// `job` is null or a live pointer from [`duo_ondevice_start`].
unsafe fn job<'a>(job: *const DuoOnDevice) -> Option<&'a DuoOnDevice> {
    // SAFETY: the caller's promise.
    unsafe { job.as_ref() }
}

/// How far the job is, 0–100 (-1 for null).
///
/// # Safety
/// `j` is null or a live pointer from [`duo_ondevice_start`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_progress(j: *const DuoOnDevice) -> c_int {
    // SAFETY: passed on.
    unsafe { job(j) }.map_or(-1, |j| j.progress.percent() as c_int)
}

/// 0 still working, 1 done, -1 failed (or null).
///
/// # Safety
/// `j` is null or a live pointer from [`duo_ondevice_start`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_state(j: *const DuoOnDevice) -> c_int {
    // SAFETY: passed on.
    let Some(j) = (unsafe { job(j) }) else { return -1 };
    match &*j.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
        None => 0,
        Some(Ok(_)) => 1,
        Some(Err(_)) => -1,
    }
}

/// The step it's on, in words ("Pokémon icons"). Free with [`super::duo_string_free`].
///
/// # Safety
/// `j` is null or a live pointer from [`duo_ondevice_start`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_step(j: *const DuoOnDevice) -> *mut c_char {
    // SAFETY: passed on.
    unsafe { job(j) }.map_or(ptr::null_mut(), |j| to_c(j.progress.step()))
}

/// Why it failed (null while working or after success). Free with [`super::duo_string_free`].
///
/// # Safety
/// `j` is null or a live pointer from [`duo_ondevice_start`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_error(j: *const DuoOnDevice) -> *mut c_char {
    // SAFETY: passed on.
    let Some(j) = (unsafe { job(j) }) else { return ptr::null_mut() };
    match &*j.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
        Some(Err(e)) => to_c(e.clone()),
        _ => ptr::null_mut(),
    }
}

/// What was made, as JSON (`{"tsv_lines":…,"pokemon_icons":…,"kyurem":true,…}`); null until done.
/// Free with [`super::duo_string_free`].
///
/// # Safety
/// `j` is null or a live pointer from [`duo_ondevice_start`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_summary(j: *const DuoOnDevice) -> *mut c_char {
    // SAFETY: passed on.
    let Some(j) = (unsafe { job(j) }) else { return ptr::null_mut() };
    match &*j.result.lock().unwrap_or_else(std::sync::PoisonError::into_inner) {
        Some(Ok(s)) => to_c(
            serde_json::json!({
                "tsv_lines": s.tsv_lines, "pokemon_icons": s.pokemon_icons, "item_icons": s.item_icons,
                "type_icons": s.type_icons, "kyurem": s.kyurem, "roar": s.roar, "chasm": s.chasm, "cry": s.cry,
            })
            .to_string(),
        ),
        _ => ptr::null_mut(),
    }
}

/// Frees a job (null is ignored). If it's still working, waits for it to finish first.
///
/// # Safety
/// `j` is null or came from [`duo_ondevice_start`] and wasn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_ondevice_free(j: *mut DuoOnDevice) {
    if j.is_null() {
        return;
    }
    // SAFETY: it came from Box::into_raw in duo_ondevice_start and is freed only once.
    let mut job = unsafe { Box::from_raw(j) };
    if let Some(t) = job.thread.take() {
        let _ = t.join();
    }
}
