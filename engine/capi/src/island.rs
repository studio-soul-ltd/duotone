//! The Pocket Dimension island's C API (`duo_island_*`, docs/POCKET_DIMENSION.md "Built: the
//! island renderer (piece 3)"): the app hands over what the island shows (a layout as JSON,
//! made from the rules crate with [`layout_of`]) and a lease on the cart's ROM bytes
//! ([`super::rom_lease`]: read only while the island is built, never after the cart goes); the island
//! is built from the game's own models and pictures read from them (flyview's island kit) with
//! the Pokémon as billboards of their battle pictures, and drawn by Map Studio's renderer
//! (`mapstudio/crates/flyview`) into whatever framebuffer the app has bound. Nothing made from
//! the ROM is written anywhere; the ROM isn't copied. Shaped like `duo_opening_*`
//! (src/opening.rs): read it first.
//!
//! ```c
//! DuoIsland* i = duo_island_load(cart_lease, layout_json, NULL, "…/shaders");    // a thread reads
//! while (duo_island_status(i) == 0) show(duo_island_progress(i));             // 0-100
//! // on the thread whose OpenGL context is current (3.3 core / 4.1 core / GLES 3):
//! duo_island_gl_init(i, get_proc_address, user);
//! every frame: bind the framebuffer; duo_island_draw(i, t, w, h);
//!              char* s = duo_island_state(i, t, w, h);     // the camera, who and what is where
//! a drag:  duo_island_pan(i, w, h, dx, dy);                // the ground under the finger follows it
//! a pinch: duo_island_zoom(i, w, h, factor, x, y);         // about the point between the fingers
//! a tap:   char* p = duo_island_pick(i, t, w, h, x, y, -1); // the Pokémon and the tile under it
//! marks:   duo_island_fade / duo_island_select / duo_island_swap(i, ids, n);  // see-through / white / blue outline
//!          duo_island_marker(i, place, x, z);              // the ground marker (place < 0: none)
//! a drop:  duo_island_free_spot(i, place, x, z, moving, out); // the free ground nearest a point
//! a landing: duo_island_poof(i, id);                      // once this island has it where it landed
//! the context went away: duo_island_gl_lost(i); later duo_island_gl_init on the new one
//! duo_island_gl_free(i);                                   // context current
//! duo_island_free(i);
//! ```
//!
//! **No ROM** (`rom` null): the island is drawn with the kit's stand-in shapes and every
//! Pokémon as the grey stand-in (the phone's timing, tests).
//!
//! **The camera** is the handle's: isometric, fixed at 45° and looking down 35°
//! (flyview::island::camera). It starts showing the whole island; the gestures move it; each
//! call that gives a size keeps it inside the island for that size.
//!
//! **Threads** and **the JSON**: as `duo_opening_*`. **The ROM's bytes**: through the lease, held
//! by the worker only while it reads them. The JSON of
//! `duo_island_info`, `duo_island_state` and `duo_island_pick` is the [`IslandInfo`], [`IslandState`] and
//! [`IslandPick`] structs below, written by serde (a test pins the keys).

use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr;

use duo_pocket::{MonBytes, Pocket, Stat, island::Work};
use duo_reader::mon::PartyBytes;
use flyview::battlers::BattleSprites;
use flyview::gl::shaders::ShaderLibrary;
use flyview::gl::{GlScene, Layer, ShaderSet, Target};
use flyview::glow;
use flyview::island::camera::{Bounds, IsoCamera};
use flyview::island::kit::{Kit, KitFile};
use flyview::island::layout::{
    CAPACITY_MAX, ClearingLayout, Decoration, LandLayout, Layout, PlaceKind, PlaceLayout, Resident,
    StationKind, StationLayout, Walks,
};
use flyview::island::{FrameScratch, Island};
use flyview::model::{TILE_UNITS, Texture};

use super::pocket::{DuoPocket, catalog, island_land, land_plan};
use super::rom_lease::{DuoRomLease, Lease, Reading};
use super::worker::{DuoGlLoader, Stages, Worker, gl_context, report, size_of};
use super::{arg, set_error, to_c};

mod json;
pub(crate) mod machines;
pub use json::*;

/// The last species of the base game: a ROM without our fan sprites has the Egg, cutscene
/// pictures and forms past it in the battle sprites' archive (flyview::battlers).
pub const BASE_SPECIES_MAX: u16 = 649;

/// The species names' file in `a/0/0/2` (as engine/ondevice reads it).
const SPECIES_NAMES: usize = 90;

/// The last species whose battle picture `rom` has: the line before the first "Egg" in the
/// species names, which comes right after the last species (#649 in the base game; a Duotone
/// build's species count, src/species.json, with our fan sprites past #649). Past it, and for
/// species 0, the grey stand-in is drawn.
fn species_max<B: AsRef<[u8]>>(rom: &ndsfs::Rom<B>) -> u16 {
    let names =
        rom.narc_view("a/0/0/2").ok().and_then(|n| n.file(SPECIES_NAMES).map(duo_ondevice::text::lines));
    let first_egg = names.and_then(|n| n.iter().position(|name| name == "Egg"));
    match first_egg {
        Some(at) if at > usize::from(BASE_SPECIES_MAX) => u16::try_from(at - 1).unwrap_or(BASE_SPECIES_MAX),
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
    /// What the app marks on the Pokémon, kept by the handle (so marks given while it loads hold
    /// too) and given to the island whenever a call uses it ([`seen`]).
    marks: Marks,
}

/// The app's marks on the Pokémon: faded ([`duo_island_fade`]), selected ([`duo_island_select`]),
/// a swap's blue ([`duo_island_swap`]), the ground marker ([`duo_island_marker`]) and the poofs
/// asked for and not yet given to the island ([`duo_island_poof`]).
#[derive(Default)]
struct Marks {
    faded: HashSet<u32>,
    selected: HashSet<u32>,
    swap: HashSet<u32>,
    marker: Option<(usize, [u16; 2])>,
    poofs: Vec<u32>,
}

impl Marks {
    /// Gives `island` the marks that changed, and the poofs asked for since.
    fn give(&mut self, island: &mut Island) {
        if island.faded() != &self.faded {
            island.set_faded(self.faded.clone());
        }
        if island.selected() != &self.selected {
            island.set_selected(self.selected.clone());
        }
        if island.swap() != &self.swap {
            island.set_swap(self.swap.clone());
        }
        if island.marker() != self.marker {
            island.set_marker(self.marker);
        }
        for id in self.poofs.drain(..) {
            island.poof(id);
        }
    }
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
/// [`layout_of`]) shows, from the cart `rom` lends (a share of its [`DuoRomLease`], read while the
/// island is built; null: the stand-ins) with the kit `kit` (a kit file's JSON, as
/// src/pocket/island_kit.json; null: that built-in file), the shaders' shared include from the
/// folder `shader_dir` (the app's `shaders/`). The layout and kit are checked at once (null on a
/// bad one, a bad argument, a kit without a ROM, or a `shader_dir` that isn't a folder:
/// [`super::duo_last_error`]); the island is built on a thread of its own (a decoration that
/// doesn't fit fails there, and so does a lease ended meanwhile: [`duo_island_error`]). The
/// island keeps its own share: the caller may drop `rom`'s at once. Free with [`duo_island_free`].
///
/// # Safety
/// `rom` is null or a share not yet dropped or ended. `layout` and `shader_dir` are
/// NUL-terminated strings; `kit` is null or one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_load(
    rom: *const DuoRomLease,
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
    // SAFETY: null or a live share (our caller's promise); the island keeps its own `Arc`.
    let lease = unsafe { rom.as_ref() }.map(DuoRomLease::lease);
    let shader_dir = PathBuf::from(shader_dir);
    let checked = (|| -> Result<(Layout, Option<KitFile>), String> {
        if !shader_dir.is_dir() {
            return Err(format!("shader_dir {} isn't a folder", shader_dir.display()));
        }
        let kit = match kit {
            None => None,
            Some(None) => return Err("kit isn't text".into()),
            Some(Some(_)) if lease.is_none() => return Err("a kit is read from a ROM: no ROM given".into()),
            Some(Some(k)) => {
                let file = KitFile::parse(k)?;
                file.check_machines(catalog().machines.iter().map(|d| d.key.as_str()))?;
                Some(file)
            }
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
    let worker =
        Worker::start("duo-island", move |stages| load(lease.as_deref(), layout, kit, &shader_dir, stages));
    match worker {
        Ok(worker) => {
            Box::into_raw(Box::new(DuoIsland { worker, gpu: None, camera: None, marks: Marks::default() }))
        }
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// The worker's job: the kit's models and pictures, the Pokémon's pictures, the island. The
/// cart's bytes are held only while they are read ([`read_from_rom`]): the island is then built
/// without them, so a cart that goes meanwhile waits only for the reading.
fn load(
    rom: Option<&Lease>,
    layout: Layout,
    kit: Option<KitFile>,
    shader_dir: &Path,
    stages: &Stages,
) -> Result<Loaded, String> {
    let shaders = flyview::island::shaders(&ShaderLibrary::open(Some(shader_dir.to_path_buf())));
    stages.reached(10)?;
    let island = match rom {
        None => Island::new(layout, Kit::stand_ins(), land_plan().clone(), |_, _| None)?,
        Some(lease) => {
            let (kit, pictures) = read_from_rom(&lease.read()?, &layout, kit, stages)?;
            // (Island::new also builds every place's model, here on the loading thread)
            Island::new(layout, kit, land_plan().clone(), |species, _form| pictures.get(&species).cloned())?
        }
    };
    stages.reached(90)?;
    let info = serde_json::to_string(&IslandInfo::of(&island, rom.is_none())).map_err(|e| e.to_string())?;
    Ok(Loaded { island, shaders, info })
}

/// What the island needs from the ROM, read while `reading` holds the bytes: the kit, and the
/// battle picture of each species `layout` shows (past the ROM's last one, or none: absent, drawn
/// as the grey stand-in).
fn read_from_rom(
    reading: &Reading,
    layout: &Layout,
    kit: Option<KitFile>,
    stages: &Stages,
) -> Result<(Kit, HashMap<u16, Texture>), String> {
    let rom = ndsfs::Rom::from_bytes(reading.bytes()).map_err(|e| format!("the ROM: {e}"))?;
    let kit = match kit {
        Some(file) => Kit::read(&rom, &file)?,
        None => Kit::read_default(&rom)?,
    };
    stages.reached(60)?;
    reading.still()?;
    let sprites = BattleSprites::read(&rom)?;
    let last = species_max(&rom);
    let mut pictures = HashMap::new();
    for m in layout.places.iter().flat_map(|p| &p.members) {
        // Rust note: `&& let Some(t) = …` (a "let chain") goes on only when the picture is there,
        // and names it `t` for the block.
        if (1..=last).contains(&m.species)
            && !pictures.contains_key(&m.species)
            && let Some(t) = sprites.front(m.species)
        {
            pictures.insert(m.species, t);
        }
    }
    stages.reached(70)?;
    reading.still()?;
    Ok((kit, pictures))
}

/// The layout of what `pocket` holds (its places with their members and decorations, its
/// island's stations, its land: what is cleared, who clears, its machines and routes), each
/// member's species and form read from its record with `species` (`None`: drawn as the grey
/// stand-in), a carrier's facts with `dex` (how fast it walks: the view's pace), the player's
/// `limits` (a node found before its badges stands idle). The app's:
/// [`duo_pocket_island_layout`], with [`record_species`] and the handle's limits.
pub fn layout_of(
    pocket: &Pocket,
    limits: duo_pocket::Limits,
    species: impl Fn(&MonBytes) -> Option<(u16, u8)>,
) -> Layout {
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
                    Resident { id: m.id.0, species, form, spot: m.spot.map(|s| [s.x, s.z]) }
                })
                .collect(),
            decorations: pocket
                .decorations()
                .iter()
                .filter(|d| usize::from(d.place) == i)
                .map(|d| Decoration { kind: d.kind.clone(), tile: d.tile, turn: d.turn })
                .collect(),
        })
        .collect();
    // no island yet (before the Pocket Key): no stations
    let stations = pocket.island().map_or_else(Vec::new, |island| {
        island
            .stations()
            .iter()
            .map(|s| match &s.work {
                Work::Farm { crop, .. } => StationLayout { kind: StationKind::Farm, crop: *crop, stat: None },
                Work::Bench { .. } => StationLayout { kind: StationKind::Bench, crop: None, stat: None },
                Work::Machine { stat } => StationLayout {
                    kind: StationKind::Machine,
                    crop: None,
                    stat: Some(stat_name(*stat).into()),
                },
            })
            .collect()
    });
    // the land: what has been cleared, who is clearing (none before the Pocket Key)
    let land = pocket.island().map_or_else(LandLayout::default, |island| {
        let land = island_land(island);
        LandLayout {
            cleared: island.cleared().tiles(&land).map(|(x, z)| [x, z]).collect(),
            clearing: island
                .clearing()
                .iter()
                .map(|j| ClearingLayout { tile: [j.tile.0, j.tile.1], member: j.worker.map(|m| m.0) })
                .collect(),
            machines: machines::machines_of(island, limits),
            routes: machines::routes_of(island, &land),
            seen: machines::seen_of(island, &land),
            // (the forest the island keeps, F19: the view draws it, not the plan's own)
            forest: island.forest().cloned(),
        }
    });
    Layout { places, stations, stations_to_come: stations_to_come(catalog()), land }
}

/// Every station an island can come to have, from `catalog`: one of each kind, and a machine
/// more for each upgrade that adds one (the view keeps their ground from machines; the game's
/// catalog adds none since the second machine was dropped, Playwright 2026-12-20).
pub(crate) fn stations_to_come(catalog: &duo_pocket::catalog::Catalog) -> Vec<StationKind> {
    let more = catalog.stat_machines_max().saturating_sub(1);
    StationKind::ALL.into_iter().chain(std::iter::repeat_n(StationKind::Machine, more)).collect()
}

/// A stored record's species and form, from its bytes alone (the game data reader decodes it; no
/// species data is needed, so the island shows who lives there while the engine still loads).
/// `None`: the bytes don't read as a Pokémon, or hold none (species 0).
pub fn record_species(mon: &MonBytes) -> Option<(u16, u8)> {
    let (p, _) = PartyBytes::decode_record(mon).ok()?;
    (p.species() != 0).then(|| (p.species(), p.form()))
}

/// The island's layout (`duo_island_load`'s `layout`) of the store `pocket` holds now, as JSON:
/// [`layout_of`] with [`record_species`]. NULL for a null `pocket`. Free with `duo_string_free`.
/// Emulator thread only (as `duo_pocket_frame`: the store changes there).
///
/// # Safety
/// `pocket` is null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_island_layout(pocket: *const DuoPocket) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    json_to_c(&layout_of(p.keeper.pocket(), p.limits(), record_species))
}

/// A stat's name in the layout (flyview::island::layout::StationLayout::stat).
pub(crate) fn stat_name(stat: Stat) -> &'static str {
    match stat {
        Stat::Hp => "hp",
        Stat::Attack => "attack",
        Stat::Defense => "defense",
        Stat::Speed => "speed",
        Stat::SpAtk => "sp_atk",
        Stat::SpDef => "sp_def",
    }
}

// ---- the handle -----------------------------------------------------------------------------

/// The island (with the app's marks given to it) and its camera for a `size` picture, kept
/// inside the island (the whole island the first time). `None` (and an error) until loaded.
///
/// Rust note: this takes the handle's fields, not the handle (`&mut DuoIsland`), so that a
/// caller can still borrow another (`gpu`) beside what it returns: a method on the handle
/// would borrow all of it.
fn seen<'a>(
    worker: &'a mut Worker<Loaded>,
    camera: &'a mut Option<IsoCamera>,
    marks: &mut Marks,
    size: (u32, u32),
) -> Option<(&'a mut Loaded, &'a mut IsoCamera, Bounds)> {
    let Some(l) = worker.loaded() else {
        set_error("the island isn't loaded");
        return None;
    };
    marks.give(&mut l.island);
    let bounds = l.island.bounds(size);
    // (a new island opens over the first Place; the whole land is a zoom out away: 4c-1)
    let cam = camera.get_or_insert_with(|| l.island.opening(size));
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
/// ended (it is joined first) and let go of its share of the cart's lease.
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
    let Some((l, cam, _)) = seen(&mut i.worker, &mut i.camera, &mut i.marks, size) else { return -1 };
    // the poofs move on to `t`; the pictures stay on the GPU (the card layer): only their corners
    // go each frame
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
    let Some((l, cam, bounds)) = seen(&mut i.worker, &mut i.camera, &mut i.marks, size) else {
        return ptr::null_mut();
    };
    let shown = l.island.on_screen(t, cam, size);
    let effects = l.island.effects();
    json_to_c(&IslandState {
        t,
        camera: IslandCamera {
            target: [cam.target[0], cam.target[2]],
            zoom: cam.zoom,
            zoom_min: flyview::island::camera::ZOOM_MIN,
            zoom_max: bounds.zoom_max,
        },
        members: shown
            .members
            .into_iter()
            .map(|m| IslandMember { id: m.id, place: m.place, spot: m.spot, rect: m.rect, foot: m.foot })
            .collect(),
        stations: shown
            .stations
            .into_iter()
            .map(|s| IslandStation {
                station: s.station,
                kind: s.kind.name(),
                label: s.label,
                rect: s.rect,
                sign: s.sign,
            })
            .collect(),
        places: shown
            .places
            .into_iter()
            .map(|p| IslandPlace { place: p.place, rect: p.rect, house: p.house })
            .collect(),
        machines: shown.machines.into_iter().map(|m| IslandMachine { id: m.id, rect: m.rect }).collect(),
        selected: sorted(l.island.selected().iter().copied()),
        swap: sorted(l.island.swap().iter().copied()),
        marker: effects.marker().and_then(|(place, at)| {
            let p = l.island.places.get(place)?;
            Some(IslandGround { place, at: p.spot_of((at[0] / TILE_UNITS, at[2] / TILE_UNITS)) })
        }),
        auto: l
            .island
            .residents
            .iter()
            .filter(|r| r.auto)
            .map(|r| IslandSpot { id: r.id, place: r.place, spot: r.spot })
            .collect(),
        poofs: effects.playing().iter().map(|p| IslandPoof { id: p.id, age: t - p.start }).collect(),
    })
}

/// What is under pixel (`x`, `y`) (from the top-left) of a `w` × `h` picture at `t`, as JSON
/// ([`IslandPick`]): the Pokémon whose picture is there, and the tile of ground with what stands on
/// it. `moving`: a carried member's id, looked past (its own picture is never what it is
/// dropped on), else -1. Null until ready or on a bad size. Free with [`super::duo_string_free`].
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
    moving: i64,
) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return ptr::null_mut() };
    let Some(size) = size_of(w, h) else { return ptr::null_mut() };
    let Some((l, cam, _)) = seen(&mut i.worker, &mut i.camera, &mut i.marks, size) else {
        return ptr::null_mut();
    };
    let pick = l.island.pick_past(t, cam, size, x, y, u32::try_from(moving).ok());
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
    let Some((_, cam, bounds)) = seen(&mut i.worker, &mut i.camera, &mut i.marks, size) else { return -1 };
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
    let Some((_, cam, bounds)) = seen(&mut i.worker, &mut i.camera, &mut i.marks, size) else { return -1 };
    *cam = cam.zoom_at(size, factor, x, y, &bounds);
    0
}

/// `ids` smallest first (the JSON's sets).
fn sorted(ids: impl Iterator<Item = u32>) -> Vec<u32> {
    let mut v: Vec<u32> = ids.collect();
    v.sort_unstable();
    v
}

/// The `n` ids at `ids` as a set; `None` (and an error) for null `ids` with `n` above 0.
///
/// # Safety
/// `ids` points to `n` ids (or is null when `n` is 0).
unsafe fn id_set(ids: *const u32, n: usize) -> Option<HashSet<u32>> {
    if n == 0 {
        return Some(HashSet::new());
    }
    if ids.is_null() {
        set_error("no ids");
        return None;
    }
    // SAFETY: the caller's promise: `ids` points to `n` ids.
    Some(unsafe { std::slice::from_raw_parts(ids, n) }.iter().copied().collect())
}

/// The `n` members at `ids` are drawn faded from the next frame on, the others as they are (the
/// app's Pokémon on their way to or from the party: docs/POCKET_DIMENSION.md "4b's decisions" 3).
/// Any time, loaded or not; ids the island doesn't hold do nothing. 0 = done, -1 = `i` null, or
/// `ids` null with `n` above 0.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile;
/// `ids` points to `n` ids (or is null when `n` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_fade(i: *mut DuoIsland, ids: *const u32, n: usize) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    // SAFETY: the caller's promise.
    let Some(set) = (unsafe { id_set(ids, n) }) else { return -1 };
    i.marks.faded = set;
    0
}

/// The `n` members at `ids` are drawn with the flashing white outline round their own shape from
/// the next frame on, the others without (the card's Pokémon, the controller's focus:
/// docs/POCKET_DIMENSION.md "Plan: piece 4b-3"); `n` = 0 clears it. Any time, loaded or not; ids
/// the island doesn't hold do nothing (kept: they show in `duo_island_state`'s `selected`). 0 =
/// done, -1 = `i` null, or `ids` null with `n` above 0.
///
/// # Safety
/// As [`duo_island_fade`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_select(i: *mut DuoIsland, ids: *const u32, n: usize) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    // SAFETY: the caller's promise.
    let Some(set) = (unsafe { id_set(ids, n) }) else { return -1 };
    i.marks.selected = set;
    0
}

/// The `n` members at `ids` are drawn with the blue outline from the next frame on (the island
/// Pokémon a carried one would swap with: docs/POCKET_DIMENSION.md "Plan: piece 4b-4"; over a
/// white selection); `n` = 0 clears it. As [`duo_island_select`] otherwise.
///
/// # Safety
/// As [`duo_island_fade`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_swap(i: *mut DuoIsland, ids: *const u32, n: usize) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    // SAFETY: the caller's promise.
    let Some(set) = (unsafe { id_set(ids, n) }) else { return -1 };
    i.marks.swap = set;
    0
}

/// The ground marker (a blue ring where a carried Pokémon would be put down: the controller's
/// aim, piece 4b-4) at point (`x`, `z`) of place `place`'s ground (as the store says a spot: 1/16
/// tiles from its north-west corner), from the next frame on; `place` < 0 (or one the island
/// doesn't have) hides it. Any time, loaded or not. 0 = done, -1 = `i` null or a point past 65535.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_marker(i: *mut DuoIsland, place: c_int, x: c_int, z: c_int) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    let (Ok(x), Ok(z)) = (u16::try_from(x), u16::try_from(z)) else {
        set_error(format!("({x}, {z}): a spot is 0-65535"));
        return -1;
    };
    i.marks.marker = usize::try_from(place).ok().map(|p| (p, [x, z]));
    0
}

/// Whether a machine `w` × `d` tiles big may stand at tile (`x`, `z`) of the land (the ghost's
/// answer while placing one: piece 4c-2; `except`: the machine being moved, left out, -1: none):
/// 0 = it may, 1 = not (the error says why: "off_land",
/// "covered", "machine", "building"), -1 = not ready or a bad argument. What the island alone
/// knows (the house, the stations, the decorations) with the land's; the store checks the land
/// again, and the pouch.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_can_place(
    i: *mut DuoIsland,
    x: c_int,
    z: c_int,
    w: c_int,
    d: c_int,
    except: c_int,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    let Some(l) = i.worker.loaded() else {
        set_error("the island isn't loaded");
        return -1;
    };
    let ok = |v: c_int| u16::try_from(v).ok();
    let (Some(x), Some(z), Some(w), Some(d)) = (ok(x), ok(z), ok(w), ok(d)) else {
        set_error(format!("({x}, {z}) size {w} x {d}"));
        return -1;
    };
    match l.island.can_place([x, z], [w, d], u16::try_from(except).ok()) {
        Ok(()) => 0,
        Err(why) => {
            set_error(why);
            1
        }
    }
}

/// Where the carriers and pickers are now (`walks`: [`duo_pocket_island_walks`]'s JSON): each
/// walks on from there (flyview's `Island::set_walks`; no new layout). Returns how many were set, -1
/// for a null island, one not loaded yet, or `walks` that isn't that JSON.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile;
/// `walks` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_walks(i: *mut DuoIsland, walks: *const c_char) -> c_int {
    // SAFETY: the caller's promises.
    let (Some(i), Some(json)) = (unsafe { island(i) }, unsafe { arg(walks, "walks") }) else { return -1 };
    let walks: Walks = match serde_json::from_str(json) {
        Ok(w) => w,
        Err(e) => {
            set_error(format!("walks: {e}"));
            return -1;
        }
    };
    let Some(l) = i.worker.loaded() else {
        set_error("the island isn't loaded");
        return -1;
    };
    c_int::try_from(l.island.set_walks(&walks)).unwrap_or(c_int::MAX)
}

/// The nearest free ground to point (`x`, `z`) of place `place` (as [`duo_island_marker`] says a
/// point) where a Pokémon may stand: off the plate's edge, off whatever stands there, apart from
/// the Pokémon standing there, member `moving` left out (the one being put down, if it is on the
/// island; -1: none). Written to `out[0]`, `out[1]`. 0 = done, -1 = not ready, no such place, a
/// point past 65535 or `out` null.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile;
/// `out` is null or points to two writable `u16`s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_free_spot(
    i: *mut DuoIsland,
    place: c_int,
    x: c_int,
    z: c_int,
    moving: i64,
    out: *mut u16,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    let Some(l) = i.worker.loaded() else {
        set_error("the island isn't loaded");
        return -1;
    };
    let (Ok(place), Ok(x), Ok(z)) = (usize::try_from(place), u16::try_from(x), u16::try_from(z)) else {
        set_error(format!("place {place} at ({x}, {z})"));
        return -1;
    };
    if out.is_null() {
        set_error("no out");
        return -1;
    }
    let Some(spot) = l.island.free_spot(place, [x, z], u32::try_from(moving).ok()) else {
        set_error(format!("no place {place}"));
        return -1;
    };
    // SAFETY: `out` points to two writable u16s (the caller's promise; checked not null above).
    unsafe { std::slice::from_raw_parts_mut(out, 2) }.copy_from_slice(&spot);
    0
}

/// A poof on member `id` (a Pokémon landing on the island: puffs in white, blue and pink spread
/// and fade over half a second, a quick white ring, the Pokémon pops in with a small bounce).
/// It starts at the next `duo_island_draw` if the member is on this island and not faded, and is
/// dropped otherwise: ask once the island drawn has the Pokémon where it landed (the app waits for
/// that, not the island). Asked again while it plays: from the start. Any time, loaded or not.
/// 0 = asked, -1 = `i` null.
///
/// # Safety
/// `i` is null or a live pointer from [`duo_island_load`], not used by another thread meanwhile.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_poof(i: *mut DuoIsland, id: u32) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    i.marks.poofs.push(id);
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
    let Some((_, cam, bounds)) = seen(&mut i.worker, &mut i.camera, &mut i.marks, size) else { return -1 };
    *cam = IsoCamera::whole(&bounds);
    0
}

/// Puts the camera's middle on ground point (`x`, `z`) with zoom `zoom` (half the view's height,
/// world units: `duo_island_state`'s `camera`), kept inside the island for a `w` × `h` picture
/// (an island made again from a new layout keeps the player's camera). 0 = done, -1 = not ready
/// or a bad size.
///
/// # Safety
/// As [`duo_island_whole`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_island_look(
    i: *mut DuoIsland,
    w: c_int,
    h: c_int,
    x: f32,
    z: f32,
    zoom: f32,
) -> c_int {
    // SAFETY: the caller's promise.
    let Some(i) = (unsafe { island(i) }) else { return -1 };
    let Some(size) = size_of(w, h) else { return -1 };
    let Some((_, cam, bounds)) = seen(&mut i.worker, &mut i.camera, &mut i.marks, size) else { return -1 };
    *cam = IsoCamera { target: [x, 0.0, z], zoom }.clamped(&bounds);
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
mod tests;
