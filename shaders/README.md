# Duotone shaders

Shaders written once and used in two places:

- **Map Studio** (`mapstudio/`, the 3D view): live, on the real map models. Pick a file under
  *Object* or *Screen* in the left panel; save the file and the view updates within half a second.
- **Our melonDS** (since 2026-11-30, `IronFx.cpp/.h` in the patch): a file's *screen* hook as a
  post-process over the top screen, **only while an effect runs** (normal frames draw as before).
  First user: `mega_burst.glsl`, Mega Evolution's form change in battle (docs/BATTLE_ENGINE.md
  "Mega Evolution's screen effect"); then `trainer_leave.glsl` (a beaten trainer going home, on
  the map). Both are built into one program (each `duo_post` renamed; `duo_effect` 0 Mega / 2–3
  leave picks one). OpenGL only (PC and Android GLES 3); the software renderer
  skips it; Settings → Video "Battle effects" turns it off. Later: a per-object hook keyed on what
  the DS draws (a battle Pokémon's texture slot, docs/MAP_STUDIO.md "OpenGL view and shaders").
- **Our melonDS's object stage** (since 2026-12-16, `IronObjects.cpp` and the GL renderer's
  `DuoObjects`): the *object* hooks of `unown_glow.glsl`, `essence_smoke.glsl` and
  `dark_copy.glsl`, on the polygons the game tags with a polygon ID (Duotone's in-game effects,
  docs/OWN_CODE.md "In-game effects"), only while the game draws its effects. melonDS knows a
  pixel's colour, texel and texture coordinate (`uv` 0..1 over the texture), not its place:
  `world`, `normal`, `face_normal`, `to_eye` and `distance` are 0; `duo_color` is white,
  `duo_strength` 1, `duo_time` the emulated seconds. All three files go into one program, so a
  helper function needs a name of its own (or goes in `include/duo.glsl`, as `duo_noise` did). Keep an opaque
  object's alpha at 1: melonDS sorts polygons into opaque and translucent before the hook runs.
- **Our melonDS's world pass** (since 2026-12-23, `IronWorld.cpp` and the GL renderer's
  `GLWorldPass`): `world_look.glsl`'s `duo_world`, on every pixel of the field's finished picture
  with its place in the world, behind the HUD and text, only when "World effects" is on. Its
  numbers (`duo_<group>_<key>`) are `world_look.json`'s, by area, hour and weather:
  docs/WORLD_EFFECTS.md. Map Studio doesn't run it.

Every file is plain **GLSL ES 3.0 / WebGL2-compatible** code (it also compiles as desktop GLSL
3.30). Don't write a `#version` line or precisions: the host adds them for its GPU.

## Files

| File | Hooks | What it does |
|---|---|---|
| `include/duo.glsl` | — | Helpers every host puts before your file: `duo_luma`, `duo_hash`, `duo_noise`, `duo_bands`, `duo_rgb555`, `duo_apply_fog` |
| `ds_default.glsl` | object + post | The DS colour, a two-band directional shade, optional fog, RGB555 rounding; dark outlines where the depth jumps (like the DS's edge marking) |
| `rim_glow.glsl` | object | Edges facing away from the camera glow in `duo_color`, pulsing |
| `colour_grade.glsl` | post | Warm evening grade, more saturation, vignette |
| `world_look.glsl`, `world_look.json` | world | The map's light in the game: a grade by area, time of day and weather, cloud shadows, haze, glow, motes, daylight through the windows of rooms |
| `room_lights.json` | world | Where those windows are, by hand: docs/WORLD_EFFECTS.md "Light in rooms" |
| `battle_place_object.glsl` | vertex + object | A battle's real place (docs/BATTLE_PLACES.md): every surface by `duo_effect`, light in linear colour, one wind, what falls, puddles |
| `battle_place.glsl` | world | The same battle's finished picture (melonDS) |
| `wobble.glsl` | vertex + post | The world sways (vertex) and the screen ripples (post) |
| `mega_burst.glsl` | post | Mega Evolution: dim + glow gathering, flash, shockwave with an RGB split, light rays, a colour pulse (melonDS drives it; Map Studio loops it every 2.5 s) |
| `trainer_leave.glsl` | post | A beaten trainer going home: "time" (Floccesy Woods) twists into a spinning clock ring and flashes away, "rift" (Rift Grotto) is pulled into a pink tear in space that snaps shut (melonDS effects 2 / 3, `duo_leave` = sprite height, the delete moment, seed, length; Map Studio loops both, 2 s each; docs/MAP_STUDIO.md "Trainers who leave") |
| `flyover_sky.glsl` | post | Map Studio flythroughs' sky: a time-of-day gradient (dawn / golden / day / dusk / cave), two drifting cloud decks, sun glow and light shafts, the distance fading into the horizon's colour so a map's edge never shows (`duo_effect` = the light, `duo_color` = fog start, fog full, wind, sun yaw; `duo_strength` = sun height) |
| `unown_glow.glsl` | object | A swarming Unown as dark ink in the trailer's hue (the vertex colour: blue in front, violet at the sides, dim blue behind), never black, its small eye bright and pulsing, a coloured rim round it in the quad's empty texels (melonDS: the game's Unown quads, polygon ID 56, drawn in the translucent pass too) |
| `essence_smoke.glsl` | object | The dark essence off a boss's dark copy as soft smoke, churning and fraying at the edges, a violet glow where it's thick (melonDS: the essence puffs, IDs 57-60) |
| `dark_copy.glsl` | object | A boss's dark copy with violet veins of essence flowing up through it (across its sprite's own picture, `local`: the model's frames are stacked in one texture); its red eyes glow, so they show through the essence's smoke (melonDS: the dark copy's sprite, ID 15) |

## Writing one

A file defines up to three **hooks**, each inside the `#ifdef` of its stage (the other stages
don't have its types, so the `#ifdef` is required):

```glsl
// My effect: one line saying what it does (shown in Map Studio's dropdown).

#ifdef DUO_STAGE_VERTEX
void duo_vertex(inout DuoVertex v) {          // move an object's corners
    v.position.y += sin(duo_time + v.position.x * 0.05) * duo_strength;
}
#endif

#ifdef DUO_STAGE_OBJECT
vec4 duo_object(DuoFragment f) {               // the colour of an object's pixel
    vec4 c = duo_ds_colour(f);                 // what the DS would draw
    c.rgb = mix(c.rgb, duo_color.rgb, 0.3 * duo_strength);
    return c;
}
#endif

#ifdef DUO_STAGE_POST
vec4 duo_post(vec2 uv) {                       // the whole screen, uv 0..1, (0,0) bottom-left
    vec4 c = duo_sample(uv);
    return vec4(vec3(duo_luma(c.rgb)), c.a);   // black and white
}
#endif
```

A hook you leave out uses the host's default: objects get the DS look (`duo_ds_colour`), the
screen is copied unchanged. The host finds hooks by name, so keep the names exactly.

### What a hook can use

Every stage:

| Uniform | Meaning |
|---|---|
| `float duo_time` | seconds |
| `vec2 duo_resolution` | pixels of what this stage draws into |
| `mat4 duo_view`, `duo_proj` | world → camera → clip (identity where the host has no 3D camera) |
| `vec3 duo_camera_pos` | the eye (world units: tile = 16, map block = 512) |
| `vec4 duo_color` | per object: a colour for the effect (default white) |
| `float duo_strength` | per object (screen: the screen strength): how strong, default 1 |
| `int duo_effect` | per object: a number to branch on (one file, several looks) |
| `vec4 duo_fog_color`, `vec2 duo_fog_range` | fog colour (a = on) and start / full distances |

**The engine's own renderer only (flyview: Map Studio, the battle places):**

| Name | Meaning |
|---|---|
| `vec4 duo_extra[14]` | the host's own numbers for the whole picture (a battle place: sun, where it stands, sky, ground, mood, zenith, the Pokémon's feet) |
| `int duo_pass` | 0 opaque, 1 see-through, 2 x-ray, 3 the sun's view (what casts a shadow) |
| `float duo_sunlit(vec3 world, vec3 n)` | 1 in the sun, 0 in shadow (1 where the host draws no shadows) |
| `vec3 duo_mirrored(...)`, `duo_mirror_on` | the scene upside down under a floor, for water; off = nothing drawn there |

Vertex stage: `struct DuoVertex { vec3 position; vec3 normal; vec2 uv; vec4 color; }` (world
units; `normal` one long, or zero when the model has none), `mat4 duo_model` (the object's
placement, model → world), `mat3 duo_normal` (turns normals as `duo_model` turns points: its
inverse transpose, up to a size).

Object stage: `struct DuoFragment { vec3 world, normal, face_normal, to_eye; float distance; vec2
uv; vec4 uv_rect; vec2 local, texel_size; vec4 color, texel; bool textured; int poly_mode; bool
lit; float seed; }`, `vec4 duo_ds_colour(DuoFragment)` (modulate / decal like the DS) and `vec4
duo_texel_at(vec2 uv)` (the texture at another place: a hook looking round its pixel, e.g. a
glow). `seed` is 0..1 per object where the host can tell objects apart (melonDS: from the
polygon's texture slot and ID, so the Unown of one letter share it; Map Studio: 0).

`uv` is over the whole texture. `uv_rect` is the polygon's own part of it as uv (lowest x, y,
highest x, y: melonDS works it out from the polygon's vertices before the screen's edge clips
them, so one frame of a sprite whose frames are stacked in one texture; Map Studio gives the
whole texture), `local` is 0..1 across `uv_rect` (clamped to it in both hosts), and
`texel_size` is one texel as uv. Untextured, `local` and `texel_size` are 0 and `uv_rect` means
nothing. The rectangle is **per polygon**: a sprite drawn as one quad gets its whole picture,
but each triangle of a mesh gets only its own corner of the texture, so `local` jumps at every
edge of a model: use it on sprites, not meshes. Use these rather than a texture's size or
layout: a hook that draws across the picture uses `local`, one that looks a few texels round
its pixel steps by `texel_size` and treats what lies outside `uv_rect` as not its own. Return alpha as the DS would:
pixels with alpha ≥ 30.5/31 are opaque, lower ones are blended in a second pass, below 0.5/31
they vanish (the DS's / melonDS's alpha rules).

Post stage: `vec4 duo_sample(vec2 uv)` (the scene), `duo_scene_size` (its pixels; with *DS
pixels* on, 192 lines high). `#ifdef DUO_HAS_DEPTH`: `float duo_depth_at(vec2 uv)` = distance
to what's drawn there (Map Studio has it; melonDS doesn't, so wrap depth code in that `#ifdef`).

The host defines `DUO_HOST_EDITOR` (Map Studio) or `DUO_HOST_MELONDS` if a file needs to tell
them apart.

**Effects (`#ifdef DUO_HAS_FX`, melonDS only):** an effect that runs for a moment gets
`float duo_progress` (0..1 through it) and `vec2 duo_focus` (its centre, uv, e.g. the Mega
Pokémon). Map Studio doesn't define them, so wrap their use in that `#ifdef` and give the editor
a stand-in (`mega_burst.glsl` loops on `duo_time`). A trainer leaving also gets `vec4
duo_leave` (`trainer_leave.glsl` says what is in it). In melonDS's post stage `duo_resolution` =
the top screen's size in window pixels (`x / y` = its shown shape: use it to keep circles
round), `duo_color` = the effect's colour (a = 1 when it's a real one, e.g. the Pokémon's type),
and `duo_time` = seconds since the effect started; there's no depth and no camera.

### Rules (so it runs everywhere: Mac, Android GLES 3, a browser's WebGL2)

- No `#version`, no `precision` lines, no `#include` (the host prepends `include/duo.glsl`).
- Float literals with a dot (`1.0`, not `1`); no implicit int → float conversions.
- Only GLSL ES 3.00 built-ins: `texture()` (not `texture2D`), no `gl_FragColor`, no
  `double`, no geometry / compute features, loops with simple bounds.
- `dFdx` / `dFdy` are fine (core in GLSL ES 3.0).
- Keep it cheap: the post hook runs for every pixel of the window.

### Errors

A file that doesn't compile is reported and the default is used meanwhile. In Map Studio a pink
"shader error" note shows; **F3** shows the compiler's message. `ERROR: 1:23` = line 23 of
your file (source 1); `0:…` = the host's own code before it.

## Trying it

```sh
cd mapstudio
cargo run -p studio --release -- --zone 427 --view 3d --shader rim_glow --post colour_grade
cargo run -p studio --release -- --zone 427 --view 3d --shader wobble --time 1.5 \
    --screenshot ../build/gl/wobble.png      # a still of a moving shader at t = 1.5 s
```
