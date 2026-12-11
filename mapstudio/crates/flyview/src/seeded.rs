//! A small repeatable random source: the woods' scatter, the hills' heights and the clearings
//! use it, so the same file always gives the same scenery (in Map Studio and in the app).

// Rust note: `struct Rand(u64);` is a tuple struct: one unnamed field, read as `self.0`. A new
// type round a plain number keeps its meaning (a random state, not a count) in the types.
// `pub(crate)` = seen by this crate's other modules, not by the crates that use flyview.
/// A small repeatable random source: the same seed and numbers always give the same values
/// (SplitMix64 over the numbers).
pub(crate) struct Rand(u64);

impl Rand {
    pub(crate) fn new(seed: u32, parts: &[u32]) -> Rand {
        let mut h = mix(u64::from(seed) ^ 0x9E37_79B9_7F4A_7C15);
        for &p in parts {
            h = mix(h ^ u64::from(p));
        }
        Rand(h)
    }

    /// The `k`th value, 0 ≤ v < 1.
    pub(crate) fn unit(&self, k: u32) -> f32 {
        (mix(self.0 ^ u64::from(k).wrapping_mul(0xD1B5_4A32_D192_ED03)) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// SplitMix64's mixing step.
fn mix(mut z: u64) -> u64 {
    z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
