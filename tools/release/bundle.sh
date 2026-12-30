#!/usr/bin/env bash
# The app's own files ("the bundle", docs/RELEASE.md, docs/ON_DEVICE_FILES.md): what a player's
# Duotone carries besides the emulator. Nothing made from a ROM is ever in it: the app makes the
# game (IronPatch) and its files (engine/ondevice) from the player's own Black 2 on first start
# (melonDS FirstStart.cpp).
#
#   bash tools/release/bundle.sh OUT PATCH [--engine-data] [--dev-art] [--developer] [--platform mac|windows|android]
#
#   OUT            the folder to fill (emptied first)
#   PATCH          the Duotone patch (build/release/Duotone.bps, make release; build/Duotone.bps)
#   --engine-data  + the battle engine's data as engine-data/ (the PC; the APK has its own copy)
#   --dev-art      + assets/portraits and assets/pokemon (official art: a developer's own APK only,
#                  never a player's: docs/legal/never-ship.md, card 9oxw9ovu)
#   --developer    a developer's own build: the account's test service may be in it
#   --platform     whose third-party notices (default: this machine's: Darwin mac, MINGW/MSYS windows;
#                  the APK passes android)
#
# Contents: Duotone.bps, VERSION (a hash of everything, so the app copies again after an update),
# shaders/, opening/ (the opening's timelines, src/opening/*.json: our own numbers and names, no
# game bytes; the app reads the town from the player's ROM), assets/<the pixel font> + its licence
# (assets/OFL-Pixelbasel.txt: the OFL wants its text with every copy; docs/legal/licences.md),
# assets/logos/duotone.png (ours; never the folder: it held the Black 2 logo), THIRD_PARTY_NOTICES.txt + LICENSES/ + credits.json for the platform
# (tools/release/notices.py: every component's and linked Rust crate's licence; docs/RELEASE.md
# "Third-party notices"), report_url.txt when DUOTONE_REPORT_URL is set (the crash report service:
# docs/CRASH_REPORTS.md), account_service.txt when DUOTONE_ACCOUNT_SERVICE names a file with the account
# service's three addresses (docs/RELEASE.md "The account service"). Then tools/release/check.py's bundle rules are applied to it.
set -euo pipefail
cd "$(dirname "$0")/../.."
OUT=$1; PATCH=$2; shift 2
ENGINE=0; ART=0; DEVELOPER=; PLATFORM=
case "$(uname -s)" in Darwin) PLATFORM=mac ;; MINGW*|MSYS*|CYGWIN*) PLATFORM=windows ;; esac
while [ $# -gt 0 ]; do
  case "$1" in --engine-data) ENGINE=1 ;; --dev-art) ART=1 ;; --developer) DEVELOPER=--developer ;; --platform) PLATFORM=$2; shift ;; esac
  shift
done
[ -n "$PLATFORM" ] || { echo "error: --platform mac|windows|android" >&2; exit 1; }
[ -f "$PATCH" ] || { echo "error: $PATCH not found (make release / make patch)" >&2; exit 1; }
rm -rf "$OUT"
mkdir -p "$OUT/assets/logos"
cp "$PATCH" "$OUT/Duotone.bps"
cp -R shaders "$OUT/shaders"
rm -f "$OUT/shaders/README.md"
mkdir -p "$OUT/opening"
cp src/opening/*.json "$OUT/opening/"
FONTS=0
for f in assets/*.ttf assets/*.otf; do [ -f "$f" ] && { cp "$f" "$OUT/assets/"; FONTS=1; }; done
[ $FONTS = 1 ] || { echo "error: no pixel font in assets/ (assets/Pixelbasel.ttf: git-ignored, copy it in)" >&2; exit 1; }
cp docs/legal/OFL-Pixelbasel.txt "$OUT/assets/OFL-Pixelbasel.txt"
cp art/logo/duotone.png "$OUT/assets/logos/duotone.png"
# the controllers' button pictures (the Keys and buttons page: docs/MENUS.md; a phone has no such page)
if [ "$PLATFORM" != android ]; then
  mkdir -p "$OUT/assets/pads"
  cp art/pads/pad-*.png "$OUT/assets/pads/"
fi
if [ $ART = 1 ]; then
  for d in portraits pokemon; do [ -d "assets/$d" ] && cp -R "assets/$d" "$OUT/assets/"; done
fi
if [ $ENGINE = 1 ]; then
  cp -R third_party/battler/battle-data/data "$OUT/engine-data"
fi
# the crash report service's address (docs/CRASH_REPORTS.md, tools/reports/README.md): only when
# given; a bundle without it can't send reports (the screen offers Share / Show the file)
if [ -n "${DUOTONE_REPORT_URL:-}" ]; then
  case "$DUOTONE_REPORT_URL" in https://*) ;; *) echo "error: DUOTONE_REPORT_URL must be https://" >&2; exit 1 ;; esac
  printf '%s\n' "$DUOTONE_REPORT_URL" > "$OUT/report_url.txt"
fi
PY=.venv/bin/python; [ -x "$PY" ] || PY=.venv/Scripts/python
# the account service's addresses: only when given; a bundle without them has no ACCOUNT SYNC
if [ -n "${DUOTONE_ACCOUNT_SERVICE:-}" ]; then
  "$PY" tools/release/account_service.py "$DUOTONE_ACCOUNT_SERVICE" "$OUT/account_service.txt" $DEVELOPER
else
  echo "account service: none (DUOTONE_ACCOUNT_SERVICE isn't set): this build has no ACCOUNT SYNC"
fi
"$PY" tools/release/notices.py "$PLATFORM" "$OUT"
# (Git Bash on Windows has sha256sum, not shasum: same output)
sha() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$@"; else sha256sum "$@"; fi; }
(cd "$OUT" && find . -type f ! -name VERSION | LC_ALL=C sort | while IFS= read -r f; do sha "$f"; done) | sha | cut -c1-16 > "$OUT/VERSION"
CHECK=""; [ $ART = 1 ] && CHECK=--dev-art
"$PY" tools/release/check.py bundle "$OUT" $CHECK $DEVELOPER
echo "bundle: $OUT ($(du -sh "$OUT" | cut -f1), version $(cat "$OUT/VERSION"))"
