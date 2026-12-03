// Rarity flash: a Pokemon with a rarity appears: Trained a green glint, Gifted a blue flash, Champion a pink burst, Legendary the screen dims in a shower of amber light.
//
// post only. In our melonDS (DUO_HAS_FX) the emulator gives up to four at once (several rare foes
// sent out together): duo_spots[i] = (the Pokemon's place, uv x / y; its progress 0..1, < 0 = none;
// seconds since it started), duo_spot_info[i] = (tier 1 Trained .. 4 Legendary; strength (0.7 for
// the player's own); a seed 0..1; its length in seconds). Each tier is its own colour (the tier
// colours used everywhere: Duo Green, Blue, Pink, Amber) and bigger than the one below. Map Studio,
// which has no effect clock, shows the four tiers side by side, looping every 2 s.
// duo_strength scales everything (0 = untouched).

#ifdef DUO_STAGE_POST

const vec3 RF_GREEN = vec3(0.498, 0.851, 0.604);   // Trained   (127, 217, 154)
const vec3 RF_BLUE  = vec3(0.431, 0.659, 1.0);     // Gifted    (110, 168, 255)
const vec3 RF_PINK  = vec3(1.0, 0.478, 0.659);     // Champion  (255, 122, 168)
const vec3 RF_AMBER = vec3(1.0, 0.776, 0.431);     // Legendary (255, 198, 110)
const float RF_PI = 3.14159265;

#ifdef DUO_HAS_FX
vec4 rf_spot(int i) { return duo_spots[i]; }
vec4 rf_info(int i) { return duo_spot_info[i]; }
#else
// Map Studio: the four tiers in a row, each looping over its own length
vec4 rf_info(int i) { float f = float(i); return vec4(f + 1.0, 1.0, 0.23 + 0.19 * f, 0.6 + 0.3 * f); }
vec4 rf_spot(int i) {
    float len = rf_info(i).w;
    float t = mod(duo_time, 2.0);
    return vec4(0.2 + 0.2 * float(i), 0.5, t < len ? t / len : -1.0, t);
}
#endif

vec3 rf_color(float tier) {
    return tier < 1.5 ? RF_GREEN : tier < 2.5 ? RF_BLUE : tier < 3.5 ? RF_PINK : RF_AMBER;
}

// A star glint: two (or four) thin streaks crossing at the centre. d in screen heights.
float rf_star(vec2 d, float size, float rot, float thin, bool eight) {
    if (size <= 0.0) return 0.0;
    float c = cos(rot), s = sin(rot);
    vec2 q = vec2(c * d.x - s * d.y, s * d.x + c * d.y);
    float a = exp(-abs(q.x) / thin) * exp(-abs(q.y) / size) + exp(-abs(q.y) / thin) * exp(-abs(q.x) / size);
    if (eight) {
        vec2 w = vec2(q.x + q.y, q.y - q.x) * 0.7071;
        a += 0.55 * (exp(-abs(w.x) / thin) * exp(-abs(w.y) / (size * 0.6)) + exp(-abs(w.y) / thin) * exp(-abs(w.x) / (size * 0.6)));
    }
    return a;
}

// 0 -> 1 -> 0: a quick rise to the peak at `at`, a longer fall to the end
float rf_env(float p, float at) {
    return smoothstep(0.0, at, p) * (1.0 - smoothstep(at, 1.0, p));
}

vec4 duo_post(vec2 uv) {
    float k = clamp(duo_strength, 0.0, 1.0);
    float aspect = duo_resolution.x / max(duo_resolution.y, 1.0);

    // ---- first pass: what bends or darkens the picture (Champion / Legendary shockwaves, the
    // Legendary's dimming, a tier's colour wash)
    vec2 push = vec2(0.0);
    float dim = 0.0;
    vec3 wash = vec3(0.0);
    for (int i = 0; i < 4; i++) {
        vec4 s = rf_spot(i);
        if (s.z < 0.0 || s.z >= 1.0) continue;
        vec4 info = rf_info(i);
        float tier = info.x, p = s.z, str = info.y;
        vec2 d = uv - s.xy;
        d.x *= aspect;
        float r = length(d);
        vec2 dir = r > 0.0001 ? d / r : vec2(0.0, 1.0);
        vec2 bend = dir * vec2(1.0 / aspect, 1.0);
        if (tier > 2.5) {
            // the shockwave from the burst (Champion at 0.15, Legendary at 0.22)
            float at = tier > 3.5 ? 0.22 : 0.15;
            float a = clamp((p - at) / (1.0 - at), 0.0, 1.0);
            float grow = 1.0 - pow(1.0 - a, 3.0);
            float ringR = 0.02 + grow * (tier > 3.5 ? 1.1 : 0.6);
            float ringW = 0.02 + 0.05 * a;
            float ring = exp(-pow((r - ringR) / ringW, 2.0)) * step(at, p) * (1.0 - a);
            push += bend * ring * (tier > 3.5 ? 0.016 : 0.010) * str;
        }
        if (tier > 3.5) {
            // the screen dims (the Pokemon itself stays lit), back up at the end
            float e = smoothstep(0.0, 0.12, p) * (1.0 - smoothstep(0.72, 1.0, p));
            dim = max(dim, 0.58 * e * smoothstep(0.05, 0.32, r) * str);
        }
        // a short wash of the tier's colour over the whole screen at the peak (Gifted and up)
        if (tier > 1.5) {
            float at = tier > 3.5 ? 0.22 : tier > 2.5 ? 0.15 : 0.18;
            float e = exp(-pow((p - at) / 0.06, 2.0));
            wash += rf_color(tier) * e * (tier > 3.5 ? 0.16 : tier > 2.5 ? 0.12 : 0.07) * str;
        }
    }
    vec3 base = duo_sample(uv - push).rgb;
    vec3 o = base * (1.0 - dim);
    // dimmed: a little warmer and less saturated, so the light reads as gold
    o = mix(o, vec3(duo_luma(o)) * vec3(1.0, 0.92, 0.8), dim * 0.5);
    o += wash;

    // ---- second pass: the light of each one
    for (int i = 0; i < 4; i++) {
        vec4 s = rf_spot(i);
        if (s.z < 0.0 || s.z >= 1.0) continue;
        vec4 info = rf_info(i);
        float tier = info.x, p = s.z, T = s.w, str = info.y, seed = info.z;
        vec3 col = rf_color(tier);
        vec3 hot = mix(col, vec3(1.0), 0.55);
        vec2 d = uv - s.xy;
        d.x *= aspect;
        float r = length(d);
        float ang = atan(d.y, d.x);
        vec3 add = vec3(0.0);

        if (tier < 1.5) {
            // Trained: a glint. A four-point star swells and turns a little, then a second,
            // smaller one up and to the side; a faint green halo.
            float e = pow(sin(RF_PI * p), 1.5);
            add += hot * rf_star(d, 0.10 * e, 0.4 + 0.6 * p, 0.0035, false) * e * 1.3;
            float p2 = clamp((p - 0.35) / 0.55, 0.0, 1.0);
            float e2 = pow(sin(RF_PI * p2), 2.0);
            add += hot * rf_star(d - vec2(0.05, 0.06), 0.05 * e2, 0.785, 0.0025, false) * e2;
            add += col * exp(-r * r / 0.006) * e * 0.5;
        } else if (tier < 2.5) {
            // Gifted: a flash. A bright blue-white bloom on the Pokemon at 0.18, an eight-point
            // star across it, a thin ring running out, blue sparks round it.
            float e = rf_env(p, 0.18);
            float bloom = exp(-r * r / mix(0.002, 0.010, e));
            add += mix(col, hot, 0.4) * bloom * e * 0.95 + vec3(1.0) * bloom * bloom * e * 0.25;
            add += hot * rf_star(d, 0.22 * e, 0.2 + 0.3 * p, 0.004, true) * e;
            float a = clamp((p - 0.12) / 0.88, 0.0, 1.0);
            float ringR = 0.03 + (1.0 - pow(1.0 - a, 2.5)) * 0.38;
            add += col * exp(-pow((r - ringR) / 0.008, 2.0)) * (1.0 - a) * step(0.12, p) * 0.8;
            // sparks: a few points twinkling on a circle round it
            for (int j = 0; j < 8; j++) {
                float fj = float(j);
                float h = duo_hash(vec2(fj, seed * 17.0 + 1.0));
                float aj = fj * 0.785 + h * 0.6;
                float rj = 0.05 + (0.10 + 0.08 * h) * smoothstep(0.1, 0.7, p);
                vec2 pj = vec2(cos(aj), sin(aj)) * rj;
                float tw = pow(max(sin(RF_PI * clamp((p - 0.12 - 0.05 * h) / 0.6, 0.0, 1.0)), 0.0), 2.0);
                add += hot * rf_star(d - pj, 0.022 * tw, 0.785, 0.002, false) * tw * 0.9;
            }
        } else {
            // Champion and Legendary: a burst. A glow gathers, then a white core flash, rays,
            // the shockwave ring (its bend is in the first pass) and sparkles flying out.
            bool legend = tier > 3.5;
            float at = legend ? 0.22 : 0.15;
            float build = smoothstep(0.0, at, p) * (1.0 - step(at, p));
            float a = clamp((p - at) / (1.0 - at), 0.0, 1.0);
            float after = step(at, p);
            float fade = 1.0 - smoothstep(0.0, 1.0, a);
            float gR = mix(0.18, 0.05, build);
            add += col * exp(-r * r / (gR * gR)) * build * (0.9 + 0.1 * sin(T * 40.0));
            float flash = exp(-pow((p - at) / 0.035, 2.0));
            add += vec3(1.0) * exp(-r * r / (legend ? 0.05 : 0.025)) * flash * 1.4;
            add += hot * exp(-r * r / 0.012) * after * pow(fade, 2.0) * 0.8;
            float grow = 1.0 - pow(1.0 - a, 3.0);
            float ringR = 0.02 + grow * (legend ? 1.1 : 0.6);
            add += hot * exp(-pow((r - ringR) / (0.012 + 0.03 * a), 2.0)) * after * fade * 0.7;
            // rays
            float nRays = legend ? 5.73 : 3.82;              // 36 / 24 round the circle
            float rays = (ang + seed * 6.2832) * nRays;
            float rnd = duo_hash(vec2(floor(rays), 3.0 + seed * 11.0));
            float rayW = pow(smoothstep(0.5, 0.0, abs(fract(rays) - 0.5)), 3.0);
            float reach = grow * (legend ? 0.5 + 0.8 * rnd : 0.25 + 0.4 * rnd);
            float rayK = rayW * smoothstep(reach, reach * 0.2, r) * smoothstep(0.0, 0.04, r) * step(0.35, rnd) * pow(fade, 1.5) * after;
            add += mix(vec3(1.0), col, 0.5) * rayK * (legend ? 0.7 : 0.55);
            // sparkles flying out, slowing, twinkling
            for (int j = 0; j < 14; j++) {
                float fj = float(j);
                float h1 = duo_hash(vec2(fj, seed * 13.0 + tier));
                float h2 = duo_hash(vec2(fj + 7.3, seed * 5.0 + tier));
                float aj = h1 * 6.2832;
                float dist = (legend ? 0.22 + 0.35 * h2 : 0.12 + 0.2 * h2) * (1.0 - pow(1.0 - a, 2.0));
                vec2 pj = vec2(cos(aj), sin(aj)) * dist;
                if (legend) pj.y += 0.06 * a * a;            // the Legendary's drift up, rising light
                float tw = after * pow(fade, 0.7) * (0.6 + 0.4 * sin(T * 25.0 + fj * 2.1));
                add += hot * rf_star(d - pj, 0.03 * tw, 0.785 * h2, 0.0022, false) * tw;
            }
            if (legend) {
                // a pillar of light coming down onto it
                float pe = smoothstep(0.0, 0.18, p) * (1.0 - smoothstep(0.55, 0.95, p));
                float above = smoothstep(-0.05, 0.1, d.y);
                add += col * exp(-abs(d.x) / (0.02 + 0.03 * pe)) * above * pe * 0.45 * (0.85 + 0.15 * sin(T * 18.0 + d.y * 30.0));
                // the shower: streaks of amber light falling over the whole screen
                float se = smoothstep(0.02, 0.16, p) * (1.0 - smoothstep(0.78, 1.0, p));
                for (int layer = 0; layer < 2; layer++) {
                    float fl = float(layer);
                    float cells = 26.0 + 14.0 * fl;
                    float x = uv.x * aspect * cells;
                    float cx = floor(x);
                    float hc = duo_hash(vec2(cx, fl * 9.0 + seed * 31.0));
                    float hs = duo_hash(vec2(cx + 3.7, fl * 5.0 + seed * 7.0));
                    float speed = 0.7 + 0.6 * hs + 0.3 * fl;
                    float y = fract(hc - T * speed);                    // falls from the top
                    float dy = uv.y - y;
                    float len = 0.05 + 0.06 * hs;
                    float streak = smoothstep(len, 0.0, dy) * step(0.0, dy) * smoothstep(-0.004, 0.0, dy);
                    float across = 1.0 - smoothstep(0.08, 0.32, abs(fract(x) - 0.5));
                    float on = step(0.45 - 0.1 * fl, duo_hash(vec2(cx, fl + 77.0 + floor(hc - T * speed))));
                    add += mix(col, vec3(1.0), 0.35 * (1.0 - fl)) * streak * across * on * se * (0.75 - 0.25 * fl);
                }
                // the end: a soft warm flash as it settles
                float last = exp(-pow((p - 0.86) / 0.07, 2.0));
                add += col * last * 0.10;
            }
        }
        o += add * str;
    }
    o = clamp(o, 0.0, 1.0);
    return vec4(k >= 1.0 ? o : mix(duo_sample(uv).rgb, o, k), 1.0);
}
#endif
