//! The sun's shadows: the scene's casters ([`super::ObjectParams::casts`]) drawn once as the sun
//! sees them, into a depth picture. A shader asks it with `duo_sunlit` whether the sun reaches a
//! spot. It is drawn again only when the sun or a caster has moved.
//!
//! Safety: the rules at the top of `renderer.rs`.

use super::upload::bind_unit;
use glow::HasContext as _;

use super::renderer::{draw_model, GpuModel, Uniforms};
use crate::vec3::{cross, dot, norm, V3};

/// Its picture's width and height.
const SIZE: i32 = 2048;

/// Where the sun stands and what it lights, for [`super::DrawOptions::sun`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SunView {
    /// World to the sun's picture (-1 to 1 each way), column-major.
    matrix: [f32; 16],
}

impl SunView {
    /// A sun that shines from the direction `from` on everything within `radius` of `middle`
    /// (shadows from outside there are missed, and nothing outside is in shadow).
    pub fn new(from: V3, middle: V3, radius: f32) -> SunView {
        let back = norm(from);
        // (any direction but the sun's own will do for "up")
        let right = norm(cross(if back[1].abs() > 0.99 { [0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0] }, back));
        let up = cross(back, right);
        let row = |axis: V3, k: f32| [axis[0] * k, axis[1] * k, axis[2] * k, -dot(axis, middle) * k];
        // (depth grows away from the sun)
        let rows =
            [row(right, 1.0 / radius), row(up, 1.0 / radius), row(back, -1.0 / radius), [0.0, 0.0, 0.0, 1.0]];
        SunView { matrix: std::array::from_fn(|i| rows[i % 4][i / 4]) }
    }
}

/// The depth picture on the GPU.
#[derive(Default)]
pub(super) struct Shadows {
    made: Option<(glow::Framebuffer, glow::Texture)>,
    /// The sun it was last drawn for; `None`: a caster has changed since.
    drawn: Option<SunView>,
}

impl Shadows {
    /// A caster moved, came or went.
    pub(super) fn stale(&mut self) {
        self.drawn = None;
    }

    /// Makes the picture up to date for `sun` and hands it to the program behind `set` (`None`:
    /// tells it that nothing is in shadow). Leaves its own framebuffer bound and the viewport
    /// changed when it had to draw; `set`'s camera and pass are the caller's to set afterwards.
    pub(super) fn apply<'m>(
        &mut self,
        gl: &glow::Context,
        set: &Uniforms,
        sun: Option<&SunView>,
        models: impl Iterator<Item = &'m GpuModel>,
    ) -> Result<(), String> {
        // Unit 1 is the shadows'; it holds nothing while the picture is drawn into.
        let bind = |texture| bind_unit(gl, glow::TEXTURE1, texture);
        // (always, even without a sun: two kinds of sampler must not share a unit)
        set.i1("duo_shadow", 1);
        set.i1("duo_shadow_on", 0);
        let Some(sun) = sun else { return Ok(()) };
        let (fb, depth) = match self.made {
            Some(made) => made,
            None => *self.made.insert(make(gl)?),
        };
        if self.drawn != Some(*sun) {
            bind(None);
            begin(gl, set, fb, sun);
            for m in models.filter(|m| m.params.casts) {
                draw_model(gl, set, m, m.params, false);
            }
            end(gl);
            self.drawn = Some(*sun);
        }
        bind(Some(depth));
        set.m4("duo_sun_view", &sun.matrix);
        set.i1("duo_shadow_on", 1);
        Ok(())
    }

    pub(super) fn destroy(&mut self, gl: &glow::Context) {
        if let Some((fb, depth)) = self.made.take() {
            // SAFETY: rule 2: each deleted once.
            unsafe {
                gl.delete_framebuffer(fb);
                gl.delete_texture(depth);
            }
        }
        self.drawn = None;
    }
}

/// From here on, what is drawn goes into the depth picture of `fb` as `sun` sees it.
pub(super) fn begin(gl: &glow::Context, set: &Uniforms, fb: glow::Framebuffer, sun: &SunView) {
    // SAFETY: rules 1-2.
    unsafe {
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
        gl.viewport(0, 0, SIZE, SIZE);
        gl.clear(glow::DEPTH_BUFFER_BIT);
        // (a little deeper than it is, or a lit face would shade itself)
        gl.enable(glow::POLYGON_OFFSET_FILL);
        gl.polygon_offset(1.5, 4.0);
    }
    set.m4("duo_view", &sun.matrix);
    set.m4("duo_proj", &super::renderer::IDENTITY4);
    set.i1("duo_pass", 3);
}

/// Until here.
pub(super) fn end(gl: &glow::Context) {
    // SAFETY: rule 1.
    unsafe { gl.disable(glow::POLYGON_OFFSET_FILL) };
}

/// A framebuffer with nothing but a depth picture that compares when it is read. Leaves it bound.
pub(super) fn make(gl: &glow::Context) -> Result<(glow::Framebuffer, glow::Texture), String> {
    // SAFETY: rules 1, 4: new objects; `Slice(None)` = allocate without data. Deleted again when
    // the driver won't have them.
    unsafe {
        let depth = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(depth));
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::DEPTH_COMPONENT24 as i32,
            SIZE,
            SIZE,
            0,
            glow::DEPTH_COMPONENT,
            glow::UNSIGNED_INT,
            glow::PixelUnpackData::Slice(None),
        );
        for (p, v) in [
            (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
            (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
            (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
            (glow::TEXTURE_COMPARE_MODE, glow::COMPARE_REF_TO_TEXTURE),
            (glow::TEXTURE_COMPARE_FUNC, glow::LEQUAL),
        ] {
            gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
        let fb = match gl.create_framebuffer() {
            Ok(fb) => fb,
            Err(e) => {
                gl.delete_texture(depth);
                return Err(e);
            }
        };
        gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fb));
        gl.framebuffer_texture_2d(
            glow::FRAMEBUFFER,
            glow::DEPTH_ATTACHMENT,
            glow::TEXTURE_2D,
            Some(depth),
            0,
        );
        gl.draw_buffers(&[glow::NONE]);
        gl.read_buffer(glow::NONE);
        let status = gl.check_framebuffer_status(glow::FRAMEBUFFER);
        if status != glow::FRAMEBUFFER_COMPLETE {
            gl.delete_framebuffer(fb);
            gl.delete_texture(depth);
            return Err(format!("shadow framebuffer incomplete ({status:#x})"));
        }
        Ok((fb, depth))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsmodel::math::Mat4;

    /// The middle is the middle of the picture; toward the sun is nearer; the rim is the rim.
    #[test]
    fn the_sun_sees_what_is_round_the_middle() {
        let middle = [1.0, 2.0, -6.0];
        for from in [[-34.0, 52.0, -22.0], [0.0, 1.0, 0.0]] {
            let m = Mat4::from_cols(&SunView::new(from, middle, 20.0).matrix);
            let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
            assert!(near(m.point(middle), [0.0; 3]));
            let toward: V3 = std::array::from_fn(|k| middle[k] + norm(from)[k] * 20.0);
            assert!(near(m.point(toward), [0.0, 0.0, -1.0]));
        }
    }
}
