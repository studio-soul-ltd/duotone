// Essence smoke: the dark essence rising off a boss's dark copy, as soft smoke that churns and frays at the edges, with a faint violet glow inside.
// melonDS: the game's essence puffs (polygon ID 57, IRONEFFX PolyIdEssence; Duotone's in-game effects).

#ifdef DUO_STAGE_OBJECT
vec4 duo_object(DuoFragment f) {
    vec4 c = duo_ds_colour(f);
    // two layers of noise drifting up at different speeds: the smoke churns
    vec2 p = f.uv * 3.0 + f.seed * 17.0;   // (each puff ID its own pattern)
    float n = 0.6 * duo_noise(p + vec2(0.0, -duo_time * 0.7))
            + 0.4 * duo_noise(p * 2.1 + vec2(duo_time * 0.25, -duo_time * 1.3));
    // frayed edges: the thin parts of the puff eaten by the noise
    c.a *= smoothstep(0.25, 0.65, n + c.a * 0.45);
    // a violet glow where the smoke is thickest
    c.rgb = mix(c.rgb, vec3(0.42, 0.20, 0.62), smoothstep(0.55, 0.9, n) * 0.35 * duo_strength);
    return c;
}
#endif
