#!/bin/bash
# Relay load test: starts a relay on port 17777 (not the game's 7777), runs the load test for each
# number of rooms given, then stops the relay. See "Load test" in coop/README.md.
#
#   bash loadtest.sh [-t SECONDS] [-r STATE_HZ] ROOMS...      e.g.  bash loadtest.sh 10 100 1000
set -e
cd "$(dirname "$0")"
SECS=20; HZ=15
while getopts "t:r:" o; do case $o in t) SECS=$OPTARG;; r) HZ=$OPTARG;; *) exit 1;; esac; done
shift $((OPTIND-1))
PORT=17777
ulimit -n 65000 2>/dev/null || ulimit -n 10240 2>/dev/null || true   # one socket per player, on both sides
cargo build --release -p coop-relay --example loadtest 2>&1 | tail -1
for rooms in "$@"; do
  ./target/release/coop-relay 127.0.0.1:$PORT >/dev/null &
  RELAY=$!
  sleep 0.5
  ./target/release/examples/loadtest "$rooms" "$SECS" "$HZ" 127.0.0.1:$PORT $RELAY || true
  kill $RELAY 2>/dev/null; wait $RELAY 2>/dev/null || true
  echo
done
