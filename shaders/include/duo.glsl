// Duotone shader helpers: every host (Map Studio, our melonDS) puts this file before the effect
// file. Plain GLSL ES 3.0 / GLSL 3.30: no #version line (the host adds it), nothing stage-specific.

// Perceived brightness of a colour (Rec. 709 weights).
float duo_luma(vec3 c) { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }

// A repeatable pseudo-random number 0..1 (never 1) for a 2D point, by its 256ths. Whole numbers all the
// way, so every card gives the same one: with the usual fract(sin(...) * 43758.5) two cells got different
// numbers for the corner they share on a Radeon, and the noise broke along straight lines.
float duo_hash(vec2 p) {
    highp uvec2 q = uvec2(ivec2(floor(p * 256.0 + 0.5)));
    highp uint h = q.x * 0x9E3779B1u + (q.y ^ (q.y >> 16)) * 0x85EBCA77u;
    h = (h ^ (h >> 15)) * 0x2C1B3C6Du;
    h = (h ^ (h >> 12)) * 0x297A2D39u;
    return float((h ^ (h >> 15)) >> 8) / 16777216.0;
}

// Smooth value noise 0..1 for a 2D point (duo_hash on the whole-number corners, blended).
float duo_noise(vec2 p) {
    vec2 i = floor(p), u = fract(p);
    u = u * u * (3.0 - 2.0 * u);
    float a = duo_hash(i), b = duo_hash(i + vec2(1.0, 0.0));
    float c = duo_hash(i + vec2(0.0, 1.0)), d = duo_hash(i + vec2(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

// Rounds a 0..1 value to `steps` flat bands (toon shading).
float duo_bands(float x, float steps) { return floor(clamp(x, 0.0, 0.999) * steps) / (steps - 1.0); }

// Rounds a colour to the DS's 5 bits per channel (its 3D colours are RGB555).
vec3 duo_rgb555(vec3 c) { return floor(clamp(c, 0.0, 1.0) * 31.0 + 0.5) / 31.0; }

// Mixes `c` toward a fog colour by distance: none before range.x, full at range.y.
// fog.a = 0 means fog is off (the colour comes back unchanged).
vec3 duo_apply_fog(vec3 c, float distance, vec4 fog, vec2 range) {
    if (fog.a <= 0.0) return c;
    float k = clamp((distance - range.x) / max(range.y - range.x, 1.0), 0.0, 1.0);
    return mix(c, fog.rgb, k * fog.a);
}
