// Trainer leaves: a beaten trainer goes home. "time" (Floccesy Woods) fizzles back to its own age in a spinning clock ring; "rift" (Rift Grotto) is pulled into a tear in space that snaps shut.
//
// post only. In our melonDS (DUO_HAS_FX, IronFx effect 2 = time, 3 = rift; IronLeave.cpp starts
// it when the game's script says so, src/events/zz_areas.py trainers_leave): duo_focus = the
// middle of the trainer's sprite (uv, (0,0) bottom-left), duo_progress 0..1 through the effect,
// duo_time = seconds since it started, duo_spot_info[0] = (the sprite's height in screen heights;
// the progress where the game deletes the character underneath; a seed 0..1; the length in s).
// Before that moment the sprite is warped (it's still drawn), after it the background shows
// where it stood, so the effect peaks there and covers the swap. Map Studio, which has no effect
// clock, loops both in the middle of the screen, time then rift, 2 s each.
// duo_strength scales everything (0 = untouched).

#ifdef DUO_STAGE_POST

const vec3 TL_BLUE  = vec3(0.431, 0.659, 1.0);     // Duo Blue  (110, 168, 255)
const vec3 TL_PINK  = vec3(1.0, 0.478, 0.659);     // Duo Pink  (255, 122, 168)
const vec3 TL_AMBER = vec3(1.0, 0.776, 0.431);     // Duo Amber (255, 198, 110)
const vec3 TL_VIOLET = vec3(0.45, 0.22, 0.75);
const float TL_PI = 3.14159265;

struct TLState { vec2 focus; float p; float t; float size; float hideAt; float seed; bool rift; };

TLState tl_state() {
    TLState s;
#ifdef DUO_HAS_FX
    s.focus = duo_focus;
    s.p = duo_progress;
    s.t = duo_time;
    s.size = max(duo_spot_info[0].x, 0.02);
    s.hideAt = duo_spot_info[0].y;
    s.seed = duo_spot_info[0].z;
    s.rift = duo_effect == 3;
#else
    float loopT = mod(duo_time, 4.0);
    s.rift = loopT >= 2.0;
    float len = s.rift ? 1.5 : 1.6;
    s.t = mod(loopT, 2.0);
    s.p = min(s.t / len, 1.0);
    s.focus = vec2(0.5, 0.5);
    s.size = 0.16;
    s.hideAt = s.rift ? 0.4 : 0.333;
    s.seed = 0.37;
#endif
    return s;
}

// 0 -> 1 eased in over [a, b]
float tl_in(float x, float a, float b) { return smoothstep(a, b, x); }

// ---------------------------------------------------------------- time: back to its own age
//
// Build-up (0 .. hideAt): a clock face of thin rings and twelve ticks fades in round the trainer
// and turns faster and faster, its two hands racing; the trainer twists into a spiral, its rows
// slip sideways like a bad tape, its colours split and go sepia (an old photograph). The peak:
// a white-blue flash where it stood (the character is deleted under it). Then the clock ring
// falls inward onto that point, motes of light spiral in after it, a soft ripple runs out and
// the clock gives one last tick of light.
vec4 tl_time(vec2 uv, TLState s, float aspect) {
    float p = s.p, h = s.hideAt, S = s.size;
    vec2 d = uv - s.focus;
    d.x *= aspect;
    float r = length(d);
    float R = S * 0.62;                       // the clock's radius (screen heights): clear of the player a tile away
    float before = 1.0 - step(h, p);
    float a = clamp(p / h, 0.0, 1.0);         // through the build-up
    float b = clamp((p - h) / (1.0 - h), 0.0, 1.0);   // through the fall-out
    // the warp's strength: up to the peak, then gone quickly (time snapping back)
    float warp = before * pow(a, 1.6) + (1.0 - before) * pow(1.0 - b, 6.0) * 0.6;

    // the twist: a spiral round the middle, strongest at the centre, nothing past 1.3 R
    float fall = 1.0 - smoothstep(0.0, R * 1.15, r);
    float ang = warp * 5.5 * fall * fall;
    float c = cos(ang), sn = sin(ang);
    vec2 q = vec2(c * d.x - sn * d.y, sn * d.x + c * d.y);
    // pulled toward the middle as it twists (it shrinks into its own time)
    q *= 1.0 + warp * 0.9 * fall;
    // rows slip sideways (each row of DS pixels its own way, changing ~20 times a second)
    float row = floor(uv.y * 192.0);
    float slip = (duo_hash(vec2(row, floor(s.t * 20.0) + s.seed * 50.0)) - 0.5) * 2.0;
    float band = step(0.55, duo_hash(vec2(floor(uv.y * 48.0), floor(s.t * 12.0) + 3.0)));
    q.x += slip * band * warp * fall * S * 0.35;
    vec2 suv = s.focus + vec2(q.x / aspect, q.y);
    // the colours split along the swirl
    float split = warp * fall * S * 0.06;
    vec3 col;
    col.r = duo_sample(suv + vec2(split / aspect, 0.0)).r;
    col.g = duo_sample(suv).g;
    col.b = duo_sample(suv - vec2(split / aspect, 0.0)).b;
    // sepia inside the clock while it lasts (an old photograph)
    float sep = warp * (1.0 - smoothstep(R * 0.7, R * 1.2, r));
    vec3 sepia = vec3(duo_luma(col)) * vec3(1.08, 0.92, 0.72);
    col = mix(col, sepia, sep * 0.8);

    vec3 add = vec3(0.0);
    // the clock face: two thin rings, twelve ticks, two hands; it spins up before the peak and
    // falls inward after it
    float ringR = before > 0.5 ? R * mix(1.25, 1.0, tl_in(a, 0.0, 0.5)) : R * (1.0 - pow(b, 0.6));
    float show = before > 0.5 ? tl_in(a, 0.0, 0.35) : (1.0 - tl_in(b, 0.25, 0.75));
    float spin = before > 0.5 ? a * a * 9.0 : 9.0 + b * 4.0;      // turns (radians x...)
    float ringW = S * 0.012 + 0.0012;
    float rings = exp(-pow((r - ringR) / ringW, 2.0)) + 0.5 * exp(-pow((r - ringR * 0.86) / (ringW * 0.8), 2.0));
    float th = atan(d.y, d.x) + spin * 1.3;
    float tick = pow(max(cos(th * 12.0), 0.0), 60.0) * step(ringR * 0.86, r) * step(r, ringR);
    float glow = exp(-pow((r - ringR) / (ringW * 6.0), 2.0)) * 0.35;
    add += mix(TL_BLUE, vec3(1.0), 0.35) * (rings + tick * 1.2 + glow) * show;
    // the hands (minute long, hour short), racing
    for (int k = 0; k < 2; k++) {
        float fk = float(k);
        float ha = (fk < 0.5 ? spin * 3.0 : spin * 0.75) + s.seed * 6.2832;
        vec2 hd = vec2(cos(ha), sin(ha));
        float along = dot(d, hd);
        float off = abs(d.x * hd.y - d.y * hd.x);
        float len = ringR * (fk < 0.5 ? 0.8 : 0.5);
        float hand = exp(-off / (ringW * 0.9)) * step(0.0, along) * (1.0 - smoothstep(len * 0.85, len, along));
        add += mix(TL_AMBER, vec3(1.0), 0.3) * hand * show * 0.8;
    }
    // the peak: a white-blue flash on the trainer (covers the character going)
    float flash = exp(-pow((p - h) / 0.05, 2.0));
    float core = exp(-r * r / (S * S * 0.10));
    add += (vec3(1.0) * 1.2 + TL_BLUE * 0.6) * core * flash;
    add += TL_BLUE * exp(-r * r / (S * S * 0.6)) * flash * 0.45;
    // light gathering in the middle as it builds up
    add += mix(TL_BLUE, vec3(1.0), 0.5) * exp(-r * r / (S * S * mix(0.25, 0.04, a))) * before * pow(a, 2.0) * 0.6;
    // after the peak: motes spiralling in to where it stood, then gone
    if (before < 0.5) {
        for (int j = 0; j < 12; j++) {
            float fj = float(j);
            float hj = duo_hash(vec2(fj, s.seed * 19.0 + 2.0));
            float start = hj * 0.3;
            float k = clamp((b - start) / 0.6, 0.0, 1.0);
            float dist = R * (1.4 + 0.6 * hj) * (1.0 - k);
            float aj = fj * 0.5236 + hj * 1.5 + k * 5.0;     // a quarter-plus turn in as they fall
            vec2 pj = vec2(cos(aj), sin(aj)) * dist;
            float on = step(start, b) * (1.0 - step(1.0, k)) * sin(TL_PI * k);
            float m = exp(-dot(d - pj, d - pj) / (S * S * 0.0016));
            add += mix(TL_BLUE, TL_AMBER, hj) * m * on * 1.1;
        }
        // the last tick: a small blink where it stood as the ring arrives
        float last = exp(-pow((b - 0.62) / 0.05, 2.0));
        add += vec3(1.0) * exp(-r * r / (S * S * 0.01)) * last * 0.9;
    }
    // a soft ripple running out from the peak, bending the ground a little
    float ripR = b * R * 3.5;
    float rip = exp(-pow((r - ripR) / (S * 0.06), 2.0)) * (1.0 - b) * (1.0 - before);
    vec2 dir = r > 0.0001 ? d / r : vec2(0.0);
    vec3 bent = duo_sample(uv - vec2(dir.x / aspect, dir.y) * rip * S * 0.05).rgb;
    col = mix(col, bent, step(0.001, rip));
    add += TL_BLUE * rip * 0.25;
    return vec4(col + add, 1.0);
}

// ---------------------------------------------------------------- rift: a tear in space
//
// The air round the trainer starts to bend; a tall pink slit splits open down its middle and
// widens into a lens of deep violet space (drifting stars inside, a hot pink rim, a purple glow);
// the trainer is squeezed sideways into it (the picture pinches toward the slit). At the peak the
// tear is widest and covers the character (deleted under it); then it snaps shut, a white-pink
// line flashes along it, a thin shock of light runs out across the ground with a colour split,
// and pink sparks fly off the line and fade.
vec4 tl_rift(vec2 uv, TLState s, float aspect) {
    float p = s.p, h = s.hideAt, S = s.size;
    vec2 d = uv - s.focus;
    d.x *= aspect;
    float r = length(d);
    float H = S * 0.6;                           // the tear's half height (the player is often a tile away)
    // the tear's half width: opens over the build-up, widest at the peak, snaps shut after
    float open = tl_in(p, 0.05, h);
    float shut = tl_in(p, h + 0.02, h + 0.14);
    float W = S * 0.36 * pow(open, 1.4) * (1.0 - shut);
    // the slit's edge at this height (a lens: widest in the middle, pointed ends)
    float yy = clamp(d.y / H, -1.0, 1.0);
    float edge = W * (1.0 - yy * yy) * step(abs(d.y), H);
    // wobble the rim (space boiling)
    edge *= 1.0 + 0.12 * sin(d.y / S * 40.0 + s.t * 18.0) * open;
    float inside = step(abs(d.x), edge);

    // the pull: everything near the slit is squeezed sideways into it (sampling from further
    // out), the most at the peak, gone once it's shut
    float pull = tl_in(p, 0.12, h) * (1.0 - shut);
    float near = (1.0 - smoothstep(S * 0.1, S * 0.9, abs(d.x))) * (1.0 - smoothstep(H * 0.7, H * 1.05, abs(d.y)));
    vec2 q = d;
    q.x *= 1.0 + pull * near * 2.2;
    // and the air bends round the rim (refraction)
    float rim = edge > 0.0 ? exp(-pow((abs(d.x) - edge) / (S * 0.05), 2.0)) : 0.0;
    q.x += sign(d.x) * rim * S * 0.03 * open;
    vec3 col = duo_sample(s.focus + vec2(q.x / aspect, q.y)).rgb;

    // the shock after it shuts: a colour split running out
    float a = clamp((p - h - 0.1) / 0.45, 0.0, 1.0);
    float shockR = a * S * 3.0;
    float shock = exp(-pow((r - shockR) / (S * 0.05), 2.0)) * step(h + 0.1, p) * (1.0 - a);
    if (shock > 0.001) {
        vec2 dir = r > 0.0001 ? d / r : vec2(0.0);
        vec2 o = vec2(dir.x / aspect, dir.y) * shock * S * 0.04;
        col = vec3(duo_sample(uv + o).r, duo_sample(uv).g, duo_sample(uv - o).b);
    }
    // a faint violet dusk round it while it's open
    float dusk = open * (1.0 - shut) * (1.0 - smoothstep(S * 0.3, S * 1.6, r));
    col = mix(col, col * vec3(0.78, 0.7, 0.95), dusk * 0.6);

    vec3 add = vec3(0.0);
    // inside: deep space with drifting stars
    if (inside > 0.5) {
        vec2 st = d / S * 9.0 + vec2(0.0, s.t * 1.5);
        vec2 cell = floor(st);
        float hs = duo_hash(cell + s.seed * 13.0);
        vec2 sp = fract(st) - 0.5 - (vec2(duo_hash(cell + 1.7), duo_hash(cell + 3.1)) - 0.5) * 0.6;
        float star = step(0.7, hs) * exp(-dot(sp, sp) / 0.01) * (0.6 + 0.4 * sin(s.t * 12.0 + hs * 40.0));
        float depth = abs(d.x) / max(edge, 1e-4);
        vec3 space = mix(vec3(0.05, 0.02, 0.10), TL_VIOLET * 0.55, depth * depth);
        col = mix(col, space + vec3(1.0, 0.85, 0.95) * star, clamp(open * 1.5, 0.0, 1.0));
    }
    // the rim: hot pink, white at its core, a purple glow outside
    float rimLine = edge > 0.0 ? exp(-pow((abs(d.x) - edge) / (S * 0.012 + 0.001), 2.0)) : 0.0;
    float rimGlow = edge > 0.0 ? exp(-pow((abs(d.x) - edge) / (S * 0.09), 2.0)) * (1.0 - inside) : 0.0;
    add += (mix(TL_PINK, vec3(1.0), 0.45) * rimLine * 1.3 + mix(TL_PINK, TL_VIOLET, 0.5) * rimGlow * 0.6) * open * (1.0 - shut);
    // the first split: a thin bright line before it opens
    float seam = exp(-abs(d.x) / (S * 0.008)) * step(abs(d.y), H) * (1.0 - yy * yy) * tl_in(p, 0.0, 0.08) * (1.0 - tl_in(p, 0.1, 0.25));
    add += mix(TL_PINK, vec3(1.0), 0.6) * seam;
    // the snap: a white-pink line along the tear, then a short pink flash round it
    float snap = exp(-pow((p - h - 0.12) / 0.035, 2.0));
    add += mix(TL_PINK, vec3(1.0), 0.7) * exp(-abs(d.x) / (S * 0.02)) * exp(-pow(d.y / (H * 1.3), 2.0)) * snap * 1.6;
    add += TL_PINK * exp(-r * r / (S * S * 0.35)) * snap * 0.45;
    // the light of the shock ring
    add += mix(TL_PINK, vec3(1.0), 0.3) * shock * 0.35;
    // sparks flung off the line after it shuts
    float sb = clamp((p - h - 0.12) / 0.5, 0.0, 1.0);
    if (p > h + 0.12) {
        for (int j = 0; j < 14; j++) {
            float fj = float(j);
            float h1 = duo_hash(vec2(fj, s.seed * 7.0 + 1.0));
            float h2 = duo_hash(vec2(fj + 4.1, s.seed * 3.0 + 2.0));
            float side = h1 < 0.5 ? -1.0 : 1.0;
            vec2 from = vec2(0.0, (h2 - 0.5) * 1.6 * H);
            vec2 vel = vec2(side * (0.6 + 0.8 * h2), (h1 - 0.5) * 0.8) * S * 1.6;
            vec2 pj = from + vel * (1.0 - pow(1.0 - sb, 2.0));
            float m = exp(-dot(d - pj, d - pj) / (S * S * 0.0012)) * (1.0 - sb);
            add += mix(TL_PINK, vec3(1.0), 0.4 * h2) * m * 1.2;
        }
    }
    return vec4(col + add, 1.0);
}

vec4 duo_post(vec2 uv) {
    float k = clamp(duo_strength, 0.0, 1.0);
    float aspect = duo_resolution.x / max(duo_resolution.y, 1.0);
    TLState s = tl_state();
    if (s.p < 0.0 || s.p >= 1.0) return duo_sample(uv);
    vec4 o = s.rift ? tl_rift(uv, s, aspect) : tl_time(uv, s, aspect);
    o.rgb = clamp(o.rgb, 0.0, 1.0);
    return vec4(k >= 1.0 ? o.rgb : mix(duo_sample(uv).rgb, o.rgb, k), 1.0);
}
#endif
