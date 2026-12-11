//! Bone animations (NSBCA, a `BCA0` container with one `JNT0` section): how a model's bones
//! ("objects") move over time. A door's two (open and close: a building pack's descriptor
//! carries them, `mapfmt::PackEntry::animations`) slide or swing its panels.
//!
//! Ported from apicula's `nitro/animation.rs` (github.com/scurest/apicula, 0BSD), checked on
//! the Pokémon Center's door (`door_pc`, outdoor pack 52 id 93).
//!
//! **JNT0**: +8 a dictionary of animations (u32 offsets from the section's start). Each
//! animation (`J\0AC`): +4 u16 frames, +6 u16 objects, +8 u32 ?, +12 u32 pivot data offset,
//! +16 u32 basis data offset, +20 u16 × objects: each object's curves (offsets from the
//! animation's start). An object's curves: u16 flags, u8 ?, u8 index, then per part (bits:
//! 0 = not animated at all; 1-2 = translation absent, 3-5 = x / y / z constant; 6-7 = rotation
//! absent, 8 = constant; 9-10 = scale absent, 11-13 = x / y / z constant):
//!
//! - translation, each axis: a constant fx32, or a curve (u32 info, u32 offset of its samples:
//!   fx32, or fx16 when the info's width bits say so);
//! - rotation: a constant u16 (+ u16 pad) or a curve of u16s; each u16 names a matrix: bit 15
//!   set = pivot data entry (u16 select / signs, fx16 a, fx16 b), else basis data entry (5 u16);
//! - scale, each axis: as translation, but pairs of values (the second unused).
//!
//! A curve's info: bits 0-15 first frame, 16-27 end frame, 28-29 width (0 = fx32), 30-31 rate
//! (the samples are every 2^rate frames).

use crate::container;
use crate::math::Mat4;
use crate::mdl0::pivot;
use crate::read::{bits, dict_offsets, fx16, fx32, signed, u16_at, u32_at};
use crate::{Error, Result};

/// One animation: each object's curves (object `i` moves the model's bone `i`).
#[derive(Clone, Debug, PartialEq)]
pub struct BoneAnimation {
    /// Its name.
    pub name: String,
    /// How many frames it lasts (the pace is the caller's: flyview plays doors at
    /// `flyview::door::DOOR_FPS`).
    pub frames: u16,
    /// Per object: `None` = not animated (it keeps its rest pose).
    pub objects: Vec<Option<Trs>>,
}

/// An object's curves: translation x / y / z, rotation, scale x / y / z.
#[derive(Clone, Debug, PartialEq)]
pub struct Trs {
    /// Translation (default 0).
    pub translation: [Curve<f64>; 3],
    /// Rotation, as three columns (default none).
    pub rotation: Curve<[[f64; 3]; 3]>,
    /// Scale (default 1).
    pub scale: [Curve<f64>; 3],
}

/// A value over time.
#[derive(Clone, Debug, PartialEq)]
pub enum Curve<T> {
    /// Not given: the default.
    None,
    /// The same at every frame.
    Constant(T),
    /// Sampled evenly from `start` to `end` (frames).
    Samples {
        /// First frame.
        start: u16,
        /// End frame.
        end: u16,
        /// The samples.
        values: Vec<T>,
    },
}

/// Something a curve can blend between two samples of.
pub trait Blend: Copy {
    /// `self` × (1 − k) + `other` × k.
    fn blend(self, other: Self, k: f64) -> Self;
}

impl Blend for f64 {
    fn blend(self, other: f64, k: f64) -> f64 {
        self * (1.0 - k) + other * k
    }
}

impl Blend for [[f64; 3]; 3] {
    fn blend(self, other: Self, k: f64) -> Self {
        std::array::from_fn(|c| std::array::from_fn(|r| self[c][r] * (1.0 - k) + other[c][r] * k))
    }
}

impl<T: Blend> Curve<T> {
    /// The value at `frame` (held before the first sample and after the last, blended between
    /// samples, as apicula does).
    pub fn at(&self, default: T, frame: f64) -> T {
        match self {
            Curve::None => default,
            Curve::Constant(v) => *v,
            Curve::Samples { start, end, values } => {
                let (Some(&first), Some(&last)) = (values.first(), values.last()) else { return default };
                let (s, e) = (f64::from(*start), f64::from(*end) - 1.0);
                if frame <= s || e <= s {
                    return first;
                }
                if frame >= e {
                    return last;
                }
                let at = (frame - s) / (e - s) * (values.len() - 1) as f64;
                let lo = at.floor() as usize;
                let hi = (lo + 1).min(values.len() - 1);
                values[lo].blend(values[hi], at - lo as f64)
            }
        }
    }
}

impl Trs {
    /// The object's matrix at `frame`: translation × rotation × scale (a bone's rest matrix is
    /// built the same way: `mdl0`).
    pub fn at(&self, frame: f64) -> Mat4 {
        let t = self.translation.each_ref().map(|c| c.at(0.0, frame));
        let s = self.scale.each_ref().map(|c| c.at(1.0, frame));
        let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        Mat4::translate(t[0], t[1], t[2])
            * Mat4::from_cols3(self.rotation.at(identity, frame))
            * Mat4::scale(s[0], s[1], s[2])
    }
}

impl BoneAnimation {
    /// The model's bones at `frame`: animated ones from their curves, the rest as `rest` has
    /// them.
    pub fn pose(&self, rest: &[Mat4], frame: f64) -> Vec<Mat4> {
        rest.iter()
            .enumerate()
            .map(|(i, r)| match self.objects.get(i) {
                Some(Some(trs)) => trs.at(frame),
                _ => *r,
            })
            .collect()
    }
}

/// Every animation in an NSBCA file (a `BCA0` container).
pub fn read_bca(bytes: &[u8]) -> Result<Vec<BoneAnimation>> {
    let (st, sections) = container::sections(bytes)?;
    if &st != b"BCA0" {
        return Err(Error::Format(format!("expected BCA0, found {}", container::show(st))));
    }
    let mut out = Vec::new();
    for sec in sections.iter().filter(|s| &s.stamp == b"JNT0") {
        for (off, name) in dict_offsets(sec.bytes, 8)? {
            out.push(read_animation(sec.bytes, off, name)?);
        }
    }
    Ok(out)
}

/// One `J\0AC` animation at `at` of the JNT0 section `b`.
fn read_animation(b: &[u8], at: usize, name: String) -> Result<BoneAnimation> {
    if b.get(at..at + 4) != Some(b"J\0AC") {
        return Err(Error::Format(format!("animation {name}: no J\\0AC stamp")));
    }
    let frames = u16_at(b, at + 4)?;
    let n = u16_at(b, at + 6)? as usize;
    let pivots = at + u32_at(b, at + 12)? as usize;
    let bases = at + u32_at(b, at + 16)? as usize;
    // a rotation's u16: bit 15 = a pivot entry (6 bytes), else a basis entry (10 bytes)
    let matrix = |x: u16| -> Result<[[f64; 3]; 3]> {
        let i = (x & 0x7FFF) as usize;
        if x & 0x8000 != 0 {
            let p = pivots + 6 * i;
            let sel = u32::from(u16_at(b, p)?);
            Ok(pivot(bits(sel, 0, 4), bits(sel, 4, 8), fx16(u16_at(b, p + 2)?), fx16(u16_at(b, p + 4)?)))
        } else {
            let p = bases + 10 * i;
            let v: Vec<u16> = (0..5).map(|k| u16_at(b, p + 2 * k)).collect::<Result<_>>()?;
            Ok(basis([v[0], v[1], v[2], v[3], v[4]]))
        }
    };
    let mut objects = Vec::with_capacity(n);
    for k in 0..n {
        let mut p = at + u16_at(b, at + 20 + 2 * k)? as usize;
        let flags = u32::from(u16_at(b, p)?);
        p += 4;
        if bits(flags, 0, 1) != 0 {
            objects.push(None);
            continue;
        }
        let mut trs = Trs {
            translation: [Curve::None, Curve::None, Curve::None],
            rotation: Curve::None,
            scale: [Curve::None, Curve::None, Curve::None],
        };
        if bits(flags, 1, 3) == 0 {
            for (axis, c) in trs.translation.iter_mut().enumerate() {
                *c = values(b, at, &mut p, bits(flags, 3 + axis as u32, 4 + axis as u32) != 0, 4)?;
            }
        }
        if bits(flags, 6, 8) == 0 {
            if bits(flags, 8, 9) != 0 {
                trs.rotation = Curve::Constant(matrix(u16_at(b, p)?)?);
                p += 4;
            } else {
                let (start, end, _, rate) = info(u32_at(b, p)?)?;
                let data = at + u32_at(b, p + 4)? as usize;
                p += 8;
                let count = usize::from(end - start) >> rate;
                let values = (0..count).map(|i| matrix(u16_at(b, data + 2 * i)?)).collect::<Result<_>>()?;
                trs.rotation = Curve::Samples { start, end, values };
            }
        }
        if bits(flags, 9, 11) == 0 {
            for (axis, c) in trs.scale.iter_mut().enumerate() {
                *c = values(b, at, &mut p, bits(flags, 11 + axis as u32, 12 + axis as u32) != 0, 8)?;
            }
        }
        objects.push(Some(trs));
    }
    Ok(BoneAnimation { name, frames, objects })
}

/// A translation or scale curve at `*p` (moved past it): a constant (`step` bytes: an fx32,
/// then for scale a second unused one) or info + offset of samples (fx32 or fx16, `step / 4`
/// of them per frame step: scale stores pairs).
fn values(b: &[u8], at: usize, p: &mut usize, constant: bool, step: usize) -> Result<Curve<f64>> {
    if constant {
        let v = fx32(u32_at(b, *p)?);
        *p += step;
        return Ok(Curve::Constant(v));
    }
    let (start, end, wide, rate) = info(u32_at(b, *p)?)?;
    let data = at + u32_at(b, *p + 4)? as usize;
    *p += 8;
    let count = usize::from(end - start) >> rate;
    let pair = step / 4; // 1 for translation, 2 for scale
    let values = (0..count)
        .map(|i| {
            if wide {
                Ok(fx32(u32_at(b, data + 4 * pair * i)?))
            } else {
                Ok(fx16(u16_at(b, data + 2 * pair * i)?))
            }
        })
        .collect::<Result<_>>()?;
    Ok(Curve::Samples { start, end, values })
}

/// A curve's info word: (first frame, end frame, fx32 samples?, rate).
fn info(x: u32) -> Result<(u16, u16, bool, u32)> {
    let (start, end) = (bits(x, 0, 16) as u16, bits(x, 16, 28) as u16);
    if start >= end {
        return Err(Error::Format(format!("animation curve from frame {start} to {end}")));
    }
    Ok((start, end, bits(x, 28, 30) == 0, bits(x, 30, 32)))
}

/// A "basis" rotation from five u16s: two unit columns packed 13 bits each (the sixth number
/// from the low 3 bits of all five), the third their cross product. apicula's `basis_mat`.
fn basis(v: [u16; 5]) -> [[f64; 3]; 3] {
    let input = [v[4], v[0], v[1], v[2], v[3]];
    let mut out = [0u32; 6];
    for (i, x) in input.iter().enumerate() {
        out[i] = bits(u32::from(*x), 3, 16);
        out[5] = (out[5] << 3) | bits(u32::from(*x), 0, 3);
    }
    let f = |x: u32| f64::from(signed(x & 0x1FFF, 13)) / 4096.0;
    let a = [f(out[1]), f(out[2]), f(out[3])];
    let b = [f(out[4]), f(out[0]), f(out[5])];
    let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    [a, b, c]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_hold_then_blend() {
        let c = Curve::Samples { start: 0, end: 5, values: vec![0.0, 1.0, 2.0, 3.0, 4.0] };
        assert_eq!(c.at(9.0, -1.0), 0.0);
        assert_eq!(c.at(9.0, 2.5), 2.5);
        assert_eq!(c.at(9.0, 10.0), 4.0);
        assert_eq!(Curve::<f64>::None.at(9.0, 1.0), 9.0);
        assert_eq!(Curve::Constant(3.0).at(9.0, 1.0), 3.0);
    }

    #[test]
    fn an_unanimated_object_keeps_its_rest_pose() {
        let anim = BoneAnimation {
            name: "a".into(),
            frames: 10,
            objects: vec![
                None,
                Some(Trs {
                    translation: [Curve::Constant(2.0), Curve::None, Curve::None],
                    rotation: Curve::None,
                    scale: [Curve::None, Curve::None, Curve::None],
                }),
            ],
        };
        let rest = [Mat4::translate(5.0, 0.0, 0.0), Mat4::IDENTITY];
        let pose = anim.pose(&rest, 3.0);
        assert_eq!(pose[0], rest[0]);
        assert_eq!(pose[1], Mat4::translate(2.0, 0.0, 0.0));
    }

    #[test]
    fn the_basis_of_the_identity() {
        // columns (1, 0, 0) and (0, 1, 0): 4096 doesn't fit 13 signed bits, the DS stores
        // 4095 (just under 1) as the game's files do
        let one = 4095u32;
        // out = [b0, a0, a1, a2, b1, b2]: a = (out1, out2, out3), b = (out4, out0, out5)
        let out = [0u32, one, 0, 0, 0, 0];
        let v: [u16; 5] = std::array::from_fn(|i| {
            // input order is [v4, v0, v1, v2, v3]; out[5] (0) has no low bits to spread
            let k = [1, 2, 3, 4, 0][i];
            (out[k] << 3) as u16
        });
        let m = basis(v);
        assert!((m[0][0] - 4095.0 / 4096.0).abs() < 1e-9 && m[0][1] == 0.0 && m[1][0] == 0.0);
    }
}
