"""Checks of the player build (make release; docs/RELEASE.md). Each mode exits 1 with what's wrong.

    python tools/release/check.py bundle DIR [--dev-art] [--developer]   the app's own files (tools/release/bundle.sh)
    python tools/release/check.py apk APK [--release]      an APK's files: the bundle rules, nothing ROM-made
                                                           (--release: the bundle must be there, no developer tools in our library; with a bundle,
                                                           its notices name every lib/*.so and linked crate)
    python tools/release/check.py app APP [--run]          a packaged player app (Mac .app / a folder):
                                                           its bundle, no developer tools in the program,
                                                           a Mac .app: Duotone's bundle id (BUNDLE_ID),
                                                           every library inside it, signed
                                                           (mac_problems), every library / plugin and linked
                                                           Rust crate in its notices; --run: started with IRON_CONTROL=1,
                                                           nothing listens; on a Mac with /opt/homebrew and
                                                           /usr/local unreadable, nothing loaded from outside
    python tools/release/check.py win DIR|ZIP [--run]      the Windows player build (tools/release/windows_release.sh):
                                                           a zip is unpacked into a clean folder first; its bundle,
                                                           no developer tools or build machine paths in the exe,
                                                           only our Qt plugins, every DLL any file imports there
                                                           or Windows' own (win_problems); --run (on Windows):
                                                           started with only Windows on the PATH, IRON_CONTROL=1
                                                           opens nothing, modules only from the folder / Windows,
                                                           then a first start (first_start_test.py --app)
    python tools/release/check.py rom ROM                  a release ROM: the dev rooms left out, the build switches
                                                           it should have, none on for players unless
                                                           named in DUOTONE_SHIP (unshipped_switches)
    python tools/release/check.py switches                 only that last check, on this build's switches
                                                           (release.sh runs it before anything is built)
    python tools/release/check.py patch PATCH             a Duotone.bps: made with the text recipe and, when
                                                           the base ROM is here, none of the game's own text
                                                           lines in it (official_text.py; every bundle check
                                                           above runs this on its Duotone.bps too)

app, win and apk --release need DUOTONE_VERSION: the program must carry that version (version_problems).

Why: a player's package must carry nothing of Nintendo's (docs/legal/never-ship.md: the game and
its files are made on the player's device from their own Black 2) and none of our test tools
(Kanban ca1ft9fd: the control port, test battles, dev rooms, Jump here, frame capture, video).
"""

from __future__ import annotations

import json
import os
import re
import socket
import struct
import subprocess
import sys
import time
import zipfile
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))  # the repository root: imports are `tools.…`

from tools.release import account_service

ROOT = Path(__file__).resolve().parents[2]

# A bundle may hold only these (paths relative to it, "/" separators)
BUNDLE_ALLOWED = [
    r"Duotone\.bps",
    r"VERSION",
    r"shaders/[\w./-]+\.glsl",
    r"shaders/world_look\.json",  # (the world effects' numbers)
    r"shaders/surfaces\.json",  # (which of the game's textures are water: names only)
    r"shaders/room_lights\.json",  # (where the game's rooms have windows)
    r"opening/[\w-]+\.json",
    r"assets/[\w-]+\.(ttf|otf)",
    r"assets/OFL-[\w-]+\.txt",
    r"assets/logos/duotone\.png",
    r"assets/pads/pad-(xbox|ps|switch)-[a-z0-9]+\.png",  # (controller buttons, CC0: docs/legal/permission.md)
    r"engine-data/[\w./-]+",
    r"THIRD_PARTY_NOTICES\.txt",
    r"credits\.json",
    r"LICENSES/[\w./+-]+",
    r"report_url\.txt",  # the crash report service's address (DUOTONE_REPORT_URL; docs/CRASH_REPORTS.md)
    r"account_service\.txt",  # the account service's addresses (DUOTONE_ACCOUNT_SERVICE; docs/RELEASE.md)
]
DEV_ART = [r"assets/portraits/[\w.-]+\.png", r"assets/pokemon/[\w.-]+\.png"]
# never, anywhere in a package: made from a ROM (or a ROM), or a player's save and its store files
# (tools/save_files.py)
ROM_MADE = re.compile(
    r"(\.nds$|\.sav$|\.pocket(\.|$)|battle_data\.tsv|(^|/)(icons|item_icons|type_icons|kyurem)/|\.bin$|\.gltf$|cry\.wav)",
    re.IGNORECASE,
)

# What a feature for players looks for in its bundle (without it the feature is there and does nothing)
BUNDLE_NEEDED = ["shaders/battle_place.glsl", "shaders/battle_place_object.glsl"]  # (docs/BATTLE_PLACES.md)
# ... and a word of its own in the player's program: it is in this build, not only in a developer's
PLAYER_STRINGS = {"3D battle backgrounds": "the Options' row (docs/BATTLE_PLACES.md)"}

# Words only the developer's tools hold (IronControl.cpp's command names and our test-only labels):
# none may be in the player's program
DEV_STRINGS = [
    b"record_start",
    b"boost_party",
    b"test_wild",
    b"panel_click",
    b"IRON_CONTROL_PORT",
    b"watch_hits",
    b"new_game_pick",
    b"team_preview_pick",
    b"window_size",
    # (Kanban or7jnakx, 2026-12-03) more of the control port's commands, the dev room's command, the
    # developer switch and the engine row of Settings -> Game: only in a developer's program
    b"grow_party",
    b"panel_pad",
    b"menu_act",
    b"hp_box_size",
    b"engine_selftest",
    b"test_menu_close",
    b"dev_room",
    b"IRON_DEV",
    b"IRON_AFFIX_TEST",
    # (the affix items' drops, 2026-12-23) every wild Pokemon that may drop one drops it
    b"IRON_CURRENCY_TEST",
    # (Kanban ue3bgut7, 2026-12-07) the engine's fixed-seed test switch
    b"IRON_ENGINE_TEST_SEED",
    # (Kanban cjvu204r, 2026-12-18) a dungeon run's forced roll (RunLink.cpp)
    b"IRON_RUN_TEST_ROLL",
    # (docs/RIFTS_PLAN.md branch 5) the Rifts' day of a developer's choice (RiftLink.cpp)
    b"IRON_RIFT_DAY",
    # (Kanban 2awoitaf) a new game with the Pocket Dimension, no longer on the page (NewGameSetup.cpp)
    b"IRON_NEW_GAME_POCKET",
    # (docs/GATE_BOARDS.md "Live lines") another service for the gates' lines (BoardsFeed.cpp)
    b"IRON_BOARDS_URL",
    # (docs/ACCOUNT_CLIENT.md "The addresses") another account service (AccountAddress.cpp)
    b"IRON_ACCOUNT_SERVICE",
    # (docs/UI_LOOK_BUILD.md "It scrolls") the tests' own page (ScrollTestPage.cpp)
    b"scroll_test",
    b"Battles on the engine",
]


def fail(problems: list[str], what: str) -> int:
    if problems:
        print(f"{what}: {len(problems)} problem(s)", file=sys.stderr)
        for p in problems[:40]:
            print(f"  {p}", file=sys.stderr)
        return 1
    print(f"{what}: OK")
    return 0


def bundle_problems(files: list[str], dev_art: bool) -> list[str]:
    allowed = [re.compile(p + r"$") for p in BUNDLE_ALLOWED + (DEV_ART if dev_art else [])]
    out = []
    for f in files:
        if ROM_MADE.search(f) and not f.startswith("engine-data/"):
            out.append(f"made from a ROM: {f}")
        elif not any(a.match(f) for a in allowed):
            out.append(f"not allowed in the bundle: {f}")
    if "Duotone.bps" not in files:
        out.append("no Duotone.bps")
    out += [f"missing from the bundle: {f}" for f in BUNDLE_NEEDED if f not in files]
    fonts = [f for f in files if re.match(r"assets/[\w-]+\.(ttf|otf)$", f)]
    if not fonts:
        out.append("no pixel font (assets/*.ttf)")
    elif not any(re.match(r"assets/OFL-[\w-]+\.txt$", f) for f in files):
        out.append("the font without its licence text (assets/OFL-*.txt: the OFL wants it with every copy)")
    if not dev_art and any(f.startswith(("assets/portraits/", "assets/pokemon/")) for f in files):
        out.append("official art in a player's bundle")
    if "THIRD_PARTY_NOTICES.txt" not in files or "LICENSES/texts/GPL-3.0.txt" not in files:
        out.append("no third-party notices (THIRD_PARTY_NOTICES.txt + LICENSES/: tools/release/notices.py)")
    return out


def notices_problems(text: str, platform: str, libs: list[str], crates: bool = True) -> list[str]:
    """The package's notices (tools/release/notices.py) are this platform's, name the component of
    every library file in the package (libs: names relative to its library folder, plugins as
    "<kind>/<file>"), and list exactly the Rust crates linked into its program (cargo metadata of
    the engine for the platform's target; skipped with a note where there's no cargo)."""
    from tools import rust_cargo
    from tools.release import notices

    problems = []
    got = notices.notice_platform(text)
    if got != platform:
        problems.append(f"notices: for {got or 'no platform'}, the package is {platform}")
    comps = notices.components_for(platform)
    ids = notices.notice_ids(text)
    for c in comps:
        if c["id"] not in ids:
            problems.append(f"notices: {c['name']} [{c['id']}] not listed")
    for lib in sorted(libs):
        c = notices.component_of(lib, platform, comps)
        if c is None:
            problems.append(
                f"notices: {lib} matches no component (add it to tools/release/components.json "
                f"with its licence files, then rebuild)"
            )
        elif c["id"] not in ids:
            problems.append(f"notices: {lib} ({c['id']}) not in the notices")
    if crates:
        if rust_cargo.find() is None:
            print("notices: no cargo here: the Rust crates weren't cross-checked")
        else:
            linked, _tools = notices.crates_from_metadata(notices.cargo_metadata(platform))
            want = {(c["name"], c["version"]) for c in linked}
            listed = notices.notice_crates(text)
            problems += [
                f"notices: Rust crate {n} {v} linked but not listed" for n, v in sorted(want - listed)
            ]
            problems += [
                f"notices: Rust crate {n} {v} listed but not linked (stale notices?)"
                for n, v in sorted(listed - want)
            ]
    if "<source link" in text:
        print("notices: note: the source link is still a placeholder (set DUOTONE_SOURCE_URL for a release)")
    print(
        f"notices ({platform}): {len(libs)} library files, {len(notices.notice_crates(text))} crates checked"
    )
    return problems


def mac_libs(app: Path) -> list[str]:
    """A Mac app's library files as notices_problems names them: Contents/Frameworks' entries
    (X.framework, libY.dylib) and the Qt plugins as PlugIns/<kind>/<file>."""
    fw = app / "Contents" / "Frameworks"
    plug = app / "Contents" / "PlugIns"
    out = [p.name for p in fw.iterdir()] if fw.is_dir() else []
    if plug.is_dir():
        out += ["PlugIns/" + p.relative_to(plug).as_posix() for p in plug.rglob("*") if p.is_file()]
    return out


def win_libs(app: Path) -> list[str]:
    """A Windows app folder's DLLs: at the top by name, Qt plugins as <kind>/<file>."""
    return sorted(p.relative_to(app).as_posix() for p in app.rglob("*.dll"))


def patch_problems(patch: bytes, name: str = "Duotone.bps") -> list[str]:
    """The game's official text in a patch (docs/RELEASE.md "The text recipe"): it must have the
    text recipe, and with the base ROM here (DUOTONE_BASE_ROM / rom/) the scan of
    official_text.py finds none of the game's lines in it."""
    from tools import common
    from tools import text_recipe
    from tools.release import official_text

    if text_recipe.from_patch(patch) is None:
        return [
            f"{name} has no text recipe: it carries the game's own text (make it again: tools/make_patch.py)"
        ]
    base = Path(common.BASE_ROM) if common.BASE_ROM else None
    if base is None or not base.exists():
        print(f"{name}: text recipe there; official-text scan skipped (no base ROM here)")
        return []
    rep = official_text.report(base.read_bytes(), patch)
    print(
        f"{name}: official text stored {rep['stored_official_bytes'] / 1024:.1f} KB, "
        f"text recipe {rep['recipe_bytes'] / 1024:.0f} KB (our own words {rep['ours_bytes'] / 1024:.0f} KB)"
    )
    return official_text.problems(rep)


def content_problems(files: list[str], read: Callable[[str], bytes], developer: bool = False) -> list[str]:
    """What is wrong inside a bundle's files (bundle_problems goes by their names); read gives one's bytes."""
    out = []
    if "Duotone.bps" in files:
        out += patch_problems(read("Duotone.bps"))
    if account_service.NAME in files:
        text = read(account_service.NAME).decode("utf-8", errors="replace")
        out += account_service.problems(text, developer)
    return out


def bundle_folder_problems(d: Path, dev_art: bool = False, developer: bool = False) -> list[str]:
    files = sorted(p.relative_to(d).as_posix() for p in d.rglob("*") if p.is_file())
    return bundle_problems(files, dev_art) + content_problems(
        files, lambda f: (d / f).read_bytes(), developer
    )


def check_bundle(d: Path, dev_art: bool, developer: bool = False) -> int:
    return fail(bundle_folder_problems(d, dev_art, developer), f"bundle {d}")


def check_apk(apk: Path, dev_art: bool, release: bool = True) -> int:
    names = zipfile.ZipFile(apk).namelist()
    problems = []
    inside = [n[len("assets/duotone/") :] for n in names if n.startswith("assets/duotone/")]
    if inside:
        problems += bundle_problems(inside, dev_art)
        problems += content_problems(
            inside, lambda f: zipfile.ZipFile(apk).read(f"assets/duotone/{f}"), developer=not release
        )
    elif release:
        problems.append("no assets/duotone/ (the bundle) in the APK")
    else:
        print("apk: no bundle (a developer's APK: its game is pushed)")
    for n in names:
        if n.startswith(("assets/duotone/", "assets/engine-data/")):
            continue
        if n.startswith("assets/") and ROM_MADE.search(n):
            problems.append(f"made from a ROM: {n}")
    if inside:
        libs = [n.rsplit("/", 1)[1] for n in names if re.match(r"lib/[\w-]+/[^/]+\.so$", n)]
        text = (
            zipfile.ZipFile(apk).read("assets/duotone/THIRD_PARTY_NOTICES.txt").decode("utf-8")
            if "assets/duotone/THIRD_PARTY_NOTICES.txt" in names
            else ""
        )
        problems += notices_problems(text, "android", libs)
    # the build machine's home folder in our own library (melonDS + the engine: Rust panic
    # messages, C __FILE__), as the Mac and Windows checks: android/build.sh --release remaps them.
    # (Qt's and FFmpeg's prebuilt libraries name their own builders' home folders: not ours.)
    z = zipfile.ZipFile(apk)
    for n in names if release else []:
        if re.match(r"lib/[\w-]+/libmelonDS[^/]*\.so$", n):
            data = z.read(n)
            problems += program_problems(data)
            users = re.findall(rb"/Users/[\w.-]+/", data)
            if users:
                problems.append(
                    f"{len(users)} build machine path(s) in {n} "
                    f"({', '.join(sorted({u.decode(errors='replace') for u in users}))}…): remap-path-prefix?"
                )
    return fail(problems, f"apk {apk.name}")


def version_problems(program: bytes) -> list[str]:
    """The program must carry the release's version as a C string: what reports write as `app:`
    (up to 0.2.7 the Mac and Windows apps said 0.1.0). The exe's properties are UTF-16: not it."""
    version = os.environ.get("DUOTONE_VERSION", "")
    if not version:
        return ["DUOTONE_VERSION isn't set: the version this program should carry isn't known"]
    if re.search(rb"(?<![\d.])" + re.escape(version.encode()) + rb"\0", program):
        return []
    return [f"the program doesn't say it is {version} (its reports would name another version)"]


def tester_problems(program: bytes) -> list[str]:
    """A tester's build has its own data folder (the fork's TesterData.h); a player's never has that
    one. The two are told apart by the folder's name, which only a tester's build carries. Said as
    well: the setting itself may have been left on."""
    wanted = os.environ.get("DUOTONE_TESTER", "OFF") == "ON"
    testers = b"Duotone Beta" in program
    print("whose build: " + ("A TESTER'S (never for players)" if testers else "a player's"))
    if testers == wanted:
        return []
    if wanted:
        return ["DUOTONE_TESTER is ON, but the program uses the player's own saves"]
    return ["the program is a tester's build (DUOTONE_TESTER isn't ON here)"]


def holds(program: bytes, words: str) -> bool:
    """Whether the program has these words, as C or as Qt keeps them."""
    return words.encode() in program or words.encode("utf-16le") in program


def program_problems(program: bytes) -> list[str]:
    """The program itself: its version, whose build it is, what players must have and none of the developer's tools."""
    return (
        version_problems(program)
        + tester_problems(program)
        + [
            f"not in the program: {s!r}, {what}"
            for s, what in PLAYER_STRINGS.items()
            if not holds(program, s)
        ]
        + [f"developer tool in the program: {s.decode()!r}" for s in DEV_STRINGS if s in program]
    )


def program(app: Path) -> tuple[Path, Path]:
    """(the program, its bundle folder) of a packaged app."""
    if app.suffix == ".app":
        return app / "Contents" / "MacOS" / "melonDS", app / "Contents" / "Resources" / "duotone"
    exe = next(
        (p for p in (app / "melonDS.exe", app / "melonDS", app / "Duotone.exe") if p.exists()),
        app / "melonDS",
    )
    return exe, app / "duotone"


def check_app(app: Path, run: bool) -> int:
    exe, bundle = program(app)
    problems = []
    if not exe.exists():
        return fail([f"no program at {exe}"], f"app {app}")
    if not bundle.is_dir():
        problems.append(f"no bundle at {bundle}")
    else:
        problems += bundle_folder_problems(bundle)
    problems += program_problems(exe.read_bytes())
    for root in app.rglob("*"):
        if (
            root.is_file()
            and ROM_MADE.search(str(root.relative_to(app)).replace(os.sep, "/"))
            and "engine-data" not in str(root)
        ):
            problems.append(f"made from a ROM: {root.relative_to(app)}")
    if app.suffix == ".app":
        problems += bundle_id_problems(app)
        problems += local_network_problems(app)
        problems += mac_problems(app)
        nf = bundle / "THIRD_PARTY_NOTICES.txt"
        problems += notices_problems(
            nf.read_text(encoding="utf-8") if nf.exists() else "", "mac", mac_libs(app)
        )
    if run and not problems:
        problems += run_check(exe, app if app.suffix == ".app" else None)
    return fail(problems, f"app {app.name}")


# the Mac app's bundle id (the fork's res/melon.plist.in; card lrctj5hc): Duotone's own, never
# melonDS's net.kuribo64.melonDS, which a real melonDS install shares (macOS keys per-app data on it)
BUNDLE_ID = "ltd.studiosoul.duotone"


def info_plist(app: Path, key: str) -> tuple[str | None, str]:
    """The .app's Info.plist text at `key` (None: not there), and what plutil said if it isn't."""
    # plutil, not plistlib: melonDS's Info.plist has <key> inside an <array>, which plistlib refuses
    r = subprocess.run(
        ["plutil", "-extract", key, "raw", str(app / "Contents" / "Info.plist")],
        capture_output=True,
        text=True,
        check=False,
    )
    return (r.stdout.strip(), "") if r.returncode == 0 else (None, (r.stderr or r.stdout).strip()[:200])


def bundle_id_problems(app: Path) -> list[str]:
    """The .app's CFBundleIdentifier is BUNDLE_ID (an upstream merge could put melonDS's back)."""
    found, why = info_plist(app, "CFBundleIdentifier")
    return [] if found == BUNDLE_ID else [f"bundle id {found or f'none ({why})'}, not {BUNDLE_ID}"]


def local_network_problems(app: Path) -> list[str]:
    """The .app says why it uses the local network: macOS shows it when it asks the player (docs/COOP.md
    "The Mac's Local Network setting"; an upstream merge could drop it)."""
    found, _ = info_plist(app, "NSLocalNetworkUsageDescription")
    return [] if found else ["no NSLocalNetworkUsageDescription: macOS asks without saying it's for co-op"]


# Mach-O magics (64-bit, 32-bit, universal)
MACHO = (b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xca\xfe\xba\xbe")
# where a player's Mac surely has these: the system's own libraries
MAC_SYSTEM = ("/System/Library/", "/usr/lib/")


def _otool(*args: str) -> str:
    return subprocess.run(["otool", *args], check=True, capture_output=True, text=True).stdout


def mac_problems(app: Path) -> list[str]:
    """A Mac app runs without Homebrew (tools/release/mac_bundle.py): every Mach-O in it loads only
    the system's libraries or ones inside the app (@rpath resolved through its own rpaths, which
    must stay inside too), the ad-hoc signature verifies (Apple Silicon loads nothing unsigned),
    and the program holds no build machine paths (/Users/…: Rust panic messages, C __FILE__)."""
    problems = []
    exe_dir = app / "Contents" / "MacOS"
    minos = (0, 0)
    for f in sorted(p for p in app.rglob("*") if p.is_file() and not p.is_symlink()):
        with open(f, "rb") as fh:
            if fh.read(4) not in MACHO:
                continue
        rel = f.relative_to(app)
        lines = _otool("-l", str(f)).splitlines()
        rps = []
        for i, line in enumerate(lines):
            if line.strip() == "cmd LC_RPATH":
                rps += [
                    x.strip()[5:].split(" (offset")[0]
                    for x in lines[i + 1 : i + 4]
                    if x.strip().startswith("path ")
                ]
            if line.strip().startswith("minos "):
                v = tuple(int(x) for x in line.split()[1].split(".")[:2])
                minos = max(minos, v + (0,) * (2 - len(v)))
        expanded = []
        for rp in rps:
            if not rp.startswith(("@loader_path", "@executable_path")):
                problems.append(f"{rel}: rpath outside the app: {rp}")
                continue
            expanded.append(
                Path(
                    os.path.normpath(
                        rp.replace("@loader_path", str(f.parent)).replace("@executable_path", str(exe_dir))
                    )
                )
            )
        own = _otool("-D", str(f)).splitlines()[1:]
        for line in _otool("-L", str(f)).splitlines()[1:]:
            ref = line.strip().split(" (compatibility")[0]
            if not ref or (own and ref == own[0].strip()) or ref.startswith(MAC_SYSTEM):
                continue
            if ref.startswith("@rpath/"):
                if not any(
                    (d / ref[7:]).exists() and str((d / ref[7:]).resolve()).startswith(str(app.resolve()))
                    for d in expanded
                ):
                    problems.append(f"{rel}: {ref} not found inside the app")
            elif ref.startswith(("@loader_path/", "@executable_path/")):
                if not Path(
                    ref.replace("@loader_path", str(f.parent)).replace("@executable_path", str(exe_dir))
                ).exists():
                    problems.append(f"{rel}: {ref} not found")
            else:
                problems.append(f"{rel}: loads {ref} (outside the app: Homebrew?)")
    if minos:
        print(f"app {app.name}: needs macOS {minos[0]}.{minos[1]} or later (the newest library's minimum)")
    v = subprocess.run(
        ["codesign", "--verify", "--deep", "--strict", str(app)],
        capture_output=True,
        text=True,
        check=False,
    )
    if v.returncode:
        problems.append(f"signature: {(v.stderr or v.stdout).strip()[:300]}")
    exe = program(app)[0]
    users = sorted(
        {m.group(0).decode(errors="replace") for m in re.finditer(rb"/Users/[\w.-]+/", exe.read_bytes())}
    )
    count = len(re.findall(rb"/Users/[\w.-]+/", exe.read_bytes()))
    if count:
        problems.append(
            f"{count} build machine path(s) in the program ({', '.join(users)}…): remap-path-prefix?"
        )
    return problems


# the Mac sandbox profile of the --run check: Homebrew (and an old /usr/local install) unreadable,
# as on a player's Mac without them
NO_HOMEBREW = '(version 1)(allow default)(deny file-read* (subpath "/opt/homebrew") (subpath "/usr/local"))'


def run_check(exe: Path, mac_app: Path | None = None, win_app: Path | None = None) -> list[str]:
    """Start it as a test would turn the control port on: nothing may listen. A Mac app runs with
    Homebrew unreadable (sandbox-exec) and every file it has mapped (lsof) must be the system's or
    the app's own."""
    from tools.debug import testapp

    port = testapp.port_for("RELEASE_CHECK_PORT")
    env = testapp.test_env(
        "release-check",
        IRON_CONTROL="1",
        IRON_CONTROL_PORT=str(port),
        IRON_MUTE="1",
        IRON_HEADLESS="1",
        IRON_SAVE_SLOT="1",
        IRON_DEV="1",
    )
    args = [str(exe)]
    if mac_app is not None and Path("/usr/bin/sandbox-exec").exists():
        args = ["/usr/bin/sandbox-exec", "-p", NO_HOMEBREW] + args
    if win_app is not None:
        env = win_clean_env(env)
    proc = testapp.launch(args, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    problems = []
    try:
        end = time.time() + 12
        if mac_app is not None:
            time.sleep(6)
            problems += mapped_problems(proc.pid, mac_app)
        if win_app is not None:
            time.sleep(6)
            if proc.poll() is None:
                problems += win_module_problems(proc.pid, win_app)
        while time.time() < end:
            if proc.poll() is not None:
                problems.append(f"the program quit at start (exit {proc.returncode})")
                break
            with socket.socket() as s:
                s.settimeout(0.3)
                if s.connect_ex(("127.0.0.1", port)) == 0:
                    problems.append(f"IRON_CONTROL=1 opened the control port {port}")
                    break
            time.sleep(0.5)
    finally:
        proc.kill()
        proc.wait()
    return problems


def mapped_problems(pid: int, app: Path) -> list[str]:
    """The libraries a running Mac app has loaded (lsof): only the system's and its own."""
    out = subprocess.run(["lsof", "-p", str(pid), "-Fn"], capture_output=True, text=True, check=False).stdout
    names = [line[1:] for line in out.splitlines() if line.startswith("n/")]
    libs = [n for n in names if n.endswith(".dylib") or ".framework/" in n]
    inside = str(app.resolve())
    problems = [
        f"loaded from outside the app: {n}"
        for n in libs
        if not n.startswith(("/System/", "/usr/lib/", "/Library/Apple/", "/private/var/db/", inside))
        and "/dyld" not in n
    ]
    if not any(n.startswith(inside) and "QtCore" in n for n in libs):
        problems.append("QtCore isn't loaded from inside the app (did it start?)")
    return problems


# ---------------------------------------------------------------- the Windows app

# The Qt plugins the Windows player build carries (emulator/windows/build.sh WIN_PLUGINS)
WIN_PLUGINS = {
    "platforms/qwindows.dll",
    "styles/qmodernwindowsstyle.dll",
    "imageformats/qgif.dll",
    "imageformats/qico.dll",
    "imageformats/qjpeg.dll",
    "networkinformation/qnetworklistmanager.dll",
    "tls/qschannelbackend.dll",
    "tls/qcertonlybackend.dll",
}
# Windows' own DLLs our files import (Windows 10 / 11 have them in System32); api-ms-win-* / ext-ms-*
# (API sets) are Windows' too. Anything else must be in the app's folder.
WIN_SYSTEM = {
    "advapi32.dll",
    "avrt.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "comctl32.dll",
    "comdlg32.dll",
    "crypt32.dll",
    "d3d11.dll",
    "d3d12.dll",
    "d3d9.dll",
    "dbghelp.dll",
    "dcomp.dll",
    "dnsapi.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxgi.dll",
    "gdi32.dll",
    "hid.dll",
    "imm32.dll",
    "iphlpapi.dll",
    "kernel32.dll",
    "mpr.dll",
    "msvcrt.dll",
    "ncrypt.dll",
    "netapi32.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "opengl32.dll",
    "propsys.dll",
    "secur32.dll",
    "setupapi.dll",
    "shell32.dll",
    "shlwapi.dll",
    "synchronization.dll",
    "ucrtbase.dll",
    "user32.dll",
    "userenv.dll",
    "uxtheme.dll",
    "version.dll",
    "winmm.dll",
    "ws2_32.dll",
    "wtsapi32.dll",
    "cfgmgr32.dll",
    "mswsock.dll",
    "authz.dll",
    "rpcrt4.dll",
    "wldap32.dll",
    "normaliz.dll",
    "dxcore.dll",
    "d3dcompiler_47.dll",
    "mf.dll",
    "mfplat.dll",
    "mfreadwrite.dll",
    "mfuuid.dll",
    "winhttp.dll",
    "wininet.dll",
    "glu32.dll",
    "xmllite.dll",
    "usp10.dll",
    "mscms.dll",
    "shcore.dll",
    "dxva2.dll",
    "powrprof.dll",
    "wintrust.dll",
}


def win_system_dll(name: str) -> bool:
    """Windows' own: an API set, a name in WIN_SYSTEM, or (checked on Windows) in System32."""
    low = name.lower()
    if low in WIN_SYSTEM or low.startswith(("api-ms-win-", "ext-ms-")):
        return True
    return (
        sys.platform == "win32"
        and (Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32" / name).exists()
    )


WIN_TOP_FILES = {"Duotone.exe", "qt.conf", "README.txt", "LICENSE-melonDS.txt", "THIRD_PARTY_NOTICES.txt"}


def pe_imports(data: bytes) -> list[str] | None:
    """The DLL names a PE file (exe / dll) imports (its import directory), or None if it isn't one."""
    if data[:2] != b"MZ":
        return None
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe : pe + 4] != b"PE\0\0":
        return None
    (nsec,) = struct.unpack_from("<H", data, pe + 6)
    (optsize,) = struct.unpack_from("<H", data, pe + 20)
    opt = pe + 24
    (magic,) = struct.unpack_from("<H", data, opt)
    dirs = opt + (112 if magic == 0x20B else 96)  # PE32+ / PE32 data directories
    imp_rva, imp_size = struct.unpack_from("<II", data, dirs + 8)
    sections = []
    for i in range(nsec):
        o = opt + optsize + 40 * i
        vsize, va, rawsize, raw = struct.unpack_from("<IIII", data, o + 8)
        sections.append((va, max(vsize, rawsize), raw))

    def off(rva: int) -> int:
        for va, size, raw in sections:
            if va <= rva < va + size:
                return rva - va + raw
        raise ValueError(f"rva {rva:#x} outside the sections")

    names = []
    if not imp_rva:
        return names
    o = off(imp_rva)
    while True:
        lookup, _t, _f, name_rva, first = struct.unpack_from("<IIIII", data, o)
        if not (lookup or name_rva or first):
            break
        n = off(name_rva)
        names.append(data[n : data.index(b"\0", n)].decode("ascii", "replace"))
        o += 20
    return names


def win_problems(app: Path) -> list[str]:
    """A Windows app folder runs on any Windows 10 / 11: every DLL any exe / DLL in it imports is in
    the folder or Windows' own, its Qt plugins are ours only, qt.conf keeps Qt in the folder, and the
    program holds no build machine paths (C:\\Users\\...: Rust panic messages, C __FILE__)."""
    problems = []
    files = [p for p in app.rglob("*") if p.is_file()]
    own = {p.name.lower() for p in files if p.parent == app and p.suffix.lower() == ".dll"}
    if not (app / "Duotone.exe").exists():
        problems.append("no Duotone.exe")
    if not (app / "qt.conf").exists():
        problems.append("no qt.conf (Qt would also look in the build PC's MSYS2 folder)")
    for p in files:
        rel = p.relative_to(app).as_posix()
        if p.parent == app and p.suffix.lower() != ".dll" and rel not in WIN_TOP_FILES:
            problems.append(f"unexpected file: {rel}")
        if p.suffix.lower() == ".dll" and p.parent != app and rel not in WIN_PLUGINS:
            problems.append(f"Qt plugin we don't use: {rel}")
    for rel in sorted(WIN_PLUGINS):
        if not (app / rel).exists():
            problems.append(f"missing Qt plugin {rel}")
    pes = 0
    for p in files:
        if p.suffix.lower() not in (".exe", ".dll"):
            continue
        imports = pe_imports(p.read_bytes())
        if imports is None:
            problems.append(f"{p.relative_to(app).as_posix()}: not a Windows program / DLL")
            continue
        pes += 1
        for d in imports:
            low = d.lower()
            if low in own or win_system_dll(d):
                continue
            problems.append(f"{p.relative_to(app).as_posix()}: imports {d}, which isn't in the folder")
    data = (app / "Duotone.exe").read_bytes() if (app / "Duotone.exe").exists() else b""
    paths = re.findall(rb"(?i)(?:[a-z]:[\\/]|/[a-z]/)Users[\\/][\w.-]+", data)
    if paths:
        problems.append(
            f"{len(paths)} build machine path(s) in the program "
            f"({', '.join(sorted({m.decode(errors='replace') for m in paths})[:3])}…): remap-path-prefix?"
        )
    if b"msys64" in data.lower():
        problems.append("the program names msys64 (a build machine path)")
    print(
        f"win {app.name}: {len(own)} DLLs + {sum(1 for p in files if p.suffix.lower() == '.dll' and p.parent != app)} "
        f"Qt plugins, {pes} programs / DLLs read, {sum(p.stat().st_size for p in files) / 1e6:.0f} MB"
    )
    return problems


def check_win(path: Path, run: bool) -> int:
    """The Windows player build: a folder, or its zip (unpacked into a clean folder: what a player
    gets)."""
    if path.suffix.lower() == ".zip":
        import shutil
        import tempfile

        base = Path(tempfile.mkdtemp(prefix="duotone-win-check-"))
        with zipfile.ZipFile(path) as z:
            top = {n.split("/")[0] for n in z.namelist()}
            if top != {"Duotone"}:
                return fail(
                    [f"the zip should hold one folder, Duotone/ (has {sorted(top)[:5]})"], f"win {path.name}"
                )
            z.extractall(base)
        print(f"win {path.name}: unpacked into {base}")
        try:
            return _check_win(base / "Duotone", run, path.name)
        finally:
            shutil.rmtree(base, ignore_errors=True)
    return _check_win(path, run, path.name)


def _check_win(app: Path, run: bool, what: str) -> int:
    exe, bundle = app / "Duotone.exe", app / "duotone"
    problems = []
    if not bundle.is_dir():
        problems.append(f"no bundle at {bundle.name}/")
    else:
        problems += bundle_folder_problems(bundle)
    if exe.exists():
        problems += program_problems(exe.read_bytes())
    for f in app.rglob("*"):
        rel = f.relative_to(app).as_posix()
        if f.is_file() and ROM_MADE.search(rel) and not rel.startswith("duotone/engine-data/"):
            problems.append(f"made from a ROM: {rel}")
    problems += win_problems(app)
    top = app / "THIRD_PARTY_NOTICES.txt"
    if not top.exists():
        problems.append("no THIRD_PARTY_NOTICES.txt next to Duotone.exe")
    elif (bundle / "THIRD_PARTY_NOTICES.txt").exists() and top.read_bytes() != (
        bundle / "THIRD_PARTY_NOTICES.txt"
    ).read_bytes():
        problems.append("THIRD_PARTY_NOTICES.txt next to Duotone.exe differs from duotone/'s")
    problems += notices_problems(
        top.read_text(encoding="utf-8") if top.exists() else "", "windows", win_libs(app)
    )
    if run and not problems:
        if sys.platform != "win32":
            print("win: --run only on Windows (skipped)")
        else:
            problems += run_check(exe, win_app=app)
            if not problems:
                from tools.release import first_start_test

                if first_start_test.main(["--app", str(exe)]) != 0:
                    problems.append("the first start failed (above)")
    return fail(problems, f"win {what}")


def win_clean_env(env: dict) -> dict:
    """env with only Windows' own folders on the PATH (no MSYS2, Python or Git), as on a player's PC:
    a DLL the folder lacks then fails to load instead of coming from the build tools."""
    windir = os.environ.get("SystemRoot", r"C:\Windows")
    env = {
        k: v
        for k, v in env.items()
        if k.upper() not in ("PATH", "QT_PLUGIN_PATH", "QT_QPA_PLATFORM_PLUGIN_PATH")
    }
    env["PATH"] = ";".join([rf"{windir}\System32", windir, rf"{windir}\System32\Wbem"])
    return env


def win_module_problems(pid: int, app: Path) -> list[str]:
    """The modules a running Windows program has loaded (PowerShell): every DLL must come from the
    app's folder or Windows; one of ours loaded from elsewhere (MSYS2) is a problem, anything else
    from outside (a GPU overlay, an antivirus hook) is only noted."""
    out = subprocess.run(
        [
            "powershell",
            "-NoProfile",
            "-Command",
            f"(Get-Process -Id {pid}).Modules | ForEach-Object {{ $_.FileName }}",
        ],
        capture_output=True,
        text=True,
        check=False,
    ).stdout
    mods = [m.strip() for m in out.splitlines() if m.strip()]
    windir = os.environ.get("SystemRoot", r"C:\Windows").lower()
    inside = str(app.resolve()).lower()
    ours = {p.name.lower() for p in app.rglob("*.dll")}
    problems, notes = [], []
    for m in mods:
        low = m.lower()
        if low.startswith((inside, windir)):
            continue
        if Path(m).name.lower() in ours or "msys64" in low:
            problems.append(f"loaded from outside the app: {m}")
        else:
            notes.append(m)
    if not any(m.lower().startswith(inside) and m.lower().endswith("qt6core.dll") for m in mods):
        problems.append("Qt6Core.dll isn't loaded from the app's folder (did it start?)")
    print(
        f"win: {len(mods)} modules loaded, {sum(1 for m in mods if m.lower().startswith(inside))} from the app's folder"
    )
    for n in notes:
        print(f"  note: also loaded (not ours): {n}")
    return problems


# The camera turns' sign in IronField.dll (src/code/camera/turns.cpp kIronCameraSign: that part has
# no mailbox, so it carries these 8 bytes only to be found here; tests check both spell it alike)
CAMERA_SIGN = b"IRONCAMR"
# The dungeon trainers' team sheets' (src/code/sheets/sheets.cpp kIronSheetsSign), for the same reason
SHEETS_SIGN = b"IRONTEAM"
# The wardrobe's (src/code/save/save_block.cpp kIronWardrobeSign), for the same reason
WARDROBE_SIGN = b"IRONWARD"
# A battle place's crowd on the map (src/code/crowd/crowd.cpp kIronCrowdSign), for the same reason
CROWD_SIGN = b"IRONCRWD"


@dataclass(frozen=True)
class SwitchSign:
    """What a build switch puts in a ROM when it is on: `magic` in our module `dll` (a mailbox's
    magic, or a part's own sign) and, for a switch with a text layer, its new line `text` =
    (system text file, line)."""

    dll: str
    magic: bytes
    text: tuple[int, int] | None = None


def switch_signs() -> dict[str, SwitchSign]:
    """What each build switch puts in a ROM (src/build_switches.json, docs/BUILD.md "Build
    switches"): the check that a release ROM is built with the switches the release expects. Every
    switch needs an entry here (switch_problems refuses one it doesn't know)."""
    from tools.mailboxes import ironbord  # the live boards' (src/code/boards, inside IronField.dll)
    from tools.mailboxes import ironfolw  # the follower Pokemon's (src/code/follower, inside IronCoop.dll)
    from tools.mailboxes import ironmega  # Mega Evolution's scene (src/code/mega, inside IronAI.dll)
    from tools.mailboxes import ironpock  # the store's mailbox (src/code/pocket, inside IronSave.dll)
    from tools.mailboxes import ironrift
    from tools.mailboxes import ironruns  # the runs' mailbox (src/code/dungeon, inside IronSave.dll)

    return {
        # "sent to the Pocket Dimension"
        "pocket_store": SwitchSign(
            "patches/IronSave.dll", ironpock.MAGIC, (441, layer_line("pocket_store", 441))
        ),
        # "Something stops you from leaving!"
        "dungeon_runs": SwitchSign(
            "patches/IronSave.dll", ironruns.MAGIC, (178, layer_line("dungeon_runs", 178))
        ),
        # the camera turning in our zones: no text layer
        "camera_turns": SwitchSign("patches/IronField.dll", CAMERA_SIGN),
        # the Rifts' mailbox (src/code/rift, inside IronSave.dll): no text layer
        "rifts": SwitchSign("patches/IronSave.dll", ironrift.MAGIC),
        # the dungeon trainers' team sheets: no text layer
        "dungeon_levels": SwitchSign("patches/IronField.dll", SHEETS_SIGN),
        # the follower Pokemon's mailbox (src/code/follower, inside IronCoop.dll)
        "followers": SwitchSign("patches/IronCoop.dll", ironfolw.MAGIC),
        # the outfits' wardrobe (record 7): no text layer
        "outfits": SwitchSign("patches/IronSave.dll", WARDROBE_SIGN),
        # the live boards' mailbox: no text layer
        "live_boards": SwitchSign("patches/IronField.dll", ironbord.MAGIC),
        # the Overlook's daily trainers: no text layer
        "daily_trainers": SwitchSign("patches/IronCoop.dll", CROWD_SIGN),
        # Mega Evolution's scene, its mailbox: no text layer
        "mega_scene": SwitchSign("patches/IronAI.dll", ironmega.MAGIC),
    }


def layer_line(switch: str, fid: int) -> int:
    """The new line a switched text layer adds to system text `fid` (src/text/switched/<switch>/
    system.json: one line in that file), read from the layer so its number lives there only."""
    layer = json.loads(
        (ROOT / "src" / "text" / "switched" / switch / "system.json").read_text(encoding="utf-8")
    )
    lines = [int(k) for k in layer[str(fid)] if not k.startswith("_")]
    if len(lines) != 1:
        raise ValueError(
            f"src/text/switched/{switch}/system.json: system text {fid} needs one line ({lines})"
        )
    return lines[0]


def switch_problems(
    dlls: dict[str, bytes], system_text_lines: dict[int, int], switches: dict[str, bool]
) -> list[str]:
    """A ROM against the build switches it should have been built with. `dlls` = our modules
    (ROM path -> bytes; a module the ROM lacks is left out), `system_text_lines` = line counts of
    the system text files checked (the signs' `text` files)."""
    problems = []
    signs = switch_signs()
    for name in sorted(set(switches) - set(signs)):
        problems.append(f"build switch {name}: this check doesn't know it (add it to tools/release/check.py)")
    for name, sign in sorted(signs.items()):
        want = switches.get(name, False)
        module = sign.dll.rsplit("/", 1)[-1]
        shows = [(f"its game code ({module}'s {sign.magic.decode()})", sign.magic in dlls.get(sign.dll, b""))]
        if sign.text is not None:
            fid, line = sign.text
            shows.append((f"system text {fid}:{line}", system_text_lines.get(fid, 0) > line))
        for what, has in shows:
            if has != want:
                problems.append(
                    f"build switch {name} is {'on' if want else 'off'} for this build, but the ROM "
                    f"{'lacks' if want else 'has'} {what}"
                )
    return problems


SHIP_ENV = "DUOTONE_SHIP"


def unshipped_switches(switches: dict[str, bool], ship: str) -> list[str]:
    """Build switches on for players that the release doesn't ship on purpose. `ship` =
    DUOTONE_SHIP's value: the switches this update ships, by name (spaces or commas between).
    A switch is on for players only in the update that ships it (docs/RELEASE.md "Build
    switches"): naming it is the release's own say-so, so a `release: true` left in
    src/build_switches.json by mistake (or merged early) stops the release instead."""
    named = {w for w in re.split(r"[\s,]+", ship) if w}
    problems = [
        f"build switch {name} is on for players, but {SHIP_ENV} doesn't name it (the update that ships it: "
        f'{SHIP_ENV}="{name}" make release; otherwise its release value in src/build_switches.json is false)'
        for name, on in sorted(switches.items())
        if on and name not in named
    ]
    problems += [
        f"{SHIP_ENV} names {name}, but that build switch is off for this build (or not a switch)"
        for name in sorted(named - {k for k, v in switches.items() if v})
    ]
    return problems


def check_switches() -> int:
    from tools import code_modules

    switches = code_modules.switches()  # this build's (DUOTONE_RELEASE=1 under make release)
    print(f"Build switches: {switches}; {SHIP_ENV}={os.environ.get(SHIP_ENV, '')!r}")
    return fail(unshipped_switches(switches, os.environ.get(SHIP_ENV, "")), "build switches")


def check_rom(rom: Path) -> int:
    import importlib.util

    import ndspy.narc
    import ndspy.rom

    from tools import test_rom
    from tools.data import script
    from tools.data import zones as zc

    test_rom.refuse(rom)
    spec = importlib.util.spec_from_file_location("dev_room", ROOT / "src" / "events" / "dev_room.py")
    dev_room = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(dev_room)
    r = ndspy.rom.NintendoDSRom.fromFile(str(rom))
    zones = ndspy.narc.NARC(r.getFileByName(zc.ZONE_HEADERS)).files[0]
    events = ndspy.narc.NARC(r.getFileByName(zc.EVENTS)).files
    scripts = ndspy.narc.NARC(r.getFileByName("a/0/5/6")).files
    problems = []
    for key, (zone, *_rest) in dev_room.ROOMS.items():
        h = zc.read_zone(zones, zone)
        empty = not any(
            zc.ZoneEvents.decode(events[h.events]).lists()
        )  # no furniture, people, doors, triggers
        if not empty or script.entries(scripts[h.scripts])[0]:
            problems.append(f"dev room {key} (zone {zone}) is filled: the developer's build?")
    from tools import code_modules
    from tools.data import text

    dlls = {}
    for name in sorted({sign.dll for sign in switch_signs().values()}):
        try:
            dlls[name] = r.getFileByName(name)
        except ValueError:  # not in the ROM (ndspy's answer for a missing path)
            pass
    msgs = ndspy.narc.NARC(r.getFileByName("a/0/0/2")).files
    lines = {
        fid: len(text.decode(msgs[fid])["sections"][0]["lines"])
        for fid in {sign.text[0] for sign in switch_signs().values() if sign.text is not None}
    }
    switches = code_modules.switches()  # this build's (DUOTONE_RELEASE=1 under make release)
    print(f"Build switches: {switches}")
    problems += switch_problems(dlls, lines, switches)
    problems += unshipped_switches(switches, os.environ.get(SHIP_ENV, ""))
    return fail(problems, f"rom {rom.name}")


def main(argv: list[str]) -> int:
    if argv[:1] == ["switches"]:
        return check_switches()
    if len(argv) < 2 or argv[0] not in ("bundle", "apk", "app", "rom", "win", "patch"):
        print(__doc__, file=sys.stderr)
        return 2
    mode, path, flags = argv[0], Path(argv[1]), set(argv[2:])
    if mode == "bundle":
        return check_bundle(path, "--dev-art" in flags, "--developer" in flags)
    if mode == "apk":
        return check_apk(path, "--dev-art" in flags, "--release" in flags)
    if mode == "app":
        return check_app(path, "--run" in flags)
    if mode == "win":
        return check_win(path, "--run" in flags)
    if mode == "patch":
        return fail(patch_problems(path.read_bytes(), path.name), f"patch {path.name}")
    return check_rom(path)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
