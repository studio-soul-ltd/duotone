//! # duo-ondevice: the app's ROM-made files, made on the player's device
//!
//! The emulator's overlays need names, text and pictures from the game: `battle_data.tsv`, the
//! Pokémon / item / type icons, the save screen's 3D Black Kyurem with his room and cry. They are
//! Nintendo's, so the app may not carry them (docs/legal/never-ship.md). Instead the app makes
//! them on first start from `Duotone.nds`, which it has just built from the player's own Black 2
//! (IronPatch.cpp + the Duotone patch). On the Mac the same files come from tools/gen_battle_data.py
//! and tools/kyurem_model.py; this library makes them the same (tests/mac_identity.rs checks it
//! against the Mac's build/). The whole list and the plan: docs/ON_DEVICE_FILES.md.
//!
//! ```text
//! check::check(base ROM)          is it a clean Black 2 we take? (before patching)
//! make_all(Duotone.nds, out dir)  battle_data.tsv, icons/, item_icons/, type_icons/, kyurem/gltf/
//! needed(Duotone.nds, out dir)    false while the stamp says they're up to date
//! ```
//!
//! The C API (start on a thread, progress 0–100, done / error text) is in engine/capi
//! (`duo_ondevice_*`), so it lives in the app's one Rust library.
//!
//! Reading order: [`nds`] (ROM + NARC files), [`text`], [`battle_data`], [`png`], [`icons`],
//! [`kyurem`], [`check`], then this file. Apart: [`learnable`], the Moves screen's "Can learn" list
//! from the ROM's learnsets, and [`screen_art`], the game's screen parts and fonts for the app's own
//! menus (both called through the C API while playing, not at first start; neither makes a file).

pub mod battle_data;
pub mod check;
pub mod icons;
pub mod kyurem;
pub mod learnable;
pub mod nds;
mod nitro;
pub mod png;
pub mod screen_art;
pub mod text;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// What went wrong, in words (shown on the first-start screen).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl Error {
    pub fn new(msg: impl Into<String>) -> Error {
        Error(msg.into())
    }

    /// Rust note: functions that take `fn(io::Error) -> Error` can be passed by name to
    /// `map_err`, as in `.map_err(Error::io)`.
    pub fn io(e: std::io::Error) -> Error {
        Error(format!("file error: {e}"))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// How far a job has got, shared with the thread that shows it.
///
/// Rust note: `AtomicU32` is a number several threads may read and write without a lock;
/// the step's words need a `Mutex` (a `String` can't be changed atomically).
#[derive(Default)]
pub struct Progress {
    percent: AtomicU32,
    step: Mutex<String>,
}

impl Progress {
    pub fn percent(&self) -> u32 {
        self.percent.load(Ordering::Relaxed)
    }

    pub fn step(&self) -> String {
        self.step.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub fn set(&self, percent: u32, step: &str) {
        self.percent.store(percent.min(100), Ordering::Relaxed);
        *self.step.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = step.to_string();
    }
}

/// The steps, with how much of the bar each takes (roughly their share of the time).
const STEPS: [(&str, u32); 8] = [
    ("Names and moves", 14),
    ("Pokémon icons", 8),
    ("Item icons", 7),
    ("Type icons", 1),
    ("Black Kyurem", 40),
    ("His roar", 14),
    ("The Giant Chasm", 12),
    ("His cry", 4),
];

/// What [`make_all`] made.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
    pub tsv_lines: usize,
    pub pokemon_icons: usize,
    pub item_icons: usize,
    pub type_icons: usize,
    /// the save screen's Kyurem (false: the save screen shows its own backdrop)
    pub kyurem: bool,
    pub roar: bool,
    pub chasm: bool,
    pub cry: bool,
}

/// The folder new files are made in before they replace the old ones (inside `out`, so the
/// final moves are renames on the same disk).
const STAGING: &str = ".ondevice-new";
/// The stamp file: what the files were made from (see [`needed`]).
pub const STAMP: &str = "ondevice.stamp";

/// Makes every file from the built ROM at `rom` into `out` (the app's `build/` folder, where
/// Duotone.nds lives): battle_data.tsv, icons/, item_icons/, type_icons/, kyurem/gltf/. The old
/// ones are replaced only once all the new ones are made; the stamp is written last.
pub fn make_all(rom_path: &Path, out: &Path, progress: &Progress) -> Result<Summary, Error> {
    let rom = nds::Rom::open(rom_path)?;
    let stage = out.join(STAGING);
    if stage.exists() {
        std::fs::remove_dir_all(&stage).map_err(Error::io)?;
    }
    std::fs::create_dir_all(&stage).map_err(Error::io)?;
    let mut done = 0;
    let mut step = |k: usize| {
        progress.set(done, STEPS[k].0);
        done += STEPS[k].1;
    };
    let mut s = Summary::default();

    step(0);
    let tsv = battle_data::make(&rom)?;
    s.tsv_lines = tsv.lines().count();
    std::fs::write(stage.join("battle_data.tsv"), &tsv).map_err(Error::io)?;
    let species = text::lines(rom.narc("a/0/0/2")?.get(90)).len();
    step(1);
    s.pokemon_icons = icons::pokemon(&rom, &stage.join("icons"), species)?;
    step(2);
    s.item_icons = icons::items(&rom, &stage.join("item_icons"))?;
    step(3);
    s.type_icons = icons::types(&rom, &stage.join("type_icons"))?;

    // The Kyurem files are a nicety: if they don't come out, the save screen keeps its backdrop.
    let gltf = stage.join("kyurem").join("gltf");
    step(4);
    s.kyurem = kyurem::title(&rom, &gltf).is_ok();
    if s.kyurem {
        step(5);
        s.roar = kyurem::roar(&rom, &gltf).unwrap_or(false);
        step(6);
        s.chasm = kyurem::chasm(&rom, &gltf).unwrap_or(false);
        step(7);
        s.cry = kyurem::cry(&rom, &gltf).unwrap_or(false);
    }

    progress.set(99, "Putting them in place");
    let mut moves: Vec<PathBuf> =
        ["battle_data.tsv", "icons", "item_icons", "type_icons"].iter().map(PathBuf::from).collect();
    if s.kyurem {
        moves.push(Path::new("kyurem").join("gltf"));
        std::fs::create_dir_all(out.join("kyurem")).map_err(Error::io)?;
    }
    for m in &moves {
        let target = out.join(m);
        if target.is_dir() {
            std::fs::remove_dir_all(&target).map_err(Error::io)?;
        } else if target.exists() {
            std::fs::remove_file(&target).map_err(Error::io)?;
        }
        std::fs::rename(stage.join(m), &target).map_err(Error::io)?;
    }
    std::fs::remove_dir_all(&stage).ok();
    std::fs::write(out.join(STAMP), stamp_text(rom_path)?).map_err(Error::io)?;
    progress.set(100, "Done");
    Ok(s)
}

/// FNV-1a: a quick fingerprint of what's compiled in (not a security hash).
fn fnv(parts: &[&str]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for p in parts {
        for &b in p.as_bytes() {
            h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
        }
        h = (h ^ 0xFF).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Bump when what this library makes changes in a way the inputs' fingerprint doesn't show.
const FORMAT: u32 = 1;

/// What the files are made from: this library's format, the Duotone files compiled into it,
/// and the built ROM's size and time (IronPatch writes a new Duotone.nds whenever the patch
/// changes, so a new time means a new ROM).
fn stamp_text(rom: &Path) -> Result<String, Error> {
    let meta = std::fs::metadata(rom).map_err(Error::io)?;
    let time = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let mut parts = vec![env!("CARGO_PKG_VERSION")];
    parts.extend(battle_data::INPUTS);
    let inputs = fnv(&parts);
    Ok(format!("duo-ondevice {FORMAT} {inputs:016x} {} {time}\n", meta.len()))
}

/// True when the files in `out` are missing or were made from something else (another ROM, an
/// older app): the app then runs [`make_all`] before the save screen.
pub fn needed(rom: &Path, out: &Path) -> bool {
    match (std::fs::read_to_string(out.join(STAMP)), stamp_text(rom)) {
        (Ok(have), Ok(want)) => have != want || !out.join("battle_data.tsv").exists(),
        _ => true,
    }
}
