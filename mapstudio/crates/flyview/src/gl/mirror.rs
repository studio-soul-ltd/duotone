//! What a mirroring floor shows ([`super::DrawOptions::mirror`]): the scene's models drawn once more,
//! small, as they look from under it. A shader asks for it with `duo_mirrored` (a battle place's
//! puddles do); the floor itself needs nothing.
//!
//! Safety: the rules at the top of `renderer.rs`.

use super::upload::bind_unit;
use glow::HasContext as _;

use super::renderer::{blend_over, draw_model, GlCamera, GpuModel, Uniforms};

/// How many lines its picture has (as wide as the view's shape asks for).
const LINES: i32 = 270;
/// What lies less than this above the floor isn't in it: the floor, and what is painted on it.
const ABOVE: f32 = 0.06;
/// The height below which nothing is left out: the whole scene is drawn.
const NO_FLOOR: f32 = f32::MIN;

/// The picture on the GPU.
#[derive(Default)]
pub(super) struct Mirror {
    made: Option<Picture>,
}

struct Picture {
    fb: glow::Framebuffer,
    color: glow::Texture,
    depth: glow::Renderbuffer,
    size: (i32, i32),
}

/// The camera as far under a floor at `height` as `cam` is above it. A spot on the floor is at the
/// same place in both their pictures, so a shader finds what it mirrors with the camera it has.
fn under(cam: &GlCamera, height: f32) -> GlCamera {
    // (`view` after the reflection y → 2 × height − y)
    let v = &cam.view;
    let view = std::array::from_fn(|i| match i {
        4..=7 => -v[i],
        12..=15 => v[i] + 2.0 * height * v[i - 8],
        _ => v[i],
    });
    GlCamera { view, eye: [cam.eye[0], 2.0 * height - cam.eye[1], cam.eye[2]], ..*cam }
}

impl Mirror {
    /// Draws what a floor at `height` mirrors of `models` for `cam` and hands it to the program
    /// behind `set`, whose light must be set already (`None`: tells it that nothing is mirrored).
    /// `size`: the view's. Leaves its own framebuffer bound and the viewport changed when it drew;
    /// the camera and the pass are the caller's to set afterwards.
    pub(super) fn apply(
        &mut self,
        gl: &glow::Context,
        set: &Uniforms,
        height: Option<f32>,
        cam: &GlCamera,
        size: (i32, i32),
        models: &[GpuModel],
    ) -> Result<(), String> {
        set.i1("duo_mirror", 2);
        set.i1("duo_mirror_on", 0);
        set.f1("duo_floor", NO_FLOOR);
        let Some(height) = height else { return Ok(()) };
        let size = ((LINES * size.0 / size.1).max(1), LINES);
        if self.made.as_ref().is_some_and(|p| p.size != size) {
            self.destroy(gl);
        }
        let picture = match &self.made {
            Some(p) => p,
            None => self.made.insert(make(gl, size)?),
        };
        bind(gl, None);
        // SAFETY: rules 1-2.
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(picture.fb));
            gl.viewport(0, 0, size.0, size.1);
            gl.clear(glow::COLOR_BUFFER_BIT | glow::DEPTH_BUFFER_BIT);
            // (a mirror turns every triangle round)
            gl.front_face(glow::CW);
        }
        set.camera(&under(cam, height));
        set.f1("duo_floor", height + ABOVE);
        for pass in 0..2 {
            set.i1("duo_pass", pass);
            if pass == 1 {
                blend_over(gl);
            }
            for m in models {
                draw_model(gl, set, m, m.params, pass == 1);
            }
        }
        // SAFETY: rule 1 (state only): as `GlScene::draw` had it.
        unsafe {
            gl.front_face(glow::CCW);
            gl.disable(glow::BLEND);
            gl.depth_mask(true);
        }
        bind(gl, Some(picture.color));
        set.f1("duo_floor", NO_FLOOR);
        set.i1("duo_mirror_on", 1);
        Ok(())
    }

    /// The scene is drawn: nothing of ours stays bound.
    pub(super) fn done(&self, gl: &glow::Context) {
        if self.made.is_some() {
            bind(gl, None);
        }
    }

    pub(super) fn destroy(&mut self, gl: &glow::Context) {
        if let Some(p) = self.made.take() {
            // SAFETY: rule 2: each deleted once.
            unsafe {
                gl.delete_framebuffer(p.fb);
                gl.delete_texture(p.color);
                gl.delete_renderbuffer(p.depth);
            }
        }
    }
}

/// Unit 2 is the mirror's; it holds nothing while the picture is drawn into.
fn bind(gl: &glow::Context, texture: Option<glow::Texture>) {
    bind_unit(gl, glow::TEXTURE2, texture);
}

/// Makes the picture and its framebuffer.
fn make(gl: &glow::Context, size: (i32, i32)) -> Result<Picture, String> {
    // SAFETY: rules 1, 4: new objects; `Slice(None)` = allocate without data. Deleted again when
    // the driver won't have them.
    unsafe {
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
        for (p, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
        let depth = gl.create_renderbuffer().inspect_err(|_| gl.delete_texture(color))?;
        gl.bind_renderbuffer(glow::RENDERBUFFER, Some(depth));
        gl.renderbuffer_storage(glow::RENDERBUFFER, glow::DEPTH_COMPONENT24, size.0, size.1);
        gl.bind_renderbuffer(glow::RENDERBUFFER, None);
        let fb = gl.create_framebuffer().inspect_err(|_| {
            gl.delete_texture(color);
            gl.delete_renderbuffer(depth);
        })?;
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
        let part = glow::COLOR_ATTACHMENT0;
        gl.framebuffer_texture_2d(glow::FRAMEBUFFER, part, glow::TEXTURE_2D, Some(color), 0);
        gl.framebuffer_renderbuffer(
            glow::FRAMEBUFFER,
            glow::DEPTH_ATTACHMENT,
            glow::RENDERBUFFER,
            Some(depth),
        );
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        if status != glow::FRAMEBUFFER_COMPLETE {
            gl.delete_framebuffer(fb);
            gl.delete_texture(color);
            gl.delete_renderbuffer(depth);
            return Err(format!("mirror framebuffer incomplete ({status:#x})"));
        }
        Ok(Picture { fb, color, depth, size })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsmodel::math::Mat4;

    /// From under the floor a thing looks as its mirror image does from above, and the floor the
    /// same from both.
    #[test]
    fn the_camera_under_the_floor_sees_the_mirror_image() {
        let view = [0.8, 0.1, 0.6, 0.0, 0.0, 0.98, -0.2, 0.0, -0.6, 0.2, 0.77, 0.0, 1.0, -5.0, -17.0, 1.0];
        let cam = GlCamera { view, proj: view, eye: [5.0, 6.0, 17.0], near: 1.0, far: 100.0 };
        let height = 0.5;
        let below = under(&cam, height);
        assert_eq!(below.eye, [5.0, -5.0, 17.0]);
        for p in [[3.0, 4.0, -2.0], [-1.0, height, 9.0]] {
            let image = [p[0], 2.0 * height - p[1], p[2]];
            let (a, b) = (Mat4::from_cols(&below.view).point(p), Mat4::from_cols(&cam.view).point(image));
            assert!(a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4), "{a:?} {b:?}");
        }
    }
}
