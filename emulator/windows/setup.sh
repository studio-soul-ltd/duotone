#!/usr/bin/env bash
# Installs what emulator/windows/build.sh needs on a Windows PC (run once from Git Bash; again to
# update). The lead approved these tools on the PCs (2026-12-02):
#   - MSYS2 in C:\msys64 (or MSYS2_ROOT): its MinGW-w64 UCRT64 gcc, CMake, Ninja, pkg-config, and
#     the libraries melonDS builds against: Qt 6 (base, svg, multimedia, tools), SDL2, libarchive,
#     zstd, enet, faad2. melonDS's own documented Windows route; MSYS2 ships one current Qt 6
#     (6.12 in 2026-12, newer than the Mac's / Android's 6.8.3; our code builds with both).
#   - Rust's x86_64-pc-windows-gnu standard library for the engine's pinned nightly
#     (engine/rust-toolchain.toml) and for stable (co-op alone): the Rust libraries are linked
#     by MinGW's gcc, so they're built for the GNU target, not MSVC.
# Needs: Git for Windows (Git Bash), rustup (https://rustup.rs) and battler (make engine-setup or
# sh engine/setup.sh) for the battle engine. Nothing is changed outside C:\msys64 and ~/.rustup.
set -euo pipefail
cd "$(dirname "$0")/../.."
MSYS=${MSYS2_ROOT:-/c/msys64}
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) ;; *) echo "setup.sh is for Windows (Git Bash)" >&2; exit 1 ;; esac

# 1. MSYS2 itself (the self-extracting base archive: no installer, no admin rights needed
#    for a folder you can write to)
if [ ! -x "$MSYS/usr/bin/bash.exe" ]; then
  tmp=$(mktemp -d)
  echo "MSYS2: downloading into $MSYS"
  curl -fsSL -o "$tmp/msys2-base.sfx.exe" \
    https://github.com/msys2/msys2-installer/releases/download/nightly-x86_64/msys2-base-x86_64-latest.sfx.exe
  parent=$(cygpath -m "$(dirname "$MSYS")")
  (cd "$tmp" && MSYS2_ARG_CONV_EXCL='*' ./msys2-base.sfx.exe -y "-o$parent/" >/dev/null)
  rm -rf "$tmp"
  [ -x "$MSYS/usr/bin/bash.exe" ] || { echo "MSYS2 didn't unpack into $MSYS" >&2; exit 1; }
fi

# MSYS2's own shell, with a clean environment (Git Bash's PATH holds another msys runtime)
msys() {
  env -i PATH=/c/WINDOWS/system32:/c/WINDOWS SYSTEMROOT='C:\WINDOWS' WINDIR='C:\WINDOWS' \
    TEMP="${TEMP:-}" TMP="${TMP:-}" USERPROFILE="${USERPROFILE:-}" MSYSTEM=UCRT64 CHERE_INVOKING=1 \
    "$MSYS/usr/bin/bash.exe" -lc "$1"
}

# 2. packages (the first update may restart pacman itself: run twice)
msys "pacman -Syu --noconfirm" || true
msys "pacman -Syu --noconfirm"
msys "pacman -S --needed --noconfirm mingw-w64-ucrt-x86_64-{toolchain,cmake,ninja,pkgconf,SDL2,qt6-base,qt6-svg,qt6-multimedia,qt6-tools,libarchive,zstd,enet,faad2}"

# 3. Rust's GNU target for the engine's nightly and for stable
export PATH="$HOME/.cargo/bin:$PATH"
if command -v rustup >/dev/null 2>&1; then
  NIGHTLY=$(sed -n 's/^channel = "\(.*\)"/\1/p' engine/rust-toolchain.toml)
  rustup toolchain install "$NIGHTLY" --profile minimal >/dev/null
  rustup target add --toolchain "$NIGHTLY" x86_64-pc-windows-gnu
  rustup target add --toolchain stable x86_64-pc-windows-gnu
else
  echo "note: no rustup (https://rustup.rs): the emulator builds without the battle engine and co-op" >&2
fi
[ -d third_party/battler/battler ] || echo "note: battler missing: sh engine/setup.sh (the battle engine needs it)" >&2
echo "Ready: bash emulator/build_melonds.sh (or make emulator)"
