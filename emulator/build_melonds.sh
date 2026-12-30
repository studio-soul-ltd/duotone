#!/usr/bin/env bash
# Build our melonDS fork (macOS, Linux, or Windows from Git Bash).
# Windows: emulator/windows/build.sh does it (MSYS2's MinGW-w64 UCRT64 gcc + Qt 6, Rust's
# x86_64-pc-windows-gnu target; emulator/windows/setup.sh installs them once; emulator/README.md
# "Windows build"): a folder with melonDS.exe and every DLL it needs.
# Linux: emulator/linux/build.sh, the developer's build only (emulator/README.md "Linux build").
# Source = our fork studio-soul-ltd/melonDS at the commit in emulator/melonds.pin, cloned by
# emulator/setup_melonds.sh into third_party/melonDS (gitignored) or $DUOTONE_MELONDS_SRC. The
# tree is built as it is (a developer's edits count); --release refuses a tree that isn't exactly
# the pin (emulator/setup_melonds.sh --release). melonDS is GPL-3.0: the fork's source is what we distribute.
#   bash emulator/build_melonds.sh             the developer's build (third_party/melonDS/build)
#   bash emulator/build_melonds.sh --release   the player build (third_party/melonDS/build-release:
#       -DIRON_RELEASE=ON, no control port / test tools / save states / cheats, the engine library
#       built with --features release; docs/RELEASE.md). make release packages it.
set -euo pipefail
cd "$(dirname "$0")/.."
# DUOTONE_MELONDS_SRC = another melonDS clone (an agent's own). Nothing here destroys work, but
# setup_melonds.sh (run first) moves a clean tree detached at BASE or an older fork commit to REV:
# to build an older commit, put the tree on a branch (git worktree add -b) or run cmake yourself
SRC="${DUOTONE_MELONDS_SRC:-third_party/melonDS}"
# DUOTONE_VERSION=X.Y.Z = the version the app writes in its reports (default 0.1.0; the Linux build: always)
VERSION=${DUOTONE_VERSION:-0.1.0}
# DUOTONE_TESTER=ON = a tester's build (with --release; docs/RELEASE.md "Testers' builds")
TESTER=${DUOTONE_TESTER:-OFF}
# DUOTONE_JOBS = compile jobs (default: every core; a busy Mac: 4)
JOBS="${DUOTONE_JOBS:-$(sysctl -n hw.logicalcpu 2>/dev/null || nproc 2>/dev/null || echo 4)}"   # (Windows: no sysctl; set -e stopped the build)
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) exec bash emulator/windows/build.sh "$@" ;;
  Linux) exec bash emulator/linux/build.sh "$@" ;;
esac
RELEASE=0
for a in "$@"; do case "$a" in --release) RELEASE=1 ;; esac; done
OUT=$SRC/build
[ "$RELEASE" = 1 ] && OUT=$SRC/build-release

# our fork at the pinned commit (clones / migrates if needed; never destroys work, but a clean
# detached older tree moves to REV: see above); --release: clean pin only
DUOTONE_MELONDS_SRC="$SRC" bash emulator/setup_melonds.sh $([ "$RELEASE" = 1 ] && echo --release)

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

# the engine library (engine/, docs/BATTLE_ENGINE.md: the battle engine and the game data reader):
# the app needs it; it needs rustup's nightly (engine/rust-toolchain.toml) and battler (make engine-setup)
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
  echo "error: the app needs the engine library: rustup or third_party/battler missing (make engine-setup)" >&2
  exit 1
fi
# the player build: C / C++ __FILE__ paths (slirp's warnings, asserts) without the build machine's
# folder, as the engine's Rust above
FLAG_ARGS=()
[ "$RELEASE" = 1 ] && FLAG_ARGS=(-DCMAKE_C_FLAGS="-ffile-prefix-map=$PWD=/duotone" -DCMAKE_CXX_FLAGS="-ffile-prefix-map=$PWD=/duotone")
# CMAKE_EXPORT_COMPILE_COMMANDS: build/compile_commands.json for make quality (clang-tidy, cppcheck)
# MACOS_BUNDLE_LIBS stays OFF (melonDS's own bundling script crashed): the player's app gets its
# libraries from tools/release/mac_bundle.py (make release), the developer's links Homebrew's
cmake -S "$SRC" -B "$OUT" -DCMAKE_BUILD_TYPE=Release -DMACOS_BUNDLE_LIBS=OFF -DCMAKE_EXPORT_COMPILE_COMMANDS=ON \
  -DCMAKE_PREFIX_PATH="$(brew --prefix qt@6);$(brew --prefix libarchive)" -DIRON_MAILBOX_DIR="$PWD/src/mailboxes" \
  -DDUOTONE_VERSION_NAME="$VERSION" -DDUOTONE_TESTER="$TESTER" \
  "${COOP_ARGS[@]}" "${ENGINE_ARGS[@]}" ${FLAG_ARGS[@]+"${FLAG_ARGS[@]}"}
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
