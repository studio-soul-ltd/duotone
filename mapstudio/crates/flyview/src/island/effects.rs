//! What the app marks on the island's Pokémon (docs/POCKET_DIMENSION.md "Built: the island's
//! selection outline, poof and labels (piece 4b-3a, renderer)"):
//! - **faded**: on its way to or from the party, drawn see-through ([`super::FADED`]);
//! - **selected**: the card's Pokémon or the controller's focus, with a flashing white outline
//!   round its own shape ([`outline_of`]);
//! - **swap**: the island Pokémon a carried party Pokémon would swap with, the same outline in
//!   Duotone's blue ([`DUO_BLUE`]: blue means "these two swap", piece 4b-4); over a selection;
//! - **the ground marker**: where the controller would put a carried Pokémon down, a ring on the
//!   ground in Duotone's blue, breathing with the outline's pulse ([`Effects::set_marker`]);
//! - **a poof**: a Pokémon landing on the island: puffs in white and Duotone's blue and pink
//!   spread out and fade, a quick white ring on the ground, and the Pokémon pops in with a small
//!   bounce ([`Effects::poof`]).
//!
//! **The outline is a picture, made once per Pokémon picture**: the sprite's drawn texels grown
//! outward (a distance field over its alpha, [`outline_of`]), white, a solid line with a soft
//! glow past it, and see-through over the sprite itself. It is drawn as one more card just
//! before its Pokémon's, on the same corners widened by the outline's margin, so it follows the
//! card's breathing, sway, hop and pop exactly. The flash is the card's tint (brightness and
//! alpha, [`pulse`]): nothing changes on the GPU but one card's corners and colour, and the
//! object shader stays the one shared with melonDS. Its alpha stays under 1, so it is drawn in
//! the translucent pass, after the Pokémon's own opaque texels: they cover its inside.
//!
//! **A poof starts at the next frame, or not at all**: an asked poof starts at the next
//! [`Effects::advance`] if its member is on the island and not faded, and is dropped otherwise.
//! Waiting for the Pokémon to land (the store's answer, the island built again with it at its new
//! place) is the app's: it asks once the island it draws has the Pokémon where it went (review
//! S2: one owner of the wait).

use super::place::{hash01, picture};
use super::Placed;
use crate::model::{CardShape, PictureMesh, Texture};
use crate::vec3::{add, cross, mul, sub, V3};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

/// Duotone's blue (the emulator's `PanelStyle::Duo` Blue, 110, 168, 255), as 0–1.
pub const DUO_BLUE: [f32; 3] = [110.0 / 255.0, 168.0 / 255.0, 1.0];
/// Duotone's pink (`PanelStyle::Duo` Pink, 255, 122, 168), as 0–1.
pub const DUO_PINK: [f32; 3] = [1.0, 122.0 / 255.0, 168.0 / 255.0];

/// The outline's flash: one bright-dim-bright cycle every this many seconds.
pub const PULSE_SECS: f32 = 0.7;
/// The outline picture's texels per sprite texel (2: its line is smooth, not blocky).
pub const OUTLINE_SUB: usize = 2;
/// The solid line's width, sprite texels.
pub const OUTLINE_LINE: f32 = 1.5;
/// How far the glow reaches past the line, sprite texels.
pub const OUTLINE_GLOW: f32 = 3.0;
/// The glow's alpha next to the line (it fades to nothing at its reach).
pub const OUTLINE_GLOW_ALPHA: f32 = 0.6;
/// The outline picture's margin round the sprite, sprite texels (the line and the glow).
pub const OUTLINE_PAD: usize = 4;

/// The ground marker, world units from its middle to its rim (about four fifths of a tile)…
pub const MARKER_RADIUS: f32 = 13.0;
/// …and never smaller on screen than this share of the camera's zoom (half the view's height,
/// world units): zoomed out, the ring stays easy to find.
pub const MARKER_SCREEN: f32 = 0.08;

/// A poof lasts this long (the puffs spread and fade), seconds.
pub const POOF_SECS: f32 = 0.5;
/// How many puffs.
pub const PUFFS: usize = 11;
/// The ring on the ground: this quick, seconds.
pub const RING_SECS: f32 = 0.25;
/// The pop: the Pokémon grows from [`POP_FROM`] of its size past it to [`POP_PEAK`]…
pub const POP_FROM: f32 = 0.6;
/// …(the overshoot)…
pub const POP_PEAK: f32 = 1.06;
/// …reached this far into the pop, then settles at 1…
pub const POP_PEAK_AT: f32 = 0.55;
/// …by this many seconds.
pub const POP_SECS: f32 = 0.4;

/// A puff: a soft round white blot (tinted per puff), solid in the middle, fading to its rim.
static PUFF: LazyLock<Arc<Texture>> = LazyLock::new(|| {
    Arc::new(picture("puff", 32, 32, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / 16.0 - 1.0, (y as f32 + 0.5) / 16.0 - 1.0);
        let d = (u * u + v * v).sqrt();
        let k = ((1.0 - d) / 0.55).clamp(0.0, 1.0);
        [255, 255, 255, (255.0 * k * k * (3.0 - 2.0 * k)).round() as u8]
    }))
});

/// The ring: a soft white circle line (laid on the ground).
static RING: LazyLock<Arc<Texture>> = LazyLock::new(|| {
    Arc::new(picture("ring", 64, 64, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / 32.0 - 1.0, (y as f32 + 0.5) / 32.0 - 1.0);
        let off = ((u * u + v * v).sqrt() - 0.84).abs();
        let k = (1.0 - off / 0.12).clamp(0.0, 1.0);
        [255, 255, 255, (255.0 * k * k * (3.0 - 2.0 * k)).round() as u8]
    }))
});

/// The ground marker: a bold rim round a faint filled disc (a target on the ground; the poof's
/// thin ring is a flash, too light to find at rest).
static MARKER: LazyLock<Arc<Texture>> = LazyLock::new(|| {
    Arc::new(picture("marker", 64, 64, |x, y| {
        let (u, v) = ((x as f32 + 0.5) / 32.0 - 1.0, (y as f32 + 0.5) / 32.0 - 1.0);
        let d = (u * u + v * v).sqrt();
        let rim = (1.0 - ((d - 0.8).abs() - 0.08).max(0.0) / 0.08).clamp(0.0, 1.0);
        let disc = if d < 0.8 { 0.3 } else { 0.0 };
        let a = rim.max(disc);
        [255, 255, 255, (255.0 * a).round() as u8]
    }))
});

/// A poof playing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Poof {
    /// The member it is for.
    pub id: u32,
    /// When it started (seconds, the frame clock).
    pub start: f32,
    /// Where (the member's feet) and in which place.
    foot: V3,
    place: usize,
    /// The member's card width (world units): the puffs spread round it.
    width: f32,
}

/// The marks on the island's Pokémon (module notes).
#[derive(Default)]
pub struct Effects {
    faded: HashSet<u32>,
    selected: HashSet<u32>,
    swap: HashSet<u32>,
    /// The ground marker: its place and its point on the ground (world units).
    marker: Option<(usize, V3)>,
    /// Each selected Pokémon's outline picture, by its own picture's `Arc` address (as the card
    /// layer knows pictures: the island's residents hold those `Arc`s for its whole life, so an
    /// address is never reused while kept here). Made when first selected, then kept.
    outlines: HashMap<usize, Arc<Texture>>,
    /// The poofs asked since the last [`Effects::advance`].
    asked: Vec<u32>,
    playing: Vec<Poof>,
}

/// The key a picture is known by (its `Arc`'s address).
fn key_of(pic: &Arc<Texture>) -> usize {
    Arc::as_ptr(pic) as usize
}

impl Effects {
    /// The members drawn faded.
    pub fn faded(&self) -> &HashSet<u32> {
        &self.faded
    }

    /// Sets the faded members (ids the island doesn't hold are kept and do nothing).
    pub fn set_faded(&mut self, ids: HashSet<u32>) {
        self.faded = ids;
    }

    /// The selected members.
    pub fn selected(&self) -> &HashSet<u32> {
        &self.selected
    }

    /// Sets the selected members, making the outline picture of each one's picture not made
    /// yet (once per species picture: a fraction of a millisecond each).
    pub fn set_selected(&mut self, ids: HashSet<u32>, residents: &[Placed]) {
        self.make_outlines(&ids, residents);
        self.selected = ids;
    }

    /// The members outlined in blue (a swap's other half).
    pub fn swap(&self) -> &HashSet<u32> {
        &self.swap
    }

    /// Sets the members outlined in blue, making their outline pictures as
    /// [`Effects::set_selected`] does.
    pub fn set_swap(&mut self, ids: HashSet<u32>, residents: &[Placed]) {
        self.make_outlines(&ids, residents);
        self.swap = ids;
    }

    fn make_outlines(&mut self, ids: &HashSet<u32>, residents: &[Placed]) {
        for r in residents.iter().filter(|r| ids.contains(&r.id)) {
            self.outlines.entry(key_of(&r.pic)).or_insert_with(|| Arc::new(outline_of(&r.pic)));
        }
    }

    /// The ground marker: its place and its point (world units), if shown.
    pub fn marker(&self) -> Option<(usize, V3)> {
        self.marker
    }

    /// Shows the ground marker at `at` (world units, on the ground) of place `place`, or hides it.
    pub fn set_marker(&mut self, marker: Option<(usize, V3)>) {
        self.marker = marker;
    }

    /// Asks for a poof on member `id`: it starts at the next [`Effects::advance`] if the member
    /// is on the island and not faded, else it is dropped (module notes). Asked again while it
    /// plays: it plays again from the start.
    pub fn poof(&mut self, id: u32) {
        if !self.asked.contains(&id) {
            self.asked.push(id);
        }
    }

    /// Moves the poofs on to `t` (the frame clock): starts the asked ones whose member is there
    /// (the others are dropped), ends those played out. A clock that went back (an app's timer
    /// started again) ends what is playing.
    pub fn advance(&mut self, t: f32, residents: &[Placed]) {
        self.playing.retain(|p| (0.0..POOF_SECS.max(POP_SECS)).contains(&(t - p.start)));
        // Rust note: `drain(..)` empties the list, handing each entry over as it goes.
        for id in self.asked.drain(..) {
            let Some(r) = residents.iter().find(|r| r.id == id && !self.faded.contains(&r.id)) else {
                continue;
            };
            self.playing.retain(|p| p.id != id);
            let width = r.pic.width as f32 * super::POKEMON_SCALE;
            self.playing.push(Poof { id, start: t, foot: r.foot, place: r.place, width });
        }
    }

    /// The poofs playing (as of the last [`Effects::advance`]).
    pub fn playing(&self) -> &[Poof] {
        &self.playing
    }

    /// Member `id`'s size at `t` (1 unless it is popping in: [`pop_scale`]).
    pub fn scale(&self, id: u32, t: f32) -> f32 {
        self.playing.iter().find(|p| p.id == id).map_or(1.0, |p| pop_scale(t - p.start))
    }

    /// The outline card for resident `r`, whose card has corners `c` (bottom-left, bottom-right,
    /// top-right, top-left) facing along `normal`, at `t`; `None` unless it is selected (white)
    /// or a swap's other half (blue).
    pub fn outline_card(&self, r: &Placed, c: &[V3; 4], normal: [f32; 3], t: f32) -> Option<PictureMesh> {
        let rgb = if self.swap.contains(&r.id) {
            DUO_BLUE
        } else if self.selected.contains(&r.id) {
            [1.0; 3]
        } else {
            return None;
        };
        let pic = self.outlines.get(&key_of(&r.pic))?;
        // the card widened by the outline's margin: the same bilinear map, past 0..1
        let (pu, pv) = (OUTLINE_PAD as f32 / r.pic.width as f32, OUTLINE_PAD as f32 / r.pic.height as f32);
        let (along, up) = (sub(c[1], c[0]), sub(c[3], c[0]));
        // (zero for a parallelogram: a swayed card is one)
        let twist = sub(sub(c[2], c[1]), up);
        let at = |u: f32, v: f32| add(add(c[0], add(mul(along, u), mul(up, v))), mul(twist, u * v));
        let corners = [at(-pu, -pv), at(1.0 + pu, -pv), at(1.0 + pu, 1.0 + pv), at(-pu, 1.0 + pv)];
        let (g, a) = pulse(t);
        Some(PictureMesh {
            pic: pic.clone(),
            shape: CardShape::Upright { corners, normal, color: [rgb[0] * g, rgb[1] * g, rgb[2] * g, a] },
        })
    }

    /// The ground marker's card (if it is set and its place shown) at `t`, as big as
    /// [`MARKER_RADIUS`] or, zoomed out, [`MARKER_SCREEN`] of the camera's `zoom`, into `out`.
    pub fn marker_cards(&self, t: f32, zoom: f32, shown: &[bool], out: &mut Vec<PictureMesh>) {
        let Some((place, [x, y, z])) = self.marker else { return };
        if !shown.get(place).copied().unwrap_or(false) {
            return;
        }
        let (g, a) = pulse(t);
        let (r, y) = (MARKER_RADIUS.max(zoom * MARKER_SCREEN), y + 0.4);
        let corners = [[x - r, y, z + r], [x + r, y, z + r], [x + r, y, z - r], [x - r, y, z - r]];
        out.push(PictureMesh {
            pic: MARKER.clone(),
            shape: CardShape::Upright {
                corners,
                normal: [0.0, 1.0, 0.0],
                color: [DUO_BLUE[0] * g, DUO_BLUE[1] * g, DUO_BLUE[2] * g, a],
            },
        });
    }

    /// The puffs and the ring of every poof playing in a shown place at `t`, seen with the
    /// camera's `right` and `up` (the puffs face the screen), into `out`.
    pub fn poof_cards(&self, t: f32, shown: &[bool], right: V3, up: V3, out: &mut Vec<PictureMesh>) {
        for p in self.playing.iter().filter(|p| shown.get(p.place).copied().unwrap_or(false)) {
            let age = t - p.start;
            if age < RING_SECS {
                out.push(ring_card(p, age / RING_SECS));
            }
            if age < POOF_SECS {
                for k in 0..PUFFS {
                    out.push(puff_card(p, k, age / POOF_SECS, right, up));
                }
            }
        }
    }
}

/// The outline's tint at `t`: (grey level, alpha), from dim to full brightness and back every
/// [`PULSE_SECS`]. Never far from white even when dim (it must read on the light grass), and the
/// alpha stays under the opaque pass's cut (30.5 / 31).
pub fn pulse(t: f32) -> (f32, f32) {
    let k = 0.5 + 0.5 * (t * std::f32::consts::TAU / PULSE_SECS).cos();
    (0.75 + 0.25 * k, 0.8 + 0.17 * k)
}

/// The pop's size `age` seconds in: from [`POP_FROM`] up to [`POP_PEAK`] (easing out), then
/// settling at 1 by [`POP_SECS`].
pub fn pop_scale(age: f32) -> f32 {
    let p = (age / POP_SECS).clamp(0.0, 1.0);
    if p < POP_PEAK_AT {
        let k = (p / POP_PEAK_AT * std::f32::consts::FRAC_PI_2).sin();
        POP_FROM + (POP_PEAK - POP_FROM) * k
    } else {
        let k = (p - POP_PEAK_AT) / (1.0 - POP_PEAK_AT);
        POP_PEAK + (1.0 - POP_PEAK) * k * k * (3.0 - 2.0 * k)
    }
}

/// Puff `k` of poof `p`, `f` (0–1) through it: thrown out round the feet on its own heading,
/// easing out, drifting up, growing, fading. Colours in turn: white, blue, pink.
fn puff_card(p: &Poof, k: usize, f: f32, right: V3, up: V3) -> PictureMesh {
    let h = |salt: u32| hash01(p.id.wrapping_mul(31).wrapping_add(k as u32), salt);
    let heading = (k as f32 + (h(41) - 0.5) * 0.6) / PUFFS as f32 * std::f32::consts::TAU;
    let reach = p.width * 0.5 + 6.0 + 8.0 * h(42);
    let out = 3.0 + reach * (1.0 - (1.0 - f) * (1.0 - f));
    let centre = add(p.foot, [heading.cos() * out, 3.0 + 9.0 * h(43) + 8.0 * f, heading.sin() * out]);
    let r = (4.5 + 3.0 * h(44)) * (0.8 + 0.6 * f);
    let rgb = [[1.0; 3], DUO_BLUE, DUO_PINK][k % 3];
    let alpha = 0.95 * (1.0 - f).powf(1.2);
    let (rx, uy) = (mul(right, r), mul(up, r));
    let corners = [
        add(centre, add(mul(rx, -1.0), mul(uy, -1.0))),
        add(centre, add(rx, mul(uy, -1.0))),
        add(centre, add(rx, uy)),
        add(centre, add(mul(rx, -1.0), uy)),
    ];
    // toward the eye (right × up)
    let normal = cross(right, up);
    PictureMesh {
        pic: PUFF.clone(),
        shape: CardShape::Upright { corners, normal, color: [rgb[0], rgb[1], rgb[2], alpha] },
    }
}

/// Poof `p`'s ring, `f` (0–1) through it: a white circle on the ground round the feet, opening
/// out and fading.
fn ring_card(p: &Poof, f: f32) -> PictureMesh {
    let r = 4.0 + (p.width * 0.5 + 10.0) * (1.0 - (1.0 - f) * (1.0 - f));
    let [x, _, z] = p.foot;
    let y = p.foot[1] + 0.4;
    let corners = [[x - r, y, z + r], [x + r, y, z + r], [x + r, y, z - r], [x - r, y, z - r]];
    PictureMesh {
        pic: RING.clone(),
        shape: CardShape::Upright {
            corners,
            normal: [0.0, 1.0, 0.0],
            color: [1.0, 1.0, 1.0, 0.85 * (1.0 - f)],
        },
    }
}

/// The outline picture of `pic` (module notes): [`OUTLINE_SUB`] texels per sprite texel, a
/// margin of [`OUTLINE_PAD`] sprite texels round it; white, see-through over the sprite's drawn
/// texels, a solid line [`OUTLINE_LINE`] wide round them, then a glow fading out over
/// [`OUTLINE_GLOW`].
///
/// The distance from each texel to the nearest drawn one is a chamfer distance (two sweeps over
/// the grid, steps of 1 and √2: within a few per cent of the true distance, plenty for a glow).
pub fn outline_of(pic: &Texture) -> Texture {
    let s = OUTLINE_SUB;
    let (w, h) = ((pic.width + 2 * OUTLINE_PAD) * s, (pic.height + 2 * OUTLINE_PAD) * s);
    let drawn = |x: usize, y: usize| -> bool {
        // the sprite texel under outline texel (x, y), if inside the sprite
        let (sx, sy) = ((x / s).wrapping_sub(OUTLINE_PAD), (y / s).wrapping_sub(OUTLINE_PAD));
        sx < pic.width && sy < pic.height && pic.rgba[(sy * pic.width + sx) * 4 + 3] > 0
    };
    let far = (w + h) as f32;
    let mut d: Vec<f32> = (0..w * h).map(|i| if drawn(i % w, i / w) { 0.0 } else { far }).collect();
    let diag = std::f32::consts::SQRT_2;
    // forward: from the top-left; backward: from the bottom-right
    for y in 0..h {
        for x in 0..w {
            let mut v = d[y * w + x];
            if x > 0 {
                v = v.min(d[y * w + x - 1] + 1.0);
            }
            if y > 0 {
                v = v.min(d[(y - 1) * w + x] + 1.0);
                if x > 0 {
                    v = v.min(d[(y - 1) * w + x - 1] + diag);
                }
                if x + 1 < w {
                    v = v.min(d[(y - 1) * w + x + 1] + diag);
                }
            }
            d[y * w + x] = v;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let mut v = d[y * w + x];
            if x + 1 < w {
                v = v.min(d[y * w + x + 1] + 1.0);
            }
            if y + 1 < h {
                v = v.min(d[(y + 1) * w + x] + 1.0);
                if x + 1 < w {
                    v = v.min(d[(y + 1) * w + x + 1] + diag);
                }
                if x > 0 {
                    v = v.min(d[(y + 1) * w + x - 1] + diag);
                }
            }
            d[y * w + x] = v;
        }
    }
    picture("outline", w, h, |x, y| {
        let dist = d[y * w + x];
        if dist == 0.0 {
            return [255, 255, 255, 0];
        }
        // in sprite texels, measured from the drawn texel's edge (half a sub-texel in)
        let e = (dist - 0.5) / s as f32;
        let line = (1.0 - (e - OUTLINE_LINE) * s as f32).clamp(0.0, 1.0);
        let g = (1.0 - (e - OUTLINE_LINE) / OUTLINE_GLOW).clamp(0.0, 1.0);
        let a = line.max(OUTLINE_GLOW_ALPHA * g * g);
        [255, 255, 255, (a * 255.0).round() as u8]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 6 × 6 picture with a 2 × 2 block drawn in its middle.
    fn dot_picture() -> Texture {
        picture(
            "dot",
            6,
            6,
            |x, y| if (2..4).contains(&x) && (2..4).contains(&y) { [9, 9, 9, 255] } else { [0; 4] },
        )
    }

    #[test]
    fn the_outline_follows_the_shape_clear_inside_solid_next_to_it_fading_out() {
        let o = outline_of(&dot_picture());
        let s = OUTLINE_SUB;
        assert_eq!((o.width, o.height), ((6 + 2 * OUTLINE_PAD) * s, (6 + 2 * OUTLINE_PAD) * s));
        let alpha = |sx: f32, sy: f32| {
            // sprite texel coordinates (may be fractional) → outline texel
            let (x, y) = (
                ((sx + OUTLINE_PAD as f32) * s as f32) as usize,
                ((sy + OUTLINE_PAD as f32) * s as f32) as usize,
            );
            o.rgba[(y * o.width + x) * 4 + 3]
        };
        assert_eq!(alpha(2.5, 2.5), 0, "see-through over the sprite");
        assert_eq!(alpha(1.5, 2.5), 255, "the line right beside it");
        assert_eq!(alpha(2.5, 4.25), 255, "below it too");
        let glow = alpha(0.0, 2.5);
        assert!(glow > 0 && glow < 255, "the glow past the line: {glow}");
        assert_eq!(alpha(-3.9, -3.9), 0, "nothing far away");
        // a shape, not a box: the corner diagonal is farther than the side
        assert!(alpha(0.6, 0.6) < alpha(0.6, 2.5));
        assert!(o.rgba.chunks(4).all(|p| p[..3] == [255, 255, 255]));
    }

    #[test]
    fn the_pulse_flashes_every_cycle_and_stays_translucent() {
        let (g0, a0) = pulse(0.0);
        let (g1, a1) = pulse(PULSE_SECS / 2.0);
        assert!(g0 > g1 && a0 > a1);
        assert_eq!(pulse(PULSE_SECS), pulse(0.0));
        for k in 0..100 {
            let (g, a) = pulse(k as f32 * 0.013);
            assert!(a < 30.5 / 31.0 && a > 0.5 && g <= 1.0);
        }
    }

    #[test]
    fn the_pop_overshoots_then_settles() {
        assert!((pop_scale(0.0) - POP_FROM).abs() < 1e-5);
        let peak = (0..=100).map(|k| pop_scale(k as f32 / 100.0 * POP_SECS)).fold(0.0, f32::max);
        assert!((peak - POP_PEAK).abs() < 1e-3, "{peak}");
        assert_eq!(pop_scale(POP_SECS), 1.0);
        assert_eq!(pop_scale(10.0), 1.0);
    }
}
