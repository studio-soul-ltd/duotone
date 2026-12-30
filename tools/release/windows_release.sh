#!/usr/bin/env bash
# The Windows player build (docs/RELEASE.md "The Windows app"), on a Windows PC from Git Bash
# (emulator/windows/setup.sh done once; battler fetched: sh engine/setup.sh; assets/Pixelbasel.ttf).
#
#   bash tools/release/windows_release.sh [PATCH]
#
#   PATCH  the release patch made on the Mac by `make release` (build/release/Duotone.bps, the
#          default): the release seal key never leaves the Mac, so the PC only packages the app
#          around the Mac's patch (copy it over: it's our patch, not a ROM).
#
# Steps:
#   1. emulator/windows/build.sh --release: the player exe (-DIRON_RELEASE=ON, our icon, version)
#      with only the DLLs it uses (<melonDS>/build-release/app/)
#   2. build/release/Duotone-windows/ = Duotone.exe + DLLs + Qt plugins + qt.conf, duotone/ (the
#      bundle: tools/release/bundle.sh with the engine's data and the Windows notices),
#      README.txt, LICENSE-melonDS.txt, THIRD_PARTY_NOTICES.txt (a copy of the bundle's)
#   3. build/release/Duotone-windows.zip (one folder "Duotone" inside)
#   4. tools/release/check.py win ZIP --run: unpacked into a clean folder, checked (no developer
#      tools, nothing ROM-made, every DLL there), started with only Windows on the PATH (control port
#      refused, modules from the folder or Windows only), then a first start on an empty data folder
#      with the player's Black 2 named in its config (read in place, never copied): it must make the
#      game and its files and boot.
# DUOTONE_VERSION=X.Y.Z is required (pc_run.sh doesn't carry the Mac's: put `env DUOTONE_VERSION=X.Y.Z`
# in its command). DUOTONE_MELONDS_SRC as emulator/windows/build.sh. --no-run: skip step 4's runs.
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${DUOTONE_VERSION:?set DUOTONE_VERSION=X.Y.Z (this release; a trial: 0.1.0)}"
PATCH=build/release/Duotone.bps
RUN=--run
for a in "$@"; do case "$a" in --no-run) RUN="" ;; *) PATCH=$a ;; esac; done
[ -f "$PATCH" ] || { echo "error: $PATCH not found: make it on the Mac (make release) and copy it here" >&2; exit 1; }
PY=.venv/Scripts/python
SRC=${DUOTONE_MELONDS_SRC:-third_party/melonDS}
DATA_SUFFIX=""   # what the data folder's name has more in a tester's build (docs/RELEASE.md "Testers' builds")
[ "${DUOTONE_TESTER:-OFF}" = ON ] && DATA_SUFFIX=" Beta"

bash emulator/windows/build.sh --release
APPDIR=$SRC/build-release/app

PKG=build/release/Duotone-windows
rm -rf "$PKG"; mkdir -p "$PKG"
cp -R "$APPDIR"/. "$PKG/"
# the bundle BEFORE the exe gets its name: MSYS's "exe magic" applies a command on a missing "foo"
# to "foo.exe" (case-insensitively), so bundle.sh's `rm -rf duotone` deleted Duotone.exe
bash tools/release/bundle.sh "$PKG/duotone" "$PATCH" --engine-data --platform windows
mv "$PKG/melonDS.exe" "$PKG/Duotone.exe"
cp "$SRC/LICENSE" "$PKG/LICENSE-melonDS.txt"
# the third-party notices next to the exe too (the full texts stay in duotone/LICENSES/)
cp "$PKG/duotone/THIRD_PARTY_NOTICES.txt" "$PKG/THIRD_PARTY_NOTICES.txt"
# README.txt in Windows line endings (Notepad), the bundle's version filled in
sed "s/@VERSION@/$DUOTONE_VERSION ($(cat "$PKG/duotone/VERSION"))/" tools/release/windows_readme.txt | sed "s/%LOCALAPPDATA%.Duotone/&$DATA_SUFFIX/" | sed 's/$/\r/' > "$PKG/README.txt"
"$PY" tools/release/check.py win "$PKG"

ZIP=build/release/Duotone-windows.zip
rm -f "$ZIP"
"$PY" - "$PKG" "$ZIP" <<'EOF'
import sys, zipfile
from pathlib import Path
src, out = Path(sys.argv[1]), sys.argv[2]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
    for p in sorted(src.rglob("*")):
        if p.is_file():
            z.write(p, "Duotone/" + p.relative_to(src).as_posix())
EOF
echo "zip: $ZIP ($(du -h "$ZIP" | cut -f1)), $(ls "$PKG"/*.dll | wc -l) DLLs + $(ls "$PKG"/*/*.dll | wc -l) Qt plugins"
"$PY" tools/release/check.py win "$ZIP" $RUN
