"""Make a Mac app run without Homebrew (make release; docs/RELEASE.md "The Mac app").

    python tools/release/mac_bundle.py APP

melonDS is built against Homebrew's Qt, SDL, libarchive, zstd, enet, faad2 … and its own bundling
script crashed (build_melonds.sh keeps MACOS_BUNDLE_LIBS=OFF); Qt's macdeployqt drags in every
plugin Homebrew's Qt has (QML, 3D, PDF …) and fails on their missing parts. So this does it by hand:

  1. Qt plugins we use (PLUGINS) -> Contents/PlugIns/<kind>/, a qt.conf that points Qt there
     (Homebrew's QtCore would otherwise also look in /opt/homebrew/share/qt/plugins);
  2. every library the program and those plugins load from outside the system (otool -L,
     @rpath resolved through each file's own LC_RPATHs), and theirs, over and over ->
     Contents/Frameworks/ (frameworks as a minimal X.framework: Versions/A/X + Resources);
     sdl2-compat loads SDL3 itself at run time from @loader_path/libSDL3.dylib: copied there;
  3. install names rewritten (install_name_tool): ids @rpath/<name>, references to them likewise,
     every old LC_RPATH removed and one into Contents/Frameworks added per file;
  4. the program's debug map stripped (strip -S: object file paths of the build machine);
  5. ad-hoc signed (codesign -s -), inside out: Apple Silicon refuses to load unsigned code, and
     install_name_tool breaks the signatures Homebrew's files had.

tools/release/check.py app (mac_problems) proves it: nothing outside the system or the app is
referenced, the signature verifies, and with --run the program starts with /opt/homebrew and
/usr/local unreadable (sandbox-exec) and loads nothing from them.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
from pathlib import Path

# Qt plugins Duotone needs: the window system, the Mac look, pictures (PNG is built in), sound
# (QAudioSink / QSoundEffect: IronSaveMusic, Kyurem's cry), network reachability and TLS on the
# system's own library (QtNetwork, co-op). Anything else Homebrew's Qt has stays out.
PLUGINS = [
    "platforms/libqcocoa.dylib",
    "styles/libqmacstyle.dylib",
    "imageformats/libqgif.dylib",
    "imageformats/libqico.dylib",
    "imageformats/libqjpeg.dylib",
    "multimedia/libdarwinmediaplugin.dylib",
    "networkinformation/libqapplenetworkinformation.dylib",
    "tls/libqsecuretransportbackend.dylib",
    "tls/libqcertonlybackend.dylib",
]

SYSTEM = ("/System/", "/usr/lib/")


def run(*cmd: str) -> str:
    return subprocess.run(cmd, check=True, capture_output=True, text=True).stdout


def brew_prefix() -> Path:
    try:
        return Path(run("brew", "--prefix").strip())
    except (OSError, subprocess.CalledProcessError):
        return Path("/opt/homebrew")


def is_macho(p: Path) -> bool:
    try:
        with open(p, "rb") as f:
            magic = f.read(4)
    except OSError:
        return False
    return magic in (b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xfe\xed\xfa\xcf")


def install_id(p: Path) -> str | None:
    out = run("otool", "-D", str(p)).splitlines()
    return out[1].strip() if len(out) > 1 else None


def deps(p: Path) -> list[str]:
    """The libraries p loads (otool -L), its own id left out."""
    own = install_id(p)
    out = []
    for line in run("otool", "-L", str(p)).splitlines()[1:]:
        name = line.strip().split(" (compatibility")[0]
        if name and name != own:
            out.append(name)
    return out


def rpaths(p: Path) -> list[str]:
    out, lines = [], run("otool", "-l", str(p)).splitlines()
    for i, line in enumerate(lines):
        if line.strip() == "cmd LC_RPATH":
            for follow in lines[i + 1 : i + 4]:
                follow = follow.strip()
                if follow.startswith("path "):
                    out.append(follow[5:].split(" (offset")[0])
    return out


def resolve(ref: str, origin: Path, exe_dir: Path) -> Path | None:
    """Where a reference of the ORIGINAL file `origin` points on this Mac (None = not found)."""

    def expand(s: str) -> str:
        return s.replace("@loader_path", str(origin.parent)).replace("@executable_path", str(exe_dir))

    if ref.startswith("@rpath/"):
        for rp in rpaths(origin):
            cand = Path(expand(rp)) / ref[len("@rpath/") :]
            if cand.exists():
                return cand.resolve()
        return None
    cand = Path(expand(ref))
    return cand.resolve() if cand.exists() else None


def framework_of(ref: str) -> tuple[str, str] | None:
    """('QtGui', 'Versions/A/QtGui') for a reference into a framework."""
    if ".framework/" not in ref:
        return None
    head, tail = ref.split(".framework/", 1)
    return head.rsplit("/", 1)[-1], tail


class Bundler:
    def __init__(self, app: Path) -> None:
        self.app = app
        self.contents = app / "Contents"
        self.fw = self.contents / "Frameworks"
        self.plugins = self.contents / "PlugIns"
        self.exe = self.contents / "MacOS" / plist_executable(app)
        self.prefix = brew_prefix()
        # real path on this Mac -> (new install name, the copy in the app)
        self.copied: dict[Path, tuple[str, Path]] = {}
        # the copy in the app -> the file it came from (its rpaths resolve the copy's @rpath refs)
        self.origin: dict[Path, Path] = {}

    def external(self, ref: str) -> bool:
        return not ref.startswith(SYSTEM) and not ref.startswith(("@executable_path/../Frameworks",))

    def copy_lib(self, real: Path, ref: str, name: str | None = None) -> tuple[str, Path]:
        if real in self.copied:
            return self.copied[real]
        fw = framework_of(ref)
        if fw:
            fname, tail = fw
            src_root = Path(str(real).split(f"{fname}.framework/")[0]) / f"{fname}.framework"
            dst_root = self.fw / f"{fname}.framework"
            version = tail.split("/")[1] if tail.startswith("Versions/") else "A"
            vdir = dst_root / "Versions" / version
            (vdir).mkdir(parents=True, exist_ok=True)
            dst = vdir / fname
            shutil.copy2(real, dst)
            res = src_root / "Versions" / version / "Resources"
            if res.is_dir():
                shutil.copytree(res, vdir / "Resources", symlinks=False, dirs_exist_ok=True)
            for link, target in (
                ("Versions/Current", version),
                (fname, f"Versions/Current/{fname}"),
                ("Resources", "Versions/Current/Resources"),
            ):
                lp = dst_root / link
                if not lp.is_symlink() and (link != "Resources" or (vdir / "Resources").exists()):
                    lp.symlink_to(target)
            new = f"@rpath/{fname}.framework/Versions/{version}/{fname}"
        else:
            name = name or Path(ref).name
            dst = self.fw / name
            shutil.copy2(real, dst)
            new = f"@rpath/{name}"
        dst.chmod(0o755)
        self.copied[real] = (new, dst)
        self.origin[dst] = real
        return new, dst

    def fix(self, f: Path, origin: Path, rpath: str, queue: list) -> None:
        """Copy what f needs, rewrite its references and rpaths."""
        args: list[str] = []
        for ref in deps(f):
            if not self.external(ref):
                continue
            real = resolve(ref, origin, self.exe.parent if origin == self.exe else origin.parent)
            if real is None and ref.startswith("@rpath/"):
                # Qt frameworks find each other through their rpath; Homebrew links them all here too
                cand = self.prefix / "lib" / ref[len("@rpath/") :]
                real = cand.resolve() if cand.exists() else None
            if real is None:
                raise SystemExit(f"mac_bundle: {f.name} needs {ref}, not found")
            known = real in self.copied
            new, dst = self.copy_lib(real, ref)
            if not known:
                queue.append(dst)
            if new != ref:
                args += ["-change", ref, new]
        for rp in dict.fromkeys(rpaths(f)):
            args += ["-delete_rpath", rp]
        args += ["-add_rpath", rpath]
        if f != self.exe and install_id(f):
            new_id = next((v[0] for v in self.copied.values() if v[1] == f), None)
            if new_id:
                args += ["-id", new_id]
        run("install_name_tool", *args, str(f))

    def rpath_for(self, f: Path) -> str:
        rel = os.path.relpath(self.fw, f.parent)
        return "@loader_path" if rel == "." else f"@loader_path/{rel}"

    def go(self) -> None:
        for d in (self.fw, self.plugins):
            if d.exists():
                shutil.rmtree(d)
        self.fw.mkdir(parents=True)
        queue: list[Path] = [self.exe]
        self.origin[self.exe] = self.exe
        plugin_root = self.prefix / "share" / "qt" / "plugins"
        for rel in PLUGINS:
            src = (plugin_root / rel).resolve()
            if not src.exists():
                raise SystemExit(f"mac_bundle: Qt plugin {plugin_root / rel} missing")
            dst = self.plugins / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)
            dst.chmod(0o755)
            self.origin[dst] = src
            queue.append(dst)
        # sdl2-compat finds SDL3 by itself (dlopen), not through a load command
        sdl3 = self.prefix / "opt" / "sdl3" / "lib" / "libSDL3.0.dylib"
        if any("libSDL2" in d for d in deps(self.exe)):
            if not sdl3.exists():
                raise SystemExit(
                    "mac_bundle: libSDL2 is sdl2-compat but SDL3 isn't installed (brew install sdl3)"
                )
            _, dst = self.copy_lib(sdl3.resolve(), "libSDL3.dylib", "libSDL3.dylib")
            queue.append(dst)
        done: set[Path] = set()
        while queue:
            f = queue.pop(0)
            if f in done:
                continue
            done.add(f)
            rp = "@executable_path/../Frameworks" if f == self.exe else self.rpath_for(f)
            self.fix(f, self.origin[f], rp, queue)
        # debug-map entries (the Rust library's object paths: /Users/<name>/…/libduo_engine_c.a(…))
        # out of the program; the code is untouched
        run("strip", "-S", str(self.exe))
        (self.contents / "Resources").mkdir(exist_ok=True)
        (self.contents / "Resources" / "qt.conf").write_text("[Paths]\nPlugins = PlugIns\n")
        self.sign()
        print(f"mac_bundle: {len(self.copied)} libraries, {len(PLUGINS)} Qt plugins into {self.app.name}")

    def sign(self) -> None:
        """Ad-hoc signatures, inside out (a framework's binary, then the framework, … the app)."""
        files = [
            p
            for p in self.app.rglob("*")
            if p.is_file() and not p.is_symlink() and is_macho(p) and p != self.exe
        ]
        for f in files:
            run("codesign", "--force", "--sign", "-", "--timestamp=none", str(f))
        for fwk in sorted(self.fw.glob("*.framework")):
            run("codesign", "--force", "--sign", "-", "--timestamp=none", str(fwk))
        run("codesign", "--force", "--sign", "-", "--timestamp=none", str(self.app))


def plist_executable(app: Path) -> str:
    # plutil, not plistlib: melonDS's Info.plist has <key> inside an <array>, which plistlib refuses
    try:
        return run(
            "plutil", "-extract", "CFBundleExecutable", "raw", str(app / "Contents" / "Info.plist")
        ).strip()
    except subprocess.CalledProcessError:
        return "melonDS"


def main(argv: list[str]) -> int:
    if len(argv) != 1 or not argv[0].endswith(".app"):
        print(__doc__, file=sys.stderr)
        return 2
    Bundler(Path(argv[0]).resolve()).go()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
