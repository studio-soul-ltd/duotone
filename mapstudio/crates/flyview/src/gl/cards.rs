//! The card layer: pictures that stay on the GPU, corners that change every frame.
//!
//! People in the opening and Pokémon on the island are cards ([`PictureMesh`]: a few triangles
//! and one picture) that turn to the camera, so their corners change every frame, but their
//! pictures don't. [`super::GlScene::upload`] (the other layers) uploads a model's pictures with
//! it, so a sprite model made each frame sent every picture again each frame: the Pocket
//! Dimension's measurement (docs/POCKET_DIMENSION.md 6.0 "Measured") found that was most of a
//! frame on the phone. Here a picture is uploaded the first time it is drawn and kept; each
//! frame sends only the corners (one vertex buffer for all the cards) and draws card by card
//! with its kept picture.
//!
//! **A picture is known by its `Arc`** (the pointer, [`Arc::as_ptr`]): the caller hands the same
//! `Arc<Texture>` each frame (the opening's [`crate::people::Pictures`] cuts each frame once;
//! the island reads each Pokémon once). The layer holds a clone of every `Arc` it keeps, so the
//! picture can't be freed and its address given to another while it is known. A picture not
//! drawn for [`KEEP_FRAMES`] frames is let go (its texture deleted).
//!
//! **Drawn exactly as a sprite model was**: packed and uploaded by the same code as a model
//! (`super::upload`: the vertex layout, the "may blend" test, the texture), with the uniforms and
//! texture state of a [`crate::model::Material`] with the picture, clamped and otherwise default
//! (what `billboard_model` used to make), in the same place in the frame (after the overlay,
//! before the sprites layer, pulled toward the camera like them) and the same order (card by
//! card, both passes), so the opening's frames are the same pixels as before.
//!
//! **No allocation each frame** once the scratch buffers have grown: the cards are plain data
//! ([`crate::model::CardShape`]), packed straight into bytes kept between frames.
//!
//! # Safety
//!
//! The rules of `renderer.rs` (its module notes) hold here: every call runs on the context the
//! objects were made on (1), with our own live handles (2), sizes from the data uploaded (3),
//! slices alive through the call (4).

use super::renderer::{ObjectParams, Uniforms};
use super::upload::{colors_blend, fill, has_partial_alpha, upload_texture, vertex_array, Packer};
use crate::model::{PictureMesh, Texture};
use glow::HasContext as _;
use std::collections::hash_map::{Entry, HashMap};
use std::sync::Arc;

/// A picture not drawn for this many frames is let go (its GPU texture deleted).
pub const KEEP_FRAMES: u64 = 600;

/// One picture on the GPU.
struct GpuPicture {
    /// The picture itself, held so its address can't be reused while it is known (module notes).
    _pic: Arc<Texture>,
    texture: glow::Texture,
    /// Some texel is part see-through (alpha between 0 and 250): cards with it are drawn again
    /// in the translucent pass (as `renderer::upload_model` decides for a material's texture).
    partial: bool,
    /// The frame it was last drawn in.
    used: u64,
}

/// One card this frame: a range of the index buffer and its picture.
struct CardDraw {
    first: i32,
    count: i32,
    texture: glow::Texture,
    may_blend: bool,
}

/// The layer's GPU side (see the module notes).
#[derive(Default)]
pub(super) struct CardLayer {
    /// One vertex array, vertex buffer and index buffer, refilled each frame.
    buffers: Option<(glow::VertexArray, glow::Buffer, glow::Buffer)>,
    /// The kept pictures, by their `Arc`'s address.
    pictures: HashMap<usize, GpuPicture>,
    /// This frame's cards, in the caller's order.
    draws: Vec<CardDraw>,
    /// The packed corners, kept between frames (only cleared).
    packed: Packer,
    /// Pictures to let go this frame, kept between frames (only cleared).
    gone: Vec<glow::Texture>,
    /// Frames set so far (for [`KEEP_FRAMES`]).
    frame: u64,
    /// Pictures uploaded in all (tests and the measurement check that it stops growing).
    pub(super) uploads: usize,
}

/// The key a picture is kept by: its `Arc`'s address.
fn key_of(pic: &Arc<Texture>) -> usize {
    Arc::as_ptr(pic) as usize
}

impl CardLayer {
    /// Makes `cards` this frame's cards: uploads pictures not seen before, sends the corners,
    /// lets go of pictures unused for [`KEEP_FRAMES`]. Errors are returned as text.
    pub(super) fn set(&mut self, gl: &glow::Context, cards: &[PictureMesh]) -> Result<(), String> {
        self.frame += 1;
        self.draws.clear();
        if self.buffers.is_none() {
            self.buffers = Some(vertex_array(gl)?);
        }
        self.packed.clear();
        for card in cards {
            // Rust note: `entry` finds the map's slot for a key once: `Vacant` = not there yet
            // (upload it), `Occupied` = kept from an earlier frame.
            let pic = match self.pictures.entry(key_of(&card.pic)) {
                Entry::Occupied(e) => e.into_mut(),
                Entry::Vacant(e) => {
                    let texture = upload_texture(gl, &card.pic)?;
                    self.uploads += 1;
                    let partial = has_partial_alpha(&card.pic);
                    e.insert(GpuPicture { _pic: card.pic.clone(), texture, partial, used: 0 })
                }
            };
            pic.used = self.frame;
            if let Some((first, count)) = self.packed.card(&card.shape) {
                let may_blend = colors_blend(&[card.shape.color()]) || pic.partial;
                self.draws.push(CardDraw { first, count, texture: pic.texture, may_blend });
            }
        }
        // let go of pictures not drawn for a while
        let frame = self.frame;
        let gone = &mut self.gone;
        gone.clear();
        self.pictures.retain(|_, p| {
            let keep = frame - p.used < KEEP_FRAMES;
            if !keep {
                gone.push(p.texture);
            }
            keep
        });
        for &t in gone.iter() {
            // SAFETY: rule 2: our texture, deleted once (its entry is gone from the map).
            unsafe { gl.delete_texture(t) };
        }
        if let Some(buffers) = self.buffers {
            fill(gl, buffers, &self.packed, glow::STREAM_DRAW);
        }
        Ok(())
    }

    /// True when there is nothing to draw.
    pub(super) fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }

    /// How many pictures are on the GPU now.
    pub(super) fn kept(&self) -> usize {
        self.pictures.len()
    }

    /// Draws this frame's cards for one pass (only those that may blend in the translucent
    /// one), as `renderer::draw_model` draws a sprite model's meshes; returns (draw calls,
    /// triangles).
    pub(super) fn draw(
        &self,
        gl: &glow::Context,
        set: &Uniforms,
        params: ObjectParams,
        translucent: bool,
    ) -> (usize, usize) {
        let Some((vao, _, _)) = self.buffers else { return (0, 0) };
        if self.draws.is_empty() {
            return (0, 0);
        }
        // the cards stand in the world as they are (origin 0)
        #[rustfmt::skip]
        let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        set.m4("duo_model", &identity);
        set.m3("duo_normal", &super::renderer::IDENTITY3);
        set.f4("duo_color", params.color);
        set.f1("duo_strength", params.strength);
        set.i1("duo_effect", params.effect);
        // every card's material is the same (textured, not lit, both sides drawn; its texture's
        // edges were clamped at upload): set once for the pass
        set.i1("duo_textured", 1);
        set.i1("duo_poly_mode", 0);
        set.i1("duo_lit", 0);
        set.f2("duo_sway", 0.0, -1.0); // cards stand still (the last model's bend stays set)
                                       // SAFETY: rule 2 (our vertex array).
        unsafe {
            gl.bind_vertex_array(Some(vao));
            gl.disable(glow::CULL_FACE);
            gl.active_texture(glow::TEXTURE0);
        }
        let (mut calls, mut tris) = (0, 0);
        for d in &self.draws {
            if translucent && !d.may_blend {
                continue;
            }
            // SAFETY: rules 1-3: our texture; first / count are inside the index buffer `set`
            // filled from the same cards (byte offset = first × 4 bytes per u32 index).
            unsafe {
                gl.bind_texture(glow::TEXTURE_2D, Some(d.texture));
                gl.draw_elements(glow::TRIANGLES, d.count, glow::UNSIGNED_INT, d.first * 4);
            }
            calls += 1;
            tris += d.count as usize / 3;
        }
        (calls, tris)
    }

    /// Frees everything on the GPU.
    pub(super) fn destroy(&mut self, gl: &glow::Context) {
        // SAFETY: rule 2: each handle deleted once; the map and the buffers are emptied with it.
        unsafe {
            for (_, p) in self.pictures.drain() {
                gl.delete_texture(p.texture);
            }
            if let Some((vao, vbo, ebo)) = self.buffers.take() {
                gl.delete_vertex_array(vao);
                gl.delete_buffer(vbo);
                gl.delete_buffer(ebo);
            }
        }
        self.draws.clear();
    }
}
