//! The Places' labels ("SPEED MACHINE", "FARM", "MINE", "BENCH": docs/POCKET_DIMENSION.md
//! "Built: the island's selection outline, poof and labels (piece 4b-3a, renderer)"): each
//! station's sign in our pixel font ([`super::font::sign`]), drawn at **a fixed size on screen**
//! anchored to its spot in the world, so it reads at every zoom (drawn in the world, it was
//! garbled small text zoomed out).
//!
//! - **Crisp:** each font pixel is a whole number of screen pixels ([`pixel_scale`], from the
//!   picture's height) and the label's corner is put on a whole pixel, so the nearest-texel
//!   sampling draws every font pixel the same size.
//! - **On top:** the camera has no perspective, so a card moved along the view keeps its place
//!   and size on screen: each label is moved [`LIFT`] world units toward the eye, in front of the
//!   station, the trees and the Pokémon round it.
//! - **No overlaps:** labels are laid out front first (lowest on screen); one that would overlap
//!   a label already laid out is lifted just above it (the stations stand side by side, so a
//!   wide sign often meets its neighbour's), up to [`TRIES`] times, and else left out this
//!   frame.

use super::camera::{project, IsoCamera};
use crate::gl::GlCamera;
use crate::model::{CardShape, PictureMesh, Texture};
use crate::vec3::{add, dot, mul, sub, V3};
use std::sync::Arc;

/// Picture lines per font pixel: a font pixel is `height / LINES_PER_PIXEL` screen pixels
/// (rounded, at least 1): 2 on a 720-line picture, 3 on 1200 lines.
pub const LINES_PER_PIXEL: f32 = 400.0;
/// How far toward the eye a label is moved (world units; module notes).
pub const LIFT: f32 = 150.0;
/// Pixels kept clear between two labels.
pub const GAP: f32 = 2.0;
/// How many times a label is lifted clear of others before it is left out.
pub const TRIES: usize = 3;

/// One station's label.
#[derive(Clone, Debug)]
pub struct Label {
    /// Its place.
    pub place: usize,
    /// Its station's number (the layout's index).
    pub station: usize,
    /// The point its bottom middle is anchored to (world units: above the station's front edge).
    pub anchor: V3,
    /// The sign's picture.
    pub pic: Arc<Texture>,
}

/// A label laid out on screen this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LaidOut {
    /// Which label (its index in the island's labels).
    pub label: usize,
    /// Left, top, width, height (whole pixels from the picture's top-left).
    pub rect: [f32; 4],
}

/// Screen pixels per font pixel for a picture `height` lines high.
pub fn pixel_scale(height: u32) -> f32 {
    (height as f32 / LINES_PER_PIXEL).round().max(1.0)
}

/// Lays out the labels of the places `shown` (module notes) for a `size` picture seen with
/// `cam`, into `out` (emptied first; no allocation once it has grown). Rects may lie partly or
/// wholly off the picture.
pub fn lay_out(labels: &[Label], shown: &[bool], cam: &GlCamera, size: (u32, u32), out: &mut Vec<LaidOut>) {
    out.clear();
    let k = pixel_scale(size.1);
    for (i, l) in labels.iter().enumerate() {
        if !shown.get(l.place).copied().unwrap_or(false) {
            continue;
        }
        let Some([ax, ay]) = project(cam, size, l.anchor) else { continue };
        let (w, h) = (l.pic.width as f32 * k, l.pic.height as f32 * k);
        let (x, y) = ((ax - w / 2.0).round(), (ay - h).round());
        // (one off the picture is laid out too: drawn, it costs a card the GPU clips, and its
        // picture stays on the GPU instead of being let go and sent again: crate::gl::cards)
        out.push(LaidOut { label: i, rect: [x, y, w, h] });
    }
    // front first: the lowest on screen (nearest the eye) keeps its label
    out.sort_by(|a, b| (b.rect[1] + b.rect[3]).total_cmp(&(a.rect[1] + a.rect[3])));
    let mut kept = 0;
    for j in 0..out.len() {
        let mut r = out[j].rect;
        for _ in 0..=TRIES {
            // Rust note: `let … else` names the overlapped label's rect, or leaves the loop when
            // there is none (this spot is clear).
            let Some(o) = out[..kept].iter().find(|o| overlap(o.rect, r)) else {
                out[kept] = LaidOut { label: out[j].label, rect: r };
                kept += 1;
                break;
            };
            r[1] = o.rect[1] - r[3] - GAP;
        }
    }
    out.truncate(kept);
}

/// True when two rects (left, top, width, height) come within [`GAP`] of each other.
fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[0] + b[2] + GAP
        && b[0] < a[0] + a[2] + GAP
        && a[1] < b[1] + b[3] + GAP
        && b[1] < a[1] + a[3] + GAP
}

/// The card drawing `label` over `rect` (laid out by [`lay_out`]) for a `size` picture seen from
/// `cam`: its corners on the picture's whole pixels, [`LIFT`] toward the eye from its anchor.
pub fn card(label: &Label, rect: [f32; 4], cam: &IsoCamera, size: (u32, u32)) -> PictureMesh {
    let (fwd, _, _) = cam.axes();
    // the anchor's distance along the view from the eye's plane, less the lift
    let depth = dot(sub(label.anchor, cam.eye()), fwd) - LIFT;
    let at = |x: f32, y: f32| {
        let (from, dir) = cam.ray(size, x, y);
        add(from, mul(dir, depth))
    };
    let [x, y, w, h] = rect;
    let corners = [at(x, y + h), at(x + w, y + h), at(x + w, y), at(x, y)];
    PictureMesh {
        pic: label.pic.clone(),
        shape: CardShape::Upright { corners, normal: mul(fwd, -1.0), color: [1.0; 4] },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::camera::Bounds;
    use crate::island::font::sign;

    fn label(place: usize, station: usize, anchor: V3, text: &str) -> Label {
        Label { place, station, anchor, pic: Arc::new(sign(text)) }
    }

    #[test]
    fn a_label_is_the_same_size_on_screen_at_every_zoom_and_on_whole_pixels() {
        let size = (1280, 720);
        let b = Bounds::of(([0.0, 0.0], [400.0, 400.0]), 1280.0 / 720.0);
        let l = [label(0, 0, [200.0, 20.0, 200.0], "FARM")];
        let mut out = Vec::new();
        let mut sizes = Vec::new();
        for zoom in [72.0, 150.0, b.zoom_max] {
            let cam = IsoCamera { target: [200.0, 0.0, 200.0], zoom }.clamped(&b);
            lay_out(&l, &[true], &cam.camera(size), size, &mut out);
            let r = out[0].rect;
            assert!(r.iter().all(|v| v.fract() == 0.0), "{r:?}");
            sizes.push((r[2], r[3]));
            // the card's corners land on the rect's corners, and stay in front of the anchor
            let c = card(&l[0], r, &cam, size);
            let gl = cam.camera(size);
            let p = project(&gl, size, c.shape.positions()[0]).unwrap();
            assert!((p[0] - r[0]).abs() < 0.01 && (p[1] - (r[1] + r[3])).abs() < 0.01, "{p:?} {r:?}");
        }
        assert!(sizes.windows(2).all(|s| s[0] == s[1]), "{sizes:?}");
        let k = pixel_scale(720);
        assert_eq!(sizes[0], (l[0].pic.width as f32 * k, l[0].pic.height as f32 * k));
        assert_eq!((pixel_scale(720), pixel_scale(1200), pixel_scale(100)), (2.0, 3.0, 1.0));
    }

    #[test]
    fn overlapping_labels_are_lifted_clear_and_hidden_places_have_none() {
        let size = (1280, 720);
        let cam = IsoCamera { target: [200.0, 0.0, 200.0], zoom: 300.0 };
        let gl = cam.camera(size);
        // three labels nearly on one spot (each a little nearer the eye: lower on screen), one
        // far off to the side, one in a place not shown
        let labels = [
            label(0, 0, [200.0, 20.0, 200.0], "FARM"),
            label(0, 1, [203.0, 20.0, 203.0], "MINE"),
            label(0, 2, [100.0, 20.0, 300.0], "BENCH"),
            label(1, 3, [200.0, 20.0, 200.0], "SPEED MACHINE"),
            label(0, 4, [206.0, 20.0, 206.0], "FARM"),
        ];
        let mut out = Vec::new();
        lay_out(&labels, &[true, false], &gl, size, &mut out);
        let mut ids: Vec<usize> = out.iter().map(|o| o.label).collect();
        ids.sort_unstable();
        assert_eq!(ids, vec![0, 1, 2, 4]);
        assert!(out.iter().all(|a| out.iter().all(|b| a == b || !overlap(a.rect, b.rect))));
        // the front one stays on its spot; the ones behind are stacked above it
        let rect = |id: usize| out.iter().find(|o| o.label == id).unwrap().rect;
        assert!(rect(1)[1] < rect(4)[1] && rect(0)[1] < rect(1)[1]);
        // more on one spot than the tries: the last are left out
        let pile: Vec<Label> =
            (0..TRIES + 3).map(|k| label(0, k, [200.0 - k as f32, 20.0, 200.0 - k as f32], "MINE")).collect();
        lay_out(&pile, &[true], &gl, size, &mut out);
        assert_eq!(out.len(), TRIES + 1);
    }
}
