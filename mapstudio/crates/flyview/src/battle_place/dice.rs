//! Dice that always fall the same way for the same start (Lehmer's generator): what a place paints
//! or lets happen "at random" is the same on every machine, now and later.

#[derive(Clone)]
pub(super) struct Dice(u64);

impl Dice {
    const MODULUS: u64 = 2_147_483_647;

    /// Dice for one start (another start, other falls).
    pub(super) fn new(start: u64) -> Dice {
        Dice((start % Self::MODULUS).max(1))
    }

    /// 0 to 1.
    pub(super) fn roll(&mut self) -> f64 {
        self.0 = self.0 * 16_807 % Self::MODULUS;
        self.0 as f64 / Self::MODULUS as f64
    }
}
