//! What the scene handles (`duo_opening_*`, src/opening.rs; `duo_island_*`, src/island.rs;
//! `duo_room_*`, src/room.rs) share: loading on a thread of its own ([`Worker`]), the ROM's bytes handed to it
//! ([`RomBytes`]), and the app's OpenGL functions ([`DuoGlLoader`], [`gl_context`],
//! [`report`], [`size_of`]).

use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::thread::JoinHandle;

use flyview::gl::GlScene;
use flyview::glow;

use super::set_error;

/// What loading says when the handle was freed before it ended.
pub(crate) const CANCELLED: &str = "cancelled";

/// Where loading is.
///
/// Rust note: the worker *returns* what it made (`JoinHandle<T>`: `join` hands back the
/// closure's value, or an `Err` when the thread panicked), so there is nothing shared to lock,
/// and a panic on the worker comes back as a failure instead of a load that never ends.
pub(crate) enum Load<T> {
    /// The worker is reading.
    Running(JoinHandle<Result<T, String>>),
    /// Done: what it made.
    Ready(Box<T>),
    /// Done: why it failed.
    Failed(String),
}

/// A load on a thread of its own: how far it is, a way to stop it, and its result.
///
/// Dropping it (the handle's `_free`) tells the worker to stop and waits for it: at most the
/// stage it is in.
pub(crate) struct Worker<T> {
    /// How far loading is (0–100), written by the worker.
    progress: Arc<AtomicU8>,
    /// Set when the handle goes, to make the worker stop at its next stage.
    cancel: Arc<AtomicBool>,
    load: Load<T>,
}

/// The worker's side: says how far it is and whether to stop.
pub(crate) struct Stages<'a> {
    progress: &'a AtomicU8,
    cancel: &'a AtomicBool,
}

impl<'a> Stages<'a> {
    /// Says `percent` is done; `Err(CANCELLED)` if the handle has gone meanwhile.
    pub(crate) fn reached(&self, percent: u8) -> Result<(), String> {
        self.progress.store(percent, Ordering::Relaxed);
        if self.cancel.load(Ordering::Relaxed) { Err(CANCELLED.to_string()) } else { Ok(()) }
    }

    /// Whether the handle is still there (for a long stage that can stop half way).
    pub(crate) fn wanted(&self) -> bool {
        !self.cancel.load(Ordering::Relaxed)
    }

    /// Stages for a test (or a load on the caller's own thread).
    #[cfg(test)]
    pub(crate) fn of(progress: &'a AtomicU8, cancel: &'a AtomicBool) -> Stages<'a> {
        Stages { progress, cancel }
    }
}

impl<T: Send + 'static> Worker<T> {
    /// Starts `job` on a thread called `name` (an `Err` only when no thread could be started).
    ///
    /// Rust note: `impl FnOnce(..) + Send + 'static` is "a closure that runs once, may move to
    /// another thread and borrows nothing that could end before it does".
    pub(crate) fn start(
        name: &str,
        job: impl FnOnce(&Stages) -> Result<T, String> + Send + 'static,
    ) -> Result<Worker<T>, String> {
        let progress = Arc::new(AtomicU8::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        // Rust note: `Arc::clone` makes another handle on the same shared value: the worker
        // gets its own (moved into the closure), the handle keeps the first.
        let (p, c) = (Arc::clone(&progress), Arc::clone(&cancel));
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || {
            let made = job(&Stages { progress: &p, cancel: &c });
            p.store(100, Ordering::Relaxed);
            made
        });
        match thread {
            Ok(t) => Ok(Worker { progress, cancel, load: Load::Running(t) }),
            Err(e) => Err(format!("couldn't start a thread: {e}")),
        }
    }
}

impl<T> Worker<T> {
    /// A handle already done (for tests).
    #[cfg(test)]
    pub(crate) fn done(load: Load<T>) -> Worker<T> {
        Worker { progress: Arc::new(AtomicU8::new(100)), cancel: Arc::new(AtomicBool::new(false)), load }
    }

    /// Joins the worker if it has finished (a panic there becomes a failure).
    pub(crate) fn settle(&mut self) {
        if !matches!(&self.load, Load::Running(h) if h.is_finished()) {
            return;
        }
        // Rust note: `mem::replace` puts a stand-in in the field and hands back what was
        // there, so the `JoinHandle` can be moved out (joining takes it by value).
        let Load::Running(h) = std::mem::replace(&mut self.load, Load::Failed(String::new())) else {
            return;
        };
        self.load = match h.join() {
            Ok(Ok(l)) => Load::Ready(Box::new(l)),
            Ok(Err(e)) => Load::Failed(e),
            Err(_) => Load::Failed("the loading thread stopped (a bug: it panicked)".into()),
        };
    }

    /// What was loaded (`None` while loading or after a failure).
    pub(crate) fn loaded(&mut self) -> Option<&mut T> {
        self.settle();
        match &mut self.load {
            Load::Ready(l) => Some(l),
            _ => None,
        }
    }

    /// How far loading is, 0–100.
    pub(crate) fn progress(&self) -> c_int {
        c_int::from(self.progress.load(Ordering::Relaxed))
    }

    /// 0 still loading, 1 ready, -1 failed (the worker is joined first when it has ended).
    pub(crate) fn status(&mut self) -> c_int {
        self.settle();
        match self.load {
            Load::Running(_) => 0,
            Load::Ready(_) => 1,
            Load::Failed(_) => -1,
        }
    }

    /// Why loading failed (`None` while loading or after success).
    pub(crate) fn error(&mut self) -> Option<&str> {
        self.settle();
        match &self.load {
            Load::Failed(e) => Some(e),
            _ => None,
        }
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Load::Running(h) = std::mem::replace(&mut self.load, Load::Failed(CANCELLED.into())) {
            let _ = h.join();
        }
    }
}

/// The ROM's bytes, handed to a worker.
pub(crate) struct RomBytes {
    at: *const u8,
    len: usize,
}

// SAFETY: the pointer is only read, and the C side promises the bytes stay valid and unchanged
// until the worker has ended (the `_load` functions' `# Safety`): the `_status` functions join
// the worker before they report anything but 0, and the `_free` functions join it.
unsafe impl Send for RomBytes {}

impl RomBytes {
    /// Keeps `len` bytes at `at` for a worker.
    ///
    /// # Safety
    /// `at` points at `len` readable bytes that stay valid and unchanged until the worker that
    /// gets them has ended.
    pub(crate) unsafe fn new(at: *const u8, len: usize) -> RomBytes {
        RomBytes { at, len }
    }

    /// The bytes.
    pub(crate) fn bytes(&self) -> &[u8] {
        // SAFETY: `RomBytes::new`'s promise: `len` readable bytes that stay put while the worker
        // holding this runs (and it is only ever used there).
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

/// The app's way of finding an OpenGL function by name (Qt's `getProcAddress`, `eglGetProcAddress`):
/// `loader(name, user)`.
pub type DuoGlLoader = Option<unsafe extern "C" fn(name: *const c_char, user: *mut c_void) -> *const c_void>;

/// The OpenGL functions of the context current now, found through `loader` (`None` and an
/// error for a null loader).
///
/// # Safety
/// An OpenGL context (3.3 core or newer, or GLES 3) is current on this thread, and `loader`
/// returns its functions (or null) for any name; `user` is passed to it as it is.
pub(crate) unsafe fn gl_context(loader: DuoGlLoader, user: *mut c_void) -> Option<glow::Context> {
    let Some(loader) = loader else {
        set_error("loader is null");
        return None;
    };
    // SAFETY: the context is current and `loader` returns its functions (the caller's promise);
    // each name is a NUL-terminated string that lives for the call.
    Some(unsafe {
        glow::Context::from_loader_function(|name| {
            let name = CString::new(name).unwrap_or_default();
            loader(name.as_ptr(), user)
        })
    })
}

/// Takes the renderer's errors from this call (so one failure doesn't fail every later call)
/// and says them: 0 none, -1 some ([`super::duo_last_error`]).
pub(crate) fn report(scene: &mut GlScene) -> c_int {
    let errors = std::mem::take(&mut scene.errors);
    if errors.is_empty() {
        0
    } else {
        set_error(errors.join("; "));
        -1
    }
}

/// Checks a picture size from C: both above 0.
pub(crate) fn size_of(w: c_int, h: c_int) -> Option<(u32, u32)> {
    match (u32::try_from(w), u32::try_from(h)) {
        (Ok(w), Ok(h)) if w > 0 && h > 0 => Some((w, h)),
        _ => {
            set_error(format!("{w} x {h}: w and h must be above 0"));
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_on_the_worker_is_a_failure_not_a_load_for_ever() {
        let worker = std::thread::spawn(|| -> Result<u8, String> { panic!("a bug") });
        while !worker.is_finished() {
            std::thread::yield_now();
        }
        let mut w = Worker::done(Load::Running(worker));
        assert!(w.loaded().is_none());
        assert_eq!(w.status(), -1);
        assert!(w.error().is_some_and(|e| e.contains("panicked")));
    }

    #[test]
    fn a_worker_hands_back_what_it_made() {
        let mut w = Worker::start("test", |s| {
            s.reached(50)?;
            Ok(7u8)
        })
        .unwrap();
        while w.status() == 0 {
            std::thread::yield_now();
        }
        assert_eq!(w.progress(), 100);
        assert_eq!(w.loaded().copied(), Some(7));
    }

    #[test]
    fn a_dropped_worker_is_told_to_stop() {
        // a load that would never end by itself: only the stop ends it (else the drop hangs)
        let w = Worker::start("test", |s| -> Result<u8, String> {
            loop {
                s.reached(10)?;
                std::thread::yield_now();
            }
        })
        .unwrap();
        drop(w);
    }
}
