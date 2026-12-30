// The light of the place where a Pokemon Mega Evolves: in the 3D world, by where each pixel stands (docs/MEGA_SCENE.md).
//
// world pass only (melonDS MegaWorld.cpp): duo_values[0] = the scene's clock in seconds (0 the charge begins, 3.2 the
// burst), the look, how much of it there is; duo_values[1] = where the Pokemon stands, how high over it the light's
// middle is. The looks:
// 1 dark rims (the battle effects are off), 2 and coloured light, 3 and a lens, shafts of light, dust and near rocks.
// Lengths are tools/data/mega_place.py's.
//
// The place is lit before the ribbons, rings and rays are drawn over it (duo_place), so they keep their own colours.

#ifdef DUO_STAGE_WORLD

const float MW_BURST = 3.2, MW_SKY = 80.0;
const float MW_CLOSED = 1.75;                         // the glass is shut (src/code/mega/stone.h: between Close + 32 and Rock)
const vec2 MW_SIGN = vec2(0.5, 0.18);                // the sign's middle in the picture, from the top (src/code/mega/sign.cpp SignHeight)
const vec3 MW_MIDDLE = vec3(0.0, 0.0, 5.449);        // of the rock and all round it (STANDS)
const vec3 MW_PLANET = vec3(3.977, 17.0, 81.345);    // STANDS + at(3 degrees, 76, 17)

float mw_clock() { return duo_values[0].x; }
bool mw_has(float look) { return duo_values[0].y > look - 0.5; }
vec3 mw_stands() { return duo_values[1].xyz; }
float mw_past() { return mw_clock() - MW_BURST; }

// the sprite, the stone and what flies round it lie at the front of the depth buffer; the place doesn't
bool duo_is_place(float depth) { return depth >= 0.5; }

// what gives light itself: the ribbons, cracks and sign, not the place's own colours
float mw_shines(vec3 c)
{
    float high = max(c.r, max(c.g, c.b)), low = min(c.r, min(c.g, c.b));
    return max(smoothstep(0.62, 0.86, high), smoothstep(0.42, 0.7, low));
}

// The middle of the light: the ribbons and the stone at the Pokemon's height, the sign higher up as it leaves.
vec3 mw_light_at() { return mw_stands() + vec3(0.0, duo_values[1].w, 0.0); }

// Its colour times its strength.
vec3 mw_light()
{
    float t = mw_clock(), past = mw_past();
    if (past < 0.0)
    {
        vec3 ribbons = vec3(0.45, 0.85, 1.0) * (0.75 + 0.12 * sin(t * 9.0)) * smoothstep(-0.5, 0.3, t);
        vec3 glass = vec3(0.8, 0.6, 1.0) * 0.85;
        // the cracks, each opening with a leap of light
        float heat = smoothstep(1.9, 3.15, t);
        vec3 cracks = mix(vec3(1.0, 0.58, 0.22), vec3(1.0, 0.86, 0.62), heat) * (0.35 + 1.75 * heat * heat) * (1.0 + 0.12 * sin(t * 37.0) * heat);
        return mix(mix(ribbons, glass, smoothstep(0.9, 1.4, t)), cracks, smoothstep(1.75, 2.1, t));
    }
    vec3 flash = vec3(1.0, 0.93, 0.98) * 3.4 * exp(-past * 3.6);
    vec3 sign_ = vec3(0.3, 0.95, 0.85) * 1.5 * smoothstep(0.1, 0.4, past) * (1.0 - smoothstep(1.6, 2.2, past));
    vec3 flame = vec3(0.42, 0.68, 1.0) * (1.75 + 0.07 * sin(past * 11.0) + 0.05 * sin(past * 17.3)) * smoothstep(0.6, 1.8, past);
    return flash + sign_ + flame;
}

// A colour made darker keeps its hue; the DS's flat purple goes to a deep blue on the way.
vec3 mw_darker(vec3 c, float light)
{
    vec3 cold = duo_luma(c) * vec3(0.55, 0.5, 1.15);
    return mix(cold, c, 0.45 + 0.55 * min(light, 1.0)) * light;
}

// The place at a pixel, lit.
vec3 mw_place(DuoPixel p)
{
    vec3 c = p.color, world = p.world, from = world - MW_MIDDLE;
    float away = length(from), flat_ = length(world.xz - mw_stands().xz);
    bool sky = away > MW_SKY && length(world - MW_PLANET) > 34.0;
    bool rock = away < 24.0;
    vec3 to = mw_light_at() - world;
    float reach = length(to);
    vec3 light = mw_light();
    float strong = max(light.r, max(light.g, light.b));

    // A: a pool of light on the rock, and night beyond it
    float pool = rock ? mix(0.16, 1.12, exp(-flat_ * flat_ / 95.0)) : 0.0;
    float beyond = sky ? 0.27 + 0.20 * smoothstep(0.0, 0.5, dot(normalize(from), normalize(MW_PLANET - MW_MIDDLE)) - 0.3) : 0.36;
    float lit = rock ? pool : beyond;
    if (!mw_has(2.0)) return mw_darker(c, lit) + (sky ? vec3(0.0) : vec3(0.012, 0.008, 0.035) * smoothstep(20.0, 80.0, away));

    vec3 base = mw_darker(c, lit * 0.62);
    if (sky)
    {
        // the nebula answers behind the light, faintly; the stars stay
        float star = smoothstep(0.42, 0.7, duo_luma(c));
        return base + c * light * 0.10 + c * star * 0.5;
    }
    vec3 n = duo_normal_at(p.uv, min(duo_depth_at(p.uv), 0.9999));
    vec3 way = to / reach, eye = normalize(duo_camera_pos - world);
    float facing = max(dot(n, way), 0.0);
    vec3 albedo = pow(max(c, vec3(0.0)), vec3(0.8)) * 1.35;
    if (rock)
    {
        float fall = 1.0 / (1.0 + reach * reach / 70.0);
        vec3 h = normalize(way + eye);
        float gleam = pow(max(dot(n, h), 0.0), 26.0) * smoothstep(0.12, 0.5, duo_luma(c));
        vec3 got = light * (facing * 0.8 + 0.2) * fall * 2.6;
        got *= 1.7 / (1.7 + max(got.r, max(got.g, got.b)));
        vec3 out_ = base * 0.75 + albedo * got * 1.25 + light * gleam * fall * 0.35;
        // under it, where no light comes: it stands on the ground
        float under = exp(-flat_ * flat_ / 7.5);
        out_ *= (0.22 + 0.78 * exp(-flat_ * flat_ / 120.0)) * (1.0 - 0.62 * under * (1.0 - smoothstep(1.2, 3.4, strong)));
        return out_ * 0.72 / max(0.72, max(out_.r, max(out_.g, out_.b)));     // (brighter, and the last stage's glow burns it out)
    }
    // the rocks and planets: the light catches the sides turned to it, and their rims
    bool planet = away > 55.0;
    float edge = pow(1.0 - max(dot(n, eye), 0.0), 3.0);
    float fall = planet ? 0.30 : 1.0 / (1.0 + reach * reach / 900.0);
    vec3 star_ = vec3(0.42, 0.34, 0.8) * max(dot(n, normalize(vec3(-0.7, 0.6, -0.5))), 0.0) * 0.22;
    if (planet) star_ = vec3(1.0, 0.8, 0.72) * pow(max(dot(n, normalize(vec3(0.75, 0.62, -0.1))), 0.0), 1.6) * 0.95;
    return base * 0.7 + albedo * (light * facing * fall * (planet ? 0.5 : 1.5) + star_) + light * edge * fall * (planet ? 0.34 : 0.5);
}

// ... with the stars as they are.
vec3 mw_lit(DuoPixel p) { return mix(mw_place(p), p.color, mw_shines(p.color)); }

// The lens: how far a point is out of focus, 0..1, and the disc it becomes.
float mw_far(float away) { return smoothstep(50.0, 95.0, away); }
float duo_lens(vec2 uv)
{
    float depth = duo_depth_at(uv);
    return 0.004 + 0.012 * (duo_is_place(depth) ? mw_far(duo_distance_of(min(depth, 0.9999))) : 1.0);
}
vec4 duo_far(DuoPixel p) { return p.distance < 52.0 ? vec4(0.0) : vec4(mw_lit(p), 1.0); }

vec3 duo_place(DuoPixel p)
{
    // all white, the way in: it stays white
    float white = smoothstep(0.93, 1.0, min(p.color.r, min(p.color.g, p.color.b)));
    float blurred = 0.0;
    vec4 far_ = vec4(0.0);
    if (mw_has(3.0))
    {
        far_ = duo_far_at(p.uv);
        blurred = smoothstep(50.0, 58.0, p.distance) * step(0.02, far_.a);
    }
    vec3 lit = blurred < 1.0 ? mw_lit(p) : vec3(0.0);
    lit = mix(lit, mix(far_.rgb, p.color, mw_shines(p.color)), blurred);
    return mix(p.color, lit, duo_values[0].z * (1.0 - white));
}

// How much of the Key Stone's burst is still in the place: 1 as its white opens, 0 as the charge begins.
float mw_arrival() { return 1.0 - smoothstep(-0.45, 0.0, mw_clock()); }

// How much of what is bright still spreads over the Pokemon: all of it until the burst, then less and less.
float mw_over() { return exp(-max(mw_past(), 0.0) * 2.2); }

// How much of the sign's light is at uv, `reach` screen heights round it.
float mw_sign(vec2 uv, float reach)
{
    float past = mw_past();
    return step(0.0, past) * (1.0 - smoothstep(1.6, 2.2, past))
         * (1.0 - smoothstep(reach * 0.7, reach, length((uv - MW_SIGN) * vec2(duo_aspect, 1.0))));
}

// How much of a colour at uv spreads over everything, the Pokemon too. Its own bright colours shouldn't, so what counts
// goes by what is on the screen: anything bright on the way in and while the stone hides the Pokemon; what is nearly
// white under the ribbons and the glass, and after the burst; and the sign.
float mw_spreads(vec3 c, vec2 uv)
{
    float pale = smoothstep(0.52, 0.85, min(c.r, min(c.g, c.b))), any_ = smoothstep(0.72, 0.95, max(c.r, max(c.g, c.b)));
    float all_ = max(smoothstep(MW_CLOSED - 0.2, MW_CLOSED, mw_clock()), 0.8 * mw_arrival()) * step(mw_past(), 0.0);
    return max(mix(pale, any_, all_) * mw_over(), any_ * mw_sign(uv, 0.17));
}

// The last of the light, over the finished picture: what spreads, hotter as the stone fills, and on the way in every
// colour of the burst from the picture's edges, going as the energy leaves them for the Pokemon.
vec3 mw_spread_over(vec3 c, vec2 uv, float much)
{
    float heat = smoothstep(MW_CLOSED, MW_BURST, mw_clock()) * step(mw_past(), 0.0);
    vec3 glow = duo_glow_at(uv, vec3(0.2, 0.2, 0.65)) * (1.0 + 0.9 * heat) * max(mw_over(), mw_sign(uv, 0.34));
    vec2 off = vec2(uv.x - 0.5, 0.5 - uv.y) * vec2(duo_aspect, 1.0);
    vec3 hue = 0.5 + 0.5 * cos(6.2832 * (atan(off.y, off.x) / 6.2832 - mw_clock() * 0.5 + vec3(0.0, 0.333, 0.667)));
    glow += hue * smoothstep(0.25, 0.95, length(off)) * 0.55 * mw_arrival();
    return 1.0 - (1.0 - c) * (1.0 - clamp(glow * much, 0.0, 1.0));
}

// What the blurred light is made of: what shines.
vec3 duo_glow_source(vec2 uv)
{
    vec3 c = duo_scene_at(uv);
    float depth = duo_depth_at(uv);
    float s = mw_shines(c);
    // the sprite's own pale skin doesn't glow
    if (!duo_is_place(depth)) s *= smoothstep(0.75, 0.98, min(c.r, min(c.g, c.b)) + 0.25 * step(0.05, mw_past()) * smoothstep(0.55, 0.95, c.b - c.r));
    // (the marks on the ground under the stone: they are lit, they don't light)
    else if (length(duo_world_at(uv, min(depth, 0.9999)) - MW_MIDDLE) < 24.0) s *= 0.4;
    return c * max(s * s, mw_spreads(c, uv));
}

// Shafts of light out of the middle, cut by what stands in the way.
float mw_shafts(vec2 uv)
{
    vec2 on = (duo_project(mw_light_at()).xy - uv) / 16.0, here = uv + on * 0.5;
    float sum = 0.0, weight = 1.0;
    for (int i = 0; i < 16; i++)
    {
        sum += duo_luma(texture(DuoGlowTex0, here).rgb) * (1.0 - mw_sign(here, 0.22)) * weight;   // (the sign throws none)
        weight *= 0.938;
        here += on;
    }
    return sum / 10.5;
}

float duo_air(vec2 uv) { return mw_shafts(uv); }

// Dust in the air round the stone (MegaWorld.cpp addDust), lit by it; hidden behind who stands before it.
vec3 duo_speck(vec2 uv, float distance)
{
    bool hidden = distance > duo_project(mw_stands()).z && !duo_is_place(duo_depth_at(uv));
    return hidden ? vec3(0.0) : mw_light();
}

// A rock going by right before the lens: dark, out of focus, its edge catching the light.
vec4 mw_near_rock(vec2 uv, vec2 at, float size, float seed)
{
    vec2 off = (uv - at) * vec2(duo_aspect, 1.0);
    if (dot(off, off) > size * size * 2.0) return vec4(0.0);
    float d = -1.0;
    for (int i = 0; i < 6; i++)
    {
        float a = float(i) * 1.0472 + seed + 0.35 * sin(float(i) * 2.7 + seed);
        d = max(d, dot(off, vec2(cos(a), sin(a))) - size * (0.86 + 0.18 * sin(float(i) * 4.1 + seed)));
    }
    float cover = 1.0 - smoothstep(-0.09, 0.09, d);
    vec2 to = normalize((vec2(0.5) - at) * vec2(duo_aspect, 1.0));
    float lit = smoothstep(-0.10, 0.02, d) * max(dot(normalize(off), to), 0.0);
    return vec4(vec3(0.020, 0.014, 0.045) + mw_light() * lit * 0.07, cover * 0.97);
}

// The picture, whose place is lit already.
vec3 duo_world(DuoPixel p)
{
    float much = duo_values[0].z;
    if (much <= 0.0) return p.color;
    bool front = !duo_is_place(duo_depth_at(p.uv));
    vec2 wide = (p.uv - 0.5) * vec2(duo_aspect, 1.0);
    vec3 light = mw_light(), out_ = p.color;
    // all white, the way in and the burst: it stays white
    float least = min(p.color.r, min(p.color.g, p.color.b)), white = smoothstep(0.93, 1.0, least);
    float past = mw_past();

    if (mw_has(2.0))
    {
        if (front)
        {
            // the sprite against the light: its edge towards the glow behind it, one of its own pixels wide
            vec2 px = vec2(1.0 / 256.0 / (duo_aspect / 1.3333), 1.0 / 192.0);
            float open = 0.0;
            for (int i = 0; i < 4; i++)
            {
                vec2 way = i == 0 ? vec2(1, 0) : i == 1 ? vec2(-1, 0) : i == 2 ? vec2(0, -1) : vec2(0, 1);
                open += duo_is_place(duo_depth_at(p.uv + way * px)) ? (i == 3 ? 0.3 : 1.0) : 0.0;
            }
            out_ = p.color * mix(vec3(0.93), vec3(1.0) + light * 0.06, 0.6) + light * min(open, 1.0) * 0.30 * (0.4 + duo_luma(p.color));
        }
        vec3 glow = min(duo_glow_at(p.uv, vec3(0.20, 0.38, 0.75)), vec3(1.0));
        float burst = smoothstep(0.0, 0.1, past) * (1.0 - smoothstep(1.2, 1.8, past));
        out_ += glow * (vec3(1.0) - min(out_, vec3(1.0))) * (front ? 0.22 : mix(0.95, 0.5, burst));
        vec4 air = mw_has(3.0) ? duo_air_at(p.uv) : vec4(0.0);
        out_ += light * air.a * (front ? 0.04 : 0.60) * (vec3(1.0) - 0.8 * min(out_, vec3(1.0)));
        // the air round it glows
        vec2 off = (p.uv - duo_project(mw_light_at()).xy) * vec2(duo_aspect, 1.0);
        if (!front) out_ += light * 0.17 * exp(-dot(off, off) * 11.0) * (vec3(1.0) - 0.8 * min(out_, vec3(1.0)));
        out_ += air.rgb;
    }

    if (mw_has(3.0))
    {
        // the camera drifts, and what is near goes by fastest (not before the burst's white: it is all light)
        float go = past < 0.0 ? mw_clock() : past * 1.3 + 0.6;
        float there = (1.0 - smoothstep(-0.25, -0.05, past) * (1.0 - smoothstep(0.35, 0.8, past))) * (1.0 - smoothstep(0.6, 0.85, least));
        vec4 a = mw_near_rock(p.uv, vec2(-0.05 + go * 0.020, 1.05 - go * 0.010), 0.24, 1.0);
        vec4 b = mw_near_rock(p.uv, vec2(1.04 - go * 0.016, -0.02 + go * 0.010), 0.19, 4.0);
        out_ = mix(out_, a.rgb, a.a * there);
        out_ = mix(out_, b.rgb, b.a * there);
    }
    // the eye, blinded by the burst and used to it again
    if (mw_has(2.0)) out_ *= 1.0 + 0.9 * step(0.0, past) * exp(-past * 5.0) - 0.16 * smoothstep(0.25, 0.6, past) * (1.0 - smoothstep(0.6, 1.4, past));

    // the last of it: the lens's own dark corners
    float corner = smoothstep(0.45, 1.05, length(wide * vec2(0.86, 1.0)));
    if (!front) out_ *= 1.0 - (mw_has(2.0) ? 0.55 : 0.42) * corner * (1.0 - 0.7 * mw_shines(p.color));
    // brights roll off, so colours keep under strong light
    vec3 over = max(out_ - 0.8, vec3(0.0));
    out_ = min(out_, vec3(0.8)) + 0.2 * (1.0 - exp(-over * 5.0));
    out_ = mix(p.color, max(out_, vec3(0.0)), much * (1.0 - white));
    return mw_has(2.0) ? mw_spread_over(out_, p.uv, much) : out_;
}
#endif
