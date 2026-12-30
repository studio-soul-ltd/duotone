//! The screen parts' list (src/ui/parts.json) against the real ROM and the approved mock-ups. Runs
//! on a developer's Mac only: without the ROM (CI, a fresh clone) it says so and passes. A path that
//! is given but isn't there fails: a run that was meant to check something never passes without.
//!
//!   DUO_ROM=<built ROM or the player's Black 2>   DUO_MOCKUPS=<build/mockups-b2/art>
//!   (default: the repo's build/)
//!
//!   DUO_LOOK_PICTURES=<a folder outside the repository>: the 3D models' pictures are saved there
//!
//! A new part has `"sum": "?"` in the list: the failure says its checksum.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use duo_ondevice::png;
use duo_ondevice::screen_art::{Picture, ScreenArt};
use serde::Deserialize;
use serde_json::Value;

/// The path in the variable `key`, which must be there when it is set; else `default` in the
/// repository, `None` when that isn't there.
fn given(key: &str, default: &str) -> Option<PathBuf> {
    let Some(path) = std::env::var_os(key).map(PathBuf::from) else {
        return Some(repo().join(default)).filter(|path| path.exists());
    };
    assert!(path.exists(), "{key} is {}, and nothing is there", path.display());
    Some(path)
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// How far a colour may be off: some mock-ups round the DS's 5 bits another way.
const ROUNDING: i32 = 4;

/// The first pixel that differs from the mock-up's, outside the places `without` (x, y, width, height).
fn first_difference(ours: &Picture, theirs: &[u8], without: &[[usize; 4]]) -> Option<(usize, usize)> {
    let differs = |ours: u32, theirs: &[u8; 4]| {
        let [a, r, g, b] = ours.to_be_bytes();
        let shown = theirs[3] > 127;
        let off = [r, g, b].iter().zip(theirs).any(|(x, y)| (*x as i32 - *y as i32).abs() > ROUNDING);
        (a > 127) != shown || (shown && off)
    };
    let left_out = |x: usize, y: usize| {
        without.iter().any(|&[l, t, w, h]| (l..l + w).contains(&x) && (t..t + h).contains(&y))
    };
    let pixels = ours.pixels.iter().zip(theirs.as_chunks::<4>().0).enumerate();
    pixels
        .map(|(at, (ours_, theirs))| ((at % ours.wide, at / ours.wide), differs(*ours_, theirs)))
        .find(|&((x, y), off)| off && !left_out(x, y))
        .map(|(at, _)| at)
}

/// An approved picture a part is compared with (`mockups` in the list).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mockup {
    picture: String,
    size: Option<(usize, usize)>,
    #[serde(default)]
    tones: BTreeMap<String, String>,
    #[serde(default)]
    without: Vec<[usize; 4]>,
}

/// What is wrong with the part `name` beside `mockup` in the folder `mockups`; `None`: nothing.
fn compared(art: &ScreenArt, name: &str, mockup: &Mockup, mockups: &Path) -> Option<String> {
    let picture = &mockup.picture;
    let tone = |hex: &String| 0xFF00_0000 | u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap();
    let tones: Vec<(&str, u32)> = mockup.tones.iter().map(|(role, hex)| (role.as_str(), tone(hex))).collect();
    let ours = match art.part(name, mockup.size, &tones) {
        Ok(ours) => ours,
        Err(why) => return Some(why),
    };
    let file = match std::fs::read(mockups.join(format!("{picture}.png"))) {
        Ok(file) => file,
        Err(e) => return Some(format!("{name}: {picture}.png: {e}")),
    };
    let Some((wide, high, theirs)) = png::decode(&file) else {
        return Some(format!("{name}: {picture}.png isn't 8-bit RGBA"));
    };
    if (ours.wide, ours.high) != (wide as usize, high as usize) {
        return Some(format!("{name}: {} x {}, {picture} is {wide} x {high}", ours.wide, ours.high));
    }
    first_difference(&ours, &theirs, &mockup.without)
        .map(|at| format!("{name}: differs from {picture}, first at {at:?}"))
}

#[test]
fn every_part_is_in_the_rom_and_equals_its_mockups() {
    let Some(rom) = given("DUO_ROM", "build/Duotone.nds") else {
        eprintln!("skipped: no ROM in build/, and DUO_ROM isn't set");
        return;
    };
    let art = ScreenArt::open(&rom);
    let mut wrong: Vec<String> =
        art.missing().iter().chain(art.without()).map(|(name, why)| format!("{name}: {why}")).collect();
    let mut count = 0;
    if let Some(mockups) = given("DUO_MOCKUPS", "build/mockups-b2/art") {
        let list = std::fs::read_to_string(repo().join("src/ui/parts.json")).unwrap();
        let list: Value = serde_json::from_str(&list).unwrap();
        for (name, part) in list["parts"].as_object().unwrap() {
            let of_part: Vec<Mockup> =
                part.get("mockups").map_or_else(Vec::new, |m| Vec::deserialize(m).unwrap());
            count += of_part.len();
            wrong.extend(of_part.iter().filter_map(|mockup| compared(&art, name, mockup, &mockups)));
        }
        assert!(count > 0, "the list names no mock-up");
    }
    println!("{} parts, {} KB; {count} mock-ups compared", art.count(), art.bytes() / 1024);
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The badges stand whole in their pictures: something in the middle, nothing on the rim.
#[test]
fn the_big_badges() {
    let Some(rom) = given("DUO_ROM", "build/Duotone.nds") else {
        eprintln!("skipped: no ROM in build/, and DUO_ROM isn't set");
        return;
    };
    let art = ScreenArt::open(&rom);
    for name in (0..8).map(|k| format!("badge.big.{k}")) {
        let badge = art.part(&name, None, &[]).unwrap();
        let solid = |x: usize, y: usize| badge.pixels[y * badge.wide + x] >> 24 != 0;
        let count = badge.pixels.iter().filter(|pixel| **pixel >> 24 == 255).count();
        assert!(count > badge.pixels.len() / 10, "{name}: only {count} solid pixels");
        assert!((0..badge.wide).all(|x| !solid(x, 0) && !solid(x, badge.high - 1)), "{name} is cut off");
        assert!((0..badge.high).all(|y| !solid(0, y) && !solid(badge.wide - 1, y)), "{name} is cut off");
        if let Some(folder) = std::env::var_os("DUO_LOOK_PICTURES") {
            let rgba: Vec<u8> = badge
                .pixels
                .iter()
                .flat_map(|pixel| {
                    let [a, r, g, b] = pixel.to_be_bytes();
                    [r, g, b, a]
                })
                .collect();
            let file = png::encode(badge.wide as u32, badge.high as u32, &rgba);
            std::fs::write(Path::new(&folder).join(format!("{name}.png")), file).unwrap();
        }
    }
}
