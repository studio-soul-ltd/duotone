//! The game's screen parts and fonts for the app's own menus (`duo_screen_art_*`): read from the
//! player's ROM file into memory by `duo_ondevice::screen_art`; docs/UI_LOOK_BUILD.md.
//!
//! ```c
//! DuoScreenArt* art = duo_screen_art_open("…/Duotone.nds");               // some milliseconds
//! int w = 0, h = 0;                                                       // its own size
//! DuoTone tones[] = {{"face", 0xFF215A9C}};
//! duo_screen_art_part(art, "xmenu.tile", tones, 1, &w, &h, NULL, 0);      // how big is that?
//! duo_screen_art_part(art, "xmenu.tile", tones, 1, &w, &h, pixels, w * h);
//! duo_screen_art_free(art);
//! ```
//!
//! Once open it never changes: any thread may ask it, several at once.

use std::ffi::{c_char, c_int};
use std::path::Path;

use duo_ondevice::screen_art::{Face, ScreenArt};

use super::{arg, set_error, to_c};

/// The parts and fonts of one ROM, as C sees them (opaque).
pub struct DuoScreenArt(pub(crate) ScreenArt);

/// Another colour (0xAARRGGBB) for one of a part's roles (the names in src/ui/parts.json).
#[repr(C)]
pub struct DuoTone {
    pub role: *const c_char,
    pub colour: u32,
}

/// One letter: how it stands in a line, and its cell's pixels.
#[repr(C)]
pub struct DuoGlyph {
    /// blank columns before it, its width, the distance to the next letter
    pub left: u8,
    pub width: u8,
    pub advance: u8,
    /// the cell's size: `wide * high` of `shades` are used, row by row
    pub wide: u8,
    pub high: u8,
    /// 0 clear, 1 letter, 2 shadow
    pub shades: [u8; 256],
}

// (the C side's layouts, duo_engine.h, say the same)
const _: () = assert!(size_of::<DuoTone>() == 2 * size_of::<usize>() && size_of::<DuoGlyph>() == 261);

/// Reads every part and font from the ROM file. Never fails: what can't be read is named by
/// [`duo_screen_art_report`] (a missing ROM: all of it). Null only for a null or non-UTF-8 path.
///
/// # Safety
/// `rom_path` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_screen_art_open(rom_path: *const c_char) -> *mut DuoScreenArt {
    // SAFETY: our caller's promise.
    let Some(rom) = (unsafe { arg(rom_path, "rom_path") }) else { return std::ptr::null_mut() };
    Box::into_raw(Box::new(DuoScreenArt(ScreenArt::open(Path::new(rom)))))
}

/// Null is ignored.
///
/// # Safety
/// `art` is null or came from [`duo_screen_art_open`]; it isn't used after.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_screen_art_free(art: *mut DuoScreenArt) {
    if !art.is_null() {
        // SAFETY: made by Box::into_raw here, given back once (our caller's promise).
        drop(unsafe { Box::from_raw(art) });
    }
}

/// How many names are missing (0 = everything is there); -1 for a null `art`.
///
/// # Safety
/// `art` is null or came from [`duo_screen_art_open`] and isn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_screen_art_missing(art: *const DuoScreenArt) -> c_int {
    // SAFETY: our caller's promise.
    unsafe { art.as_ref() }.map_or(-1, |art| art.0.missing().len() as c_int)
}

/// `{"parts": how many, "bytes": in memory, "missing": {name: why}, "without": {name: why}}` (without: the
/// pictures of 3D models a screen can do without, [`ScreenArt::without`]). Free with
/// [`super::duo_string_free`]; null for a null `art`.
///
/// # Safety
/// As [`duo_screen_art_missing`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_screen_art_report(art: *const DuoScreenArt) -> *mut c_char {
    // SAFETY: our caller's promise.
    let Some(DuoScreenArt(art)) = (unsafe { art.as_ref() }) else { return std::ptr::null_mut() };
    let report = serde_json::json!({
        "parts": art.count(), "bytes": art.bytes(), "missing": art.missing(), "without": art.without(),
    });
    to_c(report.to_string())
}

/// A part in the size `*wide` x `*high` (0 x 0 = its own, which is written back), with `tones` instead
/// of the game's colours for those roles. The pixels (0xAARRGGBB, rows top to bottom) go to `out`;
/// with `out` null only the size is given. 1 = done; 0 = not, and `duo_last_error` says why: no such
/// part, a size it can't be made in, a role it hasn't got, or `cap` is too small.
///
/// # Safety
/// `art` as in [`duo_screen_art_missing`]; `name` and each tone's `role` are null or NUL-terminated;
/// `tones` points at `tone_count` tones (or is null with 0); `wide` and `high` point at writable ints;
/// `out` points at `cap` writable values, or is null (then `cap` isn't read).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_screen_art_part(
    art: *const DuoScreenArt,
    name: *const c_char,
    tones: *const DuoTone,
    tone_count: usize,
    wide: *mut c_int,
    high: *mut c_int,
    out: *mut u32,
    cap: usize,
) -> c_int {
    // SAFETY: our caller's promises, for this and every line below that names one.
    let (art, name) = unsafe { (art.as_ref(), arg(name, "name")) };
    // SAFETY: as above.
    let (wide, high) = unsafe { (wide.as_mut(), high.as_mut()) };
    let (Some(DuoScreenArt(art)), Some(name), Some(wide), Some(high)) = (art, name, wide, high) else {
        return 0;
    };
    let size = match (*wide, *high) {
        (0, 0) => None,
        // (below nothing: no part can be made that small)
        (w, h) => Some((usize::try_from(w).unwrap_or(0), usize::try_from(h).unwrap_or(0))),
    };
    let drawn = art.size(name, size).and_then(|(w, h)| {
        (*wide, *high) = (w as c_int, h as c_int);
        if out.is_null() {
            return Ok(());
        }
        if cap < w * h {
            return Err(format!("{name}: {w} x {h} pixels don't fit in {cap}"));
        }
        let tones = if tones.is_null() {
            &[]
        } else {
            // SAFETY: as above: not null, so it points at `tone_count` tones.
            unsafe { std::slice::from_raw_parts(tones, tone_count) }
        };
        let tones: Vec<(&str, u32)> = tones
            .iter()
            .map(|t| {
                // SAFETY: as above.
                let role = unsafe { arg(t.role, "role") };
                Ok((role.ok_or(format!("{name}: a role is null or isn't UTF-8"))?, t.colour))
            })
            .collect::<Result<_, String>>()?;
        let picture = art.part(name, size, &tones)?;
        // SAFETY: `out` has room for `cap` values, and there are no more than that; the picture was
        // made just now, so the two don't overlap.
        unsafe { std::ptr::copy_nonoverlapping(picture.pixels.as_ptr(), out, picture.pixels.len()) };
        Ok(())
    });
    match drawn {
        Ok(()) => 1,
        Err(why) => {
            set_error(why);
            0
        }
    }
}

/// The letter `letter` (a Unicode character) of a font: `face` 0 = the dialogue's (12 x 15), 1 = the
/// small one (10 x 10), 2 = the outlined capitals (11 x 13). 1 = `out` is filled; 2 = filled with the font's
/// question mark, because it hasn't got the letter (₽, ▶ and ◀ are in every font); 0 = no such face, or the
/// font is missing.
///
/// # Safety
/// `art` as in [`duo_screen_art_missing`]; `out` is null or points at a writable [`DuoGlyph`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_screen_art_glyph(
    art: *const DuoScreenArt,
    face: c_int,
    letter: u32,
    out: *mut DuoGlyph,
) -> c_int {
    // SAFETY: our caller's promise.
    let Some(DuoScreenArt(art)) = (unsafe { art.as_ref() }) else { return 0 };
    let face = usize::try_from(face).ok().and_then(|f| Face::ALL.get(f));
    let letter = char::from_u32(letter).unwrap_or(char::REPLACEMENT_CHARACTER);
    let Some((face, glyph)) =
        face.and_then(|face| Some((*face, art.glyph(*face, letter)?))).filter(|_| !out.is_null())
    else {
        return 0;
    };
    let mut shades = [0; 256];
    // (a font's cell is at most 16 x 16: the reader takes no other)
    shades[..glyph.shades.len()].copy_from_slice(&glyph.shades);
    let glyph = DuoGlyph {
        left: glyph.left,
        width: glyph.width,
        advance: glyph.advance,
        wide: glyph.wide,
        high: glyph.high,
        shades,
    };
    // Rust note: `write` puts it there without a `&mut` first: what C++ gives here isn't filled in yet,
    // and a Rust reference may only point at a finished value.
    // SAFETY: not null, and our caller promises a writable DuoGlyph.
    unsafe { out.write(glyph) };
    if art.has_letter(face, letter) { 1 } else { 2 }
}

#[cfg(test)]
mod tests {
    use std::ffi::CStr;
    use std::ptr::{null, null_mut};

    use super::*;
    use duo_ondevice::screen_art::toy;

    fn error() -> String {
        // SAFETY: duo_last_error gives a NUL-terminated string that stands until the next call.
        unsafe { CStr::from_ptr(crate::duo_last_error()) }.to_str().unwrap().to_string()
    }

    const NO_GLYPH: DuoGlyph = DuoGlyph { left: 0, width: 0, advance: 0, wide: 0, high: 0, shades: [9; 256] };

    #[test]
    fn without_a_rom_everything_is_missing_and_nothing_breaks() {
        let mut glyph = NO_GLYPH;
        let (mut wide, mut high) = (252, 50);
        // SAFETY: C strings and live places, as each call asks.
        unsafe {
            let art = duo_screen_art_open(c"/no/such.nds".as_ptr());
            assert!(duo_screen_art_missing(art) > 0);
            let report = duo_screen_art_report(art);
            assert!(CStr::from_ptr(report).to_str().unwrap().contains("xmenu.tile"));
            super::super::duo_string_free(report);
            assert_eq!(
                duo_screen_art_part(
                    art,
                    c"xmenu.tile".as_ptr(),
                    null(),
                    0,
                    &mut wide,
                    &mut high,
                    null_mut(),
                    0
                ),
                0
            );
            assert!(error().starts_with("xmenu.tile is missing: "), "{}", error());
            assert_eq!(duo_screen_art_glyph(art, 0, 'A' as u32, &mut glyph), 0);
            duo_screen_art_free(art);
        }
    }

    #[test]
    fn nothing_given_is_no_answer() {
        let (mut wide, mut high, mut glyph) = (0, 0, NO_GLYPH);
        // SAFETY: every pointer is null or a live place.
        unsafe {
            assert!(duo_screen_art_open(null()).is_null());
            assert_eq!(duo_screen_art_missing(null()), -1);
            assert!(duo_screen_art_report(null()).is_null());
            duo_screen_art_free(null_mut());
            let art = Box::into_raw(Box::new(DuoScreenArt(toy::art("capi-null"))));
            let tile = c"tile".as_ptr();
            assert_eq!(duo_screen_art_part(null(), tile, null(), 0, &mut wide, &mut high, null_mut(), 0), 0);
            assert_eq!(duo_screen_art_part(art, null(), null(), 0, &mut wide, &mut high, null_mut(), 0), 0);
            assert_eq!(duo_screen_art_part(art, tile, null(), 0, null_mut(), &mut high, null_mut(), 0), 0);
            assert_eq!(duo_screen_art_part(art, tile, null(), 0, &mut wide, null_mut(), null_mut(), 0), 0);
            assert_eq!(duo_screen_art_glyph(null(), 0, 'A' as u32, &mut glyph), 0);
            assert_eq!(duo_screen_art_glyph(art, 0, 'A' as u32, null_mut()), 0);
            duo_screen_art_free(art);
        }
    }

    /// The toy ROM's tile: 3 x 2, its numbers 2 (the face), 3 (clear), 4.
    #[test]
    fn a_part_and_a_letter() {
        const FACE: u32 = 0xFF12_3456;
        let face = [DuoTone { role: c"face".as_ptr(), colour: FACE }];
        let wrong = [DuoTone { role: c"fase".as_ptr(), colour: FACE }];
        let nameless = [DuoTone { role: null(), colour: FACE }];
        let mut out = [7u32; 16];
        // SAFETY: C strings, live places, and no `cap` larger than `out`.
        unsafe {
            let art = Box::into_raw(Box::new(DuoScreenArt(toy::art("capi"))));
            assert_eq!(duo_screen_art_missing(art), 0);
            let mut ask =
                |name: &CStr, tones: &[DuoTone], (mut wide, mut high): (c_int, c_int), cap: Option<usize>| {
                    let to = if cap.is_some() { out.as_mut_ptr() } else { null_mut() };
                    let done = duo_screen_art_part(
                        art,
                        name.as_ptr(),
                        tones.as_ptr(),
                        tones.len(),
                        &mut wide,
                        &mut high,
                        to,
                        cap.unwrap_or(0),
                    );
                    (done, wide, high, out)
                };
            assert_eq!(ask(c"tile", &face, (0, 0), None), (1, 3, 2, [7; 16]), "only its size");
            let (done, wide, high, pixels) = ask(c"tile", &face, (5, 3), Some(15));
            assert_eq!((done, wide, high, pixels[15]), (1, 5, 3, 7), "15 pixels and no more");
            assert_eq!([pixels[0], pixels[1], pixels[3], pixels[5]], [FACE, 0, 0, FACE]);
            for (name, tones, size, cap, why) in [
                (c"tile", &face, (5, 3), 14, "don't fit"),
                (c"tile", &wrong, (0, 0), 16, "no role fase"),
                (c"tile", &nameless, (0, 0), 16, "a role is null"),
                (c"tile", &face, (2, 2), 16, "can't be made 2 x 2"),
                (c"tile", &face, (-1, 0), 16, "can't be made"),
                (c"tiel", &face, (0, 0), 16, "no part is called tiel"),
            ] {
                assert_eq!(ask(name, tones, size, Some(cap)).0, 0);
                assert!(error().contains(why), "{}, not {why}", error());
            }
            let mut glyph = NO_GLYPH;
            assert_eq!(duo_screen_art_glyph(art, 1, 'A' as u32, &mut glyph), 1);
            assert_eq!((glyph.left, glyph.width, glyph.advance, glyph.wide, glyph.high), (1, 4, 6, 4, 2));
            assert_eq!((glyph.shades[..8].to_vec(), glyph.shades[8]), (vec![1, 1, 1, 2, 1, 1, 2, 2], 0));
            assert_eq!(duo_screen_art_glyph(art, 1, 'B' as u32, &mut glyph), 2, "a stand-in");
            assert_eq!(duo_screen_art_glyph(art, 3, 'A' as u32, &mut glyph), 0, "no fourth font");
            duo_screen_art_free(art);
        }
    }
}
