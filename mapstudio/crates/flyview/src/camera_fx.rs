//! A flight's mist, shakes and float (a boss's reveal): the fog's range keyed over time, so the
//! mist rolls in and clears ([`MistKey`]); the camera shaken for a moment ([`Shake`]: a jolt that
//! dies away, the same offset on the eye and what it looks at, so the whole picture shakes); and
//! the camera flown like something floating ([`Float`]: it leans into its turns, bobs and drifts).

use crate::vec3::V3;
use serde::Deserialize;

/// One moment of the fog's range.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MistKey {
    /// When (seconds).
    pub t: f32,
    /// Fog start / full (tiles): small = thick mist.
    pub fog: [f32; 2],
}

/// The fog's range at `t` from `keys` (between keys straight from one to the next; before the
/// first and after the last it stays); `None` without keys.
pub fn mist_at(keys: &[MistKey], t: f32) -> Option<[f32; 2]> {
    let (first, last) = (keys.first()?, keys.last()?);
    if t <= first.t {
        return Some(first.fog);
    }
    for w in keys.windows(2) {
        if t <= w[1].t {
            let span = w[1].t - w[0].t;
            let f = if span > 0.0 { (t - w[0].t) / span } else { 1.0 };
            return Some(std::array::from_fn(|k| w[0].fog[k] + (w[1].fog[k] - w[0].fog[k]) * f));
        }
    }
    Some(last.fog)
}

/// The camera shaken from `t` for `for` seconds by up to `strength` tiles.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Shake {
    pub t: f32,
    #[serde(rename = "for")]
    pub length: f32,
    pub strength: f32,
}

/// The shakes' offset at `t` (tiles): a few fast, unrelated waves on each axis, strongest at
/// the start and gone by the end.
pub fn shake_at(shakes: &[Shake], t: f32) -> V3 {
    let mut out = [0.0; 3];
    for s in shakes {
        let u = (t - s.t) / s.length.max(1e-3);
        if !(0.0..1.0).contains(&u) {
            continue;
        }
        let k = s.strength * (1.0 - u) * (1.0 - u);
        let x = t - s.t;
        out[0] += k * ((x * 47.0).sin() * 0.6 + (x * 83.0).sin() * 0.4);
        out[1] += k * ((x * 59.0).sin() * 0.6 + (x * 97.0).sin() * 0.4) * 0.7;
        out[2] += k * ((x * 53.0).sin() * 0.6 + (x * 71.0).sin() * 0.4);
    }
    out
}

/// The camera flown like something floating rather than a rig on rails: it leans (rolls) into
/// its turns, harder the faster it turns, and bobs and drifts a little on slow waves, rocking
/// as it goes. All optional: left out, it doesn't.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Float {
    /// The lean into a turn: degrees of roll for each degree a second it turns.
    #[serde(default)]
    pub bank: f32,
    /// The most it leans (degrees).
    #[serde(default = "default_max_bank")]
    pub max_bank: f32,
    /// How far it bobs and drifts from its path (tiles).
    #[serde(default)]
    pub bob: f32,
    /// How far it rocks from side to side as it drifts (degrees).
    #[serde(default)]
    pub rock: f32,
}

fn default_max_bank() -> f32 {
    18.0
}

/// How long a stretch of the path the lean looks along to see how fast it turns (seconds): long
/// enough that a wobble in the path doesn't rock the picture.
pub const BANK_LOOK: f32 = 0.25;

impl Float {
    /// The lean (radians; above 0 = the camera's top leans right) when turning `turn` degrees
    /// a second (above 0 = to the right, seen from above).
    pub fn lean(&self, turn: f32) -> f32 {
        (self.bank * turn).clamp(-self.max_bank, self.max_bank).to_radians()
    }

    /// The drift at `t`: (the eye's offset in tiles, the rock in radians). A few slow waves on
    /// each axis that never line up, so it never looks like a loop; what the camera looks at
    /// drifts less (the caller's share), so the view tips a little as it bobs.
    pub fn drift(&self, t: f32) -> (V3, f32) {
        let wave =
            |a: f32, b: f32, phase: f32| (t * a + phase).sin() * 0.6 + (t * b + phase * 2.3).sin() * 0.4;
        let b = self.bob;
        let offset =
            [b * wave(0.53, 0.29, 1.1) * 0.6, b * wave(0.91, 1.63, 0.0), b * wave(0.47, 0.37, 2.4) * 0.6];
        (offset, (self.rock * wave(0.41, 0.73, 0.7)).to_radians())
    }
}

impl Float {
    /// The refusals for a timeline's checks.
    pub fn problems(&self) -> Vec<String> {
        let ok = self.bank.is_finite() && self.max_bank >= 0.0 && self.bob >= 0.0 && self.rock >= 0.0;
        if ok {
            Vec::new()
        } else {
            vec!["float: bank must be a number, max_bank, bob and rock 0 or more".into()]
        }
    }
}

/// The refusals for a timeline's checks.
pub fn problems(mist: &[MistKey], shakes: &[Shake]) -> Vec<String> {
    let mut out = Vec::new();
    for w in mist.windows(2) {
        if w[1].t < w[0].t {
            out.push(format!("mist: key at {} comes after the one at {}", w[1].t, w[0].t));
        }
    }
    if mist.iter().any(|k| !(k.fog[0] >= 0.0 && k.fog[1] > k.fog[0])) {
        out.push("mist: each fog must start at 0 or more and be full further out".into());
    }
    if shakes.iter().any(|s| !(s.length > 0.0 && s.strength >= 0.0)) {
        out.push("shakes: each needs a length above 0 and a strength of 0 or more".into());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mist_rolls_in_and_clears() {
        let k = [
            MistKey { t: 1.0, fog: [40.0, 120.0] },
            MistKey { t: 2.0, fog: [2.0, 14.0] },
            MistKey { t: 4.0, fog: [40.0, 120.0] },
        ];
        assert_eq!(mist_at(&k, 0.0), Some([40.0, 120.0]));
        assert_eq!(mist_at(&k, 1.5), Some([21.0, 67.0]));
        assert_eq!(mist_at(&k, 9.0), Some([40.0, 120.0]));
        assert_eq!(mist_at(&[], 1.0), None);
    }

    #[test]
    fn a_shake_dies_away() {
        let s = [Shake { t: 1.0, length: 1.0, strength: 0.3 }];
        assert_eq!(shake_at(&s, 0.9), [0.0; 3], "before it");
        assert_eq!(shake_at(&s, 2.0), [0.0; 3], "after it");
        let peak = (0..30).map(|i| shake_at(&s, 1.0 + i as f32 * 0.01)[0].abs()).fold(0.0, f32::max);
        let late = (0..30).map(|i| shake_at(&s, 1.7 + i as f32 * 0.01)[0].abs()).fold(0.0, f32::max);
        assert!(peak > 0.05 && peak <= 0.3 && late < peak * 0.3, "peak {peak} late {late}");
    }

    #[test]
    fn floating_leans_into_turns_and_drifts() {
        let f = Float { bank: 0.5, max_bank: 10.0, bob: 0.2, rock: 2.0 };
        assert!(f.lean(8.0) > 0.0 && f.lean(-8.0) < 0.0, "into the turn");
        assert!((f.lean(500.0) - 10f32.to_radians()).abs() < 1e-6, "no more than max_bank");
        assert_eq!(f.lean(0.0), 0.0, "straight: level");
        let moves = (0..50).map(|i| f.drift(i as f32 * 0.2)).collect::<Vec<_>>();
        assert!(moves.iter().all(|(o, r)| o.iter().all(|x| x.abs() <= 0.2) && r.abs() <= 2f32.to_radians()));
        assert!(moves.windows(2).any(|w| w[0].0[1] != w[1].0[1]), "it bobs");
        let still = Float { bank: 0.0, max_bank: 18.0, bob: 0.0, rock: 0.0 };
        assert_eq!(still.drift(3.0), ([0.0; 3], 0.0));
        assert!(f.problems().is_empty());
        assert_eq!(Float { bob: -1.0, ..f }.problems().len(), 1);
    }

    #[test]
    fn bad_mist_and_shakes_are_refused() {
        let m = [MistKey { t: 2.0, fog: [5.0, 3.0] }, MistKey { t: 1.0, fog: [1.0, 2.0] }];
        assert_eq!(problems(&m, &[Shake { t: 0.0, length: 0.0, strength: 1.0 }]).len(), 3);
    }
}
