// Colour grade: warm evening light with lifted shadows, a little extra saturation and a vignette.
//
// post only: works on the whole screen, the same in Map Studio and (planned) in our melonDS.
// duo_strength = how strong (0 = untouched). Change the numbers below to make your own grade.

#ifdef DUO_STAGE_POST
vec4 duo_post(vec2 uv) {
    vec4 src = duo_sample(uv);
    vec3 c = src.rgb;
    float l = duo_luma(c);
    c = mix(vec3(l), c, 1.18);                       // saturation
    c = c * vec3(1.08, 0.98, 0.86) + vec3(0.03, 0.015, 0.04) * (1.0 - l);   // warm, lifted shadows
    c = pow(max(c, 0.0), vec3(0.95));                // a touch brighter mid-tones
    vec2 d = uv - 0.5;
    c *= 1.0 - 0.55 * dot(d, d) * 1.6;               // vignette
    return vec4(mix(src.rgb, c, clamp(duo_strength, 0.0, 1.0)), src.a);
}
#endif
