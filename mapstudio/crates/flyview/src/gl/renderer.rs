//! The GPU side: [`GlScene`] keeps models in GPU memory (vertex buffers, textures) and draws them
//! with an effect shader into an off-screen picture (colour + depth), then runs the screen
//! (post-process) shader from that picture into the window.
//!
//! Everything here runs on the thread that owns the OpenGL context: inside egui's paint callback
//! in Map Studio (`studio/src/gl/mod.rs`), or wherever the program that made the context draws
//! (the app's own off-screen context; making and binding it is the caller's job).
//!
//! # Safety (all the `unsafe` in this file)
//!
//! Every OpenGL call goes through the `glow` crate, which marks them all `unsafe`: the GPU driver
//! can't check that the numbers we pass (object handles, sizes, offsets) are right, and a wrong
//! one can read out of a buffer's bounds or crash the driver. The rules each call here keeps:
//! 1. it runs while the context the objects were made in is current (the caller's promise:
//!    egui's paint callback keeps it by calling us between its own draws, on the same context);
//! 2. every handle we pass was made by this `GlScene` on that context and not deleted yet (we
//!    delete only in `free_*` / `destroy`, and drop our copy of the handle at the same moment);
//! 3. sizes and offsets match the data uploaded: index ranges come from the same `Vec`s we
//!    uploaded, and draw calls use `count` / `first` computed from them;
//! 4. slices passed for uploads live for the whole call (they're borrowed Rust slices).
//!
//! Each block below says which of these it relies on with a short `SAFETY:` note.

use super::cards::CardLayer;
use super::guests::{GuestCorner, Guests, Mask};
use super::mirror::Mirror;
use super::shaders::{assemble, Dialect, ShaderFile, Stage};
use super::shadow::{Shadows, SunView};
use super::upload::{
    colors_blend, fill, has_partial_alpha, upload_rgba, upload_texture, vertex_array, Packer,
};
use crate::model::{Cull, Model, PictureMesh};
use dsmodel::math::Mat4;
use glow::HasContext as _;
use std::collections::HashMap;
use std::sync::Arc;

/// Per-object values the shaders read (`duo_color`, `duo_strength`, `duo_effect`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectParams {
    /// `duo_color`: a colour the effect may use (glow colour, tint).
    pub color: [f32; 4],
    /// `duo_strength`: how strong the effect is.
    pub strength: f32,
    /// `duo_effect`: a number the shader may branch on (one file, several looks).
    pub effect: i32,
    /// It keeps the sun off what is behind it ([`DrawOptions::sun`]).
    pub casts: bool,
}

impl Default for ObjectParams {
    fn default() -> Self {
        ObjectParams { color: [1.0; 4], strength: 1.0, effect: 0, casts: false }
    }
}

/// One model to draw, placed in the world.
///
/// Rust note: `Arc<Model>` shares one copy of the model between the editor and the renderer
/// without copying its (big) vertex lists.
#[derive(Clone)]
pub struct ModelInstance {
    /// The triangles, materials and textures.
    pub model: Arc<Model>,
    /// Where its (0, 0, 0) goes in the world (world units: tile = 16, block = 512).
    pub origin: [f32; 3],
    /// Its effect values.
    pub params: ObjectParams,
}

/// Another scene seen through a pane of this one: what a mirror shows, or a window
/// ([`GlScene::set_beyond`]). It lies in the world too, further off than the pane, so it moves
/// against the pane's edges as the camera does.
#[derive(Clone)]
pub struct Beyond {
    /// What is seen (only its opaque pixels).
    pub scene: ModelInstance,
    /// Where it is seen: flat, facing the camera's side. Things before it cover it as usual.
    pub pane: ModelInstance,
}

/// The camera, as the shaders get it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlCamera {
    /// World → camera, column-major (OpenGL's order).
    pub view: [f32; 16],
    /// Camera → clip space, column-major.
    pub proj: [f32; 16],
    /// The eye, world units.
    pub eye: [f32; 3],
    /// Near and far planes (world units).
    pub near: f32,
    /// See `near`.
    pub far: f32,
}

/// What a frame looks like besides the shaders.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawOptions {
    /// The background colour (RGBA 0..1).
    pub clear: [f32; 4],
    /// `duo_time`, seconds.
    pub time: f32,
    /// Fog: (colour, starts at, full at) in world units; `None` = off.
    pub fog: Option<([f32; 3], f32, f32)>,
    /// `duo_strength` in the screen (post) shader.
    pub post_strength: f32,
    /// `duo_color` in the screen shader (a screen effect's own numbers: the flythroughs' sky
    /// passes its fog range, wind and sun there).
    pub post_color: [f32; 4],
    /// `duo_effect` in the screen shader.
    pub post_effect: i32,
    /// Draw the scene at the DS's 192 lines (pixel for pixel like the game) and scale it up.
    pub ds_resolution: bool,
    /// Draw the overlay layer's hidden parts faintly through the map (editor markers).
    pub overlay_xray: bool,
    /// When set, every object uses these effect values instead of its own (the map view's
    /// strength slider; the battle editor leaves it `None` and gives each Pokémon its own).
    pub params_override: Option<ObjectParams>,
    /// `duo_wind`: where the wind blows (world x, z; length 1): bending materials
    /// ([`crate::model::Bend`]) lean that way.
    pub wind: [f32; 2],
    /// `duo_hour_light`: what the hour multiplies the colour of a lit material by (midday: 1). Unlit
    /// ones (people, lamps) stay as they are, as on the DS ([`crate::daytime::Daytime::on_the_lit`]).
    pub hour_light: [f32; 3],
    /// `duo_extra`: numbers whose meaning the object shader's own file gives (a battle place's light:
    /// [`crate::battle_place`]). Zeros for every other shader.
    pub extra: [[f32; 4]; EXTRA],
    /// The sun whose shadows `duo_sunlit` finds (`None`: there are none). They are kept from frame
    /// to frame while neither it nor a caster among [`Layer::Models`] changes.
    pub sun: Option<SunView>,
    /// The height of a floor that mirrors [`Layer::Models`] (world units), for `duo_mirrored`; `None`:
    /// there is none. They are drawn a second time, small.
    pub mirror: Option<f32>,
}

/// How many `duo_extra` there are.
pub const EXTRA: usize = 14;

impl Default for DrawOptions {
    fn default() -> Self {
        DrawOptions {
            clear: [0.07, 0.08, 0.11, 1.0],
            time: 0.0,
            fog: None,
            post_strength: 1.0,
            post_color: [1.0; 4],
            post_effect: 0,
            ds_resolution: false,
            overlay_xray: false,
            params_override: None,
            wind: [1.0, 0.0],
            hour_light: [1.0; 3],
            extra: [[0.0; 4]; EXTRA],
            sun: None,
            mirror: None,
        }
    }
}

/// The shaders to draw with: an object effect and a screen effect (either may be `None` = the
/// built-in DS look / plain copy), plus `include/duo.glsl`.
#[derive(Clone, Default)]
pub struct ShaderSet {
    /// The text of `shaders/include/duo.glsl`.
    pub include: Arc<String>,
    /// Bumped when the include changes.
    pub include_generation: u64,
    /// The effect used for objects (its vertex + object hooks).
    pub object: Option<Arc<ShaderFile>>,
    /// The effect used for the screen (its post hook).
    pub post: Option<Arc<ShaderFile>>,
}

/// Where to draw in the window, in framebuffer pixels (OpenGL's y goes up from the bottom).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// x, y (from the bottom), width, height of the view.
    pub viewport: [i32; 4],
    /// The visible part of it (egui's clip rectangle; the whole view off-screen): x, y, width,
    /// height.
    pub scissor: [i32; 4],
}

/// One mesh in GPU memory: a range of the model's index buffer.
struct GpuMesh {
    /// First index (into the model's index buffer).
    first: i32,
    /// Number of indices.
    count: i32,
    /// Index into the model's materials.
    material: usize,
    /// Some pixel may be see-through (a vertex alpha < 1 or a texture with partial alpha): only
    /// these are drawn again in the translucent pass.
    may_blend: bool,
}

/// One model in GPU memory.
pub(super) struct GpuModel {
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    ebo: glow::Buffer,
    meshes: Vec<GpuMesh>,
    textures: Vec<glow::Texture>,
    model: Arc<Model>,
    /// Where it stands, once per place: model → world, column-major, with each one's normal
    /// matrix ([`normal_matrix`]). One, its `origin` moved, until [`GlScene::set_placements`]
    /// places it another way (no places: drawn nowhere).
    placements: Vec<([f32; 16], [f32; 9])>,
    pub(super) params: ObjectParams,
    /// Drawn (else skipped: [`GlScene::set_shown`]).
    shown: bool,
}

/// A linked program and its uniform locations (looked up once).
struct Program {
    program: glow::Program,
    locs: HashMap<&'static str, glow::UniformLocation>,
}

/// Every uniform name the hosts set (missing ones are simply not used by that program).
const UNIFORMS: &[&str] = &[
    "duo_time",
    "duo_resolution",
    "duo_view",
    "duo_proj",
    "duo_camera_pos",
    "duo_color",
    "duo_strength",
    "duo_effect",
    "duo_fog_color",
    "duo_fog_range",
    "duo_model",
    "duo_normal",
    "duo_texture",
    "duo_textured",
    "duo_poly_mode",
    "duo_lit",
    "duo_sway",
    "duo_wind",
    "duo_hour_light",
    "duo_extra",
    "duo_pass",
    "duo_shadow",
    "duo_shadow_on",
    "duo_sun_view",
    "duo_guest_shadow",
    "duo_guest_shadow_on",
    "duo_mirror",
    "duo_mirror_on",
    "duo_floor",
    "duo_scene",
    "duo_scene_depth",
    "duo_scene_size",
    "duo_depth_range",
];

/// The off-screen picture the scene is drawn into.
struct Offscreen {
    fb: glow::Framebuffer,
    color: glow::Texture,
    depth: glow::Texture,
    size: (i32, i32),
}

/// A program's cache key: (post?, include generation, file name ("" = built-in), file generation).
type ProgramKey = (bool, u64, String, u64);

/// Which layer of the scene: the map's models, or the editor's markers (tiles, events).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    /// The map blocks' models (uploaded once per opened map).
    Models,
    /// Markers and tile blocks (re-uploaded when edits or the selection change).
    Overlay,
    /// People's sprites (re-uploaded when the camera turns: they face it). Drawn like the
    /// overlay (x-ray too), their see-through texels cut out by the opaque pass.
    Sprites,
}

/// How many [`Layer`]s there are.
pub const LAYERS: usize = 3;

/// The GPU scene: models, compiled shaders, the off-screen picture.
#[derive(Default)]
pub struct GlScene {
    dialect: Option<Dialect>,
    /// "4.1 Metal - 89.3" etc., for the F3 overlay.
    pub gl_version: String,
    models: Vec<GpuModel>,
    overlay: Vec<GpuModel>,
    sprites: Vec<GpuModel>,
    /// [`Beyond`]'s scene and pane.
    beyond: Option<[GpuModel; 2]>,
    /// Cards whose pictures stay on the GPU (`super::cards`), drawn between the overlay and the
    /// sprites.
    cards: CardLayer,
    shadows: Shadows,
    guests: Guests,
    mirror: Mirror,
    /// Compiled programs (or why they failed) by key.
    programs: HashMap<ProgramKey, Result<Program, String>>,
    offscreen: Option<Offscreen>,
    /// An empty vertex array for the full-screen triangle (core profiles need one bound).
    empty_vao: Option<glow::VertexArray>,
    /// Compile / link errors of the current shaders (empty = all good).
    pub errors: Vec<String>,
    /// Draw calls in the last frame.
    pub draw_calls: usize,
    /// Triangles in the last frame (both passes).
    pub triangles: usize,
}

/// Bytes of one vertex: position 3, normal 3, uv 2, colour 4 floats.
pub(super) const STRIDE: i32 = 12 * 4;

impl GlScene {
    /// The framebuffer the last [`GlScene::draw`] drew the scene into, before the screen shader:
    /// its colours and its depth (24 bits, 1 = nothing there), and its size. For a host that goes
    /// on from there with a pass of its own. `None` before the first draw.
    pub fn drawn(&self) -> Option<(glow::Framebuffer, (i32, i32))> {
        self.offscreen.as_ref().map(|o| (o.fb, o.size))
    }

    /// Replaces a layer's models with `instances` (uploads their vertices and textures).
    pub fn upload(&mut self, gl: &glow::Context, layer: Layer, instances: &[ModelInstance]) {
        let old = std::mem::take(self.layer_mut(layer));
        for m in old {
            free_model(gl, m);
        }
        let mut made = Vec::new();
        for inst in instances {
            match upload_model(gl, inst) {
                Ok(m) => made.push(m),
                Err(e) => self.errors.push(format!("upload: {e}")),
            }
        }
        *self.layer_mut(layer) = made;
    }

    /// What is seen through a pane from now on (`None`: nothing is), drawn before the layers.
    pub fn set_beyond(&mut self, gl: &glow::Context, beyond: Option<&Beyond>) {
        for m in self.beyond.take().into_iter().flatten() {
            free_model(gl, m);
        }
        let Some(b) = beyond else { return };
        match (upload_model(gl, &b.scene), upload_model(gl, &b.pane)) {
            (Ok(scene), Ok(pane)) => self.beyond = Some([scene, pane]),
            (scene, pane) => {
                for made in [scene, pane] {
                    match made {
                        Ok(m) => free_model(gl, m),
                        Err(e) => self.errors.push(format!("upload: {e}")),
                    }
                }
            }
        }
    }

    /// A layer's uploaded models.
    fn layer(&mut self, layer: Layer) -> &mut Vec<GpuModel> {
        match layer {
            Layer::Models => &mut self.models,
            Layer::Overlay => &mut self.overlay,
            Layer::Sprites => &mut self.sprites,
        }
    }

    /// A layer's uploaded models, to be changed: the shadows are drawn again.
    fn layer_mut(&mut self, layer: Layer) -> &mut Vec<GpuModel> {
        self.shadows.stale();
        self.layer(layer)
    }

    /// Changes one model's effect values without uploading it again (the same ones as before: nothing
    /// happens, and the shadows stay as they are).
    pub fn set_params(&mut self, layer: Layer, index: usize, params: ObjectParams) {
        self.change(layer, index, |m| m.params != params, |m| m.params = params);
    }

    /// Changes one uploaded model if it `needs` it. The shadows are drawn again only when it throws
    /// one (or did): those who don't may move every frame.
    fn change(
        &mut self,
        layer: Layer,
        index: usize,
        needs: impl FnOnce(&GpuModel) -> bool,
        apply: impl FnOnce(&mut GpuModel),
    ) {
        let Some(m) = self.layer(layer).get_mut(index).filter(|m| needs(m)) else { return };
        let cast = m.params.casts;
        apply(m);
        let casts = m.params.casts;
        if cast || casts {
            self.shadows.stale();
        }
    }

    /// Moves one uploaded model (its `origin`) without uploading it again.
    pub fn set_origin(&mut self, layer: Layer, index: usize, origin: [f32; 3]) {
        let place = moved_to(origin);
        let elsewhere = |m: &GpuModel| m.placements.len() != 1 || m.placements[0].0 != place;
        self.change(layer, index, elsewhere, |m| {
            m.placements.clear();
            m.placements.push((place, IDENTITY3));
        });
    }

    /// Shows or hides one uploaded model without uploading it again (the island draws only the
    /// places in view: `crate::island`). Every model is shown when uploaded.
    pub fn set_shown(&mut self, layer: Layer, index: usize, shown: bool) {
        self.change(layer, index, |m| m.shown != shown, |m| m.shown = shown);
    }

    /// Draws one uploaded model once at each of `placements` (model → world, column-major, as
    /// OpenGL takes it) instead of at its origin, without uploading it again: one upload, many
    /// copies placed every frame (every sawmill's turning blade on the island:
    /// `crate::island::animated`). None: it is drawn nowhere. Allocates nothing once the model
    /// has held as many.
    pub fn set_placements(&mut self, layer: Layer, index: usize, placements: &[[f32; 16]]) {
        let place = |m: &mut GpuModel| {
            m.placements.clear();
            m.placements.extend(placements.iter().map(|p| (*p, normal_matrix(p))));
        };
        self.change(layer, index, |_| true, place);
    }

    /// Whose shadows fall into the scene besides its own casters', from now on: cards that someone
    /// else draws (`super::guests`). `mask`: where their pictures are solid, when it has changed.
    pub fn set_guests(&mut self, gl: &glow::Context, cards: &[[GuestCorner; 4]], mask: Option<Mask>) {
        if let Err(e) = self.guests.set(gl, cards, mask) {
            self.errors.push(format!("upload: {e}"));
        }
    }

    /// Makes `cards` the cards drawn from now on (each frame's people or Pokémon: `super::cards`).
    /// A picture is uploaded the first time it is seen and kept while it is drawn; only the
    /// corners are sent again. Drawn after the overlay and before [`Layer::Sprites`], pulled
    /// toward the camera as they are.
    pub fn set_cards(&mut self, gl: &glow::Context, cards: &[PictureMesh]) {
        if let Err(e) = self.cards.set(gl, cards) {
            self.errors.push(format!("upload: {e}"));
        }
    }

    /// (pictures on the GPU now, pictures uploaded in all) of the card layer: a scene whose
    /// cards keep their pictures uploads each one once.
    pub fn card_pictures(&self) -> (usize, usize) {
        (self.cards.kept(), self.cards.uploads)
    }

    /// Draws the scene with `shaders` into `target`.
    pub fn draw(
        &mut self,
        gl: &glow::Context,
        cam: &GlCamera,
        shaders: &ShaderSet,
        opts: &DrawOptions,
        target: Target,
    ) {
        if self.dialect.is_none() {
            // SAFETY: rule 1 (a plain query on the current context).
            let (sl, ver) = unsafe {
                (
                    gl.get_parameter_string(glow::SHADING_LANGUAGE_VERSION),
                    gl.get_parameter_string(glow::VERSION),
                )
            };
            self.dialect = Some(Dialect::from_version_string(&sl));
            self.gl_version = ver;
        }
        let dialect = self.dialect.unwrap_or(Dialect::Desktop);
        self.errors.retain(|e| e.starts_with("upload"));
        let object_key = self.ensure_program(gl, dialect, false, shaders, shaders.object.as_ref());
        let post_key = self.ensure_program(gl, dialect, true, shaders, shaders.post.as_ref());
        let [_, _, vw, vh] = target.viewport;
        if vw <= 0 || vh <= 0 {
            return;
        }
        // the scene's size: the view's, or 192 lines high (the DS's) at the view's shape
        let size = if opts.ds_resolution {
            (((192.0 * vw as f32 / vh as f32).round() as i32).max(1), 192)
        } else {
            (vw, vh)
        };
        self.ensure_offscreen(gl, size);
        let Some(off) = &self.offscreen else { return };
        self.draw_calls = 0;
        self.triangles = 0;

        // SAFETY: rules 1-2: the framebuffer and its textures were made by ensure_offscreen.
        let previous_fb = unsafe {
            let prev = bound_framebuffer(gl);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(off.fb));
            gl.viewport(0, 0, size.0, size.1);
            gl.disable(glow::SCISSOR_TEST);
            gl.enable(glow::DEPTH_TEST);
            gl.depth_func(glow::LEQUAL);
            gl.depth_mask(true);
            gl.color_mask(true, true, true, true);
            gl.disable(glow::BLEND);
            gl.front_face(glow::CCW);
            let c = opts.clear;
            gl.clear_color(c[0], c[1], c[2], c[3]);
            gl.clear_depth_f32(1.0);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            prev
        };

        if let Some(Ok(p)) = self.programs.get(&object_key) {
            let set = Uniforms { gl, p };
            // SAFETY: rule 2: the program is one of ours, still alive.
            unsafe { gl.use_program(Some(p.program)) };
            set.f1("duo_time", opts.time);
            set.i1("duo_texture", 0);
            if let Err(e) = self.shadows.apply(gl, &set, opts.sun.as_ref(), self.models.iter()) {
                self.errors.push(format!("upload: {e}"));
            }
            if let Err(e) = self.guests.apply(gl, &set, opts.sun.as_ref()) {
                self.errors.push(format!("upload: {e}"));
            }
            set.f2("duo_resolution", size.0 as f32, size.1 as f32);
            let (fog_c, fog_r) = match opts.fog {
                Some((c, a, b)) => ([c[0], c[1], c[2], 1.0], [a, b]),
                None => ([0.0; 4], [0.0, 1.0]),
            };
            set.f4("duo_fog_color", fog_c);
            set.f2("duo_fog_range", fog_r[0], fog_r[1]);
            set.f2("duo_wind", opts.wind[0], opts.wind[1]);
            set.f3("duo_hour_light", opts.hour_light);
            set.f4s("duo_extra", &opts.extra);
            if let Err(e) = self.mirror.apply(gl, &set, opts.mirror, cam, size, &self.models) {
                self.errors.push(format!("upload: {e}"));
            }
            // SAFETY: rules 1-2: back from the shadows' and the mirror's pictures to the scene's.
            unsafe {
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(off.fb));
                gl.viewport(0, 0, size.0, size.1);
            }
            set.camera(cam);
            if let Some(b) = &self.beyond {
                let (calls, tris) = draw_beyond(gl, &set, b, cam, size);
                self.draw_calls += calls;
                self.triangles += tris;
            }
            for pass in 0..2 {
                set.i1("duo_pass", pass);
                if pass == 1 {
                    blend_over(gl);
                }
                // the overlay (markers flush with the ground), the cards and the sprites are
                // pulled toward the camera a little so they win the depth test against the
                // ground they lie or stand on
                let pulled = |gl: &glow::Context, on: bool| {
                    // SAFETY: rule 1 (state only).
                    unsafe {
                        if on {
                            gl.enable(glow::POLYGON_OFFSET_FILL);
                            gl.polygon_offset(-2.0, -8.0);
                        } else {
                            gl.disable(glow::POLYGON_OFFSET_FILL);
                        }
                    }
                };
                for (i, m) in self.models.iter().chain(self.overlay.iter()).enumerate() {
                    pulled(gl, i >= self.models.len());
                    let (calls, tris) =
                        draw_model(gl, &set, m, opts.params_override.unwrap_or(m.params), pass == 1);
                    self.draw_calls += calls;
                    self.triangles += tris;
                }
                if !self.cards.is_empty() {
                    pulled(gl, true);
                    let params = opts.params_override.unwrap_or_default();
                    let (calls, tris) = self.cards.draw(gl, &set, params, pass == 1);
                    self.draw_calls += calls;
                    self.triangles += tris;
                }
                for m in &self.sprites {
                    pulled(gl, true);
                    let (calls, tris) =
                        draw_model(gl, &set, m, opts.params_override.unwrap_or(m.params), pass == 1);
                    self.draw_calls += calls;
                    self.triangles += tris;
                }
                // SAFETY: rule 1.
                unsafe { gl.disable(glow::POLYGON_OFFSET_FILL) };
            }
            if opts.overlay_xray
                && !(self.overlay.is_empty() && self.sprites.is_empty() && self.cards.is_empty())
            {
                // x-ray: the overlay's hidden parts (behind or under the map) drawn faintly, so
                // markers under the ground can still be found (duo_pass 2 = 35% opacity)
                set.i1("duo_pass", 2);
                blend_over(gl);
                // SAFETY: rule 1 (state only).
                unsafe { gl.depth_func(glow::GREATER) };
                for m in &self.overlay {
                    let (calls, tris) =
                        draw_model(gl, &set, m, opts.params_override.unwrap_or(m.params), false);
                    self.draw_calls += calls;
                    self.triangles += tris;
                }
                let (calls, tris) =
                    self.cards.draw(gl, &set, opts.params_override.unwrap_or_default(), false);
                self.draw_calls += calls;
                self.triangles += tris;
                for m in &self.sprites {
                    let (calls, tris) =
                        draw_model(gl, &set, m, opts.params_override.unwrap_or(m.params), false);
                    self.draw_calls += calls;
                    self.triangles += tris;
                }
                // SAFETY: rule 1.
                unsafe { gl.depth_func(glow::LEQUAL) };
            }
        }

        self.guests.done(gl);
        self.mirror.done(gl);

        // the screen pass: off-screen picture → the window, through the post shader
        // SAFETY: rules 1-2: previous_fb is whatever the caller had bound (we put it back); the
        // textures and the empty vertex array are ours.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, previous_fb);
            let [x, y, w, h] = target.viewport;
            gl.viewport(x, y, w, h);
            let [sx, sy, sw, sh] = target.scissor;
            gl.enable(glow::SCISSOR_TEST);
            gl.scissor(sx, sy, sw, sh);
            gl.disable(glow::DEPTH_TEST);
            gl.depth_mask(true);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::BLEND);
            if self.empty_vao.is_none() {
                self.empty_vao = gl.create_vertex_array().ok();
            }
        }
        if let Some(Ok(p)) = self.programs.get(&post_key) {
            let set = Uniforms { gl, p };
            // SAFETY: rules 1-2.
            unsafe {
                gl.use_program(Some(p.program));
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(off.depth));
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(off.color));
            }
            set.i1("duo_scene", 0);
            set.i1("duo_scene_depth", 1);
            set.f1("duo_time", opts.time);
            set.f2("duo_resolution", vw as f32, vh as f32);
            set.f2("duo_scene_size", size.0 as f32, size.1 as f32);
            set.f2("duo_depth_range", cam.near, cam.far);
            set.camera(cam);
            set.f4("duo_color", opts.post_color);
            set.f1("duo_strength", opts.post_strength);
            set.i1("duo_effect", opts.post_effect);
            // SAFETY: rules 1-2; 3 vertices made in the shader from gl_VertexID, no buffers read.
            unsafe {
                gl.bind_vertex_array(self.empty_vao);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
                gl.bind_vertex_array(None);
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, None);
                gl.active_texture(glow::TEXTURE0);
            }
            self.draw_calls += 1;
        }
    }

    /// Compiles the program for (object or post) with `file` if it isn't cached; returns the key
    /// of the program to draw with. A file that fails to compile keeps its error text (shown by
    /// F3) and the built-in default is used instead.
    fn ensure_program(
        &mut self,
        gl: &glow::Context,
        dialect: Dialect,
        post: bool,
        shaders: &ShaderSet,
        file: Option<&Arc<ShaderFile>>,
    ) -> ProgramKey {
        let key = (
            post,
            shaders.include_generation,
            file.map_or(String::new(), |f| f.name.clone()),
            file.map_or(0, |f| f.generation),
        );
        if !self.programs.contains_key(&key) {
            // drop older generations of the same file (live reload)
            let stale: Vec<ProgramKey> = self
                .programs
                .keys()
                .filter(|k| k.0 == post && k.2 == key.2 && (k.1, k.3) != (key.1, key.3))
                .cloned()
                .collect();
            for k in stale {
                if let Some(Ok(p)) = self.programs.remove(&k) {
                    // SAFETY: rule 2: deleted once, its handle dropped with the map entry.
                    unsafe { gl.delete_program(p.program) };
                }
            }
            let (vs, fs) =
                if post { (Stage::PostVertex, Stage::Post) } else { (Stage::Vertex, Stage::Object) };
            let f = file.map(std::convert::AsRef::as_ref);
            let made = link(
                gl,
                &assemble(vs, dialect, &shaders.include, f),
                &assemble(fs, dialect, &shaders.include, f),
            );
            if let Err(e) = &made {
                let name = file.map_or("built-in", |f| f.name.as_str());
                eprintln!("shader {name} ({}): {e}", if post { "screen" } else { "object" });
            }
            self.programs.insert(key.clone(), made);
        }
        if let Some(Err(e)) = self.programs.get(&key) {
            let name = file.map_or("built-in", |f| f.name.as_str());
            self.errors.push(format!("{name} ({}): {e}", if post { "screen" } else { "object" }));
            if file.is_some() {
                return self.ensure_program(gl, dialect, post, shaders, None);
            }
        }
        key
    }

    /// Makes (or remakes, at a new size) the off-screen picture.
    fn ensure_offscreen(&mut self, gl: &glow::Context, size: (i32, i32)) {
        if self.offscreen.as_ref().is_some_and(|o| o.size == size) {
            return;
        }
        if let Some(o) = self.offscreen.take() {
            free_offscreen(gl, o);
        }
        // SAFETY: rules 1, 4: new objects; `Slice(None)` = allocate without data.
        let made = unsafe {
            (|| -> Result<Offscreen, String> {
                let color = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(color));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::RGBA8 as i32,
                    size.0,
                    size.1,
                    0,
                    glow::RGBA,
                    glow::UNSIGNED_BYTE,
                    glow::PixelUnpackData::Slice(None),
                );
                nearest_clamp(gl);
                let depth = gl.create_texture()?;
                gl.bind_texture(glow::TEXTURE_2D, Some(depth));
                gl.tex_image_2d(
                    glow::TEXTURE_2D,
                    0,
                    glow::DEPTH_COMPONENT24 as i32,
                    size.0,
                    size.1,
                    0,
                    glow::DEPTH_COMPONENT,
                    glow::UNSIGNED_INT,
                    glow::PixelUnpackData::Slice(None),
                );
                nearest_clamp(gl);
                gl.bind_texture(glow::TEXTURE_2D, None);
                let prev = bound_framebuffer(gl);
                let fb = gl.create_framebuffer()?;
                gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::COLOR_ATTACHMENT0,
                    glow::TEXTURE_2D,
                    Some(color),
                    0,
                );
                gl.framebuffer_texture_2d(
                    glow::FRAMEBUFFER,
                    glow::DEPTH_ATTACHMENT,
                    glow::TEXTURE_2D,
                    Some(depth),
                    0,
                );
                let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
                gl.bind_framebuffer(glow::FRAMEBUFFER, prev);
                if status != glow::FRAMEBUFFER_COMPLETE {
                    return Err(format!("off-screen framebuffer incomplete ({status:#x})"));
                }
                Ok(Offscreen { fb, color, depth, size })
            })()
        };
        match made {
            Ok(o) => self.offscreen = Some(o),
            Err(e) => self.errors.push(format!("upload: {e}")),
        }
    }

    /// Frees everything on the GPU (call when the context is about to go away).
    pub fn destroy(&mut self, gl: &glow::Context) {
        for m in self.models.drain(..).chain(self.overlay.drain(..)).chain(self.sprites.drain(..)) {
            free_model(gl, m);
        }
        self.set_beyond(gl, None);
        for (_, p) in self.programs.drain() {
            if let Ok(p) = p {
                // SAFETY: rule 2.
                unsafe { gl.delete_program(p.program) };
            }
        }
        self.cards.destroy(gl);
        self.shadows.destroy(gl);
        self.guests.destroy(gl);
        self.mirror.destroy(gl);
        if let Some(o) = self.offscreen.take() {
            free_offscreen(gl, o);
        }
        if let Some(v) = self.empty_vao.take() {
            // SAFETY: rule 2.
            unsafe { gl.delete_vertex_array(v) };
        }
    }
}

/// Sets uniforms of one program by name (a missing name = the shader doesn't use it: skipped).
pub(super) struct Uniforms<'a> {
    gl: &'a glow::Context,
    p: &'a Program,
}

// SAFETY: (all methods) rules 1-2: the program is in use and the location came from it.
impl Uniforms<'_> {
    pub(super) fn camera(&self, cam: &GlCamera) {
        self.m4("duo_view", &cam.view);
        self.m4("duo_proj", &cam.proj);
        self.f3("duo_camera_pos", cam.eye);
    }
    pub(super) fn f1(&self, n: &str, x: f32) {
        if let Some(l) = self.p.locs.get(n) {
            // SAFETY: rules 1-2, as the impl says.
            unsafe { self.gl.uniform_1_f32(Some(l), x) }
        }
    }
    pub(super) fn f2(&self, n: &str, x: f32, y: f32) {
        if let Some(l) = self.p.locs.get(n) {
            // SAFETY: rules 1-2, as the impl says.
            unsafe { self.gl.uniform_2_f32(Some(l), x, y) }
        }
    }
    pub(super) fn f3(&self, n: &str, v: [f32; 3]) {
        if let Some(l) = self.p.locs.get(n) {
            // SAFETY: rules 1-2, as the impl says.
            unsafe { self.gl.uniform_3_f32(Some(l), v[0], v[1], v[2]) }
        }
    }
    pub(super) fn f4(&self, n: &str, v: [f32; 4]) {
        if let Some(l) = self.p.locs.get(n) {
            // SAFETY: rules 1-2, as the impl says.
            unsafe { self.gl.uniform_4_f32(Some(l), v[0], v[1], v[2], v[3]) }
        }
    }
    /// A whole array (GLSL ES and some drivers know it by its first element's name).
    pub(super) fn f4s(&self, n: &str, v: &[[f32; 4]]) {
        if let Some(l) = self.p.locs.get(n) {
            // SAFETY: rules 1-2, as the impl says.
            unsafe { self.gl.uniform_4_f32_slice(Some(l), v.as_flattened()) }
        }
    }
    pub(super) fn i1(&self, n: &str, x: i32) {
        if let Some(l) = self.p.locs.get(n) {
            // SAFETY: rules 1-2, as the impl says.
            unsafe { self.gl.uniform_1_i32(Some(l), x) }
        }
    }
    pub(super) fn m4(&self, n: &str, m: &[f32; 16]) {
        if let Some(l) = self.p.locs.get(n) {
            // SAFETY: rules 1-2, as the impl says.
            unsafe { self.gl.uniform_matrix_4_f32_slice(Some(l), false, m) }
        }
    }
    pub(super) fn m3(&self, n: &str, m: &[f32; 9]) {
        if let Some(l) = self.p.locs.get(n) {
            // SAFETY: rules 1-2, as the impl says.
            unsafe { self.gl.uniform_matrix_3_f32_slice(Some(l), false, m) }
        }
    }
}

/// See-through pixels from here on: blended over what's there, their depth not written (the DS's
/// default for translucent polygons).
pub(super) fn blend_over(gl: &glow::Context) {
    // SAFETY: rule 1 (state only).
    unsafe {
        gl.enable(glow::BLEND);
        gl.blend_func_separate(
            glow::SRC_ALPHA,
            glow::ONE_MINUS_SRC_ALPHA,
            glow::ONE,
            glow::ONE_MINUS_SRC_ALPHA,
        );
        gl.depth_mask(false);
    }
}

/// Draws [`Beyond`]'s scene where its pane is in the picture, then the pane's depth alone: what is
/// drawn afterwards covers it only where it is nearer than the pane.
fn draw_beyond(
    gl: &glow::Context,
    set: &Uniforms,
    [scene, pane]: &[GpuModel; 2],
    cam: &GlCamera,
    size: (i32, i32),
) -> (usize, usize) {
    // the pane's box in the picture: nothing is drawn, or left over, outside it
    let origin = pane.placements.first().map_or([0.0; 3], |(m, _)| [m[12], m[13], m[14]]);
    let (mut lo, mut hi) = ([1.0f32; 2], [-1.0f32; 2]);
    for p in pane.model.meshes.iter().flat_map(|m| &m.positions) {
        let Some(at) = cam.project(crate::vec3::add(*p, origin)) else { return (0, 0) };
        for a in 0..2 {
            (lo[a], hi[a]) = (lo[a].min(at[a]), hi[a].max(at[a]));
        }
    }
    let pixel = |v: f32, all: i32| ((v.clamp(-1.0, 1.0) * 0.5 + 0.5) * all as f32).round() as i32;
    let (x, y) = (pixel(lo[0], size.0), pixel(lo[1], size.1));
    let (w, h) = (pixel(hi[0], size.0) - x, pixel(hi[1], size.1) - y);
    if w <= 0 || h <= 0 {
        return (0, 0);
    }
    set.i1("duo_pass", 0);
    // SAFETY: rule 1 (state only).
    unsafe {
        gl.enable(glow::SCISSOR_TEST);
        gl.scissor(x, y, w, h);
    }
    let seen = draw_model(gl, set, scene, scene.params, false);
    // SAFETY: rule 1: the depth of what is beyond is forgotten, then the pane's written alone.
    unsafe {
        gl.clear(glow::DEPTH_BUFFER_BIT);
        gl.color_mask(false, false, false, false);
    }
    let through = draw_model(gl, set, pane, pane.params, false);
    // SAFETY: rule 1 (state only).
    unsafe {
        gl.color_mask(true, true, true, true);
        gl.disable(glow::SCISSOR_TEST);
    }
    (seen.0 + through.0, seen.1 + through.1)
}

/// Draws one model's meshes for one pass; returns (draw calls, triangles).
pub(super) fn draw_model(
    gl: &glow::Context,
    set: &Uniforms,
    m: &GpuModel,
    params: ObjectParams,
    translucent: bool,
) -> (usize, usize) {
    if !m.shown || m.placements.is_empty() {
        return (0, 0);
    }
    set.f4("duo_color", params.color);
    set.f1("duo_strength", params.strength);
    set.i1("duo_effect", params.effect);
    // SAFETY: rule 2 (our vertex array).
    unsafe { gl.bind_vertex_array(Some(m.vao)) };
    let (mut calls, mut tris) = (0, 0);
    for mesh in &m.meshes {
        if translucent && !mesh.may_blend {
            continue;
        }
        let mat = m.model.materials.get(mesh.material).cloned().unwrap_or_default();
        if mat.cull == Cull::Both || mat.polygon_mode == 3 {
            continue; // nothing drawn / shadow volumes (stencil tricks we don't do)
        }
        // (the last texture is the white one: never a material's, see upload_model)
        let tex = mat.texture.filter(|&t| t + 1 < m.textures.len()).and_then(|t| m.textures.get(t)).copied();
        // SAFETY: rules 1-3: the texture is ours; first/count are within the index buffer we
        // uploaded for this model (computed from the same meshes in upload_model).
        unsafe {
            match mat.cull {
                Cull::None | Cull::Both => gl.disable(glow::CULL_FACE),
                Cull::Back => {
                    gl.enable(glow::CULL_FACE);
                    gl.cull_face(glow::BACK);
                }
                Cull::Front => {
                    gl.enable(glow::CULL_FACE);
                    gl.cull_face(glow::FRONT);
                }
            }
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, tex.or(m.textures.last().copied()));
            if tex.is_some() {
                // wrap per material (two materials may share a texture with different modes)
                let wrap = |clamp: bool, flip: bool| if clamp { glow::CLAMP_TO_EDGE } else if flip { glow::MIRRORED_REPEAT } else { glow::REPEAT } as i32;
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, wrap(mat.clamp[0], mat.flip[0]));
                gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, wrap(mat.clamp[1], mat.flip[1]));
            }
        }
        set.i1("duo_textured", tex.is_some() as i32);
        set.i1("duo_poly_mode", mat.polygon_mode as i32);
        set.i1("duo_lit", mat.lit as i32);
        set.f2("duo_sway", mat.bend.reach, mat.bend.share.unwrap_or(-1.0));
        // the same mesh at each place (one sawmill's blade and the next)
        for (model, normal) in &m.placements {
            set.m4("duo_model", model);
            set.m3("duo_normal", normal);
            // SAFETY: as above (rule 3: byte offset = first × 4 bytes per u32 index).
            unsafe { gl.draw_elements(glow::TRIANGLES, mesh.count, glow::UNSIGNED_INT, mesh.first * 4) };
            calls += 1;
            tris += mesh.count as usize / 3;
        }
    }
    (calls, tris)
}

/// Uploads one model: one vertex buffer + one index buffer for all its meshes, its textures
/// (packed and uploaded as a card is: `super::upload`).
fn upload_model(gl: &glow::Context, inst: &ModelInstance) -> Result<GpuModel, String> {
    let m = &inst.model;
    let mut packed = Packer::default();
    let mut meshes = Vec::new();
    let partial_alpha: Vec<bool> = m.textures.iter().map(has_partial_alpha).collect();
    for mesh in &m.meshes {
        let tex = m.materials.get(mesh.material).and_then(|x| x.texture);
        let may_blend =
            colors_blend(&mesh.colors) || tex.is_some_and(|t| partial_alpha.get(t).copied().unwrap_or(false));
        if let Some((first, count)) = packed.mesh(mesh) {
            meshes.push(GpuMesh { first, count, material: mesh.material, may_blend });
        }
    }
    let buffers = vertex_array(gl)?;
    fill(gl, buffers, &packed, glow::STATIC_DRAW);
    let (vao, vbo, ebo) = buffers;
    let mut textures = Vec::new();
    for t in &m.textures {
        textures.push(upload_texture(gl, t)?);
    }
    // and a 1×1 white texture last, bound for untextured meshes (a sampler with no texture bound
    // reads black and some drivers warn about it)
    textures.push(upload_rgba(gl, 1, 1, &[255; 4])?);
    Ok(GpuModel {
        vao,
        vbo,
        ebo,
        meshes,
        textures,
        model: inst.model.clone(),
        placements: vec![(moved_to(inst.origin), IDENTITY3)],
        params: inst.params,
        shown: true,
    })
}

/// The 3 × 3 identity, column-major (the normal matrix of a model only moved).
pub(super) const IDENTITY3: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

/// The 4 × 4 identity.
pub(super) const IDENTITY4: [f32; 16] =
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// The matrix that turns a model's normals as `model` (column-major) turns its points, column-
/// major: [`Mat4::normal_matrix`] (sign-corrected for a mirrored piece; the vertex shader makes
/// the normal one long again). A plain `mat3(duo_model)` tilts the normals of a piece grown more
/// one way than another (review L7).
pub(super) fn normal_matrix(model: &[f32; 16]) -> [f32; 9] {
    let rows = Mat4::from_cols(model).normal_matrix();
    std::array::from_fn(|i| rows[i % 3][i / 3])
}

/// The transform that moves a model's (0, 0, 0) to `o`, column-major.
fn moved_to(o: [f32; 3]) -> [f32; 16] {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, o[0], o[1], o[2], 1.0]
}

/// Frees one model's GPU objects.
fn free_model(gl: &glow::Context, m: GpuModel) {
    // SAFETY: rule 2: each handle deleted once; `m` is consumed so they can't be used again.
    unsafe {
        gl.delete_vertex_array(m.vao);
        gl.delete_buffer(m.vbo);
        gl.delete_buffer(m.ebo);
        for t in m.textures {
            gl.delete_texture(t);
        }
    }
}

fn free_offscreen(gl: &glow::Context, o: Offscreen) {
    // SAFETY: rule 2, as free_model.
    unsafe {
        gl.delete_framebuffer(o.fb);
        gl.delete_texture(o.color);
        gl.delete_texture(o.depth);
    }
}

/// The framebuffer bound now (to bind it back after drawing off-screen).
///
/// In the browser it's always the canvas's own (`None`: egui draws straight into it), and glow's
/// WebGL lookup panics when asked for that one (WebGL answers `null`), so it isn't asked there.
///
/// # Safety
/// Rule 1 (a current GL context).
unsafe fn bound_framebuffer(gl: &glow::Context) -> Option<glow::Framebuffer> {
    if cfg!(target_arch = "wasm32") {
        None
    } else {
        // SAFETY: rule 1, the caller's.
        unsafe { gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING) }
    }
}

/// Nearest filtering, clamped edges, for the bound texture.
///
/// # Safety
/// A texture must be bound to TEXTURE_2D on the current context (rule 1).
pub(super) unsafe fn nearest_clamp(gl: &glow::Context) {
    // SAFETY: the caller keeps the rule above.
    unsafe {
        for (p, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::NEAREST),
            (glow::TEXTURE_MAG_FILTER, glow::NEAREST),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
        }
    }
}

/// Compiles and links a vertex + fragment pair; the error text names the stage that failed.
fn link(gl: &glow::Context, vs: &str, fs: &str) -> Result<Program, String> {
    // SAFETY: rules 1, 2, 4: new shader objects, deleted before returning; the program is
    // returned to the caller (who owns it) or deleted on failure.
    unsafe {
        let program = gl.create_program()?;
        let mut shaders = Vec::new();
        let mut err = None;
        for (kind, src, name) in
            [(glow::VERTEX_SHADER, vs, "vertex"), (glow::FRAGMENT_SHADER, fs, "fragment")]
        {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, src);
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                err.get_or_insert(format!("{name} shader:\n{}", gl.get_shader_info_log(s).trim()));
            }
            gl.attach_shader(program, s);
            shaders.push(s);
        }
        if err.is_none() {
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                err = Some(format!("link:\n{}", gl.get_program_info_log(program).trim()));
            }
        }
        for s in shaders {
            gl.detach_shader(program, s);
            gl.delete_shader(s);
        }
        if let Some(e) = err {
            gl.delete_program(program);
            return Err(e);
        }
        let mut locs = HashMap::new();
        for &n in UNIFORMS {
            if let Some(l) = gl.get_uniform_location(program, n) {
                locs.insert(n, l);
            }
        }
        Ok(Program { program, locs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The column-major list holds the same matrix as dsmodel's rows (the math: dsmodel's tests).
    #[test]
    fn the_normal_matrix_goes_column_major() {
        let m = Mat4::scale([-4.0, 1.0, 2.0]).mul(&Mat4::axis(1, 30.0));
        let (cols, rows) = (normal_matrix(&m.to_cols()), m.normal_matrix());
        for (i, x) in cols.iter().enumerate() {
            assert_eq!(*x, rows[i % 3][i / 3]);
        }
        assert_eq!(normal_matrix(&moved_to([1.0, 2.0, 3.0])), IDENTITY3);
    }
}
