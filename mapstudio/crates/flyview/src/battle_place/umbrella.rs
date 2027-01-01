//! Umbrellas for the watchers who have none in the game: drawn by us over a trainer's own frames
//! when it rains or snows (docs/BATTLE_PLACES.md "The watchers").
//!
//! An umbrella hangs on the hand that holds it: the hand's pixel is known by its place on the
//! trainer's parts sheet, so it is found again in every frame however the arm moves.

use serde::Deserialize;

use super::cel::Cel;
use crate::puppet::Frame;

/// Pixels added round a trainer's frame, for the canopy: at each side, above.
const SIDE: i32 = 30;
const ABOVE: i32 = 30;
/// How far that moves the frame: right, down.
pub(super) const MARGIN: (usize, usize) = (SIDE as usize, ABOVE as usize);

const SHAFT: [u8; 3] = [0xc9, 0xcc, 0xd8];
const SHAFT_SHADE: [u8; 3] = [0x20, 0x22, 0x2e];
const GRIP: [u8; 3] = [0x3a, 0x2a, 0x22];

/// One trainer's umbrella, as a place's file describes it. Pixels, from the body's origin
/// (between the feet) in the animation's first frame; y down.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Umbrella {
    /// The trainer's picture.
    pub(super) trainer: u16,
    /// The pixel of the hand that holds it.
    hand: [i32; 2],
    /// Where the shaft meets the canopy.
    top: [i32; 2],
    /// Half the canopy's width, and how high it rises.
    half: i32,
    rise: i32,
    /// Rows it drops for each pixel to the right.
    tilt: f32,
    /// What the hand holds otherwise (a cane): all that is right of and below this is left out.
    #[serde(default)]
    instead_of: Option<[i32; 2]>,
    /// Outline, dark, middle, light, inside.
    colours: [[u8; 3]; 5],
}

/// An umbrella in its trainer's hand: what must be looked for in each frame.
pub(super) struct Held<'a> {
    umbrella: &'a Umbrella,
    /// The hand's place on the parts sheet.
    hand: [u16; 2],
    /// The part of the sheet to leave out: x, y, x, y (inclusive).
    out: Option<[u16; 4]>,
}

impl Umbrella {
    /// Puts it in the hand seen in `first`, the animation's first frame; `None` when no hand is
    /// there (the picture isn't the one the umbrella was drawn for).
    pub(super) fn held(&self, first: &Frame, origin: [i32; 2]) -> Option<Held<'_>> {
        let at = [origin[0] + self.hand[0], origin[1] + self.hand[1]];
        let inside = at[0] >= 0 && at[1] >= 0 && at[0] < first.width as i32 && at[1] < first.height as i32;
        let hand = first.from_sheet(at[1] as usize * first.width + at[0] as usize).filter(|_| inside)?;
        let out = self.instead_of.and_then(|[x, y]| {
            let right_below = |i: &usize| {
                (i % first.width) as i32 >= origin[0] + x && (i / first.width) as i32 >= origin[1] + y
            };
            let spots = (0..first.index.len()).filter(right_below).filter_map(|i| first.from_sheet(i));
            spots.fold(None, |a: Option<[u16; 4]>, [x, y]| {
                let a = a.unwrap_or([x, y, x, y]);
                Some([a[0].min(x), a[1].min(y), a[2].max(x), a[3].max(y)])
            })
        });
        Some(Held { umbrella: self, hand, out })
    }
}

impl Held<'_> {
    /// Frame `f` in its colours, the umbrella held up in it; `None` when the hand isn't seen in it
    /// (the arm is drawn anew: nothing would hold the umbrella).
    pub(super) fn paint(&self, f: &Frame, colours: &[[u8; 3]; 16]) -> Option<Cel> {
        let u = self.umbrella;
        let hand = f.sheet_xy.iter().position(|xy| *xy == self.hand)?;
        let hand = [(hand % f.width) as i32 + SIDE, (hand / f.width) as i32 + ABOVE];
        let top = [hand[0] + u.top[0] - u.hand[0], hand[1] + u.top[1] - u.hand[1]];
        let mut cel = Cel::new(f.width + 2 * SIDE as usize, f.height + ABOVE as usize);
        self.inside(&mut cel, top);
        cel.line([hand[0] + 1, hand[1]], [top[0] + 1, top[1] - 2], SHAFT_SHADE);
        cel.line(hand, [top[0], top[1] - 2], SHAFT);
        let left_out = |i: usize| {
            let (Some([x0, y0, x1, y1]), Some([x, y])) = (self.out, f.from_sheet(i)) else { return false };
            (x0..=x1).contains(&x) && (y0..=y1).contains(&y)
        };
        for (i, colour) in f.index.iter().enumerate().filter(|(i, c)| **c != 0 && !left_out(*i)) {
            let at = [(i % f.width) as i32 + SIDE, (i / f.width) as i32 + ABOVE];
            cel.put(at, colours[*colour as usize]);
        }
        cel.line([hand[0], hand[1] + 1], [hand[0], hand[1] + 4], GRIP);
        self.canopy(&mut cel, top);
        Some(cel)
    }

    /// How far the canopy's row lies below its middle's, at `x` from there.
    fn drop_at(&self, x: i32) -> i32 {
        (self.umbrella.tilt * x as f32).round() as i32
    }

    /// The far half's inside, seen under the edge.
    fn inside(&self, cel: &mut Cel, [cx, cy]: [i32; 2]) {
        let half = self.umbrella.half;
        for x in 3 - half..half - 2 {
            for y in -1..4 {
                let v = y - self.drop_at(x);
                let (a, b) = (x as f32 / (half - 2) as f32, v as f32 / 4.0);
                if a * a + b * b < 1.0 {
                    cel.put([cx + x, cy + y], self.umbrella.colours[4]);
                }
            }
        }
    }

    /// The dome: panels between four ribs, a scalloped edge, lit from the left, an outline round it.
    fn canopy(&self, cel: &mut Cel, [cx, cy]: [i32; 2]) {
        const RIBS: [f32; 4] = [-0.6, -0.2, 0.2, 0.6];
        let Umbrella { half, rise, colours: [line, dark, middle, light, _], .. } = *self.umbrella;
        let (w, h) = (half as f32, rise as f32);
        let mut dome = Vec::new();
        for y in -rise - 4..8 {
            for x in -half..=half {
                let u = x as f32 / w;
                let row = (y - self.drop_at(x)) as f32;
                let high = -h * (1.0 - u * u).max(0.0).sqrt();
                let scallop = (((u + 1.0) * 2.5).fract() - 0.5).abs() * 2.0;
                let low = 1.6 - 2.6 * (1.0 - scallop * scallop) + (1.0 - u.abs()) * 1.2;
                if row < high || row > low {
                    continue;
                }
                let down = (row - high) / (-high).max(1.0);
                let bent = (0.25 + down * 0.9).clamp(0.0, 1.0).sqrt();
                let on_rib = down > 0.15 && RIBS.iter().any(|r| (u - r * bent).abs() * w < 0.5);
                let shade = u + 0.35 * (down - 0.3);
                let colour = if on_rib || shade > 0.55 {
                    dark
                } else if shade < -0.25 && down < 0.75 {
                    light
                } else {
                    middle
                };
                dome.push(([cx + x, cy + y], colour));
            }
        }
        for ([x, y], _) in &dome {
            for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                cel.put([x + dx, y + dy], line);
            }
        }
        cel.line([cx, cy - rise - 4], [cx, cy - rise - 1], line);
        for (at, colour) in dome {
            cel.put(at, colour);
        }
    }
}
