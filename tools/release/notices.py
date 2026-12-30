"""Third-party notices for a player build (docs/RELEASE.md "Third-party notices", docs/legal/licences.md).

    python tools/release/notices.py PLATFORM OUT        write OUT/THIRD_PARTY_NOTICES.txt, OUT/LICENSES/,
                                                        OUT/credits.json (PLATFORM: mac, windows, android)
    python tools/release/notices.py PLATFORM --list     print the components and Rust crates only

Run by tools/release/bundle.sh (OUT = the bundle), so every package carries them: the Mac app in
Contents/Resources/duotone/, the APK in assets/duotone/, the Windows zip in duotone/ (and a copy of
the notices file next to Duotone.exe). tools/release/check.py then proves every library file of
the built package and every Rust crate linked into it is named.

Where the facts come from:
  - C / C++ libraries, melonDS and its parts, Qt, the font: tools/release/components.json (by hand;
    shell patterns of each library's file names per platform), their licence files copied from the
    upstream packages into tools/release/licences/ (committed: the build PC may not have Homebrew);
  - versions: on the Mac Homebrew's (/opt/homebrew/opt/<formula> -> its Cellar folder), on Windows
    MSYS2's (pacman -Q), Android's from components.json (what emulator/android/build.sh fetches);
  - Rust crates: `cargo metadata` of engine/ for the platform's target with the player build's
    features: every crate reached from duo-engine-capi through normal dependencies, except
    proc-macro crates (they run in the compiler, their code isn't in the program: listed apart, with
    build scripts' crates), licence = its Cargo.toml `license`, texts = the LICENSE / COPYING /
    NOTICE files in its folder (~/.cargo/registry), else the standard text.
"""

from __future__ import annotations

import fnmatch
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))  # the repository root: imports are `tools.…`
from tools import code_modules  # noqa: E402
from tools import melonds_pin  # noqa: E402  (the fork's URL and the pinned commit)
from tools import rust_cargo  # noqa: E402
from tools.followers import artists  # noqa: E402

HERE = ROOT / "tools" / "release"
LICENCES = HERE / "licences"
COMPONENTS = HERE / "components.json"
CREDITS = HERE / "credits.json"
ENGINE = ROOT / "engine"

PLATFORMS = {
    "mac": ("Mac (Apple Silicon)", "aarch64-apple-darwin"),
    "windows": ("Windows (x64)", "x86_64-pc-windows-gnu"),
    "android": ("Android (arm64)", "aarch64-linux-android"),
}
LICENCE_FILE = re.compile(
    r"^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE|AUTHORS)([-._].*)?$", re.IGNORECASE
)
# standard texts in licences/texts/ by SPDX id (a crate without its own licence file gets these)
TEXTS = {
    "MIT": "MIT",
    "Apache-2.0": "Apache-2.0",
    "GPL-3.0-or-later": "GPL-3.0",
    "GPL-3.0": "GPL-3.0",
    "GPL-2.0": "GPL-2.0",
    "LGPL-2.1": "LGPL-2.1",
    "LGPL-3.0": "LGPL-3.0",
    "Unlicense": "Unlicense",
}
SOURCE_ENV = "DUOTONE_SOURCE_URL"


# ---------------------------------------------------------------- data


def load_components() -> dict:
    return json.loads(COMPONENTS.read_text())


def components_for(platform: str, data: dict | None = None) -> list[dict]:
    data = data or load_components()
    return [c for c in data["components"] if platform in c["platforms"]]


def file_patterns(comp: dict, platform: str) -> list[str]:
    files = comp.get("files", {})
    return files.get(platform, []) + files.get("all", [])


def component_of(name: str, platform: str, comps: list[dict]) -> dict | None:
    """The component whose file patterns match a package's library file (name relative to the
    library folder: "libzstd.1.dylib", "PlugIns/tls/libqcertonlybackend.dylib", "tls/qschannelbackend.dll")."""
    for c in comps:
        for pat in file_patterns(c, platform):
            if fnmatch.fnmatchcase(name, pat) or fnmatch.fnmatchcase(Path(name).name, pat) and "/" not in pat:
                return c
    return None


# ---------------------------------------------------------------- versions


def _run(*cmd: str, cwd: Path | None = None) -> str | None:
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, cwd=cwd, timeout=120, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return r.stdout if r.returncode == 0 else None


def _cargo(cargo: rust_cargo.Cargo, *args: str) -> str | None:
    """`cargo <args>` in engine/ (its pinned nightly): stdout, or None when it fails."""
    try:
        r = cargo.run(list(args), capture_output=True, text=True, cwd=ENGINE, timeout=120, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return None
    return r.stdout if r.returncode == 0 else None


def brew_version(formula: str) -> str | None:
    for prefix in (Path("/opt/homebrew"), Path("/usr/local")):
        p = prefix / "opt" / formula
        if p.exists():
            return re.sub(r"_\d+$", "", p.resolve().name)
    return None


def pacman() -> str | None:
    for cand in (shutil.which("pacman"), r"C:\msys64\usr\bin\pacman.exe"):
        if cand and Path(cand).exists():
            return cand
    return None


def msys2_version(pkg: str) -> str | None:
    pm = pacman()
    out = _run(pm, "-Q", f"mingw-w64-ucrt-x86_64-{pkg}") if pm else None
    return out.split()[1] if out and len(out.split()) > 1 else None


def version_of(comp: dict, platform: str) -> str:
    v = comp.get("version", {})
    spec = v.get(platform, v.get("all"))
    if spec is None:
        return ""
    if isinstance(spec, str):
        return spec
    if "brew" in spec:
        return brew_version(spec["brew"]) or f"Homebrew's {spec['brew']} at build time"
    if "msys2" in spec:
        return msys2_version(spec["msys2"]) or f"MSYS2 UCRT64 {spec['msys2']} at build time"
    return ""


# ---------------------------------------------------------------- Rust crates


def cargo_metadata(platform: str) -> dict:
    cargo = rust_cargo.find()
    if cargo is None:
        raise SystemExit("notices: no cargo (rustup's) found: the Rust crates can't be listed")
    target = PLATFORMS[platform][1]
    args = [
        "metadata",
        "--format-version",
        "1",
        "--locked",
        "--filter-platform",
        target,
        "--features",
        "duo-engine-capi/release",
    ]
    out = _cargo(cargo, *args, "--offline") or _cargo(cargo, *args)
    if out is None:
        raise SystemExit(f"notices: `cargo metadata` failed in {ENGINE} (make engine-setup first?)")
    return json.loads(out)


def crates_from_metadata(meta: dict, root: str = "duo-engine-capi") -> tuple[list[dict], list[dict]]:
    """(linked, build_time): crates in the program, and crates that only run while building it
    (proc-macros and build-script dependencies, with everything only they need)."""
    pkgs = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    start = next(i for i, p in pkgs.items() if p["name"] == root)

    def is_macro(i: str) -> bool:
        return any("proc-macro" in t["kind"] for t in pkgs[i]["targets"])

    linked, tool_roots, stack = set(), set(), [start]
    while stack:
        i = stack.pop()
        if i in linked:
            continue
        linked.add(i)
        for d in nodes[i]["deps"]:
            kinds = {k["kind"] for k in d["dep_kinds"]}
            if None in kinds and not is_macro(d["pkg"]):
                stack.append(d["pkg"])
            elif None in kinds or "build" in kinds:
                tool_roots.add(d["pkg"])
    tools, stack = set(), list(tool_roots)
    while stack:
        i = stack.pop()
        if i in tools or i in linked:
            continue
        tools.add(i)
        stack += [d["pkg"] for d in nodes[i]["deps"] if {k["kind"] for k in d["dep_kinds"]} & {None, "build"}]

    def crate(i: str) -> dict:
        p = pkgs[i]
        return {
            "name": p["name"],
            "version": p["version"],
            "licence": p.get("license") or "",
            "url": p.get("repository") or p.get("homepage") or "",
            "source": p.get("source") or "path",
            "dir": str(Path(p["manifest_path"]).parent),
        }

    key = lambda c: (c["name"], c["version"])
    return sorted(map(crate, linked), key=key), sorted(map(crate, tools), key=key)


def is_ours(c: dict) -> bool:
    """One of our own crates (engine/*, coop/*, mapstudio/* (the opening's renderer, flyview, and
    the ROM readers it uses); not engine/vendor's): GPL-3.0-or-later, ours."""
    if c["source"] != "path":
        return False
    d = Path(c["dir"]).resolve()
    for base in (ROOT.resolve() / "engine", ROOT.resolve() / "coop", ROOT.resolve() / "mapstudio"):
        if (d == base or base in d.parents) and "vendor" not in d.relative_to(base).parts:
            return True
    return False


def crate_licence_files(c: dict) -> list[Path]:
    """The crate's own licence files; battler's and apicula's from licences/ (the fork has none)."""
    d = Path(c["dir"])
    if c["source"] == "path":
        if c["name"].startswith("battler"):
            return [LICENCES / "battler" / "LICENSE"]
        if c["name"] == "apicula":
            return [LICENCES / "apicula" / "LICENSE"]
        if is_ours(c):
            return []
    return sorted(p for p in d.iterdir() if p.is_file() and LICENCE_FILE.match(p.name)) if d.is_dir() else []


def standard_texts(spdx: str) -> list[str]:
    ids = re.findall(r"[A-Za-z0-9.+-]+", spdx.replace("/", " OR "))
    return sorted({TEXTS[i] for i in ids if i in TEXTS})


# ---------------------------------------------------------------- writing


def source_line(tag: str) -> str:
    url = os.environ.get(SOURCE_ENV) or load_components()["source_url_default"]
    # the commit, not a tag: release.sh refuses to build unless it is on the fork's branch, so the
    # link always holds the exact source (a tag would need someone to remember to push it)
    rev = melonds_pin.read_pin()["REV"]
    return (
        f"The complete corresponding source code of this build is at {url} (tag {tag}: the Rust "
        f"library linked into it and the build scripts) and at {melonds_pin.FORK_URL}/tree/{rev} "
        f"(melonDS 1.1 with Duotone's changes, the commit named in emulator/melonds.pin). "
        f"We keep it there for at least three years after this release and for as long as we "
        f"offer this build; if it is ever missing, ask us (the contact on the download page) "
        f"and we will send it."
    )


def build_tag() -> str:
    ver = os.environ.get("DUOTONE_VERSION", "0.1.0")
    sha = (_run("git", "rev-parse", "--short=10", "HEAD", cwd=ROOT) or "").strip()
    del sha  # the public repository has its own history: the tag alone names this build there
    return f"v{ver}"


def wrap(text: str, indent: str = "  ", width: int = 96) -> str:
    import textwrap

    return "\n".join(
        textwrap.fill(
            p,
            width,
            initial_indent=indent,
            subsequent_indent=indent,
            break_on_hyphens=False,
            break_long_words=False,
        )
        for p in text.split("\n")
    )


def render(
    platform: str,
    comps: list[dict],
    linked: list[dict],
    tools: list[dict],
    versions: dict[str, str],
    tag: str,
    credits_only: list[dict],
) -> str:
    title, target = PLATFORMS[platform]
    out = [
        f"Duotone {tag}: third-party notices",
        f"Platform: {title} ({target})",
        "",
        wrap(
            "Duotone is a free fan project, not affiliated with or endorsed by Nintendo, Game Freak, "
            "Creatures or The Pokémon Company. Pokémon and all related names are trademarks of Nintendo, "
            "Game Freak, Creatures and The Pokémon Company. Duotone contains none of the original game's "
            "files: it builds the game from your own copy on your device.",
            "",
        ),
        "",
        "SOURCE CODE (GNU GPL version 3)",
        wrap(source_line(tag)),
        "",
        wrap(
            "Full licence texts are in the LICENSES folder next to this file: LICENSES/texts/ (the "
            "GPL, LGPL, Apache and other standard texts), LICENSES/<component>/ (each component's own "
            "licence and copyright files) and LICENSES/rust/<crate>-<version>/.",
            "",
        ),
        "",
        "=" * 96,
        "1. COMPONENTS",
        "=" * 96,
        "",
    ]
    for c in comps:
        out.append(f"-- {c['name']} [{c['id']}]")
        line = f"  Licence: {c['licence']}"
        if versions.get(c["id"]):
            line += f"    Version: {versions[c['id']]}"
        out.append(line)
        if c.get("url"):
            out.append(f"  Home: {c['url']}")
        how = {
            "static": "built into the program",
            "part": "part of melonDS's source, built into the program",
            "dynamic": "its own library file(s) in this package",
        }.get(c["how"], c["how"])
        out.append(f"  In this app: {how}")
        pats = file_patterns(c, platform)
        if pats and c["how"] != "static":
            out.append(f"  Files: {', '.join(pats)}")
        refs = [f"LICENSES/texts/{t}.txt" for t in c.get("texts", [])] + [
            f"LICENSES/{f}" for f in c.get("licence_files", [])
        ]
        if refs:
            out.append(f"  Licence text: {', '.join(refs)}")
        if c.get("notice"):
            out.append(wrap(c["notice"]))
        out.append("")
    out += [
        "=" * 96,
        "2. RUST CRATES (inside the app's Rust library, libduo_engine_c)",
        "=" * 96,
        "",
        wrap(
            "Each line: crate version, licence, licence files. Crates under a choice of licences "
            "(\"MIT OR Apache-2.0\") are used under the first one named; the texts of all are included.",
            "",
        ),
        "",
    ]
    for c in linked:
        files = (
            rust_dir(c) if (crate_licence_files(c) or not is_ours(c)) else "LICENSES/texts/GPL-3.0.txt (ours)"
        )
        out.append(f"  crate: {c['name']} {c['version']}  [{c['licence'] or 'no licence field'}]  {files}")
    out += [
        "",
        "=" * 96,
        "3. USED ONLY TO BUILD (code generators and build scripts; not in the program)",
        "=" * 96,
        "",
    ]
    for c in tools:
        out.append(f"  build: {c['name']} {c['version']}  [{c['licence']}]")
    out += ["", "=" * 96, "4. CREDITS", "=" * 96, ""]
    for c in credits_only:
        out.append(f"-- {c['name']} [{c['id']}]")
        out.append(wrap(c["notice"]))
        out.append("")
    return "\n".join(out).rstrip() + "\n"


def rust_dir(c: dict) -> str:
    return f"LICENSES/rust/{c['name']}-{c['version']}/"


def write(platform: str, out: Path, meta: dict | None = None) -> dict:
    """Write the notices, LICENSES/ and credits.json into out; return a summary."""
    data = load_components()
    comps = components_for(platform, data)
    linked, tools = crates_from_metadata(meta or cargo_metadata(platform))
    versions = {c["id"]: version_of(c, platform) for c in comps}
    tag = build_tag()
    lic = out / "LICENSES"
    if lic.exists():
        shutil.rmtree(lic)
    lic.mkdir(parents=True)
    texts = {t for c in comps for t in c.get("texts", [])} | {"GPL-3.0"}
    for c in comps:
        for f in c.get("licence_files", []):
            dst = lic / f
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(LICENCES / f, dst)
    missing = []
    for c in linked:
        files = crate_licence_files(c)
        if is_ours(c):
            continue
        d = lic / "rust" / f"{c['name']}-{c['version']}"
        d.mkdir(parents=True, exist_ok=True)
        for f in files:
            shutil.copyfile(f, d / f.name)
        std = standard_texts(c["licence"])
        texts |= set(std)
        note = [f"{c['name']} {c['version']}: licence {c['licence'] or '(none given)'}"]
        if c["url"]:
            note.append(f"Source: {c['url']}")
        if not files:
            note.append(
                "The crate carries no licence file of its own; the standard text"
                + (f"(s): {', '.join('../../texts/' + t + '.txt' for t in std)}" if std else ": not found")
            )
            if not std:
                missing.append(f"{c['name']} {c['version']} ({c['licence'] or 'no licence field'})")
        (d / "README.txt").write_text("\n".join(note) + "\n")
    (lic / "texts").mkdir(exist_ok=True)
    for t in sorted(texts):
        shutil.copyfile(LICENCES / "texts" / f"{t}.txt", lic / "texts" / f"{t}.txt")
    text = render(platform, comps, linked, tools, versions, tag, data["credits_only"])
    # Windows: CRLF, so Notepad shows its lines
    with open(
        out / "THIRD_PARTY_NOTICES.txt",
        "w",
        encoding="utf-8",
        newline="\r\n" if platform == "windows" else "\n",
    ) as f:
        f.write(text)
    (out / "credits.json").write_text(
        json.dumps(credits_for(platform), indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    return {
        "components": len(comps),
        "crates": len(linked),
        "build_only": len(tools),
        "dynamic": sum(1 for c in comps if c["how"].startswith("dynamic")),
        "missing": missing,
    }


def credits_for(platform: str) -> dict:
    """tools/release/credits.json with only this platform's entries (entries without "platforms" are
    for all) and the build's tag; the follower Pokemon's artists once players have followers."""
    data = json.loads(CREDITS.read_text())
    data["build"] = build_tag()
    data["platform"] = platform
    if code_modules.switches(release=True).get("followers"):
        data["sections"].append(artists.section())
    for sec in data["sections"]:
        sec["items"] = [i for i in sec["items"] if platform in i.get("platforms", [platform])]
        for i in sec["items"]:
            i.pop("platforms", None)
    return data


# ---------------------------------------------------------------- reading back (check.py)


def notice_crates(text: str) -> set[tuple[str, str]]:
    return {(m.group(1), m.group(2)) for m in re.finditer(r"^  crate: (\S+) (\S+)  ", text, re.MULTILINE)}


def notice_ids(text: str) -> set[str]:
    return set(re.findall(r"^-- .* \[([\w-]+)\]$", text, re.MULTILINE))


def notice_platform(text: str) -> str | None:
    m = re.search(r"^Platform: .* \(([\w-]+)\)$", text, re.MULTILINE)
    if not m:
        return None
    return next((k for k, (_t, tgt) in PLATFORMS.items() if tgt == m.group(1)), None)


def main(argv: list[str]) -> int:
    if len(argv) != 2 or argv[0] not in PLATFORMS:
        print(__doc__, file=sys.stderr)
        return 2
    platform = argv[0]
    if argv[1] == "--list":
        linked, tools = crates_from_metadata(cargo_metadata(platform))
        for c in components_for(platform):
            print(f"{c['id']:20} {c['licence']:40} {version_of(c, platform)}")
        for c in linked:
            print(f"crate {c['name']} {c['version']} [{c['licence']}] {len(crate_licence_files(c))} file(s)")
        print(f"{len(linked)} crates linked, {len(tools)} build-only")
        return 0
    out = Path(argv[1])
    out.mkdir(parents=True, exist_ok=True)
    s = write(platform, out)
    print(
        f"notices ({platform}): {s['components']} components ({s['dynamic']} as library files), "
        f"{s['crates']} Rust crates (+ {s['build_only']} build-only) -> {out / 'THIRD_PARTY_NOTICES.txt'}"
    )
    if s["missing"]:
        print(f"notices: no licence text for: {', '.join(s['missing'])}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
