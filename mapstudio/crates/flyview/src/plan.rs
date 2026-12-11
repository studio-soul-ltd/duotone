//! A flythrough plan: a camera travelling over one or more zones along a path of keyframes,
//! with the sky, fog, wind, leaves and extra people walking. Map Studio renders it into a video
//! (`mapstudio --flythrough shot.json --out shot.mp4`); the app will play the same frames live.
//! Deterministic: the same plan and ROM give the same frames (time is a number given to each
//! frame, never the clock).
//!
//! # The plan file (JSON)
//!
//! ```json
//! {
//!   "zones": [427, 428],          // drawn together (zones of one matrix line up by themselves)
//!   "duration": 4.0,              // seconds
//!   "fov": 40,                    // degrees across the height (a key may change it)
//!   "sky": [18, 24, 38],          // background + fog colour (0-255)
//!   "fog": [40, 90],              // fog starts / is full at these distances, in tiles
//!   "ease": "linear",             // time: linear | in | out | inout
//!   "keys": [
//!     { "t": 0, "eye": [20, 14, 60], "look": [24, 0, 40] },
//!     { "t": 4, "eye": [24, 6, 30], "look": [26, 0, 20], "fov": 34 }
//!   ]
//! }
//! ```
//!
//! Positions are in **tiles** (x across, y up, z down the map; one tile = 16 world units), the
//! same tile numbers Map Studio's 2D view and the event editor show. Between keys the eye, the
//! look-at point and the field of view follow a smooth curve (cubic Hermite with Catmull-Rom
//! slopes: the camera passes through every key without a jolt).
//!
//! Anti-aliasing: a frame may be drawn `ss` times larger and averaged down ([`downsample`]), so
//! edges are smooth while textures keep the DS's sharp pixels (nearest filtering).

use crate::gl::{shaders::ShaderLibrary, DrawOptions, GlCamera, ObjectParams, ShaderSet};
use crate::model::{Model, TILE_UNITS};
use crate::vec3::{cross, norm, sub, V3};
use serde::Deserialize;
use std::path::Path;
use std::sync::Arc;

/// One keyframe of the camera path.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Key {
    /// When, in seconds from the start.
    pub t: f32,
    /// Where the camera is (tiles).
    pub eye: V3,
    /// What it looks at (tiles).
    pub look: V3,
    /// Field of view across the height in degrees (default: the plan's).
    #[serde(default)]
    pub fov: Option<f32>,
}

/// A flythrough plan (see the module's notes for the file).
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Plan {
    /// The zones drawn.
    pub zones: Vec<u32>,
    /// Length in seconds.
    pub duration: f32,
    /// Field of view across the height in degrees.
    #[serde(default = "default_fov")]
    pub fov: f32,
    /// Background and fog colour.
    #[serde(default = "default_sky")]
    pub sky: [u8; 3],
    /// Fog start / full distances in tiles (none = no fog).
    #[serde(default)]
    pub fog: Option<[f32; 2]>,
    /// How time runs along the path.
    #[serde(default)]
    pub ease: Ease,
    /// People drawn as their sprites.
    #[serde(default = "default_true")]
    pub sprites: bool,
    /// An object shader from `shaders/` ("" = the built-in DS look).
    #[serde(default)]
    pub shader: String,
    /// A screen shader from `shaders/` ("" = none).
    #[serde(default)]
    pub post: String,
    /// Materials left out, by name (e.g. a route's flat grey backdrop wall that only makes
    /// sense from the game's own camera). `--materials` lists the names.
    #[serde(default)]
    pub hide: Vec<String>,
    /// The sky (`shaders/flyover_sky.glsl`): "dawn", "golden", "day", "dusk" or "cave", or a part
    /// of the game's day ("morning" … "late_night": [`crate::daytime`], the scene graded too); the
    /// fog then fades into the sky's own horizon colour (and `sky` / `post` aren't used).
    #[serde(default)]
    pub light: Option<String>,
    /// The sun: (direction across the map, height above the horizon), degrees.
    #[serde(default = "default_sun")]
    pub sun: [f32; 2],
    /// Where the wind blows (clouds, leaves), degrees: 0 = toward +x (east), 90 = +z (south).
    #[serde(default)]
    pub wind: f32,
    /// Leaves blowing through the air (`crate::leaves`).
    #[serde(default)]
    pub leaves: Option<crate::leaves::Leaves>,
    /// The season the town is drawn in ([`crate::season`]: its texture set, buildings and
    /// blocks) and the leaves' kinds; default spring.
    #[serde(default)]
    pub season: crate::season::Season,
    /// People move (walk cycles, walking round, looking about: `crate::crowd`); false = they
    /// stand as the editor shows them.
    #[serde(default = "default_true")]
    pub people_move: bool,
    /// Extra people walking along paths of tiles.
    #[serde(default)]
    pub extras: Vec<Extra>,
    /// Mountains and forest drawn only in the flight ([`crate::scenery`]; the readers add its
    /// models to the scene: [`crate::scene::Scene::read_plan`]).
    #[serde(default)]
    pub scenery: Option<crate::scenery::Scenery>,
    /// `duo_time` at the first frame (moving shaders).
    #[serde(default)]
    pub time: f32,
    /// In an upright picture (taller than wide), `fov` is across the width instead of the
    /// height, so a phone held upright sees the middle of what a wide screen sees instead of a
    /// thin slice (openings: [`crate::timeline`]).
    #[serde(default)]
    pub fov_fits_width_when_upright: bool,
    /// The camera path.
    pub keys: Vec<Key>,
}

// Rust note: serde's `default = "name"` calls these functions when the field is missing.
fn default_fov() -> f32 {
    40.0
}
fn default_sky() -> [u8; 3] {
    [16, 20, 30]
}
fn default_true() -> bool {
    true
}
fn default_sun() -> [f32; 2] {
    [-60.0, 18.0]
}
fn default_speed() -> f32 {
    crate::crowd::WALK_SPEED
}

/// A plan with every field at the value a file that leaves it out gets (no zones, no keys,
/// one second long): for code that builds a plan itself ([`crate::timeline`]).
impl Default for Plan {
    fn default() -> Plan {
        Plan {
            zones: Vec::new(),
            duration: 1.0,
            fov: default_fov(),
            sky: default_sky(),
            fog: None,
            ease: Ease::default(),
            sprites: true,
            shader: String::new(),
            post: String::new(),
            hide: Vec::new(),
            light: None,
            sun: default_sun(),
            wind: 0.0,
            leaves: None,
            season: crate::season::Season::Spring,
            people_move: true,
            extras: Vec::new(),
            scenery: None,
            time: 0.0,
            fov_fits_width_when_upright: false,
            keys: Vec::new(),
        }
    }
}

/// An extra person: an overworld model walking along tiles (there and back). Unknown fields
/// are refused (a typo is an error).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Extra {
    /// Overworld model (`--people` lists the ones a zone uses).
    pub model: u16,
    /// The tiles it walks through, in order.
    pub path: Vec<[f32; 2]>,
    /// Tiles a second (default the game's walking pace).
    #[serde(default = "default_speed")]
    pub speed: f32,
    /// Seconds into its walk at the shot's start.
    #[serde(default)]
    pub offset: f32,
}

/// How the shot's clock maps onto the path's.
///
/// Rust note: `#[serde(rename_all = "lowercase")]` reads "inout" as `Ease::InOut`, and
/// `#[default]` marks the variant `Ease::default()` gives.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Ease {
    /// Steady.
    #[default]
    Linear,
    /// Starts slow.
    In,
    /// Ends slow.
    Out,
    /// Starts and ends slow.
    InOut,
}

impl Ease {
    /// `u` (0..1) eased.
    pub fn apply(self, u: f32) -> f32 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Ease::Linear => u,
            Ease::In => u * u,
            Ease::Out => 1.0 - (1.0 - u) * (1.0 - u),
            Ease::InOut => u * u * (3.0 - 2.0 * u),
        }
    }
}

/// Where the camera is at one moment: eye and look-at in world units, fov in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The eye (world units).
    pub eye: V3,
    /// The point looked at (world units).
    pub look: V3,
    /// Field of view across the height (radians).
    pub fov: f32,
}

impl Plan {
    /// Reads a plan file.
    pub fn load(path: &Path) -> Result<Plan, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let plan: Plan = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        plan.check()?;
        Ok(plan)
    }

    /// Refuses plans that can't be flown.
    pub fn check(&self) -> Result<(), String> {
        if self.keys.is_empty() {
            return Err("a flythrough needs at least one key".into());
        }
        if self.zones.is_empty() {
            return Err("a flythrough needs at least one zone".into());
        }
        if self.duration <= 0.0 {
            return Err("duration must be above 0".into());
        }
        if self.keys.windows(2).any(|w| w[1].t <= w[0].t) {
            return Err("keys' times must go up".into());
        }
        self.scenery_problems()
    }

    /// The scenery's mistakes found without the ROM ([`crate::scenery::Scenery::problems`]),
    /// as one error.
    fn scenery_problems(&self) -> Result<(), String> {
        let problems = self.scenery.as_ref().map_or_else(Vec::new, crate::scenery::Scenery::problems);
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }

    /// The plan's scenery models ([`crate::scenery`]; none without scenery), checked first, so
    /// no reader draws a scenery its limits refuse. `model_of(map, zone)` reads a map file's
    /// model as that zone draws it (the ROM's archives, or Map Studio's source): every reader
    /// goes through here, drawn with the plan's first zone and leaving out its `hide`. `town` =
    /// the zones' blocks (the hills, clearings and shore go by them).
    pub fn scenery_models(
        &self,
        town: &[crate::scene::Block],
        model_of: impl FnMut(u32, u32) -> Result<Option<Model>, String>,
    ) -> Result<Vec<Arc<Model>>, String> {
        let (Some(s), Some(&first)) = (&self.scenery, self.zones.first()) else {
            return Ok(Vec::new());
        };
        self.scenery_problems()?;
        s.models(first, &self.hide, town, model_of)
    }

    /// The camera `t` seconds into the shot.
    pub fn pose(&self, t: f32) -> Pose {
        let first = self.keys[0].t;
        let last = self.keys[self.keys.len() - 1].t;
        // the shot's clock, eased, mapped onto the keys' span
        let u = self.ease.apply(t / self.duration);
        let tk = first + (last - first) * u;
        let fov = |k: &Key| k.fov.unwrap_or(self.fov);
        let eye = curve(&self.keys, tk, |k| k.eye);
        let look = curve(&self.keys, tk, |k| k.look);
        let f = curve(&self.keys, tk, |k| [fov(k), 0.0, 0.0])[0];
        let world = |p: V3| [p[0] * TILE_UNITS, p[1] * TILE_UNITS, p[2] * TILE_UNITS];
        Pose { eye: world(eye), look: world(look), fov: f.clamp(5.0, 120.0).to_radians() }
    }

    /// The camera at `t` seconds for a picture `size` pixels wide and high.
    pub fn camera(&self, t: f32, size: (u32, u32)) -> GlCamera {
        let pose = self.pose(t);
        let aspect = size.0 as f32 / size.1 as f32;
        let fov = if self.fov_fits_width_when_upright && aspect < 1.0 {
            // the same angle across the width: the height's is wider by 1 / aspect
            2.0 * ((pose.fov * 0.5).tan() / aspect).atan()
        } else {
            pose.fov
        };
        GlCamera::look_at(pose.eye, pose.look, fov, aspect, 2.0, 12000.0)
    }

    /// How the frame at `t` seconds is drawn besides the camera: background, fog, and the sky
    /// shader's numbers (with a `light`, `shaders/flyover_sky.glsl` draws the sky and the fog
    /// into its horizon colour: it is the screen shader, and gets the fog range, wind and sun).
    pub fn draw_options(&self, t: f32, params: ObjectParams) -> DrawOptions {
        let sky = self.sky.map(|c| c as f32 / 255.0);
        let fog = self.fog.map(|[a, b]| (a * TILE_UNITS, b * TILE_UNITS));
        let light = self.light.as_deref().map(light_number);
        let [sun_yaw, sun_up] = self.sun;
        DrawOptions {
            clear: [sky[0], sky[1], sky[2], 1.0],
            time: self.time + t,
            fog: if light.is_some() { None } else { fog.map(|(a, b)| (sky, a, b)) },
            post_strength: sun_up.to_radians(),
            post_color: {
                let (a, b) = fog.unwrap_or((1.0e6, 2.0e6));
                [a, b, self.wind.to_radians(), sun_yaw.to_radians()]
            },
            post_effect: light.unwrap_or(0),
            ds_resolution: false,
            overlay_xray: false,
            params_override: Some(params),
        }
    }

    /// Whether the plan draws a sky (it has a `light`): then `shaders/flyover_sky.glsl` is its
    /// screen shader, and holes to the sky ([`crate::model::Material::sky`]) show it.
    pub fn draws_sky(&self) -> bool {
        self.light.is_some()
    }

    /// The shaders the plan draws with, from `lib` (`shaders/`): its object shader, and as the
    /// screen shader `flyover_sky` when it has a `light` (the sky), else its `post`. A plan with
    /// a light refuses to draw without `flyover_sky.glsl`.
    pub fn shaders(&self, lib: &ShaderLibrary) -> Result<ShaderSet, String> {
        let pick = |name: &str| if name.is_empty() { None } else { lib.get(name) };
        let set = ShaderSet {
            include: std::sync::Arc::new(lib.include.clone()),
            include_generation: lib.generation(),
            object: pick(&self.shader),
            post: if self.draws_sky() { lib.get("flyover_sky") } else { pick(&self.post) },
        };
        if self.draws_sky() && set.post.is_none() {
            return Err("the plan has a light but shaders/flyover_sky.glsl wasn't found".into());
        }
        Ok(set)
    }

    /// The camera's forward, right and up at `t` (right is level: people's sprites turn square on
    /// to it).
    pub fn axes(&self, t: f32) -> (V3, V3, V3) {
        let pose = self.pose(t);
        let fwd = norm(sub(pose.look, pose.eye));
        let right = norm(cross(fwd, [0.0, 1.0, 0.0]));
        let up = cross(right, fwd);
        (fwd, right, up)
    }
}

/// A value along the keys at time `t`: cubic Hermite between the two keys around `t`, with
/// Catmull-Rom slopes (the neighbours' difference over their time apart; one-sided at the ends).
///
/// Rust note: `impl Fn(&Key) -> V3` takes any function or closure that picks a value out of a
/// key, so one curve serves the eye, the look-at point and the fov.
fn curve(keys: &[Key], t: f32, pick: impl Fn(&Key) -> V3) -> V3 {
    let n = keys.len();
    if n == 1 || t <= keys[0].t {
        return pick(&keys[0]);
    }
    if t >= keys[n - 1].t {
        return pick(&keys[n - 1]);
    }
    let i = keys.windows(2).position(|w| t < w[1].t).unwrap_or(n - 2);
    let (k0, k1) = (&keys[i], &keys[i + 1]);
    let slope = |j: usize| -> V3 {
        let (a, b) = (j.saturating_sub(1), (j + 1).min(n - 1));
        let dt = (keys[b].t - keys[a].t).max(1e-6);
        let (pa, pb) = (pick(&keys[a]), pick(&keys[b]));
        [(pb[0] - pa[0]) / dt, (pb[1] - pa[1]) / dt, (pb[2] - pa[2]) / dt]
    };
    let h = k1.t - k0.t;
    let s = (t - k0.t) / h;
    let (s2, s3) = (s * s, s * s * s);
    // the Hermite basis: how much of each end point and each slope
    let (h00, h10, h01, h11) = (2.0 * s3 - 3.0 * s2 + 1.0, s3 - 2.0 * s2 + s, -2.0 * s3 + 3.0 * s2, s3 - s2);
    let (p0, p1, m0, m1) = (pick(k0), pick(k1), slope(i), slope(i + 1));
    // Rust note: `std::array::from_fn` builds a fixed-size array from its index, one per axis.
    std::array::from_fn(|a| h00 * p0[a] + h10 * h * m0[a] + h01 * p1[a] + h11 * h * m1[a])
}

/// Averages `ss` × `ss` squares of an RGBA picture (`w` × `h` = the big size) into one pixel.
pub fn downsample(rgba: &[u8], w: usize, h: usize, ss: usize) -> Vec<u8> {
    if ss <= 1 {
        return rgba.to_vec();
    }
    let (ow, oh) = (w / ss, h / ss);
    let mut out = vec![0u8; ow * oh * 4];
    let n = (ss * ss) as u32;
    for y in 0..oh {
        for x in 0..ow {
            let mut sum = [0u32; 4];
            for dy in 0..ss {
                let row = (y * ss + dy) * w;
                for dx in 0..ss {
                    let p = (row + x * ss + dx) * 4;
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += rgba[p + c] as u32;
                    }
                }
            }
            let o = (y * ow + x) * 4;
            for c in 0..4 {
                out[o + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    out
}

/// The sky's number for the screen shader (`shaders/flyover_sky.glsl`).
pub fn light_number(name: &str) -> i32 {
    match name {
        "dawn" => 0,
        "golden" => 1,
        "day" => 2,
        "dusk" => 3,
        // the parts of the day the game draws (crate::daytime: a timeline's "clock" light; its day
        // is "day")
        "morning" => 5,
        "evening" => 7,
        "night" => 8,
        "late_night" => 9,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_of_the_games_day_has_a_sky() {
        // the clock's lights (crate::daytime) each name one of the screen shader's skies, never
        // the cave (4: any unknown name)
        use crate::daytime::Daytime::*;
        let numbers: Vec<i32> =
            [Morning, Day, Evening, Night, LateNight].map(|d| light_number(d.light())).into();
        assert_eq!(numbers, [5, 2, 7, 8, 9]);
    }

    fn plan(keys: Vec<Key>) -> Plan {
        Plan { zones: vec![1], duration: keys.last().map_or(1.0, |k| k.t), keys, ..Default::default() }
    }

    fn key(t: f32, eye: V3) -> Key {
        Key { t, eye, look: [0.0; 3], fov: None }
    }

    #[test]
    fn the_path_goes_through_every_key() {
        let p =
            plan(vec![key(0.0, [0.0, 10.0, 0.0]), key(2.0, [8.0, 6.0, 4.0]), key(4.0, [10.0, 2.0, 20.0])]);
        for k in &p.keys {
            let e = p.pose(k.t).eye;
            for a in 0..3 {
                assert!((e[a] - k.eye[a] * TILE_UNITS).abs() < 1e-3, "{e:?} vs {:?}", k.eye);
            }
        }
    }

    #[test]
    fn evenly_spaced_keys_on_a_line_give_steady_motion() {
        let p = plan(vec![key(0.0, [0.0; 3]), key(1.0, [1.0, 0.0, 0.0]), key(2.0, [2.0, 0.0, 0.0])]);
        for i in 0..=20 {
            let t = i as f32 / 10.0;
            assert!((p.pose(t).eye[0] - t * TILE_UNITS).abs() < 1e-3);
        }
    }

    #[test]
    fn no_jolt_at_a_key() {
        // the speed just before and just after the middle key is the same
        let p = plan(vec![key(0.0, [0.0; 3]), key(1.0, [4.0, 1.0, 0.0]), key(3.0, [5.0, 6.0, 2.0])]);
        let d = 1e-3;
        let v = |a: f32, b: f32| sub(p.pose(b).eye, p.pose(a).eye).map(|x| x / d);
        let (before, after) = (v(1.0 - d, 1.0), v(1.0, 1.0 + d));
        for a in 0..3 {
            assert!((before[a] - after[a]).abs() < 0.5, "{before:?} {after:?}");
        }
    }

    #[test]
    fn easing_keeps_the_ends() {
        for e in [Ease::Linear, Ease::In, Ease::Out, Ease::InOut] {
            assert_eq!(e.apply(0.0), 0.0);
            assert_eq!(e.apply(1.0), 1.0);
            assert!(e.apply(0.5) > 0.0 && e.apply(0.5) < 1.0);
        }
    }

    #[test]
    fn fov_follows_the_keys() {
        let mut p = plan(vec![key(0.0, [0.0; 3]), key(2.0, [1.0; 3])]);
        p.keys[1].fov = Some(20.0);
        assert!((p.pose(0.0).fov - 40f32.to_radians()).abs() < 1e-5);
        assert!((p.pose(2.0).fov - 20f32.to_radians()).abs() < 1e-5);
    }

    #[test]
    fn bad_plans_are_refused() {
        let mut p = plan(vec![key(1.0, [0.0; 3]), key(1.0, [1.0; 3])]);
        assert!(p.check().is_err());
        p.keys.clear();
        assert!(p.check().is_err());
        let text =
            r#"{"zones":[427],"duration":3,"ease":"inout","keys":[{"t":0,"eye":[1,2,3],"look":[0,0,0]}]}"#;
        let p: Plan = serde_json::from_str(text).unwrap();
        assert_eq!(p.ease, Ease::InOut);
        assert!(p.check().is_ok() && p.sprites && p.fov == 40.0);
        // a file's left-out fields and `Plan::default()` agree
        let d = Plan {
            zones: p.zones.clone(),
            duration: 3.0,
            ease: Ease::InOut,
            keys: p.keys.clone(),
            ..Default::default()
        };
        assert_eq!(d, p);
    }

    #[test]
    fn a_plans_scenery_is_checked() {
        let mut p = plan(vec![key(0.0, [0.0; 3]), key(1.0, [1.0, 0.0, 0.0])]);
        p.scenery = serde_json::from_str(
            r#"{ "backdrop": { "map": 281, "centre": [0, 0], "radius": 10, "count": 0 } }"#,
        )
        .unwrap();
        let e = p.check().unwrap_err();
        assert!(e.contains("count"), "{e}");
        // and no reader gets its models: the ROM is never asked
        let e = p.scenery_models(&[], |_, _| panic!("read despite the mistake")).unwrap_err();
        assert!(e.contains("count"), "{e}");
        p.scenery = None;
        assert!(p.check().is_ok() && p.scenery_models(&[], |_, _| Ok(None)).unwrap().is_empty());
    }

    #[test]
    fn an_upright_picture_can_keep_the_width() {
        let mut p = plan(vec![key(0.0, [0.0, 4.0, 8.0])]);
        let tall = p.camera(0.0, (900, 1600));
        p.fov_fits_width_when_upright = true;
        let fitted = p.camera(0.0, (900, 1600));
        // proj[0] = 1 / tan(horizontal half-angle) / … : the fitted one sees wider
        assert!(fitted.proj[0] < tall.proj[0]);
        assert!((fitted.proj[0] - 1.0 / 20f32.to_radians().tan()).abs() < 1e-3, "{}", fitted.proj[0]);
        // a wide picture is unchanged
        assert_eq!(p.camera(0.0, (1600, 900)), plan(p.keys.clone()).camera(0.0, (1600, 900)));
    }

    #[test]
    fn downsample_averages_squares() {
        // 2 × 2 → 1 pixel: the average of four
        let px = [0, 0, 0, 255, 100, 0, 0, 255, 0, 200, 0, 255, 0, 0, 40, 255];
        assert_eq!(downsample(&px, 2, 2, 2), vec![25, 50, 10, 255]);
        assert_eq!(downsample(&px, 2, 2, 1), px.to_vec());
    }
}
