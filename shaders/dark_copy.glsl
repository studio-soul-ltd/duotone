// Dark copy: a boss's shadowed copy, with violet veins of essence flowing up through its body; its red eyes glow, so they show through the essence's smoke.
// melonDS: the dark copy's sprite (polygon ID 15, IRONEFFX PolyIdDarkCopy; Duotone's in-game effects).

#ifdef DUO_STAGE_OBJECT
vec4 duo_object(DuoFragment f) {
    vec4 c = duo_ds_colour(f);
    // the eyes: the sprite's strong reds (the shade keeps them)
    float eyes = smoothstep(0.25, 0.45, f.texel.r - max(f.texel.g, f.texel.b));
    // veins: the noise's 0.5 contour, flowing upward, across the sprite's own picture (`local`:
    // the model's frames are stacked in one texture, so on uv the veins would stretch down it into
    // long straight lines)
    vec2 p = f.local;
    float n = duo_noise(p * vec2(5.0, 7.0) + vec2(0.0, duo_time * 0.5));
    float vein = 1.0 - smoothstep(0.0, 0.035, abs(n - 0.5));
    float shimmer = 0.75 + 0.25 * sin(duo_time * 3.0 + p.y * 9.0);
    vec3 dark = c.rgb * 0.8 + vec3(0.40, 0.16, 0.66) * vein * shimmer;
    c.rgb = mix(c.rgb, dark, (1.0 - eyes) * duo_strength);
    // the eyes glow a hot red, breathing slowly (Playwright 2026-12-17: seen through the smoke;
    // the game also thins the puffs in front of them, effects.cpp eyeShow)
    float glow = 0.85 + 0.15 * sin(duo_time * 2.2);
    c.rgb = mix(c.rgb, vec3(1.0, 0.24, 0.16) * (1.1 + 0.3 * glow), eyes * duo_strength);
    return c;
}
#endif
