//! The store file's optional section 0x8005 since (4c-3b branch 3: crate::since; its layout in
//! the parent module's notes). The counts are news, not goods: the section never refuses the
//! file. A body that doesn't read whole is dropped (the counts start again); a line that doesn't
//! read (a kind this version doesn't know, a count of 0, the same line twice) is dropped alone.

use super::{FileError, Reader, Writer, read_whole};
use crate::since::{Line, Since};

/// Its flags byte: bit 0, the Crates were full.
const FLAG_CRATES_FULL: u8 = 1;
/// Lines read at most (far past the catalog's kinds: a damaged count can't make the reader loop
/// for long).
const LINES_MAX: u16 = 1024;

/// Section 0x8005's body (`None`: the counts as an island opens them, from 0 with nothing
/// counted: no section, so every file from before it writes back byte for byte).
pub(super) fn since(since: &Since) -> Option<Vec<u8>> {
    if *since == Since::default() {
        return None;
    }
    let mut w = Writer::default();
    w.u64(since.from);
    w.u8(if since.crates_full { FLAG_CRATES_FULL } else { 0 });
    w.len16(since.lines.len());
    for (&line, &count) in &since.lines {
        let (kind, what) = line.to_file();
        w.u8(kind);
        w.u16(what);
        w.u32(count);
    }
    Some(w.0)
}

/// Section 0x8005, as far as it reads (never an error: see the module's notes).
pub(super) fn read_since(body: &[u8]) -> Since {
    read_whole(body, read_lines).unwrap_or_default()
}

fn read_lines(r: &mut Reader) -> Result<Since, FileError> {
    let mut since = Since::starting(r.u64()?);
    since.crates_full = r.u8()? & FLAG_CRATES_FULL != 0;
    let n = r.u16()?;
    if n > LINES_MAX {
        return Err(FileError::Invalid("since: too many lines"));
    }
    for _ in 0..n {
        let (kind, what, count) = (r.u8()?, r.u16()?, r.u32()?);
        let Some(line) = Line::from_file(kind, what).filter(|_| count > 0) else { continue };
        // (the same line twice: the first kept)
        since.lines.entry(line).or_insert(count);
    }
    Ok(since)
}
