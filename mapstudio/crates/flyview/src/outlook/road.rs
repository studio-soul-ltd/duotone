//! The road from the door, drawn straight and a little wider: the edges between two grounds, found by how the
//! game builds them, lose their swing and their bends and move apart where there is room.

use super::{Doorway, SEEN};
use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::vec3::{add, V3};
use std::collections::{HashMap, HashSet};

/// Which way across a picture leads from one ground to the other.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Across {
    /// From left to right (the edge runs up and down it).
    Columns,
    /// From top to bottom.
    Rows,
}

/// The pictures of a model that are edges between two grounds, by their number: solid, lying flat, going
/// on one way (along the edge) and ending the other (across it). That is how the game builds every
/// road's and lawn's edge, whatever it is called.
pub(super) fn edges(model: &Model) -> Vec<Option<Across>> {
    let mut out = vec![None; model.textures.len()];
    let across = |m: &Material| match m.clamp {
        [true, false] => Some(Across::Columns),
        [false, true] => Some(Across::Rows),
        _ => None,
    };
    let flat = |mesh: &Mesh| {
        mesh.indices.as_chunks::<3>().0.iter().all(|t| {
            let y = t.map(|i| mesh.positions[i as usize][1]);
            (y[0] - y[1]).abs() < 0.1 && (y[0] - y[2]).abs() < 0.1
        })
    };
    for (t, picture) in model.textures.iter().enumerate() {
        let mut uses = model.meshes.iter().filter_map(|mesh| {
            let m = model.materials.get(mesh.material).filter(|m| m.texture == Some(t))?;
            Some(across(m).filter(|_| flat(mesh)))
        });
        let solid = picture.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
        // Rust note: `flatten` turns "a use, that is an edge or not" (`Option<Option<_>>`) into one `Option`.
        let first = uses.next().flatten().filter(|_| solid);
        out[t] = first.filter(|_| uses.all(|u| u == first));
    }
    out
}

/// An edge's picture without its swing: every line across it is moved to where it fits the middle of
/// them all best, so the two grounds meet in one straight line (its last pixels fill what comes free).
/// The colours, and a pixel of roughness, stay.
pub(super) fn straighten(picture: &Texture, across: Across) -> Texture {
    let (lines, long) = match across {
        Across::Columns => (picture.height, picture.width),
        Across::Rows => (picture.width, picture.height),
    };
    let at = |line: usize, i: usize| {
        4 * match across {
            Across::Columns => line * picture.width + i,
            Across::Rows => i * picture.width + line,
        }
    };
    let from = |i: usize, moved: isize| (i as isize + moved).clamp(0, long as isize - 1) as usize;
    let most = long as isize / 3;
    let mut moves = vec![0isize; lines];
    // (the middle is blurred by the swing at first: a few rounds sharpen it)
    for _ in 0..4 {
        let mut middle = vec![[0.0f32; 3]; long];
        for (line, &moved) in moves.iter().enumerate() {
            for (i, to) in middle.iter_mut().enumerate() {
                let p = at(line, from(i, moved));
                for (c, to) in to.iter_mut().enumerate() {
                    *to += f32::from(picture.rgba[p + c]) / lines as f32;
                }
            }
        }
        for (line, moved) in moves.iter_mut().enumerate() {
            let off = |m: isize| -> f32 {
                let of = |i: usize| -> f32 {
                    let p = at(line, from(i, m));
                    (0..3).map(|c| (f32::from(picture.rgba[p + c]) - middle[i][c]).powi(2)).sum()
                };
                (0..long).map(of).sum()
            };
            *moved = (-most..=most).min_by(|&a, &b| off(a).total_cmp(&off(b))).unwrap_or(0);
        }
    }
    let mut out = picture.clone();
    for (line, &moved) in moves.iter().enumerate() {
        for i in 0..long {
            let (to, p) = (at(line, i), at(line, from(i, moved)));
            out.rgba[to..to + 4].copy_from_slice(&picture.rgba[p..p + 4]);
        }
    }
    out
}

/// A strip leaning more than this (across per along) is meant to: a road that turns.
const LEANS: f32 = 0.4;
/// A strip bent further than this (world units) is left alone too.
const BENT: f32 = TILE_UNITS / 2.0;

/// A corner's place in the world, for finding the same corner in another mesh or block.
fn corner(p: V3, origin: V3) -> [i32; 3] {
    add(p, origin).map(|v| (v * 8.0).round() as i32)
}

/// The sides of the strips that a model's edges between two grounds ([`edges`]) lie on: from corner to corner,
/// in the world.
fn sides(model: &Model, origin: V3) -> Vec<[V3; 2]> {
    let edges = edges(model);
    let mut out = Vec::new();
    for mesh in &model.meshes {
        let texture = model.materials.get(mesh.material).and_then(|m| m.texture);
        let Some(across) = texture.and_then(|t| edges.get(t).copied().flatten()) else { continue };
        let u = if across == Across::Columns { 0 } else { 1 };
        for t in mesh.indices.as_chunks::<3>().0 {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])].map(|(a, b)| (a as usize, b as usize)) {
                // (along the strip its picture's place across it stays)
                if matches!((mesh.uvs.get(a), mesh.uvs.get(b)), (Some(a), Some(b)) if (a[u] - b[u]).abs() < 0.01)
                {
                    out.push([a, b].map(|i| add(mesh.positions[i], origin)));
                }
            }
        }
    }
    out
}

/// How far the corners of the edges between two grounds ([`edges`]) must move (x, z) for each edge to run
/// straight along the tiles. The sides of an edge's strip make lines from corner to corner; each line that
/// runs nearly north to south gets one x, its middle, and one from west to east one z.
pub(super) fn bends<'a>(models: impl Iterator<Item = (&'a Model, V3)>) -> HashMap<[i32; 3], [f32; 2]> {
    // the pieces of all lines, by the way they run (0 = along z, x is made one; 1 = the other way round)
    let mut pieces: [Vec<[V3; 2]>; 2] = Default::default();
    for [a, b] in models.flat_map(|(model, origin)| sides(model, origin)) {
        let (dx, dz) = ((a[0] - b[0]).abs(), (a[2] - b[2]).abs());
        for (way, off, along) in [(0, dx, dz), (1, dz, dx)] {
            if along > 0.0 && off < along * LEANS {
                pieces[way].push([a, b]);
            }
        }
    }
    let mut out: HashMap<[i32; 3], [f32; 2]> = HashMap::new();
    for (way, pieces) in pieces.iter().enumerate() {
        let (across, along) = if way == 0 { (0, 2) } else { (2, 0) };
        let ends = |p: &[V3; 2]| p.map(|v| corner(v, [0.0; 3]));
        // which line each corner is in: pieces that share a corner are one line
        let mut line: HashMap<[i32; 3], usize> = HashMap::new();
        for (n, p) in pieces.iter().enumerate() {
            let [a, b] = ends(p).map(|c| *line.entry(c).or_insert(n));
            if a != b {
                line.values_mut().filter(|l| **l == b).for_each(|l| *l = a);
            }
            for c in ends(p) {
                line.insert(c, a);
            }
        }
        // each line's middle, a long piece counting for more
        let mut middles: HashMap<usize, [f32; 2]> = HashMap::new();
        for p in pieces {
            let long = (p[0][along] - p[1][along]).abs();
            let sum = middles.entry(line[&ends(p)[0]]).or_default();
            *sum = [sum[0] + long * (p[0][across] + p[1][across]) / 2.0, sum[1] + long];
        }
        let moved = |p: V3, l: usize| middles[&l][0] / middles[&l][1] - p[across];
        let bent: HashSet<usize> = pieces
            .iter()
            .flatten()
            .map(|&p| (p, line[&corner(p, [0.0; 3])]))
            .filter(|&(p, l)| moved(p, l).abs() > BENT)
            .map(|(_, l)| l)
            .collect();
        for &p in pieces.iter().flatten() {
            let c = corner(p, [0.0; 3]);
            if !bent.contains(&line[&c]) {
                out.entry(c).or_default()[way] = moved(p, line[&c]);
            }
        }
    }
    out
}

/// How much wider the road from the door gets.
const WIDER: f32 = 0.25;
/// Its edges are no further to the side of the door's middle than this, and an edge's strip is no wider than that.
const BESIDE: f32 = 2.5 * TILE_UNITS;
const STRIP: f32 = 1.25 * TILE_UNITS;
/// A thing lying flat and no higher than this is on the ground; one that begins above that is overhead.
pub(super) const FLAT: f32 = 4.0;
const OVERHEAD: f32 = 20.0;

/// Whether a place is in a triangle, either way round.
fn inside(p: [f32; 2], t: [[f32; 2]; 3]) -> bool {
    let turn = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let turns = [turn(t[0], t[1]), turn(t[1], t[2]), turn(t[2], t[0])];
    turns.iter().all(|&v| v >= 0.0) || turns.iter().all(|&v| v <= 0.0)
}

/// How far the corners of the edges of the road from the door must move (x, z) to make it wider, as much on
/// both sides. Of straight edges ([`bends`]) that lead away from the door, the nearest on each side are the
/// road's. Nothing moves when one is missing, or when the ground it would take isn't free and level: a fence,
/// water, a tree.
pub(super) fn widening<'a>(
    models: impl Iterator<Item = (&'a Model, V3)> + Clone,
    door: &Doorway,
) -> HashMap<[i32; 3], [f32; 2]> {
    let mut out = HashMap::new();
    let lines: Vec<([V3; 2], f32)> = models
        .clone()
        .flat_map(|(model, origin)| sides(model, origin))
        .filter_map(|p| {
            let [a, b] = p.map(|p| door.from(p));
            let seen = a[0].min(b[0]) < SEEN[0] && a[0].max(b[0]) > 0.0;
            ((a[1] - b[1]).abs() < 0.1 && seen && (p[0][1] - door.at[1]).abs() < 1.0).then_some((p, a[1]))
        })
        .collect();
    // on each side (-1, 1) the nearest edge: where its strip begins and ends
    let strip = |side: f32| {
        let near = lines
            .iter()
            .map(|l| l.1 * side)
            .filter(|&c| c > 0.0)
            .min_by(f32::total_cmp)
            .filter(|&c| c < BESIDE)?;
        let far = lines.iter().map(|l| l.1 * side).filter(|&c| c < near + STRIP).max_by(f32::total_cmp)?;
        Some([near, far])
    };
    let (Some(left), Some(right)) = (strip(-1.0), strip(1.0)) else { return out };
    let by = (left[0] + left[1] + right[0] + right[1]) / 2.0 * WIDER / 2.0;

    // as far as the road goes straight on, in steps of half a tile: is there ground where its edges will be?
    let its = |c: f32, side: f32, [near, far]: [f32; 2]| c * side >= near && c * side <= far;
    let ends = lines
        .iter()
        .filter(|l| its(l.1, -1.0, left) || its(l.1, 1.0, right))
        .flat_map(|l| l.0)
        .map(|p| door.from(p)[0]);
    let long = ends.fold(0.0, f32::max).min(SEEN[0]);
    let step = TILE_UNITS / 2.0;
    let spots: Vec<[f32; 2]> = (1..(long / step) as usize)
        .flat_map(|i| [[i as f32 * step, -left[1] - by + 0.5], [i as f32 * step, right[1] + by - 0.5]])
        .collect();
    let mut on_ground = vec![false; spots.len()];
    for (model, origin) in models {
        for t in model
            .meshes
            .iter()
            .flat_map(|m| m.indices.as_chunks::<3>().0.iter().map(|t| t.map(|i| m.positions[i as usize])))
        {
            let up = t.map(|p| p[1] + origin[1] - door.at[1]);
            let at = t.map(|p| door.from(add(p, origin)));
            let (lowest, highest) =
                (up.into_iter().fold(f32::MAX, f32::min), up.into_iter().fold(f32::MIN, f32::max));
            if lowest > -1.0 && highest < 1.0 {
                for (spot, on) in spots.iter().zip(&mut on_ground) {
                    *on |= inside(*spot, at);
                }
            }
            // (what lies flat on the ground, tufts of grass or flowers, isn't in the way; nor is a roof)
            if highest < 1.0 || (highest < FLAT && highest - lowest < 0.1) || lowest > OVERHEAD {
                continue;
            }
            let low = [0, 1].map(|a| at.iter().map(|p| p[a]).fold(f32::MAX, f32::min));
            let top = [0, 1].map(|a| at.iter().map(|p| p[a]).fold(f32::MIN, f32::max));
            let ahead = low[0] < long && top[0] > step;
            let left_of = -top[1] < left[1] + by && -low[1] > left[1];
            let right_of = low[1] < right[1] + by && top[1] > right[1];
            if ahead && (left_of || right_of) {
                return HashMap::new();
            }
        }
    }
    if on_ground.contains(&false) {
        return HashMap::new();
    }
    for (p, c) in lines {
        for (side, strip) in [(-1.0, left), (1.0, right)] {
            if its(c, side, strip) {
                let to = [-door.out[1] * by * side, door.out[0] * by * side];
                out.extend(p.map(|p| (corner(p, [0.0; 3]), to)));
            }
        }
    }
    out
}

/// A model with its corners moved ([`bends`], [`widening`]): the edges, and whatever is joined to them.
pub(super) fn moved_by(model: &Model, origin: V3, by: &HashMap<[i32; 3], [f32; 2]>) -> Model {
    let mut model = model.clone();
    for p in model.meshes.iter_mut().flat_map(|m| &mut m.positions) {
        if let Some(by) = by.get(&corner(*p, origin)) {
            *p = add(*p, [by[0], 0.0, by[1]]);
        }
    }
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_roads_edge_comes_out_straight() {
        // green over brown, the line between them swinging by two pixels
        let (w, h) = (16, 12);
        let line = |x: usize| 5 + [0, 1, 2, 1][x / 4 % 4];
        let rgba = (0..w * h)
            .flat_map(|i| if i / w < line(i % w) { [90, 200, 90, 255] } else { [220, 180, 110, 255] })
            .collect();
        let straight = straighten(&Texture { name: "edge".into(), width: w, height: h, rgba }, Across::Rows);
        for y in 0..h {
            let row = &straight.rgba[y * w * 4..(y + 1) * w * 4];
            assert!(row.as_chunks::<4>().0.iter().all(|p| *p == row[..4]), "row {y} is one colour");
        }
    }

    #[test]
    fn a_bent_edge_runs_along_the_tiles() {
        // a strip going south, its middle four units further east than its ends; and a long lean, meant so
        let strip = |x: [f32; 3], long: f32| Mesh {
            positions: (0..3).flat_map(|i| [0.0, 16.0].map(|w| [x[i] + w, 0.0, i as f32 * long])).collect(),
            uvs: (0..3).flat_map(|i| [0.0, 1.0].map(|v| [i as f32, v])).collect(),
            indices: vec![0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4],
            ..Default::default()
        };
        let model = |x, long| Model {
            meshes: vec![strip(x, long)],
            materials: vec![Material { texture: Some(0), clamp: [false, true], ..Default::default() }],
            textures: vec![Texture { name: "edge".into(), width: 1, height: 1, rgba: vec![255; 4] }],
        };
        let run = |m: Model| {
            moved_by(&m, [32.0, 0.0, 0.0], &bends([(&m, [32.0, 0.0, 0.0])].into_iter())).meshes[0]
                .positions
                .clone()
        };
        let straight = run(model([0.0, 4.0, 0.0], 32.0));
        assert!(straight.iter().step_by(2).all(|p| (p[0] - 2.0).abs() < 1e-3), "{straight:?}");
        let turning = model([0.0, 20.0, 40.0], 100.0);
        assert_eq!(run(turning.clone()), turning.meshes[0].positions);
    }

    #[test]
    fn the_road_from_the_door_gets_wider_where_there_is_room() {
        // two strips going north from the door at (0, 0), from 8 to 24 units on each side of its middle
        let strip = |x: f32| Mesh {
            positions: vec![[x, 0.0, 0.0], [x + 16.0, 0.0, 0.0], [x, 0.0, -64.0], [x + 16.0, 0.0, -64.0]],
            uvs: vec![[0.0, 0.0], [0.0, 1.0], [1.0, 0.0], [1.0, 1.0]],
            indices: vec![0, 1, 2, 1, 3, 2],
            ..Default::default()
        };
        let lawn = Mesh {
            positions: vec![[-60.0, 0.0, 0.0], [60.0, 0.0, 0.0], [-60.0, 0.0, -64.0], [60.0, 0.0, -64.0]],
            indices: vec![0, 1, 2, 1, 3, 2],
            material: 1,
            ..Default::default()
        };
        let mut road = Model {
            meshes: vec![strip(-24.0), strip(8.0), lawn],
            materials: vec![
                Material { texture: Some(0), clamp: [false, true], ..Default::default() },
                Material::default(),
            ],
            textures: vec![Texture { name: "edge".into(), width: 1, height: 1, rgba: vec![255; 4] }],
        };
        let door = Doorway { at: [0.0; 3], out: [0.0, -1.0] };
        let run = |m: &Model| moved_by(m, [0.0; 3], &widening([(m, [0.0; 3])].into_iter(), &door));
        // the middles of the edges are 32 apart: 40 from now on
        let wide = run(&road);
        assert_eq!([0, 1].map(|i| wide.meshes[0].positions[i][0]), [-28.0, -12.0]);
        assert_eq!([0, 1].map(|i| wide.meshes[1].positions[i][0]), [12.0, 28.0]);
        // no ground beside it
        let bare = Model { meshes: road.meshes[..2].into(), ..road.clone() };
        assert_eq!(run(&bare).meshes[1].positions, road.meshes[1].positions);
        // a fence just beside it
        let fence = [[26.0, 0.0, -20.0], [26.0, 9.0, -20.0], [26.0, 0.0, -50.0]];
        road.meshes.push(Mesh {
            positions: fence.into(),
            indices: vec![0, 1, 2],
            material: 1,
            ..Default::default()
        });
        assert_eq!(run(&road).meshes[1].positions, road.meshes[1].positions);
    }
}
