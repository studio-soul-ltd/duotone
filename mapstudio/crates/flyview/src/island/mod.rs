//! The Pocket Dimension's island, drawn by flyview (docs/POCKET_DIMENSION.md 6.0 and 7.2
//! piece 3; Q1, Q23): its places (floating plates on a tile grid), built from the game's own
//! pictures and models ([`kit`]), the stations with their signs, the decorations the player
//! placed, and the Pokémon living there as billboards of their battle pictures, read from the
//! player's ROM, swaying, breathing and now and then hopping. Seen isometrically ([`camera`]).
//!
//! - [`layout`]: what to show, as plain data (the app makes it from the rules crate).
//! - [`kit`]: which of the game's models and pictures draw it (a data file of numbers).
//! - [`place`]: one place's geometry (the plate, the fixed things, decorations, trees, spots).
//! - [`camera`]: the isometric camera (pan and zoom), the tap's ray, culling.
//! - [`font`]: the signs' little font.
//! - this file: [`Island`], the whole island made once from a layout, a kit and the pictures,
//!   and what each frame draws ([`Island::frame`]), what a tap hits ([`Island::pick`]: the
//!   Pokémon and the tile) and where everyone is on screen ([`Island::on_screen`]).
//!
//! ```no_run
//! # fn draw(gl: &glow::Context, rom: &ndsfs::Rom<&[u8]>, lib: &flyview::gl::shaders::ShaderLibrary)
//! # -> Result<(), String> {
//! use flyview::gl::{GlScene, Layer, Target};
//! use flyview::island::{kit::Kit, layout::Layout, FrameScratch, Island};
//! let sprites = flyview::battlers::BattleSprites::read(rom)?;
//! let layout = Layout::parse(r#"{ "places": [ { "kind": "meadow", "capacity": 16,
//!     "members": [ { "id": 1, "species": 25 } ] } ] }"#)?;
//! let island = Island::new(layout, Kit::read_default(rom)?, |species, _form| sprites.front(species))?;
//! let shaders = flyview::island::shaders(lib);
//! let mut gpu = GlScene::default();
//! gpu.upload(gl, Layer::Models, island.models());         // once (built by Island::new)
//! let size = (1920, 1080);
//! let bounds = island.bounds(size);
//! let cam = flyview::island::camera::IsoCamera::whole(&bounds); // a drag: cam.pan(…), a pinch: cam.zoom_at(…)
//! let mut scratch = FrameScratch::default();               // kept between frames
//! // every frame:
//! let (camera, options) = island.send_frame(gl, &mut gpu, &mut scratch, 1.5, &cam, size);
//! let whole = [0, 0, size.0 as i32, size.1 as i32];
//! gpu.draw(gl, &camera, &shaders, &options, Target { viewport: whole, scissor: whole });
//! # Ok(()) }
//! ```
//!
//! **Many places, few drawn.** Each place is its own model; a frame shows only the places whose
//! box is in the camera's view ([`camera::in_view`]) and makes cards only for their Pokémon, so
//! 720 Pokémon over 45 places cost what the few in view cost.
//!
//! **The pictures stay on the GPU.** Each species' picture is read once and kept as one `Arc`
//! (two Pikachu share it); the renderer's card layer uploads it the first time and then gets
//! only corners (crate::gl::cards). The idle motion is in the corners: the CPU makes them
//! anyway, and the object shader stays the one shared with melonDS.

pub mod camera;
pub mod font;
pub mod kit;
pub mod layout;
pub mod place;

use crate::billboard::{card, look_on_ground, shadow_card, shadow_radius, upright_card, View};
use crate::gl::shaders::ShaderLibrary;
use crate::gl::{DrawOptions, GlCamera, GlScene, Layer, ModelInstance, ObjectParams, ShaderSet};
use crate::ground::Ground;
use crate::model::{collision, PictureMesh, Texture, Tile, TILE_UNITS};
use crate::vec3::{add, cross, dot, mul, norm, sub, V3};
use camera::{in_view, project, Bounds, IsoCamera};
use kit::Kit;
use layout::{Layout, StationKind};
use place::{hash01, picture, Place, Taken};
use std::collections::HashMap;
use std::sync::Arc;

/// World units per pixel of a Pokémon's battle picture (Pikachu ≈ 2 tiles tall).
pub const POKEMON_SCALE: f32 = 0.7;
/// World units per pixel of a sign.
pub const SIGN_SCALE: f32 = 0.9;
/// World units per pixel of a crop.
pub const CROP_SCALE: f32 = 0.9;

/// A breath: the picture's height goes up and down by this share…
pub const BREATH: f32 = 0.03;
/// …every this many seconds.
pub const BREATH_SECS: f32 = 1.9;
/// The sway: the top moves side to side by this many world units…
pub const SWAY: f32 = 1.4;
/// …every this many seconds.
pub const SWAY_SECS: f32 = 2.7;
/// A hop: this high (world units)…
pub const HOP: f32 = 5.0;
/// …lasting this long (seconds)…
pub const HOP_SECS: f32 = 0.42;
/// …every 7–11 seconds, each Pokémon on its own beat.
pub const HOP_EVERY: (f32, f32) = (7.0, 11.0);

/// How the Pokémon's pictures are tinted (1 = as the ROM has them): the game's map models are
/// drawn a little under full brightness, so full brightness looks pasted on.
pub const SHADE: [f32; 3] = [0.95, 0.95, 0.95];

/// The night sky round the island (teaser B): the top of the screen, and the bottom.
pub const SKY: ([f32; 3], [f32; 3]) = ([0.04, 0.05, 0.13], [0.17, 0.09, 0.22]);

/// One Pokémon on the island.
#[derive(Clone, Debug)]
pub struct Placed {
    /// Its place.
    pub place: usize,
    /// Its member id (what a tap returns).
    pub id: u32,
    /// Its species.
    pub species: u16,
    /// Where its feet are (world units).
    pub foot: V3,
    /// Its picture (shared by everyone of its species).
    pub pic: Arc<Texture>,
    /// It has no picture of its own (a stand-in is drawn).
    pub stand_in: bool,
}

/// Something standing still in a place: a crop or a sign.
#[derive(Clone, Debug)]
struct Prop {
    place: usize,
    foot: V3,
    pic: Arc<Texture>,
    scale: f32,
    /// Leans in the wind (crops) or stands still (signs).
    sways: bool,
}

/// The whole island, made once.
pub struct Island {
    /// What it shows.
    pub layout: Layout,
    /// What it's drawn with.
    pub kit: Kit,
    /// Each place's geometry.
    pub places: Vec<Place>,
    /// Every Pokémon, place by place in the layout's order.
    pub residents: Vec<Placed>,
    /// Crops and signs.
    props: Vec<Prop>,
    /// Each place's model, then the night sky: built once (by [`Island::new`]: on the loading
    /// thread), uploaded as they are.
    models: Vec<ModelInstance>,
}

/// What a host keeps between frames to draw the island ([`Island::send_frame`]): the frame's
/// lists, refilled each frame without allocating once they have grown.
#[derive(Default)]
pub struct FrameScratch {
    cards: Vec<PictureMesh>,
    shown: Vec<bool>,
}

/// One frame of the island.
pub struct IslandFrame {
    /// The cards (Pokémon and their shadows, crops, signs) of the places in view, for
    /// [`crate::gl::GlScene::set_cards`].
    pub cards: Vec<PictureMesh>,
    /// Which places are in view (index = the place's model in [`Island::models`]).
    pub shown: Vec<bool>,
    /// The camera.
    pub camera: GlCamera,
    /// The sky and light.
    pub options: DrawOptions,
}

/// What a tap hit: the Pokémon whose picture is under it, and the tile of ground under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Pick {
    /// The member hit, if any.
    pub member: Option<u32>,
    /// The tile under the tap, if it's on a place.
    pub tile: Option<TileHit>,
}

/// A tile of a place under a tap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileHit {
    /// The place's number.
    pub place: usize,
    /// The tile, from the place's north-west corner (as a decoration's `tile`).
    pub tile: [u16; 2],
    /// What stands there, if anything.
    pub taken: Option<Taken>,
}

/// A Pokémon on screen: its member id, its place and its card's box in pixels from the picture's
/// top-left (left, top, width, height).
#[derive(Clone, Debug, PartialEq)]
pub struct OnScreen {
    /// The member's id.
    pub id: u32,
    /// Its place.
    pub place: usize,
    /// Left, top, width, height (pixels).
    pub rect: [f32; 4],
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
    /// Left, top, width, height (pixels).
    pub rect: [f32; 4],
}

/// The shaders the island draws with: the built-in object look and a plain screen copy (the
/// sky is the island's own backdrop: [`backdrop`]). `lib` gives the shared include.
pub fn shaders(lib: &ShaderLibrary) -> ShaderSet {
    ShaderSet {
        include: Arc::new(lib.include.clone()),
        include_generation: lib.generation(),
        object: None,
        post: None,
    }
}

/// A stand-in for a Pokémon without a picture: a grey round body with two ears.
fn stand_in() -> Texture {
    picture("stand-in", 32, 34, |x, y| {
        let (u, v) = (x as f32 - 15.5, y as f32 - 21.0);
        let body = (u * u) / 196.0 + (v * v) / 144.0 < 1.0;
        let ear = y < 12
            && ((x as i32 - 8).abs() + (y as i32 - 4) / 2 < 4
                || (x as i32 - 23).abs() + (y as i32 - 4) / 2 < 4);
        if body || ear {
            [150, 150, 158, 255]
        } else {
            [0, 0, 0, 0]
        }
    })
}

/// A crop: a leafy bush with berries of its crop's colour (stand-in: Q23).
fn crop_picture(crop: u16) -> Texture {
    let berry = match crop % 4 {
        0 => [60, 110, 220],
        1 => [236, 120, 170],
        2 => [240, 200, 60],
        _ => [214, 70, 60],
    };
    picture(&format!("crop {crop}"), 15, 17, move |x, y| {
        let (u, v) = (x as f32 - 7.0, y as f32 - 9.0);
        let leaf = (u * u) / 49.0 + (v * v) / 64.0 < 1.0 && y < 16;
        let stem = (x == 7) && y >= 12;
        let b = [(4, 5), (10, 4), (7, 9), (3, 11), (11, 10)].iter().any(|&(bx, by)| {
            (x as i32 - bx).abs() <= 1
                && (y as i32 - by).abs() <= 1
                && (x as i32 - bx).abs() + (y as i32 - by).abs() <= 1
        });
        if b && leaf {
            [berry[0], berry[1], berry[2], 255]
        } else if leaf {
            let k = ((x + y) % 3) as u8 * 10;
            [52 + k, 128 + k, 56, 255]
        } else if stem {
            [96, 70, 40, 255]
        } else {
            [0, 0, 0, 0]
        }
    })
}

impl Island {
    /// Lays the island out from `layout` with `kit`'s parts, each species' picture read once
    /// with `picture(species, form)` (`None`: a stand-in, counted in
    /// [`Island::without_picture`]). Refuses a layout with problems ([`Layout::problems`]) and
    /// a decoration that doesn't fit (crate::island::place).
    pub fn new(
        layout: Layout,
        kit: Kit,
        mut picture: impl FnMut(u16, u8) -> Option<Texture>,
    ) -> Result<Island, String> {
        let problems = layout.problems();
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        let places = layout
            .places
            .iter()
            .enumerate()
            .map(|(i, p)| Place::new(i, p, &layout.stations, &kit))
            .collect::<Result<Vec<Place>, String>>()?;
        let fallback = Arc::new(stand_in());
        let mut pictures: HashMap<(u16, u8), Option<Arc<Texture>>> = HashMap::new();
        let mut residents = Vec::new();
        for (place, p) in places.iter().zip(&layout.places) {
            for (m, &(x, z)) in p.members.iter().zip(&place.spots) {
                let pic = pictures
                    .entry((m.species, m.form))
                    .or_insert_with(|| picture(m.species, m.form).map(Arc::new));
                residents.push(Placed {
                    place: place.index,
                    id: m.id,
                    species: m.species,
                    foot: [x * TILE_UNITS, 0.0, z * TILE_UNITS],
                    pic: pic.clone().unwrap_or_else(|| fallback.clone()),
                    stand_in: pic.is_none(),
                });
            }
        }
        let mut props = Vec::new();
        for place in &places {
            for f in &place.fixed {
                // a farm's crop: one on each inner tile of its plot
                let crop = f.station.and_then(|s| layout.stations.get(s)).and_then(|s| s.crop);
                if let Some(crop) = crop {
                    let pic = Arc::new(crop_picture(crop));
                    for j in 1..f.size.1.saturating_sub(1) {
                        for i in 1..f.size.0.saturating_sub(1) {
                            let foot = place.at((f.tile.0 + i, f.tile.1 + j), (1, 1));
                            props.push(Prop {
                                place: place.index,
                                foot,
                                pic: pic.clone(),
                                scale: CROP_SCALE,
                                sways: true,
                            });
                        }
                    }
                }
                if let Some(label) = &f.label {
                    let pic = Arc::new(font::sign(label));
                    // on the station's front edge, above it
                    let mut foot = place.at(f.tile, f.size);
                    foot[1] = f.high + 3.0;
                    foot[2] += f.size.1 as f32 * TILE_UNITS / 2.0;
                    props.push(Prop { place: place.index, foot, pic, scale: SIGN_SCALE, sways: false });
                }
            }
        }
        let models = places
            .iter()
            .map(|p| p.model(&kit))
            .chain([backdrop(area_of(&places))])
            .map(|m| ModelInstance { model: Arc::new(m), origin: [0.0; 3], params: ObjectParams::default() })
            .collect();
        Ok(Island { layout, kit, places, residents, props, models })
    }

    /// Pokémon drawn as the stand-in (no picture in the ROM).
    pub fn without_picture(&self) -> usize {
        self.residents.iter().filter(|r| r.stand_in).count()
    }

    /// Each place's model (plate, buildings, decorations), in the places' order, then the night
    /// sky under the island ([`backdrop`], always shown): upload once to
    /// [`crate::gl::Layer::Models`] (the frame's `shown` names the places by this order).
    ///
    /// They are built once, by [`Island::new`]: uploading them again (a lost GL context) builds
    /// nothing.
    pub fn models(&self) -> &[ModelInstance] {
        &self.models
    }

    /// Triangles in the places' models.
    pub fn triangles(&self) -> usize {
        let places = &self.models[..self.places.len()];
        places.iter().map(|m| m.model.meshes.iter().map(|x| x.indices.len() / 3).sum::<usize>()).sum()
    }

    /// Where the camera may look (world units: (min x, min z), (max x, max z)): over the places.
    pub fn area(&self) -> ([f32; 2], [f32; 2]) {
        area_of(&self.places)
    }

    /// Where the camera may go over this island, for pictures `size` pixels wide and high: its
    /// point over the places, zoomed out at most until the whole island fits.
    pub fn bounds(&self, size: (u32, u32)) -> Bounds {
        Bounds::of(self.area(), size.0.max(1) as f32 / size.1.max(1) as f32)
    }

    /// The camera over place `place` (place 0 if there's no such place), showing `zoom` world
    /// units from the middle to the top (clamped to `bounds`).
    pub fn over(&self, place: usize, zoom: f32, bounds: &Bounds) -> IsoCamera {
        let p = self.places.get(place).or(self.places.first());
        let (x, z) = p.map_or((0.0, 0.0), Place::middle);
        IsoCamera { target: [x * TILE_UNITS, 0.0, z * TILE_UNITS], zoom }.clamped(bounds)
    }

    /// A Pokémon's card at `t` seconds: its corners (crate::billboard's card, breathing, its top
    /// swaying) and its lift (a hop).
    fn pokemon_card(r: &Placed, t: f32, view: &View) -> ([V3; 4], f32) {
        let (w, h) = (r.pic.width as f32 * POKEMON_SCALE, r.pic.height as f32 * POKEMON_SCALE);
        let phase = hash01(r.id, 11) * std::f32::consts::TAU;
        let tau = std::f32::consts::TAU;
        let breath = 1.0 + BREATH * (t * tau / BREATH_SECS + phase).sin();
        let every = HOP_EVERY.0 + (HOP_EVERY.1 - HOP_EVERY.0) * hash01(r.id, 12);
        let into = (t + hash01(r.id, 13) * every).rem_euclid(every);
        let lift = if into < HOP_SECS { HOP * (into / HOP_SECS * std::f32::consts::PI).sin() } else { 0.0 };
        let mut c = card(r.foot, lift, w, h * breath, view);
        let sway = SWAY * (t * tau / SWAY_SECS + phase * 1.3).sin();
        sway_top(&mut c, sway);
        (c, lift)
    }

    /// A prop's card at `t`: crops lean a little in the wind; signs stand still.
    fn prop_card(p: &Prop, t: f32, view: &View) -> [V3; 4] {
        let (w, h) = (p.pic.width as f32 * p.scale, p.pic.height as f32 * p.scale);
        let mut c = card(p.foot, 0.0, w, h, view);
        if p.sways {
            let k = p.foot[0] * 0.013 + p.foot[2] * 0.021;
            sway_top(&mut c, 0.9 * (t * 1.6 + k).sin());
        }
        c
    }

    /// Which places a camera sees, into `out` (emptied first).
    fn shown_into(&self, cam: &GlCamera, out: &mut Vec<bool>) {
        out.clear();
        out.extend(self.places.iter().map(|p| {
            let (min, max) = p.bounds();
            in_view(cam, min, max)
        }));
    }

    /// Which places a camera sees.
    fn shown(&self, cam: &GlCamera) -> Vec<bool> {
        let mut out = Vec::with_capacity(self.places.len());
        self.shown_into(cam, &mut out);
        out
    }

    /// The frame `t` seconds in (the idle motion's clock), seen from `cam`, for a picture
    /// `size` pixels wide and high. Every card faces the view straight on
    /// ([`IsoCamera::view_at`]).
    pub fn frame(&self, t: f32, cam: &IsoCamera, size: (u32, u32)) -> IslandFrame {
        let mut scratch = FrameScratch::default();
        let camera = self.fill(t, cam, size, &mut scratch);
        IslandFrame { cards: scratch.cards, shown: scratch.shown, camera, options: night(t) }
    }

    /// Sends frame `t` (as [`Island::frame`]) to `scene`, which holds [`Island::models`] in
    /// [`Layer::Models`]: the places in view shown, the others hidden, the cards set. Returns
    /// the camera and options to draw it with (`GlScene::draw`, or a `Capture`). The caller keeps
    /// `scratch` between frames, so a frame allocates nothing once it has grown. The one way a
    /// host draws the island (the app's `duo_island_draw`, islandview).
    pub fn send_frame(
        &self,
        gl: &glow::Context,
        scene: &mut GlScene,
        scratch: &mut FrameScratch,
        t: f32,
        cam: &IsoCamera,
        size: (u32, u32),
    ) -> (GlCamera, DrawOptions) {
        let camera = self.fill(t, cam, size, scratch);
        for (i, &shown) in scratch.shown.iter().enumerate() {
            scene.set_shown(Layer::Models, i, shown);
        }
        scene.set_cards(gl, &scratch.cards);
        (camera, night(t))
    }

    /// Fills `scratch` with frame `t`'s places in view and cards; returns its camera.
    fn fill(&self, t: f32, cam: &IsoCamera, size: (u32, u32), scratch: &mut FrameScratch) -> GlCamera {
        let camera = cam.camera(size);
        self.shown_into(&camera, &mut scratch.shown);
        let (shown, cards) = (&scratch.shown, &mut scratch.cards);
        cards.clear();
        for p in self.props.iter().filter(|p| shown[p.place]) {
            let view = cam.view_at(p.foot);
            let c = Island::prop_card(p, t, &view);
            cards.push(upright_card(&p.pic, c, look_on_ground(&view, p.foot), [1.0; 3]));
        }
        for r in self.residents.iter().filter(|r| shown[r.place]) {
            let view = cam.view_at(r.foot);
            let (c, lift) = Island::pokemon_card(r, t, &view);
            let w = r.pic.width as f32 * POKEMON_SCALE;
            cards.extend(shadow_card(r.foot, shadow_radius(w, lift), self));
            cards.push(upright_card(&r.pic, c, look_on_ground(&view, r.foot), SHADE));
        }
        camera
    }

    /// What is under pixel (x, y) (from the top-left) of a `size` picture at `t`, seen from
    /// `cam`, taking the nearest thing the tap's ray meets:
    /// - the member whose picture it hits (on its drawn, not see-through, pixels, else on its
    ///   card at all: a tap between the ears still counts), unless a building, station, tree or
    ///   decoration stands in front of it;
    /// - the tile: of the thing it meets first (a roof gives the building's own tile), else of the
    ///   ground under the tap, with what stands there (for placing and picking up decorations,
    ///   picking stations: piece 4).
    pub fn pick(&self, t: f32, cam: &IsoCamera, size: (u32, u32), x: f32, y: f32) -> Pick {
        let (from, dir) = cam.ray(size, x, y);
        let shown = self.shown(&cam.camera(size));
        let thing = self.thing_hit(&shown, from, dir);
        let in_front = thing.map_or(f32::MAX, |(d, ..)| d);
        // (distance, member id) of the nearest hit so far: on drawn pixels, and on the card at all
        let mut solid: Option<(f32, u32)> = None;
        let mut any: Option<(f32, u32)> = None;
        for r in self.residents.iter().filter(|r| shown[r.place]) {
            let (c, _) = Island::pokemon_card(r, t, &cam.view_at(r.foot));
            let Some((d, u, v)) = hit_card(from, dir, &c) else { continue };
            if d >= in_front {
                continue;
            }
            let nearer = |best: Option<(f32, u32)>| best.is_none_or(|(bd, _)| d < bd);
            if nearer(any) {
                any = Some((d, r.id));
            }
            if opaque_at(&r.pic, u, v) && nearer(solid) {
                solid = Some((d, r.id));
            }
        }
        let tile = match thing {
            Some((_, place, taken, at)) => {
                let p = &self.places[place];
                let (tile, size) = p.footprint(taken, &self.kit);
                // the point's tile, inside the thing's footprint (a point on its far edge counts)
                let within = |a: f32, o: f32, lo: u16, n: u16| {
                    ((a / TILE_UNITS - o).floor().max(0.0) as u16).clamp(lo, lo + n.max(1) - 1)
                };
                let tx = within(at[0], p.origin.0, tile.0, size.0);
                let tz = within(at[2], p.origin.1, tile.1, size.1);
                Some(TileHit { place, tile: [tx, tz], taken: Some(taken) })
            }
            None => {
                let ground = cam.ground_under(size, x, y);
                let (gx, gz) = (ground[0] / TILE_UNITS, ground[2] / TILE_UNITS);
                self.places.iter().find(|p| p.contains(gx, gz)).map(|p| {
                    let tx = ((gx - p.origin.0).floor() as u16).min(p.size.0 - 1);
                    let tz = ((gz - p.origin.1).floor() as u16).min(p.size.1 - 1);
                    TileHit { place: p.index, tile: [tx, tz], taken: p.taken(tx, tz) }
                })
            }
        };
        Pick { member: solid.or(any).map(|(_, id)| id), tile }
    }

    /// The nearest standing thing (building, station, tree, decoration) of the places shown
    /// whose model the ray from `from` along `dir` meets: (distance, place, what, the point).
    /// Each thing's box (its footprint, as tall as its part) is tried first; only a ray through
    /// the box is tried against the part's own triangles, so a tap beside a tree's crown or
    /// over a fence still reaches what stands behind.
    fn thing_hit(&self, shown: &[bool], from: V3, dir: V3) -> Option<(f32, usize, Taken, V3)> {
        let mut best: Option<(f32, usize, Taken, V3)> = None;
        for p in self.places.iter().filter(|p| shown[p.index]) {
            let fixed = (0..p.fixed.len()).map(Taken::Fixed);
            let decorations = (0..p.decorations.len()).map(Taken::Decoration);
            for taken in fixed.chain(decorations) {
                let (part, turn) = match taken {
                    Taken::Fixed(i) => (self.kit.building(&p.fixed[i].part), 0),
                    Taken::Decoration(i) => {
                        let d = &p.decorations[i];
                        (self.kit.decoration(&d.kind), d.turn)
                    }
                };
                let Some(part) = part else { continue };
                let (tile, size) = p.footprint(taken, &self.kit);
                let mid = p.at(tile, size);
                let (hx, hz) = (size.0 as f32 * TILE_UNITS / 2.0, size.1 as f32 * TILE_UNITS / 2.0);
                let top = part.high + kit::LIFT;
                let (lo, hi) = ([mid[0] - hx, 0.0, mid[2] - hz], [mid[0] + hx, top, mid[2] + hz]);
                let Some(enter) = hit_box(from, dir, lo, hi) else { continue };
                if best.is_some_and(|(bd, ..)| bd <= enter) {
                    continue;
                }
                let Some(d) = hit_part(&part.model, mid, turn, from, dir) else { continue };
                if best.is_none_or(|(bd, ..)| d < bd) {
                    best = Some((d, p.index, taken, add(from, mul(dir, d))));
                }
            }
        }
        best
    }

    /// Everyone and every station on screen at `t` from `cam` (boxes in pixels from the
    /// top-left of a `size` picture); those wholly off it are left out.
    pub fn on_screen(
        &self,
        t: f32,
        cam: &IsoCamera,
        size: (u32, u32),
    ) -> (Vec<OnScreen>, Vec<StationOnScreen>) {
        let gl_cam = cam.camera(size);
        let shown = self.shown(&gl_cam);
        let members = self
            .residents
            .iter()
            .filter(|r| shown[r.place])
            .filter_map(|r| {
                let (c, _) = Island::pokemon_card(r, t, &cam.view_at(r.foot));
                Some(OnScreen { id: r.id, place: r.place, rect: box_on_screen(&gl_cam, size, &c)? })
            })
            .collect();
        let mut stations = Vec::new();
        for place in self.places.iter().filter(|p| shown[p.index]) {
            for f in &place.fixed {
                let (Some(station), Some(kind), Some(label)) = (f.station, f.kind, &f.label) else {
                    continue;
                };
                let t_ = TILE_UNITS;
                let mid = place.at(f.tile, f.size);
                let (hx, hz) = (f.size.0 as f32 * t_ / 2.0, f.size.1 as f32 * t_ / 2.0);
                // the station and the sign above it (as tall as the sign is wide, at most)
                let top = f.high + 3.0 + 13.0 * SIGN_SCALE;
                let corners: Vec<V3> = (0..8)
                    .map(|k| {
                        [
                            mid[0] + if k & 1 == 0 { -hx } else { hx },
                            if k & 2 == 0 { 0.0 } else { top },
                            mid[2] + if k & 4 == 0 { -hz } else { hz },
                        ]
                    })
                    .collect();
                if let Some(rect) = box_on_screen(&gl_cam, size, &corners) {
                    stations.push(StationOnScreen { station, kind, label: label.clone(), rect });
                }
            }
        }
        (members, stations)
    }
}

/// Where the camera may look over `places` (world units: (min x, min z), (max x, max z)).
fn area_of(places: &[Place]) -> ([f32; 2], [f32; 2]) {
    let t = TILE_UNITS;
    let x1 = places.iter().map(|p| p.origin.0 + p.size.0 as f32).fold(0.0, f32::max);
    let z1 = places.iter().map(|p| p.origin.1 + p.size.1 as f32).fold(0.0, f32::max);
    ([0.0, 0.0], [x1 * t, z1 * t])
}

/// How far under the island the night sky's backdrop lies, world units (under the plates'
/// sides, and inside every zoom's far plane: crate::island::camera::IsoCamera::reach).
pub const BACKDROP_Y: f32 = -200.0;

/// The night sky round the island: a big square under it, not lit, in a grid whose corners'
/// colours run from [`SKY`]'s top colour (north-west: the top of the screen) to its bottom
/// colour across the island and a little past it, with a sprinkle of stars. Orthographic: it
/// fills the screen behind the island at any zoom.
fn backdrop(area: ([f32; 2], [f32; 2])) -> crate::model::Model {
    use crate::model::{Material, Mesh, Model};
    const N: usize = 12;
    let ([x0, z0], [x1, z1]) = area;
    let (cx, cz) = ((x0 + x1) / 2.0, (z0 + z1) / 2.0);
    // big enough for the widest zoom of any island (a whole island fits the screen)
    let h = (x1 - x0).max(z1 - z0) * 3.0 + 3000.0;
    let span = (x1 - x0) + (z1 - z0) + 1600.0;
    let stars = picture("stars", 128, 128, |x, y| {
        let n = hash01((y * 128 + x) as u32, 33);
        if n > 0.9975 {
            [255, 255, 255, 255]
        } else if n > 0.995 {
            [190, 190, 220, 255]
        } else {
            [150, 150, 150, 255]
        }
    });
    // the screen's up is toward -x, -z: k = 0 at the top, 1 at the bottom (the stars' grey
    // background, 150, is divided out so the sky is SKY's colours)
    let colour = |x: f32, z: f32| {
        let k = (((x - cx) + (z - cz)) / span + 0.5).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| (a + (b - a) * k) / (150.0 / 255.0);
        [mix(SKY.0[0], SKY.1[0]), mix(SKY.0[1], SKY.1[1]), mix(SKY.0[2], SKY.1[2]), 1.0]
    };
    let mut mesh = Mesh { material: 0, ..Default::default() };
    for j in 0..=N {
        for i in 0..=N {
            let (u, v) = (i as f32 / N as f32, j as f32 / N as f32);
            let (x, z) = (cx - h + 2.0 * h * u, cz - h + 2.0 * h * v);
            mesh.positions.push([x, BACKDROP_Y, z]);
            mesh.normals.push([0.0, 1.0, 0.0]);
            mesh.uvs.push([u * 2.0 * h / 1200.0, v * 2.0 * h / 1200.0]);
            mesh.colors.push(colour(x, z));
        }
    }
    let w = (N + 1) as u32;
    for j in 0..N as u32 {
        for i in 0..N as u32 {
            let k = j * w + i;
            mesh.indices.extend_from_slice(&[k, k + w, k + w + 1, k, k + w + 1, k + 1]);
        }
    }
    let material = Material { name: "night".into(), texture: Some(0), ..Default::default() };
    Model { meshes: vec![mesh], materials: vec![material], textures: vec![stars] }
}

/// Moves a card's top corners (2 and 3) `by` world units along its own bottom edge.
fn sway_top(c: &mut [V3; 4], by: f32) {
    let along = norm(sub(c[1], c[0]));
    c[2] = add(c[2], mul(along, by));
    c[3] = add(c[3], mul(along, by));
}

/// Where the ray from `eye` along `dir` meets a card (corners bottom-left, bottom-right,
/// top-right, top-left; a parallelogram): (distance, u across 0..1 from the left, v up 0..1
/// from the bottom), or `None` when it misses or the card is behind.
pub fn hit_card(eye: V3, dir: V3, c: &[V3; 4]) -> Option<(f32, f32, f32)> {
    let (e1, e2) = (sub(c[1], c[0]), sub(c[3], c[0]));
    let n = cross(e1, e2);
    let denom = dot(n, dir);
    if denom.abs() < 1e-8 {
        return None;
    }
    let d = dot(n, sub(c[0], eye)) / denom;
    if d <= 0.0 {
        return None;
    }
    let p = sub(add(eye, mul(dir, d)), c[0]);
    // p = u e1 + v e2: solve the 2 × 2 system of its dot products with e1 and e2
    let (a, b, cc) = (dot(e1, e1), dot(e1, e2), dot(e2, e2));
    let (pe1, pe2) = (dot(p, e1), dot(p, e2));
    let det = a * cc - b * b;
    if det.abs() < 1e-8 {
        return None;
    }
    let u = (pe1 * cc - pe2 * b) / det;
    let v = (pe2 * a - pe1 * b) / det;
    ((0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some((d, u, v))
}

/// Where the ray from `from` along `dir` first meets a part's triangles, the part standing at
/// `at` turned `turn` quarter turns (as crate::island::place's builder puts it): its distance.
fn hit_part(m: &crate::model::Model, at: V3, turn: u8, from: V3, dir: V3) -> Option<f32> {
    // the ray in the part's own frame: moved back from `at` and turned back
    let (s, c) = (turn as f32 * std::f32::consts::FRAC_PI_2).sin_cos();
    let back = |v: V3| [c * v[0] - s * v[2], v[1], s * v[0] + c * v[2]];
    let (o, d) = (back(sub(from, at)), back(dir));
    let mut best: Option<f32> = None;
    for mesh in &m.meshes {
        for t in mesh.indices.as_chunks::<3>().0 {
            let corner = |k: usize| mesh.positions.get(t[k] as usize).copied();
            let (Some(a), Some(b), Some(cc)) = (corner(0), corner(1), corner(2)) else { continue };
            if let Some(h) = hit_triangle(o, d, a, b, cc) {
                best = Some(best.map_or(h, |x: f32| x.min(h)));
            }
        }
    }
    best
}

/// Where the ray from `o` along `d` meets the triangle (a, b, c), either side: its distance
/// (Möller and Trumbore's test).
pub fn hit_triangle(o: V3, d: V3, a: V3, b: V3, c: V3) -> Option<f32> {
    let (e1, e2) = (sub(b, a), sub(c, a));
    let p = cross(d, e2);
    let det = dot(e1, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let s = sub(o, a);
    let u = dot(s, p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = cross(s, e1);
    let v = dot(d, q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = dot(e2, q) * inv;
    (t > 0.0).then_some(t)
}

/// Where the ray from `from` along `dir` enters the box (min `lo`, max `hi`): its distance, or
/// `None` when it misses or the box is behind (the slab test: the ray's stretch inside each
/// axis's pair of planes, overlapped).
pub fn hit_box(from: V3, dir: V3, lo: V3, hi: V3) -> Option<f32> {
    let (mut enter, mut leave) = (f32::MIN, f32::MAX);
    for k in 0..3 {
        if dir[k].abs() < 1e-9 {
            if from[k] < lo[k] || from[k] > hi[k] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[k] - from[k]) / dir[k], (hi[k] - from[k]) / dir[k]);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    (enter <= leave && leave > 0.0).then_some(enter.max(0.0))
}

/// True when the picture's texel at (u across, v up from the bottom) is drawn.
fn opaque_at(pic: &Texture, u: f32, v: f32) -> bool {
    let x = ((u * pic.width as f32) as usize).min(pic.width.saturating_sub(1));
    let y = (((1.0 - v) * pic.height as f32) as usize).min(pic.height.saturating_sub(1));
    pic.rgba.get((y * pic.width + x) * 4 + 3).is_some_and(|&a| a > 0)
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

/// The island's light: the night sky's colour behind everything (the backdrop covers it), no
/// fog, the built-in look.
fn night(t: f32) -> DrawOptions {
    DrawOptions {
        clear: [SKY.0[0], SKY.0[1], SKY.0[2], 1.0],
        time: t,
        fog: None,
        params_override: Some(ObjectParams::default()),
        ..DrawOptions::default()
    }
}

/// The island is one ground for feet and shadows: level (y = 0) on every place, nothing between.
impl Ground for Island {
    fn tile(&self, x: i32, z: i32) -> Option<Tile> {
        let (cx, cz) = (x as f32 + 0.5, z as f32 + 0.5);
        self.places.iter().any(|p| p.contains(cx, cz)).then(|| Tile::new(0, collision::FLOOR))
    }
    fn height(&self, x: i32, z: i32) -> Option<f32> {
        self.ground_at(x as f32 + 0.5, z as f32 + 0.5)
    }
    fn ground_at(&self, x: f32, z: f32) -> Option<f32> {
        self.places.iter().any(|p| p.contains(x, z)).then_some(0.0)
    }
}

#[cfg(test)]
mod tests;
