//! Cutting a mesh's faces with lines across x and z (Sutherland–Hodgman), every corner's picture
//! place, colour and normal carried along the cut: a tree's cell cut out of the game's forest
//! lattice ([`crate::woods::cut_tree`]) and the woods' ground cut into small squares to follow
//! the hills ([`crate::hills`]).

use crate::model::Mesh;

/// One corner with everything a mesh may carry, for cutting.
#[derive(Clone, Copy)]
pub(crate) struct Corner {
    /// Where (world units, or the model's own).
    pub(crate) p: [f32; 3],
    /// Its normal (zeros when the mesh has none).
    pub(crate) n: [f32; 3],
    /// Its place in the picture.
    pub(crate) uv: [f32; 2],
    /// Its colour (white when the mesh has none).
    pub(crate) c: [f32; 4],
}

impl Corner {
    fn lerp(a: Corner, b: Corner, k: f32) -> Corner {
        let l = |x: f32, y: f32| x + (y - x) * k;
        Corner {
            p: [l(a.p[0], b.p[0]), l(a.p[1], b.p[1]), l(a.p[2], b.p[2])],
            n: [l(a.n[0], b.n[0]), l(a.n[1], b.n[1]), l(a.n[2], b.n[2])],
            uv: [l(a.uv[0], b.uv[0]), l(a.uv[1], b.uv[1])],
            c: [l(a.c[0], b.c[0]), l(a.c[1], b.c[1]), l(a.c[2], b.c[2]), l(a.c[3], b.c[3])],
        }
    }
}

/// The mesh's faces cut to the square from `lo` (x, z) to `lo` + `size`: every picture
/// corner and colour carried along the cut (the pictures repeat, so a piece of a big quad is that
/// piece of the picture). A game quad (two triangles side by side in one plane, [`faces`]) is cut
/// as one polygon, so a layer's piece of a cell comes out as its rectangle: 4 corners, 2
/// triangles (cut triangle by triangle it was 5 or more).
pub(crate) fn clip_mesh(mesh: &Mesh, lo: [f32; 2], size: f32) -> Mesh {
    let mut out = Mesh { material: mesh.material, ..Default::default() };
    for face in faces(mesh) {
        if let Some(poly) = cut_poly(face, lo, size) {
            push_poly(&mut out, &poly);
        }
    }
    keep_lists(&mut out, mesh);
    out
}

/// The part of a polygon inside the square from `lo` (x, z) to `lo` + `size`, tidied; `None`
/// when nothing (or only a sliver) is left.
pub(crate) fn cut_poly(mut poly: Vec<Corner>, lo: [f32; 2], size: f32) -> Option<Vec<Corner>> {
    let hi = [lo[0] + size, lo[1] + size];
    // Sutherland–Hodgman: keep the side of each of the square's four edges that is inside
    for (axis, edge, keep_above) in [(0, lo[0], true), (0, hi[0], false), (2, lo[1], true), (2, hi[1], false)]
    {
        poly = clip_poly(&poly, axis, edge, keep_above);
        if poly.is_empty() {
            return None;
        }
    }
    let poly = tidy(poly);
    (poly.len() >= 3 && area(&poly) >= 0.01).then_some(poly)
}

/// The mesh's faces cut to the box from `lo` to `hi` (a piece of a map's model on its own: the
/// dressing room's furniture, [`crate::dressing`]).
pub(crate) fn clip_box(mesh: &Mesh, lo: [f32; 3], hi: [f32; 3]) -> Mesh {
    let mut out = Mesh { material: mesh.material, ..Default::default() };
    for mut poly in faces(mesh) {
        for axis in 0..3 {
            poly = clip_poly(&poly, axis, lo[axis], true);
            poly = clip_poly(&poly, axis, hi[axis], false);
        }
        let poly = tidy(poly);
        if poly.len() >= 3 && area(&poly) >= 0.01 {
            push_poly(&mut out, &poly);
        }
    }
    keep_lists(&mut out, mesh);
    out
}

/// A (flat, convex) polygon added to `out` as a fan of triangles, every list filled.
pub(crate) fn push_poly(out: &mut Mesh, poly: &[Corner]) {
    let base = out.positions.len() as u32;
    for c in poly {
        out.positions.push(c.p);
        out.normals.push(c.n);
        out.uvs.push(c.uv);
        out.colors.push(c.c);
    }
    for k in 1..poly.len() as u32 - 1 {
        out.indices.extend([base, base + k, base + k + 1]);
    }
}

/// `out` keeps only the lists `like` had (normals, pictures' corners, colours).
pub(crate) fn keep_lists(out: &mut Mesh, like: &Mesh) {
    if like.normals.is_empty() {
        out.normals.clear();
    }
    if like.uvs.is_empty() {
        out.uvs.clear();
    }
    if like.colors.is_empty() {
        out.colors.clear();
    }
}

/// A mesh's faces as polygons: each triangle, or two triangles in a row that share an edge
/// and lie in one plane (how the game's quads come out of `mapmodel`) as their quad.
pub(crate) fn faces(mesh: &Mesh) -> Vec<Vec<Corner>> {
    let corner = |i: u32| {
        let i = i as usize;
        Corner {
            p: mesh.positions.get(i).copied().unwrap_or_default(),
            n: mesh.normals.get(i).copied().unwrap_or_default(),
            uv: mesh.uvs.get(i).copied().unwrap_or_default(),
            c: mesh.colors.get(i).copied().unwrap_or([1.0; 4]),
        }
    };
    let tris: Vec<[Corner; 3]> = mesh.indices.as_chunks::<3>().0.iter().map(|t| t.map(corner)).collect();
    let mut out = Vec::new();
    let mut k = 0;
    while k < tris.len() {
        if let Some(quad) = tris.get(k + 1).and_then(|b| quad_of(&tris[k], b)) {
            out.push(quad);
            k += 2;
        } else {
            out.push(tris[k].to_vec());
            k += 1;
        }
    }
    out
}

/// Two triangles sharing an edge, in one plane, as one quad (`a`'s corners with `b`'s other
/// corner put between the shared two); `None` otherwise.
fn quad_of(a: &[Corner; 3], b: &[Corner; 3]) -> Option<Vec<Corner>> {
    let in_b = |c: &Corner| b.iter().any(|x| same(x.p, c.p));
    let other = b.iter().find(|x| !a.iter().any(|y| same(x.p, y.p)))?;
    if a.iter().filter(|c| in_b(c)).count() != 2 {
        return None;
    }
    let normal = |t: &[Corner; 3]| {
        crate::vec3::norm(crate::vec3::cross(
            crate::vec3::sub(t[1].p, t[0].p),
            crate::vec3::sub(t[2].p, t[0].p),
        ))
    };
    if crate::vec3::dot(normal(a), normal(b)).abs() < 0.999 {
        return None;
    }
    let k = (0..3).find(|&k| in_b(&a[k]) && in_b(&a[(k + 1) % 3]))?;
    let mut quad = a[..=k].to_vec();
    quad.push(*other);
    quad.extend_from_slice(&a[k + 1..]);
    Some(quad)
}

/// A cut polygon without repeated corners (a corner on the cell's edge comes out twice) or
/// corners in the middle of a straight side.
fn tidy(mut poly: Vec<Corner>) -> Vec<Corner> {
    poly.dedup_by(|a, b| same(a.p, b.p));
    while poly.len() > 1 && same(poly[0].p, poly[poly.len() - 1].p) {
        poly.pop();
    }
    let mut k = 0;
    while poly.len() > 3 && k < poly.len() {
        let n = poly.len();
        let (prev, here, next) = (poly[(k + n - 1) % n].p, poly[k].p, poly[(k + 1) % n].p);
        let c = crate::vec3::cross(crate::vec3::sub(here, prev), crate::vec3::sub(next, here));
        if crate::vec3::dot(c, c) < 1e-4 {
            poly.remove(k);
        } else {
            k += 1;
        }
    }
    poly
}

/// Two corners at one place.
fn same(a: [f32; 3], b: [f32; 3]) -> bool {
    let d = crate::vec3::sub(a, b);
    crate::vec3::dot(d, d) < 1e-6
}

/// The polygon's part on one side of the line `p[axis] = edge` (at or above it when
/// `keep_above`).
fn clip_poly(poly: &[Corner], axis: usize, edge: f32, keep_above: bool) -> Vec<Corner> {
    let inside = |c: &Corner| if keep_above { c.p[axis] >= edge } else { c.p[axis] <= edge };
    let mut out = Vec::with_capacity(poly.len() + 2);
    for (k, &cur) in poly.iter().enumerate() {
        let prev = poly[(k + poly.len() - 1) % poly.len()];
        let (a, b) = (inside(&prev), inside(&cur));
        if a != b {
            let k = (edge - prev.p[axis]) / (cur.p[axis] - prev.p[axis]);
            out.push(Corner::lerp(prev, cur, k));
        }
        if b {
            out.push(cur);
        }
    }
    out
}

/// A polygon's area (any facing).
fn area(poly: &[Corner]) -> f32 {
    let mut s = [0.0f32; 3];
    for k in 1..poly.len() - 1 {
        let c = crate::vec3::cross(
            crate::vec3::sub(poly[k].p, poly[0].p),
            crate::vec3::sub(poly[k + 1].p, poly[0].p),
        );
        s = crate::vec3::add(s, c);
    }
    crate::vec3::dot(s, s).sqrt() * 0.5
}
