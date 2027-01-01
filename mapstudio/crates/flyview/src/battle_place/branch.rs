//! The branch a Pokémon stands on: a bare one that sticks out of a tree's crown, painted in the
//! colours of the place's trees.

use super::cel::Cel;
use super::trees::Colours;

const WIDTH: usize = 30;
const HEIGHT: usize = 16;
/// The row its flat part starts at, and how far right of its middle somebody stands.
const FLAT: usize = 7;
const STANDS: usize = 1;
/// A pixel of the branch is so many of whoever stands on it.
const SIZE: usize = 2;
const SNOW: [u8; 3] = [0xe6, 0xef, 0xfa];

/// Paints it: it comes out of the tree at the left end and carries a few leaves; `snowy`: snow
/// lies on it.
pub(super) fn paint(colours: &Colours, snowy: bool) -> Cel {
    let mut cel = Cel::new(WIDTH, HEIGHT);
    let [dark, middle, light] = colours.bark;
    let top = |x: i32| match x {
        ..9 => (14.0 - x as f32 * 0.78).round() as i32,
        9..23 => FLAT as i32,
        _ => FLAT as i32 - ((x - 22) as f32 * 0.6).round() as i32,
    };
    for x in 0..28 {
        let y = top(x);
        let thick = if x < 11 { 3 } else { 2 };
        for down in 0..thick {
            let colour = match down {
                0 => light,
                _ if down == thick - 1 => dark,
                _ => middle,
            };
            cel.put([x, y + down], colour);
        }
    }
    // (a twig)
    cel.line([19, 9], [22, 12], dark);
    for (x, y) in [(24, 13), (27, 3), (3, 13)] {
        tuft(&mut cel, colours, [x, y]);
    }
    if snowy {
        for x in (8..26).filter(|x| x % 5 != 0) {
            cel.put([x, top(x) - 1], SNOW);
        }
    }
    cel
}

/// A few leaves, lighter toward the top left.
fn tuft(cel: &mut Cel, colours: &Colours, [cx, cy]: [i32; 2]) {
    for y in -2..=2_i32 {
        for x in -3..=3_i32 {
            let (u, v) = (x as f32 / 3.0, y as f32 / 2.0);
            if u * u + v * v <= 1.0 {
                let tone = (2.6 - y as f32 * 1.1 - x as f32 * 0.4).round().clamp(0.0, 5.0);
                cel.put([cx + x, cy + y], colours.leaf[tone as usize]);
            }
        }
    }
}

/// Everyone's `pictures`, their feet at row `feet`, standing on `branch` (`left`: the branch reaches
/// out to the left); then the column and the row of their feet in these.
pub(super) fn seat(branch: &Cel, pictures: &[Cel], feet: usize, left: bool) -> (Vec<Cel>, [f32; 2]) {
    let (w, h) = (pictures[0].width, pictures[0].height);
    let (branch_w, branch_h) = (branch.width * SIZE, branch.height * SIZE);
    // (room for both: the sitter's middle is a little to the right of the branch's)
    let width = branch_w.max(w) + 2 * STANDS * SIZE;
    let middle = width / 2 + STANDS * SIZE;
    // (the feet hide the branch's upper edge: one stands on it, not behind it)
    let above = (FLAT * SIZE + 1).saturating_sub(feet);
    let branch_top = feet + above - 1 - FLAT * SIZE;
    let height = (above + h).max(branch_top + branch_h);
    let seated = |picture: &Cel| {
        let mut cel = Cel::new(width, height);
        cel.paste(branch, [(width - branch_w) / 2, branch_top], SIZE);
        cel.paste(picture, [middle - w / 2, above], 1);
        cel.cut([0, 0, width, height], left)
    };
    // (`cut` adds a see-through pixel all round)
    let column = if left { width - middle } else { middle } + 1;
    (pictures.iter().map(seated).collect(), [column as f32, (feet + above + 1) as f32])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_stands_on_the_flat_part() {
        let colours = Colours { leaf: [[0, 200, 0]; 6], bark: [[80, 50, 30]; 3] };
        let mut body = Cel::new(32, 32);
        body.line([16, 10], [16, 27], [255, 0, 0]);
        for left in [false, true] {
            let (seated, [column, feet]) = seat(&paint(&colours, true), &[body.clone()], 28, left);
            let at = |x: usize, y: usize| seated[0].rgba[y * seated[0].width + x];
            let (column, feet) = (column as usize - usize::from(left), feet as usize);
            assert_eq!(at(column, feet - 1), [255, 0, 0, 255], "the feet (left: {left})");
            assert_eq!(at(column, feet), [80, 50, 30, 255], "the branch under them (left: {left})");
        }
    }

    #[test]
    fn snow_lies_on_it_only_in_winter() {
        let colours = Colours { leaf: [[0, 200, 0]; 6], bark: [[80, 50, 30]; 3] };
        let white = |snowy| paint(&colours, snowy).rgba.iter().any(|p| p[..3] == SNOW);
        assert!(white(true) && !white(false));
    }
}
