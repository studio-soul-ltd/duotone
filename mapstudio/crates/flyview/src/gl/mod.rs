//! The OpenGL renderer: real GPU drawing (depth buffer, per-material culling, textures with the
//! DS's wrap modes, the DS's two alpha passes) with **shaders shared with our melonDS**, kept in
//! `shaders/` at the repository root.
//!
//! - `shaders.rs`: finds and live-reloads `shaders/*.glsl`, and assembles each stage's GLSL
//!   (WebGL2 / GLES 3.0 or desktop GL 3.3 core) from the host prelude + `include/duo.glsl` + the
//!   file.
//! - `renderer.rs`: [`GlScene`], the GPU objects and the draw.
//! - `guests.rs`: the shadows of cards that someone else draws, for the scenes that have some.
//! - `mirror.rs`: what a floor mirrors, for the scenes that ask for it.
//! - `shadow.rs`: the sun's shadows, for the scenes that ask for them.
//! - this file: the camera ([`GlCamera::look_at`]) and [`Capture`], drawing a frame into an
//!   off-screen picture and reading it back (the flythrough's frames, tests).
//!
//! Everything takes a `glow::Context` the caller made and made current: Map Studio's is eframe's,
//! the app's is its own off-screen one (OpenGL 3.3 core or newer, or GLES 3; on a Mac ask for 4.1
//! core: docs/OPENING_SCENE_SPIKE.md). This crate never makes a context itself.

mod cards;
mod guests;
mod mirror;
// Rust note: a private module (`mod`, not `pub mod`): only the renderer and the card layer use it.
pub mod renderer;
pub mod shaders;
mod shadow;
mod upload;

pub use cards::KEEP_FRAMES;
pub use guests::{GuestCorner, Mask};
pub use renderer::{
    Beyond, DrawOptions, GlCamera, GlScene, Layer, ModelInstance, ObjectParams, ShaderSet, Target, LAYERS,
};
pub use shadow::SunView;

use crate::vec3::{cross, dot, norm, sub, V3};
use glow::HasContext as _;

impl GlCamera {
    /// A camera at `eye` looking at `target` (world up = +y), `fov_y` radians across the height,
    /// for a view `aspect` = width / height. Column-major matrices, right-handed, like OpenGL's
    /// gluLookAt / gluPerspective, so a point projects where Map Studio's CPU painter puts it.
    pub fn look_at(eye: V3, target: V3, fov_y: f32, aspect: f32, near: f32, far: f32) -> GlCamera {
        GlCamera::look_at_rolled(eye, target, 0.0, fov_y, aspect, near, far)
    }

    /// [`GlCamera::look_at`] leaning `roll` radians about the line of sight (above 0 = the
    /// picture's top leans right, as a flyer leans into a right turn).
    pub fn look_at_rolled(
        eye: V3,
        target: V3,
        roll: f32,
        fov_y: f32,
        aspect: f32,
        near: f32,
        far: f32,
    ) -> GlCamera {
        let view = view_matrix(eye, target, roll);
        let t = 1.0 / (fov_y * 0.5).tan();
        #[rustfmt::skip]
        let proj = [
            t / aspect, 0.0, 0.0, 0.0,
            0.0, t, 0.0, 0.0,
            0.0, 0.0, (far + near) / (near - far), -1.0,
            0.0, 0.0, 2.0 * far * near / (near - far), 0.0,
        ];
        GlCamera { view, proj, eye, near, far }
    }

    /// An orthographic camera at `eye` looking at `target` (world up = +y): no perspective, a
    /// thing is the same size wherever it is. `half_height` world units fit from the middle to
    /// the top of the view; `aspect` = width / height. (The Pocket Dimension's isometric view.)
    pub fn ortho(eye: V3, target: V3, half_height: f32, aspect: f32, near: f32, far: f32) -> GlCamera {
        let (h, w) = (half_height.max(1e-3), half_height.max(1e-3) * aspect);
        #[rustfmt::skip]
        let proj = [
            1.0 / w, 0.0, 0.0, 0.0,
            0.0, 1.0 / h, 0.0, 0.0,
            0.0, 0.0, -2.0 / (far - near), 0.0,
            0.0, 0.0, -(far + near) / (far - near), 1.0,
        ];
        GlCamera { view: view_matrix(eye, target, 0.0), proj, eye, near, far }
    }

    /// Where a world point lands in normalised device coordinates (-1..1 across and up), or
    /// `None` behind the camera. (Tests and picking.)
    pub fn project(&self, p: V3) -> Option<[f32; 3]> {
        let c = self.clip(p);
        (c[3] > 0.0).then(|| [c[0] / c[3], c[1] / c[3], c[2] / c[3]])
    }

    /// A world point in clip space (x, y, z, w: inside the view when each of x, y, z lies
    /// between -w and w).
    pub fn clip(&self, p: V3) -> [f32; 4] {
        let m = |a: &[f32; 16], v: [f32; 4]| -> [f32; 4] {
            let mut o = [0.0; 4];
            for (r, out) in o.iter_mut().enumerate() {
                *out = (0..4).map(|c| a[c * 4 + r] * v[c]).sum();
            }
            o
        };
        m(&self.proj, m(&self.view, [p[0], p[1], p[2], 1.0]))
    }
}

/// The view matrix of an eye at `eye` looking at `target`, world up = +y (gluLookAt's), leaning
/// `roll` radians about the line of sight.
fn view_matrix(eye: V3, target: V3, roll: f32) -> [f32; 16] {
    let f = norm(sub(target, eye));
    let (level_r, level_u) = {
        let r = norm(cross(f, [0.0, 1.0, 0.0]));
        (r, cross(r, f))
    };
    // the lean: right and up turned about the line of sight, up toward right
    let (s, c) = roll.sin_cos();
    let r: V3 = std::array::from_fn(|a| level_r[a] * c - level_u[a] * s);
    let u: V3 = std::array::from_fn(|a| level_u[a] * c + level_r[a] * s);
    // Rust note: a `[f32; 16]` literal; OpenGL reads it column by column (column-major), so each
    // line below is one column.
    #[rustfmt::skip]
    let view = [
        r[0], u[0], -f[0], 0.0,
        r[1], u[1], -f[1], 0.0,
        r[2], u[2], -f[2], 0.0,
        -dot(r, eye), -dot(u, eye), dot(f, eye), 1.0,
    ];
    view
}

/// Pixels read back by [`Capture::frame`]: RGBA, top row first, `size` wide and high.
pub type CapturedFrame = (Vec<u8>, (i32, i32));

/// An off-screen colour picture of a fixed size that frames are drawn into and read back from
/// (made on first use, made again when the size changes). Not for the browser: it asks which
/// framebuffer is bound, which glow can't answer under WebGL.
///
/// # Safety (the `unsafe` blocks here)
/// The same rules as `renderer.rs`: the context the picture was made on is current, and the
/// handles are ours (made here, deleted only here or in [`Capture::destroy`]).
#[derive(Default)]
pub struct Capture {
    target: Option<CaptureTarget>,
}

struct CaptureTarget {
    fb: glow::Framebuffer,
    color: glow::Texture,
    size: (i32, i32),
}

impl Capture {
    /// Draws `scene` at exactly `size` pixels into the off-screen picture and reads it back, top
    /// row first. The framebuffer bound before is bound again afterwards. `None` when the
    /// picture can't be made.
    pub fn frame(
        &mut self,
        gl: &glow::Context,
        scene: &mut GlScene,
        size: (i32, i32),
        cam: &GlCamera,
        shaders: &ShaderSet,
        opts: &DrawOptions,
    ) -> Option<CapturedFrame> {
        let fb = self.ensure(gl, size)?;
        // SAFETY: the caller made the context current, and `fb` was made on it by `ensure`;
        // the framebuffer bound before is put back afterwards.
        let previous = unsafe {
            let prev = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
            prev
        };
        let whole = [0, 0, size.0, size.1];
        scene.draw(gl, cam, shaders, opts, Target { viewport: whole, scissor: whole });
        let mut pixels = vec![0u8; size.0 as usize * size.1 as usize * 4];
        // SAFETY: as above; the buffer holds exactly width × height RGBA bytes, which is what
        // read_pixels writes for this size and format (pack alignment 4 = rows of whole RGBA
        // pixels, no padding).
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
            gl.pixel_store_i32(glow::PACK_ALIGNMENT, 4);
            gl.read_pixels(
                0,
                0,
                size.0,
                size.1,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut pixels)),
            );
            gl.bind_framebuffer(glow::FRAMEBUFFER, previous);
        }
        // OpenGL's rows go up from the bottom: turn them over (top row first, like a PNG)
        let row = size.0 as usize * 4;
        let flipped: Vec<u8> = pixels.chunks_exact(row).rev().flatten().copied().collect();
        Some((flipped, size))
    }

    /// Frees the picture (on the context it was made on, current).
    pub fn destroy(&mut self, gl: &glow::Context) {
        if let Some(old) = self.target.take() {
            // SAFETY: the context is current (the caller's promise) and these were made on it;
            // our only copy of the handles goes with `old`.
            unsafe {
                gl.delete_framebuffer(old.fb);
                gl.delete_texture(old.color);
            }
        }
    }

    /// Makes (or remakes at a new size) the picture; returns its framebuffer.
    fn ensure(&mut self, gl: &glow::Context, size: (i32, i32)) -> Option<glow::Framebuffer> {
        if let Some(c) = self.target.as_ref().filter(|c| c.size == size) {
            return Some(c.fb);
        }
        self.destroy(gl);
        // SAFETY: the context is current; new objects only; `Slice(None)` = allocate, no data.
        let made = unsafe {
            let color = gl.create_texture().ok()?;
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
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            gl.bind_texture(glow::TEXTURE_2D, None);
            let prev = gl.get_parameter_framebuffer(glow::FRAMEBUFFER_BINDING);
            let fb = gl.create_framebuffer().ok()?;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
            gl.framebuffer_texture_2d(
                glow::FRAMEBUFFER,
                glow::COLOR_ATTACHMENT0,
                glow::TEXTURE_2D,
                Some(color),
                0,
            );
            let ok = gl.check_framebuffer_status(glow::FRAMEBUFFER) == glow::FRAMEBUFFER_COMPLETE;
            gl.bind_framebuffer(glow::FRAMEBUFFER, prev);
            if !ok {
                gl.delete_framebuffer(fb);
                gl.delete_texture(color);
                return None;
            }
            CaptureTarget { fb, color, size }
        };
        let fb = made.fb;
        self.target = Some(made);
        Some(fb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_projects_the_target_to_the_middle() {
        let cam = GlCamera::look_at(
            [100.0, 300.0, 400.0],
            [256.0, 0.0, 256.0],
            50f32.to_radians(),
            1.5,
            1.0,
            5000.0,
        );
        let c = cam.project([256.0, 0.0, 256.0]).unwrap();
        assert!(c[0].abs() < 1e-4 && c[1].abs() < 1e-4, "{c:?}");
        assert!(c[2] > -1.0 && c[2] < 1.0);
        // a point above the target is higher on screen; behind the eye is None
        assert!(cam.project([256.0, 50.0, 256.0]).unwrap()[1] > 0.0);
        assert!(cam.project([-500.0, 900.0, 600.0]).is_none());
    }
}
