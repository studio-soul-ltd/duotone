//! Pokémon standing in a flight as their battle pictures (a boss's reveal: Dialga on the ruin's
//! dais): the front's battle animation from the ROM ([`crate::puppet`]), drawn afresh each
//! frame, as a card standing on the ground and turned square on to the camera, as the people
//! are.
//!
//! Its **look** changes over keys:
//!
//! - `dark` takes it from its own colours (0) to a dark shape (1: a silhouette in the mist);
//! - `veil` makes its shape hard to read (1: its edges smoke a few pixels wide, so only a mass
//!   shows; 0: crisp). The smoke is solid pixels, not see-through ones: the shape is smudged,
//!   then each pixel of the smudge is drawn or not by a drifting noise against its coverage, so
//!   the rim is ragged and boils. Solid pixels write depth, so the mist covers the whole shape by
//!   distance as it covers the map (a see-through pixel leaves the depth behind it, and the sky
//!   shader can't put mist on what it can't place);
//! - `glow` lights its glowing colours ([`Glow`]: Dialga's eye, his only red) through the dark:
//!   a second card just in front of it with only those pixels and a soft halo round them, never
//!   darkened or veiled, flickering a little.

use crate::model::{Material, Mesh, Model, Texture, TILE_UNITS};
use crate::puppet::{Frame, Puppet, PAD, TICKS_PER_SECOND};
use crate::vec3::V3;
use serde::Deserialize;
use std::sync::{Arc, OnceLock};

/// The timeline's `battlers` entry: one Pokémon's battle picture standing in the world.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BattleCard {
    /// National Pokédex number (its sprites in the ROM's `a/0/0/4`).
    pub species: u16,
    /// Where its feet stand (tiles, with fractions).
    pub at: [f32; 2],
    /// How tall it stands (tiles): its drawn shape at its tallest in the loop.
    pub height: f32,
    /// Its look over time (between keys straight from one to the next; before the first and
    /// after the last it stays; none = its own colours, crisp, no glow).
    #[serde(default)]
    pub keys: Vec<LookKey>,
    /// Which of its colours glow, and how (none = nothing glows).
    #[serde(default)]
    pub glow: Option<Glow>,
}

/// One moment of a card's look (a value left out is 0).
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct LookKey {
    /// When (seconds).
    pub t: f32,
    /// 1 = a dark shape, 0 = its own colours.
    #[serde(default)]
    pub dark: f32,
    /// 1 = its shape's edges smoking, 0 = crisp.
    #[serde(default)]
    pub veil: f32,
    /// How bright its glowing colours are (0 = no glow, 1 = full).
    #[serde(default)]
    pub glow: f32,
}

/// The colours that glow.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Glow {
    /// Palette numbers (1–15) of the colours that glow (Dialga's eye: 3).
    pub colours: Vec<u8>,
    /// The glow's colour (0–255).
    #[serde(default = "default_tint")]
    pub tint: [u8; 3],
    /// How far the halo reaches round a glowing pixel (picture pixels, at most [`PAD`]).
    #[serde(default = "default_radius")]
    pub radius: f32,
    /// Only the pixels drawn from this box of the parts sheet glow (x0, y0, x1, y1 in sheet
    /// pixels, end exclusive; `build/sprites/<species>/front/sheet.png` from
    /// tools/extract_sprite.py): one part where its colour shows elsewhere too (Palkia's eye on
    /// its head, not the pearl on its shoulder). None = everywhere.
    #[serde(default)]
    pub sheet: Option<[u16; 4]>,
}

impl Glow {
    /// Whether pixel `i` of `frame` glows.
    fn lights(&self, frame: &Frame, i: usize) -> bool {
        self.colours.contains(&frame.index[i])
            && self.sheet.is_none_or(|[x0, y0, x1, y1]| {
                frame.from_sheet(i).is_some_and(|[x, y]| (x0..x1).contains(&x) && (y0..y1).contains(&y))
            })
    }
}

fn default_tint() -> [u8; 3] {
    [255, 40, 24]
}

fn default_radius() -> f32 {
    5.0
}

/// The look at one moment, worked out from the keys.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub dark: f32,
    pub veil: f32,
    pub glow: f32,
}

/// The colour a dark card is drawn in (multiplied with its picture): a deep night blue, so the
/// shape reads against the mist.
const SHADOW: [f32; 3] = [0.07, 0.08, 0.15];

/// How wide the veil smudges the edges at its fullest (picture pixels).
const VEIL_PX: f32 = 4.0;

/// The veil's smoke: the noise's grain (picture pixels per cell) and how fast it rises (pixels
/// a second).
const SMOKE_GRAIN: f32 = 2.5;
const SMOKE_RISE: f32 = 9.0;

/// The glow card stands this far in front of the picture (world units), so the two never fight
/// over the same depth.
const GLOW_AHEAD: f32 = 0.6;

impl BattleCard {
    /// The refusals for a timeline's checks.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let who = self.species;
        if !(self.height > 0.0 && self.height.is_finite()) {
            out.push(format!("battlers: {who}: height {} isn't above 0", self.height));
        }
        for w in self.keys.windows(2) {
            if w[1].t < w[0].t {
                out.push(format!("battlers: {who}: key at {} comes after the one at {}", w[1].t, w[0].t));
            }
        }
        let unit = |v: f32| (0.0..=1.0).contains(&v);
        if self.keys.iter().any(|k| !(unit(k.dark) && unit(k.veil) && unit(k.glow))) {
            out.push(format!("battlers: {who}: dark, veil and glow must be 0 to 1"));
        }
        if let Some(g) = &self.glow {
            if g.colours.is_empty() || g.colours.iter().any(|&c| !(1..=15).contains(&c)) {
                out.push(format!("battlers: {who}: glow colours must be palette numbers 1 to 15"));
            }
            if !(g.radius >= 0.0 && g.radius <= PAD as f32) {
                out.push(format!("battlers: {who}: glow radius must be 0 to {PAD} pixels"));
            }
            if g.sheet.is_some_and(|[x0, y0, x1, y1]| x1 <= x0 || y1 <= y0) {
                out.push(format!(
                    "battlers: {who}: glow sheet box must be x0, y0, x1, y1 with x1 > x0, y1 > y0"
                ));
            }
        }
        out
    }

    /// Its look at `t`.
    pub fn look_at(&self, t: f32) -> Look {
        let k = &self.keys;
        let of = |k: &LookKey| Look { dark: k.dark, veil: k.veil, glow: k.glow };
        let (Some(first), Some(last)) = (k.first(), k.last()) else { return Look::default() };
        if t <= first.t {
            return of(first);
        }
        for w in k.windows(2) {
            if t <= w[1].t {
                let span = w[1].t - w[0].t;
                let f = if span > 0.0 { (t - w[0].t) / span } else { 1.0 };
                let mix = |a: f32, b: f32| a + (b - a) * f;
                return Look {
                    dark: mix(w[0].dark, w[1].dark),
                    veil: mix(w[0].veil, w[1].veil),
                    glow: mix(w[0].glow, w[1].glow),
                };
            }
        }
        of(last)
    }
}

/// Smooth noise 0–1 over the picture (value noise: a random value at each whole point,
/// blended smoothly between them).
fn smoke(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (fx, fy) = (x - ix, y - iy);
    let r = |dx: f32, dy: f32| {
        crate::seeded::Rand::new(0x736d_6f6b, &[(ix + dx) as i32 as u32, (iy + dy) as i32 as u32]).unit(0)
    };
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let top = r(0.0, 0.0) + (r(1.0, 0.0) - r(0.0, 0.0)) * sx;
    let bottom = r(0.0, 1.0) + (r(1.0, 1.0) - r(0.0, 1.0)) * sx;
    top + (bottom - top) * sy
}

/// The frame's picture at `t` seconds: its palette's colours, its edges smoking by `veil` (0–1).
fn picture(frame: &Frame, colours: &[[u8; 3]; 16], veil: f32, t: f32, name: String) -> Texture {
    let (w, h) = (frame.width, frame.height);
    // premultiplied colour, so smudged edges keep the shape's colour rather than going black
    let mut px: Vec<[f32; 4]> = frame
        .index
        .iter()
        .map(|&v| {
            if v == 0 {
                [0.0; 4]
            } else {
                let c = colours[v as usize];
                [c[0] as f32, c[1] as f32, c[2] as f32, 255.0]
            }
        })
        .collect();
    let r = (veil.clamp(0.0, 1.0) * VEIL_PX).round() as usize;
    if r > 0 {
        // two box blurs across and down: close to a soft round blur
        for _ in 0..2 {
            px = box_blur(&px, w, h, r, true);
            px = box_blur(&px, w, h, r, false);
        }
    }
    let mut rgba = Vec::with_capacity(w * h * 4);
    for (i, p) in px.into_iter().enumerate() {
        // drawn where its coverage beats the smoke here (crisp: wherever anything is drawn)
        let (x, y) = ((i % w) as f32, (i / w) as f32);
        let bar =
            if r > 0 { 0.1 + 0.8 * smoke(x / SMOKE_GRAIN, (y + t * SMOKE_RISE) / SMOKE_GRAIN) } else { 0.0 };
        let a: f32 = if p[3] / 255.0 > bar && p[3] > 0.0 { 255.0 } else { 0.0 };
        let un = if p[3] > 0.0 { 255.0 / p[3] } else { 0.0 };
        rgba.extend_from_slice(&[
            (p[0] * un).round().clamp(0.0, 255.0) as u8,
            (p[1] * un).round().clamp(0.0, 255.0) as u8,
            (p[2] * un).round().clamp(0.0, 255.0) as u8,
            a.clamp(0.0, 255.0) as u8,
        ]);
    }
    Texture { name, width: w, height: h, rgba }
}

/// Each pixel the mean of the `2r + 1` round it along a row (`across`) or a column.
fn box_blur(px: &[[f32; 4]], w: usize, h: usize, r: usize, across: bool) -> Vec<[f32; 4]> {
    let (lines, len) = if across { (h, w) } else { (w, h) };
    let at = |line: usize, i: usize| if across { line * w + i } else { i * w + line };
    let mut out = vec![[0.0; 4]; px.len()];
    let n = (2 * r + 1) as f32;
    for line in 0..lines {
        for i in 0..len {
            let mut s = [0.0f32; 4];
            for j in i.saturating_sub(r)..(i + r + 1).min(len) {
                let p = px[at(line, j)];
                for k in 0..4 {
                    s[k] += p[k];
                }
            }
            out[at(line, i)] = s.map(|v| v / n);
        }
    }
    out
}

/// The glow's picture: its colours' pixels at full strength, a halo fading out round them.
/// `None` when the frame shows none of them (the eye shut or turned away).
fn glow_picture(frame: &Frame, glow: &Glow, name: String) -> Option<Texture> {
    let (w, h) = (frame.width, frame.height);
    let lit: Vec<(usize, usize)> =
        (0..w * h).filter(|&i| glow.lights(frame, i)).map(|i| (i % w, i / w)).collect();
    if lit.is_empty() {
        return None;
    }
    let mut a = vec![0f32; w * h];
    let reach = glow.radius.max(0.5);
    let span = reach.ceil() as usize;
    for &(x, y) in &lit {
        for yy in y.saturating_sub(span)..(y + span + 1).min(h) {
            for xx in x.saturating_sub(span)..(x + span + 1).min(w) {
                let d = ((xx as f32 - x as f32).powi(2) + (yy as f32 - y as f32).powi(2)).sqrt();
                let v = if d < 0.5 { 1.0 } else { (1.0 - d / reach).max(0.0).powf(1.5) * 0.9 };
                a[yy * w + xx] = a[yy * w + xx].max(v);
            }
        }
    }
    let t = glow.tint;
    let mut rgba = Vec::with_capacity(w * h * 4);
    for v in a {
        // the core goes toward white, as a light too bright for its colour
        let hot = ((v - 0.9) * 10.0).clamp(0.0, 1.0) * 0.55;
        let c = |k: u8| (k as f32 + (255.0 - k as f32) * hot) as u8;
        rgba.extend_from_slice(&[c(t[0]), c(t[1]), c(t[2]), (v * 255.0) as u8]);
    }
    Some(Texture { name, width: w, height: h, rgba })
}

/// One battler of a flight, read once ([`crate::scene::Scene::add_battlers`]): its animation,
/// its card's glow, and the glow's picture for each game frame of the loop, made the first time
/// that frame shows and kept (the glow depends only on the frame: the halo isn't worked out again
/// every frame; the veiled picture drifts with the time, so it is). The flight's sprites are
/// still uploaded every frame ([`crate::flyover::Frame::sprites`]).
#[derive(Debug)]
pub struct Battler {
    /// The front's battle animation.
    pub puppet: Puppet,
    /// The card's glow (none = nothing glows).
    glow: Option<Glow>,
    /// The glow's picture per game frame of the loop (`None` inside: that frame shows no
    /// glowing pixel).
    glows: Vec<OnceLock<Option<Texture>>>,
}

impl Battler {
    /// `puppet` drawn as `card` asks (its glow).
    pub fn new(puppet: Puppet, card: &BattleCard) -> Battler {
        let glows = (0..puppet.loop_ticks()).map(|_| OnceLock::new()).collect();
        Battler { puppet, glow: card.glow.clone(), glows }
    }

    /// The glow's picture for game frame `tick` (`frame` = that frame), made once.
    fn glow_at(&self, tick: u32, frame: &Frame, name: impl FnOnce() -> String) -> Option<&Texture> {
        let glow = self.glow.as_ref()?;
        // Rust note: `OnceLock::get_or_init` runs the closure the first time only, even through a
        // shared reference (`&self`): the cache fills while the battler is only lent out.
        let slot = &self.glows[tick as usize % self.glows.len().max(1)];
        slot.get_or_init(|| glow_picture(frame, glow, name())).as_ref()
    }
}

/// The cards at `t` as one model: each Pokémon's frame standing on `ground(x, z)` (world units;
/// `None` = height 0) at its `at`, turned to `right` (the camera's level right), upright; its
/// glow card just in front of it.
pub fn cards_model(
    cards: &[BattleCard],
    battlers: &[Option<Arc<Battler>>],
    t: f32,
    right: V3,
    ground: impl Fn(f32, f32) -> Option<f32>,
) -> Model {
    let mut m = Model::default();
    let up: V3 = [0.0, 1.0, 0.0];
    // toward the camera: right × up = −forward (level)
    let normal = crate::vec3::cross(right, up);
    for (card, battler) in cards.iter().zip(battlers) {
        let Some(battler) = battler else { continue };
        let puppet = &battler.puppet;
        let look = card.look_at(t);
        let tick = (t.max(0.0) * TICKS_PER_SECOND) as u32;
        let frame = puppet.frame(tick);
        // the drawn shape (the box less its padding above) stands `height` tall
        let unit = card.height * TILE_UNITS / (frame.height.saturating_sub(PAD)).max(1) as f32;
        let (h, w) = (frame.height as f32 * unit, frame.width as f32 * unit);
        let foot =
            [card.at[0] * TILE_UNITS, ground(card.at[0], card.at[1]).unwrap_or(0.0), card.at[1] * TILE_UNITS];
        let d = look.dark.clamp(0.0, 1.0);
        let shade: [f32; 3] = std::array::from_fn(|k| 1.0 + (SHADOW[k] - 1.0) * d);
        let put = |m: &mut Model, pic: Texture, ahead: f32, colour: [f32; 4]| {
            let v = m.textures.len();
            m.materials.push(Material {
                name: pic.name.clone(),
                texture: Some(v),
                clamp: [true, true],
                ..Default::default()
            });
            m.textures.push(pic);
            let mut mesh = Mesh { material: v, ..Default::default() };
            // bottom-left, bottom-right, top-right, top-left (the card's picture order)
            let corners = [(-0.5, 0.0), (0.5, 0.0), (0.5, 1.0), (-0.5, 1.0)].map(|(sx, sy)| {
                std::array::from_fn(|k| foot[k] + right[k] * w * sx + up[k] * h * sy + normal[k] * ahead)
            });
            crate::model::push_quad(&mut mesh, corners, normal, colour, crate::model::CARD_UV);
            m.meshes.push(mesh);
        };
        let pic = picture(&frame, &puppet.colours, look.veil, t, format!("battler {}", card.species));
        put(&mut m, pic, 0.0, [shade[0], shade[1], shade[2], 1.0]);
        if look.glow > 0.0 {
            if let Some(pic) = battler.glow_at(tick, &frame, || format!("battler {} glow", card.species)) {
                // a slow breath and a quick flicker
                let pulse = 0.85 + 0.1 * (t * 2.3).sin() + 0.05 * (t * 17.0).sin();
                put(&mut m, pic.clone(), GLOW_AHEAD, [1.0, 1.0, 1.0, (look.glow * pulse).clamp(0.0, 1.0)]);
            }
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(t: f32, dark: f32, veil: f32, glow: f32) -> LookKey {
        LookKey { t, dark, veil, glow }
    }

    fn card() -> BattleCard {
        BattleCard {
            species: 483,
            at: [64.5, 86.5],
            height: 6.0,
            keys: vec![key(2.0, 1.0, 1.0, 1.0), key(4.0, 0.0, 0.0, 0.0)],
            glow: Some(Glow { colours: vec![3], tint: default_tint(), radius: 4.0, sheet: None }),
        }
    }

    #[test]
    fn it_turns_from_a_veiled_shadow_to_its_colours() {
        let c = card();
        assert_eq!(c.look_at(0.0), Look { dark: 1.0, veil: 1.0, glow: 1.0 });
        let mid = c.look_at(3.0);
        assert!((mid.dark - 0.5).abs() < 1e-6 && (mid.veil - 0.5).abs() < 1e-6);
        assert_eq!(c.look_at(9.0), Look::default());
        assert_eq!(BattleCard { keys: vec![], ..card() }.look_at(1.0), Look::default(), "no keys");
    }

    /// A 12 × 12 frame: a 4 × 4 block of colour 1 with one pixel of colour 3 in it.
    fn frame() -> Frame {
        let mut index = vec![0u8; 144];
        for y in 6..10 {
            for x in 4..8 {
                index[y * 12 + x] = 1;
            }
        }
        index[7 * 12 + 5] = 3;
        Frame::plain(12, 12, index)
    }

    #[test]
    fn the_veil_smokes_the_edges_and_keeps_every_pixel_solid() {
        let mut colours = [[0u8; 3]; 16];
        colours[1] = [200, 100, 50];
        colours[3] = [200, 100, 50];
        let crisp = picture(&frame(), &colours, 0.0, 0.0, "c".into());
        let veiled = picture(&frame(), &colours, 1.0, 0.0, "v".into());
        let a = |t: &Texture, x: usize, y: usize| t.rgba[(y * 12 + x) * 4 + 3];
        assert_eq!(a(&crisp, 2, 7), 0, "crisp: nothing outside the shape");
        assert!(veiled.rgba.chunks(4).all(|p| p[3] == 0 || p[3] == 255), "solid or nothing");
        let drawn = |t: &Texture| t.rgba.chunks(4).filter(|p| p[3] == 255).count();
        assert_ne!(veiled.rgba, crisp.rgba, "the edge smokes");
        assert!(drawn(&veiled) > 0);
        let later = picture(&frame(), &colours, 1.0, 0.7, "v".into());
        assert_ne!(later.rgba, veiled.rgba, "the smoke drifts");
        let big = Frame::plain(24, 24, vec![1; 576]);
        assert_eq!(
            picture(&big, &colours, 1.0, 0.0, "b".into()).rgba[(12 * 24 + 12) * 4 + 3],
            255,
            "solid inside"
        );
        assert_eq!(&veiled.rgba[(8 * 12 + 6) * 4..][..3], &[200, 100, 50], "its colour kept");
    }

    #[test]
    fn the_glow_lights_its_colours_and_a_halo_only() {
        let g = Glow { colours: vec![3], tint: [255, 0, 0], radius: 3.0, sheet: None };
        let p = glow_picture(&frame(), &g, "g".into()).unwrap();
        let a = |x: usize, y: usize| p.rgba[(y * 12 + x) * 4 + 3];
        assert_eq!(a(5, 7), 255, "the eye itself");
        assert!(a(6, 7) > 0 && a(6, 7) < 255, "the halo next to it");
        assert_eq!(a(10, 1), 0, "nothing far away");
        let shut = Frame { index: frame().index.iter().map(|&v| v.min(1)).collect(), ..frame() };
        assert!(glow_picture(&shut, &g, "g".into()).is_none(), "no eye: no glow");
    }

    #[test]
    fn a_sheet_box_lights_only_the_part_drawn_from_it() {
        // two pixels of the eye's colour: one from the head's corner of the sheet, one (the
        // shoulder's pearl) from further across
        let mut f = frame();
        f.index[2 * 12 + 2] = 3;
        f.sheet_xy = vec![crate::puppet::NOT_ON_SHEET; 144];
        f.sheet_xy[7 * 12 + 5] = [70, 40];
        f.sheet_xy[2 * 12 + 2] = [18, 11];
        let g = Glow { colours: vec![3], tint: [255, 0, 0], radius: 0.0, sheet: Some([0, 0, 64, 32]) };
        let p = glow_picture(&f, &g, "g".into()).unwrap();
        let a = |x: usize, y: usize| p.rgba[(y * 12 + x) * 4 + 3];
        assert_eq!(a(2, 2), 255, "the eye, drawn from inside the box");
        assert_eq!(a(5, 7), 0, "the pearl, drawn from outside it");
        let unknown = Glow { sheet: Some([0, 0, 64, 32]), ..g.clone() };
        assert!(glow_picture(&frame(), &unknown, "g".into()).is_none(), "places not known: nothing");
    }

    #[test]
    fn it_stands_on_the_ground_as_tall_as_asked_with_its_glow_in_front() {
        let p = Some(Arc::new(Battler::new(Puppet::block(24, 48), &card())));
        let m = cards_model(&[card()], std::slice::from_ref(&p), 0.0, [1.0, 0.0, 0.0], |_, _| Some(40.0));
        assert_eq!(m.meshes.len(), 1, "a block has no eye: no glow card");
        let pos = &m.meshes[0].positions;
        assert_eq!(pos[0][1], 40.0, "feet on the ground");
        let unit = 6.0 * TILE_UNITS / 48.0;
        assert!((pos[2][1] - (40.0 + (48 + PAD) as f32 * unit)).abs() < 1e-3, "six tiles of shape");
        assert!((pos[1][0] - pos[0][0] - (24 + 2 * PAD) as f32 * unit).abs() < 1e-3);
        assert!(m.meshes[0].colors[0][0] < 0.1, "dark at first");
        assert!(cards_model(&[card()], &[None], 0.0, [1.0, 0.0, 0.0], |_, _| None).meshes.is_empty());
    }

    #[test]
    fn a_frames_glow_is_made_once() {
        let b = Battler::new(Puppet::block(12, 12), &card());
        let f = frame();
        let first = b.glow_at(3, &f, || "g".into()).expect("the eye glows") as *const Texture;
        // the same frame again (a second loop round): the kept picture, not a new one
        let again = b.glow_at(3 + b.puppet.loop_ticks(), &f, || unreachable!("made again")).unwrap();
        assert!(std::ptr::eq(first, again));
        let none = Battler::new(Puppet::block(12, 12), &BattleCard { glow: None, ..card() });
        assert!(none.glow_at(0, &f, || "g".into()).is_none(), "no glow asked for");
    }

    #[test]
    fn bad_cards_are_refused() {
        let c = BattleCard {
            height: 0.0,
            keys: vec![key(2.0, 2.0, 0.0, 0.0), key(1.0, 0.0, 0.0, 0.0)],
            glow: Some(Glow { colours: vec![0], tint: default_tint(), radius: 99.0, sheet: None }),
            ..card()
        };
        assert_eq!(c.problems().len(), 5);
    }
}
