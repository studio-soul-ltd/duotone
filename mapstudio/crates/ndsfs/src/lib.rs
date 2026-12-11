//! Reading the DS ROM's file system and NARC archives, from the user's own Black 2 ROM.
//!
//! A DS ROM ("cartridge image") starts with a 512-byte header. Two of its fields point at the
//! file system: the **FNT** (file name table: the folder tree and every file's name) and the
//! **FAT** (file allocation table: where each file's bytes start and end in the ROM). Most of
//! Black 2's data files are **NARC**s: small archives holding many numbered files (`a/0/0/8` =
//! every map file, for example).
//!
//! We only ever *read* the ROM. Never write one, copy one anywhere, or commit anything made from
//! one (see mapstudio/README.md).
//!
//! ```no_run
//! let rom = ndsfs::Rom::open(&ndsfs::default_rom_path().unwrap()).unwrap();
//! let maps = rom.narc("a/0/0/8").unwrap();
//! println!("{} map files", maps.files.len());
//! ```
//!
//! [`Rom::open`] reads the whole file into memory (the editor and the tools). A program that
//! already holds the ROM's bytes (the app: the emulator has the cartridge loaded) borrows them
//! instead with [`Rom::from_bytes`]`(&bytes[..])`, and reads archives with [`Rom::narc_view`],
//! which copies nothing either: no second copy of the ROM is ever made.

// Rust note: `use` brings names from other modules into scope, like `import` in Python.
use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};

/// Everything that can go wrong reading a ROM or a NARC.
///
/// Rust note: an `enum` is a type that is exactly one of several variants; each variant can carry
/// its own data. Errors in Rust are ordinary values (no exceptions), usually an enum like this.
#[derive(Debug)]
pub enum Error {
    /// Reading the file from disk failed.
    Io(std::io::Error),
    /// The bytes aren't laid out as expected (the text says what and where).
    Format(String),
    /// No file with that path or id in the ROM.
    NotFound(String),
}

// Rust note: `impl Trait for Type` gives a type the methods a trait asks for. `Display` is what
// `{}` in `format!` / `println!` uses, so errors print as readable sentences.
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "reading the ROM: {e}"),
            Error::Format(s) => write!(f, "unexpected data: {s}"),
            Error::NotFound(p) => write!(f, "no file {p} in the ROM"),
        }
    }
}

impl std::error::Error for Error {}

// Rust note: `From` lets the `?` operator turn an `io::Error` into our `Error` automatically.
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

/// Rust note: a type alias. `Result<T>` here means "a `T`, or one of our `Error`s".
pub type Result<T> = std::result::Result<T, Error>;

/// A little-endian u16 at `at` (the DS is little-endian: the low byte comes first).
pub fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    // Rust note: `get(a..b)` returns `None` instead of panicking when the range is outside the
    // slice; `ok_or_else` turns that `None` into our error, and `?` returns it to the caller.
    let s = b.get(at..at + 2).ok_or_else(|| Error::Format(format!("u16 at {at:#x} is past the end")))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

/// A little-endian u32 at `at`.
pub fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    let s = b.get(at..at + 4).ok_or_else(|| Error::Format(format!("u32 at {at:#x} is past the end")))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

/// The project's `rom/` folder: the first `rom/` above the crate Cargo runs (Cargo sets
/// CARGO_MANIFEST_DIR for `cargo test` / `cargo run`), else above the current folder.
fn project_rom_folder() -> Option<PathBuf> {
    let starts = [std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from), std::env::current_dir().ok()];
    // Rust note: `flatten` skips the `None`s; `ancestors` is the folder, its parent, and so on up.
    starts
        .into_iter()
        .flatten()
        .find_map(|start| start.ancestors().map(|d| d.join("rom")).find(|rom| rom.is_dir()))
}

/// Where the user's Black 2 ROM is: `$DUOTONE_ROM`, else `$DUOTONE_BASE_ROM` (what a git worktree
/// sets, as tools/common.py reads it: worktrees have no `rom/` of their own), else the US Black 2
/// (game code IREO) in the project's `rom/` folder (`base.nds` first, as tools/common.py does).
/// `None` when there's none: tests that need it then skip.
///
/// The project's folder is found at run time, never compiled in: this crate is linked into the
/// players' app (engine/capi), whose program must hold no path of the machine that built it
/// (tools/release/check.py; `env!` would write this checkout's path into it).
pub fn default_rom_path() -> Option<PathBuf> {
    for var in ["DUOTONE_ROM", "DUOTONE_BASE_ROM"] {
        if let Ok(p) = std::env::var(var) {
            return Some(PathBuf::from(p));
        }
    }
    let rom = project_rom_folder()?;
    let base = rom.join("base.nds");
    if base.exists() {
        return Some(base);
    }
    // Rust note: `let ... else` runs the `else` block (which must leave the function) when the
    // pattern doesn't match: here, when the folder can't be read.
    let Ok(list) = std::fs::read_dir(&rom) else { return None };
    list.flatten()
        .map(|entry| entry.path())
        .find(|p| p.extension().is_some_and(|e| e == "nds") && game_code(p).as_deref() == Some("IREO"))
}

/// The 4-letter game code in a ROM's header (0x0C), without reading the whole file.
fn game_code(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut head = [0u8; 0x10];
    f.read_exact(&mut head).ok()?;
    Some(String::from_utf8_lossy(&head[0x0C..0x10]).into_owned())
}

/// A DS ROM with its file table, over bytes it owns (`Rom`, read by [`Rom::open`]) or borrows
/// (`Rom<&[u8]>`, from bytes someone else holds, or a memory-mapped file).
///
/// Rust note: `B: AsRef<[u8]>` means "any type that can lend out a byte slice": a `Vec<u8>`, a
/// `&[u8]`, a mapped file. `= Vec<u8>` is a *default type parameter*: plain `Rom` means
/// `Rom<Vec<u8>>`, so code written before borrowing existed still says `Rom`.
pub struct Rom<B: AsRef<[u8]> = Vec<u8>> {
    data: B,
    /// Each file's (start, end) byte range in `data`, by file id.
    fat: Vec<(u32, u32)>,
    /// "a/0/0/8" -> file id, for every named file.
    paths: HashMap<String, u16>,
}

impl Rom {
    /// Reads a ROM file and its file system. Checks it's the US Black 2 (IREO).
    pub fn open(path: &Path) -> Result<Rom> {
        let data = std::fs::read(path)?;
        Rom::from_bytes(data)
    }
}

// Rust note: `impl<B: AsRef<[u8]>> Rom<B>` writes the methods once for every kind of storage.
impl<B: AsRef<[u8]>> Rom<B> {
    /// Same as `open`, from bytes already in memory: owned (`Vec<u8>`) or borrowed (`&[u8]`:
    /// nothing is copied).
    pub fn from_bytes(data: B) -> Result<Rom<B>> {
        let b = data.as_ref();
        let code = b.get(0x0C..0x10).ok_or_else(|| Error::Format("too short for a DS ROM".into()))?;
        if code != b"IREO" {
            return Err(Error::Format(format!(
                "game code {} is not IREO (the US Black 2)",
                String::from_utf8_lossy(code)
            )));
        }
        let (fnt_at, fnt_len) = (u32_at(b, 0x40)? as usize, u32_at(b, 0x44)? as usize);
        let (fat_at, fat_len) = (u32_at(b, 0x48)? as usize, u32_at(b, 0x4C)? as usize);
        // Rust note: `collect` can gather an iterator of `Result`s into one `Result<Vec<_>>`:
        // the first error stops it.
        let fat = (0..fat_len / 8)
            .map(|i| Ok((u32_at(b, fat_at + 8 * i)?, u32_at(b, fat_at + 8 * i + 4)?)))
            .collect::<Result<Vec<_>>>()?;
        let fnt = b
            .get(fnt_at..fnt_at + fnt_len)
            .ok_or_else(|| Error::Format("file name table past the end".into()))?;
        let mut paths = HashMap::new();
        walk_dir(fnt, 0xF000, "", &mut paths)?;
        Ok(Rom { data, fat, paths })
    }

    /// The bytes of the file with this id.
    pub fn file(&self, id: u16) -> Result<&[u8]> {
        let &(start, end) = self.fat.get(id as usize).ok_or_else(|| Error::NotFound(format!("id {id}")))?;
        self.data
            .as_ref()
            .get(start as usize..end as usize)
            .ok_or_else(|| Error::Format(format!("file {id} lies past the ROM's end")))
    }

    /// The bytes of a file by its path, e.g. `"a/0/0/8"`.
    pub fn file_by_path(&self, path: &str) -> Result<&[u8]> {
        let id = *self.paths.get(path).ok_or_else(|| Error::NotFound(path.to_string()))?;
        self.file(id)
    }

    /// A NARC by its path, parsed (its files copied out: see [`Rom::narc_view`] for none).
    pub fn narc(&self, path: &str) -> Result<Narc> {
        Narc::parse(self.file_by_path(path)?)
    }

    /// A NARC by its path, read in place: its files are slices of the ROM's bytes.
    pub fn narc_view(&self, path: &str) -> Result<NarcView<'_>> {
        NarcView::parse(self.file_by_path(path)?)
    }

    /// The code of ARM9 overlay `id`, as the game has it in memory (decompressed).
    ///
    /// An *overlay* is a piece of the game's code (and the data tables compiled into it) that is
    /// loaded only while needed: overlay 36 is the field code, for example. The header's
    /// overlay table (offset at 0x50, size at 0x54) has 32 bytes per overlay: u32 id, RAM
    /// address, RAM size, bss size, static init start / end, file id, then a u32 whose top
    /// byte's bit 0 says "compressed" (its low 24 bits = the compressed size). Compressed
    /// overlays use Nintendo's backwards LZ ([`blz_decompress`]). Our own build stores patched
    /// overlays uncompressed (the flag is clear), so both kinds are read here.
    pub fn overlay(&self, id: u32) -> Result<Vec<u8>> {
        let b = self.data.as_ref();
        let (at, len) = (u32_at(b, 0x50)? as usize, u32_at(b, 0x54)? as usize);
        for k in 0..len / 32 {
            let e = at + 32 * k;
            if u32_at(b, e)? != id {
                continue;
            }
            let file = u32_at(b, e + 24)? as u16;
            let flags = u32_at(b, e + 28)?;
            let bytes = self.file(file)?;
            return if (flags >> 24) & 1 != 0 { blz_decompress(bytes) } else { Ok(bytes.to_vec()) };
        }
        Err(Error::NotFound(format!("overlay {id}")))
    }

    /// Every named file's path (sorted), for tools that list the ROM.
    pub fn paths(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.paths.keys().map(std::string::String::as_str).collect();
        v.sort();
        v
    }
}

/// Undoes Nintendo's "backwards LZ" (BLZ), the compression of the DS's code files.
///
/// The file ends with an 8-byte footer: u32 `(footer_len << 24) | compressed_len` and u32
/// `extra` = how many bytes longer the result is than the file (0 = not compressed). The
/// compressed part is the last `compressed_len` bytes (before it, the file is plain); it is
/// read **from its end backwards** (skipping the footer) and the result is written from its end
/// backwards too: a flag byte, then 8 items, a set bit (high bit first) meaning "copy": two
/// bytes `hi, lo` give a length `(hi >> 4) + 3` and a distance `((hi & 15) << 8 | lo) + 3`
/// toward the end, where bytes are already written; a clear bit means one plain byte.
pub fn blz_decompress(b: &[u8]) -> Result<Vec<u8>> {
    let bad = |what: &str| Error::Format(format!("compressed code: {what}"));
    if b.len() < 8 {
        return Err(bad("too short"));
    }
    let extra = u32_at(b, b.len() - 4)? as usize;
    if extra == 0 {
        return Ok(b.to_vec()); // stored as it is
    }
    let word = u32_at(b, b.len() - 8)? as usize;
    let (footer_len, comp_len) = (word >> 24, word & 0x00FF_FFFF);
    if comp_len > b.len() || footer_len > comp_len {
        return Err(bad("sizes past the file"));
    }
    let plain = b.len() - comp_len; // the part before the compressed bytes, unchanged
    let mut out = vec![0u8; b.len() + extra];
    out[..plain].copy_from_slice(&b[..plain]);
    // `src` and `dst` are one past the next byte to read / write, both moving down
    let (mut src, mut dst) = (b.len() - footer_len, out.len());
    'outer: while src > plain {
        src -= 1;
        let flags = b[src];
        // Rust note: `(0..8).rev()` counts 7, 6, ... 0; a `'label:` on a loop lets an inner
        // loop `break` out of the outer one.
        for bit in (0..8).rev() {
            if src <= plain || dst <= plain {
                break 'outer;
            }
            if (flags >> bit) & 1 == 0 {
                src -= 1;
                dst -= 1;
                out[dst] = b[src];
            } else {
                if src < plain + 2 {
                    return Err(bad("a copy cut short"));
                }
                let (hi, lo) = (b[src - 1] as usize, b[src - 2] as usize);
                src -= 2;
                let (len, dist) = ((hi >> 4) + 3, (((hi & 15) << 8) | lo) + 3);
                for _ in 0..len {
                    if dst <= plain {
                        break 'outer;
                    }
                    dst -= 1;
                    out[dst] = *out.get(dst + dist).ok_or_else(|| bad("a copy from past the end"))?;
                }
            }
        }
    }
    Ok(out)
}

/// Reads one folder of the FNT (and its subfolders) into `paths`.
///
/// The FNT starts with an 8-byte entry per folder (folder 0xF000 = the root): u32 offset of its
/// list of names, u16 id of its first file, u16 parent. Each list entry is a length byte (0 ends
/// the list; bit 7 set = a subfolder), the name, and for a subfolder its u16 folder id. Files in a
/// folder have consecutive ids from the folder's first.
fn walk_dir(fnt: &[u8], dir: u16, prefix: &str, paths: &mut HashMap<String, u16>) -> Result<()> {
    let entry = (dir & 0x0FFF) as usize * 8;
    let mut at = u32_at(fnt, entry)? as usize;
    let mut file_id = u16_at(fnt, entry + 4)?;
    loop {
        let len_byte = *fnt.get(at).ok_or_else(|| Error::Format("file name table ends early".into()))?;
        at += 1;
        if len_byte == 0 {
            return Ok(());
        }
        let len = (len_byte & 0x7F) as usize;
        let name =
            fnt.get(at..at + len).ok_or_else(|| Error::Format("a file name runs past the table".into()))?;
        let name = String::from_utf8_lossy(name);
        at += len;
        let path = if prefix.is_empty() { name.to_string() } else { format!("{prefix}/{name}") };
        if len_byte & 0x80 != 0 {
            let sub = u16_at(fnt, at)?;
            at += 2;
            walk_dir(fnt, sub, &path, paths)?;
        } else {
            paths.insert(path, file_id);
            file_id += 1;
        }
    }
}

/// A NARC archive: numbered files, plus what the archive keeps beside them.
///
/// Layout: a 16-byte header ("NARC", u16 0xFFFE byte order mark, u16 version, u32 total size,
/// u16 header size 0x10, u16 section count 3), then three sections, each "magic, u32 size":
/// **BTAF** (u16 file count, u16 reserved, then u32 start / end per file, relative to GMIF's data),
/// **BTNF** (names: kept as raw bytes; Black 2's NARCs have none), **GMIF** (the files' bytes,
/// each starting on a 4-byte boundary).
///
/// `to_bytes()` lays files out in order, each padded to 4 bytes with the archive's own padding
/// byte. A test checks it gives back the original bytes for every NARC in the ROM.
#[derive(Clone, Debug)]
pub struct Narc {
    /// The files, by number.
    pub files: Vec<Vec<u8>>,
    /// The header's version field (0x0100 in Black 2).
    pub version: u16,
    /// BTAF's reserved u16.
    pub btaf_reserved: u16,
    /// BTNF's contents (after its 8-byte section header), unchanged.
    pub btnf: Vec<u8>,
    /// The byte used to pad files to 4 bytes (0xFF in Black 2; 0 if none was seen).
    pub pad: u8,
}

impl Narc {
    /// Parses a NARC: [`NarcView::parse`] reads the header, then every file is copied out.
    pub fn parse(b: &[u8]) -> Result<Narc> {
        let view = NarcView::parse(b)?;
        let mut files = Vec::with_capacity(view.len());
        let mut pad = None;
        for i in 0..view.len() {
            let (start, end) = view.range(i)?;
            files.push(b[start..end].to_vec());
            // the padding byte: whatever fills the gap after a file that isn't 4-byte aligned
            // (files start 4-aligned counted from GMIF's data, not from the archive's start)
            if pad.is_none() && !(end - view.data).is_multiple_of(4) {
                pad = b.get(end).copied();
            }
        }
        Ok(Narc {
            files,
            version: u16_at(b, 6)?,
            btaf_reserved: u16_at(b, view.table - 2)?,
            btnf: b[view.names.0..view.names.1].to_vec(),
            pad: pad.unwrap_or(0),
        })
    }

    /// Writes the archive back out (the same bytes as the original when nothing changed).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut gmif = Vec::new();
        let mut table = Vec::with_capacity(self.files.len() * 8);
        for f in &self.files {
            let start = gmif.len() as u32;
            gmif.extend_from_slice(f);
            table.extend_from_slice(&start.to_le_bytes());
            table.extend_from_slice(&(gmif.len() as u32).to_le_bytes());
            while !gmif.len().is_multiple_of(4) {
                gmif.push(self.pad);
            }
        }
        let btaf_size = 12 + table.len();
        let btnf_size = 8 + self.btnf.len();
        let gmif_size = 8 + gmif.len();
        let total = 16 + btaf_size + btnf_size + gmif_size;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(b"NARC");
        out.extend_from_slice(&0xFFFEu16.to_le_bytes());
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&0x10u16.to_le_bytes());
        out.extend_from_slice(&3u16.to_le_bytes());
        out.extend_from_slice(b"BTAF");
        out.extend_from_slice(&(btaf_size as u32).to_le_bytes());
        out.extend_from_slice(&(self.files.len() as u16).to_le_bytes());
        out.extend_from_slice(&self.btaf_reserved.to_le_bytes());
        out.extend_from_slice(&table);
        out.extend_from_slice(b"BTNF");
        out.extend_from_slice(&(btnf_size as u32).to_le_bytes());
        out.extend_from_slice(&self.btnf);
        out.extend_from_slice(b"GMIF");
        out.extend_from_slice(&(gmif_size as u32).to_le_bytes());
        out.extend_from_slice(&gmif);
        out
    }
}

/// A NARC read in place: [`Narc`]'s file table without copying any file out. `file(i)` is a
/// slice of the bytes it was parsed from (the ROM's, through [`Rom::narc_view`]).
///
/// Rust note: the `'a` is a *lifetime*: the view borrows the bytes it reads, so it can't outlive
/// them. The compiler checks that for us.
#[derive(Clone, Copy, Debug)]
pub struct NarcView<'a> {
    /// The archive's bytes.
    bytes: &'a [u8],
    /// Where BTAF's (start, end) pairs begin.
    table: usize,
    /// Where the files' bytes begin (GMIF's data).
    data: usize,
    /// How many files.
    count: usize,
    /// Where BTNF's contents (after its 8-byte section header) start and end.
    names: (usize, usize),
}

impl<'a> NarcView<'a> {
    /// Reads the archive's header and file table (the files stay where they are). The layout is
    /// [`Narc`]'s.
    pub fn parse(b: &'a [u8]) -> Result<NarcView<'a>> {
        if b.get(0..4) != Some(b"NARC") {
            return Err(Error::Format("not a NARC (no NARC magic)".into()));
        }
        let btaf = u16_at(b, 0x0C)? as usize; // sections start after the header
        if b.get(btaf..btaf + 4) != Some(b"BTAF") {
            return Err(Error::Format("no BTAF section".into()));
        }
        let count = u16_at(b, btaf + 8)? as usize;
        let btnf = btaf + u32_at(b, btaf + 4)? as usize;
        if b.get(btnf..btnf + 4) != Some(b"BTNF") {
            return Err(Error::Format("no BTNF section".into()));
        }
        let gmif = btnf + u32_at(b, btnf + 4)? as usize;
        let names = (btnf + 8, gmif);
        if b.get(names.0..names.1).is_none() {
            return Err(Error::Format("BTNF past the end".into()));
        }
        if b.get(gmif..gmif + 4) != Some(b"GMIF") {
            return Err(Error::Format("no GMIF section".into()));
        }
        Ok(NarcView { bytes: b, table: btaf + 12, data: gmif + 8, count, names })
    }

    /// How many files it holds.
    pub fn len(&self) -> usize {
        self.count
    }

    /// True when it holds no files.
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// File `i`'s bytes (`None` past the last file or when its range is broken: [`Narc::parse`]
    /// refuses such an archive).
    pub fn file(&self, i: usize) -> Option<&'a [u8]> {
        let (start, end) = self.range(i).ok()?;
        Some(&self.bytes[start..end])
    }

    /// Where file `i` lies in the archive's bytes (an error past the last file, or when its
    /// range is broken or runs past the end).
    fn range(&self, i: usize) -> Result<(usize, usize)> {
        if i >= self.count {
            return Err(Error::Format(format!("no file {i}")));
        }
        let start = self.data + u32_at(self.bytes, self.table + 8 * i)? as usize;
        let end = self.data + u32_at(self.bytes, self.table + 8 * i + 4)? as usize;
        if start > end || end > self.bytes.len() {
            return Err(Error::Format(format!("file {i} lies past the archive's end")));
        }
        Ok((start, end))
    }
}

// Rust note: `#[cfg(test)]` code is only built for `cargo test`. Tests that need the ROM pass
// early when there's none, so the suite also runs on a machine without one.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narc_round_trip_small() {
        let n = Narc {
            files: vec![vec![1, 2, 3], vec![], vec![4, 5, 6, 7, 8]],
            version: 0x0100,
            btaf_reserved: 0,
            btnf: vec![4, 0, 0, 0, 0, 0, 1, 0],
            pad: 0xFF,
        };
        let back = Narc::parse(&n.to_bytes()).unwrap();
        assert_eq!(back.files, n.files);
        assert_eq!(back.to_bytes(), n.to_bytes());
        // the in-place view sees the same files
        let bytes = n.to_bytes();
        let view = NarcView::parse(&bytes).unwrap();
        assert_eq!(view.len(), 3);
        for (i, f) in n.files.iter().enumerate() {
            assert_eq!(view.file(i), Some(f.as_slice()));
        }
        assert_eq!(view.file(3), None);
    }

    #[test]
    fn borrowed_rom_reads_the_same_files() {
        let Some(path) = default_rom_path() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let owned = Rom::open(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // Rust note: `&bytes[..]` lends the whole Vec as a slice: `Rom<&[u8]>` copies nothing.
        let borrowed = Rom::from_bytes(&bytes[..]).unwrap();
        assert_eq!(borrowed.paths(), owned.paths());
        // a file is a slice of `bytes` itself, not a copy
        let a = borrowed.file_by_path("a/0/0/8").unwrap();
        assert!(bytes.as_ptr_range().contains(&a.as_ptr()));
        let (n, v) = (owned.narc("a/0/0/8").unwrap(), borrowed.narc_view("a/0/0/8").unwrap());
        assert_eq!(v.len(), n.files.len());
        assert!((0..v.len()).all(|i| v.file(i) == Some(n.files[i].as_slice())));
        assert_eq!(borrowed.overlay(36).unwrap(), owned.overlay(36).unwrap());
    }

    #[test]
    fn blz_small() {
        // Made by hand. Front part "XY" is plain. The compressed part, read from its end
        // backwards: flag byte 0b0001_0000 = three plain bytes, then a copy; the plain bytes
        // 'c', 'b', 'a' (the result's last three); a copy of 18 bytes ((0xF0 >> 4) + 3) from
        // 3 back, stored as lo, hi.
        let mut g = b"XY".to_vec();
        g.extend_from_slice(&[0x00, 0xF0, b'a', b'b', b'c', 0b0001_0000]);
        let comp_len = 6 + 8u32;
        g.extend_from_slice(&((8u32 << 24) | comp_len).to_le_bytes());
        let result_len = 2 + 18 + 3u32;
        g.extend_from_slice(&(result_len - (g.len() as u32 + 4)).to_le_bytes());
        let out = blz_decompress(&g).unwrap();
        assert_eq!(out, b"XYabcabcabcabcabcabcabc");
        // extra = 0: stored as it is
        assert_eq!(blz_decompress(&[1, 2, 3, 4, 0, 0, 0, 0]).unwrap().len(), 8);
    }

    #[test]
    fn rom_overlay_36() {
        let Some(path) = default_rom_path() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let rom = Rom::open(&path).unwrap();
        let ov = rom.overlay(36).unwrap();
        // the field overlay: 352,672 bytes in memory; its map-kind table names "WB" at +0x4B338
        assert_eq!(ov.len(), 352_672);
        assert_eq!(&ov[0x4B338..0x4B33C], b"WB\0\0");
        assert!(rom.overlay(9999).is_err());
    }

    #[test]
    fn rom_narcs_round_trip() {
        let Some(path) = default_rom_path() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let rom = Rom::open(&path).unwrap();
        assert!(rom.paths().len() > 100, "the file table should list many files");
        let (mut narcs, mut differ) = (0, Vec::new());
        for p in rom.paths() {
            let bytes = rom.file_by_path(p).unwrap();
            if bytes.get(0..4) != Some(b"NARC") {
                continue;
            }
            let n = Narc::parse(bytes).unwrap_or_else(|e| panic!("{p}: {e}"));
            if n.to_bytes() != bytes {
                differ.push(p.to_string());
            }
            narcs += 1;
        }
        assert!(narcs > 100, "found only {narcs} NARCs");
        assert!(
            differ.is_empty(),
            "{} of {narcs} NARCs don't write back byte for byte: {:?}",
            differ.len(),
            &differ[..differ.len().min(10)]
        );
    }
}
