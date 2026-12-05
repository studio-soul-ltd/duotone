#!/usr/bin/env bash
# Build melonDS 1.1 with the Duotone bottom-screen overlay (macOS, or Windows from Git Bash).
# Windows: emulator/windows/build.sh does it (MSYS2's MinGW-w64 UCRT64 gcc + Qt 6, Rust's
# x86_64-pc-windows-gnu target; emulator/windows/setup.sh installs them once; emulator/README.md
# "Windows build"): a folder with melonDS.exe and every DLL it needs.
# Source goes in third_party/melonDS (gitignored); our change is emulator/melonds-overlay.patch.
# melonDS is GPL-3.0: the patch and this script are what we distribute, not the binary.
#   bash emulator/build_melonds.sh             the developer's build (third_party/melonDS/build)
#   bash emulator/build_melonds.sh --release   the player build (third_party/melonDS/build-release:
#       -DIRON_RELEASE=ON, no control port / test tools / save states / cheats, the engine library
#       built with --features release; docs/RELEASE.md). make release packages it.
set -euo pipefail
cd "$(dirname "$0")/.."
TAG=1.1
# DUOTONE_MELONDS_SRC = another melonDS tree (an agent's own clone / git worktree of
# third_party/melonDS): the tree is reset below, which wipes anyone's work in progress in the shared one
SRC="${DUOTONE_MELONDS_SRC:-third_party/melonDS}"
# DUOTONE_JOBS = compile jobs (default: every core; a busy Mac: 4)
JOBS="${DUOTONE_JOBS:-$(sysctl -n hw.logicalcpu 2>/dev/null || nproc 2>/dev/null || echo 4)}"   # (Windows: no sysctl; set -e stopped the build)
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) exec bash emulator/windows/build.sh "$@" ;;
esac
RELEASE=0
for a in "$@"; do case "$a" in --release) RELEASE=1 ;; esac; done
OUT=$SRC/build
[ "$RELEASE" = 1 ] && OUT=$SRC/build-release

if [ ! -e "$SRC/.git" ]; then   # (-e: a git worktree has a .git file)
  git clone --depth 1 --branch "$TAG" https://github.com/melonDS-emu/melonDS.git "$SRC"
fi
# start from clean upstream source (our scratch clone; the build/ folder is kept)
git -C "$SRC" reset -q --hard
git -C "$SRC" clean -fdq -- src
git -C "$SRC" apply "$PWD/emulator/melonds-overlay.patch"

for p in cmake pkg-config sdl2 qt@6 libarchive enet zstd faad2; do
  brew list --versions "$p" >/dev/null 2>&1 || { echo "missing: brew install $p" >&2; exit 1; }
done

# co-op networking: the Rust client library melonDS links in (coop/, docs/COOP.md); without
# cargo the emulator builds without co-op
COOP_ARGS=()
if command -v cargo >/dev/null 2>&1; then
  (cd coop && cargo build --release -p coop-client)
  COOP_ARGS=(-DIRON_COOP_DIR="$PWD/coop")
else
  echo "cargo not found: building without co-op (brew install rust)" >&2
fi

# the battle engine: the Rust engine library (engine/, docs/BATTLE_ENGINE.md); it needs rustup's
# nightly (engine/rust-toolchain.toml) and battler (make engine-setup); without them, no engine
ENGINE_ARGS=()
RUSTUP_BIN=/opt/homebrew/opt/rustup/bin
if [ -x "$RUSTUP_BIN/cargo" ] && [ -d third_party/battler/battler ] && [ "$RELEASE" = 1 ]; then
  # the player build's own library (no test switches) in its own target folder (engine/target/
  # player-build: its flags differ, sharing engine/target would rebuild everything each way), with
  # the build machine's paths taken out of panic messages (--remap-path-prefix: /Users/<name>/…
  # became /duotone/…, ~/.cargo /cargo; check.py app counts what's left), copied aside
  REMAP="--remap-path-prefix=$PWD=/duotone --remap-path-prefix=$HOME/.cargo=/cargo --remap-path-prefix=$HOME/.rustup=/rustup"
  (cd engine && PATH="$RUSTUP_BIN:$PATH" CARGO_TARGET_DIR="$PWD/target/player-build" RUSTFLAGS="$REMAP" \
    cargo build --release -p duo-engine-capi --features release)
  mkdir -p engine/target/player && cp engine/target/player-build/release/libduo_engine_c.a engine/target/player/
  ENGINE_ARGS=(-DIRON_ENGINE_DIR="$PWD/engine" -DIRON_ENGINE_LIB="$PWD/engine/target/player/libduo_engine_c.a" -DIRON_RELEASE=ON -DENABLE_GDBSTUB=OFF)
elif [ -x "$RUSTUP_BIN/cargo" ] && [ -d third_party/battler/battler ]; then
  (cd engine && PATH="$RUSTUP_BIN:$PATH" cargo build --release -p duo-engine-capi)
  ENGINE_ARGS=(-DIRON_ENGINE_DIR="$PWD/engine" -DIRON_RELEASE=OFF -DENABLE_GDBSTUB=ON)
else
  echo "rustup or third_party/battler missing: building without the battle engine (make engine-setup)" >&2
fi

[ "$RELEASE" = 1 ] && [ ${#ENGINE_ARGS[@]} = 0 ] && { echo "error: the player build needs the battle engine (make engine-setup)" >&2; exit 1; }
# the player build: C / C++ __FILE__ paths (slirp's warnings, asserts) without the build machine's
# folder, as the engine's Rust above
FLAG_ARGS=()
[ "$RELEASE" = 1 ] && FLAG_ARGS=(-DCMAKE_C_FLAGS="-ffile-prefix-map=$PWD=/duotone" -DCMAKE_CXX_FLAGS="-ffile-prefix-map=$PWD=/duotone")
# CMAKE_EXPORT_COMPILE_COMMANDS: build/compile_commands.json for make quality (clang-tidy, cppcheck)
# MACOS_BUNDLE_LIBS stays OFF (melonDS's own bundling script crashed): the player's app gets its
# libraries from tools/release/mac_bundle.py (make release), the developer's links Homebrew's
cmake -S "$SRC" -B "$OUT" -DCMAKE_BUILD_TYPE=Release -DMACOS_BUNDLE_LIBS=OFF -DCMAKE_EXPORT_COMPILE_COMMANDS=ON \
  -DCMAKE_PREFIX_PATH="$(brew --prefix qt@6);$(brew --prefix libarchive)" "${COOP_ARGS[@]}" "${ENGINE_ARGS[@]}" ${FLAG_ARGS[@]+"${FLAG_ARGS[@]}"}
cmake --build "$OUT" -j"$JOBS"
# the app icon: our emblem (art/logo/app_icon.png); a developer's build without it falls back to the
# game's own icon from the ROM (never committed), a player's never does (tools/app_icon.py --dev)
if [ "$RELEASE" = 1 ]; then
  .venv/bin/python tools/app_icon.py icns "$OUT/melonDS.app/Contents/Resources/melon.icns"
  touch "$OUT/melonDS.app"
elif [ -f build/Duotone.nds ]; then
  .venv/bin/python tools/app_icon.py --dev icns "$OUT/melonDS.app/Contents/Resources/melon.icns"
  touch "$OUT/melonDS.app"   # the Finder / Dock pick up the new icon
fi
echo "Built $OUT/melonDS.app"
