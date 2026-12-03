// Mega burst: Mega Evolution's form change: the screen dims and a glow gathers, a shockwave with an RGB split and light rays, a white flash, then a colour pulse.
//
// post only. In our melonDS (DUO_HAS_FX) the emulator drives it: duo_progress 0..1 through the
// effect (the flash, when the form swaps, at 0.3), duo_focus = the Mega Pokemon's place (uv),
// duo_color = its type colour (a = 1) or the Duotone blue (a = 0). In Map Studio, which has no
// effect clock, it loops every 2.5 s around the middle of the view. ~1.5 s long in the game.
// duo_strength scales everything (0 = untouched).

#ifdef DUO_STAGE_POST

#ifdef DUO_HAS_FX
float mb_progress() { return duo_progress; }
vec2 mb_focus() { return duo_focus; }
#else
float mb_progress() { return clamp(fract(duo_time / 2.5) * 1.3, 0.0, 1.0); }
vec2 mb_focus() { return vec2(0.5, 0.45); }
#endif

const float MB_FLASH = 0.3;                        // progress of the flash (the form swap)
const vec3 MB_BLUE = vec3(0.431, 0.659, 1.0);      // PanelStyle::Duo::Blue
const vec3 MB_PINK = vec3(1.0, 0.478, 0.659);      // PanelStyle::Duo::Pink

vec4 duo_post(vec2 uv) {
    float p = mb_progress();
    float k = clamp(duo_strength, 0.0, 1.0);
    vec2 f = mb_focus();
    float aspect = duo_resolution.x / max(duo_resolution.y, 1.0);

    // distance from the Pokemon in screen heights (round on any window shape)
    vec2 d = uv - f;
    d.x *= aspect;
    float r = length(d);
    vec2 dir = r > 0.0001 ? d / r : vec2(0.0, 1.0);
    float ang = atan(d.y, d.x);

    float build = smoothstep(0.0, MB_FLASH, p);                    // 0 -> 1 up to the flash
    float after = clamp((p - MB_FLASH) / (1.0 - MB_FLASH), 0.0, 1.0);   // 0 -> 1 after it
    float isAfter = step(MB_FLASH, p);
    float fade = 1.0 - smoothstep(0.0, 1.0, after);               // dies away after the flash

    // the accent: blue and pink turning round the Pokemon, leaning to its type colour
    vec3 accent = mix(MB_BLUE, MB_PINK, 0.5 + 0.5 * sin(ang * 2.0 + duo_time * 2.5));
    accent = mix(accent, duo_color.rgb, 0.45 * duo_color.a);

    // ---- the shockwave ring (after the flash): radius in screen heights
    float grow = 1.0 - pow(1.0 - after, 3.0);
    float ringR = 0.03 + grow * 1.25;
    float ringW = 0.025 + 0.07 * after;
    float ring = exp(-pow((r - ringR) / ringW, 2.0)) * isAfter * pow(fade, 1.3);
    // the picture bends outward at the ring and splits into R / G / B along it
    vec2 bend = dir * vec2(1.0 / aspect, 1.0);
    vec2 push = bend * ring * 0.022;
    vec2 split = bend * (ring * 0.010 + isAfter * 0.004 * fade * smoothstep(0.35, 0.0, r));
    vec3 c;
    c.r = duo_sample(uv - push + split).r;
    c.g = duo_sample(uv - push).g;
    c.b = duo_sample(uv - push - split).b;

    // ---- the grade: dimmer and more saturated while the power gathers, eased off after
    float grade = (1.0 - isAfter) * build + isAfter * pow(fade, 0.6);
    float l = duo_luma(c);
    vec3 graded = mix(vec3(l), c, 1.0 + 0.55 * grade);
    float dim = 0.32 * grade * smoothstep(0.06, 0.5, r);          // the Pokemon itself stays lit
    graded *= 1.0 - dim;
    graded = mix(graded, graded * mix(vec3(1.0), accent, 0.35), 0.4 * grade);

    // ---- the glow gathering at the Pokemon: tightening, brighter toward the flash, flickering
    float gR = mix(0.32, 0.07, build);
    float glow = exp(-r * r / (gR * gR)) * build * (1.0 - isAfter);
    glow *= 0.85 + 0.15 * sin(duo_time * 30.0);
    // threads of light drawn inward along a few angles
    float lanes = ang * 2.2918;                                    // 14.4 lanes round the circle
    float lane = floor(lanes);
    float laneRnd = duo_hash(vec2(lane, 7.0));
    float inward = fract(r * 2.4 + duo_time * (1.6 + laneRnd) + laneRnd);
    float thread = smoothstep(0.42, 0.0, abs(fract(lanes) - 0.5)) * smoothstep(0.0, 0.3, inward) * smoothstep(1.0, 0.6, inward);
    thread *= step(0.55, laneRnd) * smoothstep(0.55, 0.12, r) * smoothstep(0.03, 0.1, r) * build * (1.0 - isAfter) * 0.55;

    // ---- rays bursting out after the flash
    float rays = ang * 5.730;                                      // 36 rays round the circle
    float ray = floor(rays);
    float rnd = duo_hash(vec2(ray, 3.0));
    float rayW = pow(smoothstep(0.5, 0.0, abs(fract(rays) - 0.5)), 3.0);
    float reach = grow * (0.6 + 0.9 * rnd);
    float rayLen = smoothstep(reach, reach * 0.3, r) * smoothstep(0.0, 0.05, r);
    float rayK = rayW * rayLen * step(0.4, rnd) * pow(fade, 2.0) * isAfter * 0.5;

    // ---- the flash, peaking at the swap; brightest at the Pokemon
    float flash = exp(-pow((p - MB_FLASH) / 0.03, 2.0));
    float core = exp(-r * r / 0.02) * isAfter * pow(fade, 3.0);

    vec3 o = graded;
    o += accent * glow * 1.4 + vec3(1.0) * glow * glow * 0.8;
    o += mix(accent, vec3(1.0), 0.5) * thread;
    o += mix(accent, vec3(1.0), 0.25) * ring;
    o += mix(vec3(1.0), accent, 0.6) * rayK;
    o += mix(vec3(1.0), accent, 0.3) * core * 0.9;
    o = mix(o, vec3(1.0), flash * (0.4 + 0.5 * exp(-r * 1.5)));
    // the settle: one soft pulse of the accent over the whole screen
    float pulse = sin(after * 3.14159) * (1.0 - after) * 0.10;
    o = mix(o, o * 0.7 + accent * 0.45, pulse * isAfter);

    o = clamp(o, 0.0, 1.0);
    return vec4(k >= 1.0 ? o : mix(duo_sample(uv).rgb, o, k), 1.0);
}
#endif
