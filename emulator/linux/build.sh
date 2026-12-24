#!/usr/bin/env bash
# Builds our melonDS fork (emulator/melonds.pin) on Linux: the developer's build only, for test
# windows on the farm (farm/README.md "Adding a Linux machine"). Run through
# emulator/build_melonds.sh (make emulator). Result: <melonDS clone>/build/melonDS, which uses the
# system's own Qt, SDL2 and so on.
#   DUOTONE_MELONDS_SRC=DIR  the melonDS clone to use (default third_party/melonDS)
#   DUOTONE_JOBS=N           compile jobs (default: every core)
# Written on the Mac (2026-12-23) and not run on Linux yet: emulator/README.md "Linux build".
set -euo pipefail
cd "$(dirname "$0")/../.."
[ $# = 0 ] || { echo "the Linux build is the developer's only: no $*" >&2; exit 2; }
SRC="${DUOTONE_MELONDS_SRC:-third_party/melonDS}"
OUT=$SRC/build

# what the fork's CMake files look for, all said at once instead of one failed run each
missing=()
for tool in cmake ninja g++ pkg-config cargo; do command -v "$tool" >/dev/null || missing+=("$tool"); done
if command -v pkg-config >/dev/null; then
  for lib in Qt6Core Qt6Multimedia Qt6OpenGLWidgets Qt6Svg sdl2 libarchive libzstd faad2 libenet x11 egl wayland-client; do
    pkg-config --exists "$lib" || missing+=("$lib (pkg-config)")
  done
fi
# (a CMake package without a pkg-config file: how the fork finds Wayland)
compgen -G "/usr/share/ECM*/cmake/ECMConfig.cmake" >/dev/null || missing+=("extra-cmake-modules (CMake)")
if [ ${#missing[@]} -gt 0 ]; then
  printf 'missing: %s\n' "${missing[@]}" >&2
  echo "Fedora's packages for them: emulator/README.md \"Linux build\"" >&2
  exit 1
fi
[ -d third_party/battler/battler ] || { echo "battler is missing: sh engine/setup.sh" >&2; exit 1; }

DUOTONE_MELONDS_SRC="$SRC" bash emulator/setup_melonds.sh

# the engine library, which carries the co-op client too (engine/rust-toolchain.toml picks the nightly)
(cd engine && cargo build --release -p duo-engine-capi)

cmake -S "$SRC" -B "$OUT" -G Ninja -DCMAKE_BUILD_TYPE=Release -DUSE_QT6=ON \
  -DIRON_ENGINE_DIR="$PWD/engine" -DIRON_COOP_DIR="$PWD/coop" -DIRON_MAILBOX_DIR="$PWD/src/mailboxes" \
  -DIRON_RELEASE=OFF -DENABLE_GDBSTUB=ON
cmake --build "$OUT" -j"${DUOTONE_JOBS:-$(nproc)}"
echo "Built $OUT/melonDS"
