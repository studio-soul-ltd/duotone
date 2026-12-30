//! A small software renderer: draws a [`Model`] with its textures into a picture, no GPU needed.
//!
//! It is for checking and debugging (the `mapmodel-tool render` command, tests), not for the
//! editor's window: one triangle at a time, a depth buffer, nearest-texel sampling, the
//! material's repeat / mirror / clamp, culling and alpha, and a little shading from the normals
//! so walls and roofs stand apart.
//!
//! Two cameras: [`View::TopDown`] looks straight down (orthographic: like the game's map, north
//! at the top, a pixel is the same size everywhere, with the 32 × 32 tile grid on request);
//! [`View::Angled`] looks from a corner with perspective, like a 3D viewer.

use crate::{Cull, Model, Texture};
use std::path::Path;

/// An RGBA picture, rows top to bottom.
#[derive(Clone, Debug)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// 4 bytes a pixel.
    pub rgba: Vec<u8>,
}

impl Image {
    /// A picture filled with one colour.
    pub fn new(width: u32, height: u32, fill: [u8; 4]) -> Image {
        Image { width, height, rgba: fill.repeat((width * height) as usize) }
    }

    /// `self` and `other` next to each other (heights may differ; the rest is black).
    pub fn beside(&self, other: &Image) -> Image {
        let h = self.height.max(other.height);
        let mut out = Image::new(self.width + other.width, h, [0, 0, 0, 255]);
        for (img, x0) in [(self, 0), (other, self.width)] {
            for y in 0..img.height {
                let src = (y * img.width * 4) as usize;
                let dst = ((y * out.width + x0) * 4) as usize;
                out.rgba[dst..dst + (img.width * 4) as usize]
                    .copy_from_slice(&img.rgba[src..src + (img.width * 4) as usize]);
            }
        }
        out
    }

    /// Writes the picture as a PNG file.
    pub fn save_png(&self, path: &Path) -> std::io::Result<()> {
        save_png(path, self.width, self.height, &self.rgba)
    }
}

/// Writes RGBA pixels as a PNG file (also used for textures).
pub fn save_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    // Rust note: `map_err` turns the png crate's error type into an `io::Error`, so this
    // function has one error type for its callers.
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    w.write_image_data(rgba).map_err(std::io::Error::other)
}

/// Where the camera is.
#[derive(Clone, Copy, Debug)]
pub enum View {
    /// Straight down, orthographic, north (−z) at the top.
    TopDown,
    /// Perspective from a direction: `yaw` degrees round from the south (0 = looking north),
    /// `pitch` degrees above the ground.
    Angled {
        /// Degrees round the model (0 = from the south, 90 = from the east).
        yaw: f32,
        /// Degrees above the horizon.
        pitch: f32,
    },
    /// Perspective from a given eye toward a target (world units), `fov` degrees across the
    /// height: a fixed camera such as a battle's.
    Look { eye: [f32; 3], target: [f32; 3], fov: f32 },
}

/// How to draw.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Draw the 16-unit tile grid over a top-down view.
    pub grid: bool,
    /// Hide faces the material says to hide (off = draw both sides of everything).
    pub cull: bool,
    /// The background colour.
    pub background: [u8; 4],
}

impl Default for Options {
    fn default() -> Self {
        Options { grid: false, cull: true, background: [24, 26, 34, 255] }
    }
}

/// A vertex after the camera: screen position, 1 / depth (for perspective-correct texture
/// coordinates) and depth for the depth buffer.
#[derive(Clone, Copy)]
struct ScreenVtx {
    x: f32,
    y: f32,
    inv_w: f32,
    depth: f32,
}

/// The camera: turns a world point into a screen vertex, or `None` behind it.
struct Camera {
    view: View,
    w: f32,
    h: f32,
    center: [f32; 3],
    scale: f32,
    eye: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    fwd: [f32; 3],
    focal: f32,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-9);
    [a[0] / l, a[1] / l, a[2] / l]
}

impl Camera {
    fn new(model: &Model, view: View, w: u32, h: u32) -> Camera {
        let (lo, hi) = model.bounds();
        let center = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0, (lo[2] + hi[2]) / 2.0];
        let (w, h) = (w as f32, h as f32);
        let size = [(hi[0] - lo[0]).max(1.0), (hi[2] - lo[2]).max(1.0)];
        let scale = (w / size[0]).min(h / size[1]) * 0.98;
        let radius = (dot(sub(hi, lo), sub(hi, lo))).sqrt() / 2.0;
        if let View::Look { eye, target, fov } = view {
            let focal = (h / 2.0) / (fov.to_radians() / 2.0).tan();
            let fwd = norm(sub(target, eye));
            let right = norm(cross(fwd, [0.0, 1.0, 0.0]));
            let up = cross(right, fwd);
            return Camera { view, w, h, center, scale, eye, right, up, fwd, focal };
        }
        let fov = 40f32.to_radians();
        let focal = (h / 2.0) / (fov / 2.0).tan();
        let (yaw, pitch) = match view {
            View::Angled { yaw, pitch } => (yaw.to_radians(), pitch.to_radians()),
            View::TopDown | View::Look { .. } => (0.0, 90f32.to_radians()),
        };
        let dir = [yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()];
        let dist = radius / (fov / 2.0).sin() * 1.02;
        let eye = [center[0] + dir[0] * dist, center[1] + dir[1] * dist, center[2] + dir[2] * dist];
        let fwd = norm(sub(center, eye));
        let right = norm(cross(fwd, [0.0, 1.0, 0.0]));
        let up = cross(right, fwd);
        Camera { view, w, h, center, scale, eye, right, up, fwd, focal }
    }

    /// World position → screen; for the top-down view also usable for the grid.
    fn project(&self, p: [f32; 3]) -> Option<ScreenVtx> {
        match self.view {
            View::TopDown => Some(ScreenVtx {
                x: self.w / 2.0 + (p[0] - self.center[0]) * self.scale,
                y: self.h / 2.0 + (p[2] - self.center[2]) * self.scale,
                inv_w: 1.0,
                depth: -p[1],
            }),
            View::Angled { .. } | View::Look { .. } => {
                let d = sub(p, self.eye);
                let z = dot(d, self.fwd);
                let near = if matches!(self.view, View::Look { .. }) { 0.05 } else { 1.0 };
                if z < near {
                    return None;
                }
                Some(ScreenVtx {
                    x: self.w / 2.0 + dot(d, self.right) / z * self.focal,
                    y: self.h / 2.0 - dot(d, self.up) / z * self.focal,
                    inv_w: 1.0 / z,
                    depth: z,
                })
            }
        }
    }
}

/// Wraps a texture coordinate (in texels) into 0..size: repeat, mirrored repeat, or clamp.
fn wrap(t: f32, size: u32, repeat: bool, flip: bool) -> u32 {
    let s = size as f32;
    let v = if !repeat {
        t.clamp(0.0, s - 1.0)
    } else if flip {
        let m = t.rem_euclid(2.0 * s);
        if m >= s {
            2.0 * s - 1.0 - m
        } else {
            m
        }
    } else {
        t.rem_euclid(s)
    };
    (v as u32).min(size - 1)
}

/// Draws `model` (textures from [`crate::load_map_model`]) into a `width × height` picture.
pub fn render(
    model: &Model,
    textures: &[Texture],
    view: View,
    width: u32,
    height: u32,
    opts: Options,
) -> Image {
    draw(model, textures, view, (width, height), opts, false)
}

/// `model` alone, to be laid over something else: see-through where it isn't, and in its own colours
/// (texture × vertex colour, as the DS draws a model without lights), without [`render`]'s shading.
pub fn cutout(model: &Model, textures: &[Texture], view: View, width: u32, height: u32) -> Image {
    let opts = Options { background: [0; 4], ..Options::default() };
    draw(model, textures, view, (width, height), opts, true)
}

/// Both of them; `plain` = [`cutout`]: no shading, and the picture's alpha is written.
fn draw(
    model: &Model,
    textures: &[Texture],
    view: View,
    (width, height): (u32, u32),
    opts: Options,
    plain: bool,
) -> Image {
    let mut img = Image::new(width, height, opts.background);
    let cam = Camera::new(model, view, width, height);
    let mut zbuf = vec![f32::INFINITY; (width * height) as usize];
    let light = norm([0.35, 1.0, 0.55]);

    // Pass 0: opaque (see-through texels are cut out); pass 1: translucent, blended, drawn last
    // without writing depth so what's behind them still shows.
    for pass in 0..2 {
        for mesh in &model.meshes {
            let Some(mat) = model.materials.get(mesh.material) else { continue };
            if mat.wireframe || (opts.cull && mat.cull == Cull::Both) {
                continue;
            }
            let tex = mat.texture.and_then(|i| textures.get(i));
            let translucent = mat.alpha < 0.99 || tex.is_some_and(|t| t.format == 1 || t.format == 6);
            if (pass == 1) != translucent {
                continue;
            }
            for tri in mesh.indices.as_chunks::<3>().0 {
                let ids = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
                // Rust note: `.map` on an array makes a new array; `?`-like early exits aren't
                // allowed inside it, so we project into `Option`s and check them after.
                let sv = ids.map(|i| cam.project(mesh.positions[i]));
                let [Some(a), Some(b), Some(c)] = sv else { continue };
                let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                if area.abs() < 1e-6 {
                    continue;
                }
                // Counter-clockwise in the world appears clockwise on a y-down screen, so a
                // negative area here is a front face.
                let front = area < 0.0;
                if opts.cull && ((mat.cull == Cull::Back && !front) || (mat.cull == Cull::Front && front)) {
                    continue;
                }
                let shade: [f32; 3] =
                    ids.map(|i| if plain { 1.0 } else { 0.72 + 0.28 * dot(mesh.normals[i], light).abs() });
                let xmin = a.x.min(b.x).min(c.x).floor().max(0.0) as i32;
                let xmax = a.x.max(b.x).max(c.x).ceil().min(width as f32 - 1.0) as i32;
                let ymin = a.y.min(b.y).min(c.y).floor().max(0.0) as i32;
                let ymax = a.y.max(b.y).max(c.y).ceil().min(height as f32 - 1.0) as i32;
                for py in ymin..=ymax {
                    for px in xmin..=xmax {
                        let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                        // Barycentric weights from edge functions.
                        let w0 = ((b.x - fx) * (c.y - fy) - (b.y - fy) * (c.x - fx)) / area;
                        let w1 = ((c.x - fx) * (a.y - fy) - (c.y - fy) * (a.x - fx)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        let depth = w0 * a.depth + w1 * b.depth + w2 * c.depth;
                        let zi = (py as u32 * width + px as u32) as usize;
                        if depth >= zbuf[zi] {
                            continue;
                        }
                        // Perspective-correct weights.
                        let (p0, p1, p2) = (w0 * a.inv_w, w1 * b.inv_w, w2 * c.inv_w);
                        let sum = p0 + p1 + p2;
                        let (p0, p1, p2) = (p0 / sum, p1 / sum, p2 / sum);
                        let lerp4 = |v: [[f32; 4]; 3]| -> [f32; 4] {
                            [0, 1, 2, 3].map(|k| v[0][k] * p0 + v[1][k] * p1 + v[2][k] * p2)
                        };
                        let col = lerp4(ids.map(|i| mesh.colors[i]));
                        let s = shade[0] * p0 + shade[1] * p1 + shade[2] * p2;
                        let mut rgba = [col[0] * s, col[1] * s, col[2] * s, col[3]];
                        if let Some(t) = tex {
                            let uv = ids.map(|i| mesh.uvs[i]);
                            let u = (uv[0][0] * p0 + uv[1][0] * p1 + uv[2][0] * p2) * t.width as f32;
                            let v = (uv[0][1] * p0 + uv[1][1] * p1 + uv[2][1] * p2) * t.height as f32;
                            let tx = wrap(u, t.width, mat.repeat_s, mat.flip_s);
                            let ty = wrap(v, t.height, mat.repeat_t, mat.flip_t);
                            let o = ((ty * t.width + tx) * 4) as usize;
                            // Rust note: `zip` walks two lists side by side.
                            for (c, &texel) in rgba.iter_mut().zip(&t.rgba[o..o + 4]) {
                                *c *= texel as f32 / 255.0;
                            }
                        }
                        let o = zi * 4;
                        if pass == 0 {
                            if rgba[3] < 0.5 {
                                continue;
                            }
                            zbuf[zi] = depth;
                            if plain {
                                img.rgba[o + 3] = 255;
                            }
                            for (dst, c) in img.rgba[o..o + 3].iter_mut().zip(rgba) {
                                *dst = (c.clamp(0.0, 1.0) * 255.0) as u8;
                            }
                        } else {
                            let mut al = rgba[3].clamp(0.0, 1.0);
                            if plain {
                                // (over nothing yet it brings its own colour whole, only thinner)
                                let under = img.rgba[o + 3] as f32 / 255.0;
                                let both = al + under * (1.0 - al);
                                img.rgba[o + 3] = (both * 255.0) as u8;
                                al = if both > 0.0 { al / both } else { 0.0 };
                            }
                            for (dst, c) in img.rgba[o..o + 3].iter_mut().zip(rgba) {
                                let old = *dst as f32 / 255.0;
                                *dst = ((c.clamp(0.0, 1.0) * al + old * (1.0 - al)) * 255.0) as u8;
                            }
                        }
                    }
                }
            }
        }
    }

    if opts.grid {
        if let View::TopDown = view {
            draw_grid(&mut img, &cam);
        }
    }
    img
}

/// Darkens the tile edges (every 16 units from −256 to 256: the block's 32 × 32 tiles), every
/// 8th line and the block's edge more strongly, so the editor's tile grid can be checked
/// against the model. Lines stop at the block's edge (models reach past it, see the docs).
fn draw_grid(img: &mut Image, cam: &Camera) {
    let (Some(a), Some(b)) = (cam.project([-256.0, 0.0, -256.0]), cam.project([256.0, 0.0, 256.0])) else {
        return;
    };
    let (x0, y0, x1, y1) = (a.x.round() as i64, a.y.round() as i64, b.x.round() as i64, b.y.round() as i64);
    let mut darken = |x: i64, y: i64, k: f32| {
        if x >= 0 && y >= 0 && (x as u32) < img.width && (y as u32) < img.height {
            let o = ((y as u32 * img.width + x as u32) * 4) as usize;
            for c in &mut img.rgba[o..o + 3] {
                *c = (*c as f32 * k) as u8;
            }
        }
    };
    for k in 0..=32 {
        let strength = if k == 0 || k == 32 {
            0.15
        } else if k % 8 == 0 {
            0.45
        } else {
            0.75
        };
        let Some(v) = cam.project([-256.0 + 16.0 * k as f32, 0.0, -256.0 + 16.0 * k as f32]) else {
            continue;
        };
        let (gx, gy) = (v.x.round() as i64, v.y.round() as i64);
        for y in y0..=y1 {
            darken(gx, y, strength);
        }
        for x in x0..=x1 {
            if x != gx {
                darken(x, gy, strength);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Material, Mesh};

    #[test]
    fn draws_a_textured_square() {
        // A 32 × 32-unit square on the ground facing up, with a 8 × 8 all-red texture.
        let mesh = Mesh {
            positions: vec![[-16.0, 0.0, -16.0], [-16.0, 0.0, 16.0], [16.0, 0.0, 16.0], [16.0, 0.0, -16.0]],
            normals: vec![[0.0, 1.0, 0.0]; 4],
            uvs: vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]],
            colors: vec![[1.0; 4]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: 0,
            shape: 0,
        };
        let mat = Material { texture: Some(0), alpha: 1.0, cull: Cull::Back, ..Default::default() };
        let tex = Texture {
            name: "red".into(),
            palette_name: None,
            width: 8,
            height: 8,
            format: 3,
            rgba: [255, 0, 0, 255].repeat(64),
        };
        let model = Model { meshes: vec![mesh], materials: vec![mat], ..Default::default() };
        let img = render(&model, &[tex], View::TopDown, 16, 16, Options::default());
        // The middle pixel is red: the square faces the camera, so it wasn't culled.
        let o = ((8 * 16 + 8) * 4) as usize;
        assert!(img.rgba[o] > 150 && img.rgba[o + 1] < 30, "{:?}", &img.rgba[o..o + 4]);
    }

    /// A square on the ground, of one vertex colour and alpha.
    fn square(alpha: f32) -> Model {
        let mesh = Mesh {
            positions: vec![[-16.0, 0.0, -16.0], [-16.0, 0.0, 16.0], [16.0, 0.0, 16.0], [16.0, 0.0, -16.0]],
            // (facing away from the shading's light, so a shaded pixel is darker)
            normals: vec![[1.0, 0.0, 0.0]; 4],
            uvs: vec![[0.0; 2]; 4],
            colors: vec![[1.0, 0.5, 0.0, alpha]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            material: 0,
            shape: 0,
        };
        let mat = Material { alpha, cull: Cull::Back, ..Default::default() };
        Model { meshes: vec![mesh], materials: vec![mat], ..Default::default() }
    }

    #[test]
    fn a_cutout_has_its_own_colours_and_nothing_round_it() {
        let view = View::Angled { yaw: 0.0, pitch: 80.0 };
        let middle = ((32 * 64 + 32) * 4) as usize;
        let cut = cutout(&square(1.0), &[], view, 64, 64);
        assert_eq!(cut.rgba[middle..middle + 4], [255, 127, 0, 255], "not shaded");
        assert_eq!(cut.rgba[..4], [0; 4], "clear beside it");
        let shaded = render(&square(1.0), &[], view, 64, 64, Options::default());
        assert!(shaded.rgba[middle] < 255, "render shades as ever");
        assert_eq!(shaded.rgba[..4], Options::default().background);
        let thin = cutout(&square(0.5), &[], view, 64, 64);
        assert_eq!(thin.rgba[middle..middle + 4], [255, 127, 0, 127], "see-through, its colour whole");
    }
}
