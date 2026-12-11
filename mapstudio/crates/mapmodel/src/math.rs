//! A tiny 4 × 4 matrix, enough for the DS's model matrices (no math library needed).
//!
//! Matrices here act on column vectors: `m * p` transforms point `p`, and `a * b` means "apply
//! `b` first, then `a`" (the usual maths convention; the DS's own hardware uses row vectors, so
//! its matrices are stored transposed: see [`Mat4::from_ds_4x3`]).

/// A 4 × 4 matrix, `m[row][column]`.
///
/// Rust note: `#[derive(...)]` asks the compiler to write some standard trait implementations
/// for us: `Clone`/`Copy` (copy it like a number), `Debug` (print it with `{:?}`), `PartialEq`
/// (compare with `==`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4(pub [[f64; 4]; 4]);

impl Mat4 {
    /// The identity matrix (changes nothing).
    pub const IDENTITY: Mat4 =
        Mat4([[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]);

    /// A scaling by (x, y, z).
    pub fn scale(x: f64, y: f64, z: f64) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[0][0] = x;
        m.0[1][1] = y;
        m.0[2][2] = z;
        m
    }

    /// A move by (x, y, z).
    pub fn translate(x: f64, y: f64, z: f64) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.0[0][3] = x;
        m.0[1][3] = y;
        m.0[2][3] = z;
        m
    }

    /// A 3 × 3 matrix (rotation part) given column by column (`c[i]` = column `i`, which is
    /// how the DS stores them: its row vectors make our columns), as a 4 × 4 one.
    pub fn from_cols3(c: [[f64; 3]; 3]) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        for (col, v) in c.iter().enumerate() {
            for (row, x) in v.iter().enumerate() {
                m.0[row][col] = *x;
            }
        }
        m
    }

    /// A matrix from the DS's 4 × 3 layout (12 numbers: three rows of the 3 × 3 part, then the
    /// translation), which is stored for row vectors, so it is transposed here.
    pub fn from_ds_4x3(v: &[f64; 12]) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        for r in 0..3 {
            for c in 0..3 {
                m.0[c][r] = v[r * 3 + c];
            }
            m.0[r][3] = v[9 + r];
        }
        m
    }

    /// A matrix from the DS's 4 × 4 layout (16 numbers for row vectors), transposed.
    pub fn from_ds_4x4(v: &[f64; 16]) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        for r in 0..4 {
            for c in 0..4 {
                m.0[c][r] = v[r * 4 + c];
            }
        }
        m
    }

    /// `self * p` for a point (moved by the translation).
    pub fn point(&self, p: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        let mut out = [0.0; 3];
        for (r, o) in out.iter_mut().enumerate() {
            *o = m[r][0] * p[0] + m[r][1] * p[1] + m[r][2] * p[2] + m[r][3];
        }
        out
    }

    /// `self * v` for a direction (not moved by the translation).
    pub fn vector(&self, v: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        let mut out = [0.0; 3];
        for (r, o) in out.iter_mut().enumerate() {
            *o = m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2];
        }
        out
    }

    /// Every entry times `k`.
    pub fn times(&self, k: f64) -> Mat4 {
        let mut m = *self;
        for row in &mut m.0 {
            for x in row {
                *x *= k;
            }
        }
        m
    }

    /// Entry-by-entry sum.
    pub fn plus(&self, o: &Mat4) -> Mat4 {
        let mut m = *self;
        for r in 0..4 {
            for c in 0..4 {
                m.0[r][c] += o.0[r][c];
            }
        }
        m
    }
}

// Rust note: implementing the `Mul` trait lets us write `a * b` for our own type.
impl std::ops::Mul for Mat4 {
    type Output = Mat4;
    fn mul(self, o: Mat4) -> Mat4 {
        let mut m = [[0.0; 4]; 4];
        for (r, row) in m.iter_mut().enumerate() {
            for (c, x) in row.iter_mut().enumerate() {
                *x = (0..4).map(|k| self.0[r][k] * o.0[k][c]).sum();
            }
        }
        Mat4(m)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order() {
        // Scale first, then move: (1, 0, 0) → (2, 0, 0) → (12, 0, 0).
        let m = Mat4::translate(10.0, 0.0, 0.0) * Mat4::scale(2.0, 2.0, 2.0);
        assert_eq!(m.point([1.0, 0.0, 0.0]), [12.0, 0.0, 0.0]);
        assert_eq!(m.vector([1.0, 0.0, 0.0]), [2.0, 0.0, 0.0]);
    }
}
