// Unown glow: a swarming Unown as dark ink in the trailer's hue (blue in front, violet at the sides, dim blue behind), never black, its small eye bright and pulsing, with a coloured rim round it.
// melonDS: the game's Unown quads (polygon ID 56, IRONEFFX PolyIdUnown; Duotone's in-game effects). The game's sprite is black; the tint comes in the vertex colour (effects.cpp tint, as swarm.rs). Their empty texels are drawn in the translucent pass too (IronObjects), so the glow shows there. A real DS / the plain DS look keeps the game's black Unown (Playwright, 2026-12-16).

#ifdef DUO_STAGE_OBJECT
// How much more saturated than the vertex colour the Unown's hue is (the tint is pale: the
// trailer's blue / violet, mixed toward white for its own glow).
const float kHueBoost = 2.2;

// The swarm's hue from the vertex colour `tint`: its colour pushed away from its grey by
// kHueBoost (the body's ink and the rim are both in it).
vec3 unown_hue(vec3 tint) { return clamp(mix(vec3(duo_luma(tint)), tint, kHueBoost), 0.0, 1.0); }

// The sprite's alpha at `uv`, empty outside the polygon's own picture `rect` (DuoFragment.uv_rect:
// past a frame's edge lies the next frame of a stacked texture, not more of this letter).
float unown_alpha(vec2 uv, vec4 rect) {
    bool inside = all(greaterThanEqual(uv, rect.xy)) && all(lessThan(uv, rect.zw));
    return inside ? duo_texel_at(uv).a : 0.0;
}

// How much Unown lies round f's pixel: the sprite's alpha in 8 directions, about 1 and 2.5
// texels away (DuoFragment.texel_size).
float unown_near(DuoFragment f) {
    float near = 0.0;
    for (int i = 0; i < 8; i++) {
        float a = float(i) * 0.785398;
        vec2 d = vec2(cos(a), sin(a)) * f.texel_size;
        near = max(near, unown_alpha(f.uv + d * 1.2, f.uv_rect));
        near = max(near, 0.3 * unown_alpha(f.uv + d * 2.2, f.uv_rect));
    }
    return near;
}

vec4 duo_object(DuoFragment f) {
    // each letter breathes at its own phase (f.seed), so the swarm doesn't pulse as one
    float pulse = 0.5 + 0.5 * sin(duo_time * 2.6 + f.seed * 6.2832);
    vec3 hue = unown_hue(f.color.rgb);
    if (f.texel.a > 0.5) {
        // the body dark ink in the tint's hue, as an Unown should look (Playwright 2026-12-17:
        // "too pale to be Unown"); never black: the coloured rim below carries the glow. The
        // eye (the sprite's white) stays small and bright.
        vec3 body = hue * (0.26 + 0.06 * pulse);
        float eye = smoothstep(0.7, 0.95, duo_luma(f.texel.rgb));
        vec3 c = mix(body, vec3(0.92, 0.96, 1.0), eye * (0.7 + 0.3 * pulse));
        return vec4(mix(duo_ds_colour(f).rgb, c, duo_strength), 1.0);
    }
    // an empty texel: a tight rim in the tint's hue, by how near the body is, so the dark
    // letter stands out from the ground (alpha under 0.5/31 vanishes)
    float glow = unown_near(f) * (0.30 + 0.15 * pulse) * duo_strength;
    return vec4(hue, glow);
}
#endif
