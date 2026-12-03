// DS look: the DS colour, gentle banded light for shape, optional fog, and an edge-marking outline.
//
// object: the DS's own colour (duo_ds_colour: texture x vertex colour, decal, alpha), then a
//         two-band directional shade (duo_strength = how much; 0 = exactly the DS colour), then
//         fog when the host turns it on (duo_fog_color.a), then rounded to the DS's RGB555.
// post:   dark outlines where the depth jumps, like the DS's edge marking (which outlines each
//         polygon ID's silhouette). Only where the host has the depth (DUO_HAS_DEPTH): in melonDS
//         the game's own edge marking already does this, so the post hook does nothing there.

#ifdef DUO_STAGE_OBJECT
vec4 duo_object(DuoFragment f) {
    vec4 c = duo_ds_colour(f);
    float k = max(dot(f.face_normal, normalize(vec3(0.35, 1.0, 0.55))), 0.0);
    float shade = mix(1.0, 0.72 + 0.28 * duo_bands(k, 3.0), clamp(duo_strength, 0.0, 1.0) * 0.6);
    c.rgb *= shade;
    c.rgb = duo_apply_fog(c.rgb, f.distance, duo_fog_color, duo_fog_range);
    c.rgb = duo_rgb555(c.rgb);
    return c;
}
#endif

#ifdef DUO_STAGE_POST
vec4 duo_post(vec2 uv) {
    vec4 c = duo_sample(uv);
#ifdef DUO_HAS_DEPTH
    vec2 px = 1.0 / duo_scene_size;
    float d = duo_depth_at(uv);
    float jump = 0.0;
    // the DS marks a pixel when a neighbour is a different polygon *in front of* the background
    // behind it; with depth only, mark the nearer side of a big depth step
    jump = max(jump, duo_depth_at(uv + vec2(px.x, 0.0)) - d);
    jump = max(jump, duo_depth_at(uv - vec2(px.x, 0.0)) - d);
    jump = max(jump, duo_depth_at(uv + vec2(0.0, px.y)) - d);
    jump = max(jump, duo_depth_at(uv - vec2(0.0, px.y)) - d);
    float edge = step(0.06 * d + 6.0, jump);
    c.rgb = mix(c.rgb, c.rgb * 0.25, edge * 0.85);
#endif
    return c;
}
#endif
