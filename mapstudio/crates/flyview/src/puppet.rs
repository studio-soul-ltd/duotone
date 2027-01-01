//! A Pokémon's battle animation read from the ROM in place and drawn frame by frame: the
//! front's **puppet** (docs/SPRITES.md "Files" and "Drawing a frame"; `tools/extract_sprite.py`
//! `render()` is the Python twin this follows step for step).
//!
//! A species' front is five files besides its still, at `20 × species + k` in `a/0/0/4` (a
//! trainer's has the same files in another archive and order: [`TRAINER`]):
//!
//! - `k = 2`, the **parts sheet**: an NCGR, LZ11, a 4-bit bitmap (row by row, not tiles);
//! - `k = 5`, the **part animations** (NANR, LZ11): each a list of frames, a frame = a cell and
//!   how it is turned, scaled and moved, for so many game frames (1/60 s);
//! - `k = 6`, the **puppets** (NMCR): each a list of nodes, a node = a part animation placed at
//!   an offset;
//! - `k = 7`, the **body animations** (NMAR, same layout as the NANR): frames that pick a puppet
//!   and move it as a whole;
//! - `k = 8`, the **cells** (NCEC, not a Nitro file): each cell as up to two rectangles cut from
//!   the sheet, which the game draws as textured quads;
//! - `k = 18`, the palette, as for the still.
//!
//! A frame at game frame `t`: the first body animation's frame picks a puppet; each node runs
//! its part animation on a clock that restarts when the puppet changes; the part's frame picks a
//! cell, drawn through (body move) × (node offset) × (part move). Node 0 is drawn on top (nodes
//! drawn last to first). Pixels are palette numbers (0 = see-through), so a caller can colour
//! them and find a colour's pixels (Dialga's eye is his only red: [`crate::battle_cards`]).
//!
//! Every frame is drawn into one box, the same for the whole loop ([`Puppet::read`] draws the
//! loop once to find it), so the Pokémon moves inside a picture that doesn't change size: the
//! box's bottom row is the lowest drawn pixel of any frame (the feet), and it has [`PAD`] see-
//! through pixels on its other sides (room for a glow round the edge).

use crate::battlers::{lz11, palette, section, ARCHIVE, FILES_PER_SPECIES, PALETTE};
use ndsfs::NarcView;

/// Where an archive keeps an animation's files: so many files for each picture, and which of them
/// is which (`docs/SPRITES.md`).
struct Files {
    each: usize,
    sheet: usize,
    part_anims: usize,
    puppets: usize,
    body_anims: usize,
    cells: usize,
    palette: usize,
}

/// A species' front in [`ARCHIVE`].
const POKEMON: Files = Files {
    each: FILES_PER_SPECIES,
    sheet: 2,
    part_anims: 5,
    puppets: 6,
    body_anims: 7,
    cells: 8,
    palette: PALETTE,
};

/// The trainers' fronts' archive.
const TRAINER_ARCHIVE: &str = "a/0/7/1";

/// A trainer's front in [`TRAINER_ARCHIVE`] (file 0 is the still).
const TRAINER: Files =
    Files { each: 8, sheet: 1, part_anims: 3, puppets: 4, body_anims: 5, cells: 6, palette: 7 };

/// The canvas a frame is drawn on before it is cut to the loop's box (pixels), and where the
/// body's origin sits on it (the middle across, three quarters down: as `extract_sprite.py`).
const CANVAS: usize = 192;
const ORIGIN: (f32, f32) = (96.0, 144.0);

/// See-through pixels left round the drawn box, except below the feet.
pub const PAD: usize = 8;

/// Game frames a second (the animations' durations count these).
pub const TICKS_PER_SECOND: f32 = 60.0;

/// One rectangle of a cell: where it sits round the cell's origin (pixels, y down) and where
/// its pixels are on the sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    u: f32,
    v: f32,
}

/// One frame of an animation (part or body): what it shows and how it moves it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    /// Game frames it lasts (0 = skipped).
    ticks: u32,
    /// The cell (part animations) or puppet (body animations) it shows.
    index: usize,
    /// Turn, degrees, positive = clockwise on screen.
    degrees: f32,
    scale: (f32, f32),
    shift: (f32, f32),
}

/// One node of a puppet: a part animation at an offset.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Node {
    part: usize,
    at: (f32, f32),
}

/// A drawn frame: palette numbers (0 = see-through), row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub index: Vec<u8>,
    /// Where each pixel came from on the parts sheet (its x, y: [`Frame::from_sheet`]), so a
    /// look can pick one part's pixels however the animation moves it (Palkia's eye, not the
    /// pearl of the same colour); empty when not known (a frame made by hand).
    pub sheet_xy: Vec<[u16; 2]>,
}

/// [`Frame::sheet_xy`] of a see-through pixel.
pub const NOT_ON_SHEET: [u16; 2] = [u16::MAX, u16::MAX];

impl Frame {
    /// A frame whose pixels' places on the sheet aren't known.
    pub fn plain(width: usize, height: usize, index: Vec<u8>) -> Frame {
        Frame { width, height, index, sheet_xy: Vec::new() }
    }

    /// Pixel `i`'s place on the parts sheet (x, y), if it was drawn from it.
    pub fn from_sheet(&self, i: usize) -> Option<[u16; 2]> {
        self.sheet_xy.get(i).copied().filter(|&xy| xy != NOT_ON_SHEET)
    }
}

/// A species' front animation, decoded once, drawn at any game frame.
#[derive(Clone, Debug)]
pub struct Puppet {
    /// The parts sheet's palette numbers, row by row.
    sheet: Vec<u8>,
    sheet_w: usize,
    sheet_h: usize,
    /// The normal palette (colour 0 is see-through).
    pub colours: [[u8; 3]; 16],
    cells: Vec<Vec<Rect>>,
    parts: Vec<Vec<Pose>>,
    puppets: Vec<Vec<Node>>,
    /// The first body animation (the one that loops in battle).
    body: Vec<Pose>,
    /// The loop's box on the canvas: x0, y0, x1, y1 (end exclusive), padded.
    frame_box: [usize; 4],
}

/// A 2 × 3 matrix (a b c / d e f): x' = a x + b y + c, y' = d x + e y + f.
type M = [f32; 6];

/// Scale, then turn, then move (`extract_sprite.py` `srt`).
fn srt(degrees: f32, (sx, sy): (f32, f32), (tx, ty): (f32, f32)) -> M {
    let (s, c) = degrees.to_radians().sin_cos();
    [c * sx, -s * sy, tx, s * sx, c * sy, ty]
}

/// `a` after `b`.
fn mul(a: M, b: M) -> M {
    [
        a[0] * b[0] + a[1] * b[3],
        a[0] * b[1] + a[1] * b[4],
        a[0] * b[2] + a[1] * b[5] + a[2],
        a[3] * b[0] + a[4] * b[3],
        a[3] * b[1] + a[4] * b[4],
        a[3] * b[2] + a[4] * b[5] + a[5],
    ]
}

fn moved(p: &Pose) -> M {
    srt(p.degrees, p.scale, p.shift)
}

/// Little-endian readers that give `None` past the end (a damaged file is refused, never a
/// panic).
fn u16_at(d: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
fn i16_at(d: &[u8], at: usize) -> Option<i16> {
    Some(i16::from_le_bytes(d.get(at..at + 2)?.try_into().ok()?))
}
fn u32_at(d: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}
fn i32_at(d: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(d.get(at..at + 4)?.try_into().ok()?))
}

/// A file as stored: LZ11 when it starts so and comes out as a Nitro file, else as it is (a
/// cells file can start with 0x11 by chance: `extract_sprite.py` `unpack`).
fn unpacked(raw: &[u8]) -> Vec<u8> {
    if raw.first() == Some(&0x11) {
        if let Some(d) = lz11(raw) {
            if matches!(d.get(..4), Some(b"RGCN" | b"RECN" | b"RNAN" | b"RCMN" | b"RAMN" | b"RLCN")) {
                return d;
            }
        }
    }
    raw.to_vec()
}

/// The parts sheet: (width, height, palette numbers row by row). A bitmap NCGR is row by row;
/// a tiled one is turned into rows.
fn sheet(ncgr: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let c = section(ncgr, b"RAHC")? + 8;
    let (th, tw) = (u16_at(ncgr, c)? as usize, u16_at(ncgr, c + 2)? as usize);
    let (depth, linear, size) = (u32_at(ncgr, c + 4)?, u32_at(ncgr, c + 12)?, u32_at(ncgr, c + 16)? as usize);
    if depth != 3 {
        return None; // only 4 bits a pixel (every battle sprite)
    }
    let (w, h) = (tw * 8, th * 8);
    let data = ncgr.get(c + 24..)?;
    let n = (size * 2).min(w * h).min(data.len() * 2);
    let mut px = vec![0u8; w * h];
    for i in 0..n {
        let v = data[i >> 1] >> (4 * (i & 1)) & 15;
        if linear != 0 {
            px[i] = v;
        } else {
            let (t, r) = (i / 64, i % 64);
            let (ty, tx) = (t / tw, t % tw);
            px[(ty * 8 + r / 8) * w + tx * 8 + r % 8] = v;
        }
    }
    Some((w, h, px))
}

/// An NANR or NMAR's animations (section KNBA): each a list of frames.
fn animations(f: &[u8]) -> Option<Vec<Vec<Pose>>> {
    let a = section(f, b"KNBA")? + 8;
    let count = u16_at(f, a)? as usize;
    let (seqs, frames, elems) =
        (a + u32_at(f, a + 4)? as usize, a + u32_at(f, a + 8)? as usize, a + u32_at(f, a + 12)? as usize);
    let mut out = Vec::with_capacity(count);
    for s in 0..count {
        let at = seqs + s * 16;
        let (n, kind, off) =
            (u16_at(f, at)? as usize, u32_at(f, at + 4)? & 0xFFFF, u32_at(f, at + 12)? as usize);
        let mut poses = Vec::with_capacity(n);
        for j in 0..n {
            let fa = frames + off + j * 8;
            let (e, ticks) = (elems + u32_at(f, fa)? as usize, u16_at(f, fa + 4)? as u32);
            let index = u16_at(f, e)? as usize;
            let mut p = Pose { ticks, index, degrees: 0.0, scale: (1.0, 1.0), shift: (0.0, 0.0) };
            match kind {
                0 => {}
                1 => {
                    p.degrees = u16_at(f, e + 2)? as f32 * 360.0 / 65536.0;
                    p.scale = (i32_at(f, e + 4)? as f32 / 4096.0, i32_at(f, e + 8)? as f32 / 4096.0);
                    p.shift = (i16_at(f, e + 12)? as f32, i16_at(f, e + 14)? as f32);
                }
                _ => p.shift = (i16_at(f, e + 4)? as f32, i16_at(f, e + 6)? as f32),
            }
            poses.push(p);
        }
        out.push(poses);
    }
    Some(out)
}

/// An NMCR's puppets (section KBCM).
fn puppets(f: &[u8]) -> Option<Vec<Vec<Node>>> {
    let m = section(f, b"KBCM")? + 8;
    let count = u16_at(f, m)? as usize;
    let (list, nodes) = (m + u32_at(f, m + 4)? as usize, m + u32_at(f, m + 8)? as usize);
    (0..count)
        .map(|i| {
            let (n, off) = (u16_at(f, list + i * 8)? as usize, u32_at(f, list + i * 8 + 4)? as usize);
            (0..n)
                .map(|j| {
                    let at = nodes + off + j * 8;
                    Some(Node {
                        part: u16_at(f, at)? as usize,
                        at: (i16_at(f, at + 2)? as f32, i16_at(f, at + 4)? as f32),
                    })
                })
                .collect()
        })
        .collect()
}

/// The cells file: per cell up to two rectangles (x, y 24.8 with y up; size and sheet place
/// 20.12; an all-zero slot is unused).
fn cells(f: &[u8]) -> Option<Vec<Vec<Rect>>> {
    let count = u32_at(f, 0)? as usize;
    (0..count)
        .map(|i| {
            let mut rects = Vec::new();
            for k in 0..2 {
                let at = 12 + 48 * i + 24 * k;
                let v: Vec<i32> = (0..6).map(|j| i32_at(f, at + 4 * j)).collect::<Option<_>>()?;
                if v[2] != 0 && v[3] != 0 {
                    rects.push(Rect {
                        x: v[0] as f32 / 256.0,
                        y: -v[1] as f32 / 256.0,
                        w: v[2] as f32 / 4096.0,
                        h: v[3] as f32 / 4096.0,
                        u: v[4] as f32 / 4096.0,
                        v: v[5] as f32 / 4096.0,
                    });
                }
            }
            Some(rects)
        })
        .collect()
}

/// The pose shown `t` game frames into a looping animation.
fn pose_at(poses: &[Pose], t: u32) -> Option<&Pose> {
    let total: u32 = poses.iter().map(|p| p.ticks).sum();
    let mut t = t % total.max(1);
    for p in poses {
        if t < p.ticks {
            return Some(p);
        }
        t -= p.ticks;
    }
    poses.last()
}

impl Puppet {
    /// Species `species`'s front animation from the battle sprites' archive; `None` when its
    /// files aren't there or don't read (a caller may show the still instead).
    pub fn read(narc: &NarcView, species: u16) -> Option<Puppet> {
        Puppet::from_files(narc, &POKEMON, species)
    }

    /// The front animation of trainer picture `number` from [`trainer_archive`]; `None` as for
    /// [`Puppet::read`].
    pub fn read_trainer(narc: &NarcView, number: u16) -> Option<Puppet> {
        Puppet::from_files(narc, &TRAINER, number)
    }

    fn from_files(narc: &NarcView, files: &Files, number: u16) -> Option<Puppet> {
        let base = number as usize * files.each;
        let file = |k: usize| narc.file(base + k).map(unpacked);
        let (sheet_w, sheet_h, sheet) = sheet(&file(files.sheet)?)?;
        let mut p = Puppet {
            sheet,
            sheet_w,
            sheet_h,
            colours: palette(&file(files.palette)?)?,
            cells: cells(&file(files.cells)?)?,
            parts: animations(&file(files.part_anims)?)?,
            puppets: puppets(&file(files.puppets)?)?,
            body: animations(&file(files.body_anims)?)?.into_iter().next()?,
            frame_box: [0, 0, CANVAS, CANVAS],
        };
        p.frame_box = p.loop_box()?;
        Some(p)
    }

    /// Game frames in one loop of the body animation.
    pub fn loop_ticks(&self) -> u32 {
        self.body.iter().map(|p| p.ticks).sum::<u32>().max(1)
    }

    /// Where the body's origin (between the feet) is in every [`Puppet::frame`]: x, y.
    pub fn origin(&self) -> [i32; 2] {
        [ORIGIN.0 as i32 - self.frame_box[0] as i32, ORIGIN.1 as i32 - self.frame_box[1] as i32]
    }

    /// The box round every frame of the loop, padded ([`PAD`]; none below the feet); `None`
    /// when no frame draws anything.
    fn loop_box(&self) -> Option<[usize; 4]> {
        let (mut x0, mut y0, mut x1, mut y1) = (CANVAS, CANVAS, 0, 0);
        for t in 0..self.loop_ticks() {
            let (px, _) = self.draw(t);
            for (i, _) in px.iter().enumerate().filter(|(_, &v)| v != 0) {
                let (x, y) = (i % CANVAS, i / CANVAS);
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
        (x1 > x0).then(|| [x0.saturating_sub(PAD), y0.saturating_sub(PAD), (x1 + PAD).min(CANVAS), y1])
    }

    /// Frame `t` (game frames from the loop's start; it loops), cut to the loop's box.
    pub fn frame(&self, t: u32) -> Frame {
        let (px, from) = self.draw(t);
        let [x0, y0, x1, y1] = self.frame_box;
        let (width, height) = (x1 - x0, y1 - y0);
        let mut index = Vec::with_capacity(width * height);
        let mut sheet_xy = Vec::with_capacity(width * height);
        for y in y0..y1 {
            index.extend_from_slice(&px[y * CANVAS + x0..y * CANVAS + x1]);
            sheet_xy.extend_from_slice(&from[y * CANVAS + x0..y * CANVAS + x1]);
        }
        Frame { width, height, index, sheet_xy }
    }

    /// Frame `t` on the whole canvas: its palette numbers and each pixel's place on the sheet.
    fn draw(&self, t: u32) -> (Vec<u8>, Vec<[u16; 2]>) {
        let mut px = vec![0u8; CANVAS * CANVAS];
        let mut from = vec![NOT_ON_SHEET; CANVAS * CANVAS];
        let total = self.loop_ticks();
        let t = t % total;
        // the body's frame, and how long its puppet has been showing (the parts' clock)
        let (mut start, mut run_start, mut prev) = (0, 0, None);
        let mut body = None;
        for p in &self.body {
            if Some(p.index) != prev {
                (run_start, prev) = (start, Some(p.index));
            }
            body = Some(p);
            if t < start + p.ticks {
                break;
            }
            start += p.ticks;
        }
        let Some(body) = body else { return (px, from) };
        let local = t - run_start;
        let world = mul(srt(0.0, (1.0, 1.0), ORIGIN), moved(body));
        let Some(nodes) = self.puppets.get(body.index) else { return (px, from) };
        for node in nodes.iter().rev() {
            let Some(part) = self.parts.get(node.part).and_then(|a| pose_at(a, local)) else { continue };
            let Some(cell) = self.cells.get(part.index) else { continue };
            let m = mul(world, mul(srt(0.0, (1.0, 1.0), node.at), moved(part)));
            for r in cell {
                self.draw_rect(&mut px, &mut from, r, m);
            }
        }
        (px, from)
    }

    /// One rectangle through `m` (cell → canvas): every canvas pixel it covers looks its
    /// sheet pixel up through the inverse (nearest pixel), as `extract_sprite.py` `draw_cell`.
    fn draw_rect(&self, px: &mut [u8], from: &mut [[u16; 2]], r: &Rect, m: M) {
        let det = m[0] * m[4] - m[1] * m[3];
        if det.abs() < 1e-9 {
            return;
        }
        let inv = [m[4] / det, -m[1] / det, -m[3] / det, m[0] / det];
        let corners = [(r.x, r.y), (r.x + r.w, r.y), (r.x, r.y + r.h), (r.x + r.w, r.y + r.h)];
        let pts = corners.map(|(x, y)| (m[0] * x + m[1] * y + m[2], m[3] * x + m[4] * y + m[5]));
        let lo =
            |f: fn(&(f32, f32)) -> f32| pts.iter().map(f).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
        let hi = |f: fn(&(f32, f32)) -> f32| {
            (pts.iter().map(f).fold(f32::MIN, f32::max).ceil().max(0.0) as usize).min(CANVAS)
        };
        let (x0, x1, y0, y1) = (lo(|p| p.0), hi(|p| p.0), lo(|p| p.1), hi(|p| p.1));
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - m[2], y as f32 + 0.5 - m[5]);
                let lx = inv[0] * dx + inv[1] * dy - r.x;
                let ly = inv[2] * dx + inv[3] * dy - r.y;
                if !(0.0..r.w).contains(&lx) || !(0.0..r.h).contains(&ly) {
                    continue;
                }
                let (tx, ty) = ((r.u + lx) as usize, (r.v + ly) as usize);
                if tx < self.sheet_w && ty < self.sheet_h {
                    let v = self.sheet[ty * self.sheet_w + tx];
                    if v != 0 {
                        px[y * CANVAS + x] = v;
                        from[y * CANVAS + x] = [tx as u16, ty as u16];
                    }
                }
            }
        }
    }
}

#[cfg(test)]
impl Puppet {
    /// A puppet that stands still: one `w` × `h` block of colour 1 with its feet on the origin
    /// (other modules' tests).
    pub(crate) fn block(w: usize, h: usize) -> Puppet {
        let pose = |index| Pose { ticks: 10, index, degrees: 0.0, scale: (1.0, 1.0), shift: (0.0, 0.0) };
        let (fw, fh) = (w as f32, h as f32);
        let mut p = Puppet {
            sheet: vec![1; w * h],
            sheet_w: w,
            sheet_h: h,
            colours: [[200, 100, 50]; 16],
            cells: vec![vec![Rect { x: -fw / 2.0, y: -fh, w: fw, h: fh, u: 0.0, v: 0.0 }]],
            parts: vec![vec![pose(0)]],
            puppets: vec![vec![Node { part: 0, at: (0.0, 0.0) }]],
            body: vec![pose(0)],
            frame_box: [0, 0, CANVAS, CANVAS],
        };
        p.frame_box = p.loop_box().expect("drawn");
        p
    }
}

/// The battle sprites' archive of a ROM, for [`Puppet::read`].
pub fn archive<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>) -> Result<NarcView<'_>, String> {
    rom.narc_view(ARCHIVE).map_err(|e| format!("{ARCHIVE}: {e}"))
}

/// The trainers' battle pictures' archive of a ROM, for [`Puppet::read_trainer`].
pub fn trainer_archive<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>) -> Result<NarcView<'_>, String> {
    rom.narc_view(TRAINER_ARCHIVE).map_err(|e| format!("{TRAINER_ARCHIVE}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_then_a_move_lands_where_expected() {
        // a quarter turn clockwise on screen (y down): +x goes to +y, then moved by (10, 0)
        let m = srt(90.0, (1.0, 1.0), (10.0, 0.0));
        let (x, y) = (m[0] * 1.0 + m[2], m[3] * 1.0 + m[5]);
        assert!((x - 10.0).abs() < 1e-5 && (y - 1.0).abs() < 1e-5, "{x} {y}");
        let both = mul(srt(0.0, (1.0, 1.0), (5.0, 5.0)), srt(0.0, (2.0, 2.0), (0.0, 0.0)));
        assert_eq!(both, [2.0, 0.0, 5.0, 0.0, 2.0, 5.0]);
    }

    #[test]
    fn the_box_is_padded_except_below_the_feet() {
        let f = Puppet::block(20, 30).frame(0);
        assert_eq!((f.width, f.height), (20 + 2 * PAD, 30 + PAD));
        assert!(f.index[(f.height - 1) * f.width + PAD] == 1, "the bottom row is the feet");
        assert!(f.index[..PAD * f.width].iter().all(|&v| v == 0), "see-through above");
    }

    #[test]
    fn a_looping_animation_wraps_and_skips_empty_frames() {
        let p = |ticks, index| Pose { ticks, index, degrees: 0.0, scale: (1.0, 1.0), shift: (0.0, 0.0) };
        let poses = [p(2, 0), p(0, 9), p(3, 1)];
        assert_eq!(pose_at(&poses, 1).unwrap().index, 0);
        assert_eq!(pose_at(&poses, 2).unwrap().index, 1, "the 0-frame pose never shows");
        assert_eq!(pose_at(&poses, 5).unwrap().index, 0, "it loops");
    }

    /// The ROM from `DUOTONE_ROM` (`None`: the test is skipped).
    fn rom() -> Option<ndsfs::Rom> {
        let path = std::env::var_os("DUOTONE_ROM")?;
        ndsfs::Rom::open(std::path::Path::new(&path)).ok()
    }

    #[test]
    fn dialga_moves_in_one_box_and_his_eye_is_drawn() {
        let Some(rom) = rom() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let narc = archive(&rom).unwrap();
        let p = Puppet::read(&narc, 483).expect("Dialga's animation reads");
        assert_eq!(p.loop_ticks(), 432, "his loop: 4 × 72 + 144 game frames");
        let a = p.frame(0);
        let b = p.frame(200);
        assert_eq!((a.width, a.height), (b.width, b.height), "one box for the loop");
        assert_ne!(a.index, b.index, "he moves");
        let feet = |f: &Frame| f.index[(f.height - 1) * f.width..].iter().any(|&v| v != 0);
        assert!((0..p.loop_ticks()).any(|t| feet(&p.frame(t))), "the box ends at the feet");
        assert!(a.index.contains(&3), "his eye (palette colour 3, his only red)");
        assert_eq!(p.colours[3], [246, 82, 65]);
    }
}
