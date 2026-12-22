#!/usr/bin/env bash
# Co-op on one PC (make coop-play): a relay, then our melonDS with two players, both joining.
#
#   player 1: the main window, your save (build/Duotone.sav), settings build/coop.txt
#   player 2: a second window of the same melonDS, its own save (build/Duotone.sav.2; a new
#             game until they save), its own save states (Duotone.ml1.2 ...: loading a state
#             also loads its save, so the windows must not share them), settings build/coop.2.txt
#
# The relay runs in the background (log: build/coop-relay.log) and is left running; one already
# listening on port 7777 is reused (stop it with: kill $(lsof -t -iTCP:7777 -sTCP:LISTEN)).
# See docs/COOP.md.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
APP="$ROOT/third_party/melonDS/build/melonDS.app/Contents/MacOS/melonDS"
ROM="$ROOT/build/Duotone.nds"

[ -x "$APP" ] || { echo "our melonDS isn't built: make emulator" >&2; exit 1; }
[ -f "$ROM" ] || { echo "no ROM: make build" >&2; exit 1; }

# the relay (built and started only if nothing is listening on 7777)
if ! lsof -nP -iTCP:7777 -sTCP:LISTEN >/dev/null 2>&1; then
  (cd coop && cargo build --release -q -p coop-relay)
  nohup coop/target/release/coop-relay 0.0.0.0:7777 > build/coop-relay.log 2>&1 &
  sleep 0.5
  echo "relay started on port 7777 (log: build/coop-relay.log)"
else
  echo "relay already running on port 7777"
fi

# player 2's save: their own. With no file melonDS would load player 1's save instead (its rule
# for a second instance), so a missing one is created blank (512 KB of 0xFF, an erased save chip):
# the game then starts a new game. To share your progress instead, while melonDS is closed
# (the save with its Pocket store files, tools/save_files.py):
#   .venv/bin/python -m tools.save_files copy build/Duotone.sav build/Duotone.sav.2
if [ ! -f build/Duotone.sav.2 ]; then
  head -c 524288 /dev/zero | LC_ALL=C tr '\000' '\377' > build/Duotone.sav.2
  echo "player 2 has a blank save: pick New Game in their window"
fi
# the players' settings (written once; edit the names there)
[ -f build/coop.txt ] || printf '# Duotone co-op (docs/COOP.md). The relay to join, and the name others see.\naddress = 127.0.0.1:7777\nname = Player\n' > build/coop.txt
[ -f build/coop.2.txt ] || printf '# Duotone co-op (docs/COOP.md). The relay to join, and the name others see.\naddress = 127.0.0.1:7777\nname = Player 2\n' > build/coop.2.txt

# both players in one melonDS: IRON_COOP_PAIR opens the second window, IRON_COOP_JOIN joins at start
# (the first window creates a room and is its host, the second joins it by its code)
if pgrep -f "melonDS.app/Contents/MacOS/melonDS" >/dev/null; then
  echo "melonDS is already open: close it first, then run this again" >&2
  exit 1
fi
IRON_COOP_PAIR=1 IRON_COOP_JOIN=1 nohup "$APP" "$ROM" >/dev/null 2>&1 &
echo "melonDS started with two players"
