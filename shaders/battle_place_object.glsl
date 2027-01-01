// A battle place's surfaces in the hour's light (docs/BATTLE_PLACES.md; the engine's battle_place.rs).
// Drawn by the engine, in battle units. duo_effect: which surface (battle_place.rs `Surface`).
//
// The light is worked out in linear colours and turned back at the end, so a warm sun and a blue sky
// mix as light does and the shade keeps its colour instead of going grey.

const int LAND = 0, FLOOR = 1, FURNITURE = 2, MOUNTAINS = 3, LAMP_POST = 4, LAMP_GLASS = 5, DECAL = 6, SKY_BOX = 7, TREE = 8, WATCHER = 9, CLOUD = 10,
          FALLING = 11, RAIN = 12, RINGS = 13, GLOW = 14, PUDDLE = 15;

#ifdef DUO_STAGE_VERTEX
// The place's one wind: gusts that come over the place from the left.
float wind_at(vec3 p) {
    float t = duo_time - p.x * 0.045 + 3.0;
    return 3.2 + 2.1 * sin(1.1 * t) + 1.1 * sin(2.3 * t + 1.0);
}

// How far that wind has blown by now what it takes along at p.
float blown_at(vec3 p) {
    float t = duo_time - p.x * 0.045 + 3.0;
    return 3.2 * t - 1.909 * cos(1.1 * t) - 0.478 * cos(2.3 * t + 1.0);
}

// How far that wind has carried a cloud of the given speed.
float carried(float speed) {
    float gusts = -1.909 * cos(1.1 * duo_time) - 0.478 * cos(2.3 * duo_time + 1.0);
    return speed * (duo_time + 0.16 * gusts);
}

// p turned by the angles a: about z, then y, then x.
vec3 turned(vec3 p, vec3 a) {
    vec3 s = sin(a), c = cos(a);
    p.xy = vec2(p.x * c.z - p.y * s.z, p.x * s.z + p.y * c.z);
    p.xz = vec2(p.x * c.y + p.z * s.y, p.z * c.y - p.x * s.y);
    p.yz = vec2(p.y * c.x - p.z * s.x, p.y * s.x + p.z * c.x);
    return p;
}

const float AIR = 12.0;   // how high the air is that things fall through (falling.rs)

// A flake or a streak of rain (falling.rs Kind::scatter says what its corners carry). duo_color: how
// much of the wind it takes, how fast it falls, how far it swings, how far a gust lifts it;
// duo_strength: how fast it tumbles.
void fall(inout DuoVertex v) {
    float carry = duo_color.x, down = duo_color.y, flutter = duo_color.z, lift = duo_color.w;
    float starts = v.color.r, pace = abs(v.color.g), tumble = v.color.b, wide = v.color.a;
    bool lies = v.color.g < 0.0;
    float t = duo_time, die = v.position.y * 5.3;
    vec3 from = vec3(v.position.x + starts, v.position.yz);
    float wind = wind_at(from), blown = blown_at(from);
    if (duo_effect == RAIN) {                      // (heavy: a gust moves it by a third)
        float steady = 3.2 * (t - from.x * 0.045 + 3.0);
        blown = mix(steady, blown, 0.33);
        wind = mix(3.2, wind, 0.33);
    }
    vec3 at = v.position, corner = vec3(v.uv, 0.0);
    at.x += mod(starts + blown * carry * pace * (lies ? 0.75 : 1.0) + flutter * sin(2.1 * t + die), wide);
    if (lies) {
        at.y = 0.1 + max(0.0, wind - 3.4) * 0.16 * abs(sin(5.0 * t + die));
        corner = turned(corner, vec3(-1.35 + 0.5 * sin(t * tumble + die) * min(1.0, wind / 4.0), 0.0, die + 0.6 * blown * pace));
    } else {
        float gust = 1.1 * (t - from.x * 0.045 + 3.0);
        at.y = mod(at.y - down * pace * t + lift * sin(gust) + flutter * 0.5 * cos(2.7 * t + die), AIR);
        at.z += flutter * cos(1.3 * t + die);
        float turn = t * tumble * duo_strength;
        corner = duo_effect == RAIN ? turned(corner, vec3(0.0, 0.0, atan(wind * carry, down)))
                                    : turned(corner, die + turn * vec3(1.0, 0.6, 0.8) - vec3(0.0, die, 0.0));
    }
    v.uv = vec2(fract(die * 1.7), 0.5);            // (one of the tones on its texture)
    v.position = at + corner;
    v.color = vec4(1.0);
}

// The ring a drop leaves: it grows and fades, then comes back somewhere else.
void ring(inout DuoVertex v) {
    float turns = duo_time / 1.1 + v.color.g, age = fract(turns);
    vec2 die = vec2(v.color.r, mod(floor(turns), 512.0));
    float z = 8.0 - duo_hash(die) * 28.0;
    float x = 5.7 - (17.3 - z) * 0.387 + (duo_hash(die + 71.3) - 0.5) * 30.0;
    v.position = vec3(x, 0.05, z) + vec3(v.uv.x - 0.5, 0.0, v.uv.y - 0.5) * 0.42 * (0.3 + 1.3 * age);
    v.color = vec4(1.0, 1.0, 1.0, 0.36 * (1.0 - age));
}

// A soft light: it faces the camera; one that lives (duo_strength 1) wanders and blinks.
void glow(inout DuoVertex v) {
    float t = duo_time, a = v.color.g, b = v.color.b;
    vec3 off = vec3(0.9 * sin(0.7 * t + a) + 0.12 * wind_at(v.position), 0.5 * sin(1.1 * t + b), 0.0);
    vec2 corner = (v.uv - 0.5) * vec2(2.0, -2.0) * v.color.r;
    vec3 right = vec3(duo_view[0][0], duo_view[1][0], duo_view[2][0]);
    vec3 up = vec3(duo_view[0][1], duo_view[1][1], duo_view[2][1]);
    v.position += off * duo_strength + right * corner.x + up * corner.y;
    v.color = vec4(1.0, 1.0, 1.0, v.color.a * mix(1.0, 0.35 + 0.65 * max(0.0, sin(1.6 * t + 3.0 * a)), duo_strength));
}

// An upright card, a tree's (battle_place/trees.rs) or a watcher's (watchers.rs): the position is its
// middle, the colour's red how far to the right of there this corner is. It turns to the camera about
// its middle. A tree's crown bends; a watcher shows the picture that lies at duo_color.xy; a cloud
// (clouds.rs) drifts from its layer's left end, the position, to the right one and starts again: the
// colour's green, blue and alpha are where it starts, how wide the layer is and its speed.
void duo_vertex(inout DuoVertex v) {
    if (duo_effect == FALLING || duo_effect == RAIN) { fall(v); return; }
    if (duo_effect == RINGS) { ring(v); return; }
    if (duo_effect == GLOW) { glow(v); return; }
    if (duo_effect != TREE && duo_effect != WATCHER && duo_effect != CLOUD) return;
    vec2 right = normalize(vec2(duo_view[0][0], duo_view[2][0]));
    if (duo_effect == CLOUD) {
        v.position.x += mod(v.color.g + carried(v.color.a), v.color.b);
        v.position.xz += right * v.color.r;
        v.color = vec4(1.0);
        return;
    }
    vec3 foot = v.position;
    v.position.xz += right * v.color.r;
    if (duo_effect == WATCHER) { v.uv += duo_color.xy; return; }
    float high = 1.0 - v.uv.y, t = duo_time;
    v.position.x += high * high * 0.16 * (wind_at(foot) * 0.55 + 0.35 * sin(2.6 * t + 0.21 * foot.x + 0.17 * foot.z));
    v.position.y += high * 0.029 * sin(3.1 * t + 0.3 * foot.x);
}
#endif

#ifdef DUO_STAGE_OBJECT
#define SUN       duo_extra[0]   // colour, strength
#define SUN_FROM  duo_extra[1]   // unit direction, how brightly the lamps burn
#define SKY       duo_extra[2]   // the light from above, strength
#define GROUND    duo_extra[3]   // the light from below, how wet it is
#define MOOD      duo_extra[4]   // tints what is far away, the season
#define ZENITH    duo_extra[5]   // the sky overhead (the fog's colour is the sky at the horizon)

const int FEET = 6;              // from here on, one for each fighter: x, z, half its width, how much of it is there

const vec3 LAMP_AT = vec3(-10.2, 5.66, -11.8);   // the lamp's light: in front of its glass, so the post doesn't stand in it
const vec3 LAMP_COLOUR = vec3(1.0, 0.58, 0.25);   // linear
const float LAMP_REACH = 52.0;
const vec3 TREE_FACES = vec3(-0.1505, 0.8528, 0.5000);   // a crown takes the light as a whole, not as a flat card

vec3 linear_of(vec3 c) { return pow(max(c, 0.0), vec3(2.2)); }
vec3 screen_of(vec3 c) { return pow(max(c, 0.0), vec3(1.0 / 2.2)); }

// Snow that lies, in blocks: how thick it is at p on a face that looks along n (0 or less: none).
// On the floor it lies in patches and in drifts along the railing; elsewhere on what looks up.
float snow_on(vec3 p, vec3 n) {
    float block = duo_effect == FLOOR ? 5.0 : duo_effect == LAND ? 3.0 : 7.0;
    p = (floor(p * block + 0.01) + 0.5) / block;
    if (duo_effect != FLOOR) return (n.y - 0.42) * 0.9 + (duo_noise(p.xz * 1.7 + p.y) - 0.5) * 0.5;
    float edge = min(min(p.x + 15.2, 15.2 - p.x), p.z + 21.2);
    float drifts = duo_noise(p.xz * vec2(0.26, 0.40) + 3.7) * 0.72 + duo_noise(p.xz * vec2(0.8, 1.2)) * 0.28 - 0.51
                 + 0.42 * (1.0 - smoothstep(0.3, 4.6, edge)) + (duo_hash(p.xz) - 0.5) * 0.03;
    float patches = (duo_noise(p.xz * vec2(0.62, 0.80) + 19.3) - 0.66) * 0.8 + (duo_noise(p.xz * 2.1) - 0.5) * 0.10;
    return max(drifts, patches);
}

// The far trees are painted into the mountains' picture: in winter their lit leaves are white.
vec3 frosted(vec3 c, vec2 texel) {
    if (c.g <= c.r * 1.25 || c.g <= c.b * 1.02) return c;
    float thick = (dot(c, vec3(0.3, 0.6, 0.1)) - 0.16) * 2.2 + (duo_noise(texel * 0.31) - 0.5) * 0.7;
    if (thick <= 0.0) return c;
    return thick < 0.09 ? vec3(0.42, 0.55, 0.74) : thick < 0.2 ? vec3(0.66, 0.76, 0.90) : vec3(0.86, 0.92, 0.99);
}

// A puddle (battle_place/puddles.rs says what its corners carry): flat water in the floor's own big
// pixels and three tones, light dashes that drift over it with the wind, and a faint reflection,
// read a block at a time and in few tones, so it stays pixel art.
vec4 puddle(DuoFragment f) {
    vec2 p = f.world.xz, cell = floor(p * 5.0), middle = (cell + 0.5) / 5.0;
    vec2 q = f.uv + (middle - p) / f.color.rg;
    float deep = 1.0 - dot(q, q) + (duo_noise(middle * 0.8) - 0.5) * 0.7;
    if (deep < -0.12) discard;
    if (deep < 0.04) return vec4(screen_of(vec3(0.075, 0.10, 0.20)), 0.55);
    vec3 water = deep < 0.42 ? vec3(0.085, 0.23, 0.50) : vec3(0.12, 0.32, 0.62);
    vec3 hour = mix(vec3(1.0), MOOD.rgb, 0.7);                 // (its own tones dim with the hour; the reflection is dim already)
    water *= hour;
    float row = duo_hash(vec2(cell.y, 3.0)), along = cell.x - floor(duo_time * (1.1 + row * 0.9)), len = 6.0 + floor(row * 5.0);
    if (deep > 0.2 && row > 0.55 && duo_hash(vec2(floor(along / len), cell.y)) > 0.6 && mod(along, len) < 3.0 + row * 2.0)
        return vec4(screen_of(vec3(0.36, 0.62, 0.88) * hour), 0.88);
    vec2 b = (floor(p * 9.0) + 0.5) / 9.0;
    b.x += 0.07 * sin(2.2 * duo_time + floor(b.y * 4.0) * 1.7);
    vec3 seen = linear_of((floor(duo_mirrored(vec3(b.x, 0.0, b.y)) * 7.0) + 0.5) / 7.0);
    water = mix(water, seen * vec3(0.80, 0.95, 1.15), 0.5 * smoothstep(0.04, 0.3, deep));
    return vec4(screen_of(water), 0.88);
}

// The soft dark at the fighters' feet, as the watchers have it (watchers.rs soft_shadows).
vec3 underfoot(vec3 c, vec2 p) {
    for (int i = FEET; i < duo_extra.length(); i++) {
        vec4 feet = duo_extra[i];
        if (feet.w <= 0.0) continue;
        float far = min(length((p - feet.xy) / (feet.z * vec2(1.0, 0.38))), 1.0);
        float dark = far < 0.6 ? 1.0 - 0.4 * far / 0.6 : 1.5 * (1.0 - far);
        c = mix(c, vec3(0.102, 0.078, 0.251), 0.55 * feet.w * dark);
    }
    return c;
}

vec4 duo_object(DuoFragment f) {
    if (duo_effect == SKY_BOX) return vec4(mix(duo_fog_color.rgb, ZENITH.rgb, smoothstep(-0.02, 0.42, -f.to_eye.y)), 1.0);
    float alpha = f.textured ? f.texel.a : 1.0;
    if (duo_effect == CLOUD) return vec4(f.texel.rgb, alpha);   // (its tones are the hour's: light.json)
    if (duo_effect == PUDDLE) return puddle(f);
    if (duo_effect >= FALLING) return vec4(f.texel.rgb, alpha * f.color.a);   // (its tones are the hour's too: falling.rs)
    if (duo_effect == DECAL) return vec4(f.texel.rgb, alpha);
    if (duo_effect == WATCHER)                                 // (its light is painted on: watchers.rs)
        return vec4(duo_apply_fog(f.texel.rgb, f.distance, duo_fog_color, duo_fog_range), alpha);
    if (duo_effect == LAMP_GLASS) {
        vec3 lit = f.texel.rgb * mix(vec3(1.0), vec3(1.15, 1.05, 0.90), SUN_FROM.w);
        return vec4(min(lit, 1.0), alpha);
    }
    bool winter = MOOD.w > 2.5;
    if (duo_effect == MOUNTAINS) {
        vec3 c = winter ? frosted(f.texel.rgb, floor(f.uv / f.texel_size)) : f.texel.rgb;
        c *= mix(MOOD.rgb, duo_fog_color.rgb, 0.25);
        return vec4(mix(c, duo_fog_color.rgb, 0.92 * smoothstep(320.0, 160.0, duo_fog_range.y)), alpha);   // (gone in a sandstorm or mist)
    }

    vec3 paint = linear_of(f.texel.rgb);
    float own = 0.10;                                          // a little light of its own: the painted shade stays readable
    if (duo_effect == FLOOR) { paint *= linear_of(mix(vec3(0.769, 0.741, 0.714), vec3(0.878, 0.741, 0.596), GROUND.w)); own = 0.05; }
    else if (duo_effect == FURNITURE) { paint *= linear_of(vec3(0.886, 0.894, 0.933)); own = 0.05; }
    else if (duo_effect == LAMP_POST) paint *= mix(vec3(1.0), linear_of(vec3(0.227, 0.259, 0.345)), step(0.5, SUN_FROM.w));
    else if (duo_effect == TREE) own = winter ? 0.10 : 0.16;
    else own = 0.30;                                           // the land outside lies in open light

    if (winter && duo_effect != TREE && duo_effect != LAMP_POST) {
        float thick = snow_on(f.world, f.face_normal);
        if (thick > 0.0) {
            vec3 snow = thick < 0.035 ? vec3(0.58, 0.65, 0.80) : thick < 0.10 ? vec3(0.82, 0.87, 0.95) : vec3(1.0, 0.99, 0.97);
            paint = linear_of(snow * mix(0.92, 0.84, SUN_FROM.w));
            own = mix(0.16, 0.12, SUN_FROM.w);
        }
    }

    vec3 n = duo_effect == TREE ? TREE_FACES : f.face_normal;
    vec3 light = linear_of(SUN.rgb) * SUN.w * 0.318 * max(dot(n, SUN_FROM.xyz), 0.0);
    if (duo_effect != TREE) light *= duo_sunlit(f.world, n);
    light += linear_of(mix(GROUND.rgb, SKY.rgb, 0.5 + 0.5 * n.y)) * SKY.w * 0.477;
    vec3 to_lamp = LAMP_AT - f.world;
    float d = length(to_lamp), fade = clamp(1.0 - pow(d / LAMP_REACH, 4.0), 0.0, 1.0);
    light += LAMP_COLOUR * SUN_FROM.w * 23.5 * max(dot(n, to_lamp / d), 0.0) * fade * fade * pow(max(d, 1.0), -1.25);

    if (duo_effect == TREE)                                    // darker toward its foot
        light *= linear_of(winter ? vec3(0.867, 0.894, 0.933) : vec3(0.875, 0.890, 0.902)) * f.color.g * (1.0 - 0.58 * f.uv.y);

    vec3 c = screen_of(paint * (light + own));
    if (duo_effect == FLOOR) c = underfoot(c, f.world.xz);
    return vec4(duo_apply_fog(c, f.distance, duo_fog_color, duo_fog_range), alpha);
}
#endif
