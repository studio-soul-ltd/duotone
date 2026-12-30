// Unit tests of the analog stick / grid movement logic (IronStick.h, in the melonDS fork;
// docs/CONTROLLER.md). Built and run by tests/test_ironstick.py against IronStick.h at the pin:
//   c++ -std=c++17 -I third_party/melonDS/src/frontend/qt_sdl emulator/tests/ironstick_test.cpp
#include "IronStick.h"

#include <cmath>
#include <cstdio>
#include <string>

using namespace IronStick;

static int g_fail = 0;
#define CHECK(c) do { if (!(c)) { std::printf("FAIL line %d: %s\n", __LINE__, #c); g_fail++; } } while (0)

static void deadzone()
{
    Mapper m;
    CHECK(m.update(0.2f, 0, 0.25f) == None);           // inside the dead zone
    CHECK(m.update(0.15f, 0.15f, 0.25f) == None);      // radial: 0.21 < 0.25
    CHECK(m.update(0.3f, 0, 0.25f) == Right);
    CHECK(m.update(0.22f, 0, 0.25f) == Right);         // above 85% of it: still on
    CHECK(m.update(0.2f, 0, 0.25f) == None);           // below: released
    CHECK(m.update(0, -1, 0.25f) == Up);
    CHECK(m.update(0, 1, 0.25f) == Down);
    CHECK(m.update(-1, 0, 0.25f) == Left);
}

static void hysteresis()
{
    Mapper m;
    CHECK(m.update(1, 0, 0.25f) == Right);
    // swept round to the diagonal and a bit past it: stays Right
    for (float deg = 0; deg <= 52; deg += 1)
    {
        const float r = float(M_PI) * deg / 180;
        CHECK(m.update(std::cos(r), std::sin(r), 0.25f) == Right);
    }
    // clearly down now
    CHECK(m.update(std::cos(1.05f), std::sin(1.05f), 0.25f) == Down);   // ~60 degrees
    // and back across the diagonal: stays Down until x clearly wins
    for (float deg = 60; deg >= 38; deg -= 1)
    {
        const float r = float(M_PI) * deg / 180;
        CHECK(m.update(std::cos(r), std::sin(r), 0.25f) == Down);
    }
    CHECK(m.update(1, 0.2f, 0.25f) == Right);
    // a diagonal wobbling round 45 degrees never flickers
    Mapper w;
    int changes = 0, last = None;
    for (int i = 0; i < 200; i++)
    {
        const float a = float(M_PI) / 4 + 0.08f * std::sin(i * 0.7f);
        const int d = w.update(0.9f * std::cos(a), -0.9f * std::sin(a), 0.25f);
        if (last != None && d != last) changes++;
        last = d;
    }
    CHECK(changes == 0);
    // a fresh push on the exact diagonal takes the horizontal
    Mapper f;
    CHECK(f.update(0.7f, 0.7f, 0.25f) == Right);
}

static void bands()
{
    Mapper m;
    m.update(0.35f, 0, 0.25f);
    CHECK(m.band == Light);
    m.update(0.70f, 0, 0.25f);   // push 0.6: Walk
    CHECK(m.band == Walk);
    m.update(1.0f, 0, 0.25f);
    CHECK(m.band == Run);
    m.update(0.88f, 0, 0.25f);   // push 0.84: just under the line, inside the margin
    CHECK(m.band == Run);
    m.update(0.80f, 0, 0.25f);   // push 0.73
    CHECK(m.band == Walk);
    m.update(0.56f, 0, 0.25f);   // push 0.413: inside the margin of 0.45
    CHECK(m.band == Walk);
    m.update(0.50f, 0, 0.25f);   // push 0.333
    CHECK(m.band == Light);
}

// ---- the shaper -----------------------------------------------------------------------------

// A pretend game: 60 fps of emulated frames at `fps` real fps. The player turns the frame a new
// direction is pressed (facing another way); a press held TurnWalkFrames frames after a turn, or
// any press while facing that way, starts a step: GPos moves at once, the step takes 16 frames,
// then it stands (a direction still held starts the next step at once).
struct Game
{
    int facing = Down, gx = 10, gz = 10, stepLeft = 0, turnHeld = 0, steps = 0, turns = 0;
    int stepFrames = 16;        // a walk; a run = 8
    int idle = 0;               // frames stood still with a direction held, after the first step
    // dir = what the game gets, held = what the player holds (for `idle`)
    void frame(int dir, int held = None)
    {
        if (stepLeft > 0) { stepLeft--; return; }
        if (steps > 0 && held != None && held == facing) idle++;   // (taken back below if a step starts now)
        if (dir == None) { turnHeld = 0; return; }
        if (dir != facing) { facing = dir; turnHeld = 1; turns++; return; }
        if (turnHeld > 0 && turnHeld < Shaper::TurnWalkFrames) { turnHeld++; return; }
        turnHeld = 0;
        gx += dir == Right ? 1 : dir == Left ? -1 : 0;
        gz += dir == Down ? 1 : dir == Up ? -1 : 0;
        if (steps > 0) idle--;
        steps++;
        stepLeft = stepFrames - 1;
    }
};

struct Sim
{
    Shaper sh;
    Settings s;
    Game g;
    double t = 0;
    double fps;
    bool fast;
    bool slow = false;   // the shaper asked for the game's speed: the next frame comes 1/60 s later
    int slowFrames = 0;
    explicit Sim(double fps_) : fps(fps_), fast(fps_ > 75) {}
    // holds `dir` (real) for ms, as a stick (band) or the D-pad; frames as fast as fps
    void hold(int dir, double ms, bool stick = false, int band = Walk, int context = Field)
    {
        const double end = t + ms;
        while (t < end)
        {
            Input in;
            in.nowMs = t;
            in.dir = dir;
            in.stick = stick;
            in.band = band;
            in.fast = fast;
            in.context = context;
            in.facing = g.facing;
            in.posKnown = true;
            in.gx = g.gx;
            in.gz = g.gz;
            const Output out = sh.step(in, s);
            g.frame(out.dir, dir);
            slow = out.slow;
            if (slow) slowFrames++;
            t += 1000.0 / (slow ? 60.0 : fps);
        }
    }
};

static void tile_exact()
{
    for (double fps : {240.0, 1000.0})
    {
        // a short tap facing that way = one tile, whatever the speed
        Sim r(fps);
        r.g.facing = Right;
        r.hold(Right, 80);
        r.hold(None, 500);
        CHECK(r.g.steps == 1);
        // a short tap the other way = a turn only
        Sim t(fps);
        t.g.facing = Down;
        t.hold(Left, 120);   // (7.2 game frames: inside the turn)
        t.hold(None, 500);
        CHECK(t.g.facing == Left);
        CHECK(t.g.steps == 0);
        // a tap long enough (at the game's speed) to walk after turning = turn + one tile
        Sim tw(fps);
        tw.g.facing = Down;
        tw.hold(Left, 160);   // (9.6 game frames: past the turn)
        tw.hold(None, 500);
        CHECK(tw.g.steps == 1);
        // holding keeps walking: a 1 s hold at 4x (or Max) covers many tiles
        Sim h(fps);
        h.g.facing = Up;
        h.hold(Up, 1000);
        const int walked = h.g.steps;
        h.hold(None, 500);
        CHECK(walked > 8);
        CHECK(h.g.steps <= walked + 1);   // the release stops at the next tile
        // two taps = two tiles
        Sim two(fps);
        two.g.facing = Right;
        two.hold(Right, 70); two.hold(None, 150); two.hold(Right, 70); two.hold(None, 300);
        CHECK(two.g.steps == 2);
    }
    // a held walk / run in fast forward never stands still after its first step (it did for a
    // run: released during its 8 frames until the press counted as a hold; card 86cqny7k)
    for (double fps : {240.0, 1000.0})
        for (int frames : {16, 8})
        {
            Sim w(fps);
            w.g.facing = Right;
            w.g.stepFrames = frames;
            w.hold(Right, 800);
            CHECK(w.g.idle == 0);
            CHECK(w.g.steps > 3);
        }
    // changing direction while walking in fast forward keeps fast forward's speed (each turn ran
    // at the game's speed for HoldMs: a stutter, the lead's phone 2026-12-05), also with a quick
    // let-go between (a thumb rolling across the D-pad); a fresh tap later is still tile-exact
    for (double fps : {240.0, 1000.0})
    {
        Sim c(fps);
        c.g.facing = Right;
        c.hold(Right, 400);
        const int before = c.slowFrames, stepsBefore = c.g.steps;
        c.hold(Down, 400);
        c.hold(None, 40);
        c.hold(Left, 400);
        CHECK(c.slowFrames == before);
        CHECK(c.g.steps > stepsBefore + 4);
        c.hold(None, 500);
        const int s0 = c.g.steps;
        c.hold(Left, 70);
        c.hold(None, 300);
        CHECK(c.g.steps == s0 + 1);
    }
    // at the game's speed nothing changes: the D-pad goes straight through
    Sim n(60);
    n.g.facing = Right;
    n.hold(Right, 1000);
    CHECK(n.g.steps >= 3);
    // off in the settings: fast forward walks as it always did (a 100 ms tap at Max = many tiles)
    Sim off(1000);
    off.s.exactFF = false;
    off.g.facing = Right;
    off.hold(Right, 100);
    off.hold(None, 200);
    CHECK(off.g.steps > 3);
}

static void light_push()
{
    // a light push only turns, and does nothing when already facing that way
    Sim r(60);
    r.g.facing = Down;
    r.hold(Left, 1000, true, Light);
    CHECK(r.g.facing == Left);
    CHECK(r.g.steps == 0);
    r.hold(None, 100);
    r.hold(Left, 1000, true, Light);
    CHECK(r.g.steps == 0);
    // full push runs (B)
    Shaper sh;
    Settings s;
    Input in;
    in.context = Field; in.dir = Up; in.stick = true; in.band = Run; in.facing = Up;
    CHECK(sh.step(in, s).run);
    in.band = Walk;
    CHECK(!sh.step(in, s).run);
    s.strength = false;   // off: a light push walks, a full one doesn't run
    in.band = Light;
    CHECK(sh.step(in, s).dir == Up);
    in.band = Run;
    CHECK(!sh.step(in, s).run);
}

// menus: count the presses (rising edges) the game sees while a direction is held
static int menuPresses(double fps, double ms, bool stick, bool fast)
{
    Shaper sh;
    Settings s;
    int presses = 0, last = None;
    for (double t = 0; t < ms; t += 1000.0 / fps)
    {
        Input in;
        in.nowMs = t; in.dir = Down; in.stick = stick; in.fast = fast; in.context = Menu;
        const int d = sh.step(in, s).dir;
        if (d != None && last == None) presses++;
        last = d;
    }
    return presses;
}

static void menus()
{
    // held 1 s: a press at 0, then 300 ms, then every 90 ms: 0, 300, 390, ..., 930 = 9 presses,
    // at any speed
    for (double fps : {60.0, 240.0, 1000.0})
    {
        const int n = menuPresses(fps, 1000, true, fps > 75);
        CHECK(n >= 8 && n <= 9);
    }
    CHECK(menuPresses(1000, 1000, false, true) <= 9);   // the D-pad in fast forward too
    CHECK(menuPresses(1000, 250, false, true) == 1);
    // the D-pad at the game's speed: straight through (one long press)
    CHECK(menuPresses(60, 1000, false, false) == 1);
}

// a controller on Android: key codes -> bits, bits + hat -> DS keys (by place / by letter), flat
static void android_pad()
{
    const uint32_t A = 1u << 0, B = 1u << 1, Sel = 1u << 2, Start = 1u << 3, R = 1u << 8, L = 1u << 9, X = 1u << 10, Y = 1u << 11;
    CHECK(PadKeyBit(96) == PadSouth && PadKeyBit(97) == PadEast && PadKeyBit(99) == PadWest && PadKeyBit(100) == PadNorth);
    CHECK(PadKeyBit(4) == 0);    // KEYCODE_BACK: not ours
    CHECK(PadKeyBit(24) == 0);   // volume up
    // by place (default): the right face button is the DS's A, the bottom one B
    CHECK(PadToDS(PadEast, 0, 0, false) == A);
    CHECK(PadToDS(PadSouth, 0, 0, false) == B);
    CHECK(PadToDS(PadNorth, 0, 0, false) == X);
    CHECK(PadToDS(PadWest, 0, 0, false) == Y);
    // by letter
    CHECK(PadToDS(PadSouth, 0, 0, true) == A);
    CHECK(PadToDS(PadEast, 0, 0, true) == B);
    CHECK(PadToDS(PadWest, 0, 0, true) == X);
    CHECK(PadToDS(PadNorth, 0, 0, true) == Y);
    CHECK(PadToDS(PadL1 | PadR1 | PadStart | PadSelect, 0, 0, false) == (L | R | Start | Sel));
    CHECK(PadToDS(PadL2 | PadR2 | PadThumbR | PadMode, 0, 0, false) == 0);   // (our menus / fast forward, not DS keys)
    // the D-pad as keys or as the hat
    CHECK(PadToDS(PadUp, 0, 0, false) == DirBit(Up));
    CHECK(PadToDS(0, 1, 0, false) == DirBit(Right));
    CHECK(PadToDS(0, -1, 0, false) == DirBit(Left));
    CHECK(PadToDS(0, 0, -1, false) == DirBit(Up));
    CHECK(PadToDS(0, 0, 1, false) == DirBit(Down));
    CHECK(PadToDS(0, 0.3f, 0, false) == 0);
    // the device's flat area
    CHECK(PadFlat(0.03f, 0.05f) == 0);
    CHECK(PadFlat(-0.05f, 0.05f) == 0);
    CHECK(PadFlat(0.4f, 0.05f) == 0.4f);
    CHECK(PadFlat(1.2f, 0.05f) == 1.f);
    // a stick handed over this way walks the same as the PC's (the mapper takes the values)
    Mapper m;
    CHECK(m.update(PadFlat(0.9f, 0.04f), PadFlat(0.02f, 0.04f), 0.25f) == Right);
}

// the phone's on-screen stick (IronStick::TouchStick): floating starts at rest where the finger
// lands, but its centre stays within HomeLeash radii of home (the D-pad's place); the drawn base
// stays whole on the screen; a fixed one is pushed by an off-centre landing; past the radius
// neither centre moves (the value clamps at 1); through the mapper it walks / runs
static bool near(float a, float b) { return std::fabs(a - b) < 1e-3f; }

static void touch_stick()
{
    // a 900 x 405 landscape window: radius 60, home (the D-pad's place) at 77, 250, the drawn
    // base's centre kept within 62..838 x 62..343
    const float R = 60, HX = 77, HY = 250, leash = TouchStick::HomeLeash * R;
    auto floating = [&](TouchStick& t, int id, float px, float py) { t.start(id, px, py, R, true, HX, HY, 62, 62, 838, 343); };
    TouchStick t;
    // landing at home: at rest, centre and base at home
    floating(t, 3, HX, HY);
    CHECK(t.active && t.finger == 3 && t.x == 0 && t.y == 0 && t.ox == HX && t.bx == HX && t.by == HY);
    CHECK(t.r == R && t.hx == HX && t.hy == HY && near(t.leash, leash));
    t.end();
    CHECK(!t.active && t.finger == -1 && t.x == 0);
    // landing within the leash: at rest, base = the landing point
    floating(t, 3, 150, 200);
    CHECK(t.x == 0 && t.y == 0 && t.ox == 150 && t.bx == 150 && t.by == 200);
    t.move(180, 200);
    CHECK(near(t.x, 0.5f) && t.y == 0);
    // past the radius: value 1 that way, the centre stays where it landed
    t.move(800, 200);
    CHECK(near(t.x, 1) && near(t.y, 0) && t.ox == 150 && t.oy == 200 && t.bx == 150);
    t.move(150, 404);   // a long drag down: still put, full push down
    CHECK(near(t.y, 1) && near(t.x, 0) && t.ox == 150 && t.oy == 200);
    t.move(180, 200);   // back in: reacts at once
    CHECK(near(t.x, 0.5f) && near(t.y, 0));
    t.end();
    // landing past the leash to the right: centre at the leash's edge, already pushing right fully
    floating(t, 1, 450, HY);
    CHECK(near(t.ox, HX + leash) && near(t.oy, HY) && near(t.bx, HX + leash) && near(t.x, 1) && near(t.y, 0));
    t.move(HX + leash, HY);   // the thumb moves onto the centre: at rest
    CHECK(near(t.x, 0) && near(t.y, 0));
    t.end();
    // landing at the screen's bottom-left corner: the centre on the leash towards it, the drawn
    // base moved in to stay whole on the screen; the push points from the centre to the finger
    floating(t, 1, 0, 404);
    {
        const float dx = 0 - HX, dy = 404 - HY, d = std::sqrt(dx * dx + dy * dy);
        CHECK(d > leash);
        CHECK(near(t.ox, HX + dx * leash / d) && near(t.oy, HY + dy * leash / d));
        const float ddx = 0 - t.ox, ddy = 404 - t.oy, dd = std::sqrt(ddx * ddx + ddy * ddy);
        CHECK(dd < R && near(t.x, ddx / R) && near(t.y, ddy / R));
        CHECK(t.bx >= 62 && t.bx <= 838 && t.by >= 62 && t.by <= 343 && near(t.by, 343));
    }
    t.end();
    // floating at the screen's edge within the leash: drawn moved in, but still at rest
    floating(t, 1, 30, 330);
    CHECK(t.x == 0 && t.y == 0 && t.bx == 62 && t.by == 330 && t.ox == 30);
    t.move(30, 300);
    CHECK(near(t.y, -0.5f));
    // fixed: home is the centre; an off-centre landing already pushes; clamped
    t.start(2, 107, 250, R, false, HX, HY, 62, 62, 838, 343);
    CHECK(t.bx == HX && near(t.x, 0.5f) && t.leash == 0);
    t.move(77, 400);
    CHECK(near(t.y, 1) && t.ox == HX && t.oy == HY);
    // through the mapper: a full push runs, a small one turns, inside the dead zone nothing
    Mapper m;
    CHECK(m.update(t.x, t.y, 0.25f) == Down && m.band == Run);
    Mapper m2;
    t.move(77 + 20, 250);   // 0.33: past the 0.25 dead zone, light
    CHECK(m2.update(t.x, t.y, 0.25f) == Right && m2.band == Light);
    Mapper m3;
    t.move(77 + 10, 250);   // 0.17: at rest
    CHECK(m3.update(t.x, t.y, 0.25f) == None);
}

// the stick that doesn't walk, as a page scrolls with it
static void scroll_push()
{
    CHECK(ScrollPush(0, 0.2f, 0.25f) == 0 && ScrollPush(0, -0.25f, 0.25f) == 0);   // at rest
    CHECK(near(ScrollPush(0, 1, 0.25f), 1) && near(ScrollPush(0, -1, 0.25f), -1));
    CHECK(near(ScrollPush(0, 0.625f, 0.25f), 0.5f));                               // from 0 at the dead zone's edge
    CHECK(ScrollPush(0.9f, 0.5f, 0.25f) == 0 && ScrollPush(0.4f, 0.5f, 0.25f) > 0);   // further sideways: nothing
}

int main()
{
    deadzone();
    hysteresis();
    bands();
    tile_exact();
    light_push();
    menus();
    android_pad();
    touch_stick();
    scroll_push();
    if (g_fail) { std::printf("%d failed\n", g_fail); return 1; }
    std::printf("ok\n");
    return 0;
}
