//! The game's text (message files in a/0/0/2 system text / a/0/0/3 story text), decoded the
//! way tools/data/text.py does (`lines` → `readable`), so names and descriptions come out
//! character for character the same as the Mac's build/battle_data.tsv.
//!
//! A message file: u16 section count, u16 line count, u32 section size, u32 unknown, u32
//! section offsets; a section: u32 size, then per line (u32 offset, u16 length in UTF-16 code
//! units, u16 flags), then the lines, each XOR-encrypted with a key that starts at
//! 0x7C89 + line × 0x2983 and turns left 3 bits after every code unit. A line ends with 0xFFFF.

use crate::nds::{le16, le32};

const TERMINATOR: u16 = 0xFFFF;
const NEWLINE: u16 = 0xFFFE;
const COMPRESSED: u16 = 0xF100;

/// The readable lines of a message file's first section (tools/data/text.py `lines`). A file
/// that doesn't decode gives no lines.
pub fn lines(buf: &[u8]) -> Vec<String> {
    raw_lines(buf).iter().map(|units| readable(units)).collect()
}

/// The lines of the first section as code units (decrypted, terminator dropped).
pub fn raw_lines(buf: &[u8]) -> Vec<Vec<u16>> {
    if buf.len() < 16 || le16(buf, 0) == 0 {
        return vec![];
    }
    let count = le16(buf, 2) as usize;
    let base = le32(buf, 12) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let entry = base + 4 + 8 * i;
        let (off, len) = (le32(buf, entry) as usize, le16(buf, entry + 4) as usize);
        let mut key = (0x7C89u32 + i as u32 * 0x2983) as u16;
        let mut units = Vec::with_capacity(len);
        for k in 0..len {
            units.push(le16(buf, base + off + 2 * k) ^ key);
            // Rust note: `rotate_left` is the "turn left 3 bits" in one call.
            key = key.rotate_left(3);
        }
        if units.last() == Some(&TERMINATOR) {
            units.pop();
        }
        out.push(units);
    }
    out
}

/// Unpacks a 0xF100 line: 9-bit characters packed lowest bit first, 0x1FF ends it.
fn decompress(units: &[u16]) -> Vec<u16> {
    let (mut bits, mut nbits, mut out) = (0u64, 0u32, vec![]);
    for &u in units {
        bits |= (u as u64) << nbits;
        nbits += 16;
        while nbits >= 9 {
            let c = (bits & 0x1FF) as u16;
            bits >>= 9;
            nbits -= 9;
            if c == 0x1FF {
                return out;
            }
            out.push(c);
        }
    }
    out
}

/// Display text (tools/data/text.py `readable`): names unpacked, 0xFFFE → newline, control
/// codes (0xF000, command, argument count, arguments…) dropped, ♂ / ♀ from the game's private
/// codes, and every other code from 0xD800 up dropped.
pub fn readable(line: &[u16]) -> String {
    let unpacked;
    let units: &[u16] = if line.first() == Some(&COMPRESSED) {
        unpacked = decompress(&line[1..]);
        &unpacked
    } else {
        line
    };
    let mut out = String::new();
    let mut i = 0;
    while i < units.len() {
        let c = units[i];
        if c == NEWLINE {
            out.push('\n');
        } else if c == 0xF000 && i + 2 < units.len() {
            i += 2 + units[i + 2] as usize;
        } else if c == 0x246D {
            out.push('♂');
        } else if c == 0x246E {
            out.push('♀');
        } else if c < 0xD800 {
            // Rust note: `char::from_u32` is `None` only for surrogates (excluded above), so
            // this always pushes.
            if let Some(ch) = char::from_u32(c as u32) {
                out.push(ch);
            }
        }
        i += 1;
    }
    out
}

/// Python's `str.isspace()` for one character: what `str.split()` / `str.strip()` treat as
/// space. Rust's `char::is_whitespace` differs in four control characters (0x1C–0x1F, which
/// Python counts), so the TSV's words are split exactly as the Python tool split them.
pub fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1C}'..='\u{1F}').contains(&c)
}

/// Python's `" ".join(s.split())`: runs of space become one space, none at the ends.
pub fn squash(s: &str) -> String {
    s.split(py_space).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The same for each line of a text of several; between them stand the two characters `\n`, as a
/// battle_data.tsv row is one line (engine/reader's tables turn them back).
pub fn squash_lines(s: &str) -> String {
    s.split('\n').map(squash).collect::<Vec<_>>().join("\\n")
}

/// Python's `s.strip() != ""`.
pub fn has_text(s: &str) -> bool {
    s.chars().any(|c| !py_space(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squash_matches_python() {
        assert_eq!(squash("  a\tb \n c\u{1C}d "), "a b c d");
        assert_eq!(squash(""), "");
        assert_eq!(squash_lines(" A title \n What  it\tdoes."), "A title\\nWhat it does.");
        assert!(!has_text(" \u{1F}\n"));
    }

    #[test]
    fn readable_drops_control_codes() {
        // "A", control code F000 0100 (1 argument: 5), "B", newline, ♂
        assert_eq!(readable(&[0x41, 0xF000, 0x0100, 1, 5, 0x42, NEWLINE, 0x246D]), "AB\n♂");
        assert_eq!(readable(&[0xE000, 0x43]), "C");
    }

    #[test]
    fn decompress_nine_bit() {
        // 'A' (0x41) then the end mark 0x1FF, packed 9 bits each, lowest first
        let packed: u32 = 0x41 | (0x1FF << 9);
        assert_eq!(readable(&[COMPRESSED, packed as u16, (packed >> 16) as u16]), "A");
    }
}
