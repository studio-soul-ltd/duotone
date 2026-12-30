//! The cart's ROM bytes lent to loaders on other threads (`duo_rom_lease_*`; docs/POCKET_DIMENSION.md
//! "Built: the island screen"): the app makes one lease per cart on the thread that owns the cart,
//! hands a share to each loader, and ends the lease before the cart goes. Ending waits for any
//! loader still reading (never for the app's other threads) and makes later reads fail with
//! [`CART_GONE`], so a loader never reads a freed ROM, and nothing is copied (the ROM is ~300 MB;
//! the island alone reads ~80 MB of it).
//!
//! ```c
//! DuoRomLease* cart = duo_rom_lease_new(rom, len);        // the emulator thread, the cart there
//! DuoRomLease* share = duo_rom_lease_share(cart);         // to a loader (duo_island_load)
//! duo_rom_lease_drop(share);                              // the loader's owner is done with it
//! duo_rom_lease_end(cart);                                // before the cart goes: waits for readers
//! ```

use std::ffi::c_int;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard};

use super::set_error;
use super::worker::RomBytes;

/// What a read says when the lease has ended (the cart went).
pub(crate) const CART_GONE: &str = "the cart has gone";

/// A share of a cart's lease, as C sees it (opaque).
pub struct DuoRomLease(Arc<Lease>);

/// The shared side.
pub(crate) struct Lease {
    bytes: RomBytes,
    /// `true` while the bytes may be read. A reader holds the read lock while it reads; ending
    /// takes the write lock (so it waits for readers) and sets it `false`.
    ///
    /// Rust note: a `RwLock` lets many readers in at once, or one writer alone.
    live: RwLock<bool>,
    /// Set as ending begins, before it waits: a loader checks it between its stages, so it lets go
    /// soon instead of finishing everything it would read.
    ending: AtomicBool,
}

// SAFETY: the bytes are only read, and only through `Lease::read`, which holds the read lock;
// the C side promises they stay valid until `duo_rom_lease_end` has returned, and ending takes the
// write lock first (so it waits for every reader) and leaves the lease unreadable. The lock and
// the flag are themselves safe to share.
unsafe impl Send for Lease {}
// SAFETY: as `Send` above: shared reads of bytes nobody writes, behind the lock.
unsafe impl Sync for Lease {}

/// A loader's hold on the bytes: they stay valid while it exists.
pub(crate) struct Reading<'a> {
    lease: &'a Lease,
    _held: RwLockReadGuard<'a, bool>,
}

impl Reading<'_> {
    /// The ROM's bytes.
    pub(crate) fn bytes(&self) -> &[u8] {
        self.lease.bytes.bytes()
    }

    /// `Err(CART_GONE)` once the lease has begun to end (a loader asks between its stages).
    pub(crate) fn still(&self) -> Result<(), String> {
        if self.lease.ending.load(Ordering::Relaxed) { Err(CART_GONE.into()) } else { Ok(()) }
    }
}

impl Lease {
    /// Holds the bytes for reading; `Err(CART_GONE)` when the lease has ended.
    pub(crate) fn read(&self) -> Result<Reading<'_>, String> {
        // (a reader that panicked can't have broken a `bool`: a poisoned lock is still read)
        let held = self.live.read().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !*held || self.ending.load(Ordering::Relaxed) {
            return Err(CART_GONE.into());
        }
        Ok(Reading { lease: self, _held: held })
    }

    fn end(&self) {
        self.ending.store(true, Ordering::Relaxed);
        *self.live.write().unwrap_or_else(std::sync::PoisonError::into_inner) = false;
    }
}

impl DuoRomLease {
    /// The shared lease behind this share (a loader keeps its own `Arc`).
    pub(crate) fn lease(&self) -> Arc<Lease> {
        Arc::clone(&self.0)
    }
}

/// A new lease on the `len` ROM bytes at `rom`: the first share (the cart's owner keeps it, and
/// ends it with [`duo_rom_lease_end`]). Null for a null `rom` or a `len` of 0
/// ([`super::duo_last_error`]).
///
/// # Safety
/// `rom` points at `len` readable bytes that stay valid and unchanged until
/// [`duo_rom_lease_end`] has returned for this lease.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_rom_lease_new(rom: *const u8, len: usize) -> *mut DuoRomLease {
    if rom.is_null() || len == 0 {
        set_error("rom is null or len is 0");
        return std::ptr::null_mut();
    }
    // SAFETY: our caller's promise: valid until the lease has ended, and every read holds the
    // lease's read lock, which ending waits for (`Lease::read`, `Lease::end`).
    let bytes = unsafe { RomBytes::new(rom, len) };
    let lease = Lease { bytes, live: RwLock::new(true), ending: AtomicBool::new(false) };
    Box::into_raw(Box::new(DuoRomLease(Arc::new(lease))))
}

/// Another share of `lease`'s lease (for a loader's owner; drop it with [`duo_rom_lease_drop`]).
/// Null for a null `lease`.
///
/// # Safety
/// `lease` is null or a share not yet dropped or ended.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_rom_lease_share(lease: *const DuoRomLease) -> *mut DuoRomLease {
    // SAFETY: null or a live share (our caller's promise).
    match unsafe { lease.as_ref() } {
        Some(l) => Box::into_raw(Box::new(DuoRomLease(l.lease()))),
        None => std::ptr::null_mut(),
    }
}

/// 1 = `a` and `b` are shares of one lease (what was built from the one is right for the other), else 0.
///
/// # Safety
/// `a` and `b` are null or shares not yet dropped or ended.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_rom_lease_same(a: *const DuoRomLease, b: *const DuoRomLease) -> c_int {
    // SAFETY: null or live shares (our caller's promise).
    let (a, b) = unsafe { (a.as_ref(), b.as_ref()) };
    c_int::from(a.zip(b).is_some_and(|(a, b)| Arc::ptr_eq(&a.0, &b.0)))
}

/// Lets go of a share (the lease lives on while others hold it). Null is ignored.
///
/// # Safety
/// `lease` is null or a share not yet dropped or ended; it isn't used after.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_rom_lease_drop(lease: *mut DuoRomLease) {
    if !lease.is_null() {
        // SAFETY: made by Box::into_raw here, given back once (our caller's promise).
        drop(unsafe { Box::from_raw(lease) });
    }
}

/// Ends the lease (call it before the bytes go): waits for any loader reading them, then every
/// later read of every share fails ("the cart has gone"); `lease` is dropped too. Null is ignored.
///
/// # Safety
/// `lease` is null or a share not yet dropped or ended; it isn't used after.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_rom_lease_end(lease: *mut DuoRomLease) {
    if lease.is_null() {
        return;
    }
    // SAFETY: made by Box::into_raw here, given back once (our caller's promise).
    let share = unsafe { Box::from_raw(lease) };
    share.0.end();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_after_the_end_fails() {
        let rom = [7u8; 16];
        // SAFETY: `rom` outlives the lease, which is ended below.
        unsafe {
            let cart = duo_rom_lease_new(rom.as_ptr(), rom.len());
            let share = duo_rom_lease_share(cart);
            let lease = (*share).lease();
            assert_eq!(lease.read().unwrap().bytes(), &rom[..]);
            duo_rom_lease_end(cart);
            assert_eq!(lease.read().err().as_deref(), Some(CART_GONE));
            duo_rom_lease_drop(share);
        }
    }

    #[test]
    fn a_new_cart_at_the_same_address_is_another_lease() {
        let rom = [7u8; 16];
        // SAFETY: `rom` outlives both leases, which are ended below.
        unsafe {
            let first = duo_rom_lease_new(rom.as_ptr(), rom.len());
            let share = duo_rom_lease_share(first);
            assert_eq!(duo_rom_lease_same(first, share), 1);
            duo_rom_lease_end(first);
            let second = duo_rom_lease_new(rom.as_ptr(), rom.len());
            assert_eq!(duo_rom_lease_same(second, share), 0);
            assert_eq!(duo_rom_lease_same(second, std::ptr::null()), 0);
            duo_rom_lease_drop(share);
            duo_rom_lease_end(second);
        }
    }

    #[test]
    fn ending_waits_for_the_reader() {
        let rom = [1u8; 16];
        // SAFETY: `rom` outlives the lease: it is ended (and the reader done) before the end.
        let cart = unsafe { duo_rom_lease_new(rom.as_ptr(), rom.len()) };
        // SAFETY: `cart` is a live share.
        let lease = unsafe { (*cart).lease() };
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let reader = std::thread::spawn(move || {
            let reading = lease.read().unwrap();
            held_tx.send(()).unwrap();
            // the ender can't finish while this holds the bytes: it says so, and waits
            while reading.still().is_ok() {
                std::thread::yield_now();
            }
            reading.bytes().len()
        });
        held_rx.recv().unwrap();
        // Rust note: a raw pointer isn't `Send`; its address is, and the share is used once.
        let cart = cart as usize;
        let ender = std::thread::spawn(move || {
            let cart = cart as *mut DuoRomLease;
            // SAFETY: the live share made above, ended once.
            unsafe { duo_rom_lease_end(cart) };
        });
        assert_eq!(reader.join().unwrap(), 16);
        ender.join().unwrap();
    }
}
