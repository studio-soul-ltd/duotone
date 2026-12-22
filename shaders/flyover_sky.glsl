// Flyover sky: a sky behind the map (gradient by time of day, drifting clouds in two layers, sun glow and light shafts) with the distance fading into the sky's own horizon colour, so a map's edge never shows.
//
// post only. Made for Map Studio's flythroughs (mapstudio --flythrough, studio/src/flythrough.rs),
// which pass their numbers in the screen shader's values:
//   duo_effect    = the light: 0 dawn, 1 golden hour, 2 day, 3 cool dusk, 4 cave (no sky, dark haze),
//                   6 mist (a dark wood in grey mist: a boss's reveal; mist drifts through the
//                   wood and hides the sky);
//                   the game's parts of the day (flyview's daytime.rs: an opening's "clock" light),
//                   the town graded as the game grades its field (measured from the game's own
//                   frames of one spot at each part against midday): 5 morning, (2 day), 7 evening,
//                   8 night, 9 late night
//   duo_color     = (fog start, fog full (world units), wind direction (radians, 0 = +x), sun yaw (radians))
//   duo_strength  = the sun's height above the horizon (radians)
//   the scene is cleared to see-through black (plan.rs draw_options), so where nothing solid
//   stands, the scene's alpha is how much see-through drawing covers the sky
// Picked by hand in the 3D view's Screen list it shows golden hour with the editor's numbers.

#ifdef DUO_STAGE_POST

// value noise and fbm (smooth, repeatable: duo_hash)
float sky_noise(vec2 p) {
    vec2 i = floor(p), f = fract(p);
    vec2 u = f * f * (3.0 - 2.0 * f);
    float a = duo_hash(i), b = duo_hash(i + vec2(1.0, 0.0));
    float c = duo_hash(i + vec2(0.0, 1.0)), d = duo_hash(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}
float sky_fbm(vec2 p) {
    float s = 0.0, a = 0.5;
    for (int i = 0; i < 5; i++) { s += a * sky_noise(p); p = p * 2.03 + vec2(17.1, 9.3); a *= 0.5; }
    return s;
}

// the light: zenith, horizon, below-horizon haze, sun colour, cloud amount
void sky_palette(int e, out vec3 zen, out vec3 hor, out vec3 sun, out float clouds) {
    if (e == 0) {        // dawn: pale blue over peach
        zen = vec3(0.30, 0.48, 0.80); hor = vec3(0.98, 0.80, 0.70); sun = vec3(1.0, 0.86, 0.70); clouds = 0.55;
    } else if (e == 1) { // golden hour
        zen = vec3(0.16, 0.32, 0.64); hor = vec3(1.00, 0.76, 0.50); sun = vec3(1.0, 0.78, 0.45); clouds = 0.6;
    } else if (e == 2) { // day
        zen = vec3(0.30, 0.52, 0.86); hor = vec3(0.78, 0.88, 0.96); sun = vec3(1.0, 0.97, 0.88); clouds = 0.5;
    } else if (e == 3) { // cool dusk: the mystery
        zen = vec3(0.07, 0.09, 0.20); hor = vec3(0.36, 0.34, 0.52); sun = vec3(0.70, 0.62, 0.95); clouds = 0.65;
    } else if (e == 6) { // mist: a dim grey sky, a pale grey haze over a dark wood
        zen = vec3(0.13, 0.14, 0.18); hor = vec3(0.46, 0.48, 0.54); sun = vec3(0.0); clouds = 0.25;
    } else if (e == 5) { // the game's morning: a cool, pale sky
        zen = vec3(0.34, 0.48, 0.78); hor = vec3(0.80, 0.84, 0.94); sun = vec3(0.92, 0.92, 1.0); clouds = 0.5;
    } else if (e == 7) { // the game's evening: amber
        zen = vec3(0.22, 0.24, 0.46); hor = vec3(0.96, 0.62, 0.36); sun = vec3(1.0, 0.66, 0.36); clouds = 0.6;
    } else if (e == 8 || e == 9) { // the game's night (late night: the same sky, no lit windows in the game)
        zen = vec3(0.02, 0.03, 0.10); hor = vec3(0.10, 0.14, 0.32); sun = vec3(0.0); clouds = 0.35;
    } else {             // cave: a dark violet haze
        zen = vec3(0.03, 0.025, 0.06); hor = vec3(0.10, 0.07, 0.16); sun = vec3(0.0); clouds = 0.0;
    }
}

// the town's colour at the game's parts of the day (red, green, blue gains against midday,
// measured from the game's field); 1 for the hand-picked lights 0-4
vec3 sky_grade(int e) {
    if (e == 5) return vec3(0.77, 0.77, 1.00);
    if (e == 6) return vec3(0.50, 0.53, 0.62);
    if (e == 7) return vec3(0.89, 0.67, 0.52);
    if (e == 8) return vec3(0.48, 0.53, 1.00);
    if (e == 9) return vec3(0.46, 0.52, 1.00);
    return vec3(1.0);
}

vec3 sky_dir(vec2 uv) {
    vec4 clip = vec4(uv * 2.0 - 1.0, 1.0, 1.0);
    vec4 v = inverse(duo_proj) * clip;
    vec3 d = normalize(v.xyz / v.w);
    return normalize((inverse(duo_view) * vec4(d, 0.0)).xyz);
}

vec3 sky_sun_dir() {
    float el = duo_strength, yaw = duo_color.w;
    return normalize(vec3(cos(el) * cos(yaw), sin(el), cos(el) * sin(yaw)));
}

// the sky without clouds: the fog's colour in that direction
vec3 sky_base(vec3 dir, int e) {
    vec3 zen, hor, sunc; float cl;
    sky_palette(e, zen, hor, sunc, cl);
    float h = dir.y;
    vec3 c = mix(hor, zen, pow(smoothstep(0.0, 0.42, h), 0.6));
    c = mix(c, hor * 0.82, smoothstep(0.0, -0.25, h));          // below the horizon: haze
    float s = max(dot(dir, sky_sun_dir()), 0.0);
    c += sunc * (0.22 * pow(s, 6.0) + 0.10 * pow(s, 2.0));
    return c;
}

vec3 sky_full(vec3 dir, int e) {
    vec3 c = sky_base(dir, e);
    vec3 zen, hor, sunc; float amount;
    sky_palette(e, zen, hor, sunc, amount);
    if (amount <= 0.0 || dir.y <= 0.005) return c;
    vec3 sd = sky_sun_dir();
    float s = max(dot(dir, sd), 0.0);
    c += sunc * pow(s, 400.0) * 1.6;                               // the sun's disc
    vec2 wind = vec2(cos(duo_color.z), sin(duo_color.z));
    // two cloud decks: far and slow, near and faster (parallax)
    for (int i = 0; i < 2; i++) {
        float hgt = i == 0 ? 3200.0 : 1700.0;
        float t = (hgt - duo_camera_pos.y) / dir.y;
        vec2 p = (duo_camera_pos.xz + dir.xz * t) / (i == 0 ? 1800.0 : 950.0);
        p += wind * duo_time * (i == 0 ? 0.010 : 0.022);
        float n = sky_fbm(p + float(i) * 31.7);
        // a second look a little toward the sun: thicker there = this side is in shadow
        float n2 = sky_fbm(p + float(i) * 31.7 + sd.xz * 0.08);
        float a = smoothstep(0.56 - 0.2 * amount, 0.76, n);
        a *= smoothstep(0.01, 0.10, dir.y);                          // thin out toward the horizon
        vec3 lit = mix(hor, vec3(1.0, 0.98, 0.95), 0.55) * (0.85 + 0.35 * pow(s, 3.0));
        vec3 shade = mix(zen, hor, 0.5) * 0.78;
        vec3 cc = mix(lit, shade, clamp((n2 - n) * 6.0 + 0.35, 0.0, 1.0));
        c = mix(c, cc, a * (i == 0 ? 0.6 : 0.9));
    }
    return c;
}

// the mist light's drifting mist (0-1) at a point of the world, carried by the wind
float sky_mist_at(vec3 p) {
    vec2 wind = vec2(cos(duo_color.z), sin(duo_color.z));
    vec2 q = p.xz / 70.0 + vec2(p.y / 45.0, -p.y / 60.0) - wind * duo_time * 0.18;
    return sky_fbm(q);
}

// the mist light's sky: the sky behind a thick moving mist (only its brightest patches show)
vec3 sky_misty(vec3 dir, int e) {
    vec3 zen, hor, sunc; float cl;
    sky_palette(e, zen, hor, sunc, cl);
    vec3 c = sky_full(dir, e);
    vec2 wind = vec2(cos(duo_color.z), sin(duo_color.z));
    // banks of mist on a low ceiling over the trees, drifting past
    vec2 q = dir.xz / max(dir.y + 0.25, 0.08) * 1.4 - wind * duo_time * 0.06;
    float n = sky_fbm(q);
    float m = sky_fbm(q * 2.7 + vec2(5.2, 1.3) - wind * duo_time * 0.05);
    vec3 mist = hor * (0.80 + 0.30 * n + 0.10 * m);
    return mix(c, mist, 0.82 + 0.12 * n);
}

vec4 duo_post(vec2 uv) {
    int e = duo_effect;
    vec4 src = duo_sample(uv);
    vec3 dir = sky_dir(uv);
    float raw = texture(duo_scene_depth, uv).r;
    vec3 c;
    if (raw >= 0.99999) {
        // nothing solid here: the sky, behind whatever see-through was drawn over it (the
        // flight clears to see-through black: src is its colour times its coverage)
        c = e == 6 ? sky_misty(dir, e) : sky_full(dir, e);
        c = c * (1.0 - src.a) + src.rgb * sky_grade(e);
    } else {
        float d = duo_depth_at(uv);
        float k = smoothstep(duo_color.x, max(duo_color.y, duo_color.x + 1.0), d);
        if (e == 6) {
            // pockets of mist drifting through the wood (none right in front of the eye)
            float n = sky_mist_at(duo_camera_pos + dir * d);
            k += (1.0 - k) * 0.5 * smoothstep(0.42, 0.78, n) * smoothstep(12.0, 48.0, d);
        }
        // the far ground fades into the horizon's colour, lifted a little toward the sky above
        vec3 haze = sky_base(normalize(vec3(dir.x, max(dir.y, 0.0) * 0.3 + 0.02, dir.z)), e);
        c = mix(src.rgb * sky_grade(e), haze, k);
    }
    // light shafts: where the sky shows between things on the way to the sun
    vec3 sd = sky_sun_dir();
    vec4 sp = duo_proj * duo_view * vec4(duo_camera_pos + sd * 10000.0, 1.0);
    vec3 zen, hor, sunc; float cl;
    sky_palette(e, zen, hor, sunc, cl);
    if (sunc != vec3(0.0) && sp.w > 0.0) {   // (none without a sun: the cave, the night)
        vec2 sun_uv = sp.xy / sp.w * 0.5 + 0.5;
        float lit = 0.0;
        const int N = 24;
        for (int i = 0; i < N; i++) {
            vec2 q = mix(uv, sun_uv, (float(i) + duo_hash(uv * 911.0)) / float(N));
            if (q.x < 0.0 || q.y < 0.0 || q.x > 1.0 || q.y > 1.0) continue;
            lit += texture(duo_scene_depth, q).r >= 0.99999 ? 1.0 : 0.0;
        }
        float fall = exp(-3.0 * length((uv - sun_uv) * vec2(duo_resolution.x / duo_resolution.y, 1.0)));
        c += sunc * (lit / float(N)) * fall * 0.28;
    }
    return vec4(c, src.a);
}
#endif
