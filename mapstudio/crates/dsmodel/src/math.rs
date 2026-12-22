//! A little vector and matrix maths for placing parts (node transforms, Blockbench rotations).

/// A 4 × 4 matrix, `m[row][col]`, acting on column vectors (`p' = M p`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4(pub [[f32; 4]; 4]);

impl Mat4 {
    pub const IDENTITY: Mat4 =
        Mat4([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);

    /// `self × o` (apply `o` first, then `self`).
    pub fn mul(&self, o: &Mat4) -> Mat4 {
        let mut r = [[0.0; 4]; 4];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = (0..4).map(|k| self.0[i][k] * o.0[k][j]).sum();
            }
        }
        Mat4(r)
    }

    pub fn translate(t: [f32; 3]) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[0][3] = t[0];
        m.0[1][3] = t[1];
        m.0[2][3] = t[2];
        m
    }

    pub fn scale(s: [f32; 3]) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[0][0] = s[0];
        m.0[1][1] = s[1];
        m.0[2][2] = s[2];
        m
    }

    /// A rotation by a unit quaternion (x, y, z, w), as glTF stores them.
    pub fn quat(q: [f32; 4]) -> Mat4 {
        let [x, y, z, w] = q;
        Mat4([
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w), 0.0],
            [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w), 0.0],
            [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y), 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ])
    }

    /// A rotation of `deg` degrees round axis 0 (x), 1 (y) or 2 (z), right-handed.
    pub fn axis(axis: usize, deg: f32) -> Mat4 {
        let (s, c) = deg.to_radians().sin_cos();
        let mut m = Mat4::IDENTITY;
        let (a, b) = match axis {
            0 => (1, 2),
            1 => (2, 0),
            _ => (0, 1),
        };
        m.0[a][a] = c;
        m.0[a][b] = -s;
        m.0[b][a] = s;
        m.0[b][b] = c;
        m
    }

    /// Blockbench's (three.js's) Euler rotation in degrees, order "ZYX": x first, then y, then z.
    pub fn euler_zyx(deg: [f32; 3]) -> Mat4 {
        Mat4::axis(2, deg[2]).mul(&Mat4::axis(1, deg[1])).mul(&Mat4::axis(0, deg[0]))
    }

    /// three.js's Euler rotation in degrees, order "XYZ" (its default): z first, then y, then x.
    /// Blockbench turns mesh elements this way (cubes and groups: [`Mat4::euler_zyx`]).
    pub fn euler_xyz(deg: [f32; 3]) -> Mat4 {
        Mat4::axis(0, deg[0]).mul(&Mat4::axis(1, deg[1])).mul(&Mat4::axis(2, deg[2]))
    }

    /// A rotation of `deg` round `pivot`.
    pub fn about(pivot: [f32; 3], rot: &Mat4) -> Mat4 {
        Mat4::translate(pivot).mul(rot).mul(&Mat4::translate([-pivot[0], -pivot[1], -pivot[2]]))
    }

    /// glTF's column-major list of 16 numbers.
    pub fn from_cols(v: &[f32]) -> Mat4 {
        let mut m = [[0.0; 4]; 4];
        for (c, col) in v.chunks(4).take(4).enumerate() {
            for (r, x) in col.iter().enumerate() {
                m[r][c] = *x;
            }
        }
        Mat4(m)
    }

    pub fn point(&self, p: [f32; 3]) -> [f32; 3] {
        let m = &self.0;
        [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
    }

    /// The 3 × 3 part's determinant (negative = the transform mirrors, so windings turn round).
    pub fn det3(&self) -> f32 {
        let m = &self.0;
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    }

    /// The inverse of a transform made of turns, moves and scales (its bottom row 0, 0, 0, 1):
    /// the 3 × 3 part's inverse (its cofactors over its determinant), then the move undone.
    /// A flat transform (a scale of 0: a bone shrunk out of sight) has none: `None`.
    pub fn inverse_affine(&self) -> Option<Mat4> {
        let det = self.det3();
        if det.abs() < 1e-12 {
            return None;
        }
        let m = &self.0;
        let c = |r0: usize, r1: usize, c0: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
        // the adjugate (the cofactors' transpose), row by row
        let adj = [
            [c(1, 2, 1, 2), -c(0, 2, 1, 2), c(0, 1, 1, 2)],
            [-c(1, 2, 0, 2), c(0, 2, 0, 2), -c(0, 1, 0, 2)],
            [c(1, 2, 0, 1), -c(0, 2, 0, 1), c(0, 1, 0, 1)],
        ];
        let mut r = Mat4::IDENTITY;
        for (row, adj_row) in r.0.iter_mut().zip(&adj) {
            for (x, a) in row.iter_mut().zip(adj_row) {
                *x = a / det;
            }
        }
        // (p = A⁻¹ (p' − t): the move is undone after the turn, A⁻¹ t)
        let moved = r.point([m[0][3], m[1][3], m[2][3]]);
        for (row, back) in r.0.iter_mut().zip(moved) {
            row[3] = -back;
        }
        Some(r)
    }

    /// OpenGL's column-major list of 16 numbers (the inverse of [`Mat4::from_cols`]).
    pub fn to_cols(&self) -> [f32; 16] {
        let mut out = [0.0; 16];
        for (c, col) in out.chunks_mut(4).enumerate() {
            for (r, x) in col.iter_mut().enumerate() {
                *x = self.0[r][c];
            }
        }
        out
    }

    /// The matrix that moves normals as this transform moves points: the inverse transpose of
    /// its 3 × 3 part up to a positive size, i.e. its cofactor matrix, turned round when the
    /// transform mirrors (a negative determinant: the cofactors alone would point every normal
    /// inward). Defined even for a flat transform (a bone shrunk to nothing). Row by row.
    pub fn normal_matrix(&self) -> [[f32; 3]; 3] {
        let m = &self.0;
        let c = |r0: usize, r1: usize, c0: usize, c1: usize| m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
        let k = if self.det3() < 0.0 { -1.0 } else { 1.0 };
        [
            [c(1, 2, 1, 2), -c(1, 2, 0, 2), c(1, 2, 0, 1)],
            [-c(0, 2, 1, 2), c(0, 2, 0, 2), -c(0, 2, 0, 1)],
            [c(0, 1, 1, 2), -c(0, 1, 0, 2), c(0, 1, 0, 1)],
        ]
        .map(|row| row.map(|x| x * k))
    }

    /// A normal moved by this transform ([`Mat4::normal_matrix`]), normalised.
    pub fn normal(&self, n: [f32; 3]) -> [f32; 3] {
        let nm = self.normal_matrix();
        normalize(nm.map(|row| row[0] * n[0] + row[1] * n[1] + row[2] * n[2]))
    }
}

pub fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l < 1e-12 {
        [0.0, 1.0, 0.0]
    } else {
        [a[0] / l, a[1] / l, a[2] / l]
    }
}

/// A polygon's facing (Newell's method: works for triangles and slightly bent quads).
pub fn poly_normal(pts: &[[f32; 3]]) -> [f32; 3] {
    let mut n = [0.0; 3];
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    normalize(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-4)
    }

    #[test]
    fn rotations() {
        // 90° round y takes +x to −z (right-handed), as three.js does.
        assert!(close(Mat4::axis(1, 90.0).point([1.0, 0.0, 0.0]), [0.0, 0.0, -1.0]));
        assert!(close(Mat4::axis(0, 90.0).point([0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]));
        assert!(close(Mat4::axis(2, 90.0).point([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]));
        // The quaternion for 90° round y matches.
        let h = (0.5f32).sqrt();
        assert!(close(Mat4::quat([0.0, h, 0.0, h]).point([1.0, 0.0, 0.0]), [0.0, 0.0, -1.0]));
        let r = Mat4::about([8.0, 0.0, 8.0], &Mat4::axis(1, 180.0));
        assert!(close(r.point([0.0, 0.0, 0.0]), [16.0, 0.0, 16.0]));
        assert!(close(Mat4::scale([1.0, -1.0, 1.0]).normal([0.0, 1.0, 0.0]), [0.0, -1.0, 0.0]));
        assert!(close(poly_normal(&[[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]]), [0.0, 1.0, 0.0]));
    }

    #[test]
    fn normals_follow_uneven_sizes_and_mirrors() {
        let s = std::f32::consts::FRAC_1_SQRT_2;
        let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5);
        // a 45° slope grown 4 times along x: its normal (1, 4, 0)/√17, not (4, 1, 0)
        let grown = Mat4::scale([4.0, 1.0, 1.0]);
        let k = 17f32.sqrt();
        assert!(close(grown.normal([s, s, 0.0]), [1.0 / k, 4.0 / k, 0.0]));
        // mirrored in x: an outward normal stays outward (a face looking +x now looks -x)
        let mirror = Mat4::scale([-1.0, 1.0, 1.0]);
        assert!(close(mirror.normal([1.0, 0.0, 0.0]), [-1.0, 0.0, 0.0]));
        assert!(close(mirror.normal([0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]));
        // mirrored and grown unevenly: the mirrored slope (-1, 4, 0)/√17
        let both = Mat4::scale([-4.0, 1.0, 1.0]);
        assert!(close(both.normal([s, s, 0.0]), [-1.0 / k, 4.0 / k, 0.0]));
        // a quarter turn turns it as the points
        assert!(close(
            Mat4::axis(1, 90.0).normal([1.0, 0.0, 0.0]),
            Mat4::axis(1, 90.0).point([1.0, 0.0, 0.0])
        ));
    }

    #[test]
    fn inverse_undoes_a_transform() {
        let m = Mat4::translate([3.0, -2.0, 5.0])
            .mul(&Mat4::euler_zyx([20.0, 35.0, -50.0]))
            .mul(&Mat4::scale([2.0, 0.5, 1.5]));
        let back = m.inverse_affine().unwrap();
        let p = [1.0, 2.0, 3.0];
        assert!(close(back.point(m.point(p)), p));
        assert!(Mat4::scale([1.0, 0.0, 1.0]).inverse_affine().is_none());
        let cols = m.to_cols();
        assert_eq!(Mat4::from_cols(&cols), m);
    }
}
