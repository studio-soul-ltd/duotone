//! GPU display lists: the vertex and polygon data of a shape, as the DS's 3D engine reads it.
//!
//! A display list is "packed": a u32 holding up to four command numbers (one per byte, low byte
//! first; 0 = NOP pads the word), then the parameter words of those commands in the same order.
//! The game sends it to the GPU's FIFO as it is, so it must be valid hardware input.
//!
//! The commands map models use (parameter words in brackets):
//!
//! | cmd | name | params | meaning |
//! |---|---|---|---|
//! | 0x14 | MTX_RESTORE | 1 | load a matrix from the stack |
//! | 0x20 | COLOR | 1 | vertex colour (RGB555) |
//! | 0x21 | NORMAL | 1 | x, y, z: 10 bits each, 1.0.9 fixed point |
//! | 0x22 | TEXCOORD | 1 | s (low 16), t (high 16): 1.11.4 texels |
//! | 0x23 | VTX_16 | 2 | x, y (word 0, 16 bits each), z (word 1): fx16 1.3.12 |
//! | 0x24 | VTX_10 | 1 | x, y, z: 10 bits each, 1.3.6 |
//! | 0x25 | VTX_XY | 1 | new x, y (fx16); z as before |
//! | 0x26 | VTX_XZ | 1 | new x, z; y as before |
//! | 0x27 | VTX_YZ | 1 | new y, z; x as before |
//! | 0x28 | VTX_DIFF | 1 | x, y, z += 10-bit signed / 8 fx16 units |
//! | 0x40 | BEGIN_VTXS | 1 | 0 triangles, 1 quads, 2 triangle strip, 3 quad strip |
//! | 0x41 | END_VTXS | 0 | |
//!
//! Vertex positions are in the model's own units: multiplied by the model's `pos_scale`
//! (64.0 for map models, render command 0x0B) and then by the node matrix. One map tile is
//! 16 world units, so a tile is 16 / 64 = 0.25 = 1024 in fx16.

use crate::{Error, Result};

/// How many parameter words each command takes (`None` = not a GPU command).
pub fn param_count(cmd: u8) -> Option<usize> {
    Some(match cmd {
        0x00 | 0x11 | 0x15 | 0x41 => 0,
        0x10 | 0x12 | 0x13 | 0x14 => 1,
        0x16 | 0x18 => 16,
        0x17 | 0x19 => 12,
        0x1A => 9,
        0x1B | 0x1C => 3,
        0x20..=0x22 => 1,
        0x23 => 2,
        0x24..=0x2B => 1,
        0x30..=0x33 => 1,
        0x34 => 32,
        0x40 => 1,
        0x50 | 0x60 => 1,
        0x70 => 3,
        0x71 => 2,
        0x72 => 1,
        _ => return None,
    })
}

/// One command and its parameter words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cmd {
    pub op: u8,
    pub params: Vec<u32>,
}

/// A display list as packed groups of up to four commands (NOPs included), so writing it back
/// gives the same words.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DisplayList {
    pub groups: Vec<Vec<Cmd>>,
}

/// The signed value of the 16 bits of `w` starting at bit `sh`.
fn s16(w: u32, sh: u32) -> i32 {
    // Rust note: `as` converts between number types; going through u16 then i16 reinterprets
    // the 16 bits as a signed number.
    ((w >> sh) & 0xFFFF) as u16 as i16 as i32
}

/// Sign-extends the low `bits` bits of `v`.
fn sign_extend(v: u32, bits: u32) -> i32 {
    let shift = 32 - bits;
    ((v << shift) as i32) >> shift
}

impl DisplayList {
    /// Decodes a display list.
    pub fn parse(b: &[u8]) -> Result<DisplayList> {
        if !b.len().is_multiple_of(4) {
            return Err(Error::Format("display list size isn't a multiple of 4".into()));
        }
        let words: Vec<u32> = b.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let mut groups = Vec::new();
        let mut i = 0;
        while i < words.len() {
            let ops = words[i].to_le_bytes();
            i += 1;
            let mut group = Vec::new();
            for op in ops {
                let n =
                    param_count(op).ok_or_else(|| Error::Format(format!("unknown GPU command {op:#x}")))?;
                let params = words
                    .get(i..i + n)
                    .ok_or_else(|| Error::Format("display list ends mid-command".into()))?;
                i += n;
                group.push(Cmd { op, params: params.to_vec() });
            }
            groups.push(group);
        }
        Ok(DisplayList { groups })
    }

    /// Writes the display list.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for g in &self.groups {
            let mut ops = [0u8; 4];
            for (k, c) in g.iter().enumerate() {
                ops[k] = c.op;
            }
            out.extend_from_slice(&ops);
            for c in g {
                for p in &c.params {
                    out.extend_from_slice(&p.to_le_bytes());
                }
            }
        }
        out
    }

    /// Packs commands four to a word (NOPs fill the last word).
    pub fn pack(cmds: Vec<Cmd>) -> DisplayList {
        let mut groups = Vec::new();
        // Rust note: `chunks(4)` hands out slices of 4 (the last may be shorter).
        for c in cmds.chunks(4) {
            let mut g = c.to_vec();
            while g.len() < 4 {
                g.push(Cmd { op: 0, params: vec![] });
            }
            groups.push(g);
        }
        DisplayList { groups }
    }

    /// Every command in order (NOPs left out).
    pub fn cmds(&self) -> impl Iterator<Item = &Cmd> {
        self.groups.iter().flatten().filter(|c| c.op != 0)
    }

    /// Every vertex position the list makes, in fx16 units (as the GPU tracks them).
    pub fn vertices(&self) -> Vec<[i32; 3]> {
        let mut v = [0i32; 3];
        let mut out = Vec::new();
        for c in self.cmds() {
            if apply_vertex(c, &mut v) {
                out.push(v);
            }
        }
        out
    }

    /// Moves every vertex by `d` (fx16 units; for VTX_10 a multiple of 64). Commands that give
    /// a whole coordinate are changed; ones relative to the previous vertex (VTX_DIFF) or that
    /// keep a coordinate (VTX_XZ keeps y) need nothing. Errors if a value no longer fits.
    pub fn translate(&mut self, d: [i32; 3]) -> Result<()> {
        let fit16 = |v: i32| -> Result<u32> {
            if (-0x8000..0x8000).contains(&v) {
                Ok((v as u32) & 0xFFFF)
            } else {
                Err(Error::Format(format!("vertex coordinate {v} doesn't fit in 16 bits")))
            }
        };
        for c in self.groups.iter_mut().flatten() {
            match c.op {
                0x23 => {
                    let (x, y, z) = (s16(c.params[0], 0), s16(c.params[0], 16), s16(c.params[1], 0));
                    c.params[0] = fit16(x + d[0])? | (fit16(y + d[1])? << 16);
                    c.params[1] = fit16(z + d[2])?;
                }
                0x24 => {
                    if d.iter().any(|v| v % 64 != 0) {
                        return Err(Error::Format("VTX_10 moves only by multiples of 64".into()));
                    }
                    let mut w = 0u32;
                    for (k, dk) in d.iter().enumerate() {
                        let v = sign_extend((c.params[0] >> (10 * k)) & 0x3FF, 10) + dk / 64;
                        if !(-512..512).contains(&v) {
                            return Err(Error::Format("VTX_10 coordinate out of range".into()));
                        }
                        w |= ((v as u32) & 0x3FF) << (10 * k);
                    }
                    c.params[0] = w;
                }
                0x25 => {
                    c.params[0] =
                        fit16(s16(c.params[0], 0) + d[0])? | (fit16(s16(c.params[0], 16) + d[1])? << 16);
                }
                0x26 => {
                    c.params[0] =
                        fit16(s16(c.params[0], 0) + d[0])? | (fit16(s16(c.params[0], 16) + d[2])? << 16);
                }
                0x27 => {
                    c.params[0] =
                        fit16(s16(c.params[0], 0) + d[1])? | (fit16(s16(c.params[0], 16) + d[2])? << 16);
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Every vertex position times `num / den` (rounded): the same shape in a model with another
    /// `pos_scale`. The commands stay the short ones they are; only VTX_10 and VTX_DIFF, whose
    /// steps may not halve, become VTX_16. Errors if a value no longer fits.
    pub fn scale(&mut self, num: i32, den: i32) -> Result<()> {
        let part = |v: i32| -> Result<i16> {
            let r = (f64::from(v) * f64::from(num) / f64::from(den)).round();
            // Rust note: `try_from` only takes whole numbers: the float goes through i32 first.
            i16::try_from(r as i32)
                .map_err(|_| Error::Format(format!("vertex coordinate {r} doesn't fit in 16 bits")))
        };
        let mut v = [0i32; 3];
        for c in self.groups.iter_mut().flatten() {
            if !apply_vertex(c, &mut v) {
                continue;
            }
            let [x, y, z] = [part(v[0])?, part(v[1])?, part(v[2])?];
            let two = |a: i16, b: i16| vec![(a as u16 as u32) | ((b as u16 as u32) << 16)];
            match c.op {
                0x25 => c.params = two(x, y),
                0x26 => c.params = two(x, z),
                0x27 => c.params = two(y, z),
                _ => *c = vtx16(x, y, z),
            }
        }
        Ok(())
    }

    /// Statistics as a model's info block counts them: (vertices, polygons, triangles, quads).
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        let (mut verts, mut tris, mut quads) = (0, 0, 0);
        let mut mode = 0;
        let mut in_prim = 0;
        let flush = |mode: u32, n: usize, tris: &mut usize, quads: &mut usize| match mode {
            0 => *tris += n / 3,
            1 => *quads += n / 4,
            2 => *tris += n.saturating_sub(2),
            3 => *quads += n.saturating_sub(2) / 2,
            _ => {}
        };
        for c in self.cmds() {
            if c.op == 0x40 {
                flush(mode, in_prim, &mut tris, &mut quads);
                mode = c.params[0] & 3;
                in_prim = 0;
            } else if (0x23..=0x28).contains(&c.op) {
                verts += 1;
                in_prim += 1;
            }
        }
        flush(mode, in_prim, &mut tris, &mut quads);
        (verts, tris + quads, tris, quads)
    }
}

/// Updates the current vertex `v` for a vertex command; returns whether it made a vertex.
fn apply_vertex(c: &Cmd, v: &mut [i32; 3]) -> bool {
    match c.op {
        0x23 => *v = [s16(c.params[0], 0), s16(c.params[0], 16), s16(c.params[1], 0)],
        0x24 => {
            for (k, vk) in v.iter_mut().enumerate() {
                *vk = sign_extend((c.params[0] >> (10 * k)) & 0x3FF, 10) * 64;
            }
        }
        0x25 => (v[0], v[1]) = (s16(c.params[0], 0), s16(c.params[0], 16)),
        0x26 => (v[0], v[2]) = (s16(c.params[0], 0), s16(c.params[0], 16)),
        0x27 => (v[1], v[2]) = (s16(c.params[0], 0), s16(c.params[0], 16)),
        0x28 => {
            for (k, vk) in v.iter_mut().enumerate() {
                *vk += sign_extend((c.params[0] >> (10 * k)) & 0x3FF, 10) / 8;
            }
        }
        _ => return false,
    }
    true
}

/// A VTX_16 command for a position in fx16 units.
pub fn vtx16(x: i16, y: i16, z: i16) -> Cmd {
    Cmd { op: 0x23, params: vec![(x as u16 as u32) | ((y as u16 as u32) << 16), z as u16 as u32] }
}

/// A TEXCOORD command (s, t in 1/16 texels).
pub fn texcoord(s: i16, t: i16) -> Cmd {
    Cmd { op: 0x22, params: vec![(s as u16 as u32) | ((t as u16 as u32) << 16)] }
}

/// A NORMAL command (each part −1.0..1.0, stored 1.0.9).
pub fn normal(x: f32, y: f32, z: f32) -> Cmd {
    let q = |v: f32| ((v * 511.0).round().clamp(-512.0, 511.0) as i32 as u32) & 0x3FF;
    Cmd { op: 0x21, params: vec![q(x) | (q(y) << 10) | (q(z) << 20)] }
}

/// A COLOR command (r, g, b 0..31).
pub fn color(r: u8, g: u8, b: u8) -> Cmd {
    Cmd { op: 0x20, params: vec![(r as u32 & 31) | ((g as u32 & 31) << 5) | ((b as u32 & 31) << 10)] }
}

/// BEGIN_VTXS (0 triangles, 1 quads, 2 triangle strip, 3 quad strip).
pub fn begin(kind: u32) -> Cmd {
    Cmd { op: 0x40, params: vec![kind] }
}

/// END_VTXS.
pub fn end() -> Cmd {
    Cmd { op: 0x41, params: vec![] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_and_parse() {
        let dl =
            DisplayList::pack(vec![begin(1), normal(0.0, 1.0, 0.0), texcoord(0, 0), vtx16(1, -2, 3), end()]);
        let back = DisplayList::parse(&dl.to_bytes()).unwrap();
        assert_eq!(back, dl);
        assert_eq!(back.vertices(), vec![[1, -2, 3]]);
    }

    #[test]
    fn scale_keeps_the_shape_and_its_short_commands() {
        let mut dl = DisplayList::pack(vec![
            begin(0),
            vtx16(100, -200, 300),
            Cmd { op: 0x26, params: vec![6 | (8 << 16)] }, // x = 6, z = 8, y kept
            Cmd { op: 0x24, params: vec![1 | (2 << 10) | (3 << 20)] }, // 64, 128, 192
            Cmd { op: 0x28, params: vec![16] },            // x + 2
            end(),
        ]);
        let before = dl.vertices();
        dl.scale(1, 2).unwrap();
        assert_eq!(dl.vertices(), before.iter().map(|v| v.map(|x| x / 2)).collect::<Vec<_>>());
        let ops: Vec<u8> = dl.cmds().map(|c| c.op).collect();
        assert_eq!(ops, [0x40, 0x23, 0x26, 0x23, 0x23, 0x41]);
        assert!(dl.scale(1000, 1).is_err());
    }

    #[test]
    fn translate_moves_vertices() {
        let mut dl = DisplayList::pack(vec![
            begin(0),
            vtx16(100, 200, 300),
            Cmd { op: 0x26, params: vec![5 | (6 << 16)] }, // x = 5, z = 6, y kept
            Cmd { op: 0x24, params: vec![1 | (2 << 10) | (3 << 20)] },
            end(),
        ]);
        let before = dl.vertices();
        dl.translate([0, 1024, 0]).unwrap();
        for (a, b) in before.iter().zip(&dl.vertices()) {
            assert_eq!(b[1], a[1] + 1024);
            assert_eq!((a[0], a[2]), (b[0], b[2]));
        }
    }
}
