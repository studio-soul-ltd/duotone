// Rim glow: edges facing away from the camera light up in duo_color, pulsing slowly.
//
// object only. duo_color = the glow's colour (white by default), duo_strength = how bright.
// Meant for one object at a time (a Pokémon in battle, a chosen NPC); on a whole map it makes
// every silhouette glow. In melonDS there is no per-object stage yet: see shaders/README.md.

#ifdef DUO_STAGE_OBJECT
vec4 duo_object(DuoFragment f) {
    vec4 c = duo_ds_colour(f);
    float rim = 1.0 - clamp(dot(f.normal, f.to_eye), 0.0, 1.0);
    rim = pow(rim, 2.5);
    float pulse = 0.75 + 0.25 * sin(duo_time * 2.4);
    vec3 glow = duo_color.rgb * vec3(0.55, 0.85, 1.0);
    c.rgb += glow * rim * pulse * duo_strength * 1.4;
    return c;
}
#endif
