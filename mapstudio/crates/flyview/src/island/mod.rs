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
//! - [`font`]: the signs' little font; [`labels`]: the signs drawn at a fixed size on screen.
//! - [`effects`]: what the app marks on the Pokémon (faded, selected with a flashing outline, a
//!   poof when one lands).
//! - [`ray`]: rays against cards, parts and boxes (picking).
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
//! // (the app's land is the land file's, duo_pocket_data::land::built_in(catalog); here a small one)
//! let land = duo_pocket::LandPlan::stand_in();
//! let mut island = Island::new(layout, Kit::read_default(rom)?, land, |species, _form| sprites.front(species))?;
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

pub mod animated;
mod away;
pub mod camera;
pub mod effects;
pub mod font;
pub mod kit;
pub mod labels;
pub mod land;
pub mod layout;
pub mod models;
mod on_screen;
pub mod pick;
pub mod place;
pub mod ray;
mod shapes;
pub mod walk;

use crate::billboard::{card, look_on_ground, shadow_card, shadow_radius, upright_card, View};
use crate::gl::shaders::ShaderLibrary;
use crate::gl::{DrawOptions, GlCamera, GlScene, Layer, ModelInstance, ObjectParams, ShaderSet};
use crate::ground::Ground;
use crate::model::{collision, CardShape, PictureMesh, Texture, Tile, TILE_UNITS};
use crate::vec3::{add, mul, norm, sub, V3};
use away::{held_by_places, jobs, pick_walk, walk_of};
use camera::{in_view, Bounds, IsoCamera};
use effects::Effects;
use kit::Kit;
use labels::{Label, LaidOut};
use layout::Layout;
pub use on_screen::{MachineOnScreen, OnScreen, PlaceOnScreen, Seen, StationOnScreen};
pub use pick::{GroundHit, ObstacleHit, Pick, TileHit};
use place::{hash01, picture, Place};
pub use ray::{hit_box, hit_card, hit_triangle};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// World units per pixel of a Pokémon's battle picture (Pikachu ≈ 2 tiles tall).
pub const POKEMON_SCALE: f32 = 0.7;
/// Where a sign's label is anchored: this many world units above its station's top.
pub const SIGN_ABOVE: f32 = 3.0;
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

/// A route's dots' radius, world units (piece 4c-2: the dotted path between its ends).
pub const ROUTE_DOT: f32 = 2.5;

/// How a faded Pokémon is drawn ([`Island::set_faded`]: one on its way to or from the party):
/// see-through, a little darker.
pub const FADED: [f32; 4] = [0.8, 0.8, 0.85, 0.45];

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
    /// Where it stands, as a remembered spot would say it (1/[`place::SPOT_PER_TILE`] tiles from
    /// its place's north-west corner): the spot it was given, or where it was moved off a covered
    /// one, or its automatic spot.
    pub spot: [u16; 2],
    /// It stands on an automatic spot (the layout gave it none): the app may remember it
    /// (piece 4b-4).
    pub auto: bool,
    /// Away from home on a job (one at a time, as the rules have it): clearing a tile (piece
    /// 4c-1), working a machine or carrying along a route (4c-2).
    pub away: Away,
}

/// Where a Pokémon is when not at home.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Away {
    #[default]
    Home,
    /// Clearing the land's tile (it stands beside it: [`land::Land::worker_at`]).
    Clearing([u16; 2]),
    /// Working machine `id` (it stands beside it).
    Machine(u16),
    /// Carrying along a route (it walks: [`walk::Walk`]).
    Walking(walk::Walk),
    /// Picking a plant and carrying its fruit to a crate (4c-3b: [`layout::PickWalk`]); home
    /// again when the walks no longer say it.
    Picking(walk::Walk),
}

/// A crop standing in a place, leaning in the wind.
#[derive(Clone, Debug)]
struct Prop {
    place: usize,
    foot: V3,
    pic: Arc<Texture>,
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
    /// Crops.
    props: Vec<Prop>,
    /// The stations' signs (drawn at a fixed size on screen: [`labels`]).
    labels: Vec<Label>,
    /// The land: its plan and what has been cleared (crate::island::land).
    land: land::Land,
    /// The obstacles' chunks and their boxes (their models follow the plate in `models`).
    chunks: Vec<(duo_pocket::land::Rect, (V3, V3))>,
    /// Each place's model, then the night sky, the land's plate, its chunks of obstacles, the
    /// machines' still model and each moving kind's pieces (once per kind): built once (by
    /// [`Island::new`]: on the loading thread), uploaded as they are.
    models: Vec<ModelInstance>,
    /// The machines whose models move ([`animated`]: their pieces placed every frame by
    /// [`Island::send_frame`]).
    animated: animated::Animated,
    /// What the app marks on the Pokémon: faded, selected, poofs ([`effects`]).
    effects: Effects,
    /// The frame time it was first advanced to after it was made or last told where the
    /// carriers are ([`Island::set_walks`]): their walks count from it ([`walk::Walk`]).
    walked_from: Option<f32>,
}

/// What a host keeps between frames to draw the island ([`Island::send_frame`]): the frame's
/// lists, refilled each frame without allocating once they have grown.
#[derive(Default)]
pub struct FrameScratch {
    cards: Vec<PictureMesh>,
    shown: Vec<bool>,
    chunks: Vec<bool>,
    labels: Vec<LaidOut>,
    /// The moving machines' pieces and their places.
    animated: animated::DrawScratch,
}

/// One frame of the island.
pub struct IslandFrame {
    /// The cards (Pokémon and their shadows and outlines, crops, poofs, then the signs' labels)
    /// of the places in view, for
    /// [`crate::gl::GlScene::set_cards`].
    pub cards: Vec<PictureMesh>,
    /// Which places are in view (index = the place's model in [`Island::models`]).
    pub shown: Vec<bool>,
    /// Which chunks of the land's obstacles are in view ([`Island::chunk_model`] gives each one's
    /// model's index).
    pub chunks: Vec<bool>,
    /// The moving machines' pieces: each piece's model and its places in `placements` (one per
    /// machine of its kind in view: none, drawn nowhere).
    pub pieces: Vec<animated::PieceDraw>,
    /// Where the pieces are drawn (world ← piece, column-major), piece by piece.
    pub placements: Vec<[f32; 16]>,
    /// The camera.
    pub camera: GlCamera,
    /// The sky and light.
    pub options: DrawOptions,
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
    /// Lays the island out from `layout` on the land `plan` (crate::island::land; with the forest
    /// the layout carries, F19: [`layout::LandLayout::forest`]) with `kit`'s parts, each species'
    /// picture read once with `picture(species, form)` (`None`: a stand-in, counted in
    /// [`Island::without_picture`]). Refuses a layout with problems
    /// ([`Layout::problems`]), a place the land has no area for, and a decoration that doesn't
    /// fit (crate::island::place).
    pub fn new(
        layout: Layout,
        kit: Kit,
        plan: duo_pocket::LandPlan,
        mut picture: impl FnMut(u16, u8) -> Option<Texture>,
    ) -> Result<Island, String> {
        let problems = layout.problems();
        if !problems.is_empty() {
            return Err(problems.join("; "));
        }
        let land = land::Land::new(plan, layout.land.forest.clone(), &layout.land.cleared)
            .with_machines(&layout.land.machines)
            .with_seen(&layout.land.seen);
        let mut places = layout
            .places
            .iter()
            .enumerate()
            .map(|(i, p)| Place::new(i, p, &layout.stations, &kit, &land))
            .collect::<Result<Vec<Place>, String>>()?;
        if let Some(first) = places.first_mut() {
            first.keep_for(&layout.stations_to_come, &kit);
        }
        let held = |t| held_by_places(&places, t);
        let away = jobs(&layout, &land, &held);
        let fallback = Arc::new(stand_in());
        let mut pictures: HashMap<(u16, u8), Option<Arc<Texture>>> = HashMap::new();
        let mut residents = Vec::new();
        for (place, p) in places.iter().zip(&layout.places) {
            for (m, stand) in p.members.iter().zip(&place.stands) {
                let job = away.get(&m.id).copied().unwrap_or_default();
                let pic = pictures
                    .entry((m.species, m.form))
                    .or_insert_with(|| picture(m.species, m.form).map(Arc::new));
                let tex = pic.clone().unwrap_or_else(|| fallback.clone());
                let (x, z) = match job {
                    Away::Clearing(tile) => {
                        let worker_high = tex.height as f32 * POKEMON_SCALE;
                        land.worker_at(tile, land::clearing_side(&land, &kit, tile, worker_high))
                    }
                    Away::Machine(id) => land
                        .machines()
                        .iter()
                        .find(|(mid, _)| *mid == id)
                        .map_or(stand.at, |(_, r)| land.beside(*r, &held)),
                    Away::Walking(w) | Away::Picking(w) => w.at(0.0),
                    Away::Home => stand.at,
                };
                residents.push(Placed {
                    place: place.index,
                    id: m.id,
                    species: m.species,
                    foot: [x * TILE_UNITS, 0.0, z * TILE_UNITS],
                    pic: tex,
                    stand_in: pic.is_none(),
                    spot: place.spot_of(stand.at),
                    auto: stand.auto,
                    away: job,
                });
            }
        }
        let mut props = Vec::new();
        let mut labels = Vec::new();
        for place in &places {
            for f in &place.fixed {
                // a farm's crop: one on each inner tile of its plot
                let crop = f.station.and_then(|s| layout.stations.get(s)).and_then(|s| s.crop);
                if let Some(crop) = crop {
                    let pic = Arc::new(crop_picture(crop));
                    for j in 1..f.size.1.saturating_sub(1) {
                        for i in 1..f.size.0.saturating_sub(1) {
                            let foot = place.at((f.tile.0 + i, f.tile.1 + j), (1, 1));
                            props.push(Prop { place: place.index, foot, pic: pic.clone() });
                        }
                    }
                }
                if let (Some(label), Some(station)) = (&f.label, f.station) {
                    let pic = Arc::new(font::sign(label));
                    // on the station's front edge, above it
                    let mut anchor = place.at(f.tile, f.size);
                    anchor[1] = f.high + SIGN_ABOVE;
                    anchor[2] += f.size.1 as f32 * TILE_UNITS / 2.0;
                    labels.push(Label { place: place.index, station, anchor, pic });
                }
            }
        }
        let chunks: Vec<_> = land.chunks().into_iter().map(|c| (c, land.chunk_bounds(&kit, c))).collect();
        let mut models: Vec<ModelInstance> = places
            .iter()
            .map(|p| p.model(&kit))
            .chain([backdrop(land.area()), land.plate(&kit)])
            .chain(chunks.iter().map(|&(c, _)| land.chunk_model(&kit, c)))
            .chain([land.machines_model(&kit, &layout.land)])
            .map(|m| ModelInstance { model: Arc::new(m), origin: [0.0; 3], params: ObjectParams::default() })
            .collect();
        // each moving kind's pieces after them, once (placed every frame: send_frame)
        let (animated, pieces) = animated::Animated::new(&kit, &layout.land, models.len());
        models.extend(pieces);
        Ok(Island {
            layout,
            kit,
            places,
            residents,
            props,
            labels,
            land,
            chunks,
            models,
            animated,
            effects: Effects::default(),
            walked_from: None,
        })
    }

    /// The members drawn faded from now on ([`FADED`]): those on their way somewhere (the app's
    /// party strip, docs/POCKET_DIMENSION.md "4b's decisions" 3). Ids the island doesn't hold
    /// are kept and do nothing.
    pub fn set_faded(&mut self, ids: HashSet<u32>) {
        self.effects.set_faded(ids);
    }

    /// The members drawn faded.
    pub fn faded(&self) -> &HashSet<u32> {
        self.effects.faded()
    }

    /// The members drawn with the flashing white outline from now on (the card's Pokémon, the
    /// controller's focus: docs/POCKET_DIMENSION.md "Plan: piece 4b-3"). Ids the island doesn't
    /// hold are kept and do nothing.
    pub fn set_selected(&mut self, ids: HashSet<u32>) {
        self.effects.set_selected(ids, &self.residents);
    }

    /// The members drawn outlined.
    pub fn selected(&self) -> &HashSet<u32> {
        self.effects.selected()
    }

    /// The members drawn with the blue outline from now on: the island Pokémon a carried party
    /// Pokémon would swap with (piece 4b-4; over a white selection). Ids the island doesn't hold
    /// are kept and do nothing.
    pub fn set_swap(&mut self, ids: HashSet<u32>) {
        self.effects.set_swap(ids, &self.residents);
    }

    /// The members drawn with the blue outline.
    pub fn swap(&self) -> &HashSet<u32> {
        self.effects.swap()
    }

    /// The controller's ground marker as [`Island::set_marker`] was given it (`None`: hidden).
    pub fn marker(&self) -> Option<(usize, [u16; 2])> {
        let (place, at) = self.effects.marker()?;
        Some((place, self.places.get(place)?.spot_of((at[0] / TILE_UNITS, at[2] / TILE_UNITS))))
    }

    /// Shows the controller's ground marker at `at` of place `place` (as [`GroundHit`] says
    /// them), or hides it (`None`, or a place the island doesn't have).
    pub fn set_marker(&mut self, marker: Option<(usize, [u16; 2])>) {
        let at = marker.and_then(|(place, at)| {
            let (x, z) = self.places.get(place)?.world_of(at);
            Some((place, [x * TILE_UNITS, 0.0, z * TILE_UNITS]))
        });
        self.effects.set_marker(at);
    }

    /// Asks for a poof on member `id` (a Pokémon landing): it starts at the next
    /// [`Island::advance`] if the member is here and not faded, else it is dropped ([`effects`]).
    /// The app asks once the island has the Pokémon where it landed.
    pub fn poof(&mut self, id: u32) {
        self.effects.poof(id);
    }

    /// Where the carriers and pickers are now, as the rules say ([`layout::Walks`]: the app
    /// sends them as the island's clock steps, review B1): each walks on from there at the next
    /// frame. A route not in the list, one the layout doesn't have, or a walk whose numbers don't
    /// make sense keeps its walk; its carrier changing needs a new layout (a store change). A
    /// picker the walks no longer name is home again. Returns how many walks were set.
    pub fn set_walks(&mut self, walks: &layout::Walks) -> usize {
        let mut set = 0;
        for w in walks.routes.iter().filter(|w| w.sound()) {
            let Some(r) = self.layout.land.routes.iter().find(|r| r.id == w.id) else { continue };
            let held = |t| held_by_places(&self.places, t);
            let (Some(carrier), walk) = (r.carrier, walk_of(r, &self.land, &held, Some(w))) else { continue };
            if let Some(res) = self.residents.iter_mut().find(|p| p.id == carrier) {
                res.away = Away::Walking(walk);
                let (x, z) = walk.at(0.0);
                res.foot = [x * TILE_UNITS, 0.0, z * TILE_UNITS];
                set += 1;
            }
        }
        let held = |t| held_by_places(&self.places, t);
        let picks: Vec<(u32, walk::Walk)> = walks
            .picks
            .iter()
            .filter(|w| w.sound())
            .map(|w| (w.member, pick_walk(w, &self.land, &held)))
            .collect();
        let homes = self.homes();
        for res in &mut self.residents {
            let picking = picks.iter().find(|(m, _)| *m == res.id).map(|(_, w)| *w);
            let (x, z) = match (picking, res.away) {
                (Some(w), Away::Home | Away::Picking(_)) => {
                    res.away = Away::Picking(w);
                    set += 1;
                    w.at(0.0)
                }
                (None, Away::Picking(_)) => {
                    res.away = Away::Home;
                    homes
                        .get(&res.id)
                        .copied()
                        .unwrap_or((res.foot[0] / TILE_UNITS, res.foot[2] / TILE_UNITS))
                }
                _ => continue,
            };
            res.foot = [x * TILE_UNITS, 0.0, z * TILE_UNITS];
        }
        self.walked_from = None;
        set
    }

    /// What the machines are doing (by id), as the rules say: from the next frame each plays its
    /// state's clip ([`animated`]), with nothing built again. An id the layout doesn't have, or a
    /// state it already has, is passed over. A machine whose look in its new state is another
    /// kit part ([`Kit::machine_look`]) can't change here: the answer says to build the island
    /// again from a layout with the new states.
    pub fn set_machine_states(&mut self, states: &[(u16, layout::MachineState)]) -> animated::StatesApplied {
        let mut out = animated::StatesApplied::Live;
        for &(id, state) in states {
            let Some(m) = self.layout.land.machines.iter_mut().find(|m| m.id == id) else { continue };
            if m.state == state {
                continue;
            }
            // the same kit part (not an equal one) in both states: only its clip changes
            let same = match (self.kit.machine_look(&m.kind, m.state), self.kit.machine_look(&m.kind, state))
            {
                (Some(old), Some(new)) => std::ptr::eq(old, new),
                (old, new) => old.is_none() && new.is_none(),
            };
            if !same {
                out = animated::StatesApplied::NeedsRebuild;
                continue;
            }
            m.state = state;
            self.animated.set_state(id, state);
        }
        out
    }

    /// The machines whose models move.
    pub fn animated(&self) -> &animated::Animated {
        &self.animated
    }

    /// Each resident's own stand (where it is when home), by member id.
    fn homes(&self) -> HashMap<u32, (f32, f32)> {
        self.places
            .iter()
            .zip(&self.layout.places)
            .flat_map(|(place, p)| p.members.iter().zip(&place.stands).map(|(m, s)| (m.id, s.at)))
            .collect()
    }

    /// Moves the poofs on to frame time `t` ([`effects::Effects::advance`]).
    /// [`Island::send_frame`] calls it; a host drawing with [`Island::frame`] calls it first.
    pub fn advance(&mut self, t: f32) {
        // the carriers walk on (from where the layout saw them, by the time since it was made)
        let since = t - *self.walked_from.get_or_insert(t);
        for r in &mut self.residents {
            if let Away::Walking(w) | Away::Picking(w) = r.away {
                let (x, z) = w.at(since);
                r.foot = [x * TILE_UNITS, 0.0, z * TILE_UNITS];
            }
        }
        self.effects.advance(t, &self.residents);
    }

    /// The marks on the Pokémon: faded, selected, the poofs playing.
    pub fn effects(&self) -> &Effects {
        &self.effects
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

    /// Triangles in the land's chunks of obstacles (all of them).
    pub fn land_triangles(&self) -> usize {
        let chunks = &self.models[self.chunk_model(0)..];
        chunks.iter().map(|m| m.model.meshes.iter().map(|x| x.indices.len() / 3).sum::<usize>()).sum()
    }

    /// Where the camera may look (world units: (min x, min z), (max x, max z)): over the places.
    pub fn area(&self) -> ([f32; 2], [f32; 2]) {
        self.land.area()
    }

    /// The land shown: its plan and what has been cleared.
    pub fn land(&self) -> &land::Land {
        &self.land
    }

    /// The model index (in [`Island::models`]) of chunk `k` of the land's obstacles.
    pub fn chunk_model(&self, k: usize) -> usize {
        self.places.len() + 2 + k
    }

    /// Where the camera may go over this island, for pictures `size` pixels wide and high: its
    /// point over the places, zoomed out at most until the whole island fits.
    pub fn bounds(&self, size: (u32, u32)) -> Bounds {
        Bounds::of(self.area(), size.0.max(1) as f32 / size.1.max(1) as f32)
    }

    /// Where the camera starts for a `size` picture (piece 4c-1: the land is much bigger than a
    /// Place): over the first Place, zoomed to show it whole (the whole land is a zoom out away).
    pub fn opening(&self, size: (u32, u32)) -> IsoCamera {
        let bounds = self.bounds(size);
        let Some(p) = self.places.first() else { return IsoCamera::whole(&bounds) };
        let t = TILE_UNITS;
        let (x0, z0) = (p.origin.0 * t, p.origin.1 * t);
        let rect = ([x0, z0], [x0 + f32::from(p.size.0) * t, z0 + f32::from(p.size.1) * t]);
        let fit = Bounds::of(rect, size.0.max(1) as f32 / size.1.max(1) as f32).zoom_max;
        self.over(0, fit, &bounds)
    }

    /// The camera over place `place` (place 0 if there's no such place), showing `zoom` world
    /// units from the middle to the top (clamped to `bounds`).
    pub fn over(&self, place: usize, zoom: f32, bounds: &Bounds) -> IsoCamera {
        let p = self.places.get(place).or(self.places.first());
        let (x, z) = p.map_or((0.0, 0.0), Place::middle);
        IsoCamera { target: [x * TILE_UNITS, 0.0, z * TILE_UNITS], zoom }.clamped(bounds)
    }

    /// A Pokémon's card at `t` seconds, `scale` times its size (a pop: [`effects::pop_scale`]):
    /// its corners (crate::billboard's card, breathing, its top swaying) and its lift (a hop).
    fn pokemon_card(r: &Placed, t: f32, view: &View, scale: f32) -> ([V3; 4], f32) {
        let k = POKEMON_SCALE * scale;
        let (w, h) = (r.pic.width as f32 * k, r.pic.height as f32 * k);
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

    /// A crop's card at `t`: it leans a little in the wind.
    fn prop_card(p: &Prop, t: f32, view: &View) -> [V3; 4] {
        let (w, h) = (p.pic.width as f32 * CROP_SCALE, p.pic.height as f32 * CROP_SCALE);
        let mut c = card(p.foot, 0.0, w, h, view);
        let k = p.foot[0] * 0.013 + p.foot[2] * 0.021;
        sway_top(&mut c, 0.9 * (t * 1.6 + k).sin());
        c
    }

    /// Member `r`'s card at `t` from `cam` (with its pop, if it is popping in).
    fn member_card(&self, r: &Placed, t: f32, cam: &IsoCamera) -> ([V3; 4], f32) {
        Island::pokemon_card(r, t, &cam.view_at(r.foot), self.effects.scale(r.id, t))
    }

    /// Which places a camera sees, into `out` (emptied first).
    fn shown_into(&self, cam: &GlCamera, out: &mut Vec<bool>) {
        out.clear();
        out.extend(self.places.iter().map(|p| {
            let (min, max) = p.bounds();
            in_view(cam, min, max)
        }));
    }

    /// Which chunks of obstacles a camera sees, into `out` (emptied first).
    fn chunks_into(&self, cam: &GlCamera, out: &mut Vec<bool>) {
        out.clear();
        out.extend(self.chunks.iter().map(|(_, (min, max))| in_view(cam, *min, *max)));
    }

    /// A Pokémon is drawn and can be tapped: its place is in view, or (one clearing a tile, away
    /// from its place) its own spot is.
    pub(super) fn resident_shown(&self, r: &Placed, shown: &[bool], cam: &GlCamera) -> bool {
        match r.away {
            Away::Home => shown[r.place],
            _ => {
                let h = r.pic.height as f32 * POKEMON_SCALE;
                in_view(cam, sub(r.foot, [h, 0.0, h]), add(r.foot, [h, h * 1.5, h]))
            }
        }
    }

    /// Which places a camera sees.
    fn shown(&self, cam: &GlCamera) -> Vec<bool> {
        let mut out = Vec::with_capacity(self.places.len());
        self.shown_into(cam, &mut out);
        out
    }

    /// The frame `t` seconds in (the idle motion's clock), seen from `cam`, for a picture
    /// `size` pixels wide and high. Every card faces the view straight on
    /// ([`IsoCamera::view_at`]). The poofs are as of the last [`Island::advance`].
    pub fn frame(&self, t: f32, cam: &IsoCamera, size: (u32, u32)) -> IslandFrame {
        let mut scratch = FrameScratch::default();
        let camera = self.fill(t, cam, size, &mut scratch);
        IslandFrame {
            cards: scratch.cards,
            shown: scratch.shown,
            chunks: scratch.chunks,
            pieces: scratch.animated.pieces,
            placements: scratch.animated.placements,
            camera,
            options: night(t),
        }
    }

    /// Sends frame `t` (as [`Island::frame`]) to `scene`, which holds [`Island::models`] in
    /// [`Layer::Models`]: the places in view shown, the others hidden, the cards set. Returns
    /// the camera and options to draw it with (`GlScene::draw`, or a `Capture`). The caller keeps
    /// `scratch` between frames, so a frame allocates nothing once it has grown. The one way a
    /// host draws the island (the app's `duo_island_draw`, islandview). It moves the poofs on to
    /// `t` first ([`Island::advance`]).
    pub fn send_frame(
        &mut self,
        gl: &glow::Context,
        scene: &mut GlScene,
        scratch: &mut FrameScratch,
        t: f32,
        cam: &IsoCamera,
        size: (u32, u32),
    ) -> (GlCamera, DrawOptions) {
        self.advance(t);
        let camera = self.fill(t, cam, size, scratch);
        for (i, &shown) in scratch.shown.iter().enumerate() {
            scene.set_shown(Layer::Models, i, shown);
        }
        for (k, &shown) in scratch.chunks.iter().enumerate() {
            scene.set_shown(Layer::Models, self.chunk_model(k), shown);
        }
        let a = &scratch.animated;
        for p in &a.pieces {
            scene.set_placements(Layer::Models, p.model, &a.placements[p.placements.clone()]);
        }
        scene.set_cards(gl, &scratch.cards);
        (camera, night(t))
    }

    /// Fills `scratch` with frame `t`'s places in view and cards; returns its camera.
    fn fill(&self, t: f32, cam: &IsoCamera, size: (u32, u32), scratch: &mut FrameScratch) -> GlCamera {
        let camera = cam.camera(size);
        self.shown_into(&camera, &mut scratch.shown);
        self.chunks_into(&camera, &mut scratch.chunks);
        self.animated.draws_into(t, &camera, &mut scratch.animated);
        let (shown, cards) = (&scratch.shown, &mut scratch.cards);
        cards.clear();
        for p in self.props.iter().filter(|p| shown[p.place]) {
            let view = cam.view_at(p.foot);
            let c = Island::prop_card(p, t, &view);
            cards.push(upright_card(&p.pic, c, look_on_ground(&view, p.foot), [1.0; 3]));
        }
        // the routes: a dotted path on the ground between their ends, a dot a tile (piece 4c-2)
        for r in &self.layout.land.routes {
            let (a, b) = (r.from, r.to);
            let steps = u32::from(a[0].abs_diff(b[0])).max(u32::from(a[1].abs_diff(b[1]))).max(1);
            for k in 0..=steps {
                let f = k as f32 / steps as f32;
                let at =
                    |p: u16, q: u16| (f32::from(p) + 0.5 + (f32::from(q) - f32::from(p)) * f) * TILE_UNITS;
                let foot = [at(a[0], b[0]), 0.0, at(a[1], b[1])];
                cards.extend(shadow_card(foot, ROUTE_DOT, self));
            }
        }
        for r in self.residents.iter().filter(|r| self.resident_shown(r, shown, &camera)) {
            let view = cam.view_at(r.foot);
            let scale = self.effects.scale(r.id, t);
            let (c, lift) = Island::pokemon_card(r, t, &view, scale);
            let w = r.pic.width as f32 * POKEMON_SCALE * scale;
            cards.extend(shadow_card(r.foot, shadow_radius(w, lift), self));
            let mut card = upright_card(&r.pic, c, look_on_ground(&view, r.foot), SHADE);
            // Rust note: matching on `&mut card.shape` binds `color` and `normal` as `&mut`s into it.
            if let CardShape::Upright { color, normal, .. } = &mut card.shape {
                // the outline first: the Pokémon's own texels then cover its inside
                cards.extend(self.effects.outline_card(r, &c, *normal, t));
                if self.effects.faded().contains(&r.id) {
                    *color = FADED; // (under 1 alpha: drawn in the translucent pass)
                }
            }
            cards.push(card);
        }
        let (_, right, up) = cam.axes();
        self.effects.poof_cards(t, shown, right, up, cards);
        self.effects.marker_cards(t, cam.zoom, shown, cards);
        // the signs last, in front of everything
        labels::lay_out(&self.labels, shown, &camera, size, &mut scratch.labels);
        for l in &scratch.labels {
            cards.push(labels::card(&self.labels[l.label], l.rect, cam, size));
        }
        camera
    }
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

/// The island's light: the night sky's colour behind everything (the backdrop covers it), no
/// fog, the built-in look.
fn night(t: f32) -> DrawOptions {
    DrawOptions {
        clear: [SKY.0[0], SKY.0[1], SKY.0[2], 1.0],
        time: t,
        fog: None,
        params_override: Some(ObjectParams::default()),
        wind: [1.0, 0.0],
        ..DrawOptions::default()
    }
}

/// The island is one ground for feet and shadows: level (y = 0) on every place, nothing between.
/// The ground is level over the whole land, its obstacles' tiles included (they stand on it).
impl Ground for Island {
    fn tile(&self, x: i32, z: i32) -> Option<Tile> {
        self.ground_at(x as f32 + 0.5, z as f32 + 0.5).map(|_| Tile::new(0, collision::FLOOR))
    }
    fn height(&self, x: i32, z: i32) -> Option<f32> {
        self.ground_at(x as f32 + 0.5, z as f32 + 0.5)
    }
    fn ground_at(&self, x: f32, z: f32) -> Option<f32> {
        self.land.tile_at((x, z)).map(|_| 0.0)
    }
}

#[cfg(test)]
mod tests;
