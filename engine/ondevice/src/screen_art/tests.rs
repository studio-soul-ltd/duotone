//! The toy ROM (toy.rs), read as the real one is, then damaged in every place: a part is either
//! exactly right or missing. tests/screen_art_mac.rs checks the real list against the real ROM.

use super::toy::{PARTS, Scratch, rom};
use super::*;

/// The palette's colour n (of row 0): only the red of the DS's 15 bits is used. 4 is 2's twin.
fn red(n: u32) -> u32 {
    colour(if n == 4 { 2 } else { n })
}

/// The 15-bit colour n as it is shown; 0 stands for clear. (Past 31 it has green too.)
fn colour(n: u32) -> u32 {
    let wide = |five: u32| (five * 2) << 2 | (five * 2) >> 4;
    if n == 0 { 0 } else { 0xFF00_0000 | wide(n & 31) << 16 | wide(n >> 5 & 31) << 8 }
}

// ---- reading it ---------------------------------------------------------------------------------
#[test]
fn a_whole_rom_gives_every_part() {
    let scratch = Scratch::new("whole");
    let art = scratch.read(&scratch.summed(PARTS, &rom()), &rom());
    assert_eq!(art.missing(), &BTreeMap::new());
    assert_eq!((art.count(), art.fonts.len()), (6, 3));

    let screen = art.part("screen", None, &[]).unwrap();
    assert_eq!((screen.wide, screen.high), (16, 16));
    let row = |y: usize| &screen.pixels[y * 16..(y + 1) * 16];
    assert_eq!(
        row(3),
        [1, 2, 3, 4, 5, 6, 7, 8, 8, 7, 6, 5, 4, 3, 2, 1].map(red),
        "tile 0, then flipped sideways"
    );
    assert_eq!(row(8)[8], red(8), "tile 1 upside down");
    assert_ne!(row(8)[0], red(1), "its other half in palette row 1");

    let pieces = art.part("pieces", None, &[]).unwrap();
    assert_eq!(pieces.pixels, [2, 1, 5].map(red));
    let deep = art.part("deep", None, &[]).unwrap();
    assert_eq!(deep.pixels, [red(15), colour(100), colour(101), colour(102)], "past the first 16 colours");
    let toned = art.part("deep", None, &[("face", 0xFF12_3456)]).unwrap();
    assert_eq!(toned, deep, "number 17 isn't number 1 of another row");

    let walker = art.part("walker", None, &[]).unwrap();
    assert_eq!((walker.wide, walker.high), (24, 8));
    let (first, second) = ([0, 1, 2, 3, 4, 5, 6, 7], [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(
        walker.pixels[7 * 24..],
        [second, first, second].concat().into_iter().map(colour).collect::<Vec<_>>()
    );
    assert_eq!(art.part("nothing", None, &[]).unwrap_err(), "no part is called nothing");
}

/// What a row of the list must say.
#[test]
fn a_slip_in_the_list_is_said() {
    let scratch = Scratch::new("list");
    for (rom, says) in [
        (r#""tiles": 0"#, "tiles and palette"),
        (r#""texture": 5, "tiles": 0, "palette": 1"#, "tiles and palette"),
        (r#""texture": 5, "pictures": [0], "row": 0"#, "has no row"),
        (r#""texture": 5, "pictures": [0], "skip": 1"#, "has no row"),
        (r#""texture": 5, "pictures": [2]"#, "no picture 2"),
        (r#""texture": 5"#, "no size"),
        (r#""texture": 0, "pictures": [0]"#, "no texture set"),
        (r#""tiles": 0, "palette": 1"#, "one of screen, map and grid"),
        // (256 colours are the whole palette: there is no second row)
        (r#""tiles": 4, "palette": 1, "row": 1, "grid": [0, 1, 1]"#, "past its palette"),
    ] {
        let list = format!(
            r#"{{"_about": [], "fonts": {{"file": "ui/fonts", "sums": ["", "", ""]}},
               "parts": {{"it": {{"rom": {{"file": "ui/parts", {rom}}}, "sum": "?"}}}}}}"#
        );
        let why = &scratch.read(&list, &toy::rom()).missing["it"];
        assert!(why.contains(says), "{rom}: {why}");
    }
}

/// A model that can't be had leaves the rest whole: the screens do without it.
#[test]
fn a_model_is_an_extra() {
    let scratch = Scratch::new("model");
    let whole = scratch.summed(PARTS, &rom());
    // (the toy's archive holds no model: file 0 is tiles)
    let tiles = "\"size\": [8, 8], \"camera\": {\"turn\": 4, \"away\": 99, \"dots\": 1}";
    for (rest, says) in [
        (r#""size": [8, 8]"#.to_string(), "size and camera"),
        (format!("{tiles}, \"rom\": {{\"file\": \"ui/parts\", \"model\": 99}}"), "no file 99"),
        (tiles.to_string(), "not the picture we know"),
    ] {
        let mut list: serde_json::Value = serde_json::from_str(&whole).unwrap();
        let mut part: serde_json::Value = serde_json::from_str(&format!("{{{rest}}}")).unwrap();
        part["sum"] = "?".into();
        if part.get("rom").is_none() {
            part["rom"] = serde_json::json!({"file": "ui/parts", "model": 0});
        }
        list["parts"]["badge"] = part;
        let art = scratch.read(&list.to_string(), &rom());
        assert_eq!(art.missing(), &BTreeMap::new());
        assert!(art.without()["badge"].contains(says), "{}", art.without()["badge"]);
        assert!(art.part("badge", None, &[]).unwrap_err().starts_with("badge is missing: "));
        assert!(art.part("tile", None, &[]).is_ok());
    }
    let camera = model::Camera { turn: 4.0, away: 99.0, dots: 1.0 };
    assert!(model::picture(b"BMD0", [8, 8], &camera).is_err(), "a damaged model is no panic");
    // one that is there is asked for as any part, but keeps its size and colours
    let picture = Picture { wide: 2, high: 1, pixels: vec![0, 0xFF00_00FF] };
    let art = ScreenArt { models: [("badge".to_string(), picture.clone())].into(), ..ScreenArt::default() };
    assert_eq!(art.part("badge", None, &[]).as_ref(), Ok(&picture));
    assert_eq!(art.part("badge", Some((2, 1)), &[]).as_ref(), Ok(&picture));
    assert!(art.part("badge", Some((4, 2)), &[]).unwrap_err().contains("can't be made"));
    assert_eq!(art.part("badge", None, &[("face", 1)]).unwrap_err(), "badge has no role face");
    assert_eq!((art.count(), art.bytes()), (1, 8));
}

#[test]
fn a_part_stretches_and_takes_other_colours() {
    let scratch = Scratch::new("stretch");
    let art = scratch.read(&scratch.summed(PARTS, &rom()), &rom());
    const FACE: u32 = 0xFF12_3456;
    let tile = |size| art.part("tile", size, &[("face", FACE)]).unwrap();
    // its numbers are 2 (the face), 3 (clear), 4 (the face's twin: it keeps the game's colour)
    let own = tile(None);
    let four = art.part("tile", None, &[]).unwrap().pixels[0];
    assert_eq!(own.pixels, [FACE, 0, four, FACE, 0, four]);
    let wide = tile(Some((5, 3)));
    assert_eq!((wide.wide, wide.high), (5, 3));
    assert_eq!(wide.pixels, [FACE, 0, 0, 0, four].repeat(3));
    assert_eq!((tile(Some((3, 2))), art.size("tile", Some((5, 3)))), (own, Ok((5, 3))));
    // each added row starts one more column of its edge to the right
    let slanted = art.part("slanted", Some((5, 5)), &[]).unwrap();
    assert_eq!((slanted.wide, slanted.high, slanted.pixels.len()), (5, 5, 25));
}

#[test]
fn tiles_left_out_first_reach_the_ones_past_a_screens_numbers() {
    let scratch = Scratch::new("skip");
    let mut list: serde_json::Value = serde_json::from_str(&scratch.summed(PARTS, &rom())).unwrap();
    // the part "slanted" is tile 1: with one tile left out that is tile 0, the same picture
    list["parts"]["slanted"]["rom"]["map"] = serde_json::json!([[0]]);
    list["parts"]["slanted"]["rom"]["skip"] = 1.into();
    assert_eq!(scratch.read(&list.to_string(), &rom()).missing(), &BTreeMap::new());
    list["parts"]["slanted"]["rom"]["skip"] = 99.into();
    assert_eq!(scratch.read(&list.to_string(), &rom()).missing()["slanted"], "no tile 0");
    // a tile of 256 colours is twice as many bytes: the only one left out, not even its upper half is there
    let deep = r#"{"_about": [], "fonts": {"file": "ui/fonts", "sums": ["", "", ""]}, "parts": {"it": {
        "rom": {"file": "ui/parts", "tiles": 4, "palette": 1, "skip": 1, "grid": [0, 1, 1]}, "rect": [0, 0, 8, 4], "sum": "?"}}}"#;
    assert_eq!(scratch.read(deep, &toy::rom()).missing()["it"], "no tile 0");
}

#[test]
fn a_slip_in_the_question_is_said() {
    let art = toy::art("slips");
    for (name, size) in [
        ("tile", (2, 2)),
        ("tile", (3, 1)),
        ("tile", (MOST + 1, 2)),
        ("tile", (0, 0)),
        ("slanted", (3, 5)),
        ("screen", (40, 40)),
    ] {
        let why = art.part(name, Some(size), &[]).unwrap_err();
        assert!(why.contains("can't be made"), "{name} {size:?}: {why}");
        assert_eq!(art.size(name, Some(size)).unwrap_err(), why);
    }
    assert_eq!(art.part("tile", None, &[("fase", 1)]).unwrap_err(), "tile has no role fase");
    assert_eq!(art.size("tiel", None).unwrap_err(), "no part is called tiel");
}

#[test]
fn a_slant_goes_on_down_the_added_rows() {
    let part = Part {
        wide: 3,
        high: 2,
        numbers: vec![1, 2, 3, 1, 2, 3],
        palette: vec![0; 4],
        in_a_row: 16,
        grow: Some(Grow { x: [1, 1], y: [0, 0], slant: Some(0) }),
        roles: BTreeMap::new(),
    };
    let numbers: Vec<u8> = part.numbers_at(5, 4).collect();
    assert_eq!(
        numbers.as_chunks::<5>().0,
        [[1, 2, 2, 2, 3], [1, 1, 2, 2, 3], [1, 1, 1, 2, 3], [1, 2, 2, 2, 3]]
    );
}

#[test]
fn the_letters() {
    let scratch = Scratch::new("letters");
    let art = scratch.read(&scratch.summed(PARTS, &rom()), &rom());
    let a = art.glyph(Face::Small, 'A').unwrap();
    assert_eq!((a.left, a.width, a.advance, a.wide, a.high), (1, 4, 6, 4, 2));
    assert_eq!(a.shades, [1, 1, 1, 2, 1, 1, 2, 2]);
    let unknown = art.glyph(Face::Small, '?').unwrap();
    assert_eq!(unknown.shades, [1, 0, 0, 0, 1, 0, 0, 0]);
    for letter in ['B', 'é', '😀'] {
        assert_eq!(art.glyph(Face::Small, letter), Some(unknown.clone()), "{letter} isn't in this font");
        assert!(!art.has_letter(Face::Small, letter));
    }
    let ours = Face::ALL.map(|face| art.glyph(face, '\u{20BD}').unwrap());
    assert_eq!(
        ours.map(|g| (g.left, g.width, g.advance)),
        [(0, 6, 6), (1, 4, 5), (0, 5, 5)],
        "our own sign, in every font"
    );
    for letter in ['\u{20BD}', '▶', '◀', 'A', '?'] {
        assert!(Face::ALL.iter().all(|face| art.has_letter(*face, letter)), "{letter}");
    }
    assert_eq!(art.game_letter(Face::Small, 'A'), Some((0x41, 6)));
    assert!(['B', '\u{20BD}', '▶', '😀'].iter().all(|c| art.game_letter(Face::Small, *c).is_none()));
    let (right, left) = (art.glyph(Face::Capitals, '▶').unwrap(), art.glyph(Face::Capitals, '◀').unwrap());
    assert_eq!((right.width, right.advance), (left.width, left.advance));
}

/// The list's own parts (src/ui/parts.json): a name written twice would hide the first.
#[test]
fn no_name_is_in_the_list_twice() {
    let list: List = serde_json::from_str(LIST).unwrap();
    // (a part's line: two spaces, its name, a bracket)
    let named = LIST.lines().filter(|line| line.starts_with("  \"") && line.ends_with("\": {")).count();
    assert_eq!(list.parts.len(), named);
}

#[test]
fn both_packings() {
    let packed = [0x11, 45, 0, 0, 0b0101_0000, b'a', 0x20, 0, b'b', 0x01, 0x70, 0, b'c', b'd', b'e', b'f'];
    // a, 3 more; b, 0x17 + 0x11 = 40 more: each copy is of the byte before it
    let text = nitro::unpacked(&packed).unwrap();
    assert_eq!(text, [vec![b'a'; 4], vec![b'b'; 41]].concat());
    let long = [0x11, 0x12, 1, 0, 0b0100_0000, b'z', 0x10, 0, 0, 0];
    assert_eq!(nitro::unpacked(&long).unwrap(), vec![b'z'; 0x112]);
    assert_eq!(nitro::unpacked(b"RGCN").unwrap(), b"RGCN");
    for damaged in [&[0x10, 9, 0, 0][..], &[0x10, 9, 0, 0, 0x80, 0, 5], &[0x10, 255, 255, 255, 0]] {
        assert!(nitro::unpacked(damaged).is_err());
    }
}

// ---- damaging it --------------------------------------------------------------------------------
/// The promise: every part and letter is as in `whole`, or it is missing.
fn right_or_missing(art: &ScreenArt, whole: &ScreenArt, damage: &str) {
    type Asked = (&'static str, Option<(usize, usize)>, &'static [(&'static str, u32)]);
    // (stretched and in other colours too: the palette has two numbers with one colour)
    const ALL: [Asked; 7] = [
        ("screen", None, &[]),
        ("tile", None, &[]),
        ("tile", Some((6, 4)), &[("face", 0xFF12_3456)]),
        ("slanted", Some((6, 5)), &[]),
        ("pieces", None, &[]),
        ("deep", None, &[("face", 0xFF12_3456)]),
        ("walker", None, &[]),
    ];
    for (name, size, tones) in ALL {
        let part = art.part(name, size, tones);
        assert!(
            if art.missing().contains_key(name) {
                part.is_err()
            } else {
                part == whole.part(name, size, tones)
            },
            "{name} after {damage}"
        );
    }
    for face in Face::ALL {
        let is_missing = art.missing().contains_key(&format!("font {face:?}"));
        let letter = art.glyph(face, 'A');
        assert!(
            if is_missing { letter.is_none() } else { letter == whole.glyph(face, 'A') },
            "{face:?} after {damage}"
        );
    }
}

#[test]
fn the_same_colours_from_other_numbers_are_another_part() {
    // (it looks the same, but a role would recolour other pixels)
    let part = |numbers: [u8; 2]| Part {
        wide: 2,
        high: 1,
        numbers: numbers.to_vec(),
        palette: (0..16).map(red).collect(),
        in_a_row: 16,
        grow: None,
        roles: BTreeMap::new(),
    };
    assert_eq!(red(2), red(4));
    assert_ne!(checksum(&part([2, 4])), checksum(&part([4, 2])));
}

#[test]
fn a_rom_cut_off_anywhere() {
    let (scratch, rom) = (Scratch::new("cut"), rom());
    let list = scratch.summed(PARTS, &rom);
    let whole = scratch.read(&list, &rom);
    for length in 0..rom.len() {
        let art = scratch.read(&list, &rom[..length]);
        assert!(!art.missing().is_empty(), "cut at {length}");
        right_or_missing(&art, &whole, &format!("a cut at {length}"));
    }
}

#[test]
fn a_rom_altered_anywhere() {
    let (scratch, rom) = (Scratch::new("altered"), rom());
    let list = scratch.summed(PARTS, &rom);
    let whole = scratch.read(&list, &rom);
    for at in 0..rom.len() {
        for value in [0, 0xFF, rom[at] ^ 1, rom[at] ^ 0x80] {
            let mut altered = rom.clone();
            altered[at] = value;
            right_or_missing(&scratch.read(&list, &altered), &whole, &format!("{value} at {at}"));
        }
    }
}

#[test]
fn a_rom_altered_in_many_places() {
    let (scratch, rom) = (Scratch::new("many"), rom());
    let list = scratch.summed(PARTS, &rom);
    let whole = scratch.read(&list, &rom);
    // (xorshift: numbers that look random and are the same every run)
    let mut state = 0x2026_1227_u64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    for round in 0..4000 {
        let mut altered = rom.clone();
        for _ in 0..=random(24) {
            // half of them in the tables at the front, where they do the most
            let at = if random(2) == 0 { 0x200 + random(0x100) } else { random(rom.len()) };
            altered[at] = random(256) as u8;
        }
        right_or_missing(&scratch.read(&list, &altered), &whole, &format!("round {round}"));
    }
}

#[test]
fn no_rom_and_no_list() {
    let art = ScreenArt::open(Path::new("/no/such.nds"));
    let list: List = serde_json::from_str(LIST).unwrap();
    let models = list.parts.values().filter(|part| part.rom.model.is_some()).count();
    assert_eq!(art.without().len(), models);
    assert_eq!(
        art.missing().len(),
        list.parts.len() - models + Face::ALL.len(),
        "all of them, each with its reason"
    );
    assert_eq!((art.count(), art.glyph(Face::Words, 'A')), (0, None));
    assert!(ScreenArt::read("{}", Path::new("/no")).missing().contains_key("parts.json"));
}
