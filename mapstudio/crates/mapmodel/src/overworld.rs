//! Overworld sprites: how the people, Pokémon and item balls standing on the maps look.
//!
//! Each character in a zone's events file names an **overworld model** (character +2). The game
//! looks it up in the model table, NARC `a/0/4/7` entry 0: 28 bytes per model, read here as 14
//! little-endian u16 fields:
//!
//! | Field | What |
//! |---|---|
//! | [2] | the model's **id**: what the events file names. Ids 0–376 are the table index too; walking Pokémon are 0x1000 + … and doors / props 0x2000 + … (so look models up by id, not by index) |
//! | [3] | low byte 1; high byte = the animation kind (0x02 most people, 0x09 people with extra poses, 0x0A / 0x0B Pokémon, 0x10 big legendaries, …) |
//! | [10] | its file in `a/0/4/8` |
//!
//! Entry 0 is a header of sorts (field [0] = 1008, the number of entries). The other fields
//! (shadow, size, …) aren't needed here; [`OverworldTable`] keeps every entry's 28 bytes whole.
//!
//! The file in `a/0/4/8` is a **BTX0 texture set**: one 32 × 32 (big ones 64 × 64) picture per
//! frame of the walk cycle, in order, all with one palette. 40 models have a `BMD0` (a 3D
//! model: boulders, doors, props) instead: they have no sprite and the editor keeps a marker.
//!
//! Which frame faces where depends on how many frames there are (checked against the pictures of
//! models 1, 3, 9, 78, 83, 87, 100, 357, 377, 378 and a mirror test of the side frames):
//!
//! | Frames | up | down | left | right |
//! |---|---|---|---|---|
//! | 12 or more (people who walk and run) | 0 | 3 | 6 | 9 |
//! | 7 (most townsfolk: back, back step, front, front step, side, two side steps) | 0 | 2 | 4 | 4 mirrored |
//! | 9, 10, 11 | 0 | 3 | 4 | 4 mirrored |
//! | 8 (Pokémon, kind 0x0A / 0x0B) | 0 | 2 | 4 | 6 |
//! | 6 (Pokémon) | 0 | 2 | 4 | 4 mirrored |
//! | 4 (one per direction) | 0 | 1 | 2 | 3 |
//! | 1, 2, 3, 5 (item balls, signs, special poses) | 0 | 0 | 0 | 0 |
//!
//! Kind 0x10 (Kyurem and the other big legendaries, 15 frames of 64 × 64) only has 4 real frames
//! (the rest are blank test pictures): frame 0 is used whichever way it faces.

use crate::read::slice;
use crate::{parse_textures, Error, Result, Texture};

/// Bytes per model in the table.
pub const ENTRY_SIZE: usize = 28;

/// Where the table and the sprites are in the ROM.
pub const TABLE_NARC: &str = "a/0/4/7";
/// See [`TABLE_NARC`].
pub const SPRITES_NARC: &str = "a/0/4/8";

/// One model of the table, its 28 bytes kept whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OverworldEntry {
    /// The bytes as the table stores them.
    pub raw: [u8; ENTRY_SIZE],
}

impl OverworldEntry {
    /// u16 field `i` (0–13).
    pub fn field(&self, i: usize) -> u16 {
        u16::from_le_bytes([self.raw[2 * i], self.raw[2 * i + 1]])
    }
    /// The id the events files use (field [2]).
    pub fn id(&self) -> u16 {
        self.field(2)
    }
    /// The animation kind (field [3]'s high byte).
    pub fn kind(&self) -> u8 {
        self.raw[7]
    }
    /// Its file in `a/0/4/8` (field [10]).
    pub fn sprite_file(&self) -> u16 {
        self.field(10)
    }
}

/// The overworld model table (`a/0/4/7` entry 0).
#[derive(Clone, Debug, Default)]
pub struct OverworldTable {
    /// Every entry, in the table's order.
    pub entries: Vec<OverworldEntry>,
    /// Bytes after the last whole entry (none in Black 2; kept so [`Self::to_bytes`] is exact).
    pub tail: Vec<u8>,
}

impl OverworldTable {
    /// Reads the table.
    pub fn parse(bytes: &[u8]) -> Result<OverworldTable> {
        let n = bytes.len() / ENTRY_SIZE;
        let mut entries = Vec::with_capacity(n);
        for i in 0..n {
            let s = slice(bytes, i * ENTRY_SIZE, ENTRY_SIZE, "overworld entry")?;
            // Rust note: `try_into` turns a slice into a fixed-size array; it can only fail if
            // the length is wrong, which `slice` already made sure of.
            let raw: [u8; ENTRY_SIZE] =
                s.try_into().map_err(|_| Error::Format("overworld entry size".into()))?;
            entries.push(OverworldEntry { raw });
        }
        Ok(OverworldTable { entries, tail: bytes[n * ENTRY_SIZE..].to_vec() })
    }

    /// The table's bytes again (identical to what was read).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out: Vec<u8> = self.entries.iter().flat_map(|e| e.raw).collect();
        out.extend_from_slice(&self.tail);
        out
    }

    /// The model the events files call `id` (entry 0, the header, is never it).
    pub fn get(&self, id: u16) -> Option<&OverworldEntry> {
        self.entries.iter().skip(1).find(|e| e.id() == id)
    }
}

/// A model's frames, decoded.
#[derive(Clone, Debug)]
pub struct OverworldSprite {
    /// The animation kind (see the module notes).
    pub kind: u8,
    /// Every frame, in the file's order.
    pub frames: Vec<Texture>,
}

/// The heroes' sheets' animation kind (Nate 231, Rosa 240): walking and running pictures.
pub const HERO_KIND: u8 = 0x1;
/// How many frames a hero's sheet has: 12 walking, then 12 running.
pub const HERO_FRAMES: usize = 24;
/// Where a hero's running pictures start (in the walking ones' order).
pub const RUN_FRAMES_FROM: usize = 12;

impl OverworldSprite {
    /// Reads a model's file from `a/0/4/8`. `Ok(None)` when it isn't a sprite (a 3D model, or a
    /// texture set with nothing in it).
    pub fn parse(file: &[u8], kind: u8) -> Result<Option<OverworldSprite>> {
        if file.get(0..4) != Some(b"BTX0") {
            return Ok(None);
        }
        let frames = parse_textures(file)?;
        if frames.is_empty() {
            return Ok(None);
        }
        // the frames are listed in the dictionary's order; their names end in ".0", ".1", …
        Ok(Some(OverworldSprite { kind, frames }))
    }

    /// The frame shown facing `facing` (0 up, 1 down, 2 left, 3 right; anything else = down)
    /// and whether it's drawn mirrored. See the table in the module notes.
    pub fn frame_for(&self, facing: u16) -> (usize, bool) {
        let n = self.frames.len();
        // Rust note: a tuple of four can be picked whole by `match` and taken apart after.
        let (up, down, left, right) = match n {
            _ if self.kind == 0x10 => ((0, false), (0, false), (0, false), (0, false)),
            12.. => ((0, false), (3, false), (6, false), (9, false)),
            8 => ((0, false), (2, false), (4, false), (6, false)),
            // 7: frame 3 is the front's step, not its standing picture (seen on models 9, 11,
            // 14, 28 side by side, 2026-12-03; the old table showed the step)
            7 => ((0, false), (2, false), (4, false), (4, true)),
            9..=11 => ((0, false), (3, false), (4, false), (4, true)),
            6 => ((0, false), (2, false), (4, false), (4, true)),
            4 => ((0, false), (1, false), (2, false), (3, false)),
            _ => ((0, false), (0, false), (0, false), (0, false)),
        };
        match facing {
            0 => up,
            2 => left,
            3 => right,
            _ => down,
        }
    }

    /// The walk cycle facing `facing`: four (frame, mirrored) steps, stand / step / stand /
    /// other step, as the game plays them while a person walks a tile and a half. Sprites with
    /// 12+ frames have three per facing (stand, left foot, right foot), 8 or 6 frames two
    /// (stand, step); 7 frames (townsfolk) one step for the back and front (the other foot = it
    /// mirrored: those pictures are symmetric) and two for the side; the rest have no walk frames
    /// (four times the standing one).
    pub fn walk_cycle(&self, facing: u16) -> [(usize, bool); 4] {
        let (b, m) = self.frame_for(facing);
        let n = self.frames.len();
        if self.kind == 0x10 {
            return [(b, m); 4];
        }
        match n {
            12.. => [(b, m), (b + 1, m), (b, m), (b + 2, m)],
            7 if b < 4 => [(b, m), (b + 1, m), (b, m), (b + 1, !m)],
            7 => [(b, m), (b + 1, m), (b, m), (b + 2, m)],
            6 | 8 => [(b, m), (b + 1, m), (b, m), (b + 1, m)],
            _ => [(b, m); 4],
        }
    }

    /// The run cycle facing `facing` (as [`OverworldSprite::walk_cycle`]), for the sheets that
    /// have one: the heroes' (kind 1, 24 frames: Nate 231, Rosa 240), whose frames 12–23 are
    /// the running pictures in the walking ones' order (seen on 240's sheet, 2026-12-09:
    /// hair flying, leaning forward). `None` for every other sheet: it runs with its walk cycle.
    pub fn run_cycle(&self, facing: u16) -> Option<[(usize, bool); 4]> {
        if self.kind != HERO_KIND || self.frames.len() < HERO_FRAMES {
            return None;
        }
        Some(self.walk_cycle(facing).map(|(i, m)| (i + RUN_FRAMES_FROM, m)))
    }

    /// Frame `i` facing the way its walk-cycle entry says, mirrored when it is.
    pub fn frame_picture(&self, i: usize, mirror: bool) -> Texture {
        let t = &self.frames[i.min(self.frames.len() - 1)];
        if mirror {
            mirrored(t)
        } else {
            t.clone()
        }
    }

    /// The picture facing `facing`, mirrored already when the frame is.
    pub fn picture(&self, facing: u16) -> Texture {
        let (i, mirror) = self.frame_for(facing);
        let t = &self.frames[i.min(self.frames.len() - 1)];
        if mirror {
            mirrored(t)
        } else {
            t.clone()
        }
    }
}

/// `t` flipped left to right.
pub fn mirrored(t: &Texture) -> Texture {
    let (w, h) = (t.width as usize, t.height as usize);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (s, d) = ((y * w + x) * 4, (y * w + (w - 1 - x)) * 4);
            rgba[d..d + 4].copy_from_slice(&t.rgba[s..s + 4]);
        }
    }
    Texture { rgba, ..t.clone() }
}

/// Model `id`'s sprite, from the table's bytes and a way to get `a/0/4/8` entries.
/// `Ok(None)` = the model has no sprite (unknown id, 3D model, missing file).
///
/// Rust note: `impl Fn(u16) -> Option<&'a [u8]>` takes any function or closure with that shape,
/// so the ROM reader and the browser (which fetched the entries) can both use this.
pub fn load_sprite<'a>(
    table: &OverworldTable,
    id: u16,
    file: impl Fn(u16) -> Option<&'a [u8]>,
) -> Result<Option<OverworldSprite>> {
    let Some(e) = table.get(id) else { return Ok(None) };
    let Some(bytes) = file(e.sprite_file()) else { return Ok(None) };
    OverworldSprite::parse(bytes, e.kind())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blank(n: usize) -> OverworldSprite {
        let t = Texture {
            name: String::new(),
            palette_name: None,
            width: 1,
            height: 1,
            format: 7,
            rgba: vec![0; 4],
        };
        OverworldSprite { kind: 0, frames: vec![t; n] }
    }

    #[test]
    fn walk_cycles_step_with_both_feet() {
        // 12 frames: down = 3 stand, 4 and 5 the steps
        assert_eq!(blank(12).walk_cycle(1), [(3, false), (4, false), (3, false), (5, false)]);
        // 6 frames: right = left's frames mirrored
        assert_eq!(blank(6).walk_cycle(3), [(4, true), (5, true), (4, true), (5, true)]);
        // 7 frames: the front's one step and the same mirrored; the side's two steps
        assert_eq!(blank(7).walk_cycle(1), [(2, false), (3, false), (2, false), (3, true)]);
        assert_eq!(blank(7).walk_cycle(3), [(4, true), (5, true), (4, true), (6, true)]);
        // one frame: nothing to walk with
        assert_eq!(blank(1).walk_cycle(2), [(0, false); 4]);
    }

    #[test]
    fn heroes_run_with_their_second_twelve_frames() {
        let mut hero = blank(24);
        hero.kind = 0x1;
        assert_eq!(hero.run_cycle(1), Some([(15, false), (16, false), (15, false), (17, false)]));
        // a townsperson's sheet (12 frames) or another kind: no running pictures
        assert_eq!(blank(12).run_cycle(1), None);
        assert_eq!(blank(24).run_cycle(1), None);
    }

    fn rom() -> Option<ndsfs::Rom> {
        let path = ndsfs::default_rom_path()?;
        Some(ndsfs::Rom::open(&path).expect("open ROM"))
    }

    /// Opaque pixels of a picture.
    fn opaque(t: &Texture) -> usize {
        t.rgba.chunks(4).filter(|p| p[3] > 0).count()
    }

    /// How many pixels of `a` equal `b` read left to right / mirrored.
    fn likeness(a: &Texture, b: &Texture) -> (usize, usize) {
        let w = a.width as usize;
        let (mut same, mut mirror) = (0, 0);
        for y in 0..a.height as usize {
            for x in 0..w {
                let pa = &a.rgba[(y * w + x) * 4..][..4];
                same += (pa == &b.rgba[(y * w + x) * 4..][..4]) as usize;
                mirror += (pa == &b.rgba[(y * w + w - 1 - x) * 4..][..4]) as usize;
            }
        }
        (same, mirror)
    }

    #[test]
    fn frames_by_count() {
        let blank = Texture {
            name: String::new(),
            palette_name: None,
            width: 1,
            height: 1,
            format: 3,
            rgba: vec![0; 4],
        };
        let s = |n: usize, kind: u8| OverworldSprite { kind, frames: vec![blank.clone(); n] };
        assert_eq!(s(12, 2).frame_for(3), (9, false));
        assert_eq!(s(7, 2).frame_for(3), (4, true));
        assert_eq!(s(7, 2).frame_for(1), (2, false));
        assert_eq!(s(10, 2).frame_for(1), (3, false));
        assert_eq!(s(8, 0x0A).frame_for(1), (2, false));
        assert_eq!(s(6, 0x0A).frame_for(3), (4, true));
        assert_eq!(s(4, 4).frame_for(2), (2, false));
        assert_eq!(s(1, 2).frame_for(0), (0, false));
        assert_eq!(s(15, 0x10).frame_for(2), (0, false));
        assert_eq!(s(12, 2).frame_for(99), (3, false)); // unknown facing: down
    }

    #[test]
    fn mirror_twice_is_the_same() {
        let t = Texture {
            name: "t".into(),
            palette_name: None,
            width: 2,
            height: 1,
            format: 3,
            rgba: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        assert_eq!(mirrored(&t).rgba, vec![5, 6, 7, 8, 1, 2, 3, 4]);
        assert_eq!(mirrored(&mirrored(&t)).rgba, t.rgba);
    }

    #[test]
    fn known_models() {
        let Some(rom) = rom() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let bytes = rom.narc(TABLE_NARC).unwrap().files[0].clone();
        let table = OverworldTable::parse(&bytes).unwrap();
        assert_eq!(table.to_bytes(), bytes, "the table reads back byte for byte");
        assert_eq!(table.entries.len(), 1008);
        let files = rom.narc(SPRITES_NARC).unwrap();
        let get = |i: u16| files.files.get(i as usize).map(std::vec::Vec::as_slice);
        // (id, frames, frame size): 9 a girl, 3 a trainer pose, 87 a person who walks and
        // runs, 83 the daily dealer (black suit), 78 the nurse, 4097 a walking Ivysaur
        for (id, frames, size) in
            [(9u16, 7usize, 32u32), (3, 4, 32), (87, 12, 32), (83, 7, 32), (78, 9, 32), (4097, 6, 32)]
        {
            let s =
                load_sprite(&table, id, get).unwrap().unwrap_or_else(|| panic!("model {id} has no sprite"));
            assert_eq!(s.frames.len(), frames, "model {id}");
            for f in &s.frames {
                assert_eq!((f.width, f.height), (size, size), "model {id}");
                assert_eq!(f.rgba.len(), (size * size * 4) as usize);
            }
            for facing in 0..4 {
                let p = s.picture(facing);
                assert!(opaque(&p) > 60, "model {id} facing {facing}: {} opaque pixels", opaque(&p));
                assert!(opaque(&p) < 700, "model {id} facing {facing}: see-through background");
            }
        }
        // people who walk and run: the right frame is the left one mirrored (nearly: shading)
        let s = load_sprite(&table, 87, get).unwrap().unwrap();
        let (same, mirror) = likeness(&s.frames[6], &s.frames[9]);
        assert!(mirror > 1000 && same < 900, "{same} {mirror}");
        // a 3D model (a boulder) has no sprite
        assert!(load_sprite(&table, 0, get).unwrap().is_none());
        // an unknown id has none either
        assert!(load_sprite(&table, 9999, get).unwrap().is_none());
    }

    #[test]
    fn every_sprite_reads() {
        let Some(rom) = rom() else { return };
        let table = OverworldTable::parse(&rom.narc(TABLE_NARC).unwrap().files[0]).unwrap();
        let files = rom.narc(SPRITES_NARC).unwrap();
        let mut sprites = 0;
        for e in table.entries.iter().skip(1) {
            if let Some(b) = files.files.get(e.sprite_file() as usize) {
                if let Some(s) = OverworldSprite::parse(b, e.kind())
                    .unwrap_or_else(|err| panic!("model {}: {err}", e.id()))
                {
                    for facing in 0..4 {
                        let (i, _) = s.frame_for(facing);
                        assert!(i < s.frames.len(), "model {} facing {facing}", e.id());
                    }
                    sprites += 1;
                }
            }
        }
        // 1008 entries: the header, 40 3D models, the rest sprites
        assert!(sprites > 950, "{sprites}");
    }
}
