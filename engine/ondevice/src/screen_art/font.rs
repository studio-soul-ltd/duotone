//! The game's fonts (NFTR files): a block of glyphs (PLGC) and blocks that give each character its
//! glyph (PAMC). A glyph = 3 bytes (blank columns before it, its width, how far the next letter is),
//! then its picture, 2 bits a pixel, high bits first: 0 clear, 1 the letter, 2 its shadow or
//! outline, 3 as 1.

use std::collections::HashMap;

use crate::nitro::blocks;

/// The fonts, in their archive's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Face {
    /// 12 x 15: the dialogue's
    Words,
    /// 10 x 10
    Small,
    /// 11 x 13: outlined capitals
    Capitals,
}

impl Face {
    pub const ALL: [Face; 3] = [Face::Words, Face::Small, Face::Capitals];
}

/// One letter: how it stands in a line, and its cell's pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glyph {
    /// blank columns before it
    pub left: u8,
    /// how many of the cell's columns are the letter's
    pub width: u8,
    /// from this letter to the next, as the game sets them
    pub advance: u8,
    /// the cell
    pub wide: u8,
    pub high: u8,
    /// `wide` x `high` values, row by row: 0 clear, 1 letter, 2 shadow
    pub shades: Vec<u8>,
}

const HEAD: usize = 3;
/// The largest cell taken (the C side has a fixed room for one).
pub const MOST_SIDE: u8 = 16;

/// A sign of ours, for one the game's font hasn't got: `#` the letter, `+` its shadow.
struct OwnSign {
    letter: char,
    face: Face,
    /// blank columns before it, blank rows above it
    left: u8,
    top: usize,
    rows: &'static [&'static str],
}

/// The game's money sign is a yen: ₽ is the Pokémon Dollar, a P with a line through its foot. The game has
/// triangles up and down only: ▶ and ◀ are its ▲ lying down. (docs/legal/generated_art.md)
const OWN: [OwnSign; 3 * Face::ALL.len()] = [
    OwnSign {
        letter: '\u{20BD}',
        face: Face::Words,
        left: 0,
        top: 2,
        rows: &[
            "####+.", "#+++#+", "#+..#+", "#+..#+", "#+..#+", "####++", "#++++.", "#+....", "####+.",
            "#++++.", "++....",
        ],
    },
    OwnSign {
        letter: '\u{20BD}',
        face: Face::Small,
        left: 1,
        top: 0,
        rows: &["##+.", "#+#+", "#+#+", "##++", "#++.", "###+", "#+++", "++.."],
    },
    OwnSign {
        letter: '\u{20BD}',
        face: Face::Capitals,
        left: 0,
        top: 2,
        rows: &["++++.", "+##++", "+#+#+", "+#+#+", "+##++", "+#+++", "+###+", "+#+++", "+++.."],
    },
    OwnSign {
        letter: '\u{25B6}',
        face: Face::Words,
        left: 1,
        top: 4,
        rows: &[
            "##+......",
            "#####+...",
            "#######+.",
            "########+",
            "#######+.",
            "#####++..",
            "##+++....",
            "++.......",
        ],
    },
    OwnSign {
        letter: '\u{25B6}',
        face: Face::Small,
        left: 1,
        top: 0,
        rows: &[
            "##+.....", "####+...", "######+.", "#######+", "######+.", "####++..", "##++....", "++......",
        ],
    },
    OwnSign {
        letter: '\u{25B6}',
        face: Face::Capitals,
        left: 0,
        top: 2,
        rows: &[
            "++++.....",
            "+##+++...",
            "+####+++.",
            "+######++",
            "+#######+",
            "+######++",
            "+####+++.",
            "+##+++...",
            "++++.....",
        ],
    },
    OwnSign {
        letter: '\u{25C0}',
        face: Face::Words,
        left: 1,
        top: 4,
        rows: &[
            "......##+",
            "...#####+",
            ".#######+",
            "########+",
            "+#######+",
            ".++#####+",
            "...+++##+",
            "......++.",
        ],
    },
    OwnSign {
        letter: '\u{25C0}',
        face: Face::Small,
        left: 1,
        top: 0,
        rows: &[
            ".....##+", "...####+", ".######+", "#######+", "+######+", ".++####+", "...++##+", ".....++.",
        ],
    },
    OwnSign {
        letter: '\u{25C0}',
        face: Face::Capitals,
        left: 0,
        top: 2,
        rows: &[
            ".....++++",
            "...+++##+",
            ".+++####+",
            "++######+",
            "+#######+",
            "++######+",
            ".+++####+",
            "...+++##+",
            ".....++++",
        ],
    },
];

/// Where the game's fonts keep a sign that Unicode has elsewhere.
fn game_code(letter: char) -> u32 {
    match letter {
        '♂' => 0x246D,
        '♀' => 0x246E,
        '·' | '•' => 0xFF65,
        '—' => 0x2015,
        '–' => 0x2010,
        '¥' => 0xFFE5,
        other => other as u32,
    }
}

pub(super) struct Font {
    face: Face,
    wide: u8,
    high: u8,
    /// bytes per glyph
    each: usize,
    glyphs: Vec<u8>,
    /// character → glyph
    numbers: HashMap<u16, u16>,
}

impl Font {
    pub(super) fn parse(face: Face, file: Vec<u8>) -> Result<Font, String> {
        if !file.starts_with(b"RTFN") {
            return Err("not a font".into());
        }
        let mut font = Font { face, wide: 0, high: 0, each: 0, glyphs: Vec::new(), numbers: HashMap::new() };
        for (tag, block) in blocks(&file)? {
            // Rust note: a `let ... else` with a slice pattern takes the block's head apart, or
            // leaves when the block is too short to have one.
            match tag {
                b"PLGC" => {
                    let [_, _, _, _, _, _, _, _, wide, high, each, each_high, _, _, bits, _, glyphs @ ..] =
                        block
                    else {
                        return Err("the glyphs are cut short".into());
                    };
                    font.each = u16::from_le_bytes([*each, *each_high]) as usize;
                    let picture = (*wide as usize * *high as usize * 2).div_ceil(8);
                    if *bits != 2 || *wide > MOST_SIDE || *high > MOST_SIDE || font.each < HEAD + picture {
                        return Err("glyphs of another kind".into());
                    }
                    (font.wide, font.high, font.glyphs) = (*wide, *high, glyphs.to_vec());
                }
                b"PAMC" => font.read_characters(block)?,
                _ => {}
            }
        }
        if font.glyphs.is_empty() || font.numbers.is_empty() {
            return Err("a font without letters".into());
        }
        Ok(font)
    }

    /// A PAMC block: characters `first` to `last`, by kind 0 (glyphs that follow each other),
    /// 1 (a glyph each, 0xFFFF = none) or 2 (pairs of character and glyph).
    fn read_characters(&mut self, block: &[u8]) -> Result<(), String> {
        let halves: Vec<u16> = block.as_chunks::<2>().0.iter().map(|h| u16::from_le_bytes(*h)).collect();
        let [_, _, _, _, first, last, kind, _, _, _, rest @ ..] = &halves[..] else {
            return Err("a character table cut short".into());
        };
        let (start, values) = rest.split_first().ok_or("an empty character table")?;
        match kind {
            0 => self
                .numbers
                .extend((*first..=*last).enumerate().map(|(i, c)| (c, start.wrapping_add(i as u16)))),
            1 => self
                .numbers
                .extend((*first..=*last).zip(rest.iter().copied()).filter(|&(_, glyph)| glyph != 0xFFFF)),
            2 => {
                let pairs = values.as_chunks::<2>().0.iter().take(*start as usize);
                self.numbers.extend(pairs.map(|&[c, glyph]| (c, glyph)));
            }
            _ => return Err(format!("a character table of kind {kind}")),
        }
        Ok(())
    }

    pub(super) fn bytes(&self) -> usize {
        self.glyphs.len() + 4 * self.numbers.len()
    }

    fn own_sign(&self, letter: char) -> Option<&'static OwnSign> {
        OWN.iter().find(|s| s.letter == letter && s.face == self.face)
    }

    fn number(&self, code: u32) -> Option<&u16> {
        self.numbers.get(&u16::try_from(code).ok()?)
    }

    /// Whether the letter is itself, and not the "?" in its place.
    pub(super) fn has(&self, letter: char) -> bool {
        self.own_sign(letter).is_some() || self.number(game_code(letter)).is_some()
    }

    /// The letter's own number in the game's font and how far the next one is; `None` when the game hasn't got it.
    pub(super) fn game_letter(&self, letter: char) -> Option<(u16, u8)> {
        let code = u16::try_from(game_code(letter)).ok()?;
        let advance = self.glyphs.get(*self.numbers.get(&code)? as usize * self.each + HEAD - 1)?;
        Some((code, *advance))
    }

    pub(super) fn glyph(&self, letter: char) -> Option<Glyph> {
        if let Some(sign) = self.own_sign(letter) {
            return Some(self.own(sign));
        }
        let at = *self.number(game_code(letter)).or_else(|| self.number('?' as u32))? as usize * self.each;
        let [left, width, advance, picture @ ..] = self.glyphs.get(at..at + self.each)? else { return None };
        let shade = |i: usize| match picture[i / 4] >> (6 - i % 4 * 2) & 3 {
            3 => 1,
            shade => shade,
        };
        let shades = (0..self.wide as usize * self.high as usize).map(shade).collect();
        let width = (*width).min(self.wide);
        // (the small font's ▼ is made to lie over the letter before it: it stands beside it, as ▲ does)
        let (left, advance) = if *left >= self.wide { (1, width + 1) } else { (*left, *advance) };
        Some(Glyph { left, width, advance, wide: self.wide, high: self.high, shades })
    }

    fn own(&self, sign: &OwnSign) -> Glyph {
        let wide = self.wide as usize;
        let mut shades = vec![0u8; wide * self.high as usize];
        for (y, row) in sign.rows.iter().enumerate() {
            for (x, dot) in row.bytes().enumerate().take(wide) {
                if let Some(shade) = shades.get_mut((sign.top + y) * wide + x) {
                    *shade = match dot {
                        b'#' => 1,
                        b'+' => 2,
                        _ => 0,
                    };
                }
            }
        }
        let width = sign.rows.iter().map(|r| r.len()).max().unwrap_or(0) as u8;
        Glyph { left: sign.left, width, advance: sign.left + width, wide: self.wide, high: self.high, shades }
    }
}
