//! Reading files out of a DS ROM (`.nds`) without loading all of it.
//!
//! The ROM is ~300 MB and a phone has little memory to spare, so [`Rom`] keeps the file open and
//! reads only the pieces asked for. Layout (GBATEK "DS Cartridge Header"):
//!
//! - header +0x20 ARM9 offset, +0x2C ARM9 size;
//! - +0x40 / +0x44 file name table (FNT) offset / size, +0x48 / +0x4C file allocation table (FAT);
//! - FAT: per file id, u32 start + u32 end (absolute in the ROM);
//! - FNT: a main table of 8-byte entries per folder (u32 offset of its sub-table, u16 first file
//!   id, u16 parent), folder 0 = the root (id 0xF000). A sub-table lists names: a length byte
//!   (0 = end; bit 7 = a folder, followed by its u16 id), then the name.
//!
//! NARC archives inside it are read by [`Narc`]: most game data lives in those.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Mutex;

use crate::Error;

/// A DS ROM on disk.
///
/// Rust note: `Mutex<File>` lets several `&self` methods read the file: reading moves the
/// file's position, which needs `&mut`, and the mutex hands out that `&mut` one caller at a time.
pub struct Rom {
    file: Mutex<File>,
    /// (start, end) of every file, by file id
    fat: Vec<(u32, u32)>,
    /// "a/0/0/2" → file id
    names: HashMap<String, u16>,
    arm9: (u32, u32),
    /// the ROM's size in bytes
    pub size: u64,
}

fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Little-endian readers shared by the other modules. They return 0 past the end instead of
/// panicking: game data we read is checked before use, and a short file must not crash the app.
pub(crate) fn le16(b: &[u8], o: usize) -> u16 {
    if o + 2 <= b.len() { u16_at(b, o) } else { 0 }
}

pub(crate) fn le32(b: &[u8], o: usize) -> u32 {
    if o + 4 <= b.len() { u32_at(b, o) } else { 0 }
}

impl Rom {
    /// Opens a ROM and reads its file tables.
    pub fn open(path: &Path) -> Result<Rom, Error> {
        let mut file =
            File::open(path).map_err(|e| Error::new(format!("can't open {}: {e}", path.display())))?;
        let size = file.metadata().map_or(0, |m| m.len());
        let mut header = [0u8; 0x200];
        file.read_exact(&mut header).map_err(|_| Error::new("the ROM is too short to be a DS game"))?;
        let rom = |o: usize| u32_at(&header, o);
        let (fnt_off, fnt_size, fat_off, fat_size) = (rom(0x40), rom(0x44), rom(0x48), rom(0x4C));
        // (a file's id has 16 bits, and Black 2's names take 7 KB: more is a damaged header, and must
        // not take the memory it asks for)
        const MOST_FAT: u32 = 8 << 16;
        const MOST_NAMES: u32 = 1 << 20;
        if fat_size > MOST_FAT || fnt_size > MOST_NAMES {
            return Err(Error::new("the ROM's file tables are too large to be real"));
        }
        let read = |file: &mut File, off: u32, len: u32| -> Result<Vec<u8>, Error> {
            if off as u64 + len as u64 > size {
                return Err(Error::new("the ROM's file tables point past its end"));
            }
            let mut buf = vec![0u8; len as usize];
            file.seek(SeekFrom::Start(off as u64)).map_err(Error::io)?;
            file.read_exact(&mut buf).map_err(Error::io)?;
            Ok(buf)
        };
        let fat_bytes = read(&mut file, fat_off, fat_size)?;
        let fnt = read(&mut file, fnt_off, fnt_size)?;
        let fat = (0..fat_bytes.len() / 8)
            .map(|i| (u32_at(&fat_bytes, 8 * i), u32_at(&fat_bytes, 8 * i + 4)))
            .collect();
        let mut names = HashMap::new();
        if fnt.len() >= 8 {
            read_folder(&fnt, 0, String::new(), &mut names, &mut HashSet::new());
        }
        Ok(Rom { file: Mutex::new(file), fat, names, arm9: (rom(0x20), rom(0x2C)), size })
    }

    /// Bytes `off .. off + len` of the ROM.
    pub fn read_at(&self, off: u64, len: usize) -> Result<Vec<u8>, Error> {
        if off + len as u64 > self.size {
            return Err(Error::new("a read went past the ROM's end"));
        }
        let mut buf = vec![0u8; len];
        // Rust note: `lock()` fails only if another thread panicked while holding it; then the
        // file is still fine to use, so `unwrap_or_else(|e| e.into_inner())` takes it anyway.
        let mut f = self.file.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        f.seek(SeekFrom::Start(off)).map_err(Error::io)?;
        f.read_exact(&mut buf).map_err(Error::io)?;
        Ok(buf)
    }

    /// The id of the file at `path` ("a/0/0/2", "swan_sound_data.sdat").
    pub fn file_id(&self, path: &str) -> Result<u16, Error> {
        self.names.get(path).copied().ok_or_else(|| Error::new(format!("the ROM has no file {path}")))
    }

    /// (start, length) of a file in the ROM.
    pub fn file_span(&self, id: u16) -> Result<(u64, usize), Error> {
        let &(a, b) = self.fat.get(id as usize).ok_or_else(|| Error::new(format!("no file id {id}")))?;
        if b < a {
            return Err(Error::new(format!("file {id} has a broken FAT entry")));
        }
        Ok((a as u64, (b - a) as usize))
    }

    /// A whole file, by path.
    pub fn file(&self, path: &str) -> Result<Vec<u8>, Error> {
        let (off, len) = self.file_span(self.file_id(path)?)?;
        self.read_at(off, len)
    }

    /// A NARC archive, by path, read whole.
    pub fn narc(&self, path: &str) -> Result<Narc, Error> {
        Narc::parse(self.file(path)?).map_err(|e| Error::new(format!("{path}: {e}")))
    }

    /// The ARM9 program as stored in the ROM (Duotone's build stores it uncompressed).
    pub fn arm9(&self) -> Result<Vec<u8>, Error> {
        self.read_at(self.arm9.0 as u64, self.arm9.1 as usize)
    }
}

/// Walks one folder of the file name table, adding "folder/name" → id for every file in it and
/// (recursively) in its sub-folders. `seen` = the folders walked already: a broken table whose
/// folders hold each other would go round for ever, and a chain of thousands would fill the stack
/// (Black 2 has 39 folders).
fn read_folder(
    fnt: &[u8],
    folder: usize,
    prefix: String,
    names: &mut HashMap<String, u16>,
    seen: &mut HashSet<usize>,
) {
    const MOST_FOLDERS: usize = 256;
    if seen.len() > MOST_FOLDERS || !seen.insert(folder) || 8 * folder + 8 > fnt.len() {
        return;
    }
    let mut pos = u32_at(fnt, 8 * folder) as usize;
    let mut id = u16_at(fnt, 8 * folder + 4);
    while pos < fnt.len() {
        let len = fnt[pos] as usize;
        pos += 1;
        if len == 0 {
            break;
        }
        let name_len = len & 0x7F;
        if pos + name_len > fnt.len() {
            break;
        }
        let name = String::from_utf8_lossy(&fnt[pos..pos + name_len]).into_owned();
        pos += name_len;
        let full = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if len & 0x80 != 0 {
            if pos + 2 > fnt.len() {
                break;
            }
            let sub = (u16_at(fnt, pos) & 0x0FFF) as usize;
            pos += 2;
            read_folder(fnt, sub, full, names, seen);
        } else {
            names.insert(full, id);
            id = id.wrapping_add(1);
        }
    }
}

/// A NARC archive (the game's packed folders: "NARC" header, then the BTAF block with each
/// file's start / end, BTNF (names, unused by these games), GMIF with the files' bytes).
pub struct Narc {
    data: Vec<u8>,
    spans: Vec<(usize, usize)>,
}

impl Narc {
    pub fn parse(data: Vec<u8>) -> Result<Narc, String> {
        if data.len() < 0x1C || &data[0..4] != b"NARC" {
            return Err("not a NARC".into());
        }
        let btaf = u16_at(&data, 0xC) as usize; // header size (0x10)
        if data.get(btaf..btaf + 4) != Some(&b"BTAF"[..]) || btaf + 12 > data.len() {
            return Err("no BTAF block".into());
        }
        let btaf_size = u32_at(&data, btaf + 4) as usize;
        let count = u16_at(&data, btaf + 8) as usize;
        let btnf = btaf + btaf_size;
        if btnf + 8 > data.len() || &data[btnf..btnf + 4] != b"BTNF" {
            return Err("no BTNF block".into());
        }
        let gmif = btnf + u32_at(&data, btnf + 4) as usize;
        if gmif + 8 > data.len() || &data[gmif..gmif + 4] != b"GMIF" {
            return Err("no GMIF block".into());
        }
        let base = gmif + 8;
        let mut spans = Vec::with_capacity(count);
        for i in 0..count {
            let o = btaf + 12 + 8 * i;
            if o + 8 > data.len() {
                return Err("the BTAF block is cut short".into());
            }
            let (a, b) = (base + u32_at(&data, o) as usize, base + u32_at(&data, o + 4) as usize);
            if a > b || b > data.len() {
                return Err(format!("file {i} lies outside the archive"));
            }
            spans.push((a, b));
        }
        Ok(Narc { data, spans })
    }

    /// How many files the archive holds.
    pub fn len(&self) -> usize {
        self.spans.len()
    }

    pub fn is_empty(&self) -> bool {
        self.spans.is_empty()
    }

    /// File `i`'s bytes (empty past the end, like a missing file).
    pub fn get(&self, i: usize) -> &[u8] {
        match self.spans.get(i) {
            Some(&(a, b)) => &self.data[a..b],
            None => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name table: one folder per list, each list's place in the table and its first file's id.
    fn names(lists: &[&[u8]]) -> Vec<u8> {
        let (mut heads, mut all) = (Vec::new(), Vec::new());
        for list in lists {
            heads.extend(((8 * lists.len() + all.len()) as u32).to_le_bytes());
            heads.extend([0, 0, 0, 0]);
            all.extend(*list);
        }
        [heads, all].concat()
    }

    fn walked(table: &[u8]) -> HashMap<String, u16> {
        let mut names = HashMap::new();
        read_folder(table, 0, String::new(), &mut names, &mut HashSet::new());
        names
    }

    #[test]
    fn folders_that_hold_each_other_end() {
        // the root holds a, a holds b, b holds a again and a file
        let table = names(&[b"\x81a\x01\xF0\0", b"\x81b\x02\xF0\0", b"\x81a\x01\xF0\x01f\0"]);
        assert_eq!(walked(&table), HashMap::from([("a/b/f".to_string(), 0)]));
    }

    #[test]
    fn a_chain_of_folders_stops_before_the_stack_does() {
        // folder n holds folder n + 1
        let lists: Vec<Vec<u8>> = (1..=4000u16)
            .map(|n| [b"\x81d".to_vec(), (0xF000 | n).to_le_bytes().to_vec(), vec![1, b'f', 0]].concat())
            .collect();
        let found = walked(&names(&lists.iter().map(Vec::as_slice).collect::<Vec<_>>())).len();
        assert!((1..4000).contains(&found), "{found} files");
    }

    #[test]
    fn a_table_too_large_to_be_real() {
        let path = std::env::temp_dir().join(format!("duo-nds-tables-{}.nds", std::process::id()));
        for (size_at, size) in [(0x44, (1u32 << 20) + 1), (0x4C, (8 << 16) + 8)] {
            let mut rom = vec![0u8; 0x200];
            rom[size_at..size_at + 4].copy_from_slice(&size.to_le_bytes());
            std::fs::write(&path, &rom).unwrap();
            let why = Rom::open(&path).map(|_| ()).unwrap_err().to_string();
            assert!(why.contains("too large"), "{why}");
        }
        std::fs::remove_file(&path).unwrap();
    }
}
