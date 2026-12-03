#!/usr/bin/env bash
# Builds our melonDS (melonDS 1.1 + emulator/melonds-overlay.patch) for Windows x64, from Git Bash.
# Run through emulator/build_melonds.sh (make emulator); emulator/windows/setup.sh installs the
# tools first. Result: third_party/melonDS/build/melonDS.exe with every DLL it needs beside it
# (Qt and its plugins, SDL2, MinGW's runtime ...), so it starts from anywhere.
#   DUOTONE_KEEP_SRC=1   build third_party/melonDS as it is (no reset + patch: for working on the
#                        patch on Windows; then make the patch with git diff there)
#   DUOTONE_MELONDS_SRC=DIR  the melonDS clone to use (default third_party/melonDS; an agent's
#                        checkout, whose third_party is the lead's, builds its own elsewhere)
#   --release            the player build (docs/RELEASE.md "The Windows app"): $SRC/build-release with
#                        -DIRON_RELEASE=ON (no control port, test tools, save states, cheats, GDB stub),
#                        the engine library built with --features release and the build machine's
#                        paths remapped (engine/target/player-build -> engine/target/player-windows/),
#                        our icon + "Duotone" version info in the exe, and $SRC/build-release/app/ =
#                        the exe (stripped) with only the Qt plugins we use (WIN_PLUGINS) and the
#                        DLLs they and it load, plus qt.conf (plugins from the app's folder only).
#                        tools/release/windows_release.sh packages that folder.
#   DUOTONE_VERSION=X.Y.Z  the version in the player exe's properties (default 0.1.0)
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
TAG=1.1
SRC=${DUOTONE_MELONDS_SRC:-third_party/melonDS}
RELEASE=0
for a in "$@"; do case "$a" in --release) RELEASE=1 ;; esac; done
OUT=$SRC/build
[ $RELEASE = 1 ] && OUT=$SRC/build-release
VERSION=${DUOTONE_VERSION:-0.1.0}
PY=$ROOT/.venv/Scripts/python
MSYS=${MSYS2_ROOT:-/c/msys64}
UCRT=$MSYS/ucrt64
RUST_TARGET=x86_64-pc-windows-gnu
for t in g++ cmake ninja pkg-config windeployqt6; do
  [ -x "$UCRT/bin/$t.exe" ] || [ -x "$UCRT/bin/$t" ] || { echo "missing $UCRT/bin/$t: run bash emulator/windows/setup.sh" >&2; exit 1; }
done
# MinGW's tools first (gcc, cmake, ninja, pkg-config, and dlltool, which Rust's GNU target uses);
# rustup's cargo after them
export PATH="$UCRT/bin:$HOME/.cargo/bin:$PATH"

if [ ! -e "$SRC/.git" ]; then   # (-e: a git worktree has a .git file)
  git clone --depth 1 --branch "$TAG" https://github.com/melonDS-emu/melonDS.git "$SRC"
  DUOTONE_KEEP_SRC=0
fi
if [ "${DUOTONE_KEEP_SRC:-0}" != 1 ]; then
  # start from clean upstream source (our scratch clone; the build/ folder is kept)
  git -C "$SRC" reset -q --hard
  git -C "$SRC" clean -fdq -- src
  git -C "$SRC" apply "$ROOT/emulator/melonds-overlay.patch"
fi
if [ $RELEASE = 1 ]; then
  # the player exe's icon and properties: our emblem (tools/app_icon.py; never the game's icon) for
  # the exe (res/melon.ico, the .rc's ICON 100) and the window (":/melon-icon" = res/icon/
  # melon_256x256.png, main.cpp setWindowIcon); the .rc's version strings say Duotone (melonDS is
  # credited in them and in About). These files are restored by the reset above on every build.
  "$PY" tools/app_icon.py ico "$SRC/res/melon.ico"
  "$PY" tools/app_icon.py png 256 "$SRC/res/icon/melon_256x256.png"
  RCV=$(echo "$VERSION" | sed 's/[^0-9.]//g; s/\./,/g')
  while [ "$(echo "$RCV" | tr -cd , | wc -c)" -lt 3 ]; do RCV="$RCV,0"; done
  sed -i \
    -e "s/^FILEVERSION .*/FILEVERSION $RCV/" -e "s/^PRODUCTVERSION .*/PRODUCTVERSION $RCV/" \
    -e 's/"CompanyName", ".*"/"CompanyName", "Studio Soul"/' \
    -e "s/\"FileVersion\", \".*\"/\"FileVersion\", \"$VERSION\"/" \
    -e 's/"FileDescription", ".*"/"FileDescription", "Duotone"/' \
    -e 's/"InternalName", ".*"/"InternalName", "Duotone"/' \
    -e 's/"LegalCopyright", ".*"/"LegalCopyright", "Studio Soul. Duotone is built on melonDS (2016-2025 melonDS team). GPLv3"/' \
    -e 's/"OriginalFilename", ".*"/"OriginalFilename", "Duotone.exe"/' \
    -e 's/"ProductName", ".*"/"ProductName", "Duotone"/' \
    -e "s/\"ProductVersion\", \".*\"/\"ProductVersion\", \"$VERSION\"/" \
    "$SRC/res/melon.rc.in"
  # the exe's manifest (the .rc's resource 24): our name, Windows 10 / 11, and asInvoker = never
  # asks for administrator rights (docs/RELEASE.md "Not looking like malware": a program without
  # one is guessed at by Windows' installer detection, and a request for admin rights is a flag)
  cat > "$SRC/res/xp.manifest.in" <<MANIFEST
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<assemblyIdentity name="StudioSoul.Duotone" processorArchitecture="\${WIN32_ARCHITECTURE}" version="$(echo "$RCV" | tr , .)" type="win32"/>
<description>Duotone</description>
<dependency>
  <dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
      processorArchitecture="\${WIN32_ARCHITECTURE}" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly>
</dependency>
<trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
  <security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security>
</trustInfo>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
  <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
</compatibility>
</assembly>
MANIFEST
fi

has_target() { rustup target list --toolchain "$1" --installed 2>/dev/null | grep -qx "$RUST_TARGET"; }
# the battle engine (engine/, docs/BATTLE_ENGINE.md; it carries the co-op client too: only one
# Rust library can be linked), else co-op alone (coop/), else neither
RUST_ARGS=()
NIGHTLY=$(sed -n 's/^channel = "\(.*\)"/\1/p' engine/rust-toolchain.toml)
if command -v rustup >/dev/null 2>&1 && has_target "$NIGHTLY" && [ -d third_party/battler/battler ] && [ $RELEASE = 1 ]; then
  # the player build's own library (no test switches: --features release) in its own target folder
  # (other flags than the developer's), with this PC's folders taken out of panic messages: the
  # checkout, the lead's ~/Duotone (third_party is a junction to it in an agent checkout), Cargo's
  # and rustup's homes, each in both spellings rustc may see (C:\... and C:/...). check.py win
  # counts any C:\Users\ path left in the exe. CARGO_ENCODED_RUSTFLAGS: one flag per \x1f, so a
  # folder with a space can't split a flag.
  flags=()
  for d in "$ROOT" "$HOME/Duotone" "${CARGO_HOME:-$HOME/.cargo}" "${RUSTUP_HOME:-$HOME/.rustup}"; do
    [ -d "$d" ] || continue
    case "$d" in "${CARGO_HOME:-$HOME/.cargo}") to=/cargo ;; "${RUSTUP_HOME:-$HOME/.rustup}") to=/rustup ;; *) to=/duotone ;; esac
    flags+=("--remap-path-prefix=$(cygpath -w "$d")=$to" "--remap-path-prefix=$(cygpath -m "$d")=$to")
  done
  ENC=$(IFS=$'\x1f'; echo "${flags[*]}")
  (cd engine && CARGO_TARGET_DIR="$ROOT/engine/target/player-build" CARGO_ENCODED_RUSTFLAGS="$ENC" \
    cargo build --release --target "$RUST_TARGET" -p duo-engine-capi --features release)
  mkdir -p engine/target/player-windows
  cp engine/target/player-build/$RUST_TARGET/release/libduo_engine_c.a engine/target/player-windows/
  RUST_ARGS=(-DIRON_ENGINE_DIR="$(cygpath -m "$ROOT/engine")" -DIRON_COOP_DIR="$(cygpath -m "$ROOT/coop")"
    -DIRON_ENGINE_LIB="$(cygpath -m "$ROOT/engine/target/player-windows/libduo_engine_c.a")" -DIRON_RELEASE=ON -DENABLE_GDBSTUB=OFF)
elif command -v rustup >/dev/null 2>&1 && has_target "$NIGHTLY" && [ -d third_party/battler/battler ]; then
  (cd engine && cargo build --release --target "$RUST_TARGET" -p duo-engine-capi)
  RUST_ARGS=(-DIRON_ENGINE_DIR="$(cygpath -m "$ROOT/engine")" -DIRON_COOP_DIR="$(cygpath -m "$ROOT/coop")")
elif command -v rustup >/dev/null 2>&1 && has_target stable; then
  echo "note: no battler or no $RUST_TARGET for $NIGHTLY: building without the battle engine" >&2
  (cd coop && cargo +stable build --release --target "$RUST_TARGET" -p coop-client)
  RUST_ARGS=(-DIRON_COOP_DIR="$(cygpath -m "$ROOT/coop")")
else
  echo "note: no rustup with $RUST_TARGET (emulator/windows/setup.sh): building without the engine and co-op" >&2
fi

[ $RELEASE = 1 ] && ! printf '%s\n' "${RUST_ARGS[@]}" | grep -q IRON_RELEASE=ON && { echo "error: the player build needs the battle engine (sh engine/setup.sh, emulator/windows/setup.sh)" >&2; exit 1; }
# the player build: C / C++ __FILE__ paths without this PC's folders (as the engine's Rust above)
FLAG_ARGS=()
if [ $RELEASE = 1 ]; then
  map="-ffile-prefix-map=$(cygpath -m "$ROOT")=/duotone -ffile-prefix-map=$(cygpath -m "$SRC")=/melonds -ffile-prefix-map=$(cygpath -m "$HOME")=/home"
  FLAG_ARGS=(-DCMAKE_C_FLAGS="$map" -DCMAKE_CXX_FLAGS="$map")
fi
cmake -S "$(cygpath -m "$SRC")" -B "$(cygpath -m "$OUT")" -G Ninja -DCMAKE_BUILD_TYPE=Release -DUSE_QT6=ON \
  -DCMAKE_PREFIX_PATH="$(cygpath -m "$UCRT")" "${RUST_ARGS[@]}" ${FLAG_ARGS[@]+"${FLAG_ARGS[@]}"}
cmake --build "$(cygpath -m "$OUT")" -j"$(nproc)"

# Next to the exe: Qt's DLLs and plugins, then every other DLL it or they load from MinGW's folder
# (SDL2, libarchive, zstd, the compiler's runtime ...), found by reading each file's imports until
# nothing new turns up.
#   developer's build: windeployqt (every plugin, ~130 DLLs: Qt Multimedia's FFmpeg plugin pulls
#     in FFmpeg and its codecs);
#   player build: only WIN_PLUGINS into $OUT/app/ (a clean folder each time). Qt Multimedia without
#     a media backend plugin still has QAudioSink, QSoundEffect and QMediaDevices (all Duotone uses:
#     IronSaveMusic, Kyurem's cry): its WASAPI audio is inside Qt6Multimedia.dll. qt.conf points
#     Qt at the app's folder only (MSYS2's Qt would also look in its compiled-in C:/msys64 prefix).
WIN_PLUGINS=(
  platforms/qwindows.dll                         # the window system
  styles/qmodernwindowsstyle.dll                 # the Windows look (melonDS's dialogs)
  imageformats/qgif.dll imageformats/qico.dll imageformats/qjpeg.dll   # (PNG is built in)
  networkinformation/qnetworklistmanager.dll     # QtNetwork's reachability (co-op; not qglib: glib)
  tls/qschannelbackend.dll tls/qcertonlybackend.dll   # TLS on Windows' own Schannel
)
if [ $RELEASE = 1 ]; then
  DEST=$OUT/app
  rm -rf "$DEST"; mkdir -p "$DEST"
  cp "$OUT/melonDS.exe" "$DEST/"
  strip -s "$DEST/melonDS.exe"   # symbol names (no paths) only; the program is the same
  todo=("$DEST/melonDS.exe")
  for p in "${WIN_PLUGINS[@]}"; do
    mkdir -p "$DEST/$(dirname "$p")"
    cp "$UCRT/share/qt6/plugins/$p" "$DEST/$p"
    todo+=("$DEST/$p")
  done
  printf '[Paths]\nPrefix = .\nPlugins = .\n' > "$DEST/qt.conf"
else
  DEST=$OUT
  windeployqt6 --release --no-translations --no-system-d3d-compiler --no-opengl-sw "$(cygpath -m "$DEST/melonDS.exe")" >/dev/null
  todo=("$DEST/melonDS.exe" "$DEST"/*/*.dll)   # the exe and Qt's plugins
fi
EXE=$DEST/melonDS.exe
declare -A seen=()
# DLLs loaded by name at run time (no import entry to follow): MSYS2's SDL2.dll is sdl2-compat,
# which loads SDL3.dll itself (without it SDL2 shows "Failed loading SDL3 library." in a message
# box and the exe hangs before its window opens)
for dll in SDL3.dll; do
  [ -f "$UCRT/bin/$dll" ] || continue
  cp "$UCRT/bin/$dll" "$DEST/"
  todo+=("$DEST/$dll")
done
while [ ${#todo[@]} -gt 0 ]; do
  f=${todo[0]}; todo=("${todo[@]:1}")
  while IFS= read -r dll; do
    key=${dll,,}
    [ -n "${seen[$key]:-}" ] && continue
    seen[$key]=1
    if [ -f "$UCRT/bin/$dll" ]; then
      [ -f "$DEST/$dll" ] || cp "$UCRT/bin/$dll" "$DEST/"
      todo+=("$DEST/$dll")
    fi
  done < <(objdump -p "$f" | sed -n 's/^\s*DLL Name: //p' | tr -d '\r')
done
[ $RELEASE = 1 ] && echo "player build: $DEST ($(ls "$DEST"/*.dll | wc -l) DLLs + $(ls "$DEST"/*/*.dll | wc -l) plugins, $(du -sh "$DEST" | cut -f1))"
echo "Built $EXE"
