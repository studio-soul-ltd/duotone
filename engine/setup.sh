#!/bin/sh
# Fetches `battler` (MIT) at the commit we build on, into third_party/battler (git-ignored).
# Run by `make engine-setup`; safe to run again.
#
# We build on our fork, github.com/studio-soul-ltd/battler branch `duotone`: upstream
# (github.com/jackson-nestelroad/battler) commit 2126bc4a8 plus exact battle copies
# (`PublicCoreBattle::try_clone`), a fixed hasher (a battle is a pure function of its seed and
# choices) and three hot-path speed fixes (docs/BATTLE_ENGINE.md "Engine 1"), from the branch
# `foresight-clone`, and affixes (`MonData::affixes`: conditions kept on a Mon for the whole
# battle; docs/BATTLE_ENGINE.md "Engine 9: affixes") and a status's counter from the team
# (`status_time`: sleep turns from the party; "Engine 1" → "Sleep turns"), and Gen 5's
# experience (`ExperienceOptions::gen5`: Exp. Share split, trainer ×1.5; "Engine 3: rewards"),
# and item targets for balls in wild doubles (a foe's location 1-based; an item at an empty
# foe place goes to another foe; "Plan: balls in wild doubles"), and Pokémon bound to one place on
# the field (`MonData::field_position`: a battle together's two teams; "Engine 5"), and a player with
# more than one place in a multi battle (`PlayerOptions::active_positions`; "One rule for the places"),
# and base stats of a Pokémon's own (`MonData::base_stats`; "The Prodigy").
# An older checkout of upstream is moved over to the fork: its `origin` is pointed at the fork.
set -e
URL=https://github.com/studio-soul-ltd/battler.git
BRANCH=duotone
REV=c60f609cdf590f536c3267274a849807299870cf
DIR="$(cd "$(dirname "$0")/.." && pwd)/third_party/battler"
# Windows (Git Bash): battler's web app, js-clients/, holds a file named "???.png", which
# Windows can't hold, and git then refuses the whole checkout. There we clone without checking
# out and leave js-clients/ out (a sparse checkout; we only need the crate and battle-data/data),
# as Foresight's scripts/fetch-battle-data.ps1 does. macOS and Linux keep the full checkout.
case "$(uname -s)" in
    MINGW*|MSYS*|CYGWIN*) WINDOWS=1 ;;
    *) WINDOWS=0 ;;
esac
# DUOTONE_BATTLER_REFERENCE = another battler clone to borrow objects from (a PC job's own
# checkout: tools/dev/pc_queue/run.sh): the clone copies them (--dissociate: that clone may change
# later), and a commit this one lacks is fetched from it before GitHub. It is only read.
REF="${DUOTONE_BATTLER_REFERENCE:-}"
[ -n "$REF" ] && [ ! -d "$REF/.git" ] && REF=""
set --    # the clone's options, one argument each (a path with a space stays whole)
[ -n "$REF" ] && set -- --reference-if-able "$REF" --dissociate
if [ ! -d "$DIR/.git" ]; then
    if [ "$WINDOWS" = 1 ]; then
        git -c core.protectNTFS=false clone -q --no-checkout "$@" "$URL" "$DIR"
    else
        git clone -q "$@" "$URL" "$DIR"
    fi
fi
if [ "$WINDOWS" = 1 ]; then
    git -C "$DIR" config core.protectNTFS false
    # MSYS_NO_PATHCONV: Git Bash otherwise turns '/*' and '!/js-clients/' into Windows paths
    # ('!C:/Program Files/Git/js-clients/'), and the whole repo is checked out.
    # ... and so it runs inside $DIR (no path argument): with MSYS_NO_PATHCONV, "-C /c/Users/…" isn't
    # converted either and git fails "cannot change to '/c/Users/…/battler'"
    (cd "$DIR" && MSYS_NO_PATHCONV=1 git sparse-checkout set --no-cone '/*' '!/js-clients/')
fi
if [ "$(git -C "$DIR" remote get-url origin)" != "$URL" ]; then
    echo "battler: pointing $DIR at our fork ($URL)"
    git -C "$DIR" remote set-url origin "$URL"
fi
# Every commit made in this clone goes to a public repo: Studio Soul's identity, never a person's
# (this clone's own config; tools/release/scan_battler.py checks it before a push).
git -C "$DIR" config user.name "Studio Soul"
git -C "$DIR" config user.email "364579092+studio-soul-ltd@users.noreply.github.com"
# Already there (no network needed)? Otherwise from the reference clone, else the branch on GitHub.
has_rev() { [ "$(git -C "$DIR" rev-parse -q --verify "$REV^{commit}" 2>/dev/null)" = "$REV" ]; }
if ! has_rev && [ -n "$REF" ]; then
    # (its branches and what it fetched from GitHub: a commit there need not be on any branch here)
    git -C "$DIR" fetch -q "$REF" "+refs/heads/*:refs/remotes/reference/*" \
        "+refs/remotes/origin/*:refs/remotes/reference-origin/*" 2>/dev/null || true
fi
if ! has_rev; then
    git -C "$DIR" fetch -q origin "$BRANCH"
fi
git -C "$DIR" checkout -q "$REV"
echo "battler at $(git -C "$DIR" rev-parse --short HEAD) in $DIR"
