//! The Pocket Dimension island's C API (`duo_island_*`, docs/POCKET_DIMENSION.md "Built: the
//! island renderer (piece 3)"): the app hands over what the island shows (a layout as JSON,
//! made from the rules crate with [`layout_of`]) and the ROM bytes it already holds; the island
//! is built from the game's own models and pictures read from them (flyview's island kit) with
//! the Pokémon as billboards of their battle pictures, and drawn by Map Studio's renderer
//! (`mapstudio/crates/flyview`) into whatever framebuffer the app has bound. Nothing made from
//! the ROM is written anywhere; the ROM isn't copied. Shaped like `duo_opening_*`
//! (src/opening.rs): read it first.
//!
//! ```c
//! DuoIsland* i = duo_island_load(rom, rom_len, layout_json, NULL, "…/shaders");  // a thread reads
//! while (duo_island_status(i) == 0) show(duo_island_progress(i));             // 0-100
//! // on the thread whose OpenGL context is current (3.3 core / 4.1 core / GLES 3):
//! duo_island_gl_init(i, get_proc_address, user);
//! every frame: bind the framebuffer; duo_island_draw(i, t, w, h);
//!              char* s = duo_island_state(i, t, w, h);     // the camera, who and what is where
//! a drag:  duo_island_pan(i, w, h, dx, dy);                // the ground under the finger follows it
//! a pinch: duo_island_zoom(i, w, h, factor, x, y);         // about the point between the fingers
//! a tap:   char* p = duo_island_pick(i, t, w, h, x, y);    // the Pokémon and the tile under it
//! the context went away: duo_island_gl_lost(i); later duo_island_gl_init on the new one
//! duo_island_gl_free(i);                                   // context current
//! duo_island_free(i);
//! ```
//!
//! **No ROM** (`rom` null, `len` 0): the island is drawn with the kit's stand-in shapes and every
//! Pokémon as the grey stand-in (the phone's timing, tests).
//!
//! **The camera** is the handle's: isometric, fixed at 45° and looking down 35°
//! (flyview::island::camera). It starts showing the whole island; the gestures move it; each
//! call that gives a size keeps it inside the island for that size.
//!
//! **Threads**, **the ROM's bytes** and **the JSON**: as `duo_opening_*`. The JSON of
//! `duo_island_info`, `duo_island_state` and `duo_island_pick` is the [`IslandInfo`], [`IslandState`] and
//! [`IslandPick`] structs below, written by serde (a test pins the keys).

use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

use duo_pocket::{MonBytes, Pocket, Stat, island::Work};
use flyview::battlers::BattleSprites;
use flyview::gl::shaders::ShaderLibrary;
use flyview::gl::{GlScene, Layer, ShaderSet, Target};
use flyview::glow;
use flyview::island::camera::{Bounds, IsoCamera};
use flyview::island::kit::{Kit, KitFile};
use flyview::island::layout::{
    CAPACITY_MAX, Layout, PlaceKind, PlaceLayout, Resident, StationKind, StationLayout,
};
use flyview::island::place::Taken;
use flyview::island::{FrameScratch, Island, Pick};
use serde::Serialize;

use super::worker::{DuoGlLoader, RomBytes, Stages, Worker, gl_context, report, size_of};
use super::{arg, set_error, to_c};

/// The last species with a battle picture in a Duotone ROM (#650–721 are our fan sprites,
/// docs/SPRITE_AI.md). Past it, and for species 0, the grey stand-in is drawn.
pub const SPECIES_MAX: u16 = 721;

/// The last species of the base game: a ROM without our fan sprites has the Egg, cutscene
/// pictures and forms past it in the battle sprites' archive (flyview::battlers).
pub const BASE_SPECIES_MAX: u16 = 649;

/// The species names' file in `a/0/0/2` (as engine/ondevice reads it).
const SPECIES_NAMES: usize = 90;

/// The last species whose battle picture `rom` has: [`SPECIES_MAX`] in a Duotone build,
/// [`BASE_SPECIES_MAX`] in a ROM without our fan sprites. Told apart by the species names: the
/// base game's list goes on with "Egg" right after #649 (a Duotone build's with Chespin).
fn species_max<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>) -> u16 {
    let names =
        rom.narc_view("a/0/0/2").ok().and_then(|n| n.file(SPECIES_NAMES).map(duo_ondevice::text::lines));
    let first_egg = names.and_then(|n| n.iter().position(|name| name == "Egg"));
    match first_egg {
        Some(at) if at > usize::from(SPECIES_MAX) => SPECIES_MAX,
        _ => BASE_SPECIES_MAX,
    }
}

/// An island as C sees it (opaque).
pub struct DuoIsland {
    /// The island being built, then built (freeing the handle stops the worker and waits).
    worker: Worker<Loaded>,
    /// Its GPU side (after `duo_island_gl_init`).
    gpu: Option<Gpu>,
    /// Where it is seen from (`None` until a call gives a size: then the whole island).
    camera: Option<IsoCamera>,
}

/// What the worker makes.
struct Loaded {
    island: Island,
    shaders: ShaderSet,
    /// `duo_island_info`'s JSON, made once.
    info: String,
}

/// The GPU side: the app's GL functions and what we uploaded.
struct Gpu {
    gl: glow::Context,
    scene: GlScene,
    /// The frame's lists, kept between frames (no allocation per frame).
    scratch: FrameScratch,
}

/// Starts building an island: what `layout` (JSON: flyview::island::layout, made with
/// [`layout_of`]) shows, from the ROM at `rom` (`len` bytes, the whole ROM as the emulator holds
/// it; null and 0: the stand-ins) with the kit `kit` (a kit file's JSON, as
/// src/pocket/island_kit.json; null: that built-in file), the shaders' shared include from the
/// folder `shader_dir` (the app's `shaders/`). The layout and kit are checked at once (null on a
/// bad one, a bad argument, a kit without a ROM, or a `shader_dir` that isn't a folder:
/// [`super::duo_last_error`]); the island is built on a thread of its own (a decoration that
/// doesn't fit fails there: [`duo_island_error`]). Free with [`duo_island_free`].
///
/// # Safety
/// `rom` is null (with `len` 0) or points at `len` readable bytes that stay valid and unchanged
/// until [`duo_island_status`] has returned something other than 0 or the island is freed.
/// `layout` and `shader_dir` are NUL-terminated strings; `kit` is null or one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_load(
    rom: *const u8,
    len: usize,
    layout: *const c_char,
    kit: *const c_char,
    shader_dir: *const c_char,
) -> *mut DuoIsland {
    // SAFETY: passed on from our caller's promise.
    let (Some(layout), Some(shader_dir)) =
        (unsafe { arg(layout, "layout") }, unsafe { arg(shader_dir, "shader_dir") })
    else {
        return ptr::null_mut();
    };
    // SAFETY: null or a NUL-terminated string (our caller's promise).
    let kit = if kit.is_null() { None } else { Some(unsafe { arg(kit, "kit") }) };
    let shader_dir = PathBuf::from(shader_dir);
    let checked = (|| -> Result<(Layout, Option<KitFile>), String> {
        if !shader_dir.is_dir() {
            return Err(format!("shader_dir {} isn't a folder", shader_dir.display()));
        }
        if rom.is_null() != (len == 0) {
            return Err("rom and len: both null and 0 (the stand-ins) or neither".into());
        }
        let kit = match kit {
            None => None,
            Some(None) => return Err("kit isn't text".into()),
            Some(Some(_)) if rom.is_null() => return Err("a kit is read from a ROM: no ROM given".into()),
            Some(Some(k)) => Some(KitFile::parse(k)?),
        };
        Ok((Layout::parse(layout)?, kit))
    })();
    let (layout, kit) = match checked {
        Ok(c) => c,
        Err(e) => {
            set_error(e);
            return ptr::null_mut();
        }
    };
    // SAFETY: null, or `len` readable bytes that stay put until the worker has ended (our
    // caller's promise: until `duo_island_status` has joined it, or `duo_island_free` has).
    let bytes = (!rom.is_null()).then(|| unsafe { RomBytes::new(rom, len) });
    // Rust note: the closure must use `bytes` whole (a `move` closure takes what it names), so
    // that `RomBytes`'s `Send` promise is what moves it to the worker's thread.
    let worker = Worker::start("duo-island", move |stages| {
        load(bytes.as_ref().map(RomBytes::bytes), layout, kit, &shader_dir, stages)
    });
    match worker {
        Ok(worker) => Box::into_raw(Box::new(DuoIsland { worker, gpu: None, camera: None })),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// The worker's job: the kit's models and pictures, the Pokémon's pictures, the island.
fn load(
    rom: Option<&[u8]>,
    layout: Layout,
    kit: Option<KitFile>,
    shader_dir: &Path,
    stages: &Stages,
) -> Result<Loaded, String> {
    let shaders = flyview::island::shaders(&ShaderLibrary::open(Some(shader_dir.to_path_buf())));
    stages.reached(10)?;
    let island = match rom {
        None => Island::new(layout, Kit::stand_ins(), |_, _| None)?,
        Some(rom) => {
            let rom = ndsfs::Rom::from_bytes(rom).map_err(|e| format!("the ROM: {e}"))?;
            let kit = match kit {
                Some(file) => Kit::read(&rom, &file)?,
                None => Kit::read_default(&rom)?,
            };
            stages.reached(60)?;
            let sprites = BattleSprites::read(&rom)?;
            let last = species_max(&rom);
            stages.reached(70)?;
            // (Island::new also builds every place's model, here on the loading thread)
            Island::new(layout, kit, |species, _form| {
                (1..=last).contains(&species).then(|| sprites.front(species)).flatten()
            })?
        }
    };
    stages.reached(90)?;
    let info = serde_json::to_string(&IslandInfo::of(&island, rom.is_none())).map_err(|e| e.to_string())?;
    Ok(Loaded { island, shaders, info })
}

/// The layout of what `pocket` holds (its places and members, its island's stations; no
/// decorations yet: the rules don't keep them), each member's species and form read from its
/// record with `species` (the game data reader's; `None`: drawn as the grey stand-in). Rust
/// only for now: piece 4 adds the C call that makes the layout from the store the app holds.
pub fn layout_of(pocket: &Pocket, species: impl Fn(&MonBytes) -> Option<(u16, u8)>) -> Layout {
    let store = pocket.store();
    let places = store
        .places()
        .iter()
        .enumerate()
        .map(|(i, p)| PlaceLayout {
            kind: match p.kind {
                duo_pocket::types::PlaceKind::Meadow => PlaceKind::Meadow,
            },
            // (a place the rules made bigger than the view lays out shows as the biggest it does)
            capacity: p.capacity.min(CAPACITY_MAX),
            members: store
                .members()
                .iter()
                .filter(|m| usize::from(m.place) == i)
                .map(|m| {
                    let (species, form) = species(&m.mon).unwrap_or((0, 0));
                    Resident { id: m.id.0, species, form }
                })
                .collect(),
            decorations: Vec::new(),
        })
        .collect();
    // no island yet (before the Pocket Key): no stations
    let stations = pocket.island().map_or_else(Vec::new, |island| {
        island
            .stations()
            .iter()
            .map(|s| match &s.work {
                Work::Farm { crop, .. } => StationLayout { kind: StationKind::Farm, crop: *crop, stat: None },
                Work::Mine { .. } => StationLayout { kind: StationKind::Mine, crop: None, stat: None },
                Work::Bench { .. } => StationLayout { kind: StationKind::Bench, crop: None, stat: None },
                Work::Machine { stat } => StationLayout {
                    kind: StationKind::Machine,
                    crop: None,
                    stat: Some(stat_name(*stat).into()),
                },
            })
            .collect()
    });
    Layout { places, stations }
}

/// A stat's name in the layout (flyview::island::layout::StationLayout::stat).
fn stat_name(stat: Stat) -> &'static str {
    match stat {
        Stat::Hp => "hp",
        Stat::Attack => "attack",
        Stat::Defense => "defense",
        Stat::Speed => "speed",
        Stat::SpAtk => "sp_atk",
        Stat::SpDef => "sp_def",
    }
}

// ---- the JSON (the contract with the app: a test pins every key) -------------------------------

/// `duo_island_info`: what was built (for logs and tests).
#[derive(Serialize)]
pub struct IslandInfo {
    /// Places, Pokémon, stations and decorations shown.
    pub places: usize,
    /// See `places`.
    pub members: usize,
    /// See `places`.
    pub stations: usize,
    /// See `places`.
    pub decorations: usize,
    /// Pokémon drawn as the grey stand-in (no picture read).
    pub without_picture: usize,
    /// Triangles in the places' models.
    pub triangles: usize,
    /// `rom` (the game's models and pictures) or `stand_ins` (no ROM given).
    pub kit: &'static str,
    /// The kit's parts drawn as stand-ins (flyview::island::kit::Part::stand_in: our own
    /// shapes where the game has nothing that fits, listed in docs/POCKET_DIMENSION.md; all of
    /// them with no ROM).
    pub stand_in_parts: Vec<String>,
    /// What of the kit couldn't be read from the ROM (drawn as stand-ins instead; for the log).
    pub kit_problems: Vec<String>,
}

impl IslandInfo {
    fn of(island: &Island, no_rom: bool) -> IslandInfo {
        IslandInfo {
            places: island.places.len(),
            members: island.residents.len(),
            stations: island.layout.stations.len(),
            decorations: island.places.iter().map(|p| p.decorations.len()).sum(),
            without_picture: island.without_picture(),
            triangles: island.triangles(),
            kit: if no_rom { "stand_ins" } else { "rom" },
            stand_in_parts: island.kit.stand_in_parts().into_iter().map(String::from).collect(),
            kit_problems: island.kit.problems.clone(),
        }
    }
}

/// `duo_island_state`: the camera, and who and what is on screen.
#[derive(Serialize)]
pub struct IslandState {
    /// The time asked for (seconds: the idle motion's clock).
    pub t: f32,
    /// Where it's seen from.
    pub camera: IslandCamera,
    /// The Pokémon on screen.
    pub members: Vec<IslandMember>,
    /// The stations on screen.
    pub stations: Vec<IslandStation>,
}

/// The camera in [`IslandState`].
#[derive(Serialize)]
pub struct IslandCamera {
    /// The ground point in the middle of the screen (world units: x, z).
    pub target: [f32; 2],
    /// Half the screen's height in world units (smaller = nearer).
    pub zoom: f32,
    /// The nearest it may come.
    pub zoom_min: f32,
    /// The farthest it may go (the whole island on screen).
    pub zoom_max: f32,
}

/// A Pokémon on screen.
#[derive(Serialize)]
pub struct IslandMember {
    /// Its member id (the store's).
    pub id: u32,
    /// Its place's number.
    pub place: usize,
    /// Its box in pixels from the picture's top-left: left, top, width, height.
    pub rect: [f32; 4],
}

/// A station on screen.
#[derive(Serialize)]
pub struct IslandStation {
    /// Its number (the island's order).
    pub station: usize,
    /// `farm`, `mine`, `bench`, `machine`.
    pub kind: &'static str,
    /// The words on its sign.
    pub label: String,
    /// The box round it and its sign, as `IslandMember::rect`.
    pub rect: [f32; 4],
}

/// `duo_island_pick`: what a tap hit.
#[derive(Serialize)]
pub struct IslandPick {
    /// The member whose picture is under the tap, else null.
    pub member: Option<u32>,
    /// The tile of ground under it, else null (off the places).
    pub tile: Option<IslandTile>,
}

/// The tile in [`IslandPick`].
#[derive(Serialize)]
pub struct IslandTile {
    /// Its place's number.
    pub place: usize,
    /// The tile from the place's north-west corner (as a decoration's `tile`).
    pub tile: [u16; 2],
    /// What stands there, else null.
    pub taken: Option<IslandTaken>,
}

/// What stands on a picked tile, told apart by `what`.
///
/// Rust note: `#[serde(tag = "what")]` writes the variant's name into a `"what"` field beside
/// its own fields (`{"what":"station","station":0,"kind":"farm"}`).
#[derive(Serialize)]
#[serde(tag = "what", rename_all = "snake_case")]
pub enum IslandTaken {
    /// A building that isn't a station (`house`, `well`) or a tree (`tree`).
    Building {
        /// The kit's part.
        part: String,
    },
    /// A station.
    Station {
        /// Its number.
        station: usize,
        /// `farm`, `mine`, `bench`, `machine`.
        kind: &'static str,
    },
    /// A decoration.
    Decoration {
        /// Its index in its place's `decorations` in the layout.
        index: usize,
        /// Its kind.
        kind: String,
    },
}

impl IslandPick {
    fn of(island: &Island, pick: Pick) -> IslandPick {
        let tile = pick.tile.map(|hit| {
            let place = &island.places[hit.place];
            let taken = hit.taken.map(|t| match t {
                Taken::Fixed(i) => {
                    let f = &place.fixed[i];
                    match (f.station, f.kind) {
                        (Some(station), Some(kind)) => IslandTaken::Station { station, kind: kind.name() },
                        _ => IslandTaken::Building { part: f.part.clone() },
                    }
                }
                Taken::Decoration(index) => {
                    IslandTaken::Decoration { index, kind: place.decorations[index].kind.clone() }
                }
            });
            IslandTile { place: hit.place, tile: hit.tile, taken }
        });
        IslandPick { member: pick.member, tile }
    }
}

/// serde's text of `value`, as a C string (null and the error on a failure).
fn json_to_c(value: &impl Serialize) -> *mut c_char {
    match serde_json::to_string(value) {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

// ---- the handle -----------------------------------------------------------------------------

/// The island and its camera for a `size` picture, kept inside the island (the whole island
/// the first time). `None` (and an error) until loaded.
///
/// Rust note: this takes the handle's two fields, not the handle (`&mut DuoIsland`), so that a
/// caller can still borrow its third (`gpu`) beside what it returns: a method on the handle
/// would borrow all of it.
fn seen<'a>(
    worker: &'a mut Worker<Loaded>,
    camera: &'a mut Option<IsoCamera>,
    size: (u32, u32),
) -> Option<(&'a mut Loaded, &'a mut IsoCamera, Bounds)> {
    let Some(l) = worker.loaded() else {
        set_error("the island isn't loaded");
        return None;
    };
    let bounds = l.island.bounds(size);
    let cam = camera.get_or_insert_with(|| IsoCamera::whole(&bounds));
    *cam = cam.clamped(&bounds);
    Some((l, cam, bounds))
}

/// Converts the C pointer back to a reference (None for null).
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
unsafe fn island<'a>(i: *mut DuoIsland) -> Option<&'a mut DuoIsland> {
    // SAFETY: the caller's promise.
    unsafe { i.as_mut() }
}

/// How far loading is, 0–100 (-1 for null).
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_progress(i: *const DuoIsland) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { i.as_ref() }.map_or(-1, |i| i.worker.progress())
}

/// 0 still loading, 1 ready, -1 failed (or null). Anything but 0 means the loading thread has
/// ended (it is joined first), so the ROM's bytes may go.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_status(i: *mut DuoIsland) -> c_int {
    // SAFETY: the caller's promise.
    unsafe { island(i) }.map_or(-1, |i| i.worker.status())
}

/// Why loading failed (null while loading or after success). Free with
/// [`super::duo_string_free`].
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_error(i: *mut DuoIsland) -> *mut c_char {
    // SAFETY: the caller's promise.
    match unsafe { island(i) }.and_then(|i| i.worker.error()) {
        Some(e) => to_c(e.to_owned()),
        None => ptr::null_mut(),
    }
}

/// What was built, as JSON ([`IslandInfo`]); null until ready. Free with [`super::duo_string_free`].
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_info(i: *mut DuoIsland) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(l) = (unsafe { island(i) }).and_then(|i| i.worker.loaded()) else { return ptr::null_mut() };
    to_c(l.info.clone())
}

/// Gets the OpenGL functions through `loader` and uploads the island's models (once). 0 = done,
/// -1 = not ready, no loader, a GPU side already there (`duo_island_gl_free` or
/// `duo_island_gl_lost` first), or an upload failed ([`super::duo_last_error`]).
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`]. An OpenGL context (3.3 core or newer,
/// or GLES 3) is current on this thread, and `loader` returns its functions (or null) for any
/// name; `user` is passed to it as it is.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_gl_init(
    i: *mut DuoIsland,
    loader: DuoGlLoader,
    user: *mut c_void,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    if i.gpu.is_some() {
        set_error("already set up: duo_island_gl_free (same context) or duo_island_gl_lost first");
        return -1;
    }
    let Some(l) = i.worker.loaded() else {
        set_error("the island isn't loaded");
        return -1;
    };
    // SAFETY: the context is current and `loader` returns its functions (the caller's promise).
    let Some(gl) = (unsafe { gl_context(loader, user) }) else { return -1 };
    let mut scene = GlScene::default();
    // built by the loading thread (Island::new): only uploaded here, and again after a lost context
    scene.upload(&gl, Layer::Models, l.island.models());
    let result = report(&mut scene);
    i.gpu = Some(Gpu { gl, scene, scratch: FrameScratch::default() });
    result
}

/// Draws the island `t` seconds in (the idle motion's clock) into the framebuffer bound now,
/// `w` × `h` pixels (all of it: the viewport is set). Only the places in view are drawn. 0 =
/// drawn, -1 = not set up, a bad size, or something failed in this call
/// ([`super::duo_last_error`]).
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`]; the context [`duo_island_gl_init`]
/// was called with is current on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_draw(i: *mut DuoIsland, t: f32, w: c_int, h: c_int) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    let Some(size) = size_of(w, h) else { return -1 };
    let Some(gpu) = i.gpu.as_mut() else {
        set_error("duo_island_gl_init first");
        return -1;
    };
    let Some((l, cam, _)) = seen(&mut i.worker, &mut i.camera, size) else { return -1 };
    // the pictures stay on the GPU (the card layer): only their corners go each frame
    let (camera, options) = l.island.send_frame(&gpu.gl, &mut gpu.scene, &mut gpu.scratch, t, cam, size);
    let whole = [0, 0, w, h];
    gpu.scene.draw(&gpu.gl, &camera, &l.shaders, &options, Target { viewport: whole, scissor: whole });
    report(&mut gpu.scene)
}

/// The island `t` seconds in, for a picture `w` × `h` pixels, as JSON ([`IslandState`]): the camera,
/// the Pokémon and the stations on screen with their boxes. Null until ready or on a bad size
/// ([`super::duo_last_error`]). Free with [`super::duo_string_free`].
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_state(i: *mut DuoIsland, t: f32, w: c_int, h: c_int) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return ptr::null_mut() };
    let Some(size) = size_of(w, h) else { return ptr::null_mut() };
    let Some((l, cam, bounds)) = seen(&mut i.worker, &mut i.camera, size) else { return ptr::null_mut() };
    let (members, stations) = l.island.on_screen(t, cam, size);
    json_to_c(&IslandState {
        t,
        camera: IslandCamera {
            target: [cam.target[0], cam.target[2]],
            zoom: cam.zoom,
            zoom_min: flyview::island::camera::ZOOM_MIN,
            zoom_max: bounds.zoom_max,
        },
        members: members
            .into_iter()
            .map(|m| IslandMember { id: m.id, place: m.place, rect: m.rect })
            .collect(),
        stations: stations
            .into_iter()
            .map(|s| IslandStation { station: s.station, kind: s.kind.name(), label: s.label, rect: s.rect })
            .collect(),
    })
}

/// What is under pixel (`x`, `y`) (from the top-left) of a `w` × `h` picture at `t`, as JSON
/// ([`IslandPick`]): the Pokémon whose picture is there, and the tile of ground with what stands on
/// it. Null until ready or on a bad size. Free with [`super::duo_string_free`].
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_pick(
    i: *mut DuoIsland,
    t: f32,
    w: c_int,
    h: c_int,
    x: f32,
    y: f32,
) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return ptr::null_mut() };
    let Some(size) = size_of(w, h) else { return ptr::null_mut() };
    let Some((l, cam, _)) = seen(&mut i.worker, &mut i.camera, size) else { return ptr::null_mut() };
    let pick = l.island.pick(t, cam, size, x, y);
    json_to_c(&IslandPick::of(&l.island, pick))
}

/// A drag of (`dx`, `dy`) pixels on a `w` × `h` picture: the ground under the finger follows it
/// (kept inside the island). 0 = moved, -1 = not ready or a bad size.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_pan(i: *mut DuoIsland, w: c_int, h: c_int, dx: f32, dy: f32) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    let Some(size) = size_of(w, h) else { return -1 };
    let Some((_, cam, bounds)) = seen(&mut i.worker, &mut i.camera, size) else { return -1 };
    *cam = cam.pan(size, dx, dy, &bounds);
    0
}

/// A pinch about pixel (`x`, `y`) of a `w` × `h` picture: `factor` > 1 comes nearer (the
/// fingers apart), < 1 goes back; the ground under (`x`, `y`) stays there (kept inside the
/// island's zooms). 0 = done, -1 = not ready, a bad size or a `factor` not above 0.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_zoom(
    i: *mut DuoIsland,
    w: c_int,
    h: c_int,
    factor: f32,
    x: f32,
    y: f32,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    let Some(size) = size_of(w, h) else { return -1 };
    if !(factor > 0.0 && factor.is_finite()) {
        set_error(format!("factor {factor}: above 0"));
        return -1;
    }
    let Some((_, cam, bounds)) = seen(&mut i.worker, &mut i.camera, size) else { return -1 };
    *cam = cam.zoom_at(size, factor, x, y, &bounds);
    0
}

/// Shows the whole island again (for a `w` × `h` picture). 0 = done, -1 = not ready or a bad
/// size.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_whole(i: *mut DuoIsland, w: c_int, h: c_int) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    let Some(size) = size_of(w, h) else { return -1 };
    let Some((_, cam, bounds)) = seen(&mut i.worker, &mut i.camera, size) else { return -1 };
    *cam = IsoCamera::whole(&bounds);
    0
}

/// Frees what [`duo_island_gl_init`] put on the GPU (null, or nothing there, is ignored).
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`]; the context `duo_island_gl_init`
/// was called with is current on this thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_gl_free(i: *mut DuoIsland) {
    // SAFETY: the caller's promise (a live pointer).
    if let Some(mut gpu) = unsafe { island(i) }.and_then(|i| i.gpu.take()) {
        gpu.scene.destroy(&gpu.gl);
    }
}

/// Forgets the GPU side without any GL call, for a context that has gone away (its objects
/// went with it). Then [`duo_island_gl_init`] on the new context. Null is ignored.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_gl_lost(i: *mut DuoIsland) {
    // SAFETY: the caller's promise.
    if let Some(i) = unsafe { island(i) } {
        // the GL names are only numbers: dropping them frees nothing (and must not, here)
        drop(i.gpu.take());
    }
}

/// Frees an island (null is ignored). If it's still loading, it tells the worker to stop and
/// waits for it (at most the stage it is in). Call [`duo_island_gl_free`] first (with the
/// context current): what is still on the GPU then is left there (it goes with the context).
///
/// # Safety
/// `i` is null or came from [`duo_island_load`] and wasn't freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_free(i: *mut DuoIsland) {
    if i.is_null() {
        return;
    }
    // SAFETY: it came from Box::into_raw in duo_island_load and is freed only once. Dropping it
    // drops its worker, which stops the loading thread and waits for it.
    drop(unsafe { Box::from_raw(i) });
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_pocket::catalog::Catalog;
    use duo_pocket::mon::{Dex, MON_BYTES, MonFacts};
    use duo_pocket::{Context, Limits, Type};

    /// A pretend reader: a record's first two bytes are its species, its third the form.
    struct Pretend;

    impl Dex for Pretend {
        fn read(&self, mon: &MonBytes) -> Option<MonFacts> {
            let species = u16::from_le_bytes([mon[0], mon[1]]);
            (species != 0).then_some(MonFacts {
                species,
                form: mon[2],
                types: [Type::NORMAL, Type::NORMAL],
                base_exp: 60,
                level: 5,
                exp: 125,
                banked: 0,
                evs: [0; 6],
            })
        }
        fn write(&self, _: &mut MonBytes, _: &MonFacts) {}
        fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
            u32::from(level).pow(3)
        }
        fn bank_unit(&self) -> u32 {
            32
        }
    }

    fn record(species: u16, form: u8) -> MonBytes {
        let mut m = [0u8; MON_BYTES];
        m[..2].copy_from_slice(&species.to_le_bytes());
        m[2] = form;
        m
    }

    #[test]
    fn a_pocket_becomes_the_layout_it_shows() {
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: Limits { level_cap: 20, ev_ceiling: 252, badges: 1 },
        };
        let mut pocket = Pocket::new();
        let pika = pocket.admit(record(25, 0), &ctx).unwrap();
        let rotom = pocket.admit(record(479, 2), &ctx).unwrap();
        // before the Pocket Key: the store's one meadow, no stations
        let read = |m: &MonBytes| Pretend.read(m).map(|f| (f.species, f.form));
        let before = layout_of(&pocket, read);
        assert_eq!(before.places.len(), 1);
        assert_eq!(before.places[0].capacity, 16);
        assert!(before.stations.is_empty());
        let ids: Vec<(u32, u16, u8)> =
            before.places[0].members.iter().map(|m| (m.id, m.species, m.form)).collect();
        assert_eq!(ids, [(pika.0, 25, 0), (rotom.0, 479, 2)]);
        // the island open: its four stations, the machine's stat by its layout name
        pocket.open_island(0, 0, Stat::SpAtk).unwrap();
        let after = layout_of(&pocket, read);
        let kinds: Vec<StationKind> = after.stations.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, StationKind::ALL);
        assert_eq!(after.stations[3].stat.as_deref(), Some("sp_atk"));
        assert!(after.problems().is_empty(), "{:?}", after.problems());
        assert_eq!(after.stations[3].label(), "SP. ATK MACHINE");
    }

    #[test]
    fn a_base_rom_shows_no_picture_past_649_and_a_duotone_build_up_to_721() {
        let built = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build/Duotone.nds");
        let built = std::env::var_os("DUOTONE_BUILT_ROM").map_or(built, PathBuf::from);
        let base = std::env::var_os("DUOTONE_BASE_ROM").map(PathBuf::from);
        let mut checked = 0;
        for (path, want) in [(Some(built), SPECIES_MAX), (base, BASE_SPECIES_MAX)] {
            let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) else { continue };
            let rom = ndsfs::Rom::from_bytes(&bytes[..]).unwrap();
            assert_eq!(species_max(&rom), want);
            checked += 1;
        }
        if checked == 0 {
            eprintln!("no ROM (DUOTONE_BASE_ROM, DUOTONE_BUILT_ROM or build/Duotone.nds): skipped");
        }
    }

    #[test]
    fn every_stat_has_a_name_the_layout_takes() {
        for stat in Stat::ALL {
            let s =
                StationLayout { kind: StationKind::Machine, crop: None, stat: Some(stat_name(stat).into()) };
            assert_ne!(s.label(), "MACHINE", "{stat:?}");
        }
    }

    #[test]
    fn a_record_that_does_not_read_is_the_stand_in() {
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: Limits { level_cap: 20, ev_ceiling: 252, badges: 1 },
        };
        let mut pocket = Pocket::new();
        pocket.admit(record(25, 0), &ctx).unwrap();
        let layout = layout_of(&pocket, |_| None);
        assert_eq!(layout.places[0].members[0].species, 0);
        let island = Island::new(layout, Kit::stand_ins(), |_, _| None).unwrap();
        assert_eq!(island.without_picture(), 1);
    }
}
