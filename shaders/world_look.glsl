// The world effects: the game's map as Duotone shows it, behind the HUD and the text
// (docs/WORLD_EFFECTS.md). melonDS runs `duo_world` on every pixel of the map's picture, with its
// place in the world; the numbers it draws with (duo_<group>_<key>) are world_look.json's, by area,
// time of day and weather. Neutral numbers = the DS's own picture: a pixel whose colour comes back
// unchanged stays exactly as it was.
//
// World units are the game's: 16 a tile, x east, y up, z south.

const float DUO_TILE = 16.0;

// the area's grade: brightness, a tint for the bright parts and one for the dark, contrast round
// the middle grey, saturation, and the corners darker
vec3 duo_graded(vec3 c, vec2 uv)
{
    c *= duo_grade_exposure;
    c *= mix(duo_grade_shade, duo_grade_light, smoothstep(0.15, 0.75, duo_luma(c)));
    c = (c - 0.5) * duo_grade_contrast + 0.5;
    c = mix(vec3(duo_luma(c)), c, duo_grade_saturation);
    vec2 corner = (uv - 0.5) * 2.0;
    return c * (1.0 - duo_grade_vignette * smoothstep(0.6, 2.0, dot(corner, corner)));
}

// the tests' picture: every tile's edges on the ground, red along x, blue along z, and the camera's
// tile green. The lines sit on the map's own tiles, or the pass has a pixel's place wrong.
vec3 duo_tile_grid(DuoPixel p)
{
    vec2 tile = p.world.xz / DUO_TILE;
    vec2 edge = abs(fract(tile + 0.5) - 0.5);
    vec3 c = p.color * 0.6;
    if (floor(tile) == floor(duo_camera_target.xz / DUO_TILE)) c.g += 0.4;
    if (edge.y < 0.04) c = vec3(1.0, 0.2, 0.2);
    if (edge.x < 0.04) c = vec3(0.2, 0.4, 1.0);
    return p.sky ? vec3(1.0, 0.0, 1.0) : c;
}

// two sizes of noise, 0..1
float duo_billow(vec2 p) { return duo_noise(p) * 0.65 + duo_noise(p * 2.3 + 17.0) * 0.35; }

// Where the shadows of clouds drifting over the map lie, 0..1. They lie on the world, not the
// screen: a shadow stays on its tiles as the camera moves, and climbs a wall or a tree at the sun's slant.
float duo_cloud_shade(DuoPixel p)
{
    vec2 ground = (p.world.xz + p.world.y * vec2(0.6, 0.35)) / DUO_TILE;
    float n = duo_billow((ground - duo_clouds_wind) / duo_clouds_size);
    // (the noise lies about 0.5: `cover` 0..1 moves the edge over its middle 0.25..0.75)
    float edge = mix(0.75, 0.25, duo_clouds_cover);
    return smoothstep(edge - duo_clouds_soft, edge + duo_clouds_soft, n);
}

// The sun's shadows, 0..1: what stands between a place and the sun (duo_sunlit), and the sides turned
// away from it, which the light only grazes. They take the place of the shadows the game painted.
float duo_sun_shade_at(DuoPixel p)
{
    vec3 to_sun = normalize(vec3(-duo_sun_fall.x, 1.0, -duo_sun_fall.y));
    float faces = smoothstep(0.0, 0.25, dot(duo_normal_at(p.uv, duo_depth_at(p.uv)), to_sun));
    return mix(duo_sun_away, 1.0 - duo_sunlit(p.world, duo_sun_soft, 3.0), faces);
}

// How far a shadow this dark counts with its tint: it comes up from nothing, tint and all.
float duo_shadow_there(float dark) { return min(dark * 10.0, 1.0); }

// The sunlight on a pixel. One sun: a house's shadow under a cloud's is no darker than the darker
// of the two.
vec3 duo_sunned(vec3 c, DuoPixel p)
{
    if (p.sky) return c;
    vec3 cloud = vec3(1.0), house = vec3(1.0);
    if (duo_clouds_dark + duo_clouds_sunny > 0.0)
    {
        float shade = duo_cloud_shade(p) * duo_shadow_there(duo_clouds_dark);
        c *= mix(1.0 + duo_clouds_sunny, 1.0, shade);
        cloud = mix(vec3(1.0), duo_clouds_shade * (1.0 - duo_clouds_dark), shade);
    }
    float dark = duo_sun_dark * duo_sun;
    if (p.surface == DUO_SURFACE_WATER) dark *= duo_water_shadow;   // (the light gets under it from beside)
    if (dark > 0.0) house = mix(vec3(1.0), duo_sun_shade * (1.0 - dark), duo_sun_shade_at(p) * duo_shadow_there(dark));
    return c * min(cloud, house);
}

// The air between the camera and the far tiles, thicker the further they are than the player.
vec3 duo_hazed(vec3 c, DuoPixel p)
{
    if (duo_haze_amount <= 0.0) return c;
    float player = dot(duo_camera_pos - duo_camera_target, duo_camera[2]);
    float far = smoothstep(duo_haze_from, duo_haze_to, (p.distance - player) / DUO_TILE);
    float bank = duo_billow((p.world.xz / DUO_TILE - vec2(duo_haze_drift, 0.0)) / vec2(9.0, 5.0));
    far *= mix(1.0, smoothstep(0.2, 0.8, bank), duo_haze_patchy);
    return mix(c, duo_haze_colour, duo_haze_amount * (p.sky ? 1.0 : far));
}

// 1 on a flat picture that faces the camera: a person, a Pokemon. Its distance is the same up and
// down (a wall's isn't: the camera looks down on it); at its edge one of the two sides still is.
float duo_facing(vec2 uv)
{
    const vec2 NEAR = vec2(0.0, 2.0 / 192.0), FAR = vec2(0.0, 5.0 / 192.0);
    float here = duo_distance_of(duo_depth_at(uv));
    float up = max(abs(duo_distance_of(duo_depth_at(uv - NEAR)) - here), abs(duo_distance_of(duo_depth_at(uv - FAR)) - here));
    float down = max(abs(duo_distance_of(duo_depth_at(uv + NEAR)) - here), abs(duo_distance_of(duo_depth_at(uv + FAR)) - here));
    return 1.0 - smoothstep(0.4, 1.2, min(up, down));
}

// What glows at a place of the picture (the pass blurs it): its bright parts, and warm ones of half
// that brightness (`warm`: a lamp, a lit window). Never people: the DS keeps them as bright at night.
vec3 duo_glow_source(vec2 uv)
{
    vec3 c = duo_scene_at(uv);
    float warm = smoothstep(0.25, 0.5, c.r - c.b) * smoothstep(0.35, 0.5, c.g / max(c.r, 0.01));
    float bright = duo_luma(c) * (1.0 + duo_glow_warm * warm);
    float glows = smoothstep(duo_glow_from - 0.08, duo_glow_from + 0.12, bright);
    return glows > 0.0 ? c * duo_glow_colour * glows * (1.0 + duo_glow_warm * warm) * (1.0 - duo_facing(uv)) : vec3(0.0);
}

vec3 duo_glowing(vec3 c, vec2 uv)
{
    if (duo_glow_amount <= 0.0) return c;
    vec3 sizes = mix(vec3(0.6, 0.3, 0.1), vec3(0.2, 0.35, 0.45), duo_glow_wide);
    vec3 glow = clamp(duo_glow_at(uv, sizes) * duo_glow_amount, 0.0, 1.0);
    return 1.0 - (1.0 - clamp(c, 0.0, 1.0)) * (1.0 - glow);   // (light on light never burns out)
}

// Specks floating over the ground: pollen, dust, fireflies. Each layer is a height over the
// player's ground; a pixel's line of sight meets it in one cell of 1.5 tiles, and the cell has at
// most one speck, wandering inside it. Things nearer the camera hide it, as they would the speck.
vec3 duo_motes(DuoPixel p)
{
    const float CELL = 1.5;
    vec3 sight = p.world - duo_camera_pos, sum = vec3(0.0);
    for (int layer = 0; layer < 3; layer++)
    {
        float height = duo_camera_target.y + (0.4 + 0.7 * float(layer)) * DUO_TILE;
        float along = (height - duo_camera_pos.y) / min(sight.y, -0.001);   // (the camera looks down)
        if (!(along > 0.0 && along < 1.0)) continue;   // behind what this pixel shows
        vec2 cell = floor((duo_camera_pos + sight * along).xz / DUO_TILE / CELL);
        vec2 seed = cell + float(layer) * 37.0;
        float dice = duo_hash(seed + 0.5);
        if (dice > duo_motes_many) continue;
        float phase = duo_hash(seed + 7.5) * 6.2832, t = duo_motes_speed + phase;
        vec2 at = 0.5 + 0.32 * vec2(sin(t * 0.9 + phase), cos(t * 0.7 + phase * 1.7));
        vec3 mote = vec3((cell.x + at.x) * CELL * DUO_TILE, height, (cell.y + at.y) * CELL * DUO_TILE);
        vec3 on = duo_project(mote);
        vec2 off = (p.uv - on.xy) * vec2(duo_aspect, 1.0);
        float across = duo_motes_size * DUO_TILE * duo_unproject.y / (on.z * duo_depth_scale) * 0.5;
        float light = 1.0 - smoothstep(across * 0.3, across, length(off));
        float lit = mix(0.7 + 0.3 * sin(t * 1.3), pow(max(sin(t * 0.8 + phase), 0.0), 3.0), duo_motes_blink);
        sum += duo_motes_colour * light * lit;
    }
    return clamp(sum * duo_motes_amount, 0.0, 1.0);
}

// How much of a place's surroundings are water too, 0..1: 0 at its edge, 1 half a tile from it. What
// stands in front of the water beside it (a person, a pier's post) isn't an edge.
float duo_open_water(vec3 world)
{
    float open = 8.0;
    for (int i = 0; i < 8; i++)
    {
        float angle = float(i) * 0.7854;
        vec3 on = duo_project(world + vec3(cos(angle), 0.0, sin(angle)) * DUO_TILE * 0.5);
        if (any(lessThan(on.xy, vec2(0.0))) || any(greaterThan(on.xy, vec2(1.0)))) continue;
        bool in_front = duo_distance_of(duo_depth_at(on.xy)) < on.z - DUO_TILE * 0.5;
        if (duo_surface_at(on.xy) != DUO_SURFACE_WATER && !in_front) open -= 1.0;
    }
    return smoothstep(0.35, 1.0, open / 8.0);
}

// A net of light, 0..1: the lines between moving cells, `at` in cells. `t`: how far they have moved.
float duo_light_net(vec2 at, float t)
{
    vec2 cell = floor(at), in_cell = fract(at);
    float near = 9.0, next = 9.0;
    for (int i = 0; i < 9; i++)
    {
        vec2 to = vec2(float(i % 3), float(i / 3)) - 1.0;
        float a = duo_hash(cell + to) * 6.2832, b = duo_hash(cell + to + 31.7) * 6.2832;
        float far = length(to + 0.5 + 0.38 * vec2(sin(t + a), cos(t * 0.8 + b)) - in_cell);
        if (far < near) { next = near; near = far; }
        else next = min(next, far);
    }
    float line = 1.0 - smoothstep(0.0, 0.24, next - near);
    return line * line;
}

// The stars of light on water, 0..1: at most one in a cell of 1.5 tiles, four thin arms that open and
// close; each time it opens it is somewhere else in the cell.
float duo_glint(vec2 at, float t)
{
    const float CELL = 1.5;
    vec2 cell = floor(at / CELL);
    float phase = duo_hash(cell + 3.3), life = t * (0.16 + 0.1 * duo_hash(cell + 9.1)) + phase;
    float turn = floor(life);
    if (duo_hash(cell + turn * 0.37 + 0.5) > duo_water_many) return 0.0;
    float open = pow(max(sin(fract(life) * 3.1416 * 3.0 - 3.1416), 0.0), 2.0);   // (dark two thirds of the time)
    vec2 middle = (cell + 0.25 + 0.5 * vec2(duo_hash(cell + turn), duo_hash(cell + turn + 5.7))) * CELL;
    if (duo_water_texels > 0.0) middle = (floor(middle * duo_water_texels) + 0.5) / duo_water_texels;
    vec2 off = abs(at - middle);
    float reach = 0.26 * open;
    float arms = max(step(off.x, 0.032) * (1.0 - smoothstep(reach * 0.4, reach + 0.001, off.y)),
                     step(off.y, 0.032) * (1.0 - smoothstep(reach * 0.4, reach + 0.001, off.x)));
    return arms * open;
}

// Moving water: what the DS drew there, in a light that moves over it. By the water's place in the
// world, squared to the game's own texels; steep water (a fall) keeps the game's movement alone.
// The fog lies over it: it is fainter by as much of the pixel as is fog already.
vec3 duo_watered(vec3 c, DuoPixel p)
{
    if (p.surface != DUO_SURFACE_WATER || p.sky) return c;
    vec2 at = p.world.xz / DUO_TILE;
    if (duo_water_texels > 0.0) at = (floor(at * duo_water_texels) + 0.5) / duo_water_texels;
    float open = duo_open_water(vec3(at.x * DUO_TILE, p.world.y, at.y * DUO_TILE))
               * smoothstep(0.6, 0.85, duo_normal_at(p.uv, duo_depth_at(p.uv)).y) * (1.0 - p.fog);
    if (open <= 0.0) return c;

    vec2 drift = at - duo_water_flow;
    float swell = duo_noise(drift / vec2(3.4, 1.7) + vec2(0.0, duo_water_speed * 0.11)) * 0.6
                + duo_noise(drift / vec2(1.9, 1.1) - vec2(duo_water_speed * 0.13, 0.0)) * 0.4;
    // the net shows in drifting patches, brightest where the swell lifts it
    vec2 bent = drift + 0.6 * vec2(duo_noise(at * 0.9 + duo_water_speed * 0.2), duo_noise(at * 0.9 - duo_water_speed * 0.17 + 40.0))
              + 0.3 * vec2(duo_noise(at * 2.6 - duo_water_speed * 0.3 + 11.0), duo_noise(at * 2.6 + duo_water_speed * 0.26 + 70.0));
    float net = duo_light_net(bent / duo_water_size, duo_water_speed) * smoothstep(0.35, 0.75, swell);

    vec3 lit = c * mix(vec3(1.0), duo_water_tint, open) * (1.0 + duo_water_swell * open * (swell * 2.0 - 1.0));
    float light = max(net * duo_water_net, duo_glint(at, duo_water_speed) * duo_water_glints) * open;
    return 1.0 - (1.0 - clamp(lit, 0.0, 1.0)) * (1.0 - duo_water_light * light);
}

// the tests' picture: the noise alone, 16 by 12 cells of it, by numbers as large as the map's tiles
vec3 duo_noise_picture(DuoPixel p)
{
    return vec3(duo_noise(p.uv * vec2(16.0, 12.0) + floor(duo_camera_target.xz / DUO_TILE)));
}

vec3 duo_world(DuoPixel p)
{
    if (duo_grid > 0.5) return duo_tile_grid(p);
    if (duo_noise_alone > 0.5) return duo_noise_picture(p);
    if (duo_marks > 0.5) return p.surface == DUO_SURFACE_WATER ? vec3(1.0, 0.0, 1.0) : p.color;
    vec3 c = duo_sunned(duo_watered(p.color, p), p);
    c = duo_graded(c, p.uv);
    c = duo_glowing(duo_hazed(c, p), p.uv);
    if (duo_motes_amount > 0.0) c = 1.0 - (1.0 - c) * (1.0 - duo_motes(p));
    return c;
}
