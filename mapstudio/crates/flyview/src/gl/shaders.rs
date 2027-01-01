//! The shared shader files: finding `shaders/` at the project root, reading every `*.glsl` in it,
//! noticing when one changes (live reload), and putting together the full GLSL text for each
//! stage from the host's prelude, `shaders/include/duo.glsl`, the effect file and the host's
//! `main()`.
//!
//! Nothing here touches the GPU, so it's all unit-tested. The same rules are what our melonDS
//! follows (plan in docs/MAP_STUDIO.md, "OpenGL view and shaders"), so one file works in both.
//!
//! # The shader interface (summary; the full text is shaders/README.md)
//!
//! An effect file defines up to three **hooks**, each inside the `#ifdef` of its stage:
//!
//! | Hook | Stage define | Used for |
//! |---|---|---|
//! | `void duo_vertex(inout DuoVertex v)` | `DUO_STAGE_VERTEX` | moving an object's corners (wobble) |
//! | `vec4 duo_object(DuoFragment f)` | `DUO_STAGE_OBJECT` | the colour of an object's pixel |
//! | `vec4 duo_post(vec2 uv)` | `DUO_STAGE_POST` | the whole screen, after the scene |
//!
//! The host looks for each hook's name in the text (`has_vertex` …) and defines `DUO_HOOK_VERTEX`
//! / `DUO_HOOK_OBJECT` / `DUO_HOOK_POST` for the stages it finds. A stage without a hook uses the
//! host's default (the DS look for objects, a plain copy for the screen).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// The three stages a shader file can take part in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Stage {
    /// The object vertex shader (`DUO_STAGE_VERTEX`).
    Vertex,
    /// The object fragment shader (`DUO_STAGE_OBJECT`).
    Object,
    /// The full-screen post-process fragment shader (`DUO_STAGE_POST`).
    Post,
    /// The full-screen post-process vertex shader (host only: no hook).
    PostVertex,
}

/// Which GLSL dialect the GPU speaks (chosen from `GL_SHADING_LANGUAGE_VERSION`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Dialect {
    /// Desktop OpenGL 3.3+ (`#version 330 core`); macOS gives 4.1.
    Desktop,
    /// OpenGL ES 3.0 / WebGL2 (`#version 300 es` + precisions), as on Android and in browsers.
    Es3,
}

impl Dialect {
    /// The dialect for a `GL_SHADING_LANGUAGE_VERSION` string ("4.10", "OpenGL ES GLSL ES 3.00",
    /// "WebGL GLSL ES 3.00 …").
    pub fn from_version_string(s: &str) -> Dialect {
        if s.contains("ES") {
            Dialect::Es3
        } else {
            Dialect::Desktop
        }
    }

    /// The lines that start every shader of this dialect.
    pub fn header(self) -> &'static str {
        match self {
            Dialect::Desktop => "#version 330 core\n",
            // GLSL ES has no default float precision in fragment shaders: give one (highp: our
            // depth maths needs it; every GLES 3 GPU has highp in fragment shaders).
            Dialect::Es3 => {
                "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;\nprecision highp sampler2DShadow;\n"
            }
        }
    }
}

/// One effect file, read.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderFile {
    /// Its name: the file name without `.glsl` (`rim_glow`).
    pub name: String,
    /// Its text.
    pub text: String,
    /// The first comment line (`// Rim glow: …`), shown in the app's dropdown.
    pub summary: String,
    /// Bumped whenever it (or `include/duo.glsl`) changes, so programs made from it are rebuilt.
    pub generation: u64,
}

impl ShaderFile {
    /// Makes one from its text (no file needed: tests, built-in shaders).
    pub fn new(name: &str, text: &str, generation: u64) -> ShaderFile {
        let summary = text
            .lines()
            .find_map(|l| l.trim().strip_prefix("//").map(|c| c.trim().to_string()))
            .unwrap_or_default();
        ShaderFile { name: name.to_string(), text: text.to_string(), summary, generation }
    }

    /// It moves vertices.
    pub fn has_vertex(&self) -> bool {
        self.text.contains("duo_vertex(")
    }
    /// It colours object pixels.
    pub fn has_object(&self) -> bool {
        self.text.contains("duo_object(")
    }
    /// It post-processes the screen.
    pub fn has_post(&self) -> bool {
        self.text.contains("duo_post(")
    }

    /// "object", "post", "object + post" … for the dropdown.
    pub fn kinds(&self) -> String {
        let mut k = Vec::new();
        if self.has_vertex() {
            k.push("vertex");
        }
        if self.has_object() {
            k.push("object");
        }
        if self.has_post() {
            k.push("post");
        }
        if k.is_empty() {
            "no hooks".to_string()
        } else {
            k.join(" + ")
        }
    }
}

/// The `shaders/` folder: every effect file in it, re-read when it changes.
#[derive(Default)]
pub struct ShaderLibrary {
    /// The folder (`None` = not found: only the built-in defaults work).
    pub dir: Option<PathBuf>,
    /// `include/duo.glsl`, the helpers every shader gets.
    pub include: String,
    /// The effect files by name.
    ///
    /// Rust note: `BTreeMap` keeps its keys sorted, so the dropdown lists them A to Z.
    /// `Arc` = a shared, read-only copy the paint callback (which runs later) can hold on to.
    pub files: BTreeMap<String, Arc<ShaderFile>>,
    /// Each file's modification time when last read (to notice changes).
    stamps: BTreeMap<PathBuf, SystemTime>,
    /// Counts reloads (each reload's files get a new generation).
    next_generation: u64,
}

/// Looks for `shaders/` in `start` and the folders above it.
pub fn find_shader_dir(start: &Path) -> Option<PathBuf> {
    // Rust note: `ancestors()` walks start, its parent, its parent's parent … up to the root.
    start.ancestors().map(|d| d.join("shaders")).find(|d| d.join("include/duo.glsl").is_file())
}

impl ShaderLibrary {
    /// A library on `dir` (read at once).
    pub fn open(dir: Option<PathBuf>) -> ShaderLibrary {
        let mut lib = ShaderLibrary { dir, ..ShaderLibrary::default() };
        lib.poll();
        lib
    }

    /// A library from texts instead of a folder (the browser build gets them from the event
    /// editor's server: `web.rs`): `include` = `include/duo.glsl`, `files` = (name, text) of each
    /// `shaders/<name>.glsl`. `generation` must be higher than any earlier library's, so the
    /// renderer rebuilds its programs.
    pub fn from_texts(include: String, files: Vec<(String, String)>, generation: u64) -> ShaderLibrary {
        let files = files
            .into_iter()
            .map(|(name, text)| (name.clone(), Arc::new(ShaderFile::new(&name, &text, generation))))
            .collect();
        ShaderLibrary { dir: None, include, files, stamps: BTreeMap::new(), next_generation: generation }
    }

    /// Re-reads what changed since last time. True when anything did (files added, changed or
    /// removed). Cheap: one directory listing and a `stat` per file.
    pub fn poll(&mut self) -> bool {
        let Some(dir) = self.dir.clone() else { return false };
        let mut now: BTreeMap<PathBuf, SystemTime> = BTreeMap::new();
        let mut paths = vec![dir.join("include/duo.glsl")];
        if let Ok(list) = std::fs::read_dir(&dir) {
            for e in list.flatten() {
                let p = e.path();
                if p.extension().is_some_and(|x| x == "glsl") {
                    paths.push(p);
                }
            }
        }
        for p in paths {
            if let Ok(t) = std::fs::metadata(&p).and_then(|m| m.modified()) {
                now.insert(p, t);
            }
        }
        if now == self.stamps {
            return false;
        }
        // something changed: read everything again (a handful of small files) under a new
        // generation, so every program is rebuilt (an include change affects them all)
        self.next_generation += 1;
        let g = self.next_generation;
        self.include = std::fs::read_to_string(dir.join("include/duo.glsl")).unwrap_or_default();
        self.files.clear();
        for p in now.keys() {
            if p.parent() != Some(dir.as_path()) {
                continue;
            }
            let (Some(name), Ok(text)) = (p.file_stem().and_then(|s| s.to_str()), std::fs::read_to_string(p))
            else {
                continue;
            };
            self.files.insert(name.to_string(), Arc::new(ShaderFile::new(name, &text, g)));
        }
        self.stamps = now;
        true
    }

    /// Bumped on every reload (the include's generation).
    pub fn generation(&self) -> u64 {
        self.next_generation
    }

    /// The file called `name`, if there is one.
    pub fn get(&self, name: &str) -> Option<Arc<ShaderFile>> {
        self.files.get(name).cloned()
    }
}

/// The editor's own GLSL for each stage: uniforms, the `DuoVertex` / `DuoFragment` structs,
/// helpers that need host data, and `main()`. Kept here (not in `shaders/`) because it's how
/// *this* host feeds the interface; melonDS has its own (see docs/MAP_STUDIO.md).
pub mod host {
    /// The fixed light `duo_ds_colour` gives lit materials (written into [`OBJECT`] by hand:
    /// GLSL in a `const` can't take Rust values; a test checks they match): the direction it
    /// comes from (not yet of length 1), and the share of a colour that stays in shadow (ambient)
    /// and that the light adds at full strength (diffuse).
    pub const LIGHT_DIR: [f32; 3] = [0.35, 1.0, 0.55];
    /// See [`LIGHT_DIR`].
    pub const LIGHT_AMBIENT: f32 = 0.55;
    /// See [`LIGHT_DIR`].
    pub const LIGHT_DIFFUSE: f32 = 0.45;

    /// What the fixed light multiplies a lit colour by on a face with unit normal `n`, as
    /// `duo_ds_colour` works it out (for drawing things in Rust that must match the town:
    /// [`crate::scene::Scene::shade_at`]).
    pub fn fixed_light(n: [f32; 3]) -> f32 {
        let k = crate::vec3::dot(n, crate::vec3::norm(LIGHT_DIR)).max(0.0);
        LIGHT_AMBIENT + LIGHT_DIFFUSE * k
    }

    /// Uniforms every stage has (the common interface).
    pub const COMMON: &str = r#"
// ---- Duotone shader interface: common uniforms (host: Map Studio) ----
uniform float duo_time;        // seconds since the view opened
uniform vec2  duo_resolution;  // pixels of what this stage draws into
uniform mat4  duo_view;        // world -> camera
uniform mat4  duo_proj;        // camera -> clip
uniform vec3  duo_camera_pos;  // the eye, world units (tile = 16)
uniform vec4  duo_color;       // per object: a colour to use (default white)
uniform float duo_strength;    // per object: how strong the effect is (default 1)
uniform int   duo_effect;      // per object: an effect number the shader may branch on (default 0)
uniform vec4  duo_fog_color;   // rgb + a = fog on (1) / off (0)
uniform vec2  duo_fog_range;   // fog starts / is full at these distances (world units)
uniform vec4  duo_extra[14];   // numbers whose meaning the object shader's own file gives
#define DUO_HOST_EDITOR 1
"#;

    /// The object stages' shared struct (vertex shader side).
    pub const VERTEX: &str = r#"
struct DuoVertex {
    vec3 position;  // world units
    vec3 normal;    // may be (0,0,0) when the model has none
    vec2 uv;        // 0..1 across the texture, (0,0) = top-left texel
    vec4 color;     // vertex colour, alpha = the material's alpha
};
uniform mat4 duo_model;        // the object's placement (model -> world)
uniform mat3 duo_normal;       // turns its normals as duo_model turns it (its inverse transpose, up to a size)
"#;

    /// The vertex shader's `main`.
    pub const VERTEX_MAIN: &str = r#"
layout(location = 0) in vec3 a_position;
layout(location = 1) in vec3 a_normal;
layout(location = 2) in vec2 a_uv;
layout(location = 3) in vec4 a_color;
out vec3 v_world;
out vec3 v_normal;
out vec2 v_uv;
out vec4 v_color;
uniform vec2 duo_sway;  // per material (model.rs Bend): reach (world units, 0 = still), share (< 0 = by the picture's height)
uniform vec2 duo_wind;  // where the wind blows (world x, z; length 1)

// A bending material's lean at world spot p (x, z), share 1: downwind in gusts, a little across.
// Slow over the world (one tree's parts move together, the next tree a little differently).
vec2 duo_lean(vec2 p) {
    vec2 q = p * 0.0015;
    float t = duo_time;
    float gust = 0.55 + 0.45 * sin(t * 0.7 + q.x * 3.0 + q.y * 2.0);
    float along = gust * (0.55 + 0.45 * sin(t * 1.9 + q.x * 7.0 + q.y * 5.0));
    float across = 0.25 * sin(t * 2.6 + q.y * 9.0 - q.x * 4.0);
    return duo_wind * along + vec2(-duo_wind.y, duo_wind.x) * across;
}

void main() {
    DuoVertex v;
    v.position = (duo_model * vec4(a_position, 1.0)).xyz;
    if (duo_sway.x > 0.0) {
        float share = duo_sway.y >= 0.0 ? duo_sway.y : clamp(1.0 - a_uv.y, 0.0, 1.0);
        v.position.xz += duo_lean(v.position.xz) * duo_sway.x * share;
    }
    // one long again (a grown piece's normal matrix changes its length); a model without
    // normals (shorter than a half) keeps none
    vec3 n = duo_normal * a_normal;
    v.normal = dot(a_normal, a_normal) > 0.25 && dot(n, n) > 1e-12 ? normalize(n) : vec3(0.0);
    v.uv = a_uv;
    v.color = a_color;
#ifdef DUO_HOOK_VERTEX
    duo_vertex(v);
#endif
    v_world = v.position;
    v_normal = v.normal;
    v_uv = v.uv;
    v_color = v.color;
    gl_Position = duo_proj * duo_view * vec4(v.position, 1.0);
}
"#;

    /// The object fragment stage's struct and DS helpers.
    pub const OBJECT: &str = r#"
struct DuoFragment {
    vec3  world;        // world position
    vec3  normal;       // unit normal (the model's, else the face's), facing the camera
    vec3  face_normal;  // the flat face's normal, facing the camera
    vec3  to_eye;       // unit direction from here to the camera
    float distance;     // to the camera, world units
    vec2  uv;           // texture coordinate
    vec4  uv_rect;      // the polygon's own part of its texture, as uv (lowest, highest): the whole texture here
    vec2  local;        // 0..1 across uv_rect (here: uv, clamped to 0..1 as melonDS does; 0 when untextured)
    vec2  texel_size;   // one texel, as uv (0 when untextured)
    vec4  color;        // vertex colour (alpha = material alpha)
    vec4  texel;        // the texture's colour here (white when untextured)
    bool  textured;
    int   poly_mode;    // DS polygon mode: 0 modulate, 1 decal, 2 toon/highlight
    bool  lit;          // the DS lights light this material
    float seed;         // 0..1 per object where the host knows objects apart (melonDS: by texture slot and polygon ID); 0 here
};
uniform sampler2D duo_texture;
uniform int duo_textured;
uniform int duo_poly_mode;
uniform int duo_lit;
uniform vec3 duo_hour_light;   // the hour's light on lit materials (midday: 1)
uniform int duo_pass;          // 0 opaque pass, 1 translucent pass, 2 x-ray (editor markers), 3 what the sun sees
uniform sampler2DShadow duo_shadow;  // how far the sun sees (scenes that ask for shadows: DrawOptions::sun)
uniform int duo_shadow_on;
uniform sampler2DShadow duo_guest_shadow;  // the same for cards that someone else draws (guests.rs)
uniform int duo_guest_shadow_on;
uniform mat4 duo_sun_view;     // world -> the sun's picture
// How much of the sun gets past what `seen` holds, to p in its picture (0..1): over nine texels.
float duo_past(sampler2DShadow seen, vec3 p) {
    vec2 texel = 1.0 / vec2(textureSize(seen, 0));
    float lit = 0.0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++) lit += texture(seen, vec3(p.xy + vec2(x, y) * texel, p.z));
    return lit / 9.0;
}
// How much of the sun reaches a spot whose face looks along `normal`: 0 in shadow, 1 in the sun.
float duo_sunlit(vec3 world, vec3 normal) {
    if (duo_shadow_on == 0) return 1.0;
    vec3 p = (duo_sun_view * vec4(world + normal * 0.04, 1.0)).xyz;
    if (any(greaterThan(abs(p), vec3(1.0)))) return 1.0;
    p = p * 0.5 + 0.5;
    float lit = duo_past(duo_shadow, p);
    return duo_guest_shadow_on == 0 ? lit : min(lit, duo_past(duo_guest_shadow, p));
}
uniform sampler2D duo_mirror;  // what a floor mirrors (scenes that ask for it: DrawOptions::mirror)
uniform int duo_mirror_on;
uniform float duo_floor;       // nothing below this height is drawn (the mirror's picture)
// What the mirroring floor shows at the spot p on it (the fog's colour when there is no mirror).
vec3 duo_mirrored(vec3 p) {
    if (duo_mirror_on == 0) return duo_fog_color.rgb;
    vec4 at = duo_proj * duo_view * vec4(p, 1.0);
    return texture(duo_mirror, at.xy / at.w * 0.5 + 0.5).rgb;
}
// The texture's colour at another place `uv` (white when untextured): a hook looking round its pixel.
vec4 duo_texel_at(vec2 uv) { return duo_textured != 0 ? texture(duo_texture, uv) : vec4(1.0); }
in vec3 v_normal;              // the model's own normal ((0,0,0) when it has none)

// The DS's own colour for a pixel (melonDS GPU3D_OpenGL FinalColor): modulate = vertex colour x
// texel; decal = texel over the vertex colour by the texel's alpha. Toon mode uses the identity
// toon table (the game's table isn't known here). Lit materials get a fixed light, by the
// model's own normal as it is: the DS never turns a normal toward the camera, and turning it
// would darken every face seen from its back (a tree's canopy, whose normals point up, went
// dark above the camera's eye height). The face's normal only when the model has none.
vec4 duo_ds_colour(DuoFragment f) {
    vec4 v = f.color;
    if (f.lit) {
        vec3 n = length(v_normal) > 0.5 ? normalize(v_normal) : f.normal;
        float k = max(dot(n, normalize(vec3(0.35, 1.0, 0.55))), 0.0);
        v.rgb *= (0.55 + 0.45 * k) * duo_hour_light;
    }
    if (!f.textured) return v;
    if (f.poly_mode == 1) return vec4(f.texel.rgb * f.texel.a + v.rgb * (1.0 - f.texel.a), v.a);
    return v * f.texel;
}
"#;

    /// The object fragment shader's `main`.
    pub const OBJECT_MAIN: &str = r#"
in vec3 v_world;
in vec2 v_uv;
in vec4 v_color;
layout(location = 0) out vec4 o_color;
void main() {
    if (duo_pass == 3) {
        // only the depth counts
        if (duo_textured != 0 && texture(duo_texture, v_uv).a < 0.5) discard;
        o_color = vec4(1.0);
        return;
    }
    if (v_world.y < duo_floor) discard;
    DuoFragment f;
    f.world = v_world;
    f.to_eye = normalize(duo_camera_pos - v_world);
    f.distance = length(duo_camera_pos - v_world);
    vec3 face = normalize(cross(dFdx(v_world), dFdy(v_world)));
    if (dot(face, f.to_eye) < 0.0) face = -face;
    f.face_normal = face;
    vec3 n = length(v_normal) > 0.5 ? normalize(v_normal) : face;
    if (dot(n, f.to_eye) < 0.0) n = -n;
    f.normal = n;
    f.uv = v_uv;
    // (this host knows a material's texture, not a polygon's part of it: the whole texture)
    f.uv_rect = vec4(0.0, 0.0, 1.0, 1.0);
    f.color = v_color;
    f.textured = duo_textured != 0;
    f.local = f.textured ? clamp(v_uv, 0.0, 1.0) : vec2(0.0);
    f.texel_size = f.textured ? 1.0 / vec2(textureSize(duo_texture, 0)) : vec2(0.0);
    f.texel = f.textured ? texture(duo_texture, v_uv) : vec4(1.0);
    f.poly_mode = duo_poly_mode;
    f.lit = duo_lit != 0;
    f.seed = 0.0;
#ifdef DUO_HOOK_OBJECT
    vec4 c = duo_object(f);
#else
    vec4 c = duo_ds_colour(f);
#endif
    // the DS's two passes (as melonDS draws them): opaque pixels first, then see-through ones
    if (duo_pass == 2) {
        c.a *= 0.35;
    } else if (duo_pass == 0) {
        if (c.a < 30.5 / 31.0) discard;
        c.a = 1.0;
    } else if (c.a < 0.5 / 31.0 || c.a >= 30.5 / 31.0) {
        discard;
    }
    o_color = c;
}
"#;

    /// The post stage: the scene as textures, helpers, `main`.
    pub const POST: &str = r#"
uniform sampler2D duo_scene;        // the 3D scene's colours
uniform sampler2D duo_scene_depth;  // its depth buffer
uniform vec2 duo_scene_size;        // the scene's size in pixels (may be lower than the screen)
uniform vec2 duo_depth_range;       // near, far planes (world units)
#define DUO_HAS_DEPTH 1
// The scene's colour at uv (0..1, (0,0) = bottom-left).
vec4 duo_sample(vec2 uv) { return texture(duo_scene, uv); }
// The distance from the camera (world units) of what's drawn at uv; far plane = nothing there.
float duo_depth_at(vec2 uv) {
    float d = texture(duo_scene_depth, uv).r * 2.0 - 1.0;
    float n = duo_depth_range.x, fa = duo_depth_range.y;
    return 2.0 * n * fa / (fa + n - d * (fa - n));
}
"#;

    /// The post fragment shader's `main`.
    pub const POST_MAIN: &str = r#"
in vec2 v_uv;
layout(location = 0) out vec4 o_color;
void main() {
#ifdef DUO_HOOK_POST
    vec4 c = duo_post(v_uv);
#else
    vec4 c = duo_sample(v_uv);
#endif
    o_color = vec4(c.rgb, 1.0);
}
"#;

    /// The post vertex shader: one triangle over the whole screen, made from the vertex number
    /// (no vertex buffer needed; works in GLSL ES 3.0 / WebGL2).
    pub const POST_VERTEX: &str = r#"
out vec2 v_uv;
void main() {
    vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
    v_uv = p;
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;
}

/// The full GLSL text of one stage for `file` (`None` = the host's defaults only).
///
/// Order: version header, the stage define, hook defines, the common uniforms, the stage's
/// structs and helpers, `include/duo.glsl`, then `#line 1 1` and the effect file (so a compile
/// error "1:23" means line 23 of *your* file; source 0 is everything before it), then `main`.
pub fn assemble(stage: Stage, dialect: Dialect, include: &str, file: Option<&ShaderFile>) -> String {
    let mut s = String::from(dialect.header());
    let (define, hook, pre, main) = match stage {
        Stage::Vertex => (
            "DUO_STAGE_VERTEX",
            file.is_some_and(ShaderFile::has_vertex).then_some("DUO_HOOK_VERTEX"),
            host::VERTEX,
            host::VERTEX_MAIN,
        ),
        Stage::Object => (
            "DUO_STAGE_OBJECT",
            file.is_some_and(ShaderFile::has_object).then_some("DUO_HOOK_OBJECT"),
            host::OBJECT,
            host::OBJECT_MAIN,
        ),
        Stage::Post => (
            "DUO_STAGE_POST",
            file.is_some_and(ShaderFile::has_post).then_some("DUO_HOOK_POST"),
            host::POST,
            host::POST_MAIN,
        ),
        Stage::PostVertex => return format!("{s}{}", host::POST_VERTEX),
    };
    s.push_str(&format!("#define {define} 1\n"));
    if let Some(h) = hook {
        s.push_str(&format!("#define {h} 1\n"));
    }
    s.push_str(host::COMMON);
    s.push_str(pre);
    s.push_str(include);
    s.push('\n');
    if let Some(f) = file {
        s.push_str("#line 1 1\n");
        s.push_str(&f.text);
        s.push('\n');
        // back to "source 0" for main (any number would do: it only labels errors)
        s.push_str("#line 1 0\n");
    }
    s.push_str(main);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shaders_light_is_the_rust_one() {
        let [x, y, z] = host::LIGHT_DIR;
        let dir = format!("normalize(vec3({x:?}, {y:?}, {z:?}))");
        let mix = format!("{:?} + {:?} * k", host::LIGHT_AMBIENT, host::LIGHT_DIFFUSE);
        assert!(host::OBJECT.contains(&dir), "{dir}");
        assert!(host::OBJECT.contains(&mix), "{mix}");
        assert_eq!(host::fixed_light([0.0, -1.0, 0.0]), host::LIGHT_AMBIENT, "facing away: ambient only");
    }

    #[test]
    fn hooks_are_found_by_name() {
        let f = ShaderFile::new("x", "// Glow: rims light up\n#ifdef DUO_STAGE_OBJECT\nvec4 duo_object(DuoFragment f) { return f.color; }\n#endif\n", 1);
        assert!(f.has_object() && !f.has_post() && !f.has_vertex());
        assert_eq!(f.summary, "Glow: rims light up");
        assert_eq!(f.kinds(), "object");
    }

    #[test]
    fn assembled_stages_define_their_hooks() {
        let f = ShaderFile::new(
            "x",
            "#ifdef DUO_STAGE_POST\nvec4 duo_post(vec2 uv) { return duo_sample(uv); }\n#endif\n",
            1,
        );
        let post = assemble(Stage::Post, Dialect::Es3, "// inc", Some(&f));
        assert!(post.starts_with("#version 300 es\nprecision highp float;"));
        assert!(post.contains("#define DUO_STAGE_POST 1\n#define DUO_HOOK_POST 1"));
        assert!(post.contains("#line 1 1\n#ifdef DUO_STAGE_POST"));
        let obj = assemble(Stage::Object, Dialect::Desktop, "", Some(&f));
        assert!(obj.starts_with("#version 330 core"));
        assert!(!obj.contains("#define DUO_HOOK_OBJECT"));
        // only one #version line, and it's first (GLSL requires it)
        assert_eq!(post.matches("#version").count(), 1);
    }

    #[test]
    fn dialect_from_driver_strings() {
        assert_eq!(Dialect::from_version_string("4.10"), Dialect::Desktop);
        assert_eq!(Dialect::from_version_string("OpenGL ES GLSL ES 3.00"), Dialect::Es3);
        assert_eq!(
            Dialect::from_version_string("WebGL GLSL ES 3.00 (OpenGL ES GLSL ES 3.0 Chromium)"),
            Dialect::Es3
        );
    }

    #[test]
    fn the_shared_folder_has_the_examples() {
        // the repository's own shaders/ (this test runs from mapstudio/studio)
        let dir = find_shader_dir(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("shaders/ at the repo root");
        let lib = ShaderLibrary::open(Some(dir));
        for name in ["ds_default", "rim_glow", "colour_grade", "wobble"] {
            let f = lib.get(name).unwrap_or_else(|| panic!("{name}.glsl"));
            assert!(f.has_object() || f.has_post() || f.has_vertex(), "{name} has a hook");
        }
        assert!(lib.include.contains("duo_luma"));
    }

    /// The field names of a GLSL `struct DuoFragment { … }` in `text` (comments dropped), in order.
    fn fragment_fields(text: &str) -> Vec<String> {
        let start =
            text.find("struct DuoFragment {").expect("struct DuoFragment") + "struct DuoFragment {".len();
        let body = &text[start..start + text[start..].find('}').expect("its end")];
        // Rust note: `lines()` + `split("//").next()` drops each line's comment; `flat_map` turns
        // each declaration ("vec3 world, normal") into its names.
        let code: String =
            body.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join(" ");
        code.split(';')
            .filter_map(|decl| decl.trim().split_once(char::is_whitespace))
            .flat_map(|(_ty, names)| names.split(',').map(|n| n.trim().to_string()).collect::<Vec<_>>())
            .collect()
    }

    #[test]
    fn this_hosts_fragment_is_the_one_shaders_readme_describes() {
        // (melonDS's host, IronObjects.cpp in the fork, declares the same struct; shaders/README.md
        // "Object stage" is the interface both follow)
        let dir = find_shader_dir(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("shaders/");
        let readme = std::fs::read_to_string(dir.join("README.md")).expect("shaders/README.md");
        let readme = readme.replace('`', "").replace('\n', " ");
        let ours = fragment_fields(host::OBJECT);
        assert_eq!(ours, fragment_fields(&readme));
        for field in ["uv_rect", "local", "texel_size"] {
            assert!(ours.iter().any(|f| f == field), "{field}");
        }
    }

    /// Writes every example's assembled GLSL ES 3.00 stages to build/gl/glsl/ (for checking with
    /// an offline compiler, e.g. the Android NDK's glslc; see docs/MAP_STUDIO.md). Run with
    /// `cargo test -p studio dump_es_sources -- --ignored`.
    #[test]
    #[ignore]
    fn dump_es_sources() {
        let dir = find_shader_dir(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("shaders/");
        let out = dir.join("../build/gl/glsl");
        std::fs::create_dir_all(&out).unwrap();
        let lib = ShaderLibrary::open(Some(dir));
        let mut files: Vec<Option<Arc<ShaderFile>>> = lib.files.values().cloned().map(Some).collect();
        files.push(None);
        for f in &files {
            let name = f.as_ref().map_or("builtin", |f| f.name.as_str());
            for (stage, ext) in [
                (Stage::Vertex, "vert"),
                (Stage::Object, "frag"),
                (Stage::Post, "post.frag"),
                (Stage::PostVertex, "post.vert"),
            ] {
                let text = assemble(stage, Dialect::Es3, &lib.include, f.as_deref());
                std::fs::write(out.join(format!("{name}.{ext}")), text).unwrap();
            }
        }
    }

    #[test]
    fn poll_notices_changes() {
        let dir = std::env::temp_dir().join(format!("duo-shaders-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("include")).unwrap();
        std::fs::write(dir.join("include/duo.glsl"), "// helpers\n").unwrap();
        std::fs::write(dir.join("a.glsl"), "// A\n").unwrap();
        let mut lib = ShaderLibrary::open(Some(dir.clone()));
        let g = lib.get("a").unwrap().generation;
        assert!(!lib.poll(), "nothing changed");
        std::fs::write(dir.join("b.glsl"), "// B\n").unwrap();
        assert!(lib.poll(), "a new file");
        assert!(lib.get("b").is_some() && lib.get("a").unwrap().generation > g);
        std::fs::remove_dir_all(&dir).ok();
    }
}
