// Wobble: the world sways like heat haze or a dream sequence (vertex) and the screen ripples (post).
//
// vertex: every corner moves sideways by a wave over its height and position; post: a slow
//         ripple across the screen. duo_strength scales both (0 = still).
// In melonDS only the post ripple applies (the DS's 3D vertices aren't ours to move there).

#ifdef DUO_STAGE_VERTEX
void duo_vertex(inout DuoVertex v) {
    float w = sin(duo_time * 2.0 + v.position.x * 0.02 + v.position.z * 0.013);
    float h = max(v.position.y, 0.0);
    v.position.x += w * (2.0 + h * 0.08) * duo_strength;
    v.position.z += cos(duo_time * 1.7 + v.position.x * 0.017) * (1.5 + h * 0.05) * duo_strength;
}
#endif

#ifdef DUO_STAGE_POST
vec4 duo_post(vec2 uv) {
    vec2 o = vec2(sin(uv.y * 28.0 + duo_time * 3.0), cos(uv.x * 22.0 + duo_time * 2.3)) * 0.0025 * duo_strength;
    return duo_sample(uv + o);
}
#endif
