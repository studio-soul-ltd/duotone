// The picture of a battle in a place of ours (docs/BATTLE_PLACES.md), once the place, the Pokémon and the
// effects are all in it: the frontend's BattlePlace.cpp. The place's own surfaces: battle_place_object.glsl.

#ifdef DUO_STAGE_WORLD
// The frontend's numbers (BattlePlace.cpp).
#define BEAMS duo_values[0].rgb        // the sunlight over the picture, linear
#define BEAMS_FROM duo_values[1].xyz   // where the sun stands

float duo_light_of(vec3 c) { return dot(c, vec3(0.30, 0.59, 0.11)); }

// No glow here: the lamp's light is the place's own. (The pass compiles this for every look.)
vec3 duo_glow_source(vec2 uv) { return vec3(0.0); }

// The sun over the picture's upper edge, on its side: a warm wash in soft beams. None once the camera turns from
// it, and less of it while a move darkens the place.
vec3 sunbeams(vec2 uv)
{
    vec3 sun = BEAMS_FROM * duo_camera;             // right, up, backward
    if (sun.z >= 0.0) return vec3(0.0);
    float x = 0.5 + 0.5 * duo_unproject.x * sun.x / (-sun.z * duo_depth_scale);
    vec2 off = uv - vec2(clamp(x, -0.1, 1.1), 1.06);
    float angle = atan(off.y, off.x * duo_aspect);
    float beam = 0.62 + 0.38 * sin(angle * 23.0 + 1.0) * sin(angle * 37.0);
    return BEAMS * duo_place_kept * beam * smoothstep(0.0, 0.3, -sun.z) * (0.10 + 0.16 * smoothstep(1.15, 0.1, length(off)));
}

// The same colours for the place and for who fights in it, so they belong together: violet in the shade, warm in the
// light, a little stronger; the brightest eased off, the picture's corners darker.
vec3 duo_world(DuoPixel p)
{
    vec3 c = pow(p.color, vec3(2.2)) + sunbeams(p.uv);
    float light = duo_light_of(c);
    c = mix(c * vec3(0.90, 0.88, 1.08), c * vec3(1.04, 1.00, 0.95), smoothstep(0.05, 0.50, light));
    c = max(mix(vec3(duo_light_of(c)), c, 1.12), 0.0);
    c = min(c, 0.78) + 0.22 * (1.0 - exp(-2.6 * max(c - 0.78, 0.0)));
    c *= 1.0 - 0.42 * smoothstep(0.42, 1.0, length((p.uv - 0.5) * vec2(1.5, 1.0)));
    return pow(c, vec3(1.0 / 2.2));
}
#endif
