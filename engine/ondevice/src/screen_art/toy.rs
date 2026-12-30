//! A tiny ROM made here (no byte of the game's), with six parts and the three fonts: what the tests of
//! this reader and of its C interface (engine/capi, feature `toy-rom`) read. Not in the app.

use std::path::PathBuf;

use super::{Face, ScreenArt};

/// Everything in it: `screen` (16 x 16), `tile` (3 x 2, stretches, role `face`), `slanted` (3 x 3),
/// `pieces` (3 x 1), `deep` (4 x 1, of 256 colours, role `face`), `walker` (24 x 8, three pictures); letters A and ? in every font. `name`: a folder of the caller's own.
pub fn art(name: &str) -> ScreenArt {
    let scratch = Scratch::new(name);
    scratch.read(&scratch.summed(PARTS, &rom()), &rom())
}

/// A Nitro file: its tag, then blocks of (tag, content).
fn nitro_file(tag: &[u8; 4], blocks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut file = tag.to_vec();
    file.extend([0xFF, 0xFE, 0, 1, 0, 0, 0, 0, 16, 0, blocks.len() as u8, 0]);
    for (tag, content) in blocks {
        file.extend(*tag);
        file.extend((content.len() as u32 + 8).to_le_bytes());
        file.extend(content);
    }
    file
}

fn halves(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// Two 16-colour tiles: tile 0's number is its column + 1, tile 1's its row + 1.
fn tiles() -> Vec<u8> {
    let mut content = halves(&[1, 2, 3, 0, 0, 0, 0, 0]);
    content.extend(64u32.to_le_bytes());
    content.extend(24u32.to_le_bytes());
    for (tile, y, pair) in (0..64).map(|i| (i / 32, i % 32 / 4, i % 4 * 2)) {
        let number = |x: usize| (if tile == 0 { x } else { y }) as u8 + 1;
        content.push(number(pair) | number(pair + 1) << 4);
    }
    nitro_file(b"RGCN", &[(b"RAHC", content)])
}

/// One 256-colour tile: its number is its column + 15, so it goes from the palette's first row into its second.
fn deep_tile() -> Vec<u8> {
    let mut content = halves(&[1, 1, 4, 0, 0, 0, 0, 0]);
    content.extend(64u32.to_le_bytes());
    content.extend(24u32.to_le_bytes());
    content.extend((0..64).map(|i| i % 8 + 15));
    nitro_file(b"RGCN", &[(b"RAHC", content)])
}

/// A texture set as the map's people have it: two 8 x 8 pictures, picture p's number n + p at column n (0 =
/// clear), and one palette, number n the 15-bit colour n.
fn textures() -> Vec<u8> {
    // a list: how many, where its entries start (after the search tree, left empty here), their size
    let list = |entries: &[Vec<u8>]| {
        let mut list = vec![0, entries.len() as u8];
        list.extend(halves(&[0, 8, 8, entries[0].len() as u16, 0]));
        list.extend(entries.concat());
        list
    };
    let picture = |at: u16| halves(&[at / 8, 0b10_1100 << 8, 0, 0]);
    let (pictures, palettes) = (list(&[picture(0), picture(32)]), list(&[halves(&[0, 0])]));
    let pixels = (0..64u8).map(|i| {
        let number = i % 4 * 2 + i / 32;
        number | (number + 1) << 4
    });
    let palettes_at = 0x3C + pictures.len();
    let pixels_at = palettes_at + palettes.len();
    let mut set = b"TEX0".to_vec();
    set.resize(0x3C, 0);
    set[0x0E..0x10].copy_from_slice(&0x3Cu16.to_le_bytes());
    set[0x14..0x18].copy_from_slice(&(pixels_at as u32).to_le_bytes());
    set[0x34..0x36].copy_from_slice(&(palettes_at as u16).to_le_bytes());
    set[0x38..0x3C].copy_from_slice(&(pixels_at as u32 + 64).to_le_bytes());
    set.extend(pictures);
    set.extend(palettes);
    set.extend(pixels);
    set.extend(halves(&(0..16).collect::<Vec<u16>>()));
    let mut file = b"BTX0\xFF\xFE\0\x01\0\0\0\0\x10\0\x01\0\x14\0\0\0".to_vec();
    file.extend(set);
    file
}

/// Two rows of 16 colours: number n of row r is the 15-bit colour n + 100 x r, but 4 has 2's colour
/// (the game's palettes have such twins; only the numbers tell them apart).
fn colours() -> Vec<u8> {
    let mut content = halves(&[3, 0, 0, 0]);
    content.extend(64u32.to_le_bytes());
    content.extend(16u32.to_le_bytes());
    let colour = |n: u16| if n == 4 { 2 } else { n };
    content.extend(halves(&(0..32).map(|i| colour(i % 16) + 100 * (i / 16)).collect::<Vec<u16>>()));
    nitro_file(b"RLCN", &[(b"TTLP", content)])
}

/// Tile 0, tile 0 flipped sideways; tile 1 of row 1, tile 1 upside down.
fn screen() -> Vec<u8> {
    let mut content = halves(&[16, 16, 0, 0]);
    content.extend(8u32.to_le_bytes());
    content.extend(halves(&[0, 1 << 10, 1 | 1 << 12, 1 | 1 << 11]));
    nitro_file(b"RCSN", &[(b"NRCS", content)])
}

/// Letters A and ?, 4 x 2: A is a full block after one blank column, ? its left column.
fn font() -> Vec<u8> {
    let glyphs =
        [vec![4, 2, 5, 0, 0, 0, 2, 0], vec![1, 4, 6, 0b0101_0110, 0b1111_1010], vec![0, 1, 2, 0x40, 0x40]]
            .concat();
    let one_each = halves(&[b'A' as u16, b'B' as u16, 1, 0, 0, 0, 0, 0xFFFF]);
    let pairs = halves(&[0, 0xFFFF, 2, 0, 0, 0, 1, b'?' as u16, 1]);
    nitro_file(b"RTFN", &[(b"PLGC", glyphs), (b"PAMC", one_each), (b"PAMC", pairs)])
}

/// `data` packed as plain bytes, but for its last 3: copies of the byte before them.
fn packed(data: &[u8]) -> Vec<u8> {
    let end = data.len() - 4;
    assert!(data[end..].iter().all(|b| *b == data[end]));
    let plain = &data[..data.len() - 3];
    let mut out = ((data.len() as u32) << 8 | 0x10).to_le_bytes().to_vec();
    let groups = plain.chunks(8).count();
    for (i, group) in plain.chunks(8).enumerate() {
        let last = i + 1 == groups && group.len() < 8;
        out.push(if last { 0x80 >> group.len() } else { 0 });
        out.extend(group);
        if last {
            out.extend([0, 0]);
        }
    }
    if plain.len() % 8 == 0 {
        out.extend([0x80, 0, 0]);
    }
    out
}

fn archive(files: &[Vec<u8>]) -> Vec<u8> {
    let (mut table, mut data) = (Vec::new(), Vec::new());
    for file in files {
        table.extend((data.len() as u32).to_le_bytes());
        data.extend(file);
        table.extend((data.len() as u32).to_le_bytes());
    }
    let mut count = (files.len() as u32).to_le_bytes().to_vec();
    count.extend(table);
    nitro_file(b"NARC", &[(b"BTAF", count), (b"BTNF", vec![4, 0, 0, 0, 0, 0, 1, 0]), (b"GMIF", data)])
}

/// The ROM: folder `ui` with `parts` and `fonts`.
pub(super) fn rom() -> Vec<u8> {
    let files = [
        archive(&[tiles(), colours(), screen(), packed(&tiles()), deep_tile(), textures()]),
        archive(&[font(), font(), font()]),
    ];
    let mut names = Vec::new();
    names.extend(16u32.to_le_bytes()); // the root's list
    names.extend(halves(&[0, 2]));
    names.extend(22u32.to_le_bytes()); // the list of `ui`
    names.extend(halves(&[0, 0xF000]));
    names.extend([0x82, b'u', b'i', 0x01, 0xF0, 0]);
    names.extend(b"\x05parts\x05fonts\0");
    let (names_at, table_at) = (0x200, 0x200 + names.len());
    let mut at = table_at + 8 * files.len();
    let mut table = Vec::new();
    for file in &files {
        table.extend((at as u32).to_le_bytes());
        at += file.len();
        table.extend((at as u32).to_le_bytes());
    }
    let mut rom = vec![0u8; 0x200];
    for (place, value) in [(0x40, names_at), (0x44, names.len()), (0x48, table_at), (0x4C, table.len())] {
        rom[place..place + 4].copy_from_slice(&(value as u32).to_le_bytes());
    }
    [rom, names, table, files.concat()].concat()
}

pub(super) const PARTS: &str = r#"{"_about": [], "fonts": {"file": "ui/fonts", "sums": ["?", "?", "?"]}, "parts": {
  "screen": {"rom": {"file": "ui/parts", "tiles": 0, "palette": 1, "screen": 2}, "sum": "?"},
  "tile": {"rom": {"file": "ui/parts", "tiles": 3, "palette": 1, "row": 1, "grid": [0, 1, 1]}, "rect": [1, 0, 3, 2],
           "clear": [3], "grow": {"x": [1, 1], "y": [0, 0]}, "roles": {"face": [2]}, "sum": "?"},
  "slanted": {"rom": {"file": "ui/parts", "tiles": 0, "palette": 1, "row": 0, "map": [[1]]}, "rect": [0, 0, 3, 3],
           "grow": {"x": [1, 1], "y": [1, 1], "slant": 0}, "sum": "?"},
  "pieces": {"rom": {"file": "ui/parts", "tiles": 0, "palette": 1, "row": 0, "map": [[0, 1]]}, "size": [3, 1],
           "copies": [[0, 0, 2, 1, 0, 0, 1], [8, 4, 1, 1, 2, 0, 0]], "sum": "?"},
  "deep": {"rom": {"file": "ui/parts", "tiles": 4, "palette": 1, "row": 0, "grid": [0, 1, 1]}, "rect": [0, 0, 4, 1],
           "roles": {"face": [1]}, "sum": "?"},
  "walker": {"rom": {"file": "ui/parts", "texture": 5, "pictures": [1, 0, 1]}, "sum": "?"}
}}"#;

/// A folder of this test's own, gone with it.
pub(super) struct Scratch(PathBuf);

impl Scratch {
    pub(super) fn new(name: &str) -> Scratch {
        let folder = std::env::temp_dir().join(format!("duo-screen-art-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        Scratch(folder)
    }

    pub(super) fn read(&self, list: &str, rom: &[u8]) -> ScreenArt {
        let file = self.0.join("test.nds");
        std::fs::write(&file, rom).unwrap();
        ScreenArt::read(list, &file)
    }

    /// `list` with each "?" replaced by the checksum the reader says it has.
    pub(super) fn summed(&self, list: &str, rom: &[u8]) -> String {
        let missing = self.read(list, rom).missing;
        let sum = |name: &str| {
            let why = &missing[name];
            why.strip_prefix("not the picture we know: checksum ").unwrap_or_else(|| panic!("{name}: {why}"))
                [..8]
                .to_string()
        };
        let mut json: serde_json::Value = serde_json::from_str(list).unwrap();
        for (name, part) in json["parts"].as_object_mut().unwrap() {
            part["sum"] = sum(name).into();
        }
        for (i, face) in Face::ALL.iter().enumerate() {
            json["fonts"]["sums"][i] = sum(&format!("font {face:?}")).into();
        }
        json.to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}
