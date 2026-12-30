#!/usr/bin/env bash
# make release: the player build for the Mac (docs/RELEASE.md). Android: make android ARGS=--release
# (after this, which makes the patch). Steps:
#   1. the ROM without the developer's parts (DUOTONE_RELEASE=1: no dev rooms, Jump here or test
#      battles; the real seal key required) -> build/release/Duotone.nds, checked
#   2. the patch players apply to their own Black 2 -> build/release/Duotone.bps
#   3. melonDS with -DIRON_RELEASE=ON (emulator/build_melonds.sh --release)
#   4. build/release/Duotone.app = that app + its bundle (tools/release/bundle.sh, with the engine's
#      data), then its libraries inside it and signed (tools/release/mac_bundle.py: runs without
#      Homebrew), checked: nothing ROM-made, no developer tools, IRON_CONTROL=1 opens nothing,
#      nothing loaded from outside the app (started with /opt/homebrew unreadable)
# DUOTONE_VERSION=X.Y.Z = the version this release is (required: the app writes it in its reports).
# DUOTONE_SHIP = the build switches this update ships on purpose (docs/RELEASE.md "Build switches").
# DUOTONE_ALLOW_DEV_KEY=1 = a trial run with the public development seal key (never to ship).
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${DUOTONE_VERSION:?set DUOTONE_VERSION=X.Y.Z (this release; a trial: 0.1.0)}"
PY=.venv/bin/python
# The real seal key lives outside the repo (~/.duotone/release_seal_key, 32 hex digits, mode 600,
# backed up off the Mac by the lead) and is used for release builds only: dev builds keep the public
# development key, so the lead's dev saves stay valid. DUOTONE_SEAL_KEY set by hand still wins.
RELEASE_KEY_FILE="${DUOTONE_RELEASE_KEY_FILE:-$HOME/.duotone/release_seal_key}"
if [ -z "${DUOTONE_SEAL_KEY:-}" ] && [ -f "$RELEASE_KEY_FILE" ]; then
    DUOTONE_SEAL_KEY="$(tr -d '[:space:]' < "$RELEASE_KEY_FILE")"
    export DUOTONE_SEAL_KEY
fi
export DUOTONE_RELEASE=1
# The build switches this release is built with (src/build_switches.json, docs/BUILD.md "Build
# switches"). A switch on for players stops the release unless DUOTONE_SHIP names it: the update
# that ships it says so (DUOTONE_SHIP="pocket_store" make release). check.py rom below checks the
# ROM against the switches, and that again.
$PY tools/release/check.py switches
$PY tools/build.py
$PY tools/release/check.py rom build/release/Duotone.nds
$PY tools/make_patch.py
unset DUOTONE_RELEASE
bash emulator/build_melonds.sh --release
# The GPL source of this build is the fork at the commit in emulator/melonds.pin (the players'
# notices link to that commit): it must be on the fork's branch before anything ships
# (DUOTONE_RELEASE_OFFLINE=1 = skip, with a warning).
FORK_SRC="${DUOTONE_MELONDS_SRC:-third_party/melonDS}"
if [ "${DUOTONE_RELEASE_OFFLINE:-}" = 1 ]; then
    echo "WARNING: DUOTONE_RELEASE_OFFLINE=1: not checking that the melonDS pin is on the fork's branch" >&2
elif ! "$PY" tools/melonds_pin.py on-origin; then
    echo "STOP: the commit in emulator/melonds.pin is not on the melonDS fork's branch (or GitHub can't be reached). Push it, then run make release again." >&2
    exit 1
fi
APP=build/release/Duotone.app
rm -rf "$APP"
cp -R "$FORK_SRC/build-release/melonDS.app" "$APP"
bash tools/release/bundle.sh "$APP/Contents/Resources/duotone" build/release/Duotone.bps --engine-data --platform mac
$PY tools/release/mac_bundle.py "$APP"   # last: it signs the whole app
$PY tools/release/check.py app "$APP" --run
echo "Player build: $APP and build/release/Duotone.bps"
