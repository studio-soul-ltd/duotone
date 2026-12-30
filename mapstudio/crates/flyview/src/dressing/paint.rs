//! The game's pictures in other colours: its green drapes in the curtains' blue, its red ribbon in
//! pink. Only the hue changes, so the shading the game's artists drew stays.

use super::file::Paint;
use crate::model::Texture;

/// `t` in `paint`'s colours.
pub(super) fn painted(t: &Texture, paint: &Paint) -> Texture {
    let mut out = t.clone();
    for px in out.rgba.as_chunks_mut::<4>().0 {
        let (h, s, v) = hsv([px[0], px[1], px[2]].map(|c| f32::from(c) / 255.0));
        let near = paint.from.is_none_or(|from| {
            let off = (h - from).rem_euclid(360.0);
            s > 0.08 && off.min(360.0 - off) <= paint.near
        });
        if near {
            let c = rgb(
                (h + paint.hue).rem_euclid(360.0),
                s * (1.0 - paint.pale),
                (v * paint.bright.unwrap_or(1.0)).min(1.0),
            );
            for (to, c) in px.iter_mut().zip(c) {
                *to = (c * 255.0).round() as u8;
            }
        }
    }
    out
}

/// Hue (degrees), saturation and value of a colour (each 0..1).
fn hsv([r, g, b]: [f32; 3]) -> (f32, f32, f32) {
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let d = hi - lo;
    let h = if d <= 0.0 {
        0.0
    } else if hi == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if hi == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if hi > 0.0 { d / hi } else { 0.0 }, hi)
}

/// The colour of a hue, saturation and value.
fn rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h / 60.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(c: [u8; 3], paint: Paint) -> [u8; 3] {
        let t = Texture { name: String::new(), width: 1, height: 1, rgba: vec![c[0], c[1], c[2], 255] };
        let o = painted(&t, &paint).rgba;
        [o[0], o[1], o[2]]
    }

    #[test]
    fn hues_turn_and_shading_stays() {
        let turn = |hue| Paint { hue, ..Default::default() };
        assert_eq!(one([0, 200, 0], turn(120.0)), [0, 0, 200]);
        assert_eq!(one([12, 200, 90], turn(0.0)), [12, 200, 90]);
        assert_eq!(one([90, 90, 90], turn(77.0)), [90, 90, 90], "grey has no hue");
    }

    #[test]
    fn only_the_hue_asked_for() {
        let red = Paint { hue: -50.0, from: Some(0.0), near: 20.0, ..Default::default() };
        assert_ne!(one([220, 20, 30], red), [220, 20, 30]);
        assert_eq!(one([20, 60, 200], red), [20, 60, 200]);
    }
}
