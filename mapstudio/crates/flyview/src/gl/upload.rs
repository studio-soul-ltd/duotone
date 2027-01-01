//! What a model ([`super::renderer`]'s `upload_model`) and the card layer ([`super::cards`])
//! send to the GPU the same way, written once: the vertex layout and its packing
//! ([`Packer`]), the "may blend" test of a picture ([`has_partial_alpha`]), the vertex array
//! ([`vertex_array`], [`fill`]) and a picture's texture ([`upload_texture`]). A card is drawn
//! exactly as a sprite model was because both go through these.
//!
//! # Safety
//!
//! The rules of `renderer.rs` (its module notes) hold here: every call runs on the context the
//! objects were made on (1), with our own live handles (2), sizes from the data packed (3),
//! slices alive through the call (4).

use super::renderer::{nearest_clamp, STRIDE};
use crate::model::{CardShape, Mesh, Texture, CARD_INDICES};
use glow::HasContext as _;

/// Vertices and triangles packed as the GPU reads them (12 floats a vertex, `u32` indices),
/// straight into bytes. Kept between frames by the card layer: [`Packer::clear`] keeps the room.
#[derive(Default)]
pub(super) struct Packer {
    /// The vertices' bytes.
    pub(super) verts: Vec<u8>,
    /// The indices' bytes.
    pub(super) indices: Vec<u8>,
    /// Vertices so far.
    vertices: u32,
    /// Indices so far.
    count: u32,
}

impl Packer {
    /// Empties it, keeping its room.
    pub(super) fn clear(&mut self) {
        self.verts.clear();
        self.indices.clear();
        self.vertices = 0;
        self.count = 0;
    }

    /// One vertex.
    fn vertex(&mut self, p: [f32; 3], n: [f32; 3], uv: [f32; 2], c: [f32; 4]) {
        // Rust note: `to_ne_bytes` = a number's bytes in this machine's order, what the GPU
        // expects.
        for f in p.iter().chain(&n).chain(&uv).chain(&c) {
            self.verts.extend_from_slice(&f.to_ne_bytes());
        }
        self.vertices += 1;
    }

    /// The triangles `indices` over the last `n` vertices packed (from `base`): a broken one
    /// (an index past the end) is left out rather than letting the GPU read outside the buffer.
    /// Returns (first index, index count), or `None` when no triangle is left.
    fn triangles(&mut self, base: u32, n: usize, indices: &[u32]) -> Option<(i32, i32)> {
        let first = self.count;
        // Rust note: `as_chunks::<3>()` views the list as `[u32; 3]` triangles.
        for t in indices.as_chunks::<3>().0 {
            if t.iter().all(|&i| (i as usize) < n) {
                for &i in t {
                    self.indices.extend_from_slice(&(base + i).to_ne_bytes());
                }
                self.count += 3;
            }
        }
        let count = self.count - first;
        (count > 0).then_some((first as i32, count as i32))
    }

    /// A model's mesh (a missing normal, picture coordinate or colour is the default one).
    pub(super) fn mesh(&mut self, mesh: &Mesh) -> Option<(i32, i32)> {
        let base = self.vertices;
        let n = mesh.positions.len();
        for k in 0..n {
            self.vertex(
                mesh.positions[k],
                mesh.normals.get(k).copied().unwrap_or([0.0; 3]),
                mesh.uvs.get(k).copied().unwrap_or([0.0; 2]),
                mesh.colors.get(k).copied().unwrap_or([1.0; 4]),
            );
        }
        self.triangles(base, n, &mesh.indices)
    }

    /// Four corners in the order round a card: positions and picture coordinates.
    pub(super) fn corners(&mut self, corners: [([f32; 3], [f32; 2]); 4]) {
        let base = self.vertices;
        for (p, uv) in corners {
            self.vertex(p, [0.0; 3], uv, [1.0; 4]);
        }
        self.triangles(base, corners.len(), &CARD_INDICES);
    }

    /// A card.
    pub(super) fn card(&mut self, shape: &CardShape) -> Option<(i32, i32)> {
        let base = self.vertices;
        let corners = shape.positions();
        for (k, &p) in corners.iter().enumerate() {
            let (n, uv, c) = shape.vertex(k);
            self.vertex(p, n, uv, c);
        }
        self.triangles(base, corners.len(), shape.indices())
    }
}

/// True when some texel is part see-through (alpha between 0 and 250): what is drawn with it is
/// drawn again in the translucent pass.
pub(super) fn has_partial_alpha(t: &Texture) -> bool {
    t.rgba.as_chunks::<4>().0.iter().any(|p| p[3] > 0 && p[3] < 250)
}

/// Whether a mesh's colours make it blend (some alpha under 0.99).
pub(super) fn colors_blend(colors: &[[f32; 4]]) -> bool {
    colors.iter().any(|c| c[3] < 0.99)
}

/// A vertex array with its vertex and index buffers, laid out as [`Packer`] packs (offsets 0,
/// 12, 24, 32 bytes).
pub(super) fn vertex_array(
    gl: &glow::Context,
) -> Result<(glow::VertexArray, glow::Buffer, glow::Buffer), String> {
    // SAFETY: rule 1: new objects; the attribute layout matches `Packer::vertex`.
    unsafe {
        let vao = gl.create_vertex_array()?;
        gl.bind_vertex_array(Some(vao));
        let vbo = gl.create_buffer()?;
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        let ebo = gl.create_buffer()?;
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
        for (loc, size, offset) in [(0u32, 3, 0), (1, 3, 12), (2, 2, 24), (3, 4, 32)] {
            gl.enable_vertex_attrib_array(loc);
            gl.vertex_attrib_pointer_f32(loc, size, glow::FLOAT, false, STRIDE, offset);
        }
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);
        Ok((vao, vbo, ebo))
    }
}

/// Sends `packed` into the vertex array's buffers (`usage`: `STATIC_DRAW` once, `STREAM_DRAW`
/// every frame: the driver may then hand over a fresh buffer while the GPU still reads the old).
pub(super) fn fill(
    gl: &glow::Context,
    (vao, vbo, ebo): (glow::VertexArray, glow::Buffer, glow::Buffer),
    packed: &Packer,
    usage: u32,
) {
    // SAFETY: rules 1, 2, 4: our objects (from `vertex_array`); the slices live through the
    // calls. The index buffer is bound with its vertex array bound, which keeps it.
    unsafe {
        gl.bind_vertex_array(Some(vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
        gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, &packed.verts, usage);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(ebo));
        gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, &packed.indices, usage);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
    }
}

/// A picture as a GPU texture: nearest texels, clamped edges (a model's draw sets its own wrap
/// per material). A picture whose pixels don't match its size becomes one white texel.
pub(super) fn upload_texture(gl: &glow::Context, t: &Texture) -> Result<glow::Texture, String> {
    let ok = t.rgba.len() == t.width * t.height * 4;
    if ok {
        upload_rgba(gl, t.width as i32, t.height as i32, &t.rgba)
    } else {
        upload_rgba(gl, 1, 1, &[255; 4])
    }
}

/// `w` × `h` RGBA bytes as a texture (as [`upload_texture`]).
pub(super) fn upload_rgba(gl: &glow::Context, w: i32, h: i32, data: &[u8]) -> Result<glow::Texture, String> {
    // SAFETY: rules 1, 4: a new texture; `data` is w × h × 4 bytes (the callers') and lives
    // through the call.
    unsafe {
        let tex = gl.create_texture()?;
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            glow::RGBA8 as i32,
            w,
            h,
            0,
            glow::RGBA,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::Slice(Some(data)),
        );
        gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
        // nearest filtering: the DS samples texels without smoothing
        nearest_clamp(gl);
        gl.bind_texture(glow::TEXTURE_2D, None);
        Ok(tex)
    }
}

/// Binds (or unbinds) a 2D texture on `unit` (`glow::TEXTURE1`...), leaving unit 0 the active one.
pub(super) fn bind_unit(gl: &glow::Context, unit: u32, texture: Option<glow::Texture>) {
    // SAFETY: rules 1-2.
    unsafe {
        gl.active_texture(unit);
        gl.bind_texture(glow::TEXTURE_2D, texture);
        gl.active_texture(glow::TEXTURE0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floats(bytes: &[u8]) -> Vec<f32> {
        bytes.as_chunks::<4>().0.iter().map(|b| f32::from_ne_bytes(*b)).collect()
    }

    #[test]
    fn a_card_packs_as_the_mesh_it_used_to_be() {
        let corners = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [2.0, 3.0, 0.0], [0.0, 3.0, 0.0]];
        let shape = CardShape::Upright { corners, normal: [0.0, 0.0, 1.0], color: [0.5, 0.5, 0.5, 1.0] };
        let mesh = Mesh {
            positions: corners.to_vec(),
            normals: vec![[0.0, 0.0, 1.0]; 4],
            uvs: crate::model::CARD_UV.to_vec(),
            colors: vec![[0.5, 0.5, 0.5, 1.0]; 4],
            indices: crate::model::CARD_INDICES.to_vec(),
            material: 0,
        };
        let (mut a, mut b) = (Packer::default(), Packer::default());
        // after something else, so the indices' base counts too
        a.mesh(&mesh);
        b.mesh(&mesh);
        assert_eq!(a.card(&shape), b.mesh(&mesh));
        assert_eq!((floats(&a.verts), &a.indices), (floats(&b.verts), &b.indices));
        // 8 vertices of 12 floats (position 3, normal 3, picture coordinates 2, colour 4)
        assert_eq!(a.verts.len(), 8 * 12 * 4);
    }

    #[test]
    fn a_broken_triangle_is_left_out_and_clear_keeps_the_room() {
        let mut p = Packer::default();
        let mesh =
            Mesh { positions: vec![[0.0; 3]; 3], indices: vec![0, 1, 2, 0, 1, 9], ..Default::default() };
        assert_eq!(p.mesh(&mesh), Some((0, 3)));
        let room = p.verts.capacity();
        p.clear();
        assert!(p.verts.is_empty() && p.verts.capacity() == room);
        let none = Mesh { positions: vec![[0.0; 3]; 2], indices: vec![0, 1, 2], ..Default::default() };
        assert_eq!(p.mesh(&none), None);
    }
}
