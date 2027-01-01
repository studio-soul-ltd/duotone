//! Guests: cards someone else draws (the battle's fighters, which the game draws itself), known to
//! the scene only by the shadow they throw. Each frame hands over where their corners stand and a
//! *mask*, one byte a texel, that says where their pictures are solid; they are drawn as the sun sees
//! them into a depth picture of their own, so the scene's ([`super::shadow`]) keeps from frame to
//! frame. `duo_sunlit` asks both.
//!
//! Safety: the rules at the top of `renderer.rs`.

use super::upload::bind_unit;
use glow::HasContext as _;

use super::renderer::{ObjectParams, Uniforms, IDENTITY3, IDENTITY4};
use super::shadow::{self, SunView};
use super::upload::{fill, vertex_array, Packer};

/// One corner of a card: where it stands in the world, and its place in the mask (0..1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct GuestCorner {
    /// World position.
    pub at: [f32; 3],
    /// Mask coordinate.
    pub uv: [f32; 2],
}

/// Where the guests' pictures are solid: `width` × `height` bytes, 255 solid, 0 clear.
#[derive(Clone, Copy, Debug)]
pub struct Mask<'a> {
    /// Texels across.
    pub width: i32,
    /// Texels down.
    pub height: i32,
    /// Row by row.
    pub solid: &'a [u8],
}

/// The guests on the GPU.
#[derive(Default)]
pub(super) struct Guests {
    packed: Packer,
    /// Indices to draw (0: nobody is there).
    count: i32,
    mask: Option<glow::Texture>,
    buffers: Option<(glow::VertexArray, glow::Buffer, glow::Buffer)>,
    picture: Option<(glow::Framebuffer, glow::Texture)>,
}

/// Unit 3 is theirs; it holds nothing while the picture is drawn into.
fn bind(gl: &glow::Context, texture: Option<glow::Texture>) {
    bind_unit(gl, glow::TEXTURE3, texture);
}

impl Guests {
    /// Who is there from now on; `mask`: when it has changed.
    pub(super) fn set(
        &mut self,
        gl: &glow::Context,
        cards: &[[GuestCorner; 4]],
        mask: Option<Mask>,
    ) -> Result<(), String> {
        self.count = 0;
        self.packed.clear();
        for card in cards {
            self.packed.corners(card.map(|c| (c.at, c.uv)));
        }
        if let Some(mask) = mask {
            self.send(gl, mask)?;
        }
        if cards.is_empty() {
            return Ok(());
        }
        let buffers = match self.buffers {
            Some(made) => made,
            None => *self.buffers.insert(vertex_array(gl)?),
        };
        fill(gl, buffers, &self.packed, glow::STREAM_DRAW);
        self.count = (self.packed.indices.len() / size_of::<u32>()) as i32;
        Ok(())
    }

    fn send(&mut self, gl: &glow::Context, mask: Mask) -> Result<(), String> {
        if mask.width < 1 || mask.solid.len() != mask.width as usize * mask.height as usize {
            return Err("the guests' mask isn't its size".into());
        }
        // SAFETY: rules 1, 2, 4: our texture; `solid` is width × height bytes and lives through the
        // call.
        unsafe {
            let texture = match self.mask {
                Some(t) => t,
                None => *self.mask.insert(gl.create_texture()?),
            };
            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                glow::R8 as i32,
                mask.width,
                mask.height,
                0,
                glow::RED,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(mask.solid)),
            );
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
            super::renderer::nearest_clamp(gl);
            // (what the sun sees goes by a texture's alpha)
            gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_SWIZZLE_A, glow::RED as i32);
            gl.bind_texture(glow::TEXTURE_2D, None);
        }
        Ok(())
    }

    /// Draws them as `sun` sees them and hands the picture to the program behind `set`, after
    /// [`super::shadow::Shadows::apply`]: the sun is the same. The framebuffer, viewport, camera and
    /// pass are the caller's to set afterwards.
    pub(super) fn apply(
        &mut self,
        gl: &glow::Context,
        set: &Uniforms,
        sun: Option<&SunView>,
    ) -> Result<(), String> {
        // (always: two kinds of sampler must not share a unit)
        set.i1("duo_guest_shadow", 3);
        set.i1("duo_guest_shadow_on", 0);
        let (Some(sun), Some((vao, _, _)), Some(mask)) = (sun, self.buffers, self.mask) else {
            return Ok(());
        };
        if self.count == 0 {
            return Ok(());
        }
        let (fb, depth) = match self.picture {
            Some(made) => made,
            None => *self.picture.insert(shadow::make(gl)?),
        };
        bind(gl, None);
        shadow::begin(gl, set, fb, sun);
        let params = ObjectParams::default();
        set.m4("duo_model", &IDENTITY4);
        set.m3("duo_normal", &IDENTITY3);
        set.f4("duo_color", params.color);
        set.f1("duo_strength", params.strength);
        set.i1("duo_effect", params.effect);
        set.i1("duo_textured", 1);
        set.f2("duo_sway", 0.0, -1.0);
        // SAFETY: rules 1-3: our vertex array and texture; `count` indices were filled by `set`.
        unsafe {
            gl.bind_vertex_array(Some(vao));
            gl.disable(glow::CULL_FACE);
            gl.bind_texture(glow::TEXTURE_2D, Some(mask));
            gl.draw_elements(glow::TRIANGLES, self.count, glow::UNSIGNED_INT, 0);
            gl.bind_vertex_array(None);
        }
        shadow::end(gl);
        bind(gl, Some(depth));
        set.i1("duo_guest_shadow_on", 1);
        Ok(())
    }

    /// The scene is drawn: nothing of ours stays bound.
    pub(super) fn done(&self, gl: &glow::Context) {
        if self.picture.is_some() {
            bind(gl, None);
        }
    }

    pub(super) fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: rule 2: each deleted once.
        unsafe {
            if let Some(t) = self.mask.take() {
                gl.delete_texture(t);
            }
            if let Some((vao, vbo, ebo)) = self.buffers.take() {
                gl.delete_vertex_array(vao);
                gl.delete_buffer(vbo);
                gl.delete_buffer(ebo);
            }
            if let Some((fb, depth)) = self.picture.take() {
                gl.delete_framebuffer(fb);
                gl.delete_texture(depth);
            }
        }
        self.count = 0;
    }
}
