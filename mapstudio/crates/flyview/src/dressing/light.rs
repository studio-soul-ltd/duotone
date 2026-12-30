//! The room's light, worked out once when the room is built and kept in the corners' colours: the
//! lamps' colours, the spotlight's round on the stage, the shadows under things. So the shader
//! stays the renderer's own (picture x corner colour), a frame costs what a map's does, and a
//! phone draws the same light as a PC.
//!
//! Big triangles are cut small first ([`cut_small`]): light is known at corners only.

use super::file::{LampFile, LightFile};
use crate::model::Mesh;
use crate::vec3::{add, cross, dot, mul, norm, sub, V3};
use std::collections::HashMap;

/// The longest side a lit triangle may have, room units.
const GRAIN: f32 = 6.0;
/// How far near things shade a corner (the dark of a nook).
const NOOK: f32 = 26.0;
/// How big a lamp is: its shadows' soft edges.
const LAMP_SIZE: f32 = 9.0;

/// What stands in the light's way: the triangles of everything that doesn't shine.
pub(super) struct Shadows {
    tris: Vec<[V3; 3]>,
    nodes: Vec<Node>,
}

/// A box round some of the triangles, and either its two halves or the triangles themselves.
struct Node {
    lo: V3,
    hi: V3,
    /// First triangle and how many, or (0 of them) the second half's node; the first is the next.
    first: usize,
    count: usize,
}

impl Shadows {
    pub(super) fn new<'a>(meshes: impl Iterator<Item = &'a Mesh>) -> Shadows {
        let mut tris = Vec::new();
        for m in meshes {
            tris.extend(m.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| m.positions[i as usize])));
        }
        let mut s = Shadows { nodes: Vec::new(), tris };
        if !s.tris.is_empty() {
            s.split(0, s.tris.len());
        }
        s
    }

    fn split(&mut self, first: usize, count: usize) {
        let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in self.tris[first..first + count].iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let me = self.nodes.len();
        self.nodes.push(Node { lo, hi, first, count });
        if count <= 4 {
            return;
        }
        let size = sub(hi, lo);
        let axis = (0..3).max_by(|&a, &b| size[a].total_cmp(&size[b])).unwrap_or(0);
        let mid = |t: &[V3; 3]| t[0][axis] + t[1][axis] + t[2][axis];
        self.tris[first..first + count].sort_unstable_by(|a, b| mid(a).total_cmp(&mid(b)));
        let half = count / 2;
        self.nodes[me].count = 0;
        self.split(first, half);
        self.nodes[me].first = self.nodes.len();
        self.split(first + half, count - half);
    }

    /// Whether something lies between `from` and `from + way` (a hair from both ends).
    fn blocked(&self, from: V3, way: V3) -> bool {
        let mut stack = [0usize; 48];
        let mut n = usize::from(!self.nodes.is_empty());
        let inv = way.map(|d| 1.0 / if d.abs() < 1e-7 { 1e-7 } else { d });
        while n > 0 {
            n -= 1;
            let at = stack[n];
            let node = &self.nodes[at];
            let (mut near, mut far) = (0.0f32, 1.0f32);
            for k in 0..3 {
                let (a, b) = ((node.lo[k] - from[k]) * inv[k], (node.hi[k] - from[k]) * inv[k]);
                near = near.max(a.min(b));
                far = far.min(a.max(b));
            }
            if near > far {
                continue;
            }
            if node.count == 0 {
                // (halving: never deeper than the stack: 48 levels would be 2^48 triangles)
                stack[n] = at + 1;
                stack[n + 1] = node.first;
                n += 2;
            } else if self.tris[node.first..node.first + node.count].iter().any(|t| crosses(t, from, way)) {
                return true;
            }
        }
        false
    }
}

/// Whether the line from `o` along `d` (0.01 to 0.99 of it) goes through the triangle.
fn crosses(t: &[V3; 3], o: V3, d: V3) -> bool {
    let (e1, e2) = (sub(t[1], t[0]), sub(t[2], t[0]));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-7 {
        return false;
    }
    let s = sub(o, t[0]);
    let u = dot(s, p) / det;
    let q = cross(s, e1);
    let v = dot(d, q) / det;
    u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.01..0.99).contains(&(dot(e2, q) / det))
}

/// `m` with every triangle's sides at most [`GRAIN`] long, corners at one place shared.
pub(super) fn cut_small(m: &Mesh) -> Mesh {
    let mut out = Mesh { material: m.material, ..Default::default() };
    let mut known: HashMap<[u32; 8], u32> = HashMap::new();
    type C = (V3, V3, [f32; 2], [f32; 4]);
    let half = |a: C, b: C| -> C {
        let mid = |x: f32, y: f32| (x + y) / 2.0;
        (
            std::array::from_fn(|k| mid(a.0[k], b.0[k])),
            norm(add(a.1, b.1)),
            std::array::from_fn(|k| mid(a.2[k], b.2[k])),
            std::array::from_fn(|k| mid(a.3[k], b.3[k])),
        )
    };
    let corner = |i: u32| -> C {
        let i = i as usize;
        (
            m.positions[i],
            m.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
            m.uvs.get(i).copied().unwrap_or_default(),
            m.colors.get(i).copied().unwrap_or([1.0; 4]),
        )
    };
    for tri in m.indices.as_chunks::<3>().0 {
        let mut todo = vec![tri.map(corner)];
        while let Some(t) = todo.pop() {
            let side = |a: usize, b: usize| {
                let d = sub(t[a].0, t[b].0);
                dot(d, d)
            };
            let (longest, k) = [(side(0, 1), 0), (side(1, 2), 1), (side(2, 0), 2)]
                .into_iter()
                .max_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap_or((0.0, 0));
            if longest > GRAIN * GRAIN {
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let mid = half(a, b);
                todo.push([a, mid, c]);
                todo.push([mid, b, c]);
                continue;
            }
            for (p, n, uv, c) in t {
                // (a corner is known again by its bits: halving gives both sides the same ones)
                let key = [p[0], p[1], p[2], n[0], n[1], n[2], uv[0], uv[1]].map(|x| (x + 0.0).to_bits());
                let at = *known.entry(key).or_insert_with(|| {
                    out.positions.push(p);
                    out.normals.push(n);
                    out.uvs.push(uv);
                    out.colors.push(c);
                    out.positions.len() as u32 - 1
                });
                out.indices.push(at);
            }
        }
    }
    out
}

/// Lights `m`'s corners: each one's colour times the light that reaches it. `false`: `go_on`,
/// asked every 256 corners, said to stop.
pub(super) fn light(m: &mut Mesh, file: &LightFile, shadows: &Shadows, go_on: &dyn Fn() -> bool) -> bool {
    for i in 0..m.positions.len() {
        if i % 256 == 0 && !go_on() {
            return false;
        }
        let l = at(m.positions[i], norm(m.normals[i]), file, shadows);
        for k in 0..3 {
            m.colors[i][k] *= l[k];
        }
    }
    true
}

/// Eight ways out of a corner over its half of the room, as (sideways, sideways, up).
const OUT: [V3; 8] = [
    [0.38, 0.0, 0.92],
    [-0.19, 0.33, 0.92],
    [-0.19, -0.33, 0.92],
    [0.79, 0.0, 0.61],
    [0.24, 0.75, 0.61],
    [-0.64, 0.46, 0.61],
    [-0.64, -0.46, 0.61],
    [0.24, -0.75, 0.61],
];

/// The light at a point facing `n`.
fn at(p: V3, n: V3, file: &LightFile, shadows: &Shadows) -> V3 {
    let from = add(p, mul(n, 0.15));
    let side = norm(cross(n, if n[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
    let other = cross(n, side);
    let way = |o: V3| add(add(mul(side, o[0]), mul(other, o[1])), mul(n, o[2]));
    let open =
        OUT.iter().filter(|&&o| !shadows.blocked(from, mul(way(o), NOOK))).count() as f32 / OUT.len() as f32;
    let nook = 0.3 + 0.7 * open;
    let mut sum = mul(file.ambient, nook);
    for lamp in &file.lamps {
        let k = strength(lamp, p, n);
        if k <= 0.002 {
            continue;
        }
        let seen = if lamp.shadows {
            let ways = [[0.0; 3], [1.0, 0.0, 0.3], [-0.6, 0.0, 0.8], [-0.5, 0.0, -0.9]];
            let clear = |o: &&V3| !shadows.blocked(from, sub(add(lamp.at, mul(**o, LAMP_SIZE)), from));
            ways.iter().filter(clear).count() as f32 / ways.len() as f32
        } else {
            nook
        };
        sum = add(sum, mul(lamp.colour, k * seen));
    }
    sum
}

/// How much of `lamp`'s light falls on a point facing `n`, nothing in the way.
fn strength(lamp: &LampFile, p: V3, n: V3) -> f32 {
    let to = sub(lamp.at, p);
    let far = dot(to, to).sqrt().max(1e-3);
    let dir = mul(to, 1.0 / far);
    // (a little light round the edge: cloth and wood aren't stone)
    let facing = ((dot(n, dir) + 0.2) / 1.2).max(0.0);
    let cone = lamp.aim.map_or(1.0, |aim| {
        let c = dot(norm(sub(aim, lamp.at)), mul(dir, -1.0)).clamp(-1.0, 1.0).acos().to_degrees();
        let k = ((lamp.cone[1] - c) / (lamp.cone[1] - lamp.cone[0]).max(0.1)).clamp(0.0, 1.0);
        k * k * (3.0 - 2.0 * k)
    });
    facing * cone / (1.0 + (far / lamp.reach) * (far / lamp.reach))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::push_quad;

    /// A square facing up, `half` from its middle to its sides, at height `y`.
    fn square(half: f32, y: f32) -> Mesh {
        let mut m = Mesh::default();
        let c = [[-half, y, half], [half, y, half], [half, y, -half], [-half, y, -half]];
        push_quad(&mut m, c, [0.0, 1.0, 0.0], [1.0; 4], crate::model::CARD_UV);
        m
    }

    fn lamp() -> LightFile {
        let lamp = LampFile {
            at: [0.0, 100.0, 0.0],
            colour: [1.0; 3],
            reach: 100.0,
            aim: None,
            cone: [0.0; 2],
            shadows: true,
        };
        LightFile { ambient: [0.1; 3], lamps: vec![lamp] }
    }

    #[test]
    fn cut_small_keeps_the_area_and_shares_corners() {
        let m = cut_small(&square(20.0, 0.0));
        let area: f32 = m
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|i| m.positions[i as usize]);
                let n = cross(sub(b, a), sub(c, a));
                for (p, q) in [(a, b), (b, c), (c, a)] {
                    assert!(dot(sub(p, q), sub(p, q)) <= GRAIN * GRAIN + 0.01);
                }
                dot(n, n).sqrt() / 2.0
            })
            .sum();
        assert!((area - 1600.0).abs() < 0.5, "{area}");
        assert!(m.positions.len() < m.indices.len() / 3, "{} corners", m.positions.len());
    }

    #[test]
    fn a_roof_throws_a_shadow() {
        let (roof, light) = (square(10.0, 50.0), lamp());
        let shadows = Shadows::new([&roof].into_iter());
        let under = at([0.0; 3], [0.0, 1.0, 0.0], &light, &shadows);
        let beside = at([60.0, 0.0, 0.0], [0.0, 1.0, 0.0], &light, &shadows);
        assert!(beside[0] > under[0] * 3.0, "{under:?} {beside:?}");
        assert!(under[0] > 0.02, "never black: {under:?}");
    }

    #[test]
    fn a_spotlight_ends_at_its_cone() {
        let mut l = lamp().lamps.remove(0);
        l.aim = Some([0.0; 3]);
        l.cone = [10.0, 20.0];
        let up = [0.0, 1.0, 0.0];
        assert!(strength(&l, [0.0; 3], up) > 0.4);
        assert_eq!(strength(&l, [50.0, 0.0, 0.0], up), 0.0);
    }
}
