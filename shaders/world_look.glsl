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

float duo_panes_at(vec2 uv);    // (below, with the rooms' light)
vec3 duo_shining_at(vec2 uv, vec3 c);

// What glows at a place of the picture (the pass blurs it): its bright parts, and warm ones of half
// that brightness (`warm`: a lamp, a lit window). Never people: the DS keeps them as bright at night.
vec3 duo_glow_source(vec2 uv)
{
    vec3 c = duo_scene_at(uv);
    float warm = smoothstep(0.25, 0.5, c.r - c.b) * smoothstep(0.35, 0.5, c.g / max(c.r, 0.01));
    float bright = duo_luma(c) * (1.0 + duo_glow_warm * warm);
    float glows = smoothstep(duo_glow_from - 0.08, duo_glow_from + 0.12, bright);
    vec3 glow = glows > 0.0 ? c * duo_glow_colour * glows * (1.0 + duo_glow_warm * warm) * (1.0 - duo_facing(uv)) : vec3(0.0);
    if (duo_room_shine > 0.0) glow += duo_shining_at(uv, c) * duo_room_shine;
    return duo_room_bloom > 0.0 ? glow + duo_room_colour * duo_room_bloom * duo_panes_at(uv) : glow;
}

// 0 in the black round a room or a cave, where there is no air to light, 1 out of it. By its colour: some of it is
// drawn (black floors past the walls, rock in the dark), and in some rooms it is a very dark blue or purple.
float duo_out_of_the_black(DuoPixel p) { return smoothstep(0.02, p.sky ? 0.12 : 0.06, duo_luma(p.color)); }

vec3 duo_glowing(vec3 c, DuoPixel p)
{
    float amount = duo_glow_amount * mix(duo_glow_black, 1.0, duo_out_of_the_black(p));
    if (amount <= 0.0) return c;
    vec3 sizes = mix(vec3(0.6, 0.3, 0.1), vec3(0.2, 0.35, 0.45), duo_glow_wide);
    vec3 glow = clamp(duo_glow_at(p.uv, sizes) * amount, 0.0, 1.0);
    return 1.0 - (1.0 - clamp(c, 0.0, 1.0)) * (1.0 - glow);   // (light on light never burns out)
}

// The light in a room (shaders/room_lights.json): daylight through its windows, up to 8 of them. Each is six
// vec4s (RoomLights::NumbersOf): `duo_light_way` of a place is the pane its light came in by, counted
// along the window and up it, and how far that light has fallen: 0 at the window, 1 where the last of it
// meets the floor. Worked out in the world, so all of it stays on its tiles as the camera moves.
vec3 duo_light_way(int light, vec3 world)
{
    vec4 at = vec4(world, 1.0);
    return vec3(dot(duo_lights[light * 6], at), dot(duo_lights[light * 6 + 1], at), dot(duo_lights[light * 6 + 2], at));
}

bool duo_is_opening(int light) { return duo_lights[light * 6 + 5].x > 0.5; }

// How much clear glass there is from the start of a row of panes to `at` (in panes): each has its
// frame round it, `glass` of its width is clear.
float duo_glass_to(float at, float panes, float glass)
{
    at = clamp(at, 0.0, panes);
    return floor(at) * glass + clamp(fract(at) - 0.5 + 0.5 * glass, 0.0, glass);
}

// The clear share between two places of a row; `soft` panes more at both ends (never 0: a light's edge is that wide).
float duo_glass_between(float a, float b, float soft, float panes, float glass)
{
    float from = min(a, b) - soft, to = max(a, b) + soft;
    return (duo_glass_to(to, panes, glass) - duo_glass_to(from, panes, glass)) / (to - from);
}

// How much of a window's light falls on a place, 0..1 (`way`: its duo_light_way); the edges softer the
// further it has come.
float duo_window_light(int light, vec3 way, vec3 world)
{
    vec4 window = duo_lights[light * 6 + 3];    // panes across and up, the clear share, its strength
    if (way.z <= 0.0 || way.z > 1.02 || any(lessThan(way.xy, vec2(-0.5))) || any(greaterThan(way.xy, window.xy + 0.5))) return 0.0;
    vec4 room = duo_lights[light * 6 + 4];
    if (any(lessThan(world.xz, room.xy - 1.0)) || any(greaterThan(world.xz, room.zw + 1.0))) return 0.0;
    float soft = mix(0.5, 3.0, way.z);          // units
    return duo_glass_between(way.x, way.x, soft * length(duo_lights[light * 6].xyz), window.x, window.z)
         * duo_glass_between(way.y, way.y, soft * length(duo_lights[light * 6 + 1].xyz), window.y, window.y > 1.0 ? window.z : 1.0);
}

// The panes themselves: 1 on a window's clear glass.
float duo_window_glass(int light, vec3 way)
{
    vec4 window = duo_lights[light * 6 + 3];
    if (abs(way.z) > 3.5 * length(duo_lights[light * 6 + 2].xyz)) return 0.0;     // (a pane lies up to 3 units deep in its wall)
    return duo_glass_between(way.x, way.x, 0.02, window.x, window.z) * duo_glass_between(way.y, way.y, 0.02, window.y, window.y > 1.0 ? window.z : 1.0);
}

// ... and the panes of all the windows at a place of the picture.
float duo_panes_at(vec2 uv)
{
    if (duo_light_count == 0) return 0.0;
    vec3 world = duo_world_at(uv, duo_depth_at(uv));
    float pane = 0.0;
    for (int i = 0; i < duo_light_count; i++) if (!duo_is_opening(i)) pane = max(pane, duo_window_glass(i, duo_light_way(i, world)) * min(duo_lights[i * 6 + 3].w, 1.0));
    return pane;
}

// How much lit air a pixel looks through in a window's beam, in tiles: from the camera to what the
// pixel shows. The beam is the window pushed along its light, so its three pairs of sides cut the line of
// sight exactly; what stands in front of it hides it, what stands in it hides the part behind.
float duo_window_air(int light, vec3 world)
{
    vec3 from = duo_light_way(light, duo_camera_pos), sight = duo_light_way(light, world) - from;
    vec4 window = duo_lights[light * 6 + 3];
    sight = mix(sight, vec3(1e-5), lessThan(abs(sight), vec3(1e-5)));
    vec3 a = -from / sight, b = (vec3(window.xy, 1.0) - from) / sight;
    vec3 near = min(a, b), far = max(a, b);
    float enter = max(max(near.x, near.y), max(near.z, 0.0)), leave = min(min(far.x, far.y), min(far.z, 1.0));
    // ... and only between the room's walls (the near one, which the game leaves out, would stop it)
    vec4 room = duo_lights[light * 6 + 4];
    vec2 across = world.xz - duo_camera_pos.xz;
    across = mix(across, vec2(1e-5), lessThan(abs(across), vec2(1e-5)));
    vec2 west = (room.xy - duo_camera_pos.xz) / across, east = (room.zw - duo_camera_pos.xz) / across;
    enter = max(enter, max(min(west.x, east.x), min(west.y, east.y)));
    leave = min(leave, min(max(west.x, east.x), max(west.y, east.y)));
    if (leave <= enter) return 0.0;
    vec3 first = from + sight * enter, last = from + sight * leave, middle = (first + last) * 0.5;
    float pane = 1.0 / length(duo_lights[light * 6].xyz);    // units across
    // a few wide shafts, not one a pane: each brightest in its middle and nothing at its edges
    float shafts = max(floor(window.x * pane / (duo_room_shaft * DUO_TILE) + 0.5), 1.0) / window.x;
    float from_x = min(first.x, last.x) * shafts, to_x = max(first.x, last.x) * shafts + 0.01;
    float clear = 0.5 - (sin(to_x * 6.2832) - sin(from_x * 6.2832)) / (12.5664 * (to_x - from_x));
    // threads along the way, brighter and darker, some 7 units across, drifting slowly
    float thread = duo_noise(vec2(middle.x * pane / 7.0 + float(light) * 13.0, middle.y * 1.5 + duo_room_drift));
    float streak = 1.0 + duo_room_streaks * (thread * 2.0 - 1.0);
    return (leave - enter) * length(world - duo_camera_pos) / DUO_TILE * clear * streak * 2.0 * (1.0 - smoothstep(0.15, 0.95, middle.z)) * window.w;    // (gone before the floor)
}

// The daylight in the room itself, 0..1: round where a window's light falls, less and less away from it.
float duo_room_spread(int light, vec3 way, vec3 world)
{
    vec4 window = duo_lights[light * 6 + 3], room = duo_lights[light * 6 + 4];
    vec2 past = max(max(-way.xy, way.xy - window.xy), 0.0) / vec2(length(duo_lights[light * 6].xyz), length(duo_lights[light * 6 + 1].xyz));
    vec2 out_of = max(max(room.xy - world.xz, world.xz - room.zw), 0.0);    // (over the doorstep it fades, a hard edge would show)
    return exp(-(dot(past, past) + dot(out_of, out_of)) / (duo_room_reach * duo_room_reach * DUO_TILE * DUO_TILE)) * min(window.w, 1.0);
}

// The daylight that comes in by an open way out, 1 in the middle of the door: how much of the sky a place sees through it.
// The sky shines from everywhere, so nothing of it has an edge: strongest at the door, wider than that further in, and
// less and less. (What an upright rectangle sheds on the ground before it; `slant`, the hour's, draws it out.)
// `least`: no more than there is so many units from the door.
float duo_sky_through(int light, vec3 world, float least)
{
    vec4 across = duo_lights[light * 6], up = duo_lights[light * 6 + 1], in_ = duo_lights[light * 6 + 2], door = duo_lights[light * 6 + 3];
    vec3 into = normalize(in_.xyz), along = abs(vec3(into.z, 0.0, into.x));
    float wide = door.x / dot(across.xyz, along), high = door.y / up.y;
    float deep = dot(in_, vec4(world, 1.0)) / length(in_.xyz);
    // (duo_lights lean with the light's way: that taken out again)
    float side = (dot(across, vec4(world, 1.0)) - dot(across.xyz, into) * deep) / dot(across.xyz, along) - wide * 0.5;
    deep = max(deep, least) / max(duo_room_slant, 0.2);
    float over = length(vec2(deep, high));
    vec2 ends = vec2(wide * 0.5 + side, wide * 0.5 - side);
    vec2 seen = atan(ends / deep) - deep / over * atan(ends / over);
    return clamp((seen.x + seen.y) / 3.1416, 0.0, 1.0);
}

// The light on what a pixel shows: brighter where it falls, in its own colour (a floor never burns out), and the
// panes shining. `shadow`: how much of a person's lies there; it keeps back a part of the light, so that it is a shape in it.
vec3 duo_room_lit(vec3 c, DuoPixel p, float shadow)
{
    // (people by a door take the light of four tiles further in: dark hair would turn nearly white there)
    float least = p.surface == DUO_SURFACE_STANDING ? 4.0 * DUO_TILE : 0.5;
    float light = 0.0, pane = 0.0, spread = 0.0, sky = 0.0;    // (where two windows' light meets, the brighter: no stripe)
    for (int i = 0; i < duo_light_count; i++)
    {
        if (duo_is_opening(i)) { sky += duo_sky_through(i, p.world, least) * duo_lights[i * 6 + 3].w; continue; }
        vec3 way = duo_light_way(i, p.world);
        float falls = duo_window_light(i, way, p.world);
        light = max(light, falls * duo_lights[i * 6 + 3].w);
        spread = max(spread, duo_room_spread(i, way, p.world));
        pane = max(pane, duo_window_glass(i, way) * min(duo_lights[i * 6 + 3].w, 1.0));
    }
    c = clamp(c, 0.0, 1.0);
    vec3 lit = c * (1.0 + duo_room_colour * (light * (1.0 - duo_room_holds * shadow) * duo_room_pool + spread * duo_room_spill));
    c = lit / max(max(lit.r, max(lit.g, lit.b)), 1.0);     // (as bright as it can be in its own colour)
    // The sky's: what is bright already gains less than what is dark, so a floor keeps its tiles; half of it in the
    // place's own colour, half a little paler, as things are in daylight, and a touch of the hour's own.
    float more = sky * (1.0 - duo_room_holds * shadow) * duo_room_pool * 8.0;
    vec3 own = c / (1.0 + max(c.r, max(c.g, c.b)) * more), pale = c / (1.0 + c * more);
    c = mix(own, pale, 0.45) * (1.0 + more) * mix(vec3(1.0), duo_room_colour, 0.8 * more / (1.0 + more));
    return mix(c, duo_room_colour, pane * duo_room_glass);
}

// The lamps and screens of a room (shaders/room_lights.json), up to 16, each four vec4s (RoomLights::NumbersOf): where it
// is, its reach; its colour, how bright it is at this hour (0..1); where the game draws a lamp and its radius, or the way a
// screen faces (east, south) and half its size; then a lamp: 0, 0, the height of the floor under it; a screen: 1, its fill.
bool duo_is_screen(int lamp) { return duo_lamps[lamp * 4 + 3].x > 0.5; }

// A board of running letters: a screen that has no fill.
bool duo_is_board(int lamp) { return duo_is_screen(lamp) && duo_lamps[lamp * 4 + 3].y <= 0.0; }
// How far a colour on it is a lit letter's: bright, and orange or yellow.
float duo_on_letter(vec3 c) { return smoothstep(0.3, 0.6, max(c.r, c.g)) * smoothstep(0.2, 0.4, c.r - c.b); }
const float LETTERS_GLOW = 0.8;     // how strongly its letters glow, on it and just round it

// Their light on a place. A lamp's is a cone from where it hangs to the floor, so on a wall beside it its edge is a bow
// (`stands`: a person is lit all over as their feet are); a screen lights what is in front
// of it, and more in its own colour than a lamp. `drawn`: the place's own colours.
vec3 duo_lamp_light(vec3 world, vec3 drawn, bool stands)
{
    vec3 sum = vec3(0.0), pale = mix(drawn, vec3(duo_luma(drawn)), 0.6);
    for (int i = 0; i < duo_lamp_count; i++)
    {
        vec4 at = duo_lamps[i * 4], shape = duo_lamps[i * 4 + 2], more = duo_lamps[i * 4 + 3];
        vec3 from = world - at.xyz;
        if (duo_is_screen(i))
        {
            float ahead = dot(from.xz, shape.xy), far = length(from) / at.w;
            if (ahead < -1.0 || far >= 1.0) continue;
            sum += pale * duo_lamps[i * 4 + 1].rgb * duo_room_screens * (1.0 - far * far) * (1.0 - far * far) * mix(0.35, 1.0, clamp(ahead / max(length(from), 1.0), 0.0, 1.0));
            continue;
        }
        float down = stands ? 1.0 : clamp(-from.y / max(at.y - more.z, 1.0), 0.0, 1.0);       // (0 at the lamp, 1 on the floor)
        float across = length(from.xz) / (at.w * down + 1.0);
        if (across >= 1.0) continue;
        sum += drawn * duo_lamps[i * 4 + 1].rgb * duo_room_lamps * (1.0 - across * across) * (1.0 - across * across);
    }
    return sum;
}

// How far a place is on the light a lamp or screen shows itself: its glass, its picture, 0..1.
float duo_shines(int lamp, vec3 world)
{
    vec4 at = duo_lamps[lamp * 4], shape = duo_lamps[lamp * 4 + 2];
    if (!duo_is_screen(lamp)) return shape.w <= 0.0 ? 0.0 : 1.0 - smoothstep(shape.w * 0.4, shape.w, length(world - shape.xyz));
    vec3 from = world - at.xyz;
    float ahead = dot(from.xz, shape.xy);      // (writing may be drawn a little before its board)
    bool on = ahead > -3.0 && ahead < 8.0 && abs(dot(from.xz, vec2(-shape.y, shape.x))) < shape.z && abs(from.y) < shape.w;
    return on ? 1.0 : 0.0;
}

// The colour it shows there: a lamp's own; a screen's what the game draws on it, its dark parts darker, or its own by its fill.
vec3 duo_shown(int lamp, vec3 drawn)
{
    vec4 light = duo_lamps[lamp * 4 + 1];
    vec3 own = light.rgb / max(max(light.r, max(light.g, light.b)), 0.001);
    vec3 picture = drawn * mix(0.5, 1.15, smoothstep(0.2, 0.5, max(drawn.r, max(drawn.g, drawn.b))));
    return duo_is_screen(lamp) ? mix(picture, own, duo_lamps[lamp * 4 + 3].y) : max(drawn, own);
}

// ... for the glow, at a place of the picture.
vec3 duo_shining_at(vec2 uv, vec3 c)
{
    vec3 sum = vec3(0.0);
    if (duo_lamp_count == 0) return sum;
    vec3 world = duo_world_at(uv, duo_depth_at(uv));
    for (int i = 0; i < duo_lamp_count; i++)
    {
        vec3 shown = duo_shown(i, c) * duo_luma(duo_shown(i, c));
        // (of a board only its letters, in the colour they have; orange ones more, or they'd look dimmer than the yellow)
        if (duo_is_board(i)) shown = c * mix(1.5, 1.0, smoothstep(0.58, 0.8, c.g / max(c.r, 0.01))) * duo_on_letter(c);
        sum += shown * duo_shines(i, world) * duo_lamps[i * 4 + 1].w;
    }
    return sum;
}

// A room under its lamps: their light brings back what the night took from `c` (`drawn`: as the game has it).
vec3 duo_under_lamps(vec3 c, vec3 drawn, DuoPixel p, float shadow)
{
    if (duo_lamp_count == 0) return c;
    bool stands = p.surface == DUO_SURFACE_STANDING;
    if (stands) c = mix(c, drawn, duo_room_people);
    vec3 lit = c + duo_lamp_light(p.world, drawn, stands) * (1.0 - duo_room_holds * shadow);
    return lit / max(max(lit.r, max(lit.g, lit.b)), 1.0);
}

// The lamps' glass and the screens' pictures themselves, bright whatever the room.
vec3 duo_shining(vec3 c, DuoPixel p)
{
    if (p.surface == DUO_SURFACE_STANDING) return c;
    for (int i = 0; i < duo_lamp_count; i++) c = mix(c, duo_shown(i, p.color), 0.8 * duo_shines(i, p.world) * duo_lamps[i * 4 + 1].w);
    for (int i = 0; i < duo_lamp_count; i++)
    {
        if (!duo_is_board(i)) continue;
        vec4 shape = duo_lamps[i * 4 + 2];
        vec3 from = p.world - duo_lamps[i * 4].xyz;
        float past = max(abs(dot(from.xz, vec2(-shape.y, shape.x))) - shape.z, abs(from.y) - shape.w);
        float near = (1.0 - smoothstep(0.0, 14.0, past)) * (1.0 - smoothstep(8.0, 16.0, abs(dot(from.xz, shape.xy))));
        // (hardly on the letters themselves: they keep their colour and their edges)
        if (near > 0.0) c = 1.0 - (1.0 - clamp(c, 0.0, 1.0)) * (1.0 - clamp(duo_glow_at(p.uv, vec3(0.5, 0.4, 0.1)) * LETTERS_GLOW * near * (1.0 - 0.8 * duo_on_letter(p.color)) * duo_lamps[i * 4 + 1].w, 0.0, 1.0));
    }
    return c;
}

// Whether a bright star's rays all fit in the pane it is seen through, 1 = all four, 0 = one would be cut off (at a
// pane's edge a star shines without them). `star`: its place, `on`: that in the picture; `reach`: how long the rays
// are, in the game's pixels; `deep`: how deep in its wall the glass lies (duo_light_way's z).
float duo_rays_fit(int light, float deep, vec3 star, vec3 on, vec3 along, float reach)
{
    vec4 window = duo_lights[light * 6 + 3];
    // how the picture moves with a step along the wall and one up, turned round: the step that moves it by a pixel
    vec2 pixels = vec2(duo_aspect, 1.0) * 192.0;
    vec2 a = (duo_project(star + along).xy - on.xy) * pixels, b = (duo_project(star + vec3(0.0, 1.0, 0.0)).xy - on.xy) * pixels;
    mat2 steps = mat2(b.y, -a.y, -b.x, a.x) / (a.x * b.y - a.y * b.x);
    vec3 from = duo_light_way(light, duo_camera_pos);
    float fit = 1.0;
    for (int i = 0; i < 4; i++)
    {
        vec2 ray = steps * ((i < 2 ? vec2(1.0, 0.0) : vec2(0.0, 1.0)) * (i % 2 == 0 ? reach : -reach));
        vec3 to = duo_light_way(light, star + along * ray.x + vec3(0.0, ray.y, 0.0));
        vec2 at = mix(from, to, (deep - from.z) / (to.z - from.z)).xy;     // (where the ray's end is seen through the glass)
        float side = 0.5 * window.z - abs(fract(at.x) - 0.5);
        float top = window.y > 1.0 ? 0.5 * window.z - abs(fract(at.y) - 0.5) : min(at.y, 1.0 - at.y);
        fit = min(fit, smoothstep(0.0, 0.05, min(side, top)));
    }
    return fit;
}

// The stars on a sheet behind a wall: points of light a pixel of the game wide however far or steeply one looks at them,
// each at its own place on the sheet, at most one in a cell of `size` units. How bright: from `faint` (most of them) to
// `bright`; those over a half have four short rays. Each comes and goes at its own pace, never quite out. `at`: the
// pixel's place on the sheet, seen through the window `light`, its glass `deep` in the wall (an opening: below -99);
// `along`: the wall's way, `into` across it; `many`: of the cells, how many have one.
vec3 duo_stars(int light, float deep, vec3 at, vec3 along, vec3 into, vec2 uv, float size, float many, float faint, float bright, float wide)
{
    vec2 cell = floor(vec2(dot(at, along), at.y) / size);
    vec3 sum = vec3(0.0);
    float edge = duo_resolution.y / 192.0;      // (the picture's pixels in one of the game's)
    for (int i = 0; i < 9; i++)
    {
        vec2 here = cell + vec2(float(i % 3), float(i / 3)) - 1.0;
        // (thick in places and thin in others, as the real ones)
        if (duo_hash(here + size) > many * (0.4 + 1.2 * duo_noise(here * 0.23 + size))) continue;
        float dice = duo_hash(here + 5.5), pace = duo_hash(here + 21.7), tint = duo_hash(here + 13.9);
        vec2 middle = (here + 0.1 + 0.8 * vec2(duo_hash(here + 3.1), duo_hash(here + 8.7))) * size;
        vec3 star = into * dot(at, into) + along * middle.x + vec3(0.0, middle.y, 0.0), on = duo_project(star);
        vec2 off = abs(uv - on.xy) * vec2(duo_aspect, 1.0) * 192.0;     // (in the game's pixels)
        float shine = mix(faint, bright, dice * dice * dice), strong = smoothstep(0.6, 0.85, shine);
        float t = duo_sky_twinkle * mix(0.9, 2.2, pace) + pace * 57.0;
        float dim = 0.5 + 0.3 * sin(t) + 0.2 * sin(t * 0.61 + dice * 40.0);
        float spark = strong * pow(max(sin(t * 0.37 + dice * 17.0), 0.0), 24.0);
        shine *= 1.0 - mix(0.3, 0.6, strong) * dim;
        float point = clamp((wide - max(off.x, off.y)) * edge + 0.5, 0.0, 1.0);
        float reach = mix(1.9, 3.6, spark), thin = min(off.x, off.y), far = max(off.x, off.y);
        float rays = clamp((0.4 - thin) * edge + 0.5, 0.0, 1.0) * max(1.0 - far / reach, 0.0) * strong * mix(0.6, 1.0, spark);
        if (rays > 0.0 && deep > -99.0) rays *= duo_rays_fit(light, deep, star, on, along, reach);
        vec3 colour = tint < 0.5 ? vec3(1.0) : tint < 0.92 ? vec3(0.74, 0.85, 1.0) : vec3(1.0, 0.85, 0.66);
        sum += colour * min(max(point, rays) * shine + point * spark, 1.0);
    }
    return sum;
}

// The sky a pixel sees through a window or an opening: its colours by height (in a window by the pane's too), and stars a
// little way behind the wall, so they stay where they are and shift against the frame when the camera moves.
vec3 duo_sky_at(int light, float pane, DuoPixel p)
{
    const float BEHIND = 24.0;
    vec3 into = normalize(duo_lights[light * 6 + 2].xyz), sight = normalize(p.world - duo_camera_pos);
    vec3 at = p.world + sight * BEHIND / max(-dot(sight, into), 0.2), along = vec3(-into.z, 0.0, into.x);
    float high = smoothstep(-20.0, 75.0, p.world.y);
    vec3 c = mix(duo_sky_low, duo_sky_high, pane < 0.0 ? high : mix(high, clamp(pane, 0.0, 1.0), 0.7));
    if (duo_sky_stars <= 0.0) return c;
    float deep = pane < 0.0 ? -100.0 : duo_light_way(light, p.world).z;
    vec3 stars = duo_stars(light, deep, at, along, into, p.uv, 3.7, 0.4, 0.16, 0.45, 0.3)
        + duo_stars(light, deep, at, along, into, p.uv, 9.0, 0.4, 0.4, 0.75, 0.42)
        + duo_stars(light, deep, at, along, into, p.uv, 19.0, 0.6, 0.85, 1.1, 0.5);
    return 1.0 - (1.0 - c) * (1.0 - clamp(stars * duo_sky_stars, 0.0, 1.0));
}

// What lies behind an open way out (Outlook.h of melonDS): the place its door leads to in the light of the hour, paler with
// the distance; `sky` where there is none. From where the line of sight goes through the opening.
// `far`: how far from the camera that is (as p.distance).
vec3 duo_place_behind(int light, float behind, DuoPixel p, vec3 sky, out float far)
{
    far = 1e6;
    vec4 kind = duo_lights[light * 6 + 5];
    if (kind.z < 0.5) return sky;
    vec3 sight = p.world - duo_camera_pos;
    float before = duo_light_way(light, duo_camera_pos).z / length(duo_lights[light * 6 + 2].xyz);
    vec2 lamps;
    vec4 place = duo_view_outside(int(kind.z - 0.5), duo_camera_pos + sight * clamp(before / (before + behind), 0.0, 1.0), normalize(sight), lamps);
    if (place.a < 0.0) place = vec4(0.42, 0.45, 0.45, 8.0 * DUO_TILE);    // (a hole in the map, where the game never looks)
    far = p.distance * (clamp(before / (before + behind), 0.0, 1.0) + place.a / length(sight));
    vec3 c = place.rgb * duo_outside_light;
    c = mix(c, duo_sky_low, duo_outside_haze * min(place.a / (8.0 * DUO_TILE), 1.0));
    // its lamps, in their own colour: the hour's tint isn't on them, nor on what they light
    c += (place.rgb * vec3(1.05, 0.72, 0.36) + vec3(0.06, 0.035, 0.01)) * lamps.y * duo_outside_lamps;
    c = mix(c, vec3(1.0, 0.88, 0.6) * (0.7 + 0.3 * place.rgb), lamps.x * min(duo_outside_lamps * 1.6, 1.0));
    return mix(sky, c / max(max(c.r, max(c.g, c.b)), 1.0), kind.w);
}

// The windows and the open ways out with the sky in them: the clear glass of a window; behind an opening the place there
// instead of all the game draws from its `beyond` on (not the black round the room), and what is nearer (the doorstep)
// in the sky's light.
// `far`: how far away what one sees out there is (< 0: the pixel doesn't look out).
vec3 duo_outside(vec3 c, DuoPixel p, out float far)
{
    far = -1.0;
    // (whoever steps out through one is still in the room: their head leans over the doorstep first)
    if (duo_sky_there <= 0.0 || p.surface == DUO_SURFACE_STANDING) return c;
    for (int i = 0; i < duo_light_count; i++)
    {
        vec3 way = duo_light_way(i, p.world);
        vec4 kind = duo_lights[i * 6 + 5];
        if (kind.x < 0.5)
        {
            float glass = duo_window_glass(i, way);
            if (glass > 0.0) c = mix(c, duo_sky_at(i, way.y / duo_lights[i * 6 + 3].y, p), glass * duo_sky_there);
            continue;
        }
        float behind = -way.z / length(duo_lights[i * 6 + 2].xyz);
        if (behind > kind.y)
        {
            float there = duo_sky_there * duo_out_of_the_black(p), at;
            vec3 place = duo_place_behind(i, behind, p, duo_sky_at(i, -1.0, p), at);
            far = there > 0.5 ? at : -1.0;
            return mix(c, place, there);
        }
        if (behind > 0.0) far = p.distance;
        if (behind > 0.0) c = mix(c, p.color * mix(mix(duo_sky_low, duo_sky_high, 0.3), min(duo_outside_light, 1.0), kind.w), duo_sky_there * smoothstep(0.0, max(kind.y * 0.4, 1.0), behind));
    }
    return c;
}

// How much lit air a pixel looks through in all the beams, in tiles.
float duo_room_air(DuoPixel p)
{
    float air = 0.0;
    for (int i = 0; i < duo_light_count; i++) if (!duo_is_opening(i)) air += duo_window_air(i, p.world);
    return air;
}

// ... and how much of a beam's light that shows, 0..1.
float duo_room_beams(DuoPixel p, float air)
{
    return duo_room_beam * (1.0 - exp(-0.9 * air)) * (p.surface == DUO_SURFACE_STANDING ? 0.35 : 1.0);    // (people keep their colours in it)
}

// How much of the windows' light passes through a place in the air, 0..1.
float duo_room_light_at(vec3 world)
{
    float light = 0.0;
    for (int i = 0; i < duo_light_count; i++) light += duo_window_light(i, duo_light_way(i, world), world);
    return min(light, 1.0);
}

// the tests' picture: where the room's lights are and where they fall, by the numbers alone: the clear
// glass yellow, what the light through it falls on blue-green; people's shadows red, the darker the more
vec3 duo_lights_picture(DuoPixel p)
{
    vec3 c = p.color * 0.4;
    if (p.sky) return c;
    for (int i = 0; i < duo_light_count; i++)
    {
        vec3 way = duo_light_way(i, p.world);
        if (duo_window_glass(i, way) > 0.5) return vec3(1.0, 1.0, 0.0);
        if (duo_window_light(i, way, p.world) > 0.5) c = vec3(0.0, 1.0, 1.0);
    }
    if (p.surface != DUO_SURFACE_STANDING) c.r = mix(c.r, 1.0, min(duo_people_shadow(p.world), 1.0));
    return c;
}

// Specks floating over the ground: pollen, dust, fireflies. Each layer is a height over the
// player's ground; a pixel's line of sight meets it in one cell of 1.5 tiles, and the cell has at
// most one speck, wandering inside it. Things nearer the camera hide it, as they would the speck.
// In a room the light through a window shows more of them (`room.dust`). None in the black
// round a room or a cave. `lit`: the pixel looks through some of that light.
vec3 duo_motes(DuoPixel p, bool lit)
{
    const float CELL = 1.5;
    vec3 sight = p.world - duo_camera_pos, sum = vec3(0.0);
    float air = duo_out_of_the_black(p);
    if (air <= 0.0 || (duo_motes_amount <= 0.0 && !lit)) return sum;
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
        if (light <= 0.0) continue;
        float shine = mix(0.7 + 0.3 * sin(t * 1.3), pow(max(sin(t * 0.8 + phase), 0.0), 3.0), duo_motes_blink);
        sum += duo_motes_colour * light * shine * duo_motes_amount;
        if (lit) sum += duo_room_colour * light * shine * duo_room_dust * duo_room_light_at(mote);
    }
    return clamp(sum * air, 0.0, 1.0);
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

// the tests' picture: the grid goes on through an open way out, over the place behind it
vec3 duo_grid_picture(DuoPixel p)
{
    for (int i = 0; i < duo_light_count; i++)
    {
        vec4 kind = duo_lights[i * 6 + 5];
        float deep = length(duo_lights[i * 6 + 2].xyz), behind = -duo_light_way(i, p.world).z / deep, before = duo_light_way(i, duo_camera_pos).z / deep;
        if (kind.z < 0.5 || behind <= kind.y || duo_out_of_the_black(p) < 0.5) continue;
        vec3 sight = p.world - duo_camera_pos, from = duo_camera_pos + sight * clamp(before / (before + behind), 0.0, 1.0);
        vec2 lamps;
        vec4 place = duo_view_outside(int(kind.z - 0.5), from, normalize(sight), lamps);
        p.color = place.rgb;
        p.world = from + normalize(sight) * place.a;
    }
    return duo_tile_grid(p);
}

// the tests' picture: the noise alone, 16 by 12 cells of it, by numbers as large as the map's tiles
vec3 duo_noise_picture(DuoPixel p)
{
    return vec3(duo_noise(p.uv * vec2(16.0, 12.0) + floor(duo_camera_target.xz / DUO_TILE)));
}

// The three numbers of a colour that came in one, 6 bits each.
vec3 duo_unpacked(float colour) { return mod(floor(colour / vec3(1.0, 64.0, 4096.0)), 64.0) / 63.0; }

// Whether something in the air at that distance is in sight: what stands nearer the camera hides it; outside it is seen
// only where one looks out (`far`: duo_outside's), in front of what is further off there.
bool duo_in_sight(bool outside, float distance, DuoPixel p, float far)
{
    return far < 0.0 ? !outside && p.distance >= distance - 3.0 : far >= distance - 3.0;
}

// The wind through a gate (melonDS's Drift.h says where it is): a few short pale strokes, one or two of the DS's own
// pixels wide, nearly straight, in two flat tones (fainter towards the end). One sees through them, and more so before
// people.
vec3 duo_with_wind(vec3 c, DuoPixel p, float far)
{
    const float ROWS = 192.0, FRONT = 0.6;      // (the DS's rows; so much of a line, from its head, is its clear part)
    vec2 shape = vec2(duo_aspect, 1.0), at = (floor(p.uv * shape * ROWS) + 0.5) / ROWS;
    for (int i = 0; i < duo_line_count; i++)
    {
        vec4 head = duo_lines[i * 4], tail = duo_lines[i * 4 + 1], wave = duo_lines[i * 4 + 2], how = duo_lines[i * 4 + 3];
        vec2 from = head.xy * shape, back = tail.xy * shape - from, off = at - from;
        float reach = max(length(back), 0.001);
        back /= reach;
        vec2 aside = vec2(-back.y, back.x);
        float along = dot(off, back) / reach, beside = dot(off, aside), waves = dot(wave.xy, aside);
        if (along < 0.0 || along > 1.0) continue;
        // (how much of its length that is in the room, not on the picture)
        float t = along * head.z / mix(tail.z, head.z, along), wide = how.y > 1.5 && along < FRONT ? 2.0 : 1.0;
        if (abs(beside - waves * sin(wave.z + wave.w * t)) > 0.5 * wide / ROWS) continue;
        bool seen = how.x > 1.5, past = t < how.w;
        if (past && !seen) continue;
        if (!duo_in_sight(t > how.z || (past && seen), 1.0 / mix(1.0 / head.z, 1.0 / tail.z, along), p, far)) continue;
        float clear = (along < FRONT ? 0.75 : 0.45) * (far < 0.0 && p.surface == DUO_SURFACE_STANDING ? 0.4 : 1.0);
        c = mix(c, duo_unpacked(tail.w), (seen ? how.x - 2.0 : how.x) * clear);
    }
    return c;
}

const int LEAF = 0, PETAL = 1, SAND = 2, SNOW = 3;      // (WorldLook::Piece's kinds; then dust)

// What the wind carries: leaves, petals, grains of sand, flakes of snow or dust, in squares as large as the game's own on
// its people, so they look like its.
vec3 duo_with_pieces(vec3 c, DuoPixel p, float far)
{
    const float PIECES_CLEAR = 0.8;     // (one sees a little of the room through them)
    vec2 shape = vec2(duo_aspect, 1.0);
    for (int i = 0; i < duo_piece_count; i++)
    {
        vec4 at = duo_pieces[i * 2], how = duo_pieces[i * 2 + 1];
        int kind = int(how.z + 0.5);
        bool outside = how.y > 1.5;
        if (outside) how.y -= 2.0;
        if (!duo_in_sight(outside, at.z, p, far)) continue;
        vec2 off = (p.uv - at.xy) * shape / at.w;
        if (max(abs(off.x), abs(off.y)) > (kind == SNOW ? 23.0 : 13.5)) continue;
        vec3 colour = duo_unpacked(how.x);
        if (kind == SAND)
        {
            // sand: a handful of grains that turn round each other, light and dark ones
            for (int k = 0; k < 6; k++)
            {
                float a = how.w * 0.6 + float(k) * 2.4, r = 1.0 + 1.3 * float(k), large = k % 3 == 1 ? 1.0 : 0.0;
                vec2 grain = floor(off + 0.5) - floor(vec2(cos(a) * r, sin(a) * r * 0.6) + 0.5);
                if (min(grain.x, grain.y) >= 0.0 && max(grain.x, grain.y) <= large)
                    c = mix(c, colour * (k % 3 == 0 ? vec3(1.12) : vec3(0.75, 0.65, 0.57)), how.y * PIECES_CLEAR);
            }
            continue;
        }
        if (kind == SNOW)
        {
            // snow: a loose handful of flakes of one pixel or two, as the game's own outdoors; the more it snows, the more
            // and the larger (`how.w`: how large, 1 to 3, and after the point which handful it is)
            float large = floor(how.w);
            for (int k = 0; k < 2 + int(large); k++)
            {
                vec2 seed = vec2(float(k) * 3.1, fract(how.w) * 97.0);
                float wide = float(k % 3) < large - 1.5 ? 2.0 : 1.0, sways = at.y * 25.0 + float(k) * 2.0;
                vec2 middle = k == 0 ? vec2(0.0) : (vec2(duo_hash(seed), duo_hash(seed + 7.3)) - 0.5) * 34.0 + 2.0 * vec2(sin(sways), cos(sways));
                vec2 flake = floor(off - floor(middle) + 0.5 * wide);
                if (min(flake.x, flake.y) < 0.0 || flake.x >= wide || flake.y >= wide) continue;
                c = mix(c, colour, how.y * PIECES_CLEAR);
            }
            continue;
        }
        float turn = floor(how.w / 0.3927 + 0.5) * 0.3927;      // (in sixteenths: a drawn leaf has only so many pictures)
        vec2 square = floor(off + 0.5), lies = vec2(cos(turn), sin(turn));
        vec2 on = vec2(dot(square, lies), dot(square, vec2(-lies.y, lies.x)));
        float half_ = kind == LEAF ? 3.5 : kind == PETAL ? 2.0 : 0.4;
        float slim = kind <= PETAL ? half_ * mix(0.4, 0.6, abs(cos(how.w * 1.7))) : half_;     // (it turns over as it flies)
        if (abs(on.x) / half_ + abs(on.y) / slim > 1.0) continue;
        c = mix(c, colour * (on.y > 0.4 ? 0.86 : 1.0), how.y * PIECES_CLEAR);
    }
    return c;
}

vec3 duo_world(DuoPixel p)
{
    if (duo_grid > 0.5) return duo_grid_picture(p);
    if (duo_noise_alone > 0.5) return duo_noise_picture(p);
    if (duo_marks > 0.5) return p.surface == DUO_SURFACE_WATER ? vec3(1.0, 0.0, 1.0) : p.color;
    if (duo_lights_alone > 0.5) return duo_lights_picture(p);
    bool room = duo_light_count + duo_lamp_count > 0 && !p.sky;
    vec3 c = duo_sunned(duo_watered(p.color, p), p);
    c = duo_graded(c, p.uv);
    // (nobody has a shadow on them: a flat picture would shade itself in blotches)
    float shadow = duo_room_shadow > 0.0 && p.surface != DUO_SURFACE_STANDING ? duo_people_shadow(p.world) : 0.0;
    if (room) c = duo_under_lamps(duo_room_lit(c, p, shadow), p.color, p, shadow);
    c *= 1.0 - duo_room_shadow * shadow;
    c = duo_glowing(duo_hazed(c, p), p);
    float air = room ? duo_room_air(p) : 0.0;
    if (air > 0.0) c = 1.0 - (1.0 - clamp(c, 0.0, 1.0)) * (1.0 - duo_room_colour * duo_room_beams(p, air));
    float far = -1.0;
    if (room) c = duo_outside(duo_shining(c, p), p, far);
    if (duo_motes_amount > 0.0 || air > 0.0) c = 1.0 - (1.0 - c) * (1.0 - duo_motes(p, air > 0.0));
    if (duo_line_count > 0) c = duo_with_wind(clamp(c, 0.0, 1.0), p, far);
    if (duo_piece_count > 0) c = duo_with_pieces(clamp(c, 0.0, 1.0), p, far);
    return c;
}
