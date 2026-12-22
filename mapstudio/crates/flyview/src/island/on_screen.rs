//! What is on screen: where every Pokémon, station and place is in the picture, in pixels
//! ([`Island::on_screen`]). The app's pointer and the tests read it; it draws nothing.
//!
//! Rust note: a child module may use its parent's private items, so this file can reach the
//! island's private fields without making them public.

use super::camera::{project, IsoCamera};
use super::layout::StationKind;
use super::{labels, place, Island, SIGN_ABOVE};
use crate::gl::GlCamera;
use crate::model::TILE_UNITS;
use crate::vec3::V3;

/// A Pokémon on screen: its member id, its place and its card's box in pixels from the picture's
/// top-left (left, top, width, height).
#[derive(Clone, Debug, PartialEq)]
pub struct OnScreen {
    /// The member's id.
    pub id: u32,
    /// Its place.
    pub place: usize,
    /// Where it stands, as a remembered spot says it (piece 4b-4).
    pub spot: [u16; 2],
    /// Left, top, width, height (pixels).
    pub rect: [f32; 4],
    /// Where its feet are now on the land (tiles, world: a carrier walking, a worker beside its
    /// job; review R7: tests tell a walking carrier from a waiting one by it).
    pub foot: [f32; 2],
}

/// What is on screen ([`Island::on_screen`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// The Pokémon.
    pub members: Vec<OnScreen>,
    /// The stations.
    pub stations: Vec<StationOnScreen>,
    /// The places.
    pub places: Vec<PlaceOnScreen>,
    /// The machines (built or found on the land).
    pub machines: Vec<MachineOnScreen>,
}

/// A machine on screen: its id and the box round the box a tap picks it by
/// ([`Island::machine_box`]; tests tap its middle, which always picks it unless a building,
/// decoration or Pokémon stands in front: what covers the land never hides a machine).
#[derive(Clone, Debug, PartialEq)]
pub struct MachineOnScreen {
    /// Its id (the store's).
    pub id: u16,
    /// Left, top, width, height (pixels).
    pub rect: [f32; 4],
}

/// A place on screen: its number and the box round its grass top (the app's controller drops a
/// party Pokémon there: docs/POCKET_DIMENSION.md "4b's decisions" 4), and the box round its
/// house (a tap there opens the Crate Terminal: 4c-3b; tests tap it).
#[derive(Clone, Debug, PartialEq)]
pub struct PlaceOnScreen {
    /// Its number (the layout's index).
    pub place: usize,
    /// Left, top, width, height (pixels).
    pub rect: [f32; 4],
    /// Its house's box (pixels, as `rect`; `None`: no house, or off the picture).
    pub house: Option<[f32; 4]>,
}

/// A station on screen: its number, kind, sign words and the box round it and its sign.
#[derive(Clone, Debug, PartialEq)]
pub struct StationOnScreen {
    /// Its number (the layout's index).
    pub station: usize,
    /// Its kind.
    pub kind: StationKind,
    /// The sign's words.
    pub label: String,
    /// Left, top, width, height (pixels): the station and its sign.
    pub rect: [f32; 4],
    /// Its sign as drawn this frame (fixed size on screen: [`labels`]), as `rect`; `None` when
    /// it is left out (it would overlap a sign in front) or off the picture.
    pub sign: Option<[f32; 4]>,
}
impl Island {
    /// Everyone, every station, every place and every machine on screen at `t` from `cam` (boxes in pixels from
    /// the top-left of a `size` picture, clamped to it); those wholly off it are left out.
    pub fn on_screen(&self, t: f32, cam: &IsoCamera, size: (u32, u32)) -> Seen {
        let gl_cam = cam.camera(size);
        let shown = self.shown(&gl_cam);
        let members = self
            .residents
            .iter()
            .filter(|r| self.resident_shown(r, &shown, &gl_cam))
            .filter_map(|r| {
                let (c, _) = self.member_card(r, t, cam);
                Some(OnScreen {
                    id: r.id,
                    place: r.place,
                    spot: r.spot,
                    rect: box_on_screen(&gl_cam, size, &c)?,
                    foot: [r.foot[0] / TILE_UNITS, r.foot[2] / TILE_UNITS],
                })
            })
            .collect();
        let mut stations = Vec::new();
        let mut places = Vec::new();
        let mut signs = Vec::new();
        labels::lay_out(&self.labels, &shown, &gl_cam, size, &mut signs);
        for place in self.places.iter().filter(|p| shown[p.index]) {
            // the box round its grass top
            let (x0, z0) = (place.origin.0 * TILE_UNITS, place.origin.1 * TILE_UNITS);
            let (x1, z1) = (x0 + place.size.0 as f32 * TILE_UNITS, z0 + place.size.1 as f32 * TILE_UNITS);
            let top = [[x0, 0.0, z0], [x1, 0.0, z0], [x1, 0.0, z1], [x0, 0.0, z1]];
            // (a fixed thing's box: its tiles, from the ground up to `high`)
            let fixed_box = |f: &place::Fixed, high: f32| {
                let mid = place.at(f.tile, f.size);
                let (hx, hz) = (f.size.0 as f32 * TILE_UNITS / 2.0, f.size.1 as f32 * TILE_UNITS / 2.0);
                let corners = box_corners([mid[0] - hx, 0.0, mid[2] - hz], [mid[0] + hx, high, mid[2] + hz]);
                box_on_screen(&gl_cam, size, &corners)
            };
            if let Some(rect) = box_on_screen(&gl_cam, size, &top) {
                let house = place.fixed.iter().find(|f| f.part == "house").and_then(|f| fixed_box(f, f.high));
                places.push(PlaceOnScreen { place: place.index, rect, house });
            }
            for f in &place.fixed {
                let (Some(station), Some(kind), Some(label)) = (f.station, f.kind, &f.label) else {
                    continue;
                };
                // the station up to its sign's anchor, then its sign as drawn (if it is)
                let sign = signs
                    .iter()
                    .find(|l| self.labels[l.label].station == station)
                    .and_then(|l| clamp_rect(l.rect, size));
                let rect = match (fixed_box(f, f.high + SIGN_ABOVE), sign) {
                    (Some(a), Some(b)) => union(a, b),
                    (a, b) => match a.or(b) {
                        Some(r) => r,
                        None => continue,
                    },
                };
                stations.push(StationOnScreen { station, kind, label: label.clone(), rect, sign });
            }
        }
        let machines = self
            .layout
            .land
            .machines
            .iter()
            .filter_map(|m| {
                let (lo, hi) = self.machine_box(m);
                let corners = box_corners(lo, hi);
                Some(MachineOnScreen { id: m.id, rect: box_on_screen(&gl_cam, size, &corners)? })
            })
            .collect();
        Seen { members, stations, places, machines }
    }
}

/// The eight corners of the box from `lo` to `hi`.
fn box_corners(lo: V3, hi: V3) -> [V3; 8] {
    std::array::from_fn(|k| {
        [
            if k & 1 == 0 { lo[0] } else { hi[0] },
            if k & 2 == 0 { lo[1] } else { hi[1] },
            if k & 4 == 0 { lo[2] } else { hi[2] },
        ]
    })
}

/// The box round `points` on screen (left, top, width, height), cut to the picture; `None`
/// when any is behind the eye or the box is wholly off the picture.
fn box_on_screen(cam: &GlCamera, size: (u32, u32), points: &[V3]) -> Option<[f32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &p in points {
        let [x, y] = project(cam, size, p)?;
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
    }
    let (w, h) = (size.0 as f32, size.1 as f32);
    if x1 < 0.0 || y1 < 0.0 || x0 > w || y0 > h {
        return None;
    }
    let (x0, y0, x1, y1) = (x0.max(0.0), y0.max(0.0), x1.min(w), y1.min(h));
    Some([x0, y0, x1 - x0, y1 - y0])
}

/// `r` (left, top, width, height) cut to a `size` picture; `None` when wholly off it.
fn clamp_rect(r: [f32; 4], size: (u32, u32)) -> Option<[f32; 4]> {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let (x0, y0, x1, y1) = (r[0].max(0.0), r[1].max(0.0), (r[0] + r[2]).min(w), (r[1] + r[3]).min(h));
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
}

/// The box round two rects (left, top, width, height).
fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (x0, y0) = (a[0].min(b[0]), a[1].min(b[1]));
    let (x1, y1) = ((a[0] + a[2]).max(b[0] + b[2]), (a[1] + a[3]).max(b[1] + b[3]));
    [x0, y0, x1 - x0, y1 - y0]
}
