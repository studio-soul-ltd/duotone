//! Bones and their animations (the Pocket island's machines: docs/POCKET_DIMENSION.md decision
//! D4b): a model's named groups (Blockbench) or nodes (glTF) and the clips that move them, read
//! by [`crate::bbmodel::parse_rigged`] and [`crate::gltf::parse_rigged`].
//!
//! - A [`Bone`] holds part of the model (each [`crate::SrcMesh::bone`] says whose it is) and
//!   hangs from its parent. The meshes stay where the model shows them at rest, in the model's
//!   space; [`Rig::pose`] gives each bone the transform that takes its rest place to its place
//!   at a moment of a clip (rigid bones: no skins or morphs, which the island doesn't need).
//! - A [`Clip`] is one named animation (`idle`, `working`, `full`); its [`Track`]s each move one
//!   bone on one [`Channel`] through keyframes.
//!
//! The two sources mean different things by a key's numbers, so each bone remembers which kind
//! it is ([`Rest`]):
//! - **Blockbench** (`Rest::Pivot`): a group turns round its pivot by its rotation (degrees,
//!   three.js order "ZYX"); an animation *adds* to that rotation and to the pivot's place, and
//!   multiplies its size (`displayRotation` / `displayPosition` / `displayScale` in Blockbench's
//!   `js/animations/timeline_animators.js`). Projects saved before format 5.0 store a key's x
//!   and y turns and its x move the other way round (its Bedrock heritage); the reader turns
//!   those round as it reads ([`crate::bbmodel`]): here every number means what the picture
//!   shows.
//! - **glTF** (`Rest::Trs`): a node's translation, rotation (a quaternion) and scale; an
//!   animation *replaces* the ones it names.

use crate::math::Mat4;

/// A model's bones and clips, and which track moves each bone (made once by [`Rig::new`], so
/// posing a model is one look-up per bone and channel, not a search through every track).
///
/// Rust note: the fields are private, so the only way to make a `Rig` is [`Rig::new`], which
/// keeps the look-up table and the clips in step; [`Rig::bones`] and [`Rig::clips`] read them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rig {
    /// Parents before their children (a bone's `parent` is always a lower index).
    bones: Vec<Bone>,
    clips: Vec<Clip>,
    /// For each clip, for each bone, the track on each [`Channel`] (by [`Channel::slot`]).
    tracks_of: Vec<Vec<[Option<usize>; 3]>>,
}

/// One bone.
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    /// Its name in the source (Blockbench's group name, glTF's node name).
    pub name: String,
    pub parent: Option<usize>,
    /// How it stands at rest, and what its keys mean.
    pub rest: Rest,
}

/// How a bone stands at rest (relative to its parent), by its source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rest {
    /// A Blockbench group: turned `euler` degrees ("ZYX") round `pivot` (model units, the
    /// project's own: Blockbench places groups in the model's space, not the parent's).
    Pivot { pivot: [f32; 3], euler: [f32; 3] },
    /// A glTF node: moved, turned (a quaternion x, y, z, w), scaled.
    Trs { t: [f32; 3], r: [f32; 4], s: [f32; 3] },
    /// A glTF node given as a matrix (glTF forbids animating one: it never moves).
    Fixed(Mat4),
}

/// One animation.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    /// Seconds (its last key's time when the source doesn't say).
    pub length: f32,
    /// It starts again after `length` (else it holds its last pose).
    pub looped: bool,
    pub tracks: Vec<Track>,
}

/// One bone's keys on one channel.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub bone: usize,
    pub channel: Channel,
    /// In time order.
    pub keys: Vec<Key>,
}

/// What a track moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// A move (model units): Blockbench adds it to the pivot's place, glTF replaces the
    /// translation.
    Move,
    /// A turn: Blockbench Euler degrees added to the group's ([`Rest::Pivot`]); a glTF quaternion
    /// replacing the node's ([`Rest::Trs`]).
    Turn,
    /// A size: Blockbench multiplies, glTF replaces.
    Grow,
}

/// One keyframe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub time: f32,
    /// The value arriving at this key and the value leaving it (equal unless the source has a
    /// jump here: Blockbench's two data points). Three numbers, or four for a quaternion.
    pub before: [f32; 4],
    pub after: [f32; 4],
    /// The key has two values (a jump: Blockbench's two data points). A smooth curve then
    /// stops at this key instead of looking past it, as Blockbench's does.
    pub split: bool,
    /// How the value goes from this key to the next.
    pub ease: Ease,
}

/// How a value goes from one key to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ease {
    /// Stays until the next key.
    Step,
    /// A straight line (quaternions: the shortest turn).
    Linear,
    /// A smooth curve through the keys round it (Catmull-Rom, Blockbench's "smooth"). A
    /// segment is smooth when either of its two keys is (Blockbench's rule), unless the first
    /// is a step.
    Smooth,
}

impl Channel {
    /// Its place in a bone's three tracks ([`Rig`]'s look-up table).
    pub fn slot(self) -> usize {
        match self {
            Channel::Move => 0,
            Channel::Turn => 1,
            Channel::Grow => 2,
        }
    }
}

/// One bone's channels at a moment (`None`: the clip doesn't move it there).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sampled {
    moved: Option<[f32; 4]>,
    turned: Option<[f32; 4]>,
    grown: Option<[f32; 4]>,
}

impl Rig {
    /// A rig of `bones` (parents first) and `clips`. When a clip has two tracks for the same
    /// bone and channel, the later one is used (as a reader that met both would overwrite).
    pub fn new(bones: Vec<Bone>, clips: Vec<Clip>) -> Rig {
        let tracks_of = clips
            .iter()
            .map(|clip| {
                let mut of = vec![[None; 3]; bones.len()];
                for (k, track) in clip.tracks.iter().enumerate() {
                    if let Some(slots) = of.get_mut(track.bone) {
                        slots[track.channel.slot()] = Some(k);
                    }
                }
                of
            })
            .collect();
        Rig { bones, clips, tracks_of }
    }

    /// Its bones, parents first.
    pub fn bones(&self) -> &[Bone] {
        &self.bones
    }

    /// Its clips.
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// The clip named `name`.
    pub fn clip(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }

    /// Which bones ever move: a clip has a track on it or on a bone it hangs from. The others
    /// stand still in every clip (a host draws them once, with the model's still part).
    pub fn moving(&self) -> Vec<bool> {
        let mut out = vec![false; self.bones.len()];
        for t in self.clips.iter().flat_map(|c| &c.tracks) {
            if let Some(b) = out.get_mut(t.bone) {
                *b = true;
            }
        }
        for i in 0..self.bones.len() {
            if let Some(p) = self.bones[i].parent {
                out[i] |= out[p];
            }
        }
        out
    }

    /// Each bone's transform at `t` seconds into clip `clip` (`None`: at rest), in the model's
    /// space: what takes its meshes from where they rest to where they are then. A bone shrunk
    /// to nothing (a scale of 0: a pile hidden until the box is full) shrinks its meshes to a
    /// point, as it should.
    pub fn pose(&self, clip: Option<usize>, t: f32) -> Vec<Mat4> {
        let mut out = Vec::new();
        self.pose_into(clip, t, &self.rest_inverse(), &mut out);
        out
    }

    /// Each bone's place at rest undone (model space → the bone's own), for [`Rig::pose_into`]:
    /// the same every frame, so a host keeps it.
    pub fn rest_inverse(&self) -> Vec<Mat4> {
        let mut world: Vec<Mat4> = Vec::with_capacity(self.bones.len());
        for b in &self.bones {
            let local = b.local(&Sampled::default());
            world.push(b.parent.map_or(local, |p| world[p].mul(&local)));
        }
        world.iter().map(|w| w.inverse_affine().unwrap_or(Mat4::IDENTITY)).collect()
    }

    /// [`Rig::pose`] into `out` (emptied first), with [`Rig::rest_inverse`]'s list: nothing
    /// allocated once `out` has grown (a host poses its models every frame).
    pub fn pose_into(&self, clip: Option<usize>, t: f32, rest_inverse: &[Mat4], out: &mut Vec<Mat4>) {
        let clip = clip.and_then(|c| Some((self.clips.get(c)?, self.tracks_of.get(c)?)));
        let at = clip.map_or(0.0, |(c, _)| c.time_at(t));
        out.clear();
        // each bone's place now, parents first (they come first)
        for (i, b) in self.bones.iter().enumerate() {
            let mut s = Sampled::default();
            if let Some((c, of)) = clip {
                // (only a glTF node's turns are quaternions; its moves and sizes blend as numbers)
                let gltf = matches!(b.rest, Rest::Trs { .. });
                let value = |channel: Channel| {
                    let k = of.get(i)?[channel.slot()]?;
                    c.tracks.get(k)?.value_at(at, gltf && channel == Channel::Turn, c.looped)
                };
                s = Sampled {
                    moved: value(Channel::Move),
                    turned: value(Channel::Turn),
                    grown: value(Channel::Grow),
                };
            }
            let local = b.local(&s);
            let world = b.parent.and_then(|p| out.get(p)).map_or(local, |p| p.mul(&local));
            out.push(world);
        }
        for (posed, back) in out.iter_mut().zip(rest_inverse) {
            *posed = posed.mul(back);
        }
    }
}

impl Bone {
    /// Its transform relative to its parent with `s`'s channels applied.
    ///
    /// A Blockbench group's pivot is in the model's space, so its parent's transform comes
    /// first and the group turns round its own pivot inside it, as [`crate::bbmodel`] places it.
    fn local(&self, s: &Sampled) -> Mat4 {
        let three = |v: [f32; 4]| [v[0], v[1], v[2]];
        match self.rest {
            Rest::Pivot { pivot, euler } => {
                let add = s.turned.map_or([0.0; 3], three);
                let moved = s.moved.map_or([0.0; 3], three);
                let grown = s.grown.map_or([1.0; 3], three);
                let turn = Mat4::euler_zyx([euler[0] + add[0], euler[1] + add[1], euler[2] + add[2]]);
                Mat4::translate(moved).mul(&Mat4::about(pivot, &turn.mul(&Mat4::scale(grown))))
            }
            Rest::Trs { t, r, s: size } => {
                let t = s.moved.map_or(t, three);
                let r = s.turned.unwrap_or(r);
                let size = s.grown.map_or(size, three);
                Mat4::translate(t).mul(&Mat4::quat(normalised(r))).mul(&Mat4::scale(size))
            }
            Rest::Fixed(m) => m,
        }
    }
}

impl Clip {
    /// Where `t` seconds of play falls in the clip: round again when it loops, else held at the
    /// end.
    pub fn time_at(&self, t: f32) -> f32 {
        if self.length <= 0.0 {
            return 0.0;
        }
        if self.looped {
            t.rem_euclid(self.length)
        } else {
            t.clamp(0.0, self.length)
        }
    }
}

/// How close to a key's time counts as on it (Blockbench's `interpolate`: 1/1200 s): there the
/// key's arriving value is shown.
const ON_KEY: f32 = 1.0 / 1200.0;

impl Track {
    /// The value at `t` (the clip's own time); `quaternion`: the values are turns to blend as
    /// turns (glTF), else number by number (Blockbench's Euler degrees, moves and sizes);
    /// `looped`: the clip plays again, so a smooth curve at either end looks round the loop.
    ///
    /// Blockbench's rules (`BoneAnimator.interpolate` in its `js/animations/timeline_animators.js`
    /// and `Keyframe.getCatmullromLerp` in `js/animations/keyframe.js`): on a key (within
    /// [`ON_KEY`]) its arriving value; before the first key the first's, after the last the
    /// last's; after a step key its leaving value until the next; a smooth curve when either key
    /// of the segment is smooth, through the key before and the key after (each left out when
    /// its neighbour has two values, and taken round the loop's ends when the clip loops and has
    /// three keys or more); else a straight line.
    fn value_at(&self, t: f32, quaternion: bool, looped: bool) -> Option<[f32; 4]> {
        let keys = &self.keys;
        let first = keys.first()?;
        if let Some(on) = keys.iter().find(|k| (k.time - t).abs() < ON_KEY) {
            return Some(on.before);
        }
        if t <= first.time {
            return Some(first.before);
        }
        let i = keys.iter().rposition(|k| k.time <= t)?;
        let (a, Some(b)) = (&keys[i], keys.get(i + 1)) else {
            return Some(keys[i].after);
        };
        let span = b.time - a.time;
        let f = if span > 0.0 { (t - a.time) / span } else { 1.0 };
        let smooth = a.ease == Ease::Smooth || b.ease == Ease::Smooth;
        Some(match a.ease {
            Ease::Step => a.after,
            // (glTF has no smooth curve of its own: its cubic splines are read as straight lines)
            _ if quaternion => slerp(a.after, b.before, f),
            _ if smooth => {
                let round = looped && keys.len() >= 3;
                let before = match i.checked_sub(1) {
                    _ if a.split => a.after,
                    Some(h) => keys[h].after,
                    None if round => keys[keys.len() - 2].after,
                    None => a.after,
                };
                let after = match keys.get(i + 2) {
                    _ if b.split => b.before,
                    Some(k) => k.before,
                    None if round => keys[1].before,
                    None => b.before,
                };
                catmull_rom(before, a.after, b.before, after, f)
            }
            _ => lerp(a.after, b.before, f),
        })
    }
}

fn lerp(a: [f32; 4], b: [f32; 4], f: f32) -> [f32; 4] {
    [0, 1, 2, 3].map(|k| a[k] + (b[k] - a[k]) * f)
}

/// The Catmull-Rom curve from `p1` to `p2` (with `p0` before and `p3` after) at `f` (0..1): the
/// uniform one with tension ½, as three.js's `SplineCurve` (what Blockbench draws with).
fn catmull_rom(p0: [f32; 4], p1: [f32; 4], p2: [f32; 4], p3: [f32; 4], f: f32) -> [f32; 4] {
    let (f2, f3) = (f * f, f * f * f);
    [0, 1, 2, 3].map(|k| {
        0.5 * (2.0 * p1[k]
            + (p2[k] - p0[k]) * f
            + (2.0 * p0[k] - 5.0 * p1[k] + 4.0 * p2[k] - p3[k]) * f2
            + (3.0 * p1[k] - p0[k] - 3.0 * p2[k] + p3[k]) * f3)
    })
}

fn normalised(q: [f32; 4]) -> [f32; 4] {
    let l = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    if l < 1e-12 {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        q.map(|x| x / l)
    }
}

/// The turn between quaternions `a` and `b` at `f` (the shorter way round).
fn slerp(a: [f32; 4], b: [f32; 4], f: f32) -> [f32; 4] {
    let mut dot: f32 = (0..4).map(|k| a[k] * b[k]).sum();
    let b = if dot < 0.0 {
        dot = -dot;
        b.map(|x| -x)
    } else {
        b
    };
    if dot > 0.9995 {
        return normalised(lerp(a, b, f));
    }
    let theta = dot.clamp(-1.0, 1.0).acos();
    let (wa, wb) = (((1.0 - f) * theta).sin() / theta.sin(), (f * theta).sin() / theta.sin());
    [0, 1, 2, 3].map(|k| a[k] * wa + b[k] * wb)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    fn key(time: f32, v: [f32; 3], ease: Ease) -> Key {
        let v = [v[0], v[1], v[2], 0.0];
        Key { time, before: v, after: v, ease, split: false }
    }

    /// A wheel on a post: the post never moves, the wheel turns round z at its hub (0, 10, 0)
    /// a whole turn a second (0 → 360 degrees: Euler numbers blend as numbers, so a whole turn
    /// is a turn, not nothing), and a pile hidden by a size of 0.
    fn wheel() -> Rig {
        let pivot = |name: &str, parent, pivot| Bone {
            name: name.into(),
            parent,
            rest: Rest::Pivot { pivot, euler: [0.0; 3] },
        };
        Rig::new(
            vec![
                pivot("root", None, [0.0; 3]),
                pivot("wheel", Some(0), [0.0, 10.0, 0.0]),
                pivot("pile", Some(0), [5.0, 0.0, 0.0]),
            ],
            vec![
                Clip {
                    name: "working".into(),
                    length: 1.0,
                    looped: true,
                    tracks: vec![Track {
                        bone: 1,
                        channel: Channel::Turn,
                        keys: vec![
                            key(0.0, [0.0; 3], Ease::Linear),
                            key(1.0, [0.0, 0.0, 360.0], Ease::Linear),
                        ],
                    }],
                },
                Clip {
                    name: "idle".into(),
                    length: 1.0,
                    looped: true,
                    tracks: vec![Track {
                        bone: 2,
                        channel: Channel::Grow,
                        keys: vec![key(0.0, [0.0; 3], Ease::Step)],
                    }],
                },
            ],
        )
    }

    #[test]
    fn a_wheel_turns_round_its_hub() {
        let rig = wheel();
        assert_eq!(rig.moving(), vec![false, true, true]);
        let working = rig.clip("working");
        // a quarter of a second: a quarter turn round z at the hub
        let p = rig.pose(working, 0.25);
        assert!(
            close(p[1].point([10.0, 10.0, 0.0]), [0.0, 20.0, 0.0]),
            "{:?}",
            p[1].point([10.0, 10.0, 0.0])
        );
        assert!(close(p[0].point([3.0, 4.0, 5.0]), [3.0, 4.0, 5.0]));
        // half a turn, and again a loop later
        for t in [0.5, 1.5] {
            assert!(close(rig.pose(working, t)[1].point([10.0, 10.0, 0.0]), [-10.0, 10.0, 0.0]));
        }
        // the pile is shrunk to its pivot in idle, whole in working (no track there)
        assert!(close(rig.pose(rig.clip("idle"), 0.3)[2].point([7.0, 3.0, 1.0]), [5.0, 0.0, 0.0]));
        assert!(close(rig.pose(working, 0.3)[2].point([7.0, 3.0, 1.0]), [7.0, 3.0, 1.0]));
        // at rest: nothing moves
        assert!(close(rig.pose(None, 0.3)[1].point([10.0, 10.0, 0.0]), [10.0, 10.0, 0.0]));
    }

    #[test]
    fn a_child_follows_its_parent() {
        let wheel = wheel();
        // a spoke hanging from the wheel, its own pivot at the rim, never animated itself
        let mut bones = wheel.bones().to_vec();
        bones.push(Bone {
            name: "spoke".into(),
            parent: Some(1),
            rest: Rest::Pivot { pivot: [10.0, 10.0, 0.0], euler: [0.0; 3] },
        });
        let rig = Rig::new(bones, wheel.clips().to_vec());
        assert!(rig.moving()[3]);
        let p = rig.pose(rig.clip("working"), 0.25);
        assert!(close(p[3].point([10.0, 10.0, 0.0]), [0.0, 20.0, 0.0]));
    }

    #[test]
    fn steps_smooth_curves_and_held_ends() {
        let track = |ease| Track {
            bone: 0,
            channel: Channel::Move,
            keys: vec![
                key(0.0, [0.0; 3], ease),
                key(1.0, [10.0, 0.0, 0.0], ease),
                key(2.0, [10.0, 0.0, 0.0], ease),
            ],
        };
        assert_eq!(track(Ease::Step).value_at(0.9, false, false).unwrap()[0], 0.0);
        assert!((track(Ease::Linear).value_at(0.5, false, false).unwrap()[0] - 5.0).abs() < 1e-4);
        // the smooth curve passes through its keys
        let smooth = track(Ease::Smooth);
        assert!((smooth.value_at(1.0, false, false).unwrap()[0] - 10.0).abs() < 1e-4);
        assert!((smooth.value_at(0.0, false, false).unwrap()[0]).abs() < 1e-4);
        // past the last key: held
        assert_eq!(smooth.value_at(5.0, false, false).unwrap()[0], 10.0);
        let once = Clip { name: "x".into(), length: 2.0, looped: false, tracks: vec![] };
        assert_eq!(once.time_at(7.0), 2.0);
    }

    #[test]
    fn gltf_turns_blend_the_short_way() {
        let h = (0.5f32).sqrt();
        let quarter = [0.0, h, 0.0, h];
        let half_way = slerp([0.0, 0.0, 0.0, 1.0], quarter, 0.5);
        // an eighth of a turn round y
        let p = Mat4::quat(half_way).point([1.0, 0.0, 0.0]);
        let e = std::f32::consts::FRAC_1_SQRT_2;
        assert!(close(p, [e, 0.0, -e]), "{p:?}");
    }

    /// One track on bone 0's moves through `keys`.
    fn one(keys: Vec<Key>) -> Track {
        Track { bone: 0, channel: Channel::Move, keys }
    }

    fn x(track: &Track, t: f32, looped: bool) -> f32 {
        track.value_at(t, false, looped).unwrap()[0]
    }

    #[test]
    fn a_segment_is_smooth_when_either_key_is() {
        // (Blockbench: catmullrom on the key before or the key after makes the segment a curve)
        let keys = |a, b| vec![key(0.0, [0.0; 3], a), key(1.0, [10.0, 0.0, 0.0], b), key(2.0, [0.0; 3], b)];
        let straight = one(keys(Ease::Linear, Ease::Linear));
        let curve = one(keys(Ease::Linear, Ease::Smooth));
        assert!((x(&straight, 0.5, false) - 5.0).abs() < 1e-4);
        // p0 = p1 = 0 (clamped), p2 = 10, p3 = 0: ½(10·½ + (40 − 0)·¼ + (−30 − 0 + 0)·⅛ … )
        let want = catmull_rom([0.0; 4], [0.0; 4], [10.0, 0.0, 0.0, 0.0], [0.0; 4], 0.5)[0];
        assert!((x(&curve, 0.5, false) - want).abs() < 1e-4 && (want - 5.0).abs() > 0.1, "{want}");
        // a step key holds even when the next is smooth
        let held = one(keys(Ease::Step, Ease::Smooth));
        assert_eq!(x(&held, 0.9, false), 0.0);
    }

    #[test]
    fn a_smooth_curve_between_uneven_keys() {
        // keys 0, 10, 30, 70 at 0, 1, 2, 3: between 1 and 2, its neighbours are 0 and 70
        let v = [0.0, 10.0, 30.0, 70.0];
        let track = one((0..4).map(|i| key(i as f32, [v[i], 0.0, 0.0], Ease::Smooth)).collect());
        // the uniform Catmull-Rom at ¼: p1 + ½(p2 − p0)f + ½(2p0 − 5p1 + 4p2 − p3)f² + ½(3p1 − p0 − 3p2 + p3)f³
        let (p0, p1, p2, p3, f) = (0.0f32, 10.0f32, 30.0f32, 70.0f32, 0.25f32);
        let want = p1
            + 0.5 * (p2 - p0) * f
            + 0.5 * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * f * f
            + 0.5 * (3.0 * p1 - p0 - 3.0 * p2 + p3) * f * f * f;
        assert!((x(&track, 1.25, false) - want).abs() < 1e-3, "{} {want}", x(&track, 1.25, false));
    }

    #[test]
    fn a_looped_curve_looks_round_the_ends() {
        // 0 → 10 → 0 over two seconds, looped: before the first key comes the second-last (10)
        let track = one(vec![
            key(0.0, [0.0; 3], Ease::Smooth),
            key(1.0, [10.0, 0.0, 0.0], Ease::Smooth),
            key(2.0, [0.0; 3], Ease::Smooth),
        ]);
        let round = catmull_rom([10.0, 0.0, 0.0, 0.0], [0.0; 4], [10.0, 0.0, 0.0, 0.0], [0.0; 4], 0.5)[0];
        let clamped = catmull_rom([0.0; 4], [0.0; 4], [10.0, 0.0, 0.0, 0.0], [0.0; 4], 0.5)[0];
        assert!((x(&track, 0.5, true) - round).abs() < 1e-4);
        assert!((x(&track, 0.5, false) - clamped).abs() < 1e-4);
        assert!((round - clamped).abs() > 0.1);
    }

    #[test]
    fn a_key_with_two_values_jumps() {
        // a move of 0 that jumps to 10 at 1 s, then on to 20 at 2 s
        let jump = Key {
            time: 1.0,
            before: [5.0, 0.0, 0.0, 0.0],
            after: [10.0, 0.0, 0.0, 0.0],
            ease: Ease::Linear,
            split: true,
        };
        let track =
            one(vec![key(0.0, [0.0; 3], Ease::Linear), jump, key(2.0, [20.0, 0.0, 0.0], Ease::Linear)]);
        // arriving: towards 5; on the key: its arriving value; leaving: from 10
        assert!((x(&track, 0.5, false) - 2.5).abs() < 1e-4);
        assert_eq!(x(&track, 1.0, false), 5.0);
        assert!((x(&track, 1.5, false) - 15.0).abs() < 1e-4);
        // a smooth curve stops at a key with two values: from 10 to 20 with 10 behind it
        let mut smooth = track.clone();
        for k in &mut smooth.keys {
            k.ease = Ease::Smooth;
        }
        let want = catmull_rom(
            [10.0, 0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0, 0.0],
            [20.0, 0.0, 0.0, 0.0],
            [20.0, 0.0, 0.0, 0.0],
            0.5,
        )[0];
        assert!((x(&smooth, 1.5, false) - want).abs() < 1e-4);
    }

    #[test]
    fn the_later_of_two_tracks_on_one_channel_is_used() {
        let bone =
            Bone { name: "b".into(), parent: None, rest: Rest::Pivot { pivot: [0.0; 3], euler: [0.0; 3] } };
        let moved = |by: f32| Track {
            bone: 0,
            channel: Channel::Move,
            keys: vec![key(0.0, [by, 0.0, 0.0], Ease::Step)],
        };
        let clip = Clip { name: "c".into(), length: 1.0, looped: true, tracks: vec![moved(1.0), moved(2.0)] };
        let rig = Rig::new(vec![bone], vec![clip]);
        assert!(close(rig.pose(Some(0), 0.5)[0].point([0.0; 3]), [2.0, 0.0, 0.0]));
    }
}
